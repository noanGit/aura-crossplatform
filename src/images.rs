use eframe::egui::{self, Color32, ColorImage, TextureHandle, TextureId, TextureOptions};
use image::imageops::FilterType;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use crate::api::SubsonicClient;
use crate::model::{cover_file_name, Paths};

/// Number of image decode/download workers. Keeping this small bounds heavy
/// decode/HTTP work without spawning a thread per visible cover cell.
const IMAGE_WORKERS: usize = 3;
/// Maximum queued jobs; callers retry on a later frame when the queue is full.
const MAX_IMAGE_JOBS: usize = 96;
/// Bounded texture cache for covers and remote images.
const COVER_CACHE_LIMIT: usize = 128;
/// Stale failed keys are pruned and the map itself is capped.
const FAILED_CACHE_LIMIT: usize = 512;
const FAILED_TTL: Duration = Duration::from_secs(45);
/// A pending key whose worker vanished should not block loading forever.
const PENDING_TIMEOUT: Duration = Duration::from_secs(600);

/// Keep the on-disk cache in a few canonical sizes, while uploading textures
/// resampled to their exact physical display size. Large covers fetch a
/// higher-resolution source (e.g. 640px for a 332px detail cover, 1024px for
/// full-size Now Playing artwork) and downsample locally: requesting the exact
/// display size from the server yields a hard, visibly compressed JPEG near
/// 1:1, while area-averaging a larger source removes those artifacts.
fn canonical_cover_size(display_px: i32) -> i32 {
    let disk = display_px.clamp(48, 1024);
    match disk {
        0..=90 => 72,
        91..=180 => 168,
        181..=400 => 640,
        _ => 1024,
    }
}

/// High-quality CPU downscale before uploading the texture. Letting the GPU
/// sample a 48px cover directly into a 27px thumbnail produces aliasing and a
/// harsh, brittle look; resampling to the exact physical pixel size first
/// gives small covers smooth, area-averaged edges.
fn prepare_cover_texture(img: image::DynamicImage, target_px: i32) -> image::RgbaImage {
    let rgba = img.to_rgba8();
    let target = target_px.clamp(16, 2048) as u32;
    let (w, h) = rgba.dimensions();
    if w == target && h == target {
        return rgba;
    }
    let resized = image::imageops::resize(
        &rgba,
        target,
        target,
        if w > target || h > target { FilterType::CatmullRom } else { FilterType::Triangle },
    );
    // A whisper of softening on tiny list thumbnails keeps their detail from
    // reading as harsh pixel noise while leaving larger covers untouched.
    if target <= 52 && (w > target || h > target) {
        image::imageops::blur(&resized, 0.28)
    } else {
        resized
    }
}

type CoverKey = String;

/// One texture per cover/URL identity. Smaller requests reuse a larger
/// texture via GPU sampling; a later larger request upgrades it in place.
struct CachedCover {
    handle: TextureHandle,
    px: i32,
}

/// Small insertion/access-ordered bounded map. Used to keep decoded cover and
/// remote textures from growing without bound over long sessions.
struct LruMap<K: Eq + std::hash::Hash + Clone, V> {
    map: HashMap<K, (V, u64)>,
    tick: u64,
    cap: usize,
}

impl<K: Eq + std::hash::Hash + Clone, V> LruMap<K, V> {
    fn new(cap: usize) -> Self {
        Self { map: HashMap::new(), tick: 0, cap: cap.max(1) }
    }

    fn get(&mut self, key: &K) -> Option<&V> {
        self.tick = self.tick.wrapping_add(1);
        let tick = self.tick;
        let (value, last) = self.map.get_mut(key)?;
        *last = tick;
        Some(value)
    }

    fn insert(&mut self, key: K, value: V) {
        self.tick = self.tick.wrapping_add(1);
        self.map.insert(key, (value, self.tick));
        while self.map.len() > self.cap {
            let oldest = self
                .map
                .iter()
                .min_by_key(|(_, (_, tick))| *tick)
                .map(|(key, _)| key.clone());
            match oldest {
                Some(key) => { self.map.remove(&key); }
                None => break,
            }
        }
    }

    fn clear(&mut self) {
        self.map.clear();
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.map.len()
    }
}

enum ImgMsg {
    Loaded { epoch: u64, key: CoverKey, px: i32, image: ColorImage },
    Failed { epoch: u64, key: CoverKey },
}

enum ImgJob {
    Cover {
        epoch: u64,
        key: CoverKey,
        cover_id: String,
        disk_size: i32,
        display_px: i32,
        path: PathBuf,
        client: Option<Arc<SubsonicClient>>,
        ctx: egui::Context,
    },
    Remote {
        epoch: u64,
        key: CoverKey,
        url: String,
        display_px: i32,
        path: PathBuf,
        dir: PathBuf,
        http: Option<Arc<reqwest::blocking::Client>>,
        ctx: egui::Context,
    },
}

struct JobQueue {
    jobs: Mutex<VecDeque<ImgJob>>,
    cv: Condvar,
    closed: AtomicBool,
}

impl JobQueue {
    fn new() -> Arc<Self> {
        Arc::new(Self { jobs: Mutex::new(VecDeque::new()), cv: Condvar::new(), closed: AtomicBool::new(false) })
    }

    fn push(&self, job: ImgJob) -> bool {
        if self.closed.load(Ordering::Relaxed) {
            return false;
        }
        let mut jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        if jobs.len() >= MAX_IMAGE_JOBS {
            return false;
        }
        jobs.push_back(job);
        self.cv.notify_one();
        true
    }

    fn pop(&self) -> Option<ImgJob> {
        let mut jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if self.closed.load(Ordering::Relaxed) {
                return None;
            }
            if let Some(job) = jobs.pop_front() {
                return Some(job);
            }
            jobs = self.cv.wait(jobs).unwrap_or_else(|e| e.into_inner());
        }
    }

    fn close(&self) {
        self.closed.store(true, Ordering::Relaxed);
        let _jobs = self.jobs.lock().unwrap_or_else(|e| e.into_inner());
        self.cv.notify_all();
    }
}

fn temp_download_path(path: &Path) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("image");
    path.with_file_name(format!("{}.{}.{}.tmp", name, std::process::id(), n))
}

fn finish_image(
    path: &Path,
    display_px: i32,
    key: CoverKey,
    epoch: u64,
    ctx: &egui::Context,
    tx: &Sender<ImgMsg>,
) {
    match std::fs::read(path).ok().and_then(|b| image::load_from_memory(&b).ok()) {
        Some(img) => {
            let rgba = prepare_cover_texture(img, display_px);
            let (w, h) = rgba.dimensions();
            let image = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba.as_raw());
            let _ = tx.send(ImgMsg::Loaded { epoch, key, px: display_px, image });
        }
        None => { let _ = tx.send(ImgMsg::Failed { epoch, key }); }
    }
    ctx.request_repaint();
}

fn worker_loop(queue: Arc<JobQueue>, tx: Sender<ImgMsg>, http: Option<Arc<reqwest::blocking::Client>>) {
    while let Some(job) = queue.pop() {
        match job {
            ImgJob::Cover { epoch, key, cover_id, disk_size, display_px, path, client, ctx } => {
                let exists = std::fs::metadata(&path).map(|m| m.len() > 0).unwrap_or(false);
                if !exists {
                    if let Some(c) = client {
                        let _ = c.download_cover_file(&cover_id, disk_size, &path);
                    }
                }
                finish_image(&path, display_px, key, epoch, &ctx, &tx);
            }
            ImgJob::Remote { epoch, key, url, display_px, path, dir, http: job_http, ctx } => {
                let exists = std::fs::metadata(&path).map(|m| m.len() > 0).unwrap_or(false);
                if !exists {
                    let _ = std::fs::create_dir_all(&dir);
                    let client = job_http.or_else(|| http.clone());
                    if let Some(client) = client {
                        if let Ok(resp) = client.get(&url).send() {
                            if resp.status().is_success() {
                                if let Ok(bytes) = resp.bytes() {
                                    let tmp = temp_download_path(&path);
                                    if std::fs::write(&tmp, &bytes).is_ok() {
                                        if std::fs::rename(&tmp, &path).is_err() {
                                            let _ = std::fs::remove_file(&tmp);
                                        }
                                    } else {
                                        let _ = std::fs::write(&path, &bytes);
                                    }
                                }
                            }
                        }
                    }
                }
                finish_image(&path, display_px, key, epoch, &ctx, &tx);
            }
        }
    }
}

fn prune_failed_map(map: &mut HashMap<CoverKey, Instant>, now: Instant) {
    map.retain(|_, t| now.saturating_duration_since(*t) < FAILED_TTL);
    while map.len() > FAILED_CACHE_LIMIT {
        let oldest = map.iter().min_by_key(|(_, t)| **t).map(|(k, _)| k.clone());
        match oldest {
            Some(key) => { map.remove(&key); }
            None => break,
        }
    }
}

pub struct ImageCache {
    covers: LruMap<CoverKey, CachedCover>,
    icons: HashMap<String, TextureHandle>,
    pending: HashMap<CoverKey, (i32, Instant)>,
    failed: HashMap<CoverKey, Instant>,
    last_prune: Instant,
    epoch: u64,
    queue: Arc<JobQueue>,
    rx: Receiver<ImgMsg>,
    client: Option<Arc<SubsonicClient>>,
    http: Option<Arc<reqwest::blocking::Client>>,
    paths: Paths,
}

impl Drop for ImageCache {
    fn drop(&mut self) {
        self.queue.close();
    }
}

impl ImageCache {
    pub fn new(paths: Paths) -> Self {
        let (tx, rx) = mpsc::channel();
        let queue = JobQueue::new();
        let http = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .ok()
            .map(Arc::new);
        for i in 0..IMAGE_WORKERS {
            let q = queue.clone();
            let worker_tx = tx.clone();
            let worker_http = http.clone();
            let _ = std::thread::Builder::new()
                .name(format!("aura-image-{}", i))
                .spawn(move || worker_loop(q, worker_tx, worker_http));
        }
        Self {
            covers: LruMap::new(COVER_CACHE_LIMIT),
            icons: HashMap::new(),
            pending: HashMap::new(),
            failed: HashMap::new(),
            last_prune: Instant::now(),
            epoch: 0,
            queue,
            rx,
            client: None,
            http,
            paths,
        }
    }
    pub fn configure(&mut self, paths: Paths, client: Option<Arc<SubsonicClient>>) {
        self.paths = paths;
        self.client = client;
    }
    pub fn clear_cover_memory(&mut self) {
        self.covers.clear();
        self.pending.clear();
        self.failed.clear();
        // Jobs already running/queued belong to the old cache epoch; ignore
        // their completions so they cannot repopulate a freshly cleared cache.
        self.epoch = self.epoch.wrapping_add(1);
    }
    pub fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                ImgMsg::Loaded { epoch, key, px, image } => {
                    if epoch != self.epoch {
                        continue;
                    }
                    self.pending.remove(&key);
                    self.failed.remove(&key);
                    let name = format!("{}:{}", key, px);
                    let handle = ctx.load_texture(name, image, TextureOptions::LINEAR);
                    self.covers.insert(key, CachedCover { handle, px });
                }
                ImgMsg::Failed { epoch, key } => {
                    if epoch != self.epoch {
                        continue;
                    }
                    self.pending.remove(&key);
                    let now = Instant::now();
                    self.failed.insert(key, now);
                    if self.failed.len() > FAILED_CACHE_LIMIT {
                        prune_failed_map(&mut self.failed, now);
                    }
                }
            }
        }
        if self.last_prune.elapsed() >= Duration::from_secs(1) {
            let now = Instant::now();
            self.last_prune = now;
            prune_failed_map(&mut self.failed, now);
            self.pending.retain(|_, (_, t)| now.saturating_duration_since(*t) < PENDING_TIMEOUT);
        }
    }
    pub fn cover_path(&self, cover_id: &str, size: i32) -> PathBuf {
        self.paths.cover_dir.join(cover_file_name(cover_id, size))
    }
    pub fn cover(&mut self, ctx: &egui::Context, cover_id: &str, size: f32) -> Option<TextureId> {
        if cover_id.is_empty() { return None; }
        let ppp = ctx.pixels_per_point().max(1.0);
        let display_px = ((size * ppp).round() as i32).clamp(16, 1024);
        let key = format!("cover:{}", cover_id);
        let cached = self.covers.get(&key).map(|c| (c.handle.id(), c.px));
        if let Some((id, cached_px)) = cached {
            if cached_px >= display_px {
                return Some(id);
            }
            // A larger rendition is needed (e.g. a list thumbnail was cached
            // before the album grid). Keep showing the old texture while the
            // upgrade runs so the cover never flickers back to a placeholder.
            if self.pending.contains_key(&key)
                || self.failed.get(&key).is_some_and(|t| t.elapsed() < Duration::from_secs(5))
            {
                return Some(id);
            }
            let disk_size = canonical_cover_size(display_px);
            let path = self.cover_path(cover_id, disk_size);
            let job = ImgJob::Cover {
                epoch: self.epoch,
                key: key.clone(),
                cover_id: cover_id.to_string(),
                disk_size,
                display_px,
                path,
                client: self.client.clone(),
                ctx: ctx.clone(),
            };
            if self.queue.push(job) {
                self.pending.insert(key, (display_px, Instant::now()));
            }
            return Some(id);
        }
        if self.failed.get(&key).is_some_and(|t| t.elapsed() < Duration::from_secs(5)) {
            return None;
        }
        if self.pending.contains_key(&key) { return None; }
        let disk_size = canonical_cover_size(display_px);
        let path = self.cover_path(cover_id, disk_size);
        let job = ImgJob::Cover {
            epoch: self.epoch,
            key: key.clone(),
            cover_id: cover_id.to_string(),
            disk_size,
            display_px,
            path,
            client: self.client.clone(),
            ctx: ctx.clone(),
        };
        if !self.queue.push(job) {
            return None;
        }
        self.pending.insert(key, (display_px, Instant::now()));
        None
    }

    /// Load a remote image URL (e.g. Deezer Radar covers) with a small disk cache.
    pub fn remote(&mut self, ctx: &egui::Context, url: &str, size: f32) -> Option<TextureId> {
        let url = url.trim();
        if url.is_empty() { return None; }
        let ppp = ctx.pixels_per_point().max(1.0);
        let display_px = ((size * ppp).round() as i32).clamp(24, 1024);
        let key = format!("url:{}", url);
        let cached = self.covers.get(&key).map(|c| (c.handle.id(), c.px));
        if let Some((id, cached_px)) = cached {
            if cached_px >= display_px {
                return Some(id);
            }
            if self.pending.contains_key(&key)
                || self.failed.get(&key).is_some_and(|t| t.elapsed() < Duration::from_secs(8))
            {
                return Some(id);
            }
            let hash = format!("{:x}", md5::compute(url.as_bytes()));
            let dir = self.paths.cache_dir.join("remote");
            let path = dir.join(format!("{}.img", hash));
            let job = ImgJob::Remote {
                epoch: self.epoch,
                key: key.clone(),
                url: url.to_string(),
                display_px,
                path,
                dir,
                http: self.http.clone(),
                ctx: ctx.clone(),
            };
            if self.queue.push(job) {
                self.pending.insert(key, (display_px, Instant::now()));
            }
            return Some(id);
        }
        if self.failed.get(&key).is_some_and(|t| t.elapsed() < Duration::from_secs(8)) {
            return None;
        }
        if self.pending.contains_key(&key) { return None; }
        let hash = format!("{:x}", md5::compute(url.as_bytes()));
        let dir = self.paths.cache_dir.join("remote");
        let path = dir.join(format!("{}.img", hash));
        let job = ImgJob::Remote {
            epoch: self.epoch,
            key: key.clone(),
            url: url.to_string(),
            display_px,
            path,
            dir,
            http: self.http.clone(),
            ctx: ctx.clone(),
        };
        if !self.queue.push(job) {
            return None;
        }
        self.pending.insert(key, (display_px, Instant::now()));
        None
    }

    fn icon_texture_key(name: &str, size: i32, color: &IconColor) -> String {
        match color {
            IconColor::Light => format!("{}_{}_{}", name, size, "light"),
            IconColor::Muted => format!("{}_{}_{}", name, size, "muted"),
            IconColor::Dark => format!("{}_{}_{}", name, size, "dark"),
            IconColor::Custom(c) => format!("{}_{}_{:02x}{:02x}{:02x}", name, size, c.r(), c.g(), c.b()),
        }
    }
    pub fn icon(&mut self, ctx: &egui::Context, name: &str, size_px: f32, color: IconColor) -> Option<TextureId> {
        let canonical = match name {
            "go-home-symbolic" => "home", "starred-symbolic" => "sparkle", "network-wireless-symbolic" => "radar",
            "view-grid-symbolic" => "grid", "folder-music-symbolic" => "note", "view-list-symbolic" => "playlist",
            "queue-symbolic" => "queue", "lyrics-symbolic" => "lyrics", "view-refresh-symbolic" => "repeat",
            "media-optical-symbolic" => "disc", "system-users-symbolic" => "person", "emblem-favorite-symbolic" => "heart",
            "folder-download-symbolic" => "download", "view-dual-symbolic" => "sidebar", "network-server-symbolic" => "server",
            "go-next-symbolic" => "chevron-right", "go-previous-symbolic" => "chevron-left", "emblem-system-symbolic" => "gear",
            "open-menu-symbolic" => "menu", "media-playback-start-symbolic" => "play", "media-playback-pause-symbolic" => "pause",
            "media-skip-backward-symbolic" => "prev", "media-skip-forward-symbolic" => "next", "media-playlist-shuffle-symbolic" => "shuffle",
            "media-playlist-repeat-symbolic" => "repeat", "media-playlist-repeat-one-symbolic" => "repeat-one",
            "audio-volume-high-symbolic" => "volume", "view-fullscreen-symbolic" => "fullscreen", "window-close-symbolic" => "close",
            "system-search-symbolic" => "search", other => other,
        };
        let sizes = [14, 15, 16, 18, 22];
        let mut size = sizes[0];
        let mut best = (size as f32 - size_px).abs();
        for s in sizes.iter().skip(1) {
            let d = (*s as f32 - size_px).abs();
            if d < best { best = d; size = *s; }
        }
        let key = Self::icon_texture_key(canonical, size, &color);
        if let Some(t) = self.icons.get(&key) { return Some(t.id()); }
        let variant = match color { IconColor::Muted => "muted", IconColor::Dark => "dark", _ => "light" };
        let path = format!("icons/{}_{}_{}.png", canonical, size, variant);
        let bytes = crate::assets::asset_bytes(&path).or_else(|| crate::assets::asset_bytes(&format!("icons/disc_{}_{}.png", size, variant)))?;
        let img = image::load_from_memory(bytes).ok()?;
        let mut rgba = img.to_rgba8();
        if let IconColor::Custom(c) = color {
            for px in rgba.pixels_mut() {
                let a = px[3];
                px[0] = c.r(); px[1] = c.g(); px[2] = c.b(); px[3] = ((c.a() as u16 * a as u16) / 255) as u8;
            }
        }
        let (w, h) = rgba.dimensions();
        let image = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba.as_raw());
        let handle = ctx.load_texture(key.clone(), image, TextureOptions::LINEAR);
        let id = handle.id();
        self.icons.insert(key, handle);
        Some(id)
    }
    pub fn embedded(&mut self, ctx: &egui::Context, name: &str) -> Option<TextureId> {
        let key = format!("embedded:{}", name);
        if let Some(t) = self.icons.get(&key) { return Some(t.id()); }
        let bytes = crate::assets::asset_bytes(name)?;
        let img = image::load_from_memory(bytes).ok()?;
        let rgba = img.to_rgba8();
        let (w, h) = rgba.dimensions();
        let image = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba.as_raw());
        let handle = ctx.load_texture(key.clone(), image, TextureOptions::LINEAR);
        let id = handle.id();
        self.icons.insert(key, handle);
        Some(id)
    }
}

#[derive(Clone, Copy, Debug)]
pub enum IconColor {
    Light,
    Muted,
    Dark,
    Custom(Color32),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lru_evicts_least_recently_used_and_refreshes_hits() {
        let mut map = LruMap::new(2);
        map.insert("a", 1);
        map.insert("b", 2);
        // Refresh "a" so "b" becomes the least recently used.
        assert_eq!(map.get(&"a"), Some(&1));
        map.insert("c", 3);
        assert_eq!(map.len(), 2);
        assert_eq!(map.get(&"b"), None);
        assert_eq!(map.get(&"a"), Some(&1));
        assert_eq!(map.get(&"c"), Some(&3));
    }

    #[test]
    fn failed_pruning_removes_stale_and_bounds_size() {
        let now = Instant::now();
        let mut map: HashMap<CoverKey, Instant> = HashMap::new();
        map.insert("stale".into(), now - FAILED_TTL - Duration::from_secs(1));
        map.insert("fresh".into(), now);
        prune_failed_map(&mut map, now);
        assert!(!map.contains_key("stale"));
        assert!(map.contains_key("fresh"));

        let mut capped: HashMap<CoverKey, Instant> = HashMap::new();
        for i in 0..(FAILED_CACHE_LIMIT + 16) {
            capped.insert(format!("k{}", i), now);
        }
        prune_failed_map(&mut capped, now);
        assert_eq!(capped.len(), FAILED_CACHE_LIMIT);
    }
}

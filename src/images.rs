use eframe::egui::{self, Color32, ColorImage, TextureHandle, TextureId, TextureOptions};
use image::imageops::FilterType;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::api::SubsonicClient;
use crate::model::{cover_file_name, Paths};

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

enum ImgMsg {
    Loaded { key: (String, i32), image: ColorImage },
    Failed { key: (String, i32) },
}

pub struct ImageCache {
    covers: HashMap<(String, i32), TextureHandle>,
    icons: HashMap<String, TextureHandle>,
    pending: HashSet<(String, i32)>,
    failed: HashMap<(String, i32), Instant>,
    tx: Sender<ImgMsg>,
    rx: Receiver<ImgMsg>,
    client: Option<Arc<SubsonicClient>>,
    paths: Paths,
}

impl ImageCache {
    pub fn new(paths: Paths) -> Self {
        let (tx, rx) = mpsc::channel();
        Self { covers: HashMap::new(), icons: HashMap::new(), pending: HashSet::new(), failed: HashMap::new(), tx, rx, client: None, paths }
    }
    pub fn configure(&mut self, paths: Paths, client: Option<Arc<SubsonicClient>>) {
        self.paths = paths;
        self.client = client;
    }
    pub fn clear_cover_memory(&mut self) {
        self.covers.clear();
        self.pending.clear();
        self.failed.clear();
    }
    pub fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                ImgMsg::Loaded { key, image } => {
                    self.pending.remove(&key);
                    let name = format!("cover:{}:{}", key.0, key.1);
                    let handle = ctx.load_texture(name, image, TextureOptions::LINEAR);
                    self.covers.insert(key, handle);
                }
                ImgMsg::Failed { key } => {
                    self.pending.remove(&key);
                    self.failed.insert(key, Instant::now());
                }
            }
        }
    }
    pub fn cover_path(&self, cover_id: &str, size: i32) -> PathBuf {
        self.paths.cover_dir.join(cover_file_name(cover_id, size))
    }
    pub fn cover(&mut self, ctx: &egui::Context, cover_id: &str, size: f32) -> Option<TextureId> {
        if cover_id.is_empty() { return None; }
        self.poll(ctx);
        let ppp = ctx.pixels_per_point().max(1.0);
        let display_px = ((size * ppp).round() as i32).clamp(16, 1024);
        let disk_size = canonical_cover_size(display_px);
        let key = (cover_id.to_string(), display_px);
        if let Some(tex) = self.covers.get(&key) { return Some(tex.id()); }
        if let Some(t) = self.failed.get(&key) { if t.elapsed() < Duration::from_secs(5) { return None; } }
        if self.pending.contains(&key) { return None; }
        let path = self.cover_path(cover_id, disk_size);
        let client = self.client.clone();
        let tx = self.tx.clone();
        let ctx2 = ctx.clone();
        let key2 = key.clone();
        let path2 = path.clone();
        let cid = cover_id.to_string();
        self.pending.insert(key.clone());
        std::thread::spawn(move || {
            let exists = std::fs::metadata(&path2).map(|m| m.len() > 0).unwrap_or(false);
            if !exists {
                if let Some(c) = client {
                    let _ = c.download_cover_file(&cid, disk_size, &path2);
                }
            }
            match std::fs::read(&path2).ok().and_then(|b| image::load_from_memory(&b).ok()) {
                Some(img) => {
                    let rgba = prepare_cover_texture(img, display_px);
                    let (w, h) = rgba.dimensions();
                    let image = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba.as_raw());
                    let _ = tx.send(ImgMsg::Loaded { key: key2, image });
                }
                None => { let _ = tx.send(ImgMsg::Failed { key: key2 }); }
            }
            ctx2.request_repaint();
        });
        None
    }

    /// Load a remote image URL (e.g. Deezer Radar covers) with a small disk cache.
    pub fn remote(&mut self, ctx: &egui::Context, url: &str, size: f32) -> Option<TextureId> {
        let url = url.trim();
        if url.is_empty() { return None; }
        self.poll(ctx);
        let ppp = ctx.pixels_per_point().max(1.0);
        let display_px = ((size * ppp).round() as i32).clamp(24, 1024);
        let key = (format!("url:{}", url), display_px);
        if let Some(tex) = self.covers.get(&key) { return Some(tex.id()); }
        if let Some(t) = self.failed.get(&key) { if t.elapsed() < Duration::from_secs(8) { return None; } }
        if self.pending.contains(&key) { return None; }
        let hash = format!("{:x}", md5::compute(url.as_bytes()));
        let dir = self.paths.cache_dir.join("remote");
        let path = dir.join(format!("{}.img", hash));
        let tx = self.tx.clone();
        let ctx2 = ctx.clone();
        let key2 = key.clone();
        let url_owned = url.to_string();
        self.pending.insert(key.clone());
        std::thread::spawn(move || {
            let exists = std::fs::metadata(&path).map(|m| m.len() > 0).unwrap_or(false);
            if !exists {
                let _ = std::fs::create_dir_all(&dir);
                if let Ok(client) = reqwest::blocking::Client::builder().timeout(Duration::from_secs(15)).build() {
                    if let Ok(resp) = client.get(&url_owned).send() {
                        if resp.status().is_success() {
                            if let Ok(bytes) = resp.bytes() {
                                let _ = std::fs::write(&path, &bytes);
                            }
                        }
                    }
                }
            }
            match std::fs::read(&path).ok().and_then(|b| image::load_from_memory(&b).ok()) {
                Some(img) => {
                    let rgba = prepare_cover_texture(img, display_px);
                    let (w, h) = rgba.dimensions();
                    let image = ColorImage::from_rgba_unmultiplied([w as usize, h as usize], rgba.as_raw());
                    let _ = tx.send(ImgMsg::Loaded { key: key2, image });
                }
                None => { let _ = tx.send(ImgMsg::Failed { key: key2 }); }
            }
            ctx2.request_repaint();
        });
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

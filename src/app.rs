use eframe::egui::{self, Color32, Pos2, Rect, Vec2};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::api::{fetch_lyrics_sync, load_play_history, save_play_history, SubsonicClient};
use crate::audio::{AudioEngine, AudioEvent};
use crate::config::{apply_secret, load_secrets, save_config, save_secrets};
use crate::i18n;
use crate::images::ImageCache;
use crate::model::*;
use crate::state::*;
use crate::theme;
use crate::{chrome, discover, overlays, pages_library, pages_special, widgets};
pub use crate::state::App;

fn now_secs() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_secs_f64()
}

fn make_id() -> String {
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    format!("{:x}", (n as u64) ^ ((std::process::id() as u64) << 32))
}

/// Helper to resolve a song's cover id without allocating a String.
fn cover_id_ref(song: &Song) -> &str {
    if !song.cover_art.is_empty() {
        &song.cover_art
    } else if !song.album_id.is_empty() {
        &song.album_id
    } else {
        &song.id
    }
}

#[derive(serde::Serialize)]
struct LibraryCacheRef<'a> {
    songs: &'a [Song],
    albums: &'a [Album],
}

fn smooth01(t: f32) -> f32 { let t = t.clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) }

/// Page transition timing: 0.2 s total split into a fast fade-out and fade-in.
const ROUTE_FADE_OUT_SECS: f32 = 0.10;
const ROUTE_FADE_IN_SECS: f32 = 0.10;

// Go-compatible downloads storage (downloads/downloads.json)

fn downloads_json_path(paths: &Paths) -> PathBuf {
    paths.downloads_dir.join("downloads.json")
}

fn ui_status_to_go(s: &str) -> &'static str {
    match s.trim().to_lowercase().as_str() {
        "waiting" | "queued" => "waiting",
        "downloading" | "active" => "downloading",
        "paused" => "paused",
        "completed" | "complete" | "done" => "completed",
        "failed" | "error" => "failed",
        "cancelled" | "canceled" => "cancelled",
        _ => "waiting",
    }
}

fn go_status_to_ui(s: &str) -> String {
    ui_status_to_go(s).to_string()
}

fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Nanos, true)
}

fn sanitize_component(s: &str) -> String {
    let mapped: String = s.chars().map(|r| {
        if r < ' ' || r == '\u{7f}' || r.is_control() { '_' }
        else { match r { '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_', _ => r } }
    }).collect();
    let mut t = mapped.split_whitespace().collect::<Vec<_>>().join(" ");
    while t.contains("..") { t = t.replace("..", "."); }
    let mut out = t.trim_matches(|c| c == ' ' || c == '.').to_string();
    if out.len() > 150 {
        let mut cut = 150;
        while cut > 0 && !out.is_char_boundary(cut) { cut -= 1; }
        out = out[..cut].to_string();
        out = out.trim_end_matches(|c| c == ' ' || c == '.').to_string();
    }
    out
}

fn fetch_lastfm_album_image(api_key: &str, song: &Song) -> String {
    let api_key = api_key.trim();
    let album = song.album.trim();
    if api_key.is_empty() || album.is_empty() {
        return String::new();
    }
    let artist = song
        .artists
        .iter()
        .find_map(|a| {
            let n = a.name.trim();
            if n.is_empty() { None } else { Some(n.to_string()) }
        })
        .or_else(|| {
            song.artist
                .split(';')
                .map(|s| s.trim())
                .find(|s| !s.is_empty())
                .map(|s| s.to_string())
        })
        .unwrap_or_default();
    if artist.is_empty() {
        return String::new();
    }
    let Ok(client) = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(8))
        .build()
    else {
        return String::new();
    };
    let Ok(resp) = client
        .get("https://ws.audioscrobbler.com/2.0/")
        .query(&[
            ("method", "album.getinfo"),
            ("api_key", api_key),
            ("artist", artist.as_str()),
            ("album", album),
            ("format", "json"),
        ])
        .send()
    else {
        return String::new();
    };
    if !resp.status().is_success() {
        return String::new();
    }
    let Ok(value) = resp.json::<serde_json::Value>() else {
        return String::new();
    };
    let Some(images) = value.pointer("/album/image").and_then(|v| v.as_array()) else {
        return String::new();
    };
    for img in images.iter().rev() {
        if let Some(url) = img.get("#text").and_then(|v| v.as_str()) {
            let url = url.trim();
            if !url.is_empty() {
                return url.to_string();
            }
        }
    }
    String::new()
}

fn go_download_filename(job: &DownloadJob, suffix: &str) -> String {
    let title0 = sanitize_component(&job.title);
    let title = if title0.is_empty() {
        let sid = sanitize_component(&job.song_id);
        if sid.is_empty() { sanitize_component(&job.id) } else { sid }
    } else { title0 };
    let title = if title.is_empty() { "track".to_string() } else { title };
    let artist = sanitize_component(&job.artist);
    let base = if !artist.is_empty() && !artist.eq_ignore_ascii_case(&title) {
        format!("{} - {}", artist, title)
    } else { title };
    let mut base = sanitize_component(&base);
    if base.is_empty() { base = "track".into(); }
    let ext = {
        let e = suffix.trim().trim_start_matches('.').to_lowercase();
        if e.is_empty() || e.len() > 8 || !e.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()) { "mp3".to_string() } else { e }
    };
    format!("{}.{}", base, ext)
}

fn read_downloads_file(paths: &Paths) -> Vec<serde_json::Value> {
    let Ok(raw) = std::fs::read(downloads_json_path(paths)) else { return Vec::new(); };
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&raw) else { return Vec::new(); };
    value.get("jobs").and_then(|v| v.as_array()).cloned().unwrap_or_default()
}

fn load_downloads_state(paths: &Paths) -> (Vec<DownloadJob>, HashMap<String, serde_json::Value>) {
    let mut download_raw: HashMap<String, serde_json::Value> = HashMap::new();
    let mut downloads: Vec<DownloadJob> = Vec::new();
    for job in read_downloads_file(paths) {
        let id = job.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let song_id0 = job.get("song_id").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let id = if id.is_empty() { song_id0.clone() } else { id };
        if id.is_empty() { continue; }
        let mut status = go_status_to_ui(job.get("status").and_then(|v| v.as_str()).unwrap_or("waiting"));
        if status == "downloading" { status = "waiting".into(); }
        let progress = job.get("progress").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let dj = DownloadJob {
            id: id.clone(),
            song_id: if song_id0.is_empty() { id.clone() } else { song_id0 },
            title: job.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            artist: job.get("artist").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            album: job.get("album").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            cover_art: job.get("cover_art").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            status,
            progress,
            error: job.get("error").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        };
        downloads.push(dj);
        download_raw.insert(id, job);
    }
    (downloads, download_raw)
}

fn radar_store_path_for(paths: &Paths, cfg: &Config) -> PathBuf {
    let server_id = cfg
        .servers
        .iter()
        .find(|s| s.id == cfg.current_server)
        .or_else(|| cfg.servers.first())
        .map(|s| {
            let id = s.id.trim();
            if id.is_empty() { "default".to_string() } else { id.to_string() }
        })
        .unwrap_or_else(|| "default".into());
    let mut h: u32 = 2166136261;
    for b in server_id.as_bytes() { h ^= *b as u32; h = h.wrapping_mul(16777619); }
    paths.data_dir.join(format!("radar-{:08x}.json", h))
}

fn load_radar_store_data(path: &std::path::Path) -> RadarStoreData {
    let mut data = RadarStoreData::default();
    let Ok(raw) = std::fs::read(path) else { return data; };
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&raw) else { return data; };
    if let Some(arr) = value.get("hidden").and_then(|v| v.as_array()) {
        for id in arr { if let Some(s) = id.as_str() { data.hidden.insert(s.to_string()); } }
    }
    if let Some(arr) = value.get("unfollowed").and_then(|v| v.as_array()) {
        for a in arr {
            let id = a.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let name = a.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
            if !id.is_empty() || !name.is_empty() { data.unfollowed.push(ArtistRef { id, name }); }
        }
    }
    if let Some(obj) = value.get("in_library").and_then(|v| v.as_object()) {
        for (k, v) in obj {
            if v.as_array().map(|a| !a.is_empty()).unwrap_or(false) || v.as_array().is_some() { data.in_library.insert(k.clone()); }
        }
    }
    let mut lacking_map: HashMap<String, i32> = HashMap::new();
    if let Some(obj) = value.get("lacking").and_then(|v| v.as_object()) {
        for (k, v) in obj {
            let n = v.as_i64().unwrap_or(0) as i32;
            if n > 0 { lacking_map.insert(k.clone(), n); }
        }
    }
    if let Some(arr) = value.get("releases").and_then(|v| v.as_array()) {
        for item in arr {
            let id = item.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let title = item.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let artist_name = item.pointer("/artist/name").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let artist_id = item.pointer("/artist/id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let released = item.get("released").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let kind = item.get("type").and_then(|v| v.as_str()).unwrap_or("album").to_string();
            let cover = item.get("cover").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let link = item.get("link").and_then(|v| v.as_str()).unwrap_or("").to_string();
            if id.is_empty() { continue; }
            if data.hidden.contains(&id) { continue; }
            let key = artist_name.trim().to_lowercase();
            if data.unfollowed.iter().any(|a| (!a.id.is_empty() && a.id == artist_id) || (!a.name.is_empty() && a.name.trim().to_lowercase() == key)) { continue; }
            let in_library = data.in_library.contains(&id);
            let lacking = lacking_map.get(&id).copied().unwrap_or(0);
            data.releases.push(RadarRelease { id, title, artist_name, artist_id, released, kind, cover, link, in_library, lacking });
        }
    }
    data.loaded = true;
    data
}

pub fn eq_gains_for(preset: &str, custom: &[f64]) -> [f64; 5] {
    let name = preset.trim().to_lowercase();
    let table: [(&str, [f64; 5]); 15] = [
        ("flat", [0.0, 0.0, 0.0, 0.0, 0.0]),
        ("bass boost", [10.0, 7.0, 0.0, -1.0, -2.0]),
        ("treble boost", [-2.0, -1.0, 0.0, 7.0, 10.0]),
        ("vocal", [-4.0, 0.0, 8.0, 6.0, 2.0]),
        ("rock", [8.0, 4.0, -2.0, 6.0, 8.0]),
        ("pop", [-2.0, 4.0, 8.0, 4.0, -2.0]),
        ("jazz", [6.0, 2.0, -2.0, 2.0, 6.0]),
        ("electronic", [10.0, 6.0, 0.0, 4.0, 8.0]),
        ("classical", [6.0, 2.0, 0.0, 2.0, 6.0]),
        ("hip-hop", [10.0, 8.0, 2.0, 0.0, 4.0]),
        ("r&b", [6.0, 10.0, 4.0, -2.0, 2.0]),
        ("acoustic", [4.0, 2.0, 0.0, 4.0, 4.0]),
        ("late night", [6.0, 4.0, 2.0, 0.0, -2.0]),
        ("loudness", [8.0, 4.0, -4.0, 4.0, 2.0]),
        ("small speakers", [10.0, 8.0, 4.0, 2.0, 4.0]),
    ];
    if name == "custom" {
        let mut out = [0.0f64; 5];
        for i in 0..5 {
            let v = custom.get(i).copied().unwrap_or(0.0);
            let v = if v.is_finite() { v.clamp(-12.0, 12.0) } else { 0.0 };
            out[i] = (v * 2.0).round() / 2.0;
        }
        return out;
    }
    for (n, gains) in table { if name == n { return gains; } }
    [0.0; 5]
}

fn radar_fold_name(s: &str) -> String {
    s.trim().to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")
}

const RADAR_MAX_WORKERS: usize = 4;
const RADAR_REQUEST_INTERVAL: Duration = Duration::from_millis(120);

#[derive(Clone)]
struct RadarRateLimiter {
    next: Arc<Mutex<Instant>>,
    gap: Duration,
}

impl RadarRateLimiter {
    fn new(gap: Duration) -> Self {
        Self { next: Arc::new(Mutex::new(Instant::now())), gap }
    }

    fn wait(&self) {
        let mut next = match self.next.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let now = Instant::now();
        if *next > now {
            std::thread::sleep(*next - now);
        }
        *next = Instant::now() + self.gap;
    }
}

fn radar_json_get(
    client: &reqwest::blocking::Client,
    limiter: &RadarRateLimiter,
    url: &str,
) -> Result<serde_json::Value, String> {
    let mut last_err = String::new();
    for attempt in 0..3u64 {
        limiter.wait();
        let parsed = (|| -> Result<serde_json::Value, String> {
            let resp = client
                .get(url)
                .header("Accept", "application/json")
                .send()
                .map_err(|e| e.to_string())?;
            let status = resp.status();
            let body = resp.text().map_err(|e| e.to_string())?;
            if !status.is_success() {
                return Err(format!("HTTP {}", status.as_u16()));
            }
            let value: serde_json::Value =
                serde_json::from_str(&body).map_err(|e| format!("decode: {}", e))?;
            if let Some(err) = value.get("error") {
                let msg = err
                    .get("message")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Deezer error");
                return Err(msg.to_string());
            }
            Ok(value)
        })();
        match parsed {
            Ok(value) => return Ok(value),
            Err(e) => {
                last_err = e;
                if attempt < 2 {
                    std::thread::sleep(Duration::from_millis(300 * (attempt + 1)));
                }
            }
        }
    }
    Err(last_err)
}

fn radar_release_date(released: &str) -> Option<chrono::NaiveDate> {
    chrono::NaiveDate::parse_from_str(released.get(..10)?, "%Y-%m-%d").ok()
}

fn fetch_radar_artist(
    client: &reqwest::blocking::Client,
    limiter: &RadarRateLimiter,
    key: &str,
    name: &str,
    hidden: &HashSet<String>,
    unf_ids: &HashSet<String>,
    cutoff: chrono::NaiveDate,
    today: chrono::NaiveDate,
) -> Result<Option<(String, Vec<RadarRelease>)>, String> {
    // Search the artist on Deezer. When several artists share the exact same
    // name, pick the one with the most fans (lowest id on ties) so repeated
    // refreshes resolve to the same discography instead of following whatever
    // order the search API returned that minute.
    let search_url = format!(
        "https://api.deezer.com/search/artist?q={}&limit=10",
        urlencode_query(name)
    );
    let search_json = radar_json_get(client, limiter, &search_url)?;
    let Some(data) = search_json.get("data").and_then(|v| v.as_array()) else {
        return Err("Deezer empty artist search".into());
    };
    let mut best_id: i64 = 0;
    let mut best_fans: i64 = -1;
    for hit in data {
        let hit_name = hit.get("name").and_then(|v| v.as_str()).unwrap_or("");
        if radar_fold_name(hit_name) != key {
            continue;
        }
        let Some(id) = hit.get("id").and_then(|v| v.as_i64()) else {
            continue;
        };
        let fans = hit.get("nb_fan").and_then(|v| v.as_i64()).unwrap_or(0);
        if fans > best_fans || (fans == best_fans && (best_id == 0 || id < best_id)) {
            best_fans = fans;
            best_id = id;
        }
    }
    if best_id == 0 {
        return Ok(None);
    }
    let aid = best_id.to_string();
    if unf_ids.contains(&aid) {
        return Ok(None);
    }
    let albums_url = format!("https://api.deezer.com/artist/{}/albums?limit=300", aid);
    let albums_json = radar_json_get(client, limiter, &albums_url)?;
    let Some(albums_data) = albums_json.get("data").and_then(|v| v.as_array()) else {
        return Err("Deezer empty discography".into());
    };
    let mut found: Vec<(String, RadarRelease)> = Vec::new();
    for al in albums_data {
        let rel = al
            .get("release_date")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let Some(date) = radar_release_date(&rel) else {
            continue;
        };
        if date < cutoff || date > today + chrono::Duration::days(1) {
            continue;
        }
        let id = al
            .get("id")
            .and_then(|v| v.as_i64())
            .map(|v| v.to_string())
            .unwrap_or_default();
        if id.is_empty() || hidden.contains(&id) {
            continue;
        }
        let title = al
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let kind = match al
            .get("record_type")
            .and_then(|v| v.as_str())
            .unwrap_or("album")
            .to_lowercase()
            .as_str()
        {
            "single" => "single",
            "ep" => "ep",
            "compile" => "compile",
            _ => "album",
        }
        .to_string();
        let cover = al
            .get("cover_medium")
            .or_else(|| al.get("cover_big"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let link = al
            .get("link")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        found.push((
            rel.clone(),
            RadarRelease {
                id,
                title,
                artist_name: name.to_string(),
                artist_id: aid.clone(),
                released: rel,
                kind,
                cover,
                link,
                in_library: false,
                lacking: 0,
            },
        ));
    }
    found.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then(a.1.title.to_lowercase().cmp(&b.1.title.to_lowercase()))
            .then(a.1.id.cmp(&b.1.id))
    });
    Ok(Some((aid, found.into_iter().map(|(_, rel)| rel).collect())))
}

fn fetch_radar_releases(
    songs: &[Song],
    albums: &[Album],
    records: &[PlayRecord],
    hidden: &HashSet<String>,
    unfollowed: &[ArtistRef],
    previous: &[RadarRelease],
) -> Result<(Vec<RadarRelease>, HashSet<String>), String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(15))
        .user_agent("Aurora/1.0")
        .build()
        .map_err(|e| e.to_string())?;
    // Follow artists by play count from the library and local history.
    let mut weights: HashMap<String, i32> = HashMap::new();
    let mut names: HashMap<String, String> = HashMap::new();
    for s in songs {
        let name = if !s.artist.trim().is_empty() { s.artist.trim().to_string() } else { continue; };
        let key = radar_fold_name(&name);
        if key.is_empty() { continue; }
        names.entry(key.clone()).or_insert(name);
        *weights.entry(key).or_insert(0) += s.play_count.max(0) + 1;
    }
    for r in records {
        let name = r.artist.trim();
        if name.is_empty() { continue; }
        let key = radar_fold_name(name);
        names.entry(key.clone()).or_insert_with(|| name.to_string());
        *weights.entry(key).or_insert(0) += 4;
    }
    let unf_ids: HashSet<String> = unfollowed.iter().filter(|a| !a.id.is_empty()).map(|a| a.id.clone()).collect();
    let unf_names: HashSet<String> = unfollowed.iter().filter(|a| !a.name.trim().is_empty()).map(|a| radar_fold_name(&a.name)).collect();
    let mut ordered: Vec<(String, i32)> = weights.into_iter().filter(|(k, _)| !unf_names.contains(k)).collect();
    ordered.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    ordered.truncate(60);
    let artists: Vec<(String, String)> = ordered
        .into_iter()
        .filter_map(|(key, _)| names.get(&key).cloned().map(|name| (key, name)))
        .collect();
    let today = chrono::Local::now().date_naive();
    let cutoff = today - chrono::Duration::days(30);
    let mut releases: Vec<RadarRelease> = Vec::new();
    let mut per_artist: HashMap<String, usize> = HashMap::new();

    if !artists.is_empty() {
        let workers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(2, RADAR_MAX_WORKERS)
            .min(artists.len());
        let limiter = RadarRateLimiter::new(RADAR_REQUEST_INTERVAL);
        let next_idx = AtomicUsize::new(0);
        type ArtistResult = Result<Option<(String, Vec<RadarRelease>)>, String>;
        let (result_tx, result_rx) = mpsc::channel::<(usize, ArtistResult)>();
        std::thread::scope(|scope| {
            for _ in 0..workers {
                let client = client.clone();
                let limiter = limiter.clone();
                let result_tx = result_tx.clone();
                let artists_ref = &artists;
                let next_idx = &next_idx;
                let hidden_ref = hidden;
                let unf_ids_ref = &unf_ids;
                scope.spawn(move || {
                    loop {
                        let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                        let Some((key, name)) = artists_ref.get(idx) else { break; };
                        let fetched = fetch_radar_artist(
                            &client,
                            &limiter,
                            key,
                            name,
                            hidden_ref,
                            unf_ids_ref,
                            cutoff,
                            today,
                        );
                        if result_tx.send((idx, fetched)).is_err() { break; }
                    }
                });
            }
        });
        drop(result_tx);
        let mut fetched: Vec<Option<ArtistResult>> =
            (0..artists.len()).map(|_| None).collect();
        for (idx, res) in result_rx {
            if let Some(slot) = fetched.get_mut(idx) {
                *slot = Some(res);
            }
        }
        let mut seen_ids: HashSet<String> = HashSet::new();
        let mut answered = 0usize;
        // Apply per-artist caps in the original deterministic artist order.
        // On a transient fetch error, keep that artist's previous releases so
        // one failed request does not change the list size between refreshes.
        for (idx, item) in fetched.into_iter().enumerate() {
            let (key, _) = &artists[idx];
            match item {
                Some(Ok(Some((aid, found)))) => {
                    answered += 1;
                    for rel in found {
                        if seen_ids.contains(&rel.id) { continue; }
                        let used = *per_artist.get(&aid).unwrap_or(&0);
                        if used >= 3 { break; }
                        seen_ids.insert(rel.id.clone());
                        per_artist.insert(aid.clone(), used + 1);
                        releases.push(rel);
                    }
                }
                Some(Ok(None)) => {
                    answered += 1;
                }
                _ => {
                    let mut prevs: Vec<&RadarRelease> = previous
                        .iter()
                        .filter(|r| {
                            radar_fold_name(&r.artist_name) == *key
                                && !hidden.contains(&r.id)
                                && (r.artist_id.is_empty() || !unf_ids.contains(&r.artist_id))
                                && radar_release_date(&r.released)
                                    .map(|d| d >= cutoff && d <= today + chrono::Duration::days(1))
                                    .unwrap_or(false)
                        })
                        .collect();
                    prevs.sort_by(|a, b| {
                        b.released
                            .cmp(&a.released)
                            .then(a.title.to_lowercase().cmp(&b.title.to_lowercase()))
                            .then(a.id.cmp(&b.id))
                    });
                    for rel in prevs {
                        if seen_ids.contains(&rel.id) { continue; }
                        let aid = if rel.artist_id.is_empty() {
                            key.clone()
                        } else {
                            rel.artist_id.clone()
                        };
                        let used = *per_artist.get(&aid).unwrap_or(&0);
                        if used >= 3 { break; }
                        seen_ids.insert(rel.id.clone());
                        per_artist.insert(aid, used + 1);
                        releases.push(rel.clone());
                    }
                }
            }
        }
        if answered == 0 {
            return Err(i18n::t("Deezer couldn't be reached").to_string());
        }
    }
    releases.sort_by(|a, b| {
        b.released
            .cmp(&a.released)
            .then(a.artist_name.to_lowercase().cmp(&b.artist_name.to_lowercase()))
            .then(a.title.cmp(&b.title))
            .then(a.id.cmp(&b.id))
    });
    // Match known album titles in the local library.
    let mut in_library: HashSet<String> = HashSet::new();
    let local_albums: Vec<(String, String)> = albums.iter().map(|a| (radar_fold_name(&a.name), radar_fold_name(&a.artist))).collect();
    let local_songs: Vec<(String, String)> = songs.iter().take(50000).map(|s| (radar_fold_name(&s.album), radar_fold_name(&s.artist))).collect();
    for r in &mut releases {
        let rt = radar_fold_name(&r.title);
        let ra = radar_fold_name(&r.artist_name);
        let matches = local_albums.iter().any(|(t, a)| *t == rt && (a.is_empty() || ra.is_empty() || a.contains(&ra) || ra.contains(a)))
            || local_songs.iter().any(|(t, a)| *t == rt && (a.contains(&ra) || ra.contains(a)));
        if matches { in_library.insert(r.id.clone()); r.in_library = true; }
    }
    Ok((releases, in_library))
}
fn urlencode_query(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

impl App {
    pub fn new(paths: Paths, cfg: Config) -> Self {
        crate::i18n::init(&cfg.language);
        let (tx, rx) = mpsc::channel();
        let images = ImageCache::new(paths.clone());
        let mut audio = AudioEngine::new();
        audio.set_volume(cfg.volume as f32);
        let pitch_algorithm = PitchAlgorithm::from_setting(&cfg.pitch_algorithm);
        audio.set_pitch(pitch_algorithm, 0);
        let narrow = cfg.window_width < 1000;
        let mut ui = UiState::new(!narrow);
        {
            use chrono::Datelike;
            let now = chrono::Local::now();
            ui.wrapped_ref_year = now.year();
            ui.wrapped_ref_month = now.month();
        }
        let mut app = Self {
            paths: paths.clone(), cfg, secrets: HashMap::new(), client: None, connected: false, connecting: false, connect_error: String::new(), note: String::new(), note_level: NoteLevel::Info, note_scope: NoteScope::General, logs: Vec::new(),
            route: Route::Home, section_route: "home".into(), history: vec![Route::Home], history_idx: 0,
            detail: DetailState::default(), home: HomeState::default(), home_seq: 0,
            library_albums: vec![], library_artists: vec![], library_songs: vec![], library_snapshot: None, library_rev: 0, ratings_rev: 0, sorted_library_cache: None, song_view_cache: HashMap::new(), starred: Starred2::default(),
            albums_loaded: false, songs_loaded: false, artists_loaded: false, favorites_loaded: false, favorites_refresh_at: None, favorites_refresh_active: None, favorites_refresh_next: 0, favorites_rev: 0, prefetch_started: false, prefetch_seq: 0,
            playlists: vec![], playlists_loaded: false, playlists_loading: false, playlists_error: String::new(),
            search: SearchState::default(), search_seq: 0,
            fav_overrides: HashMap::new(), album_fav_overrides: HashMap::new(), artist_fav_overrides: HashMap::new(), starred_song_ids: HashSet::new(), starred_album_ids: HashSet::new(), starred_artist_ids: HashSet::new(), ratings: HashMap::new(),
            queue: vec![], queue_pos: 0, shuffle: false, repeat: "off".into(), current_song: None, playing: false, track_loaded: false,
            position_ms: 0, duration_ms: 0, pitch_semitones: 0, pitch_algorithm, lyrics: LyricsState::default(), lyrics_loading_seq: 0, downloads: vec![], download_raw: HashMap::new(), download_cancel: HashMap::new(), mixes: vec![], mixes_ready: false, mixes_loading: false, mixes_nonce: 0, mixes_job_seq: 0,
            wrapped: WrappedState::default(), radar_releases: vec![], radar_loaded: false, radar_loading: false, radar_auto_requested: false, radar_error: String::new(), radar_in_library: HashSet::new(), radar_hidden: HashSet::new(), radar_unfollowed: Vec::new(), lyrics_server_testing: false, lyrics_server_check_ok: false, lyrics_server_check_error: String::new(), radar_track_lists: HashMap::new(), radar_track_loading: HashSet::new(), radar_track_errors: HashMap::new(), radar_store_seq: 0, startup_loaded: false, history_records: vec![], play_history_path: paths.data_dir.join("play-history.json"),
            images, audio, ui, tx, rx, connect_started: false, initial_connect_done: false, startup_time: Instant::now(), last_save: Instant::now(), config_dirty: false,
            cover_ready_seq: 0, pending_cover_size: CoverSize::Large, is_light: false, theme_synced: false,
            update_release: None, update_downloading: false, update_progress: 0, update_error: String::new(), update_quit_requested: false, tick_last: Instant::now(),
            listen_elapsed: 0.0, listen_last_tick: None, listen_song_id: String::new(), listen_recorded_index: None, listen_recorded_secs: 0, last_eq: [0.0; 5], last_audio_vol: 1.0, bg_tint_cache: HashMap::new(), bg_tint_pending: HashSet::new(), mpris: None, discord: None, last_discord_enabled: false, discord_art_key: String::new(), discord_art_url: String::new(), crossfade_next: false, splash: crate::splash::SplashState::default(),
        };
        app.last_audio_vol = app.cfg.volume as f32;
        app.ui.narrow = narrow;
        app.ui.sidebar_open = !narrow;
        app.ui.settings_pane = "servers".into();
        app.shuffle = app.cfg.shuffle;
        app.repeat = if app.cfg.repeat.is_empty() { "off".into() } else { app.cfg.repeat.clone() };
        if !app.cfg.last_queue.is_empty() {
            app.queue = app.cfg.last_queue.clone();
            let idx = app.cfg.last_track.max(0) as usize;
            let idx = idx.min(app.queue.len() - 1);
            app.queue_pos = idx as i32;
            if let Some(song) = app.queue.get(idx).cloned() {
                app.duration_ms = song.duration as i64 * 1000;
                app.current_song = Some(song);
            }
        }
        app.ui.eq_preset = app.cfg.eq_preset.clone();
        for (i, v) in app.cfg.eq_custom_bands.iter().take(5).enumerate() { app.ui.eq_faders[i] = ((v + 12.0) / 24.0).clamp(0.0, 1.0) as f32; }
        app.images.configure(paths.clone(), None);
        let eq0 = eq_gains_for(&app.cfg.eq_preset, &app.cfg.eq_custom_bands);
        app.audio.set_eq(eq0);
        app.last_eq = eq0;

        // Local state (secrets, listening history, downloads, radar, Wrapped)
        // is read and parsed on a worker so the first splash frames are never
        // blocked by disk I/O or aggregation work.
        let history_path = app.play_history_path.clone();
        let radar_path = app.radar_store_path();
        let wrapped_kind = app.ui.wrapped_kind.clone();
        let wrapped_year = app.ui.wrapped_ref_year;
        let wrapped_month = app.ui.wrapped_ref_month;
        let startup_paths = app.paths.clone();
        let startup_tx = app.tx.clone();
        let _ = std::thread::Builder::new()
            .name("aurora-startup".into())
            .spawn(move || {
                let secrets = load_secrets(&startup_paths);
                let history_records = load_play_history(&history_path);
                let (downloads, download_raw) = load_downloads_state(&startup_paths);
                let radar = load_radar_store_data(&radar_path);
                let wrapped = App::compute_wrapped(&history_records, &wrapped_kind, wrapped_year, wrapped_month);
                let _ = startup_tx.send(BackendMsg::StartupData {
                    secrets,
                    history_records,
                    downloads,
                    download_raw,
                    wrapped,
                    radar,
                });
            });
        // Registering with the session D-Bus can block when the bus is slow;
        // do it off the UI thread and adopt the server once it is ready.
        let mpris_tx = app.tx.clone();
        let _ = std::thread::Builder::new()
            .name("aurora-mpris".into())
            .spawn(move || {
                let server = crate::mpris::MprisServer::start();
                let _ = mpris_tx.send(BackendMsg::MprisStarted(server));
            });
        if crate::updater::supported() {
            let tx = app.tx.clone();
            std::thread::spawn(move || {
                if let Ok(Some(rel)) = crate::updater::check_latest(env!("CARGO_PKG_VERSION")) {
                    let _ = tx.send(BackendMsg::UpdateAvailable(rel));
                }
            });
        }
        app
    }

    pub fn start_update_download(&mut self) {
        if self.update_downloading {
            return;
        }
        let Some(rel) = self.update_release.clone() else { return; };
        self.update_downloading = true;
        self.update_progress = 0;
        self.update_error.clear();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let mut last_pct = -1;
            let res = crate::updater::install(&rel, |done, total| {
                let pct = if total > 0 {
                    let mut p = ((done as i64 * 100) / total) as i32;
                    if done as i64 >= total { p = 100; } else if p > 99 { p = 99; }
                    p
                } else { 0 };
                if pct != last_pct {
                    last_pct = pct;
                    let _ = tx.send(BackendMsg::UpdateProgress { percent: pct });
                }
            });
            match res {
                Ok(()) => { let _ = tx.send(BackendMsg::UpdateInstalled); }
                Err(e) => { let _ = tx.send(BackendMsg::UpdateFailed(e)); }
            }
        });
    }

    pub fn close_update_modal(&mut self) {
        if !self.update_downloading {
            self.ui.update_modal_open = false;
            self.update_error.clear();
        }
    }

    fn make_client(&self, server: &Server) -> SubsonicClient {
        let mut srv = server.clone();
        if let Some(sec) = self.secrets.get(&srv.id) { apply_secret(&mut srv, sec); }
        SubsonicClient::new(srv, Some(self.paths.cache_dir.join("api")))
    }

    pub fn persist_config(&mut self) {
        self.config_dirty = true;
        self.flush_config();
    }
    pub fn flush_config(&mut self) {
        if !self.config_dirty { return; }
        let _ = save_config(&self.paths, &self.cfg);
        let _ = save_secrets(&self.paths, &self.secrets);
        self.last_save = Instant::now();
        self.config_dirty = false;
    }

    pub fn current_server_settings(&self) -> Option<Server> {
        self.current_server()
    }

    fn start_connect(&mut self, server: Server) {
        let client = Arc::new(self.make_client(&server));
        self.client = Some(client.clone());
        self.images.configure(self.paths.clone(), Some(client.clone()));
        self.connected = false; self.connecting = true; self.connect_error.clear(); self.set_note(String::new());
        let tx = self.tx.clone();
        let sid = server.id.clone();
        std::thread::spawn(move || {
            let res = client.ping();
            let _ = tx.send(BackendMsg::PingDone { server_id: sid, result: res });
        });
    }

    /// Returns a page slice of the library sorted by `sort`, caching the sorted
    /// copy so repaints while sorted do not re-sort the entire library.
    pub fn sorted_library_page(&mut self, sort: SongSort, start: usize, end: usize) -> Vec<Song> {
        let cache_valid = self.sorted_library_cache.as_ref().is_some_and(|cache| {
            cache.sort == sort
                && cache.library_rev == self.library_rev
                && cache.ratings_rev == self.ratings_rev
        });
        if !cache_valid {
            let mut songs = self.library_songs.clone();
            pages_library::sort_songs(&mut songs, sort, &self.ratings);
            self.sorted_library_cache = Some(SortedLibraryCache {
                sort,
                library_rev: self.library_rev,
                ratings_rev: self.ratings_rev,
                songs,
            });
        }
        let cache = self.sorted_library_cache.as_ref().unwrap();
        let len = cache.songs.len();
        let end = end.min(len);
        let start = start.min(end);
        cache.songs[start..end].to_vec()
    }

    fn song_slice_signature(songs: &[Song]) -> u64 {
        let mut hash: u64 = 1469598103934665603;
        let mix = |hash: &mut u64, bytes: &[u8]| {
            for b in bytes {
                *hash ^= *b as u64;
                *hash = hash.wrapping_mul(1099511628211);
            }
        };
        mix(&mut hash, &(songs.len() as u64).to_le_bytes());
        for song in songs {
            mix(&mut hash, song.id.as_bytes());
            mix(&mut hash, &[0]);
            mix(&mut hash, song.title.as_bytes());
            mix(&mut hash, &[0]);
            mix(&mut hash, song.artist.as_bytes());
            mix(&mut hash, &song.duration.to_le_bytes());
            mix(&mut hash, &song.user_rating.to_le_bytes());
        }
        hash
    }

    /// Returns a cached sorted copy for song tables (used for large tables so
    /// repaints do not re-sort the same slice every frame).
    pub fn sorted_songs_view(&mut self, key: &str, sort: SongSort, songs: &[Song]) -> Arc<Vec<Song>> {
        let signature = Self::song_slice_signature(songs);
        let valid = self.song_view_cache.get(key).is_some_and(|cache| {
            cache.sort == sort
                && cache.ratings_rev == self.ratings_rev
                && cache.signature == signature
        });
        if !valid {
            let mut sorted = songs.to_vec();
            pages_library::sort_songs(&mut sorted, sort, &self.ratings);
            self.song_view_cache.insert(
                key.to_string(),
                SortedSongsViewCache {
                    sort,
                    ratings_rev: self.ratings_rev,
                    signature,
                    songs: Arc::new(sorted),
                },
            );
        }
        self.song_view_cache.get(key).unwrap().songs.clone()
    }

    pub fn refresh_home(&mut self) {
        if self.cfg.offline_mode { return; }
        if let Some(client) = self.client.clone() {
            client.clear_api_cache();
        }
        self.set_note_info_scoped(i18n::t("Refreshing server..."), NoteScope::Servers);
        self.load_home();
        self.start_prefetch_preserving_favorites();
    }

    pub fn load_home(&mut self) {
        let Some(client) = self.client.clone() else { return; };
        self.home_seq += 1;
        let seq = self.home_seq;
        self.home.loading = true; self.home.error.clear();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let newest = client.get_album_list2("newest", 12, 0);
            let recent = client.get_album_list2("recent", 8, 0);
            let frequent = client.get_album_list2("frequent", 8, 0);
            let random = client.get_album_list2("random", 12, 0);
            let error = newest.as_ref().err().cloned();
            let _ = tx.send(BackendMsg::HomeLoaded {
                seq, newest: newest.unwrap_or_default(), recent: recent.unwrap_or_default(), frequent: frequent.unwrap_or_default(), random: random.unwrap_or_default(), error,
            });
        });
    }

    pub fn load_playlists(&mut self) {
        let Some(client) = self.client.clone() else { return; };
        if self.playlists_loading { return; }
        self.playlists_loading = true; self.playlists_error.clear();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let res = client.get_playlists();
            let _ = tx.send(BackendMsg::PlaylistsLoaded(res));
        });
    }

    fn library_cache_path(&self, server: &Server) -> PathBuf {
        let key = format!(
            "{}\0{}\0{}",
            server.id.trim(),
            server.base_url(),
            server.username.trim()
        );
        let hash = md5::compute(key.as_bytes());
        self.paths
            .data_dir
            .join(format!("library-{:x}.json", hash))
    }

    fn save_library_cache(&self, snapshot: Arc<LibrarySnapshot>) {
        let Some(server) = self.current_server() else { return; };
        let path = self.library_cache_path(&server);
        let _ = std::thread::Builder::new()
            .name("aurora-library-cache".into())
            .spawn(move || {
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let cache = LibraryCacheRef { songs: &snapshot.songs, albums: &snapshot.albums };
                let Ok(bytes) = serde_json::to_vec(&cache) else { return; };
                let tmp = path.with_extension("json.tmp");
                if std::fs::write(&tmp, &bytes).is_ok() {
                    let _ = std::fs::rename(&tmp, &path);
                }
            });
    }

    pub fn start_prefetch(&mut self) {
        self.start_prefetch_impl(false);
    }
    fn start_prefetch_preserving_favorites(&mut self) {
        // A home refresh should not blank the Favorites shelves while the new
        // favorite list is still loading; keep the old list until it arrives.
        self.start_prefetch_impl(true);
    }
    fn start_prefetch_impl(&mut self, preserve_favorites: bool) {
        let Some(client) = self.client.clone() else { return; };
        let server = client.server().clone();
        self.prefetch_seq += 1;
        let seq = self.prefetch_seq;
        self.prefetch_started = true;
        self.albums_loaded = false; self.songs_loaded = false; self.artists_loaded = false;
        if !preserve_favorites {
            self.favorites_loaded = false;
            self.starred = Starred2::default();
            self.starred_song_ids.clear();
            self.starred_album_ids.clear();
            self.starred_artist_ids.clear();
        }
        self.library_albums.clear(); self.library_artists.clear(); self.library_songs.clear();
        self.cancel_favorites_refresh();
        self.library_snapshot = None;
        self.mixes_ready = false; self.mixes_loading = true; self.mixes.clear();
        self.mixes_job_seq = self.mixes_job_seq.wrapping_add(1);
        self.library_rev = self.library_rev.wrapping_add(1);

        let cache_path = self.library_cache_path(&server);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            // Reuse the persisted library snapshot across restarts: the cached
            // songs/albums are read and parsed off the UI thread, then sent to
            // the UI immediately while the background sync only checks newly
            // added albums for genuinely new tracks.
            let mut incremental = false;
            let mut known_album_counts: HashMap<String, i32> = HashMap::new();
            let mut known_song_ids: HashSet<String> = HashSet::new();
            let mut snapshot_songs: Vec<Song> = Vec::new();
            let mut snapshot_albums: Vec<Album> = Vec::new();
            if let Ok(bytes) = std::fs::read(&cache_path) {
                if let Ok(cache) = serde_json::from_slice::<LibraryCache>(&bytes) {
                    let LibraryCache { songs, albums } = cache;
                    if !songs.is_empty() {
                        incremental = true;
                        known_album_counts = albums
                            .iter()
                            .filter(|a| !a.id.is_empty())
                            .map(|a| (a.id.clone(), a.song_count))
                            .collect();
                        known_song_ids = songs
                            .iter()
                            .filter(|s| !s.id.is_empty())
                            .map(|s| s.id.clone())
                            .collect();
                        // Clone here on the worker: one copy streams to the UI,
                        // one stays in the immutable snapshot for mix generation
                        // and cache serialization.
                        let _ = tx.send(BackendMsg::LibraryCacheLoaded {
                            seq,
                            songs: songs.clone(),
                            albums: albums.clone(),
                        });
                        snapshot_songs = songs;
                        snapshot_albums = albums;
                    }
                }
            }
            if let Ok(starred) = client.get_starred2() { let _ = tx.send(BackendMsg::StarredLoaded(starred)); } else { let _ = tx.send(BackendMsg::StarredLoaded(Starred2::default())); }
            if let Ok(artists) = client.get_artists() { let _ = tx.send(BackendMsg::ArtistsLoaded(artists)); }
            if let Ok(playlists) = client.get_playlists() { let _ = tx.send(BackendMsg::PlaylistsLoaded(Ok(playlists))); }
            if incremental {
                let mut known_albums = known_album_counts;
                let mut known_songs = known_song_ids;
                let mut new_songs: Vec<Song> = Vec::new();
                let mut updated_albums: Vec<Album> = Vec::new();
                let mut offset = 0;
                loop {
                    let albums = match client.get_album_list2_fresh("newest", 500, offset) {
                        Ok(v) if !v.is_empty() => v,
                        _ => break,
                    };
                    let n = albums.len();
                    let mut found_change = false;
                    for album in albums {
                        let cached_count = known_albums.get(&album.id).copied();
                        if cached_count == Some(album.song_count) && !album.id.is_empty() {
                            continue;
                        }
                        found_change = true;
                        if let Ok(aw) = client.get_album_fresh(&album.id) {
                            let mut meta = aw.album;
                            if meta.id.is_empty() {
                                meta = album;
                            }
                            known_albums.insert(meta.id.clone(), meta.song_count);
                            for song in aw.songs {
                                if song.id.is_empty() || known_songs.insert(song.id.clone()) {
                                    new_songs.push(song);
                                }
                            }
                            updated_albums.push(meta);
                        }
                    }
                    if n < 500 || !found_change {
                        break;
                    }
                    offset += 500;
                }
                if !new_songs.is_empty() || !updated_albums.is_empty() {
                    // Mirror the same delta merge the UI will perform so the
                    // worker-built snapshot matches library_songs/library_albums.
                    for album in &updated_albums {
                        if !album.id.is_empty() {
                            if let Some(existing) = snapshot_albums.iter_mut().find(|a| a.id == album.id) {
                                *existing = album.clone();
                                continue;
                            }
                        }
                        snapshot_albums.push(album.clone());
                    }
                    let mut known: HashSet<String> = snapshot_songs.iter().map(|s| s.id.clone()).filter(|id| !id.is_empty()).collect();
                    for song in &new_songs {
                        if song.id.is_empty() || known.insert(song.id.clone()) {
                            snapshot_songs.push(song.clone());
                        }
                    }
                    let _ = tx.send(BackendMsg::LibraryDelta {
                        songs: new_songs,
                        albums: updated_albums,
                    });
                }
                let _ = tx.send(BackendMsg::PrefetchAlbumsDone);
                let snapshot = Arc::new(LibrarySnapshot { songs: snapshot_songs, albums: snapshot_albums });
                let _ = tx.send(BackendMsg::PrefetchSongsDone { complete: true, snapshot });
            } else {
                let mut albums_complete = true;
                let mut offset = 0;
                loop {
                    match client.get_album_list2("alphabeticalByName", 500, offset) {
                        Ok(mut albums) => {
                            let n = albums.len();
                            snapshot_albums.extend(albums.iter().cloned());
                            let _ = tx.send(BackendMsg::AlbumsPage(std::mem::take(&mut albums)));
                            if n < 500 { break; }
                            offset += 500;
                        }
                        Err(_) => { albums_complete = false; break; }
                    }
                }
                let _ = tx.send(BackendMsg::PrefetchAlbumsDone);
                let mut songs_complete = true;
                let mut offset = 0;
                loop {
                    match client.search3_offset("", 0, 0, 500, 0, 0, offset) {
                        Ok(mut res) => {
                            let n = res.songs.len();
                            snapshot_songs.extend(res.songs.iter().cloned());
                            let _ = tx.send(BackendMsg::SongsPage(std::mem::take(&mut res.songs)));
                            if n < 500 { break; }
                            offset += 500;
                        }
                        Err(_) => { songs_complete = false; break; }
                    }
                }
                let snapshot = Arc::new(LibrarySnapshot { songs: snapshot_songs, albums: snapshot_albums });
                let _ = tx.send(BackendMsg::PrefetchSongsDone {
                    complete: albums_complete && songs_complete,
                    snapshot,
                });
            }
        });
    }

    pub fn start_search(&mut self, query: &str) {
        let q = query.trim().to_string();
        self.ui.search_query = q.clone();
        self.search.query = q.clone();
        self.select_route(Route::Search);
        self.search_seq += 1;
        let seq = self.search_seq;
        if q.is_empty() { self.search.result = SearchResult3::default(); self.search.loading = false; self.search.loaded = false; return; }
        let Some(client) = self.client.clone() else { self.search.error = "not connected".into(); return; };
        self.search.loading = true; self.search.loaded = false; self.search.error.clear();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let res = client.search3(&q, 10, 20, 50);
            let _ = tx.send(BackendMsg::SearchDone { seq, query: q, result: res });
        });
    }

    fn load_detail(&mut self, kind: DetailKind, id: String) {
        self.detail = DetailState { kind: Some(kind.clone()), id: id.clone(), loading: true, ..Default::default() };
        let Some(client) = self.client.clone() else { return; };
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            match kind {
                DetailKind::Album => { let res = client.get_album(&id); let _ = tx.send(BackendMsg::DetailAlbum { id, result: res }); }
                DetailKind::Artist => { let res = client.get_artist(&id); let _ = tx.send(BackendMsg::DetailArtist { id, result: res }); }
                DetailKind::Playlist => { let res = client.get_playlist(&id); let _ = tx.send(BackendMsg::DetailPlaylist { id, result: res }); }
            }
        });
    }
    pub fn open_album(&mut self, album: Album) {
        let id = album.id.clone();
        if id.is_empty() { return; }
        self.select_route(Route::Detail(DetailKind::Album, id));
    }
    pub fn open_album_by_id(&mut self, id: &str) {
        self.open_album(Album { id: id.to_string(), ..Default::default() });
    }
    pub fn open_song_album(&mut self, song: &Song) {
        if !song.album_id.is_empty() { self.open_album_by_id(&song.album_id); }
        else if !song.artist_id.is_empty() { self.open_artist_by_id(&song.artist_id); }
    }
    pub fn open_album_for_song(&mut self, song: &Song) {
        if !song.album_id.is_empty() {
            self.open_album_by_id(&song.album_id);
            return;
        }
        let album_name = song.album.trim();
        if album_name.is_empty() {
            return;
        }
        let fold = |s: &str| s.trim().to_lowercase();
        let target = fold(album_name);
        let artist = fold(&song.artist);
        let album = self
            .library_albums
            .iter()
            .find(|a| {
                fold(&a.name) == target
                    && (artist.is_empty()
                        || fold(&a.artist).contains(&artist)
                        || artist.contains(&fold(&a.artist)))
            })
            .or_else(|| {
                self.library_albums
                    .iter()
                    .find(|a| fold(&a.name) == target)
            })
            .cloned();
        if let Some(album) = album {
            self.open_album(album);
        }
    }
    pub fn open_playlist_rename(&mut self, id: &str, name: &str) { self.ui.menu = Some(MenuTarget::RenamePlaylist(id.to_string(), name.to_string())); }
    pub fn open_playlist_delete(&mut self, id: &str, name: &str) { self.ui.menu = Some(MenuTarget::DeletePlaylist(id.to_string(), name.to_string())); }
    pub fn open_track_menu(&mut self, song: &Song, pos: Pos2) { self.ui.menu = Some(MenuTarget::Track(song.clone())); self.ui.menu_pos = pos; }
    pub fn open_album_menu(&mut self, album: &Album, pos: Pos2) { self.ui.menu = Some(MenuTarget::Album(album.clone())); self.ui.menu_pos = pos; }
    pub fn open_artist_menu(&mut self, artist: &Artist, pos: Pos2) { self.ui.menu = Some(MenuTarget::Artist(artist.clone())); self.ui.menu_pos = pos; }
    pub fn open_artist(&mut self, artist: Artist) {
        let mut id = artist.id.clone();
        if id.is_empty() { id = self.find_artist_id(&artist.name); }
        if id.is_empty() { return; }
        self.select_route(Route::Detail(DetailKind::Artist, id));
    }
    pub fn open_artist_by_id(&mut self, id: &str) {
        self.open_artist(Artist { id: id.to_string(), ..Default::default() });
    }
    pub fn open_playlist(&mut self, id: String) {
        if id.is_empty() { return; }
        self.select_route(Route::Detail(DetailKind::Playlist, id));
    }

    fn enter_route(&mut self, route: &Route) {
        self.section_route = route.section().to_string();
        self.ui.page_route = route.clone();
        match route {
            Route::Home => {
                if !self.home.loaded || !self.home.error.is_empty() {
                    self.load_home();
                }
            }
            Route::Radar => { self.maybe_auto_refresh_radar(); }
            Route::Wrapped => { self.recompute_wrapped(); }
            Route::Detail(kind, id) => { self.load_detail(kind.clone(), id.clone()); }
            _ => {}
        }
    }
    fn commit_route_change(&mut self, target: Route, history_target: Option<usize>) {
        if let Some(idx) = history_target {
            if idx >= self.history.len() { return; }
            self.history_idx = idx;
            self.route = self.history[idx].clone();
        } else {
            if self.route == target { return; }
            if self.history_idx + 1 < self.history.len() {
                self.history.truncate(self.history_idx + 1);
            }
            self.history.push(target);
            self.history_idx = self.history.len().saturating_sub(1);
            self.route = self.history[self.history_idx].clone();
        }
        let route = self.route.clone();
        self.enter_route(&route);
    }
    fn route_fade_alpha_at(fade: &crate::state::RouteFade, now: Instant) -> f32 {
        let elapsed = now.saturating_duration_since(fade.start).as_secs_f32();
        match fade.phase {
            crate::state::RouteFadePhase::Out => {
                let t = (elapsed / ROUTE_FADE_OUT_SECS).clamp(0.0, 1.0);
                let e = t * t * (3.0 - 2.0 * t);
                fade.from_alpha * (1.0 - e)
            }
            crate::state::RouteFadePhase::In => {
                let t = (elapsed / ROUTE_FADE_IN_SECS).clamp(0.0, 1.0);
                let e = t * t * (3.0 - 2.0 * t);
                fade.from_alpha + (1.0 - fade.from_alpha) * e
            }
        }
    }
    fn begin_route_transition(&mut self, target: Route, history_target: Option<usize>) {
        let now = Instant::now();
        let active = self.ui.route_fade.clone();
        if history_target.is_none() && target == self.route {
            if let Some(fade) = active.clone() {
                if fade.phase == crate::state::RouteFadePhase::Out {
                    // Navigating back to the page that is currently fading out:
                    // cancel the switch and fade it back in.
                    let alpha = Self::route_fade_alpha_at(&fade, now);
                    self.ui.route_fade = Some(crate::state::RouteFade {
                        target: self.route.clone(),
                        phase: crate::state::RouteFadePhase::In,
                        start: now,
                        from_alpha: alpha,
                        history_target: None,
                    });
                }
            }
            return;
        }
        if crate::splash::motion_reduced(&self.cfg.motion) {
            self.ui.route_fade = None;
            self.commit_route_change(target, history_target);
            return;
        }
        let from_alpha = active
            .as_ref()
            .map(|fade| Self::route_fade_alpha_at(fade, now))
            .unwrap_or(1.0);
        self.ui.route_fade = Some(crate::state::RouteFade {
            target,
            phase: crate::state::RouteFadePhase::Out,
            start: now,
            from_alpha,
            history_target,
        });
    }
    pub fn select_route(&mut self, route: Route) {
        self.begin_route_transition(route, None);
    }
    pub fn go_history(&mut self, delta: i32) {
        let target = self.history_idx as i32 + delta;
        if target < 0 || target as usize >= self.history.len() { return; }
        let new_idx = target as usize;
        if new_idx == self.history_idx { return; }
        let route = self.history[new_idx].clone();
        self.begin_route_transition(route, Some(new_idx));
    }
    pub fn back(&mut self) { self.go_history(-1); }
    pub fn forward(&mut self) { self.go_history(1); }
    pub fn go_back(&mut self) { self.go_history(-1); }
    pub fn go_forward(&mut self) { self.go_history(1); }
    pub fn can_go_back(&self) -> bool { self.history_idx > 0 }
    pub fn can_go_forward(&self) -> bool { self.history_idx + 1 < self.history.len() }
    pub fn play_album_shuffle(&mut self, id: &str) {
        let Some(client) = self.client.clone() else { return; };
        let id = id.to_string(); let tx = self.tx.clone();
        std::thread::spawn(move || { let res = client.get_album(&id); let _ = tx.send(BackendMsg::PlayAlbumLoaded { id, result: res, shuffle: true }); });
    }
    pub fn open_settings(&mut self) { self.select_route(Route::Settings); }
    pub fn close_now_playing(&mut self) { self.ui.now_playing_open = false; }
    pub fn toggle_now_playing(&mut self) {
        if self.ui.now_playing_open { self.ui.now_playing_open = false; return; }
        if self.current_song.is_none() { return; }
        self.ui.now_playing_open = true;
        self.ensure_lyrics();
    }
    pub fn toggle_lyrics(&mut self) {
        self.ui.lyrics_open = !self.ui.lyrics_open;
        if self.ui.lyrics_open { self.ui.queue_open = false; self.ensure_lyrics(); }
    }
    pub fn toggle_queue(&mut self) {
        self.ui.queue_open = !self.ui.queue_open;
        if self.ui.queue_open { self.ui.lyrics_open = false; }
    }
    pub fn toggle_tuner(&mut self) { self.ui.tuner_open = !self.ui.tuner_open; if self.ui.tuner_open { self.ui.menu = Some(MenuTarget::Tuner); } else if matches!(self.ui.menu, Some(MenuTarget::Tuner)) { self.ui.menu = None; } }
    pub fn set_pitch(&mut self, semitones: i32) {
        self.pitch_semitones = semitones.clamp(-6, 6);
        self.ui.tune_pitch_semitones = self.pitch_semitones;
        self.audio.set_pitch(self.pitch_algorithm, self.pitch_semitones);
    }
    pub fn set_pitch_algorithm(&mut self, algorithm: PitchAlgorithm) {
        if self.pitch_algorithm == algorithm {
            return;
        }
        self.pitch_algorithm = algorithm;
        self.cfg.pitch_algorithm = algorithm.as_setting().to_string();
        self.audio.set_pitch(algorithm, self.pitch_semitones);
        self.persist_config();
    }

    pub fn play_list(&mut self, songs: &[Song], start: usize, shuffle: bool) {
        if songs.is_empty() { return; }
        let mut list = songs.to_vec();
        if shuffle {
            let first = start.min(list.len() - 1);
            let mut rest: Vec<Song> = list.iter().enumerate().filter(|(i, _)| *i != first).map(|(_, s)| s.clone()).collect();
            // deterministic-ish shuffle by id hash
            rest.sort_by_key(|s| { let mut h: u32 = 2166136261; for b in s.id.bytes() { h ^= b as u32; h = h.wrapping_mul(16777619); } h });
            let first_song = list[first].clone();
            list.clear(); list.push(first_song); list.extend(rest);
            self.queue = list; self.queue_pos = 0; self.shuffle = true;
        } else {
            self.queue = list; self.queue_pos = start.min(self.queue.len() - 1) as i32;
        }
        self.play_current();
    }
    pub fn play_album_id(&mut self, id: &str) {
        let Some(client) = self.client.clone() else { return; };
        let id = id.to_string();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let res = client.get_album(&id);
            let _ = tx.send(BackendMsg::PlayAlbumLoaded { id, result: res, shuffle: false });
        });
    }
    pub fn play_album(&mut self, album: &Album) {
        // If songs are already in library, filter them for instant playback.
        let songs: Vec<Song> = self.library_songs.iter().filter(|s| s.album_id == album.id).cloned().collect();
        if !songs.is_empty() { self.play_list(&songs, 0, false); } else { self.play_album_id(&album.id); }
    }
    fn song_matches_artist(song: &Song, artist: &Artist) -> bool {
        let id = artist.id.trim();
        if !id.is_empty()
            && (song.artist_id.trim() == id
                || song.artists.iter().any(|a| a.id.trim() == id))
        {
            return true;
        }
        let name = artist.name.trim();
        if name.is_empty() {
            return false;
        }
        song.artist.trim().eq_ignore_ascii_case(name)
            || song.artists.iter().any(|a| a.name.trim().eq_ignore_ascii_case(name))
            || song
                .artist
                .split(';')
                .any(|part| part.trim().eq_ignore_ascii_case(name))
    }
    pub fn artist_songs(&self, artist: &Artist) -> Vec<Song> {
        self.library_songs
            .iter()
            .filter(|s| Self::song_matches_artist(s, artist))
            .cloned()
            .collect()
    }
    pub fn play_artist(&mut self, artist: &Artist) {
        let songs = self.artist_songs(artist);
        if !songs.is_empty() { self.play_list(&songs, 0, false); return; }
        let Some(client) = self.client.clone() else { return; };
        let name = artist.name.clone(); let tx = self.tx.clone();
        std::thread::spawn(move || {
            let res = client.search3(&name, 0, 0, 50).map(|r| r.songs);
            let _ = tx.send(BackendMsg::PlayArtistLoaded { name, result: res });
        });
    }
    pub fn queue_play_at(&mut self, idx: i32) {
        if idx < 0 || idx as usize >= self.queue.len() { return; }
        self.queue_pos = idx;
        self.play_current();
    }
    pub fn play_song_now(&mut self, song: &Song) { self.play_list(&[song.clone()], 0, false); }
    pub fn play_next(&mut self, song: &Song) { self.play_next_song(song); }
    pub fn play_next_song(&mut self, song: &Song) {
        let pos = (self.queue_pos + 1).clamp(0, self.queue.len() as i32) as usize;
        self.queue.insert(pos, song.clone());
    }
    pub fn add_to_queue(&mut self, song: &Song) { self.queue.push(song.clone()); }
    pub fn play_current(&mut self) {
        let Some(song) = self.queue.get(self.queue_pos.max(0) as usize).cloned() else { return; };
        self.finalize_listen_session(true);
        self.current_song = Some(song.clone());
        self.pitch_semitones = 0;
        self.ui.tune_pitch_semitones = 0;
        // The audio engine resets the incoming player to 1.0; don't send a
        // global rate change here because during a crossfade the outgoing
        // player must keep its current pitch until it has faded out.
        self.begin_listen_session(&song);
        self.playing = true; self.track_loaded = false; self.position_ms = 0;
        self.duration_ms = song.duration as i64 * 1000;
        self.reset_lyrics_state();
        self.cfg.last_queue = self.queue.clone();
        self.cfg.last_track = self.queue_pos;
        self.config_dirty = true;
        if self.ui.lyrics_open || self.ui.now_playing_open { self.ensure_lyrics(); }
        let ext = if song.suffix.is_empty() { "mp3".to_string() } else { song.suffix.clone() };
        let local = self.downloaded_path_for_song(&song.id);
        let local_opt = local.or_else(|| {
            let old = self.paths.downloads_dir.join(format!("{}.{}", song.id, ext));
            if old.exists() { Some(old) } else { None }
        }).filter(|p| {
            let e = p.extension().and_then(|v| v.to_str()).unwrap_or("").to_ascii_lowercase();
            SubsonicClient::codec_native_playable(&e) || (e.is_empty() && SubsonicClient::codec_native_playable(&song.suffix))
        });
        let keep_old = self.crossfade_next;
        self.crossfade_next = false;
        let fade_in_ms = if keep_old { (self.cfg.crossfade_sec.max(0) as u32) * 1000 } else { self.cfg.fade_ms.max(0) as u32 };
        if !song.preview_url.trim().is_empty() {
            self.audio.play_url_with_fade(song.preview_url.clone(), vec![], None, self.duration_ms, fade_in_ms, keep_old);
        } else if let Some(path) = local_opt {
            self.audio.play_url_with_fade(String::new(), vec![], Some(path), self.duration_ms, fade_in_ms, keep_old);
        } else if self.cfg.offline_mode {
            self.set_note_error(i18n::t("Offline mode: song is not downloaded"));
            self.playing = false;
            self.audio.stop();
        } else if let Some(client) = &self.client {
            let stream_bitrate = stream_quality_bitrate(&self.cfg.stream_quality);
            match client.stream_url_for_suffix(&song.id, &song.suffix, &self.cfg.stream_quality, stream_bitrate) {
                Ok(url) => {
                    let headers: Vec<(String, String)> = client.server().headers.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                    self.audio.play_url_with_fade(url, headers, None, self.duration_ms, fade_in_ms, keep_old);
                }
                Err(e) => { self.set_note_error(i18n::tf("Playback error: {}", &[&e])); self.playing = false; }
            }
        } else { self.playing = false; }
        self.apply_audio_volume();
    }
    pub fn toggle_play(&mut self) {
        if self.current_song.is_none() {
            if !self.queue.is_empty() { self.play_current(); }
            return;
        }
        if self.playing {
            self.tick_listen_session(); self.flush_listen_progress();
            self.audio.pause(); self.playing = false; self.position_ms = self.audio.position_ms();
        } else {
            if self.track_loaded { self.audio.play(); } else { self.play_current(); }
            self.playing = true;
        }
    }
    pub fn pause(&mut self) { if self.playing { self.tick_listen_session(); self.flush_listen_progress(); self.audio.pause(); self.playing = false; self.position_ms = self.audio.position_ms(); } }
    pub fn play(&mut self) { if !self.playing { if self.track_loaded { self.audio.play(); } else { self.play_current(); return; } self.playing = true; } }
    pub fn next_track(&mut self) {
        if self.queue.is_empty() { self.playing = false; self.audio.stop(); return; }
        if self.repeat == "one" { self.audio.seek_ms(0); self.play_current(); return; }
        if (self.queue_pos as usize + 1) < self.queue.len() { self.queue_pos += 1; self.play_current(); }
        else if self.repeat == "all" { self.queue_pos = 0; self.play_current(); }
        else { self.playing = false; self.audio.stop(); self.position_ms = 0; }
    }
    pub fn prev_track(&mut self) {
        if self.queue.is_empty() { return; }
        if self.audio.position_ms() > 3000 { self.audio.seek_ms(0); return; }
        if self.queue_pos > 0 { self.queue_pos -= 1; self.play_current(); }
        else { self.audio.seek_ms(0); }
    }
    pub fn toggle_shuffle(&mut self) { self.shuffle = !self.shuffle; self.cfg.shuffle = self.shuffle; self.persist_config(); }
    pub fn cycle_repeat(&mut self) {
        self.repeat = match self.repeat.as_str() { "off" => "all", "all" => "one", _ => "off" }.to_string();
        self.cfg.repeat = self.repeat.clone(); self.persist_config();
    }
    pub fn seek_fraction(&mut self, f: f32) {
        let dur = if self.duration_ms > 0 { self.duration_ms } else { self.current_song.as_ref().map(|s| s.duration as i64 * 1000).unwrap_or(0) };
        if dur > 0 { self.seek_ms((f.clamp(0.0, 1.0) as f64 * dur as f64) as i64); }
    }
    pub fn seek_ms(&mut self, ms: i64) {
        let ms = ms.max(0);
        self.position_ms = ms; self.audio.seek_ms(ms); self.audio_position_updated(ms);
    }
    fn audio_position_updated(&mut self, _ms: i64) { self.update_lyrics_active(); }
    pub fn set_volume(&mut self, v: f32) {
        let v = v.clamp(0.0, 1.0);
        self.cfg.volume = v as f64;
        self.apply_audio_volume();
        if self.last_save.elapsed() > Duration::from_millis(300) { self.persist_config(); }
    }
    fn replay_gain_factor(&self) -> f32 {
        if !self.cfg.replay_gain { return 1.0; }
        let Some(song) = &self.current_song else { return 1.0; };
        let Some(rg) = &song.replay_gain else { return 1.0; };
        let mut gain = rg.track_gain;
        if gain == 0.0 { gain = rg.album_gain; }
        if gain == 0.0 || !gain.is_finite() { return 1.0; }
        let factor = 10f64.powf(gain / 20.0);
        if !factor.is_finite() { return 1.0; }
        factor.clamp(0.05, 1.0) as f32
    }
    fn apply_audio_volume(&mut self) {
        let target = (self.cfg.volume as f32 * self.replay_gain_factor()).clamp(0.0, 1.0);
        if target != self.last_audio_vol {
            self.last_audio_vol = target;
            self.audio.set_volume(target);
        }
    }

    fn apply_starred(&mut self, s: Starred2) {
        self.starred = s;
        self.starred_song_ids = self.starred.songs.iter().filter(|s| !s.id.is_empty()).map(|s| s.id.clone()).collect();
        self.starred_album_ids = self.starred.albums.iter().filter(|a| !a.id.is_empty()).map(|a| a.id.clone()).collect();
        self.starred_artist_ids = self.starred.artists.iter().filter(|a| !a.id.is_empty()).map(|a| a.id.clone()).collect();
        self.favorites_loaded = true;
    }
    fn cancel_favorites_refresh(&mut self) {
        self.favorites_refresh_at = None;
        self.favorites_refresh_active = None;
        self.favorites_refresh_next = self.favorites_refresh_next.wrapping_add(1);
        self.favorites_rev = self.favorites_rev.wrapping_add(1);
    }
    fn schedule_favorites_refresh(&mut self) {
        self.favorites_rev = self.favorites_rev.wrapping_add(1);
        if self.client.is_some() && !self.cfg.offline_mode {
            // Debounce/coalesce bursts of favourite toggles into one refresh.
            self.favorites_refresh_at = Some(Instant::now() + Duration::from_millis(700));
        }
    }
    fn poll_favorites_refresh(&mut self, ctx: &egui::Context) {
        if self.favorites_refresh_active.is_some() {
            return;
        }
        let Some(due) = self.favorites_refresh_at else { return; };
        let now = Instant::now();
        if now < due {
            ctx.request_repaint_after(due - now);
            return;
        }
        self.favorites_refresh_at = None;
        if self.cfg.offline_mode { return; }
        let Some(client) = self.client.clone() else { return; };
        self.favorites_refresh_next = self.favorites_refresh_next.wrapping_add(1);
        let seq = self.favorites_refresh_next;
        self.favorites_refresh_active = Some(seq);
        let rev = self.favorites_rev;
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = client.get_starred2();
            let _ = tx.send(BackendMsg::StarredRefreshed { seq, rev, result });
            ctx.request_repaint();
        });
    }
    pub fn toggle_favorite(&mut self, song: &Song) {
        let target = !self.is_song_starred(song);
        self.fav_overrides.insert(song.id.clone(), target);
        if target {
            self.starred_song_ids.insert(song.id.clone());
            if !self.starred.songs.iter().any(|s| s.id == song.id) {
                let mut s = song.clone();
                s.starred = "1".into();
                self.starred.songs.insert(0, s);
            }
            self.ui.page_favorites = 1;
        } else {
            self.starred_song_ids.remove(&song.id);
            self.starred.songs.retain(|s| s.id != song.id);
        }
        if let Some(cur) = &mut self.current_song { if cur.id == song.id { cur.starred = if target { "1".into() } else { String::new() }; } }
        if let Some(client) = self.client.clone() {
            let id = song.id.clone(); let tx = self.tx.clone(); let kind = "song".to_string();
            std::thread::spawn(move || {
                let res = if target { client.star(&id, &kind) } else { client.unstar(&id, &kind) };
                let _ = tx.send(BackendMsg::FavoriteDone { kind, id, starred: target, result: res });
            });
        }
    }
    pub fn set_rating(&mut self, song: &Song, rating: i32) {
        let r = rating.clamp(0, 5);
        self.ratings.insert(song.id.clone(), r);
        self.ratings_rev = self.ratings_rev.wrapping_add(1);
        if let Some(client) = self.client.clone() { let id = song.id.clone(); std::thread::spawn(move || { let _ = client.set_rating(&id, r); }); }
    }
    pub fn toggle_album_favorite(&mut self, album: &Album) {
        let target = !self.is_album_starred(album);
        self.album_fav_overrides.insert(album.id.clone(), target);
        if target {
            self.starred_album_ids.insert(album.id.clone());
            if !self.starred.albums.iter().any(|a| a.id == album.id) {
                let mut a = album.clone();
                a.starred = "1".into();
                self.starred.albums.insert(0, a);
            }
            self.ui.page_favorites = 1;
        } else {
            self.starred_album_ids.remove(&album.id);
            self.starred.albums.retain(|a| a.id != album.id);
        }
        if let Some(client) = self.client.clone() { let id = album.id.clone(); let tx = self.tx.clone(); std::thread::spawn(move || { let res = if target { client.star(&id, "album") } else { client.unstar(&id, "album") }; let _ = tx.send(BackendMsg::FavoriteDone { kind: "album".into(), id, starred: target, result: res }); }); }
    }
    pub fn toggle_artist_favorite(&mut self, artist: &Artist) {
        let target = !self.is_artist_starred(artist);
        self.artist_fav_overrides.insert(artist.id.clone(), target);
        if target {
            self.starred_artist_ids.insert(artist.id.clone());
            if !self.starred.artists.iter().any(|a| a.id == artist.id) {
                let mut a = artist.clone();
                a.starred = "1".into();
                self.starred.artists.insert(0, a);
            }
            self.ui.page_favorites = 1;
        } else {
            self.starred_artist_ids.remove(&artist.id);
            self.starred.artists.retain(|a| a.id != artist.id);
        }
        if let Some(client) = self.client.clone() { let id = artist.id.clone(); let tx = self.tx.clone(); std::thread::spawn(move || { let res = if target { client.star(&id, "artist") } else { client.unstar(&id, "artist") }; let _ = tx.send(BackendMsg::FavoriteDone { kind: "artist".into(), id, starred: target, result: res }); }); }
    }

    fn gemini_api_key(&self) -> Option<String> {
        self.secrets
            .get("_app")
            .map(|sec| sec.gemini_api_key.trim().to_string())
            .filter(|key| !key.is_empty())
    }

    fn cancel_translation_in_flight(&mut self) {
        if let Some(token) = self.lyrics.translation_cancel.take() {
            token.store(true, Ordering::Relaxed);
        }
        self.lyrics.translation_seq = self.lyrics.translation_seq.wrapping_add(1);
        self.lyrics.translation_loading = false;
    }

    fn reset_lyrics_state(&mut self) {
        self.cancel_translation_in_flight();
        let seq = self.lyrics.translation_seq;
        self.lyrics = LyricsState::default();
        self.lyrics.translation_seq = seq;
    }

    fn translation_cache_identity(&self, song: &Song, target_code: &str) -> (String, String) {
        let fingerprint = crate::translation::lyrics_fingerprint(
            self.lyrics.doc.lines.iter().map(|line| line.text.as_str()),
        );
        let key = crate::translation::cache_key(
            &song.id,
            &song.title,
            &song.artist,
            &song.album,
            song.duration,
            target_code,
            &fingerprint,
        );
        (key, fingerprint)
    }

    fn load_translation_cache_if_needed(&mut self) {
        let Some(song) = self.current_song.clone() else { return; };
        if self.lyrics.doc.lines.is_empty() {
            return;
        }
        let (target_code, _) = crate::translation::target_language();
        let (key, fingerprint) = self.translation_cache_identity(&song, &target_code);
        if self.lyrics.translation_cache_key == key {
            return;
        }
        self.cancel_translation_in_flight();
        self.lyrics.translation_cache_key = key;
        self.lyrics.translation_error.clear();
        match crate::translation::load_cached(
            &self.paths.cache_dir,
            &song.id,
            &song.title,
            &song.artist,
            &song.album,
            song.duration,
            &target_code,
            &fingerprint,
        ) {
            Ok(cached) => self.lyrics.translation = cached,
            Err(err) => {
                self.lyrics.translation.clear();
                self.append_log(format!("Translation cache load failed: {}", err));
            }
        }
    }

    /// Re-evaluate cached translations after the interface language changed.
    /// Invalidates any in-flight request for the previous target language.
    pub fn on_language_changed(&mut self) {
        self.cancel_translation_in_flight();
        self.lyrics.translation_cache_key.clear();
        self.lyrics.translation.clear();
        self.lyrics.translation_error.clear();
        if self.current_song.is_some() && !self.lyrics.doc.lines.is_empty() {
            self.load_translation_cache_if_needed();
        }
    }

    pub fn toggle_translate_lyrics(&mut self) {
        let has_translation = self.lyrics.translation.values().any(|v| !v.is_empty());
        let on = self.cfg.translate_lyrics
            && (has_translation || self.lyrics.translation_loading);
        if on {
            if self.lyrics.translation_loading || self.lyrics.translation_cancel.is_some() {
                self.cancel_translation_in_flight();
            }
            self.cfg.translate_lyrics = false;
            self.persist_config();
            return;
        }
        if self.gemini_api_key().is_none() {
            if has_translation {
                // Cached translations do not need a key: let the reader turn
                // them on/off offline, only new lines need Gemini.
                self.cfg.translate_lyrics = true;
                self.persist_config();
                return;
            }
            self.set_note_error_scoped(i18n::t("Gemini API key is required. Add it in Settings → Lyrics Translation."), NoteScope::Gemini);
            return;
        }
        if !self.cfg.translate_lyrics {
            self.cfg.translate_lyrics = true;
            self.persist_config();
        }
        self.request_translation();
    }

    pub fn request_translation(&mut self) {
        self.load_translation_cache_if_needed();
        if self.lyrics.translation_loading {
            return;
        }
        if self.lyrics.doc.lines.is_empty() {
            self.set_note_error_scoped(i18n::t("Lyrics are not loaded yet."), NoteScope::Gemini);
            return;
        }
        if crate::translation::request_in_flight() {
            self.set_note_info_scoped(
                i18n::t("Another translation is already in progress."),
                NoteScope::Gemini,
            );
            return;
        }
        let Some(key) = self.gemini_api_key() else {
            self.set_note_error_scoped(i18n::t("Gemini API key is required. Add it in Settings → Lyrics Translation."), NoteScope::Gemini);
            return;
        };
        let Some(song) = self.current_song.clone() else { return; };
        let (target_code, target_name) = crate::translation::target_language();
        let song_lines: Vec<String> = self
            .lyrics
            .doc
            .lines
            .iter()
            .filter(|line| !line.text.trim().is_empty())
            .map(|line| line.text.clone())
            .collect();
        let mut seen = std::collections::HashSet::new();
        let mut missing = Vec::new();
        for text in &song_lines {
            if !text.chars().any(|c| c.is_alphabetic()) {
                continue;
            }
            if self.lyrics.translation.contains_key(text) {
                continue;
            }
            if seen.insert(text.clone()) {
                missing.push(text.clone());
            }
        }
        if missing.is_empty() {
            return;
        }
        if let Some(old) = self.lyrics.translation_cancel.take() {
            old.store(true, Ordering::Relaxed);
        }
        self.lyrics.translation_seq = self.lyrics.translation_seq.wrapping_add(1);
        let seq = self.lyrics.translation_seq;
        let track_key = self.lyrics.track_key.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        self.lyrics.translation_cancel = Some(cancel.clone());
        self.lyrics.translation_loading = true;
        self.lyrics.translation_error.clear();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = crate::translation::translate_lines(
                &key,
                &song.title,
                &song.artist,
                &song_lines,
                &missing,
                &target_code,
                &target_name,
                &cancel,
            );
            let _ = tx.send(BackendMsg::LyricsTranslationDone {
                track_key,
                seq,
                result,
            });
        });
    }

    pub fn ensure_lyrics(&mut self) {
        let Some(song) = self.current_song.clone() else { return; };
        self.load_translation_cache_if_needed();
        let key = format!("{}|{}|{}|{}", song.title.trim().to_lowercase(), song.artist.trim().to_lowercase(), song.album.trim().to_lowercase(), song.duration);
        if self.lyrics.loading || (self.lyrics.track_key == key && !self.lyrics.doc.lines.is_empty()) { return; }
        self.cancel_translation_in_flight();
        self.lyrics_loading_seq += 1;
        let seq = self.lyrics_loading_seq;
        self.lyrics.track_key = key.clone(); self.lyrics.loading = true; self.lyrics.message.clear();
        let dir = self.paths.lyrics_dir.clone(); let tx = self.tx.clone();
        std::thread::spawn(move || {
            let res = fetch_lyrics_sync(&song, &dir);
            let _ = (seq, tx.send(BackendMsg::LyricsDone { track_key: key, result: res }));
        });
    }
    pub fn refetch_lyrics(&mut self) {
        self.reset_lyrics_state();
        self.ensure_lyrics();
    }
    pub fn update_lyrics_active(&mut self) {
        let doc = &self.lyrics.doc;
        if !doc.timed || doc.lines.is_empty() { self.lyrics.active = 0; return; }
        let sec = self.lyrics_time_sec();
        let mut active = 0;
        for (i, line) in doc.lines.iter().enumerate() {
            if line.time <= sec + 0.05 { active = i; } else { break; }
        }
        self.lyrics.active = active;
    }

    pub fn refresh_server(&mut self) {
        if let Some(client) = self.client.as_ref() { client.clear_api_cache(); }
        if let Some(server) = self.current_server() { self.start_connect(server); }
    }
    pub fn use_server(&mut self, id: &str) {
        self.cfg.current_server = id.to_string();
        self.persist_config();
        if let Some(s) = self.cfg.servers.iter().find(|s| s.id == id).cloned() { self.start_connect(s); }
    }
    pub fn ping_server(&mut self, id: &str) {
        let Some(server) = self.cfg.servers.iter().find(|s| s.id == id).cloned() else { return; };
        let client = self.make_client(&server);
        let tx = self.tx.clone(); let sid = id.to_string();
        std::thread::spawn(move || { let res = client.ping(); let _ = tx.send(BackendMsg::PingDone { server_id: sid, result: res }); });
    }
    pub fn save_new_server(&mut self, url: impl Into<String>, user: impl Into<String>, pass: impl Into<String>, friendly: impl Into<String>) {
        let url = url.into();
        let user = user.into();
        let pass = pass.into();
        let friendly = friendly.into();
        let url = url.trim().to_string();
        if url.is_empty() || user.trim().is_empty() { self.set_note_error_scoped(i18n::t("Server URL and username are required."), NoteScope::Servers); return; }
        let url = if url.starts_with("http://") || url.starts_with("https://") { url } else { format!("http://{}", url) };
        let id = make_id();
        let srv = Server { id: id.clone(), url: url.clone(), local_url: String::new(), username: user.trim().to_string(), friendly_name: friendly.trim().to_string(), password: String::new(), api_key: String::new(), headers: HashMap::new() };
        self.cfg.servers.push(srv.clone());
        self.cfg.current_server = id.clone();
        self.secrets.insert(id.clone(), Secret { password: pass, ..Default::default() });
        self.persist_config();
        self.start_connect(srv);
    }
    pub fn update_server(&mut self, id: &str, friendly: &str, url: &str, user: &str, pass: Option<&str>) -> Result<(), String> {
        let url = url.trim();
        let user = user.trim();
        if url.is_empty() || user.is_empty() { return Err(i18n::t("Server URL and username are required.").into()); }
        let url = if url.starts_with("http://") || url.starts_with("https://") { url.to_string() } else { format!("http://{}", url) };
        let Some(idx) = self.cfg.servers.iter().position(|s| s.id == id) else { return Err(i18n::t("Server not found.").into()); };
        self.cfg.servers[idx].friendly_name = friendly.trim().to_string();
        self.cfg.servers[idx].url = url;
        self.cfg.servers[idx].username = user.to_string();
        if let Some(p) = pass {
            let sec = self.secrets.entry(id.to_string()).or_default();
            sec.password = p.to_string();
        }
        self.persist_config();
        if self.cfg.current_server == id {
            if let Some(srv) = self.current_server() { self.start_connect(srv); }
        }
        self.set_note_success_scoped(i18n::t("Server updated."), NoteScope::Servers);
        Ok(())
    }
    pub fn delete_server(&mut self, id: &str) -> Result<(), String> {
        let Some(idx) = self.cfg.servers.iter().position(|s| s.id == id) else { return Err(i18n::t("Server not found.").into()); };
        let was_current = self.cfg.current_server == id;
        self.cfg.servers.remove(idx);
        self.secrets.remove(id);
        if was_current {
            self.cfg.current_server = self.cfg.servers.first().map(|s| s.id.clone()).unwrap_or_default();
            self.logout_cleanup();
        }
        self.persist_config();
        self.set_note_success_scoped(i18n::t("Server removed."), NoteScope::Servers);
        Ok(())
    }
    fn logout_cleanup(&mut self) {
        self.connected = false; self.connecting = false; self.client = None; self.images.configure(self.paths.clone(), None);
        self.audio.stop(); self.playing = false; self.current_song = None; self.queue.clear(); self.queue_pos = 0;
        self.library_albums.clear(); self.library_artists.clear(); self.library_songs.clear(); self.library_snapshot = None; self.library_rev = self.library_rev.wrapping_add(1); self.starred = Starred2::default(); self.starred_song_ids.clear(); self.starred_album_ids.clear(); self.starred_artist_ids.clear(); self.cancel_favorites_refresh();
        self.mixes_loading = false; self.mixes_job_seq = self.mixes_job_seq.wrapping_add(1);
        self.home = HomeState::default(); self.playlists.clear(); self.playlists_loaded = false; self.prefetch_started = false;
        self.route = Route::Home; self.history = vec![Route::Home]; self.history_idx = 0; self.ui.route_fade = None;
    }
    pub fn logout(&mut self) {
        self.connected = false; self.connecting = false; self.client = None; self.images.configure(self.paths.clone(), None);
        self.audio.stop(); self.playing = false; self.current_song = None; self.queue.clear(); self.queue_pos = 0;
        self.library_albums.clear(); self.library_artists.clear(); self.library_songs.clear(); self.library_snapshot = None; self.library_rev = self.library_rev.wrapping_add(1); self.starred = Starred2::default(); self.starred_song_ids.clear(); self.starred_album_ids.clear(); self.starred_artist_ids.clear(); self.cancel_favorites_refresh();
        self.mixes_loading = false; self.mixes_job_seq = self.mixes_job_seq.wrapping_add(1);
        self.home = HomeState::default(); self.playlists.clear(); self.playlists_loaded = false; self.prefetch_started = false;
        self.route = Route::Home; self.history = vec![Route::Home]; self.history_idx = 0; self.ui.route_fade = None;
        self.cfg.current_server.clear(); self.persist_config();
    }
    pub fn ping_lastfm(&mut self) {
        let username = self.cfg.lastfm_username.trim().to_string();
        let api_key = self.secrets.get("_app").map(|s| s.lastfm_api_key.trim().to_string()).unwrap_or_default();
        if username.is_empty() { self.set_note_error_scoped(i18n::t("Username is required."), NoteScope::LastFm); return; }
        if api_key.is_empty() { self.set_note_error_scoped(i18n::t("API key is required"), NoteScope::LastFm); return; }
        self.set_note_info_scoped(i18n::t("Connecting to Last.fm..."), NoteScope::LastFm);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let client = match reqwest::blocking::Client::builder().timeout(Duration::from_secs(12)).build() { Ok(c) => c, Err(e) => { let _ = tx.send(BackendMsg::Note(StatusNote::error_in(NoteScope::LastFm, i18n::tf("Last.fm error: {}", &[&e.to_string()])))); return; } };
            let resp = client.get("https://ws.audioscrobbler.com/2.0/")
                .query(&[("method", "user.getinfo"), ("user", username.as_str()), ("api_key", api_key.as_str()), ("format", "json")])
                .send();
            match resp {
                Ok(r) => {
                    let status = r.status();
                    let text = r.text().unwrap_or_default();
                    let val: serde_json::Value = serde_json::from_str(&text).unwrap_or(serde_json::Value::Null);
                    if !status.is_success() || val.get("error").and_then(|v| v.as_i64()).unwrap_or(0) != 0 {
                        let msg = val.get("message").and_then(|v| v.as_str()).map(|s| s.to_string()).unwrap_or_else(|| format!("HTTP {}", status.as_u16()));
                        let _ = tx.send(BackendMsg::Note(StatusNote::error_in(NoteScope::LastFm, i18n::tf("Last.fm: {}", &[&msg]))));
                    } else {
                        let name = val.pointer("/user/name").and_then(|v| v.as_str()).unwrap_or(&username);
                        let plays = val.pointer("/user/playcount").and_then(|v| v.as_str().and_then(|s| s.parse::<i64>().ok()).or_else(|| v.as_i64())).unwrap_or(0);
                        let _ = tx.send(BackendMsg::Note(StatusNote::success_in(NoteScope::LastFm, i18n::tf("Last.fm connected: {} ({} scrobbles).", &[&name.to_string(), &plays.to_string()]))));
                    }
                }
                Err(e) => { let _ = tx.send(BackendMsg::Note(StatusNote::error_in(NoteScope::LastFm, i18n::tf("Last.fm error: {}", &[&e.to_string()])))); }
            }
        });
    }
    pub fn ping_gemini(&mut self) {
        let key = self.secrets.get("_app").map(|s| s.gemini_api_key.trim().to_string()).unwrap_or_default();
        if key.is_empty() { self.set_note_error_scoped(i18n::t("API key is required"), NoteScope::Gemini); return; }
        self.set_note_info_scoped(i18n::t("Checking Gemini API key..."), NoteScope::Gemini);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let client = match reqwest::blocking::Client::builder().timeout(Duration::from_secs(15)).build() { Ok(c) => c, Err(e) => { let _ = tx.send(BackendMsg::Note(StatusNote::error_in(NoteScope::Gemini, i18n::tf("Gemini error: {}", &[&e.to_string()])))); return; } };
            match client.get("https://generativelanguage.googleapis.com/v1beta/models").header("x-goog-api-key", key).send() {
                Ok(r) if r.status().is_success() => { let _ = tx.send(BackendMsg::Note(StatusNote::success_in(NoteScope::Gemini, i18n::t("Gemini API key verified.")))); }
                Ok(r) => {
                    let status = r.status();
                    let text = r.text().unwrap_or_default();
                    let msg = serde_json::from_str::<serde_json::Value>(&text).ok().and_then(|v| v.pointer("/error/message").and_then(|m| m.as_str()).map(|s| s.to_string())).unwrap_or_else(|| text.chars().take(160).collect());
                    let _ = tx.send(BackendMsg::Note(StatusNote::error_in(NoteScope::Gemini, if msg.trim().is_empty() { i18n::tf("Gemini HTTP {}", &[&status.as_u16().to_string()]) } else { i18n::tf("Gemini HTTP {}: {}", &[&status.as_u16().to_string(), msg.trim()]) })));
                }
                Err(e) => { let _ = tx.send(BackendMsg::Note(StatusNote::error_in(NoteScope::Gemini, i18n::tf("Gemini error: {}", &[&e.to_string()])))); }
            }
        });
    }
    pub fn test_lyrics_server_signin(&mut self) {
        let cfg = &self.cfg;
        let server = self.current_server();
        let mut address = cfg.lyrics_server_address.trim().to_string();
        if address.is_empty() {
            if let Some(s) = &server { address = s.url.trim().to_string(); }
        }
        if !address.is_empty() && !address.contains("://") { address = format!("http://{}", address); }
        let address = address.trim_end_matches('/').to_string();
        let configured_user = cfg.lyrics_server_user.trim().to_string();
        let mut user = configured_user.clone();
        if user.is_empty() { if let Some(s) = &server { user = s.username.trim().to_string(); } }
        let app_pw = self.secrets.get("_app").map(|s| s.lyrics_server_password.clone()).unwrap_or_default();
        let mut password = app_pw;
        if configured_user.is_empty() {
            if let Some(s) = &server {
                if let Some(sec) = self.secrets.get(&s.id) {
                    if !sec.password.trim().is_empty() { password = sec.password.clone(); }
                }
            }
        }
        if address.is_empty() {
            self.lyrics_server_testing = false; self.lyrics_server_check_ok = false;
            self.lyrics_server_check_error = i18n::t("server address is required").into();
            self.set_note_error(self.lyrics_server_check_error.clone());
            return;
        }
        if user.is_empty() || password.trim().is_empty() {
            self.lyrics_server_testing = false; self.lyrics_server_check_ok = false;
            self.lyrics_server_check_error = i18n::t("not signed in").into();
            self.set_note_error(self.lyrics_server_check_error.clone());
            return;
        }
        self.persist_config();
        self.lyrics_server_testing = true; self.lyrics_server_check_ok = false; self.lyrics_server_check_error.clear();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = (|| -> Result<(), String> {
                let client = reqwest::blocking::Client::builder().timeout(Duration::from_secs(15)).build().map_err(|e| e.to_string())?;
                let resp = client.post(format!("{}/api/login", address))
                    .header("Content-Type", "application/json")
                    .header("Accept", "application/json")
                    .json(&serde_json::json!({"username": user, "password": password, "recaptcha": ""}))
                    .send().map_err(|e| e.to_string())?;
                let status = resp.status();
                let body = resp.text().unwrap_or_default();
                if status.is_success() && !body.trim().is_empty() { Ok(()) }
                else if !status.is_success() { Err(format!("HTTP {}", status.as_u16())) }
                else { Err(i18n::t("empty response").to_string()) }
            })();
            let _ = tx.send(BackendMsg::LyricsServerTested { result });
        });
    }

    pub fn reload_library(&mut self) { self.refresh_server(); }
    pub fn clear_cache(&mut self) {
        for sub in ["api", "covers"] {
            let dir = self.paths.cache_dir.join(sub);
            if let Ok(rd) = std::fs::read_dir(&dir) { for e in rd.flatten() { let p = e.path(); if p.is_dir() { let _ = std::fs::remove_dir_all(p); } else { let _ = std::fs::remove_file(p); } } }
        }
        if let Ok(rd) = std::fs::read_dir(&self.paths.data_dir) {
            for e in rd.flatten() {
                let name = e.file_name();
                let name = name.to_string_lossy();
                if name.starts_with("library-") && name.ends_with(".json") {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
        self.images.clear_cover_memory();
        self.set_note_success(i18n::t("Cache cleared."));
    }
    pub fn cache_size_bytes(&self) -> i64 {
        fn walk(p: &std::path::Path) -> i64 {
            let mut total = 0;
            if let Ok(rd) = std::fs::read_dir(p) {
                for e in rd.flatten() {
                    let path = e.path();
                    if path.is_dir() { total += walk(&path); }
                    else if let Ok(m) = e.metadata() { total += m.len() as i64; }
                }
            }
            total
        }
        walk(&self.paths.cache_dir)
    }

    fn save_downloads_file(&mut self) {
        let _ = std::fs::create_dir_all(&self.paths.downloads_dir);
        let mut jobs: Vec<serde_json::Value> = Vec::with_capacity(self.downloads.len());
        let now = now_rfc3339();
        for j in &self.downloads {
            let mut obj = match self.download_raw.get(&j.id) {
                Some(serde_json::Value::Object(m)) => m.clone(),
                _ => serde_json::Map::new(),
            };
            obj.insert("id".into(), serde_json::Value::String(j.id.clone()));
            if !j.song_id.is_empty() { obj.insert("song_id".into(), serde_json::Value::String(j.song_id.clone())); }
            obj.insert("title".into(), serde_json::Value::String(j.title.clone()));
            if !j.artist.is_empty() { obj.insert("artist".into(), serde_json::Value::String(j.artist.clone())); }
            if !j.album.is_empty() { obj.insert("album".into(), serde_json::Value::String(j.album.clone())); }
            if !j.cover_art.is_empty() { obj.insert("cover_art".into(), serde_json::Value::String(j.cover_art.clone())); }
            obj.insert("status".into(), serde_json::Value::String(ui_status_to_go(&j.status).to_string()));
            obj.insert("progress".into(), serde_json::json!(j.progress.clamp(0.0, 1.0) as f64));
            if j.error.is_empty() { obj.remove("error"); } else { obj.insert("error".into(), serde_json::Value::String(j.error.clone())); }
            obj.entry("created_at").or_insert_with(|| serde_json::Value::String(now.clone()));
            obj.insert("updated_at".into(), serde_json::Value::String(now.clone()));
            jobs.push(serde_json::Value::Object(obj));
        }
        let state = serde_json::json!({"version": 1, "jobs": jobs});
        if let Ok(bytes) = serde_json::to_vec_pretty(&state) {
            let path = downloads_json_path(&self.paths);
            let tmp = self.paths.downloads_dir.join(".downloads.tmp");
            if std::fs::write(&tmp, &bytes).is_ok() {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
                }
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    }

    pub fn downloaded_path_for_song(&self, song_id: &str) -> Option<PathBuf> {
        if song_id.trim().is_empty() { return None; }
        for j in &self.downloads {
            if ui_status_to_go(&j.status) != "completed" { continue; }
            if j.song_id != song_id && j.id != song_id { continue; }
            if let Some(raw) = self.download_raw.get(&j.id) {
                if let Some(fp) = raw.get("file_path").and_then(|v| v.as_str()) {
                    if !fp.trim().is_empty() {
                        let p = PathBuf::from(fp);
                        if p.is_file() { return Some(p); }
                    }
                }
                let suffix = raw.get("suffix").and_then(|v| v.as_str()).unwrap_or("mp3");
                let name = go_download_filename(j, suffix);
                let p = self.paths.downloads_dir.join(name);
                if p.is_file() { return Some(p); }
            }
        }
        None
    }

    fn allocate_download_path(&self, job: &DownloadJob, suffix: &str) -> PathBuf {
        let name = go_download_filename(job, suffix);
        let mut candidate = self.paths.downloads_dir.join(&name);
        if candidate.exists() {
            let base = name.rsplit_once('.').map(|(b, e)| (b.to_string(), e.to_string()));
            if let Some((b, e)) = base {
                for n in 2..10000 {
                    let cand = self.paths.downloads_dir.join(format!("{} ({}).{}", b, n, e));
                    if !cand.exists() { candidate = cand; break; }
                }
            }
        }
        candidate
    }

    fn spawn_download_job(&mut self, id: &str) -> bool {
        let Some(client) = self.client.clone() else { return false; };
        let Some(job) = self.downloads.iter().find(|j| j.id == id).cloned() else { return false; };
        let suffix = self.download_raw.get(id).and_then(|v| v.get("suffix")).and_then(|v| v.as_str()).map(|s| s.to_string()).filter(|s| !s.trim().is_empty()).unwrap_or_else(|| "mp3".to_string());
        let dest = self.download_raw.get(id).and_then(|v| v.get("file_path")).and_then(|v| v.as_str()).map(PathBuf::from).filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| self.allocate_download_path(&job, &suffix));
        {
            let obj = self.download_raw.entry(id.to_string()).or_insert_with(|| serde_json::json!({}));
            if let Some(m) = obj.as_object_mut() {
                m.insert("file_path".into(), serde_json::Value::String(dest.display().to_string()));
                m.insert("suffix".into(), serde_json::Value::String(suffix.clone()));
            }
        }
        let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.download_cancel.insert(id.to_string(), cancel.clone());
        if let Some(j) = self.downloads.iter_mut().find(|j| j.id == id) {
            if ui_status_to_go(&j.status) != "paused" {
                j.status = "downloading".into();
            }
        }
        let quality = normalize_download_quality(&self.cfg.download_quality).to_string();
        let bitrate = download_quality_bitrate(&quality);
        let tx = self.tx.clone();
        let suffix_for_download = suffix.clone();
        let song_id = if job.song_id.is_empty() { id.to_string() } else { job.song_id.clone() };
        let jid = id.to_string();
        let partial = PathBuf::from(format!("{}.part", dest.display()));
        let _ = std::fs::create_dir_all(&self.paths.downloads_dir);
        std::thread::spawn(move || {
            let mut last_pct: i32 = -1;
            let res = client.download_stream_resumable(&song_id, &suffix_for_download, &quality, bitrate, &dest, &partial, &cancel, |done, total| {
                let pct = if total > 0 { ((done as f64 / total as f64) * 100.0).floor() as i32 } else { (done / 65536) as i32 };
                if pct != last_pct {
                    last_pct = pct;
                    let progress = if total > 0 { (done as f64 / total as f64).clamp(0.0, 1.0) } else { 0.0 };
                    let _ = tx.send(BackendMsg::DownloadProgress { id: jid.clone(), progress, done, total });
                }
            });
            let _ = tx.send(BackendMsg::DownloadDone { id: jid, result: res.map(|_| ()) });
        });
        true
    }

    pub fn download_song(&mut self, song: &Song) {
        if self.client.is_none() { return; }
        let id = if song.id.is_empty() { make_id() } else { song.id.clone() };
        if let Some(existing) = self.downloads.iter().find(|j| j.id == id || j.song_id == song.id).cloned() {
            let st = ui_status_to_go(&existing.status);
            if st == "completed" && self.downloaded_path_for_song(&id).is_some() { return; }
            if st == "waiting" || st == "downloading" { return; }
            if let Some(j) = self.downloads.iter_mut().find(|j| j.id == existing.id) {
                j.status = "waiting".into(); j.progress = 0.0; j.error.clear();
            }
            let _ = self.spawn_download_job(&existing.id);
            self.save_downloads_file();
            return;
        }
        let job = DownloadJob {
            id: id.clone(),
            song_id: song.id.clone(),
            title: song.title.clone(),
            artist: song.artist.clone(),
            album: song.album.clone(),
            cover_art: song.cover_art.clone(),
            status: "waiting".into(),
            progress: 0.0,
            error: String::new(),
        };
        let quality = normalize_download_quality(&self.cfg.download_quality);
        let mut suffix = if song.suffix.trim().is_empty() { "mp3".to_string() } else { song.suffix.clone() };
        if quality != "lossless" || !SubsonicClient::codec_native_playable(&suffix) {
            suffix = "mp3".to_string();
        }
        let dest = self.allocate_download_path(&job, &suffix);
        let mut obj = serde_json::Map::new();
        obj.insert("song_id".into(), serde_json::Value::String(song.id.clone()));
        obj.insert("duration".into(), serde_json::json!(song.duration));
        obj.insert("suffix".into(), serde_json::Value::String(suffix));
        obj.insert("file_path".into(), serde_json::Value::String(dest.display().to_string()));
        obj.insert("total_bytes".into(), serde_json::json!(0));
        obj.insert("done_bytes".into(), serde_json::json!(0));
        obj.insert("created_at".into(), serde_json::Value::String(now_rfc3339()));
        obj.insert("updated_at".into(), serde_json::Value::String(now_rfc3339()));
        self.download_raw.insert(id.clone(), serde_json::Value::Object(obj));
        self.downloads.push(job);
        let _ = self.spawn_download_job(&id);
        self.save_downloads_file();
    }
    pub fn download_album(&mut self, album: &Album) {
        let songs: Vec<Song> = self.library_songs.iter().filter(|s| s.album_id == album.id).cloned().collect();
        if !songs.is_empty() {
            for s in &songs { self.download_song(s); }
            return;
        }
        let Some(client) = self.client.clone() else { return; };
        let id = album.id.clone(); let tx = self.tx.clone();
        std::thread::spawn(move || {
            if let Ok(a) = client.get_album(&id) { let _ = tx.send(BackendMsg::DownloadSongs(a.songs)); }
        });
    }
    pub fn download_playlist(&mut self, playlist: &Playlist) {
        let Some(client) = self.client.clone() else { return; };
        let id = playlist.id.clone(); let tx = self.tx.clone();
        std::thread::spawn(move || {
            if let Ok(pl) = client.get_playlist(&id) { let _ = tx.send(BackendMsg::DownloadSongs(pl.entries)); }
        });
    }
    pub fn download_pause(&mut self, id: &str) {
        if let Some(j) = self.downloads.iter_mut().find(|j| j.id == id) {
            if ui_status_to_go(&j.status) == "waiting" || ui_status_to_go(&j.status) == "downloading" {
                if let Some(flag) = self.download_cancel.get(id) { flag.store(true, std::sync::atomic::Ordering::Relaxed); }
                j.status = "paused".into();
            }
        }
        self.save_downloads_file();
    }
    pub fn download_resume(&mut self, id: &str) {
        let should = if let Some(j) = self.downloads.iter_mut().find(|j| j.id == id) {
            if ui_status_to_go(&j.status) == "paused" { j.status = "waiting".into(); true } else { false }
        } else { false };
        if should {
            let _ = self.spawn_download_job(id);
            self.save_downloads_file();
        }
    }
    pub fn download_cancel(&mut self, id: &str) {
        if let Some(j) = self.downloads.iter_mut().find(|j| j.id == id) {
            if let Some(flag) = self.download_cancel.get(id) { flag.store(true, std::sync::atomic::Ordering::Relaxed); }
            j.status = "cancelled".into();
        }
        if let Some(fp) = self.download_raw.get(id).and_then(|r| r.get("file_path")).and_then(|v| v.as_str()) {
            let _ = std::fs::remove_file(format!("{}.part", fp));
        }
        self.save_downloads_file();
    }
    pub fn download_retry(&mut self, id: &str) {
        let should = if let Some(j) = self.downloads.iter_mut().find(|j| j.id == id) {
            j.status = "waiting".into(); j.error.clear(); j.progress = 0.0; true
        } else { false };
        if should {
            let _ = self.spawn_download_job(id);
            self.save_downloads_file();
        }
    }
    pub fn resume_waiting_downloads(&mut self) {
        let ids: Vec<String> = self.downloads.iter()
            .filter(|j| matches!(ui_status_to_go(&j.status), "waiting" | "downloading"))
            .map(|j| j.id.clone()).collect();
        for id in ids {
            if !self.download_cancel.contains_key(&id) {
                let _ = self.spawn_download_job(&id);
            }
        }
        if !self.downloads.is_empty() { self.save_downloads_file(); }
    }

    pub fn download_remove(&mut self, id: &str, delete_file: bool) {
        if let Some(flag) = self.download_cancel.remove(id) { flag.store(true, std::sync::atomic::Ordering::Relaxed); }
        if let Some(pos) = self.downloads.iter().position(|j| j.id == id) {
            let j = self.downloads.remove(pos);
            let raw = self.download_raw.remove(id);
            if delete_file {
                let mut paths: Vec<PathBuf> = Vec::new();
                if let Some(raw) = raw.as_ref() {
                    if let Some(fp) = raw.get("file_path").and_then(|v| v.as_str()) { if !fp.is_empty() { paths.push(PathBuf::from(fp)); } }
                }
                let ext = raw.as_ref().and_then(|r| r.get("suffix")).and_then(|v| v.as_str()).unwrap_or("mp3");
                paths.push(self.paths.downloads_dir.join(go_download_filename(&j, ext)));
                let old_ext = self.library_songs.iter().find(|s| s.id == j.song_id).map(|s| s.suffix.clone()).unwrap_or_else(|| "mp3".into());
                paths.push(self.paths.downloads_dir.join(format!("{}.{}", j.song_id, old_ext)));
                for p in paths {
                    let _ = std::fs::remove_file(&p);
                    let _ = std::fs::remove_file(PathBuf::from(format!("{}.part", p.display())));
                }
            }
        }
        self.save_downloads_file();
    }
    pub fn download_clear_completed(&mut self) {
        let ids: Vec<String> = self.downloads.iter().filter(|j| ui_status_to_go(&j.status) == "completed").map(|j| j.id.clone()).collect();
        self.downloads.retain(|j| ui_status_to_go(&j.status) != "completed");
        for id in ids { self.download_raw.remove(&id); self.download_cancel.remove(&id); }
        self.save_downloads_file();
    }
    pub fn download_delete_all(&mut self) {
        for (_, flag) in self.download_cancel.drain() { flag.store(true, std::sync::atomic::Ordering::Relaxed); }
        let mut files: HashSet<PathBuf> = HashSet::new();
        for raw in self.download_raw.values() {
            if let Some(fp) = raw.get("file_path").and_then(|v| v.as_str()) {
                if !fp.trim().is_empty() { files.insert(PathBuf::from(fp)); }
            }
        }
        for j in &self.downloads {
            let suffix = self.download_raw.get(&j.id).and_then(|r| r.get("suffix")).and_then(|v| v.as_str()).unwrap_or("mp3");
            files.insert(self.paths.downloads_dir.join(go_download_filename(j, suffix)));
        }
        self.downloads.clear();
        self.download_raw.clear();
        if let Ok(rd) = std::fs::read_dir(&self.paths.downloads_dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.is_file() {
                    if p.file_name().and_then(|n| n.to_str()) == Some("downloads.json") { continue; }
                    let _ = std::fs::remove_file(&p);
                }
            }
        }
        for p in files {
            let _ = std::fs::remove_file(&p);
            if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                let _ = std::fs::remove_file(p.with_file_name(format!("{}.part", name)));
            }
        }
        self.save_downloads_file();
    }

    pub fn add_to_playlist(&mut self, playlist_id: &str, song_id: &str) {
        let Some(client) = self.client.clone() else { return; };
        let pid = playlist_id.to_string(); let sid = song_id.to_string(); let tx = self.tx.clone();
        std::thread::spawn(move || {
            let res = client.update_playlist(&pid, None, None, None, &[sid], &[]);
            let note = if res.is_ok() { StatusNote::success(i18n::t("Added to playlist.")) } else { StatusNote::error(i18n::tf("Playlist error: {}", &[&res.unwrap_err().to_string()])) };
            let _ = tx.send(BackendMsg::PlaylistMutation { note, refresh: true });
        });
    }
    pub fn create_playlist(&mut self, name: impl Into<String>, comment: impl Into<String>, public: bool, song_id: Option<String>) {
        let Some(client) = self.client.clone() else { return; };
        let comment = comment.into();
        let name = name.into().trim().to_string();
        if name.is_empty() { self.set_note_error(i18n::t("Playlist name is required.")); return; }
        let song = song_id.into_iter().collect::<Vec<_>>(); let tx = self.tx.clone();
        std::thread::spawn(move || {
            let res = client.create_playlist(&name, &song, None);
            match res {
                Ok(opt) => {
                    if let Some(pl) = opt {
                        if !comment.trim().is_empty() || public {
                            let _ = client.update_playlist(&pl.id, None, Some(&comment), Some(public), &[], &[]);
                        }
                    }
                    let _ = tx.send(BackendMsg::PlaylistMutation { note: StatusNote::success(i18n::t("Playlist created.")), refresh: true });
                }
                Err(e) => { let _ = tx.send(BackendMsg::PlaylistMutation { note: StatusNote::error(i18n::tf("Playlist error: {}", &[&e.to_string()])), refresh: true }); }
            }
        });
    }
    pub fn rename_playlist(&mut self, id: &str, name: impl Into<String>, comment: impl Into<String>, public: bool) {
        let Some(client) = self.client.clone() else { return; };
        let name = name.into(); let comment = comment.into();
        let id = id.to_string(); let tx = self.tx.clone();
        std::thread::spawn(move || {
            let res = client.update_playlist(&id, Some(&name), Some(&comment), Some(public), &[], &[]);
            let note = if res.is_ok() { StatusNote::success(i18n::t("Playlist updated.")) } else { StatusNote::error(i18n::tf("Playlist error: {}", &[&res.unwrap_err().to_string()])) };
            let _ = tx.send(BackendMsg::PlaylistMutation { note, refresh: true });
        });
    }
    pub fn delete_playlist(&mut self, id: &str) {
        let Some(client) = self.client.clone() else { return; };
        let id = id.to_string(); let tx = self.tx.clone();
        std::thread::spawn(move || {
            let res = client.delete_playlist(&id);
            let note = if res.is_ok() { StatusNote::success(i18n::t("Playlist deleted.")) } else { StatusNote::error(i18n::tf("Playlist error: {}", &[&res.unwrap_err().to_string()])) };
            let _ = tx.send(BackendMsg::PlaylistMutation { note, refresh: true });
        });
    }

    // ---- Local listening history / Wrapped ----
    fn listen_threshold_secs(&self) -> f64 {
        let dur = if self.duration_ms > 0 { self.duration_ms as f64 / 1000.0 } else { self.current_song.as_ref().map(|s| s.duration as f64).unwrap_or(0.0) };
        if dur <= 0.0 { 60.0 } else if dur > 60.0 { 60.0 } else { (dur / 2.0).max(1.0) }
    }

    fn begin_listen_session(&mut self, _song: &Song) {
        self.listen_elapsed = 0.0;
        self.listen_last_tick = Some(Instant::now());
        self.listen_song_id = self.current_song.as_ref().map(|s| s.id.clone()).unwrap_or_default();
        self.listen_recorded_index = None;
        self.listen_recorded_secs = 0;
    }

    fn tick_listen_session(&mut self) {
        let now = Instant::now();
        let Some(last) = self.listen_last_tick else {
            self.listen_last_tick = Some(now);
            return;
        };
        self.listen_last_tick = Some(now);
        if !self.playing { return; }
        let Some(song) = self.current_song.clone() else { return; };
        if !song.preview_url.trim().is_empty() {
            // Deezer previews are short samples and should not pollute history.
            return;
        }
        // Reset session when the active song changed without an explicit begin.
        if self.listen_song_id != song.id {
            self.listen_elapsed = 0.0;
            self.listen_recorded_index = None;
            self.listen_recorded_secs = 0;
            self.listen_song_id = song.id.clone();
        }
        if !self.cfg.discord_enabled {
            // Incognito Mode: do not qualify or record local history.
            return;
        }
        let dt = now.saturating_duration_since(last).as_secs_f64().min(1.0);
        self.listen_elapsed += dt;
        let threshold = self.listen_threshold_secs();
        if self.listen_recorded_index.is_none() && self.listen_elapsed >= threshold {
            let played = (self.listen_elapsed.floor() as i32).max(1);
            let rec = PlayRecord {
                song_id: song.id.clone(),
                title: song.title.clone(),
                artist: if song.artist.trim().is_empty() { i18n::t("Unknown Artist").into() } else { song.artist.clone() },
                artist_id: song.artist_id.clone(),
                album: song.album.clone(),
                album_id: song.album_id.clone(),
                genre: song.genre.clone(),
                cover_art: song.cover_art.clone(),
                duration: song.duration,
                played_seconds: played,
                played_at: now_secs(),
            };
            self.history_records.push(rec);
            if self.history_records.len() > 8000 {
                let drain = self.history_records.len() - 8000;
                self.history_records.drain(..drain);
            }
            self.listen_recorded_index = Some(self.history_records.len().saturating_sub(1));
            self.listen_recorded_secs = played;
            save_play_history(&self.play_history_path, &self.history_records);
            self.recompute_wrapped();
            if self.cfg.scrobble_enabled && !song.id.is_empty() && !self.cfg.offline_mode {
                if let Some(client) = self.client.clone() {
                    let id = song.id.clone();
                    std::thread::spawn(move || { let _ = client.scrobble(&id, false); });
                }
            }
        }
    }

    fn update_listen_record(&mut self, completed: bool) -> bool {
        let idx = self.listen_recorded_index;
        let Some(idx) = idx else { return false; };
        let Some(song) = self.current_song.clone() else { return false; };
        let dur = if self.duration_ms > 0 { self.duration_ms as f64 / 1000.0 } else { song.duration as f64 };
        let mut elapsed = self.listen_elapsed;
        if completed && dur > 0.0 { elapsed = dur; }
        if dur > 0.0 && elapsed > dur { elapsed = dur; }
        let played = (elapsed.floor() as i32).max(1);
        if played <= self.listen_recorded_secs { return false; }
        if let Some(rec) = self.history_records.get_mut(idx) {
            rec.played_seconds = played;
            self.listen_recorded_secs = played;
            true
        } else { false }
    }

    fn flush_listen_progress(&mut self) {
        if self.update_listen_record(false) {
            save_play_history(&self.play_history_path, &self.history_records);
            self.recompute_wrapped();
        }
    }

    pub fn finalize_listen_session(&mut self, completed: bool) {
        if self.listen_recorded_index.is_none() {
            self.listen_elapsed = 0.0;
            self.listen_recorded_index = None;
            self.listen_recorded_secs = 0;
            return;
        }
        if self.update_listen_record(completed) {
            save_play_history(&self.play_history_path, &self.history_records);
        }
        self.recompute_wrapped();
        self.listen_elapsed = 0.0;
        self.listen_recorded_index = None;
        self.listen_recorded_secs = 0;
        self.listen_last_tick = None;
    }

    pub fn set_wrapped_kind(&mut self, kind: &str) {
        self.ui.wrapped_kind = if kind == "month" { "month".into() } else { "year".into() };
        {
            use chrono::Datelike;
            let now = chrono::Local::now();
            self.ui.wrapped_ref_year = now.year();
            self.ui.wrapped_ref_month = now.month();
        }
        self.wrapped.kind = self.ui.wrapped_kind.clone();
        self.recompute_wrapped();
    }
    pub fn shift_wrapped_period(&mut self, delta: i32) {
        if delta == 0 { return; }
        use chrono::Datelike;
        let now = chrono::Local::now();
        if self.ui.wrapped_ref_year == 0 { self.ui.wrapped_ref_year = now.year(); self.ui.wrapped_ref_month = now.month(); }
        if self.ui.wrapped_ref_month == 0 { self.ui.wrapped_ref_month = now.month(); }
        if self.ui.wrapped_kind == "month" {
            let mut y = self.ui.wrapped_ref_year;
            let mut m = self.ui.wrapped_ref_month as i32;
            m += delta;
            while m < 1 { m += 12; y -= 1; }
            while m > 12 { m -= 12; y += 1; }
            self.ui.wrapped_ref_year = y;
            self.ui.wrapped_ref_month = m as u32;
        } else {
            self.ui.wrapped_ref_year += delta;
        }
        self.recompute_wrapped();
    }
    pub fn reset_wrapped_period(&mut self) {
        use chrono::Datelike;
        let now = chrono::Local::now();
        self.ui.wrapped_ref_year = now.year();
        self.ui.wrapped_ref_month = now.month();
        self.recompute_wrapped();
    }

    pub fn recompute_wrapped(&mut self) {
        self.wrapped = Self::compute_wrapped(
            &self.history_records,
            &self.ui.wrapped_kind,
            self.ui.wrapped_ref_year,
            self.ui.wrapped_ref_month,
        );
    }

    /// Pure Wrapped aggregation over the listening history. Kept free of UI
    /// state so startup can compute it on a worker thread.
    pub fn compute_wrapped(records: &[PlayRecord], wrapped_kind: &str, ref_year: i32, ref_month: u32) -> WrappedState {
        use chrono::{Datelike, TimeZone};
        let now = chrono::Local::now();
        let year = if ref_year == 0 { now.year() } else { ref_year };
        let month = if ref_month == 0 { now.month() } else { ref_month } as i32;
        let monthly = wrapped_kind == "month";

        #[derive(Default, Clone)]
        struct Agg { id: String, name: String, artist: String, artist_id: String, cover: String, plays: i32, seconds: i32 }
        let mut songs_map: HashMap<String, Agg> = HashMap::new();
        let mut artists_map: HashMap<String, Agg> = HashMap::new();
        let mut albums_map: HashMap<String, Agg> = HashMap::new();
        let mut genres_map: HashMap<String, Agg> = HashMap::new();
        let mut total_plays = 0i32;
        let mut total_secs = 0i64;

        for rec in records {
            let dt = chrono::Local.timestamp_opt(rec.played_at as i64, 0).single();
            let in_period = match dt {
                Some(dt) => dt.year() == year && (!monthly || dt.month() as i32 == month),
                None => false,
            };
            if !in_period { continue; }
            total_plays += 1;
            let secs = if rec.played_seconds > 0 { rec.played_seconds } else if rec.duration > 0 { rec.duration } else { 0 };
            total_secs += secs as i64;
            let artist_name = if rec.artist.trim().is_empty() { i18n::t("Unknown Artist").to_string() } else { rec.artist.trim().to_string() };
            let song_id = rec.song_id.trim().to_string();
            let song_key = if !song_id.is_empty() { format!("id:{}", song_id) } else { format!("name:{}|{}", rec.title.trim(), artist_name) };
            let song_id_disp = if !song_id.is_empty() { song_id } else { format!("{}|{}", rec.title.trim(), artist_name) };
            let e = songs_map.entry(song_key).or_insert_with(|| Agg { id: song_id_disp, name: rec.title.trim().to_string(), artist: artist_name.clone(), artist_id: rec.artist_id.trim().to_string(), cover: rec.cover_art.clone(), ..Default::default() });
            e.plays += 1; e.seconds += secs;
            if e.cover.is_empty() && !rec.cover_art.is_empty() { e.cover = rec.cover_art.clone(); }

            let artist_id = rec.artist_id.trim().to_string();
            let artist_key = if !artist_id.is_empty() { format!("id:{}", artist_id) } else { format!("name:{}", artist_name) };
            let artist_disp = if !artist_id.is_empty() { artist_id } else { artist_name.clone() };
            let e = artists_map.entry(artist_key).or_insert_with(|| Agg { id: artist_disp, name: artist_name.clone(), cover: rec.cover_art.clone(), ..Default::default() });
            e.plays += 1; e.seconds += secs;
            if e.cover.is_empty() && !rec.cover_art.is_empty() { e.cover = rec.cover_art.clone(); }

            let album_name = rec.album.trim().to_string();
            if !album_name.is_empty() {
                let album_id = rec.album_id.trim().to_string();
                let album_key = if !album_id.is_empty() { format!("id:{}", album_id) } else { format!("name:{}\0{}", album_name, artist_name) };
                let album_disp = if !album_id.is_empty() { album_id } else { format!("{}|{}", album_name, artist_name) };
                let e = albums_map.entry(album_key).or_insert_with(|| Agg { id: album_disp, name: album_name.clone(), artist: artist_name.clone(), artist_id: rec.artist_id.trim().to_string(), cover: rec.cover_art.clone(), ..Default::default() });
                e.plays += 1; e.seconds += secs;
                if e.cover.is_empty() && !rec.cover_art.is_empty() { e.cover = rec.cover_art.clone(); }
            }

            let genre_name = rec.genre.trim().to_string();
            if !genre_name.is_empty() {
                let genre_key = format!("name:{}", genre_name.to_lowercase());
                let e = genres_map.entry(genre_key).or_insert_with(|| Agg { id: genre_name.clone(), name: genre_name.clone(), ..Default::default() });
                e.plays += 1; e.seconds += secs;
            }
        }

        fn sorted_aggs(map: HashMap<String, Agg>) -> Vec<Agg> {
            let mut out: Vec<Agg> = map.into_values().collect();
            out.sort_by(|a, b| {
                b.plays.cmp(&a.plays)
                    .then(b.seconds.cmp(&a.seconds))
                    .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                    .then_with(|| a.artist.to_lowercase().cmp(&b.artist.to_lowercase()))
                    .then_with(|| a.id.cmp(&b.id))
            });
            out
        }

        fn personality_for_genre(genre: &str) -> String {
            if genre.trim().is_empty() { return "The Explorer".into(); }
            let terms: &[(&str, f64)] = &[
                ("ambient", 0.15), ("classical", 0.18), ("piano", 0.2), ("acoustic", 0.22), ("folk", 0.25),
                ("ballad", 0.22), ("lo-fi", 0.24), ("lofi", 0.24), ("chill", 0.25), ("sleep", 0.15),
                ("meditation", 0.12), ("new age", 0.15), ("soundtrack", 0.3), ("jazz", 0.32), ("blues", 0.35),
                ("country", 0.32), ("soul", 0.38), ("r&b", 0.42), ("rnb", 0.42), ("indie", 0.48),
                ("pop", 0.52), ("rock", 0.65), ("funk", 0.68), ("disco", 0.72), ("hip-hop", 0.78),
                ("hip hop", 0.78), ("rap", 0.78), ("trap", 0.76), ("electronic", 0.8), ("electronica", 0.8),
                ("house", 0.85), ("techno", 0.88), ("trance", 0.85), ("edm", 0.9), ("dance", 0.85),
                ("metal", 0.92), ("punk", 0.9), ("hardcore", 0.95), ("dubstep", 0.88), ("drum and bass", 0.9), ("dnb", 0.9),
            ];
            let g = genre.to_lowercase();
            let mut sum = 0.0; let mut count = 0;
            for (term, value) in terms { if g.contains(term) { sum += value; count += 1; } }
            let energy = if count == 0 { 0.5 } else { sum / count as f64 };
            if energy < 0.3 { "The Calm Listener" } else if energy < 0.55 { "The Easy Rider" } else if energy < 0.75 { "The Groover" } else { "The Energizer" }.to_string()
        }

        let unique_songs = songs_map.len() as i32;
        let unique_artists = artists_map.len() as i32;
        let unique_albums = albums_map.len() as i32;
        let unique_genres = genres_map.len() as i32;

        let top_songs_all = sorted_aggs(songs_map);
        let top_artists_all = sorted_aggs(artists_map);
        let top_albums_all = sorted_aggs(albums_map);
        let top_genres_all = sorted_aggs(genres_map);

        let top_songs_detail: Vec<WrappedSong> = top_songs_all.iter().take(10).map(|a| WrappedSong { id: a.id.clone(), name: a.name.clone(), artist: a.artist.clone(), artist_id: a.artist_id.clone(), cover_art: a.cover.clone(), plays: a.plays, seconds: a.seconds }).collect();
        let top_artists_detail: Vec<WrappedArtist> = top_artists_all.iter().take(10).map(|a| WrappedArtist { id: a.id.clone(), name: a.name.clone(), cover_art: a.cover.clone(), plays: a.plays, seconds: a.seconds }).collect();
        let top_albums_detail: Vec<WrappedAlbum> = top_albums_all.iter().take(10).map(|a| WrappedAlbum { id: a.id.clone(), name: a.name.clone(), artist: a.artist.clone(), artist_id: a.artist_id.clone(), cover_art: a.cover.clone(), plays: a.plays, seconds: a.seconds }).collect();
        let top_genres_detail: Vec<WrappedGenre> = top_genres_all.iter().take(10).map(|a| WrappedGenre { id: a.id.clone(), name: a.name.clone(), plays: a.plays, seconds: a.seconds }).collect();
        let top_songs: Vec<(String, String, i32)> = top_songs_detail.iter().map(|x| (x.name.clone(), x.artist.clone(), x.plays)).collect();
        let top_artists: Vec<(String, i32)> = top_artists_detail.iter().map(|x| (x.name.clone(), x.plays)).collect();
        let top_albums: Vec<(String, String, i32)> = top_albums_detail.iter().map(|x| (x.name.clone(), x.artist.clone(), x.plays)).collect();
        let top_genres: Vec<(String, i32)> = top_genres_detail.iter().map(|x| (x.name.clone(), x.plays)).collect();
        let favorite_genre = top_genres_detail.first().map(|x| x.name.clone()).unwrap_or_default();
        let favorite_artist = top_artists_detail.first().map(|x| x.name.clone()).unwrap_or_default();
        let personality = personality_for_genre(&favorite_genre);

        WrappedState {
            kind: wrapped_kind.to_string(), year, month,
            total_plays, total_minutes: (total_secs / 60) as i32, total_duration_seconds: total_secs as i32,
            has_data: total_plays > 0,
            unique_songs, unique_artists, unique_albums, unique_genres,
            favorite_genre, favorite_artist, personality,
            top_songs, top_artists, top_albums, top_genres,
            top_songs_detail, top_artists_detail, top_albums_detail, top_genres_detail,
        }
    }

    pub fn regenerate_mixes(&mut self) {
        self.mixes_nonce = self.mixes_nonce.wrapping_add(1);
        self.mixes_ready = false;
        self.mixes_loading = false;
        self.mixes.clear();
        // Cancels any older in-flight result before requesting a fresh one.
        self.generate_mixes();
    }
    pub fn generate_mixes(&mut self) {
        if self.mixes_ready || self.mixes_loading || self.library_songs.is_empty() { return; }
        let Some(snapshot) = self.library_snapshot.clone() else { return; };
        if snapshot.songs.is_empty() { return; }
        let mut seed = self.current_server().map(|s| if s.id.is_empty() { s.url.clone() } else { s.id.clone() }).unwrap_or_else(|| "aura".into());
        if self.mixes_nonce > 0 {
            seed = format!("{}:{}", seed, self.mixes_nonce);
        }
        self.mixes_job_seq = self.mixes_job_seq.wrapping_add(1);
        let seq = self.mixes_job_seq;
        let nonce = self.mixes_nonce;
        let prefs = self.cfg.mix_preferences.clone();
        let newest = self.home.newest.clone();
        let recent = self.home.recent.clone();
        let frequent = self.home.frequent.clone();
        let tx = self.tx.clone();
        self.mixes_loading = true;
        let spawned = std::thread::Builder::new()
            .name("aurora-mixes".into())
            .spawn(move || {
                let mixes = discover::generate(
                    &snapshot.songs,
                    &prefs,
                    &newest,
                    &recent,
                    &frequent,
                    &seed,
                );
                let _ = tx.send(BackendMsg::MixesGenerated { seq, nonce, mixes });
            });
        if spawned.is_err() {
            self.mixes_loading = false;
        }
    }

    fn radar_store_path(&self) -> PathBuf {
        radar_store_path_for(&self.paths, &self.cfg)
    }

    fn radar_save_store(&self, releases: &[RadarRelease], in_library: &HashSet<String>, fetched_at: &str) {
        let mut base = std::fs::read(self.radar_store_path()).ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        base.insert("version".into(), serde_json::json!(1));
        let server_id = self.current_server().map(|s| s.id.clone()).unwrap_or_default();
        base.insert("server_id".into(), serde_json::json!(server_id));
        base.insert("loaded".into(), serde_json::json!(true));
        base.insert("fetched_at".into(), serde_json::json!(fetched_at));
        base.insert("matched_at".into(), serde_json::json!(now_rfc3339()));
        let rels: Vec<serde_json::Value> = releases.iter().map(|r| {
            serde_json::json!({
                "id": r.id, "title": r.title,
                "artist": {"id": r.artist_id, "name": r.artist_name},
                "released": r.released, "type": r.kind, "cover": r.cover, "link": r.link
            })
        }).collect();
        base.insert("releases".into(), serde_json::Value::Array(rels));
        let mut inlib = serde_json::Map::new();
        for id in in_library { inlib.insert(id.clone(), serde_json::json!([])); }
        base.insert("in_library".into(), serde_json::Value::Object(inlib));
        base.insert("lacking".into(), serde_json::json!({}));
        base.insert("hidden".into(), serde_json::Value::Array(self.radar_hidden.iter().map(|s| serde_json::json!(s)).collect()));
        let unf: Vec<serde_json::Value> = self.radar_unfollowed.iter().map(|a| serde_json::json!({"id": a.id, "name": a.name})).collect();
        base.insert("unfollowed".into(), serde_json::Value::Array(unf));
        if let Ok(bytes) = serde_json::to_vec_pretty(&serde_json::Value::Object(base)) {
            let path = self.radar_store_path();
            if let Some(parent) = path.parent() { let _ = std::fs::create_dir_all(parent); }
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, &bytes).is_ok() { let _ = std::fs::rename(&tmp, &path); }
        }
    }

    fn radar_save_overrides(&self) {
        let path = self.radar_store_path();
        let mut base = std::fs::read(&path).ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        base.insert("version".into(), serde_json::json!(1));
        base.insert("hidden".into(), serde_json::Value::Array(self.radar_hidden.iter().map(|s| serde_json::json!(s)).collect()));
        let unf: Vec<serde_json::Value> = self.radar_unfollowed.iter().map(|a| serde_json::json!({"id": a.id, "name": a.name})).collect();
        base.insert("unfollowed".into(), serde_json::Value::Array(unf));
        if let Ok(bytes) = serde_json::to_vec_pretty(&serde_json::Value::Object(base)) {
            if let Some(parent) = path.parent() { let _ = std::fs::create_dir_all(parent); }
            let _ = std::fs::write(&path, bytes);
        }
    }

    fn apply_radar_store(&mut self, data: RadarStoreData) {
        self.radar_releases = data.releases;
        self.radar_in_library = data.in_library;
        self.radar_hidden = data.hidden;
        self.radar_unfollowed = data.unfollowed;
        self.radar_loaded = data.loaded;
        if !self.radar_loading {
            self.radar_error.clear();
        }
        self.radar_track_lists.clear(); self.radar_track_loading.clear(); self.radar_track_errors.clear();
    }

    pub fn load_radar_store(&mut self) {
        self.radar_releases.clear(); self.radar_in_library.clear(); self.radar_error.clear();
        self.radar_hidden.clear(); self.radar_unfollowed.clear();
        self.radar_loaded = false; self.radar_loading = false; self.radar_auto_requested = false;
        self.radar_track_lists.clear(); self.radar_track_loading.clear(); self.radar_track_errors.clear();
        self.radar_store_seq += 1;
        let seq = self.radar_store_seq;
        let path = self.radar_store_path();
        let tx = self.tx.clone();
        let _ = std::thread::Builder::new()
            .name("aurora-radar-store".into())
            .spawn(move || {
                let data = load_radar_store_data(&path);
                let _ = tx.send(BackendMsg::RadarStoreLoaded { seq, data });
            });
    }

    pub fn radar_hide_release(&mut self, id: &str) {
        self.radar_hidden.insert(id.to_string());
        self.radar_releases.retain(|r| r.id != id);
        if self.ui.radar_release_id == id { self.ui.radar_release_id.clear(); }
        self.radar_save_overrides();
    }

    pub fn radar_unfollow_artist(&mut self, artist: &ArtistRef) {
        let exists = self.radar_unfollowed.iter().any(|a| (!artist.id.is_empty() && a.id == artist.id) || (!artist.name.is_empty() && a.name.trim().to_lowercase() == artist.name.trim().to_lowercase()));
        if !exists && (!artist.id.is_empty() || !artist.name.is_empty()) {
            self.radar_unfollowed.push(artist.clone());
        }
        let aid = artist.id.clone();
        let key = artist.name.trim().to_lowercase();
        self.radar_releases.retain(|r| !((!aid.is_empty() && r.artist_id == aid) || (!key.is_empty() && r.artist_name.trim().to_lowercase() == key)));
        if !self.radar_releases.iter().any(|r| r.id == self.ui.radar_release_id) { self.ui.radar_release_id.clear(); }
        self.radar_save_overrides();
    }

    pub fn maybe_auto_refresh_radar(&mut self) {
        if !self.connected || !self.cfg.radar_enabled || self.radar_loading || self.radar_auto_requested {
            return;
        }
        if self.radar_loaded && !self.radar_releases.is_empty() {
            return;
        }
        self.radar_auto_requested = true;
        self.refresh_radar();
    }

    pub fn refresh_radar(&mut self) {
        if !self.cfg.radar_enabled { self.set_note_info(i18n::t("Radar is disabled.")); return; }
        if self.radar_loading { return; }
        self.radar_auto_requested = true;
        self.radar_loading = true;
        self.radar_error.clear();
        let tx = self.tx.clone();
        let songs = self.library_songs.clone();
        let albums = self.library_albums.clone();
        let records = self.history_records.clone();
        let hidden = self.radar_hidden.clone();
        let unfollowed = self.radar_unfollowed.clone();
        let previous = self.radar_releases.clone();
        std::thread::spawn(move || {
            let result = fetch_radar_releases(&songs, &albums, &records, &hidden, &unfollowed, &previous);
            let _ = tx.send(BackendMsg::RadarRefreshDone { result });
        });
    }

    pub fn ensure_radar_tracks(&mut self, id: &str) {
        if id.trim().is_empty() { return; }
        if self.radar_track_lists.contains_key(id) || self.radar_track_loading.contains(id) || self.radar_track_errors.contains_key(id) { return; }
        self.radar_track_loading.insert(id.to_string());
        let id_owned = id.to_string();
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = (|| -> Result<Vec<RadarTrack>, String> {
                let client = reqwest::blocking::Client::builder().timeout(Duration::from_secs(15)).build().map_err(|e| e.to_string())?;
                let url = format!("https://api.deezer.com/album/{}/tracks?limit=200", id_owned);
                let resp = client.get(&url).send().map_err(|e| e.to_string())?;
                let val: serde_json::Value = resp.json().map_err(|e| e.to_string())?;
                if let Some(err) = val.get("error").and_then(|v| v.get("message")).and_then(|v| v.as_str()) {
                    return Err(err.to_string());
                }
                let mut out = Vec::new();
                if let Some(data) = val.get("data").and_then(|v| v.as_array()) {
                    for t in data {
                        out.push(RadarTrack {
                            id: t.get("id").and_then(|v| v.as_i64()).unwrap_or(0),
                            title: t.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                            duration: t.get("duration").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
                            preview: t.get("preview").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                            artist: t.pointer("/artist/name").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                            track_position: t.get("track_position").and_then(|v| v.as_i64()).unwrap_or(0) as i32,
                        });
                    }
                }
                Ok(out)
            })();
            let _ = tx.send(BackendMsg::RadarTracksLoaded { id: id_owned, result });
        });
    }

    fn handle_backend(&mut self, ctx: &egui::Context) {
        let msgs: Vec<BackendMsg> = self.rx.try_iter().collect();
        let had_msgs = !msgs.is_empty();
        for msg in msgs {
            match msg {
                BackendMsg::StartupData { secrets, history_records, downloads, download_raw, wrapped, radar } => {
                    self.secrets = secrets;
                    self.history_records = history_records;
                    self.downloads = downloads;
                    self.download_raw = download_raw;
                    self.wrapped = wrapped;
                    self.apply_radar_store(radar);
                    self.startup_loaded = true;
                }
                BackendMsg::MprisStarted(server) => { self.mpris = server; }
                BackendMsg::RadarStoreLoaded { seq, data } => {
                    if seq == self.radar_store_seq { self.apply_radar_store(data); }
                }
                BackendMsg::LibraryCacheLoaded { seq, songs, albums } => {
                    if seq == self.prefetch_seq {
                        self.library_songs = songs;
                        self.library_albums = albums;
                        self.songs_loaded = !self.library_songs.is_empty();
                        self.albums_loaded = !self.library_albums.is_empty();
                        self.library_rev = self.library_rev.wrapping_add(1);
                    }
                }
                BackendMsg::PingDone { server_id, result } => {
                    if self.cfg.current_server == server_id || self.cfg.current_server.is_empty() {
                        match result {
                            Ok(()) => {
                                self.connected = true; self.connecting = false; self.connect_error.clear(); self.set_note(String::new());
                                self.load_radar_store();
                                self.resume_waiting_downloads();
                                self.load_home(); self.load_playlists(); self.start_prefetch();
                                self.maybe_auto_refresh_radar();
                            }
                            Err(e) => { self.connected = false; self.connecting = false; self.connect_error = e.clone(); self.set_note_error_scoped(e, NoteScope::Servers); }
                        }
                    } else {
                        match result {
                            Ok(()) => self.set_note_success_scoped(i18n::t("Server ping OK."), NoteScope::Servers),
                            Err(e) => self.set_note_error_scoped(i18n::tf("Server ping failed: {}", &[&e]), NoteScope::Servers),
                        }
                    }
                }
                BackendMsg::HomeLoaded { seq, newest, recent, frequent, random, error } => {
                    if seq == self.home_seq {
                        self.home.loading = false; self.home.loaded = true; self.home.newest = newest; self.home.recent = recent; self.home.frequent = frequent; self.home.random = random;
                        self.home.error = error.unwrap_or_default();
                    }
                }
                BackendMsg::StarredLoaded(s) => { self.apply_starred(s); }
                BackendMsg::StarredRefreshed { seq, rev, result } => {
                    if self.favorites_refresh_active == Some(seq) {
                        self.favorites_refresh_active = None;
                        if rev == self.favorites_rev {
                            if let Ok(s) = result {
                                self.apply_starred(s);
                            }
                        }
                    }
                }
                BackendMsg::ArtistsLoaded(a) => { self.library_artists = a; self.artists_loaded = true; }
                BackendMsg::PlaylistsLoaded(res) => {
                    self.playlists_loading = false;
                    match res { Ok(p) => { self.playlists = p; self.playlists_loaded = true; self.playlists_error.clear(); }, Err(e) => { self.playlists_error = e; } }
                }
                BackendMsg::AlbumsPage(mut a) => { self.library_albums.append(&mut a); }
                BackendMsg::LibraryDelta { songs, albums } => {
                    for album in albums {
                        if !album.id.is_empty() {
                            if let Some(existing) = self.library_albums.iter_mut().find(|a| a.id == album.id) {
                                *existing = album;
                                continue;
                            }
                        }
                        self.library_albums.push(album);
                    }
                    let mut known: HashSet<String> = self.library_songs.iter().map(|s| s.id.clone()).filter(|id| !id.is_empty()).collect();
                    for song in songs {
                        if song.id.is_empty() || known.insert(song.id.clone()) {
                            self.library_songs.push(song);
                        }
                    }
                    self.library_rev = self.library_rev.wrapping_add(1);
                }
                BackendMsg::PrefetchAlbumsDone => { self.albums_loaded = true; }
                BackendMsg::SongsPage(mut s) => {
                    self.library_songs.append(&mut s);
                    self.library_rev = self.library_rev.wrapping_add(1);
                }
                BackendMsg::PrefetchSongsDone { complete, snapshot } => {
                    self.songs_loaded = true;
                    self.library_snapshot = Some(snapshot.clone());
                    self.mixes_loading = false;
                    self.generate_mixes();
                    if complete {
                        self.save_library_cache(snapshot);
                    }
                }
                BackendMsg::MixesGenerated { seq, nonce, mixes } => {
                    if seq == self.mixes_job_seq && nonce == self.mixes_nonce {
                        self.mixes = mixes;
                        self.mixes_ready = true;
                        self.mixes_loading = false;
                    }
                }
                BackendMsg::SearchDone { seq, query, result } => {
                    if seq == self.search_seq && query == self.search.query {
                        self.search.loading = false; self.search.loaded = true;
                        match result { Ok(r) => { self.search.result = r; self.search.error.clear(); }, Err(e) => { self.search.error = e; } }
                    }
                }
                BackendMsg::DetailAlbum { id, result } => {
                    if self.detail.id == id { self.detail.loading = false; match result { Ok(a) => self.detail.album = Some(a), Err(e) => self.detail.error = e } }
                }
                BackendMsg::DetailArtist { id, result } => {
                    if self.detail.id == id { self.detail.loading = false; match result { Ok(a) => self.detail.artist = Some(a), Err(e) => self.detail.error = e } }
                }
                BackendMsg::DetailPlaylist { id, result } => {
                    if self.detail.id == id { self.detail.loading = false; match result { Ok(p) => self.detail.playlist = Some(p), Err(e) => self.detail.error = e } }
                }
                BackendMsg::PlayAlbumLoaded { result, shuffle, .. } => {
                    if let Ok(a) = result { self.play_list(&a.songs, 0, shuffle); }
                }
                BackendMsg::PlayArtistLoaded { result, .. } => {
                    if let Ok(songs) = result { self.play_list(&songs, 0, false); } else if let Err(e) = result { self.set_note_error(e); }
                }
                BackendMsg::LyricsDone { track_key, result } => {
                    if self.lyrics.track_key == track_key {
                        self.lyrics.loading = false;
                        match result {
                            Ok(doc) => {
                                self.lyrics.doc = doc;
                                self.lyrics.message.clear();
                                self.update_lyrics_active();
                                if self.lyrics.doc.lines.is_empty() {
                                    self.cancel_translation_in_flight();
                                    self.lyrics.translation_cache_key.clear();
                                    self.lyrics.translation.clear();
                                    self.lyrics.translation_error.clear();
                                } else {
                                    self.load_translation_cache_if_needed();
                                }
                            }
                            Err(e) => { self.lyrics.message = e; }
                        }
                    }
                }
                BackendMsg::LyricsTranslationDone { track_key, seq, result } => {
                    if self.lyrics.track_key == track_key && self.lyrics.translation_seq == seq {
                        let token = self.lyrics.translation_cancel.take();
                        let active = token.as_ref().is_some_and(|t| !t.load(Ordering::Relaxed));
                        self.lyrics.translation_loading = false;
                        if active {
                            match result {
                                Ok(lines) => {
                                    let song = self.current_song.clone();
                                    let target = crate::translation::target_language().0;
                                    let identity = song.as_ref().map(|song| {
                                        self.translation_cache_identity(song, &target)
                                    });
                                    let cancelled = token
                                        .as_ref()
                                        .is_some_and(|t| t.load(Ordering::Relaxed));
                                    if cancelled {
                                        // Cancelled before storing: drop the result.
                                    } else if let (Some(song), Some((expected_key, fingerprint))) =
                                        (song, identity)
                                    {
                                        if expected_key != self.lyrics.translation_cache_key {
                                            // Lyrics or language changed while the request ran.
                                        } else {
                                            for (original, translation) in lines {
                                                self.lyrics.translation.insert(original, translation);
                                            }
                                            self.lyrics.translation_error.clear();
                                            let stored = crate::translation::store_cached(
                                                &self.paths.cache_dir,
                                                &song.id,
                                                &song.title,
                                                &song.artist,
                                                &song.album,
                                                song.duration,
                                                &target,
                                                &fingerprint,
                                                &self.lyrics.translation,
                                            );
                                            if let Err(err) = stored {
                                                self.append_log(format!(
                                                    "Translation cache save failed: {}",
                                                    err
                                                ));
                                            }
                                        }
                                    }
                                }
                                Err(e) => {
                                    self.lyrics.translation_error = e.clone();
                                    self.set_note_error_scoped(
                                        i18n::tf("Translation error: {}", &[&e]),
                                        NoteScope::Gemini,
                                    );
                                }
                            }
                        }
                    }
                }
                BackendMsg::PlaylistMutation { note, refresh } => { self.apply_status_note(note); if refresh { self.load_playlists(); } }
                BackendMsg::FavoriteDone { kind, id, starred, result } => {
                    match result {
                        Ok(()) => self.schedule_favorites_refresh(),
                        Err(e) => {
                            self.set_note_error(i18n::tf("Could not update favorite: {}", &[&e]));
                            match kind.as_str() { "song" => { self.fav_overrides.insert(id, !starred); }, "album" => { self.album_fav_overrides.insert(id, !starred); }, _ => { self.artist_fav_overrides.insert(id, !starred); } }
                        }
                    }
                }
                BackendMsg::GenresLoaded(g) => self.ui.available_genres = g,
                BackendMsg::MusicFoldersLoaded(f) => self.ui.music_folders = f,
                BackendMsg::Note(n) => self.apply_status_note(n),
                BackendMsg::Audio(ev) => self.handle_audio_event(ev),
                BackendMsg::TrackStarted { duration_ms } => { self.duration_ms = duration_ms; self.track_loaded = true; }
                BackendMsg::DownloadProgress { id, progress, done, total } => {
                    if let Some(j) = self.downloads.iter_mut().find(|j| j.id == id) {
                        if ui_status_to_go(&j.status) == "downloading" || ui_status_to_go(&j.status) == "waiting" {
                            j.status = "downloading".into();
                        }
                        j.progress = progress;
                    }
                    if let Some(obj) = self.download_raw.get_mut(&id).and_then(|v| v.as_object_mut()) {
                        if total > 0 { obj.insert("total_bytes".into(), serde_json::json!(total)); }
                        if done > 0 { obj.insert("done_bytes".into(), serde_json::json!(done)); }
                    }
                }
                BackendMsg::DownloadDone { id, result } => {
                    self.download_cancel.remove(&id);
                    let mut changed = false;
                    let mut completed_now = false;
                    let mut failed_now: Option<String> = None;
                    if let Some(j) = self.downloads.iter_mut().find(|j| j.id == id) {
                        let st = ui_status_to_go(&j.status).to_string();
                        match result {
                            Ok(()) => {
                                if st != "paused" && st != "cancelled" {
                                    j.status = "completed".into();
                                    j.progress = 1.0;
                                    j.error.clear();
                                    completed_now = true;
                                    changed = true;
                                }
                            }
                            Err(e) => {
                                if st != "paused" && st != "cancelled" {
                                    j.status = "failed".into();
                                    j.error = e;
                                    failed_now = Some(j.error.clone());
                                    changed = true;
                                }
                            }
                        }
                    }
                    let _ = failed_now;
                    if completed_now {
                        let fp = self.download_raw.get(&id).and_then(|r| r.get("file_path")).and_then(|v| v.as_str()).map(PathBuf::from);
                        if let Some(fp) = fp {
                            let size = std::fs::metadata(&fp).map(|m| m.len()).unwrap_or(0);
                            if let Some(obj) = self.download_raw.get_mut(&id).and_then(|v| v.as_object_mut()) {
                                obj.insert("total_bytes".into(), serde_json::json!(size));
                                obj.insert("done_bytes".into(), serde_json::json!(size));
                            }
                        }
                    }
                    if changed { self.save_downloads_file(); }
                }
                BackendMsg::DownloadSongs(songs) => {
                    for s in songs { self.download_song(&s); }
                }
                BackendMsg::UpdateChecked => {}
                BackendMsg::UpdateCheckDone { result } => {
                    self.ui.about_update_checking = false;
                    match result {
                        Ok(Some(rel)) => {
                            self.update_release = Some(rel);
                            self.ui.update_modal_open = true;
                            self.update_downloading = false;
                            self.update_progress = 0;
                            self.update_error.clear();
                            self.ui.about_update_status.clear();
                            self.ui.about_update_status_error = false;
                        }
                        Ok(None) => {
                            if !self.update_downloading {
                                self.update_release = None;
                            }
                            self.ui.about_update_status =
                                i18n::t("Latest version is already installed.").into();
                            self.ui.about_update_status_error = false;
                        }
                        Err(e) => {
                            self.ui.about_update_status =
                                i18n::tf("Update check failed: {}", &[&e]);
                            self.ui.about_update_status_error = true;
                        }
                    }
                }
                BackendMsg::UpdateAvailable(rel) => {
                    if self.update_release.is_none() {
                        self.update_release = Some(rel);
                        self.ui.update_modal_open = true;
                        self.update_downloading = false;
                        self.update_progress = 0;
                        self.update_error.clear();
                    }
                }
                BackendMsg::UpdateProgress { percent } => {
                    if self.update_downloading {
                        self.update_progress = percent;
                    }
                }
                BackendMsg::UpdateInstalled => {
                    self.update_downloading = false;
                    self.ui.update_modal_open = false;
                    self.update_quit_requested = true;
                }
                BackendMsg::UpdateFailed(err) => {
                    self.update_downloading = false;
                    self.update_progress = 0;
                    self.update_error = err;
                }
                BackendMsg::DiscordArtResolved { key, url } => {
                    if self.discord_art_key == key {
                        self.discord_art_url = url;
                    }
                }
                BackendMsg::RadarTracksLoaded { id, result } => {
                    self.radar_track_loading.remove(&id);
                    match result {
                        Ok(tracks) => { self.radar_track_errors.remove(&id); self.radar_track_lists.insert(id, tracks); }
                        Err(e) => { self.radar_track_errors.insert(id, e); }
                    }
                }
                BackendMsg::LyricsServerTested { result } => {
                    self.lyrics_server_testing = false;
                    match result {
                        Ok(()) => { self.lyrics_server_check_ok = true; self.lyrics_server_check_error.clear(); self.set_note_success(i18n::t("Lyrics server connected.")); }
                        Err(e) => { self.lyrics_server_check_ok = false; self.lyrics_server_check_error = e.clone(); self.set_note_error(e); }
                    }
                }
                BackendMsg::RadarRefreshDone { result } => {
                    self.radar_loading = false;
                    match result {
                        Ok((releases, in_library)) => {
                            self.radar_error.clear();
                            self.radar_loaded = true;
                            self.radar_in_library = in_library;
                            self.radar_releases = releases;
                            if !self.radar_releases.iter().any(|r| r.id == self.ui.radar_release_id) { self.ui.radar_release_id.clear(); }
                            let fetched = now_rfc3339();
                            let rels = self.radar_releases.clone();
                            let inlib = self.radar_in_library.clone();
                            self.radar_save_store(&rels, &inlib, &fetched);
                            self.set_note_info(i18n::tf("Radar: {} releases.", &[&self.radar_releases.len().to_string()]));
                        }
                        Err(e) => { self.radar_error = e; }
                    }
                }
            }
        }
        if had_msgs { ctx.request_repaint(); }
    }

    fn handle_audio_event(&mut self, ev: AudioEvent) {
        match ev {
            AudioEvent::Loaded { duration_ms } => {
                self.track_loaded = true;
                if duration_ms > 0 { self.duration_ms = duration_ms; } else if let Some(s) = &self.current_song { self.duration_ms = s.duration as i64 * 1000; }
            }
            AudioEvent::Failed(e) => { self.set_note_error(i18n::tf("Playback error: {}", &[&e])); self.playing = false; }
            AudioEvent::TrackEnded => {
                let qualified = self.listen_recorded_index.is_some();
                self.finalize_listen_session(true);
                if let Some(song) = self.current_song.clone() {
                    if self.cfg.scrobble_enabled && qualified && self.cfg.discord_enabled && !song.id.is_empty() && !self.cfg.offline_mode {
                        if let Some(client) = self.client.clone() {
                            let id = song.id.clone();
                            std::thread::spawn(move || { let _ = client.scrobble(&id, true); });
                        }
                    }
                }
                self.next_track();
            }
        }
    }

    fn update_misc(&mut self, ctx: &egui::Context) {
        // Now Playing transition alpha.
        let now = ctx.input(|i| i.time);
        let dt = (now - self.ui.np_last_time).clamp(0.0, 0.2) as f32;
        self.ui.np_last_time = now;
        let target = if self.ui.now_playing_open { 1.0 } else { 0.0 };
        if self.ui.np_alpha < target { self.ui.np_alpha = (self.ui.np_alpha + dt / 0.28).min(1.0); }
        else if self.ui.np_alpha > target { self.ui.np_alpha = (self.ui.np_alpha - dt / 0.28).max(0.0); }
        if (self.ui.np_alpha - target).abs() > 0.001 { ctx.request_repaint_after(Duration::from_millis(16)); }
        self.poll_favorites_refresh(ctx);

        // Discord Rich Presence (also gated by Incognito Mode = !discord_enabled).
        if self.cfg.discord_enabled && self.discord.is_none() {
            self.discord = Some(crate::discord::DiscordRpc::start(&self.cfg.discord_client_id));
            self.discord_art_key.clear();
            self.discord_art_url.clear();
        } else if !self.cfg.discord_enabled && self.discord.is_some() {
            if let Some(d) = self.discord.take() { d.stop(); }
            self.discord_art_key.clear();
            self.discord_art_url.clear();
        }
        self.last_discord_enabled = self.cfg.discord_enabled;
        let discord_activity = if self.cfg.discord_enabled {
            if let Some(song) = self.current_song.as_ref().filter(|_| self.track_loaded).cloned() {
                let cover_id = song.cover_id();
                if self.discord_art_key != cover_id {
                    self.discord_art_key = cover_id.clone();
                    self.discord_art_url.clear();
                    let key = cover_id.clone();
                    let client = self.client.clone();
                    let art_song = song.clone();
                    let lastfm_key = self
                        .secrets
                        .get("_app")
                        .map(|s| s.lastfm_api_key.trim().to_string())
                        .unwrap_or_default();
                    let tx = self.tx.clone();
                    std::thread::spawn(move || {
                        let mut url = String::new();
                        if let Some(c) = &client {
                            if let Ok(u) = c.get_album_info_image(&art_song.album_id) {
                                url = u;
                            }
                        }
                        if url.is_empty() && !lastfm_key.is_empty() {
                            url = fetch_lastfm_album_image(&lastfm_key, &art_song);
                        }
                        let _ = tx.send(BackendMsg::DiscordArtResolved { key, url });
                    });
                }
                let title = if song.title.trim().is_empty() { i18n::t("Unknown title").to_string() } else { song.title.clone() };
                let artist = if song.artist.trim().is_empty() { i18n::t("Unknown artist").to_string() } else { song.artist.clone() };
                let album = if song.album.trim().is_empty() { title.clone() } else { song.album.clone() };
                let art = if self.discord_art_url.trim().is_empty() { "icon".to_string() } else { self.discord_art_url.clone() };
                let dur = if self.duration_ms > 0 { self.duration_ms } else { song.duration as i64 * 1000 };
                let pos = self.audio_position_ms().max(0);
                let now_ms = chrono::Utc::now().timestamp_millis();
                let (start_ms, end_ms) = if self.playing && dur > 0 {
                    let start = ((now_ms - pos) / 1000) * 1000;
                    (start, start + dur)
                } else { (0, 0) };
                let (small_image, small_text) = if self.playing { ("playing", i18n::t("Playing")) } else { ("paused", i18n::t("Paused")) };
                Some(crate::discord::DiscordActivity {
                    details: title,
                    state: artist,
                    large_image: art,
                    large_image_text: album,
                    small_image: small_image.into(),
                    small_image_text: small_text.into(),
                    start_ms,
                    end_ms,
                    kind: 2,
                    status_display_type: 2,
                })
            } else { None }
        } else { None };
        if let Some(d) = &self.discord {
            d.set_activity(discord_activity);
        }

        // MPRIS media controls (Linux D-Bus).
        let actions = self.mpris.as_ref().map(|m| m.drain_actions()).unwrap_or_default();
        for action in actions {
            use crate::mpris::MprisAction as A;
            match action {
                A::Play => {
                    if !self.playing {
                        if self.track_loaded { self.audio.play(); self.playing = true; }
                        else if self.current_song.is_some() || !self.queue.is_empty() { self.play_current(); }
                    }
                }
                A::Pause => self.pause(),
                A::PlayPause => self.toggle_play(),
                A::Next => self.next_track(),
                A::Previous => self.prev_track(),
                A::Stop => self.pause(),
                A::Seek(off) => { let t = self.audio_position_ms() + off; self.seek_ms(t.max(0)); }
                A::SetPosition(ms) => self.seek_ms(ms.max(0)),
                A::SetVolume(percent) => {
                    let gain = percent.clamp(0.0, 1.0).powi(3) as f32;
                    self.set_volume(gain);
                }
                A::SetShuffle(on) => { if self.shuffle != on { self.toggle_shuffle(); } }
                A::SetLoop(status) => {
                    let rep = match status.as_str() { "Track" => "one", "Playlist" => "all", _ => "off" };
                    if self.repeat != rep {
                        self.repeat = rep.to_string();
                        self.cfg.repeat = self.repeat.clone();
                        self.persist_config();
                    }
                }
                A::OpenUri(uri) => {
                    if uri.starts_with("http://") || uri.starts_with("https://") || uri.starts_with("file://") {
                        crate::platform::open_external(&uri);
                    }
                }
            }
        }
        if self.mpris.is_some() {
            // MPRIS clients read artwork from the on-disk cover cache. Make
            // sure a high-resolution 640px rendition is available instead of
            // exposing only the small player-bar thumbnail.
            if let Some(cover_id) = self.current_song.as_ref().map(|s| s.cover_id()) {
                if !cover_id.is_empty() {
                    let _ = self.images.cover(ctx, &cover_id, 340.0);
                }
            }
        }
        if let Some(m) = &self.mpris {
            let song = self.current_song.clone();
            let cover_id = song.as_ref().map(|s| s.cover_id()).unwrap_or_default();
            let dur = if self.duration_ms > 0 { self.duration_ms } else { song.as_ref().map(|s| s.duration as i64 * 1000).unwrap_or(0) };
            let pos = self.audio_position_ms();
            let stopped = song.is_none() || (!self.playing && !self.track_loaded);
            let mstate = crate::mpris::MprisState {
                playing: self.playing,
                stopped,
                has_song: song.is_some(),
                song_id: song.as_ref().map(|s| s.id.clone()).unwrap_or_default(),
                title: song.as_ref().map(|s| s.title.clone()).unwrap_or_default(),
                artist: song.as_ref().map(|s| s.artist.clone()).unwrap_or_default(),
                album: song.as_ref().map(|s| s.album.clone()).unwrap_or_default(),
                duration_ms: dur,
                position_ms: pos,
                volume_percent: self.cfg.volume.clamp(0.0, 1.0).cbrt(),
                shuffle: self.shuffle,
                loop_status: match self.repeat.as_str() { "one" => "Track", "all" => "Playlist", _ => "None" }.to_string(),
                art_url: crate::mpris::find_art_url(&self.paths.cover_dir, &cover_id),
            };
            m.sync(mstate);
        }

        // Audio events and position.
        let events = self.audio.poll();
        for ev in events { self.handle_audio_event(ev); }
        self.apply_audio_volume();
        if self.playing {
            self.tick_listen_session();
            let pos = self.audio.position_ms();
            self.position_ms = pos;
            self.update_lyrics_active();
            if self.cfg.crossfade && self.cfg.crossfade_sec > 0 && self.track_loaded && !self.crossfade_next && self.duration_ms > 0 {
                let fade_ms = self.cfg.crossfade_sec as i64 * 1000;
                let remaining = self.duration_ms - pos;
                if remaining > 0 && remaining <= fade_ms && self.duration_ms > fade_ms + 500 {
                    let can_next = if self.repeat == "one" {
                        false
                    } else if (self.queue_pos + 1) < self.queue.len() as i32 {
                        true
                    } else {
                        self.repeat == "all" && !self.queue.is_empty()
                    };
                    if can_next {
                        self.crossfade_next = true;
                        self.next_track();
                    }
                }
            }
            ctx.request_repaint_after(Duration::from_millis(if self.ui.now_playing_open || self.ui.lyrics_open { 16 } else { 50 }));
        } else {
            self.listen_last_tick = Some(Instant::now());
        }
        if self.lyrics.loading || self.ui.queue_open || self.ui.now_playing_open && self.playing {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        if self.connecting || self.home.loading || self.search.loading || self.playlists_loading || self.detail.loading || self.lyrics.loading || self.mixes_loading || self.prefetch_started && !(self.albums_loaded && self.songs_loaded) {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        let eq_now = eq_gains_for(&self.cfg.eq_preset, &self.cfg.eq_custom_bands);
        if eq_now != self.last_eq {
            self.audio.set_eq(eq_now);
            self.last_eq = eq_now;
        }
        if self.config_dirty && self.last_save.elapsed() > Duration::from_millis(250) {
            self.flush_config();
        }
        // auto-connect once, but wait for the background startup loader so
        // secrets are available before the first ping.
        if !self.initial_connect_done && self.startup_loaded {
            self.initial_connect_done = true;
            if let Some(server) = self.current_server() {
                if !server.url.trim().is_empty() { self.start_connect(server); }
            }
        }
        // Esc closes popups/now playing, or returns to Home when nothing else
        // wants the key. Ignore it for navigation while a text field is being
        // edited, while overlays/modals handle it, or in fullscreen mode.
        let esc = ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if esc {
            if self.ui.menu.is_some() { self.ui.menu = None; }
            else if self.ui.now_playing_open { self.ui.now_playing_open = false; }
            else {
                let fullscreen = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                let suggestions_open = !self.ui.suggestions.is_empty() && !self.ui.suggest_hidden;
                if !fullscreen
                    && !ctx.wants_keyboard_input()
                    && !suggestions_open
                    && !self.ui.tuner_open
                    && !self.ui.update_modal_open
                    && self.route != Route::Home
                {
                    self.select_route(Route::Home);
                }
            }
        }
        let space = ctx.input(|i| i.key_pressed(egui::Key::Space)) && !ctx.wants_keyboard_input();
        if space { self.toggle_play(); }
        if ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Comma)) { self.open_settings(); }

        // Mouse back/forward side buttons navigate app history like the
        // sidebar arrows. egui-winit maps winit's Back/Forward buttons to
        // PointerButton::Extra1/Extra2. Use the per-frame press edge so a held
        // button only triggers once, and leave text fields/menus untouched.
        if !ctx.wants_keyboard_input() && self.ui.menu.is_none() && !ctx.is_popup_open() {
            let (back, forward) = ctx.input(|i| {
                (
                    i.pointer.button_pressed(egui::PointerButton::Extra1),
                    i.pointer.button_pressed(egui::PointerButton::Extra2),
                )
            });
            if back && self.can_go_back() {
                self.go_history(-1);
            }
            if forward && self.can_go_forward() {
                self.go_history(1);
            }
        }
    }

    fn detail_cover_id(&self) -> String {
        match &self.route {
            Route::Detail(DetailKind::Album, _) => {
                if let Some(a) = &self.detail.album {
                    if !a.album.cover_art.is_empty() { return a.album.cover_art.clone(); }
                    return a.album.id.clone();
                }
            }
            Route::Detail(DetailKind::Playlist, _) => {
                if let Some(p) = &self.detail.playlist {
                    if !p.playlist.cover_art.is_empty() { return p.playlist.cover_art.clone(); }
                    return p.playlist.id.clone();
                }
            }
            Route::Detail(DetailKind::Artist, _) => {
                if let Some(a) = &self.detail.artist {
                    return a.artist.cover_art.clone();
                }
            }
            _ => {}
        }
        String::new()
    }

    fn current_bg_tint(&mut self, ctx: &egui::Context) -> Option<Color32> {
        if !self.theme().dark { return None; }
        let cover_id = self.detail_cover_id();
        if cover_id.is_empty() { return None; }
        if let Some(v) = self.bg_tint_cache.get(&cover_id) { return Some(*v); }
        for size in [340, 320, 150] {
            let path = self.paths.cover_dir.join(cover_file_name(&cover_id, size));
            if let Ok(bytes) = std::fs::read(&path) {
                if let Ok(img) = image::load_from_memory(&bytes) {
                    let rgba = img.to_rgba8();
                    let (w, h) = rgba.dimensions();
                    if let Some(rgb) = theme::dominant_tint_rgba(rgba.as_raw(), w as usize, h as usize) {
                        let tint = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                        self.bg_tint_cache.insert(cover_id, tint);
                        return Some(tint);
                    }
                }
            }
        }
        // Cover art can still be downloading when a detail page opens (and on
        // narrow layouts the page cover may be requested at another canonical
        // size). Never cache a miss permanently: fetch the 340px tint source
        // once and recompute as soon as it lands on disk.
        let primary = self.paths.cover_dir.join(cover_file_name(&cover_id, 340));
        let has_primary = std::fs::metadata(&primary).map(|m| m.len() > 0).unwrap_or(false);
        if !has_primary && !self.bg_tint_pending.contains(&cover_id) {
            if let Some(client) = self.client.clone() {
                self.bg_tint_pending.insert(cover_id.clone());
                let path = primary;
                let ctx = ctx.clone();
                std::thread::spawn(move || {
                    let _ = client.download_cover_file(&cover_id, 340, &path);
                    ctx.request_repaint();
                });
            }
        }
        None
    }

    fn advance_route_fade(&mut self, ctx: &egui::Context) -> f32 {
        let Some(fade) = self.ui.route_fade.clone() else { return 1.0; };
        let now = Instant::now();
        match fade.phase {
            crate::state::RouteFadePhase::Out => {
                let t = (now.saturating_duration_since(fade.start).as_secs_f32()
                    / ROUTE_FADE_OUT_SECS)
                    .clamp(0.0, 1.0);
                if t >= 1.0 {
                    self.commit_route_change(fade.target.clone(), fade.history_target);
                    if crate::splash::motion_reduced(&self.cfg.motion) {
                        self.ui.route_fade = None;
                        return 1.0;
                    }
                    self.ui.route_fade = Some(crate::state::RouteFade {
                        target: self.route.clone(),
                        phase: crate::state::RouteFadePhase::In,
                        start: now,
                        from_alpha: 0.0,
                        history_target: None,
                    });
                    ctx.request_repaint_after(Duration::from_millis(16));
                    return 0.0;
                }
                ctx.request_repaint_after(Duration::from_millis(16));
                Self::route_fade_alpha_at(&fade, now)
            }
            crate::state::RouteFadePhase::In => {
                let t = (now.saturating_duration_since(fade.start).as_secs_f32()
                    / ROUTE_FADE_IN_SECS)
                    .clamp(0.0, 1.0);
                if t >= 1.0 {
                    self.ui.route_fade = None;
                    return 1.0;
                }
                ctx.request_repaint_after(Duration::from_millis(16));
                Self::route_fade_alpha_at(&fade, now)
            }
        }
    }

    fn ui_update(&mut self, ui: &mut egui::Ui) {
        let theme = self.theme();
        let full_screen = ui.max_rect();
        theme::apply_style(ui.ctx(), &theme);
        let splash_now = Instant::now();
        let splash_reduced = crate::splash::motion_reduced(&self.cfg.motion);
        let has_server = self.current_server().is_some_and(|s| !s.url.trim().is_empty());
        let splash_connecting = self.connecting || (has_server && !self.startup_loaded);
        self.splash.update(splash_now, splash_connecting, self.connected, has_server, splash_reduced);
        let splash_alpha = self.splash.opacity(splash_now, splash_reduced);
        if self.splash.opaque() || (splash_alpha >= 0.999 && !self.splash.is_done()) {
            self.splash.draw(ui, splash_now, splash_reduced, splash_alpha);
            crate::titlebar::draw(self, ui, full_screen);
            ui.ctx().request_repaint_after(Duration::from_millis(16));
            return;
        }
        let page_fade_alpha = self.advance_route_fade(ui.ctx());
        let bg_tint = self.current_bg_tint(ui.ctx());
        theme::draw_background_with_tint(ui, &theme, &self.cfg, bg_tint);
        let topbar_h = crate::titlebar::height(ui.ctx(), self.cfg.mac_titlebar);
        let screen = Rect::from_min_max(
            Pos2::new(full_screen.min.x, full_screen.min.y + topbar_h),
            full_screen.max,
        );
        let bar_h = if screen.height() < 620.0 { 94.0 } else { theme::PLAYER_H }.min(screen.height() * 0.25);
        let content_h = (screen.height() - bar_h).max(1.0);
        let w = screen.width();
        let narrow = w < 1000.0;
        if !self.ui.sidebar_initialized { self.ui.sidebar_initialized = true; self.ui.narrow = narrow; self.ui.sidebar_open = !narrow; }
        else if narrow != self.ui.narrow { self.ui.narrow = narrow; self.ui.sidebar_open = !narrow; }

        let content_rect = Rect::from_min_size(screen.min, Vec2::new(w, content_h));
        if !self.connected {
            self.draw_welcome(ui, screen, &theme);
        } else {
            // When the Now Playing overlay fully covers the shell, skip laying
            // out and painting the page, sidebar and right pane underneath it.
            let np_opaque = self.ui.np_alpha >= 0.999;
            if !np_opaque {
            let sidebar_inline = !self.ui.narrow && self.ui.sidebar_open;
            let sidebar_overlay = self.ui.narrow && self.ui.sidebar_open;
            let sidebar_overlay_rect = if sidebar_overlay {
                Some(Rect::from_min_size(
                    screen.min,
                    Vec2::new(theme::SIDEBAR_W.min(w * 0.75), content_h),
                ))
            } else {
                None
            };
            // The background page is laid out across the full narrow window
            // even while the sidebar drawer covers it. ScrollAreas consume raw
            // wheel input in paint order, so if we let the page see the wheel
            // first the sidebar underneath never gets to scroll. Hold the
            // scroll delta back from the page/pane and hand it only to the
            // overlay sidebar this frame.
            let sidebar_pointer = sidebar_overlay_rect.is_some_and(|r| {
                ui.ctx()
                    .pointer_hover_pos()
                    .is_some_and(|p| r.contains(p))
            });
            let blocked_scroll = if sidebar_overlay {
                Some(ui.ctx().input_mut(|i| {
                    (
                        std::mem::take(&mut i.smooth_scroll_delta),
                        std::mem::take(&mut i.raw_scroll_delta),
                    )
                }))
            } else {
                None
            };
            let mut main_x = 0.0; let mut main_w = w;
            if sidebar_inline { main_x = theme::SIDEBAR_W; main_w -= theme::SIDEBAR_W; }
            let pane_w = 388.0;
            let mut pane_visible = (self.ui.queue_open || self.ui.lyrics_open) && w >= 760.0;
            if pane_visible {
                if main_w - pane_w < 280.0 { pane_visible = false; } else { main_w -= pane_w; }
            }
            let top_h = if self.ui.narrow || !self.ui.sidebar_open { 44.0 } else { 0.0 };
            let page_rect = Rect::from_min_size(Pos2::new(screen.min.x + main_x, screen.min.y + top_h), Vec2::new(main_w.max(10.0), (content_h - top_h).max(10.0)));
            if top_h > 0.0 {
                let top_rect = Rect::from_min_size(Pos2::new(screen.min.x + main_x, screen.min.y), Vec2::new(main_w, top_h));
                widgets::in_rect(ui, top_rect, |ui| chrome::draw_topbar(self, ui, top_rect));
            }
            let mut handled = false;
            widgets::in_rect(ui, page_rect, |ui| {
                if page_fade_alpha < 0.999 {
                    ui.set_opacity(page_fade_alpha);
                }
                handled = pages_library::draw_library_page(self, ui, page_rect) || pages_special::draw_special_page(self, ui, page_rect);
                if !handled {
                    widgets::paint_text(ui, page_rect, i18n::t("This page is not available."), widgets::font(16.0), theme.text_dim, egui::Align2::LEFT_TOP, false);
                }
            });
            if pane_visible {
                let pane_rect = Rect::from_min_size(Pos2::new(screen.max.x - pane_w, screen.min.y), Vec2::new(pane_w, content_h));
                widgets::in_rect(ui, pane_rect, |ui| chrome::draw_right_pane(self, ui, pane_rect));
            }
            if sidebar_inline {
                let sb = Rect::from_min_size(screen.min, Vec2::new(theme::SIDEBAR_W, content_h));
                widgets::in_rect(ui, sb, |ui| chrome::draw_sidebar(self, ui, sb));
            } else if sidebar_overlay {
                let sb = sidebar_overlay_rect.unwrap_or_else(|| {
                    Rect::from_min_size(screen.min, Vec2::new(theme::SIDEBAR_W.min(w * 0.75), content_h))
                });
                ui.painter().rect_filled(content_rect, 0.0, Color32::from_black_alpha(128));
                if let Some((smooth, raw)) = blocked_scroll {
                    if sidebar_pointer {
                        ui.ctx().input_mut(|i| {
                            i.smooth_scroll_delta = smooth;
                            i.raw_scroll_delta = raw;
                        });
                    }
                }
                widgets::in_rect(ui, sb, |ui| chrome::draw_sidebar(self, ui, sb));
                if blocked_scroll.is_some() {
                    ui.ctx().input_mut(|i| {
                        i.smooth_scroll_delta = Vec2::ZERO;
                        i.raw_scroll_delta = Vec2::ZERO;
                    });
                }
            }
            }
            // Fullscreen Now Playing overlay covers the whole shell, including
            // the normal player bar, and brings its own transport controls.
            let np_active = self.ui.np_alpha > 0.001;
            if np_active {
                widgets::in_rect(ui, screen, |ui| overlays::draw_now_playing(self, ui, screen));
            }
            if !np_active {
                // Player bar. Keep it on its own layer above the page content
                // (but below menus/modals) and reserve the whole bar rectangle for
                // interaction so controls underneath it cannot receive hover/clicks.
                let bar_rect = Rect::from_min_size(Pos2::new(screen.min.x, screen.min.y + content_h), Vec2::new(w, bar_h));
                let bar_layer_id = egui::Id::new("aura_player_bar_layer");
                egui::Area::new(bar_layer_id)
                    .order(egui::Order::Middle)
                    .fixed_pos(bar_rect.min)
                    .default_size(bar_rect.size())
                    .constrain(false)
                    .movable(false)
                    .interactable(true)
                    .show(ui.ctx(), |ui| {
                        ui.set_clip_rect(bar_rect);
                        let _backdrop = ui.allocate_rect(bar_rect, egui::Sense::click());
                        chrome::draw_player_bar(self, ui, bar_rect);
                    });
            }
            if self.ui.tuner_open { overlays::draw_tuner_overlay(self, ui, screen); }
            widgets::in_rect(ui, screen, |ui| {
                overlays::draw_menus_and_modals(self, ui, screen);
            });
        }
        if self.ui.update_modal_open {
            widgets::in_rect(ui, screen, |ui| overlays::draw_update_modal(self, ui, screen));
        }
        if !self.splash.is_done() {
            self.splash.draw(ui, splash_now, splash_reduced, splash_alpha);
            ui.ctx().request_repaint_after(Duration::from_millis(16));
        }
        crate::titlebar::draw(self, ui, full_screen);
    }

    fn draw_welcome(&mut self, ui: &mut egui::Ui, rect: Rect, theme: &theme::Theme) {
        let painter = ui.painter().clone();
        let panel_w = (rect.width() * 0.42).min(400.0).max(260.0);
        let panel = Rect::from_min_size(rect.min, Vec2::new(panel_w, rect.height()));
        painter.rect_filled(panel, 0.0, Color32::from_black_alpha(0x50));
        // Full-width accent wash: the panel must end in a crisp edge at its
        // right border, without a faded strip toward the form area.
        painter.rect_filled(panel, 0.0, theme::accent_alpha(theme, 0x40));
        painter.line_segment([Pos2::new(rect.min.x + panel_w - 1.0, rect.min.y), Pos2::new(rect.min.x + panel_w - 1.0, rect.max.y)], egui::Stroke::new(1.0, Color32::from_white_alpha(0x14)));
        let pad = 40.0;
        let title_y = rect.min.y + rect.height() * 0.30;
        widgets::paint_text(ui, Rect::from_min_size(Pos2::new(rect.min.x + pad, title_y), Vec2::new(panel_w - pad * 2.0, 96.0)), crate::model::APP_BRAND, widgets::heading_font(88.0), Color32::from_rgb(0xF2,0xF2,0xF4), egui::Align2::LEFT_TOP, false);
        widgets::paint_text_wrapped(ui, Rect::from_min_size(Pos2::new(rect.min.x + pad, title_y + 104.0), Vec2::new(panel_w - pad * 2.0, 90.0)), i18n::t("Your library. Your server.\nNothing in between."), widgets::font(18.0), Color32::from_rgb(0xA9,0xA9,0xB2), egui::Align2::LEFT_TOP);
        widgets::paint_text_wrapped(ui, Rect::from_min_size(Pos2::new(rect.min.x + pad, rect.max.y - 120.0), Vec2::new(panel_w - pad * 2.0, 70.0)), i18n::t("Aurora plays a Navidrome or Subsonic library you already host."), widgets::font(13.0), Color32::from_rgb(0x7C,0x7C,0x84), egui::Align2::LEFT_TOP);
        let form_x = rect.min.x + panel_w + 58.0;
        let form_w = (rect.max.x - form_x - 58.0).min(900.0).max(300.0);
        let id = |s: &str| egui::Id::new(s);
        if ui.data_mut(|d| d.get_temp::<String>(id("welcome_url")).is_none()) {
            let srv = self.current_server();
            ui.data_mut(|d| {
                d.insert_temp(id("welcome_url"), srv.as_ref().map(|s| s.url.clone()).unwrap_or_default());
                d.insert_temp(id("welcome_user"), srv.as_ref().map(|s| s.username.clone()).unwrap_or_default());
                d.insert_temp(id("welcome_pass"), srv.as_ref().map(|s| self.secrets.get(&s.id).map(|x| x.password.clone()).unwrap_or_default()).unwrap_or_default());
                d.insert_temp(id("welcome_friendly"), srv.as_ref().map(|s| s.friendly_name.clone()).unwrap_or_default());
            });
        }
        let title_h = 80.0;
        let y0 = rect.min.y + (rect.height() - 360.0) * 0.5;
        widgets::paint_text(ui, Rect::from_min_size(Pos2::new(form_x, y0), Vec2::new(form_w, 64.0)), i18n::t("Connect to your server"), widgets::heading_font(47.0), theme.text, egui::Align2::LEFT_TOP, true);
        let fields = [("welcome_url", i18n::t("Server URL"), "https://music.example.com"), ("welcome_user", i18n::t("Username"), ""), ("welcome_pass", i18n::t("Password"), "")];
        let mut fy = y0 + title_h;
        for (key, label, hint) in fields {
            widgets::paint_text(ui, Rect::from_min_size(Pos2::new(form_x, fy), Vec2::new(200.0, 20.0)), label, widgets::font(13.0), theme.text_dim, egui::Align2::LEFT_TOP, false);
            let field_rect = Rect::from_min_size(Pos2::new(form_x, fy + 22.0), Vec2::new(form_w, 44.0));
            theme::fill_rrect(&painter, field_rect, 9.0, Color32::from_rgba_unmultiplied(0x18,0x17,0x1D,0xE0));
            theme::stroke_rrect(&painter, field_rect.shrink(0.5), 9.0, 1.0, theme.glass_edge);
            let mut val = ui.data_mut(|d| d.get_temp::<String>(id(key)).unwrap_or_default());
            widgets::in_rect(ui, field_rect.shrink2(Vec2::new(10.0, 7.0)), |ui| {
                let te = egui::TextEdit::singleline(&mut val).frame(false).hint_text(hint).password(key == "welcome_pass").text_color(theme.text).font(widgets::font(15.0));
                let _ = ui.add_sized(ui.available_size(), te);
            });
            ui.data_mut(|d| d.insert_temp(id(key), val));
            fy += 82.0;
        }
        if self.connecting {
            widgets::paint_text(ui, Rect::from_min_size(Pos2::new(form_x, fy), Vec2::new(form_w, 24.0)), i18n::t("Connecting..."), widgets::font(14.0), theme.text_dim, egui::Align2::LEFT_TOP, false);
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        } else if !self.note.is_empty() || !self.connect_error.is_empty() {
            let err = if !self.connect_error.is_empty() { self.connect_error.clone() } else { self.note.clone() };
            widgets::paint_text(ui, Rect::from_min_size(Pos2::new(form_x, fy), Vec2::new(form_w, 24.0)), &err, widgets::font(13.0), Color32::from_rgb(0xFF,0x9F,0x0A), egui::Align2::LEFT_TOP, true);
        }
        let btn = Rect::from_min_size(Pos2::new(form_x, fy + 30.0), Vec2::new(140.0, 40.0));
        if widgets::accent_pill_button(ui, btn, i18n::t("Connect"), None, &mut self.images, theme).clicked() {
            let (url, user, pass, friendly) = ui.data_mut(|d| (
                d.get_temp::<String>(id("welcome_url")).unwrap_or_default(),
                d.get_temp::<String>(id("welcome_user")).unwrap_or_default(),
                d.get_temp::<String>(id("welcome_pass")).unwrap_or_default(),
                d.get_temp::<String>(id("welcome_friendly")).unwrap_or_default(),
            ));
            self.save_new_server(url, user, pass, friendly);
        }
    }
}

impl eframe::App for App {
    fn on_exit(&mut self) { self.flush_config(); }
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // egui's native zoom (Ctrl+Plus / Ctrl+Minus / Ctrl+0 or pinch) changes
        // zoom_factor between passes; persist it so it survives restarts.
        let zoom = ctx.zoom_factor();
        let zoom = if zoom.is_finite() { zoom.clamp(0.2, 5.0) } else { 1.0 };
        if (zoom - self.cfg.zoom_factor).abs() > 0.001 {
            self.cfg.zoom_factor = zoom;
            self.persist_config();
        }
        self.handle_backend(ctx);
        if self.update_quit_requested {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        self.images.poll(ctx);
        let app_light = !self.theme().dark;
        if !self.theme_synced || self.is_light != app_light {
            self.is_light = app_light;
            self.theme_synced = true;
            #[cfg(target_os = "windows")]
            ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(if app_light {
                egui::SystemTheme::Light
            } else {
                egui::SystemTheme::Dark
            }));
        }
        self.update_misc(ctx);
        // Keep window geometry/mode in sync with config.json (debounced via config_dirty).
        let (inner, max_opt, full_opt) = ctx.input(|i| {
            let vp = i.viewport();
            (vp.inner_rect, vp.maximized, vp.fullscreen)
        });
        let is_full = full_opt.unwrap_or(false);
        if full_opt.is_some() || max_opt.is_some() {
            let mode = if is_full { "fullscreen" } else if max_opt.unwrap_or(false) { "maximized" } else { "windowed" };
            if self.cfg.window_mode != mode {
                self.cfg.window_mode = mode.to_string();
                self.config_dirty = true;
            }
            if mode == "windowed" {
                if let Some(r) = inner {
                    let w = r.width().round().max(800.0) as i32;
                    let h = r.height().round().max(600.0) as i32;
                    if w != self.cfg.window_width || h != self.cfg.window_height {
                        self.cfg.window_width = w;
                        self.cfg.window_height = h;
                        self.config_dirty = true;
                    }
                }
            }
        }
        if ctx.input(|i| i.key_pressed(egui::Key::F11)) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!is_full));
        }
        egui::CentralPanel::default().frame(egui::Frame::NONE.fill(Color32::from_rgb(0x12,0x12,0x12))).show(ctx, |ui| {
            self.ui_update(ui);
        });
        if self.ui.route_fade.is_some() {
            ctx.request_repaint_after(Duration::from_millis(16));
        }
    }
}


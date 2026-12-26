use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

pub const APP_NAME: &str = "Aurora";
pub const APP_ID: &str = "dev.noan.Aurora";
pub const APP_BRAND: &str = "Aurora";
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Server {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub url: String,
    #[serde(default, rename = "local_url")]
    pub local_url: String,
    #[serde(default)]
    pub username: String,
    #[serde(default, rename = "friendly_name")]
    pub friendly_name: String,
    #[serde(skip)]
    pub password: String,
    #[serde(skip)]
    pub api_key: String,
    #[serde(skip)]
    pub headers: HashMap<String, String>,
}

impl Server {
    pub fn base_url(&self) -> String {
        let raw = if !self.local_url.is_empty() { &self.local_url } else { &self.url };
        raw.trim_end_matches('/').to_string()
    }
    pub fn display_name(&self) -> String {
        if !self.friendly_name.trim().is_empty() {
            self.friendly_name.clone()
        } else {
            let s = self.url.trim_start_matches("https://").trim_start_matches("http://");
            if !self.username.is_empty() {
                format!("{} / {}", s, self.username)
            } else {
                s.to_string()
            }
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Secret {
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub headers: HashMap<String, String>,
    #[serde(default)]
    pub lastfm_api_key: String,
    #[serde(default)]
    pub gemini_api_key: String,
    #[serde(default)]
    pub slskd_password: String,
    #[serde(default)]
    pub lyrics_server_password: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MixPreferences {
    #[serde(default = "yes")]
    pub time_of_day: bool,
    #[serde(default = "yes")]
    pub mood_chill: bool,
    #[serde(default = "yes")]
    pub mood_focus: bool,
    #[serde(default = "yes")]
    pub mood_feel_good: bool,
    #[serde(default = "yes")]
    pub mood_energy: bool,
    #[serde(default = "yes")]
    pub genre_mixes: bool,
    #[serde(default = "yes")]
    pub discover: bool,
    #[serde(default)]
    pub genres: Vec<String>,
    #[serde(default)]
    pub excluded_genres: Vec<String>,
    #[serde(default = "mix_len")]
    pub length: i32,
}
fn yes() -> bool { true }
fn mix_len() -> i32 { 50 }
impl Default for MixPreferences {
    fn default() -> Self {
        Self { time_of_day: true, mood_chill: true, mood_focus: true, mood_feel_good: true, mood_energy: true, genre_mixes: true, discover: true, genres: vec![], excluded_genres: vec![], length: 50 }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)] pub current_server: String,
    #[serde(default)] pub servers: Vec<Server>,
    #[serde(default = "one")] pub volume: f64,
    #[serde(default = "default_accent")] pub accent: String,
    #[serde(default = "dark")] pub appearance: String,
    #[serde(default = "standard")] pub motion: String,
    #[serde(default)] pub language: String,
    #[serde(default = "lossless")] pub stream_quality: String,
    #[serde(default = "lossless_bitrate")] pub max_bitrate: i32,
    #[serde(default)] pub shuffle: bool,
    #[serde(default = "off")] pub repeat: String,
    #[serde(default = "fade")] pub fade_ms: i32,
    #[serde(default)] pub crossfade: bool,
    #[serde(default = "crossfade_sec")] pub crossfade_sec: i32,
    #[serde(default)] pub last_queue: Vec<Song>,
    #[serde(default)] pub last_track: i32,
    #[serde(default)] pub replay_gain: bool,
    #[serde(default = "yes")] pub scrobble_enabled: bool,
    #[serde(default = "half")] pub scrobble_threshold: f64,
    #[serde(default = "yes")] pub beta_karaoke_lyrics: bool,
    #[serde(default)] pub translate_lyrics: bool,
    #[serde(default)] pub lyrics_offset: f64,
    #[serde(default = "high")] pub download_quality: String,
    #[serde(default)] pub offline_mode: bool,
    #[serde(default = "yes")] pub cache_enabled: bool,
    #[serde(default = "cache_mb")] pub cache_max_size_mb: i32,
    #[serde(default)] pub beta_features_enabled: bool,
    #[serde(default = "ext_url")] pub external_service_url: String,
    #[serde(default = "ext_port")] pub external_service_port: i32,
    #[serde(default = "slskd")] pub slskd_username: String,
    #[serde(default)] pub lastfm_username: String,
    #[serde(default)] pub listenbrainz_username: String,
    #[serde(default)] pub wrapped_show_on_home: bool,
    #[serde(default = "yes")] pub radar_enabled: bool,
    #[serde(default = "server_style")] pub home_title_style: String,
    #[serde(default)] pub home_custom_title: String,
    #[serde(default = "yes")] pub show_stats_on_home: bool,
    #[serde(default = "home_order")] pub home_section_order: Vec<String>,
    #[serde(default)] pub selected_music_folder_ids: Vec<i32>,
    #[serde(default = "large")] pub cover_size: String,
    #[serde(default)] pub mix_preferences: MixPreferences,
    #[serde(default)] pub lyrics_server_enabled: bool,
    #[serde(default)] pub lyrics_server_address: String,
    #[serde(default)] pub lyrics_server_user: String,
    #[serde(default = "yes")] pub discord_enabled: bool,
    #[serde(default)] pub discord_client_id: String,
    #[serde(default = "eq_default")] pub eq_preset: String,
    #[serde(default = "eq_bands")] pub eq_custom_bands: Vec<f64>,
    #[serde(default = "repitch")] pub pitch_algorithm: String,
    #[serde(default = "win_w")] pub window_width: i32,
    #[serde(default = "win_h")] pub window_height: i32,
    #[serde(default = "windowed")] pub window_mode: String,
    #[serde(default = "zoom_one")] pub zoom_factor: f32,
    #[serde(default)] pub mac_titlebar: bool,
}
fn one() -> f64 { 1.0 }
fn default_accent() -> String { "#FF2E54".into() }
fn dark() -> String { "dark".into() }
fn standard() -> String { "standard".into() }
fn high() -> String { "high".into() }
fn lossless() -> String { "lossless".into() }
fn lossless_bitrate() -> i32 { 0 }

/// Normalize a streaming quality label and return its bitrate (0 = lossless).
pub fn normalize_stream_quality(quality: &str) -> (&'static str, i32) {
    match quality.trim().to_ascii_lowercase().as_str() {
        "low" => ("low", 128),
        "medium" => ("medium", 192),
        "lossless" => ("lossless", 0),
        "high" => ("high", 320),
        _ => ("lossless", 0),
    }
}

pub fn stream_quality_bitrate(quality: &str) -> i32 {
    normalize_stream_quality(quality).1
}

/// Normalize a download quality label (low/medium/high/lossless).
pub fn normalize_download_quality(quality: &str) -> &'static str {
    match quality.trim().to_ascii_lowercase().as_str() {
        "low" => "low",
        "medium" => "medium",
        "high" => "high",
        "lossless" => "lossless",
        _ => "high",
    }
}

pub fn download_quality_bitrate(quality: &str) -> i32 {
    match normalize_download_quality(quality) {
        "low" => 128,
        "medium" => 256,
        "lossless" => 0,
        _ => 320,
    }
}
fn off() -> String { "off".into() }
fn fade() -> i32 { 50 }
fn crossfade_sec() -> i32 { 3 }
fn half() -> f64 { 0.5 }
fn cache_mb() -> i32 { 2048 }
fn ext_url() -> String { "127.0.0.1".into() }
fn ext_port() -> i32 { 5030 }
fn slskd() -> String { "slskd".into() }
fn server_style() -> String { "server".into() }
fn home_order() -> Vec<String> { vec!["favoriteArtists","favoriteSongs","recentlyAdded","recentlyPlayed","frequentlyPlayed","randomAlbums"].into_iter().map(String::from).collect() }
fn large() -> String { "large".into() }
fn eq_default() -> String { "Flat".into() }
fn eq_bands() -> Vec<f64> { vec![0.0; 5] }
fn repitch() -> String { "repitch".into() }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PitchAlgorithm {
    Repitch,
    Complex,
}

impl PitchAlgorithm {
    pub fn from_setting(value: &str) -> Self {
        if value.trim().eq_ignore_ascii_case("complex") { Self::Complex } else { Self::Repitch }
    }
    pub fn as_setting(self) -> &'static str {
        match self {
            Self::Repitch => "repitch",
            Self::Complex => "complex",
        }
    }
}
fn win_w() -> i32 { 1440 }
fn win_h() -> i32 { 900 }
fn windowed() -> String { "windowed".into() }
fn zoom_one() -> f32 { 1.0 }
impl Default for Config {
    fn default() -> Self {
        Self {
            current_server: String::new(), servers: vec![], volume: 1.0, accent: default_accent(), appearance: dark(), motion: standard(), language: crate::i18n::normalize_language_setting("").to_string(), stream_quality: lossless(), max_bitrate: normalize_stream_quality("lossless").1, shuffle: false, repeat: off(), fade_ms: 50, crossfade: false, crossfade_sec: 3, last_queue: vec![], last_track: 0, replay_gain: false, scrobble_enabled: true, scrobble_threshold: 0.5, beta_karaoke_lyrics: true, translate_lyrics: false, lyrics_offset: 0.0, download_quality: high(), offline_mode: false, cache_enabled: true, cache_max_size_mb: 2048, beta_features_enabled: false, external_service_url: ext_url(), external_service_port: 5030, slskd_username: slskd(), lastfm_username: String::new(), listenbrainz_username: String::new(), wrapped_show_on_home: false, radar_enabled: true, home_title_style: server_style(), home_custom_title: String::new(), show_stats_on_home: true, home_section_order: home_order(), selected_music_folder_ids: vec![], cover_size: large(), mix_preferences: MixPreferences::default(), lyrics_server_enabled: false, lyrics_server_address: String::new(), lyrics_server_user: String::new(), discord_enabled: true, discord_client_id: String::new(), eq_preset: eq_default(), eq_custom_bands: eq_bands(), window_width: 1440, window_height: 900, window_mode: windowed(), zoom_factor: 1.0, mac_titlebar: false, pitch_algorithm: repitch(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct Paths {
    pub config_dir: PathBuf,
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub downloads_dir: PathBuf,
    pub lyrics_dir: PathBuf,
    pub cover_dir: PathBuf,
    pub config_file: PathBuf,
    pub secrets_file: PathBuf,
}
impl Default for Paths {
    fn default() -> Self { Self::default_paths() }
}
pub const APP_DIR_NAME: &str = "aurora";
pub const LEGACY_APP_DIR_NAME: &str = "aura";

#[cfg(target_os = "windows")]
fn default_storage_roots() -> (PathBuf, PathBuf, PathBuf) {
    // Keep XDG overrides working for portable/test setups, but default to
    // native Windows locations (%AppData% / %LocalAppData%), matching Go's
    // os.UserConfigDir / os.UserCacheDir behavior.
    let config_root = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(dirs::config_dir)
        .unwrap_or_else(|| PathBuf::from("."));
    let data_root = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(dirs::config_dir)
        .unwrap_or_else(|| PathBuf::from("."));
    let cache_root = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(dirs::cache_dir)
        .unwrap_or_else(|| PathBuf::from("."));
    (config_root, data_root, cache_root)
}

#[cfg(not(target_os = "windows"))]
fn default_storage_roots() -> (PathBuf, PathBuf, PathBuf) {
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("."));
    let config_root = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));
    let data_root = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".local/share"));
    let cache_root = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".cache"));
    (config_root, data_root, cache_root)
}

impl Paths {
    pub fn default_paths() -> Self {
        let (config_root, data_root, cache_root) = default_storage_roots();
        let config_dir = config_root.join(APP_DIR_NAME);
        let data_dir = data_root.join(APP_DIR_NAME);
        let cache_dir = cache_root.join(APP_DIR_NAME);
        Self {
            downloads_dir: data_dir.join("downloads"),
            lyrics_dir: data_dir.join("lyrics-overrides"),
            cover_dir: cache_dir.join("covers"),
            config_file: config_dir.join("config.json"),
            secrets_file: config_dir.join("secrets.json"),
            config_dir, data_dir, cache_dir,
        }
    }
    pub fn ensure(&self) {
        self.migrate_legacy();
        for d in [&self.config_dir, &self.data_dir, &self.cache_dir, &self.downloads_dir, &self.lyrics_dir, &self.cover_dir] {
            let _ = std::fs::create_dir_all(d);
        }
    }

    fn migrate_legacy(&self) {
        let Some(old_config) = legacy_sibling(&self.config_dir) else { return; };
        let Some(old_data) = legacy_sibling(&self.data_dir) else { return; };
        let Some(old_cache) = legacy_sibling(&self.cache_dir) else { return; };
        migrate_dir(&old_config, &self.config_dir);
        migrate_dir(&old_data, &self.data_dir);
        migrate_dir(&old_cache, &self.cache_dir);
        let old_log = self.cache_dir.join("aura.log");
        let new_log = self.cache_dir.join("aurora.log");
        if old_log.is_file() && !new_log.exists() {
            let _ = std::fs::rename(&old_log, &new_log);
        }
        migrate_downloads_paths(&old_data, &self.data_dir);
        migrate_legacy_temp_streams();
    }
}

fn legacy_sibling(new_dir: &Path) -> Option<PathBuf> {
    let parent = new_dir.parent()?;
    Some(parent.join(LEGACY_APP_DIR_NAME))
}

fn migrate_dir(old: &Path, new: &Path) {
    if !old.exists() {
        return;
    }
    if !new.exists() {
        if std::fs::rename(old, new).is_ok() {
            return;
        }
        let _ = std::fs::create_dir_all(new);
    }
    merge_move_dir(old, new);
    let _ = std::fs::remove_dir_all(old);
}

fn merge_move_dir(src: &Path, dst: &Path) {
    let Ok(rd) = std::fs::read_dir(src) else { return; };
    for ent in rd.flatten() {
        let from = ent.path();
        let to = dst.join(ent.file_name());
        match ent.file_type() {
            Ok(ft) if ft.is_dir() => {
                let _ = std::fs::create_dir_all(&to);
                merge_move_dir(&from, &to);
                let _ = std::fs::remove_dir(&from);
            }
            _ => {
                if to.exists() {
                    let _ = std::fs::remove_file(&from);
                } else if std::fs::rename(&from, &to).is_err() {
                    if std::fs::copy(&from, &to).is_ok() {
                        let _ = std::fs::remove_file(&from);
                    }
                }
            }
        }
    }
}

fn rewrite_json_prefix(v: &mut serde_json::Value, old: &str, new: &str, changed: &mut bool) {
    match v {
        serde_json::Value::String(s) => {
            if let Some(rest) = s.strip_prefix(old) {
                *s = format!("{}{}", new, rest);
                *changed = true;
            }
        }
        serde_json::Value::Array(a) => {
            for item in a { rewrite_json_prefix(item, old, new, changed); }
        }
        serde_json::Value::Object(o) => {
            for item in o.values_mut() { rewrite_json_prefix(item, old, new, changed); }
        }
        _ => {}
    }
}

fn migrate_downloads_paths(old_data: &Path, new_data: &Path) {
    let path = new_data.join("downloads").join("downloads.json");
    let Ok(raw) = std::fs::read(&path) else { return; };
    let Ok(mut value) = serde_json::from_slice::<serde_json::Value>(&raw) else { return; };
    let old = old_data.to_string_lossy();
    let new = new_data.to_string_lossy();
    let mut changed = false;
    rewrite_json_prefix(&mut value, &old, &new, &mut changed);
    if changed {
        if let Ok(bytes) = serde_json::to_vec_pretty(&value) {
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, bytes).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    }
}

fn migrate_legacy_temp_streams() {
    let dir = std::env::temp_dir();
    let Ok(rd) = std::fs::read_dir(&dir) else { return; };
    for ent in rd.flatten() {
        let name = ent.file_name();
        let Some(name) = name.to_str() else { continue; };
        let Some(rest) = name.strip_prefix("aura-egui-stream-") else { continue; };
        let new_name = format!("aurora-egui-stream-{}", rest);
        let dst = dir.join(new_name);
        if !dst.exists() {
            let _ = std::fs::rename(ent.path(), dst);
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ArtistRef { #[serde(default)] pub id: String, #[serde(default)] pub name: String }

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ReplayGainInfo { #[serde(default, rename="trackGain")] pub track_gain: f64, #[serde(default, rename="albumGain")] pub album_gain: f64 }

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct GenreEntry { #[serde(default)] pub value: String, #[serde(default, rename="songCount")] pub song_count: i32, #[serde(default, rename="albumCount")] pub album_count: i32 }

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MusicFolder { #[serde(default)] pub id: i32, #[serde(default)] pub name: String }

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Song {
    #[serde(default)] pub id: String,
    #[serde(default)] pub title: String,
    #[serde(default)] pub album: String,
    #[serde(default, rename="albumId")] pub album_id: String,
    #[serde(default)] pub artist: String,
    #[serde(default, rename="artistId")] pub artist_id: String,
    #[serde(default)] pub artists: Vec<ArtistRef>,
    #[serde(default)] pub track: i32,
    #[serde(default, rename="discNumber")] pub disc_number: i32,
    #[serde(default)] pub year: i32,
    #[serde(default)] pub genre: String,
    #[serde(default, rename="coverArt")] pub cover_art: String,
    #[serde(default)] pub duration: i32,
    #[serde(default, rename="bitRate")] pub bit_rate: i32,
    #[serde(default)] pub suffix: String,
    #[serde(default, rename="contentType")] pub content_type: String,
    #[serde(default)] pub size: i64,
    #[serde(default)] pub path: String,
    #[serde(default, rename="playCount")] pub play_count: i32,
    #[serde(default, rename="userRating")] pub user_rating: i32,
    #[serde(default)] pub starred: String,
    #[serde(default)] pub created: String,
    #[serde(default, rename="replayGain")] pub replay_gain: Option<ReplayGainInfo>,
    #[serde(skip)] pub preview_url: String,
}
impl Song {
    pub fn cover_id(&self) -> String {
        if !self.cover_art.is_empty() { self.cover_art.clone() } else if !self.album_id.is_empty() { self.album_id.clone() } else { self.id.clone() }
    }
    pub fn cover_key(&self) -> String {
        if !self.album_id.is_empty() { self.album_id.clone() } else { self.id.clone() }
    }
    pub fn artists_refs(&self) -> Vec<ArtistRef> {
        if !self.artists.is_empty() { return self.artists.clone(); }
        let name = self.artist.trim();
        if name.is_empty() { return vec![]; }
        let parts: Vec<&str> = name.split(';').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
        let mut out: Vec<ArtistRef> = parts.iter().map(|n| ArtistRef { id: if parts.len() == 1 { self.artist_id.clone() } else { String::new() }, name: (*n).to_string() }).collect();
        if out.is_empty() { out.push(ArtistRef { id: self.artist_id.clone(), name: name.to_string() }); }
        out
    }
}

fn flexible_date_string(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(s) => s.trim().to_string(),
        serde_json::Value::Number(n) => n
            .as_i64()
            .map(|y| format!("{:04}", y))
            .unwrap_or_default(),
        serde_json::Value::Object(map) => {
            let year = map.get("year").and_then(|v| v.as_i64());
            let month = map.get("month").and_then(|v| v.as_i64());
            let day = map.get("day").and_then(|v| v.as_i64());
            match (year, month, day) {
                (Some(y), Some(m), Some(d)) => format!("{:04}-{:02}-{:02}", y, m, d),
                (Some(y), Some(m), None) => format!("{:04}-{:02}", y, m),
                (Some(y), None, _) => format!("{:04}", y),
                _ => String::new(),
            }
        }
        _ => String::new(),
    }
}

fn deserialize_flexible_date<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(flexible_date_string(&value))
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Album {
    #[serde(default)] pub id: String,
    #[serde(default)] pub name: String,
    #[serde(default)] pub artist: String,
    #[serde(default, rename="artistId")] pub artist_id: String,
    #[serde(default)] pub artists: Vec<ArtistRef>,
    #[serde(default, rename="coverArt")] pub cover_art: String,
    #[serde(default, rename="songCount")] pub song_count: i32,
    #[serde(default)] pub duration: i32,
    #[serde(default)] pub year: i32,
    #[serde(default, rename="releaseDate", deserialize_with="deserialize_flexible_date")] pub release_date: String,
    #[serde(default, rename="originalReleaseDate", deserialize_with="deserialize_flexible_date")] pub original_release_date: String,
    #[serde(default)] pub genre: String,
    #[serde(default)] pub starred: String,
    #[serde(default)] pub created: String,
    #[serde(default, rename="playCount")] pub play_count: i32,
}
impl Album {
    pub fn cover_id(&self) -> String { if !self.cover_art.is_empty() { self.cover_art.clone() } else { self.id.clone() } }
    pub fn artist_key(&self) -> String { self.id.clone() }
    pub fn artists_refs(&self) -> Vec<ArtistRef> {
        if !self.artists.is_empty() { return self.artists.clone(); }
        let name = self.artist.trim();
        if name.is_empty() { return vec![]; }
        let parts: Vec<&str> = name.split(';').map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
        let mut out: Vec<ArtistRef> = parts.iter().map(|n| ArtistRef { id: if parts.len() == 1 { self.artist_id.clone() } else { String::new() }, name: (*n).to_string() }).collect();
        if out.is_empty() { out.push(ArtistRef { id: self.artist_id.clone(), name: name.to_string() }); }
        out
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Artist {
    #[serde(default)] pub id: String,
    #[serde(default)] pub name: String,
    #[serde(default, rename="coverArt")] pub cover_art: String,
    #[serde(default, rename="albumCount")] pub album_count: i32,
    #[serde(default)] pub starred: String,
    #[serde(default, rename="playCount")] pub play_count: i32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AlbumWithSongs {
    #[serde(flatten)] pub album: Album,
    #[serde(default, rename="song")] pub songs: Vec<Song>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ArtistWithAlbums {
    #[serde(flatten)] pub artist: Artist,
    #[serde(default, rename="album")] pub albums: Vec<Album>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Playlist {
    #[serde(default)] pub id: String,
    #[serde(default)] pub name: String,
    #[serde(default, rename="songCount")] pub song_count: i32,
    #[serde(default)] pub duration: i32,
    #[serde(default, rename="coverArt")] pub cover_art: String,
    #[serde(default)] pub owner: String,
    #[serde(default)] pub created: String,
    #[serde(default)] pub changed: String,
    #[serde(default)] pub comment: String,
    #[serde(default)] pub public: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PlaylistWithSongs {
    #[serde(flatten)] pub playlist: Playlist,
    #[serde(default, rename="entry")] pub entries: Vec<Song>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SearchResult3 {
    #[serde(default, rename="artist")] pub artists: Vec<Artist>,
    #[serde(default, rename="album")] pub albums: Vec<Album>,
    #[serde(default, rename="song")] pub songs: Vec<Song>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Starred2 {
    #[serde(default, rename="artist")] pub artists: Vec<Artist>,
    #[serde(default, rename="album")] pub albums: Vec<Album>,
    #[serde(default, rename="song")] pub songs: Vec<Song>,
}

#[derive(Clone, Debug, Default)]
pub struct LyricLine { pub time: f64, pub text: String }
#[derive(Clone, Debug, Default)]
pub struct LyricsDocument { pub lines: Vec<LyricLine>, pub timed: bool, pub instrumental: bool, pub title: String, pub artist: String }
#[derive(Clone, Debug, Default)]
pub struct LyricsState {
    pub loading: bool,
    pub message: String,
    pub track_key: String,
    pub doc: LyricsDocument,
    pub active: usize,
    pub translation: HashMap<String, String>,
    pub translation_loading: bool,
    pub translation_error: String,
    pub translation_cache_key: String,
    pub translation_seq: u64,
    pub translation_cancel: Option<Arc<AtomicBool>>,
}

#[derive(Clone, Debug, Default)]
pub struct HomeState { pub loaded: bool, pub loading: bool, pub error: String, pub newest: Vec<Album>, pub recent: Vec<Album>, pub frequent: Vec<Album>, pub random: Vec<Album> }

#[derive(Clone, Debug, Default)]
pub struct SearchState { pub query: String, pub loading: bool, pub loaded: bool, pub error: String, pub result: SearchResult3 }

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum DetailKind { Album, Artist, Playlist }
impl DetailKind { pub fn as_str(&self) -> &'static str { match self { Self::Album => "album", Self::Artist => "artist", Self::Playlist => "playlist" } } }

#[derive(Clone, Debug, Default)]
pub struct DetailState { pub kind: Option<DetailKind>, pub id: String, pub album: Option<AlbumWithSongs>, pub artist: Option<ArtistWithAlbums>, pub playlist: Option<PlaylistWithSongs>, pub loading: bool, pub error: String }

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Route {
    Home, Made, Radar, Wrapped, Songs, Playlists, Albums, Artists, Favorites, Downloads, Settings, Search, Detail(DetailKind, String),
}
impl Default for Route {
    fn default() -> Self { Route::Home }
}
impl Route {
    pub fn key(&self) -> String {
        match self {
            Route::Home => "home".into(), Route::Made => "made".into(), Route::Radar => "radar".into(), Route::Wrapped => "wrapped".into(), Route::Songs => "songs".into(), Route::Playlists => "playlists".into(), Route::Albums => "albums".into(), Route::Artists => "artists".into(), Route::Favorites => "favorites".into(), Route::Downloads => "downloads".into(), Route::Settings => "settings".into(), Route::Search => "search".into(), Route::Detail(k, id) => format!("detail:{}:{}", k.as_str(), id),
        }
    }
    pub fn section(&self) -> &'static str {
        match self {
            Route::Home => "home", Route::Made => "made", Route::Radar => "radar", Route::Wrapped => "wrapped", Route::Songs => "songs", Route::Playlists => "playlists", Route::Albums => "albums", Route::Artists => "artists", Route::Favorites => "favorites", Route::Downloads => "downloads", Route::Settings => "settings", Route::Search => "search", Route::Detail(DetailKind::Album, _) => "albums", Route::Detail(DetailKind::Artist, _) => "artists", Route::Detail(DetailKind::Playlist, _) => "playlists",
        }
    }
    pub fn title(&self) -> &'static str {
        match self { Route::Home => "Home", Route::Made => "Made For You", Route::Radar => "Radar", Route::Wrapped => "Wrapped", Route::Songs => "Songs", Route::Playlists => "Playlists", Route::Albums => "Albums", Route::Artists => "Artists", Route::Favorites => "Favorites", Route::Downloads => "Downloads", Route::Settings => "Settings", Route::Search => "Search", Route::Detail(DetailKind::Album, _) => "Album", Route::Detail(DetailKind::Artist, _) => "Artist", Route::Detail(DetailKind::Playlist, _) => "Playlist" }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CoverSize { Small, Medium, Large }
impl CoverSize {
    pub fn from_cfg(s: &str) -> Self { match s.to_lowercase().as_str() { "small" => Self::Small, "medium" => Self::Medium, _ => Self::Large } }
    pub fn shelf_dp(&self) -> f32 { match self { Self::Small => 132.0, Self::Medium => 168.0, Self::Large => 212.0 } }
    pub fn grid_min(&self) -> f32 { match self { Self::Small => 112.0, Self::Medium => 148.0, Self::Large => 208.0 } }
    pub fn grid_max(&self) -> f32 { match self { Self::Small => 150.0, Self::Medium => 210.0, Self::Large => 290.0 } }
}

pub fn cover_file_name(cover_id: &str, size: i32) -> String {
    let mut hash: u32 = 2166136261;
    for b in cover_id.as_bytes() { hash ^= *b as u32; hash = hash.wrapping_mul(16777619); }
    format!("{:x}_{}.img", hash, size)
}

pub fn format_duration(seconds: i64) -> String {
    let s = seconds.max(0);
    format!("{}:{:02}", s / 60, s % 60)
}
pub fn format_millis(ms: i64) -> String { format_duration(ms.max(0) / 1000) }
pub fn format_bytes(n: i64) -> String {
    let mut v = n.max(0) as f64;
    for unit in ["B", "KB", "MB", "GB", "TB"] {
        if v < 1024.0 || unit == "TB" { return if unit == "B" { format!("{} {}", v as i64, unit) } else { format!("{:.1} {}", v, unit) }; }
        v /= 1024.0;
    }
    "0 B".into()
}

pub fn default_cover_colors(key: &str) -> (egui::Color32, egui::Color32) {
    let mut hash: u32 = 2166136261;
    for b in key.as_bytes() { hash ^= *b as u32; hash = hash.wrapping_mul(16777619); }
    const PALETTES: [([u8;3],[u8;3]); 8] = [
        ([0x3B,0x1D,0x2C],[0x1A,0x18,0x24]), ([0x1F,0x31,0x44],[0x14,0x1A,0x26]),
        ([0x2A,0x24,0x46],[0x16,0x15,0x24]), ([0x1D,0x3A,0x35],[0x12,0x1C,0x1B]),
        ([0x42,0x2C,0x1B],[0x20,0x18,0x12]), ([0x3B,0x1B,0x1B],[0x20,0x13,0x14]),
        ([0x27,0x2A,0x4A],[0x14,0x15,0x24]), ([0x33,0x1D,0x40],[0x19,0x12,0x21]),
    ];
    let p = PALETTES[(hash as usize) % 8];
    (egui::Color32::from_rgb(p.0[0],p.0[1],p.0[2]), egui::Color32::from_rgb(p.1[0],p.1[1],p.1[2]))
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_language_is_canonical() {
        assert_eq!(Config::default().language, "system");
    }

    #[test]
    fn pitch_algorithm_setting_is_normalized() {
        assert_eq!(PitchAlgorithm::from_setting("complex"), PitchAlgorithm::Complex);
        assert_eq!(PitchAlgorithm::from_setting(" COMPLEX "), PitchAlgorithm::Complex);
        assert_eq!(PitchAlgorithm::from_setting("bogus"), PitchAlgorithm::Repitch);
        assert_eq!(PitchAlgorithm::Complex.as_setting(), "complex");
        assert_eq!(Config::default().pitch_algorithm, "repitch");
    }

    #[test]
    fn album_deserializes_object_and_string_release_dates() {
        let album: Album = serde_json::from_str(
            r#"{"id":"a1","name":"Test","year":2026,"releaseDate":{"year":2026,"month":5,"day":2},"originalReleaseDate":{}}"#,
        )
        .expect("album with object releaseDate");
        assert_eq!(album.release_date, "2026-05-02");
        assert_eq!(album.original_release_date, "");

        let album: Album = serde_json::from_str(
            r#"{"id":"a2","releaseDate":"2024-11-08","originalReleaseDate":{"year":2023}}"#,
        )
        .expect("album with string releaseDate");
        assert_eq!(album.release_date, "2024-11-08");
        assert_eq!(album.original_release_date, "2023");
    }
}

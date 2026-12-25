use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::model::*;
use crate::state::PlayRecord;

const API_VERSION: &str = "1.16.1";
const CLIENT_NAME: &str = "Aurora";
const CACHE_TTL_SECS: f64 = 20.0 * 60.0;
const LYRICS_USER_AGENT: &str =
    concat!("Aurora/", env!("CARGO_PKG_VERSION"), " (https://github.com/noanGit/aurora-rs)");

#[derive(Clone)]
pub struct SubsonicClient {
    pub server: Server,
    pub cache_dir: Option<PathBuf>,
    pub http: reqwest::blocking::Client,
}

impl SubsonicClient {
    pub fn new(server: Server, cache_dir: Option<PathBuf>) -> Self {
        let http = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(30))
            .build()
            .unwrap_or_else(|_| reqwest::blocking::Client::new());
        Self { server, cache_dir, http }
    }

    pub fn server(&self) -> &Server {
        &self.server
    }

    // ------------------------------------------------------------------
    // Low-level helpers
    // ------------------------------------------------------------------

    fn build_url(&self, endpoint: &str, params: &[(&str, String)]) -> Result<String, String> {
        let base = self.server.base_url();
        if base.trim().is_empty() {
            return Err("subsonic: empty server URL".into());
        }
        let raw = format!("{}/rest/{}", base, endpoint);
        let mut url = reqwest::Url::parse(&raw)
            .map_err(|e| format!("subsonic: invalid URL: {}", e))?;
        {
            let mut q = url.query_pairs_mut();
            if !self.server.api_key.is_empty() {
                q.append_pair("apiKey", &self.server.api_key);
            } else {
                let salt = random_hex(8);
                let sum = md5::compute(format!("{}{}", self.server.password, salt).as_bytes());
                q.append_pair("u", &self.server.username);
                q.append_pair("t", &format!("{:x}", sum));
                q.append_pair("s", &salt);
            }
            q.append_pair("v", API_VERSION);
            q.append_pair("c", CLIENT_NAME);
            q.append_pair("f", "json");
            for (k, v) in params {
                q.append_pair(k, v);
            }
        }
        Ok(url.to_string())
    }

    fn cache_path(&self, endpoint: &str, params: &[(&str, String)]) -> Option<PathBuf> {
        let dir = self.cache_dir.as_ref()?;
        let mut canon = String::new();
        canon.push_str(&self.server.base_url());
        canon.push('\0');
        canon.push_str(&self.server.username);
        canon.push('\0');
        canon.push_str(endpoint);
        let mut sorted: Vec<(&str, &str)> = params
            .iter()
            .map(|(k, v)| (*k, v.as_str()))
            .collect();
        sorted.sort_unstable();
        for (k, v) in sorted {
            canon.push('\0');
            canon.push_str(k);
            canon.push('=');
            canon.push_str(v);
        }
        let sum = md5::compute(canon.as_bytes());
        Some(dir.join(format!("api-{:x}.json", sum)))
    }

    fn read_cache(&self, path: &Path) -> Option<Value> {
        let data = fs::read(path).ok()?;
        let entry: Value = serde_json::from_slice(&data).ok()?;
        let fetched_at = entry.get("fetched_at")?.as_f64()?;
        let now = now_secs();
        if now - fetched_at >= CACHE_TTL_SECS {
            return None;
        }
        let resp = entry.get("response")?;
        if resp.is_null() {
            return None;
        }
        Some(resp.clone())
    }

    fn write_cache(&self, path: &Path, response: &Value) {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let entry = serde_json::json!({
            "fetched_at": now_secs(),
            "response": response,
        });
        if let Ok(encoded) = serde_json::to_vec(&entry) {
            if write_bytes_atomic(path, &encoded).is_ok() {
                return;
            }
        }
        // Fall back to a direct write (best-effort cache).
        let _ = fs::write(path, serde_json::to_vec(&entry).unwrap_or_default());
    }

    fn invalidate_cache(&self) {
        let Some(dir) = self.cache_dir.as_ref() else {
            return;
        };
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with("api-") && name.ends_with(".json") {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    /// Drop all cached API responses so the next requests hit the server.
    pub fn clear_api_cache(&self) {
        self.invalidate_cache();
    }

    fn get_json(&self, endpoint: &str, params: &[(&str, String)]) -> Result<Value, String> {
        self.get_json_inner(endpoint, params, true)
    }

    /// Like [`Self::get_json`] but always hits the server (used for incremental
    /// library sync so freshly added albums/tracks are not hidden by the short
    /// response cache). The fresh response still refreshes the cache file.
    fn get_json_fresh(&self, endpoint: &str, params: &[(&str, String)]) -> Result<Value, String> {
        self.get_json_inner(endpoint, params, false)
    }

    fn get_json_inner(
        &self,
        endpoint: &str,
        params: &[(&str, String)],
        allow_cached: bool,
    ) -> Result<Value, String> {
        let cache_path = if is_cacheable(endpoint) {
            self.cache_path(endpoint, params)
        } else {
            None
        };
        if allow_cached {
            if let Some(path) = &cache_path {
                if let Some(cached) = self.read_cache(path) {
                    return Ok(cached);
                }
            }
        }

        let url = self.build_url(endpoint, params)?;
        let mut req = self.http.get(&url);
        for (k, v) in &self.server.headers {
            req = req.header(k.as_str(), v.as_str());
        }
        let resp = req
            .send()
            .map_err(|e| format!("subsonic: {}", e))?;
        let status = resp.status();
        let body = resp
            .bytes()
            .map_err(|e| format!("subsonic: {}", e))?;
        if !status.is_success() {
            return Err(format!(
                "subsonic: HTTP {}: {}",
                status.as_u16(),
                trim_body(&body)
            ));
        }
        let root: Value = serde_json::from_slice(&body)
            .map_err(|e| format!("subsonic: decode envelope: {}", e))?;
        let resp_obj = root
            .get("subsonic-response")
            .ok_or_else(|| "subsonic: empty response".to_string())?;
        if !resp_obj.is_object() {
            return Err("subsonic: empty response".into());
        }
        let status_str = resp_obj
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("");
        if status_str != "ok" {
            if let Some(err) = resp_obj.get("error") {
                let msg = err
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim();
                if !msg.is_empty() {
                    return Err(msg.to_string());
                }
                if let Some(code) = err.get("code").and_then(Value::as_i64) {
                    return Err(format!("subsonic: request failed (code {})", code));
                }
            }
            return Err("subsonic: request failed".into());
        }

        if let Some(path) = &cache_path {
            self.write_cache(path, resp_obj);
        }
        Ok(resp_obj.clone())
    }

    fn mutation(&self, endpoint: &str, params: &[(&str, String)]) -> Result<Value, String> {
        let value = self.get_json(endpoint, params)?;
        self.invalidate_cache();
        Ok(value)
    }

    pub fn ping(&self) -> Result<(), String> {
        self.get_json("ping", &[])?;
        Ok(())
    }

    pub fn get_album_list2(
        &self,
        kind: &str,
        size: i32,
        offset: i32,
    ) -> Result<Vec<Album>, String> {
        self.get_album_list2_impl(kind, size, offset, true)
    }

    pub fn get_album_list2_fresh(
        &self,
        kind: &str,
        size: i32,
        offset: i32,
    ) -> Result<Vec<Album>, String> {
        self.get_album_list2_impl(kind, size, offset, false)
    }

    fn get_album_list2_impl(
        &self,
        kind: &str,
        size: i32,
        offset: i32,
        allow_cached: bool,
    ) -> Result<Vec<Album>, String> {
        let params = vec![
            ("type", kind.to_string()),
            ("size", size.to_string()),
            ("offset", offset.to_string()),
        ];
        let resp = if allow_cached {
            self.get_json("getAlbumList2", &params)?
        } else {
            self.get_json_fresh("getAlbumList2", &params)?
        };
        let inner = resp.get("albumList2").and_then(|v| v.get("album"));
        if inner.is_none() && resp.get("albumList2").is_some_and(|v| v.is_array()) {
            return parse_items(resp.get("albumList2"));
        }
        parse_items(inner)
    }

    /// Public album image URL from the OpenSubsonic getAlbumInfo2 endpoint.
    /// Navidrome returns a signed share URL that Discord can fetch directly.
    pub fn get_album_info_image(&self, album_id: &str) -> Result<String, String> {
        if album_id.trim().is_empty() {
            return Ok(String::new());
        }
        let resp = self.get_json("getAlbumInfo2", &[("id", album_id.to_string())])?;
        let Some(info) = resp.get("albumInfo") else {
            return Ok(String::new());
        };
        for key in ["largeImageUrl", "mediumImageUrl", "smallImageUrl"] {
            if let Some(raw) = info.get(key).and_then(|v| v.as_str()) {
                let s = raw.trim();
                if s.is_empty() {
                    continue;
                }
                if s.starts_with("http://") || s.starts_with("https://") {
                    return Ok(s.to_string());
                }
                if let Some(rest) = s.strip_prefix("//") {
                    return Ok(format!("https://{}", rest));
                }
                if s.starts_with('/') {
                    return Ok(format!("{}{}", self.server.base_url(), s));
                }
            }
        }
        Ok(String::new())
    }

    pub fn get_album(&self, id: &str) -> Result<AlbumWithSongs, String> {
        let params = vec![("id", id.to_string())];
        let resp = self.get_json("getAlbum", &params)?;
        get_key_or_default(&resp, "album")
    }

    pub fn get_album_fresh(&self, id: &str) -> Result<AlbumWithSongs, String> {
        let params = vec![("id", id.to_string())];
        let resp = self.get_json_fresh("getAlbum", &params)?;
        get_key_or_default(&resp, "album")
    }

    pub fn get_artists(&self) -> Result<Vec<Artist>, String> {
        let resp = self.get_json("getArtists", &[])?;
        let Some(artists_val) = resp.get("artists") else {
            return Ok(vec![]);
        };
        if artists_val.is_null() {
            return Ok(vec![]);
        }
        if let Some(index) = artists_val.get("index") {
            if index.is_null() {
                return Ok(vec![]);
            }
            let mut out = Vec::new();
            for idx in array_values(Some(index)) {
                if let Some(inner) = idx.get("artist") {
                    out.extend(parse_items::<Artist>(Some(inner))?);
                }
            }
            return Ok(out);
        }
        if let Some(inner) = artists_val.get("artist") {
            return parse_items::<Artist>(Some(inner));
        }
        if artists_val.is_array() {
            return parse_items::<Artist>(Some(artists_val));
        }
        Ok(vec![])
    }

    pub fn get_artist(&self, id: &str) -> Result<ArtistWithAlbums, String> {
        let params = vec![("id", id.to_string())];
        let resp = self.get_json("getArtist", &params)?;
        get_key_or_default(&resp, "artist")
    }

    pub fn get_playlists(&self) -> Result<Vec<Playlist>, String> {
        let resp = self.get_json("getPlaylists", &[])?;
        let inner = resp.get("playlists").and_then(|v| v.get("playlist"));
        if inner.is_none()
            && resp
                .get("playlists")
                .is_some_and(|v| v.is_array())
        {
            return parse_items(resp.get("playlists"));
        }
        parse_items(inner)
    }

    pub fn get_playlist(&self, id: &str) -> Result<PlaylistWithSongs, String> {
        let params = vec![("id", id.to_string())];
        let resp = self.get_json("getPlaylist", &params)?;
        get_key_or_default(&resp, "playlist")
    }

    pub fn can_use_local(&self) -> bool {
        !self.server.local_url.trim().is_empty()
    }

    pub fn search3(&self, query: &str, a: i32, b: i32, c: i32) -> Result<SearchResult3, String> {
        self.search3_offset(query, a, b, c, 0, 0, 0)
    }

    pub fn search3_offset(
        &self,
        query: &str,
        a: i32,
        b: i32,
        c: i32,
        ao: i32,
        bo: i32,
        so: i32,
    ) -> Result<SearchResult3, String> {
        let mut params: Vec<(&str, String)> = vec![
            ("query", query.to_string()),
            ("artistCount", a.to_string()),
            ("albumCount", b.to_string()),
            ("songCount", c.to_string()),
        ];
        if ao > 0 {
            params.push(("artistOffset", ao.to_string()));
        }
        if bo > 0 {
            params.push(("albumOffset", bo.to_string()));
        }
        if so > 0 {
            params.push(("songOffset", so.to_string()));
        }
        let resp = self.get_json("search3", &params)?;
        get_key_or_default(&resp, "searchResult3")
    }

    pub fn get_starred2(&self) -> Result<Starred2, String> {
        let resp = self.get_json("getStarred2", &[])?;
        get_key_or_default(&resp, "starred2")
    }

    pub fn star(&self, id: &str, kind: &str) -> Result<(), String> {
        let key = match kind {
            "album" => "albumId",
            "artist" => "artistId",
            _ => "id",
        };
        let params = vec![(key, id.to_string())];
        self.mutation("star", &params).map(|_| ())
    }

    pub fn unstar(&self, id: &str, kind: &str) -> Result<(), String> {
        let key = match kind {
            "album" => "albumId",
            "artist" => "artistId",
            _ => "id",
        };
        let params = vec![(key, id.to_string())];
        self.mutation("unstar", &params).map(|_| ())
    }

    pub fn set_rating(&self, id: &str, rating: i32) -> Result<(), String> {
        let params = vec![
            ("id", id.to_string()),
            ("rating", rating.to_string()),
        ];
        self.mutation("setRating", &params).map(|_| ())
    }

    pub fn scrobble(&self, id: &str, submission: bool) -> Result<(), String> {
        let params = vec![
            ("id", id.to_string()),
            (
                "submission",
                if submission { "true" } else { "false" }.to_string(),
            ),
        ];
        self.get_json("scrobble", &params).map(|_| ())
    }

    pub fn create_playlist(
        &self,
        name: &str,
        song_ids: &[String],
        playlist_id: Option<&str>,
    ) -> Result<Option<Playlist>, String> {
        let mut params: Vec<(&str, String)> = Vec::new();
        let id = playlist_id.unwrap_or("").trim();
        if !id.is_empty() {
            params.push(("playlistId", id.to_string()));
        } else {
            params.push(("name", name.to_string()));
        }
        for song_id in song_ids {
            if !song_id.is_empty() {
                params.push(("songId", song_id.clone()));
            }
        }
        let resp = self.mutation("createPlaylist", &params)?;
        Ok(decode_created_playlist(&resp))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_playlist(
        &self,
        id: &str,
        name: Option<&str>,
        comment: Option<&str>,
        public: Option<bool>,
        add: &[String],
        remove: &[i32],
    ) -> Result<(), String> {
        let mut params: Vec<(&str, String)> = vec![("playlistId", id.to_string())];
        if let Some(n) = name {
            params.push(("name", n.to_string()));
        }
        if let Some(c) = comment {
            params.push(("comment", c.to_string()));
        }
        if let Some(p) = public {
            params.push(("public", if p { "true" } else { "false" }.to_string()));
        }
        for song_id in add {
            if !song_id.is_empty() {
                params.push(("songIdToAdd", song_id.clone()));
            }
        }
        for index in remove {
            if *index >= 0 {
                params.push(("songIndexToRemove", index.to_string()));
            }
        }
        self.mutation("updatePlaylist", &params).map(|_| ())
    }

    pub fn delete_playlist(&self, id: &str) -> Result<(), String> {
        let params = vec![("id", id.to_string())];
        self.mutation("deletePlaylist", &params).map(|_| ())
    }

    pub fn get_genres(&self) -> Result<Vec<GenreEntry>, String> {
        let resp = self.get_json("getGenres", &[])?;
        let Some(genres) = resp.get("genres") else {
            return Ok(vec![]);
        };
        if let Some(inner) = genres.get("genre") {
            return parse_items::<GenreEntry>(Some(inner));
        }
        if genres.is_array() {
            return parse_items::<GenreEntry>(Some(genres));
        }
        Ok(vec![])
    }

    pub fn get_music_folders(&self) -> Result<Vec<MusicFolder>, String> {
        let resp = self.get_json("getMusicFolders", &[])?;
        let Some(folders) = resp.get("musicFolders") else {
            return Ok(vec![]);
        };
        if let Some(inner) = folders.get("musicFolder") {
            return parse_items::<MusicFolder>(Some(inner));
        }
        if folders.is_array() {
            return parse_items::<MusicFolder>(Some(folders));
        }
        Ok(vec![])
    }

    pub fn stream_url(
        &self,
        song_id: &str,
        quality: &str,
        max_bitrate: i32,
    ) -> Result<String, String> {
        self.stream_url_for_suffix(song_id, "", quality, max_bitrate)
    }

    /// Original-file download endpoint (used for lossless downloads).
    pub fn download_url(&self, song_id: &str) -> Result<String, String> {
        self.build_url("download", &[("id", song_id.to_string())])
    }

    /// Resolve the media URL for the requested download quality. Lossy qualities
    /// use server-side MP3 transcode with the quality's exact bitrate; lossless
    /// native codecs use the original-file endpoint.
    pub fn download_url_for_quality(
        &self,
        song_id: &str,
        suffix: &str,
        quality: &str,
    ) -> Result<String, String> {
        let q = normalize_download_quality(quality);
        if q == "lossless" && Self::codec_native_playable(suffix) {
            return self.download_url(song_id);
        }
        let bitrate = if q == "lossless" { 320 } else { download_quality_bitrate(q) };
        self.stream_url_for_suffix(song_id, suffix, q, bitrate)
    }

    /// True when rodio/symphonia can decode the original file (FLAC, MP3, WAV).
    /// Ogg/Opus/AAC files must be transcoded by the server; Symphonia 0.5
    /// cannot decode Opus and the bundled rodio features do not include it.
    pub fn codec_native_playable(suffix: &str) -> bool {
        matches!(
            suffix.trim().to_ascii_lowercase().as_str(),
            "" | "mp3" | "mp2" | "mp1" | "flac" | "wav" | "wave"
        )
    }

    /// Stream URL that requests an mp3 transcode when the source codec is not
    /// natively playable by the client, even in lossless mode.
    pub fn stream_url_for_suffix(
        &self,
        song_id: &str,
        suffix: &str,
        quality: &str,
        max_bitrate: i32,
    ) -> Result<String, String> {
        let mut params: Vec<(&str, String)> = vec![("id", song_id.to_string())];
        if quality.eq_ignore_ascii_case("lossless") && Self::codec_native_playable(suffix) {
            params.push(("format", "raw".to_string()));
        } else {
            params.push(("format", "mp3".to_string()));
            if max_bitrate > 0 {
                params.push(("maxBitRate", max_bitrate.to_string()));
            }
        }
        self.build_url("stream", &params)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn cover_url(&self, cover_id: &str, size: i32) -> Result<String, String> {
        let trimmed = cover_id.trim();
        if trimmed.is_empty() {
            return Err("subsonic: empty cover id".into());
        }
        if is_remote_url(trimmed) {
            return Ok(trimmed.to_string());
        }
        let mut params: Vec<(&str, String)> = vec![("id", trimmed.to_string())];
        if size > 0 {
            params.push(("size", size.to_string()));
        }
        self.build_url("getCoverArt", &params)
    }

    pub fn download_cover_file(
        &self,
        cover_id: &str,
        size: i32,
        dest: &Path,
    ) -> Result<(), String> {
        let url = self.cover_url(cover_id, size)?;
        let remote = is_remote_url(&url);
        let mut req = self.http.get(&url).timeout(Duration::from_secs(20));
        if !remote {
            for (k, v) in &self.server.headers {
                req = req.header(k.as_str(), v.as_str());
            }
        }
        let resp = req.send().map_err(|e| format!("subsonic: {}", e))?;
        let status = resp.status();
        if !status.is_success() {
            return Err(format!("subsonic: HTTP {}", status.as_u16()));
        }
        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if !content_type.is_empty() && !content_type.starts_with("image/") {
            return Err(format!(
                "subsonic: unexpected cover content type {}",
                content_type
            ));
        }
        let data = resp.bytes().map_err(|e| format!("subsonic: {}", e))?;
        if data.is_empty() {
            return Err("subsonic: empty cover response".into());
        }
        write_bytes_atomic(dest, &data)
    }

    pub fn download_stream_to(
        &self,
        song_id: &str,
        suffix: &str,
        quality: &str,
        max_bitrate: i32,
        dest: &Path,
    ) -> Result<(), String> {
        let cancelled = std::sync::atomic::AtomicBool::new(false);
        self.download_stream_observed(song_id, suffix, quality, max_bitrate, dest, &cancelled, |_, _| {})
            .map(|_| ())
    }

    /// Download a stream to `dest`, reporting `(done_bytes, total_bytes)` and
    /// checking `cancelled` between chunks. Keeps the partial `.part` file
    /// cleanup semantics of `download_stream_to`.
    pub fn download_stream_observed<F>(
        &self,
        song_id: &str,
        suffix: &str,
        quality: &str,
        max_bitrate: i32,
        dest: &Path,
        cancelled: &std::sync::atomic::AtomicBool,
        mut on_progress: F,
    ) -> Result<u64, String>
    where
        F: FnMut(u64, u64),
    {
        use std::io::{Read, Write as IoWrite};
        let _ = max_bitrate;
        let url = self.download_url_for_quality(song_id, suffix, quality)?;
        let mut req = self.http.get(&url);
        for (k, v) in &self.server.headers {
            req = req.header(k.as_str(), v.as_str());
        }
        let mut resp = req.send().map_err(|e| format!("subsonic: {}", e))?;
        let status = resp.status();
        if !status.is_success() {
            return Err(format!("subsonic: HTTP {}", status.as_u16()));
        }
        let total = resp.content_length().unwrap_or(0);
        let parent = dest
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent)
            .map_err(|e| format!("subsonic: create dir {}: {}", parent.display(), e))?;
        let tmp = temp_path_for(dest);
        let mut done: u64 = 0;
        let result = (|| -> Result<u64, String> {
            let mut file = fs::File::create(&tmp)
                .map_err(|e| format!("subsonic: create temp file: {}", e))?;
            let mut buf = [0u8; 64 * 1024];
            loop {
                if cancelled.load(std::sync::atomic::Ordering::Relaxed) {
                    return Err("cancelled".into());
                }
                let n = resp.read(&mut buf).map_err(|e| format!("subsonic: download failed: {}", e))?;
                if n == 0 { break; }
                file.write_all(&buf[..n]).map_err(|e| format!("subsonic: download failed: {}", e))?;
                done += n as u64;
                on_progress(done, total);
            }
            file.flush()
                .map_err(|e| format!("subsonic: flush failed: {}", e))?;
            let _ = file.sync_all();
            Ok(done)
        })();
        let copied = match result {
            Ok(n) => n,
            Err(e) => {
                let _ = fs::remove_file(&tmp);
                return Err(e);
            }
        };
        if copied == 0 {
            let _ = fs::remove_file(&tmp);
            return Err("subsonic: empty stream".into());
        }
        rename_replace(&tmp, dest).map_err(|e| {
            let _ = fs::remove_file(&tmp);
            format!("subsonic: write {}: {}", dest.display(), e)
        })?;
        Ok(copied)
    }

    /// Resumable download to `partial` (kept on cancellation/failure) using
    /// HTTP Range when a partial file already exists, then renames to `dest`.
    pub fn download_stream_resumable<F>(
        &self,
        song_id: &str,
        suffix: &str,
        quality: &str,
        max_bitrate: i32,
        dest: &Path,
        partial: &Path,
        cancelled: &std::sync::atomic::AtomicBool,
        mut on_progress: F,
    ) -> Result<u64, String>
    where
        F: FnMut(u64, u64),
    {
        use std::io::{Read, Write as IoWrite};
        let _ = max_bitrate;
        let url = self.download_url_for_quality(song_id, suffix, quality)?;
        let existing = fs::metadata(partial).map(|m| m.len()).unwrap_or(0);
        let mut req = self.http.get(&url);
        for (k, v) in &self.server.headers {
            req = req.header(k.as_str(), v.as_str());
        }
        if existing > 0 {
            req = req.header(reqwest::header::RANGE, format!("bytes={}-", existing));
        }
        let mut resp = req.send().map_err(|e| format!("subsonic: {}", e))?;
        let status = resp.status();
        if !status.is_success() && status.as_u16() != 206 {
            return Err(format!("subsonic: HTTP {}", status.as_u16()));
        }
        if let Some(parent) = partial.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent).map_err(|e| format!("subsonic: create dir {}: {}", parent.display(), e))?;
        }
        let resumed = status.as_u16() == 206 && existing > 0;
        let mut file = if resumed {
            fs::OpenOptions::new().create(true).append(true).open(partial)
                .map_err(|e| format!("subsonic: open partial: {}", e))?
        } else {
            fs::File::create(partial).map_err(|e| format!("subsonic: create partial: {}", e))?
        };
        let mut done: u64 = if resumed { existing } else { 0 };
        let total: u64 = if resumed {
            resp.content_length().map(|n| existing + n).unwrap_or(0)
        } else {
            resp.content_length().unwrap_or(0)
        };
        on_progress(done, total);
        let mut buf = [0u8; 64 * 1024];
        loop {
            if cancelled.load(std::sync::atomic::Ordering::Relaxed) {
                let _ = file.flush();
                let _ = file.sync_all();
                return Err("cancelled".into());
            }
            let n = resp.read(&mut buf).map_err(|e| format!("subsonic: download failed: {}", e))?;
            if n == 0 { break; }
            file.write_all(&buf[..n]).map_err(|e| format!("subsonic: download failed: {}", e))?;
            done += n as u64;
            on_progress(done, total);
        }
        file.flush().map_err(|e| format!("subsonic: flush failed: {}", e))?;
        let _ = file.sync_all();
        drop(file);
        if done == 0 {
            let _ = fs::remove_file(partial);
            return Err("subsonic: empty stream".into());
        }
        rename_replace(partial, dest).map_err(|e| format!("subsonic: write {}: {}", dest.display(), e))?;
        Ok(done)
    }

    pub fn get_song(&self, id: &str) -> Result<Song, String> {
        let params = vec![("id", id.to_string())];
        let resp = self.get_json("getSong", &params)?;
        get_key_or_default(&resp, "song")
    }
}

// ----------------------------------------------------------------------
// Helpers
// ----------------------------------------------------------------------

fn now_secs() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

fn is_cacheable(endpoint: &str) -> bool {
    matches!(
        endpoint,
        "getAlbumList2"
            | "getAlbum"
            | "getArtists"
            | "getArtist"
            | "getPlaylists"
            | "getPlaylist"
            | "search3"
            | "getStarred2"
            | "getGenres"
            | "getMusicFolders"
            | "getSong"
    )
}

fn is_remote_url(s: &str) -> bool {
    let lower = s.trim().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://")
}

fn trim_body(body: &[u8]) -> String {
    let msg = String::from_utf8_lossy(body);
    let msg = msg.trim();
    if msg.chars().count() > 200 {
        msg.chars().take(200).collect()
    } else {
        msg.to_string()
    }
}

fn random_hex(n: usize) -> String {
    let mut bytes = vec![0u8; (n + 1) / 2];
    use std::io::Read as _;
    let ok = fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .is_ok();
    if !ok {
        static CTR: AtomicU64 = AtomicU64::new(0);
        let c = CTR.fetch_add(1, Ordering::Relaxed) as u128;
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let pid = std::process::id() as u128;
        let mixed = nanos ^ (pid << 64) ^ c.wrapping_mul(0x9e37_79b9_7f4a_7c15);
        let digest = md5::compute(mixed.to_le_bytes());
        for (i, b) in bytes.iter_mut().enumerate() {
            *b = digest.0[i % 16];
        }
    }
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{:02x}", b));
    }
    out.truncate(n);
    out
}

fn get_key_or_default<T>(resp: &Value, key: &str) -> Result<T, String>
where
    T: DeserializeOwned + Default,
{
    match resp.get(key) {
        None | Some(Value::Null) => Ok(T::default()),
        Some(value) => serde_json::from_value(value.clone())
            .map_err(|e| format!("subsonic: decode {}: {}", key, e)),
    }
}

fn array_values(value: Option<&Value>) -> Vec<Value> {
    match value {
        Some(Value::Array(items)) => items.clone(),
        Some(Value::Object(_)) => vec![value.unwrap().clone()],
        _ => Vec::new(),
    }
}

fn parse_items<T: DeserializeOwned>(value: Option<&Value>) -> Result<Vec<T>, String> {
    let mut out = Vec::new();
    for item in array_values(value) {
        if item.is_null() {
            continue;
        }
        out.push(
            serde_json::from_value(item)
                .map_err(|e| format!("subsonic: decode list item: {}", e))?,
        );
    }
    Ok(out)
}

fn decode_playlist_value(value: &Value, depth: usize) -> Option<Playlist> {
    if depth > 6 {
        return None;
    }
    match value {
        Value::Null => None,
        Value::Array(items) => {
            for item in items {
                if let Some(p) = decode_playlist_value(item, depth + 1) {
                    return Some(p);
                }
            }
            None
        }
        Value::Object(map) => {
            if let Some(nested) = map.get("playlist") {
                return decode_playlist_value(nested, depth + 1);
            }
            if let Some(nested) = map.get("playlists") {
                return decode_playlist_value(nested, depth + 1);
            }
            serde_json::from_value::<Playlist>(value.clone()).ok()
        }
        _ => None,
    }
}

fn decode_created_playlist(resp: &Value) -> Option<Playlist> {
    for key in ["playlist", "playlists"] {
        if let Some(value) = resp.get(key) {
            if let Some(p) = decode_playlist_value(value, 0) {
                return Some(p);
            }
        }
    }
    None
}

fn temp_path_for(dest: &Path) -> PathBuf {
    static CTR: AtomicU64 = AtomicU64::new(0);
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let n = CTR.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    parent.join(format!(".aurora-tmp-{}-{}-{}.part", pid, n, nanos))
}

fn rename_replace(tmp: &Path, dest: &Path) -> std::io::Result<()> {
    match fs::rename(tmp, dest) {
        Ok(()) => Ok(()),
        Err(first) => {
            if dest.exists() {
                let _ = fs::remove_file(dest);
                fs::rename(tmp, dest)
            } else {
                Err(first)
            }
        }
    }
}

fn write_bytes_atomic(dest: &Path, data: &[u8]) -> Result<(), String> {
    let parent = dest
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)
        .map_err(|e| format!("create dir {}: {}", parent.display(), e))?;
    let tmp = temp_path_for(dest);
    let write_result = (|| -> std::io::Result<()> {
        let mut file = fs::File::create(&tmp)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = file.set_permissions(fs::Permissions::from_mode(0o600));
        }
        file.write_all(data)?;
        let _ = file.sync_all();
        file.flush()?;
        Ok(())
    })();
    if let Err(e) = write_result {
        let _ = fs::remove_file(&tmp);
        return Err(format!("write temp file: {}", e));
    }
    rename_replace(&tmp, dest).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("write {}: {}", dest.display(), e)
    })
}

// ----------------------------------------------------------------------
// Lyrics
// ----------------------------------------------------------------------

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct LyricsCacheData {
    #[serde(default)]
    plain_lyrics: String,
    #[serde(default)]
    synced_lyrics: String,
    #[serde(default)]
    instrumental: bool,
    /// Whether Musixmatch was already consulted for this cached result.
    #[serde(default)]
    musixmatch_checked: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
struct LrcLibItem {
    #[serde(default, rename = "syncedLyrics")]
    synced_lyrics: String,
    #[serde(default, rename = "plainLyrics")]
    plain_lyrics: String,
    #[serde(default)]
    instrumental: bool,
}

fn lyrics_cache_key(song: &Song) -> String {
    format!(
        "{}|{}|{}|{}",
        song.title.trim().to_lowercase(),
        song.artist.trim().to_lowercase(),
        song.album.trim().to_lowercase(),
        song.duration
    )
}

const MUSIXMATCH_BASE_URL: &str = "https://apic-appmobile.musixmatch.com/ws/1.1/";
const MUSIXMATCH_APP_ID: &str = "mac-ios-v2.0";
const MUSIXMATCH_USER_AGENT: &str =
    "Musixmatch/2025120901 CFNetwork/3860.300.31 Darwin/25.2.0";
const MUSIXMATCH_TOKEN_TTL_SECS: u64 = 6 * 60 * 60;

static MUSIXMATCH_TOKEN: OnceLock<Mutex<Option<(String, Instant)>>> = OnceLock::new();

#[derive(Clone, Debug, Default, Deserialize)]
struct MxmTrack {
    #[serde(default)]
    track_id: u64,
    #[serde(default)]
    track_name: String,
    #[serde(default)]
    artist_name: String,
    #[serde(default)]
    album_name: String,
    #[serde(default)]
    track_length: i64,
    #[serde(default)]
    has_lyrics: i32,
    #[serde(default)]
    has_subtitles: i32,
    #[serde(default)]
    instrumental: i32,
}

fn lyrics_rank(data: &LyricsCacheData) -> u8 {
    if !parse_lrc_lines(&data.synced_lyrics).is_empty() {
        return 3;
    }
    if data.instrumental && data.synced_lyrics.is_empty() && data.plain_lyrics.is_empty() {
        return 2;
    }
    if !plain_lyric_lines(&data.plain_lyrics).is_empty() {
        return 2;
    }
    if !plain_lyric_lines(&remove_lrc_marks(&data.synced_lyrics)).is_empty() {
        return 2;
    }
    0
}

fn pick_better_lyrics(
    best: Option<LyricsCacheData>,
    candidate: Option<LyricsCacheData>,
) -> Option<LyricsCacheData> {
    let Some(candidate) = candidate else {
        return best;
    };
    let candidate_rank = lyrics_rank(&candidate);
    if candidate_rank == 0 {
        return best;
    }
    match best {
        Some(current) if lyrics_rank(&current) >= candidate_rank => Some(current),
        _ => Some(candidate),
    }
}

fn fold_lyrics_match(text: &str) -> String {
    text.chars()
        .flat_map(|ch| ch.to_lowercase())
        .filter(|ch| ch.is_alphanumeric())
        .collect()
}

fn musixmatch_track_score(track: &MxmTrack, song: &Song) -> Option<i32> {
    let want_title = fold_lyrics_match(&song.title);
    let track_title = fold_lyrics_match(&track.track_name);
    if want_title.is_empty() || track_title.is_empty() {
        return None;
    }
    if !(track_title == want_title
        || track_title.contains(&want_title)
        || want_title.contains(&track_title))
    {
        return None;
    }
    let mut score = if track_title == want_title { 100 } else { 50 };
    let want_artist = fold_lyrics_match(&song.artist);
    let track_artist = fold_lyrics_match(&track.artist_name);
    if !want_artist.is_empty() && !track_artist.is_empty() {
        if want_artist == track_artist {
            score += 60;
        } else if track_artist.contains(&want_artist) || want_artist.contains(&track_artist) {
            score += 25;
        } else {
            score -= 40;
        }
    }
    if !song.album.trim().is_empty()
        && !track.album_name.trim().is_empty()
        && fold_lyrics_match(&song.album) == fold_lyrics_match(&track.album_name)
    {
        score += 15;
    }
    if song.duration > 0 && track.track_length > 0 {
        let diff = (song.duration as i64 - track.track_length).abs();
        if diff <= 2 {
            score += 40;
        } else if diff <= 8 {
            score += 20;
        } else if diff <= 20 {
            score += 5;
        } else if diff > 45 {
            score -= 50;
        } else {
            score -= 20;
        }
    }
    if track.has_subtitles == 1 {
        score += 2;
    }
    let lower_track = track.track_name.to_lowercase();
    let lower_want = song.title.to_lowercase();
    for variant in ["live", "remix", "karaoke", "instrumental", "cover", "acoustic"] {
        if lower_track.contains(variant) && !lower_want.contains(variant) {
            score -= 60;
        }
    }
    Some(score)
}

fn pick_musixmatch_track(tracks: &[MxmTrack], song: &Song) -> Option<MxmTrack> {
    let mut best: Option<(i32, &MxmTrack)> = None;
    for track in tracks {
        if track.track_id == 0
            || (track.has_lyrics == 0 && track.has_subtitles == 0 && track.instrumental != 1)
        {
            continue;
        }
        let Some(score) = musixmatch_track_score(track, song) else {
            continue;
        };
        if best.map_or(true, |(best_score, _)| score > best_score) {
            best = Some((score, track));
        }
    }
    best.filter(|(score, _)| *score >= 20)
        .map(|(_, track)| track.clone())
}

fn musixmatch_request(
    client: &reqwest::blocking::Client,
    endpoint: &str,
    params: &[(&str, String)],
    token: Option<&str>,
) -> Result<Value, String> {
    let mut url = reqwest::Url::parse(&format!("{MUSIXMATCH_BASE_URL}{endpoint}"))
        .map_err(|e| e.to_string())?;
    {
        let mut query = url.query_pairs_mut();
        query.append_pair("format", "json");
        query.append_pair("app_id", MUSIXMATCH_APP_ID);
        for (key, value) in params {
            query.append_pair(key, value);
        }
        if let Some(token) = token {
            query.append_pair("usertoken", token);
        }
    }
    let cookie = match token {
        Some(token) => format!("x-mxm-token-guid={token}"),
        None => "x-mxm-token-guid=".to_string(),
    };
    let response = client
        .get(url.as_str())
        .header(reqwest::header::USER_AGENT, MUSIXMATCH_USER_AGENT)
        .header("X-User-Agent", MUSIXMATCH_USER_AGENT)
        .header("X-Cookie", cookie)
        .header("x-mxm-app-version", "10.1.1")
        .header("Accept-Language", "en-US,en;q=0.9")
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status().as_u16()));
    }
    response.json::<Value>().map_err(|e| e.to_string())
}

fn musixmatch_status(value: &Value) -> i64 {
    value
        .pointer("/message/header/status_code")
        .and_then(Value::as_i64)
        .unwrap_or(0)
}

fn invalidate_musixmatch_token() {
    if let Some(cache) = MUSIXMATCH_TOKEN.get() {
        if let Ok(mut guard) = cache.lock() {
            *guard = None;
        }
    }
}

fn musixmatch_token(client: &reqwest::blocking::Client) -> Result<String, String> {
    let cache = MUSIXMATCH_TOKEN.get_or_init(|| Mutex::new(None));
    if let Ok(guard) = cache.lock() {
        if let Some((token, at)) = guard.as_ref() {
            if !token.is_empty()
                && at.elapsed() < Duration::from_secs(MUSIXMATCH_TOKEN_TTL_SECS)
            {
                return Ok(token.clone());
            }
        }
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
        .to_string();
    let value = musixmatch_request(client, "token.get", &[("t", stamp)], None)?;
    let code = musixmatch_status(&value);
    if code != 200 {
        return Err(format!("Musixmatch token status {code}"));
    }
    let token = value
        .pointer("/message/body/user_token")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if token.is_empty() || token.starts_with("UpgradeOnly") || token.chars().all(|c| c == '0') {
        return Err("Musixmatch token unavailable".into());
    }
    if let Ok(mut guard) = cache.lock() {
        *guard = Some((token.clone(), Instant::now()));
    }
    Ok(token)
}

fn musixmatch_api_get(
    client: &reqwest::blocking::Client,
    endpoint: &str,
    params: &[(&str, String)],
    allow_not_found: bool,
) -> Result<Option<Value>, String> {
    let mut token = musixmatch_token(client)?;
    for attempt in 0..2 {
        let value = musixmatch_request(client, endpoint, params, Some(&token))?;
        match musixmatch_status(&value) {
            200 => return Ok(Some(value)),
            404 if allow_not_found => return Ok(None),
            401 if attempt == 0 => {
                invalidate_musixmatch_token();
                token = musixmatch_token(client)?;
            }
            code => return Err(format!("Musixmatch status {code}")),
        }
    }
    Err("Musixmatch request failed".into())
}

fn fetch_lrclib_lyrics(song: &Song) -> Result<Option<LyricsCacheData>, String> {
    if song.title.trim().is_empty() {
        return Ok(None);
    }
    let mut url = reqwest::Url::parse("https://lrclib.net/api/search")
        .map_err(|_| "No lyrics found".to_string())?;
    {
        let mut q = url.query_pairs_mut();
        q.append_pair("track_name", song.title.trim());
        if !song.artist.trim().is_empty() {
            q.append_pair("artist_name", song.artist.trim());
        }
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|_| "No lyrics found".to_string())?;
    let resp = client
        .get(url.as_str())
        .header(reqwest::header::USER_AGENT, LYRICS_USER_AGENT)
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .map_err(|_| "No lyrics found".to_string())?;
    if !resp.status().is_success() {
        return Err("No lyrics found".into());
    }
    let items: Vec<LrcLibItem> = resp
        .json()
        .map_err(|_| "No lyrics found".to_string())?;
    let Some(item) = items.into_iter().find(|item| {
        !item.synced_lyrics.is_empty()
            || !item.plain_lyrics.is_empty()
            || item.instrumental
    }) else {
        return Ok(None);
    };
    Ok(Some(LyricsCacheData {
        plain_lyrics: item.plain_lyrics,
        synced_lyrics: item.synced_lyrics,
        instrumental: item.instrumental,
        musixmatch_checked: false,
    }))
}

fn fetch_musixmatch_lyrics(song: &Song) -> Result<Option<LyricsCacheData>, String> {
    if song.title.trim().is_empty() {
        return Ok(None);
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|e| e.to_string())?;
    let mut search_params: Vec<(&str, String)> = vec![
        ("q_track", song.title.trim().to_string()),
        ("page_size", "5".to_string()),
        ("page", "1".to_string()),
        ("s_track_rating", "desc".to_string()),
    ];
    if !song.artist.trim().is_empty() {
        search_params.push(("q_artist", song.artist.trim().to_string()));
    }
    let Some(search) =
        musixmatch_api_get(&client, "track.search", &search_params, false)?
    else {
        return Ok(None);
    };
    let tracks: Vec<MxmTrack> = search
        .pointer("/message/body/track_list")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.get("track").cloned())
                .filter_map(|value| serde_json::from_value::<MxmTrack>(value).ok())
                .collect()
        })
        .unwrap_or_default();
    let Some(track) = pick_musixmatch_track(&tracks, song) else {
        return Ok(None);
    };
    let track_id = track.track_id.to_string();
    let mut synced = String::new();
    let mut plain = String::new();
    let mut instrumental = track.instrumental == 1;
    if track.has_subtitles != 0 {
        match musixmatch_api_get(
            &client,
            "track.subtitle.get",
            &[
                ("track_id", track_id.clone()),
                ("subtitle_format", "lrc".to_string()),
            ],
            true,
        )? {
            Some(subtitle) => {
                if subtitle
                    .pointer("/message/header/instrumental")
                    .and_then(Value::as_i64)
                    == Some(1)
                {
                    instrumental = true;
                }
                if let Some(body) = subtitle
                    .pointer("/message/body/subtitle/subtitle_body")
                    .and_then(Value::as_str)
                {
                    if !body.trim().is_empty() {
                        synced = body.trim().to_string();
                    }
                }
            }
            None => {}
        }
    }
    let need_plain = synced.is_empty() || parse_lrc_lines(&synced).is_empty();
    if track.has_lyrics != 0 && need_plain {
        if let Some(lyrics) = musixmatch_api_get(
            &client,
            "track.lyrics.get",
            &[("track_id", track_id)],
            true,
        )? {
            if lyrics
                .pointer("/message/body/lyrics/instrumental")
                .and_then(Value::as_i64)
                == Some(1)
            {
                instrumental = true;
            }
            if let Some(body) = lyrics
                .pointer("/message/body/lyrics/lyrics_body")
                .and_then(Value::as_str)
            {
                if !body.trim().is_empty() {
                    plain = body.trim().to_string();
                }
            }
        }
    }
    if synced.is_empty() && plain.is_empty() && !instrumental {
        return Ok(None);
    }
    Ok(Some(LyricsCacheData {
        plain_lyrics: plain,
        synced_lyrics: synced,
        instrumental,
        musixmatch_checked: true,
    }))
}

pub fn fetch_lyrics_sync(song: &Song, lyrics_dir: &Path) -> Result<LyricsDocument, String> {
    let key = lyrics_cache_key(song);
    let sum = md5::compute(key.as_bytes());
    let cache_path = lyrics_dir.join(format!("lyrics-{:x}.json", sum));

    let cached = fs::read(&cache_path)
        .ok()
        .and_then(|raw| serde_json::from_slice::<LyricsCacheData>(&raw).ok())
        .filter(|data| lyrics_rank(data) > 0);
    let from_cache = cached.is_some();
    let mut best = if let Some(data) = cached {
        if lyrics_rank(&data) >= 3 || data.musixmatch_checked {
            return Ok(build_lyrics_document(&data, &song.title, &song.artist));
        }
        Some(data)
    } else {
        None
    };

    if !from_cache {
        if let Ok(Some(lrclib)) = fetch_lrclib_lyrics(song) {
            best = pick_better_lyrics(best, Some(lrclib));
        }
    }

    let mut musixmatch_checked = best
        .as_ref()
        .map(|data| data.musixmatch_checked)
        .unwrap_or(false);
    if best.as_ref().map(lyrics_rank).unwrap_or(0) < 3 {
        match fetch_musixmatch_lyrics(song) {
            Ok(Some(mm)) => {
                musixmatch_checked = true;
                best = pick_better_lyrics(best, Some(mm));
            }
            Ok(None) => {
                musixmatch_checked = true;
            }
            Err(_) => {}
        }
    }

    let Some(mut data) = best else {
        return Err("No lyrics found".into());
    };
    let doc = build_lyrics_document(&data, &song.title, &song.artist);
    if doc.lines.is_empty() {
        return Err("No lyrics found".into());
    }
    data.musixmatch_checked = doc.timed || musixmatch_checked;
    if !from_cache || data.musixmatch_checked {
        let _ = fs::create_dir_all(lyrics_dir);
        if let Ok(encoded) = serde_json::to_vec(&data) {
            let _ = write_bytes_atomic(&cache_path, &encoded);
        }
    }
    Ok(doc)
}
fn build_lyrics_document(data: &LyricsCacheData, title: &str, artist: &str) -> LyricsDocument {
    let mut doc = LyricsDocument {
        lines: Vec::new(),
        timed: false,
        instrumental: data.instrumental,
        title: title.to_string(),
        artist: artist.to_string(),
    };
    if data.instrumental && data.synced_lyrics.is_empty() && data.plain_lyrics.is_empty() {
        doc.lines = vec![LyricLine {
            time: 0.0,
            text: "Instrumental".into(),
        }];
        return doc;
    }
    let timed = parse_lrc_lines(&data.synced_lyrics);
    if !timed.is_empty() {
        doc.timed = true;
        doc.lines = timed;
        return doc;
    }
    let plain = plain_lyric_lines(&data.plain_lyrics);
    if !plain.is_empty() {
        doc.lines = plain;
        return doc;
    }
    let stripped = remove_lrc_marks(&data.synced_lyrics);
    let plain = plain_lyric_lines(&stripped);
    if !plain.is_empty() {
        doc.lines = plain;
    }
    doc
}

/// Parse an LRC timestamp starting at `start` (which must be a `[`).
/// Returns `(end_index, seconds)`.
fn parse_timestamp_at(bytes: &[u8], start: usize) -> Option<(usize, f64)> {
    if bytes.get(start) != Some(&b'[') {
        return None;
    }
    let len = bytes.len();
    let mut i = start + 1;
    let m_start = i;
    while i < len && bytes[i].is_ascii_digit() && i - m_start < 4 {
        i += 1;
    }
    let m_len = i - m_start;
    if m_len == 0 || m_len > 3 {
        return None;
    }
    if bytes.get(i) != Some(&b':') {
        return None;
    }
    i += 1;
    let s_start = i;
    while i < len && bytes[i].is_ascii_digit() && i - s_start < 3 {
        i += 1;
    }
    let s_len = i - s_start;
    if s_len != 2 {
        return None;
    }
    let frac;
    if matches!(bytes.get(i), Some(&b'.') | Some(&b':')) {
        let f_start = i + 1;
        let mut j = f_start;
        while j < len && bytes[j].is_ascii_digit() && j - f_start < 4 {
            j += 1;
        }
        let f_len = j - f_start;
        if f_len == 0 {
            return None;
        }
        if f_len > 3 {
            return None;
        }
        let value: u32 = std::str::from_utf8(&bytes[f_start..j]).ok()?.parse().ok()?;
        frac = match f_len {
            1 => value as f64 / 10.0,
            2 => value as f64 / 100.0,
            _ => value as f64 / 1000.0,
        };
        i = j;
    } else {
        frac = 0.0;
    }
    if bytes.get(i) != Some(&b']') {
        return None;
    }
    i += 1;
    let minutes: u32 = std::str::from_utf8(&bytes[m_start..m_start + m_len])
        .ok()?
        .parse()
        .ok()?;
    let seconds: u32 = std::str::from_utf8(&bytes[s_start..s_start + s_len])
        .ok()?
        .parse()
        .ok()?;
    Some((i, (minutes * 60 + seconds) as f64 + frac))
}

fn strip_angle_tags(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            if let Some(rel) = bytes[i + 1..].iter().position(|&b| b == b'>') {
                i = i + 1 + rel + 1;
                continue;
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn remove_lrc_marks(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'[' {
            if let Some((end, _)) = parse_timestamp_at(bytes, i) {
                i = end;
                continue;
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

pub fn parse_lrc_lines(raw: &str) -> Vec<LyricLine> {
    if raw.trim().is_empty() {
        return Vec::new();
    }
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines: Vec<LyricLine> = Vec::new();
    for row in normalized.split('\n') {
        let bytes = row.as_bytes();
        let mut marks: Vec<(usize, f64)> = Vec::new();
        let mut idx = 0;
        while idx < bytes.len() {
            if bytes[idx] == b'[' {
                if let Some((end, time)) = parse_timestamp_at(bytes, idx) {
                    marks.push((end, time));
                    idx = end;
                    continue;
                }
            }
            idx += 1;
        }
        if marks.is_empty() {
            continue;
        }
        let last_end = marks[marks.len() - 1].0;
        let tail = row.get(last_end..).unwrap_or("");
        let cleaned = strip_angle_tags(tail);
        let text = cleaned.trim();
        if text.is_empty() {
            continue;
        }
        for (_, time) in marks {
            lines.push(LyricLine {
                time,
                text: text.to_string(),
            });
        }
    }
    lines.sort_by(|a, b| {
        a.time
            .partial_cmp(&b.time)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    lines
}

fn plain_lyric_lines(text: &str) -> Vec<LyricLine> {
    if text.trim().is_empty() {
        return Vec::new();
    }
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines = Vec::new();
    let mut last_blank = false;
    for row in normalized.split('\n') {
        let trimmed = row.trim();
        if trimmed.is_empty() {
            if !last_blank {
                lines.push(LyricLine {
                    time: 0.0,
                    text: " ".into(),
                });
                last_blank = true;
            }
            continue;
        }
        last_blank = false;
        lines.push(LyricLine {
            time: 0.0,
            text: trimmed.to_string(),
        });
    }
    lines
}

// ----------------------------------------------------------------------
// Play history
// ----------------------------------------------------------------------

pub fn load_play_history(path: &Path) -> Vec<PlayRecord> {
    let Ok(raw) = fs::read(path) else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_slice::<Value>(&raw) else {
        return Vec::new();
    };
    let Some(items) = value.as_array() else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        if !item.is_object() {
            continue;
        }
        out.push(PlayRecord {
            song_id: json_string(item, "song_id"),
            title: json_string(item, "title"),
            artist: json_string(item, "artist"),
            artist_id: json_string(item, "artist_id"),
            album: json_string(item, "album"),
            album_id: json_string(item, "album_id"),
            genre: json_string(item, "genre"),
            cover_art: json_string(item, "cover_art"),
            duration: json_i32(item, "duration"),
            played_seconds: json_i32(item, "played_seconds"),
            played_at: parse_played_at(item.get("played_at")),
        });
    }
    out
}

pub fn save_play_history(path: &Path, records: &[PlayRecord]) {
    let items: Vec<Value> = records
        .iter()
        .map(|r| {
            serde_json::json!({
                "song_id": r.song_id.clone(),
                "title": r.title.clone(),
                "artist": r.artist.clone(),
                "artist_id": r.artist_id.clone(),
                "album": r.album.clone(),
                "album_id": r.album_id.clone(),
                "genre": r.genre.clone(),
                "cover_art": r.cover_art.clone(),
                "duration": r.duration,
                "played_seconds": r.played_seconds,
                "played_at": unix_to_rfc3339(r.played_at),
            })
        })
        .collect();
    let Ok(encoded) = serde_json::to_vec(&Value::Array(items)) else {
        return;
    };
    if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        let _ = fs::create_dir_all(parent);
    }
    let _ = write_bytes_atomic(path, &encoded);
}

fn json_string(value: &Value, key: &str) -> String {
    value
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn json_i32(value: &Value, key: &str) -> i32 {
    match value.get(key) {
        Some(Value::Number(n)) => n
            .as_i64()
            .map(|v| v as i32)
            .or_else(|| n.as_f64().map(|v| v as i32))
            .unwrap_or(0),
        Some(Value::String(s)) => s.trim().parse::<i32>().unwrap_or(0),
        _ => 0,
    }
}

fn parse_played_at(value: Option<&Value>) -> f64 {
    match value {
        Some(Value::Number(n)) => n.as_f64().unwrap_or(0.0),
        Some(Value::String(s)) => parse_rfc3339(s)
            .or_else(|| s.trim().parse::<f64>().ok())
            .unwrap_or(0.0),
        _ => 0.0,
    }
}

fn parse_rfc3339(s: &str) -> Option<f64> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let t_idx = s.find(|c| c == 'T' || c == 't' || c == ' ')?;
    let date = &s[..t_idx];
    let time_tz = &s[t_idx + 1..];
    let date_parts: Vec<&str> = date.split('-').collect();
    if date_parts.len() != 3 {
        return None;
    }
    let year: i64 = date_parts[0].parse().ok()?;
    let month: u32 = date_parts[1].parse().ok()?;
    let day: u32 = date_parts[2].parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }

    let mut tp = time_tz;
    let mut tz_offset: i64 = 0;
    if let Some(idx) = tp.find(|c| c == '+' || c == '-') {
        let (a, off) = tp.split_at(idx);
        tp = a;
        let sign = if off.starts_with('-') { -1 } else { 1 };
        let off = &off[1..];
        let mut off_parts = off.split(':');
        let oh: i64 = off_parts.next()?.parse().ok()?;
        let om: i64 = off_parts.next().unwrap_or("0").parse().ok()?;
        tz_offset = sign * (oh * 3600 + om * 60);
    } else if tp.ends_with('Z') || tp.ends_with('z') {
        tp = &tp[..tp.len() - 1];
    } else if let Some(idx) = tp.find(|c| c == 'Z' || c == 'z') {
        tp = &tp[..idx];
    }

    let time_parts: Vec<&str> = tp.split(':').collect();
    if time_parts.len() < 3 {
        return None;
    }
    let hour: i64 = time_parts[0].parse().ok()?;
    let minute: i64 = time_parts[1].parse().ok()?;
    let second: f64 = time_parts[2].parse().ok()?;
    if !(0..=23).contains(&hour) || !(0..=59).contains(&minute) {
        return None;
    }
    let days = days_from_civil(year, month, day);
    let secs = days as f64 * 86400.0
        + hour as f64 * 3600.0
        + minute as f64 * 60.0
        + second
        - tz_offset as f64;
    Some(secs)
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = if m > 2 {
        m as i64 - 3
    } else {
        m as i64 + 9
    };
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m as u32, d as u32)
}

fn unix_to_rfc3339(t: f64) -> String {
    let total = if t.is_finite() && t > 0.0 {
        t.floor() as i64
    } else {
        0
    };
    let days = total.div_euclid(86400);
    let rem = total.rem_euclid(86400);
    let (year, month, day) = civil_from_days(days);
    let hour = rem / 3600;
    let minute = (rem % 3600) / 60;
    let second = rem % 60;
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
        year, month, day, hour, minute, second
    )
}

#[cfg(test)]
mod lyrics_tests {
    use super::*;

    #[test]
    fn lyrics_priority_and_musixmatch_track_selection() {
        let plain = LyricsCacheData {
            plain_lyrics: "hello\nworld".into(),
            ..Default::default()
        };
        let synced = LyricsCacheData {
            synced_lyrics: "[00:01.00]hello\n[00:02.00]world".into(),
            ..Default::default()
        };
        let empty = LyricsCacheData::default();
        assert_eq!(lyrics_rank(&plain), 2);
        assert_eq!(lyrics_rank(&synced), 3);
        assert_eq!(lyrics_rank(&empty), 0);
        let chosen = pick_better_lyrics(Some(plain.clone()), Some(synced)).unwrap();
        assert_eq!(lyrics_rank(&chosen), 3);
        let kept = pick_better_lyrics(Some(plain), Some(empty)).unwrap();
        assert_eq!(lyrics_rank(&kept), 2);

        let song = Song {
            title: "Bohemian Rhapsody".into(),
            artist: "Queen".into(),
            duration: 355,
            ..Default::default()
        };
        let tracks = vec![
            MxmTrack {
                track_id: 1,
                track_name: "Bohemian Rhapsody - Live".into(),
                artist_name: "Queen".into(),
                track_length: 420,
                has_lyrics: 1,
                has_subtitles: 1,
                ..Default::default()
            },
            MxmTrack {
                track_id: 2,
                track_name: "Bohemian Rhapsody".into(),
                artist_name: "Queen".into(),
                track_length: 355,
                has_lyrics: 1,
                has_subtitles: 1,
                ..Default::default()
            },
        ];
        assert_eq!(pick_musixmatch_track(&tracks, &song).unwrap().track_id, 2);
    }

}

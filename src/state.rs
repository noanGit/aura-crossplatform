use eframe::egui::{Color32, Pos2};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::Instant;

use crate::api::SubsonicClient;
use crate::audio::{AudioEngine, AudioEvent};
use crate::images::ImageCache;
use crate::model::*;
use crate::i18n;

#[derive(Clone, Debug)]
pub struct DownloadJob {
    pub id: String,
    pub song_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub cover_art: String,
    pub status: String,
    pub progress: f64,
    pub error: String,
}

#[derive(Clone, Debug, Default)]
pub struct Mix {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub subtitle: String,
    pub category: String,
    pub template_seed: String,
    pub songs: Vec<Song>,
    pub cover_ids: Vec<String>,
    pub duration_seconds: i32,
    pub palette: [String; 3],
    pub accent: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SongSortColumn { Title, Album, Artist, Rating, Duration }
impl SongSortColumn {
    pub fn key(self) -> &'static str {
        match self { Self::Title => "title", Self::Album => "album", Self::Artist => "artist", Self::Rating => "rating", Self::Duration => "duration" }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SongSortDir { Asc, Desc }
impl SongSortDir {
    pub fn opposite(self) -> Self { match self { Self::Asc => Self::Desc, Self::Desc => Self::Asc } }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SongSort { pub column: SongSortColumn, pub dir: SongSortDir }

#[derive(Clone, Copy, Debug, Default)]
pub struct ShelfScrollState {
    pub offset: f32,
    pub target: f32,
    pub anim_from: f32,
    pub anim_start: f64,
    pub anim_dur: f32,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct LibraryCache {
    #[serde(default)] pub songs: Vec<Song>,
    #[serde(default)] pub albums: Vec<Album>,
}

/// Shared, immutable library snapshot built and owned off the UI thread. Used
/// for background mix generation and cache serialization without cloning the
/// full library on the UI thread.
#[derive(Clone, Debug, Default)]
pub struct LibrarySnapshot {
    pub songs: Vec<Song>,
    pub albums: Vec<Album>,
}

pub struct SortedLibraryCache {
    pub sort: SongSort,
    pub library_rev: u64,
    pub ratings_rev: u64,
    pub songs: Vec<Song>,
}

pub struct SortedSongsViewCache {
    pub sort: SongSort,
    pub ratings_rev: u64,
    pub signature: u64,
    pub songs: Arc<Vec<Song>>,
}

#[derive(Clone, Debug, Default)]
pub struct WrappedSong {
    pub id: String,
    pub name: String,
    pub artist: String,
    pub artist_id: String,
    pub cover_art: String,
    pub plays: i32,
    pub seconds: i32,
}

#[derive(Clone, Debug, Default)]
pub struct WrappedArtist {
    pub id: String,
    pub name: String,
    pub cover_art: String,
    pub plays: i32,
    pub seconds: i32,
}

#[derive(Clone, Debug, Default)]
pub struct WrappedAlbum {
    pub id: String,
    pub name: String,
    pub artist: String,
    pub artist_id: String,
    pub cover_art: String,
    pub plays: i32,
    pub seconds: i32,
}

#[derive(Clone, Debug, Default)]
pub struct WrappedGenre {
    pub id: String,
    pub name: String,
    pub plays: i32,
    pub seconds: i32,
}

#[derive(Clone, Debug, Default)]
pub struct WrappedState {
    pub kind: String,
    pub year: i32,
    pub month: i32,
    pub total_plays: i32,
    pub total_minutes: i32,
    pub total_duration_seconds: i32,
    pub has_data: bool,
    pub unique_songs: i32,
    pub unique_artists: i32,
    pub unique_albums: i32,
    pub unique_genres: i32,
    pub favorite_genre: String,
    pub favorite_artist: String,
    pub personality: String,
    pub top_songs: Vec<(String, String, i32)>,
    pub top_artists: Vec<(String, i32)>,
    pub top_albums: Vec<(String, String, i32)>,
    pub top_genres: Vec<(String, i32)>,
    pub top_songs_detail: Vec<WrappedSong>,
    pub top_artists_detail: Vec<WrappedArtist>,
    pub top_albums_detail: Vec<WrappedAlbum>,
    pub top_genres_detail: Vec<WrappedGenre>,
}

#[derive(Clone, Debug)]
pub struct PlayRecord {
    pub song_id: String, pub title: String, pub artist: String, pub artist_id: String,
    pub album: String, pub album_id: String, pub genre: String, pub cover_art: String,
    pub duration: i32, pub played_seconds: i32, pub played_at: f64,
}

#[derive(Clone, Debug, Default)]
pub struct RadarRelease {
    pub id: String,
    pub title: String,
    pub artist_name: String,
    pub artist_id: String,
    pub released: String,
    pub kind: String,
    pub cover: String,
    pub link: String,
    pub in_library: bool,
    pub lacking: i32,
}

#[derive(Clone, Debug, Default)]
pub struct RadarTrack {
    pub id: i64,
    pub title: String,
    pub duration: i32,
    pub preview: String,
    pub artist: String,
    pub track_position: i32,
}

#[derive(Clone, Debug)]
pub enum MenuTarget {
    Track(Song),
    Album(Album),
    Artist(Artist),
    ServerList,
    TrackInfo(Song),
    ShareTrack(Song),
    ShareAlbum(Album),
    ShareArtist(Artist),
    AddToPlaylist(Song),
    CreatePlaylist(Option<String>),
    RenamePlaylist(String, String),
    DeletePlaylist(String, String),
    Tuner,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum NoteLevel {
    #[default]
    Info,
    Success,
    Error,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum NoteScope {
    #[default]
    General,
    LastFm,
    Gemini,
    Servers,
}

/// Typed status message used by background work and UI actions. Keeping the
/// level and scope separate from the (already localized or dynamic) text lets
/// the UI style statuses without inspecting their contents.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusNote {
    pub level: NoteLevel,
    pub scope: NoteScope,
    pub text: String,
}

impl StatusNote {
    pub fn new(level: NoteLevel, scope: NoteScope, text: impl Into<String>) -> Self {
        Self { level, scope, text: text.into() }
    }
    pub fn info(text: impl Into<String>) -> Self {
        Self::new(NoteLevel::Info, NoteScope::General, text)
    }
    pub fn success(text: impl Into<String>) -> Self {
        Self::new(NoteLevel::Success, NoteScope::General, text)
    }
    pub fn error(text: impl Into<String>) -> Self {
        Self::new(NoteLevel::Error, NoteScope::General, text)
    }
    pub fn info_in(scope: NoteScope, text: impl Into<String>) -> Self {
        Self::new(NoteLevel::Info, scope, text)
    }
    pub fn success_in(scope: NoteScope, text: impl Into<String>) -> Self {
        Self::new(NoteLevel::Success, scope, text)
    }
    pub fn error_in(scope: NoteScope, text: impl Into<String>) -> Self {
        Self::new(NoteLevel::Error, scope, text)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RouteFadePhase {
    Out,
    In,
}

#[derive(Clone, Debug)]
pub struct RouteFade {
    pub target: Route,
    pub phase: RouteFadePhase,
    pub start: Instant,
    pub from_alpha: f32,
    /// `Some(index)` jumps to an existing history entry; `None` pushes the
    /// target as a new history entry when the fade-out completes.
    pub history_target: Option<usize>,
}

#[derive(Default)]
pub struct UiState {
    pub sidebar_open: bool,
    pub sidebar_initialized: bool,
    pub narrow: bool,
    pub home_shelf_scroll: HashMap<String, ShelfScrollState>,
    pub page_songs: usize,
    pub page_albums: usize,
    pub page_artists: usize,
    pub page_favorites: usize,
    pub pager_key: String,
    pub pager_edit: String,
    pub pager_focus: bool,
    pub queue_open: bool,
    pub lyrics_open: bool,
    pub now_playing_open: bool,
    pub np_alpha: f32,
    pub np_last_time: f64,
    pub search_query: String,
    pub suggestions: Vec<String>,
    pub suggest_hidden: bool,
    pub last_suggest_query: String,
    pub selected_mix_id: String,
    pub radar_release_id: String,
    pub tuner_open: bool,
    pub menu: Option<MenuTarget>,
    pub menu_pos: Pos2,
    pub modal_note: String,
    pub scroll_to_top: bool,
    pub page_route: Route,
    pub route_fade: Option<RouteFade>,
    pub settings_pane: String,
    pub settings_init: HashMap<String, bool>,
    pub settings_clear_cache_confirm: bool,
    pub settings_delete_downloads_confirm: bool,
    pub settings_logout_confirm: bool,
    pub settings_cache_cleared: bool,
    pub settings_copied: bool,
    pub about_update_checking: bool,
    pub about_update_status: String,
    pub about_update_status_error: bool,
    pub settings_lastfm_editing: bool,
    pub settings_genre_picker_open: bool,
    pub settings_playlist_modal_name: String,
    pub settings_playlist_modal_comment: String,
    pub settings_playlist_modal_public: bool,
    pub confirm_rename: bool,
    pub available_genres: Vec<GenreEntry>,
    pub music_folders: Vec<MusicFolder>,
    pub wrapped_kind: String,
    pub wrapped_year: i32,
    pub wrapped_month: i32,
    pub wrapped_ref_year: i32,
    pub wrapped_ref_month: u32,
    pub downloading: bool,
    pub download_progress: f32,
    pub update_modal_open: bool,
    pub tune_pitch_semitones: i32,
    pub eq_faders: [f32; 5],
    pub eq_preset: String,
    pub song_sort: HashMap<String, SongSort>,
    pub loading_dots_phase: f64,
    pub search_edit_requested: bool,
    pub selected_search_index: usize,
    pub drag_seek: Option<f32>,
    pub tuner_dragging: bool,
    pub hovered_cover: Option<String>,
    pub last_note_seen: String,
    pub note_rev: u64,
    pub last_note_rev: u64,
    pub note_shown_at: f64,
    pub last_active_downloads: usize,
    pub download_note_shown_at: f64,
}

impl UiState {
    pub fn new(sidebar_open: bool) -> Self {
        Self {
            sidebar_open, sidebar_initialized: false, narrow: false, page_songs: 1, page_albums: 1, page_artists: 1, page_favorites: 1,
            np_alpha: 0.0, settings_pane: "servers".into(), wrapped_kind: "year".into(), wrapped_ref_year: 0, wrapped_ref_month: 0, eq_preset: "Flat".into(),
            eq_faders: [0.5; 5], page_route: Route::Home, ..Default::default()
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct RadarStoreData {
    pub releases: Vec<RadarRelease>,
    pub in_library: HashSet<String>,
    pub hidden: HashSet<String>,
    pub unfollowed: Vec<ArtistRef>,
    pub loaded: bool,
}

pub enum BackendMsg {
    StartupData {
        secrets: HashMap<String, Secret>,
        history_records: Vec<PlayRecord>,
        downloads: Vec<DownloadJob>,
        download_raw: HashMap<String, serde_json::Value>,
        wrapped: WrappedState,
        radar: RadarStoreData,
    },
    MprisStarted(Option<crate::mpris::MprisServer>),
    RadarStoreLoaded { seq: u64, data: RadarStoreData },
    LibraryCacheLoaded { seq: u64, songs: Vec<Song>, albums: Vec<Album> },
    HomeLoaded { seq: u64, newest: Vec<Album>, recent: Vec<Album>, frequent: Vec<Album>, random: Vec<Album>, error: Option<String> },
    StarredLoaded(Starred2),
    StarredRefreshed { seq: u64, rev: u64, result: Result<Starred2, String> },
    ArtistsLoaded(Vec<Artist>),
    PlaylistsLoaded(Result<Vec<Playlist>, String>),
    AlbumsPage(Vec<Album>),
    SongsPage(Vec<Song>),
    LibraryDelta { songs: Vec<Song>, albums: Vec<Album> },
    PrefetchAlbumsDone,
    PrefetchSongsDone { complete: bool, snapshot: Arc<LibrarySnapshot> },
    MixesGenerated { seq: u64, nonce: u64, mixes: Vec<Mix> },
    SearchDone { seq: u64, query: String, result: Result<SearchResult3, String> },
    DetailAlbum { id: String, result: Result<AlbumWithSongs, String> },
    DetailArtist { id: String, result: Result<ArtistWithAlbums, String> },
    DetailPlaylist { id: String, result: Result<PlaylistWithSongs, String> },
    PlayAlbumLoaded { id: String, result: Result<AlbumWithSongs, String>, shuffle: bool },
    PlayArtistLoaded { name: String, result: Result<Vec<Song>, String> },
    LyricsDone { track_key: String, result: Result<LyricsDocument, String> },
    LyricsTranslationDone {
        track_key: String,
        seq: u64,
        result: Result<HashMap<String, String>, String>,
    },
    PlaylistMutation { note: StatusNote, refresh: bool },
    FavoriteDone { kind: String, id: String, starred: bool, result: Result<(), String> },
    PingDone { server_id: String, result: Result<(), String> },
    GenresLoaded(Vec<GenreEntry>),
    MusicFoldersLoaded(Vec<MusicFolder>),
    Note(StatusNote),
    Audio(AudioEvent),
    TrackStarted { duration_ms: i64 },
    DownloadProgress { id: String, progress: f64, done: u64, total: u64 },
    DownloadDone { id: String, result: Result<(), String> },
    DownloadSongs(Vec<Song>),
    UpdateChecked,
    UpdateCheckDone { result: Result<Option<crate::updater::Release>, String> },
    UpdateAvailable(crate::updater::Release),
    UpdateProgress { percent: i32 },
    UpdateInstalled,
    UpdateFailed(String),
    DiscordArtResolved { key: String, url: String },
    RadarTracksLoaded { id: String, result: Result<Vec<RadarTrack>, String> },
    RadarRefreshDone { result: Result<(Vec<RadarRelease>, HashSet<String>), String> },
    LyricsServerTested { result: Result<(), String> },
}

#[derive(Clone, Debug)]
pub struct LogEntry {
    pub time: String,
    pub message: String,
    pub level: NoteLevel,
    pub scope: NoteScope,
}

pub struct App {
    pub paths: Paths,
    pub cfg: Config,
    pub secrets: HashMap<String, Secret>,
    pub client: Option<Arc<SubsonicClient>>,
    pub connected: bool,
    pub connecting: bool,
    pub connect_error: String,
    pub note: String,
    pub note_level: NoteLevel,
    pub note_scope: NoteScope,
    pub logs: Vec<LogEntry>,
    pub route: Route,
    pub section_route: String,
    pub history: Vec<Route>,
    pub history_idx: usize,
    pub detail: DetailState,
    pub home: HomeState,
    pub home_seq: u64,
    pub library_albums: Vec<Album>,
    pub library_artists: Vec<Artist>,
    pub library_songs: Vec<Song>,
    pub library_snapshot: Option<Arc<LibrarySnapshot>>,
    pub library_rev: u64,
    pub ratings_rev: u64,
    pub sorted_library_cache: Option<SortedLibraryCache>,
    pub song_view_cache: HashMap<String, SortedSongsViewCache>,
    pub starred: Starred2,
    pub albums_loaded: bool,
    pub songs_loaded: bool,
    pub artists_loaded: bool,
    pub favorites_loaded: bool,
    pub favorites_refresh_at: Option<Instant>,
    pub favorites_refresh_active: Option<u64>,
    pub favorites_refresh_next: u64,
    pub favorites_rev: u64,
    pub prefetch_started: bool,
    pub prefetch_seq: u64,
    pub playlists: Vec<Playlist>,
    pub playlists_loaded: bool,
    pub playlists_loading: bool,
    pub playlists_error: String,
    pub search: SearchState,
    pub search_seq: u64,
    pub fav_overrides: HashMap<String, bool>,
    pub album_fav_overrides: HashMap<String, bool>,
    pub artist_fav_overrides: HashMap<String, bool>,
    pub starred_song_ids: HashSet<String>,
    pub starred_album_ids: HashSet<String>,
    pub starred_artist_ids: HashSet<String>,
    pub ratings: HashMap<String, i32>,
    pub queue: Vec<Song>,
    pub queue_pos: i32,
    pub shuffle: bool,
    pub repeat: String,
    pub current_song: Option<Song>,
    pub playing: bool,
    pub track_loaded: bool,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub pitch_semitones: i32,
    pub pitch_algorithm: PitchAlgorithm,
    pub lyrics: LyricsState,
    pub lyrics_loading_seq: u64,
    pub downloads: Vec<DownloadJob>,
    pub download_raw: HashMap<String, serde_json::Value>,
    pub download_cancel: HashMap<String, Arc<std::sync::atomic::AtomicBool>>,
    pub mixes: Vec<Mix>,
    pub mixes_ready: bool,
    pub mixes_loading: bool,
    pub mixes_nonce: u64,
    pub mixes_job_seq: u64,
    pub wrapped: WrappedState,
    pub radar_releases: Vec<RadarRelease>,
    pub radar_loaded: bool,
    pub radar_loading: bool,
    pub radar_auto_requested: bool,
    pub radar_error: String,
    pub radar_in_library: HashSet<String>,
    pub radar_hidden: HashSet<String>,
    pub radar_unfollowed: Vec<ArtistRef>,
    pub lyrics_server_testing: bool,
    pub lyrics_server_check_ok: bool,
    pub lyrics_server_check_error: String,
    pub radar_track_lists: HashMap<String, Vec<RadarTrack>>,
    pub radar_track_loading: HashSet<String>,
    pub radar_track_errors: HashMap<String, String>,
    pub radar_store_seq: u64,
    pub startup_loaded: bool,
    pub history_records: Vec<PlayRecord>,
    pub play_history_path: PathBuf,
    pub images: ImageCache,
    pub audio: AudioEngine,
    pub ui: UiState,
    pub tx: Sender<BackendMsg>,
    pub rx: Receiver<BackendMsg>,
    pub connect_started: bool,
    pub initial_connect_done: bool,
    pub startup_time: Instant,
    pub last_save: Instant,
    pub config_dirty: bool,
    pub cover_ready_seq: u64,
    pub pending_cover_size: CoverSize,
    pub is_light: bool,
    pub theme_synced: bool,
    pub update_release: Option<crate::updater::Release>,
    pub update_downloading: bool,
    pub update_progress: i32,
    pub update_error: String,
    pub update_quit_requested: bool,
    pub tick_last: Instant,
    pub listen_elapsed: f64,
    pub listen_last_tick: Option<Instant>,
    pub listen_song_id: String,
    pub listen_recorded_index: Option<usize>,
    pub listen_recorded_secs: i32,
    pub last_eq: [f64; 5],
    pub last_audio_vol: f32,
    pub bg_tint_cache: HashMap<String, Color32>,
    pub bg_tint_pending: HashSet<String>,
    pub mpris: Option<crate::mpris::MprisServer>,
    pub discord: Option<crate::discord::DiscordRpc>,
    pub last_discord_enabled: bool,
    pub discord_art_key: String,
    pub discord_art_url: String,
    pub crossfade_next: bool,
    pub splash: crate::splash::SplashState,
}

impl App {
    pub fn send(&self, msg: BackendMsg) {
        let _ = self.tx.send(msg);
    }
    pub fn append_log(&mut self, message: impl Into<String>) {
        self.append_log_with(NoteLevel::Info, NoteScope::General, message);
    }
    pub fn append_log_with(
        &mut self,
        level: NoteLevel,
        scope: NoteScope,
        message: impl Into<String>,
    ) {
        let message = message.into().trim().to_string();
        if message.is_empty() {
            return;
        }
        if self.logs.len() >= 200 {
            self.logs.remove(0);
        }
        self.logs.push(LogEntry {
            time: chrono::Local::now().format("%H:%M:%S").to_string(),
            message,
            level,
            scope,
        });
    }
    /// Sets an informational general note (level `Info`, scope `General`).
    pub fn set_note(&mut self, note: String) {
        self.set_note_scoped(note, NoteLevel::Info, NoteScope::General);
    }
    pub fn set_note_scoped(
        &mut self,
        note: impl Into<String>,
        level: NoteLevel,
        scope: NoteScope,
    ) {
        self.note = note.into();
        self.note_level = level;
        self.note_scope = scope;
        self.ui.note_rev = self.ui.note_rev.wrapping_add(1);
        let message = self.note.trim().to_string();
        if !message.is_empty() {
            self.append_log_with(level, scope, message);
        }
    }
    pub fn set_note_info(&mut self, note: impl Into<String>) {
        self.set_note_scoped(note, NoteLevel::Info, NoteScope::General);
    }
    pub fn set_note_success(&mut self, note: impl Into<String>) {
        self.set_note_scoped(note, NoteLevel::Success, NoteScope::General);
    }
    pub fn set_note_error(&mut self, note: impl Into<String>) {
        self.set_note_scoped(note, NoteLevel::Error, NoteScope::General);
    }
    pub fn set_note_info_scoped(&mut self, note: impl Into<String>, scope: NoteScope) {
        self.set_note_scoped(note, NoteLevel::Info, scope);
    }
    pub fn set_note_success_scoped(&mut self, note: impl Into<String>, scope: NoteScope) {
        self.set_note_scoped(note, NoteLevel::Success, scope);
    }
    pub fn set_note_error_scoped(&mut self, note: impl Into<String>, scope: NoteScope) {
        self.set_note_scoped(note, NoteLevel::Error, scope);
    }
    pub fn apply_status_note(&mut self, note: StatusNote) {
        self.set_note_scoped(note.text, note.level, note.scope);
    }
    pub fn theme(&self) -> crate::theme::Theme {
        crate::theme::Theme::from_config(&self.cfg)
    }
    pub fn current_server(&self) -> Option<Server> {
        let id = &self.cfg.current_server;
        self.cfg.servers.iter().find(|s| &s.id == id).or_else(|| self.cfg.servers.first()).cloned()
    }
    pub fn cover_size(&self) -> CoverSize { CoverSize::from_cfg(&self.cfg.cover_size) }
    pub fn is_connected(&self) -> bool { self.connected }
    pub fn server_display_name(&self) -> String {
        self.current_server().map(|s| s.display_name()).unwrap_or_else(|| i18n::t("No server").to_string())
    }
    pub fn is_song_starred(&self, song: &Song) -> bool {
        if let Some(v) = self.fav_overrides.get(&song.id) { return *v; }
        if !song.id.is_empty() && self.starred_song_ids.contains(&song.id) { return true; }
        !song.starred.is_empty()
    }
    pub fn is_album_starred(&self, album: &Album) -> bool {
        if let Some(v) = self.album_fav_overrides.get(&album.id) { return *v; }
        if !album.id.is_empty() && self.starred_album_ids.contains(&album.id) { return true; }
        !album.starred.is_empty()
    }
    pub fn is_artist_starred(&self, artist: &Artist) -> bool {
        if let Some(v) = self.artist_fav_overrides.get(&artist.id) { return *v; }
        if !artist.id.is_empty() && self.starred_artist_ids.contains(&artist.id) { return true; }
        !artist.starred.is_empty()
    }
    pub fn find_artist_id(&self, name: &str) -> String {
        let key = name.trim().to_lowercase();
        for a in &self.library_artists { if a.name.trim().to_lowercase() == key { return a.id.clone(); } }
        String::new()
    }
    pub fn artist_refs_for_album(&self, album: &Album) -> Vec<ArtistRef> {
        if !album.artists.is_empty() { return album.artists.clone(); }
        let name = album.artist.trim();
        if name.is_empty() { return vec![]; }
        let parts: Vec<&str> = name.split(';').collect();
        if parts.len() <= 1 && !album.artist_id.is_empty() { return vec![ArtistRef { id: album.artist_id.clone(), name: name.to_string() }]; }
        parts.into_iter().filter_map(|p| { let n = p.trim(); if n.is_empty() { None } else { Some(ArtistRef { id: self.find_artist_id(n), name: n.to_string() }) } }).collect()
    }
    pub fn song_artist_refs(&self, song: &Song) -> Vec<ArtistRef> {
        if !song.artists.is_empty() { return song.artists.clone(); }
        let name = song.artist.trim();
        if name.is_empty() { return vec![]; }
        let parts: Vec<&str> = name.split(';').collect();
        if parts.len() <= 1 && !song.artist_id.is_empty() { return vec![ArtistRef { id: song.artist_id.clone(), name: name.to_string() }]; }
        parts.into_iter().filter_map(|p| { let n = p.trim(); if n.is_empty() { None } else { Some(ArtistRef { id: self.find_artist_id(n), name: n.to_string() }) } }).collect()
    }
    pub fn audio_position_ms(&self) -> i64 {
        if self.playing { self.audio.position_ms() } else { self.position_ms }
    }
    pub fn lyrics_time_sec(&self) -> f64 {
        self.audio_position_ms() as f64 / 1000.0 + self.cfg.lyrics_offset
    }
    pub fn fraction(&self) -> f32 {
        let dur = if self.duration_ms > 0 { self.duration_ms } else { self.current_song.as_ref().map(|s| s.duration as i64 * 1000).unwrap_or(0) };
        if dur <= 0 { 0.0 } else { (self.audio_position_ms() as f64 / dur as f64).clamp(0.0, 1.0) as f32 }
    }
    pub fn home_greeting(&self) -> String {
        let hour = local_hour();
        let key = if hour < 5 || hour >= 22 { "Good night" } else if hour < 12 { "Good morning" } else if hour < 17 { "Good afternoon" } else { "Good evening" };
        match self.cfg.home_title_style.to_lowercase().as_str() {
            "none" => String::new(),
            "custom" => if !self.cfg.home_custom_title.trim().is_empty() { self.cfg.home_custom_title.clone() } else { i18n::t(key).to_string() },
            "home" => i18n::t("Home").to_string(),
            _ => i18n::t(key).to_string(),
        }
    }
    pub fn stats_line(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if self.cfg.home_title_style.eq_ignore_ascii_case("server") {
            if let Some(s) = self.current_server() { let n = s.display_name(); if !n.is_empty() { parts.push(n); } }
        }
        if self.cfg.show_stats_on_home {
            if !self.library_songs.is_empty() { parts.push(i18n::nsongs(self.library_songs.len())); }
            if !self.library_albums.is_empty() { parts.push(i18n::nalbums(self.library_albums.len())); }
            if !self.playlists.is_empty() { parts.push(i18n::nplaylists(self.playlists.len())); }
        }
        parts.join("  ·  ")
    }
}

fn local_hour() -> u32 {
    use chrono::Timelike;
    chrono::Local::now().hour()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_notes_carry_level_and_scope() {
        assert_eq!(NoteLevel::default(), NoteLevel::Info);
        assert_eq!(NoteScope::default(), NoteScope::General);
        assert_eq!(
            StatusNote::success("done"),
            StatusNote {
                level: NoteLevel::Success,
                scope: NoteScope::General,
                text: "done".into(),
            }
        );
        assert_eq!(
            StatusNote::error_in(NoteScope::Gemini, "Ошибка перевода"),
            StatusNote {
                level: NoteLevel::Error,
                scope: NoteScope::Gemini,
                text: "Ошибка перевода".into(),
            }
        );
        assert_eq!(StatusNote::info_in(NoteScope::LastFm, "connecting").scope, NoteScope::LastFm);
        assert_eq!(StatusNote::error("failed").level, NoteLevel::Error);
    }
}

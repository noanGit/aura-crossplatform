use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use rodio::{Decoder, Player, Source};
use rodio::mixer::Mixer;
use rodio::source::SeekError;

#[derive(Clone, Debug)]
pub enum AudioEvent {
    Loaded { duration_ms: i64 },
    Failed(String),
    TrackEnded,
}

enum Cmd {
    PlayUrl {
        generation: u64,
        url: String,
        headers: Vec<(String, String)>,
        local_path: Option<PathBuf>,
        duration_hint_ms: i64,
        fade_in_ms: u32,
        keep_old: bool,
    },
    StreamReady {
        generation: u64,
        decoder: Result<Decoder<ProgressiveReader>, String>,
        duration_hint_ms: i64,
        fade_in_ms: u32,
        keep_old: bool,
    },
    Toggle,
    Play,
    Pause,
    Stop {
        generation: u64,
    },
    SetVolume(f32),
    Seek(i64),
    SetEq([f64; 5]),
    SetRate(f32),
}

pub struct AudioEngine {
    tx: Sender<Cmd>,
    events: Receiver<AudioEvent>,
    pos: Arc<AtomicI64>,
    playing: Arc<AtomicBool>,
    desired_generation: Arc<AtomicU64>,
    eq: Arc<Mutex<[f64; 5]>>,
    next_generation: u64,
}

impl AudioEngine {
    pub fn new() -> Self {
        let (tx, cmd_rx) = mpsc::channel::<Cmd>();
        let (event_tx, event_rx) = mpsc::channel::<AudioEvent>();
        let pos = Arc::new(AtomicI64::new(0));
        let playing = Arc::new(AtomicBool::new(false));
        let desired_generation = Arc::new(AtomicU64::new(0));
        let eq = Arc::new(Mutex::new([0.0f64; 5]));

        let thread_state = ThreadState {
            player: None,
            player_pos: None,
            rate: 1.0,
            volume: 1.0,
            playing: false,
            ended: true,
            current_generation: 0,
            pos: pos.clone(),
            playing_flag: playing.clone(),
            desired_generation: desired_generation.clone(),
            event_tx,
            cmd_tx: tx.clone(),
            eq: eq.clone(),
            fade_out: None,
            fade_in_remaining: 0.0,
            fade_in_total: 0.0,
            pending_switch: false,
            cross_base_volume: 1.0,
            last_tick: std::time::Instant::now(),
        };

        let _ = std::thread::Builder::new()
            .name("aura-audio".to_string())
            .spawn(move || audio_thread_main(cmd_rx, thread_state));

        Self {
            tx,
            events: event_rx,
            pos,
            playing,
            desired_generation,
            eq,
            next_generation: 0,
        }
    }

    fn bump_generation(&mut self) -> u64 {
        self.next_generation = self.next_generation.wrapping_add(1);
        if self.next_generation == 0 {
            self.next_generation = 1;
        }
        let generation = self.next_generation;
        self.desired_generation.store(generation, Ordering::SeqCst);
        generation
    }

    pub fn play_url(
        &mut self,
        url: String,
        headers: Vec<(String, String)>,
        local_path: Option<PathBuf>,
        duration_hint_ms: i64,
    ) {
        self.play_url_with_fade(url, headers, local_path, duration_hint_ms, 0, false);
    }

    pub fn play_url_with_fade(
        &mut self,
        url: String,
        headers: Vec<(String, String)>,
        local_path: Option<PathBuf>,
        duration_hint_ms: i64,
        fade_in_ms: u32,
        keep_old: bool,
    ) {
        let generation = self.bump_generation();
        // Reset shared position immediately so the UI does not show stale progress
        // while a request is pending.
        self.pos.store(0, Ordering::Relaxed);
        self.playing.store(false, Ordering::Relaxed);
        let _ = self.tx.send(Cmd::PlayUrl {
            generation,
            url,
            headers,
            local_path,
            duration_hint_ms,
            fade_in_ms,
            keep_old,
        });
    }

    pub fn toggle(&mut self) {
        let _ = self.tx.send(Cmd::Toggle);
    }

    pub fn play(&mut self) {
        let _ = self.tx.send(Cmd::Play);
    }

    pub fn pause(&mut self) {
        let _ = self.tx.send(Cmd::Pause);
    }

    pub fn stop(&mut self) {
        let generation = self.bump_generation();
        self.pos.store(0, Ordering::Relaxed);
        self.playing.store(false, Ordering::Relaxed);
        let _ = self.tx.send(Cmd::Stop { generation });
    }

    pub fn set_volume(&mut self, v: f32) {
        let _ = self.tx.send(Cmd::SetVolume(v));
    }

    pub fn seek_ms(&mut self, ms: i64) {
        let _ = self.tx.send(Cmd::Seek(ms));
    }

    pub fn position_ms(&self) -> i64 {
        self.pos.load(Ordering::Relaxed)
    }

    pub fn set_eq(&mut self, gains: [f64; 5]) {
        if let Ok(mut g) = self.eq.lock() { *g = gains; }
        let _ = self.tx.send(Cmd::SetEq(gains));
    }

    pub fn set_rate(&mut self, rate: f32) {
        let _ = self.tx.send(Cmd::SetRate(rate.clamp(0.25, 4.0)));
    }

    pub fn poll(&mut self) -> Vec<AudioEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.events.try_recv() {
            out.push(ev);
        }
        out
    }
}

impl Default for AudioEngine {
    fn default() -> Self {
        Self::new()
    }
}

fn smoothstep01(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

struct ThreadState {
    player: Option<Player>,
    player_pos: Option<Arc<AtomicI64>>,
    rate: f32,
    volume: f32,
    playing: bool,
    ended: bool,
    current_generation: u64,
    pos: Arc<AtomicI64>,
    playing_flag: Arc<AtomicBool>,
    desired_generation: Arc<AtomicU64>,
    event_tx: Sender<AudioEvent>,
    cmd_tx: Sender<Cmd>,
    eq: Arc<Mutex<[f64; 5]>>,
    fade_out: Option<(Player, f32, f32, f32)>, // player, base_volume, elapsed, total
    fade_in_remaining: f32,
    fade_in_total: f32,
    pending_switch: bool,
    cross_base_volume: f32,
    last_tick: std::time::Instant,
}

impl ThreadState {
    fn emit(&self, ev: AudioEvent) {
        let _ = self.event_tx.send(ev);
    }

    fn set_playing(&mut self, value: bool) {
        self.playing = value;
        self.playing_flag.store(value, Ordering::Relaxed);
    }

    fn sync_player_pos(&mut self) {
        if let Some(tp) = &self.player_pos {
            self.pos.store(tp.load(Ordering::Relaxed), Ordering::Relaxed);
        }
    }

    fn stop_current(&mut self) {
        // Dropping the Player signals its source to stop; the DeviceSink stays alive.
        self.player = None;
        self.player_pos = None;
        self.fade_out = None;
        self.fade_in_remaining = 0.0;
        self.fade_in_total = 0.0;
        self.pending_switch = false;
        self.pos.store(0, Ordering::Relaxed);
        self.set_playing(false);
        self.ended = true;
    }

    fn load_path(
        &mut self,
        path: &Path,
        duration_hint_ms: i64,
        mixer: Option<&Mixer>,
        sink_error: Option<&str>,
        fade_in_ms: u32,
        keep_old: bool,
    ) {
        let Some(mixer) = mixer else {
            let msg = match sink_error {
                Some(e) => format!("No audio output device: {e}"),
                None => "No audio output device".to_string(),
            };
            self.stop_current();
            self.pos.store(0, Ordering::Relaxed);
            self.emit(AudioEvent::Failed(msg));
            return;
        };

        let decoder = match open_decoder(path) {
            Ok(d) => d,
            Err(e) => {
                self.stop_current();
                self.pos.store(0, Ordering::Relaxed);
                self.emit(AudioEvent::Failed(e));
                return;
            }
        };
        self.load_decoder(decoder, duration_hint_ms, Some(mixer), fade_in_ms, keep_old);
    }

    fn load_decoder<S>(
        &mut self,
        decoder: S,
        duration_hint_ms: i64,
        mixer: Option<&Mixer>,
        fade_in_ms: u32,
        keep_old: bool,
    )
    where
        S: Source + Send + 'static,
    {
        let Some(mixer) = mixer else {
            let msg = "No audio output device".to_string();
            self.stop_current();
            self.pos.store(0, Ordering::Relaxed);
            self.emit(AudioEvent::Failed(msg));
            return;
        };
        let duration_ms = decoder
            .total_duration()
            .map(|d| d.as_millis() as i64)
            .unwrap_or(duration_hint_ms.max(0));

        let player = Player::connect_new(mixer);
        player.set_speed(self.rate);
        let old_base = if self.pending_switch {
            self.cross_base_volume
        } else {
            self.volume
        };
        let old = if keep_old && self.playing {
            self.player.take()
        } else {
            self.player = None;
            self.fade_out = None;
            None
        };
        self.pending_switch = false;
        if let Some(old_player) = old {
            let total = (fade_in_ms as f32 / 1000.0).max(0.05);
            old_player.set_volume(old_base);
            self.fade_out = Some((old_player, old_base, 0.0, total));
        }
        if fade_in_ms > 0 {
            self.fade_in_total = (fade_in_ms as f32 / 1000.0).max(0.01);
            self.fade_in_remaining = self.fade_in_total;
            player.set_volume(0.0);
        } else {
            self.fade_in_total = 0.0;
            self.fade_in_remaining = 0.0;
            player.set_volume(self.volume);
        }
        let eq_src = EqSource::new(decoder, self.eq.clone());
        let tracker = Arc::new(AtomicI64::new(0));
        player.append(PositionSource::new(eq_src, tracker.clone()));
        player.play();

        self.player = Some(player);
        self.player_pos = Some(tracker);
        self.ended = false;
        self.pos.store(0, Ordering::Relaxed);
        self.set_playing(true);
        self.emit(AudioEvent::Loaded { duration_ms });
    }

    fn handle(&mut self, cmd: Cmd, mixer: Option<&Mixer>, sink_error: Option<&str>) {
        match cmd {
            Cmd::PlayUrl {
                generation,
                url,
                headers,
                local_path,
                duration_hint_ms,
                fade_in_ms,
                keep_old,
            } => {
                if generation != self.desired_generation.load(Ordering::SeqCst) {
                    return;
                }
                self.current_generation = generation;
                // Every new track starts at normal speed. During a crossfade
                // the outgoing player keeps its own rate in its Player controls.
                self.rate = 1.0;
                if !keep_old {
                    self.stop_current();
                    self.pos.store(0, Ordering::Relaxed);
                } else {
                    self.pending_switch = true;
                    self.cross_base_volume = self.volume;
                    self.pos.store(0, Ordering::Relaxed);
                }

                if let Some(path) = local_path.as_ref() {
                    if path.is_file() {
                        self.load_path(path, duration_hint_ms, mixer, sink_error, fade_in_ms, keep_old);
                        return;
                    }
                }

                if mixer.is_none() {
                    let msg = match sink_error {
                        Some(e) => format!("No audio output device: {e}"),
                        None => "No audio output device".to_string(),
                    };
                    self.stop_current();
                    self.emit(AudioEvent::Failed(msg));
                    return;
                }

                let dest = stream_cache_path(&url);
                if let Ok(meta) = std::fs::metadata(&dest) {
                    if meta.is_file() && meta.len() > 0 {
                        self.load_path(&dest, duration_hint_ms, mixer, sink_error, fade_in_ms, keep_old);
                        return;
                    }
                }
                let progress = Arc::new(StreamProgress::new());
                let part_path = part_path_for(&dest);
                let tx = self.cmd_tx.clone();
                let desired = self.desired_generation.clone();
                let generation_for_worker = generation;
                let spawned = std::thread::Builder::new()
                    .name("aura-audio-stream".to_string())
                    .spawn(move || {
                        let progress_dl = progress.clone();
                        let desired_dl = desired.clone();
                        let dest_dl = dest.clone();
                        let part_dl = part_path.clone();
                        let dl_spawned = std::thread::Builder::new()
                            .name("aura-audio-download".to_string())
                            .spawn(move || {
                                stream_download_to_cache(
                                    &url,
                                    &headers,
                                    &dest_dl,
                                    &part_dl,
                                    &progress_dl,
                                    &desired_dl,
                                    generation_for_worker,
                                );
                            });
                        if dl_spawned.is_err() {
                            progress.set_error("Failed to start download".into());
                        } else {
                            wait_for_stream_ready(&progress, &desired, generation_for_worker);
                        }
                        let decoder = if desired.load(Ordering::SeqCst) != generation_for_worker {
                            Err("cancelled".into())
                        } else if let Some(err) = progress.error() {
                            Err(err)
                        } else {
                            let file = File::open(&part_path).or_else(|_| File::open(&dest));
                            match file {
                                Ok(file) => {
                                    let reader = ProgressiveReader::new(progress.clone(), file);
                                    open_decoder_progressive(reader)
                                }
                                Err(e) => Err(format!("Failed to open audio stream: {e}")),
                            }
                        };
                        let _ = tx.send(Cmd::StreamReady {
                            generation: generation_for_worker,
                            decoder,
                            duration_hint_ms,
                            fade_in_ms,
                            keep_old,
                        });
                    });
                if let Err(e) = spawned {
                    self.emit(AudioEvent::Failed(format!("Failed to start stream: {e}")));
                }
            }
            Cmd::StreamReady {
                generation,
                decoder,
                duration_hint_ms,
                fade_in_ms,
                keep_old,
            } => {
                if generation != self.current_generation
                    || generation != self.desired_generation.load(Ordering::SeqCst)
                {
                    return;
                }
                match decoder {
                    Ok(dec) => self.load_decoder(dec, duration_hint_ms, mixer, fade_in_ms, keep_old),
                    Err(e) => {
                        self.stop_current();
                        self.pos.store(0, Ordering::Relaxed);
                        self.emit(AudioEvent::Failed(e));
                    }
                }
            }
            Cmd::Toggle => {
                if let Some(player) = &self.player {
                    if self.playing && !player.is_paused() {
                        player.pause();
                        self.sync_player_pos();
                        self.set_playing(false);
                    } else {
                        player.play();
                        self.set_playing(true);
                    }
                }
            }
            Cmd::Play => {
                if let Some(player) = &self.player {
                    if !self.playing {
                        player.play();
                        self.set_playing(true);
                    }
                }
            }
            Cmd::Pause => {
                if let Some(player) = &self.player {
                    if self.playing {
                        player.pause();
                        self.sync_player_pos();
                        self.set_playing(false);
                    }
                }
            }
            Cmd::Stop { generation } => {
                self.current_generation = generation;
                self.stop_current();
                self.pos.store(0, Ordering::Relaxed);
            }
            Cmd::SetVolume(v) => {
                self.volume = v;
                if self.pending_switch {
                    // Keep the old track at its own level while the incoming
                    // track is being prepared; the new level applies to the
                    // new player when it starts.
                } else if let Some(player) = &self.player {
                    if self.fade_in_remaining > 0.0 && self.fade_in_total > 0.0 {
                        let pos = (self.fade_in_total - self.fade_in_remaining) / self.fade_in_total;
                        player.set_volume(v * smoothstep01(pos));
                    } else {
                        player.set_volume(v);
                    }
                }
            }
            Cmd::Seek(ms) => {
                let ms = ms.max(0);
                let rate = self.rate.max(0.25) as f64;
                let raw = Duration::from_secs_f64((ms as f64 / 1000.0 / rate).max(0.0));
                if let Some(player) = &self.player {
                    if player.try_seek(raw).is_ok() {
                        if let Some(tp) = &self.player_pos {
                            tp.store(ms, Ordering::Relaxed);
                        }
                        self.pos.store(ms, Ordering::Relaxed);
                    }
                }
            }
            Cmd::SetEq(gains) => {
                if let Ok(mut g) = self.eq.lock() { *g = gains; }
            }
            Cmd::SetRate(rate) => {
                let rate = rate.clamp(0.25, 4.0);
                self.rate = rate;
                // While a crossfade is still loading, the current player is
                // the outgoing track and must keep its pitch. The incoming
                // player picks up `self.rate` when it is created.
                if !self.pending_switch {
                    if let Some(player) = &self.player {
                        player.set_speed(rate);
                    }
                }
            }
        }
    }

    /// Called periodically from the audio thread to keep the shared position in
    /// sync and detect natural end-of-track.
    fn tick(&mut self) {
        let now = std::time::Instant::now();
        let dt = now.saturating_duration_since(self.last_tick).as_secs_f32().clamp(0.0, 0.25);
        self.last_tick = now;
        if self.pending_switch {
            // The UI already shows the incoming track at 0:00; do not let the
            // outgoing player update the shared progress while it is loading.
            self.pos.store(0, Ordering::Relaxed);
            return;
        }
        if dt > 0.0 {
            if self.fade_in_remaining > 0.0 {
                if self.playing {
                    self.fade_in_remaining = (self.fade_in_remaining - dt).max(0.0);
                }
                let frac = if self.fade_in_total > 0.0 {
                    1.0 - self.fade_in_remaining / self.fade_in_total
                } else {
                    1.0
                };
                let e = smoothstep01(frac);
                if let Some(p) = &self.player {
                    p.set_volume(self.volume * e);
                }
            }
            if let Some((old, base, elapsed, total)) = self.fade_out.take() {
                let elapsed = elapsed + dt;
                if elapsed >= total {
                    drop(old);
                } else {
                    let e = smoothstep01((elapsed / total).clamp(0.0, 1.0));
                    old.set_volume(base * (1.0 - e));
                    self.fade_out = Some((old, base, elapsed, total));
                }
            }
        }
        if self.player.is_none() {
            return;
        }
        self.sync_player_pos();
        let ended_now = self
            .player
            .as_ref()
            .is_some_and(|player| self.playing && !player.is_paused() && player.empty());
        if ended_now {
            if !self.ended {
                self.ended = true;
                self.set_playing(false);
                self.emit(AudioEvent::TrackEnded);
            }
            return;
        }
    }
}

fn audio_thread_main(cmd_rx: Receiver<Cmd>, mut state: ThreadState) {
    // Owned by the audio thread and kept alive for its entire lifetime;
    // dropping it would stop playback. Constructed inside the thread because
    // the underlying device stream is not `Send`.
    let (sink, sink_error) = match rodio::DeviceSinkBuilder::open_default_sink() {
        Ok(sink) => (Some(sink), None),
        Err(e) => {
            let msg = format!("{e}");
            eprintln!("[audio] failed to open default audio device: {msg}");
            (None, Some(msg))
        }
    };
    let mixer = sink.as_ref().map(|s| s.mixer());

    loop {
        match cmd_rx.recv_timeout(Duration::from_millis(50)) {
            Ok(cmd) => {
                state.handle(cmd, mixer, sink_error.as_deref());
                // Drain any other queued commands promptly.
                while let Ok(cmd) = cmd_rx.try_recv() {
                    state.handle(cmd, mixer, sink_error.as_deref());
                }
                state.tick();
            }
            Err(RecvTimeoutError::Timeout) => {
                state.tick();
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

/// Opens an audio file and builds a rodio decoder. Symphonia 0.5 rejects some
/// MP3s with an empty ID3v2.4 header ("out of bounds"), so strip valid ID3v2
/// tags explicitly and pass a format hint from the file extension.
fn open_decoder(path: &Path) -> Result<Decoder<File>, String> {
    let mut file = File::open(path).map_err(|e| format!("Failed to open audio file: {e}"))?;
    let total_len = file.metadata().map(|m| m.len()).unwrap_or(0);
    let mut header = [0u8; 10];
    let mut skip: u64 = 0;
    if file.read_exact(&mut header).is_ok() && &header[0..3] == b"ID3" {
        let size = ((header[6] & 0x7f) as u64) << 21
            | ((header[7] & 0x7f) as u64) << 14
            | ((header[8] & 0x7f) as u64) << 7
            | ((header[9] & 0x7f) as u64);
        let mut tag_len = 10 + size;
        if header[5] & 0x10 != 0 { tag_len += 10; } // footer present
        skip = tag_len.min(total_len);
    }
    file.seek(SeekFrom::Start(skip))
        .map_err(|e| format!("Failed to decode audio: {e}"))?;
    let mut magic = [0u8; 12];
    let magic_len = file.read(&mut magic).unwrap_or(0);
    let _ = file.seek(SeekFrom::Start(skip));
    let magic_hint = if magic_len >= 4 && &magic[0..4] == b"fLaC" {
        Some("flac")
    } else if magic_len >= 4 && &magic[0..4] == b"RIFF" {
        Some("wav")
    } else if magic_len >= 4 && &magic[0..4] == b"OggS" {
        Some("ogg")
    } else if magic_len >= 8 && &magic[4..8] == b"ftyp" {
        Some("mp4")
    } else if magic_len >= 2 && magic[0] == 0xFF && (magic[1] & 0xE0) == 0xE0 {
        Some("mp3")
    } else { None };
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    let ext_hint = match ext.as_str() {
        "mp3" | "mp2" | "mp1" => Some("mp3"),
        "flac" => Some("flac"),
        "wav" | "wave" => Some("wav"),
        "ogg" | "oga" => Some("ogg"),
        "m4a" | "mp4" => Some("mp4"),
        _ => None,
    };
    let hint = magic_hint.or(ext_hint);
    let mut builder = Decoder::builder()
        .with_data(file)
        .with_byte_len(total_len.saturating_sub(skip))
        .with_seekable(true);
    if let Some(h) = hint {
        builder = builder.with_hint(h);
    }
    builder.build().map_err(|e| format!("Failed to decode audio: {e}"))
}

fn stream_cache_path(url: &str) -> PathBuf {
    // The Subsonic stream URL carries a fresh random auth salt/token on every
    // request. Strip those from the cache key so repeated plays (and restarts)
    // reuse the cached audio instead of downloading it again.
    let mut key = url.to_string();
    let mut ext = "bin".to_string();
    if let Ok(parsed) = reqwest::Url::parse(url) {
        let mut params: Vec<(String, String)> = parsed
            .query_pairs()
            .filter(|(k, _)| !matches!(k.as_ref(), "u" | "t" | "s" | "apiKey"))
            .map(|(k, v)| (k.into_owned(), v.into_owned()))
            .collect();
        params.sort();
        let mut normalized = format!(
            "{}://{}{}",
            parsed.scheme(),
            parsed.host_str().unwrap_or(""),
            parsed.path()
        );
        if let Some(port) = parsed.port() {
            normalized.push_str(&format!(":{port}"));
        }
        if !params.is_empty() {
            let qs: Vec<String> = params
                .into_iter()
                .map(|(k, v)| format!("{}={}", k, v))
                .collect();
            normalized.push('?');
            normalized.push_str(&qs.join("&"));
        }
        key = normalized;
    }
    let hash = format!("{:x}", md5::compute(key.as_bytes()));

    let without_fragment = url.split('#').next().unwrap_or(url);
    let without_query = without_fragment
        .split('?')
        .next()
        .unwrap_or(without_fragment);
    if let Some(segment) = without_query.rsplit('/').next() {
        if let Some((_, candidate)) = segment.rsplit_once('.') {
            let valid = !candidate.is_empty()
                && candidate.len() <= 5
                && candidate.chars().all(|c| c.is_ascii_alphanumeric());
            if valid {
                ext = candidate.to_ascii_lowercase();
            }
        }
    }

    std::env::temp_dir().join(format!("aurora-egui-stream-{hash}.{ext}"))
}

fn part_path_for(dest: &Path) -> PathBuf {
    let mut name = dest
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_else(|| std::ffi::OsString::from("aurora-egui-stream"));
    name.push(".part");
    dest.with_file_name(name)
}

struct StreamState {
    downloaded: u64,
    total: Option<u64>,
    ready: bool,
    complete: bool,
    error: Option<String>,
}

struct StreamProgress {
    state: Mutex<StreamState>,
    cv: Condvar,
}

impl StreamProgress {
    fn new() -> Self {
        Self {
            state: Mutex::new(StreamState {
                downloaded: 0,
                total: None,
                ready: false,
                complete: false,
                error: None,
            }),
            cv: Condvar::new(),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, StreamState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn error(&self) -> Option<String> {
        self.lock().error.clone()
    }

    fn set_error(&self, err: String) {
        {
            let mut st = self.lock();
            st.error = Some(err);
            st.complete = true;
            st.ready = true;
        }
        self.cv.notify_all();
    }
}

fn wait_for_stream_ready(
    progress: &Arc<StreamProgress>,
    desired: &Arc<AtomicU64>,
    generation: u64,
) {
    let mut st = progress.lock();
    while !st.ready && !st.complete && st.error.is_none() {
        if desired.load(Ordering::SeqCst) != generation {
            return;
        }
        let (guard, _) = progress
            .cv
            .wait_timeout(st, Duration::from_millis(50))
            .unwrap_or_else(|e| e.into_inner());
        st = guard;
    }
}

/// A seekable view over a growing cache file. Reads block until the requested
/// bytes have been downloaded; once complete it behaves like a normal file.
struct ProgressiveReader {
    progress: Arc<StreamProgress>,
    file: File,
    pos: u64,
    file_pos: u64,
}

impl ProgressiveReader {
    fn new(progress: Arc<StreamProgress>, file: File) -> Self {
        Self {
            progress,
            file,
            pos: 0,
            file_pos: 0,
        }
    }

    fn total_len(&self) -> Option<u64> {
        self.progress.lock().total
    }
}

impl Read for ProgressiveReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let mut st = self.progress.lock();
        loop {
            if let Some(err) = &st.error {
                return Err(std::io::Error::new(std::io::ErrorKind::Other, err.clone()));
            }
            if self.pos < st.downloaded {
                let want = (st.downloaded - self.pos).min(buf.len() as u64) as usize;
                drop(st);
                if self.file_pos != self.pos {
                    self.file.seek(SeekFrom::Start(self.pos))?;
                    self.file_pos = self.pos;
                }
                let n = self.file.read(&mut buf[..want])?;
                if n == 0 {
                    return Ok(0);
                }
                self.pos += n as u64;
                self.file_pos += n as u64;
                return Ok(n);
            }
            if st.complete {
                return Ok(0);
            }
            let (guard, _) = self
                .progress
                .cv
                .wait_timeout(st, Duration::from_millis(100))
                .unwrap_or_else(|e| e.into_inner());
            st = guard;
        }
    }
}

impl Seek for ProgressiveReader {
    fn seek(&mut self, from: SeekFrom) -> std::io::Result<u64> {
        let st = self.progress.lock();
        let len = st.total.unwrap_or(st.downloaded) as i128;
        let target = match from {
            SeekFrom::Start(n) => n as i128,
            SeekFrom::Current(delta) => self.pos as i128 + delta as i128,
            SeekFrom::End(delta) => len + delta as i128,
        };
        if target < 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "invalid seek to a negative position",
            ));
        }
        let target = target as u64;
        drop(st);
        self.pos = target;
        Ok(target)
    }
}

fn stream_download_to_cache(
    url: &str,
    headers: &[(String, String)],
    dest: &Path,
    part_path: &Path,
    progress: &Arc<StreamProgress>,
    desired: &Arc<AtomicU64>,
    generation: u64,
) {
    let result = (|| -> Result<(), String> {
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create cache directory: {e}"))?;
        }
        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(300))
            .build()
            .map_err(|e| format!("Failed to build HTTP client: {e}"))?;

        let mut request = client.get(url);
        for (key, value) in headers {
            let name = reqwest::header::HeaderName::from_bytes(key.to_ascii_lowercase().as_bytes());
            let val = reqwest::header::HeaderValue::from_str(value);
            if let (Ok(name), Ok(val)) = (name, val) {
                request = request.header(name, val);
            }
        }

        let mut response = request
            .send()
            .map_err(|e| format!("Download request failed: {e}"))?;
        if !response.status().is_success() {
            return Err(format!("Download failed with HTTP {}", response.status()));
        }
        let total = response.content_length();
        let mut file =
            File::create(part_path).map_err(|e| format!("Failed to create cache file: {e}"))?;
        {
            let mut st = progress.lock();
            st.total = total;
            st.ready = true;
        }
        progress.cv.notify_all();

        let mut buf = [0u8; 64 * 1024];
        loop {
            if desired.load(Ordering::SeqCst) != generation {
                return Err("cancelled".into());
            }
            let n = response
                .read(&mut buf)
                .map_err(|e| format!("Failed to write audio data: {e}"))?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n])
                .map_err(|e| format!("Failed to write audio data: {e}"))?;
            {
                let mut st = progress.lock();
                st.downloaded += n as u64;
            }
            progress.cv.notify_all();
        }
        let _ = file.flush();
        drop(file);
        if desired.load(Ordering::SeqCst) != generation {
            return Err("cancelled".into());
        }
        if let Err(e) = std::fs::rename(part_path, dest) {
            // Playback can still continue from the part file; caching just
            // misses for this track.
            let _ = e;
        }
        Ok(())
    })();

    match result {
        Ok(()) => {
            let mut st = progress.lock();
            st.complete = true;
            st.ready = true;
            drop(st);
            progress.cv.notify_all();
        }
        Err(e) => {
            let _ = std::fs::remove_file(part_path);
            progress.set_error(e);
        }
    }
}

fn open_decoder_progressive(mut reader: ProgressiveReader) -> Result<Decoder<ProgressiveReader>, String> {
    let mut header = [0u8; 10];
    let mut skip: u64 = 0;
    match reader.read_exact(&mut header) {
        Ok(()) => {
            if &header[0..3] == b"ID3" {
                let size = ((header[6] & 0x7f) as u64) << 21
                    | ((header[7] & 0x7f) as u64) << 14
                    | ((header[8] & 0x7f) as u64) << 7
                    | ((header[9] & 0x7f) as u64);
                let mut tag_len = 10 + size;
                if header[5] & 0x10 != 0 {
                    tag_len += 10;
                }
                skip = tag_len;
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => {}
        Err(e) => return Err(format!("Failed to decode audio: {e}")),
    }
    reader
        .seek(SeekFrom::Start(skip))
        .map_err(|e| format!("Failed to decode audio: {e}"))?;
    let mut magic = [0u8; 12];
    let magic_len = reader.read(&mut magic).unwrap_or(0);
    let _ = reader.seek(SeekFrom::Start(skip));
    let hint = if magic_len >= 4 && &magic[0..4] == b"fLaC" {
        Some("flac")
    } else if magic_len >= 4 && &magic[0..4] == b"RIFF" {
        Some("wav")
    } else if magic_len >= 4 && &magic[0..4] == b"OggS" {
        Some("ogg")
    } else if magic_len >= 8 && &magic[4..8] == b"ftyp" {
        Some("mp4")
    } else if magic_len >= 2 && magic[0] == 0xFF && (magic[1] & 0xE0) == 0xE0 {
        Some("mp3")
    } else {
        None
    };
    let total = reader.total_len();
    let mut builder = Decoder::builder()
        .with_data(reader)
        .with_seekable(true);
    if let Some(t) = total {
        builder = builder.with_byte_len(t.saturating_sub(skip));
    }
    if let Some(h) = hint {
        builder = builder.with_hint(h);
    }
    builder.build().map_err(|e| format!("Failed to decode audio: {e}"))
}

// ---------------------------------------------------------------------------
// Five-band peaking equalizer (ported from Go internal/audio/equalizer.go)
// ---------------------------------------------------------------------------

const EQ_FREQS: [f64; 5] = [60.0, 230.0, 910.0, 3600.0, 14000.0];

#[derive(Clone, Copy, Default)]
struct Biquad {
    b0: f64, b1: f64, b2: f64, a1: f64, a2: f64,
    z1: [f64; 2], z2: [f64; 2],
}

impl Biquad {
    fn set_peaking(&mut self, freq: f64, gain_db: f64, q: f64, sample_rate: f64) {
        if gain_db == 0.0 || sample_rate <= 0.0 {
            self.b0 = 1.0; self.b1 = 0.0; self.b2 = 0.0; self.a1 = 0.0; self.a2 = 0.0;
            return;
        }
        let a = 10f64.powf(gain_db / 40.0);
        let w0 = 2.0 * std::f64::consts::PI * freq / sample_rate;
        let alpha = w0.sin() / (2.0 * q);
        let cos_w0 = w0.cos();
        let a0 = 1.0 + alpha / a;
        self.b0 = (1.0 + alpha * a) / a0;
        self.b1 = (-2.0 * cos_w0) / a0;
        self.b2 = (1.0 - alpha * a) / a0;
        self.a1 = (-2.0 * cos_w0) / a0;
        self.a2 = (1.0 - alpha / a) / a0;
    }
    fn reset(&mut self) { self.z1 = [0.0; 2]; self.z2 = [0.0; 2]; }
    fn process(&mut self, ch: usize, x: f64) -> f64 {
        let y = self.b0 * x + self.z1[ch];
        self.z1[ch] = self.b1 * x - self.a1 * y + self.z2[ch];
        self.z2[ch] = self.b2 * x - self.a2 * y;
        y
    }
}

/// Counts source samples consumed by the decoder, giving the track position in
/// original content time regardless of the player's varispeed rate.
struct PositionSource<I: Source> {
    input: I,
    pos: Arc<AtomicI64>,
    channels: usize,
    sample_rate: f64,
    chan_idx: usize,
    frames: u64,
    base_ms: f64,
}

impl<I: Source> PositionSource<I> {
    fn new(input: I, pos: Arc<AtomicI64>) -> Self {
        let channels = (input.channels().get() as usize).max(1);
        let sample_rate = (input.sample_rate().get() as f64).max(1.0);
        Self { input, pos, channels, sample_rate, chan_idx: 0, frames: 0, base_ms: 0.0 }
    }

    fn store_position(&self) {
        let ms = (self.base_ms + self.frames as f64 * 1000.0 / self.sample_rate).round() as i64;
        self.pos.store(ms, Ordering::Relaxed);
    }
}

impl<I: Source> Iterator for PositionSource<I> {
    type Item = I::Item;

    fn next(&mut self) -> Option<Self::Item> {
        let v = self.input.next()?;
        self.chan_idx += 1;
        if self.chan_idx >= self.channels {
            self.chan_idx = 0;
            self.frames += 1;
            if self.frames % 64 == 0 {
                self.store_position();
            }
        }
        Some(v)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.input.size_hint()
    }
}

impl<I: Source> Source for PositionSource<I> {
    fn current_span_len(&self) -> Option<usize> { self.input.current_span_len() }
    fn channels(&self) -> rodio::ChannelCount { self.input.channels() }
    fn sample_rate(&self) -> rodio::SampleRate { self.input.sample_rate() }
    fn total_duration(&self) -> Option<Duration> { self.input.total_duration() }
    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        let r = self.input.try_seek(pos);
        if r.is_ok() {
            self.base_ms = pos.as_secs_f64() * 1000.0;
            self.chan_idx = 0;
            self.frames = 0;
            self.store_position();
        }
        r
    }
}

struct EqSource<I: Source> {
    input: I,
    gains: Arc<Mutex<[f64; 5]>>,
    current: [f64; 5],
    bands: [Biquad; 5],
    flat: bool,
    channels: usize,
    chan: usize,
    sample_rate: f64,
    counter: u32,
}

impl<I: Source> EqSource<I> {
    fn new(input: I, gains: Arc<Mutex<[f64; 5]>>) -> Self {
        let channels = input.channels().get() as usize;
        let sr = input.sample_rate().get() as f64;
        let cur = gains.lock().map(|g| *g).unwrap_or([0.0; 5]);
        let mut s = Self { input, gains, current: [0.0; 5], bands: [Biquad::default(); 5], flat: true, channels, chan: 0, sample_rate: sr.max(1.0), counter: 0 };
        s.configure(cur);
        s
    }
    fn configure(&mut self, mut gains: [f64; 5]) {
        for g in gains.iter_mut() { *g = g.clamp(-12.0, 12.0); }
        if gains == self.current { return; }
        let was_flat = self.flat;
        self.current = gains;
        self.flat = gains.iter().all(|g| *g == 0.0);
        for i in 0..5 {
            self.bands[i].set_peaking(EQ_FREQS[i], gains[i], 1.0, self.sample_rate);
        }
        if was_flat {
            for b in self.bands.iter_mut() { b.reset(); }
        }
    }
}

impl<I: Source> Iterator for EqSource<I> {
    type Item = I::Item;
    fn next(&mut self) -> Option<Self::Item> {
        let v = self.input.next()?;
        self.counter = self.counter.wrapping_add(1);
        if self.counter & 0x3ff == 0 {
            let next = self.gains.lock().ok().map(|g| *g);
            if let Some(g) = next { self.configure(g); }
        }
        if self.flat { return Some(v); }
        let ch = self.chan % self.channels;
        self.chan = self.chan.wrapping_add(1);
        let mut x = v as f64;
        if ch < 2 {
            for b in self.bands.iter_mut() { x = b.process(ch, x); }
        }
        Some(x as f32)
    }
    fn size_hint(&self) -> (usize, Option<usize>) { self.input.size_hint() }
}

impl<I: Source> Source for EqSource<I> {
    fn current_span_len(&self) -> Option<usize> { self.input.current_span_len() }
    fn channels(&self) -> rodio::ChannelCount { self.input.channels() }
    fn sample_rate(&self) -> rodio::SampleRate { self.input.sample_rate() }
    fn total_duration(&self) -> Option<Duration> { self.input.total_duration() }
    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        let r = self.input.try_seek(pos);
        if r.is_ok() { for b in self.bands.iter_mut() { b.reset(); } }
        r
    }
}

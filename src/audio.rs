use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use rodio::{Decoder, MixerDeviceSink, Player, Source};
use rodio::source::SeekError;
use hrtf::{HrirSphere, HrtfContext, HrtfProcessor, Vec3};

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
    seek_pending: Arc<AtomicI64>,
    playing: Arc<AtomicBool>,
    desired_generation: Arc<AtomicU64>,
    eq: Arc<Mutex<[f64; 5]>>,
    eight_d: Arc<AtomicBool>,
    next_generation: u64,
}

impl AudioEngine {
    pub fn new() -> Self {
        let (tx, cmd_rx) = mpsc::channel::<Cmd>();
        let (event_tx, event_rx) = mpsc::channel::<AudioEvent>();
        let pos = Arc::new(AtomicI64::new(0));
        let seek_pending = Arc::new(AtomicI64::new(-1));
        let playing = Arc::new(AtomicBool::new(false));
        let desired_generation = Arc::new(AtomicU64::new(0));
        let eq = Arc::new(Mutex::new([0.0f64; 5]));
        let eight_d = Arc::new(AtomicBool::new(false));

        let thread_state = ThreadState {
            player: None,
            player_pos: None,
            player_rate: None,
            output_sample_rate: 48_000,
            output_channels: 2,
            rate: 1.0,
            volume: 1.0,
            playing: false,
            ended: true,
            current_generation: 0,
            pos: pos.clone(),
            seek_pending: seek_pending.clone(),
            playing_flag: playing.clone(),
            desired_generation: desired_generation.clone(),
            event_tx,
            cmd_tx: tx.clone(),
            eq: eq.clone(),
            eight_d: eight_d.clone(),
            hrtf_spheres: HashMap::new(),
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
            seek_pending,
            playing,
            desired_generation,
            eq,
            eight_d,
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
        self.seek_pending.store(-1, Ordering::Relaxed);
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
        self.seek_pending.store(-1, Ordering::Relaxed);
        self.playing.store(false, Ordering::Relaxed);
        let _ = self.tx.send(Cmd::Stop { generation });
    }

    pub fn set_volume(&mut self, v: f32) {
        let _ = self.tx.send(Cmd::SetVolume(v.clamp(0.0, 1.0)));
    }

    pub fn seek_ms(&mut self, ms: i64) {
        let ms = ms.max(0);
        // Show the requested target immediately instead of flashing the old
        // playback position for a frame or two while the audio thread seeks.
        self.seek_pending.store(ms, Ordering::Relaxed);
        let _ = self.tx.send(Cmd::Seek(ms));
    }

    pub fn position_ms(&self) -> i64 {
        let pending = self.seek_pending.load(Ordering::Relaxed);
        if pending >= 0 {
            pending
        } else {
            self.pos.load(Ordering::Relaxed)
        }
    }

    pub fn set_eq(&mut self, gains: [f64; 5]) {
        if let Ok(mut g) = self.eq.lock() { *g = gains; }
        let _ = self.tx.send(Cmd::SetEq(gains));
    }

    pub fn set_rate(&mut self, rate: f32) {
        let _ = self.tx.send(Cmd::SetRate(rate.clamp(0.25, 4.0)));
    }

    pub fn set_eight_d(&mut self, enabled: bool) {
        self.eight_d.store(enabled, Ordering::Relaxed);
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
    player_rate: Option<Arc<AtomicU32>>,
    output_sample_rate: u32,
    output_channels: u16,
    rate: f32,
    volume: f32,
    playing: bool,
    ended: bool,
    current_generation: u64,
    pos: Arc<AtomicI64>,
    seek_pending: Arc<AtomicI64>,
    playing_flag: Arc<AtomicBool>,
    desired_generation: Arc<AtomicU64>,
    event_tx: Sender<AudioEvent>,
    cmd_tx: Sender<Cmd>,
    eq: Arc<Mutex<[f64; 5]>>,
    eight_d: Arc<AtomicBool>,
    hrtf_spheres: HashMap<u32, Arc<HrirSphere>>,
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
        self.player_rate = None;
        self.fade_out = None;
        self.fade_in_remaining = 0.0;
        self.fade_in_total = 0.0;
        self.pending_switch = false;
        self.pos.store(0, Ordering::Relaxed);
        self.seek_pending.store(-1, Ordering::Relaxed);
        self.set_playing(false);
        self.ended = true;
    }

    fn hrtf_sphere_for_rate(&mut self, sample_rate: u32) -> Option<Arc<HrirSphere>> {
        if let Some(sphere) = self.hrtf_spheres.get(&sample_rate) {
            return Some(sphere.clone());
        }
        let bytes = crate::assets::asset_bytes("hrtf/IRC_1002_C.bin")?;
        match HrirSphere::new(std::io::Cursor::new(bytes), sample_rate) {
            Ok(sphere) => {
                let sphere = Arc::new(sphere);
                self.hrtf_spheres.insert(sample_rate, sphere.clone());
                Some(sphere)
            }
            Err(e) => {
                eprintln!("[audio] failed to initialize HRTF sphere: {e:?}");
                None
            }
        }
    }

    fn load_path(
        &mut self,
        path: &Path,
        duration_hint_ms: i64,
        sink: &mut Option<MixerDeviceSink>,
        sink_error: Option<&str>,
        fade_in_ms: u32,
        keep_old: bool,
    ) {
        if sink.is_none() {
            let msg = match sink_error {
                Some(e) => format!("No audio output device: {e}"),
                None => "No audio output device".to_string(),
            };
            self.stop_current();
            self.pos.store(0, Ordering::Relaxed);
            self.emit(AudioEvent::Failed(msg));
            return;
        }

        let decoder = match open_decoder(path) {
            Ok(d) => d,
            Err(e) => {
                self.stop_current();
                self.pos.store(0, Ordering::Relaxed);
                self.emit(AudioEvent::Failed(e));
                return;
            }
        };
        self.load_decoder(decoder, duration_hint_ms, sink, sink_error, fade_in_ms, keep_old);
    }

    fn load_decoder<S>(
        &mut self,
        decoder: S,
        duration_hint_ms: i64,
        sink: &mut Option<MixerDeviceSink>,
        sink_error: Option<&str>,
        fade_in_ms: u32,
        keep_old: bool,
    )
    where
        S: Source + Send + 'static,
    {
        if sink.is_none() {
            let msg = match sink_error {
                Some(e) => format!("No audio output device: {e}"),
                None => "No audio output device".to_string(),
            };
            self.stop_current();
            self.pos.store(0, Ordering::Relaxed);
            self.emit(AudioEvent::Failed(msg));
            return;
        }
        let duration_ms = decoder
            .total_duration()
            .map(|d| d.as_millis() as i64)
            .unwrap_or(duration_hint_ms.max(0));
        let source_rate = decoder.sample_rate().get();
        let hrir = self.hrtf_sphere_for_rate(source_rate);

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
        // Reconfigure the output sink to the track's native sample rate when
        // possible. During a crossfade the outgoing player still needs the old
        // sink, so in that case (and if the device rejects the rate) the
        // ResampleSource above handles conversion continuously instead.
        if old.is_none() && self.fade_out.is_none() {
            let current_rate = sink
                .as_ref()
                .map(|s| s.config().sample_rate().get())
                .unwrap_or(0);
            if current_rate != source_rate {
                if let Some(new_sink) = open_sink_at_rate(source_rate) {
                    *sink = Some(new_sink);
                }
            }
        }
        if let Some(s) = sink.as_ref() {
            self.output_sample_rate = s.config().sample_rate().get();
            self.output_channels = s.config().channel_count().get();
        }
        let mixer = sink.as_ref().expect("sink checked above").mixer();
        let player = Player::connect_new(mixer);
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
        // Spatial processing runs before the equalizer so EQ always shapes
        // the final stereo output; pitch/speed remains the outer Player stage.
        let spatial_src = SpatialSource::new(decoder, self.eight_d.clone(), hrir);
        let eq_src = EqSource::new(spatial_src, self.eq.clone());
        let tracker = Arc::new(AtomicI64::new(0));
        let positioned = PositionSource::new(eq_src, tracker.clone());
        let rate = Arc::new(AtomicU32::new(self.rate.to_bits()));
        let resampled = ResampleSource::new(
            positioned,
            self.output_sample_rate,
            self.output_channels,
            rate.clone(),
        );
        player.append(resampled);
        player.play();

        self.player = Some(player);
        self.player_pos = Some(tracker);
        self.player_rate = Some(rate);
        self.ended = false;
        self.pos.store(0, Ordering::Relaxed);
        self.seek_pending.store(-1, Ordering::Relaxed);
        self.set_playing(true);
        self.emit(AudioEvent::Loaded { duration_ms });
    }

    fn handle(&mut self, cmd: Cmd, sink: &mut Option<MixerDeviceSink>, sink_error: Option<&str>) {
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
                        self.load_path(path, duration_hint_ms, sink, sink_error, fade_in_ms, keep_old);
                        return;
                    }
                }

                if sink.is_none() {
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
                        self.load_path(&dest, duration_hint_ms, sink, sink_error, fade_in_ms, keep_old);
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
                    Ok(dec) => self.load_decoder(dec, duration_hint_ms, sink, sink_error, fade_in_ms, keep_old),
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
                let v = v.clamp(0.0, 1.0);
                let old_volume = self.volume;
                self.volume = v;
                if let Some(player) = &self.player {
                    if self.fade_in_remaining > 0.0 && self.fade_in_total > 0.0 {
                        let pos = (self.fade_in_total - self.fade_in_remaining) / self.fade_in_total;
                        player.set_volume(v * smoothstep01(pos));
                    } else {
                        player.set_volume(v);
                    }
                }
                if let Some((old, base, elapsed, total)) = self.fade_out.take() {
                    let new_base = if old_volume > 1.0e-6 {
                        base * (v / old_volume)
                    } else {
                        v
                    };
                    let e = if total > 0.0 {
                        smoothstep01((elapsed / total).clamp(0.0, 1.0))
                    } else {
                        1.0
                    };
                    old.set_volume(new_base * (1.0 - e));
                    self.fade_out = Some((old, new_base, elapsed, total));
                }
            }
            Cmd::Seek(ms) => {
                let ms = ms.max(0);
                let raw = Duration::from_secs_f64((ms as f64 / 1000.0).max(0.0));
                if let Some(player) = &self.player {
                    if player.try_seek(raw).is_ok() {
                        if let Some(tp) = &self.player_pos {
                            tp.store(ms, Ordering::Relaxed);
                        }
                        self.pos.store(ms, Ordering::Relaxed);
                    }
                }
                // Only clear the pending target if no newer seek replaced it.
                let _ = self.seek_pending.compare_exchange(
                    ms,
                    -1,
                    Ordering::Relaxed,
                    Ordering::Relaxed,
                );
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
                    if let Some(player_rate) = &self.player_rate {
                        player_rate.store(rate.to_bits(), Ordering::Relaxed);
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

/// Open the default output at a specific native track sample rate if the
/// device accepts that configuration. Returns None when unsupported so the
/// caller can keep the current sink and let ResampleSource convert.
fn open_sink_at_rate(sample_rate: u32) -> Option<MixerDeviceSink> {
    let rate = std::num::NonZeroU32::new(sample_rate)?;
    rodio::DeviceSinkBuilder::from_default_device()
        .ok()?
        .with_sample_rate(rate)
        .open_stream()
        .ok()
}

fn audio_thread_main(cmd_rx: Receiver<Cmd>, mut state: ThreadState) {
    // Owned by the audio thread and kept alive for its entire lifetime;
    // dropping it would stop playback. Constructed inside the thread because
    // the underlying device stream is not `Send`.
    let (mut sink, sink_error) = match rodio::DeviceSinkBuilder::open_default_sink() {
        Ok(sink) => (Some(sink), None),
        Err(e) => {
            let msg = format!("{e}");
            eprintln!("[audio] failed to open default audio device: {msg}");
            (None, Some(msg))
        }
    };
    if let Some(sink) = sink.as_ref() {
        state.output_sample_rate = sink.config().sample_rate().get();
        state.output_channels = sink.config().channel_count().get();
    }

    loop {
        match cmd_rx.recv_timeout(Duration::from_millis(50)) {
            Ok(cmd) => {
                state.handle(cmd, &mut sink, sink_error.as_deref());
                // Drain any other queued commands promptly.
                while let Ok(cmd) = cmd_rx.try_recv() {
                    state.handle(cmd, &mut sink, sink_error.as_deref());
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
        const START_BUFFER_BYTES: u64 = 256 * 1024;
        let start_buffer = total
            .map(|t| t.min(START_BUFFER_BYTES))
            .unwrap_or(START_BUFFER_BYTES);
        {
            let mut st = progress.lock();
            st.total = total;
        }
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
                if !st.ready && st.downloaded >= start_buffer {
                    st.ready = true;
                }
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
    fn set_lowpass(&mut self, freq: f64, q: f64, sample_rate: f64) {
        if sample_rate <= 0.0 {
            *self = Self::default();
            return;
        }
        let w0 = 2.0 * std::f64::consts::PI * freq / sample_rate;
        let alpha = w0.sin() / (2.0 * q.max(0.01));
        let cos_w0 = w0.cos();
        let a0 = 1.0 + alpha;
        self.b0 = ((1.0 - cos_w0) * 0.5) / a0;
        self.b1 = (1.0 - cos_w0) / a0;
        self.b2 = ((1.0 - cos_w0) * 0.5) / a0;
        self.a1 = (-2.0 * cos_w0) / a0;
        self.a2 = (1.0 - alpha) / a0;
        self.reset();
    }
    fn set_highpass(&mut self, freq: f64, q: f64, sample_rate: f64) {
        if sample_rate <= 0.0 {
            *self = Self::default();
            return;
        }
        let w0 = 2.0 * std::f64::consts::PI * freq / sample_rate;
        let alpha = w0.sin() / (2.0 * q.max(0.01));
        let cos_w0 = w0.cos();
        let a0 = 1.0 + alpha;
        self.b0 = ((1.0 + cos_w0) * 0.5) / a0;
        self.b1 = -(1.0 + cos_w0) / a0;
        self.b2 = ((1.0 + cos_w0) * 0.5) / a0;
        self.a1 = (-2.0 * cos_w0) / a0;
        self.a2 = (1.0 - alpha) / a0;
        self.reset();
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

/// Converts decoded audio to the output device sample rate/channels and
/// applies playback-rate (pitch) changes with continuous interpolation.
///
/// Doing this inside the playback source rather than leaving it to rodio's
/// mixer is important: the mixer restarts its sample-rate converter at every
/// reported source span (decoder packet) boundary, which introduces an audible
/// discontinuity/click on every boundary whenever the file rate differs from
/// the output device rate (e.g. 44.1 kHz files on a 48 kHz device).
struct ResampleSource<I: Source> {
    input: I,
    in_channels: usize,
    out_channels: usize,
    in_rate: f64,
    out_rate: f64,
    rate: Arc<AtomicU32>,
    current: Vec<f32>,
    next: Vec<f32>,
    out_frame: Vec<f32>,
    out_ch: usize,
    pos: f64,
    step: f64,
    initialized: bool,
    ended: bool,
}

fn read_input_frame<I: Source>(input: &mut I, channels: usize, dst: &mut [f32]) -> bool {
    for ch in 0..channels {
        match input.next() {
            Some(sample) => dst[ch] = sample,
            None => return false,
        }
    }
    true
}

impl<I: Source> ResampleSource<I> {
    fn new(input: I, out_sample_rate: u32, out_channels: u16, rate: Arc<AtomicU32>) -> Self {
        let in_channels = (input.channels().get() as usize).max(1);
        let out_channels = (out_channels as usize).max(1);
        let in_rate = (input.sample_rate().get() as f64).max(1.0);
        let out_rate = (out_sample_rate.max(1)) as f64;
        Self {
            input,
            in_channels,
            out_channels,
            in_rate,
            out_rate,
            rate,
            current: vec![0.0; in_channels],
            next: vec![0.0; in_channels],
            out_frame: vec![0.0; out_channels],
            out_ch: 0,
            pos: 0.0,
            step: in_rate / out_rate,
            initialized: false,
            ended: false,
        }
    }

    fn reset_state(&mut self) {
        self.current.fill(0.0);
        self.next.fill(0.0);
        self.out_frame.fill(0.0);
        self.out_ch = 0;
        self.pos = 0.0;
        self.initialized = false;
        self.ended = false;
    }

    fn prepare_frame(&mut self) -> bool {
        if self.ended {
            return false;
        }
        if !self.initialized {
            if !read_input_frame(&mut self.input, self.in_channels, &mut self.current) {
                self.ended = true;
                return false;
            }
            if !read_input_frame(&mut self.input, self.in_channels, &mut self.next) {
                self.ended = true;
                return false;
            }
            self.initialized = true;
            self.pos = 0.0;
        } else {
            while self.pos >= 1.0 {
                self.current.copy_from_slice(&self.next);
                if !read_input_frame(&mut self.input, self.in_channels, &mut self.next) {
                    self.ended = true;
                    return false;
                }
                self.pos -= 1.0;
            }
        }
        let speed = f32::from_bits(self.rate.load(Ordering::Relaxed)).clamp(0.25, 4.0) as f64;
        self.step = (self.in_rate * speed / self.out_rate).max(0.0);
        let frac = self.pos as f32;
        for out_ch in 0..self.out_channels {
            let (cur, nxt) = if self.in_channels == 1 {
                (self.current[0], self.next[0])
            } else if out_ch < self.in_channels {
                (self.current[out_ch], self.next[out_ch])
            } else {
                (0.0, 0.0)
            };
            self.out_frame[out_ch] = cur + (nxt - cur) * frac;
        }
        true
    }
}

impl<I: Source> Iterator for ResampleSource<I> {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.out_ch == 0 && !self.prepare_frame() {
            return None;
        }
        let sample = self.out_frame[self.out_ch];
        self.out_ch += 1;
        if self.out_ch >= self.out_channels {
            self.out_ch = 0;
            self.pos += self.step;
        }
        Some(sample)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (0, None)
    }
}

impl<I: Source> Source for ResampleSource<I> {
    fn current_span_len(&self) -> Option<usize> { None }
    fn channels(&self) -> rodio::ChannelCount {
        std::num::NonZeroU16::new(self.out_channels as u16).expect("valid channel count")
    }
    fn sample_rate(&self) -> rodio::SampleRate {
        std::num::NonZeroU32::new(self.out_rate as u32).expect("valid sample rate")
    }
    fn total_duration(&self) -> Option<Duration> {
        let speed = f32::from_bits(self.rate.load(Ordering::Relaxed))
            .clamp(0.25, 4.0)
            .max(0.01);
        self.input.total_duration().map(|d| d.div_f32(speed))
    }
    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        let result = self.input.try_seek(pos);
        if result.is_ok() {
            self.reset_state();
        }
        result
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
            // Never block the audio callback on the UI thread's EQ lock; if
            // it is busy, pick up the change on the next check a few ms later.
            let next = match self.gains.try_lock() {
                Ok(g) => Some(*g),
                Err(_) => None,
            };
            if let Some(g) = next {
                self.configure(g);
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use rodio::source::UniformSourceIterator;
    use std::num::{NonZeroU16, NonZeroU32};

    struct SpanSine {
        rate: u32,
        frame: u64,
        total_frames: u64,
        span_samples: usize,
        ch: u8,
    }

    impl Iterator for SpanSine {
        type Item = f32;
        fn next(&mut self) -> Option<f32> {
            if self.frame >= self.total_frames {
                return None;
            }
            let t = self.frame as f64 / self.rate as f64;
            let v = (t * 440.0 * std::f64::consts::TAU).sin() as f32 * 0.25;
            self.ch ^= 1;
            if self.ch == 0 {
                self.frame += 1;
            }
            Some(v)
        }
    }

    impl Source for SpanSine {
        fn current_span_len(&self) -> Option<usize> { Some(self.span_samples) }
        fn channels(&self) -> rodio::ChannelCount { NonZeroU16::new(2).unwrap() }
        fn sample_rate(&self) -> rodio::SampleRate { NonZeroU32::new(self.rate).unwrap() }
        fn total_duration(&self) -> Option<Duration> { None }
    }

    #[test]
    fn resampling_is_continuous_across_decoder_spans() {
        let rate = Arc::new(AtomicU32::new(1.0f32.to_bits()));
        let source = SpanSine {
            rate: 44_100,
            frame: 0,
            total_frames: 44_100,
            span_samples: 2304, // 1152 stereo frames, like a typical MP3/AAC packet
            ch: 0,
        };
        let resampled = ResampleSource::new(source, 48_000, 2, rate);
        let mut output = UniformSourceIterator::new(
            resampled,
            NonZeroU16::new(2).unwrap(),
            NonZeroU32::new(48_000).unwrap(),
        );
        let samples: Vec<f32> = output.by_ref().collect();
        assert!(samples.len() >= 95_000, "resampled output too short: {}", samples.len());
        let mut max_d2 = 0.0f32;
        for frame in 1..(samples.len() / 2 - 1) {
            let d2 = (samples[2 * (frame + 1)] - 2.0 * samples[2 * frame] + samples[2 * (frame - 1)]).abs();
            max_d2 = max_d2.max(d2);
        }
        let natural = 0.25 * (TAU_F64 * 440.0 / 48_000.0).powi(2) as f32;
        assert!(
            max_d2 < natural * 3.0,
            "resampler introduced discontinuity: max second difference {max_d2:.5}, natural {natural:.5}"
        );
    }

    const TAU_F64: f64 = std::f64::consts::TAU;
}

// ---------------------------------------------------------------------------
// 8D audio: HRTF-spatialised orbit with centred bass, subtle room reverb,
// dry/wet intensity and smooth 400 ms enable/disable transitions.
// ---------------------------------------------------------------------------

const SPATIAL_BLOCK_LEN: usize = 513;
/// Stereo side below this frequency is removed so bass stays mono-centred.
const SPATIAL_BASS_HZ: f64 = 80.0;
/// HRTF spatialisation is applied only above this frequency; lower bands stay
/// dry and phase-coherent with the centred bass.
const SPATIAL_HRTF_CUTOFF_HZ: f64 = 350.0;
const SPATIAL_ROTATION_SECS: f64 = 12.0; // one clockwise orbit every 12 s
const SPATIAL_ELEVATION: f64 = 0.20; // gentle vertical movement (20%)
const SPATIAL_SOURCE_SPREAD_DEG: f64 = 40.0; // left/right sources stay 80 deg apart
const SPATIAL_DISTANCE_M: f64 = 2.5;
const SPATIAL_REVERB_MIX: f32 = 0.18;
const SPATIAL_STEREO_WIDTH: f32 = 1.35;
const SPATIAL_GAIN_COMPENSATION: f32 = 0.80;
const SPATIAL_FADE_SECS: f64 = 0.40;

struct SpatialComb {
    buf: Vec<f32>,
    idx: usize,
    feedback: f32,
    damp: f32,
    lp: f32,
}

impl SpatialComb {
    fn new(len: usize, feedback: f32, damp: f32) -> Self {
        Self {
            buf: vec![0.0; len.max(1)],
            idx: 0,
            feedback,
            damp,
            lp: 0.0,
        }
    }
    fn reset(&mut self) {
        self.buf.fill(0.0);
        self.idx = 0;
        self.lp = 0.0;
    }
    fn process(&mut self, x: f32) -> f32 {
        let delayed = self.buf[self.idx];
        self.lp += self.damp * (delayed - self.lp);
        self.buf[self.idx] = x + self.lp * self.feedback;
        self.idx += 1;
        if self.idx >= self.buf.len() {
            self.idx = 0;
        }
        delayed
    }
}

struct SpatialAllpass {
    buf: Vec<f32>,
    idx: usize,
    feedback: f32,
}

impl SpatialAllpass {
    fn new(len: usize, feedback: f32) -> Self {
        Self {
            buf: vec![0.0; len.max(1)],
            idx: 0,
            feedback,
        }
    }
    fn reset(&mut self) {
        self.buf.fill(0.0);
        self.idx = 0;
    }
    fn process(&mut self, x: f32) -> f32 {
        let delayed = self.buf[self.idx];
        let out = -x + delayed;
        self.buf[self.idx] = x + delayed * self.feedback;
        self.idx += 1;
        if self.idx >= self.buf.len() {
            self.idx = 0;
        }
        out
    }
}

struct SpatialReverb {
    left: [SpatialComb; 4],
    right: [SpatialComb; 4],
    ap_left: [SpatialAllpass; 2],
    ap_right: [SpatialAllpass; 2],
}

impl SpatialReverb {
    fn new(sample_rate: f64) -> Self {
        let scale = (sample_rate / 44100.0).max(0.5);
        let base_l = [1116.0_f64, 1188.0, 1277.0, 1356.0];
        let base_r = [1139.0_f64, 1211.0, 1300.0, 1379.0];
        let ap_l = [248.0_f64, 115.0];
        let ap_r = [225.0_f64, 102.0];
        let left = std::array::from_fn(|i| {
            SpatialComb::new((base_l[i] * scale).round() as usize, 0.68, 0.32)
        });
        let right = std::array::from_fn(|i| {
            SpatialComb::new((base_r[i] * scale).round() as usize, 0.68, 0.32)
        });
        let ap_left = std::array::from_fn(|i| {
            SpatialAllpass::new((ap_l[i] * scale).round() as usize, 0.5)
        });
        let ap_right = std::array::from_fn(|i| {
            SpatialAllpass::new((ap_r[i] * scale).round() as usize, 0.5)
        });
        Self { left, right, ap_left, ap_right }
    }
    fn reset(&mut self) {
        for c in self.left.iter_mut() {
            c.reset();
        }
        for c in self.right.iter_mut() {
            c.reset();
        }
        for a in self.ap_left.iter_mut() {
            a.reset();
        }
        for a in self.ap_right.iter_mut() {
            a.reset();
        }
    }
    fn process(&mut self, left: f32, right: f32) -> (f32, f32) {
        let in_l = left * 0.7 + right * 0.3;
        let in_r = right * 0.7 + left * 0.3;
        let mut wet_l = 0.0;
        let mut wet_r = 0.0;
        for c in self.left.iter_mut() {
            wet_l += c.process(in_l);
        }
        for c in self.right.iter_mut() {
            wet_r += c.process(in_r);
        }
        let mut wet_l = wet_l * 0.25;
        let mut wet_r = wet_r * 0.25;
        for a in self.ap_left.iter_mut() {
            wet_l = a.process(wet_l);
        }
        for a in self.ap_right.iter_mut() {
            wet_r = a.process(wet_r);
        }
        (wet_l, wet_r)
    }
}

fn spatial_distance_gain(distance_m: f64) -> f32 {
    let d = distance_m.max(1.0);
    (1.0 / (1.0 + 0.20 * (d - 1.0))).sqrt() as f32
}

fn normalize_vector(x: f64, y: f64, z: f64) -> Vec3 {
    let len = (x * x + y * y + z * z).sqrt().max(1.0e-9);
    Vec3::new((x / len) as f32, (y / len) as f32, (z / len) as f32)
}

fn spatial_vector(angle: f64) -> Vec3 {
    // HRIR sphere coordinates: x = right (+), z = front (+), y = up (+).
    let x = angle.sin();
    let z = angle.cos();
    let y = (angle * 2.0).sin() * SPATIAL_ELEVATION;
    normalize_vector(x, y, z)
}

fn soft_limit(x: f32) -> f32 {
    let a = x.abs();
    if a <= 0.95 {
        x
    } else {
        let limited = 0.95 + 0.05 * ((a - 0.95) / 0.05).tanh();
        limited.copysign(x)
    }
}

#[derive(Clone, Copy, Default)]
struct FirstOrderHp {
    g: f64,
    p: f64,
    x1: f64,
    y1: f64,
}

impl FirstOrderHp {
    fn new(freq: f64, sample_rate: f64) -> Self {
        let k = (std::f64::consts::PI * freq / sample_rate.max(1.0)).tan();
        let p = (1.0 - k) / (1.0 + k);
        let g = 1.0 / (1.0 + k);
        Self { g, p, x1: 0.0, y1: 0.0 }
    }
    fn reset(&mut self) {
        self.x1 = 0.0;
        self.y1 = 0.0;
    }
    fn process(&mut self, x: f64) -> f64 {
        let y = self.g * (x - self.x1) + self.p * self.y1;
        self.x1 = x;
        self.y1 = y;
        y
    }
}

struct SpatialSource<I: Source> {
    input: I,
    enabled: Arc<AtomicBool>,
    channels: usize,
    sample_rate: f64,
    hrir: Option<Arc<HrirSphere>>,
    hrtf_left: Option<HrtfProcessor>,
    hrtf_right: Option<HrtfProcessor>,
    history_left: Vec<f32>,
    history_right: Vec<f32>,
    // Stereo-width crossover: only the side signal is high-passed at 80 Hz.
    side_hp: [Biquad; 2],
    // HRTF high band: cascaded first-order high-passes. Subtracting this
    // high band from the full signal gives an exact phase-identity dry
    // complement with steep high-pass rejection.
    high_hp_left: [FirstOrderHp; 4],
    high_hp_right: [FirstOrderHp; 4],
    reverb: SpatialReverb,
    dry_block: Vec<(f32, f32)>,
    l0_buf: Vec<f32>,
    r0_buf: Vec<f32>,
    high_l: Vec<f32>,
    high_r: Vec<f32>,
    hrtf_l_buf: Vec<(f32, f32)>,
    hrtf_r_buf: Vec<(f32, f32)>,
    out_block: Vec<(f32, f32)>,
    block_frames: usize,
    out_pos: usize,
    out_right: bool,
    input_done: bool,
    angle: f64,
    mix: f64,
    active_started: bool,
}

impl<I: Source> SpatialSource<I> {
    fn new(input: I, enabled: Arc<AtomicBool>, hrir: Option<Arc<HrirSphere>>) -> Self {
        let channels = (input.channels().get() as usize).max(1);
        let sample_rate = (input.sample_rate().get() as f64).max(1.0);
        let q = std::f64::consts::FRAC_1_SQRT_2;
        let mut side_hp = [Biquad::default(); 2];
        for b in side_hp.iter_mut() {
            b.set_highpass(SPATIAL_BASS_HZ, q, sample_rate);
        }
        let high_hp_left = [FirstOrderHp::new(SPATIAL_HRTF_CUTOFF_HZ, sample_rate); 4];
        let high_hp_right = [FirstOrderHp::new(SPATIAL_HRTF_CUTOFF_HZ, sample_rate); 4];
        let history_len = hrir
            .as_ref()
            .map(|h| 2 * h.len().saturating_sub(1))
            .unwrap_or(0);
        Self {
            input,
            enabled,
            channels,
            sample_rate,
            hrir,
            hrtf_left: None,
            hrtf_right: None,
            history_left: vec![0.0; history_len],
            history_right: vec![0.0; history_len],
            side_hp,
            high_hp_left,
            high_hp_right,
            reverb: SpatialReverb::new(sample_rate),
            dry_block: Vec::with_capacity(SPATIAL_BLOCK_LEN),
            l0_buf: vec![0.0; SPATIAL_BLOCK_LEN],
            r0_buf: vec![0.0; SPATIAL_BLOCK_LEN],
            high_l: vec![0.0; SPATIAL_BLOCK_LEN],
            high_r: vec![0.0; SPATIAL_BLOCK_LEN],
            hrtf_l_buf: vec![(0.0, 0.0); SPATIAL_BLOCK_LEN],
            hrtf_r_buf: vec![(0.0, 0.0); SPATIAL_BLOCK_LEN],
            out_block: vec![(0.0, 0.0); SPATIAL_BLOCK_LEN],
            block_frames: 0,
            out_pos: SPATIAL_BLOCK_LEN,
            out_right: false,
            input_done: false,
            angle: 0.0,
            mix: 0.0,
            active_started: false,
        }
    }

    fn reset_effect_state(&mut self) {
        self.reverb.reset();
        self.history_left.fill(0.0);
        self.history_right.fill(0.0);
        self.angle = 0.0;
    }

    fn reset_processing(&mut self) {
        for b in self.side_hp.iter_mut() {
            b.reset();
        }
        for b in self.high_hp_left.iter_mut() {
            b.reset();
        }
        for b in self.high_hp_right.iter_mut() {
            b.reset();
        }
        self.reset_effect_state();
    }

    fn ensure_hrtf(&mut self) {
        if self.hrtf_left.is_none() || self.hrtf_right.is_none() {
            if let Some(hrir) = self.hrir.as_ref() {
                let left = HrtfProcessor::new((**hrir).clone(), SPATIAL_BLOCK_LEN);
                let right = HrtfProcessor::new((**hrir).clone(), SPATIAL_BLOCK_LEN);
                let history_len = 2 * hrir.len().saturating_sub(1);
                self.history_left.resize(history_len, 0.0);
                self.history_right.resize(history_len, 0.0);
                self.history_left.fill(0.0);
                self.history_right.fill(0.0);
                self.hrtf_left = Some(left);
                self.hrtf_right = Some(right);
            }
        }
    }

    fn read_frame(&mut self) -> Option<(f32, f32)> {
        let channels = self.channels;
        let mut first_l = 0.0f32;
        let mut second_r = 0.0f32;
        for i in 0..channels {
            let v = self.input.next()? as f32;
            if i == 0 {
                first_l = v;
            } else if i == 1 {
                second_r = v;
            }
        }
        let (l, r) = if channels == 1 {
            (first_l, first_l)
        } else {
            (first_l, second_r)
        };
        Some((l, r))
    }

    fn copy_dry_block(&mut self) {
        for i in 0..SPATIAL_BLOCK_LEN {
            self.out_block[i] = self.dry_block.get(i).copied().unwrap_or((0.0, 0.0));
        }
        self.block_frames = 0;
        self.dry_block.clear();
        self.out_pos = 0;
        self.out_right = false;
    }

    fn process_block(&mut self) {
        let len = SPATIAL_BLOCK_LEN;
        let want = self.enabled.load(Ordering::Relaxed);
        let processing = want || self.mix > 0.0;
        if !processing {
            // Bit-exact bypass when disabled: no crossover, delay or limiting
            // touches the signal. Keep the HRTF processors allocated so
            // toggling mid-track does not allocate on the audio thread.
            self.active_started = false;
            self.mix = 0.0;
            self.copy_dry_block();
            return;
        }

        if !self.active_started {
            self.active_started = true;
            self.reset_processing();
            self.ensure_hrtf();
        }
        if self.hrtf_left.is_none() || self.hrtf_right.is_none() {
            self.copy_dry_block();
            return;
        }

        let step = len as f64 / (self.sample_rate * SPATIAL_FADE_SECS);
        let start_mix = self.mix;
        let end_mix = if want {
            (start_mix + step).min(1.0)
        } else {
            (start_mix - step).max(0.0)
        };
        let mix_step = (end_mix - start_mix) / len as f64;

        // Split once, with an exact phase-identity complement: the dry low
        // branch is `l0 - high` and the wet high branch is the HRTF result.
        // Below the HRTF cutoff the dry signal therefore remains untouched,
        // while above it only the spatialised high band is used.
        for i in 0..len {
            let (l, r) = self.dry_block.get(i).copied().unwrap_or((0.0, 0.0));
            let mid = (l as f64 + r as f64) * 0.5;
            let side = (l as f64 - r as f64) * 0.5;
            let mut side_high = side;
            for b in self.side_hp.iter_mut() {
                side_high = b.process(0, side_high);
            }
            let l0 = mid + side_high;
            let r0 = mid - side_high;

            let mut high_l = l0;
            for b in self.high_hp_left.iter_mut() {
                high_l = b.process(high_l);
            }
            let mut high_r = r0;
            for b in self.high_hp_right.iter_mut() {
                high_r = b.process(high_r);
            }

            self.l0_buf[i] = (l0 - high_l) as f32;
            self.r0_buf[i] = (r0 - high_r) as f32;
            self.high_l[i] = high_l as f32;
            self.high_r[i] = high_r as f32;
        }

        let omega = std::f64::consts::TAU / SPATIAL_ROTATION_SECS;
        let next_angle = self.angle + omega * len as f64 / self.sample_rate;
        let spread = SPATIAL_SOURCE_SPREAD_DEG.to_radians();
        let prev_left = spatial_vector(self.angle - spread);
        let new_left = spatial_vector(next_angle - spread);
        let prev_right = spatial_vector(self.angle + spread);
        let new_right = spatial_vector(next_angle + spread);
        let hrtf_gain = spatial_distance_gain(SPATIAL_DISTANCE_M);

        for i in 0..len {
            self.hrtf_l_buf[i] = (0.0, 0.0);
            self.hrtf_r_buf[i] = (0.0, 0.0);
        }
        if let Some(mut processor) = self.hrtf_left.take() {
            processor.process_samples(HrtfContext {
                source: &self.high_l,
                output: &mut self.hrtf_l_buf,
                new_sample_vector: new_left,
                prev_sample_vector: prev_left,
                new_gain: hrtf_gain,
                prev_gain: hrtf_gain,
                history: &mut self.history_left,
            });
            self.hrtf_left = Some(processor);
        }
        if let Some(mut processor) = self.hrtf_right.take() {
            processor.process_samples(HrtfContext {
                source: &self.high_r,
                output: &mut self.hrtf_r_buf,
                new_sample_vector: new_right,
                prev_sample_vector: prev_right,
                new_gain: hrtf_gain,
                prev_gain: hrtf_gain,
                history: &mut self.history_right,
            });
            self.hrtf_right = Some(processor);
        }
        self.angle = next_angle.rem_euclid(std::f64::consts::TAU);

        let reverb_mix = SPATIAL_REVERB_MIX;
        let mut mix = start_mix;
        for i in 0..len {
            let dry = self.dry_block.get(i).copied().unwrap_or((0.0, 0.0));
            let wet_l = (self.hrtf_l_buf[i].0 + self.hrtf_r_buf[i].0) * SPATIAL_GAIN_COMPENSATION;
            let wet_r = (self.hrtf_l_buf[i].1 + self.hrtf_r_buf[i].1) * SPATIAL_GAIN_COMPENSATION;
            let (rev_l, rev_r) = self.reverb.process(wet_l, wet_r);
            let wet_l = wet_l + rev_l * reverb_mix;
            let wet_r = wet_r + rev_r * reverb_mix;
            let wet_mid = (wet_l + wet_r) * 0.5;
            let wet_side = (wet_l - wet_r) * 0.5 * SPATIAL_STEREO_WIDTH;
            let spatial_l = wet_mid + wet_side;
            let spatial_r = wet_mid - wet_side;

            // Below the HRTF cutoff the low branch is nearly the whole
            // signal, so transitions preserve bass/mid phase and level.
            let low_l = self.l0_buf[i];
            let low_r = self.r0_buf[i];
            let dry_high_l = dry.0 - low_l;
            let dry_high_r = dry.1 - low_r;
            let m = mix as f32;
            let angle = m * std::f32::consts::FRAC_PI_2;
            let g_dry = angle.cos();
            let g_wet = angle.sin();
            let out_l = low_l + dry_high_l * g_dry + spatial_l * g_wet;
            let out_r = low_r + dry_high_r * g_dry + spatial_r * g_wet;
            self.out_block[i] = (soft_limit(out_l), soft_limit(out_r));
            mix += mix_step;
        }
        self.mix = end_mix;
        if end_mix <= 0.0 {
            self.active_started = false;
        }
        self.block_frames = 0;
        self.dry_block.clear();
        self.out_pos = 0;
        self.out_right = false;
    }
}

impl<I: Source> Iterator for SpatialSource<I> {
    type Item = I::Item;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            if self.out_pos < self.out_block.len() {
                break;
            }
            if self.input_done && self.block_frames == 0 {
                return None;
            }
            while self.block_frames < SPATIAL_BLOCK_LEN {
                if let Some((l, r)) = self.read_frame() {
                    self.dry_block.push((l, r));
                    self.block_frames += 1;
                } else {
                    self.input_done = true;
                    break;
                }
            }
            if self.block_frames == 0 {
                return None;
            }
            while self.block_frames < SPATIAL_BLOCK_LEN {
                self.dry_block.push((0.0, 0.0));
                self.block_frames += 1;
            }
            self.process_block();
        }
        let (left, right) = self.out_block[self.out_pos];
        if self.out_right {
            self.out_right = false;
            self.out_pos += 1;
            Some(right)
        } else {
            self.out_right = true;
            Some(left)
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (0, None)
    }
}

impl<I: Source> Source for SpatialSource<I> {
    fn current_span_len(&self) -> Option<usize> {
        // One interleaved stereo block. A finite span is required so rodio's
        // mixer re-reads sample_rate() at block boundaries; otherwise dynamic
        // playback-speed changes (pitch) are never picked up.
        Some(SPATIAL_BLOCK_LEN * 2)
    }
    fn channels(&self) -> rodio::ChannelCount {
        std::num::NonZeroU16::new(2).expect("stereo output channels")
    }
    fn sample_rate(&self) -> rodio::SampleRate {
        self.input.sample_rate()
    }
    fn total_duration(&self) -> Option<Duration> {
        self.input.total_duration()
    }
    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        let result = self.input.try_seek(pos);
        if result.is_ok() {
            self.block_frames = 0;
            self.dry_block.clear();
            self.out_block.fill((0.0, 0.0));
            self.out_pos = SPATIAL_BLOCK_LEN;
            self.out_right = false;
            self.input_done = false;
            self.active_started = false;
            self.reset_processing();
        }
        result
    }
}

#[cfg(test)]
mod spatial_tests {
    use super::*;
    use std::f32::consts::TAU;
    use std::sync::OnceLock;

    const SR: u32 = 48_000;

    struct TestTone {
        remaining_frames: usize,
        frame: usize,
        channel: usize,
        left_freq: f32,
        right_freq: f32,
        amp: f32,
        sample_rate: u32,
    }

    impl Iterator for TestTone {
        type Item = f32;
        fn next(&mut self) -> Option<f32> {
            if self.remaining_frames == 0 {
                return None;
            }
            let freq = if self.channel == 0 { self.left_freq } else { self.right_freq };
            let value = (self.frame as f32 * freq * TAU / self.sample_rate as f32).sin() * self.amp;
            if self.channel == 0 {
                self.channel = 1;
                Some(value)
            } else {
                self.channel = 0;
                self.frame += 1;
                self.remaining_frames -= 1;
                Some(value)
            }
        }
    }

    impl Source for TestTone {
        fn current_span_len(&self) -> Option<usize> { None }
        fn channels(&self) -> rodio::ChannelCount {
            std::num::NonZeroU16::new(2).unwrap()
        }
        fn sample_rate(&self) -> rodio::SampleRate {
            std::num::NonZeroU32::new(self.sample_rate).unwrap()
        }
        fn total_duration(&self) -> Option<Duration> {
            Some(Duration::from_secs_f64(
                self.remaining_frames as f64 / self.sample_rate as f64,
            ))
        }
    }

    struct BufferSource {
        samples: Vec<f32>,
        pos: usize,
        channels: u16,
        sample_rate: u32,
    }

    impl Iterator for BufferSource {
        type Item = f32;
        fn next(&mut self) -> Option<f32> {
            let value = *self.samples.get(self.pos)?;
            self.pos += 1;
            Some(value)
        }
    }

    impl Source for BufferSource {
        fn current_span_len(&self) -> Option<usize> { None }
        fn channels(&self) -> rodio::ChannelCount {
            std::num::NonZeroU16::new(self.channels).unwrap()
        }
        fn sample_rate(&self) -> rodio::SampleRate {
            std::num::NonZeroU32::new(self.sample_rate).unwrap()
        }
        fn total_duration(&self) -> Option<Duration> {
            Some(Duration::from_secs_f64(
                (self.samples.len() / self.channels as usize) as f64 / self.sample_rate as f64,
            ))
        }
    }

    struct NoiseSource {
        remaining: usize,
        frame: usize,
        ch: usize,
        l: u32,
        r: u32,
        sample_rate: u32,
    }

    impl Iterator for NoiseSource {
        type Item = f32;
        fn next(&mut self) -> Option<f32> {
            if self.remaining == 0 {
                return None;
            }
            let v = if self.ch == 0 {
                self.l = self.l.wrapping_mul(1664525).wrapping_add(1013904223);
                ((self.l >> 9) as f32 / (1u32 << 23) as f32) - 1.0
            } else {
                self.r = self.r.wrapping_mul(1664525).wrapping_add(1013904223);
                ((self.r >> 9) as f32 / (1u32 << 23) as f32) - 1.0
            } * 0.1;
            self.ch ^= 1;
            if self.ch == 0 {
                self.frame += 1;
                self.remaining -= 1;
            }
            Some(v)
        }
    }

    impl Source for NoiseSource {
        fn current_span_len(&self) -> Option<usize> { None }
        fn channels(&self) -> rodio::ChannelCount {
            std::num::NonZeroU16::new(2).unwrap()
        }
        fn sample_rate(&self) -> rodio::SampleRate {
            std::num::NonZeroU32::new(self.sample_rate).unwrap()
        }
        fn total_duration(&self) -> Option<Duration> { None }
    }

    fn load_hrir(sample_rate: u32) -> Arc<HrirSphere> {
        let bytes = crate::assets::asset_bytes("hrtf/IRC_1002_C.bin")
            .expect("embedded HRIR sphere");
        Arc::new(HrirSphere::new(std::io::Cursor::new(bytes), sample_rate).expect("HRIR sphere"))
    }

    fn hrir_48k() -> Arc<HrirSphere> {
        static SPHERE: OnceLock<Arc<HrirSphere>> = OnceLock::new();
        SPHERE.get_or_init(|| load_hrir(SR)).clone()
    }

    struct Metrics {
        rms_l: f64,
        rms_r: f64,
        side_rms: f64,
        peak: f32,
    }

    impl Metrics {
        fn comb(&self) -> f64 {
            ((self.rms_l * self.rms_l + self.rms_r * self.rms_r) * 0.5).sqrt()
        }
    }

    fn measure_response(
        sample_rate: u32,
        left_freq: f32,
        right_freq: f32,
        enabled: bool,
        angle: f64,
        hrir: &Arc<HrirSphere>,
    ) -> Metrics {
        let settle = (sample_rate as f64 * 0.30) as usize;
        let log = (sample_rate as f64 * 0.20) as usize;
        let extra = SPATIAL_BLOCK_LEN + 8;
        let input = TestTone {
            remaining_frames: settle + log + extra,
            frame: 0,
            channel: 0,
            left_freq,
            right_freq,
            amp: 0.25,
            sample_rate,
        };
        let enabled_flag = Arc::new(AtomicBool::new(enabled));
        let mut source = SpatialSource::new(
            input,
            enabled_flag,
            if enabled { Some(hrir.clone()) } else { None },
        );
        if enabled {
            source.mix = 1.0;
            source.active_started = true;
            source.angle = angle;
            source.reset_processing();
            source.angle = angle;
            source.ensure_hrtf();
        }
        let mut l = Vec::with_capacity(log);
        let mut r = Vec::with_capacity(log);
        let mut peak = 0.0f32;
        for frame in 0..(settle + log) {
            let left = source.next().expect("spatial L");
            let right = source.next().expect("spatial R");
            assert!(left.is_finite() && right.is_finite());
            if frame >= settle {
                l.push(left as f64);
                r.push(right as f64);
                peak = peak.max(left.abs()).max(right.abs());
            }
        }
        let n = l.len() as f64;
        let rms_l = (l.iter().map(|v| v * v).sum::<f64>() / n).sqrt();
        let rms_r = (r.iter().map(|v| v * v).sum::<f64>() / n).sqrt();
        let side_rms = (l
            .iter()
            .zip(&r)
            .map(|(a, b)| {
                let s = (a - b) * 0.5;
                s * s
            })
            .sum::<f64>()
            / n)
            .sqrt();
        Metrics { rms_l, rms_r, side_rms, peak }
    }

    fn db_ratio(value: f64, reference: f64) -> f64 {
        20.0 * (value / reference).log10()
    }

    #[test]
    fn spatial_hrtf_source_is_finite_wide_and_orbits() {
        let enabled = Arc::new(AtomicBool::new(true));
        let input = TestTone {
            remaining_frames: 24_000,
            frame: 0,
            channel: 0,
            left_freq: 440.0,
            right_freq: 660.0,
            amp: 0.5,
            sample_rate: SR,
        };
        let mut source = SpatialSource::new(input, enabled, Some(hrir_48k()));
        let samples: Vec<f32> = (0..24_000).map(|_| source.next().expect("spatial sample")).collect();
        assert!(samples.iter().all(|s| s.is_finite()));
        let frames: Vec<(f32, f32)> = samples.chunks_exact(2).map(|p| (p[0], p[1])).collect();
        assert!(frames.iter().any(|(l, r)| l.abs() + r.abs() > 1e-3));
        assert!(frames.iter().any(|(l, r)| (l - r).abs() > 1e-3));

        let hrir = hrir_48k();
        let freq = 2000.0f32;
        let centered = measure_response(SR, freq, freq, true, 0.0, &hrir);
        assert!(
            centered.side_rms > centered.comb() * 0.05,
            "centered spatial output lost stereo width"
        );
        let left_only = measure_response(SR, freq, 0.0, true, 0.0, &hrir);
        let right_only = measure_response(SR, 0.0, freq, true, 0.0, &hrir);
        assert!(left_only.side_rms > left_only.comb() * 0.05);
        assert!(right_only.side_rms > right_only.comb() * 0.05);
        let left_balance = left_only.rms_l - left_only.rms_r;
        let right_balance = right_only.rms_l - right_only.rms_r;
        assert!(left_balance * right_balance < 0.0, "hard-panned channels collapsed");

        let right_side = measure_response(SR, freq, freq, true, std::f64::consts::FRAC_PI_2, &hrir);
        let left_side = measure_response(SR, freq, freq, true, 3.0 * std::f64::consts::FRAC_PI_2, &hrir);
        let br = right_side.rms_r - right_side.rms_l;
        let bl = left_side.rms_r - left_side.rms_l;
        assert!(br * bl < 0.0, "orbit did not flip lateral balance");
        assert!(br.abs() > right_side.comb() * 0.02);
        assert!(bl.abs() > left_side.comb() * 0.02);
    }

    #[test]
    fn disabled_spatial_source_is_transparent_and_eq_still_works() {
        let enabled = Arc::new(AtomicBool::new(false));
        let input = TestTone {
            remaining_frames: 8_000,
            frame: 0,
            channel: 0,
            left_freq: 440.0,
            right_freq: 440.0,
            amp: 0.5,
            sample_rate: SR,
        };
        let spatial = SpatialSource::new(input, enabled, None);
        assert_eq!(spatial.current_span_len(), Some(SPATIAL_BLOCK_LEN * 2));
        let flat_gains = Arc::new(Mutex::new([0.0f64; 5]));
        let mut flat = EqSource::new(spatial, flat_gains);
        let flat_rms = (0..4_000)
            .map(|_| flat.next().unwrap() as f64)
            .map(|v| v * v)
            .sum::<f64>();
        assert!(flat_rms.is_finite() && flat_rms > 0.0);

        let enabled = Arc::new(AtomicBool::new(false));
        let input = TestTone {
            remaining_frames: 8_000,
            frame: 0,
            channel: 0,
            left_freq: 440.0,
            right_freq: 440.0,
            amp: 0.5,
            sample_rate: SR,
        };
        let spatial = SpatialSource::new(input, enabled, None);
        let boosted_gains = Arc::new(Mutex::new([0.0, 12.0, 12.0, 0.0, 0.0]));
        let mut boosted = EqSource::new(spatial, boosted_gains);
        let boosted_rms = (0..4_000)
            .map(|_| boosted.next().unwrap() as f64)
            .map(|v| v * v)
            .sum::<f64>();
        assert!(boosted_rms.is_finite() && boosted_rms > flat_rms * 1.05);

        let frames = SPATIAL_BLOCK_LEN * 4;
        let mut samples = Vec::with_capacity(frames * 2);
        let mut seed = 0x1234_5678u32;
        for _ in 0..frames {
            for _ in 0..2 {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                samples.push(((seed >> 8) as f32 / (1u32 << 24) as f32) * 2.0 - 1.0);
            }
        }
        let expected = samples.clone();
        let input = BufferSource { samples, pos: 0, channels: 2, sample_rate: SR };
        let mut spatial = SpatialSource::new(
            input,
            Arc::new(AtomicBool::new(false)),
            Some(hrir_48k()),
        );
        let output: Vec<f32> = (0..expected.len()).map(|_| spatial.next().unwrap()).collect();
        assert_eq!(output.len(), expected.len());
        for (i, (a, b)) in output.iter().zip(&expected).enumerate() {
            assert_eq!(a.to_bits(), b.to_bits(), "sample {i} changed during disabled bypass");
        }
    }

    #[test]
    fn bass_stays_centered_and_flat_across_orbit_and_sample_rates() {
        let hrir = hrir_48k();
        for &freq in &[20.0f32, 60.0, 80.0, 100.0, 150.0, 200.0] {
            let bypass = measure_response(SR, freq, freq, false, 0.0, &hrir);
            for &angle in &[0.0, std::f64::consts::FRAC_PI_2] {
                let m = measure_response(SR, freq, freq, true, angle, &hrir);
                let db = db_ratio(m.comb(), bypass.comb());
                if freq <= 80.0 {
                    assert!(db.abs() <= 1.0, "centered {freq} Hz at {angle:.2} rad: {db:+.2} dB");
                } else {
                    assert!(db > -3.0, "centered {freq} Hz at {angle:.2} rad: {db:+.2} dB");
                }
            }
        }
        for &(freq, max_side_db) in &[(40.0f32, -18.0f64), (60.0, -9.0)] {
            let bypass = measure_response(SR, freq, -freq, false, 0.0, &hrir);
            for &angle in &[0.0, std::f64::consts::FRAC_PI_2] {
                let m = measure_response(SR, freq, -freq, true, angle, &hrir);
                let side_db = db_ratio(m.side_rms, bypass.side_rms);
                assert!(
                    side_db <= max_side_db,
                    "anti-phase {freq} Hz at {angle:.2} rad: side {side_db:+.2} dB"
                );
            }
        }
        for &sample_rate in &[44_100u32, 96_000] {
            let hrir = load_hrir(sample_rate);
            for &freq in &[60.0f32, 120.0] {
                let bypass = measure_response(sample_rate, freq, freq, false, 0.0, &hrir);
                let m = measure_response(sample_rate, freq, freq, true, 0.0, &hrir);
                let db = db_ratio(m.comb(), bypass.comb());
                if freq <= 80.0 {
                    assert!(db.abs() <= 1.0, "{sample_rate} sr: {freq} Hz {db:+.2} dB");
                } else {
                    assert!(db > -3.0, "{sample_rate} sr: {freq} Hz {db:+.2} dB");
                }
            }
        }
    }

    #[test]
    fn enable_disable_fade_stays_continuous() {
        let hrir = hrir_48k();
        let win_frames = 1200; // 25 ms (exact cycles for 80/120/200 Hz at 48 kHz)
        let enable_at = SR as usize * 30 / 100; // 0.30 s
        let disable_at = SR as usize * 110 / 100; // 1.10 s
        let total = SR as usize * 170 / 100; // 1.70 s = 68 windows

        for &freq in &[80.0f32, 120.0] {
            let input = TestTone {
                remaining_frames: total,
                frame: 0,
                channel: 0,
                left_freq: freq,
                right_freq: freq,
                amp: 0.25,
                sample_rate: SR,
            };
            let flag = Arc::new(AtomicBool::new(false));
            let mut source = SpatialSource::new(input, flag.clone(), Some(hrir.clone()));
            let mut windows = Vec::with_capacity(68);
            let mut energy = 0.0f64;
            let mut n = 0usize;
            let mut peak = 0.0f32;
            let mut max_step = 0.0f32;
            let mut prev_l = 0.0f32;
            for frame in 0..total {
                if frame == enable_at {
                    flag.store(true, Ordering::Relaxed);
                }
                if frame == disable_at {
                    flag.store(false, Ordering::Relaxed);
                }
                let l = source.next().expect("L");
                let r = source.next().expect("R");
                assert!(l.is_finite() && r.is_finite());
                peak = peak.max(l.abs()).max(r.abs());
                max_step = max_step.max((l - prev_l).abs());
                prev_l = l;
                energy += (l as f64).powi(2) + (r as f64).powi(2);
                n += 2;
                if (frame + 1) % win_frames == 0 {
                    windows.push((energy / n as f64).sqrt());
                    energy = 0.0;
                    n = 0;
                }
            }
            let reference = windows[2..=10].iter().sum::<f64>() / 9.0;
            for i in 12..=59 {
                let db = db_ratio(windows[i], reference);
                assert!(
                    (-2.0..=2.5).contains(&db),
                    "{freq} Hz window {i} level {db:+.2} dB outside [-2.0, +2.5] dB"
                );
            }
            let off_after = windows[60..=67].iter().sum::<f64>() / 8.0;
            assert!(db_ratio(off_after, reference).abs() < 0.25);
            assert!(peak <= 1.0);
            let natural_step = 0.25 * TAU * freq / SR as f32;
            assert!(max_step <= natural_step * 2.0);
        }

        let input = NoiseSource {
            remaining: total,
            frame: 0,
            ch: 0,
            l: 12345,
            r: 67890,
            sample_rate: SR,
        };
        let flag = Arc::new(AtomicBool::new(false));
        let mut source = SpatialSource::new(input, flag.clone(), Some(hrir));
        let mut windows = Vec::with_capacity(68);
        let mut energy = 0.0f64;
        let mut n = 0usize;
        let mut peak = 0.0f32;
        for frame in 0..total {
            if frame == enable_at {
                flag.store(true, Ordering::Relaxed);
            }
            if frame == disable_at {
                flag.store(false, Ordering::Relaxed);
            }
            let l = source.next().expect("L");
            let r = source.next().expect("R");
            assert!(l.is_finite() && r.is_finite());
            peak = peak.max(l.abs()).max(r.abs());
            energy += (l as f64).powi(2) + (r as f64).powi(2);
            n += 2;
            if (frame + 1) % win_frames == 0 {
                windows.push((energy / n as f64).sqrt());
                energy = 0.0;
                n = 0;
            }
        }
        let reference = windows[2..=10].iter().sum::<f64>() / 9.0;
        for i in 12..=59 {
            let db = db_ratio(windows[i], reference);
            assert!(
                (-2.5..=2.0).contains(&db),
                "noise window {i} level {db:+.2} dB outside [-2.5, +2.0] dB"
            );
        }
        let off_after = windows[60..=67].iter().sum::<f64>() / 8.0;
        assert!(db_ratio(off_after, reference).abs() < 0.5);
        assert!(peak <= 1.0);
    }
}

use std::collections::VecDeque;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use rodio::{Decoder, MixerDeviceSink, Player, Source};
use rodio::source::SeekError;

use crate::model::PitchAlgorithm;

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
    SetPitch {
        algorithm: PitchAlgorithm,
        semitones: i32,
    },
}

pub struct AudioEngine {
    tx: Sender<Cmd>,
    events: Receiver<AudioEvent>,
    pos: Arc<AtomicI64>,
    seek_pending: Arc<AtomicI64>,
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
        let seek_pending = Arc::new(AtomicI64::new(-1));
        let playing = Arc::new(AtomicBool::new(false));
        let desired_generation = Arc::new(AtomicU64::new(0));
        let eq = Arc::new(Mutex::new([0.0f64; 5]));

        let thread_state = ThreadState {
            player: None,
            player_pos: None,
            player_rate: None,
            player_params: None,
            output_sample_rate: 48_000,
            output_channels: 2,
            pitch_algorithm: PitchAlgorithm::Repitch,
            pitch_semitones: 0,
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

    pub fn set_pitch(&mut self, algorithm: PitchAlgorithm, semitones: i32) {
        let _ = self.tx.send(Cmd::SetPitch {
            algorithm,
            semitones: semitones.clamp(-6, 6),
        });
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
    player_params: Option<Arc<PitchParams>>,
    output_sample_rate: u32,
    output_channels: u16,
    pitch_algorithm: PitchAlgorithm,
    pitch_semitones: i32,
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
        self.player_params = None;
        self.fade_out = None;
        self.fade_in_remaining = 0.0;
        self.fade_in_total = 0.0;
        self.pending_switch = false;
        self.pos.store(0, Ordering::Relaxed);
        self.seek_pending.store(-1, Ordering::Relaxed);
        self.set_playing(false);
        self.ended = true;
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
        let eq_src = EqSource::new(decoder, self.eq.clone());
        let ratio = semitone_ratio(self.pitch_semitones);
        let complex_active = self.pitch_algorithm == PitchAlgorithm::Complex
            && self.pitch_semitones != 0;
        let params = PitchParams::new(complex_active, ratio);
        let pitched = PitchShiftSource::new(eq_src, params.clone());
        let tracker = Arc::new(AtomicI64::new(0));
        let positioned = PositionSource::new(pitched, tracker.clone());
        let effective_rate = if self.pitch_algorithm == PitchAlgorithm::Complex {
            1.0
        } else {
            ratio
        };
        let rate = Arc::new(AtomicU32::new(effective_rate.to_bits()));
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
        self.player_params = Some(params);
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
                // Every new track starts at its normal pitch. During a
                // crossfade the outgoing player keeps its own pitch state.
                self.pitch_semitones = 0;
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
            Cmd::SetPitch { algorithm, semitones } => {
                let semitones = semitones.clamp(-6, 6);
                self.pitch_algorithm = algorithm;
                self.pitch_semitones = semitones;
                // While a crossfade is still loading, the current player is
                // the outgoing track and must keep its pitch. The incoming
                // player picks up the new state when it is created.
                if !self.pending_switch {
                    let ratio = semitone_ratio(semitones);
                    let complex_active =
                        algorithm == PitchAlgorithm::Complex && semitones != 0;
                    if let Some(params) = &self.player_params {
                        params.set(complex_active, ratio);
                    }
                    if let Some(player_rate) = &self.player_rate {
                        let effective_rate = if algorithm == PitchAlgorithm::Complex {
                            1.0
                        } else {
                            ratio
                        };
                        player_rate.store(effective_rate.to_bits(), Ordering::Relaxed);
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


fn semitone_ratio(semitones: i32) -> f32 {
    2.0_f32.powf(semitones.clamp(-6, 6) as f32 / 12.0)
}

// ---------------------------------------------------------------------------
// Complex pitch shifting
//
// A multi-resolution streaming STFT phase vocoder (time-stretch) followed by
// a cubic resampler (pitch shift). Low frequencies use a long window for bass
// detail and polyphony; highs use a short window to keep transients crisp.
// Both bands share stereo phase rotations, use identity phase locking and
// transient resets, and keep the track duration unchanged.
// ---------------------------------------------------------------------------

struct PitchParams {
    active: AtomicBool,
    ratio_bits: AtomicU32,
}

impl PitchParams {
    fn new(active: bool, ratio: f32) -> Arc<Self> {
        Arc::new(Self {
            active: AtomicBool::new(active),
            ratio_bits: AtomicU32::new(ratio.to_bits()),
        })
    }
    fn set(&self, active: bool, ratio: f32) {
        self.ratio_bits.store(ratio.to_bits(), Ordering::Relaxed);
        self.active.store(active, Ordering::Release);
    }
    fn active(&self) -> bool {
        self.active.load(Ordering::Acquire)
    }
    fn ratio(&self) -> f32 {
        f32::from_bits(self.ratio_bits.load(Ordering::Relaxed))
    }
}

struct FftPlan {
    n: usize,
    rev: Vec<usize>,
    cos: Vec<f64>,
    sin: Vec<f64>,
}

impl FftPlan {
    fn new(n: usize) -> Self {
        let bits = n.trailing_zeros();
        let mut rev = vec![0usize; n];
        for i in 1..n {
            rev[i] = (rev[i >> 1] >> 1) | ((i & 1) << (bits - 1));
        }
        let half = n / 2;
        let mut cos = Vec::with_capacity(half);
        let mut sin = Vec::with_capacity(half);
        for k in 0..half {
            let angle = std::f64::consts::TAU * k as f64 / n as f64;
            cos.push(angle.cos());
            sin.push(-angle.sin());
        }
        Self { n, rev, cos, sin }
    }

    fn run(&self, re: &mut [f64], im: &mut [f64], inverse: bool) {
        let n = self.n;
        for i in 0..n {
            let j = self.rev[i];
            if i < j {
                re.swap(i, j);
                im.swap(i, j);
            }
        }
        let mut len = 2usize;
        while len <= n {
            let half = len / 2;
            let step = n / len;
            for start in (0..n).step_by(len) {
                for k in 0..half {
                    let idx = k * step;
                    let wr = self.cos[idx];
                    let wi = if inverse { -self.sin[idx] } else { self.sin[idx] };
                    let i0 = start + k;
                    let i1 = i0 + half;
                    let tr = re[i1] * wr - im[i1] * wi;
                    let ti = re[i1] * wi + im[i1] * wr;
                    re[i1] = re[i0] - tr;
                    im[i1] = im[i0] - ti;
                    re[i0] += tr;
                    im[i0] += ti;
                }
            }
            len <<= 1;
        }
        if inverse {
            let scale = 1.0 / n as f64;
            for i in 0..n {
                re[i] *= scale;
                im[i] *= scale;
            }
        }
    }
}

fn wrap_phase(x: f64) -> f64 {
    let tau = std::f64::consts::TAU;
    let mut y = (x + std::f64::consts::PI) % tau;
    if y < 0.0 {
        y += tau;
    }
    y - std::f64::consts::PI
}

struct RingHistory {
    data: Vec<f32>,
    cap_frames: usize,
    channels: usize,
}

impl RingHistory {
    fn new(channels: usize, cap_frames: usize) -> Self {
        Self {
            data: vec![0.0; channels * cap_frames.max(1)],
            cap_frames: cap_frames.max(1),
            channels,
        }
    }
    fn write(&mut self, frame: u64, samples: &[f32]) {
        let base = (frame as usize % self.cap_frames) * self.channels;
        for ch in 0..self.channels {
            self.data[base + ch] = samples[ch];
        }
    }
    fn read(&self, frame: u64, out: &mut [f32]) {
        let base = (frame as usize % self.cap_frames) * self.channels;
        for ch in 0..self.channels {
            out[ch] = self.data[base + ch];
        }
    }
}

const PITCH_MIN_RATIO: f64 = 0.5;
const PITCH_MAX_RATIO: f64 = 2.0;

struct RawStore {
    ring: RingHistory,
    written: u64,
    eof: bool,
    total_input: u64,
}

impl RawStore {
    fn new(channels: usize, cap_frames: usize) -> Self {
        Self {
            ring: RingHistory::new(channels, cap_frames),
            written: 0,
            eof: false,
            total_input: 0,
        }
    }

    fn ensure<I: Source>(
        &mut self,
        needed: u64,
        input: &mut I,
        channels: usize,
        scratch: &mut [f32],
    ) {
        while self.written < needed && !self.eof {
            if read_input_frame(input, channels, scratch) {
                let idx = self.written;
                self.ring.write(idx, scratch);
                self.written += 1;
            } else {
                self.eof = true;
                self.total_input = self.written;
            }
        }
    }

    fn sample(&self, frame: i64, ch: usize) -> f64 {
        if frame < 0 {
            return 0.0;
        }
        let idx = frame as u64;
        if idx >= self.written || self.written - idx > self.ring.cap_frames as u64 {
            return 0.0;
        }
        let base = (idx as usize % self.ring.cap_frames) * self.ring.channels;
        self.ring.data[base + ch] as f64
    }
}

#[derive(Clone, Copy)]
enum BandKind {
    Low,
    High,
}

const CROSSOVER_LOW_HZ: f64 = 240.0;
const CROSSOVER_HIGH_HZ: f64 = 420.0;

struct BandProcessor {
    n: usize,
    hop: usize,
    half: i64,
    channels: usize,
    window: Vec<f64>,
    fft: FftPlan,
    gain: Vec<f64>,
    re: Vec<f64>,
    im: Vec<f64>,
    ref_re: Vec<f64>,
    ref_im: Vec<f64>,
    mag: Vec<Vec<f64>>,
    phase: Vec<Vec<f64>>,
    mag_sum: Vec<f64>,
    prev_mag_sum: Vec<f64>,
    peaks: Vec<usize>,
    peak_for_bin: Vec<usize>,
    ref_phase: Vec<f64>,
    prev_ref_phase: Vec<f64>,
    master_synth: Vec<f64>,
    rot: Vec<f64>,
    flux_avg: f64,
    phases_init: bool,
    transient_cooldown: u32,
    out_acc: Vec<Vec<f64>>,
    win_acc: Vec<f64>,
    syn_accum: f64,
    prev_syn_center: i64,
    last_syn_center: u64,
    has_frame: bool,
    finalized_upto: u64,
    fifo: VecDeque<f32>,
    fifo_start: u64,
    stretched_eof: bool,
    frames_processed: u64,
}

impl BandProcessor {
    fn new(channels: usize, sample_rate: f64, n: usize, kind: BandKind) -> Self {
        let n = n.max(256);
        let hop = n / 4;
        let half = (n / 2) as i64;
        let bins = n / 2 + 1;
        let window: Vec<f64> = (0..n)
            .map(|i| {
                let offset = i as f64 - (n / 2) as f64;
                0.5 + 0.5 * (std::f64::consts::TAU * offset / n as f64).cos()
            })
            .collect();
        let gain: Vec<f64> = (0..bins)
            .map(|k| {
                let freq = k as f64 * sample_rate / n as f64;
                let t = ((freq - CROSSOVER_LOW_HZ)
                    / (CROSSOVER_HIGH_HZ - CROSSOVER_LOW_HZ))
                    .clamp(0.0, 1.0);
                let low = 0.5 * (1.0 + (std::f64::consts::PI * t).cos());
                match kind {
                    BandKind::Low => low,
                    BandKind::High => 1.0 - low,
                }
            })
            .collect();
        Self {
            n,
            hop,
            half,
            channels,
            window,
            fft: FftPlan::new(n),
            gain,
            re: vec![0.0; n],
            im: vec![0.0; n],
            ref_re: vec![0.0; bins],
            ref_im: vec![0.0; bins],
            mag: vec![vec![0.0; bins]; channels],
            phase: vec![vec![0.0; bins]; channels],
            mag_sum: vec![0.0; bins],
            prev_mag_sum: vec![0.0; bins],
            peaks: Vec::with_capacity(128),
            peak_for_bin: vec![usize::MAX; bins],
            ref_phase: vec![0.0; bins],
            prev_ref_phase: vec![0.0; bins],
            master_synth: vec![0.0; bins],
            rot: vec![0.0; bins],
            flux_avg: 0.0,
            phases_init: false,
            transient_cooldown: 0,
            out_acc: vec![vec![0.0; n]; channels],
            win_acc: vec![0.0; n],
            syn_accum: 0.0,
            prev_syn_center: 0,
            last_syn_center: 0,
            has_frame: false,
            finalized_upto: 0,
            fifo: VecDeque::new(),
            fifo_start: 0,
            stretched_eof: false,
            frames_processed: 0,
        }
    }

    fn process_frame(&mut self, raw: &RawStore, cur_ratio: f64) -> bool {
        let n = self.n;
        let hop = self.hop;
        let half = self.half;
        let bins = n / 2 + 1;
        let center = self.frames_processed.saturating_mul(hop as u64) as i64;
        if raw.eof
            && (raw.total_input == 0
                || center - half >= raw.total_input as i64)
        {
            return false;
        }
        let syn_center = self.syn_accum.round() as i64;
        let hop_synth = (syn_center - self.prev_syn_center).max(0) as f64;

        self.ref_re.fill(0.0);
        self.ref_im.fill(0.0);
        for c in 0..self.channels {
            for i in 0..n {
                let global = center - half + i as i64;
                self.re[i] = raw.sample(global, c) * self.window[i];
                self.im[i] = 0.0;
            }
            self.fft.run(&mut self.re, &mut self.im, false);
            for k in 0..bins {
                let r = self.re[k];
                let im = self.im[k];
                self.mag[c][k] = r.hypot(im);
                self.phase[c][k] = im.atan2(r);
                self.ref_re[k] += r;
                self.ref_im[k] += im;
            }
        }

        for k in 0..bins {
            let mut sum = 0.0;
            for c in 0..self.channels {
                let m = self.mag[c][k];
                sum += m * m;
            }
            self.mag_sum[k] = sum.sqrt();
        }
        let mut energy = 0.0;
        let mut flux = 0.0;
        for k in 0..bins {
            let m = self.mag_sum[k];
            energy += m;
            flux += (m - self.prev_mag_sum[k]).max(0.0);
        }
        let transient = self.phases_init
            && self.transient_cooldown == 0
            && flux > self.flux_avg * 2.5
            && flux > energy * 0.12;
        if transient {
            self.transient_cooldown = 3;
        } else if self.transient_cooldown > 0 {
            self.transient_cooldown -= 1;
        }
        if !self.phases_init {
            self.flux_avg = flux;
        } else {
            self.flux_avg = self.flux_avg * 0.9 + flux * 0.1;
        }

        self.peaks.clear();
        let mut max_mag = 0.0_f64;
        for &m in &self.mag_sum {
            if m > max_mag {
                max_mag = m;
            }
        }
        if max_mag > 1.0e-9 {
            let threshold = max_mag * 1.0e-3;
            for k in 1..bins.saturating_sub(1) {
                let m = self.mag_sum[k];
                if m > threshold && m > self.mag_sum[k - 1] && m >= self.mag_sum[k + 1] {
                    self.peaks.push(k);
                }
            }
        }
        if self.peaks.is_empty() {
            self.peak_for_bin.fill(usize::MAX);
        } else {
            let mut pi = 0usize;
            let plen = self.peaks.len();
            for k in 0..bins {
                while pi + 1 < plen && k > (self.peaks[pi] + self.peaks[pi + 1]) / 2 {
                    pi += 1;
                }
                self.peak_for_bin[k] = self.peaks[pi];
            }
        }

        // One shared reference phase per bin keeps the phase relationship
        // between channels intact: every channel gets the same phase rotation,
        // so stereo content (especially centred bass) does not drift sideways.
        for k in 0..bins {
            let rm = self.ref_re[k].hypot(self.ref_im[k]);
            let mut sum_mags = 0.0;
            let mut max_c = 0usize;
            let mut max_mag = -1.0_f64;
            for c in 0..self.channels {
                let m = self.mag[c][k];
                sum_mags += m;
                if m > max_mag {
                    max_mag = m;
                    max_c = c;
                }
            }
            self.ref_phase[k] = if rm > sum_mags * 0.05 {
                self.ref_im[k].atan2(self.ref_re[k])
            } else {
                self.phase[max_c][k]
            };
        }

        self.rot.fill(0.0);
        if transient || !self.phases_init || self.peaks.is_empty() {
            self.master_synth.copy_from_slice(&self.ref_phase);
        } else {
            for pi in 0..self.peaks.len() {
                let p = self.peaks[pi];
                let expected_freq = std::f64::consts::TAU * p as f64 / n as f64;
                let expected = expected_freq * hop as f64;
                let delta = wrap_phase(
                    self.ref_phase[p] - self.prev_ref_phase[p] - expected,
                );
                let inst = expected_freq + delta / hop as f64;
                self.master_synth[p] =
                    wrap_phase(self.master_synth[p] + inst * hop_synth);
            }
            for k in 0..bins {
                let p = self.peak_for_bin[k];
                if p != usize::MAX {
                    self.rot[k] =
                        wrap_phase(self.master_synth[p] - self.ref_phase[p]);
                }
            }
            for k in 0..bins {
                self.master_synth[k] = wrap_phase(self.ref_phase[k] + self.rot[k]);
            }
        }

        for c in 0..self.channels {
            for k in 0..bins {
                let m = self.mag[c][k] * self.gain[k];
                let ph = self.phase[c][k] + self.rot[k];
                self.re[k] = m * ph.cos();
                self.im[k] = m * ph.sin();
            }
            self.im[0] = 0.0;
            self.im[n / 2] = 0.0;
            for k in 1..(n / 2) {
                let dst = n - k;
                self.re[dst] = self.re[k];
                self.im[dst] = -self.im[k];
            }
            self.fft.run(&mut self.re, &mut self.im, true);
            for i in 0..n {
                let pos = syn_center - half + i as i64;
                if pos < 0 {
                    continue;
                }
                let idx = ((pos as u64) as usize) & (n - 1);
                self.out_acc[c][idx] += self.re[i] * self.window[i];
            }
        }
        for i in 0..n {
            let pos = syn_center - half + i as i64;
            if pos < 0 {
                continue;
            }
            let idx = ((pos as u64) as usize) & (n - 1);
            let w = self.window[i];
            self.win_acc[idx] += w * w;
        }

        self.prev_mag_sum.copy_from_slice(&self.mag_sum);
        self.prev_ref_phase.copy_from_slice(&self.ref_phase);
        self.phases_init = true;

        let next_accum = self.syn_accum + cur_ratio * hop as f64;
        let next_center = next_accum.round() as i64;
        let boundary = next_center - half;
        if boundary > 0 {
            self.finalize_until(boundary as u64);
        }
        self.prev_syn_center = syn_center;
        self.last_syn_center = syn_center.max(0) as u64;
        self.has_frame = true;
        self.syn_accum = next_accum;
        self.frames_processed += 1;
        true
    }

    fn finalize_until(&mut self, pos: u64) {
        let n = self.n;
        while self.finalized_upto < pos {
            let idx = (self.finalized_upto as usize) & (n - 1);
            let denom = self.win_acc[idx];
            for c in 0..self.channels {
                let v = if denom > 1.0e-9 {
                    (self.out_acc[c][idx] / denom) as f32
                } else {
                    0.0
                };
                self.fifo.push_back(v);
                self.out_acc[c][idx] = 0.0;
            }
            self.win_acc[idx] = 0.0;
            self.finalized_upto += 1;
        }
    }

    fn finish_stretch(&mut self) {
        if self.stretched_eof {
            return;
        }
        if self.has_frame {
            let end = self.last_syn_center + (self.n / 2) as u64;
            self.finalize_until(end);
        }
        self.stretched_eof = true;
    }

    fn discard_before(&mut self, keep_from: u64) {
        while self.fifo_start < keep_from && self.fifo_start < self.finalized_upto {
            for _ in 0..self.channels {
                self.fifo.pop_front();
            }
            self.fifo_start += 1;
        }
    }

    fn sample(&self, idx: i64, ch: usize) -> f64 {
        if idx < 0 {
            return 0.0;
        }
        let idx = idx as u64;
        if idx < self.fifo_start || idx >= self.finalized_upto {
            return 0.0;
        }
        let rel = (idx - self.fifo_start) as usize;
        self.fifo
            .get(rel * self.channels + ch)
            .copied()
            .unwrap_or(0.0) as f64
    }
}

struct ComplexEngine {
    channels: usize,
    raw: RawStore,
    scratch: Vec<f32>,
    low: BandProcessor,
    high: BandProcessor,
    rpos: f64,
    cur_ratio: f64,
    ratio_alpha: f64,
    emitted_frames: u64,
    finished: bool,
}

impl ComplexEngine {
    fn new(channels: usize, sample_rate: f64, ratio: f64) -> Self {
        let sample_rate = sample_rate.max(1.0);
        let ratio = ratio.clamp(PITCH_MIN_RATIO, PITCH_MAX_RATIO);
        // Low band: long window for frequency resolution around bass notes and
        // chords. High band: short window to keep drums/transients crisp.
        let low_exp = (sample_rate * 0.17).log2().round().clamp(11.0, 14.0) as u32;
        let high_exp = (sample_rate * 0.04).log2().round().clamp(10.0, 12.0) as u32;
        let low_n = 1usize << low_exp;
        let high_n = (1usize << high_exp).min(low_n / 2);
        Self {
            channels,
            raw: RawStore::new(channels, low_n * 4),
            scratch: vec![0.0; channels],
            low: BandProcessor::new(channels, sample_rate, low_n, BandKind::Low),
            high: BandProcessor::new(channels, sample_rate, high_n, BandKind::High),
            rpos: 0.0,
            cur_ratio: ratio,
            ratio_alpha: 1.0 - (-1.0 / (sample_rate * 0.015)).exp(),
            emitted_frames: 0,
            finished: false,
        }
    }

    fn process_band_frame<I: Source>(&mut self, low_band: bool, input: &mut I) -> bool {
        let (n, hop, frames) = if low_band {
            (self.low.n, self.low.hop, self.low.frames_processed)
        } else {
            (self.high.n, self.high.hop, self.high.frames_processed)
        };
        let half = (n / 2) as i64;
        let center = frames.saturating_mul(hop as u64) as i64;
        let needed = (center + half).max(0) as u64;
        self.raw
            .ensure(needed, input, self.channels, &mut self.scratch);
        if self.raw.eof
            && (self.raw.total_input == 0
                || center - half >= self.raw.total_input as i64)
        {
            return false;
        }
        if low_band {
            self.low.process_frame(&self.raw, self.cur_ratio)
        } else {
            self.high.process_frame(&self.raw, self.cur_ratio)
        }
    }

    fn ensure_stretched<I: Source>(&mut self, low_band: bool, needed: u64, input: &mut I) {
        loop {
            let (finalized, eof) = if low_band {
                (self.low.finalized_upto, self.low.stretched_eof)
            } else {
                (self.high.finalized_upto, self.high.stretched_eof)
            };
            if finalized > needed || eof {
                break;
            }
            if !self.process_band_frame(low_band, input) {
                if low_band {
                    self.low.finish_stretch();
                } else {
                    self.high.finish_stretch();
                }
            }
        }
    }

    fn next_frame<I: Source>(
        &mut self,
        input: &mut I,
        params: &PitchParams,
        out: &mut [f32],
    ) -> bool {
        if self.finished {
            return false;
        }
        let target = (params.ratio() as f64).clamp(PITCH_MIN_RATIO, PITCH_MAX_RATIO);
        if target.is_finite() {
            self.cur_ratio += (target - self.cur_ratio) * self.ratio_alpha;
            if (target - self.cur_ratio).abs() < 1.0e-6 {
                self.cur_ratio = target;
            }
        }
        if !self.cur_ratio.is_finite() || self.cur_ratio <= 0.0 {
            self.cur_ratio = 1.0;
        }
        let p = self.rpos.floor() as i64;
        let frac = self.rpos - p as f64;
        let need = if p < 0 { 0 } else { (p + 2) as u64 };
        self.ensure_stretched(true, need, input);
        self.ensure_stretched(false, need, input);
        if self.raw.eof && self.emitted_frames >= self.raw.total_input {
            self.finished = true;
            return false;
        }
        if p >= 1 {
            let keep_from = (p - 1) as u64;
            self.low.discard_before(keep_from);
            self.high.discard_before(keep_from);
        }
        for c in 0..self.channels {
            let y1 = self.low.sample(p, c) + self.high.sample(p, c);
            let y0 = if p <= 0 {
                y1
            } else {
                self.low.sample(p - 1, c) + self.high.sample(p - 1, c)
            };
            let y2 = self.low.sample(p + 1, c) + self.high.sample(p + 1, c);
            let y3 = self.low.sample(p + 2, c) + self.high.sample(p + 2, c);
            let a0 = -0.5 * y0 + 1.5 * y1 - 1.5 * y2 + 0.5 * y3;
            let a1 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
            let a2 = -0.5 * y0 + 0.5 * y2;
            let a3 = y1;
            out[c] = (((a0 * frac + a1) * frac + a2) * frac + a3) as f32;
        }
        self.rpos += self.cur_ratio;
        self.emitted_frames += 1;
        true
    }

    fn into_drain(self) -> (RingHistory, u64, u64) {
        let written = self.raw.written;
        let oldest_needed = written.saturating_sub(self.raw.ring.cap_frames as u64);
        debug_assert!(
            self.emitted_frames >= oldest_needed,
            "pitch history overrun: emitted {} raw {}",
            self.emitted_frames,
            written
        );
        (
            self.raw.ring,
            self.emitted_frames.max(oldest_needed),
            written,
        )
    }
}

enum PitchState {
    Bypass,
    Active(ComplexEngine),
    Draining {
        history: RingHistory,
        next_frame: u64,
        end_frame: u64,
    },
}

struct PitchShiftSource<I: Source> {
    input: I,
    channels: usize,
    sample_rate: u32,
    params: Arc<PitchParams>,
    state: PitchState,
    out_frame: Vec<f32>,
    out_ch: usize,
    ended: bool,
}

impl<I: Source> PitchShiftSource<I> {
    fn new(input: I, params: Arc<PitchParams>) -> Self {
        let channels = (input.channels().get() as usize).max(1);
        let sample_rate = input.sample_rate().get().max(1);
        Self {
            input,
            channels,
            sample_rate,
            params,
            state: PitchState::Bypass,
            out_frame: vec![0.0; channels],
            out_ch: 0,
            ended: false,
        }
    }

    fn fill_frame(&mut self) -> bool {
        if self.ended {
            return false;
        }
        loop {
            match std::mem::replace(&mut self.state, PitchState::Bypass) {
                PitchState::Active(mut engine) => {
                    if !self.params.active() {
                        let (history, next_frame, end_frame) = engine.into_drain();
                        if next_frame < end_frame {
                            self.state = PitchState::Draining {
                                history,
                                next_frame,
                                end_frame,
                            };
                        }
                        continue;
                    }
                    if engine.next_frame(&mut self.input, &self.params, &mut self.out_frame) {
                        self.state = PitchState::Active(engine);
                        return true;
                    }
                    self.ended = true;
                    return false;
                }
                PitchState::Draining {
                    history,
                    next_frame,
                    end_frame,
                } => {
                    if next_frame >= end_frame {
                        continue;
                    }
                    history.read(next_frame, &mut self.out_frame);
                    self.state = PitchState::Draining {
                        history,
                        next_frame: next_frame + 1,
                        end_frame,
                    };
                    return true;
                }
                PitchState::Bypass => {
                    if self.params.active() {
                        let engine = ComplexEngine::new(
                            self.channels,
                            self.sample_rate as f64,
                            self.params.ratio() as f64,
                        );
                        self.state = PitchState::Active(engine);
                        continue;
                    }
                    if read_input_frame(&mut self.input, self.channels, &mut self.out_frame) {
                        return true;
                    }
                    self.ended = true;
                    return false;
                }
            }
        }
    }
}

impl<I: Source> Iterator for PitchShiftSource<I> {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.out_ch == 0 && !self.fill_frame() {
            return None;
        }
        let sample = self.out_frame[self.out_ch];
        self.out_ch += 1;
        if self.out_ch >= self.channels {
            self.out_ch = 0;
        }
        Some(sample)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        (0, None)
    }
}

impl<I: Source> Source for PitchShiftSource<I> {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> rodio::ChannelCount {
        std::num::NonZeroU16::new(self.channels as u16).expect("valid channel count")
    }
    fn sample_rate(&self) -> rodio::SampleRate {
        std::num::NonZeroU32::new(self.sample_rate).expect("valid sample rate")
    }
    fn total_duration(&self) -> Option<Duration> {
        self.input.total_duration()
    }
    fn try_seek(&mut self, pos: Duration) -> Result<(), SeekError> {
        let result = self.input.try_seek(pos);
        if result.is_ok() {
            self.state = PitchState::Bypass;
            self.out_frame.fill(0.0);
            self.out_ch = 0;
            self.ended = false;
        }
        result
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

    struct VecSource {
        data: Vec<f32>,
        index: usize,
        rate: u32,
    }

    impl Iterator for VecSource {
        type Item = f32;
        fn next(&mut self) -> Option<f32> {
            let x = self.data.get(self.index).copied();
            if x.is_some() {
                self.index += 1;
            }
            x
        }
    }

    impl Source for VecSource {
        fn current_span_len(&self) -> Option<usize> { None }
        fn channels(&self) -> rodio::ChannelCount { NonZeroU16::new(2).unwrap() }
        fn sample_rate(&self) -> rodio::SampleRate { NonZeroU32::new(self.rate).unwrap() }
        fn total_duration(&self) -> Option<Duration> { None }
    }

    fn tone_amplitude(
        samples: &[f32],
        channels: usize,
        rate: u32,
        freq: f64,
        skip_s: f64,
        len_s: f64,
    ) -> f64 {
        let frames = samples.len() / channels;
        let skip = ((skip_s * rate as f64) as usize).min(frames);
        let count = ((len_s * rate as f64) as usize).min(frames - skip);
        let w = TAU_F64 * freq / rate as f64;
        let mut re = 0.0_f64;
        let mut im = 0.0_f64;
        let mut window_sum = 0.0_f64;
        for i in 0..count {
            let win = 0.5 - 0.5 * (TAU_F64 * i as f64 / count as f64).cos();
            let x = samples[(skip + i) * channels] as f64 * win;
            re += x * (w * i as f64).cos();
            im += x * (w * i as f64).sin();
            window_sum += win;
        }
        re.hypot(im) * 2.0 / window_sum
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

    fn zero_cross_freq(samples: &[f32], channels: usize, rate: u32, skip_s: f64, len_s: f64) -> f64 {
        let frames = samples.len() / channels;
        let skip = ((skip_s * rate as f64) as usize).min(frames);
        let count = ((len_s * rate as f64) as usize).min(frames - skip);
        let mut crossings = 0usize;
        let mut prev = 0.0_f32;
        for i in skip..skip + count {
            let s = samples[i * channels];
            if prev <= 0.0 && s > 0.0 {
                crossings += 1;
            }
            prev = s;
        }
        crossings as f64 / (count as f64 / rate as f64)
    }

    #[test]
    fn complex_pitch_shift_preserves_duration_and_shifts_pitch() {
        let frames = 22_050u64; // 0.5 s
        for semitones in [6.0_f64, -6.0] {
            let input = SpanSine {
                rate: 44_100,
                frame: 0,
                total_frames: frames,
                span_samples: 2304,
                ch: 0,
            };
            let params = PitchParams::new(true, 2.0_f32.powf(semitones as f32 / 12.0));
            let output: Vec<f32> = PitchShiftSource::new(input, params).collect();
            assert_eq!(
                output.len() as u64,
                frames * 2,
                "complex mode must not change duration"
            );
            assert!(output.iter().all(|s| s.is_finite()));
            let peak = output.iter().fold(0.0_f32, |a, &s| a.max(s.abs()));
            assert!(peak > 0.08 && peak < 1.2, "unexpected output level: {peak}");
            let freq = zero_cross_freq(&output, 2, 44_100, 0.10, 0.30);
            let expected = 440.0 * 2.0_f64.powf(semitones / 12.0);
            assert!(
                (freq - expected).abs() / expected < 0.02,
                "expected ~{expected:.1} Hz, got {freq:.1} Hz"
            );
        }
    }

    #[test]
    fn pitch_source_bypass_is_transparent_and_mode_switch_keeps_duration() {
        let input = SpanSine {
            rate: 44_100,
            frame: 0,
            total_frames: 22_050,
            span_samples: 2304,
            ch: 0,
        };
        let params = PitchParams::new(false, 1.0);
        let bypass = PitchShiftSource::new(input, params);
        let samples: Vec<f32> = bypass.collect();
        assert_eq!(samples.len(), 22_050 * 2);

        let frames = 22_050u64;
        let params = PitchParams::new(true, 2.0_f32.powf(6.0 / 12.0));
        let mut source = PitchShiftSource::new(
            SpanSine {
                rate: 44_100,
                frame: 0,
                total_frames: frames,
                span_samples: 2304,
                ch: 0,
            },
            params.clone(),
        );
        let mut switched = Vec::new();
        for _ in 0..8_820 {
            switched.push(source.next().expect("complex output"));
        }
        params.set(false, 1.0);
        switched.extend(source.by_ref());
        assert_eq!(switched.len() as u64, frames * 2, "switching algorithms dropped audio");
        assert!(switched.iter().all(|s| s.is_finite()));
    }

    fn render_tones(tones: &[(f64, f64)], rate: u32, frames: u64) -> Vec<f32> {
        let mut input = Vec::with_capacity((frames * 2) as usize);
        for i in 0..frames {
            let t = i as f64 / rate as f64;
            let s: f64 = tones
                .iter()
                .map(|(freq, amp)| amp * (t * freq * TAU_F64).sin())
                .sum();
            input.push(s as f32);
            input.push(s as f32);
        }
        input
    }

    #[test]
    fn complex_pitch_shift_keeps_bass() {
        let rate = 44_100u32;
        let frames = 22_050u64; // 0.5 s
        for (freq, semitones) in [(41.2_f64, 3.0_f64), (41.2, -6.0), (55.0, -3.0), (55.0, 6.0)] {
            let input = render_tones(&[(freq, 0.25), (freq * 2.0, 0.125)], rate, frames);
            let params = PitchParams::new(true, 2.0_f32.powf(semitones as f32 / 12.0));
            let output: Vec<f32> = PitchShiftSource::new(
                VecSource { data: input.clone(), index: 0, rate },
                params,
            )
            .collect();
            assert_eq!(output.len(), input.len(), "bass shift changed duration");
            let expected = freq * 2.0_f64.powf(semitones / 12.0);
            let before = tone_amplitude(&input, 2, rate, freq, 0.10, 0.30);
            let after = tone_amplitude(&output, 2, rate, expected, 0.10, 0.30);
            let ratio = after / before;
            assert!(
                (0.85..=1.15).contains(&ratio),
                "bass fundamental {freq} Hz at {semitones:+.0} st dropped to {ratio:.2}x (expected {expected:.1} Hz)"
            );
        }

        // Overlapping low notes (bass + kick / low chord) must not cancel out.
        let chord = [41.2_f64, 55.0, 82.4, 440.0];
        for semitones in [3.0_f64, -6.0] {
            let tones: Vec<(f64, f64)> = chord.iter().map(|&f| (f, 0.12)).collect();
            let input = render_tones(&tones, rate, frames);
            let params = PitchParams::new(true, 2.0_f32.powf(semitones as f32 / 12.0));
            let output: Vec<f32> = PitchShiftSource::new(
                VecSource { data: input.clone(), index: 0, rate },
                params,
            )
            .collect();
            for freq in chord {
                let expected = freq * 2.0_f64.powf(semitones / 12.0);
                let before = tone_amplitude(&input, 2, rate, freq, 0.10, 0.30);
                let after = tone_amplitude(&output, 2, rate, expected, 0.10, 0.30);
                let ratio = after / before;
                assert!(
                    ratio >= 0.65,
                    "chord tone {freq} Hz at {semitones:+.0} st dropped to {ratio:.2}x"
                );
            }
        }
    }

    fn tone_phasor(samples: &[f32], channels: usize, rate: u32, freq: f64, ch: usize, skip_s: f64, len_s: f64) -> (f64, f64) {
        let frames = samples.len() / channels;
        let skip = ((skip_s * rate as f64) as usize).min(frames);
        let count = ((len_s * rate as f64) as usize).min(frames - skip);
        let w = TAU_F64 * freq / rate as f64;
        let (mut re, mut im) = (0.0_f64, 0.0_f64);
        let mut window_sum = 0.0_f64;
        for i in 0..count {
            let win = 0.5 - 0.5 * (TAU_F64 * i as f64 / count as f64).cos();
            let x = samples[(skip + i) * channels + ch] as f64 * win;
            re += x * (w * i as f64).cos();
            im += x * (w * i as f64).sin();
            window_sum += win;
        }
        (re.hypot(im) * 2.0 / window_sum, im.atan2(re))
    }

    #[test]
    fn complex_pitch_shift_preserves_stereo_image() {
        let rate = 44_100u32;
        let frames = 22_050u64;

        // Mono content must stay bit-for-bit centred instead of leaking to side.
        let mono = render_tones(&[(55.0, 0.25), (300.0, 0.12), (440.0, 0.12)], rate, frames);
        let params = PitchParams::new(true, 2.0_f32.powf(-3.0 / 12.0));
        let output: Vec<f32> = PitchShiftSource::new(
            VecSource { data: mono, index: 0, rate },
            params,
        )
        .collect();
        let max_diff = (0..frames as usize)
            .map(|i| (output[i * 2] - output[i * 2 + 1]).abs())
            .fold(0.0_f32, f32::max);
        assert!(max_diff < 1.0e-5, "mono content leaked into the side channel: {max_diff}");

        // Stereo level and phase relationships survive the crossover bands.
        for freq in [55.0_f64, 300.0, 440.0] {
            let mut input = Vec::with_capacity((frames * 2) as usize);
            for i in 0..frames {
                let t = i as f64 / rate as f64;
                let l = 0.25 * (t * freq * TAU_F64).sin();
                let r = 0.20 * (t * freq * TAU_F64 + 0.7).sin();
                input.push(l as f32);
                input.push(r as f32);
            }
            let params = PitchParams::new(true, 2.0_f32.powf(6.0 / 12.0));
            let output: Vec<f32> = PitchShiftSource::new(
                VecSource { data: input.clone(), index: 0, rate },
                params,
            )
            .collect();
            let expected = freq * 2.0_f64.powf(6.0 / 12.0);
            let (in_l, in_pl) = tone_phasor(&input, 2, rate, freq, 0, 0.10, 0.30);
            let (in_r, in_pr) = tone_phasor(&input, 2, rate, freq, 1, 0.10, 0.30);
            let (out_l, out_pl) = tone_phasor(&output, 2, rate, expected, 0, 0.10, 0.30);
            let (out_r, out_pr) = tone_phasor(&output, 2, rate, expected, 1, 0.10, 0.30);
            let l_ratio = out_l / in_l;
            let r_ratio = out_r / in_r;
            assert!(
                (0.85..=1.15).contains(&l_ratio) && (0.85..=1.15).contains(&r_ratio),
                "tone {freq} Hz level changed: L {l_ratio:.2}x R {r_ratio:.2}x"
            );
            let dphi_in = in_pr - in_pl;
            let dphi_out = out_pr - out_pl;
            let diff = (dphi_out - dphi_in + std::f64::consts::PI)
                .rem_euclid(TAU_F64)
                - std::f64::consts::PI;
            assert!(
                diff.abs() < 0.08,
                "tone {freq} Hz stereo phase drifted by {diff:.3} rad"
            );
        }
    }

    const TAU_F64: f64 = std::f64::consts::TAU;
}

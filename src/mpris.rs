//! Native Linux MPRIS2 D-Bus service (org.mpris.MediaPlayer2.aurora).
//! Other platforms keep the same API with a no-op server stub.

use std::path::Path;
use crate::model::cover_file_name;

#[derive(Clone, Debug)]
pub enum MprisAction {
    Play,
    Pause,
    PlayPause,
    Next,
    Previous,
    Stop,
    Seek(i64),
    SetPosition(i64),
    SetVolume(f64),
    SetShuffle(bool),
    SetLoop(String),
    OpenUri(String),
}

#[derive(Clone, Debug, Default)]
pub struct MprisState {
    pub playing: bool,
    pub stopped: bool,
    pub has_song: bool,
    pub song_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: i64,
    pub position_ms: i64,
    pub volume_percent: f64,
    pub shuffle: bool,
    pub loop_status: String,
    pub art_url: String,
}

pub fn find_art_url(cover_dir: &Path, cover_id: &str) -> String {
    if cover_id.is_empty() { return String::new(); }
    for size in [340, 320, 72, 150, 640] {
        let p = cover_dir.join(cover_file_name(cover_id, size));
        if p.is_file() {
            if let Some(s) = p.to_str() {
                return format!("file://{}", s);
            }
        }
    }
    String::new()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MprisDiff {
    pub status: bool,
    pub metadata: bool,
    pub position: bool,
    pub volume: bool,
    pub shuffle: bool,
    pub loop_status: bool,
}

impl MprisDiff {
    pub fn any(self) -> bool {
        self.status || self.metadata || self.position || self.volume || self.shuffle || self.loop_status
    }
}

fn playback_status_for(st: &MprisState) -> &'static str {
    if st.stopped || !st.has_song { "Stopped" } else if st.playing { "Playing" } else { "Paused" }
}

/// Compare old/new by reference so callers can avoid cloning the whole state
/// (and avoid emitting any D-Bus signals) when nothing relevant changed.
pub fn diff_mpris(old: &MprisState, next: &MprisState) -> MprisDiff {
    let old_status = playback_status_for(old);
    let new_status = playback_status_for(next);
    let play_changed = (old.stopped || !old.has_song) != (next.stopped || !next.has_song)
        || (old.has_song && old.playing != next.playing)
        || old.stopped != next.stopped;
    let metadata = old.song_id != next.song_id || old.has_song != next.has_song
        || old.title != next.title || old.artist != next.artist || old.album != next.album
        || old.duration_ms != next.duration_ms || old.art_url != next.art_url;
    MprisDiff {
        status: old_status != new_status || play_changed,
        metadata,
        position: old.position_ms != next.position_ms,
        volume: (old.volume_percent - next.volume_percent).abs() > 1e-6,
        shuffle: old.shuffle != next.shuffle,
        loop_status: old.loop_status != next.loop_status,
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{diff_mpris, MprisAction, MprisState};
    use std::collections::HashMap;
    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::sync::{Arc, Mutex};

    use zbus::blocking::Connection;
    use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};

    use crate::model::APP_NAME;

    const ROOT_PATH: &str = "/org/mpris/MediaPlayer2";
    const ROOT_IFACE: &str = "org.mpris.MediaPlayer2";
    const PLAYER_IFACE: &str = "org.mpris.MediaPlayer2.Player";

    struct Shared {
        state: Mutex<MprisState>,
        tx: Sender<MprisAction>,
    }

    impl Shared {
        fn send(&self, a: MprisAction) {
            let _ = self.tx.send(a);
        }
    }

    struct RootIface {
        _shared: Arc<Shared>,
    }

    #[zbus::interface(name = "org.mpris.MediaPlayer2")]
    impl RootIface {
        fn raise(&self) {}
        fn quit(&self) {}

        #[zbus(property)]
        fn identity(&self) -> String {
            APP_NAME.into()
        }
        #[zbus(property)]
        fn desktop_entry(&self) -> String {
            "dev.noan.Aurora".into()
        }
        #[zbus(property)]
        fn supported_uri_schemes(&self) -> Vec<String> {
            vec!["http".into(), "https".into(), "file".into()]
        }
        #[zbus(property)]
        fn supported_mime_types(&self) -> Vec<String> {
            vec!["audio/flac".into(), "audio/mpeg".into(), "audio/mp4".into(), "audio/ogg".into()]
        }
        #[zbus(property)]
        fn can_quit(&self) -> bool { false }
        #[zbus(property)]
        fn can_raise(&self) -> bool { false }
        #[zbus(property)]
        fn has_track_list(&self) -> bool { false }
    }

    struct PlayerIface {
        shared: Arc<Shared>,
    }

    fn track_path(song_id: &str) -> OwnedObjectPath {
        let mut s = String::from("/dev/noan/aurora/track/");
        if song_id.is_empty() {
            s.push('0');
        } else {
            for r in song_id.chars() {
                if r.is_ascii_alphanumeric() || r == '_' {
                    s.push(r);
                } else {
                    s.push('_');
                }
            }
        }
        OwnedObjectPath::try_from(s).unwrap_or_else(|_| OwnedObjectPath::try_from("/dev/noan/aurora/track/0").unwrap())
    }

    fn metadata_for(st: &MprisState) -> HashMap<String, OwnedValue> {
        let mut map: HashMap<String, OwnedValue> = HashMap::new();
        let path = track_path(&st.song_id);
        if let Ok(v) = OwnedValue::try_from(Value::from(path)) {
            map.insert("mpris:trackid".into(), v);
        }
        map.insert("mpris:length".into(), OwnedValue::from(st.duration_ms.max(0) * 1000));
        if !st.art_url.is_empty() {
            if let Ok(v) = OwnedValue::try_from(Value::from(st.art_url.as_str())) {
                map.insert("mpris:artUrl".into(), v);
            }
        }
        if st.has_song {
            if let Ok(v) = OwnedValue::try_from(Value::from(st.title.as_str())) {
                map.insert("xesam:title".into(), v);
            }
            if let Ok(v) = OwnedValue::try_from(Value::from(vec![st.artist.as_str()])) {
                map.insert("xesam:artist".into(), v);
            }
            if !st.album.is_empty() {
                if let Ok(v) = OwnedValue::try_from(Value::from(st.album.as_str())) {
                    map.insert("xesam:album".into(), v);
                }
            }
        }
        map
    }

    #[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
    impl PlayerIface {
        fn next(&self) { self.shared.send(MprisAction::Next); }
        fn previous(&self) { self.shared.send(MprisAction::Previous); }
        fn pause(&self) { self.shared.send(MprisAction::Pause); }
        fn play(&self) { self.shared.send(MprisAction::Play); }
        fn play_pause(&self) { self.shared.send(MprisAction::PlayPause); }
        fn stop(&self) { self.shared.send(MprisAction::Stop); }
        #[zbus(name = "Seek")]
        fn seek_offset(&self, offset: i64) { self.shared.send(MprisAction::Seek(offset / 1000)); }
        fn set_position(&self, _track_id: OwnedObjectPath, position: i64) {
            self.shared.send(MprisAction::SetPosition(position / 1000));
        }
        fn open_uri(&self, uri: String) { self.shared.send(MprisAction::OpenUri(uri)); }

        #[zbus(property)]
        fn playback_status(&self) -> String {
            let st = self.shared.state.lock().unwrap();
            if st.stopped || !st.has_song { "Stopped".into() } else if st.playing { "Playing".into() } else { "Paused".into() }
        }
        #[zbus(property)]
        fn loop_status(&self) -> String {
            let st = self.shared.state.lock().unwrap();
            if st.loop_status.is_empty() { "None".into() } else { st.loop_status.clone() }
        }
        #[zbus(property)]
        fn set_loop_status(&self, value: String) {
            let v = match value.as_str() { "Track" | "Playlist" => value, _ => "None".into() };
            self.shared.state.lock().unwrap().loop_status = v.clone();
            self.shared.send(MprisAction::SetLoop(v));
        }
        #[zbus(property)]
        fn rate(&self) -> f64 { 1.0 }
        #[zbus(property)]
        fn minimum_rate(&self) -> f64 { 1.0 }
        #[zbus(property)]
        fn maximum_rate(&self) -> f64 { 1.0 }
        #[zbus(property)]
        fn shuffle(&self) -> bool { self.shared.state.lock().unwrap().shuffle }
        #[zbus(property)]
        fn set_shuffle(&self, value: bool) {
            self.shared.state.lock().unwrap().shuffle = value;
            self.shared.send(MprisAction::SetShuffle(value));
        }
        #[zbus(property)]
        fn metadata(&self) -> HashMap<String, OwnedValue> {
            metadata_for(&self.shared.state.lock().unwrap())
        }
        #[zbus(property)]
        fn volume(&self) -> f64 { self.shared.state.lock().unwrap().volume_percent }
        #[zbus(property)]
        fn set_volume(&self, value: f64) {
            let v = value.clamp(0.0, 1.0);
            self.shared.state.lock().unwrap().volume_percent = v;
            self.shared.send(MprisAction::SetVolume(v));
        }
        #[zbus(property)]
        fn position(&self) -> i64 {
            let st = self.shared.state.lock().unwrap();
            st.position_ms.max(0) * 1000
        }
        #[zbus(property)]
        fn can_go_next(&self) -> bool { true }
        #[zbus(property)]
        fn can_go_previous(&self) -> bool { true }
        #[zbus(property)]
        fn can_play(&self) -> bool { true }
        #[zbus(property)]
        fn can_pause(&self) -> bool { true }
        #[zbus(property)]
        fn can_seek(&self) -> bool { true }
        #[zbus(property)]
        fn can_control(&self) -> bool { true }
    }

    pub struct MprisServer {
        shared: Arc<Shared>,
        conn: Connection,
        actions: Mutex<Receiver<MprisAction>>,
    }

    impl MprisServer {
        pub fn start() -> Option<Self> {
            let (tx, rx) = channel();
            let shared = Arc::new(Shared { state: Mutex::new(MprisState { volume_percent: 1.0, loop_status: "None".into(), ..Default::default() }), tx });
            let root = RootIface { _shared: shared.clone() };
            let player = PlayerIface { shared: shared.clone() };
            let conn = zbus::blocking::connection::Builder::session().ok()?
                .name("org.mpris.MediaPlayer2.aurora").ok()?
                .serve_at(ROOT_PATH, root).ok()?
                .serve_at(ROOT_PATH, player).ok()?
                .build().ok()?;
            Some(Self { shared, conn, actions: Mutex::new(rx) })
        }

        pub fn drain_actions(&self) -> Vec<MprisAction> {
            let rx = self.actions.lock().unwrap();
            let mut out = Vec::new();
            while let Ok(a) = rx.try_recv() { out.push(a); }
            out
        }

        pub fn sync(&self, next: &MprisState) {
            let diff = {
                let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
                let diff = diff_mpris(&st, next);
                if !diff.any() {
                    // No observable property changed; still keep position fresh
                    // if a caller supplied one, without cloning any strings.
                    if st.position_ms != next.position_ms {
                        st.position_ms = next.position_ms;
                    }
                    return;
                }
                // Apply only changed fields so unchanged strings never allocate.
                if st.playing != next.playing { st.playing = next.playing; }
                if st.stopped != next.stopped { st.stopped = next.stopped; }
                if st.has_song != next.has_song { st.has_song = next.has_song; }
                if diff.metadata {
                    if st.song_id != next.song_id { st.song_id.clone_from(&next.song_id); }
                    if st.title != next.title { st.title.clone_from(&next.title); }
                    if st.artist != next.artist { st.artist.clone_from(&next.artist); }
                    if st.album != next.album { st.album.clone_from(&next.album); }
                    if st.duration_ms != next.duration_ms { st.duration_ms = next.duration_ms; }
                    if st.art_url != next.art_url { st.art_url.clone_from(&next.art_url); }
                }
                st.position_ms = next.position_ms;
                if diff.volume { st.volume_percent = next.volume_percent; }
                if diff.shuffle { st.shuffle = next.shuffle; }
                if diff.loop_status { st.loop_status.clone_from(&next.loop_status); }
                diff
            };
            if !(diff.status || diff.metadata || diff.volume || diff.shuffle || diff.loop_status) {
                return;
            }
            if let Ok(iref) = self.conn.object_server().interface::<_, PlayerIface>(ROOT_PATH) {
                let iface = iref.get();
                let emit = iref.signal_emitter();
                if diff.status { let _ = zbus::block_on(iface.playback_status_changed(emit)); }
                if diff.metadata { let _ = zbus::block_on(iface.metadata_changed(emit)); }
                if diff.volume { let _ = zbus::block_on(iface.volume_changed(emit)); }
                if diff.shuffle { let _ = zbus::block_on(iface.shuffle_changed(emit)); }
                if diff.loop_status { let _ = zbus::block_on(iface.loop_status_changed(emit)); }
            }
        }

        pub fn sync_position(&self, position_ms: i64) {
            let pos = position_ms.max(0);
            let mut st = self.shared.state.lock().unwrap_or_else(|e| e.into_inner());
            if st.position_ms != pos {
                st.position_ms = pos;
            }
        }
    }
}

#[cfg(target_os = "linux")]
pub use linux::MprisServer;

#[cfg(not(target_os = "linux"))]
pub struct MprisServer;

#[cfg(not(target_os = "linux"))]
impl MprisServer {
    pub fn start() -> Option<Self> {
        None
    }

    pub fn drain_actions(&self) -> Vec<MprisAction> {
        Vec::new()
    }

    pub fn sync(&self, _next: &MprisState) {}

    pub fn sync_position(&self, _position_ms: i64) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> MprisState {
        MprisState {
            playing: true,
            stopped: false,
            has_song: true,
            song_id: "s1".into(),
            title: "Title".into(),
            artist: "Artist".into(),
            album: "Album".into(),
            duration_ms: 180_000,
            position_ms: 1_000,
            volume_percent: 0.8,
            shuffle: false,
            loop_status: "None".into(),
            art_url: "file:///cover.jpg".into(),
        }
    }

    #[test]
    fn diff_ignores_unchanged_state_and_position_only() {
        let a = base();
        let mut b = a.clone();
        assert!(!diff_mpris(&a, &b).any());
        b.position_ms = 5_000;
        let d = diff_mpris(&a, &b);
        assert!(d.position);
        assert!(!d.status && !d.metadata && !d.volume && !d.shuffle && !d.loop_status);
    }

    #[test]
    fn diff_detects_metadata_status_volume_shuffle_and_loop() {
        let a = base();
        let mut b = a.clone();
        b.title = "Other".into();
        assert!(diff_mpris(&a, &b).metadata);

        let mut b = a.clone();
        b.playing = false;
        assert!(diff_mpris(&a, &b).status);

        let mut b = a.clone();
        b.volume_percent = 0.5;
        assert!(diff_mpris(&a, &b).volume);

        let mut b = a.clone();
        b.shuffle = true;
        assert!(diff_mpris(&a, &b).shuffle);

        let mut b = a.clone();
        b.loop_status = "Track".into();
        assert!(diff_mpris(&a, &b).loop_status);
    }
}

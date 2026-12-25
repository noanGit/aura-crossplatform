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
    // Prefer the largest cached rendition (1024/640 canonical sizes) instead
    // of returning a tiny list thumbnail that happens to be on disk first.
    for size in [1024, 640, 340, 320, 168, 150, 72] {
        let p = cover_dir.join(cover_file_name(cover_id, size));
        if p.is_file() {
            if let Some(s) = p.to_str() {
                return format!("file://{}", s);
            }
        }
    }
    String::new()
}

#[cfg(target_os = "linux")]
mod linux {
    use super::{MprisAction, MprisState};
    use std::collections::HashMap;
    use std::sync::mpsc::{channel, Receiver, Sender};
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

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
        #[zbus(signal)]
        async fn seeked(emitter: &zbus::object_server::SignalEmitter<'_>, position: i64) -> zbus::Result<()>;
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
        last_sync: Mutex<Instant>,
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
            Some(Self { shared, conn, actions: Mutex::new(rx), last_sync: Mutex::new(Instant::now()) })
        }

        pub fn drain_actions(&self) -> Vec<MprisAction> {
            let rx = self.actions.lock().unwrap();
            let mut out = Vec::new();
            while let Ok(a) = rx.try_recv() { out.push(a); }
            out
        }

        pub fn sync(&self, next: MprisState) {
            let old = {
                let mut st = self.shared.state.lock().unwrap();
                let old = st.clone();
                *st = next.clone();
                old
            };
            let elapsed_ms = {
                let mut last = self.last_sync.lock().unwrap_or_else(|e| e.into_inner());
                let elapsed = last.elapsed().as_millis().min(5_000) as i64;
                *last = Instant::now();
                elapsed
            };
            let play_changed = (old.stopped || !old.has_song) != (next.stopped || !next.has_song)
                || (old.has_song && old.playing != next.playing)
                || old.stopped != next.stopped;
            let old_status = if old.stopped || !old.has_song { "Stopped" } else if old.playing { "Playing" } else { "Paused" };
            let new_status = if next.stopped || !next.has_song { "Stopped" } else if next.playing { "Playing" } else { "Paused" };
            let status_changed = old_status != new_status || play_changed;
            let meta_changed = old.song_id != next.song_id || old.has_song != next.has_song
                || old.title != next.title || old.artist != next.artist || old.album != next.album
                || old.duration_ms != next.duration_ms || old.art_url != next.art_url;
            let vol_changed = (old.volume_percent - next.volume_percent).abs() > 1e-6;
            let shuffle_changed = old.shuffle != next.shuffle;
            let loop_changed = old.loop_status != next.loop_status;
            // Detect seeks in the app (including while paused) by comparing the
            // new position with the position expected from normal playback.
            let old_playing = !old.stopped && old.has_song && old.playing;
            let expected_pos = old.position_ms.max(0) + if old_playing { elapsed_ms } else { 0 };
            let position_jumped = (next.position_ms.max(0) - expected_pos).abs() > 500;
            let track_changed = old.song_id != next.song_id || old.has_song != next.has_song;
            let seeked = track_changed || position_jumped;
            if !(status_changed || meta_changed || vol_changed || shuffle_changed || loop_changed || seeked) {
                return;
            }
            if let Ok(iref) = self.conn.object_server().interface::<_, PlayerIface>(ROOT_PATH) {
                let iface = iref.get();
                let emit = iref.signal_emitter();
                if status_changed { let _ = zbus::block_on(iface.playback_status_changed(emit)); }
                if meta_changed { let _ = zbus::block_on(iface.metadata_changed(emit)); }
                if vol_changed { let _ = zbus::block_on(iface.volume_changed(emit)); }
                if shuffle_changed { let _ = zbus::block_on(iface.shuffle_changed(emit)); }
                if loop_changed { let _ = zbus::block_on(iface.loop_status_changed(emit)); }
                if seeked { let _ = zbus::block_on(PlayerIface::seeked(emit, next.position_ms.max(0) * 1000)); }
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

    pub fn sync(&self, _next: MprisState) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn art_url_prefers_largest_cached_cover() {
        let dir = std::env::temp_dir().join(format!(
            "aurora-mpris-art-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(cover_file_name("cover-1", 72)), b"small").unwrap();
        std::fs::write(dir.join(cover_file_name("cover-1", 640)), b"large").unwrap();
        let url = find_art_url(&dir, "cover-1");
        assert!(url.ends_with(&cover_file_name("cover-1", 640)), "{url}");
        std::fs::write(dir.join(cover_file_name("cover-1", 1024)), b"full").unwrap();
        let url = find_art_url(&dir, "cover-1");
        assert!(url.ends_with(&cover_file_name("cover-1", 1024)), "{url}");
        assert_eq!(find_art_url(&dir, ""), "");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

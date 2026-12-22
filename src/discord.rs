//! Minimal Discord Rich Presence IPC client (Unix socket / Windows named pipe),
//! matching Go's discordrpc.
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const DEFAULT_APPLICATION_ID: &str = "1583609873323524239";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DiscordActivity {
    pub details: String,
    pub state: String,
    pub large_image: String,
    pub large_image_text: String,
    pub small_image: String,
    pub small_image_text: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub kind: i32,
    pub status_display_type: i32,
}

enum Msg {
    Update(Option<DiscordActivity>),
    Stop,
}

pub struct DiscordRpc {
    tx: Sender<Msg>,
}

impl DiscordRpc {
    pub fn start(client_id: &str) -> Self {
        let id = if client_id.trim().is_empty() { DEFAULT_APPLICATION_ID.to_string() } else { client_id.trim().to_string() };
        let (tx, rx) = channel();
        std::thread::Builder::new().name("aura-discord-rpc".into()).spawn(move || {
            rpc_worker(rx, id);
        }).ok();
        Self { tx }
    }

    pub fn set_activity(&self, activity: Option<DiscordActivity>) {
        let _ = self.tx.send(Msg::Update(activity));
    }

    pub fn stop(&self) {
        let _ = self.tx.send(Msg::Stop);
    }
}

impl Drop for DiscordRpc {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(windows)]
type IpcStream = std::fs::File;
#[cfg(unix)]
type IpcStream = std::os::unix::net::UnixStream;

#[cfg(windows)]
fn ipc_paths() -> Vec<String> {
    if let Ok(p) = std::env::var("AURA_DISCORD_IPC") {
        if !p.trim().is_empty() {
            return vec![p];
        }
    }
    (0..10)
        .map(|i| format!(r"\\.\pipe\discord-ipc-{}", i))
        .collect()
}

#[cfg(unix)]
fn ipc_paths() -> Vec<String> {
    if let Ok(p) = std::env::var("AURA_DISCORD_IPC") {
        if !p.trim().is_empty() { return vec![p]; }
    }
    let mut bases: Vec<String> = Vec::new();
    let mut add = |s: String| {
        if !s.is_empty() && !bases.contains(&s) { bases.push(s); }
    };
    if let Ok(xdg) = std::env::var("XDG_RUNTIME_DIR") {
        add(xdg.clone());
        add(format!("{}/app/com.discordapp.Discord", xdg));
        add(format!("{}/app/com.discordapp.DiscordCanary", xdg));
        add(format!("{}/app/com.discordapp.DiscordPTB", xdg));
        add(format!("{}/snap.discord", xdg));
        add(format!("{}/snap.discord-canary", xdg));
        add(format!("{}/.flatpak/com.discordapp.Discord/xdg-run", xdg));
        add(format!("{}/.flatpak/com.discordapp.DiscordCanary/xdg-run", xdg));
    }
    let uid = unsafe { libc_getuid() };
    add(format!("/run/user/{}", uid));
    add("/tmp".into());
    let mut out = Vec::new();
    for b in bases {
        for i in 0..10 {
            out.push(format!("{}/discord-ipc-{}", b, i));
        }
    }
    out
}

#[cfg(unix)]
fn libc_getuid() -> u32 {
    // Avoid adding a libc dependency; /proc/self/status is portable enough, with fallback 1000.
    if let Ok(txt) = std::fs::read_to_string("/proc/self/status") {
        for line in txt.lines() {
            if let Some(rest) = line.strip_prefix("Uid:") {
                if let Some(uid) = rest.split_whitespace().next().and_then(|s| s.parse::<u32>().ok()) {
                    return uid;
                }
            }
        }
    }
    1000
}

#[cfg(unix)]
fn connect_stream(path: &str) -> Option<IpcStream> {
    let s = std::os::unix::net::UnixStream::connect(path).ok()?;
    let _ = s.set_write_timeout(Some(Duration::from_millis(800)));
    Some(s)
}

#[cfg(windows)]
fn connect_stream(path: &str) -> Option<IpcStream> {
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .ok()
}

fn write_frame(stream: &mut IpcStream, op: u32, payload: &[u8]) -> std::io::Result<()> {
    let mut buf = Vec::with_capacity(8 + payload.len());
    buf.extend_from_slice(&op.to_le_bytes());
    buf.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    buf.extend_from_slice(payload);
    stream.write_all(&buf)
}

fn connect(id: &str) -> Option<(IpcStream, Arc<AtomicBool>, Arc<AtomicBool>)> {
    for path in ipc_paths() {
        if let Some(mut s) = connect_stream(&path) {
            let payload = serde_json::json!({"v": 1, "client_id": id}).to_string();
            if write_frame(&mut s, 0, payload.as_bytes()).is_err() { continue; }
            let mut rd = s.try_clone().ok()?;
            let ready = Arc::new(AtomicBool::new(false));
            let alive = Arc::new(AtomicBool::new(true));
            let ready2 = ready.clone();
            let alive2 = alive.clone();
            let log = std::env::var("AURA_DISCORD_LOG").ok().is_some_and(|v| !v.is_empty());
            std::thread::spawn(move || {
                let mut buf = [0u8; 8];
                loop {
                    if rd.read_exact(&mut buf).is_err() { break; }
                    let op = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]);
                    let len = u32::from_le_bytes([buf[4], buf[5], buf[6], buf[7]]).min(8 << 20) as usize;
                    let mut payload = vec![0u8; len];
                    if len > 0 && rd.read_exact(&mut payload).is_err() { break; }
                    if log {
                        let txt = String::from_utf8_lossy(&payload);
                        let short: String = txt.chars().take(240).collect();
                        eprintln!("[discord] <- op={} {}", op, short);
                    }
                    if op == 1 { ready2.store(true, Ordering::Relaxed); }
                }
                alive2.store(false, Ordering::Relaxed);
            });
            return Some((s, alive, ready));
        }
    }
    None
}

fn truncate(s: &str, limit: usize) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= limit { return s.to_string(); }
    if limit == 0 { return String::new(); }
    let mut out: String = chars[..limit - 1].iter().collect();
    out.push('…');
    out
}

fn activity_payload(pid: u32, act: Option<&DiscordActivity>, nonce: &str) -> String {
    let activity = act.map(|a| {
        let mut obj = serde_json::Map::new();
        if a.kind != 0 { obj.insert("type".into(), serde_json::json!(a.kind)); }
        if a.status_display_type != 0 { obj.insert("status_display_type".into(), serde_json::json!(a.status_display_type)); }
        if !a.details.is_empty() { obj.insert("details".into(), serde_json::json!(truncate(&a.details, 127))); }
        if !a.state.is_empty() { obj.insert("state".into(), serde_json::json!(truncate(&a.state, 127))); }
        let mut assets = serde_json::Map::new();
        if !a.large_image.is_empty() {
            // Feishin / newer Discord RPC accepts external cover URLs in
            // `large_url`; legacy clients only understand asset keys in
            // `large_image` (and drop a raw URL).
            let k = if a.large_image.starts_with("http://") || a.large_image.starts_with("https://") {
                "large_url"
            } else {
                "large_image"
            };
            assets.insert(k.into(), serde_json::json!(a.large_image));
        }
        if !a.large_image_text.is_empty() { assets.insert("large_text".into(), serde_json::json!(truncate(&a.large_image_text, 127))); }
        if !a.small_image.is_empty() {
            let k = if a.small_image.starts_with("http://") || a.small_image.starts_with("https://") {
                "small_url"
            } else {
                "small_image"
            };
            assets.insert(k.into(), serde_json::json!(a.small_image));
        }
        if !a.small_image_text.is_empty() { assets.insert("small_text".into(), serde_json::json!(truncate(&a.small_image_text, 127))); }
        if !assets.is_empty() { obj.insert("assets".into(), serde_json::Value::Object(assets)); }
        if a.start_ms > 0 {
            let mut ts = serde_json::Map::new();
            ts.insert("start".into(), serde_json::json!(a.start_ms));
            if a.end_ms > 0 { ts.insert("end".into(), serde_json::json!(a.end_ms)); }
            obj.insert("timestamps".into(), serde_json::Value::Object(ts));
        }
        obj.insert("instance".into(), serde_json::json!(false));
        serde_json::Value::Object(obj)
    });
    let args = match activity {
        Some(a) => serde_json::json!({"pid": pid, "activity": a}),
        None => serde_json::json!({"pid": pid, "activity": null}),
    };
    serde_json::json!({"cmd": "SET_ACTIVITY", "args": args, "nonce": nonce}).to_string()
}

fn rpc_worker(rx: Receiver<Msg>, id: String) {
    let pid = std::process::id();
    let mut stream: Option<IpcStream> = None;
    let mut alive: Option<Arc<AtomicBool>> = None;
    let mut ready_flag: Option<Arc<AtomicBool>> = None;
    let mut latest: Option<Option<DiscordActivity>> = None; // Some(None) means clear
    let mut has_update = false;
    let mut last_published: Option<Option<DiscordActivity>> = None;
    let mut last_sent = Instant::now() - Duration::from_secs(20);
    let mut nonce_seq: u64 = 0;
    let mut last_connect = Instant::now() - Duration::from_secs(5);
    let mut connect_started: Option<Instant> = None;
    let mut stopping = false;
    let mut stop_deadline: Option<Instant> = None;
    let log = std::env::var("AURA_DISCORD_LOG").ok().is_some_and(|v| !v.is_empty());

    let begin_stop = |stopping: &mut bool, stop_deadline: &mut Option<Instant>, latest: &mut Option<Option<DiscordActivity>>, has_update: &mut bool| {
        if !*stopping {
            *stopping = true;
            *stop_deadline = Some(Instant::now() + Duration::from_millis(1200));
            // Always send a final SET_ACTIVITY null so Discord removes the
            // presence immediately (Incognito Mode / app exit).
            *latest = Some(None);
            *has_update = true;
        }
    };

    loop {
        // Drain pending messages, keeping only the newest.
        let wait = if stopping { Duration::from_millis(8) } else { Duration::from_millis(40) };
        match rx.recv_timeout(wait) {
            Ok(Msg::Update(a)) => {
                if !stopping { latest = Some(a); has_update = true; }
            }
            Ok(Msg::Stop) => {
                begin_stop(&mut stopping, &mut stop_deadline, &mut latest, &mut has_update);
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                begin_stop(&mut stopping, &mut stop_deadline, &mut latest, &mut has_update);
            }
        }
        while let Ok(m) = rx.try_recv() {
            match m {
                Msg::Update(a) => {
                    if !stopping { latest = Some(a); has_update = true; }
                }
                Msg::Stop => {
                    begin_stop(&mut stopping, &mut stop_deadline, &mut latest, &mut has_update);
                }
            }
        }
        if stopping && stop_deadline.is_some_and(|d| Instant::now() >= d) {
            break;
        }
        if stream.is_some() && alive.as_ref().map(|a| !a.load(Ordering::Relaxed)).unwrap_or(true) {
            if log { eprintln!("[discord] connection closed"); }
            stream = None; alive = None; ready_flag = None; connect_started = None;
        }
        if stream.is_some() {
            let ready = ready_flag.as_ref().map(|r| r.load(Ordering::Relaxed)).unwrap_or(false);
            if !ready && connect_started.is_some_and(|t| t.elapsed() >= Duration::from_secs(3)) {
                // Discord can accept the handshake socket without replying
                // READY (e.g. right after a previous client disconnected).
                // Drop the half-open connection and retry instead of sticking
                // on it forever.
                if log { eprintln!("[discord] READY timeout, retrying"); }
                stream = None; alive = None; ready_flag = None; connect_started = None;
            }
        }
        if stream.is_none() && last_connect.elapsed() >= Duration::from_secs(1) {
            last_connect = Instant::now();
            if let Some((s, a, r)) = connect(&id) {
                if log { eprintln!("[discord] connected"); }
                stream = Some(s); alive = Some(a); ready_flag = Some(r);
                connect_started = Some(Instant::now());
                last_published = None;
            }
        }
        if let Some(s) = stream.as_mut() {
            let ready = ready_flag.as_ref().map(|r| r.load(Ordering::Relaxed)).unwrap_or(false);
            if ready && has_update && latest.is_some() {
                let cur = latest.clone().unwrap();
                let need = if stopping && cur.is_none() {
                    true
                } else {
                    match (&last_published, &cur) {
                        (None, _) => true,
                        (Some(Some(prev)), Some(next)) => {
                            let same = prev.details == next.details
                                && prev.state == next.state
                                && prev.small_image == next.small_image
                                && prev.kind == next.kind
                                && prev.status_display_type == next.status_display_type
                                && prev.large_image == next.large_image
                                && prev.large_image_text == next.large_image_text;
                            let drift = (prev.start_ms - next.start_ms).abs() > 2500 || (prev.start_ms > 0) != (next.start_ms > 0);
                            !same || drift || last_sent.elapsed() >= Duration::from_secs(15)
                        }
                        (Some(Some(_)), None) => true,
                        (Some(None), None) => false,
                        (Some(None), Some(_)) => true,
                    }
                };
                if need {
                    nonce_seq += 1;
                    let payload = activity_payload(pid, cur.as_ref(), &format!("aura-{}", nonce_seq));
                    if log { eprintln!("[discord] -> {}", payload); }
                    if write_frame(s, 1, payload.as_bytes()).is_err() {
                        if log { eprintln!("[discord] write failed"); }
                        stream = None; alive = None; ready_flag = None; connect_started = None; last_published = None;
                    } else {
                        last_published = Some(cur);
                        last_sent = Instant::now();
                    }
                    has_update = false;
                    if stopping {
                        // Give Discord a moment to read the clear frame before
                        // the socket is dropped.
                        std::thread::sleep(Duration::from_millis(30));
                        break;
                    }
                } else {
                    has_update = false;
                    if stopping { break; }
                }
            } else if stopping && ready {
                if has_update && latest.is_none() {
                    // Nothing to publish; ensure any stale presence is cleared.
                    nonce_seq += 1;
                    let payload = activity_payload(pid, None, &format!("aura-{}", nonce_seq));
                    if log { eprintln!("[discord] -> {}", payload); }
                    let _ = write_frame(s, 1, payload.as_bytes());
                    std::thread::sleep(Duration::from_millis(30));
                }
                break;
            }
        }
        if stopping {
            std::thread::sleep(Duration::from_millis(8));
        }
    }
}

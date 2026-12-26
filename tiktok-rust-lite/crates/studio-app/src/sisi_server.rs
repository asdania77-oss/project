//! Sisi live-event server, bundled inside the app executable itself so the
//! installer setup ships it automatically — no separate install, no manual
//! start. When TikTok Rust Lite launches, this server auto-starts on
//! 127.0.0.1:8767 (localhost only) and pushes every live event
//! (chat/join/gift/like/share/follow/subscribe)
//! to connected clients the instant it is ingested, so sisi (Muse) reads
//! comments with no delay and without being told to look.
//!
//! Endpoints (see docs/SISI-SERVER.md):
//!   GET /health                 -> {"ok":true,...} (no token needed)
//!   GET /status                 -> latest live counters + server info
//!   GET /events                 -> Server-Sent Events push stream.
//!                                  Replays the recent ring buffer first,
//!                                  then streams new events live.
//!                                  ?since=<seq> replays only seq > since.
//!   GET /events.json?since=<seq>-> JSON array of buffered events.
//!   GET /game?clean=1           -> Warung Kopi DWD interactive game,
//!                                  served same-origin for a Browser
//!                                  Source in TikTok Rust Lite itself:
//!                                  paste http://127.0.0.1:8767/game?clean=1
//!                                  as the Browser Source URL and every
//!                                  chat/join/like/follow/gift/share event
//!                                  triggers the game directly. The page
//!                                  is same-origin with /events, so no
//!                                  CORS and no external browser/.bat.
//!                                  The local token is injected into the
//!                                  served page (localhost bind only; the
//!                                  token file is already local-readable).
//! Auth: a random local token is written to
//! %USERPROFILE%\Downloads\WuwuHost\server-token.txt on first start;
//! /status and /events require header `X-Sisi-Token: <token>` or
//! `?token=<token>`. The server binds 127.0.0.1 only, never the LAN.
//!
//! Honest limit: this server is the direct push path app -> sisi. It
//! cannot by itself call Muse AI; sisi's client connects here and sisi
//! herself reads/responds. No reply templates, no separate AI API.

use serde_json::{Value, json};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const SISI_SERVER_PORT: u16 = 8767;
/// Warung Kopi DWD game, embedded so the Browser Source URL works with
/// zero extra files. Kept in sync with warung-kopi-live/index.html.
const WARUNG_KOPI_GAME_HTML: &str = include_str!("warung_kopi_game.html");
const RING_CAPACITY: usize = 128;
const MAX_CLIENTS: usize = 4;

#[derive(Default)]
struct Hub {
    next_seq: u64,
    ring: VecDeque<Value>,
    clients: Vec<SyncSender<Value>>,
    status: Value,
    started_ms: u64,
}

fn hub() -> &'static Mutex<Hub> {
    static HUB: OnceLock<Mutex<Hub>> = OnceLock::new();
    HUB.get_or_init(|| {
        Mutex::new(Hub {
            status: json!({"connected": false}),
            started_ms: now_ms(),
            ..Hub::default()
        })
    })
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Publish one live event: assigns the next sequence number, keeps it in
/// the replay ring, and pushes it to every connected SSE client at once.
/// Called from the same ingest path that writes events.jsonl, so a
/// connected sisi sees the comment in the same instant the app does.
pub fn publish_event(mut event: Value) -> u64 {
    let Ok(mut hub) = hub().lock() else {
        return 0;
    };
    hub.next_seq += 1;
    let seq = hub.next_seq;
    if let Some(obj) = event.as_object_mut() {
        obj.insert("seq".into(), json!(seq));
    }
    hub.ring.push_back(event.clone());
    while hub.ring.len() > RING_CAPACITY {
        hub.ring.pop_front();
    }
    // Drop slow/dead clients instead of letting their queue grow forever.
    hub.clients.retain(|tx| match tx.try_send(event.clone()) {
        Ok(()) => true,
        Err(TrySendError::Full(_)) | Err(TrySendError::Disconnected(_)) => false,
    });
    seq
}

/// Publish the latest live counters (viewer/likes/...) for /status.
pub fn publish_status(status: Value) {
    if let Ok(mut hub) = hub().lock() {
        hub.status = status;
    }
}

fn snapshot_since(since: u64) -> Vec<Value> {
    let Ok(hub) = hub().lock() else {
        return Vec::new();
    };
    hub.ring
        .iter()
        .filter(|e| e["seq"].as_u64().unwrap_or(0) > since)
        .cloned()
        .collect()
}

fn subscribe() -> Option<(u64, Vec<Value>, Receiver<Value>)> {
    let mut hub = hub().lock().ok()?;
    if hub.clients.len() >= MAX_CLIENTS {
        return None;
    }
    let (tx, rx) = sync_channel(256);
    hub.clients.push(tx);
    let replay: Vec<Value> = hub.ring.iter().cloned().collect();
    Some((hub.next_seq, replay, rx))
}

fn server_info() -> Value {
    let (seq, clients, started) = hub()
        .lock()
        .map(|h| (h.next_seq, h.clients.len(), h.started_ms))
        .unwrap_or((0, 0, 0));
    json!({
        "ok": true,
        "server": "sisi-live-events",
        "port": SISI_SERVER_PORT,
        "last_seq": seq,
        "clients": clients,
        "started_ms": started,
        "now_ms": now_ms(),
    })
}

fn token_path() -> Option<std::path::PathBuf> {
    std::env::var_os("USERPROFILE").map(|home| {
        std::path::PathBuf::from(home)
            .join("Downloads")
            .join("WuwuHost")
            .join("server-token.txt")
    })
}

/// 32 bytes from the OS CSPRNG. `None` on failure: the caller must
/// fail closed (empty token = every authorized endpoint rejects)
/// rather than fall back to a predictable time/pid-derived token.
fn os_random_bytes() -> Option<[u8; 32]> {
    let mut buf = [0u8; 32];
    #[cfg(windows)]
    {
        #[link(name = "bcrypt")]
        unsafe extern "system" {
            fn BCryptGenRandom(
                algorithm: *mut std::ffi::c_void,
                buffer: *mut u8,
                len: u32,
                flags: u32,
            ) -> i32;
        }
        // BCRYPT_USE_SYSTEM_PREFERRED_RNG = 0x00000002, algorithm NULL.
        let status = unsafe {
            BCryptGenRandom(
                std::ptr::null_mut(),
                buf.as_mut_ptr(),
                buf.len() as u32,
                0x0000_0002,
            )
        };
        if status != 0 {
            return None;
        }
        Some(buf)
    }
    #[cfg(not(windows))]
    {
        use std::io::Read;
        let mut file = std::fs::File::open("/dev/urandom").ok()?;
        file.read_exact(&mut buf).ok()?;
        Some(buf)
    }
}

fn format_token(bytes: &[u8; 32]) -> String {
    let mut token = String::with_capacity(5 + 64);
    token.push_str("sisi_");
    for byte in bytes {
        token.push_str(&format!("{byte:02x}"));
    }
    token
}

/// Tokens minted before the CSPRNG change were 64 hex chars derived
/// from time+pid xorshift — guessable by another local process. Only
/// the `sisi_`-prefixed CSPRNG format is accepted back; anything else
/// is rotated once on startup (clients re-read server-token.txt).
fn is_current_token_format(token: &str) -> bool {
    token.len() == 5 + 64
        && token.starts_with("sisi_")
        && token[5..].chars().all(|c| c.is_ascii_hexdigit())
}

fn load_or_create_token() -> String {
    if let Some(path) = token_path() {
        if let Ok(existing) = std::fs::read_to_string(&path) {
            let token = existing.trim().to_string();
            if is_current_token_format(&token) {
                return token;
            }
        }
        let Some(bytes) = os_random_bytes() else {
            return String::new();
        };
        let token = format_token(&bytes);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&path, &token);
        return token;
    }
    String::new()
}

/// Start the server thread. Safe to call once at app launch; binding
/// failure (port busy) is silent and never blocks the app or streaming.
pub fn start() {
    static STARTED: OnceLock<()> = OnceLock::new();
    if STARTED.set(()).is_err() {
        return;
    }
    let token = load_or_create_token();
    std::thread::Builder::new()
        .name("sisi-server".into())
        .spawn(move || serve(token))
        .ok();
}

fn serve(token: String) {
    let mut listener = None;
    for attempt in 0..5 {
        match TcpListener::bind(("127.0.0.1", SISI_SERVER_PORT)) {
            Ok(l) => {
                listener = Some(l);
                break;
            }
            Err(err) => {
                eprintln!("[sisi-server] bind 127.0.0.1:{SISI_SERVER_PORT} attempt {} failed: {err}", attempt + 1);
                std::thread::sleep(Duration::from_millis(400));
            }
        }
    }
    let Some(listener) = listener else { return };
    for stream in listener.incoming() {
        let Ok(stream) = stream else { continue };
        let token = token.clone();
        std::thread::Builder::new()
            .name("sisi-server-client".into())
            .spawn(move || handle_client(stream, &token))
            .ok();
    }
}

fn query_param(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (k == key).then(|| v.to_string())
    })
}

fn authorized(headers: &str, query: &str, token: &str) -> bool {
    if token.is_empty() {
        // No token could be created (e.g. USERPROFILE missing): fail closed.
        return false;
    }
    if query_param(query, "token").as_deref() == Some(token) {
        return true;
    }
    headers.lines().any(|line| {
        line.to_ascii_lowercase()
            .strip_prefix("x-sisi-token:")
            .map(|v| v.trim() == token)
            .unwrap_or(false)
    })
}

fn respond_json(stream: &mut TcpStream, status: &str, body: &Value) {
    let body = body.to_string();
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.flush();
}

fn respond_html(stream: &mut TcpStream, body: &str) {
    let _ = write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.flush();
}

/// Game page with the local Sisi token injected before </head>, so the
/// same-origin EventSource to /events authenticates with no user step.
fn game_html(token: &str) -> String {
    let inject = format!(
        "<script>window.__SISI_TOKEN__={};</script>",
        serde_json::to_string(token).unwrap_or_else(|_| "\"\"".into())
    );
    match WARUNG_KOPI_GAME_HTML.find("</head>") {
        Some(pos) => {
            let mut out = String::with_capacity(WARUNG_KOPI_GAME_HTML.len() + inject.len());
            out.push_str(&WARUNG_KOPI_GAME_HTML[..pos]);
            out.push_str(&inject);
            out.push_str(&WARUNG_KOPI_GAME_HTML[pos..]);
            out
        }
        None => format!("{inject}{WARUNG_KOPI_GAME_HTML}"),
    }
}

fn handle_client(stream: TcpStream, token: &str) {
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let Ok(mut reader) = stream.try_clone().map(BufReader::new) else {
        return;
    };
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).is_err() {
        return;
    }
    let mut headers = String::new();
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) if line == "\r\n" || line == "\n" => break,
            Ok(_) => headers.push_str(&line),
            Err(_) => return,
        }
        if headers.len() > 16_384 {
            return;
        }
    }
    // Drain any request body so the socket closes cleanly.
    let _ = reader.take(0).read_to_end(&mut Vec::new());

    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("/");
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let mut stream = stream;

    if method != "GET" {
        respond_json(&mut stream, "405 Method Not Allowed", &json!({"ok": false}));
        return;
    }
    match path {
        "/health" => respond_json(&mut stream, "200 OK", &server_info()),
        // Browser Source game URL: same-origin page + injected token.
        "/game" | "/game/warung-kopi" => respond_html(&mut stream, &game_html(token)),
        "/status" | "/events" | "/events.json" => {
            if !authorized(&headers, query, token) {
                respond_json(
                    &mut stream,
                    "401 Unauthorized",
                    &json!({"ok": false, "error": "missing or wrong X-Sisi-Token"}),
                );
                return;
            }
            match path {
                "/status" => {
                    let mut info = server_info();
                    if let (Some(obj), Ok(hub)) = (info.as_object_mut(), hub().lock()) {
                        obj.insert("live".into(), hub.status.clone());
                    }
                    respond_json(&mut stream, "200 OK", &info);
                }
                "/events.json" => {
                    let since = query_param(query, "since")
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0);
                    respond_json(
                        &mut stream,
                        "200 OK",
                        &json!({"ok": true, "events": snapshot_since(since)}),
                    );
                }
                _ => stream_sse(&mut stream, query),
            }
        }
        _ => respond_json(&mut stream, "404 Not Found", &json!({"ok": false})),
    }
}

fn stream_sse(stream: &mut TcpStream, query: &str) {
    let Some((_seq, replay, rx)) = subscribe() else {
        respond_json(
            stream,
            "503 Service Unavailable",
            &json!({"ok": false, "error": "too many clients"}),
        );
        return;
    };
    let since: u64 = query_param(query, "since")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    if write!(
        stream,
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nConnection: keep-alive\r\nX-Accel-Buffering: no\r\n\r\n"
    )
    .is_err()
    {
        return;
    }
    let _ = stream.flush();
    // Replay first so a (re)connecting sisi never misses a comment,
    // then push each new event the instant it is published.
    let mut last_sent = since;
    for event in replay {
        let seq = event["seq"].as_u64().unwrap_or(0);
        if seq <= since {
            continue;
        }
        if write!(stream, "id: {seq}\ndata: {event}\n\n").is_err() {
            return;
        }
        last_sent = seq;
    }
    let _ = stream.flush();
    loop {
        match rx.recv_timeout(Duration::from_secs(15)) {
            Ok(event) => {
                let seq = event["seq"].as_u64().unwrap_or(0);
                if seq <= last_sent {
                    continue;
                }
                if write!(stream, "id: {seq}\ndata: {event}\n\n").is_err() {
                    return;
                }
                let _ = stream.flush();
                last_sent = seq;
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if write!(stream, ": ping\n\n").is_err() {
                    return;
                }
                let _ = stream.flush();
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read as _;

    #[test]
    fn publish_assigns_seq_and_replays_since() {
        let a = publish_event(json!({"kind": "chat", "text": "hallo"}));
        let b = publish_event(json!({"kind": "chat", "text": "oke"}));
        assert!(b > a);
        let replay = snapshot_since(a);
        assert!(replay.iter().any(|e| e["seq"].as_u64() == Some(b)));
        assert!(replay.iter().all(|e| e["seq"].as_u64().unwrap_or(0) > a));
    }

    #[test]
    fn subscriber_receives_push_immediately() {
        let (_seq, _replay, rx) = subscribe().expect("subscribe");
        let seq = publish_event(json!({"kind": "gift", "text": "sent Rose"}));
        let got = rx
            .recv_timeout(Duration::from_secs(2))
            .expect("push arrives");
        assert_eq!(got["seq"].as_u64(), Some(seq));
        assert_eq!(got["kind"], "gift");
    }

    #[test]
    fn token_auth_header_and_query() {
        assert!(authorized("X-Sisi-Token: abc123\r\n", "", "abc123"));
        assert!(authorized("", "token=abc123&since=5", "abc123"));
        assert!(!authorized("X-Sisi-Token: wrong\r\n", "", "abc123"));
        assert!(!authorized("", "", "abc123"));
    }

    #[test]
    fn token_format_is_csprng_prefixed_and_legacy_tokens_rotate() {
        let bytes = os_random_bytes().expect("OS CSPRNG available");
        let token = format_token(&bytes);
        assert!(is_current_token_format(&token));
        // Legacy time+pid xorshift token: 64 hex chars, no prefix.
        assert!(!is_current_token_format(&"a".repeat(64)));
        assert!(!is_current_token_format("sisi_short"));
        assert!(!is_current_token_format(""));
        // Two draws differ (collision chance is negligible).
        let other = format_token(&os_random_bytes().expect("OS CSPRNG available"));
        assert_ne!(token, other);
    }

    #[test]
    fn game_html_injects_token_and_keeps_game() {
        let html = game_html("sisi_testtoken");
        assert!(html.contains("window.__SISI_TOKEN__=\"sisi_testtoken\""));
        assert!(html.contains("WARUNG KOPI DWD"));
        assert!(html.contains("/events?since="));
    }

    #[test]
    fn http_health_and_sse_replay_over_tcp() {
        // Bind an ephemeral port and serve one client through the same
        // handler the real listener uses.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let seq = publish_event(json!({"kind": "chat", "text": "replay-me"}));
        std::thread::spawn(move || {
            for stream in listener.incoming().take(2) {
                if let Ok(stream) = stream {
                    std::thread::spawn(move || handle_client(stream, "tok1234567890123"));
                }
            }
        });
        let mut health = TcpStream::connect(addr).unwrap();
        health
            .write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .unwrap();
        let mut body = String::new();
        health.read_to_string(&mut body).unwrap();
        assert!(body.contains("200 OK") && body.contains("sisi-live-events"));

        let mut sse = TcpStream::connect(addr).unwrap();
        sse.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        sse.write_all(
            format!(
                "GET /events?since={}&token=tok1234567890123 HTTP/1.1\r\nHost: localhost\r\n\r\n",
                seq - 1
            )
            .as_bytes(),
        )
        .unwrap();
        let mut buf = [0u8; 4096];
        let mut received = String::new();
        while !received.contains("replay-me") {
            let n = sse.read(&mut buf).expect("sse read");
            assert!(n > 0, "sse closed early: {received}");
            received.push_str(&String::from_utf8_lossy(&buf[..n]));
        }
        assert!(received.contains("text/event-stream"));
    }
}

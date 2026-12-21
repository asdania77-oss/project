//! Bounded local session logs. Only static labels, numeric metrics and classified failures cross the boundary.
use std::{
    collections::VecDeque,
    fs::{self, OpenOptions},
    io::{self, Write},
    panic::Location,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant, SystemTime},
};

const HISTORY: usize = 20;
const LIMIT: u64 = 1_000_000;
const WINDOW: Duration = Duration::from_secs(30);
static LOG: OnceLock<Log> = OnceLock::new();

struct Log {
    path: PathBuf,
    recent: Mutex<VecDeque<(String, Instant, u32)>>,
}

pub fn init(root: &Path) {
    let data = crate::session_import::resolve_userdata_dir(root);
    let path = session_path(&data);
    if LOG
        .set(Log {
            path,
            recent: Mutex::default(),
        })
        .is_err()
    {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("ttl-watchdog".into())
        .spawn(watchdog);
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let (Some(log), Some(loc)) = (LOG.get(), info.location())
            && let Ok(_guard) = log.recent.try_lock()
        {
            let _ = append(&log.path, &format!("PANIC app {}", source(loc)), LIMIT);
        }
        previous(info);
    }));
    if let Some(log) = LOG.get() {
        let _ = append(
            &log.path,
            concat!("START Studio Lite ", env!("CARGO_PKG_VERSION")),
            LIMIT,
        );
        #[cfg(windows)]
        let _ = std::thread::Builder::new()
            .name("ttl-recovery-log".into())
            .spawn(recovery_events);
    }
}

// A hard lock can stop both app threads before either can write an error.
// Read only recent display recovery, unexpected restart and hardware error events.
// Never persist event descriptions, machine names, usernames or device identifiers.
#[cfg(windows)]
fn recovery_events() {
    let Some(root) = std::env::var_os("SystemRoot") else {
        return;
    };
    let mut cmd =
        std::process::Command::new(PathBuf::from(root).join("System32").join("wevtutil.exe"));
    crate::hide_console_window(&mut cmd);
    let query = "/q:*[System[TimeCreated[timediff(@SystemTime) <= 86400000] and ((Provider[@Name='Display'] and EventID=4101) or (Provider[@Name='Microsoft-Windows-Kernel-Power'] and EventID=41) or (Provider[@Name='Microsoft-Windows-WHEA-Logger'] and (EventID=18 or EventID=46)) or (Provider[@Name='nvlddmkm'] and (EventID=14 or EventID=153)))]]";
    let Ok(result) = cmd
        .args([
            "qe",
            "System",
            query,
            "/rd:true",
            "/c:6",
            "/f:xml",
            "/uni:false",
        ])
        .output()
    else {
        return;
    };
    if !result.status.success() {
        return;
    }
    if let Some(log) = LOG.get() {
        for event in String::from_utf8_lossy(&result.stdout)
            .split("<System>")
            .skip(1)
        {
            if let Some(line) = recovery_line(event) {
                log.write(line, false);
            }
        }
    }
}

#[cfg(any(windows, test))]
fn recovery_line(xml: &str) -> Option<String> {
    let system = xml.split_once("</System>")?.0;
    let code = system
        .split_once("<EventID")?
        .1
        .split_once('>')?
        .1
        .split_once('<')?
        .0;
    let class = match code {
        "4101" => "display-recovery",
        "41" => "unexpected-restart",
        "18" | "46" => "hardware-error",
        "14" | "153" => "nvidia-event",
        _ => return None,
    };
    let rest = system
        .split_once("SystemTime=")?
        .1
        .trim_start_matches(['\x27', '"']);
    let stamp = rest.get(..19)?;
    if !stamp.bytes().zip(b"0000-00-00T00:00:00").all(|(a, b)| {
        if *b == b'0' {
            a.is_ascii_digit()
        } else {
            a == *b
        }
    }) {
        return None;
    }
    Some(format!(
        "WINDOWS previous_24h={class} id={code} at={stamp}Z"
    ))
}

pub fn path() -> Option<&'static Path> {
    LOG.get().map(|log| log.path.as_path())
}

fn source(loc: &Location<'_>) -> String {
    let name = loc.file().rsplit(['/', '\\']).next().unwrap_or("unknown");
    format!("{name}:{}", loc.line())
}

fn reason(raw: &str) -> &'static str {
    let msg = raw.to_ascii_lowercase();
    for (label, patterns) in [
        ("sdk_incompatible", &["incompatible tiktok sdk"][..]),
        (
            "sdk_incomplete",
            &["sdk files are missing", "layout files are unavailable"],
        ),
        ("sdk_load_failed", &["sdk verified but failed"]),
        ("timeout", &["timed out", "timeout", "deadline"]),
        (
            "disconnected",
            &[
                "disconnected",
                "not connected",
                "bridge exited",
                "broken pipe",
            ],
        ),
        (
            "permission_denied",
            &[
                "permission",
                "access denied",
                "forbidden",
                "os error 5)",
                "403",
            ],
        ),
        (
            "authentication",
            &["unauthorized", "login", "sign in", "expired", "401"],
        ),
        ("out_of_memory", &["out of memory", "allocation failed"]),
        (
            "network",
            &[
                "network",
                "socket",
                "dns",
                "connection",
                "econn",
                "fetch failed",
            ],
        ),
        ("not_found", &["not found", "no such file", "os error 2)"]),
        ("invalid_input", &["invalid", "malformed"]),
        ("unsupported", &["not supported", "unsupported"]),
        ("encoder", &["encoder", "nvenc", "amf", "qsv"]),
        ("device", &["device", "camera", "gpu"]),
        (
            "unavailable",
            &["unavailable", "not ready", "not installed"],
        ),
    ] {
        if patterns.iter().any(|s| msg.contains(s)) {
            return label;
        }
    }
    "failed"
}

fn error_record(component: &str, raw: &str, loc: &Location<'_>) -> String {
    format!("ERROR {component} {} {}", reason(raw), source(loc))
}
#[track_caller]
pub fn error(component: &'static str, raw: &str) {
    if let Some(log) = LOG.get() {
        log.write(error_record(component, raw, Location::caller()), true);
    }
}

fn safe_method(method: &str) -> &str {
    if method.len() <= 64
        && method
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_'))
    {
        method
    } else {
        "unknown"
    }
}
#[track_caller]
pub(crate) fn rpc_error(method: &str, raw: &str) {
    if let Some(log) = LOG.get() {
        // The method is a program identifier. Never include parameters or response text.
        let method = safe_method(method);
        log.write(
            format!(
                "ERROR bridge/{method} {} {}",
                reason(raw),
                source(Location::caller())
            ),
            true,
        );
    }
}

/// Memory Guard passes only counters and fixed labels, never process names or paths.
/// Only fixed labels and numeric counters from the LIVE monitor.
pub fn live_sample(metrics: &str) {
    if let Some(log) = LOG.get() {
        log.write(format!("LIVE {}", metrics.trim_end()), false);
    }
}

use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Clone, Copy)]
#[repr(u8)]
pub enum Phase {
    Waiting,
    Input,
    Workers,
    Widgets,
    Preview,
    Docks,
    Feed,
    Canvas,
    Dialogs,
    History,
    Shutdown,
    Snapshot,
    Processes,
    Gpu,
    MemoryLog,
    Compose,
    OpenSurface,
    Ring,
    Map,
    Scale,
    Copy,
    Publish,
    Release,
    Upload,
}
const PHASES: &[&str] = &[
    "waiting",
    "input",
    "workers",
    "widgets",
    "preview",
    "docks",
    "feed",
    "canvas",
    "dialogs",
    "history",
    "shutdown",
    "snapshot",
    "processes",
    "gpu",
    "memory_log",
    "compose",
    "d3d_open",
    "d3d_ring",
    "d3d_map",
    "scale_unmap",
    "d3d_copy",
    "publish",
    "release",
    "upload",
];
static UI: AtomicU64 = AtomicU64::new(0);
static RENDER: AtomicU64 = AtomicU64::new(0);
static FRAMES: AtomicU64 = AtomicU64::new(0);
pub fn render_phase(phase: Phase) {
    if matches!(phase, Phase::Publish) {
        FRAMES.fetch_add(1, Ordering::Relaxed);
    }
    advance(&RENDER, phase)
}
static GUARD: AtomicU64 = AtomicU64::new(0);
fn advance(counter: &AtomicU64, phase: Phase) {
    // One writer per counter. Preserve a generation even when consecutive samples see the same phase.
    counter.store(
        (counter.load(Ordering::Relaxed) & !255).wrapping_add(256) | phase as u64,
        Ordering::Relaxed,
    );
}
pub fn ui_phase(phase: Phase) {
    advance(&UI, phase)
}
pub fn guard_phase(phase: Phase) {
    advance(&GUARD, phase)
}
#[derive(Default)]
struct Calls {
    next: u64,
    finished: u64,
    slow: u64,
    longest_ms: u128,
    last: String,
    pending: Vec<(u64, String, Instant)>,
}
static CALLS: OnceLock<Mutex<Calls>> = OnceLock::new();
pub(crate) fn rpc_begin(method: &str) -> Option<u64> {
    LOG.get()?;
    let mut calls = CALLS.get_or_init(Default::default).lock().ok()?;
    if calls.pending.len() >= 64 {
        return None;
    }
    calls.next = calls.next.wrapping_add(1);
    let id = calls.next;
    calls
        .pending
        .push((id, safe_method(method).to_owned(), Instant::now()));
    Some(id)
}
pub(crate) fn rpc_done(id: Option<u64>) {
    if let Some(id) = id
        && let Some(table) = CALLS.get()
        && let Ok(mut calls) = table.lock()
        && let Some(i) = calls.pending.iter().position(|v| v.0 == id)
    {
        let (_, name, start) = calls.pending.swap_remove(i);
        let ms = start.elapsed().as_millis();
        calls.finished += 1;
        if ms >= 500 {
            calls.slow += 1;
        }
        if ms >= calls.longest_ms {
            calls.last = name;
            calls.longest_ms = ms;
        }
    }
}
fn call_summary() -> String {
    let Some(mut calls) = CALLS.get().and_then(|v| v.try_lock().ok()) else {
        return String::new();
    };
    let mut summary = format!(
        " rpc_done={} slow_500ms={} longest={}/{}ms pending={}",
        calls.finished,
        calls.slow,
        calls.last,
        calls.longest_ms,
        calls.pending.len()
    );
    calls.finished = 0;
    calls.slow = 0;
    calls.last.clear();
    calls.longest_ms = 0;
    calls.pending.sort_by_key(|v| v.2);
    for (_, name, start) in calls.pending.iter().take(4) {
        summary.push_str(&format!(" {name}/{}ms", start.elapsed().as_millis()));
    }
    summary
}
fn stage(value: u64) -> &'static str {
    PHASES[(value & 255) as usize]
}
fn watchdog() {
    let Some(log) = LOG.get() else { return };
    let mut last = [0; 3];
    let mut changed = [Instant::now(); 3];
    let mut reported = Instant::now();
    let mut stalled = false;
    loop {
        std::thread::sleep(Duration::from_secs(2));
        let now = Instant::now();
        let sample = [
            UI.load(Ordering::Relaxed),
            GUARD.load(Ordering::Relaxed),
            RENDER.load(Ordering::Relaxed),
        ];
        for i in 0..3 {
            if sample[i] != last[i] {
                changed[i] = now;
            }
        }
        let age = changed.map(|v| now.duration_since(v).as_secs());
        let blocked = (stage(sample[0]) != "waiting" && age[0] >= 4)
            || (stage(sample[1]) != "waiting" && age[1] >= 8)
            || (stage(sample[2]) != "waiting" && age[2] >= 4);
        if blocked != stalled || now.duration_since(reported).as_secs() >= 10 {
            log.write(format!("TRACE interval_ms={} ui={} unchanged_s={} guard={} guard_unchanged_s={} render={} render_unchanged_s={} frames_processed={} stalled={}{}", now.duration_since(reported).as_millis(),stage(sample[0]),age[0],stage(sample[1]),age[1],stage(sample[2]),age[2],FRAMES.swap(0,Ordering::Relaxed),blocked,call_summary()),false);
            reported = now;
            stalled = blocked;
        }
        last = sample;
    }
}

pub fn heartbeat(seconds: u64, ticks: u64, idle: bool) {
    if let Some(log) = LOG.get() {
        log.write(
            format!("HEARTBEAT interval_s={seconds} ui_updates={ticks} preview_idle={idle}"),
            false,
        );
    }
}

pub fn memory_sample(metrics: &str) {
    if let Some(log) = LOG.get() {
        log.write(format!("MEMORY {}", metrics.trim_end()), false);
    }
}

impl Log {
    fn write(&self, mut line: String, filter: bool) {
        let Ok(mut recent) = self.recent.lock() else {
            return;
        };
        if filter {
            let now = Instant::now();
            if let Some(i) = recent.iter().position(|(key, _, _)| key == &line) {
                let (_, since, n) = &mut recent[i];
                if now.duration_since(*since) < WINDOW {
                    *n = n.saturating_add(1);
                    return;
                }
                *since = now;
                if *n > 0 {
                    line.push_str(&format!(" suppressed={n}"));
                    *n = 0;
                }
            } else {
                if recent.len() >= 32 {
                    recent.pop_front();
                }
                recent.push_back((line.clone(), now, 0));
            }
        }
        let _ = append(&self.path, &line, LIMIT);
    }
}

fn utc(seconds: u64) -> String {
    let mut days = seconds / 86400;
    let mut year = 1970u64;
    let leap = |y: u64| y.is_multiple_of(4) && (!y.is_multiple_of(100) || y.is_multiple_of(400));
    while days >= 365 + u64::from(leap(year)) {
        days -= 365 + u64::from(leap(year));
        year += 1;
    }
    let mut month = 1;
    for n in [
        31,
        28 + u64::from(leap(year)),
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ] {
        if days < n {
            break;
        }
        days -= n;
        month += 1;
    }
    format!(
        "{year:04}-{month:02}-{:02}T{:02}:{:02}:{:02}Z",
        days + 1,
        seconds / 3600 % 24,
        seconds / 60 % 60,
        seconds % 60
    )
}

fn session_path(data: &Path) -> PathBuf {
    let dir = data.join("logs").join("Studio-Lite");
    let old = data.join("studio-lite.log");
    let path = dir.join("studio-lite.log");
    if fs::create_dir_all(&dir).is_err() {
        return old;
    }
    let legacy = dir.join("studio-lite-legacy.log");
    if old.is_file() && !legacy.exists() {
        let _ = fs::rename(&old, legacy);
    }
    // A locked file should not prevent startup or erase earlier diagnostics.
    if path.is_file() {
        let _ = archive(&path);
    }
    path
}

fn is_archive(name: &str) -> bool {
    let pattern = b"studio-lite-0000-00-00T00-00-00Z-000.log";
    name.len() == pattern.len()
        && name.bytes().zip(pattern).all(|(a, b)| {
            if *b == b'0' {
                a.is_ascii_digit()
            } else {
                a == *b
            }
        })
}

fn archive(path: &Path) -> io::Result<()> {
    let meta = fs::metadata(path)?;
    if meta.len() == 0 {
        return Ok(());
    }
    let dir = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let modified = meta.modified().unwrap_or_else(|_| SystemTime::now());
    let stamp = utc(modified
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs())
    .replace(':', "-");
    let prefix = format!("studio-lite-{stamp}-");
    let mut files: Vec<_> = fs::read_dir(dir)?
        .flatten()
        .filter(|e| {
            e.file_type().is_ok_and(|t| t.is_file()) && is_archive(&e.file_name().to_string_lossy())
        })
        .map(|e| e.path())
        .collect();
    files.sort();
    // Advance the suffix even after pruning the oldest file in the same second.
    let next = files
        .iter()
        .rev()
        .find_map(|p| {
            p.file_name()?
                .to_str()?
                .strip_prefix(&prefix)?
                .strip_suffix(".log")?
                .parse::<usize>()
                .ok()
        })
        .map_or(0, |n| n + 1);
    let dest = (next..1000)
        .map(|i| dir.join(format!("{prefix}{i:03}.log")))
        .find(|p| !p.exists())
        .ok_or(io::ErrorKind::AlreadyExists)?;
    fs::rename(path, dest)?;
    for file in files.iter().take(files.len().saturating_sub(HISTORY - 1)) {
        let _ = fs::remove_file(file);
    }
    Ok(())
}

fn append(path: &Path, line: &str, limit: u64) -> io::Result<()> {
    let seconds = SystemTime::UNIX_EPOCH
        .elapsed()
        .unwrap_or_default()
        .as_secs();
    let record = format!("{} {line}\n", utc(seconds));
    if record.len() as u64 > limit {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    if fs::metadata(path).is_ok_and(|m| m.len().saturating_add(record.len() as u64) > limit) {
        archive(path)?;
    }
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(record.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn error_record_contains_location_without_raw_credentials() {
        let record = error_record(
            "live/chat",
            "timeout cookie=secret stream_key=private",
            Location::caller(),
        );
        assert!(record.starts_with("ERROR live/chat timeout diagnostic_log.rs:"));
        assert!(!record.contains("secret") && !record.contains("private"));
    }
    #[test]
    fn restart_preserves_legacy_and_prunes_only_owned_archives() {
        let data = std::env::temp_dir().join(format!(
            "ttl-history-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir_all(&data).unwrap();
        fs::write(data.join("studio-lite.log"), "old sessions").unwrap();
        let path = session_path(&data);
        let dir = path.parent().unwrap();
        let other = dir.join("studio-lite-user.log");
        fs::write(&other, "user file").unwrap();
        for i in 0..25 {
            append(&session_path(&data), &format!("session {i}"), LIMIT).unwrap();
        }
        assert!(fs::read_to_string(&path).unwrap().ends_with("session 24\n"));
        assert_eq!(
            fs::read_to_string(dir.join("studio-lite-legacy.log")).unwrap(),
            "old sessions"
        );
        assert_eq!(fs::read_to_string(other).unwrap(), "user file");
        assert_eq!(fs::read_dir(dir).unwrap().count(), HISTORY + 3);
        let mut archives = fs::read_dir(dir)
            .unwrap()
            .flatten()
            .filter(|e| is_archive(&e.file_name().to_string_lossy()))
            .map(|e| e.path())
            .collect::<Vec<_>>();
        archives.sort();
        for (file, i) in archives.iter().zip(4..24) {
            assert!(
                fs::read_to_string(file)
                    .unwrap()
                    .ends_with(&format!("session {i}\n"))
            );
        }
        for e in fs::read_dir(dir).unwrap().flatten() {
            fs::remove_file(e.path()).unwrap();
        }
        fs::remove_dir(dir).unwrap();
        fs::remove_dir(data.join("logs")).unwrap();
        fs::remove_dir(data).unwrap();
    }

    #[test]
    fn recovery_log_keeps_only_time_and_known_event_categories() {
        let xml = "<EventID Qualifiers='0'>4101</EventID><TimeCreated SystemTime='2026-12-20T01:20:30.123Z'/><Computer>private</Computer></System>";
        assert_eq!(
            recovery_line(xml).as_deref(),
            Some("WINDOWS previous_24h=display-recovery id=4101 at=2026-12-20T01:20:30Z")
        );
        assert!(recovery_line(&xml.replace("4101", "123")).is_none());
        assert!(recovery_line(&xml.replace("2026", "name")).is_none());
    }

    #[test]
    fn watchdog_tracks_progress_and_excludes_rpc_parameters() {
        let local = AtomicU64::new(0);
        advance(&local, Phase::Map);
        let first = local.load(Ordering::Relaxed);
        advance(&local, Phase::Map);
        let second = local.load(Ordering::Relaxed);
        assert_ne!(first, second);
        assert_eq!(stage(second), "d3d_map");
        assert_eq!(stage(Phase::Upload as u64), "upload");
        assert_eq!(safe_method("scene.sync"), "scene.sync");
        assert_eq!(safe_method("room?key=private"), "unknown");
    }
    #[test]
    fn safe_categories_and_dates() {
        assert_eq!(
            reason("network timeout cookie=sessionSecret rtmp://example/key"),
            "timeout"
        );
        assert_eq!(reason("token=private"), "failed");
        assert_eq!(utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc(951782400), "2000-02-29T00:00:00Z");
    }
    #[test]
    fn bounded_archives_preserve_all_records_and_suppress_duplicates() {
        let dir = std::env::temp_dir().join(format!(
            "ttl-log-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let log = Log {
            path: dir.join("studio-lite.log"),
            recent: Mutex::default(),
        };
        for i in 0..100 {
            append(&log.path, &format!("ERROR capture event={i}"), 512).unwrap();
        }
        let text = fs::read_to_string(&log.path).unwrap();
        assert!(text.len() <= 512 && text.ends_with("event=99\n"));
        for _ in 0..100 {
            log.write("ERROR repeated".into(), true);
        }
        log.write("ERROR different".into(), true);
        let text = fs::read_to_string(&log.path).unwrap();
        assert_eq!(text.matches("ERROR repeated").count(), 1);
        assert!(text.contains("ERROR different"));
        let mut records = String::new();
        for entry in fs::read_dir(&dir).unwrap().flatten() {
            records.push_str(&fs::read_to_string(entry.path()).unwrap());
            fs::remove_file(entry.path()).unwrap();
        }
        for i in 0..100 {
            assert_eq!(records.matches(&format!("event={i}\n")).count(), 1);
        }
        fs::remove_dir(dir).unwrap();
    }
}

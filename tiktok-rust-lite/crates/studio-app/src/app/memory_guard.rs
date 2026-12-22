//! Passive monitoring only. The preview scheduler and worker share the pressure signal.

// The existing memory worker samples this counter without querying the GPU.
static UI_TICKS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static PREVIEW_IDLE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub(super) fn ui_tick(idle: bool) {
    PREVIEW_IDLE.store(idle, std::sync::atomic::Ordering::Relaxed);
    UI_TICKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

#[cfg(any(windows, test))]
fn idle_for_five_minutes(now: u32, last_input: u32) -> bool {
    let elapsed = now.wrapping_sub(last_input);
    // GetLastInputInfo can briefly be ahead of the current tick count.
    (300_000..=i32::MAX as u32).contains(&elapsed)
}

#[test]
fn desktop_idle_threshold_handles_clock_wrap() {
    assert!(!idle_for_five_minutes(299999, 0));
    assert!(idle_for_five_minutes(300000, 0));
    assert!(idle_for_five_minutes(250000, u32::MAX - 50000));
    assert!(!idle_for_five_minutes(2000, 2001));
}

#[cfg(windows)]
pub(super) fn desktop_idle() -> bool {
    #[repr(C)]
    struct LastInput {
        size: u32,
        tick: u32,
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetLastInputInfo(input: *mut LastInput) -> i32;
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetTickCount() -> u32;
    }
    let mut input = LastInput {
        size: std::mem::size_of::<LastInput>() as u32,
        tick: 0,
    };
    // SAFETY: the caller provides the full LASTINPUTINFO and reads only its time.
    unsafe {
        GetLastInputInfo(&mut input) != 0 && idle_for_five_minutes(GetTickCount(), input.tick)
    }
}

#[cfg(not(windows))]
pub(super) fn desktop_idle() -> bool {
    false
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(super) enum Pressure {
    Normal,
    High,
    Critical,
}

pub(super) fn total_system_ram_bytes() -> u64 {
    #[cfg(windows)]
    {
        monitor::total_ram()
    }
    #[cfg(not(windows))]
    {
        0
    }
}

#[derive(Clone)]
pub(super) struct MemoryGuard {
    #[cfg(windows)]
    watch: std::sync::Arc<monitor::Watch>,
}

impl MemoryGuard {
    pub(super) fn start() -> Self {
        Self {
            #[cfg(windows)]
            watch: monitor::Watch::start(),
        }
    }

    pub(super) fn sample_mib(&self) -> Option<(u64, u64, u64)> {
        #[cfg(windows)]
        {
            *self.watch.latest.lock().ok()?
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    pub(super) fn pressure(&self) -> Pressure {
        #[cfg(windows)]
        {
            self.watch.pressure()
        }
        #[cfg(not(windows))]
        {
            Pressure::Normal
        }
    }
}

#[cfg(any(windows, test))]
const MIB: u64 = 1024 * 1024;

// Private commit indicates cache growth, not physical exhaustion. Only low available
// physical memory can trigger Critical, and even that threshold is capped on big PCs.
#[cfg(any(windows, test))]
fn classify(previous: Pressure, editor: u64, tree: u64, total: u64, available: u64) -> Pressure {
    let low =
        |percent: u64, cap: u64| total != 0 && available <= (total * percent / 100).min(cap * MIB);
    if low(5, 768) || (previous == Pressure::Critical && low(8, 1280)) {
        return Pressure::Critical;
    }
    let (editor_mib, tree_percent, system_low) = if previous != Pressure::Normal {
        (330, 20, low(15, 3072))
    } else {
        (400, 25, low(10, 2048))
    };
    let large_tree = total != 0 && tree >= total * tree_percent / 100;
    if editor >= editor_mib * MIB || large_tree || system_low {
        Pressure::High
    } else {
        Pressure::Normal
    }
}

#[cfg(any(windows, test))]
struct Member<T> {
    pid: u32,
    parent: u32,
    created: u64,
    data: T,
}

// Toolhelp has one row per PID, in no particular order. Walk outwards from this
// editor only. A child cannot predate its parent or be born after our snapshot.
#[cfg(any(windows, test))]
fn collect_tree<T>(
    tree: &mut Vec<Member<T>>,
    root: u32,
    cutoff: u64,
    edges: &[(u32, u32)],
    mut open: impl FnMut(u32, u32) -> Option<Member<T>>,
) {
    let Some(editor) = open(root, 0) else { return };
    tree.push(editor);
    let mut i = 0;
    while i < tree.len() {
        for &(pid, parent) in edges {
            if parent == tree[i].pid
                && pid != root
                && !tree.iter().any(|member| member.pid == pid)
                && let Some(child) = open(pid, parent)
                && (tree[i].created..=cutoff).contains(&child.created)
            {
                tree.push(child);
            }
        }
        i += 1;
    }
}

#[cfg(windows)]
mod monitor {
    use super::{Member, Pressure, classify, collect_tree};
    use std::ffi::{CStr, c_char};
    use std::fmt::Write as _;

    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicU8, Ordering};
    use std::sync::{Arc, Mutex, Weak, mpsc};
    use std::time::{Duration, Instant};
    use windows::Win32::Foundation::{ERROR_SUCCESS, FILETIME, GetLastError, HANDLE, SetLastError};
    use windows::Win32::System::Threading::{
        GetProcessHandleCount, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows::core::Owned;

    const INTERVAL: Duration = Duration::from_secs(15);
    const LOG_INTERVAL: Duration = Duration::from_secs(600);
    const LOG_LIMIT: usize = 256 * 1024;

    pub(super) struct Watch {
        level: AtomicU8,
        pub(super) latest: Mutex<Option<(u64, u64, u64)>>,
        // The last guard disconnects recv_timeout immediately. Never join on the UI
        // thread: a driver counter or a write may still be completing in the worker.
        _lifetime: mpsc::Sender<()>,
    }

    impl Watch {
        pub(super) fn start() -> Arc<Self> {
            static CURRENT: Mutex<Weak<Watch>> = Mutex::new(Weak::new());
            let mut current = CURRENT.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(watch) = current.upgrade() {
                return watch;
            }
            let (tx, rx) = mpsc::channel();
            let watch = Arc::new(Self {
                latest: Mutex::new(None),
                level: AtomicU8::new(Pressure::Normal as u8),
                _lifetime: tx,
            });
            *current = Arc::downgrade(&watch);
            let weak = current.clone();
            let _ = std::thread::Builder::new()
                .name("ttl-memory-guard".into())
                .spawn(move || run(weak, rx));
            watch
        }

        pub(super) fn pressure(&self) -> Pressure {
            match self.level.load(Ordering::Relaxed) {
                x if x == Pressure::Critical as u8 => Pressure::Critical,
                x if x == Pressure::High as u8 => Pressure::High,
                _ => Pressure::Normal,
            }
        }
    }

    fn run(watch: Weak<Watch>, stop: mpsc::Receiver<()>) {
        crate::win_preview::set_current_thread_below_normal();

        let mut last_detail = Instant::now();
        let mut last_heartbeat = Instant::now();
        let mut last_ticks = 0;
        let mut last_log = None;
        let mut previous = Pressure::Normal;
        let mut previous_count = 0;
        let mut edges = Vec::new();
        let mut tree = Vec::new();
        let mut text = String::new();
        let mut gpu = GpuQuery::open();
        while watch.strong_count() != 0 {
            let start = Instant::now();
            if last_heartbeat.elapsed() >= Duration::from_secs(30) {
                let ticks = super::UI_TICKS.load(Ordering::Relaxed);
                studio_core::diagnostic_log::heartbeat(
                    start.duration_since(last_heartbeat).as_secs(),
                    ticks.wrapping_sub(last_ticks),
                    super::PREVIEW_IDLE.load(Ordering::Relaxed),
                );
                last_ticks = ticks;
                last_heartbeat = start;
            }
            use studio_core::diagnostic_log::{Phase, guard_phase};
            guard_phase(Phase::Snapshot);
            let cutoff = snapshot(&mut edges);
            guard_phase(Phase::Processes);
            collect_tree(&mut tree, std::process::id(), cutoff, &edges, process);
            let mut ram = MemoryStatus {
                length: size_of::<MemoryStatus>() as u32,
                ..Default::default()
            };
            // SAFETY: dwLength identifies the complete writable MEMORYSTATUSEX.
            if unsafe { GlobalMemoryStatusEx(&mut ram) } == 0 {
                ram = MemoryStatus::default();
            }
            let editor = tree.first().and_then(|p| p.data.private).unwrap_or(0);
            let private = tree.iter().filter_map(|p| p.data.private).sum();
            let level = classify(previous, editor, private, ram.total, ram.available);
            if let Some(owner) = watch.upgrade() {
                owner.level.store(level as u8, Ordering::Relaxed);
                if let Ok(mut slot) = owner.latest.lock() {
                    *slot = (ram.total != 0
                        && !tree.is_empty()
                        && tree.iter().all(|p| p.data.private.is_some()))
                    .then_some((editor >> 20, private >> 20, ram.available >> 20));
                }
            } else {
                break;
            }
            // The engine and renderers usually start after the first sample.
            // GPU counters are diagnostic only, not part of the RAM thresholds.
            if (level != previous
                || tree.len() != previous_count
                || last_log.is_none_or(|t| start - t >= LOG_INTERVAL))
                && watch.strong_count() != 0
            {
                if let Some(query) = &mut gpu {
                    guard_phase(Phase::Gpu);
                    query.sample(&mut tree);
                }
                guard_phase(Phase::MemoryLog);
                log_sample(&mut text, level, &ram, private, &tree);
                last_log = Some(start);
            }
            if start.duration_since(last_detail) >= Duration::from_secs(120) {
                guard_phase(Phase::MemoryLog);
                text.clear();
                let _ = write!(
                    text,
                    "processes={} pid:cpu_total_ms:private_mib:handles",
                    tree.len()
                );
                for p in tree.iter().take(32) {
                    let _ = write!(
                        text,
                        " {}:{}:{}:{}",
                        p.pid,
                        p.data.cpu_ms,
                        Metric(p.data.private.map(|v| v >> 20)),
                        Metric(p.data.handles)
                    );
                }
                studio_core::diagnostic_log::memory_sample(&text);
                last_detail = start;
            }
            previous = level;
            previous_count = tree.len();
            tree.clear(); // Close process handles before sleeping.
            guard_phase(Phase::Waiting);
            let delay = INTERVAL.saturating_sub(start.elapsed());
            if !matches!(
                stop.recv_timeout(delay),
                Err(mpsc::RecvTimeoutError::Timeout)
            ) {
                break;
            }
        }
    }

    pub(super) fn total_ram() -> u64 {
        let mut ram = MemoryStatus {
            length: size_of::<MemoryStatus>() as u32,
            ..Default::default()
        };
        // SAFETY: `ram.length` matches `size_of::<MemoryStatus>()` for `GlobalMemoryStatusEx`.
        if unsafe { GlobalMemoryStatusEx(&mut ram) } == 0 {
            0
        } else {
            ram.total
        }
    }

    #[repr(C)]
    #[derive(Default)]
    struct MemoryStatus {
        length: u32,
        load: u32,
        total: u64,
        available: u64,
        pagefile_virtual_and_extended: [u64; 5],
    }

    #[repr(C)]
    #[derive(Default)]
    struct ProcessMemoryCountersEx {
        size: u32,
        page_faults: u32,
        peak_working_set: usize,
        working_set: usize,
        quotas_and_pagefile: [usize; 6],
        private: usize,
    }

    #[repr(C)]
    struct ProcessEntry32W {
        size: u32,
        usage: u32,
        pid: u32,
        heap: usize,
        module: u32,
        threads: u32,
        parent: u32,
        priority: i32,
        flags: u32,
        exe: [u16; 260],
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalMemoryStatusEx(status: *mut MemoryStatus) -> i32;
        fn K32GetProcessMemoryInfo(h: HANDLE, info: *mut ProcessMemoryCountersEx, size: u32)
        -> i32;
        fn GetSystemTimeAsFileTime(time: *mut FILETIME);
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> HANDLE;
        fn Process32FirstW(snapshot: HANDLE, entry: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(snapshot: HANDLE, entry: *mut ProcessEntry32W) -> i32;
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetGuiResources(process: HANDLE, flags: u32) -> u32;
    }

    fn ticks(time: FILETIME) -> u64 {
        (u64::from(time.dwHighDateTime) << 32) | u64::from(time.dwLowDateTime)
    }

    fn snapshot(edges: &mut Vec<(u32, u32)>) -> u64 {
        const TH32CS_SNAPPROCESS: u32 = 2;
        edges.clear();
        let mut now = FILETIME::default();
        // SAFETY: ProcessEntry32W is integer-only, with the Win32 size and layout.
        // A successful snapshot is owned here until enumeration finishes.
        unsafe {
            GetSystemTimeAsFileTime(&mut now);
            let handle = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if !handle.is_invalid() {
                let handle = Owned::new(handle);
                let mut entry: ProcessEntry32W = std::mem::zeroed();
                entry.size = size_of::<ProcessEntry32W>() as u32;
                let mut ok = Process32FirstW(*handle, &mut entry);
                while ok != 0 {
                    edges.push((entry.pid, entry.parent));
                    ok = Process32NextW(*handle, &mut entry);
                }
            }
        }
        ticks(now)
    }

    struct Usage {
        // Keep the PID pinned through the PDH query, not between samples.
        _handle: Owned<HANDLE>,
        cpu_ms: u64,
        private: Option<u64>,
        working_set: Option<u64>,
        handles: Option<u64>,
        gdi: Option<u64>,
        gpu: [Option<u64>; 2],
    }

    fn process(pid: u32, parent: u32) -> Option<Member<Usage>> {
        let mut created = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        let mut mem = ProcessMemoryCountersEx {
            size: size_of::<ProcessMemoryCountersEx>() as u32,
            ..Default::default()
        };
        let mut handles = 0;
        // SAFETY: query-only, owned handle; output pointers reference live locals
        // with the size and layout expected by their respective functions.
        unsafe {
            let h = Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?);
            GetProcessTimes(*h, &mut created, &mut exit, &mut kernel, &mut user).ok()?;
            let measured = K32GetProcessMemoryInfo(*h, &mut mem, mem.size) != 0;
            let counted = GetProcessHandleCount(*h, &mut handles).is_ok();
            SetLastError(ERROR_SUCCESS);
            let gdi = GetGuiResources(*h, 0);
            Some(Member {
                pid,
                parent,
                created: ticks(created),
                data: Usage {
                    _handle: h,
                    cpu_ms: ticks(kernel).saturating_add(ticks(user)) / 10000,
                    private: measured.then_some(mem.private as u64),
                    working_set: measured.then_some(mem.working_set as u64),
                    handles: counted.then_some(u64::from(handles)),
                    gdi: (gdi != 0 || GetLastError() == ERROR_SUCCESS).then_some(u64::from(gdi)),
                    gpu: [None; 2],
                },
            })
        }
    }

    // PDH GPU Process Memory instances identify both PID and adapter. Aggregate
    // adapters per PID but never add dedicated or shared GPU usage to RAM.
    #[repr(C)]
    struct LargeValue {
        status: u32,
        value: i64,
    }

    #[repr(C)]
    struct CounterItem {
        name: *const c_char,
        value: LargeValue,
    }

    #[link(name = "pdh")]
    unsafe extern "system" {
        fn PdhOpenQueryA(source: *const c_char, user: usize, query: *mut isize) -> u32;
        fn PdhCloseQuery(query: isize) -> u32;
        fn PdhAddEnglishCounterA(
            query: isize,
            path: *const c_char,
            user: usize,
            counter: *mut isize,
        ) -> u32;
        fn PdhCollectQueryData(query: isize) -> u32;
        fn PdhGetFormattedCounterArrayA(
            counter: isize,
            format: u32,
            bytes: *mut u32,
            count: *mut u32,
            items: *mut CounterItem,
        ) -> u32;
    }

    struct GpuQuery {
        query: isize,
        counters: [isize; 2],
        buffer: Vec<CounterItem>,
    }

    impl Drop for GpuQuery {
        fn drop(&mut self) {
            // SAFETY: closing this owned query also releases its counters.
            unsafe { PdhCloseQuery(self.query) };
        }
    }

    impl GpuQuery {
        fn open() -> Option<Self> {
            let mut query = 0;
            // SAFETY: null selects local real-time data. The out pointer is valid.
            if unsafe { PdhOpenQueryA(null(), 0, &mut query) } != 0 {
                return None;
            }
            let mut gpu = Self {
                query,
                counters: [0; 2],
                buffer: Vec::new(),
            };
            let paths = [
                c"\\GPU Process Memory(*)\\Dedicated Usage",
                c"\\GPU Process Memory(*)\\Shared Usage",
            ];
            for (counter, path) in gpu.counters.iter_mut().zip(paths) {
                // SAFETY: live query, static C strings and writable counter slots.
                if unsafe { PdhAddEnglishCounterA(query, path.as_ptr(), 0, counter) } != 0 {
                    *counter = 0;
                }
            }
            (gpu.counters != [0; 2]).then_some(gpu)
        }

        fn sample(&mut self, tree: &mut [Member<Usage>]) {
            const PDH_MORE_DATA: u32 = 0x8000_07d2;
            const LARGE_NOSCALE: u32 = 0x400 | 0x1000;
            // SAFETY: query and counters are live. Size the aligned storage in
            // bytes, then read only the initialized items and their PDH-owned
            // NUL-terminated instance names before reusing the storage.
            unsafe {
                if PdhCollectQueryData(self.query) != 0 {
                    return;
                }
                for (slot, counter) in self.counters.into_iter().enumerate() {
                    if counter == 0 {
                        continue;
                    }
                    let mut bytes = 0;
                    let mut count = 0;
                    let read = |bytes: &mut u32, count: &mut u32, items| {
                        PdhGetFormattedCounterArrayA(counter, LARGE_NOSCALE, bytes, count, items)
                    };
                    if read(&mut bytes, &mut count, null_mut()) != PDH_MORE_DATA {
                        continue;
                    }
                    self.buffer
                        .reserve((bytes as usize).div_ceil(size_of::<CounterItem>()));
                    let items = self.buffer.as_mut_ptr();
                    if read(&mut bytes, &mut count, items) != 0 {
                        continue;
                    }
                    for item in std::slice::from_raw_parts(items, count as usize) {
                        // PDH_CSTATUS_VALID_DATA and PDH_CSTATUS_NEW_DATA only.
                        if item.value.status > 1 || item.value.value < 0 || item.name.is_null() {
                            continue;
                        }
                        let name = CStr::from_ptr(item.name);
                        if let Ok(name) = name.to_str()
                            && let Some(pid) = super::gpu_pid(name)
                            && let Some(p) = tree.iter_mut().find(|p| p.pid == pid)
                        {
                            *p.data.gpu[slot].get_or_insert(0) += item.value.value as u64;
                        }
                    }
                }
            }
            // PDH counter arrays can exceed 100 KB and are only sampled once per LOG_INTERVAL.
            self.buffer = Vec::new();
        }
    }

    struct Metric(Option<u64>);

    impl std::fmt::Display for Metric {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self.0 {
                Some(n) => n.fmt(f),
                None => f.write_str("-"),
            }
        }
    }

    fn log_sample(
        text: &mut String,
        level: Pressure,
        ram: &MemoryStatus,
        private: u64,
        tree: &[Member<Usage>],
    ) {
        let resident: u64 = tree.iter().filter_map(|p| p.data.working_set).sum();
        let measured = tree.iter().filter(|p| p.data.private.is_some()).count();
        text.clear();
        let _ = writeln!(
            text,
            "pressure={level:?} editor_pid={} measured={measured}/{} tree_private_bytes={private} tree_working_set_sum_bytes={resident} physical_available_bytes={} physical_total_bytes={}",
            std::process::id(),
            tree.len(),
            Metric((ram.total != 0).then_some(ram.available)),
            Metric((ram.total != 0).then_some(ram.total)),
        );
        for p in tree {
            let start = text.len();
            let u = &p.data;
            let _ = writeln!(
                text,
                "  pid={} parent={} private_bytes={} working_set_bytes={} gdi_objects={} handles={} gpu_dedicated_bytes={} gpu_shared_bytes={}",
                p.pid,
                p.parent,
                Metric(u.private),
                Metric(u.working_set),
                Metric(u.gdi),
                Metric(u.handles),
                Metric(u.gpu[0]),
                Metric(u.gpu[1]),
            );
            if text.len() > LOG_LIMIT {
                text.truncate(start);
                break;
            }
        }
        studio_core::diagnostic_log::memory_sample(text);
        text.clear();
        if text.capacity() > 16 * 1024 {
            text.shrink_to(16 * 1024);
        }
    }
}

#[cfg(any(windows, test))]
fn gpu_pid(instance: &str) -> Option<u32> {
    let (pid, _) = instance.strip_prefix("pid_")?.split_once('_')?;
    pid.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::{MIB, Member, Pressure::*, classify, collect_tree, gpu_pid};

    #[test]
    fn private_growth_can_only_raise_high_and_has_a_recovery_band() {
        let sample = |last, editor: u64, tree: u64| {
            classify(last, editor * MIB, tree * MIB, 16384 * MIB, 8192 * MIB)
        };
        assert_eq!(sample(Normal, 400, 400), High);
        assert_eq!(sample(High, 380, 380), High);
        assert_eq!(sample(High, 329, 329), Normal);
        assert_eq!(sample(Normal, 100, 4096), High);
        assert_eq!(sample(High, 100, 3300), High);
        assert_eq!(sample(High, 100, 3200), Normal);
        assert_eq!(sample(Normal, 8000, 12000), High);
    }

    #[test]
    fn critical_needs_real_physical_pressure_and_recovers_without_flapping() {
        let sample = |last, free: u64| classify(last, 0, 0, 16000 * MIB, free * MIB);
        assert_eq!(sample(Normal, 1600), High);
        assert_eq!(sample(High, 768), Critical);
        assert_eq!(sample(Critical, 1000), Critical);
        assert_eq!(sample(Critical, 1300), High);
        assert_eq!(sample(High, 2500), Normal);
        assert_eq!(classify(Normal, 0, 0, 128 * 1024 * MIB, 4096 * MIB), Normal);
        assert_eq!(classify(Normal, 0, 0, 0, 0), Normal);
    }

    #[test]
    fn follows_only_the_editor_tree_and_rejects_reused_pids() {
        let edges = [(4, 3), (2, 1), (3, 2), (5, 1), (6, 3), (7, 2), (8, 7)];
        let mut tree = Vec::new();
        collect_tree(&mut tree, 2, 50, &edges, |pid, parent| {
            let created = match pid {
                6 => 25, // older than its supposed parent
                7 => 51, // PID recycled since snapshot
                _ => u64::from(pid) * 10,
            };
            Some(Member {
                pid,
                parent,
                created,
                data: 100_u64,
            })
        });
        let members: Vec<_> = tree.iter().map(|p| (p.pid, p.parent)).collect();
        assert_eq!(members, [(2, 0), (3, 2), (4, 3)]);
        assert_eq!(tree.iter().map(|p| p.data).sum::<u64>(), 300);
        assert_eq!(
            gpu_pid("pid_23_luid_0x00000000_0x11111111_phys_0"),
            Some(23)
        );
        assert_eq!(gpu_pid("pid_23x_luid_0"), None);
    }

    #[test]
    fn collect_tree_ignores_duplicate_or_cyclic_pids_with_equal_timestamps() {
        let edges = [(3, 2), (4, 3), (3, 4), (4, 3)];
        let mut tree = Vec::new();
        collect_tree(&mut tree, 2, 100, &edges, |pid, parent| {
            Some(Member {
                pid,
                parent,
                created: 10,
                data: 1_u64,
            })
        });
        let pids: Vec<u32> = tree.iter().map(|p| p.pid).collect();
        assert_eq!(pids, [2, 3, 4]);
    }
}

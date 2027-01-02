use crate::runtime_guard::check_no_conflicting_tiktok_studio;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::thread;
use std::time::{Duration, Instant};

pub const DEFAULT_TIKTOK_BASE_DIRS: &[&str] = &[
    r"C:\Program Files\TikTok LIVE Studio",
    r"C:\Program Files (x86)\TikTok LIVE Studio",
];

const STAGED_SOURCE_MARKER: &str = ".staged_source.json";
pub const ENGINE_NOT_INSTALLED_ERR: &str = "ENGINE_NOT_INSTALLED";

pub(crate) fn is_reparse_point(path: &Path) -> bool {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        std::fs::symlink_metadata(path)
            .map(|m| (m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT) != 0)
            .unwrap_or(false)
    }
    #[cfg(not(target_os = "windows"))]
    {
        std::fs::symlink_metadata(path)
            .map(|m| m.file_type().is_symlink())
            .unwrap_or(false)
    }
}

/// TikTok LIVE Studio runtime versions whose MediaSDK/webcast protocol layout is verified
/// compatible with this build.
pub const SUPPORTED_RUNTIME_VERSIONS: &[&str] = &["1.41.2"];

/// Returns `true` when `version` parses to a semver tuple present in `SUPPORTED_RUNTIME_VERSIONS`.
pub fn is_supported_runtime_version(version: &str) -> bool {
    let Some((maj, min, pat)) = parse_semver_tuple(version) else {
        return false;
    };
    let normalized = format!("{maj}.{min}.{pat}");
    SUPPORTED_RUNTIME_VERSIONS.contains(&normalized.as_str())
}

/// Validates a detected runtime version against `SUPPORTED_RUNTIME_VERSIONS`.
/// Returns the normalized version on success, or a clear human-readable mismatch message.
pub fn validate_runtime_version(detected: Option<&str>) -> Result<String, String> {
    let supported_list = SUPPORTED_RUNTIME_VERSIONS.join(", ");
    match detected.map(str::trim).filter(|s| !s.is_empty()) {
        Some(raw) => {
            if let Some((maj, min, pat)) = parse_semver_tuple(raw) {
                let norm = format!("{maj}.{min}.{pat}");
                if SUPPORTED_RUNTIME_VERSIONS.contains(&norm.as_str()) {
                    return Ok(norm);
                }
            }
            Err(format!(
                "Unsupported TikTok LIVE Studio runtime version: detected '{raw}', supported: {supported_list}"
            ))
        }
        None => Err(format!(
            "Unable to detect TikTok LIVE Studio runtime version (supported: {supported_list})"
        )),
    }
}

/// Reads the staged runtime version directly from `.runtime/resources/app/package.json`.
pub fn read_staged_package_json_version(project_root: &Path) -> Option<String> {
    let pkg_path = project_root
        .join(".runtime")
        .join("resources")
        .join("app")
        .join("package.json");
    let raw = std::fs::read_to_string(&pkg_path).ok()?;
    let val: Value = serde_json::from_str(raw.trim_start_matches('\u{feff}')).ok()?;
    let ver = val.get("version").and_then(Value::as_str)?;
    let (maj, min, pat) = parse_semver_tuple(ver)?;
    Some(format!("{maj}.{min}.{pat}"))
}

/// Returns the staged TikTok LIVE engine version recorded inside `.runtime`.
pub fn staged_runtime_version(project_root: &Path) -> Option<String> {
    let runtime_dir = project_root.join(".runtime");
    let marker_path = runtime_dir.join(STAGED_SOURCE_MARKER);
    if let Ok(raw) = std::fs::read_to_string(&marker_path)
        && let Ok(val) = serde_json::from_str::<Value>(raw.trim_start_matches('\u{feff}'))
        && let Some(ver) = val.get("version").and_then(Value::as_str)
        && let Some((maj, min, pat)) = parse_semver_tuple(ver)
    {
        return Some(format!("{maj}.{min}.{pat}"));
    }
    detect_installed_version(&runtime_dir)
}

// Older extractors could publish a partial schema that fails as soon as protobufjs
// resolves SourceInfo, before even the first device enumeration request.
fn has_device_schema(path: &Path) -> bool {
    let Ok(bytes) = std::fs::read(path) else {
        return false;
    };
    let Ok(schema) = serde_json::from_slice::<Value>(&bytes) else {
        return false;
    };
    let types = &schema["nested"];
    types["ls_source"]["nested"]["SourceInfo"]["fields"]["browserInfo"]["type"]
        == "ls_browser.CreateParam"
        && types["ls_browser"]["nested"]["CreateParam"]["fields"]
            .as_object()
            .is_some_and(|fields| !fields.is_empty())
}

/// Returns `true` when `.runtime` contains a complete, self-contained standalone engine
/// (no broken directory junctions back to `C:\Program Files\TikTok LIVE Studio`).
pub fn is_standalone_runtime_ready(project_root: &Path) -> bool {
    ready_runtime_version(project_root).is_some()
}

pub(crate) fn ready_runtime_version(project_root: &Path) -> Option<String> {
    let version = read_staged_package_json_version(project_root)?;
    (is_supported_runtime_version(&version)
        && staged_runtime_version(project_root).as_deref() == Some(version.as_str())
        && runtime_files_ready(&project_root.join(".runtime")))
    .then_some(version)
}

pub(crate) fn runtime_file_ready(path: &Path) -> bool {
    path.metadata().is_ok_and(|m| m.is_file() && m.len() > 0) && !is_reparse_point(path)
}

// Legacy engines without native Browser Source can still boot offline. Only new
// installations and explicit repairs require the additional browser binaries.
pub(crate) fn runtime_files_ready(rt: &Path) -> bool {
    let app = rt.join("resources").join("app");
    let sdk_lib = app.join("electron").join("sdk").join("lib");
    let plugins = sdk_lib.join("MediaSDK_V2/plugins");
    let required_files = [
        rt.join("TikTok LIVE Studio.exe"),
        rt.join("tt_crash_reporter_dylib.dll"),
        rt.join("main.dll"),
        app.join("bridge.js"),
        sdk_lib.join("MediaSDK_Server.exe"),
        sdk_lib.join("MediaSDK_Client.node"),
        sdk_lib.join("castmate.dll"),
        plugins.join("fav_visual_source.dll"),
        plugins.join("image_visual_source.dll"),
    ];
    if !required_files.iter().all(|p| runtime_file_ready(p)) {
        return false;
    }
    let standalone_dirs = [
        rt.to_owned(),
        rt.join("resources"),
        app.join("electron/sdk"),
        sdk_lib.clone(),
        plugins,
        rt.join("data"),
        sdk_lib.join("ttlh_module"),
        sdk_lib.join("camera"),
        sdk_lib.join("MediaSDK_V2").join("RTCSDK_RES"),
    ];
    standalone_dirs
        .iter()
        .all(|d| d.is_dir() && !is_reparse_point(d))
        && !is_reparse_point(&app)
        && has_device_schema(&app.join("proto/mediasdk_proto.json"))
}

/// Parse a `major.minor.patch` prefix (ignoring any pre-release/build suffix) into a numeric tuple
/// so versions sort semantically (`1.42.0 > 1.41.10 > 1.41.2 > 1.9.9`).
pub fn parse_semver_tuple(raw: &str) -> Option<(u32, u32, u32)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+', ' ']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next()?.parse::<u32>().ok()?;
    let patch = parts.next()?.parse::<u32>().ok()?;
    Some((major, minor, patch))
}

/// Detect the installed TikTok LIVE Studio version from `<source_dir>\resources\app\package.json`,
/// falling back to the directory basename when it contains a semver string.
pub fn detect_installed_version(source_dir: &Path) -> Option<String> {
    let pkg_path = source_dir
        .join("resources")
        .join("app")
        .join("package.json");
    if let Ok(raw) = std::fs::read_to_string(&pkg_path)
        && let Ok(val) = serde_json::from_str::<Value>(raw.trim_start_matches('\u{feff}'))
        && let Some(ver) = val.get("version").and_then(Value::as_str)
        && let Some((maj, min, pat)) = parse_semver_tuple(ver)
    {
        return Some(format!("{maj}.{min}.{pat}"));
    }

    source_dir
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(parse_semver_tuple)
        .map(|(maj, min, pat)| format!("{maj}.{min}.{pat}"))
}

fn has_tiktok_studio_exe(dir: &Path) -> bool {
    dir.join("TikTok LIVE Studio.exe").is_file()
}

/// Resolve a concrete TikTok LIVE Studio version directory from either:
/// 1) a direct version folder (`...\1.41.2`) containing `TikTok LIVE Studio.exe`,
/// 2) a root install folder (`...\TikTok LIVE Studio`) via `launcher_config.json`'s `cur_path`, or
/// 3) the highest semver version subdirectory inside the root install folder.
pub fn resolve_tiktok_version_dir_in_base(base_dir: &Path) -> Option<PathBuf> {
    if has_tiktok_studio_exe(base_dir) {
        return Some(base_dir.to_path_buf());
    }
    if !base_dir.is_dir() {
        return None;
    }

    let launcher_cfg = base_dir.join("launcher_config.json");
    if let Ok(raw) = std::fs::read_to_string(&launcher_cfg)
        && let Ok(val) = serde_json::from_str::<Value>(raw.trim_start_matches('\u{feff}'))
        && let Some(cur) = val.get("cur_path").and_then(Value::as_str)
    {
        let cur_trimmed = cur.trim();
        if !cur_trimmed.is_empty() {
            let candidate = base_dir.join(cur_trimmed);
            if has_tiktok_studio_exe(&candidate) {
                return Some(candidate);
            }
        }
    }

    let entries = std::fs::read_dir(base_dir).ok()?;
    let mut best: Option<((u32, u32, u32), String, PathBuf)> = None;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() || !has_tiktok_studio_exe(&path) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let ver_tuple = detect_installed_version(&path)
            .and_then(|v| parse_semver_tuple(&v))
            .or_else(|| parse_semver_tuple(&name))
            .unwrap_or((0, 0, 0));
        let replace = match &best {
            None => true,
            Some((best_ver, best_name, _)) => {
                (ver_tuple, name.as_str()) > (*best_ver, best_name.as_str())
            }
        };
        if replace {
            best = Some((ver_tuple, name, path));
        }
    }
    best.map(|(_, _, p)| p)
}

/// Auto-detect the locally installed TikTok LIVE Studio version directory.
/// Honors `TTL_SOURCE_DIR` (accepting either the root install directory or a specific version folder)
/// before scanning standard Windows installation directories.
pub fn resolve_tiktok_install_dir() -> Result<PathBuf, String> {
    if let Ok(custom) = std::env::var("TTL_SOURCE_DIR") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            let custom_path = PathBuf::from(trimmed);
            return resolve_tiktok_version_dir_in_base(&custom_path).ok_or_else(|| {
                format!(
                    "TikTok LIVE Studio executable not found inside TTL_SOURCE_DIR ({})",
                    custom_path.display()
                )
            });
        }
    }

    let mut roots: Vec<PathBuf> = DEFAULT_TIKTOK_BASE_DIRS.iter().map(PathBuf::from).collect();
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA")
        && !local_app_data.trim().is_empty()
    {
        let base = PathBuf::from(local_app_data);
        roots.push(base.join("Programs").join("TikTok LIVE Studio"));
        roots.push(base.join("TikTok LIVE Studio"));
    }

    for root in roots {
        if let Some(found) = resolve_tiktok_version_dir_in_base(&root) {
            return Ok(found);
        }
    }

    Err(
        "TikTok LIVE Studio installation not found. Install TikTok LIVE Studio or set TTL_SOURCE_DIR."
            .into(),
    )
}

fn normalize_path_key(p: &Path) -> String {
    let canonical = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let s = canonical.to_string_lossy().replace('/', "\\");
    s.strip_prefix(r"\\?\")
        .unwrap_or(&s)
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

pub fn runtime_needs_restage(project_root: &Path, source_dir: &Path) -> bool {
    let Some(current_ver) = detect_installed_version(source_dir)
        .filter(|version| is_supported_runtime_version(version))
    else {
        // Never replace a working Lite runtime just because the official app updated.
        return false;
    };
    let runtime_dir = project_root.join(".runtime");
    let runtime_exe = runtime_dir.join("TikTok LIVE Studio.exe");
    let bridge_js_dst = runtime_dir.join("resources").join("app").join("bridge.js");
    let proto_dst = runtime_dir
        .join("resources")
        .join("app")
        .join("proto")
        .join("mediasdk_proto.json");
    if !runtime_exe.is_file() || !bridge_js_dst.is_file() || !proto_dst.is_file() {
        return true;
    }

    let marker_path = runtime_dir.join(STAGED_SOURCE_MARKER);
    let Ok(raw) = std::fs::read_to_string(&marker_path) else {
        return true;
    };
    let Ok(val) = serde_json::from_str::<Value>(raw.trim_start_matches('\u{feff}')) else {
        return true;
    };
    let staged_dir = val.get("sourceDir").and_then(Value::as_str).unwrap_or("");
    let staged_ver = val.get("version").and_then(Value::as_str).unwrap_or("");
    let is_standalone_flag = val
        .get("standalone")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if staged_dir.is_empty() || staged_ver.is_empty() {
        return true;
    }
    // Upgrade legacy junction-based `.runtime` to full standalone once when local OG is available
    if !is_standalone_flag
        || !is_standalone_runtime_ready(project_root)
        || (!staged_dir.starts_with("cdn:")
            && !crate::engine_updater::camera_support_ready(&project_root.join(".runtime")))
    {
        return true;
    }

    if let (Some(sv), Some(cv)) = (
        parse_semver_tuple(staged_ver),
        parse_semver_tuple(&current_ver),
    ) {
        // Never downgrade a newer standalone CDN-updated engine back to an older local OG install
        if sv > cv {
            return false;
        }
        if cv > sv {
            return true;
        }
    }
    // If staged from CDN, keep standalone runtime intact
    if staged_dir.starts_with("cdn:") {
        return false;
    }
    normalize_path_key(Path::new(staged_dir)) != normalize_path_key(source_dir)
}

/// Lean Chromium + V8 switches applied through Electron after the TikTok launcher starts, caps V8
/// heap and disk caches, and keeps CPU free for games while still allowing Official Browser Login
/// and offscreen Browser Sources. GPU stays ENABLED (ANGLE/D3D11): the chroma/color-key pages key
/// full capture frames in WebGL at stream FPS, and `--disable-gpu` forced that onto SwiftShader
/// software rendering, pinning CPU at ~100% on an i5-10210U whenever a Window Capture chroma key
/// was on air (measured 2027-01-03, v1.6.33). The Intel iGPU does the same shader for a few % GPU.
/// The TikTok launcher rejects these when passed as process arguments.
/// `--no-sandbox` is required on Windows because `TikTok LIVE Studio.exe` embeds
/// `requestedExecutionLevel="highestAvailable"` and is staged under `%LOCALAPPDATA%\Programs`
/// without `ALL APPLICATION PACKAGES` ACLs; without it, sandboxed renderers and cross-origin OOPIFs
/// abort on launch with `exitCode=18`. `contextIsolation: true` and `nodeIntegration: false` remain
/// enforced on every BrowserWindow.
pub const HEADLESS_ELECTRON_SWITCHES: &[&str] = &[
    "--no-sandbox",
    "--use-angle=d3d11",
    "--ignore-gpu-blocklist",
    "--enable-gpu-rasterization",
    "--enable-zero-copy",
    "--autoplay-policy=no-user-gesture-required",
    "--disable-background-networking",
    "--disable-component-update",
    "--disable-domain-reliability",
    "--disable-sync",
    "--disable-extensions",
    "--disable-speech-api",
    "--disable-default-apps",
    "--disable-breakpad",
    "--disable-crash-reporter",
    "--disable-dev-shm-usage",
    "--no-default-browser-check",
    "--metrics-recording-only",
    "--disable-features=MediaRouter,OptimizationHints,Translate,BackForwardCache,SpareRendererForSitePerProcess,AudioServiceOutOfProcess,DIPS",
    "--disk-cache-size=1048576",
    "--media-cache-size=1048576",
    "--renderer-process-limit=4",
    "--js-flags=--max-old-space-size=144",
];

fn instance_mutex_name(project_root: &Path) -> String {
    let key = normalize_path_key(project_root);
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in key.as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!(r"Local\TikTokStudioLite_{hash:016x}")
}

fn owned_instance_mutexes() -> &'static Mutex<HashSet<String>> {
    static OWNED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    OWNED.get_or_init(|| Mutex::new(HashSet::new()))
}

/// Process-wide single-instance lock scoped to a specific TikTok Rust Lite installation root.
/// Prevents a second shortcut launch or background self-check from terminating a live `.runtime`.
pub struct SingleInstanceLock {
    name: String,
    #[cfg(target_os = "windows")]
    _handle: crate::win32_util::OwnedKernelHandle,
}

impl SingleInstanceLock {
    pub fn try_acquire(project_root: &Path) -> Option<Self> {
        let name = instance_mutex_name(project_root);
        #[cfg(target_os = "windows")]
        {
            use crate::win32_util::OwnedKernelHandle;
            use std::ffi::c_void;
            use std::os::windows::ffi::OsStrExt;

            const ERROR_ALREADY_EXISTS: u32 = 183;

            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn CreateMutexW(
                    lp_mutex_attributes: *const c_void,
                    b_initial_owner: i32,
                    lp_name: *const u16,
                ) -> *mut c_void;
                fn GetLastError() -> u32;
            }

            let wide: Vec<u16> = std::ffi::OsStr::new(&name)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            // SAFETY: `wide` is NUL-terminated UTF-16 on this stack frame; the returned kernel
            // mutex handle is immediately wrapped in `OwnedKernelHandle` for deterministic close.
            let (handle, last_err) = unsafe {
                let raw = CreateMutexW(std::ptr::null(), 1, wide.as_ptr());
                let err = GetLastError();
                (OwnedKernelHandle::from_raw(raw), err)
            };
            let handle = handle?;
            if last_err == ERROR_ALREADY_EXISTS {
                return None;
            }
            if let Ok(mut set) = owned_instance_mutexes().lock() {
                set.insert(name.clone());
            }
            Some(Self {
                name,
                _handle: handle,
            })
        }
        #[cfg(not(target_os = "windows"))]
        {
            let mut set = owned_instance_mutexes().lock().ok()?;
            if !set.insert(name.clone()) {
                return None;
            }
            Some(Self { name })
        }
    }
}

impl Drop for SingleInstanceLock {
    fn drop(&mut self) {
        if let Ok(mut set) = owned_instance_mutexes().lock() {
            set.remove(&self.name);
        }
    }
}

/// Returns `true` when a current or legacy app process owns `project_root`.
pub fn is_other_instance_running(project_root: &Path) -> bool {
    let name = instance_mutex_name(project_root);
    let owned_here = owned_instance_mutexes()
        .lock()
        .is_ok_and(|set| set.contains(&name));

    #[cfg(target_os = "windows")]
    {
        use crate::win32_util::OwnedKernelHandle;
        use std::ffi::c_void;
        use std::os::windows::ffi::OsStrExt;

        const SYNCHRONIZE: u32 = 0x0010_0000;
        const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
        const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

        #[repr(C)]
        struct ProcessEntry32W {
            dw_size: u32,
            cnt_usage: u32,
            th32_process_id: u32,
            th32_default_heap_id: usize,
            th32_module_id: u32,
            cnt_threads: u32,
            th32_parent_process_id: u32,
            pc_pri_class_base: i32,
            dw_flags: u32,
            sz_exe_file: [u16; 260],
        }

        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn OpenMutexW(
                dw_desired_access: u32,
                b_inherit_handle: i32,
                lp_name: *const u16,
            ) -> *mut c_void;
            fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> *mut c_void;
            fn Process32FirstW(h_snapshot: *mut c_void, lppe: *mut ProcessEntry32W) -> i32;
            fn Process32NextW(h_snapshot: *mut c_void, lppe: *mut ProcessEntry32W) -> i32;
            fn OpenProcess(
                dw_desired_access: u32,
                b_inherit_handle: i32,
                dw_process_id: u32,
            ) -> *mut c_void;
            fn QueryFullProcessImageNameW(
                h_process: *mut c_void,
                dw_flags: u32,
                lp_exe_name: *mut u16,
                lpdw_size: *mut u32,
            ) -> i32;
        }

        if !owned_here {
            let wide: Vec<u16> = std::ffi::OsStr::new(&name)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            // SAFETY: `wide` is NUL-terminated UTF-16; any opened mutex handle is closed immediately.
            let existing =
                unsafe { OwnedKernelHandle::from_raw(OpenMutexW(SYNCHRONIZE, 0, wide.as_ptr())) };
            if existing.is_some() {
                return true;
            }
        }

        let target_exes = [
            normalize_path_key(&project_root.join("tiktok-rust-lite.exe")),
            normalize_path_key(&project_root.join("tiktok-studio-lite.exe")),
        ];
        if target_exes.iter().all(String::is_empty) {
            return false;
        }
        let my_pid = std::process::id();
        // SAFETY: `CreateToolhelp32Snapshot` returns a fresh snapshot handle wrapped by `OwnedKernelHandle`.
        let Some(snap) = (unsafe {
            OwnedKernelHandle::from_raw(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0))
        }) else {
            return false;
        };
        let mut pe = ProcessEntry32W {
            dw_size: std::mem::size_of::<ProcessEntry32W>() as u32,
            cnt_usage: 0,
            th32_process_id: 0,
            th32_default_heap_id: 0,
            th32_module_id: 0,
            cnt_threads: 0,
            th32_parent_process_id: 0,
            pc_pri_class_base: 0,
            dw_flags: 0,
            sz_exe_file: [0u16; 260],
        };
        let mut path_buf = [0u16; 1024];
        // SAFETY: `snap.as_raw()` is valid and `pe.dw_size` is initialized to the exact struct size.
        if unsafe { Process32FirstW(snap.as_raw(), &mut pe) } != 0 {
            loop {
                let pid = pe.th32_process_id;
                if pid != 0 && pid != my_pid {
                    // SAFETY: Read-only query handle is owned and closed via `OwnedKernelHandle`.
                    let proc_handle = unsafe {
                        OwnedKernelHandle::from_raw(OpenProcess(
                            PROCESS_QUERY_LIMITED_INFORMATION,
                            0,
                            pid,
                        ))
                    };
                    if let Some(h) = proc_handle {
                        let mut len = path_buf.len() as u32;
                        // SAFETY: `path_buf` has `len` writable UTF-16 elements for `QueryFullProcessImageNameW`.
                        let ok = unsafe {
                            QueryFullProcessImageNameW(
                                h.as_raw(),
                                0,
                                path_buf.as_mut_ptr(),
                                &mut len,
                            )
                        };
                        if ok != 0 && len > 0 && (len as usize) <= path_buf.len() {
                            let exe_str = String::from_utf16_lossy(&path_buf[..len as usize]);
                            let process_path = normalize_path_key(Path::new(&exe_str));
                            if target_exes.iter().any(|target| target == &process_path) {
                                return true;
                            }
                        }
                    }
                }
                // SAFETY: `snap.as_raw()` remains live across the loop.
                if unsafe { Process32NextW(snap.as_raw(), &mut pe) } == 0 {
                    break;
                }
            }
        }
        false
    }
    #[cfg(not(target_os = "windows"))]
    {
        !owned_here && false
    }
}

pub struct BridgeSpawnConfig {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub extra_env: Vec<(String, String)>,
    pub connect_timeout: Duration,
}

type PendingMap = HashMap<u64, mpsc::SyncSender<Result<Value, String>>>;

/// Wake callback fired the instant a live-feed event lands, so the UI
/// thread drains and forwards comments immediately instead of waiting
/// for its next repaint tick (which can be up to 1s while minimized).
pub type EventWake = std::sync::Arc<dyn Fn() + Send + Sync>;

pub struct BridgeClient {
    child: Mutex<Child>,
    child_pid: u32,
    req_writer: Mutex<File>,
    pending: Arc<Mutex<PendingMap>>,
    events: Arc<Mutex<Vec<(String, Value)>>>,
    event_wake: Arc<Mutex<Option<EventWake>>>,
    ready_version: Arc<Mutex<Option<String>>>,
    connected: Arc<AtomicBool>,
    next_id: AtomicU64,
}

fn random_hex_bytes<const N: usize>() -> Result<String, String> {
    let mut buf = [0u8; N];
    getrandom::getrandom(&mut buf)
        .map_err(|e| format!("Failed generating OS cryptographic randomness: {e}"))?;
    let mut hex = String::with_capacity(N * 2);
    for b in buf {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    Ok(hex)
}

fn unique_pipe_token() -> Result<String, String> {
    random_hex_bytes::<16>()
}

fn generate_pipe_secret() -> Result<String, String> {
    random_hex_bytes::<32>()
}

fn open_pipe_with_retry(
    path: &str,
    read_mode: bool,
    write_mode: bool,
    deadline: Instant,
    child: &mut Child,
) -> Result<File, String> {
    let build_opts = || {
        let mut opts = OpenOptions::new();
        if read_mode {
            opts.read(true);
        }
        if write_mode {
            opts.write(true);
        }
        opts
    };
    loop {
        match build_opts().open(path) {
            Ok(file) => return Ok(file),
            Err(err) => {
                if let Ok(Some(status)) = child.try_wait() {
                    if let Ok(file) = build_opts().open(path) {
                        return Ok(file);
                    }
                    return Err(format!(
                        "Headless bridge exited early ({status}) before opening Named Pipe {path}: {err}"
                    ));
                }
                if Instant::now() >= deadline {
                    return Err(format!("Timed out connecting to Named Pipe {path}: {err}"));
                }
                thread::sleep(Duration::from_millis(40));
            }
        }
    }
}

fn send_pipe_hello(file: &mut File, secret: &str, pipe_label: &str) -> Result<(), String> {
    let payload = json!({ "hello": secret }).to_string();
    file.write_all(payload.as_bytes())
        .and_then(|_| file.write_all(b"\n"))
        .and_then(|_| file.flush())
        .map_err(|e| format!("Failed writing handshake to {pipe_label} pipe: {e}"))
}

fn record_bridge_startup_error(extra_env: &[(String, String)], error: &str) -> String {
    let Some((_, log_path)) = extra_env
        .iter()
        .find(|(key, _)| key == "TTL_BRIDGE_LOG_FILE")
    else {
        return error.to_string();
    };

    match OpenOptions::new().create(true).append(true).open(log_path) {
        Ok(mut log) => match writeln!(log, "[rust] {error}") {
            Ok(()) => error.to_string(),
            Err(log_err) => format!("{error} (failed to record startup detail: {log_err})"),
        },
        Err(log_err) => format!("{error} (failed to open startup log: {log_err})"),
    }
}

pub fn ensure_runtime_staged(project_root: &Path, source_dir: &Path) -> Result<PathBuf, String> {
    let runtime_exe = project_root.join(".runtime").join("TikTok LIVE Studio.exe");

    if !runtime_needs_restage(project_root, source_dir) {
        if !is_standalone_runtime_ready(project_root) {
            return Err(ENGINE_NOT_INSTALLED_ERR.into());
        }
        sync_bridge_js_into_runtime(project_root)?;
        return Ok(runtime_exe);
    }

    let script = project_root.join("bridge").join("stage_runtime.ps1");
    let mut stage_cmd = Command::new("powershell");
    crate::hide_console_window(&mut stage_cmd);
    let output = stage_cmd
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
            &script.to_string_lossy(),
            "-SourceDir",
            &source_dir.to_string_lossy(),
            "-ProjectRoot",
            &project_root.to_string_lossy(),
            "-ForceRestage",
        ])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("Failed to run stage_runtime.ps1: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if stderr.is_empty() {
            return Err("Failed to stage headless runtime directory".into());
        }
        return Err(format!(
            "Failed to stage headless runtime directory: {stderr}"
        ));
    }
    if !is_standalone_runtime_ready(project_root) {
        return Err(ENGINE_NOT_INSTALLED_ERR.into());
    }
    Ok(runtime_exe)
}

pub fn sync_bridge_js_into_runtime(project_root: &Path) -> Result<(), String> {
    let app_dst = project_root.join(".runtime/resources/app");
    crate::engine_updater::copy_bridge(project_root, &app_dst)
}

/// Terminates any lingering processes launched from `<project_root>\.runtime` using pure Win32
/// APIs (<2 ms, zero PowerShell/WMI spawn overhead).
pub fn cleanup_stale_staged_runtime_processes(project_root: &Path) {
    if is_other_instance_running(project_root) {
        return;
    }
    #[cfg(target_os = "windows")]
    {
        use crate::win32_util::OwnedKernelHandle;
        use std::ffi::c_void;

        const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
        const PROCESS_TERMINATE: u32 = 0x0001;
        const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

        #[repr(C)]
        struct ProcessEntry32W {
            dw_size: u32,
            cnt_usage: u32,
            th32_process_id: u32,
            th32_default_heap_id: usize,
            th32_module_id: u32,
            cnt_threads: u32,
            th32_parent_process_id: u32,
            pc_pri_class_base: i32,
            dw_flags: u32,
            sz_exe_file: [u16; 260],
        }

        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> *mut c_void;
            fn Process32FirstW(h_snapshot: *mut c_void, lppe: *mut ProcessEntry32W) -> i32;
            fn Process32NextW(h_snapshot: *mut c_void, lppe: *mut ProcessEntry32W) -> i32;
            fn OpenProcess(
                dw_desired_access: u32,
                b_inherit_handle: i32,
                dw_process_id: u32,
            ) -> *mut c_void;
            fn QueryFullProcessImageNameW(
                h_process: *mut c_void,
                dw_flags: u32,
                lp_exe_name: *mut u16,
                lpdw_size: *mut u32,
            ) -> i32;
            fn TerminateProcess(h_process: *mut c_void, u_exit_code: u32) -> i32;
        }

        let runtime_prefix = normalize_path_key(&project_root.join(".runtime"));
        if runtime_prefix.is_empty() {
            return;
        }
        let my_pid = std::process::id();

        // SAFETY: `CreateToolhelp32Snapshot` returns a newly created kernel snapshot handle (or
        // `INVALID_HANDLE_VALUE`), which `OwnedKernelHandle::from_raw` validates and owns until drop.
        let Some(snap) = (unsafe {
            OwnedKernelHandle::from_raw(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0))
        }) else {
            return;
        };

        let mut pe = ProcessEntry32W {
            dw_size: std::mem::size_of::<ProcessEntry32W>() as u32,
            cnt_usage: 0,
            th32_process_id: 0,
            th32_default_heap_id: 0,
            th32_module_id: 0,
            cnt_threads: 0,
            th32_parent_process_id: 0,
            pc_pri_class_base: 0,
            dw_flags: 0,
            sz_exe_file: [0u16; 260],
        };
        let mut path_buf = [0u16; 1024];

        // SAFETY: `snap.as_raw()` is a live Toolhelp snapshot handle and `pe.dw_size` equals
        // `size_of::<ProcessEntry32W>()` as required by `Process32FirstW`.
        if unsafe { Process32FirstW(snap.as_raw(), &mut pe) } != 0 {
            loop {
                let pid = pe.th32_process_id;
                if pid != 0 && pid != my_pid {
                    // SAFETY: `OpenProcess` returns either null or a newly opened process handle
                    // immediately transferred to `OwnedKernelHandle` for deterministic `CloseHandle`.
                    let proc_handle = unsafe {
                        OwnedKernelHandle::from_raw(OpenProcess(
                            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE,
                            0,
                            pid,
                        ))
                    };
                    if let Some(h) = proc_handle {
                        let mut len = path_buf.len() as u32;
                        // SAFETY: `h.as_raw()` has `PROCESS_QUERY_LIMITED_INFORMATION`; `path_buf`
                        // has writable capacity `len` UTF-16 code units; Windows sets `len` to the
                        // number of code units written (excluding NUL) on success.
                        let ok = unsafe {
                            QueryFullProcessImageNameW(
                                h.as_raw(),
                                0,
                                path_buf.as_mut_ptr(),
                                &mut len,
                            )
                        };
                        if ok != 0 && len > 0 && (len as usize) <= path_buf.len() {
                            let exe_str = String::from_utf16_lossy(&path_buf[..len as usize]);
                            let norm = normalize_path_key(Path::new(&exe_str));
                            if norm.starts_with(&runtime_prefix) {
                                // SAFETY: `h.as_raw()` is a valid process handle opened with
                                // `PROCESS_TERMINATE` belonging strictly to this project's `.runtime`.
                                unsafe {
                                    let _ = TerminateProcess(h.as_raw(), 0);
                                }
                            }
                        }
                    }
                }
                // SAFETY: `snap.as_raw()` is still live and `pe.dw_size` remains initialized.
                if unsafe { Process32NextW(snap.as_raw(), &mut pe) } == 0 {
                    break;
                }
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = project_root;
}

/// Cold-boot Named Pipe connection timeout accounting for first-run Windows Defender / SmartScreen
/// scans of `.runtime` DLLs (`TikTok LIVE Studio.exe`, `ffmpeg.dll`, `MediaSDK_Client.node`) and slow HDDs.
pub const COLD_BOOT_CONNECT_TIMEOUT: Duration = Duration::from_secs(35);
const COLD_BOOT_RETRY_BACKOFF: Duration = Duration::from_millis(250);

fn spawn_with_cold_boot_retry<T, TryFn, CleanupFn>(
    mut try_spawn: TryFn,
    mut cleanup_before_retry: CleanupFn,
) -> Result<T, String>
where
    TryFn: FnMut() -> Result<T, String>,
    CleanupFn: FnMut(),
{
    match try_spawn() {
        Ok(client) => Ok(client),
        Err(first_err) => {
            if first_err == ENGINE_NOT_INSTALLED_ERR {
                return Err(first_err);
            }
            cleanup_before_retry();
            try_spawn()
        }
    }
}

impl BridgeClient {
    pub fn spawn_official_headless(project_root: &Path) -> Result<Self, String> {
        if is_other_instance_running(project_root) {
            return Err("TikTok Rust Lite is already running.".into());
        }
        cleanup_stale_staged_runtime_processes(project_root);
        check_no_conflicting_tiktok_studio(&[])?;

        let runtime_dir = project_root.join(".runtime");
        let runtime_exe = runtime_dir.join("TikTok LIVE Studio.exe");
        let local_og = resolve_tiktok_install_dir().ok();

        let (final_exe, detected_version, path_extra) = if let Some(install_dir) = local_og {
            let exe = ensure_runtime_staged(project_root, &install_dir)?;
            let ver = staged_runtime_version(project_root)
                .or_else(|| detect_installed_version(&install_dir))
                .unwrap_or_default();
            (exe, ver, runtime_dir.clone())
        } else if is_standalone_runtime_ready(project_root) {
            sync_bridge_js_into_runtime(project_root)?;
            let ver = staged_runtime_version(project_root).unwrap_or_default();
            (runtime_exe, ver, runtime_dir.clone())
        } else {
            return Err(ENGINE_NOT_INSTALLED_ERR.into());
        };

        let userdata_dir = crate::session_import::resolve_userdata_dir(project_root);
        let startup_logs_dir = userdata_dir.join("logs");
        std::fs::create_dir_all(&startup_logs_dir)
            .map_err(|e| format!("Failed to create bridge diagnostics directory: {e}"))?;
        let startup_log_path = startup_logs_dir.join("bridge-startup.log");
        std::fs::File::create(&startup_log_path)
            .map_err(|e| format!("Failed to create bridge diagnostics log: {e}"))?;
        let current_path = std::env::var("PATH").unwrap_or_default();
        let merged_path = format!("{};{current_path}", path_extra.display());

        let mut extra_env = vec![
            ("__COMPAT_LAYER".into(), "RunAsInvoker".into()),
            ("PATH".into(), merged_path),
            ("TTL_PARENT_PID".into(), std::process::id().to_string()),
            (
                "TTL_ELECTRON_SWITCHES".into(),
                HEADLESS_ELECTRON_SWITCHES.join("\n"),
            ),
            ("TTL_BRIDGE_DEBUG".into(), "1".into()),
            (
                "TTL_BRIDGE_LOG_FILE".into(),
                startup_log_path.to_string_lossy().into_owned(),
            ),
            (
                "TTL_USERDATA_DIR".into(),
                userdata_dir.to_string_lossy().into_owned(),
            ),
        ];
        if !detected_version.is_empty() {
            extra_env.push(("TTL_TIKTOK_VERSION".into(), detected_version));
        }

        spawn_with_cold_boot_retry(
            || {
                Self::spawn(BridgeSpawnConfig {
                    program: final_exe.clone(),
                    args: Vec::new(),
                    extra_env: extra_env.clone(),
                    connect_timeout: COLD_BOOT_CONNECT_TIMEOUT,
                })
            },
            || {
                cleanup_stale_staged_runtime_processes(project_root);
                thread::sleep(COLD_BOOT_RETRY_BACKOFF);
            },
        )
    }

    pub fn spawn(cfg: BridgeSpawnConfig) -> Result<Self, String> {
        let token = unique_pipe_token()?;
        let secret = generate_pipe_secret()?;
        let req_pipe = format!(r"\\.\pipe\ttl_req_{token}");
        let res_pipe = format!(r"\\.\pipe\ttl_res_{token}");

        let stderr = cfg
            .extra_env
            .iter()
            .find(|(key, _)| key == "TTL_BRIDGE_LOG_FILE")
            .map(|(_, path)| {
                OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(path)
                    .map(Stdio::from)
                    .map_err(|e| format!("Failed to open bridge diagnostics log {path}: {e}"))
            })
            .transpose()?
            .unwrap_or_else(Stdio::null);

        let mut cmd = Command::new(&cfg.program);
        crate::hide_console_window(&mut cmd);
        cmd.args(&cfg.args)
            .env("TTL_REQ_PIPE", &req_pipe)
            .env("TTL_RES_PIPE", &res_pipe)
            .env("TTL_PIPE_SECRET", &secret)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(stderr);

        for (k, v) in &cfg.extra_env {
            cmd.env(k, v);
        }

        let mut child = cmd.spawn().map_err(|e| {
            format!(
                "Failed to spawn headless bridge process {}: {e}",
                cfg.program.display()
            )
        })?;
        let child_pid = child.id();

        let deadline = Instant::now() + cfg.connect_timeout;
        let mut res_file = match open_pipe_with_retry(&res_pipe, true, true, deadline, &mut child) {
            Ok(f) => f,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(record_bridge_startup_error(&cfg.extra_env, &e));
            }
        };
        if let Err(e) = send_pipe_hello(&mut res_file, &secret, "response") {
            let _ = child.kill();
            let _ = child.wait();
            return Err(record_bridge_startup_error(&cfg.extra_env, &e));
        }

        let mut req_file = match open_pipe_with_retry(&req_pipe, false, true, deadline, &mut child)
        {
            Ok(f) => f,
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(record_bridge_startup_error(&cfg.extra_env, &e));
            }
        };
        if let Err(e) = send_pipe_hello(&mut req_file, &secret, "request") {
            let _ = child.kill();
            let _ = child.wait();
            return Err(record_bridge_startup_error(&cfg.extra_env, &e));
        }

        let pending: Arc<Mutex<PendingMap>> = Arc::new(Mutex::new(HashMap::new()));
        let events: Arc<Mutex<Vec<(String, Value)>>> = Arc::new(Mutex::new(Vec::new()));
        let event_wake: Arc<Mutex<Option<EventWake>>> = Arc::new(Mutex::new(None));
        let ready_version: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let connected = Arc::new(AtomicBool::new(true));

        let pending_reader = Arc::clone(&pending);
        let events_reader = Arc::clone(&events);
        let event_wake_reader = Arc::clone(&event_wake);
        let ready_version_reader = Arc::clone(&ready_version);
        let connected_reader = Arc::clone(&connected);

        thread::spawn(move || {
            let reader = BufReader::new(res_file);
            for line_res in reader.lines() {
                let Ok(line) = line_res else {
                    break;
                };
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
                    continue;
                };
                if let Some(evt_name) = val.get("event").and_then(Value::as_str) {
                    let data = val.get("data").cloned().unwrap_or(Value::Null);
                    if evt_name == "bridge.ready"
                        && let Some(ver) = data
                            .get("version")
                            .or_else(|| data.get("runtimeVersion"))
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                        && let Ok(mut rv) = ready_version_reader.lock()
                    {
                        *rv = Some(ver.to_string());
                    }
                    let is_live_event = evt_name == "im.events" || evt_name == "im.hostNotice";
                    if let Ok(mut evs) = events_reader.lock() {
                        // Bounded queue (no unbounded memory if the UI
                        // stalls), but shed expendable non-chat events
                        // first so comments are the last thing dropped.
                        while evs.len() >= 2048 {
                            let shed = evs
                                .iter()
                                .position(|(name, _)| {
                                    name != "im.events" && name != "im.hostNotice"
                                })
                                .unwrap_or(0);
                            evs.remove(shed);
                        }
                        evs.push((evt_name.to_string(), data));
                    }
                    if is_live_event {
                        // Wake the UI now: comments must reach sisi with
                        // no repaint-tick delay.
                        if let Ok(wake) = event_wake_reader.lock()
                            && let Some(wake) = wake.as_ref()
                        {
                            wake();
                        }
                    }
                    continue;
                }
                if let Some(id) = val.get("id").and_then(Value::as_u64) {
                    let ok = val.get("ok").and_then(Value::as_bool).unwrap_or(false);
                    let outcome = if ok {
                        Ok(val.get("result").cloned().unwrap_or(Value::Null))
                    } else {
                        let err_msg = val
                            .get("error")
                            .and_then(Value::as_str)
                            .unwrap_or("Unknown RPC error")
                            .to_string();
                        Err(err_msg)
                    };
                    if let Ok(mut map) = pending_reader.lock()
                        && let Some(tx) = map.remove(&id)
                    {
                        let _ = tx.send(outcome);
                    }
                }
            }

            // EOF or broken pipe: mark disconnected and wake all waiting callers immediately
            connected_reader.store(false, Ordering::SeqCst);
            if let Ok(mut map) = pending_reader.lock() {
                for (_, tx) in map.drain() {
                    let _ = tx.send(Err("Bridge process disconnected (EOF)".into()));
                }
            }
        });

        Ok(Self {
            child: Mutex::new(child),
            child_pid,
            req_writer: Mutex::new(req_file),
            pending,
            events,
            event_wake,
            ready_version,
            connected,
            next_id: AtomicU64::new(1),
        })
    }

    pub fn call(&self, method: &str, params: Value, timeout: Duration) -> Result<Value, String> {
        if !self.is_connected() {
            return Err("Bridge is not connected".into());
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = mpsc::sync_channel(1);
        {
            let mut map = self
                .pending
                .lock()
                .map_err(|_| "RPC pending queue mutex poisoned".to_string())?;
            map.insert(id, tx);
        }

        let payload = format!(
            "{}\n",
            serde_json::to_string(&json!({
                "id": id,
                "method": method,
                "params": params,
            }))
            .map_err(|e| format!("RPC serialization failed: {e}"))?
        );

        let write_res = {
            let mut writer = self
                .req_writer
                .lock()
                .map_err(|_| "Pipe writer mutex poisoned".to_string())?;
            writer
                .write_all(payload.as_bytes())
                .and_then(|()| writer.flush())
        };

        if let Err(err) = write_res {
            self.connected.store(false, Ordering::SeqCst);
            if let Ok(mut map) = self.pending.lock() {
                map.remove(&id);
            }
            return Err(format!("Failed to send RPC {method}: {err}"));
        }

        match rx.recv_timeout(timeout) {
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if let Ok(mut map) = self.pending.lock() {
                    map.remove(&id);
                }
                Err(format!("RPC {method} timed out after {timeout:?}"))
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                self.connected.store(false, Ordering::SeqCst);
                Err(format!("Bridge exited while executing {method}"))
            }
        }
    }

    /// Register a callback fired immediately when a live-feed event
    /// (im.events / im.hostNotice) arrives from the bridge.
    pub fn set_event_wake(&self, wake: EventWake) {
        if let Ok(mut slot) = self.event_wake.lock() {
            *slot = Some(wake);
        }
    }

    pub fn drain_events(&self) -> Vec<(String, Value)> {
        self.events
            .lock()
            .map(|mut ev| std::mem::take(&mut *ev))
            .unwrap_or_default()
    }

    /// Returns the runtime version reported by the bridge in its `bridge.ready` event, if received.
    pub fn ready_version(&self) -> Option<String> {
        self.ready_version.lock().ok().and_then(|v| v.clone())
    }

    /// Validates the runtime version reported by the bridge in `bridge.ready` against
    /// `SUPPORTED_RUNTIME_VERSIONS`.
    pub fn validate_bridge_ready_version(&self) -> Result<String, String> {
        let ver = self.ready_version();
        validate_runtime_version(ver.as_deref())
    }

    pub fn is_connected(&self) -> bool {
        self.connected.load(Ordering::SeqCst)
    }

    pub fn child_pid(&self) -> u32 {
        self.child_pid
    }

    pub fn shutdown(&self) {
        if self.is_connected() {
            let _ = self.call("bridge.shutdown", json!({}), Duration::from_secs(3));
            self.connected.store(false, Ordering::SeqCst);
        }
        let mut kill_cmd = Command::new("taskkill");
        crate::hide_console_window(&mut kill_cmd);
        let _ = kill_cmd
            .args(["/F", "/T", "/PID", &self.child_pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for BridgeClient {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pipe_tokens_and_secrets_use_csprng_lengths_and_do_not_collide() {
        let t1 = unique_pipe_token().expect("token 1");
        let t2 = unique_pipe_token().expect("token 2");
        assert_eq!(t1.len(), 32);
        assert_eq!(t2.len(), 32);
        assert!(t1.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(t1, t2);

        let s1 = generate_pipe_secret().expect("secret 1");
        let s2 = generate_pipe_secret().expect("secret 2");
        assert_eq!(s1.len(), 64);
        assert_eq!(s2.len(), 64);
        assert!(s1.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(s1, s2);
    }

    // Windows named pipes / driver install: cannot run on other OSes.
    #[cfg(target_os = "windows")]
    #[test]
    fn bridge_client_roundtrips_rpc_and_handles_unexpected_child_crash_without_deadlock() {
        let node_script = r#"
          const net = require('node:net');
          const crypto = require('node:crypto');
          const secret = process.env.TTL_PIPE_SECRET || '';
          delete process.env.TTL_PIPE_SECRET;
          function checkHello(line) {
            try {
              const obj = JSON.parse(line);
              if (typeof obj.hello !== 'string' || !secret) return false;
              const a = Buffer.from(obj.hello, 'utf8');
              const b = Buffer.from(secret, 'utf8');
              return a.length === b.length && crypto.timingSafeEqual(a, b);
            } catch { return false; }
          }
          let resSock = null;
          let reqAuthed = false;
          const resSrv = net.createServer((s) => {
            if (resSock) { s.destroy(); return; }
            let buf = '';
            s.setEncoding('utf8');
            s.on('data', (c) => {
              if (resSock) return;
              buf += c;
              const nl = buf.indexOf('\n');
              if (nl >= 0) {
                const line = buf.slice(0, nl).trim();
                if (!checkHello(line)) { s.destroy(); return; }
                resSock = s;
                resSrv.close();
              }
            });
          });
          const reqSrv = net.createServer((s) => {
            if (reqAuthed) { s.destroy(); return; }
            let buf = '';
            let authed = false;
            s.setEncoding('utf8');
            s.on('data', (c) => {
              buf += c;
              let i;
              while ((i = buf.indexOf('\n')) >= 0) {
                const line = buf.slice(0, i).trim();
                buf = buf.slice(i + 1);
                if (!line) continue;
                if (!authed) {
                  if (!checkHello(line)) { s.destroy(); return; }
                  authed = true;
                  reqAuthed = true;
                  reqSrv.close();
                  continue;
                }
                const msg = JSON.parse(line);
                if (msg.method === 'crash.now') {
                  process.exit(1);
                }
                resSock.write(JSON.stringify({ id: msg.id, ok: true, result: { echo: msg.method }, error: null }) + '\n');
              }
            });
          });
          resSrv.listen(process.env.TTL_RES_PIPE);
          reqSrv.listen(process.env.TTL_REQ_PIPE);
        "#;

        let client = BridgeClient::spawn(BridgeSpawnConfig {
            program: PathBuf::from("node"),
            args: vec!["-e".into(), node_script.into()],
            extra_env: Vec::new(),
            connect_timeout: Duration::from_secs(5),
        })
        .expect("spawn mock bridge");

        assert!(client.is_connected());
        let pong = client
            .call("bridge.ping", json!({}), Duration::from_secs(3))
            .expect("ping ok");
        assert_eq!(pong["echo"], "bridge.ping");

        let crash_res = client.call("crash.now", json!({}), Duration::from_secs(3));
        assert!(crash_res.is_err());
        assert!(!client.is_connected());
    }

    #[test]
    fn headless_electron_switches_keep_gpu_for_webgl_chroma_and_cap_v8() {
        assert!(HEADLESS_ELECTRON_SWITCHES.contains(&"--no-sandbox"));
        // WebGL chroma keying must run on the GPU; --disable-gpu put it on
        // SwiftShader and pinned CPU ~100% with a chroma Window Capture.
        assert!(!HEADLESS_ELECTRON_SWITCHES.contains(&"--disable-gpu"));
        assert!(!HEADLESS_ELECTRON_SWITCHES.contains(&"--in-process-gpu"));
        assert!(HEADLESS_ELECTRON_SWITCHES.contains(&"--use-angle=d3d11"));
        assert!(HEADLESS_ELECTRON_SWITCHES.contains(&"--autoplay-policy=no-user-gesture-required"));
        // Never disable GPU compositing: offscreen Browser Source paint events must fire cleanly.
        assert!(!HEADLESS_ELECTRON_SWITCHES.contains(&"--disable-gpu-compositing"));
        assert!(
            HEADLESS_ELECTRON_SWITCHES
                .iter()
                .any(|a| a.starts_with("--js-flags=--max-old-space-size="))
        );
        // Never disable software rasterizer so on-demand Browser Login still renders if opened.
        assert!(!HEADLESS_ELECTRON_SWITCHES.contains(&"--disable-software-rasterizer"));
    }

    #[test]
    fn resolves_any_installed_tiktok_version_and_detects_when_restage_is_needed() {
        assert_eq!(parse_semver_tuple("1.41.2"), Some((1, 41, 2)));
        assert_eq!(parse_semver_tuple("v1.42.10-beta.1"), Some((1, 42, 10)));
        assert!(parse_semver_tuple("1.41.10") > parse_semver_tuple("1.41.2"));
        assert!(parse_semver_tuple("1.41.2") > parse_semver_tuple("1.9.9"));

        let root = std::env::temp_dir().join(format!(
            "ttl_ver_resolve_test_{}",
            unique_pipe_token().unwrap()
        ));
        let v_old = root.join("1.9.9");
        let v_cur = root.join("1.41.2");
        let v_new = root.join("1.42.0");
        for (dir, ver) in [(&v_old, "1.9.9"), (&v_cur, "1.41.2"), (&v_new, "1.42.0")] {
            std::fs::create_dir_all(dir.join("resources").join("app")).unwrap();
            std::fs::write(dir.join("TikTok LIVE Studio.exe"), b"stub").unwrap();
            std::fs::write(
                dir.join("resources").join("app").join("package.json"),
                format!(r#"{{"name":"TikTok LIVE Studio","version":"{ver}"}}"#),
            )
            .unwrap();
        }

        // Without launcher_config.json, picks highest semantic version (1.42.0 > 1.41.2 > 1.9.9)
        assert_eq!(
            resolve_tiktok_version_dir_in_base(&root).as_deref(),
            Some(v_new.as_path())
        );
        assert_eq!(detect_installed_version(&v_new).as_deref(), Some("1.42.0"));

        // With launcher_config.json pointing to cur_path, honors active launcher version
        std::fs::write(
            root.join("launcher_config.json"),
            r#"{"app_name":"TikTok LIVE Studio","cur_path":"1.41.2"}"#,
        )
        .unwrap();
        assert_eq!(
            resolve_tiktok_version_dir_in_base(&root).as_deref(),
            Some(v_cur.as_path())
        );
        // Direct version folder also resolves to itself
        assert_eq!(
            resolve_tiktok_version_dir_in_base(&v_old).as_deref(),
            Some(v_old.as_path())
        );

        // Restage detection triggers when marker missing, non-standalone, or version upgrades
        let proj = root.join("proj");
        let rt_root = proj.join(".runtime");
        let rt_app = rt_root.join("resources").join("app");
        let rt_sdk_lib = rt_app.join("electron").join("sdk").join("lib");
        std::fs::create_dir_all(rt_app.join("proto")).unwrap();
        std::fs::create_dir_all(rt_root.join("data")).unwrap();
        std::fs::create_dir_all(rt_sdk_lib.join("ttlh_module")).unwrap();
        std::fs::create_dir_all(rt_sdk_lib.join("camera")).unwrap();
        std::fs::create_dir_all(rt_sdk_lib.join("MediaSDK_V2").join("RTCSDK_RES")).unwrap();
        std::fs::write(rt_root.join("TikTok LIVE Studio.exe"), b"exe").unwrap();
        std::fs::write(rt_app.join("bridge.js"), b"js").unwrap();
        let schema = rt_app.join("proto/mediasdk_proto.json");
        let mut proto = json!({"nested":{
            "ls_source":{"nested":{"SourceInfo":{"fields":{"browserInfo":{"type":"ls_browser.CreateParam"}}}}}
        }});
        std::fs::write(&schema, proto.to_string()).unwrap();
        std::fs::write(rt_app.join("package.json"), r#"{"version":"1.41.2"}"#).unwrap();
        std::fs::write(rt_root.join("main.dll"), b"dll").unwrap();
        std::fs::write(rt_sdk_lib.join("MediaSDK_Client.node"), b"node").unwrap();
        std::fs::write(rt_sdk_lib.join("MediaSDK_Server.exe"), b"ms").unwrap();
        std::fs::write(rt_sdk_lib.join("castmate.dll"), b"dll").unwrap();
        let bridge = proj.join("bridge/app");
        for sub in ["rpc", "protocol", "runtime", "node_modules/protobufjs"] {
            std::fs::create_dir_all(bridge.join(sub)).unwrap();
        }
        for file in [
            "bridge.js",
            "protocol_core.js",
            "browser_source_preload.js",
            "runtime/visual_sources.js",
            "node_modules/protobufjs/package.json",
        ] {
            std::fs::write(bridge.join(file), b"js").unwrap();
        }
        let v2 = rt_sdk_lib.join("MediaSDK_V2");
        std::fs::create_dir_all(v2.join("plugins")).unwrap();
        for plugin in ["fav_visual_source.dll", "image_visual_source.dll"] {
            std::fs::write(v2.join("plugins").join(plugin), b"plugin").unwrap();
        }
        std::fs::create_dir_all(v2.join("libeffect")).unwrap();
        std::fs::write(
            v2.join("plugins/effect_universal_visual_filter.dll"),
            b"filter",
        )
        .unwrap();
        assert!(!crate::engine_updater::camera_support_ready(&rt_root));
        std::fs::write(v2.join("libeffect/effect.dll"), b"effect").unwrap();
        assert!(crate::engine_updater::camera_support_ready(&rt_root));
        assert!(!is_standalone_runtime_ready(&proj));
        std::fs::write(rt_root.join("tt_crash_reporter_dylib.dll"), b"dll").unwrap();
        assert!(!is_standalone_runtime_ready(&proj));
        assert_eq!(
            ensure_runtime_staged(&proj, &v_new).unwrap_err(),
            ENGINE_NOT_INSTALLED_ERR
        );
        proto["nested"]["ls_browser"] =
            json!({"nested":{"CreateParam":{"fields":{"deviceId":{"type":"sint32","id":3}}}}});
        std::fs::write(&schema, proto.to_string()).unwrap();
        assert!(is_standalone_runtime_ready(&proj));
        assert!(runtime_needs_restage(&proj, &v_cur));

        std::fs::write(
            rt_root.join(STAGED_SOURCE_MARKER),
            json!({
                "sourceDir": v_cur.to_string_lossy(),
                "version": "1.41.2",
                "standalone": true
            })
            .to_string(),
        )
        .unwrap();
        // Missing native Browser Source must not force a download or local restage.
        assert!(!runtime_needs_restage(&proj, &v_cur));
        assert!(!runtime_needs_restage(&proj, &v_new));
        let repair = crate::engine_updater::browser_repair_offer(&proj).unwrap();
        assert!(repair.is_browser_repair());
        assert_eq!(repair.latest.version, "1.41.2");
        let plugin = v2.join("plugins/browser_visual_source.dll");
        std::fs::write(&plugin, b"plugin").unwrap();
        assert!(crate::engine_updater::browser_repair_offer(&proj).is_some());
        std::fs::write(rt_root.join("capture_service_client.dll"), b"dll").unwrap();
        assert!(crate::engine_updater::browser_repair_offer(&proj).is_none());
        std::fs::write(&plugin, b"").unwrap();
        assert!(crate::engine_updater::browser_repair_offer(&proj).is_some());
        assert_eq!(
            ensure_runtime_staged(&proj, &v_new).unwrap(),
            rt_root.join("TikTok LIVE Studio.exe")
        );
        assert_eq!(
            std::fs::read(rt_app.join("runtime/visual_sources.js")).unwrap(),
            b"js"
        );
        std::fs::remove_file(bridge.join("protocol_core.js")).unwrap();
        assert!(
            sync_bridge_js_into_runtime(&proj)
                .unwrap_err()
                .contains("protocol_core.js")
        );
        std::fs::write(rt_app.join("package.json"), r#"{"version":"1.42.0"}"#).unwrap();
        assert_eq!(
            ensure_runtime_staged(&proj, &v_new).unwrap_err(),
            ENGINE_NOT_INSTALLED_ERR
        );
        assert!(runtime_needs_restage(&proj, &v_cur));
        std::fs::write(rt_app.join("package.json"), r#"{"version":"1.41.2"}"#).unwrap();
        // CDN-updated newer standalone runtime must NOT downgrade to an older local OG install
        assert!(!runtime_needs_restage(&proj, &v_old));
        assert_eq!(staged_runtime_version(&proj).as_deref(), Some("1.41.2"));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn runtime_version_guard_validates_supported_staged_package_and_rejects_mismatch() {
        assert!(SUPPORTED_RUNTIME_VERSIONS.contains(&"1.41.2"));
        assert!(is_supported_runtime_version("1.41.2"));
        assert!(is_supported_runtime_version("v1.41.2"));
        assert!(!is_supported_runtime_version("1.42.0"));
        assert!(!is_supported_runtime_version("1.41.1"));
        assert!(!is_supported_runtime_version(""));

        assert_eq!(
            validate_runtime_version(Some("1.41.2")).as_deref(),
            Ok("1.41.2")
        );
        let err = validate_runtime_version(Some("1.43.0")).expect_err("1.43.0 must be rejected");
        assert!(err.contains("1.43.0") && err.contains("1.41.2"), "{err}");
        let none_err =
            validate_runtime_version(None).expect_err("missing version must be rejected");
        assert!(none_err.contains("1.41.2"), "{none_err}");

        // Verify read_staged_package_json_version reads `.runtime/resources/app/package.json`
        let root =
            std::env::temp_dir().join(format!("ttl_runtime_ver_guard_{}", std::process::id()));
        let app_dir = root.join(".runtime").join("resources").join("app");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&app_dir).unwrap();
        std::fs::write(
            app_dir.join("package.json"),
            r#"{"name":"TikTok LIVE Studio","version":"1.41.2"}"#,
        )
        .unwrap();
        assert_eq!(
            read_staged_package_json_version(&root).as_deref(),
            Some("1.41.2")
        );
        std::fs::write(
            app_dir.join("package.json"),
            r#"{"name":"TikTok LIVE Studio","version":"1.45.0"}"#,
        )
        .unwrap();
        let detected = read_staged_package_json_version(&root);
        assert_eq!(detected.as_deref(), Some("1.45.0"));
        assert!(validate_runtime_version(detected.as_deref()).is_err());

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn single_instance_lock_prevents_second_acquire_and_releases_on_drop() {
        let root = std::env::temp_dir().join(format!(
            "ttl_single_instance_{}_{}",
            std::process::id(),
            unique_pipe_token().unwrap()
        ));
        let lock1 = SingleInstanceLock::try_acquire(&root).expect("first lock must succeed");
        assert!(
            SingleInstanceLock::try_acquire(&root).is_none(),
            "second lock on same root must be rejected"
        );
        // Same process owns `lock1`, so `is_other_instance_running` is false for self
        assert!(!is_other_instance_running(&root));
        drop(lock1);
        let _lock2 =
            SingleInstanceLock::try_acquire(&root).expect("lock must be re-acquirable after drop");
    }

    // Windows named pipes / driver install: cannot run on other OSes.
    #[cfg(target_os = "windows")]
    #[test]
    fn cold_boot_retry_recovers_after_initial_pipe_timeout_and_skips_retry_when_not_installed() {
        assert!(COLD_BOOT_CONNECT_TIMEOUT >= Duration::from_secs(30));

        // Immediate pass-through for ENGINE_NOT_INSTALLED_ERR without invoking cleanup or retry.
        let mut attempts = 0usize;
        let mut cleanups = 0usize;
        let missing_res: Result<(), String> = spawn_with_cold_boot_retry(
            || {
                attempts += 1;
                Err(ENGINE_NOT_INSTALLED_ERR.into())
            },
            || {
                cleanups += 1;
            },
        );
        assert_eq!(missing_res.unwrap_err(), ENGINE_NOT_INSTALLED_ERR);
        assert_eq!(attempts, 1);
        assert_eq!(cleanups, 0);

        // Real process test: attempt 1 stalls/exits before opening pipes (simulating cold-boot abort),
        // child is killed & cleanup runs once, and attempt 2 binds both Named Pipes and serves RPC.
        let node_script = r#"
          const net = require('node:net');
          if (process.env.TTL_TEST_ATTEMPT === '1') {
            setTimeout(() => process.exit(1), 2000);
          } else {
            const secret = process.env.TTL_PIPE_SECRET || '';
            let resSock = null;
            const resSrv = net.createServer((s) => {
              s.setEncoding('utf8');
              let buf = '';
              s.on('data', (c) => {
                buf += c;
                const nl = buf.indexOf('\n');
                if (nl >= 0) {
                  if (JSON.parse(buf.slice(0, nl)).hello !== secret) { s.destroy(); return; }
                  resSock = s;
                  resSrv.close();
                }
              });
            });
            const reqSrv = net.createServer((s) => {
              s.setEncoding('utf8');
              let buf = '';
              let authed = false;
              s.on('data', (c) => {
                buf += c;
                let i;
                while ((i = buf.indexOf('\n')) >= 0) {
                  const line = buf.slice(0, i).trim();
                  buf = buf.slice(i + 1);
                  if (!line) continue;
                  if (!authed) {
                    if (JSON.parse(line).hello !== secret) { s.destroy(); return; }
                    authed = true;
                    reqSrv.close();
                    continue;
                  }
                  const msg = JSON.parse(line);
                  resSock.write(JSON.stringify({ id: msg.id, ok: true, result: { pong: true }, error: null }) + '\n');
                }
              });
            });
            resSrv.listen(process.env.TTL_RES_PIPE);
            reqSrv.listen(process.env.TTL_REQ_PIPE);
          }
        "#;

        let mut spawn_calls = 0usize;
        let mut cleanup_calls = 0usize;
        let client = spawn_with_cold_boot_retry(
            || {
                spawn_calls += 1;
                BridgeClient::spawn(BridgeSpawnConfig {
                    program: PathBuf::from("node"),
                    args: vec!["-e".into(), node_script.into()],
                    extra_env: vec![("TTL_TEST_ATTEMPT".into(), spawn_calls.to_string())],
                    connect_timeout: if spawn_calls == 1 {
                        Duration::from_millis(200)
                    } else {
                        Duration::from_secs(10)
                    },
                })
            },
            || {
                cleanup_calls += 1;
            },
        )
        .expect("second cold-boot attempt should succeed");

        assert_eq!(spawn_calls, 2);
        assert_eq!(cleanup_calls, 1);
        let pong = client
            .call("bridge.ping", json!({}), Duration::from_secs(3))
            .expect("ping after cold-boot retry");
        assert_eq!(pong["pong"], true);
    }
}

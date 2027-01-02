use super::*;
use crate::app::docks::{StudioDockTab, default_dock_state, load_dock_workspace};
use egui_dock::DockState;

mod actions;
mod sync;
mod workers;

pub(in crate::app) use sync::layer_shown_in_scene;
pub(in crate::app) use workers::*;

/// Default capture rate for newly added Browser Sources (halves software rasterizer
/// and SharedMemory pressure compared to 60 FPS; users can still choose 60 in Properties).
pub(in crate::app) const DEFAULT_BROWSER_SOURCE_FPS: u32 = 30;

pub(in crate::app) fn native_capture_candidates(layers: &[Value]) -> Vec<Value> {
    if layers
        .iter()
        .any(|l| l["visible"] != false && matches!(l["kind"].as_str(), Some("game" | "window")))
    {
        crate::win_preview::capture_windows()
    } else {
        Vec::new()
    }
}

// Broadcast Studio Color System
pub(in crate::app) const BG_STAGE: Color32 = Color32::from_rgb(11, 13, 17); // #0B0D11
pub(in crate::app) const BG_CANVAS: Color32 = Color32::from_rgb(7, 8, 11); // #07080B
pub(in crate::app) const BG_CHROME: Color32 = Color32::from_rgb(15, 18, 24); // #0F1218
pub(in crate::app) const BG_DOCK: Color32 = Color32::from_rgb(19, 23, 31); // #13171F
pub(in crate::app) const BG_SURFACE: Color32 = Color32::from_rgb(25, 30, 40); // #191E28
pub(in crate::app) const BG_INPUT: Color32 = Color32::from_rgb(15, 19, 26); // #0F131A
pub(in crate::app) const BG_ROW_HOVER: Color32 = Color32::from_rgb(28, 35, 48); // #1C2330
pub(in crate::app) const BG_ROW_SELECTED: Color32 = Color32::from_rgb(33, 41, 56); // #212938

pub(in crate::app) const BORDER_DOCK: Color32 = Color32::from_rgb(35, 41, 54); // #232936
pub(in crate::app) const BORDER_SUBTLE: Color32 = Color32::from_rgb(29, 35, 46); // #1D232E
pub(in crate::app) const BORDER_CONTROL: Color32 = Color32::from_rgb(44, 53, 70); // #2C3546

pub(in crate::app) const TEXT_PRIMARY: Color32 = Color32::from_rgb(241, 245, 249); // #F1F5F9
pub(in crate::app) const TEXT_SECONDARY: Color32 = Color32::from_rgb(148, 163, 184); // #94A3B8
pub(in crate::app) const TEXT_MUTED: Color32 = Color32::from_rgb(100, 116, 139); // #64748B

pub(in crate::app) const ACCENT_CRIMSON: Color32 = Color32::from_rgb(225, 29, 72); // #E11D48
pub(in crate::app) const STATE_EMERALD: Color32 = Color32::from_rgb(16, 185, 129); // #10B981
pub(in crate::app) const STATE_AMBER: Color32 = Color32::from_rgb(245, 158, 11); // #F59E0B
pub(in crate::app) const STATE_RED: Color32 = Color32::from_rgb(239, 68, 68); // #EF4444

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app) enum SettingsTab {
    Stream,
    Output,
    Video,
    Audio,
    AutoAdapt,
    Hotkeys,
    About,
}

pub(in crate::app) const UNDO_STEPS: usize = 50;
pub(in crate::app) const DOCK_BUTTON_H: f32 = 26.0;

pub(in crate::app) const TRANSFORM_BAR_BUTTONS: [(&str, &str); 7] = [
    ("Fit", "Fit to canvas"),
    ("Fill", "Fill canvas"),
    ("Stretch", "Stretch to canvas"),
    ("Center", "Center on canvas"),
    ("Flip H", "Flip horizontal"),
    ("Flip V", "Flip vertical"),
    ("Reset", "Reset transform"),
];
pub(in crate::app) const TRANSFORM_BAR_ACTIONS: [LayerAction; 7] = [
    LayerAction::Fit,
    LayerAction::Fill,
    LayerAction::Stretch,
    LayerAction::Center,
    LayerAction::FlipH,
    LayerAction::FlipV,
    LayerAction::Reset,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::app) enum LayerAction {
    Properties,
    Filters,
    CopyFilters,
    PasteFilters,
    Fit,
    Fill,
    Stretch,
    Center,
    FlipH,
    FlipV,
    Reset,
    ResetCrop,
    GroupIntoNewGroup,
    AssignToGroup(Option<usize>),
    PullIntoThisGroup(usize),
    Ungroup,
    Duplicate,
    ToggleVisible,
    ToggleLock,
    ToggleRatioLock,
    MoveUp,
    MoveDown,
    Remove,
    /// Item menu klik kanan deklarasi plugin (aksi host / set:k=v).
    PluginMenu(String),
}

impl LayerAction {
    pub(in crate::app) fn enabled_for(&self, layer: &ObsLayer) -> bool {
        match self {
            Self::Fit | Self::Center => !layer.locked,
            Self::Fill | Self::Stretch | Self::Reset => !layer.locked && !layer.ratio_locked,
            Self::ResetCrop => layer.kind.supports_crop() && !layer.locked && layer.has_crop(),
            Self::GroupIntoNewGroup | Self::AssignToGroup(_) => layer.kind != LayerKind::Group,
            Self::PullIntoThisGroup(_) | Self::Ungroup => layer.kind == LayerKind::Group,
            _ => true,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::app) enum ConfirmAction {
    EndLive,
    RemoveScene(usize),
    ConsumeBoostCard { card_id: String, task_id: String },
}

#[derive(Debug, Clone)]
pub(in crate::app) struct SceneSnapshot {
    pub(in crate::app) scenes: Vec<ObsScene>,
    pub(in crate::app) active_scene_idx: usize,
}

#[derive(Clone, Copy, PartialEq, Eq, serde::Deserialize)]
pub(in crate::app) struct PreviewSurface {
    pid: u32,
    handle: usize,
    serial: u64,
}

pub(in crate::app) struct SyncedScene {
    pub(in crate::app) layers: Vec<SyncedLayerInfo>,
    pub(in crate::app) waiting: Vec<Value>,
    pub(in crate::app) surface: Option<PreviewSurface>,
}

pub(in crate::app) enum WorkerMsg {
    BridgeReady {
        client: Arc<BridgeClient>,
        ping: Value,
        auth: Option<Value>,
    },
    AuthUpdated(Value),
    QrReady {
        qr_url: String,
        qr_png_base64: String,
        token: String,
        client_secret: String,
    },
    QrPollState {
        status: String,
        auth: Option<Value>,
    },
    HardwareLoaded {
        catalog: Box<HardwareCatalog>,
        cameras_enumerated: bool,
    },
    GameTagsLoaded(Vec<GameTag>),
    GiftsLoaded((String, String), Vec<super::wishes::Gift>),
    BoostCardsLoaded(Vec<BoostCard>),
    BoostCardsLoadFailed {
        message: String,
        report_error: bool,
    },
    BoostCardConsumed {
        task_id: String,
        end_time: i64,
    },
    BoostedUsersUpdated(i64),
    BrowserContentBoundsReady(Vec<BrowserContentBounds>),
    AudioPeaksUpdated(HashMap<String, [f32; 2]>),
    ImageFilePicked {
        for_edit_layer_id: Option<String>,
        path: String,
    },
    MediaFilePicked {
        for_edit_layer_id: Option<String>,
        path: String,
    },
    SlideshowImagesPicked {
        layer_id: String,
        paths: Vec<String>,
    },
    LutFilePicked {
        layer_id: String,
        filter_id: String,
        path: String,
    },
    RecordFolderPicked(String),
    AlertSoundPicked {
        kind: LiveFeedKind,
        path: String,
    },
    AlertBgImagePicked(String),
    SoundboardFilePicked(String),
    SoundboardReplacePicked(String, String),
    AlertCardRendered {
        layer_id: String,
        path: String,
        width: u32,
        height: u32,
        seq: u64,
    },
    /// Custom-CSS web render failed/timed out: fall back to native.
    AlertCardFailed {
        layer_id: String,
        seq: u64,
    },
    ObsSceneFilePicked(String),
    ScenesExported(String),
    ScenesExportFailed(String),
    ScenesExportCancelled,
    RecordingStarted {
        stream_id: String,
        output_path: String,
    },
    RecordingStopped(Result<String, String>),
    SceneSynced(Result<SyncedScene, String>),
    ZoomFollowUpdated(Result<(), String>),
    WindowsProbed {
        generation: u64,
        found: bool,
    },
    LiveStarted {
        room_id: String,
        stream_id: String,
    },
    HighlightResult {
        room: String,
        result: String,
    },
    LiveStopped,
    LiveDropped(String),
    ChatSent {
        content: String,
        ok: bool,
        error: Option<String>,
    },
    GiftCacheMiss(String),
    AvatarLoaded {
        url: String,
        image: Option<ColorImage>,
    },
    StreamSyncState(Option<String>),
    LiveSample(diagnostics::Sample),
    TelemetryTick {
        send_bitrate_kbps: f64,
        enc_fps: f64,
        total_drops: i64,
        delay_ms: i64,
        cpu_percent: f64,
        gpu_percent: f64,
        adapt: Option<AutoAdaptDecision>,
    },
    EngineNotInstalled,
    EngineUpdateChecked {
        result: Result<EngineUpdateCheck, String>,
        auto_install: bool,
    },
    EngineDownloadProgress(EngineDownloadProgress),
    EngineInstallFinished(Result<String, String>),
    WishesInstalled(Result<(), String>),
    CameraProgress(EngineDownloadProgress),
    CameraInstalled(Result<(), String>),
    CdnPackInstalled {
        pack_id: String,
        result: Result<(), String>,
    },
    UserExtensionInstalled(Result<String, String>),
    PluginCatalogLoaded(Result<Vec<studio_core::extensions::CatalogPlugin>, String>),
    MobileCastProgress(EngineDownloadProgress),
    MobileCastFinished(Result<usize, String>),
    MobileCastFirewallChecked(MobileCastFirewallStatus),
    MobileCastFirewallRepaired(Result<MobileCastFirewallStatus, String>),
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::app) struct AlertPreviewCacheKey {
    pub path: String,
    pub asset_rev: u64,
    pub mtime_ns: u128,
    pub byte_len: u64,
}

#[derive(Debug, Clone)]
pub(in crate::app) struct PendingAlertWebRender {
    pub seq: u64,
    pub layer_id: String,
    pub out_path: PathBuf,
    pub params: Value,
    pub due_at: Instant,
}

#[derive(Debug, Clone, Default)]
pub(in crate::app) struct MobileCastRuntimeState {
    pub state: String,
    pub device_model: String,
    pub error_code: i64,
    pub reason: String,
    pub message: String,
    pub cast_name: String,
    pub protocol: u8,
}

pub(crate) fn resolve_project_root() -> PathBuf {
    // A complete package root has the bridge entry point beside the exe.
    // Requiring the file (not just any `bridge` directory) avoids latching
    // onto an unrelated parent folder when the bare exe is run elsewhere.
    fn is_package_root(dir: &Path) -> bool {
        dir.join("bridge/app/bridge.js").is_file()
    }
    if let Ok(env_root) = std::env::var("TTL_PROJECT_ROOT") {
        let p = PathBuf::from(env_root);
        if is_package_root(&p) {
            return p;
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        let mut cur = exe.parent();
        while let Some(dir) = cur {
            if is_package_root(dir) {
                return dir.to_path_buf();
            }
            cur = dir.parent();
        }
        // Bare exe without its supporting files: anchor state beside the
        // exe so paths in errors are meaningful; engine setup will report
        // the incomplete package instead of failing cryptically.
        if let Some(dir) = exe.parent() {
            return dir.to_path_buf();
        }
    }
    if let Ok(cwd) = std::env::current_dir()
        && is_package_root(&cwd)
    {
        return cwd;
    }
    PathBuf::from(".")
}

pub(in crate::app) fn now_unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

pub(in crate::app) fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

pub(in crate::app) fn next_unique_id(prefix: &str) -> String {
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    format!("{prefix}_{}_{}", now_unix_ms(), n)
}

pub(in crate::app) fn userdata_dir(project_root: &Path) -> PathBuf {
    resolve_userdata_dir(project_root)
}

pub(in crate::app) fn profile_file_path(project_root: &Path) -> PathBuf {
    userdata_dir(project_root).join("obs_studio_profile.json")
}

pub(in crate::app) fn game_tags_cache_path(project_root: &Path) -> PathBuf {
    userdata_dir(project_root).join("game_tags_cache.json")
}

pub(in crate::app) fn load_cached_game_tags(project_root: &Path) -> Vec<GameTag> {
    let Ok(bytes) = std::fs::read(game_tags_cache_path(project_root)) else {
        return Vec::new();
    };
    let json = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    serde_json::from_slice::<Vec<GameTag>>(json).unwrap_or_default()
}

pub(in crate::app) fn save_cached_game_tags(
    project_root: &Path,
    tags: &[GameTag],
) -> std::io::Result<()> {
    std::fs::create_dir_all(userdata_dir(project_root))?;
    let path = game_tags_cache_path(project_root);
    let tmp = path.with_extension(format!("{}-{}.tmp", std::process::id(), now_unix_ms()));
    write_new_profile_file(&tmp, &serde_json::to_vec(tags)?)?;
    if let Err(err) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(tmp);
        return Err(err);
    }
    Ok(())
}

pub(crate) const APP_WINDOW_TITLE: &str = "TikTok Rust Lite";

fn fresh_profile() -> ObsProfile {
    ObsProfile {
        audio_channels: default_initial_audio_channels(),
        audio_default_migrated: true,
        mic_mono_migrated: true,
        mic_ans_default_migrated: true,
        mobile_cast_monitor_migrated: true,
        ..ObsProfile::default()
    }
}

fn write_new_profile_file(path: &Path, data: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut file = std::fs::File::create_new(path)?;
    if let Err(err) = file.write_all(data).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = std::fs::remove_file(path);
        return Err(err);
    }
    Ok(())
}

fn load_saved_profile(project_root: &Path) -> std::io::Result<(ObsProfile, Option<String>)> {
    let path = profile_file_path(project_root);
    let raw = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok((fresh_profile(), None));
        }
        Err(err) => return Err(err),
    };
    let json = raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&raw);
    if let Ok(mut prof) = serde_json::from_slice::<ObsProfile>(json) {
        prof.normalize_video_settings();
        if prof.scenes.is_empty() {
            prof.scenes.push(ObsScene {
                id: "scene_1".into(),
                name: "Scene 1".into(),
                layers: Vec::new(),
            });
        }
        if prof.active_scene_idx >= prof.scenes.len() {
            prof.active_scene_idx = 0;
        }
        // Legacy profiles may contain an absolute `image_path` on Browser layers, or a stale
        // symmetric Fill crop on maximized 16:9 games/windows (`1920x1009` on `1920x1080`).
        let heal_scenes = |scenes: &mut [ObsScene], w: f32, h: f32| {
            for scene in scenes {
                for layer in &mut scene.layers {
                    if layer.kind == LayerKind::Browser {
                        layer.image_path.clear();
                    } else {
                        layer.heal_stale_maximized_fill_crop(w, h);
                    }
                }
            }
        };
        let prof_w = prof.width as f32;
        let prof_h = prof.height as f32;
        heal_scenes(&mut prof.scenes, prof_w, prof_h);
        if let Some(other) = &mut prof.other_layout {
            let ow = other.width.max(1) as f32;
            let oh = other.height.max(1) as f32;
            heal_scenes(&mut other.scenes, ow, oh);
        }
        // Migrate legacy inline `cached_game_tags` (~110 KB) out of `obs_studio_profile.json`
        // into `game_tags_cache.json` so frequent profile autosaves stay ~3 KB.
        if !prof.cached_game_tags.is_empty() {
            if !game_tags_cache_path(project_root).is_file() {
                let _ = save_cached_game_tags(project_root, &prof.cached_game_tags);
            }
        } else {
            prof.cached_game_tags = load_cached_game_tags(project_root);
        }
        return Ok((prof, None));
    }

    // Keep the exact input, including a BOM or invalid UTF-8. Never overwrite
    // a previous recovery copy or permit autosave if the backup failed.
    let backup = path.with_extension(format!(
        "corrupt-{}-{}.json",
        now_unix_ms(),
        std::process::id()
    ));
    write_new_profile_file(&backup, &raw)?;
    Ok((
        fresh_profile(),
        Some(format!(
            "Profile could not be loaded. Original saved to {}",
            backup.display()
        )),
    ))
}

fn save_profile_to_disk(project_root: &Path, profile: &ObsProfile) -> std::io::Result<()> {
    std::fs::create_dir_all(userdata_dir(project_root))?;
    let path = profile_file_path(project_root);
    let tmp = path.with_extension(format!("{}-{}.tmp", std::process::id(), now_unix_ms()));
    write_new_profile_file(&tmp, &serde_json::to_vec_pretty(profile)?)?;
    if let Err(err) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(tmp);
        return Err(err);
    }
    Ok(())
}

struct ProfileSaveQueue {
    pending: Option<ObsProfile>,
    writing: bool,
    closed: bool,
}

/// Single-slot coalescing background profile writer so fader drags, source transforms, and hotkey
/// edits never stall the 60 FPS UI thread on `File::sync_all()` + NTFS rename.
pub(in crate::app) struct ProfileSaver {
    project_root: PathBuf,
    inner: Arc<(std::sync::Mutex<ProfileSaveQueue>, std::sync::Condvar)>,
}

impl ProfileSaver {
    pub(in crate::app) fn spawn(project_root: PathBuf, tx: mpsc::Sender<WorkerMsg>) -> Self {
        let inner = Arc::new((
            std::sync::Mutex::new(ProfileSaveQueue {
                pending: None,
                writing: false,
                closed: false,
            }),
            std::sync::Condvar::new(),
        ));
        let bg_inner = Arc::clone(&inner);
        let bg_root = project_root.clone();
        let _ = thread::Builder::new()
            .name("ttl-profile-saver".into())
            .spawn(move || {
                set_current_thread_below_normal();
                let (lock, cvar) = &*bg_inner;
                loop {
                    let mut guard = match lock.lock() {
                        Ok(g) => g,
                        Err(p) => p.into_inner(),
                    };
                    while guard.pending.is_none() && !guard.closed {
                        guard = match cvar.wait(guard) {
                            Ok(g) => g,
                            Err(p) => p.into_inner(),
                        };
                    }
                    if guard.pending.is_none() && guard.closed {
                        break;
                    }
                    // Coalesce burst edits within a 50ms window unless shutting down.
                    if !guard.closed {
                        let (g, _) = match cvar.wait_timeout(guard, Duration::from_millis(50)) {
                            Ok(pair) => pair,
                            Err(p) => p.into_inner(),
                        };
                        guard = g;
                    }
                    let Some(snapshot) = guard.pending.take() else {
                        if guard.closed {
                            break;
                        }
                        continue;
                    };
                    guard.writing = true;
                    drop(guard);

                    if let Err(err) = save_profile_to_disk(&bg_root, &snapshot) {
                        let _ = tx.send(WorkerMsg::Error(format!("Could not save profile: {err}")));
                    }

                    let mut done = match lock.lock() {
                        Ok(g) => g,
                        Err(p) => p.into_inner(),
                    };
                    done.writing = false;
                    cvar.notify_all();
                }
            });
        Self {
            project_root,
            inner,
        }
    }

    pub(in crate::app) fn enqueue(&self, profile: &ObsProfile) {
        let (lock, cvar) = &*self.inner;
        let mut guard = match lock.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        if !guard.closed {
            guard.pending = Some(profile.clone());
            cvar.notify_one();
        }
    }

    pub(in crate::app) fn flush_now(&self, profile: &ObsProfile) -> std::io::Result<()> {
        let (lock, cvar) = &*self.inner;
        let mut guard = match lock.lock() {
            Ok(g) => g,
            Err(p) => p.into_inner(),
        };
        guard.pending = None;
        guard.closed = true;
        cvar.notify_all();
        while guard.writing {
            guard = match cvar.wait(guard) {
                Ok(g) => g,
                Err(p) => p.into_inner(),
            };
        }
        drop(guard);
        save_profile_to_disk(&self.project_root, profile)
    }
}

impl Drop for ProfileSaver {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.inner;
        if let Ok(mut guard) = lock.lock() {
            guard.closed = true;
            cvar.notify_all();
        }
    }
}

pub(in crate::app) fn format_account_handle(nickname: &str, uid: &str) -> String {
    let clean_nick = nickname.trim().trim_start_matches('@');
    if !clean_nick.is_empty() {
        format!("@{clean_nick}")
    } else {
        let clean_uid = uid.trim().trim_start_matches('@');
        if !clean_uid.is_empty() {
            format!("@{clean_uid}")
        } else {
            "Account".to_string()
        }
    }
}

const BRIDGE_READINESS_TIMEOUT: Duration = Duration::from_secs(70);
const BRIDGE_READINESS_POLL_INTERVAL: Duration = Duration::from_millis(250);

fn wait_for_bridge_readiness(
    mut ping_bridge: impl FnMut() -> Result<Value, String>,
    timeout: Duration,
    poll_interval: Duration,
) -> Result<Value, String> {
    let deadline = Instant::now() + timeout;
    loop {
        let ping = match ping_bridge() {
            Ok(ping) => ping,
            Err(err) if Instant::now() >= deadline => {
                return Err(format!("Bridge ping failed before it became ready: {err}"));
            }
            Err(_) => {
                let remaining = deadline.saturating_duration_since(Instant::now());
                let sleep_for = poll_interval.min(remaining);
                if !sleep_for.is_zero() {
                    std::thread::sleep(sleep_for);
                }
                continue;
            }
        };
        if !ping["pong"].as_bool().unwrap_or(false) {
            return Err("bridge.ping did not return pong=true".into());
        }

        let ttnet_ready = ping["ttnetReady"].as_bool().unwrap_or(false);
        let meta_sec_ready = ping["metaSecReady"].as_bool().unwrap_or(false);
        if ttnet_ready && meta_sec_ready {
            return Ok(ping);
        }
        if Instant::now() >= deadline {
            return Err(if !ttnet_ready {
                "TikTok network transport failed to initialize. Check your internet connection."
                    .into()
            } else {
                "TikTok request signing failed to initialize. Please restart the app.".into()
            });
        }
        std::thread::sleep(poll_interval);
    }
}

pub(crate) fn run_headless_self_check(project_root: &Path) -> Result<(), String> {
    // When no staged `.runtime` or official TikTok LIVE Studio installation exists (for example,
    // on a clean CI runner), or when a live TikTok Rust Lite session already owns `project_root`,
    // run a non-destructive offline self-check so we never disturb an active broadcast.
    let live_instance_active = studio_core::bridge_client::is_other_instance_running(project_root);
    let has_runtime = !live_instance_active
        && (is_standalone_runtime_ready(project_root)
            || studio_core::bridge_client::resolve_tiktok_install_dir().is_ok());
    if !has_runtime {
        if !live_instance_active {
            for rel in [
                "bridge/app/bridge.js",
                "bridge/app/protocol_core.js",
                "bridge/app/browser_source_preload.js",
                "bridge/app/rpc/auth.js",
                "bridge/app/protocol/ipc_browser.js",
                "bridge/app/runtime/browser_source.js",
                "bridge/app/runtime/capture_guard.js",
                "bridge/app/runtime/visual_sources.js",
                "bridge/app/runtime/preview_surface.js",
                "scripts/extract_mediasdk_proto.js",
            ] {
                let p = project_root.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR));
                if !p.is_file() {
                    return Err(format!("Offline self-check missing required file: {rel}"));
                }
            }
        }
        let rec = recommend_profile(6_000_000.0, false)?;
        let prof_json = serde_json::to_string(&ObsProfile::default())
            .map_err(|e| format!("Profile serialization failed: {e}"))?;
        let _: ObsProfile = serde_json::from_str(&prof_json)
            .map_err(|e| format!("Profile deserialization failed: {e}"))?;
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "ok": true,
                "mode": "offline",
                "appVersion": env!("CARGO_PKG_VERSION"),
                "supportedRuntimes": SUPPORTED_RUNTIME_VERSIONS,
                "recommendedSampleProfile": {
                    "width": rec.width,
                    "height": rec.height,
                    "fps": rec.fps,
                    "bitrateKbps": rec.bitrate_kbps,
                },
            }))
            .unwrap_or_default()
        );
        return Ok(());
    }

    let client = BridgeClient::spawn_official_headless(project_root)?;
    wait_for_bridge_readiness(
        || client.call("bridge.ping", json!({}), Duration::from_secs(10)),
        BRIDGE_READINESS_TIMEOUT,
        BRIDGE_READINESS_POLL_INTERVAL,
    )?;

    let auth = client.call("auth.getStatus", json!({}), Duration::from_secs(12))?;
    let qr_check = match client.call("auth.getQrCode", json!({}), Duration::from_secs(15)) {
        Ok(qr) => {
            let tok = qr["data"]["token"].as_str().unwrap_or("");
            let sec = qr["data"]["clientSecret"].as_str().unwrap_or("");
            let url = qr["data"]["qrcode_index_url"].as_str().unwrap_or("");
            let poll = if !tok.is_empty() {
                client
                    .call(
                        "auth.checkQrConnect",
                        json!({ "token": tok, "clientSecret": sec }),
                        Duration::from_secs(12),
                    )
                    .unwrap_or_else(|e| json!({ "error": e }))
            } else {
                json!({})
            };
            json!({
                "hasToken": !tok.is_empty(),
                "hasClientSecret": !sec.is_empty(),
                "hasCleanUrl": url.starts_with("http"),
                "pollStatus": poll["data"]["status"],
                "pollDomain": poll["data"]["domain"],
            })
        }
        Err(e) => json!({ "error": e }),
    };

    let sources = client.call(
        "mediasdk.listSources",
        json!({"includeCameras": studio_core::engine_updater::is_camera_installed(project_root)}),
        Duration::from_secs(40),
    )?;
    let catalog = parse_hardware_catalog(&sources);

    let encoders_check = match client.call(
        "mediasdk.selfCheckEncoders",
        json!({}),
        Duration::from_secs(20),
    ) {
        Ok(enc) => enc,
        Err(err) => json!({ "supported": false, "error": err }),
    };

    let sample_layers = if let Some(m) = catalog.monitors.first() {
        vec![json!({
            "id": "selfcheck_mon",
            "kind": "monitor",
            "sourceKey": m.key,
            "payload": m.payload,
            "x": 0.0,
            "y": 0.0,
            "width": 1920.0,
            "height": 1080.0,
            "sourceWidth": m.source_width,
            "sourceHeight": m.source_height,
            "visible": true,
            "showCursor": true,
        })]
    } else {
        vec![]
    };
    let has_sample_layers = !sample_layers.is_empty();
    let obs_sync = client.call(
        "mediasdk.syncObsScene",
        json!({
            "width": 1920,
            "height": 1080,
            "fps": 60,
            "previewEnabled": has_sample_layers,
            "layers": sample_layers,
            "audioChannels": [],
        }),
        Duration::from_secs(20),
    )?;

    let canvas_pixels_check = if has_sample_layers {
        match client.call(
            "mediasdk.verifyCanvasPixels",
            json!({}),
            Duration::from_secs(15),
        ) {
            Ok(val) => val,
            Err(err) => {
                if err.contains("Unknown") || err.contains("Unsupported") {
                    json!({ "supported": false, "error": err })
                } else {
                    json!({ "ok": false, "error": err })
                }
            }
        }
    } else {
        json!({ "skipped": true, "reason": "no monitor sources enumerated" })
    };

    if has_sample_layers && canvas_pixels_check["ok"].as_bool() == Some(false) {
        client.shutdown();
        return Err(format!(
            "Canvas pixel verification failed: {canvas_pixels_check}"
        ));
    }

    let prof = recommend_profile(8_500_000.0, false)?;
    let stream_cfg = build_start_stream_config(&StartStreamInput {
        stream_id: "selfcheck_stream".into(),
        room_id: "selfcheck_room".into(),
        uid: "selfcheck_uid".into(),
        now_ms: now_unix_ms(),
        primary_push_url: "rtmpq://push-quic.tiktokcdn.com/live/selfcheck".into(),
        fallback_rtmp_url: "rtmp://push-rtmp.tiktokcdn.com/live/selfcheck".into(),
        rtmp_push_url_params: r#"{"quic":{"enable_bbr":1}}"#.into(),
        bitrate_kbps: prof.bitrate_kbps,
        audio_bitrate_kbps: 160,
        audio_codec_name: "FDK_AAC".into(),
        width: prof.width,
        height: prof.height,
        is_game_topic: true,
        net_mode: 0,
        cdn_ips: "203.0.113.1".into(),
    })?;
    let adapt = evaluate_auto_adapt(&LiveHealthMetrics {
        cpu_usage: 0.45,
        memory_usage: 0.50,
        gpu3d_usage: 0.40,
        render_no_stutter_ratio: 1.0,
        encode_no_stutter_ratio: 1.0,
        push_no_stutter_ratio: 1.0,
        current_width: prof.width,
        current_height: prof.height,
        current_fps: prof.fps,
        current_bitrate_kbps: prof.bitrate_kbps,
        is_portrait: false,
    })?;

    let ping_after = client.call("bridge.ping", json!({}), Duration::from_secs(5))?;
    client.shutdown();
    if !ping_after["mediaSdkReady"].as_bool().unwrap_or(false) {
        return Err("Media engine did not stay active after device enumeration".into());
    }

    let report = json!({
        "selfCheck": "PASS",
        "bridgePing": ping_after,
        "authStatus": auth,
        "multiRegionQrCheck": qr_check,
        "obsSceneSync": obs_sync,
        "canvasPixelsCheck": canvas_pixels_check,
        "encodersCheck": encoders_check,
        "enumeratedSources": {
            "monitors": catalog.monitors.len(),
            "windows": catalog.windows.len(),
            "games": catalog.games.len(),
            "cameras": catalog.cameras.len(),
            "microphones": catalog.mics.len(),
            "speakers": catalog.speakers.len(),
            "videoEncoders": catalog.encoders.len(),
        },
        "verifiedAlgorithms": {
            "recommendedProfile": prof,
            "primaryStreamType": stream_cfg["streamInfo"]["type"],
            "audioCodecName": stream_cfg["audioCodec"]["codecName"],
            "autoAdaptAction": adapt.action,
        }
    });
    println!(
        "{}",
        serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".into())
    );
    Ok(())
}

pub struct StudioLiteApp {
    pub(in crate::app) project_root: PathBuf,
    pub(in crate::app) egui_ctx: egui::Context,
    pub(in crate::app) tx: mpsc::Sender<WorkerMsg>,
    pub(in crate::app) rx: mpsc::Receiver<WorkerMsg>,
    pub(in crate::app) bridge: Option<Arc<BridgeClient>>,

    // Window & Taskbar Icon (loaded at runtime from local TikTok LIVE Studio installation)
    pub(in crate::app) win32_window_icons: Option<OwnedWin32WindowIcons>,
    pub(in crate::app) win32_icons_applied: bool,

    // Runtime & Account state
    pub(in crate::app) busy_label: Option<String>,
    pub(in crate::app) error_banner: Option<String>,
    pub(in crate::app) ttnet_ready: bool,
    pub(in crate::app) metasec_ready: bool,
    pub(in crate::app) mediasdk_ready: bool,
    pub(in crate::app) logged_in: bool,
    pub(in crate::app) uid: String,
    pub(in crate::app) nickname: String,
    pub(in crate::app) host_avatar_url: String,

    // Account Modal
    pub(in crate::app) show_account_modal: bool,
    pub(in crate::app) qr_texture: Option<TextureHandle>,
    pub(in crate::app) qr_token: Option<String>,
    pub(in crate::app) qr_client_secret: String,
    pub(in crate::app) qr_scan_status: String,
    pub(in crate::app) qr_poll_inflight: Arc<AtomicBool>,
    pub(in crate::app) last_qr_poll: Instant,

    // Scenes, Sources, Audio Mixer, Output Profile
    pub(in crate::app) profile: ObsProfile,
    pub(in crate::app) dock_state: DockState<StudioDockTab>,
    profile_read_only: bool,
    pub(in crate::app) profile_saver: ProfileSaver,
    pub(in crate::app) catalog: HardwareCatalog,
    pub(in crate::app) selected_layer_id: Option<String>,
    pub(in crate::app) active_drag: Option<ActiveCanvasDrag>,

    // Live Preview & VU Meter Workers (2 persistent reusable threads, zero per-tick OS thread churn)
    pub(in crate::app) preview_texture: Option<TextureHandle>,
    pub(in crate::app) program_preview_texture: Option<TextureHandle>,
    pub(in crate::app) preview_scene_gen: u64,
    pub(in crate::app) program_scene_gen: u64,
    pub(in crate::app) preview_tex_slot: u8,
    pub(in crate::app) program_tex_slot: u8,
    pub(in crate::app) preview_worker: PreviewWorker,
    pub(in crate::app) last_preview_tick: Instant,
    pub(in crate::app) last_stage_phys_size: Option<(u32, u32)>,
    pub(in crate::app) editor_sampling: Option<(u32, u64)>,
    /// Bridge pid whose live-event wake callback is registered.
    pub(in crate::app) bridge_wake_pid: u32,
    pub(in crate::app) sampling_seq: u64,
    pub(in crate::app) preview_buffers_trimmed: bool,
    pub(in crate::app) preview_paused_by_eco: bool,
    pub(in crate::app) audio_peaks: HashMap<String, [f32; 2]>,
    pub(in crate::app) system_mic_levels: HashMap<String, (u8, bool)>,
    pub(in crate::app) default_system_mic_level: Option<(u8, bool)>,
    pub(in crate::app) peaks_inflight: Arc<AtomicBool>,
    pub(in crate::app) peaks_worker_tx: mpsc::SyncSender<Arc<BridgeClient>>,
    pub(in crate::app) last_peaks_tick: Instant,
    pub(in crate::app) sync_inflight: Arc<AtomicBool>,
    pub(in crate::app) scene_sync_pending: bool,
    pub(in crate::app) scene_synced_once: bool,
    #[cfg(windows)]
    pub(in crate::app) virtual_camera: Option<VirtualCamera>,
    pub(in crate::app) preview_surface: Option<PreviewSurface>,
    pub(in crate::app) preview_windows: HashMap<String, (u64, u32)>,
    pub(in crate::app) waiting_windows: Arc<[Value]>,
    pub(in crate::app) last_window_check: Instant,
    pub(in crate::app) window_probe_inflight: bool,
    pub(in crate::app) zoom_follow_inflight: Arc<AtomicBool>,
    pub(in crate::app) zoom_follow_last_pointer: Option<(i32, i32)>,
    /// Geometry last sent to the bridge per zoom-follow layer:
    /// (id, [x, y, width, height, source_w, source_h, crop_l, crop_t,
    /// crop_r, crop_b] as f32 bits). Dedupe compares this, not just the
    /// pointer, so a window/display moving or resizing under a stationary
    /// cursor still recenters the zoom.
    pub(in crate::app) zoom_follow_last_sent: Vec<(String, [u32; 10])>,
    /// After a failed zoom update, retry no sooner than this instant so a
    /// persistently inactive source does not spam the bridge every tick.
    pub(in crate::app) zoom_follow_retry_after: Option<Instant>,
    pub(in crate::app) zoom_follow_last_scene_gen: u64,
    pub(in crate::app) last_zoom_follow_check: Instant,
    pub(in crate::app) preview_frames_after_sync: u32,
    pub(in crate::app) scene_dirty: bool,
    pub(in crate::app) last_scene_sync: Instant,
    pub(in crate::app) browser_loading_layers: HashMap<String, Instant>,
    pub(in crate::app) browser_bounds: HashMap<String, Rect>,
    pub(in crate::app) browser_frame_memo: HashMap<String, Rect>,
    pub(in crate::app) mobile_cast_states: HashMap<String, MobileCastRuntimeState>,
    pub(in crate::app) mobile_cast_reconnect_nonces: HashMap<String, u64>,
    pub(in crate::app) mobile_cast_firewall: Option<MobileCastFirewallStatus>,
    pub(in crate::app) mobile_cast_firewall_inflight: bool,
    pub(in crate::app) mobile_cast_firewall_msg: String,
    pub(in crate::app) last_mobile_cast_firewall_check: Instant,
    pub(in crate::app) last_slideshow_tick: Instant,
    pub(in crate::app) auto_screenshot_path: Option<PathBuf>,
    pub(in crate::app) auto_screenshot_requested: bool,
    pub(in crate::app) startup_instant: Instant,

    // OBS Studio Mode, Canvas Zoom, & Transitions
    pub(in crate::app) studio_mode: bool,
    pub(in crate::app) program_scene_idx: usize,
    pub(in crate::app) active_transition: Option<ActiveTransitionAnim>,
    pub(in crate::app) canvas_zoom: CanvasZoomMode,
    pub(in crate::app) canvas_pan: Vec2,
    pub(in crate::app) last_canvas_scale: f32,

    // Local Recording (MediaSDK STREAM_RECORD_FFMPEG)
    pub(in crate::app) is_recording: bool,
    pub(in crate::app) record_started_at: Option<Instant>,
    pub(in crate::app) record_output_path: String,
    pub(in crate::app) active_record_stream_id: String,

    // Modals & Clipboards
    pub(in crate::app) show_manage_broadcast_modal: bool,
    pub(in crate::app) show_obs_import_modal: bool,
    pub(in crate::app) obs_import_collections: Vec<ObsCollectionFile>,
    pub(in crate::app) obs_import_selected_path: String,
    pub(in crate::app) obs_import_replace_scenes: bool,
    pub(in crate::app) obs_import_status: Option<String>,
    pub(in crate::app) show_scene_export_modal: bool,
    pub(in crate::app) scene_export_format: SceneExportFormat,
    pub(in crate::app) scene_export_selected_ids: HashSet<String>,
    pub(in crate::app) scene_export_include_other_layout: bool,
    pub(in crate::app) scene_export_strip_browser_urls: bool,
    pub(in crate::app) scene_export_status: Option<String>,
    pub(in crate::app) scene_export_busy: bool,
    pub(in crate::app) show_advanced_audio_modal: bool,
    pub(in crate::app) show_add_source_modal: bool,
    pub(in crate::app) add_source_kind: LayerKind,
    pub(in crate::app) add_source_selection: Option<(String, u64)>,
    pub(in crate::app) add_source_capture_audio: bool,
    pub(in crate::app) camera_mode: (i32, i32, i32),
    pub(in crate::app) wish_session: WishSession,
    pub(in crate::app) wish_editor: Option<WishEditor>,
    pub(in crate::app) add_source_name: String,
    pub(in crate::app) add_visible: bool,
    pub(in crate::app) copy_source_id: Option<String>,
    pub(in crate::app) source_search: String,
    pub(in crate::app) properties_before: Option<(ObsLayer, crate::obs_model::LiveFeedSettings)>,
    pub(in crate::app) add_source_image_path: String,
    pub(in crate::app) add_source_media_path: String,
    pub(in crate::app) add_source_color: [u8; 4],
    pub(in crate::app) add_source_text: String,
    pub(in crate::app) add_source_nested_scene_idx: usize,

    pub(in crate::app) edit_source_layer_id: Option<String>,
    pub(in crate::app) edit_source_filters_layer_id: Option<String>,
    pub(in crate::app) selected_visual_filter_id: Option<String>,
    pub(in crate::app) visual_filter_clipboard: Vec<VisualFilterConfig>,
    pub(in crate::app) show_add_audio_modal: bool,
    pub(in crate::app) add_audio_kind: AudioChannelKind,
    pub(in crate::app) add_audio_kind_locked: bool,
    pub(in crate::app) add_audio_idx: usize,
    pub(in crate::app) add_audio_name: String,
    pub(in crate::app) edit_audio_channel_id: Option<String>,
    pub(in crate::app) edit_audio_filters_channel_id: Option<String>,
    pub(in crate::app) selected_audio_filter_id: Option<String>,
    pub(in crate::app) audio_filter_clipboard: Option<AudioFilterClipboard>,
    pub(in crate::app) audio_rename_id: Option<String>,
    pub(in crate::app) audio_rename_buf: String,
    pub(in crate::app) audio_rename_needs_focus: bool,

    pub(in crate::app) scene_rename_idx: Option<usize>,
    pub(in crate::app) scene_rename_buf: String,
    pub(in crate::app) scene_rename_needs_focus: bool,

    pub(in crate::app) show_settings_modal: bool,
    pub(in crate::app) settings_tab: SettingsTab,
    pub(in crate::app) highlight_key: Option<HotkeyBinding>,
    pub(in crate::app) highlight_seq: u64,
    pub(in crate::app) capturing_hotkey: Option<HotkeyAction>,
    pub(in crate::app) pending_confirm: Option<ConfirmAction>,
    pub(in crate::app) pending_auto_frame_layers: HashSet<String>,

    // Boost Cards
    pub(in crate::app) show_boost_cards_modal: bool,
    pub(in crate::app) boost_cards: Vec<BoostCard>,
    pub(in crate::app) boost_cards_error: Option<String>,
    pub(in crate::app) boost_cards_inflight: Arc<AtomicBool>,
    pub(in crate::app) boost_cards_fetched_session: bool,
    pub(in crate::app) boost_consume_inflight: Arc<AtomicBool>,
    pub(in crate::app) active_boost_task_id: Option<String>,
    pub(in crate::app) active_boost_end_time: i64,
    pub(in crate::app) active_boost_shared: Arc<std::sync::Mutex<Option<ActiveBoostHandle>>>,
    pub(in crate::app) boosted_users: i64,

    // Game Category Picker
    pub(in crate::app) game_tags_inflight: Arc<AtomicBool>,
    pub(in crate::app) game_tags_fetched_session: bool,
    pub(in crate::app) game_tag_search: String,
    pub(in crate::app) pending_game_tag_match: Option<(String, String)>,

    // Undo / redo of scene, source and transform edits
    pub(in crate::app) history: UndoHistory<SceneSnapshot>,
    pub(in crate::app) history_baseline: SceneSnapshot,
    pub(in crate::app) history_hold_until: Instant,
    pub(in crate::app) last_history_check: Option<Instant>,
    pub(in crate::app) snap_guides: SnapGuides,
    pub(in crate::app) source_row_drag: Option<String>,

    // Live Broadcast Telemetry
    pub(in crate::app) diagnostics: diagnostics::LiveDiagnostics,
    pub(in crate::app) live_report: live_report::LiveReportTracker,
    pub(in crate::app) is_live: bool,
    pub(in crate::app) sisi_cmd_offset: u64,
    pub(in crate::app) sisi_cmd_last_poll: Instant,
    pub(in crate::app) live_stop_flag: Option<Arc<AtomicBool>>,
    pub(in crate::app) active_room_id: String,
    /// Room live akun login yang terdeteksi otomatis (live dimulai di
    /// luar aplikasi / aplikasi restart saat live): overlay tetap
    /// nyambung tanpa setting manual. Kosong = tidak ada.
    pub(in crate::app) auto_im_room_id: String,
    pub(in crate::app) last_auto_live_check: Instant,
    pub(in crate::app) auto_live_check_inflight: Arc<AtomicBool>,
    pub(in crate::app) active_stream_id: String,
    pub(in crate::app) live_started_at: Option<Instant>,
    pub(in crate::app) telemetry_bitrate_kbps: f64,
    pub(in crate::app) telemetry_fps: f64,
    pub(in crate::app) telemetry_drops: i64,
    pub(in crate::app) telemetry_delay_ms: i64,
    pub(in crate::app) telemetry_cpu_pct: f64,
    pub(in crate::app) preview_load_until: Instant,
    pub(in crate::app) telemetry_gpu_pct: f64,
    pub(in crate::app) stream_sync_status: Option<String>,
    pub(in crate::app) health_ticks: u32,
    pub(in crate::app) health_prev_drops: Option<i64>,
    pub(in crate::app) health_drop_delta: i64,

    // Live Feed (Comments, Follows, Gifts, Shares, Likes, Joins, Subscribes)
    pub(in crate::app) live_feed: LiveFeedState,
    pub(in crate::app) gift_goal: gift_goal::GiftGoalState,
    pub(in crate::app) host_notices: host_notices::HostNotices,
    pub(in crate::app) live_feed_settings_open: bool,
    /// Server Sisi panel visibility. Hidden by default on
    /// every launch (host order 2026-12-22): the main screen shows the
    /// full live chat; the panel only appears via its own toggle
    /// button. The chat server runs in the background regardless.
    pub(in crate::app) sisi_server_panel_open: bool,
    pub(in crate::app) feed_style: crate::obs_model::LiveFeedStyle,
    pub(in crate::app) feed_css_editor: Option<docks::FeedCssEditor>,
    pub(in crate::app) live_feed_popped_out: bool,
    pub(in crate::app) live_feed_always_on_top: bool,
    pub(in crate::app) live_feed_applied_topmost: Option<bool>,
    pub(in crate::app) live_feed_last_topmost_check: Option<Instant>,
    pub(in crate::app) live_feed_applied_transparency: Option<(bool, u8, bool)>,
    pub(in crate::app) live_feed_applied_click_through: Option<bool>,
    pub(in crate::app) live_feed_unlock_chord_down: bool,
    pub(in crate::app) live_feed_popout_icon_applied: bool,
    pub(in crate::app) live_feed_popout_detached: bool,
    pub(in crate::app) last_alert_sound_at: Option<Instant>,
    pub(in crate::app) soundboard_trigger_last: Vec<Option<Instant>>,
    pub(in crate::app) live_chat_draft: String,
    pub(in crate::app) live_chat_sending: bool,
    pub(in crate::app) avatar_worker_tx: mpsc::SyncSender<ImageRequest>,
    pub(in crate::app) avatar_textures: HashMap<String, TextureHandle>,
    pub(in crate::app) avatar_lru: VecDeque<String>,
    pub(in crate::app) avatar_tex_seq: u64,
    pub(in crate::app) avatar_raw_images: HashMap<String, image::RgbaImage>,
    pub(in crate::app) avatar_pending: HashSet<String>,
    pub(in crate::app) avatar_failed: HashMap<String, (Instant, u8)>,
    pub(in crate::app) alert_queue: VecDeque<LiveFeedItem>,
    pub(in crate::app) active_alert: Option<(LiveFeedItem, Instant)>,
    pub(in crate::app) test_alert: Option<(String, LiveFeedItem, Instant)>,
    pub(in crate::app) alert_preview_texture: Option<(AlertPreviewCacheKey, TextureHandle)>,
    pub(in crate::app) alert_last_rendered_key: HashMap<String, String>,
    pub(in crate::app) alert_bg_cached_image: Option<(String, Option<image::RgbaImage>, String)>,
    pub(in crate::app) alert_render_seqs: HashMap<String, u64>,
    pub(in crate::app) alert_pending_web_jobs: HashMap<String, PendingAlertWebRender>,
    pub(in crate::app) alert_web_debounce_until: Option<Instant>,
    /// Last custom-CSS web render failure per layer. While recent, the
    /// native renderer is the single path (fallback) instead of retrying
    /// the web render on every alert tick.
    pub(in crate::app) alert_web_failed_at: HashMap<String, Instant>,
    // Standalone Engine Status & Direct TikTok CDN Updater
    pub(in crate::app) engine_version: Option<String>,
    pub(in crate::app) engine_standalone: bool,
    pub(in crate::app) engine_bootstrap_open: bool,
    pub(in crate::app) engine_check_inflight: bool,
    pub(in crate::app) engine_update_info: Option<EngineUpdateCheck>,
    pub(in crate::app) engine_status_text: String,
    pub(in crate::app) engine_download_inflight: bool,
    pub(in crate::app) engine_auto_bootstrap_attempted: bool,
    pub(in crate::app) engine_download_cancel: Arc<AtomicBool>,
    pub(in crate::app) engine_download_progress: Option<EngineDownloadProgress>,
    pub(in crate::app) runtime_version_unsupported: Option<String>,
    pub(in crate::app) show_unsupported_runtime_modal: bool,
    pub(in crate::app) hub: ExtensionHub,
    pub(in crate::app) app_update: AppUpdateState,
    pub(in crate::app) mobile_cast_installed: bool,
    pub(in crate::app) mobile_cast_inflight: bool,
    pub(in crate::app) mobile_cast_cancel: Arc<AtomicBool>,
    pub(in crate::app) mobile_cast_progress: Option<EngineDownloadProgress>,
    pub(in crate::app) mobile_cast_status: String,
    pub(in crate::app) add_source_mobile_proto: u8,
    pub(in crate::app) add_source_mobile_name: String,
    pub(in crate::app) add_source_browser_url: String,
    pub(in crate::app) add_source_browser_w: u32,
    pub(in crate::app) add_source_browser_h: u32,
    pub(in crate::app) add_source_browser_fps: u32,
    pub(in crate::app) add_source_browser_muted: bool,
    pub(in crate::app) add_source_browser_css: String,
    pub(in crate::app) decoder_draft: Option<Box<ObsLayer>>,
    /// Draft Properties overlay (tema/animasi/teks ticker/branding)
    /// antar-frame; lihat OverlayPropsDraft.
    pub(in crate::app) overlay_props_draft: Option<crate::app::overlay_plugins::OverlayPropsDraft>,
    /// Popup Properties milik satu plugin DWDA (panel/soundboard/
    /// katalog) + draft nilainya antar-frame; lihat
    /// PluginPropertiesPopup. None = popup tertutup.
    pub(in crate::app) plugin_properties_popup:
        Option<crate::app::overlay_plugins::PluginPropertiesPopup>,
    pub(in crate::app) add_source_alert_follow: bool,
    pub(in crate::app) add_source_alert_gift: bool,
    pub(in crate::app) add_source_alert_share: bool,
    pub(in crate::app) add_source_alert_duration: f32,
    pub(in crate::app) add_source_alert_light: bool,
    pub(in crate::app) idle_probe: Option<(Instant, bool)>,
    pub(in crate::app) last_fullscreen_probe: Option<(Instant, bool)>,
    pub(in crate::app) _win_timer_guard: Option<WinMultimediaTimerGuard>,
}

impl StudioLiteApp {
    pub(crate) fn new(
        cc: &eframe::CreationContext<'_>,
        project_root: PathBuf,
        brand_icon: Option<BrandIcon>,
        auto_screenshot_path: Option<PathBuf>,
        auto_open_modal: Option<String>,
    ) -> Self {
        configure_studio_theme(&cc.egui_ctx);
        let win32_window_icons = brand_icon
            .as_ref()
            .and_then(|icon| OwnedWin32WindowIcons::load_from_ico(&icon.ico_path));
        let win32_icons_applied = win32_window_icons
            .as_ref()
            .is_some_and(|icons| icons.apply_to_window_titled(APP_WINDOW_TITLE));
        let (tx, rx) = mpsc::channel();
        let mut hub = ExtensionHub::load(
            &userdata_dir(&project_root),
            auto_open_modal.as_deref() == Some("extension_hub"),
        );
        hub.refresh_packs(&project_root);
        hub.camera_active = studio_core::engine_updater::is_camera_installed(&project_root);
        hub.camera_pending =
            studio_core::engine_updater::is_camera_uninstall_pending(&project_root);
        let (mut profile, mut profile_warning, profile_read_only) =
            match load_saved_profile(&project_root) {
                Ok((profile, warning)) => (profile, warning, false),
                Err(err) => (
                    fresh_profile(),
                    Some(format!(
                        "Profile recovery failed. Saving is disabled to protect the original: {err}"
                    )),
                    true,
                ),
            };
        if let Err(err) = actions::repair_color_assets(
            &mut profile,
            &userdata_dir(&project_root).join("generated"),
        ) {
            profile_warning.get_or_insert(err);
        }
        if migrate_audio_defaults(&mut profile)
            && let Err(err) = save_profile_to_disk(&project_root, &profile)
        {
            profile_warning = Some(format!("Could not save audio settings: {err}"));
        }
        seed_modal_sizes(profile.modal_sizes.clone());
        let dock_state = match load_dock_workspace(&profile) {
            Ok(state) => state,
            Err(err) => {
                let warning =
                    format!("Could not restore the dock layout; using the default layout: {err}");
                profile_warning = Some(
                    profile_warning
                        .map_or(warning.clone(), |existing| format!("{existing}\n{warning}")),
                );
                default_dock_state()
            }
        };

        let cached_nick = profile.last_nickname.trim().to_string();
        let cached_uid = profile.last_uid.trim().to_string();
        let cached_logged_in = !cached_nick.is_empty() || !cached_uid.is_empty();
        let history_baseline = SceneSnapshot {
            scenes: profile.scenes.clone(),
            active_scene_idx: profile.active_scene_idx,
        };

        let initial_program_scene_idx = profile.active_scene_idx;
        let peaks_inflight = Arc::new(AtomicBool::new(false));
        let preview_worker = spawn_preview_worker(
            PreviewImageCache::default(),
            Some(memory_guard::MemoryGuard::start()),
            tx.clone(),
            cc.egui_ctx.clone(),
        );
        let peaks_worker_tx = spawn_audio_peaks_worker(Arc::clone(&peaks_inflight), tx.clone());
        let avatar_worker_tx = spawn_avatar_worker(tx.clone(), cc.egui_ctx.clone());
        let auto_open_boost = auto_open_modal
            .as_deref()
            .is_some_and(|m| m.eq_ignore_ascii_case("boost"));
        let auto_source = match auto_open_modal.as_deref() {
            Some(m) if m.eq_ignore_ascii_case("add_source") => Some(LayerKind::Game),
            Some("window_capture") => Some(LayerKind::Window),
            Some("camera") => Some(LayerKind::Camera),
            Some("mobile_cast") => Some(LayerKind::MobileCast),
            Some("viewer_wishes" | "viewer_gifts") => Some(LayerKind::ViewerWishes),
            _ => None,
        };
        let auto_open_add_audio_locked = auto_open_modal
            .as_deref()
            .is_some_and(|m| m.eq_ignore_ascii_case("add_audio_locked"));
        let auto_open_add_audio = auto_open_add_audio_locked
            || auto_open_modal
                .as_deref()
                .is_some_and(|m| m.eq_ignore_ascii_case("add_audio"));
        let auto_open_broadcast = auto_open_modal
            .as_deref()
            .is_some_and(|m| m.eq_ignore_ascii_case("manage_broadcast"));
        let auto_open_hotkeys = auto_open_modal
            .as_deref()
            .is_some_and(|m| m.eq_ignore_ascii_case("hotkeys"));
        let auto_open_live_feed_gear = auto_open_modal
            .as_deref()
            .is_some_and(|m| m.eq_ignore_ascii_case("live_feed_gear"));
        let auto_demo_live_feed = auto_open_live_feed_gear
            || (auto_screenshot_path.is_some()
                && std::env::var_os("TTL_OFFLINE_SCREENSHOT").is_some())
            || auto_open_modal
                .as_deref()
                .is_some_and(|m| m.eq_ignore_ascii_case("live_feed_demo"));
        let settings = &profile.live_feed_settings;
        let feed_style =
            crate::obs_model::LiveFeedStyle::compile(&settings.feed_css, settings.light_cards)
                .unwrap_or_else(|_| {
                    crate::obs_model::LiveFeedStyle::standard(settings.light_cards)
                });
        let mut initial_live_feed = LiveFeedState::default();
        if auto_demo_live_feed {
            initial_live_feed.populate_demo_preview();
        }
        let win_timer_guard = WinMultimediaTimerGuard::acquire_1ms();
        let _ = disable_current_process_eco_qos();
        let (default_browser_w, default_browser_h) =
            default_browser_source_dimensions(profile.width, profile.height);
        let default_browser_fps = DEFAULT_BROWSER_SOURCE_FPS;

        let edit_source_layer_id = auto_open_modal
            .as_deref()
            .filter(|m| *m == "properties")
            .and_then(|_| profile.scenes.get(profile.active_scene_idx)?.layers.last())
            .map(|l| l.id.clone());
        let initial_popout_topmost = profile.live_feed_settings.popout_always_on_top;
        let profile_saver = ProfileSaver::spawn(project_root.clone(), tx.clone());
        let mut app = Self {
            project_root: project_root.clone(),
            egui_ctx: cc.egui_ctx.clone(),
            tx: tx.clone(),
            rx,
            bridge: None,
            win32_window_icons,
            win32_icons_applied,
            busy_label: Some("Starting...".into()),
            error_banner: profile_warning,
            ttnet_ready: false,
            metasec_ready: false,
            mediasdk_ready: false,
            logged_in: cached_logged_in,
            uid: cached_uid,
            nickname: cached_nick,
            host_avatar_url: String::new(),
            show_account_modal: false,
            qr_texture: None,
            qr_token: None,
            qr_client_secret: String::new(),
            qr_scan_status: String::new(),
            qr_poll_inflight: Arc::new(AtomicBool::new(false)),
            last_qr_poll: Instant::now(),
            profile,
            dock_state,
            profile_read_only,
            profile_saver,
            catalog: HardwareCatalog::default(),
            selected_layer_id: None,
            active_drag: None,
            preview_texture: None,
            program_preview_texture: None,
            preview_scene_gen: 0,
            program_scene_gen: 0,
            preview_tex_slot: 0,
            program_tex_slot: 0,
            preview_worker,
            last_preview_tick: Instant::now(),
            last_stage_phys_size: None,
            editor_sampling: None,
            bridge_wake_pid: 0,
            sampling_seq: 0,
            preview_buffers_trimmed: false,
            preview_paused_by_eco: false,
            audio_peaks: HashMap::new(),
            system_mic_levels: HashMap::new(),
            default_system_mic_level: None,
            peaks_inflight,
            peaks_worker_tx,
            last_peaks_tick: Instant::now(),
            sync_inflight: Arc::new(AtomicBool::new(false)),
            scene_sync_pending: false,
            scene_synced_once: false,
            #[cfg(windows)]
            virtual_camera: None,
            preview_surface: None,
            preview_windows: HashMap::new(),
            waiting_windows: Arc::default(),
            last_window_check: Instant::now(),
            window_probe_inflight: false,
            zoom_follow_inflight: Arc::new(AtomicBool::new(false)),
            zoom_follow_last_pointer: None,
            zoom_follow_last_sent: Vec::new(),
            zoom_follow_retry_after: None,
            zoom_follow_last_scene_gen: 0,
            last_zoom_follow_check: Instant::now(),
            preview_frames_after_sync: 0,
            scene_dirty: false,
            last_scene_sync: Instant::now(),
            browser_loading_layers: HashMap::new(),
            browser_bounds: HashMap::new(),
            browser_frame_memo: HashMap::new(),
            mobile_cast_states: HashMap::new(),
            mobile_cast_reconnect_nonces: HashMap::new(),
            mobile_cast_firewall: None,
            mobile_cast_firewall_inflight: false,
            mobile_cast_firewall_msg: String::new(),
            last_mobile_cast_firewall_check: Instant::now(),
            last_slideshow_tick: Instant::now(),
            auto_screenshot_path,
            auto_screenshot_requested: false,
            startup_instant: Instant::now(),
            studio_mode: false,
            program_scene_idx: initial_program_scene_idx,
            active_transition: None,
            canvas_zoom: CanvasZoomMode::ScaleToWindow,
            canvas_pan: Vec2::ZERO,
            last_canvas_scale: 1.0,
            is_recording: false,
            record_started_at: None,
            record_output_path: String::new(),
            active_record_stream_id: String::new(),
            show_manage_broadcast_modal: auto_open_broadcast,
            show_obs_import_modal: auto_open_modal.as_deref() == Some("import_scenes"),
            obs_import_collections: Vec::new(),
            obs_import_selected_path: String::new(),
            obs_import_replace_scenes: false,
            obs_import_status: None,
            show_scene_export_modal: auto_open_modal.as_deref() == Some("export_scenes"),
            scene_export_format: SceneExportFormat::PortableBundle,
            scene_export_selected_ids: HashSet::new(),
            scene_export_include_other_layout: false,
            scene_export_strip_browser_urls: false,
            scene_export_status: None,
            scene_export_busy: false,
            show_advanced_audio_modal: false,
            show_add_source_modal: auto_source.is_some(),
            add_source_kind: auto_source.unwrap_or(LayerKind::Monitor),
            add_source_selection: None,
            add_source_capture_audio: false,
            camera_mode: (1280, 720, 30),
            wish_session: WishSession::default(),
            wish_editor: (auto_open_modal.as_deref() == Some("viewer_gifts"))
                .then(WishEditor::gift_picker),
            add_visible: true,
            copy_source_id: None,
            source_search: String::new(),
            properties_before: None,
            add_source_name: auto_source.map_or_else(
                || "Display Capture".into(),
                |kind| format!("{} 1", kind.obs_name()),
            ),
            add_source_image_path: String::new(),
            add_source_media_path: String::new(),
            add_source_color: [30, 64, 175, 255],
            add_source_text: "LIVE NOW".into(),
            add_source_nested_scene_idx: 0,
            edit_source_layer_id,
            edit_source_filters_layer_id: None,
            selected_visual_filter_id: None,
            visual_filter_clipboard: Vec::new(),
            show_add_audio_modal: auto_open_add_audio,
            add_audio_kind: if auto_open_add_audio {
                AudioChannelKind::App
            } else {
                AudioChannelKind::Mic
            },
            add_audio_kind_locked: auto_open_add_audio_locked,
            add_audio_idx: 0,
            add_audio_name: if auto_open_add_audio {
                "App Audio".into()
            } else {
                "Microphone".into()
            },
            edit_audio_channel_id: None,
            edit_audio_filters_channel_id: None,
            selected_audio_filter_id: None,
            audio_filter_clipboard: None,
            audio_rename_id: None,
            audio_rename_buf: String::new(),
            audio_rename_needs_focus: false,
            scene_rename_idx: None,
            scene_rename_buf: String::new(),
            scene_rename_needs_focus: false,
            show_settings_modal: auto_open_hotkeys,
            settings_tab: if auto_open_hotkeys {
                SettingsTab::Hotkeys
            } else {
                SettingsTab::Stream
            },
            highlight_key: None,
            highlight_seq: 0,
            capturing_hotkey: None,
            pending_confirm: None,
            pending_auto_frame_layers: HashSet::new(),
            show_boost_cards_modal: auto_open_boost,
            boost_cards: Vec::new(),
            boost_cards_error: None,
            boost_cards_inflight: Arc::new(AtomicBool::new(false)),
            boost_cards_fetched_session: false,
            boost_consume_inflight: Arc::new(AtomicBool::new(false)),
            active_boost_task_id: None,
            active_boost_end_time: 0,
            active_boost_shared: Arc::new(std::sync::Mutex::new(None)),
            boosted_users: 0,
            game_tags_inflight: Arc::new(AtomicBool::new(false)),
            game_tags_fetched_session: false,
            game_tag_search: String::new(),
            pending_game_tag_match: None,
            history: UndoHistory::new(UNDO_STEPS),
            history_baseline,
            history_hold_until: Instant::now(),
            last_history_check: None,
            snap_guides: SnapGuides::default(),
            source_row_drag: None,
            diagnostics: diagnostics::LiveDiagnostics::new(
                auto_open_modal.as_deref() == Some("live_diagnostics"),
            ),
            is_live: false,
            sisi_cmd_offset: u64::MAX,
            sisi_cmd_last_poll: Instant::now(),
            live_stop_flag: None,
            active_room_id: String::new(),
            auto_im_room_id: String::new(),
            last_auto_live_check: Instant::now() - Duration::from_secs(60),
            auto_live_check_inflight: Arc::new(AtomicBool::new(false)),
            active_stream_id: String::new(),
            live_started_at: None,
            telemetry_bitrate_kbps: 0.0,
            telemetry_fps: 0.0,
            telemetry_drops: 0,
            telemetry_delay_ms: 0,
            telemetry_cpu_pct: 0.0,
            preview_load_until: Instant::now(),
            telemetry_gpu_pct: 0.0,
            stream_sync_status: None,
            health_ticks: 0,
            health_prev_drops: None,
            health_drop_delta: 0,
            live_feed: initial_live_feed,
            gift_goal: gift_goal::GiftGoalState::default(),
            host_notices: host_notices::HostNotices::default(),
            live_feed_settings_open: auto_open_live_feed_gear,
            sisi_server_panel_open: false,
            feed_style,
            feed_css_editor: None,
            live_feed_popped_out: false,
            live_feed_always_on_top: initial_popout_topmost,
            live_feed_applied_topmost: None,
            live_feed_last_topmost_check: None,
            live_feed_applied_transparency: None,
            live_feed_applied_click_through: None,
            live_feed_unlock_chord_down: false,
            live_feed_popout_icon_applied: false,
            live_feed_popout_detached: false,
            last_alert_sound_at: None,
            soundboard_trigger_last: Vec::new(),
            live_chat_draft: String::new(),
            live_chat_sending: false,
            avatar_worker_tx,
            avatar_textures: HashMap::new(),
            avatar_lru: VecDeque::new(),
            avatar_tex_seq: 0,
            avatar_raw_images: HashMap::new(),
            avatar_pending: HashSet::new(),
            avatar_failed: HashMap::new(),
            alert_queue: VecDeque::new(),
            active_alert: None,
            test_alert: None,
            alert_preview_texture: None,
            alert_last_rendered_key: HashMap::new(),
            alert_bg_cached_image: None,
            alert_render_seqs: HashMap::new(),
            alert_pending_web_jobs: HashMap::new(),
            alert_web_debounce_until: None,
            alert_web_failed_at: HashMap::new(),
            live_report: live_report::LiveReportTracker::new(),
            engine_version: staged_runtime_version(&project_root),
            engine_standalone: is_standalone_runtime_ready(&project_root),
            engine_bootstrap_open: false,
            engine_check_inflight: false,
            engine_update_info: None,
            engine_status_text: String::new(),
            engine_download_inflight: false,
            engine_auto_bootstrap_attempted: false,
            engine_download_cancel: Arc::new(AtomicBool::new(false)),
            engine_download_progress: None,
            runtime_version_unsupported: None,
            show_unsupported_runtime_modal: false,
            hub,
            app_update: AppUpdateState::default(),
            mobile_cast_installed: is_mobile_casting_installed(&project_root),
            mobile_cast_inflight: false,
            mobile_cast_cancel: Arc::new(AtomicBool::new(false)),
            mobile_cast_progress: None,
            mobile_cast_status: String::new(),
            add_source_mobile_proto: 1, // iOS Wireless (AirPlay)
            add_source_mobile_name: String::new(),
            add_source_browser_url: String::new(),
            add_source_browser_w: default_browser_w,
            add_source_browser_h: default_browser_h,
            add_source_browser_fps: default_browser_fps,
            add_source_browser_muted: false,
            add_source_browser_css: String::new(),
            decoder_draft: None,
            overlay_props_draft: None,
            plugin_properties_popup: None,
            add_source_alert_follow: true,
            add_source_alert_gift: true,
            add_source_alert_share: true,
            add_source_alert_duration: 5.0,
            add_source_alert_light: false,
            idle_probe: None,
            last_fullscreen_probe: None,
            _win_timer_guard: Some(win_timer_guard),
        };

        app.reset_wishes();
        if app.auto_screenshot_path.is_some()
            && std::env::var_os("TTL_OFFLINE_SCREENSHOT").is_some()
        {
            app.configure_offline_doc_screenshot(cc);
            return app;
        }
        if app.engine_standalone {
            let shortcut_root = project_root.clone();
            thread::spawn(move || {
                ensure_windows_start_menu_shortcut(&shortcut_root);
            });
        }
        suppress_mobile_cast_auto_uac(&project_root);
        // Boot selects or repairs the runtime before the version guard checks the running bridge.
        let eager_cameras = app.eager_cameras_for_boot();
        Self::spawn_bridge_boot(project_root, eager_cameras, tx);
        app
    }

    fn configure_offline_doc_screenshot(&mut self, cc: &eframe::CreationContext<'_>) {
        use crate::obs_model::{GameTag, HotkeyBinding, LiveFeedStyle, ObsScene, SceneLayout};

        self.busy_label = None;
        self.error_banner = None;
        if self
            .profile
            .scenes
            .first()
            .is_some_and(|s| s.layers.is_empty())
        {
            let logo = self
                .project_root
                .join("assets")
                .join("tiktok-rust-lite-logo.png");
            let logo_layer = ObsLayer {
                id: "doc_logo".into(),
                name: "TikTok Rust Lite Logo".into(),
                kind: LayerKind::Image,
                source_key: "img_logo".into(),
                image_path: logo.to_string_lossy().into_owned(),
                x: 420.0,
                y: 0.0,
                width: 1080.0,
                height: 1080.0,
                source_width: 768.0,
                source_height: 768.0,
                visible: true,
                locked: true,
                ..ObsLayer::default()
            };
            let game_layer = ObsLayer {
                id: "doc_game".into(),
                name: "Minecraft (1080p60)".into(),
                kind: LayerKind::Game,
                source_key: "game_mc".into(),
                width: 1920.0,
                height: 1080.0,
                source_width: 1920.0,
                source_height: 1080.0,
                visible: false,
                locked: true,
                ..ObsLayer::default()
            };
            let mobile_layer = ObsLayer {
                id: "doc_mobile".into(),
                name: "iPhone 13 (Mobile Cast)".into(),
                kind: LayerKind::MobileCast,
                source_key: "mobile_ios".into(),
                x: 656.0,
                y: 0.0,
                width: 608.0,
                height: 1080.0,
                source_width: 1170.0,
                source_height: 2532.0,
                visible: false,
                ..ObsLayer::default()
            };
            let browser_layer = ObsLayer {
                id: "doc_browser".into(),
                name: "SociaBuzz Overlay".into(),
                kind: LayerKind::Browser,
                source_key: "https://sociabuzz.com/overlay".into(),
                width: 1920.0,
                height: 1080.0,
                source_width: 1920.0,
                source_height: 1080.0,
                visible: false,
                locked: true,
                ..ObsLayer::default()
            };
            let alert_layer = ObsLayer {
                id: "doc_alert".into(),
                name: "Alert Box (Follow / Gift / Share)".into(),
                kind: LayerKind::AlertBox,
                source_key: "alert_box".into(),
                x: 690.0,
                y: 34.0,
                width: 540.0,
                height: 150.0,
                source_width: 760.0,
                source_height: 148.0,
                visible: true,
                alert_preview_always: true,
                ..ObsLayer::default()
            };
            self.profile.scenes = vec![
                ObsScene {
                    id: "sc_gaming".into(),
                    name: "Gaming Live".into(),
                    layers: vec![
                        logo_layer,
                        game_layer,
                        mobile_layer,
                        browser_layer,
                        alert_layer,
                    ],
                },
                ObsScene {
                    id: "sc_mobile".into(),
                    name: "Mobile Cast Live".into(),
                    layers: Vec::new(),
                },
                ObsScene {
                    id: "sc_starting".into(),
                    name: "Starting Soon".into(),
                    layers: Vec::new(),
                },
            ];
            self.profile.other_layout = Some(SceneLayout {
                width: 1080,
                height: 1920,
                scenes: vec![ObsScene {
                    id: "sc_portrait".into(),
                    name: "Mobile Portrait".into(),
                    layers: Vec::new(),
                }],
                active_scene_idx: 0,
            });
            self.profile.active_scene_idx = 0;
            self.program_scene_idx = 0;
            self.profile.show_canvas_grid = true;
            self.profile.room_title = "Minecraft Survival LIVE - 1080p60".into();
            self.profile.is_game_topic = true;
            self.profile.game_tag_id = "70101".into();
            self.profile.game_tag_name = "Minecraft".into();
            self.profile.cached_game_tags = vec![GameTag {
                id: "70101".into(),
                name: "Minecraft".into(),
            }];
            self.profile.live_feed_settings.feed_css = LiveFeedStyle::HUD_CSS.to_string();
            self.feed_style = LiveFeedStyle::compile(
                &self.profile.live_feed_settings.feed_css,
                self.profile.live_feed_settings.light_cards,
            )
            .unwrap_or_else(|_| LiveFeedStyle::standard(false));
            self.profile.hotkeys.toggle_stream =
                Some(HotkeyBinding::new("F9", false, false, false));
            self.profile.hotkeys.toggle_record =
                Some(HotkeyBinding::new("F10", false, false, false));
            self.profile.hotkeys.toggle_studio_mode =
                Some(HotkeyBinding::new("S", true, false, true));
            self.profile.hotkeys.studio_transition =
                Some(HotkeyBinding::new("F8", false, false, false));
            self.profile.hotkeys.toggle_eco_mode = Some(HotkeyBinding::new("E", true, false, true));
            self.profile.hotkeys.toggle_preview = Some(HotkeyBinding::new("P", true, false, true));
            self.profile.hotkeys.toggle_mute_mic =
                Some(HotkeyBinding::new("M", true, false, false));
            self.profile.hotkeys.toggle_mute_desktop =
                Some(HotkeyBinding::new("D", true, false, false));
        }
        self.selected_layer_id = self
            .active_scene()
            .layers
            .iter()
            .find(|l| l.kind == LayerKind::AlertBox)
            .map(|l| l.id.clone());

        let palettes: &[[u8; 3]] = &[
            [14, 165, 233],
            [168, 85, 247],
            [16, 185, 129],
            [245, 158, 11],
            [244, 63, 94],
            [59, 130, 246],
            [236, 72, 153],
        ];
        for (idx, item) in self.live_feed.items.iter_mut().enumerate() {
            let c = palettes[idx % palettes.len()];
            let key = format!("https://demo.invalid/avatar_{idx}.png");
            let mut pixels = Vec::with_capacity(64 * 64);
            for y in 0..64 {
                for x in 0..64 {
                    let dx = (x as f32 - 31.5) / 31.5;
                    let dy = (y as f32 - 31.5) / 31.5;
                    let dist = (dx * dx + dy * dy).sqrt();
                    let head = ((x as f32 - 31.5).powi(2) + (y as f32 - 23.0).powi(2)).sqrt();
                    let shoulders =
                        ((x as f32 - 31.5) / 19.5).powi(2) + ((y as f32 - 54.0) / 16.0).powi(2);
                    let is_sil = head <= 10.5 || (y >= 38 && shoulders <= 1.0 && dist <= 0.96);
                    let shade = (1.08 - 0.28 * ((x + y) as f32 / 128.0)).clamp(0.75, 1.1);
                    let rgb = if is_sil {
                        [246, 249, 255]
                    } else {
                        [
                            ((c[0] as f32 * shade).min(255.0)) as u8,
                            ((c[1] as f32 * shade).min(255.0)) as u8,
                            ((c[2] as f32 * shade).min(255.0)) as u8,
                        ]
                    };
                    pixels.push(Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
                }
            }
            let tex = cc.egui_ctx.load_texture(
                format!("demo_av_{idx}"),
                ColorImage {
                    size: [64, 64],
                    pixels,
                },
                TextureOptions::LINEAR,
            );
            self.avatar_textures.insert(key.clone(), tex);
            item.avatar_url = key;
        }
        self.tick_alert_box_layers();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bridge_readiness_waits_for_network_and_signing() {
        let mut attempts = 0;
        let ping = wait_for_bridge_readiness(
            || {
                attempts += 1;
                Ok(json!({
                    "pong": true,
                    "ttnetReady": attempts >= 2,
                    "metaSecReady": attempts >= 3
                }))
            },
            Duration::from_secs(1),
            Duration::ZERO,
        )
        .unwrap();

        assert_eq!(attempts, 3);
        assert!(ping["ttnetReady"].as_bool().unwrap());
        assert!(ping["metaSecReady"].as_bool().unwrap());
    }

    #[test]
    fn bridge_readiness_reports_network_failure_after_timeout() {
        let err = wait_for_bridge_readiness(
            || {
                Ok(json!({
                    "pong": true,
                    "ttnetReady": false,
                    "metaSecReady": false
                }))
            },
            Duration::ZERO,
            Duration::ZERO,
        )
        .unwrap_err();

        assert!(err.contains("network transport failed"));
    }

    #[test]
    fn bridge_readiness_retries_transient_ping_errors() {
        let mut attempts = 0;
        let ping = wait_for_bridge_readiness(
            || {
                attempts += 1;
                if attempts == 1 {
                    Err("bridge is still accepting connections".into())
                } else {
                    Ok(json!({
                        "pong": true,
                        "ttnetReady": true,
                        "metaSecReady": true
                    }))
                }
            },
            Duration::from_secs(1),
            Duration::ZERO,
        )
        .unwrap();

        assert_eq!(attempts, 2);
        assert_eq!(ping["pong"], true);
    }

    #[test]
    fn bridge_readiness_surfaces_ping_error_at_timeout() {
        let err = wait_for_bridge_readiness(
            || Err("bridge connection refused".into()),
            Duration::ZERO,
            Duration::ZERO,
        )
        .unwrap_err();

        assert!(err.contains("bridge connection refused"));
    }

    #[test]
    fn next_unique_id_generates_distinct_prefixed_identifiers() {
        let a = next_unique_id("browser");
        let b = next_unique_id("browser");
        assert!(a.starts_with("browser_"));
        assert!(b.starts_with("browser_"));
        assert_ne!(a, b);
    }

    #[test]
    fn corrupt_profile_is_preserved_byte_for_byte_before_autosave() {
        let base = std::env::temp_dir().join(format!(
            "ttl_corrupt_{}_{}",
            std::process::id(),
            now_unix_ms()
        ));
        let dir = userdata_dir(&base);
        std::fs::create_dir_all(&dir).unwrap();
        let path = profile_file_path(&base);
        let raw = b"\xef\xbb\xbf{\"scenes\":[\xff";
        std::fs::write(&path, raw).unwrap();
        let (recovered, warning) = load_saved_profile(&base).unwrap();
        assert!(warning.is_some());
        assert_eq!(std::fs::read(&path).unwrap(), raw);
        save_profile_to_disk(&base, &recovered).unwrap();
        assert!(load_saved_profile(&base).unwrap().1.is_none());
        let backup = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| p != &path)
            .unwrap();
        assert_eq!(std::fs::read(backup).unwrap(), raw);
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn invalid_scene_selection_and_video_settings_preserve_the_collection() {
        let base = std::env::temp_dir().join(format!(
            "ttl_selection_{}_{}",
            std::process::id(),
            now_unix_ms()
        ));
        std::fs::create_dir_all(userdata_dir(&base)).unwrap();
        let mut cfg = serde_json::to_value(ObsProfile::default()).unwrap();
        cfg["scenes"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"second","name":"Portrait","layers":[]}));
        cfg["active_scene_idx"] = json!(-1);
        for (w, h, fps, portrait, expected) in [
            (0, 0, 0, false, (1920, 1080, 60)),
            (-720, -1280, -30, true, (1080, 1920, 60)),
            (720, 1280, 30, false, (720, 1280, 30)),
        ] {
            cfg["width"] = json!(w);
            cfg["height"] = json!(h);
            cfg["fps"] = json!(fps);
            cfg["is_portrait"] = json!(portrait);
            std::fs::write(profile_file_path(&base), cfg.to_string()).unwrap();
            let (p, warning) = load_saved_profile(&base).unwrap();
            assert!(warning.is_none());
            assert_eq!(p.active_scene_idx, 0);
            assert_eq!(p.scenes[1].name, "Portrait");
            assert_eq!((p.width, p.height, p.fps), expected);
            assert_eq!(p.is_portrait, expected.1 > expected.0);
        }
        std::fs::remove_dir_all(base).unwrap();
    }

    #[test]
    fn load_saved_profile_handles_missing_file_bom_json_and_empty_scenes() {
        let base = std::env::temp_dir().join(format!(
            "ttl_state_profile_test_{}_{}",
            std::process::id(),
            now_unix_ms()
        ));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        // Missing file -> fresh default profile with migrated audio channels
        let (fresh, warning) = load_saved_profile(&base).unwrap();
        assert!(warning.is_none());
        assert!(fresh.audio_default_migrated);
        assert!(!fresh.scenes.is_empty());

        // UTF-8 BOM + empty scenes list -> recovers at least one scene cleanly
        let empty_scenes_prof = ObsProfile {
            width: 1080,
            height: 1920,
            is_portrait: false, // older/imported profile with a stale orientation flag
            scenes: Vec::new(),
            ..ObsProfile::default()
        };
        save_profile_to_disk(&base, &empty_scenes_prof).unwrap();
        let prof_path = profile_file_path(&base);
        let saved_raw = std::fs::read_to_string(&prof_path).unwrap();
        std::fs::write(&prof_path, format!("\u{feff}{saved_raw}")).unwrap();
        let (loaded, warning) = load_saved_profile(&base).unwrap();
        assert!(warning.is_none());
        assert_eq!(loaded.width, 1080);
        assert_eq!(loaded.height, 1920);
        assert!(loaded.is_portrait);
        assert_eq!(loaded.scenes.len(), 1);
        assert_eq!(loaded.scenes[0].id, "scene_1");

        // Legacy profile with persisted Browser `image_path` clears it on load
        let legacy_browser_prof = ObsProfile {
            scenes: vec![ObsScene {
                id: "s1".into(),
                name: "Main".into(),
                layers: vec![ObsLayer {
                    id: "browser_1".into(),
                    kind: LayerKind::Browser,
                    image_path: r"C:\old\browser_browser_1_latest.png".into(),
                    ..ObsLayer::default()
                }],
            }],
            ..ObsProfile::default()
        };
        save_profile_to_disk(&base, &legacy_browser_prof).unwrap();
        let (loaded_legacy, warning) = load_saved_profile(&base).unwrap();
        assert!(warning.is_none());
        assert!(loaded_legacy.scenes[0].layers[0].image_path.is_empty());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn legacy_inline_game_tags_migrate_to_sidecar_and_profile_saver_flushes_latest_state() {
        let base = std::env::temp_dir().join(format!(
            "ttl_sidecar_saver_test_{}_{}",
            std::process::id(),
            now_unix_ms()
        ));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(userdata_dir(&base)).unwrap();

        let mut legacy_val = serde_json::to_value(ObsProfile::default()).unwrap();
        legacy_val["cached_game_tags"] = json!([
            { "id": "71", "name": "Minecraft" },
            { "id": "72", "name": "VALORANT" }
        ]);
        std::fs::write(profile_file_path(&base), legacy_val.to_string()).unwrap();

        let (loaded, warning) = load_saved_profile(&base).unwrap();
        assert!(warning.is_none());
        assert_eq!(loaded.cached_game_tags.len(), 2);
        assert!(game_tags_cache_path(&base).is_file());

        let (tx, _rx) = mpsc::channel();
        let saver = ProfileSaver::spawn(base.clone(), tx);
        for i in 0..10 {
            let mut draft = loaded.clone();
            draft.room_title = format!("Draft {i}");
            saver.enqueue(&draft);
        }
        let mut final_prof = loaded.clone();
        final_prof.room_title = "Final Flushed Title".into();
        saver.flush_now(&final_prof).unwrap();

        let saved_json = std::fs::read_to_string(profile_file_path(&base)).unwrap();
        assert!(!saved_json.contains("cached_game_tags"));
        let (reloaded, warning2) = load_saved_profile(&base).unwrap();
        assert!(warning2.is_none());
        assert_eq!(reloaded.room_title, "Final Flushed Title");
        assert_eq!(reloaded.cached_game_tags.len(), 2);
        assert_eq!(reloaded.cached_game_tags[0].name, "Minecraft");

        let _ = std::fs::remove_dir_all(&base);
    }
}

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod brand;
mod brand_raster;
mod bundle;

use brand::{make_header_logo_image, make_window_icon};
use bundle::{SetupStage, extract_bundle, is_installation, remove_bundle, validate_install_dir};
use eframe::egui::{
    self, Color32, CornerRadius, FontId, Frame, Margin, Pos2, Rect, RichText, Sense, Stroke,
    StrokeKind, TextureHandle, TextureOptions, Vec2,
};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};
use studio_core::bridge_client::{
    cleanup_stale_staged_runtime_processes, is_standalone_runtime_ready,
    sync_bridge_js_into_runtime,
};
use studio_core::engine_updater::{
    EngineDownloadProgress, INSTALL_MARKER, check_engine_release, installed_start_menu_preference,
    is_studio_runtime, prepare_browser_repair, prepare_engine_from_cdn,
};
use studio_core::hide_console_window;

const APP_NAME: &str = "TikTok Rust Lite";
const APP_VERSION: &str = env!("CARGO_PKG_VERSION");
const UNINSTALL_REG_KEY: &str =
    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\TikTokLiveStudioLite";

static EMBEDDED_PAYLOAD: &[u8] = include_bytes!(env!("TTL_EMBEDDED_PAYLOAD"));

// TikTok Rust Lite palette
const BG_WINDOW: Color32 = Color32::from_rgb(11, 13, 18); // #0B0D12
const BG_CARD: Color32 = Color32::from_rgb(18, 21, 30); // #12151E
const BG_INPUT: Color32 = Color32::from_rgb(12, 15, 22); // #0C0F16
const BG_BTN_SECONDARY: Color32 = Color32::from_rgb(27, 32, 46); // #1B202E
const BG_BTN_SECONDARY_HOVER: Color32 = Color32::from_rgb(36, 43, 61);
const BORDER_SUBTLE: Color32 = Color32::from_rgb(36, 42, 58); // #242A3A
const BORDER_STRONG: Color32 = Color32::from_rgb(52, 62, 84);
const TEXT_PRIMARY: Color32 = Color32::from_rgb(242, 245, 250);
const TEXT_MUTED: Color32 = Color32::from_rgb(148, 158, 180);
const TIKTOK_ROSE: Color32 = Color32::from_rgb(254, 44, 85); // #FE2C55
const TIKTOK_ROSE_HOVER: Color32 = Color32::from_rgb(255, 68, 105);
const TIKTOK_ROSE_BG: Color32 = Color32::from_rgb(44, 18, 28);
const TIKTOK_ROSE_DEEP: Color32 = Color32::from_rgb(214, 24, 68);
const ACCENT_GREEN: Color32 = Color32::from_rgb(34, 197, 132);
const ACCENT_RED: Color32 = Color32::from_rgb(244, 72, 92);

enum WorkerEvent {
    Progress { frac: f32, text: String },
    Engine(EngineDownloadProgress, Instant),
    FolderPicked(String),
    InstallDone(Result<PathBuf, String>),
    UninstallDone(Result<(), String>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WizardStage {
    Configure,
    Working,
    Finished,
}

struct Transfer {
    started: Instant,
    last_byte: Instant,
    progress: EngineDownloadProgress,
}

fn clock(duration: Duration) -> String {
    let secs = duration.as_secs();
    format!("{}:{:02}", secs / 60, secs % 60)
}

impl Transfer {
    fn update(&mut self, progress: EngineDownloadProgress, at: Instant) {
        if progress.downloaded_bytes > self.progress.downloaded_bytes {
            self.last_byte = at;
        }
        self.progress = progress;
    }

    fn fraction(&self) -> f32 {
        self.progress.downloaded_bytes as f32 / self.progress.total_bytes as f32
    }

    fn timing(&self, now: Instant) -> String {
        let p = &self.progress;
        if p.downloaded_bytes >= p.total_bytes {
            return "Download complete".into();
        }
        let idle = now.saturating_duration_since(self.last_byte);
        if p.downloaded_bytes == 0 || idle >= Duration::from_secs(6) {
            return format!("Waiting for data · {}", clock(idle));
        }
        let elapsed = now.saturating_duration_since(self.started).as_secs_f64();
        if elapsed < 1.0 {
            return "Measuring speed...".into();
        }
        let rate = p.downloaded_bytes as f64 / elapsed;
        let remaining = ((p.total_bytes - p.downloaded_bytes) as f64 / rate).ceil() as u64;
        let speed = if rate >= 1_000_000.0 {
            format!("{:.2} MB/s", rate / 1_000_000.0)
        } else {
            format!("{:.1} KB/s", rate / 1000.0)
        };
        format!(
            "Avg {speed}  ·  ~{} left",
            clock(Duration::from_secs(remaining))
        )
    }
}

struct SetupApp {
    uninstall_mode: bool,
    /// In-app update: install immediately, no clicks, relaunch after.
    auto_update: bool,
    auto_started: bool,
    install_dir: String,
    create_start_menu: bool,
    create_desktop: bool,
    download_engine: bool,
    launch_after: bool,
    remove_userdata: bool,
    stage: WizardStage,
    progress_frac: f32,
    status_text: String,
    install_started: Instant,
    transfer: Option<Transfer>,
    suggested_folder: bool,
    error_text: Option<String>,
    installed_exe: Option<PathBuf>,
    cancel_flag: Arc<AtomicBool>,
    committing: Arc<AtomicBool>,
    logo_tex: Option<TextureHandle>,
    rx: mpsc::Receiver<WorkerEvent>,
    tx: mpsc::Sender<WorkerEvent>,
}

fn default_install_dir() -> String {
    if let Some(installed) = registered_install_dir() {
        return installed.to_string_lossy().into_owned();
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let programs = PathBuf::from(local).join("Programs");
        let legacy = programs.join("TikTok LIVE Studio Lite");
        let install_dir = if legacy.join("tiktok-studio-lite.exe").is_file() {
            legacy
        } else {
            programs.join(APP_NAME)
        };
        return install_dir.to_string_lossy().into_owned();
    }
    r"C:\TikTok Rust Lite".into()
}

fn registered_install_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let output = Command::new("reg")
            .args(["query", UNINSTALL_REG_KEY, "/v", "InstallLocation"])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        let line = stdout
            .lines()
            .find(|line| line.trim_start().starts_with("InstallLocation"))?;
        let value = line.split_once("REG_SZ")?.1.trim();
        let install_dir = PathBuf::from(value);
        if install_dir.join("Uninstall.exe").is_file()
            && (install_dir.join("tiktok-rust-lite.exe").is_file()
                || install_dir.join("tiktok-studio-lite.exe").is_file())
        {
            return Some(install_dir);
        }
    }
    None
}

fn detect_uninstall_dir() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_string_lossy().into_owned()))
        .unwrap_or_else(default_install_dir)
}

fn ps_escape(s: &str) -> String {
    s.replace('\'', "''")
}

#[cfg(windows)]
fn run_windows_command(cmd: &mut Command, action: &str) -> Result<(), String> {
    let output = hide_console_window(cmd)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("{action}: {e}"))?;
    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        return Err(format!("{action} ({}): {}", output.status, detail.trim()));
    }
    Ok(())
}

fn sync_windows_shortcuts(
    install_dir: &Path,
    start_menu: bool,
    desktop: bool,
    uninstall: bool,
) -> Result<(), String> {
    #[cfg(windows)]
    {
        let script = r#"
            $ErrorActionPreference = 'Stop'
            $wsh = New-Object -ComObject WScript.Shell
            $dir = $env:TTL_SETUP_DIR
            $target = Join-Path $dir 'tiktok-rust-lite.exe'
            $legacyTarget = Join-Path $dir 'tiktok-studio-lite.exe'
            $icon = Join-Path $dir 'assets\tiktok-rust-lite.ico'
            if (-not [IO.File]::Exists($icon)) { $icon = $target }
            function Sync-Link($path, $enabled) {
                if ($enabled -ne 'true') {
                    if ([IO.File]::Exists($path) -and $wsh.CreateShortcut($path).TargetPath -eq $target) {
                        [IO.File]::Delete($path)
                    }
                    return
                }
                [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($path)) | Out-Null
                $link = $wsh.CreateShortcut($path)
                $link.TargetPath = $target
                $link.WorkingDirectory = $dir
                $link.Description = 'TikTok Rust Lite'
                $link.IconLocation = "$icon,0"
                $link.Save()
            }
            $legacyLinks = @(
                (Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\TikTok LIVE Studio Lite.lnk'),
                (Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\TikTok Studio Lite.lnk'),
                (Join-Path $env:USERPROFILE 'Desktop\TikTok LIVE Studio Lite.lnk'),
                (Join-Path $env:USERPROFILE 'Desktop\TikTok Studio Lite.lnk'),
                (Join-Path $dir 'TikTok LIVE Studio Lite.lnk'),
                (Join-Path $dir 'TikTok Studio Lite.lnk')
            )
            foreach ($legacyPath in $legacyLinks) {
                if ([IO.File]::Exists($legacyPath)) {
                    $legacyLink = $wsh.CreateShortcut($legacyPath)
                    if ($legacyLink.TargetPath -eq $target -or $legacyLink.TargetPath -eq $legacyTarget) {
                        [IO.File]::Delete($legacyPath)
                    }
                }
            }
            Sync-Link (Join-Path $env:APPDATA 'Microsoft\Windows\Start Menu\Programs\TikTok Rust Lite.lnk') $env:TTL_SETUP_MENU
            Sync-Link (Join-Path $env:USERPROFILE 'Desktop\TikTok Rust Lite.lnk') $env:TTL_SETUP_DESKTOP
            if ($env:TTL_SETUP_UNINSTALL -eq 'true') {
                Sync-Link (Join-Path $dir 'TikTok Rust Lite.lnk') 'false'
            }
        "#;
        run_windows_command(
            Command::new("powershell")
                .env("TTL_SETUP_DIR", install_dir)
                .env("TTL_SETUP_MENU", start_menu.to_string())
                .env("TTL_SETUP_DESKTOP", desktop.to_string())
                .env("TTL_SETUP_UNINSTALL", uninstall.to_string())
                .args(["-NoProfile", "-NonInteractive", "-Command", script]),
            "Updating Windows shortcuts",
        )?;
    }
    #[cfg(not(windows))]
    let _ = (install_dir, start_menu, desktop, uninstall);
    Ok(())
}

fn register_windows_uninstaller(install_dir: &Path) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        let uninstall_exe = install_dir.join("Uninstall.exe");
        let icon_ico = install_dir.join("assets").join("tiktok-rust-lite.ico");
        let display_icon = if icon_ico.is_file() {
            icon_ico.to_string_lossy().into_owned()
        } else {
            install_dir
                .join("tiktok-rust-lite.exe")
                .to_string_lossy()
                .into_owned()
        };
        let uninstall_cmd = format!("\"{}\" --uninstall", uninstall_exe.display());
        let reg_entries = [
            ("DisplayName", "REG_SZ", APP_NAME.to_string()),
            ("DisplayVersion", "REG_SZ", APP_VERSION.to_string()),
            ("Publisher", "REG_SZ", "TikTok Rust Lite".to_string()),
            (
                "InstallLocation",
                "REG_SZ",
                install_dir.to_string_lossy().into_owned(),
            ),
            ("DisplayIcon", "REG_SZ", display_icon),
            ("UninstallString", "REG_SZ", uninstall_cmd),
            ("NoModify", "REG_DWORD", "1".to_string()),
            ("NoRepair", "REG_DWORD", "1".to_string()),
        ];
        for (name, ty, val) in reg_entries {
            run_windows_command(
                Command::new("reg").args([
                    "add",
                    UNINSTALL_REG_KEY,
                    "/v",
                    name,
                    "/t",
                    ty,
                    "/d",
                    &val,
                    "/f",
                ]),
                &format!("Registering Windows uninstall entry {name}"),
            )?;
        }
    }
    #[cfg(not(target_os = "windows"))]
    let _ = install_dir;
    Ok(())
}

fn remove_if_present(
    path: &Path,
    remove: impl FnOnce(&Path) -> std::io::Result<()>,
) -> Result<(), String> {
    match remove(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!(
            "Cannot remove {}: {e}. Close TikTok Rust Lite and retry.",
            path.display()
        )),
    }
}

fn remove_installed_files(dir: &Path, remove_userdata: bool) -> Result<(), String> {
    remove_bundle(EMBEDDED_PAYLOAD, dir)?;
    let runtime = dir.join(".runtime");
    if is_studio_runtime(&runtime) {
        remove_if_present(&runtime, |p| std::fs::remove_dir_all(p))?;
    }
    if remove_userdata {
        remove_if_present(&dir.join(".userdata"), |p| std::fs::remove_dir_all(p))?;
        remove_if_present(&dir.join("obs_profile.json"), |p| std::fs::remove_file(p))?;
    }
    Ok(())
}

fn remove_windows_shortcuts_and_reg(dir: &Path) -> Result<(), String> {
    sync_windows_shortcuts(dir, false, false, true)?;
    #[cfg(target_os = "windows")]
    {
        let script = format!(
            "$ErrorActionPreference = 'Stop'; $key = 'Registry::{}'; \
             if ((Test-Path -LiteralPath $key) -and \
                 (Get-ItemProperty -LiteralPath $key).InstallLocation -eq $env:TTL_SETUP_DIR) \
             {{ Remove-Item -LiteralPath $key }}",
            UNINSTALL_REG_KEY.replacen("HKCU", "HKEY_CURRENT_USER", 1)
        );
        run_windows_command(
            Command::new("powershell").env("TTL_SETUP_DIR", dir).args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                &script,
            ]),
            "Removing Windows registration",
        )?;
    }
    Ok(())
}

fn pick_folder_windows(initial: &str) -> Option<String> {
    #[cfg(target_os = "windows")]
    {
        let ps = format!(
            "Add-Type -AssemblyName System.Windows.Forms; \
             $d = New-Object System.Windows.Forms.FolderBrowserDialog; \
             $d.Description = 'Select installation folder for {APP_NAME}'; \
             $d.SelectedPath = '{}'; \
             if ($d.ShowDialog() -eq 'OK') {{ Write-Output $d.SelectedPath }}",
            ps_escape(initial)
        );
        let mut cmd = Command::new("powershell");
        hide_console_window(&mut cmd);
        let out = cmd
            .args(["-Sta", "-NoProfile", "-NonInteractive", "-Command", &ps])
            .stdin(Stdio::null())
            .output()
            .ok()?;
        let picked = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if picked.is_empty() {
            None
        } else {
            Some(picked)
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = initial;
        None
    }
}

#[cfg(target_os = "windows")]
fn schedule_self_cleanup(dir: &Path) -> Result<(), String> {
    // The user may leave the Finish page open indefinitely. Wait for this
    // process to release Uninstall.exe, then remove only an empty directory.
    let script = r#"
        $ErrorActionPreference = 'Stop'
        $parent = Get-Process -Id $env:TTL_UNINSTALL_PID -ErrorAction SilentlyContinue
        if ($parent) { $parent.WaitForExit() }
        $dir = $env:TTL_UNINSTALL_DIR
        [IO.File]::Delete([IO.Path]::Combine($dir, 'Uninstall.exe'))
        [IO.File]::Delete([IO.Path]::Combine($dir, $env:TTL_INSTALL_MARKER))
        if ([IO.Directory]::GetFileSystemEntries($dir).Length -eq 0) {
            [IO.Directory]::Delete($dir)
        }
    "#;
    let mut cmd = Command::new("powershell");
    hide_console_window(&mut cmd)
        .current_dir(std::env::temp_dir())
        .env("TTL_UNINSTALL_PID", std::process::id().to_string())
        .env("TTL_UNINSTALL_DIR", dir)
        .env("TTL_INSTALL_MARKER", INSTALL_MARKER)
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("Starting final cleanup: {e}"))?;
    Ok(())
}

fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    Color32::from_rgb(
        (a.r() as f32 + (b.r() as f32 - a.r() as f32) * t).round() as u8,
        (a.g() as f32 + (b.g() as f32 - a.g() as f32) * t).round() as u8,
        (a.b() as f32 + (b.b() as f32 - a.b() as f32) * t).round() as u8,
    )
}

fn paint_gradient_bar(ui: &mut egui::Ui, rect: Rect, rounding: f32) {
    let painter = ui.painter();
    let steps = 28usize;
    let w = rect.width() / steps as f32;
    for i in 0..steps {
        let t = (i as f32 + 0.5) / steps as f32;
        let seg = Rect::from_min_max(
            Pos2::new(rect.left() + i as f32 * w, rect.top()),
            Pos2::new(
                (rect.left() + (i + 1) as f32 * w + 0.6).min(rect.right()),
                rect.bottom(),
            ),
        );
        let c = lerp_color(TIKTOK_ROSE_DEEP, TIKTOK_ROSE, t);
        let cr = if i == 0 {
            CornerRadius {
                nw: rounding as u8,
                sw: rounding as u8,
                ne: 0,
                se: 0,
            }
        } else if i + 1 == steps {
            CornerRadius {
                nw: 0,
                sw: 0,
                ne: rounding as u8,
                se: rounding as u8,
            }
        } else {
            CornerRadius::ZERO
        };
        painter.rect_filled(seg, cr, c);
    }
}

fn paint_tiktok_progress(ui: &mut egui::Ui, frac: f32, status: &str) {
    let avail_w = ui.available_width();
    let (track_rect, _) = ui.allocate_exact_size(Vec2::new(avail_w, 12.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(track_rect, CornerRadius::same(6), BG_INPUT);
    painter.rect_stroke(
        track_rect,
        CornerRadius::same(6),
        Stroke::new(1.0_f32, BORDER_SUBTLE),
        StrokeKind::Inside,
    );
    let clamped = frac.clamp(0.0, 1.0);
    if clamped > 0.01 {
        let fill_w = (track_rect.width() * clamped)
            .max(12.0)
            .min(track_rect.width());
        let fill_rect = Rect::from_min_size(track_rect.min, Vec2::new(fill_w, track_rect.height()));
        paint_gradient_bar(ui, fill_rect, 6.0);
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(status).color(TEXT_MUTED).size(11.5));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(
                RichText::new(format!("{}%", (clamped * 100.0).floor() as u32))
                    .color(TIKTOK_ROSE)
                    .size(11.5)
                    .strong(),
            );
        });
    });
}

fn styled_checkbox(ui: &mut egui::Ui, enabled: bool, checked: &mut bool, label: &str) {
    ui.add_enabled_ui(enabled, |ui| {
        ui.horizontal(|ui| {
            let box_size = Vec2::splat(18.0);
            let (rect, resp) = ui.allocate_exact_size(box_size, Sense::click());
            if resp.clicked() {
                *checked = !*checked;
            }
            let painter = ui.painter();
            let (fill, stroke_col) = if *checked {
                (
                    if resp.hovered() {
                        TIKTOK_ROSE_HOVER
                    } else {
                        TIKTOK_ROSE
                    },
                    TIKTOK_ROSE,
                )
            } else {
                (
                    BG_INPUT,
                    if resp.hovered() {
                        TIKTOK_ROSE
                    } else {
                        BORDER_STRONG
                    },
                )
            };
            painter.rect_filled(rect, CornerRadius::same(4), fill);
            painter.rect_stroke(
                rect,
                CornerRadius::same(4),
                Stroke::new(1.2_f32, stroke_col),
                StrokeKind::Inside,
            );
            if *checked {
                let p1 = Pos2::new(rect.left() + 4.2, rect.center().y + 0.3);
                let p2 = Pos2::new(rect.center().x - 1.0, rect.bottom() - 4.4);
                let p3 = Pos2::new(rect.right() - 3.8, rect.top() + 4.4);
                let st = Stroke::new(2.0_f32, Color32::WHITE);
                painter.line_segment([p1, p2], st);
                painter.line_segment([p2, p3], st);
            }
            ui.add_space(4.0);
            let text_resp = ui.add(
                egui::Label::new(
                    RichText::new(label)
                        .color(if enabled { TEXT_PRIMARY } else { TEXT_MUTED })
                        .size(12.5),
                )
                .sense(Sense::click()),
            );
            if text_resp.clicked() {
                *checked = !*checked;
            }
        });
    });
}

impl SetupApp {
    fn new(uninstall_mode: bool, auto_update: bool) -> Self {
        let (tx, rx) = mpsc::channel();
        let install_dir = if uninstall_mode {
            detect_uninstall_dir()
        } else {
            default_install_dir()
        };
        Self {
            uninstall_mode,
            auto_update,
            auto_started: false,
            create_start_menu: installed_start_menu_preference(Path::new(&install_dir))
                .unwrap_or(true),
            install_dir,
            create_desktop: true,
            download_engine: true,
            launch_after: true,
            remove_userdata: false,
            stage: WizardStage::Configure,
            progress_frac: 0.0,
            status_text: String::new(),
            install_started: Instant::now(),
            transfer: None,
            suggested_folder: false,
            error_text: None,
            installed_exe: None,
            cancel_flag: Arc::new(AtomicBool::new(false)),
            committing: Arc::new(AtomicBool::new(false)),
            logo_tex: None,
            rx,
            tx,
        }
    }

    fn start_install(&mut self, ctx: &egui::Context) {
        self.suggested_folder = false;
        let target_dir = match bundle::install_location(&self.install_dir) {
            Ok(bundle::InstallLocation::Ready(p)) => p,
            Ok(bundle::InstallLocation::Suggested(p)) => {
                self.install_dir = p.to_string_lossy().into_owned();
                self.error_text = None;
                self.suggested_folder = true;
                return;
            }
            Err(e) => {
                self.error_text = Some(e);
                return;
            }
        };
        self.error_text = None;
        self.stage = WizardStage::Working;
        self.install_started = Instant::now();
        self.transfer = None;
        self.progress_frac = 0.02;
        self.status_text = "Preparing...".into();
        self.cancel_flag.store(false, Ordering::SeqCst);
        self.committing.store(false, Ordering::SeqCst);
        let committing = Arc::clone(&self.committing);

        let tx = self.tx.clone();
        let egui_ctx = ctx.clone();
        let cancel = Arc::clone(&self.cancel_flag);
        let create_start_menu = self.create_start_menu;
        let create_desktop = self.create_desktop;
        let download_engine = self.download_engine;

        thread::spawn(move || {
            let emit = |frac: f32, text: String| {
                let _ = tx.send(WorkerEvent::Progress { frac, text });
                egui_ctx.request_repaint();
            };

            let run = || -> Result<PathBuf, String> {
                let stage = SetupStage::new(&target_dir)?;

                let extract_weight = if download_engine { 0.15 } else { 0.85 };
                emit(0.08, "Extracting files...".into());
                let mut files = extract_bundle(EMBEDDED_PAYLOAD, &stage.0, |done, total| {
                    if cancel.load(Ordering::SeqCst) {
                        return Err("Installation cancelled.".into());
                    }
                    let p = done as f32 / total as f32;
                    emit(
                        0.08 + p * extract_weight,
                        format!("Extracting files ({done}/{total})..."),
                    );
                    Ok(())
                })?;
                let installer =
                    std::env::current_exe().map_err(|e| format!("Locating setup: {e}"))?;
                std::fs::copy(installer, stage.0.join("Uninstall.exe"))
                    .map_err(|e| format!("Copying Uninstall.exe: {e}"))?;
                std::fs::write(
                    stage.0.join(INSTALL_MARKER),
                    if create_start_menu {
                        "start-menu=1"
                    } else {
                        "start-menu=0"
                    },
                )
                .map_err(|e| format!("Saving shortcut preference: {e}"))?;
                files.insert(0, INSTALL_MARKER.into());
                files.push("Uninstall.exe".into());

                let reuse = is_standalone_runtime_ready(&target_dir);
                let progress = |prog| {
                    let _ = tx.send(WorkerEvent::Engine(prog, Instant::now()));
                    egui_ctx.request_repaint();
                };
                let browser_repair = if reuse && download_engine {
                    prepare_browser_repair(&target_dir, &cancel, progress)?
                } else {
                    None
                };
                let prepared = if download_engine && !reuse {
                    emit(0.24, "Checking for the latest engine...".into());
                    let check = check_engine_release(&target_dir, &cancel)?.for_install();
                    Some(prepare_engine_from_cdn(
                        &target_dir,
                        &stage.0,
                        &check.latest,
                        &cancel,
                        progress,
                    )?)
                } else {
                    None
                };

                // Cancellation and activation race for the same gate. Once activation wins,
                // the UI cannot set the download flag halfway through publishing the files.
                if committing.swap(true, Ordering::SeqCst) {
                    return Err("Installation cancelled.".into());
                }
                emit(0.94, "Activating TikTok Rust Lite...".into());
                if reuse {
                    cleanup_stale_staged_runtime_processes(&target_dir);
                }
                if let Some(repair) = browser_repair {
                    repair.activate(&cancel)?;
                }
                stage.publish(&target_dir, &files)?;
                remove_if_present(&target_dir.join("tiktok-studio-lite.exe"), |path| {
                    std::fs::remove_file(path)
                })?;
                if let Some(engine) = prepared {
                    engine.activate(&cancel)?;
                } else if reuse {
                    sync_bridge_js_into_runtime(&target_dir)?;
                }

                emit(0.95, "Creating shortcuts...".into());
                register_windows_uninstaller(&target_dir)?;
                sync_windows_shortcuts(&target_dir, create_start_menu, create_desktop, false)?;
                emit(1.0, "Installation complete.".into());
                Ok(target_dir.join("tiktok-rust-lite.exe"))
            };

            let _ = tx.send(WorkerEvent::InstallDone(run()));
            egui_ctx.request_repaint();
        });
    }

    fn start_uninstall(&mut self, ctx: &egui::Context) {
        let target_dir = match validate_install_dir(&self.install_dir) {
            Ok(dir) if is_installation(&dir) => dir,
            _ => {
                self.error_text =
                    Some("Run Uninstall.exe from the TikTok Rust Lite installation folder.".into());
                return;
            }
        };
        self.error_text = None;
        self.stage = WizardStage::Working;
        self.progress_frac = 0.15;
        self.status_text = "Removing TikTok Rust Lite...".into();

        let tx = self.tx.clone();
        let egui_ctx = ctx.clone();
        let remove_userdata = self.remove_userdata;

        thread::spawn(move || {
            let run = || -> Result<(), String> {
                let exe = std::env::current_exe().map_err(|e| e.to_string())?;
                if exe != target_dir.join("Uninstall.exe") {
                    return Err(
                        "Run Uninstall.exe from the TikTok Rust Lite installation folder.".into(),
                    );
                }
                if is_studio_runtime(&target_dir.join(".runtime")) {
                    cleanup_stale_staged_runtime_processes(&target_dir);
                }
                remove_installed_files(&target_dir, remove_userdata)?;
                remove_windows_shortcuts_and_reg(&target_dir)?;
                #[cfg(target_os = "windows")]
                schedule_self_cleanup(&target_dir)?;
                Ok(())
            };
            let _ = tx.send(WorkerEvent::UninstallDone(run()));
            egui_ctx.request_repaint();
        });
    }
}

impl eframe::App for SetupApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if self.auto_update && !self.auto_started && self.stage == WizardStage::Configure {
            self.auto_started = true;
            self.launch_after = true;
            self.start_install(ctx);
            // A suggested folder is accepted as-is in auto mode.
            if self.suggested_folder {
                self.start_install(ctx);
            }
        }
        if self.logo_tex.is_none() {
            let img = make_header_logo_image(96);
            self.logo_tex = Some(ctx.load_texture("tiktok_logo", img, TextureOptions::LINEAR));
        }

        if self.stage == WizardStage::Working && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            if !self.uninstall_mode && !self.committing.swap(true, Ordering::SeqCst) {
                self.cancel_flag.store(true, Ordering::SeqCst);
            }
        }

        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                WorkerEvent::Progress { frac, text } => {
                    self.progress_frac = frac.clamp(0.0, 1.0);
                    self.status_text = text;
                }
                WorkerEvent::Engine(prog, at) => {
                    if prog.total_bytes == 0 {
                        self.status_text = prog.stage;
                        self.progress_frac = 0.25;
                    } else {
                        let transfer = match &mut self.transfer {
                            Some(t) => {
                                t.update(prog, at);
                                t
                            }
                            None => self.transfer.insert(Transfer {
                                started: at,
                                last_byte: at,
                                progress: prog,
                            }),
                        };
                        self.progress_frac = 0.25 + transfer.fraction() * 0.68;
                        self.status_text.clone_from(&transfer.progress.stage);
                    }
                }
                WorkerEvent::FolderPicked(dir) => {
                    self.suggested_folder = false;
                    self.error_text = None;
                    let p = PathBuf::from(&dir);
                    let ends_with_name = p
                        .file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.eq_ignore_ascii_case(APP_NAME));
                    self.install_dir = if ends_with_name {
                        dir
                    } else {
                        p.join(APP_NAME).to_string_lossy().into_owned()
                    };
                }
                WorkerEvent::InstallDone(Ok(exe)) => {
                    self.installed_exe = Some(exe.clone());
                    self.progress_frac = 1.0;
                    self.status_text = format!("Installed to {}", self.install_dir);
                    self.stage = WizardStage::Finished;
                    if self.launch_after && exe.is_file() {
                        launch_installed(&exe);
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
                WorkerEvent::InstallDone(Err(e)) => {
                    self.error_text = Some(e);
                    self.stage = WizardStage::Configure;
                }
                WorkerEvent::UninstallDone(Ok(())) => {
                    self.progress_frac = 1.0;
                    self.status_text = "Click Finish to close and remove the uninstaller.".into();
                    self.stage = WizardStage::Finished;
                }
                WorkerEvent::UninstallDone(Err(e)) => {
                    self.error_text = Some(e);
                    self.stage = WizardStage::Configure;
                }
            }
        }

        egui::CentralPanel::default()
            .frame(Frame::new().fill(BG_WINDOW).inner_margin(Margin::ZERO))
            .show(ctx, |ui| {
                Frame::new()
                    .inner_margin(Margin {
                        left: 26,
                        right: 26,
                        top: 22,
                        bottom: 20,
                    })
                    .show(ui, |ui| {
                        self.ui_header(ui);
                        ui.add_space(18.0);

                        Frame::new()
                            .fill(BG_CARD)
                            .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
                            .corner_radius(CornerRadius::same(10))
                            .inner_margin(Margin::same(18))
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                if self.uninstall_mode {
                                    self.ui_uninstall_body(ui);
                                } else {
                                    self.ui_install_body(ui, ctx);
                                }
                            });

                        if self.suggested_folder {
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new("Folder not empty. A new folder was chosen.")
                                    .color(TEXT_MUTED)
                                    .size(12.0),
                            );
                        }
                        if let Some(err) = &self.error_text {
                            ui.add_space(10.0);
                            Frame::new()
                                .fill(Color32::from_rgb(42, 16, 22))
                                .stroke(Stroke::new(1.0_f32, ACCENT_RED))
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(Margin::symmetric(10, 6))
                                .show(ui, |ui| {
                                    ui.set_width(ui.available_width());
                                    ui.label(RichText::new(err).color(ACCENT_RED).size(11.5));
                                });
                        }

                        ui.with_layout(egui::Layout::bottom_up(egui::Align::RIGHT), |ui| {
                            ui.horizontal(|ui| self.ui_footer_buttons(ui, ctx));
                        });
                    });
            });
    }
}

fn primary_button(ui: &mut egui::Ui, label: &str, fill: Color32, width: f32) -> bool {
    ui.add_sized(
        Vec2::new(width, 34.0),
        egui::Button::new(
            RichText::new(label)
                .color(Color32::WHITE)
                .size(13.0)
                .strong(),
        )
        .fill(fill)
        .corner_radius(CornerRadius::same(7)),
    )
    .clicked()
}

fn secondary_button(ui: &mut egui::Ui, label: &str, width: f32) -> bool {
    ui.add_sized(
        Vec2::new(width, 34.0),
        egui::Button::new(RichText::new(label).color(TEXT_PRIMARY).size(12.5))
            .fill(BG_BTN_SECONDARY)
            .stroke(Stroke::new(1.0_f32, BORDER_STRONG))
            .corner_radius(CornerRadius::same(7)),
    )
    .clicked()
}

fn section_label(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).color(TEXT_MUTED).size(11.5).strong());
}

fn launch_installed(exe: &Path) {
    let mut cmd = Command::new(exe);
    if let Some(parent) = exe.parent() {
        cmd.current_dir(parent);
    }
    let _ = cmd.spawn();
}

impl SetupApp {
    fn ui_header(&self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            if let Some(tex) = &self.logo_tex {
                ui.add(egui::Image::new(tex).fit_to_exact_size(Vec2::splat(52.0)));
                ui.add_space(12.0);
            }
            ui.vertical(|ui| {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(APP_NAME)
                        .font(FontId::proportional(20.0))
                        .color(TEXT_PRIMARY)
                        .strong(),
                );
                ui.add_space(2.0);
                let mode = if self.uninstall_mode {
                    "Uninstall"
                } else {
                    "Setup"
                };
                ui.label(
                    RichText::new(format!("{mode}  ·  v{APP_VERSION}"))
                        .color(TEXT_MUTED)
                        .size(12.0),
                );
            });
        });
    }

    fn ui_footer_buttons(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        match self.stage {
            WizardStage::Configure => {
                let (label, fill) = if self.uninstall_mode {
                    ("Uninstall", ACCENT_RED)
                } else {
                    ("Install", TIKTOK_ROSE)
                };
                if primary_button(ui, label, fill, 120.0) {
                    if self.uninstall_mode {
                        self.start_uninstall(ctx);
                    } else {
                        self.start_install(ctx);
                    }
                }
                ui.add_space(6.0);
                if secondary_button(ui, "Close", 88.0) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
            WizardStage::Working => {
                if !self.uninstall_mode
                    && !self.committing.load(Ordering::SeqCst)
                    && secondary_button(ui, "Cancel", 96.0)
                    && !self.committing.swap(true, Ordering::SeqCst)
                {
                    self.cancel_flag.store(true, Ordering::SeqCst);
                }
            }
            WizardStage::Finished => {
                if !self.uninstall_mode
                    && let Some(exe) = self.installed_exe.clone()
                    && primary_button(ui, "Launch", ACCENT_GREEN, 120.0)
                {
                    launch_installed(&exe);
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                ui.add_space(6.0);
                if secondary_button(ui, "Finish", 92.0) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }

    fn ui_install_body(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        match self.stage {
            WizardStage::Working => {
                self.ui_install_progress(ui);
                return;
            }
            WizardStage::Finished => {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("✔").color(ACCENT_GREEN).size(18.0));
                    ui.label(
                        RichText::new("Installed")
                            .color(TEXT_PRIMARY)
                            .size(16.0)
                            .strong(),
                    );
                });
                ui.add_space(6.0);
                ui.label(
                    RichText::new(&self.install_dir)
                        .color(TEXT_MUTED)
                        .size(12.0),
                );
                return;
            }
            WizardStage::Configure => {}
        }
        section_label(ui, "Install to");
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let input_w = (ui.available_width() - 94.0).max(180.0);
            if ui
                .add(
                    egui::TextEdit::singleline(&mut self.install_dir)
                        .desired_width(input_w)
                        .margin(Margin::symmetric(10, 7)),
                )
                .changed()
            {
                self.suggested_folder = false;
                self.error_text = None;
            }
            ui.add_space(4.0);
            if ui
                .add(
                    egui::Button::new(RichText::new("Browse").color(TEXT_PRIMARY).size(12.0))
                        .fill(BG_BTN_SECONDARY)
                        .stroke(Stroke::new(1.0_f32, BORDER_STRONG))
                        .corner_radius(CornerRadius::same(6))
                        .min_size(Vec2::new(84.0, 30.0)),
                )
                .clicked()
            {
                let initial = self.install_dir.clone();
                let tx = self.tx.clone();
                let egui_ctx = ctx.clone();
                thread::spawn(move || {
                    if let Some(picked) = pick_folder_windows(&initial) {
                        let _ = tx.send(WorkerEvent::FolderPicked(picked));
                        egui_ctx.request_repaint();
                    }
                });
            }
        });

        ui.add_space(14.0);
        let sep_y = ui.cursor().top();
        ui.painter().hline(
            ui.max_rect().x_range(),
            sep_y,
            Stroke::new(1.0_f32, BORDER_SUBTLE),
        );
        ui.add_space(14.0);
        section_label(ui, "Options");
        ui.add_space(8.0);
        for (value, label) in [
            (&mut self.download_engine, "Install TikTok LIVE engine"),
            (&mut self.create_start_menu, "Start Menu shortcut"),
            (&mut self.create_desktop, "Desktop shortcut"),
            (&mut self.launch_after, "Launch when finished"),
        ] {
            styled_checkbox(ui, true, value, label);
            ui.add_space(7.0);
        }
    }

    fn ui_install_progress(&self, ui: &mut egui::Ui) {
        ui.ctx().request_repaint_after(Duration::from_millis(250));
        let now = Instant::now();
        let cancelling = self.cancel_flag.load(Ordering::SeqCst);
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new().size(16.0).color(TIKTOK_ROSE));
            let status = if cancelling {
                "Cancelling..."
            } else {
                &self.status_text
            };
            ui.label(
                RichText::new(status)
                    .color(TEXT_PRIMARY)
                    .size(14.5)
                    .strong(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(clock(now.duration_since(self.install_started)))
                        .color(TEXT_MUTED),
                );
            });
        });
        ui.add_space(12.0);
        paint_tiktok_progress(ui, self.progress_frac, "Overall");
        if let Some(transfer) = &self.transfer {
            let p = &transfer.progress;
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                let bytes = format!(
                    "{:.1} / {:.1} MB",
                    p.downloaded_bytes as f64 / 1_000_000.0,
                    p.total_bytes as f64 / 1_000_000.0
                );
                ui.label(RichText::new(bytes).color(TEXT_PRIMARY).size(14.0).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !cancelling {
                        ui.label(RichText::new(transfer.timing(now)).color(TEXT_MUTED));
                    }
                });
            });
            ui.add_space(8.0);
            paint_tiktok_progress(
                ui,
                transfer.fraction(),
                &format!("Engine  ·  {} / {} files", p.files_done, p.files_total),
            );
        }
        ui.add_space(10.0);
        ui.label(
            RichText::new("Keep this window open.")
                .size(11.5)
                .color(TEXT_MUTED),
        );
    }

    fn ui_uninstall_body(&mut self, ui: &mut egui::Ui) {
        let enabled = self.stage == WizardStage::Configure;
        section_label(ui, "Folder");
        ui.add_space(6.0);
        ui.label(
            RichText::new(&self.install_dir)
                .color(TEXT_PRIMARY)
                .size(12.5),
        );
        ui.add_space(14.0);
        styled_checkbox(
            ui,
            enabled,
            &mut self.remove_userdata,
            "Also remove login, profiles and cache",
        );
        if self.stage != WizardStage::Configure {
            ui.add_space(16.0);
            paint_tiktok_progress(ui, self.progress_frac, &self.status_text);
        }
    }
}

fn main() -> eframe::Result<()> {
    let uninstall_mode = std::env::args().any(|a| a.eq_ignore_ascii_case("--uninstall"));
    let auto_update = std::env::args().any(|a| a.eq_ignore_ascii_case("--update-auto"));
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(if uninstall_mode {
                "Uninstall TikTok Rust Lite"
            } else {
                "TikTok Rust Lite Setup"
            })
            .with_icon(Arc::new(make_window_icon()))
            .with_inner_size([560.0, 470.0])
            .with_resizable(false),
        ..Default::default()
    };
    eframe::run_native(
        "TikTok Rust Lite Setup",
        options,
        Box::new(move |cc| {
            let mut visuals = egui::Visuals::dark();
            visuals.panel_fill = BG_WINDOW;
            visuals.extreme_bg_color = BG_INPUT;
            visuals.override_text_color = Some(TEXT_PRIMARY);
            visuals.selection.bg_fill = TIKTOK_ROSE_BG;
            visuals.selection.stroke = Stroke::new(1.2_f32, TIKTOK_ROSE);
            visuals.widgets.inactive.bg_fill = BG_BTN_SECONDARY;
            visuals.widgets.inactive.weak_bg_fill = BG_BTN_SECONDARY;
            visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
            visuals.widgets.hovered.bg_fill = BG_BTN_SECONDARY_HOVER;
            visuals.widgets.hovered.weak_bg_fill = BG_BTN_SECONDARY_HOVER;
            visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, TIKTOK_ROSE);
            visuals.widgets.active.bg_fill = TIKTOK_ROSE;
            visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, TIKTOK_ROSE_HOVER);
            cc.egui_ctx.set_theme(egui::Theme::Dark);
            cc.egui_ctx
                .set_visuals_of(egui::Theme::Dark, visuals.clone());
            cc.egui_ctx.set_visuals_of(egui::Theme::Light, visuals);
            cc.egui_ctx
                .send_viewport_cmd(egui::ViewportCommand::SetTheme(egui::SystemTheme::Dark));
            Ok(Box::new(SetupApp::new(uninstall_mode, auto_update)))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transfer_waits_for_data_and_hides_stale_estimates_until_bytes_resume() {
        let start = Instant::now();
        let progress = |downloaded_bytes, files_done| EngineDownloadProgress {
            downloaded_bytes,
            total_bytes: 10_000_000,
            files_done,
            files_total: 8,
            stage: String::new(),
        };
        let mut t = Transfer {
            started: start,
            last_byte: start,
            progress: progress(0, 0),
        };
        let at = |s| start + Duration::from_secs(s);
        assert!(t.timing(at(3)).contains("Waiting for data"));
        t.update(progress(2_000_000, 1), at(4));
        assert_eq!(t.fraction(), 0.2);
        assert!(t.timing(at(4)).contains("500.0 KB/s"));
        assert!(t.timing(at(4)).contains("0:16"));
        t.update(progress(2_000_000, 2), at(9));
        assert!(t.timing(at(11)).contains("Waiting for data"));
        t.update(progress(6_000_000, 5), at(12));
        assert!(t.timing(at(12)).contains("0:08"));
        t.update(progress(10_000_000, 8), at(13));
        assert!(t.timing(at(14)).contains("complete"));
    }

    #[test]
    fn reuse_requires_complete_compatible_runtime_but_no_optional_extensions() {
        let root = std::env::temp_dir().join(format!("ttl_setup_reuse_{}", std::process::id()));
        let rt = root.join(".runtime");
        let sdk = rt.join("resources/app/electron/sdk/lib");
        for dir in [
            rt.join("data"),
            rt.join("resources/app/proto"),
            sdk.join("ttlh_module"),
            sdk.join("camera"),
            sdk.join("MediaSDK_V2/RTCSDK_RES"),
        ] {
            std::fs::create_dir_all(dir).unwrap();
        }
        for path in [
            "TikTok LIVE Studio.exe",
            "main.dll",
            "tt_crash_reporter_dylib.dll",
            "resources/app/bridge.js",
            "resources/app/proto/mediasdk_proto.json",
            "resources/app/electron/sdk/lib/MediaSDK_Server.exe",
            "resources/app/electron/sdk/lib/MediaSDK_Client.node",
        ] {
            std::fs::write(rt.join(path), b"fixture").unwrap();
        }
        let plugins = sdk.join("MediaSDK_V2/plugins");
        std::fs::create_dir_all(&plugins).unwrap();
        let required_sdk = [
            sdk.join("castmate.dll"),
            plugins.join("fav_visual_source.dll"),
            plugins.join("image_visual_source.dll"),
        ];
        for path in &required_sdk {
            std::fs::write(path, b"fixture").unwrap();
        }
        let schema = rt.join("resources/app/proto/mediasdk_proto.json");
        let pkg = rt.join("resources/app/package.json");
        let marker = rt.join(".staged_source.json");
        let version = studio_core::bridge_client::SUPPORTED_RUNTIME_VERSIONS[0];
        let json = format!(r#"{{"version":"{version}","standalone":true}}"#);
        std::fs::write(&marker, &json).unwrap();
        std::fs::write(&pkg, r#"{"version":"0.0.0"}"#).unwrap();
        assert!(!is_standalone_runtime_ready(&root));
        std::fs::write(&pkg, json).unwrap();
        assert!(!is_standalone_runtime_ready(&root));
        std::fs::write(schema, r#"{"nested":{
            "ls_source":{"nested":{"SourceInfo":{"fields":{"browserInfo":{"type":"ls_browser.CreateParam"}}}}},
            "ls_browser":{"nested":{"CreateParam":{"fields":{"deviceId":{"type":"sint32","id":3}}}}}
        }}"#).unwrap();
        assert!(is_standalone_runtime_ready(&root));
        for path in required_sdk {
            std::fs::remove_file(&path).unwrap();
            assert!(!is_standalone_runtime_ready(&root));
            std::fs::write(&path, b"").unwrap();
            assert!(!is_standalone_runtime_ready(&root));
            std::fs::write(&path, b"fixture").unwrap();
        }
        std::fs::remove_file(rt.join("main.dll")).unwrap();
        assert!(!is_standalone_runtime_ready(&root));
        std::fs::remove_dir_all(root).unwrap();
    }
}

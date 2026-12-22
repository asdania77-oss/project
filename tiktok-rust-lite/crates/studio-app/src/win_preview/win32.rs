use super::*;
use std::time::{Duration, Instant};

pub fn enable_per_monitor_dpi_awareness() {
    #[cfg(target_os = "windows")]
    win32_gdi::enable_process_dpi_awareness();
}

pub fn attach_parent_console_if_needed() {
    #[cfg(target_os = "windows")]
    win32_gdi::attach_parent_console_if_needed();
}

/// Advises Windows to trim unused pages from this process working set after dropping preview buffers.
pub fn trim_process_working_set() {
    #[cfg(target_os = "windows")]
    win32_gdi::trim_process_working_set();
}

/// True when another process owns a foreground window that exactly covers an entire monitor
/// (a fullscreen-exclusive or borderless game). The editor preview then hands the GPU back
/// to that game instead of snapshotting capture sources at full rate.
pub fn foreground_fullscreen_other_process() -> bool {
    #[cfg(target_os = "windows")]
    {
        win32_gdi::foreground_fullscreen_other_process()
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

const WS_EX_TRANSPARENT_FLAG: u32 = 0x0000_0020;
const WS_EX_TOOLWINDOW_FLAG: u32 = 0x0000_0080;
const WS_EX_LAYERED_FLAG: u32 = 0x0008_0000;
const WS_EX_NOACTIVATE_FLAG: u32 = 0x0800_0000;

const NON_GAME_WINDOW_CLASSES: &[&str] = &[
    "Progman",
    "WorkerW",
    "Shell_TrayWnd",
    "Shell_SecondaryTrayWnd",
    "XamlExplorerHostIslandWindow",
    "Windows.UI.Core.CoreWindow",
];

const NON_GAME_SHELL_EXECUTABLES: &[&str] = &[
    "explorer.exe",
    "screenclippinghost.exe",
    "snippingtool.exe",
    "shellexperiencehost.exe",
    "searchhost.exe",
    "startmenuexperiencehost.exe",
    "textinputhost.exe",
    "lockapp.exe",
    "applicationframehost.exe",
];

/// Rejects tool/no-activate/click-through overlays, desktop/shell window classes, and non-game
/// shell or Snipping Tool executables (`Win+Shift+S`, Start/Search, Lock screen) whose monitor-sized
/// bounds would otherwise look like a fullscreen game.
pub(crate) fn is_fullscreen_game_window_candidate(
    ex_style: u32,
    class_name: &str,
    exe_name: &str,
) -> bool {
    if (ex_style & (WS_EX_TOOLWINDOW_FLAG | WS_EX_NOACTIVATE_FLAG)) != 0 {
        return false;
    }
    if (ex_style & (WS_EX_LAYERED_FLAG | WS_EX_TRANSPARENT_FLAG))
        == (WS_EX_LAYERED_FLAG | WS_EX_TRANSPARENT_FLAG)
    {
        return false;
    }
    let cls = class_name.trim();
    if !cls.is_empty()
        && NON_GAME_WINDOW_CLASSES
            .iter()
            .any(|blocked| cls.eq_ignore_ascii_case(blocked))
    {
        return false;
    }
    let exe_base = exe_name
        .trim()
        .trim_matches('"')
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .trim();
    if !exe_base.is_empty()
        && (is_self_studio_window("", exe_base)
            || NON_GAME_SHELL_EXECUTABLES
                .iter()
                .any(|blocked| exe_base.eq_ignore_ascii_case(blocked)))
    {
        return false;
    }
    true
}

/// Keeps Windows multimedia scheduler at 1ms resolution for low-jitter audio & frame pacing.
/// Automatically restores the default timer period on Drop.
pub struct WinMultimediaTimerGuard {
    #[cfg(target_os = "windows")]
    active: bool,
}

impl WinMultimediaTimerGuard {
    pub fn acquire_1ms() -> Self {
        #[cfg(target_os = "windows")]
        {
            Self {
                active: win32_gdi::begin_1ms_timer_period(),
            }
        }
        #[cfg(not(target_os = "windows"))]
        {
            Self {}
        }
    }

    #[cfg(test)]
    pub fn is_active(&self) -> bool {
        #[cfg(target_os = "windows")]
        {
            self.active
        }
        #[cfg(not(target_os = "windows"))]
        {
            false
        }
    }
}

impl Drop for WinMultimediaTimerGuard {
    fn drop(&mut self) {
        #[cfg(target_os = "windows")]
        if self.active {
            win32_gdi::end_1ms_timer_period();
            self.active = false;
        }
    }
}

/// Disables Windows 11 Efficiency Mode (EcoQoS) and background timer throttling on this process
/// so multi-monitor streaming UI & audio stay smooth on Intel hybrid P/E-core CPUs when unfocused.
pub fn disable_current_process_eco_qos() -> bool {
    #[cfg(target_os = "windows")]
    {
        win32_gdi::disable_current_process_eco_qos()
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

/// Disables Windows 11 EcoQoS without raising the scheduling priority of owned child
/// media processes (headless bridge & MediaSDK_Server.exe). Returns count of updated PIDs.
pub fn optimize_media_child_processes(pids: &[u32]) -> usize {
    #[cfg(target_os = "windows")]
    {
        win32_gdi::optimize_media_child_processes(pids)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = pids;
        0
    }
}

pub fn cursor_screen_position() -> Option<(i32, i32)> {
    #[cfg(target_os = "windows")]
    {
        win32_gdi::cursor_screen_position()
    }
    #[cfg(not(target_os = "windows"))]
    {
        None
    }
}

pub fn window_client_screen_bounds(hwnd: u64) -> Option<(i32, i32, i32, i32)> {
    #[cfg(target_os = "windows")]
    {
        win32_gdi::window_client_screen_bounds(hwnd)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = hwnd;
        None
    }
}

/// Lowers the calling background preview worker thread below Normal so local UI preview
/// capture never competes with MediaSDK audio/NVENC or an active 3D game.
pub fn set_current_thread_below_normal() {
    #[cfg(target_os = "windows")]
    win32_gdi::set_current_thread_below_normal();
}

/// Augments MediaSDK's enumerated Game & Window lists with direct Win32 `EnumWindows`
/// discovery (matching OBS Studio) so newly opened, minimized, borderless, or non-whitelisted
/// games and apps are always selectable.
pub fn augment_catalog_with_win32_windows(cat: &mut HardwareCatalog) {
    #[cfg(target_os = "windows")]
    {
        let displays = win32_gdi::desktop_displays();
        for monitor in &mut cat.monitors {
            if let Some(display) = displays
                .iter()
                .find(|d| d.id.eq_ignore_ascii_case(&monitor.key))
            {
                let (x, y, w, h) = display.bounds;
                monitor.label = format!("{} ({}x{}) · {}, {}", display.name, w, h, x, y);
            }
        }
        let discovered = win32_gdi::enumerate_live_desktop_windows();
        let mut seen_game_hwnds: HashSet<String> = cat
            .games
            .iter()
            .filter_map(|c| {
                c.payload["hwnd"]
                    .as_str()
                    .map(str::to_string)
                    .or_else(|| c.payload["hwnd"].as_u64().map(|n| n.to_string()))
            })
            .collect();
        let mut seen_win_hwnds: HashSet<String> = cat
            .windows
            .iter()
            .filter_map(|c| {
                c.payload["hwnd"]
                    .as_str()
                    .map(str::to_string)
                    .or_else(|| c.payload["hwnd"].as_u64().map(|n| n.to_string()))
            })
            .collect();

        for w in discovered {
            if is_self_studio_window(&w.title, &w.exe_name) {
                continue;
            }
            let hwnd_str = w.hwnd.to_string();
            let label = if w.exe_name.is_empty() {
                w.title.clone()
            } else {
                format!("[{}] {}", w.exe_name, w.title)
            };
            let payload = w.capture_payload();
            let new_window = seen_win_hwnds.insert(hwnd_str.clone());
            // An SDK row can lack the executable or name the console instead
            // of the SDL surface. Keep the native owner for this same HWND.
            if new_window || crate::obs_model::is_scrcpy_window(&payload) {
                let candidate = SourceCandidate {
                    kind: LayerKind::Window,
                    key: format!("win_{hwnd_str}"),
                    label: crate::obs_model::window_capture_label(&payload, &w.exe_name, &w.title),
                    source_width: (w.width as f32).max(64.0),
                    source_height: (w.height as f32).max(64.0),
                    payload: payload.clone(),
                };
                if new_window {
                    cat.windows.push(candidate);
                } else if let Some(old) = cat.windows.iter_mut().find(|c| c.key == candidate.key) {
                    *old = candidate;
                }
            }
            if seen_game_hwnds.insert(hwnd_str.clone()) {
                cat.games.push(SourceCandidate {
                    kind: LayerKind::Game,
                    key: format!("game_{hwnd_str}"),
                    label,
                    source_width: (w.width as f32).max(64.0),
                    source_height: (w.height as f32).max(64.0),
                    payload,
                });
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = cat;
    }
}

pub struct OwnedWin32WindowIcons {
    #[cfg(target_os = "windows")]
    inner: win32_gdi::OwnedIconPair,
}

impl OwnedWin32WindowIcons {
    pub fn load_from_ico(ico_path: &Path) -> Option<Self> {
        #[cfg(target_os = "windows")]
        {
            let inner = win32_gdi::OwnedIconPair::load_from_ico(ico_path)?;
            Some(Self { inner })
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = ico_path;
            None
        }
    }

    pub fn apply_to_window_titled(&self, title: &str) -> bool {
        #[cfg(target_os = "windows")]
        {
            self.inner.apply_to_window_titled(title)
        }
        #[cfg(not(target_os = "windows"))]
        {
            let _ = title;
            false
        }
    }
}

/// Fallback RGB color key used only if DWM per-pixel blur-behind composition is unavailable.
const POPOUT_COLORKEY_RGB: [u8; 3] = [8, 9, 12];

const PRINT_WINDOW_BLACK_TTL: Duration = Duration::from_secs(5);
const PRINT_WINDOW_BLACK_EVICT: Duration = Duration::from_secs(10);
const PRINT_WINDOW_BLACK_MAX_ENTRIES: usize = 32;

/// Bounded negative cache for DX11/DX12 flip-model windows where `PrintWindow(PW_RENDERFULLCONTENT)`
/// succeeds with an all-black buffer, avoiding 60 FPS DWM readback stalls during fallback or drag.
pub(crate) struct BlackPrintWindowCache {
    entries: Vec<(u64, Instant)>,
}

impl BlackPrintWindowCache {
    pub(crate) const fn new() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    pub(crate) fn is_recently_black(&mut self, hwnd: u64, now: Instant) -> bool {
        if hwnd == 0 {
            return false;
        }
        self.entries.retain(|&(_, ts)| {
            now.checked_duration_since(ts)
                .is_none_or(|age| age < PRINT_WINDOW_BLACK_EVICT)
        });
        self.entries.iter().any(|&(h, ts)| {
            h == hwnd
                && now
                    .checked_duration_since(ts)
                    .is_none_or(|age| age < PRINT_WINDOW_BLACK_TTL)
        })
    }

    pub(crate) fn record_black(&mut self, hwnd: u64, now: Instant) {
        if hwnd == 0 {
            return;
        }
        self.entries.retain(|&(h, ts)| {
            h != hwnd
                && now
                    .checked_duration_since(ts)
                    .is_none_or(|age| age < PRINT_WINDOW_BLACK_EVICT)
        });
        if self.entries.len() >= PRINT_WINDOW_BLACK_MAX_ENTRIES {
            self.entries.remove(0);
        }
        self.entries.push((hwnd, now));
    }

    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub(crate) fn clear_hwnd(&mut self, hwnd: u64) {
        self.entries.retain(|&(h, _)| h != hwnd);
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.entries.len()
    }
}

#[cfg(target_os = "windows")]
static BLACK_PRINT_WINDOW_CACHE: std::sync::Mutex<BlackPrintWindowCache> =
    std::sync::Mutex::new(BlackPrintWindowCache::new());

/// Enables or disables Win32 DWM per-pixel premultiplied alpha compositing on the OpenGL client
/// surface of a window owned by this process matching `title`, without applying whole-window
/// `LWA_ALPHA` dimming so foreground text and viewer avatars remain 100% opaque.
pub fn apply_window_transparency_titled(
    title: &str,
    enabled: bool,
    opacity_pct: u8,
    clear_bg: bool,
) -> bool {
    #[cfg(target_os = "windows")]
    {
        win32_gdi::apply_window_transparency_titled(title, enabled, opacity_pct, clear_bg)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (title, enabled, opacity_pct, clear_bg);
        false
    }
}

/// Applies or removes Win32 `WS_EX_TRANSPARENT` (click-through) on a titled window owned by
/// this process so a popped-out Live Chat overlay can sit over games without intercepting clicks.
pub fn apply_window_click_through_titled(title: &str, enabled: bool) -> bool {
    #[cfg(target_os = "windows")]
    {
        win32_gdi::apply_window_click_through_titled(title, enabled)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (title, enabled);
        false
    }
}

/// Returns true while the global `Ctrl+Shift+L` chord is physically held down, even when another
/// fullscreen application or game owns keyboard focus.
pub fn is_global_ctrl_shift_l_down() -> bool {
    #[cfg(target_os = "windows")]
    {
        win32_gdi::is_global_ctrl_shift_l_down()
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

/// Detaches a secondary viewport window from its parent/owner HWND and gives it an independent
/// taskbar button so minimizing the main window never minimizes or hides the pop-out window.
pub fn detach_window_owner_titled(title: &str) -> bool {
    #[cfg(target_os = "windows")]
    {
        win32_gdi::detach_window_owner_titled(title)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = title;
        false
    }
}

/// Applies or refreshes Win32 `HWND_TOPMOST` / `HWND_NOTOPMOST` z-order on a titled window owned
/// by this process without stealing keyboard or game focus (`SWP_NOACTIVATE`).
pub fn apply_window_topmost_titled(title: &str, topmost: bool) -> bool {
    #[cfg(target_os = "windows")]
    {
        win32_gdi::apply_window_topmost_titled(title, topmost)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (title, topmost);
        false
    }
}

/// Restores and brings an existing Studio Lite top-level window matching `title` to the foreground
/// when a second instance is launched while Studio Lite is already running.
pub fn focus_existing_window_titled(title: &str) -> bool {
    #[cfg(target_os = "windows")]
    {
        win32_gdi::focus_existing_window_titled(title)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = title;
        false
    }
}

#[cfg(target_os = "windows")]
pub(super) mod win32_gdi {
    use super::{Duration, Instant};
    use std::ffi::c_void;
    use std::ptr;

    type Hwnd = isize;
    type Hdc = isize;
    type Hbitmap = isize;
    type HgdioBJ = isize;
    type DpiContext = isize;
    type Bool = i32;

    const BI_RGB: u32 = 0;
    const DIB_RGB_COLORS: u32 = 0;
    const SRCCOPY: u32 = 0x00CC_0020;
    const COLORONCOLOR: i32 = 3;
    const HALFTONE: i32 = 4;
    const PROCESS_SET_INFORMATION: u32 = 0x0200;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const GWL_EXSTYLE: i32 = -20;
    const WS_EX_TRANSPARENT: u32 = 0x0000_0020;
    const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
    const WS_EX_LAYERED: u32 = 0x0008_0000;
    const DWMWA_EXTENDED_FRAME_BOUNDS: u32 = 9;
    const DWMWA_CLOAKED: u32 = 14;
    const DWM_BB_ENABLE: u32 = 0x0000_0001;
    const DWM_BB_BLURREGION: u32 = 0x0000_0002;
    const GW_HWNDPREV: u32 = 3;
    const PROCESS_INFORMATION_CLASS_POWER_THROTTLING: i32 = 4;
    const PROCESS_POWER_THROTTLING_CURRENT_VERSION: u32 = 1;
    const PROCESS_POWER_THROTTLING_EXECUTION_SPEED: u32 = 0x0000_0001;
    const PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION: u32 = 0x0000_0004;
    const THREAD_PRIORITY_BELOW_NORMAL: i32 = -1;
    const TIMERR_NOERROR: u32 = 0;
    const PW_CLIENTONLY: u32 = 0x0000_0001;
    const PW_RENDERFULLCONTENT: u32 = 0x0000_0002;
    const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2: DpiContext = -4;
    const ATTACH_PARENT_PROCESS: u32 = 0xFFFF_FFFF;
    const STD_OUTPUT_HANDLE: u32 = (-11i32) as u32;
    const FILE_TYPE_UNKNOWN: u32 = 0;
    const IMAGE_ICON: u32 = 1;
    const LR_LOADFROMFILE: u32 = 0x0010;
    const WM_SETICON: u32 = 0x0080;
    const ICON_SMALL: usize = 0;
    const ICON_BIG: usize = 1;
    const SM_CXICON: i32 = 11;
    const SM_CYICON: i32 = 12;
    const SM_CXSMICON: i32 = 49;
    const SM_CYSMICON: i32 = 50;
    const GW_OWNER: u32 = 4;

    #[repr(C)]
    #[derive(Default)]
    struct WinRect {
        left: i32,
        top: i32,
        right: i32,
        bottom: i32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct WinPoint {
        x: i32,
        y: i32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct CursorInfo {
        size: u32,
        flags: u32,
        handle: isize,
        position: WinPoint,
    }

    #[repr(C)]
    #[derive(Default)]
    struct IconInfo {
        icon: Bool,
        hotspot_x: u32,
        hotspot_y: u32,
        mask: Hbitmap,
        color: Hbitmap,
    }

    #[repr(C)]
    struct BitmapInfoHeader {
        bi_size: u32,
        bi_width: i32,
        bi_height: i32,
        bi_planes: u16,
        bi_bit_count: u16,
        bi_compression: u32,
        bi_size_image: u32,
        bi_x_pels_per_meter: i32,
        bi_y_pels_per_meter: i32,
        bi_clr_used: u32,
        bi_clr_important: u32,
    }

    #[repr(C)]
    struct BitmapInfo {
        bmi_header: BitmapInfoHeader,
        bmi_colors: [u32; 1],
    }

    #[repr(C)]
    struct ProcessPowerThrottlingState {
        version: u32,
        control_mask: u32,
        state_mask: u32,
    }

    #[repr(C)]
    struct DwmBlurBehind {
        dw_flags: u32,
        f_enable: Bool,
        h_rgn_blur: HgdioBJ,
        f_transition_on_maximized: Bool,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(dw_process_id: u32) -> Bool;
        fn GetStdHandle(n_std_handle: u32) -> isize;
        fn GetFileType(h_file: isize) -> u32;
        fn GetCurrentProcessId() -> u32;
        fn GetCurrentProcess() -> isize;
        fn GetCurrentThread() -> isize;
        fn OpenProcess(dw_desired_access: u32, b_inherit_handle: Bool, dw_process_id: u32)
        -> isize;
        fn QueryFullProcessImageNameW(
            h_process: isize,
            dw_flags: u32,
            lp_exe_name: *mut u16,
            lpdw_size: *mut u32,
        ) -> Bool;
        fn SetThreadPriority(h_thread: isize, n_priority: i32) -> Bool;
        fn SetProcessInformation(
            h_process: isize,
            process_information_class: i32,
            process_information: *const c_void,
            process_information_size: u32,
        ) -> Bool;
        fn SetProcessWorkingSetSizeEx(
            h_process: isize,
            dw_minimum_working_set_size: usize,
            dw_maximum_working_set_size: usize,
            flags: u32,
        ) -> Bool;
    }

    #[link(name = "winmm")]
    unsafe extern "system" {
        fn timeBeginPeriod(u_period: u32) -> u32;
        fn timeEndPeriod(u_period: u32) -> u32;
    }

    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmGetWindowAttribute(
            hwnd: Hwnd,
            dw_attribute: u32,
            pv_attribute: *mut c_void,
            cb_attribute: u32,
        ) -> i32;
        fn DwmEnableBlurBehindWindow(hwnd: Hwnd, p_blur_behind: *const DwmBlurBehind) -> i32;
    }

    #[repr(C)]
    struct MonitorInfo {
        size: u32,
        monitor: WinRect,
        work: WinRect,
        flags: u32,
        device: [u16; 32],
    }
    #[repr(C)]
    struct DisplayDevice {
        size: u32,
        name: [u16; 32],
        description: [u16; 128],
        flags: u32,
        interface: [u16; 128],
        key: [u16; 128],
    }

    pub(crate) struct DesktopDisplay {
        pub id: String,
        pub name: String,
        pub bounds: (i32, i32, i32, i32),
    }

    pub(crate) fn desktop_displays() -> Vec<DesktopDisplay> {
        fn text(s: &[u16]) -> String {
            String::from_utf16_lossy(&s[..s.iter().position(|c| *c == 0).unwrap_or(s.len())])
        }
        unsafe extern "system" fn collect(
            handle: isize,
            _dc: Hdc,
            _rect: *mut WinRect,
            data: isize,
        ) -> Bool {
            // SAFETY: EnumDisplayMonitors runs synchronously. The caller owns `out` throughout;
            // both Win32 output records are plain integers with cbSize initialized before use.
            unsafe {
                let out = &mut *(data as *mut Vec<DesktopDisplay>);
                let mut info: MonitorInfo = std::mem::zeroed();
                info.size = std::mem::size_of::<MonitorInfo>() as u32;
                if GetMonitorInfoW(handle, &mut info) == 0 {
                    return 1;
                }
                let r = &info.monitor;
                let adapter = text(&info.device);
                for n in 0.. {
                    let mut device: DisplayDevice = std::mem::zeroed();
                    device.size = std::mem::size_of::<DisplayDevice>() as u32;
                    // EDD_GET_DEVICE_INTERFACE_NAME yields the same path as ls_monitor.did.
                    if EnumDisplayDevicesW(info.device.as_ptr(), n, &mut device, 1) == 0 {
                        break;
                    }
                    let id = text(&device.interface);
                    if id.is_empty() || device.flags & 1 == 0 {
                        continue;
                    }
                    out.push(DesktopDisplay {
                        id,
                        name: format!("Display {}", adapter.trim_start_matches(r"\\.\DISPLAY")),
                        bounds: (r.left, r.top, r.right - r.left, r.bottom - r.top),
                    });
                }
            }
            1
        }
        let _guard = ThreadDpiGuard::enter();
        let mut out = Vec::new();
        // SAFETY: null selects the complete virtual desktop. The callback cannot outlive `out`.
        unsafe {
            EnumDisplayMonitors(
                0,
                ptr::null(),
                collect,
                (&mut out as *mut Vec<DesktopDisplay>) as isize,
            );
        }
        out
    }

    #[link(name = "user32")]
    unsafe extern "system" {
        fn EnumDisplayMonitors(
            dc: Hdc,
            clip: *const WinRect,
            callback: unsafe extern "system" fn(isize, Hdc, *mut WinRect, isize) -> Bool,
            data: isize,
        ) -> Bool;
        fn GetMonitorInfoW(monitor: isize, info: *mut MonitorInfo) -> Bool;
        fn EnumDisplayDevicesW(
            adapter: *const u16,
            index: u32,
            device: *mut DisplayDevice,
            flags: u32,
        ) -> Bool;
        fn GetDC(hwnd: Hwnd) -> Hdc;
        fn ReleaseDC(hwnd: Hwnd, hdc: Hdc) -> i32;
        fn IsWindow(hwnd: Hwnd) -> Bool;
        fn IsWindowVisible(hwnd: Hwnd) -> Bool;
        fn IsIconic(hwnd: Hwnd) -> Bool;
        fn GetClientRect(hwnd: Hwnd, rect: *mut WinRect) -> Bool;
        fn ClientToScreen(hwnd: Hwnd, pt: *mut WinPoint) -> Bool;
        fn PrintWindow(hwnd: Hwnd, hdc_blt: Hdc, flags: u32) -> Bool;
        fn SetProcessDpiAwarenessContext(value: DpiContext) -> Bool;
        fn SetThreadDpiAwarenessContext(dpi_context: DpiContext) -> DpiContext;
        fn LoadImageW(
            hinst: isize,
            name: *const u16,
            img_type: u32,
            cx: i32,
            cy: i32,
            fu_load: u32,
        ) -> isize;
        fn DestroyIcon(hicon: isize) -> Bool;
        #[cfg(test)]
        fn GetGuiResources(process: windows::Win32::Foundation::HANDLE, flags: u32) -> u32;
        fn GetCursorInfo(info: *mut CursorInfo) -> Bool;
        fn GetIconInfo(handle: isize, info: *mut IconInfo) -> Bool;
        fn WindowFromPoint(point: WinPoint) -> Hwnd;
        fn IsChild(parent: Hwnd, child: Hwnd) -> Bool;
        fn DrawIconEx(
            dc: Hdc,
            x: i32,
            y: i32,
            handle: isize,
            w: i32,
            h: i32,
            step: u32,
            brush: isize,
            flags: u32,
        ) -> Bool;
        fn GetSystemMetrics(n_index: i32) -> i32;
        fn SendMessageW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize;
        fn EnumWindows(
            lp_enum_func: unsafe extern "system" fn(Hwnd, isize) -> Bool,
            lparam: isize,
        ) -> Bool;
        fn GetWindowThreadProcessId(hwnd: Hwnd, lpdw_process_id: *mut u32) -> u32;
        fn GetWindow(hwnd: Hwnd, u_cmd: u32) -> Hwnd;
        fn GetWindowTextW(hwnd: Hwnd, lp_string: *mut u16, n_max_count: i32) -> i32;
        fn GetClassNameW(hwnd: Hwnd, lp_class_name: *mut u16, n_max_count: i32) -> i32;
        fn GetWindowLongW(hwnd: Hwnd, n_index: i32) -> i32;
        fn SetWindowLongW(hwnd: Hwnd, n_index: i32, dw_new_long: i32) -> i32;
        #[cfg_attr(target_pointer_width = "32", link_name = "SetWindowLongW")]
        fn SetWindowLongPtrW(hwnd: Hwnd, n_index: i32, dw_new_long: isize) -> isize;
        fn SetWindowPos(
            hwnd: Hwnd,
            hwnd_insert_after: Hwnd,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            u_flags: u32,
        ) -> Bool;
        fn SetLayeredWindowAttributes(hwnd: Hwnd, cr_key: u32, b_alpha: u8, dw_flags: u32) -> Bool;
        fn ShowWindow(hwnd: Hwnd, n_cmd_show: i32) -> Bool;
        fn SetForegroundWindow(hwnd: Hwnd) -> Bool;
        fn GetWindowRect(hwnd: Hwnd, lp_rect: *mut WinRect) -> Bool;
        fn GetForegroundWindow() -> Hwnd;
        fn MonitorFromWindow(hwnd: Hwnd, flags: u32) -> isize;
        fn GetAsyncKeyState(vkey: i32) -> i16;
    }

    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn CreateCompatibleDC(hdc: Hdc) -> Hdc;
        fn DeleteDC(hdc: Hdc) -> Bool;
        fn GetDeviceCaps(hdc: Hdc, index: i32) -> i32;
        fn CreateDIBSection(
            hdc: Hdc,
            pbmi: *const BitmapInfo,
            usage: u32,
            ppv_bits: *mut *mut u8,
            hsection: *mut c_void,
            offset: u32,
        ) -> Hbitmap;
        fn SelectObject(hdc: Hdc, h: HgdioBJ) -> HgdioBJ;
        fn GdiFlush() -> Bool;
        fn CreateRectRgn(x1: i32, y1: i32, x2: i32, y2: i32) -> HgdioBJ;
        fn DeleteObject(ho: HgdioBJ) -> Bool;
        fn SetStretchBltMode(hdc: Hdc, mode: i32) -> i32;
        fn SetBrushOrgEx(hdc: Hdc, x: i32, y: i32, lppt: *mut WinPoint) -> Bool;
        fn BitBlt(
            hdc_dest: Hdc,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            hdc_src: Hdc,
            x1: i32,
            y1: i32,
            rop: u32,
        ) -> Bool;
        fn StretchBlt(
            hdc_dest: Hdc,
            x_dest: i32,
            y_dest: i32,
            w_dest: i32,
            h_dest: i32,
            hdc_src: Hdc,
            x_src: i32,
            y_src: i32,
            w_src: i32,
            h_src: i32,
            rop: u32,
        ) -> Bool;
    }

    struct ScreenDcGuard(Hdc);
    impl ScreenDcGuard {
        fn acquire() -> Option<Self> {
            // SAFETY: `GetDC(0)` acquires the desktop display DC or returns 0; non-zero handles
            // are released exactly once via `ReleaseDC(0, self.0)` in `Drop`.
            let hdc = unsafe { GetDC(0) };
            (hdc != 0).then_some(Self(hdc))
        }
    }
    impl Drop for ScreenDcGuard {
        fn drop(&mut self) {
            // SAFETY: `self.0` is a valid screen DC returned by `GetDC(0)` and not yet released.
            unsafe {
                ReleaseDC(0, self.0);
            }
        }
    }

    pub fn enable_process_dpi_awareness() {
        // SAFETY: `DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2` is a documented Win32 pseudo-handle
        // constant; calling `SetProcessDpiAwarenessContext` at startup has no pointer preconditions.
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
    }

    pub fn attach_parent_console_if_needed() {
        // SAFETY: `STD_OUTPUT_HANDLE` and `ATTACH_PARENT_PROCESS` are constant Win32 sentinels;
        // `GetFileType` is only called after ruling out `0` and `INVALID_HANDLE_VALUE` (`-1`).
        unsafe {
            let stdout = GetStdHandle(STD_OUTPUT_HANDLE);
            if stdout == 0 || stdout == -1 || GetFileType(stdout) == FILE_TYPE_UNKNOWN {
                let _ = AttachConsole(ATTACH_PARENT_PROCESS);
            }
        }
    }

    pub struct OwnedIconPair {
        small: isize,
        big: isize,
    }

    impl OwnedIconPair {
        pub fn load_from_ico(ico_path: &std::path::Path) -> Option<Self> {
            let wide = studio_core::win32_util::wide_null_path(ico_path);
            // SAFETY: `wide` is NUL-terminated UTF-16; `LoadImageW(..., LR_LOADFROMFILE)` with a
            // null module handle returns owned `HICON` handles that `Drop` releases via `DestroyIcon`.
            unsafe {
                let sm_w = GetSystemMetrics(SM_CXSMICON).max(16);
                let sm_h = GetSystemMetrics(SM_CYSMICON).max(16);
                let bg_w = GetSystemMetrics(SM_CXICON).max(256);
                let bg_h = GetSystemMetrics(SM_CYICON).max(256);
                let small = LoadImageW(0, wide.as_ptr(), IMAGE_ICON, sm_w, sm_h, LR_LOADFROMFILE);
                let big = LoadImageW(0, wide.as_ptr(), IMAGE_ICON, bg_w, bg_h, LR_LOADFROMFILE);
                if small == 0 && big == 0 {
                    return None;
                }
                Some(Self { small, big })
            }
        }

        pub fn apply_to_window_titled(&self, title: &str) -> bool {
            use std::os::windows::ffi::OsStrExt;
            struct ApplyCtx {
                pid: u32,
                small: isize,
                big: isize,
                expected_title: Vec<u16>,
                applied: usize,
            }

            unsafe extern "system" fn enum_proc(hwnd: Hwnd, lparam: isize) -> Bool {
                // SAFETY: `EnumWindows` invokes `enum_proc` synchronously on the caller's thread
                // with `lparam` pointing to the live stack `ApplyCtx` in `apply_to_window_titled`.
                // `buf` has capacity 256 UTF-16 code units matching the count passed to `GetWindowTextW`.
                unsafe {
                    let ctx = &mut *(lparam as *mut ApplyCtx);
                    let mut win_pid: u32 = 0;
                    GetWindowThreadProcessId(hwnd, &mut win_pid);
                    if win_pid == ctx.pid
                        && IsWindowVisible(hwnd) != 0
                        && GetWindow(hwnd, GW_OWNER) == 0
                    {
                        let mut buf = [0u16; 256];
                        let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
                        if len > 0 && buf[..len as usize] == ctx.expected_title[..] {
                            if ctx.small != 0 {
                                SendMessageW(hwnd, WM_SETICON, ICON_SMALL, ctx.small);
                            }
                            if ctx.big != 0 {
                                SendMessageW(hwnd, WM_SETICON, ICON_BIG, ctx.big);
                            }
                            ctx.applied += 1;
                        }
                    }
                    1
                }
            }

            let expected_title: Vec<u16> = std::ffi::OsStr::new(title).encode_wide().collect();
            // SAFETY: `ctx` stays alive on this stack frame for the entire synchronous `EnumWindows`
            // traversal, and `self.small`/`self.big` remain valid `HICON` handles while `&self` lives.
            unsafe {
                let mut ctx = ApplyCtx {
                    pid: GetCurrentProcessId(),
                    small: self.small,
                    big: self.big,
                    expected_title,
                    applied: 0,
                };
                EnumWindows(enum_proc, (&mut ctx as *mut ApplyCtx) as isize);
                ctx.applied > 0
            }
        }
    }

    pub fn apply_window_transparency_titled(
        title: &str,
        enabled: bool,
        opacity_pct: u8,
        clear_bg: bool,
    ) -> bool {
        use std::os::windows::ffi::OsStrExt;
        const GWL_EXSTYLE_IDX: i32 = -20;
        const WS_EX_LAYERED_BIT: i32 = 0x0008_0000;
        const LWA_COLORKEY: u32 = 0x0000_0001;
        const LWA_ALPHA: u32 = 0x0000_0002;

        struct LayerCtx {
            pid: u32,
            expected_title: Vec<u16>,
            active: bool,
            fallback_colorkey: bool,
            applied: usize,
        }

        unsafe extern "system" fn enum_proc(hwnd: Hwnd, lparam: isize) -> Bool {
            // SAFETY: `EnumWindows` invokes `enum_proc` synchronously with `lparam` pointing to the
            // live stack `LayerCtx`; `buf` has 256 UTF-16 code units for `GetWindowTextW`, any GDI
            // region created for `DwmEnableBlurBehindWindow` is deleted immediately before return,
            // and window updates only target visible top-level HWNDs owned by this process.
            unsafe {
                let ctx = &mut *(lparam as *mut LayerCtx);
                let mut win_pid: u32 = 0;
                GetWindowThreadProcessId(hwnd, &mut win_pid);
                if win_pid == ctx.pid && IsWindowVisible(hwnd) != 0 {
                    let mut buf = [0u16; 256];
                    let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
                    if len > 0 && buf[..len as usize] == ctx.expected_title[..] {
                        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE_IDX);
                        if ctx.active {
                            if (ex & WS_EX_LAYERED_BIT) != 0 {
                                SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
                                SetWindowLongW(hwnd, GWL_EXSTYLE_IDX, ex & !WS_EX_LAYERED_BIT);
                            }
                            let region = CreateRectRgn(0, 0, -1, -1);
                            let bb = DwmBlurBehind {
                                dw_flags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
                                f_enable: 1,
                                h_rgn_blur: region,
                                f_transition_on_maximized: 0,
                            };
                            let hr = DwmEnableBlurBehindWindow(hwnd, &bb);
                            if region != 0 {
                                DeleteObject(region);
                            }
                            if hr < 0 && ctx.fallback_colorkey {
                                SetWindowLongW(hwnd, GWL_EXSTYLE_IDX, ex | WS_EX_LAYERED_BIT);
                                let [r, g, b] = super::POPOUT_COLORKEY_RGB;
                                let cr_key = (r as u32) | ((g as u32) << 8) | ((b as u32) << 16);
                                SetLayeredWindowAttributes(hwnd, cr_key, 255, LWA_COLORKEY);
                            }
                        } else {
                            let bb = DwmBlurBehind {
                                dw_flags: DWM_BB_ENABLE,
                                f_enable: 0,
                                h_rgn_blur: 0,
                                f_transition_on_maximized: 0,
                            };
                            let _ = DwmEnableBlurBehindWindow(hwnd, &bb);
                            if (ex & WS_EX_LAYERED_BIT) != 0 {
                                SetLayeredWindowAttributes(hwnd, 0, 255, LWA_ALPHA);
                                SetWindowLongW(hwnd, GWL_EXSTYLE_IDX, ex & !WS_EX_LAYERED_BIT);
                            }
                        }
                        ctx.applied += 1;
                    }
                }
                1
            }
        }

        let clamped_pct = opacity_pct.min(100);
        let active = enabled && (clamped_pct < 100 || clear_bg);
        let expected_title: Vec<u16> = std::ffi::OsStr::new(title).encode_wide().collect();
        // SAFETY: `ctx` lives on the current stack frame for the entire synchronous `EnumWindows` call.
        unsafe {
            let mut ctx = LayerCtx {
                pid: GetCurrentProcessId(),
                expected_title,
                active,
                fallback_colorkey: enabled && (clear_bg || clamped_pct == 0),
                applied: 0,
            };
            EnumWindows(enum_proc, (&mut ctx as *mut LayerCtx) as isize);
            ctx.applied > 0
        }
    }

    pub fn apply_window_click_through_titled(title: &str, enabled: bool) -> bool {
        use std::os::windows::ffi::OsStrExt;
        const GWL_EXSTYLE_IDX: i32 = -20;
        const WS_EX_TRANSPARENT_BIT: i32 = 0x0000_0020;
        const WS_EX_LAYERED_BIT: i32 = 0x0008_0000;
        const SWP_NOSIZE: u32 = 0x0001;
        const SWP_NOMOVE: u32 = 0x0002;
        const SWP_NOZORDER: u32 = 0x0004;
        const SWP_NOACTIVATE: u32 = 0x0010;
        const SWP_FRAMECHANGED: u32 = 0x0020;

        struct ClickCtx {
            pid: u32,
            expected_title: Vec<u16>,
            enabled: bool,
            applied: usize,
        }

        unsafe extern "system" fn enum_proc(hwnd: Hwnd, lparam: isize) -> Bool {
            // SAFETY: `EnumWindows` calls `enum_proc` synchronously with stack-owned `ClickCtx`.
            unsafe {
                let ctx = &mut *(lparam as *mut ClickCtx);
                let mut win_pid: u32 = 0;
                GetWindowThreadProcessId(hwnd, &mut win_pid);
                if win_pid == ctx.pid && IsWindowVisible(hwnd) != 0 {
                    let mut buf = [0u16; 256];
                    let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
                    if len > 0 && buf[..len as usize] == ctx.expected_title[..] {
                        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE_IDX);
                        let next_ex = if ctx.enabled {
                            ex | WS_EX_LAYERED_BIT | WS_EX_TRANSPARENT_BIT
                        } else {
                            ex & !WS_EX_TRANSPARENT_BIT
                        };
                        if next_ex != ex {
                            SetWindowLongW(hwnd, GWL_EXSTYLE_IDX, next_ex);
                            SetWindowPos(
                                hwnd,
                                0,
                                0,
                                0,
                                0,
                                0,
                                SWP_NOMOVE
                                    | SWP_NOSIZE
                                    | SWP_NOZORDER
                                    | SWP_NOACTIVATE
                                    | SWP_FRAMECHANGED,
                            );
                        }
                        ctx.applied += 1;
                    }
                }
                1
            }
        }

        let expected_title: Vec<u16> = std::ffi::OsStr::new(title).encode_wide().collect();
        // SAFETY: `ctx` lives on the stack for the duration of synchronous `EnumWindows`.
        unsafe {
            let mut ctx = ClickCtx {
                pid: GetCurrentProcessId(),
                expected_title,
                enabled,
                applied: 0,
            };
            EnumWindows(enum_proc, (&mut ctx as *mut ClickCtx) as isize);
            ctx.applied > 0
        }
    }

    pub fn is_global_ctrl_shift_l_down() -> bool {
        const VK_SHIFT: i32 = 0x10;
        const VK_CONTROL: i32 = 0x11;
        const VK_L: i32 = 0x4C;
        // SAFETY: `GetAsyncKeyState` is a pure read-only Win32 query with no pointers.
        unsafe {
            (GetAsyncKeyState(VK_CONTROL) as u16 & 0x8000) != 0
                && (GetAsyncKeyState(VK_SHIFT) as u16 & 0x8000) != 0
                && (GetAsyncKeyState(VK_L) as u16 & 0x8000) != 0
        }
    }

    pub fn detach_window_owner_titled(title: &str) -> bool {
        use std::os::windows::ffi::OsStrExt;
        const GWLP_HWNDPARENT: i32 = -8;
        const GWL_EXSTYLE_IDX: i32 = -20;
        const WS_EX_TOOLWINDOW_BIT: i32 = 0x0000_0080;
        const WS_EX_APPWINDOW_BIT: i32 = 0x0004_0000;
        const SWP_NOSIZE: u32 = 0x0001;
        const SWP_NOMOVE: u32 = 0x0002;
        const SWP_NOZORDER: u32 = 0x0004;
        const SWP_NOACTIVATE: u32 = 0x0010;
        const SWP_FRAMECHANGED: u32 = 0x0020;

        struct DetachCtx {
            pid: u32,
            expected_title: Vec<u16>,
            applied: usize,
        }

        unsafe extern "system" fn enum_proc(hwnd: Hwnd, lparam: isize) -> Bool {
            // SAFETY: `EnumWindows` invokes `enum_proc` synchronously while `lparam` points to the
            // live stack `DetachCtx`; `buf` has 256 UTF-16 code units for `GetWindowTextW`, and
            // owner/style updates only touch visible top-level HWNDs belonging to this process.
            unsafe {
                let ctx = &mut *(lparam as *mut DetachCtx);
                let mut win_pid: u32 = 0;
                GetWindowThreadProcessId(hwnd, &mut win_pid);
                if win_pid == ctx.pid && IsWindowVisible(hwnd) != 0 {
                    let mut buf = [0u16; 256];
                    let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
                    if len > 0 && buf[..len as usize] == ctx.expected_title[..] {
                        SetWindowLongPtrW(hwnd, GWLP_HWNDPARENT, 0);
                        let ex = GetWindowLongW(hwnd, GWL_EXSTYLE_IDX);
                        let next_ex = (ex | WS_EX_APPWINDOW_BIT) & !WS_EX_TOOLWINDOW_BIT;
                        if next_ex != ex {
                            SetWindowLongW(hwnd, GWL_EXSTYLE_IDX, next_ex);
                        }
                        SetWindowPos(
                            hwnd,
                            0,
                            0,
                            0,
                            0,
                            0,
                            SWP_NOMOVE
                                | SWP_NOSIZE
                                | SWP_NOZORDER
                                | SWP_NOACTIVATE
                                | SWP_FRAMECHANGED,
                        );
                        ctx.applied += 1;
                    }
                }
                1
            }
        }

        let expected_title: Vec<u16> = std::ffi::OsStr::new(title).encode_wide().collect();
        // SAFETY: `ctx` lives on the current stack frame for the entire synchronous `EnumWindows` call.
        unsafe {
            let mut ctx = DetachCtx {
                pid: GetCurrentProcessId(),
                expected_title,
                applied: 0,
            };
            EnumWindows(enum_proc, (&mut ctx as *mut DetachCtx) as isize);
            ctx.applied > 0
        }
    }

    pub fn apply_window_topmost_titled(title: &str, topmost: bool) -> bool {
        use std::os::windows::ffi::OsStrExt;
        const GWL_EXSTYLE_IDX: i32 = -20;
        const WS_EX_TOPMOST_BIT: i32 = 0x0000_0008;
        const HWND_TOPMOST: Hwnd = -1;
        const HWND_NOTOPMOST: Hwnd = -2;
        const SWP_NOSIZE: u32 = 0x0001;
        const SWP_NOMOVE: u32 = 0x0002;
        const SWP_NOACTIVATE: u32 = 0x0010;

        struct TopmostCtx {
            pid: u32,
            expected_title: Vec<u16>,
            topmost: bool,
            matched: usize,
        }

        unsafe extern "system" fn enum_proc(hwnd: Hwnd, lparam: isize) -> Bool {
            // SAFETY: `EnumWindows` invokes `enum_proc` synchronously while `lparam` points to the
            // live stack `TopmostCtx`; `buf` holds 256 UTF-16 code units for `GetWindowTextW`, and
            // `SetWindowPos` only adjusts z-order on visible top-level HWNDs owned by this process.
            unsafe {
                let ctx = &mut *(lparam as *mut TopmostCtx);
                let mut win_pid: u32 = 0;
                GetWindowThreadProcessId(hwnd, &mut win_pid);
                if win_pid == ctx.pid && IsWindowVisible(hwnd) != 0 {
                    let mut buf = [0u16; 256];
                    let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
                    if len > 0 && buf[..len as usize] == ctx.expected_title[..] {
                        let is_topmost =
                            (GetWindowLongW(hwnd, GWL_EXSTYLE_IDX) & WS_EX_TOPMOST_BIT) != 0;
                        if is_topmost != ctx.topmost {
                            SetWindowPos(
                                hwnd,
                                if ctx.topmost {
                                    HWND_TOPMOST
                                } else {
                                    HWND_NOTOPMOST
                                },
                                0,
                                0,
                                0,
                                0,
                                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                            );
                        }
                        ctx.matched += 1;
                    }
                }
                1
            }
        }

        let expected_title: Vec<u16> = std::ffi::OsStr::new(title).encode_wide().collect();
        // SAFETY: `ctx` lives on the current stack frame for the entire synchronous `EnumWindows` call.
        unsafe {
            let mut ctx = TopmostCtx {
                pid: GetCurrentProcessId(),
                expected_title,
                topmost,
                matched: 0,
            };
            EnumWindows(enum_proc, (&mut ctx as *mut TopmostCtx) as isize);
            ctx.matched > 0
        }
    }

    pub fn focus_existing_window_titled(title: &str) -> bool {
        use std::os::windows::ffi::OsStrExt;
        const SW_RESTORE: i32 = 9;

        struct FocusCtx {
            my_pid: u32,
            expected_title: Vec<u16>,
            focused: usize,
        }

        unsafe extern "system" fn enum_proc(hwnd: Hwnd, lparam: isize) -> Bool {
            // SAFETY: `EnumWindows` invokes `enum_proc` synchronously while `lparam` points to the
            // live stack `FocusCtx`; `buf` has 256 UTF-16 code units for `GetWindowTextW`.
            unsafe {
                let ctx = &mut *(lparam as *mut FocusCtx);
                let mut win_pid: u32 = 0;
                GetWindowThreadProcessId(hwnd, &mut win_pid);
                if win_pid != 0 && win_pid != ctx.my_pid && IsWindowVisible(hwnd) != 0 {
                    let mut buf = [0u16; 256];
                    let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
                    if len > 0 && buf[..len as usize] == ctx.expected_title[..] {
                        if IsIconic(hwnd) != 0 {
                            let _ = ShowWindow(hwnd, SW_RESTORE);
                        }
                        let _ = SetForegroundWindow(hwnd);
                        ctx.focused += 1;
                        return 0;
                    }
                }
                1
            }
        }

        let expected_title: Vec<u16> = std::ffi::OsStr::new(title).encode_wide().collect();
        // SAFETY: `ctx` lives on the current stack frame for the entire synchronous `EnumWindows` call.
        unsafe {
            let mut ctx = FocusCtx {
                my_pid: GetCurrentProcessId(),
                expected_title,
                focused: 0,
            };
            EnumWindows(enum_proc, (&mut ctx as *mut FocusCtx) as isize);
            ctx.focused > 0
        }
    }

    impl Drop for OwnedIconPair {
        fn drop(&mut self) {
            // SAFETY: Non-zero `small`/`big` handles were created by `LoadImageW(..., LR_LOADFROMFILE)`
            // and are destroyed exactly once when `OwnedIconPair` drops.
            unsafe {
                if self.small != 0 {
                    let _ = DestroyIcon(self.small);
                }
                if self.big != 0 {
                    let _ = DestroyIcon(self.big);
                }
            }
        }
    }

    struct ThreadDpiGuard {
        prev: DpiContext,
    }

    impl ThreadDpiGuard {
        fn enter() -> Self {
            // SAFETY: `DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2` is a documented pseudo-handle
            // constant; `SetThreadDpiAwarenessContext` returns the prior context to restore in `Drop`.
            let prev =
                unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
            Self { prev }
        }
    }

    impl Drop for ThreadDpiGuard {
        fn drop(&mut self) {
            if self.prev != 0 {
                // SAFETY: `self.prev` was returned by `SetThreadDpiAwarenessContext` on this thread.
                unsafe {
                    let _ = SetThreadDpiAwarenessContext(self.prev);
                }
            }
        }
    }

    fn top_down_bmi(width: i32, height: i32) -> BitmapInfo {
        BitmapInfo {
            bmi_header: BitmapInfoHeader {
                bi_size: std::mem::size_of::<BitmapInfoHeader>() as u32,
                bi_width: width,
                bi_height: -height,
                bi_planes: 1,
                bi_bit_count: 32,
                bi_compression: BI_RGB,
                bi_size_image: 0,
                bi_x_pels_per_meter: 0,
                bi_y_pels_per_meter: 0,
                bi_clr_used: 0,
                bi_clr_important: 0,
            },
            bmi_colors: [0],
        }
    }

    pub fn trim_process_working_set() {
        // SAFETY: `GetCurrentProcess()` returns the current-process pseudo-handle and
        // `(usize::MAX, usize::MAX)` is the documented sentinel telling Windows to trim working set.
        unsafe {
            let _ = SetProcessWorkingSetSizeEx(GetCurrentProcess(), usize::MAX, usize::MAX, 0);
        }
    }

    /// True when the foreground window belongs to another process, passes shell/overlay filtering,
    /// and its window rectangle covers the full monitor rectangle — a fullscreen-exclusive or
    /// borderless game. A minimized window reports a placeholder rect far off-screen and never matches.
    pub fn foreground_fullscreen_other_process() -> bool {
        const MONITOR_DEFAULTTONULL: u32 = 0;
        // SAFETY: all Win32 calls take plain handles/pointers into locally owned stack records
        // (`cloaked`, `pid`, `info`, `rect`, `cls_buf`); `MonitorInfo` has `size` initialized
        // before `GetMonitorInfoW` and `cls_buf` matches the UTF-16 capacity passed to `GetClassNameW`.
        unsafe {
            let fg = GetForegroundWindow();
            if fg == 0 || IsWindowVisible(fg) == 0 || IsIconic(fg) != 0 {
                return false;
            }
            let ex_style = GetWindowLongW(fg, GWL_EXSTYLE) as u32;
            if !super::is_fullscreen_game_window_candidate(ex_style, "", "") {
                return false;
            }
            let mut cloaked: u32 = 0;
            if DwmGetWindowAttribute(
                fg,
                DWMWA_CLOAKED,
                (&mut cloaked as *mut u32).cast::<c_void>(),
                std::mem::size_of::<u32>() as u32,
            ) == 0
                && cloaked != 0
            {
                return false;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(fg, &mut pid);
            if pid == 0 || pid == std::process::id() {
                return false;
            }
            let monitor = MonitorFromWindow(fg, MONITOR_DEFAULTTONULL);
            if monitor == 0 {
                return false;
            }
            let mut info: MonitorInfo = std::mem::zeroed();
            info.size = std::mem::size_of::<MonitorInfo>() as u32;
            if GetMonitorInfoW(monitor, &mut info) == 0 {
                return false;
            }
            let mut rect = WinRect {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if GetWindowRect(fg, &mut rect) == 0 {
                return false;
            }
            let covers_monitor = rect.left == info.monitor.left
                && rect.top == info.monitor.top
                && rect.right == info.monitor.right
                && rect.bottom == info.monitor.bottom;
            if !covers_monitor {
                return false;
            }
            let mut cls_buf = [0u16; 128];
            let clen = GetClassNameW(fg, cls_buf.as_mut_ptr(), cls_buf.len() as i32);
            let class_name = if clen > 0 && (clen as usize) <= cls_buf.len() {
                String::from_utf16_lossy(&cls_buf[..clen as usize])
            } else {
                String::new()
            };
            let exe_name = query_process_exe_basename(pid);
            super::is_fullscreen_game_window_candidate(ex_style, &class_name, &exe_name)
        }
    }

    pub fn begin_1ms_timer_period() -> bool {
        // SAFETY: `timeBeginPeriod(1)` takes a plain integer millisecond resolution with no pointers;
        // matched with `end_1ms_timer_period` via `WinMultimediaTimerGuard`.
        unsafe { timeBeginPeriod(1) == TIMERR_NOERROR }
    }

    pub fn end_1ms_timer_period() {
        // SAFETY: Paired with a successful `begin_1ms_timer_period()` call for the same 1 ms period.
        unsafe {
            let _ = timeEndPeriod(1);
        }
    }

    /// Disables Windows EcoQoS power throttling on `h_proc`.
    ///
    /// # Safety
    /// `h_proc` must be a valid Windows process handle (or `GetCurrentProcess()` pseudo-handle)
    /// granted `PROCESS_SET_INFORMATION`.
    unsafe fn disable_eco_qos_for_handle(h_proc: isize) -> bool {
        let state = ProcessPowerThrottlingState {
            version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            control_mask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED
                | PROCESS_POWER_THROTTLING_IGNORE_TIMER_RESOLUTION,
            state_mask: 0,
        };
        // SAFETY: Caller guarantees `h_proc` is a valid process handle; `state` is a valid
        // `#[repr(C)]` `PROCESS_POWER_THROTTLING_STATE` with matching byte size.
        let ok = unsafe {
            SetProcessInformation(
                h_proc,
                PROCESS_INFORMATION_CLASS_POWER_THROTTLING,
                (&state as *const ProcessPowerThrottlingState).cast::<c_void>(),
                std::mem::size_of::<ProcessPowerThrottlingState>() as u32,
            ) != 0
        };
        if ok {
            return true;
        }
        // Fallback for older Windows 10 builds that only recognize EXECUTION_SPEED
        let fallback = ProcessPowerThrottlingState {
            version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            control_mask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            state_mask: 0,
        };
        // SAFETY: Same invariants as above for the fallback `ProcessPowerThrottlingState` struct.
        unsafe {
            SetProcessInformation(
                h_proc,
                PROCESS_INFORMATION_CLASS_POWER_THROTTLING,
                (&fallback as *const ProcessPowerThrottlingState).cast::<c_void>(),
                std::mem::size_of::<ProcessPowerThrottlingState>() as u32,
            ) != 0
        }
    }

    pub fn disable_current_process_eco_qos() -> bool {
        // SAFETY: `GetCurrentProcess()` returns the always-valid current-process pseudo-handle
        // with full `PROCESS_SET_INFORMATION` access to itself.
        unsafe { disable_eco_qos_for_handle(GetCurrentProcess()) }
    }

    pub fn optimize_media_child_processes(pids: &[u32]) -> usize {
        let mut updated = 0usize;
        for &pid in pids {
            if pid == 0 {
                continue;
            }
            // SAFETY: `OpenProcess` returns 0 on failure or an owned process handle with
            // `PROCESS_SET_INFORMATION`, wrapped immediately in `OwnedKernelHandle` for RAII close.
            let Some(handle) = (unsafe {
                studio_core::win32_util::OwnedKernelHandle::from_raw(OpenProcess(
                    PROCESS_SET_INFORMATION,
                    0,
                    pid,
                )
                    as *mut c_void)
            }) else {
                continue;
            };
            let h = handle.as_raw() as isize;
            // SAFETY: `h` is a live process handle opened with `PROCESS_SET_INFORMATION` above.
            if unsafe { disable_eco_qos_for_handle(h) } {
                updated += 1;
            }
        }
        updated
    }

    pub fn set_current_thread_below_normal() {
        // SAFETY: `GetCurrentThread()` returns the current-thread pseudo-handle and
        // `THREAD_PRIORITY_BELOW_NORMAL` is a documented Win32 thread priority constant.
        unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
        }
    }

    pub struct Win32DesktopWindow {
        pub hwnd: u64,
        pub pid: u32,
        pub title: String,
        pub exe_name: String,
        pub class_name: String,
        pub width: i32,
        pub height: i32,
    }

    impl Win32DesktopWindow {
        pub fn capture_payload(&self) -> serde_json::Value {
            serde_json::json!({
                "hwnd": self.hwnd.to_string(),
                "titleName": self.title,
                "executeName": self.exe_name,
                "className": self.class_name,
                "pid": self.pid,
                "processId": self.pid,
                "windowSize": { "x": self.width, "y": self.height },
            })
        }
    }

    pub fn window_owner(hwnd: u64) -> u32 {
        let mut pid = 0;
        // SAFETY: stale HWNDs fail without dereferencing them; pid is writable.
        unsafe { GetWindowThreadProcessId(hwnd as Hwnd, &mut pid) };
        pid
    }

    pub fn cursor_screen_position() -> Option<(i32, i32)> {
        let _dpi_guard = ThreadDpiGuard::enter();
        let mut cursor = CursorInfo {
            size: std::mem::size_of::<CursorInfo>() as u32,
            ..Default::default()
        };
        // SAFETY: GetCursorInfo writes a plain Win32 record owned by this stack frame.
        unsafe {
            (GetCursorInfo(&mut cursor) != 0).then_some((cursor.position.x, cursor.position.y))
        }
    }

    pub fn window_client_screen_bounds(hwnd: u64) -> Option<(i32, i32, i32, i32)> {
        let _dpi_guard = ThreadDpiGuard::enter();
        let hwnd = hwnd as Hwnd;
        // SAFETY: the handle is checked before querying its client rectangle and screen origin.
        unsafe {
            if hwnd == 0 || IsWindow(hwnd) == 0 || IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0
            {
                return None;
            }
            let mut rect = WinRect::default();
            if GetClientRect(hwnd, &mut rect) == 0 {
                return None;
            }
            let mut origin = WinPoint { x: 0, y: 0 };
            if ClientToScreen(hwnd, &mut origin) == 0 {
                return None;
            }
            let width = rect.right - rect.left;
            let height = rect.bottom - rect.top;
            (width > 0 && height > 0).then_some((origin.x, origin.y, width, height))
        }
    }

    fn query_process_exe_basename(pid: u32) -> String {
        if pid == 0 {
            return String::new();
        }
        // SAFETY: `OpenProcess` returns 0 on failure or a valid handle with
        // `PROCESS_QUERY_LIMITED_INFORMATION`, transferred directly to `OwnedKernelHandle`.
        let Some(handle) = (unsafe {
            studio_core::win32_util::OwnedKernelHandle::from_raw(OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION,
                0,
                pid,
            ) as *mut c_void)
        }) else {
            return String::new();
        };
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        // SAFETY: `handle` is live with `PROCESS_QUERY_LIMITED_INFORMATION` and `buf` has writable
        // capacity `len` UTF-16 code units; on success Windows writes at most `buf.len()` units.
        let ok = unsafe {
            QueryFullProcessImageNameW(handle.as_raw() as isize, 0, buf.as_mut_ptr(), &mut len)
        };
        if ok == 0 || len == 0 || (len as usize) > buf.len() {
            return String::new();
        }
        let full = String::from_utf16_lossy(&buf[..len as usize]);
        full.rsplit(['\\', '/'])
            .next()
            .unwrap_or("")
            .trim()
            .to_string()
    }

    pub fn enumerate_live_desktop_windows() -> Vec<Win32DesktopWindow> {
        struct EnumCtx {
            self_pid: u32,
            out: Vec<Win32DesktopWindow>,
        }

        unsafe extern "system" fn enum_proc(hwnd: Hwnd, lparam: isize) -> Bool {
            // SAFETY: `EnumWindows` calls `enum_proc` synchronously on the caller's thread with
            // `lparam` pointing to the live stack `EnumCtx`. All output buffers (`cloaked`,
            // `title_buf`, `cls_buf`, `rc`) are properly sized and aligned for their Win32 calls.
            unsafe {
                let ctx = &mut *(lparam as *mut EnumCtx);
                if IsWindowVisible(hwnd) == 0 {
                    return 1;
                }
                let ex_style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                if (ex_style & WS_EX_TOOLWINDOW) != 0 {
                    return 1;
                }
                let mut cloaked: u32 = 0;
                let hr = DwmGetWindowAttribute(
                    hwnd,
                    DWMWA_CLOAKED,
                    (&mut cloaked as *mut u32).cast::<c_void>(),
                    std::mem::size_of::<u32>() as u32,
                );
                if hr == 0 && cloaked != 0 && IsIconic(hwnd) == 0 {
                    return 1;
                }

                let mut pid: u32 = 0;
                GetWindowThreadProcessId(hwnd, &mut pid);
                if pid == 0 || pid == ctx.self_pid {
                    return 1;
                }

                let mut title_buf = [0u16; 256];
                let tlen = GetWindowTextW(hwnd, title_buf.as_mut_ptr(), title_buf.len() as i32);
                if tlen <= 0 {
                    return 1;
                }
                let title = String::from_utf16_lossy(&title_buf[..tlen as usize])
                    .trim()
                    .to_string();
                if title.is_empty()
                    || title.eq_ignore_ascii_case("Program Manager")
                    || title.eq_ignore_ascii_case("Windows Input Experience")
                    || title.eq_ignore_ascii_case("Microsoft Text Input Application")
                    || title.eq_ignore_ascii_case("Default IME")
                {
                    return 1;
                }

                let mut cls_buf = [0u16; 128];
                let clen = GetClassNameW(hwnd, cls_buf.as_mut_ptr(), cls_buf.len() as i32);
                let class_name = if clen > 0 {
                    String::from_utf16_lossy(&cls_buf[..clen as usize])
                        .trim()
                        .to_string()
                } else {
                    String::new()
                };
                if class_name == "Progman"
                    || class_name == "WorkerW"
                    || class_name == "Shell_TrayWnd"
                    || class_name == "Shell_SecondaryTrayWnd"
                    || class_name == "Windows.UI.Core.CoreWindow"
                {
                    return 1;
                }

                let mut rc = WinRect::default();
                let mut w = 1280;
                let mut h = 720;
                if GetWindowRect(hwnd, &mut rc) != 0 {
                    let rw = rc.right - rc.left;
                    let rh = rc.bottom - rc.top;
                    if rw >= 64 && rh >= 64 {
                        w = rw;
                        h = rh;
                    }
                }
                let exe_name = query_process_exe_basename(pid);
                ctx.out.push(Win32DesktopWindow {
                    hwnd: hwnd as u64,
                    pid,
                    title,
                    exe_name,
                    class_name,
                    width: w,
                    height: h,
                });
                1
            }
        }

        // SAFETY: `GetCurrentProcessId` is a pure Win32 process-ID query with no preconditions.
        let self_pid = unsafe { GetCurrentProcessId() };
        let mut ctx = EnumCtx {
            self_pid,
            out: Vec::new(),
        };
        // SAFETY: `ctx` remains alive on this stack frame for the entire synchronous `EnumWindows`
        // callback sequence.
        unsafe {
            let _ = EnumWindows(enum_proc, (&mut ctx as *mut EnumCtx) as isize);
        }
        ctx.out
    }

    /// Reusable Win32 compatible DC + top-down 32-bit DIB section.
    /// Avoids kernel CreateCompatibleDC/CreateDIBSection/DeleteObject churn on every preview frame.
    pub struct GdiScratchDib {
        mem_dc: Hdc,
        dib: Hbitmap,
        old_obj: HgdioBJ,
        bits: *mut u8,
        width: u32,
        height: u32,
        /// Identifies the scaled window frame currently held in `bits`
        /// (0 = unknown/other content). Lets a throttled PrintWindow reuse
        /// the previous scaled frame instead of re-rendering the target app.
        /// Cleared whenever the DIB is released/resized or overwritten.
        content_tag: u64,
        /// One retired DIB of another size (was 3; each can be a
        /// full-canvas surface, so the pool pinned real RAM). Many overlays at different
        /// sizes (and resize-drag) used to destroy/recreate the DIB on
        /// every source every frame; pooling by exact size ends that churn.
        pooled: Vec<GdiScratchDib>,
    }

    /// Per-window capture state kept across preview frames.
    ///
    /// When the studio window overlaps the captured window (the normal case
    /// on a single monitor), the desktop blit cannot be used and every frame
    /// used to pay for a full-resolution `PrintWindow(PW_RENDERFULLCONTENT)`
    /// plus a Z-order occlusion walk. PrintWindow forces the target app to
    /// repaint synchronously, so at preview rate it stutters both apps.
    /// Occlusion is therefore cached for 250ms and PrintWindow is throttled
    /// to 10 FPS, reusing the last scaled frame in between.
    #[derive(Default)]
    pub struct WindowCaptureCache {
        entries: Vec<WindowCaptureEntry>,
    }

    struct WindowCaptureEntry {
        hwnd: u64,
        occlusion: Option<(Instant, bool)>,
        last_print_at: Option<Instant>,
        /// Last scaled BGRA frame for THIS window (bounded, see
        /// `store_reusable_frame`). The shared scratch DIB only holds one
        /// window's frame, so with several occluded overlays the old
        /// tag-only reuse always missed and PrintWindow ran every frame.
        reusable_frame: Vec<u8>,
        reusable_tag: u64,
        /// Sampled hash of the last printed scaled frame + how many
        /// prints in a row were identical. A static occluded window
        /// backs PrintWindow off from 200ms to 500ms instead of forcing
        /// the target app to repaint 5x/s forever.
        last_frame_hash: u64,
        static_streak: u32,
    }

    impl WindowCaptureCache {
        fn entry_mut(&mut self, hwnd: u64) -> &mut WindowCaptureEntry {
            if let Some(pos) = self.entries.iter().position(|e| e.hwnd == hwnd) {
                return &mut self.entries[pos];
            }
            if self.entries.len() >= 4 {
                let oldest = self
                    .entries
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, e)| e.occlusion.map(|(at, _)| at))
                    .map(|(i, _)| i)
                    .unwrap_or(0);
                self.entries.remove(oldest);
            }
            self.entries.push(WindowCaptureEntry {
                hwnd,
                occlusion: None,
                last_print_at: None,
                reusable_frame: Vec::new(),
                reusable_tag: 0,
                last_frame_hash: 0,
                static_streak: 0,
            });
            self.entries.last_mut().expect("entry just pushed")
        }
    }

    impl WindowCaptureCache {
        fn store_reusable_frame(&mut self, hwnd: u64, tag: u64, bgra: &[u8]) {
            // Bound memory: at most 4 entries x 2 MiB of scaled preview.
            if bgra.len() > 2 * 1024 * 1024 {
                return;
            }
            let entry = self.entry_mut(hwnd);
            entry.reusable_frame.clear();
            entry.reusable_frame.extend_from_slice(bgra);
            entry.reusable_tag = tag;
        }
    }

    fn window_frame_tag(hwnd: u64, dst: (u32, u32), crop_rect: (i32, i32, i32, i32)) -> u64 {
        let mut tag = hwnd ^ 0x9e37_79b9_7f4a_7c15;
        for value in [
            u64::from(dst.0),
            u64::from(dst.1),
            crop_rect.0 as i64 as u64,
            crop_rect.1 as i64 as u64,
            crop_rect.2 as i64 as u64,
            crop_rect.3 as i64 as u64,
        ] {
            tag = (tag ^ value).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            tag ^= tag >> 27;
        }
        // 0 is reserved for "no reusable frame".
        tag | 1
    }

    fn has_non_black_pixel(bgra: &[u8]) -> bool {
        // Sampled scan: this ran over the whole scaled frame on every
        // capture. A real frame has non-black pixels everywhere; an
        // all-black flip-model buffer is uniformly zero, so striding
        // cannot miss the distinction that matters.
        let pixels = bgra.len() / 4;
        if pixels == 0 {
            return false;
        }
        let step = (pixels / 4096).max(1);
        let mut i = 0;
        while i < pixels {
            let px = &bgra[i * 4..i * 4 + 3];
            if px[0] | px[1] | px[2] != 0 {
                return true;
            }
            i += step;
        }
        // Always check the tail pixel the stride may have skipped.
        let px = &bgra[(pixels - 1) * 4..(pixels - 1) * 4 + 3];
        px[0] | px[1] | px[2] != 0
    }

    /// Cheap sampled hash of a scaled BGRA frame for static detection.
    fn sampled_frame_hash(bgra: &[u8]) -> u64 {
        let pixels = bgra.len() / 4;
        let step = (pixels / 1024).max(1);
        let mut hash = 0xcbf2_9ce4_8422_2325u64 ^ (bgra.len() as u64);
        let mut i = 0;
        while i < pixels {
            let px = u32::from_le_bytes([
                bgra[i * 4],
                bgra[i * 4 + 1],
                bgra[i * 4 + 2],
                bgra[i * 4 + 3],
            ]);
            hash ^= u64::from(px);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            i += step;
        }
        hash | 1
    }

    #[test]
    fn non_black_scan_ignores_alpha_and_covers_the_tail() {
        assert!(!has_non_black_pixel(&[]));
        assert!(!has_non_black_pixel(&[0, 0, 0, 255, 0, 0, 0, 0]));
        assert!(has_non_black_pixel(&[0, 0, 0, 255, 1, 0, 0, 0]));
        // Content only in the sub-8-byte tail.
        let tail: Vec<u8> = [0; 8].into_iter().chain([0, 0, 7, 0]).collect();
        assert!(has_non_black_pixel(&tail));
        assert_ne!(window_frame_tag(42, (960, 540), (0, 0, 1920, 1080)), 0);
        assert_ne!(
            window_frame_tag(42, (960, 540), (0, 0, 1920, 1080)),
            window_frame_tag(43, (960, 540), (0, 0, 1920, 1080))
        );
        assert_ne!(
            window_frame_tag(42, (960, 540), (0, 0, 1920, 1080)),
            window_frame_tag(42, (960, 540), (10, 0, 1900, 1080))
        );
        let mut cache = WindowCaptureCache::default();
        for hwnd in 0..16u64 {
            cache.entry_mut(hwnd).occlusion = Some((Instant::now(), true));
        }
        assert!(cache.entries.len() <= 4);
    }

    // SAFETY: GdiScratchDib is only accessed while holding PreviewImageCache's Mutex, and Win32 GDI
    // memory DCs / DIB sections are process-owned handles safe to use across threads under mutual exclusion.
    unsafe impl Send for GdiScratchDib {}

    impl Default for GdiScratchDib {
        fn default() -> Self {
            Self {
                mem_dc: 0,
                dib: 0,
                old_obj: 0,
                bits: ptr::null_mut(),
                width: 0,
                height: 0,
                content_tag: 0,
                pooled: Vec::new(),
            }
        }
    }

    impl GdiScratchDib {
        pub fn release(&mut self) {
            for mut pooled in self.pooled.drain(..) {
                pooled.release_current();
            }
            self.release_current();
        }

        fn release_current(&mut self) {
            // SAFETY: Non-zero handles were allocated by `CreateCompatibleDC`/`CreateDIBSection`
            // in `ensure()`. We restore `old_obj` before deleting `dib` and `mem_dc`, then zero
            // every handle so `release()` is idempotent across repeated calls and `Drop`.
            unsafe {
                if self.mem_dc != 0 {
                    if self.old_obj != 0 {
                        SelectObject(self.mem_dc, self.old_obj);
                        self.old_obj = 0;
                    }
                    if self.dib != 0 {
                        DeleteObject(self.dib);
                        self.dib = 0;
                    }
                    DeleteDC(self.mem_dc);
                    self.mem_dc = 0;
                } else if self.dib != 0 {
                    DeleteObject(self.dib);
                    self.dib = 0;
                }
            }
            self.bits = ptr::null_mut();
            self.width = 0;
            self.height = 0;
            self.content_tag = 0;
        }

        fn ensure(
            &mut self,
            screen_dc: Hdc,
            width: u32,
            height: u32,
        ) -> Option<(Hdc, *const u8, usize)> {
            if width == 0 || height == 0 {
                return None;
            }
            if self.mem_dc != 0
                && self.dib != 0
                && !self.bits.is_null()
                && self.width == width
                && self.height == height
            {
                let len = (width as usize)
                    .checked_mul(height as usize)?
                    .checked_mul(4)?;
                return Some((self.mem_dc, self.bits, len));
            }
            // Reuse a pooled DIB of exactly this size if one exists;
            // otherwise retire the current DIB into the pool (bounded)
            // instead of destroying it, so alternating overlay sizes
            // stop churning GDI objects every frame.
            if let Some(pos) = self
                .pooled
                .iter()
                .position(|d| d.width == width && d.height == height && d.mem_dc != 0)
            {
                let mut pooled = self.pooled.swap_remove(pos);
                std::mem::swap(&mut pooled.mem_dc, &mut self.mem_dc);
                std::mem::swap(&mut pooled.dib, &mut self.dib);
                std::mem::swap(&mut pooled.old_obj, &mut self.old_obj);
                std::mem::swap(&mut pooled.bits, &mut self.bits);
                std::mem::swap(&mut pooled.width, &mut self.width);
                std::mem::swap(&mut pooled.height, &mut self.height);
                self.content_tag = 0;
                if pooled.mem_dc != 0 && self.pooled.len() < 1 {
                    self.pooled.push(pooled);
                } else {
                    pooled.release_current();
                }
                let len = (width as usize)
                    .checked_mul(height as usize)?
                    .checked_mul(4)?;
                return Some((self.mem_dc, self.bits, len));
            }
            if self.mem_dc != 0 && self.pooled.len() < 1 {
                let retired = GdiScratchDib {
                    mem_dc: std::mem::replace(&mut self.mem_dc, 0),
                    dib: std::mem::replace(&mut self.dib, 0),
                    old_obj: std::mem::replace(&mut self.old_obj, 0),
                    bits: std::mem::replace(&mut self.bits, ptr::null_mut()),
                    width: std::mem::replace(&mut self.width, 0),
                    height: std::mem::replace(&mut self.height, 0),
                    content_tag: 0,
                    pooled: Vec::new(),
                };
                self.content_tag = 0;
                self.pooled.push(retired);
            } else {
                self.release_current();
            }
            // SAFETY: `screen_dc` is a live display DC borrowed from `ScreenDcGuard`; `bmi`
            // describes a positive top-down 32-bpp DIB (`width > 0`, `height > 0`), and on success
            // `bits_ptr` points to `width * height * 4` bytes valid until `self.release()`/`Drop`.
            unsafe {
                let mem_dc = CreateCompatibleDC(screen_dc);
                if mem_dc == 0 {
                    return None;
                }
                let bmi = top_down_bmi(width as i32, height as i32);
                let mut bits_ptr: *mut u8 = ptr::null_mut();
                let dib = CreateDIBSection(
                    screen_dc,
                    &bmi,
                    DIB_RGB_COLORS,
                    &mut bits_ptr,
                    ptr::null_mut(),
                    0,
                );
                if dib == 0 || bits_ptr.is_null() {
                    if dib != 0 {
                        DeleteObject(dib);
                    }
                    DeleteDC(mem_dc);
                    return None;
                }
                let old_obj = SelectObject(mem_dc, dib);
                self.mem_dc = mem_dc;
                self.dib = dib;
                self.old_obj = old_obj;
                self.bits = bits_ptr;
                self.width = width;
                self.height = height;
                let len = (width as usize)
                    .checked_mul(height as usize)?
                    .checked_mul(4)?;
                Some((self.mem_dc, self.bits, len))
            }
        }
    }

    impl Drop for GdiScratchDib {
        fn drop(&mut self) {
            self.release();
        }
    }

    #[cfg(test)]
    fn convert_bgra_to_opaque_rgba(bgra: &[u8]) -> Vec<u8> {
        let mut out = vec![0u8; bgra.len()];
        for (src_px, dst_px) in bgra
            .as_chunks::<4>()
            .0
            .iter()
            .zip(out.as_chunks_mut::<4>().0.iter_mut())
        {
            dst_px[0] = src_px[2];
            dst_px[1] = src_px[1];
            dst_px[2] = src_px[0];
            dst_px[3] = 255;
        }
        out
    }

    /// Copies or scales a rectangle from `src_dc` into `dst.0`.
    ///
    /// # Safety
    /// Both `dst.0` and `src_dc` must be live GDI device contexts valid for the call duration.
    unsafe fn blt_exact_or_scaled(
        dst: (Hdc, i32, i32),
        src_dc: Hdc,
        src_rect: (i32, i32, i32, i32),
        fast_scale: bool,
    ) -> Bool {
        let (dst_dc, dst_w, dst_h) = dst;
        let (src_x, src_y, src_w, src_h) = src_rect;
        // SAFETY: Caller guarantees `dst_dc` and `src_dc` are valid live GDI DCs.
        unsafe {
            if src_w == dst_w && src_h == dst_h {
                BitBlt(dst_dc, 0, 0, dst_w, dst_h, src_dc, src_x, src_y, SRCCOPY)
            } else {
                // COLORONCOLOR skips slow multi-tap GDI HALFTONE software resampling during live gaming.
                if fast_scale {
                    SetStretchBltMode(dst_dc, COLORONCOLOR);
                } else {
                    SetStretchBltMode(dst_dc, HALFTONE);
                    let _ = SetBrushOrgEx(dst_dc, 0, 0, ptr::null_mut());
                }
                StretchBlt(
                    dst_dc, 0, 0, dst_w, dst_h, src_dc, src_x, src_y, src_w, src_h, SRCCOPY,
                )
            }
        }
    }

    fn pointer_rect(
        source: (i32, i32, i32, i32),
        target: (u32, u32),
        pointer: (i32, i32),
        hotspot: (u32, u32),
        size: (i32, i32),
    ) -> Option<(i32, i32, i32, i32)> {
        let (x, y, w, h) = source;
        if w <= 0 || h <= 0 || target.0 == 0 || target.1 == 0 {
            return None;
        }
        let sx = target.0 as f64 / w as f64;
        let sy = target.1 as f64 / h as f64;
        let left = ((pointer.0 as f64 - x as f64 - hotspot.0 as f64) * sx).round() as i32;
        let top = ((pointer.1 as f64 - y as f64 - hotspot.1 as f64) * sy).round() as i32;
        let width = (size.0 as f64 * sx).round().max(1.0) as i32;
        let height = (size.1 as f64 * sy).round().max(1.0) as i32;
        (left < target.0 as i32 && top < target.1 as i32 && left > -width && top > -height)
            .then_some((left, top, width, height))
    }

    #[test]
    fn pointer_accounts_for_hotspot_crop_and_negative_monitor_origin() {
        assert_eq!(
            pointer_rect(
                (-1920, 0, 1920, 1080),
                (960, 540),
                (-950, 510),
                (10, 10),
                (32, 32)
            ),
            Some((480, 250, 16, 16))
        );
        assert_eq!(
            pointer_rect((20, 30, 1080, 1920), (360, 640), (20, 30), (3, 3), (30, 30)),
            Some((-1, -1, 10, 10))
        );
        assert_eq!(
            pointer_rect((0, 0, 1080, 1920), (360, 640), (1200, 80), (0, 0), (32, 32)),
            None
        );
    }

    // GDI omits the hardware pointer. Only paint into the local preview DIB.
    fn paint_pointer(dc: Hdc, source: (i32, i32, i32, i32), target: (u32, u32), hwnd: Hwnd) {
        let mut cursor = CursorInfo {
            size: size_of::<CursorInfo>() as u32,
            ..Default::default()
        };
        // SAFETY: dc is the worker's selected DIB. The system owns the cursor.
        // GetIconInfo returns bitmap copies that must be deleted even when clipped.
        unsafe {
            if GetCursorInfo(&mut cursor) == 0 || cursor.flags != 1 || cursor.handle == 0 {
                return;
            }
            let point = (cursor.position.x, cursor.position.y);
            if hwnd != 0 {
                let owner = WindowFromPoint(cursor.position);
                if owner != hwnd && IsChild(hwnd, owner) == 0 {
                    return;
                }
            }
            thread_local! {
                static HOTSPOT: std::cell::Cell<(isize,u32,u32)> = const { std::cell::Cell::new((0,0,0)) };
            }
            let (old, mut x, mut y) = HOTSPOT.get();
            if old != cursor.handle {
                let mut info = IconInfo::default();
                if GetIconInfo(cursor.handle, &mut info) == 0 {
                    return;
                }
                for bitmap in [info.mask, info.color] {
                    if bitmap != 0 {
                        DeleteObject(bitmap);
                    }
                }
                (x, y) = (info.hotspot_x, info.hotspot_y);
                HOTSPOT.set((cursor.handle, x, y));
            }
            let size = (GetSystemMetrics(13), GetSystemMetrics(14));
            if let Some((left, top, w, h)) = pointer_rect(source, target, point, (x, y), size) {
                DrawIconEx(dc, left, top, cursor.handle, w, h, 0, 0, 3);
            }
        }
    }

    #[test]
    #[ignore = "needs an interactive Windows desktop and isolated process GDI counts"]
    fn cursor_preview_releases_gdi_objects_after_orientation_switches() {
        let screen = ScreenDcGuard::acquire().unwrap();
        // SAFETY: the pseudo handle always denotes the current process.
        let count = || unsafe {
            GetGuiResources(windows::Win32::System::Threading::GetCurrentProcess(), 0)
        };
        let exercise = |n| {
            let mut scratch = GdiScratchDib::default();
            for i in 0..n {
                let size = if i % 2 == 0 { (960, 540) } else { (396, 704) };
                let (dc, _, _) = scratch.ensure(screen.0, size.0, size.1).unwrap();
                paint_pointer(dc, (0, 0, 1920, 1080), size, 0);
            }
        };
        exercise(10);
        let before = count();
        exercise(1000);
        let after = count();
        println!("GDI objects before={before} after={after}");
        assert!(after <= before + 1);
    }

    /// Captures a desktop region into a reusable GDI DIB and invokes `on_bgra` directly on its pixels,
    /// avoiding per-frame DC/DIB creation and intermediate Vec<u8> allocation.
    pub fn capture_desktop_region_into<F>(
        scratch: &mut GdiScratchDib,
        src_rect: (i32, i32, i32, i32),
        dst_w: u32,
        dst_h: u32,
        fast_scale: bool,
        show_cursor: bool,
        on_bgra: F,
    ) -> bool
    where
        F: FnOnce(&[u8]),
    {
        let (src_x, src_y, src_w, src_h) = src_rect;
        if src_w <= 2 || src_h <= 2 || dst_w == 0 || dst_h == 0 {
            return false;
        }
        let _dpi_guard = ThreadDpiGuard::enter();
        let Some(screen_dc) = ScreenDcGuard::acquire() else {
            return false;
        };
        // SAFETY: `screen_dc.0` is a live desktop DC guarded by `ScreenDcGuard`; `scratch.ensure`
        // keeps `mem_dc` and `bits_ptr` (`byte_len` bytes) alive while `scratch` is mutably borrowed
        // and not resized until after `on_bgra` returns.
        unsafe {
            // ThreadDpiGuard makes this thread per-monitor DPI aware, so
            // display bounds and the desktop DC are both physical pixels.
            // Rescaling by HORZRES/DESKTOPHORZRES is wrong: that ratio is
            // primary-vs-virtual-desktop on multi-monitor setups, which
            // shrank the captured region and made the preview zoom into
            // a quadrant outside the resize box.
            let (eff_x, eff_y, eff_w, eff_h) = (src_x, src_y, src_w, src_h);

            let Some((mem_dc, bits_ptr, byte_len)) = scratch.ensure(screen_dc.0, dst_w, dst_h)
            else {
                return false;
            };
            // This scratch is shared with window capture; a desktop frame
            // overwrites any reusable scaled window frame it held.
            scratch.content_tag = 0;

            let ok = blt_exact_or_scaled(
                (mem_dc, dst_w as i32, dst_h as i32),
                screen_dc.0,
                (eff_x, eff_y, eff_w, eff_h),
                fast_scale,
            );
            let mut captured = false;
            if ok != 0 {
                if show_cursor {
                    paint_pointer(mem_dc, src_rect, (dst_w, dst_h), 0);
                }
                GdiFlush();
                let bgra = std::slice::from_raw_parts(bits_ptr, byte_len);
                if has_non_black_pixel(bgra) {
                    on_bgra(bgra);
                    captured = true;
                }
            }
            captured
        }
    }

    #[cfg(test)]
    pub fn capture_desktop_region_rgba(
        src_x: i32,
        src_y: i32,
        src_w: i32,
        src_h: i32,
        dst_w: u32,
        dst_h: u32,
    ) -> Option<Vec<u8>> {
        let mut scratch = GdiScratchDib::default();
        let mut out = None;
        capture_desktop_region_into(
            &mut scratch,
            (src_x, src_y, src_w, src_h),
            dst_w,
            dst_h,
            false,
            false,
            |bgra| {
                out = Some(convert_bgra_to_opaque_rgba(bgra));
            },
        );
        out
    }

    /// Checks whether any visible, non-cloaked, opaque window sits above `target` overlapping `client_rect`.
    ///
    /// # Safety
    /// `target` must be a valid window handle verified by `IsWindow` (handles invalidated mid-walk
    /// are rejected safely by Win32 `GetWindow`/`DwmGetWindowAttribute` returning 0 / non-S_OK).
    unsafe fn is_hwnd_unoccluded_on_desktop(target: Hwnd, client_rect: &WinRect) -> bool {
        // SAFETY: Walks Z-order with bounded step cap (128); `cloaked` (`u32`) and `ov` (`WinRect`)
        // match the exact ABI sizes passed to `DwmGetWindowAttribute`.
        unsafe {
            let mut cur = GetWindow(target, GW_HWNDPREV);
            let mut steps = 0u32;
            while cur != 0 && steps < 128 {
                steps += 1;
                if IsWindowVisible(cur) != 0 && IsIconic(cur) == 0 {
                    let mut cloaked: u32 = 0;
                    let is_cloaked = DwmGetWindowAttribute(
                        cur,
                        DWMWA_CLOAKED,
                        (&mut cloaked as *mut u32).cast::<c_void>(),
                        std::mem::size_of::<u32>() as u32,
                    ) == 0
                        && cloaked != 0;
                    let ex_style = GetWindowLongW(cur, GWL_EXSTYLE) as u32;
                    let is_clickthrough_overlay = (ex_style & (WS_EX_LAYERED | WS_EX_TRANSPARENT))
                        == (WS_EX_LAYERED | WS_EX_TRANSPARENT);
                    if !is_cloaked && !is_clickthrough_overlay {
                        let mut ov = WinRect::default();
                        let got_rect = DwmGetWindowAttribute(
                            cur,
                            DWMWA_EXTENDED_FRAME_BOUNDS,
                            (&mut ov as *mut WinRect).cast::<c_void>(),
                            std::mem::size_of::<WinRect>() as u32,
                        ) == 0
                            || GetWindowRect(cur, &mut ov) != 0;
                        if got_rect
                            && (ov.right - ov.left) >= 8
                            && (ov.bottom - ov.top) >= 8
                            && super::rects_overlap_meaningfully(
                                (
                                    client_rect.left,
                                    client_rect.top,
                                    client_rect.right,
                                    client_rect.bottom,
                                ),
                                (ov.left, ov.top, ov.right, ov.bottom),
                            )
                        {
                            return false;
                        }
                    }
                }
                cur = GetWindow(cur, GW_HWNDPREV);
            }
            true
        }
    }

    pub fn window_exists(hwnd: u64) -> bool {
        // SAFETY: IsWindow accepts stale handles and does not dereference them in our process.
        unsafe { IsWindow(hwnd as Hwnd) != 0 }
    }

    fn note_printed_frame(cache: &mut WindowCaptureCache, hwnd: u64, bgra: &[u8]) {
        let hash = sampled_frame_hash(bgra);
        let entry = cache.entry_mut(hwnd);
        if entry.last_frame_hash == hash {
            entry.static_streak = entry.static_streak.saturating_add(1);
        } else {
            entry.last_frame_hash = hash;
            entry.static_streak = 0;
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn capture_hwnd_into<F>(
        full_scratch: &mut GdiScratchDib,
        scaled_scratch: &mut GdiScratchDib,
        window_cache: &mut WindowCaptureCache,
        hwnd_val: u64,
        dst_size: (u32, u32),
        layer_src: (f32, f32),
        crop: (f32, f32, f32, f32),
        fast_scale: bool,
        show_cursor: bool,
        idle_offline: bool,
        on_bgra: F,
    ) -> bool
    where
        F: FnOnce(&[u8]),
    {
        let (dst_w, dst_h) = dst_size;
        let hwnd = hwnd_val as isize;
        if hwnd == 0 || dst_w == 0 || dst_h == 0 {
            return false;
        }
        let _dpi_guard = ThreadDpiGuard::enter();
        // SAFETY: `hwnd` is validated with `IsWindow`/`IsWindowVisible`/`IsIconic` before querying
        // geometry or calling `PrintWindow`; `screen_dc` is released via `ScreenDcGuard`; DIB
        // pointers from `full_scratch`/`scaled_scratch` remain valid and non-aliasing while their
        // respective `GdiScratchDib` buffers are not resized during slice reads.
        unsafe {
            if IsWindow(hwnd) == 0 || IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
                return false;
            }
            let mut cr = WinRect::default();
            if GetClientRect(hwnd, &mut cr) == 0 {
                return false;
            }
            let raw_w = cr.right - cr.left;
            let raw_h = cr.bottom - cr.top;
            if raw_w <= 4 || raw_h <= 4 {
                return false;
            }

            let Some(screen_dc) = ScreenDcGuard::acquire() else {
                return false;
            };
            // Per-monitor DPI aware thread (ThreadDpiGuard): client rect
            // is already physical pixels. See capture_desktop_region_into
            // for why HORZRES/DESKTOPHORZRES rescaling zoomed the preview.
            let (win_w, win_h) = (raw_w, raw_h);
            if win_w <= 0 || win_h <= 0 {
                return false;
            }

            let (cx, cy, cw, ch) =
                super::compute_cropped_source_rect(win_w, win_h, layer_src.0, layer_src.1, crop);

            // Fast path: when the game/window is unoccluded on desktop (e.g. Minecraft on Monitor 1
            // while TikTok LIVE Studio Lite sits on Monitor 2), blit its exact client area straight
            // from DWM desktop DC in ~2ms. Works on OpenGL/Vulkan/DirectX/Shaders without triggering
            // PrintWindow black screens or 2 FPS MediaSDK GPU-to-disk snapshot fallbacks.
            let mut origin = WinPoint { x: 0, y: 0 };
            let positioned = ClientToScreen(hwnd, &mut origin) != 0;
            let now = Instant::now();
            let frame_tag = window_frame_tag(hwnd_val, dst_size, (cx, cy, cw, ch));
            if positioned {
                let screen_client_rect = WinRect {
                    left: origin.x,
                    top: origin.y,
                    right: origin.x + raw_w,
                    bottom: origin.y + raw_h,
                };
                // The Z-order walk touches up to 128 windows with several
                // Win32/DWM calls each. Occlusion only changes when windows
                // move, so a 250ms-old answer is fine for a preview: a stale
                // "occluded" just takes the PrintWindow path briefly, and a
                // stale "unoccluded" self-corrects on the next check.
                let entry = window_cache.entry_mut(hwnd_val);
                // Idle offline: windows are not being rearranged by the
                // user, so the Z-order walk answer stays valid far longer.
                let occlusion_ttl = if idle_offline {
                    Duration::from_millis(2000)
                } else {
                    Duration::from_millis(250)
                };
                let unoccluded = match entry.occlusion {
                    Some((checked_at, value)) if now.duration_since(checked_at) < occlusion_ttl => {
                        value
                    }
                    _ => {
                        let value = is_hwnd_unoccluded_on_desktop(hwnd, &screen_client_rect);
                        entry.occlusion = Some((now, value));
                        value
                    }
                };
                if unoccluded
                    && let Some((scaled_dc, dst_bits, dst_len)) =
                        scaled_scratch.ensure(screen_dc.0, dst_w, dst_h)
                {
                    scaled_scratch.content_tag = 0;
                    let (eff_x, eff_y) = (origin.x, origin.y);
                    let sb_ok = blt_exact_or_scaled(
                        (scaled_dc, dst_w as i32, dst_h as i32),
                        screen_dc.0,
                        (eff_x + cx, eff_y + cy, cw, ch),
                        fast_scale,
                    );
                    if sb_ok != 0 {
                        if show_cursor {
                            paint_pointer(
                                scaled_dc,
                                (origin.x + cx, origin.y + cy, cw, ch),
                                dst_size,
                                hwnd,
                            );
                        }
                        GdiFlush();
                        let bgra = std::slice::from_raw_parts(dst_bits, dst_len);
                        if has_non_black_pixel(bgra) {
                            scaled_scratch.content_tag = frame_tag;
                            // No reusable-frame copy here: the desktop
                            // blit is cheap to redo, and copying the
                            // scaled frame every preview tick was pure
                            // memory traffic feeding the cursor stutter.
                            on_bgra(bgra);
                            return true;
                        }
                    }
                }
            }

            // Occluded window: PrintWindow renders the target app at full
            // resolution on demand, which is the most expensive step in the
            // whole preview. Throttle it (see print_interval) and reuse the last scaled
            // frame in between (the tag proves the shared scratch still holds
            // this window at this size/crop; any overwrite clears it). If no
            // reusable frame exists we fall through and print immediately, so
            // the layer never goes missing. The reused frame can show a
            // software cursor up to 100ms old; the system cursor is unaffected.
            let print_interval = {
                let entry = window_cache.entry_mut(hwnd_val);
                // PrintWindow forces the target app to repaint at its
                // full original size regardless of crop/resize, so it is
                // the single most expensive preview step: 5 FPS while
                // content moves, 2 FPS once it proves static. The
                // resized/cropped scaled frame is reused in between.
                if idle_offline {
                    // Untouched Ready: compose already ticks at 1 FPS;
                    // a proven-static window only re-prints every other
                    // tick and reuses its scaled frame in between.
                    if entry.static_streak >= 3 {
                        Duration::from_millis(2000)
                    } else {
                        Duration::from_millis(1000)
                    }
                } else if entry.static_streak >= 3 {
                    Duration::from_millis(500)
                } else {
                    Duration::from_millis(200)
                }
            };
            let print_due = window_cache
                .entry_mut(hwnd_val)
                .last_print_at
                .is_none_or(|at| now.duration_since(at) >= print_interval);
            if !print_due {
                let entry = window_cache.entry_mut(hwnd_val);
                if entry.reusable_tag == frame_tag && !entry.reusable_frame.is_empty() {
                    on_bgra(&entry.reusable_frame);
                    return true;
                }
            }
            if !print_due && scaled_scratch.content_tag == frame_tag {
                if let Some((_, dst_bits, dst_len)) =
                    scaled_scratch.ensure(screen_dc.0, dst_w, dst_h)
                {
                    let bgra = std::slice::from_raw_parts(dst_bits, dst_len);
                    on_bgra(bgra);
                    return true;
                }
            }

            if let Ok(mut cache) = super::BLACK_PRINT_WINDOW_CACHE.lock()
                && cache.is_recently_black(hwnd_val, std::time::Instant::now())
            {
                return false;
            }

            let Some((full_dc, full_bits, full_byte_len)) =
                full_scratch.ensure(screen_dc.0, win_w as u32, win_h as u32)
            else {
                return false;
            };

            let pw_ok = PrintWindow(hwnd, full_dc, PW_CLIENTONLY | PW_RENDERFULLCONTENT);
            window_cache.entry_mut(hwnd_val).last_print_at = Some(Instant::now());
            GdiFlush();
            let full_bgra_check = std::slice::from_raw_parts(full_bits, full_byte_len);
            // Validate before painting the software cursor: drawing a bright cursor onto an
            // all-black DX11/DX12 flip-model PrintWindow buffer (e.g. VALORANT) would otherwise
            // pass is_valid_print_window_bgra and suppress MediaSDK WGC preview fallback.
            let has_rendered_pixels = pw_ok != 0
                && super::is_valid_print_window_bgra(
                    full_bgra_check,
                    win_w as usize,
                    win_h as usize,
                );
            if pw_ok != 0 && !has_rendered_pixels && hwnd_val != 0 && win_w > 0 && win_h > 0 {
                if let Ok(mut cache) = super::BLACK_PRINT_WINDOW_CACHE.lock() {
                    cache.record_black(hwnd_val, std::time::Instant::now());
                }
            } else if has_rendered_pixels
                && let Ok(mut cache) = super::BLACK_PRINT_WINDOW_CACHE.lock()
            {
                cache.clear_hwnd(hwnd_val);
            }
            if has_rendered_pixels && positioned && show_cursor {
                paint_pointer(
                    full_dc,
                    (origin.x, origin.y, raw_w, raw_h),
                    (win_w as u32, win_h as u32),
                    hwnd,
                );
                GdiFlush();
            }
            let full_bgra = std::slice::from_raw_parts(full_bits, full_byte_len);

            let mut captured = false;
            if has_rendered_pixels {
                if cx == 0
                    && cy == 0
                    && cw == win_w
                    && ch == win_h
                    && win_w == dst_w as i32
                    && win_h == dst_h as i32
                {
                    note_printed_frame(window_cache, hwnd_val, full_bgra);
                    window_cache.store_reusable_frame(hwnd_val, frame_tag, full_bgra);
                    on_bgra(full_bgra);
                    captured = true;
                } else if let Some((scaled_dc, dst_bits, dst_len)) =
                    scaled_scratch.ensure(screen_dc.0, dst_w, dst_h)
                {
                    scaled_scratch.content_tag = 0;
                    let sb_ok = blt_exact_or_scaled(
                        (scaled_dc, dst_w as i32, dst_h as i32),
                        full_dc,
                        (cx, cy, cw, ch),
                        fast_scale,
                    );
                    if sb_ok != 0 {
                        GdiFlush();
                        let bgra = std::slice::from_raw_parts(dst_bits, dst_len);
                        scaled_scratch.content_tag = frame_tag;
                        note_printed_frame(window_cache, hwnd_val, bgra);
                        window_cache.store_reusable_frame(hwnd_val, frame_tag, bgra);
                        on_bgra(bgra);
                        captured = true;
                    }
                }
            }

            captured
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn fullscreen_game_candidate_filter_accepts_games_and_rejects_shell_snipping_and_tool_overlays()
    {
        // Real fullscreen/borderless games pass (including elevated games whose exe query is empty).
        assert!(is_fullscreen_game_window_candidate(
            0,
            "UnrealWindow",
            "VALORANT-Win64-Shipping.exe"
        ));
        assert!(is_fullscreen_game_window_candidate(
            0,
            "GLFW30",
            r"C:\Program Files\Java\bin\javaw.exe"
        ));
        assert!(is_fullscreen_game_window_candidate(0, "SDL_app", "cs2.exe"));
        assert!(is_fullscreen_game_window_candidate(0, "UnityWndClass", ""));
        // Layered non-transparent window (e.g. game with custom alpha/HDR flags) still passes.
        assert!(is_fullscreen_game_window_candidate(
            WS_EX_LAYERED_FLAG,
            "UnrealWindow",
            "eldenring.exe"
        ));

        // Extended style overlays (`WS_EX_TOOLWINDOW`, `WS_EX_NOACTIVATE`, click-through) rejected.
        assert!(!is_fullscreen_game_window_candidate(
            WS_EX_TOOLWINDOW_FLAG,
            "UnrealWindow",
            "game.exe"
        ));
        assert!(!is_fullscreen_game_window_candidate(
            WS_EX_NOACTIVATE_FLAG,
            "OverlayCls",
            "overlay.exe"
        ));
        assert!(!is_fullscreen_game_window_candidate(
            WS_EX_LAYERED_FLAG | WS_EX_TRANSPARENT_FLAG,
            "OverlayCls",
            "hud.exe"
        ));

        // Desktop & shell window classes rejected case-insensitively.
        for cls in [
            "Progman",
            "WorkerW",
            "Shell_TrayWnd",
            "Shell_SecondaryTrayWnd",
            "XamlExplorerHostIslandWindow",
            "Windows.UI.Core.CoreWindow",
            "windows.ui.core.corewindow",
        ] {
            assert!(
                !is_fullscreen_game_window_candidate(0, cls, "game.exe"),
                "expected class {cls} to be rejected"
            );
        }

        // Snipping Tool (`Win+Shift+S`), Explorer, and shell host executables rejected case-insensitively.
        for exe in [
            "explorer.exe",
            "Explorer.EXE",
            r"C:\Windows\SystemApps\MicrosoftWindows.Client.CBS\ScreenClippingHost.exe",
            "SnippingTool.exe",
            "ShellExperienceHost.exe",
            "SearchHost.exe",
            "StartMenuExperienceHost.exe",
            "TextInputHost.exe",
            "LockApp.exe",
            "ApplicationFrameHost.exe",
            "tiktok-studio-lite.exe",
        ] {
            assert!(
                !is_fullscreen_game_window_candidate(0, "NormalWindowClass", exe),
                "expected executable {exe} to be rejected"
            );
        }
    }

    #[test]
    fn black_print_window_negative_cache_expires_at_5s_evicts_at_10s_and_bounds_to_32() {
        let mut cache = BlackPrintWindowCache::new();
        let t0 = Instant::now();

        assert!(!cache.is_recently_black(0, t0));
        cache.record_black(0, t0);
        assert_eq!(cache.len(), 0);

        cache.record_black(0x1234, t0);
        assert!(cache.is_recently_black(0x1234, t0 + Duration::from_secs(4)));
        assert!(!cache.is_recently_black(0x1234, t0 + Duration::from_secs(5)));
        assert_eq!(cache.len(), 1, "entry stays until 10s eviction window");
        assert!(!cache.is_recently_black(0x1234, t0 + Duration::from_secs(11)));
        assert_eq!(cache.len(), 0, "entry older than 10s is evicted");

        for i in 1..=40_u64 {
            cache.record_black(i, t0 + Duration::from_millis(i));
        }
        assert_eq!(cache.len(), PRINT_WINDOW_BLACK_MAX_ENTRIES);
        assert!(!cache.is_recently_black(1, t0 + Duration::from_secs(1)));
        assert!(cache.is_recently_black(40, t0 + Duration::from_secs(1)));

        cache.clear_hwnd(40);
        assert!(!cache.is_recently_black(40, t0 + Duration::from_secs(1)));
    }
}

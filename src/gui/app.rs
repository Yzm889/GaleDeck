//! Window lifecycle, message loop, worker bridge and interaction state.

use super::args::GuiArgs;
use super::gdi::Canvas;
use crate::agent::{spawn_worker, Command, Event, WorkerHandle};
use crate::backend::{Backend, MockBackend, RealBackend};
use crate::config::{AppPaths, Rollback};
use crate::domain::*;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{GetLastError, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, EndPaint, GetMonitorInfoW, InvalidateRect, MonitorFromWindow, UpdateWindow, HBRUSH,
    MONITORINFO, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::Dialogs::{
    GetOpenFileNameW, GetSaveFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_HIDEREADONLY,
    OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
};
use windows::Win32::UI::HiDpi::{
    GetDpiForSystem, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const SIDEBAR_W: f32 = 242.0;
pub const TITLE_H: f32 = 62.0;
pub const GAMES_PER_PAGE: usize = 10;
pub const PAGE_TRANSITION_MS: u64 = 200;
pub const TOAST_TRANSITION_MS: u64 = 160;
pub const CLICK_FLASH_MS: u64 = 150;
const APP_ICON_RESOURCE: usize = 1;

/// Load a size-matched frame from the embedded RT_GROUP_ICON. The returned
/// handle is owned by the caller (it is not a shared system icon).
fn load_app_icon(cx: i32, cy: i32) -> Option<HICON> {
    let hinstance = unsafe { GetModuleHandleW(None) }.ok()?;
    unsafe {
        LoadImageW(
            Some(hinstance.into()),
            PCWSTR(APP_ICON_RESOURCE as *const u16),
            IMAGE_ICON,
            cx.max(1),
            cy.max(1),
            LR_DEFAULTCOLOR,
        )
    }
    .ok()
    .map(|handle| HICON(handle.0))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Dashboard = 0,
    Cooling = 1,
    Scenarios = 2,
    Tuning = 3,
    Diagnostics = 4,
    Rules = 5,
    Memory = 6,
}

impl Page {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "overview" | "dashboard" | "home" | "首页" | "总览" => Some(Page::Dashboard),
            "cooling" | "fan" | "curve" | "散热" | "风扇" => Some(Page::Cooling),
            "scenarios" | "profiles" | "modes" | "场景" | "模式" => Some(Page::Scenarios),
            "tuning" | "power" | "调校" => Some(Page::Tuning),
            "diagnostics" | "logs" | "about" | "诊断" => Some(Page::Diagnostics),
            "rules" | "automation" | "presets" | "托管" | "预设" | "自动与预设" => {
                Some(Page::Rules)
            }
            "memory" | "ram" | "memreduct" | "内存" | "内存优化" => Some(Page::Memory),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SliderId {
    ManualCpu,
    ManualGpu,
    Curve(usize),
    EppAc,
    EppDc,
    MaxAc,
    MaxDc,
    GpuCore,
    GpuMem,
}

impl SliderId {
    pub fn is_power(self) -> bool {
        matches!(
            self,
            SliderId::EppAc | SliderId::EppDc | SliderId::MaxAc | SliderId::MaxDc
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Nav(Page),
    ChartTab(u8),
    LogFilter(u8),
    Scenario(ScenarioId),
    FanMode(FanMode),
    CurvePreset(u8),
    ApplyCurve,
    Slider(SliderId),
    ApplyManual,
    Refresh,
    ThemeCycle,
    Restore,
    Export,
    OpenData,
    Telemetry,
    ClearLogs,
    AutoMain,
    AutoGame,
    AutoBattery,
    PowerLink,
    BoostAc(u32),
    BoostDc(u32),
    ApplyPower,
    ResetPower,
    PowerPreset(u8),
    WinMin,
    WinMax,
    WinClose,
    ExportPreset,
    ImportPreset,
    AutoDelay(u64),
    GameFocus,
    GameAdd,
    GameRemove(usize),
    GamePrev,
    GameNext,
    ToggleTray,
    ToggleGpu,
    ApplyGpu,
    ResetGpu,
    CleanMemory,
    MemoryAuto,
    MemoryThreshold(u8),
    MemoryInterval(u32),
    MemoryScope(usize),
}

#[derive(Clone, Copy, Debug)]
pub struct Region {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub hit: Hit,
}

pub fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn clock_from_ms(ms: u64) -> String {
    // Display time in Asia/Shanghai (UTC+8) without pulling in a timezone crate.
    let secs = ms / 1000 + 8 * 3600;
    let day = secs % 86400;
    format!("{:02}:{:02}:{:02}", day / 3600, (day % 3600) / 60, day % 60)
}

pub(crate) fn log_matches_filter(filter: u8, level: LogLevel) -> bool {
    match filter {
        1 => level == LogLevel::Action,
        2 => level == LogLevel::Warn,
        3 => level == LogLevel::Error,
        _ => true,
    }
}

pub(crate) fn ease_out_cubic(t: f32) -> f32 {
    let inverse = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inverse * inverse * inverse
}

/// Shared entrance curve for short UI transitions. Reduced-motion and
/// zero-duration callers land directly in the final state.
pub(crate) fn transition_progress(elapsed_ms: u128, duration_ms: u64, reduced_motion: bool) -> f32 {
    if reduced_motion || duration_ms == 0 || elapsed_ms >= duration_ms as u128 {
        return 1.0;
    }
    ease_out_cubic(elapsed_ms as f32 / duration_ms as f32)
}

fn reduced_motion_preferred() -> bool {
    if matches!(
        std::env::var("GALEDECK_REDUCED_MOTION").as_deref(),
        Ok("1" | "true" | "TRUE" | "yes")
    ) {
        return true;
    }
    let mut enabled = windows::core::BOOL(1);
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some(&mut enabled as *mut _ as *mut c_void),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
            && !enabled.as_bool()
    }
}

#[cfg(test)]
mod log_filter_tests {
    use super::{
        ease_out_cubic, fan_angle_for, fan_speed_deg_per_sec, log_matches_filter,
        transition_progress,
    };
    use crate::domain::LogLevel;

    #[test]
    fn each_filter_selects_only_its_named_level() {
        assert!(log_matches_filter(1, LogLevel::Action));
        assert!(!log_matches_filter(1, LogLevel::Info));
        assert!(log_matches_filter(2, LogLevel::Warn));
        assert!(!log_matches_filter(2, LogLevel::Error));
        assert!(log_matches_filter(3, LogLevel::Error));
        assert!(!log_matches_filter(3, LogLevel::Good));
    }

    #[test]
    fn all_and_unknown_filters_keep_the_complete_log() {
        for filter in [0, 4, u8::MAX] {
            for level in [
                LogLevel::Info,
                LogLevel::Good,
                LogLevel::Warn,
                LogLevel::Error,
                LogLevel::Action,
            ] {
                assert!(log_matches_filter(filter, level));
            }
        }
    }

    #[test]
    fn transition_starts_slowly_and_ends_at_one() {
        assert_eq!(transition_progress(0, 220, false), 0.0);
        assert!(ease_out_cubic(0.5) > 0.5);
        assert_eq!(transition_progress(220, 220, false), 1.0);
        assert_eq!(transition_progress(500, 220, false), 1.0);
    }

    #[test]
    fn reduced_motion_and_zero_duration_finish_immediately() {
        assert_eq!(transition_progress(0, 220, true), 1.0);
        assert_eq!(transition_progress(10, 0, false), 1.0);
    }

    #[test]
    fn fan_animation_speed_scales_with_rpm_and_respects_reduced_motion() {
        assert_eq!(fan_speed_deg_per_sec(0), 0.0);
        assert_eq!(fan_speed_deg_per_sec(99), 0.0);
        let slow = fan_speed_deg_per_sec(1_000);
        let mid = fan_speed_deg_per_sec(2_500);
        let fast = fan_speed_deg_per_sec(4_500);
        assert!(slow > 0.0 && slow < mid && mid < fast);
        // Saturation at 5,000 RPM keeps the animation visually calm.
        assert_eq!(fan_speed_deg_per_sec(9_000), 535.0);
        assert_eq!(fan_angle_for(2_000, 0, true, 3.0), 0.0);
        assert_eq!(fan_angle_for(0, 0, false, 3.0), 0.0);
        assert!(fan_angle_for(2_000, 0, false, 1.0) != fan_angle_for(2_000, 0, false, 0.5));
        assert_ne!(
            fan_angle_for(2_000, 0, false, 1.0),
            fan_angle_for(2_000, 1, false, 1.0)
        );
    }
}

pub struct App {
    pub(crate) hwnd: HWND,
    pub(crate) worker: WorkerHandle,
    pub(crate) paths: AppPaths,
    pub(crate) args: GuiArgs,
    pub(crate) canvas_w: i32,
    pub(crate) canvas_h: i32,
    /// Physical pixels per logical layout unit (Windows DPI / 96).
    pub(crate) scale: f32,
    pub(crate) page: Page,
    pub(crate) page_entered_at: Instant,
    pub(crate) page_dir: i8,
    pub(crate) click_flash: Option<(Region, Instant)>,
    pub(crate) motion_reduced: bool,
    pub(crate) snap: Snapshot,
    pub(crate) history: VecDeque<HistoryPoint>,
    pub(crate) logs: VecDeque<LogEntry>,
    pub(crate) regions: Vec<Region>,
    pub(crate) hover: Option<Hit>,
    pub(crate) drag: Option<SliderId>,
    pub(crate) drag_range: (f32, f32),
    pub(crate) curve_plot: Option<(f32, f32, f32, f32)>,
    pub(crate) started: Instant,
    pub(crate) last_fan_frame: Instant,
    pub(crate) fatal: Option<String>,
    pub(crate) toast: Option<(String, Instant, LogLevel)>,
    pub(crate) curve_draft: Vec<u8>,
    pub(crate) curve_name: String,
    pub(crate) manual_draft: [u8; 2],
    pub(crate) manual_dirty: bool,
    pub(crate) power_draft: PowerSettings,
    pub(crate) power_dirty: bool,
    pub(crate) power_ignore_until: Option<Instant>,
    pub(crate) gpu_draft_core: i32,
    pub(crate) gpu_draft_mem: i32,
    pub(crate) gpu_dirty: bool,
    pub(crate) gpu_ignore_until: Option<Instant>,
    pub(crate) chart_tab: u8,
    pub(crate) log_filter: u8,
    pub(crate) log_scroll: usize,
    pub(crate) action_sent: bool,
    pub(crate) demo_seeded: bool,
    pub(crate) screenshot_done: bool,
    pub(crate) synced_once: bool,
    pub(crate) game_input: String,
    pub(crate) game_editing: bool,
    pub(crate) game_page: usize,
    pub(crate) tray_added: bool,
    tray_hicon: Option<HICON>,
    tray_retry_at: Option<Instant>,
    pub(crate) taskbar_msg: u32,
    pub(crate) quitting: bool,
    pub(crate) quit_deadline: Option<Instant>,
}

impl Drop for App {
    fn drop(&mut self) {
        if let Some(icon) = self.tray_hicon.take() {
            unsafe {
                let _ = DestroyIcon(icon);
            }
        }
    }
}

impl App {
    fn new(hwnd: HWND, worker: WorkerHandle, paths: AppPaths, args: GuiArgs) -> Self {
        let page = args
            .page
            .as_deref()
            .and_then(Page::parse)
            .unwrap_or(Page::Dashboard);
        Self {
            hwnd,
            worker,
            paths,
            canvas_w: 0,
            canvas_h: 0,
            scale: 1.0,
            page,
            page_entered_at: Instant::now(),
            page_dir: 1,
            click_flash: None,
            motion_reduced: reduced_motion_preferred(),
            snap: placeholder_snapshot(),
            history: VecDeque::new(),
            logs: VecDeque::new(),
            regions: Vec::new(),
            hover: None,
            drag: None,
            drag_range: (0.0, 1.0),
            curve_plot: None,
            started: Instant::now(),
            last_fan_frame: Instant::now(),
            fatal: None,
            toast: None,
            curve_draft: CURVE_BALANCED.to_vec(),
            curve_name: "正常".into(),
            manual_draft: [58, 58],
            manual_dirty: false,
            power_draft: PowerSettings::default(),
            power_dirty: false,
            power_ignore_until: None,
            gpu_draft_core: GPU_DEFAULT_CORE_MHZ,
            gpu_draft_mem: GPU_DEFAULT_MEM_MHZ,
            gpu_dirty: false,
            gpu_ignore_until: None,
            chart_tab: 0,
            log_filter: 0,
            log_scroll: 0,
            action_sent: false,
            demo_seeded: false,
            screenshot_done: false,
            synced_once: false,
            game_input: String::new(),
            game_editing: false,
            game_page: 0,
            tray_added: false,
            tray_hicon: {
                let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
                load_app_icon(size, size)
            },
            tray_retry_at: None,
            taskbar_msg: 0,
            quitting: false,
            quit_deadline: None,
            args,
        }
    }

    pub(crate) fn region(&mut self, x: f32, y: f32, w: f32, h: f32, hit: Hit) {
        self.regions.push(Region { x, y, w, h, hit });
    }

    #[allow(dead_code)]
    pub(crate) fn is_hover(&self, hit: Hit) -> bool {
        self.hover == Some(hit) || self.drag == drag_of(hit)
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<Region> {
        region_at(&self.regions, x, y)
    }

    pub(crate) fn toast(&mut self, msg: impl Into<String>, level: LogLevel) {
        self.toast = Some((msg.into(), Instant::now(), level));
    }

    fn send(&mut self, cmd: Command) {
        if !self.worker.send(cmd) {
            self.toast("控制线程未响应，请刷新或重启", LogLevel::Error);
        }
    }

    fn invalidate(&self) {
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn set_page(&mut self, page: Page) -> bool {
        let old_order = self.page as u8;
        let new_order = page as u8;
        let changed = self.page != page;
        self.page = page;
        if changed {
            self.page_dir = if new_order >= old_order { 1 } else { -1 };
            self.page_entered_at = Instant::now();
            self.click_flash = None;
        }
        changed
    }

    pub(crate) fn page_enter_progress(&self) -> f32 {
        transition_progress(
            self.page_entered_at.elapsed().as_millis(),
            PAGE_TRANSITION_MS,
            self.motion_reduced,
        )
    }

    pub(crate) fn toast_enter_progress(&self) -> f32 {
        self.toast
            .as_ref()
            .map(|(_, at, _)| {
                transition_progress(
                    at.elapsed().as_millis(),
                    TOAST_TRANSITION_MS,
                    self.motion_reduced,
                )
            })
            .unwrap_or(1.0)
    }

    pub(crate) fn click_flash_progress(&self) -> f32 {
        self.click_flash
            .as_ref()
            .map(|(_, at)| {
                transition_progress(
                    at.elapsed().as_millis(),
                    CLICK_FLASH_MS,
                    self.motion_reduced,
                )
            })
            .unwrap_or(1.0)
    }

    fn animation_active(&self) -> bool {
        self.page_enter_progress() < 1.0
            || self.toast_enter_progress() < 1.0
            || self.click_flash_progress() < 1.0
    }

    /// Dashboard fans spin only while visible and not in reduced-motion mode.
    /// Rendering is throttled in `timer_tick`, so the animation costs a few
    /// polygons per frame at a low cadence rather than a continuous 60 FPS loop.
    pub(crate) fn fan_animation_due(&self) -> bool {
        if self.motion_reduced || self.page != Page::Dashboard || self.hwnd.0.is_null() {
            return false;
        }
        let visible =
            unsafe { IsWindowVisible(self.hwnd).as_bool() && !IsIconic(self.hwnd).as_bool() };
        if !visible {
            return false;
        }
        self.snap
            .thermal
            .fans
            .iter()
            .any(|f| f.rpm.unwrap_or(0) >= 300)
    }

    /// Rotation angle in degrees for a fan, driven by its measured RPM.
    /// Faster RPM means faster angular speed; reduced motion pins the blades.
    pub(crate) fn fan_spin_deg(&self, rpm: u32, slot: usize) -> f32 {
        fan_angle_for(
            rpm,
            slot,
            self.motion_reduced,
            self.started.elapsed().as_secs_f32(),
        )
    }

    // ---------- shell integration ----------

    fn tray_icon(&self, action: u32) -> NOTIFYICONDATAW {
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: 1,
            ..Default::default()
        };
        if action == NIM_ADD.0 || action == NIM_DELETE.0 {
            nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
            nid.uCallbackMessage = WM_APP + 1;
            nid.hIcon = self
                .tray_hicon
                .unwrap_or_else(|| unsafe { LoadIconW(None, IDI_APPLICATION).unwrap_or_default() });
            let tip: Vec<u16> = "GaleDeck · 游匣性能中枢".encode_utf16().collect();
            for (slot, ch) in nid.szTip.iter_mut().zip(tip.into_iter().take(126)) {
                *slot = ch;
            }
        }
        nid
    }

    fn tray_add(&mut self) {
        if self.tray_added || self.hwnd.0.is_null() {
            return;
        }
        let mut nid = self.tray_icon(NIM_ADD.0);
        // Rust does not preserve padding bytes when a value is moved. The
        // notification shell validates the full native structure, so clear
        // the two x64 alignment gaps before crossing the FFI boundary.
        unsafe {
            let raw = &mut nid as *mut NOTIFYICONDATAW as *mut u8;
            raw.add(4).write_bytes(0, 4);
            raw.add(28).write_bytes(0, 4);
        }
        if unsafe { Shell_NotifyIconW(NIM_ADD, &nid) }.as_bool() {
            self.tray_added = true;
        }
    }

    fn tray_delete(&mut self) {
        if self.tray_added && !self.hwnd.0.is_null() {
            let nid = self.tray_icon(NIM_DELETE.0);
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            }
            self.tray_added = false;
        }
    }

    fn restore_from_tray(&mut self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = ShowWindow(self.hwnd, SW_RESTORE);
            let _ = SetForegroundWindow(self.hwnd);
        }
        self.invalidate();
    }

    fn show_tray_menu(&mut self) {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else {
                return;
            };
            let open = wide_null("打开 GaleDeck");
            let restore = wide_null("恢复接管前状态");
            let exit = wide_null(self.exit_label());
            let _ = AppendMenuW(menu, MF_STRING, 1001, PCWSTR(open.as_ptr()));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(menu, MF_STRING, 1002, PCWSTR(restore.as_ptr()));
            let _ = AppendMenuW(menu, MF_STRING, 1003, PCWSTR(exit.as_ptr()));
            let mut point = windows::Win32::Foundation::POINT::default();
            let _ = GetCursorPos(&mut point);
            let _ = SetForegroundWindow(self.hwnd);
            let flags = TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON;
            let command =
                TrackPopupMenuEx(menu, flags.0, point.x, point.y, self.hwnd, None).0 as u32;
            let _ = DestroyMenu(menu);
            let _ = PostMessageW(Some(self.hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            self.handle_tray_command(command);
        }
    }

    /// Shared by the popup menu and WM_COMMAND, which also makes the three
    /// shell actions reachable to keyboard/shell integrations.
    fn handle_tray_command(&mut self, command: u32) {
        match command {
            1001 => self.restore_from_tray(),
            1002 => {
                if self.synced_once {
                    self.send(Command::Restore);
                }
            }
            1003 => self.request_quit(),
            _ => {}
        }
    }

    fn exit_label(&self) -> &'static str {
        if self.synced_once && (self.snap.owned || self.snap.rollback_available) {
            "交还固件并退出"
        } else {
            "退出 GaleDeck"
        }
    }

    fn request_close(&mut self) {
        if self.quitting {
            return;
        }
        if !self.args.simulate && self.snap.close_to_tray {
            self.tray_add();
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        } else {
            self.request_quit();
        }
    }

    fn request_quit(&mut self) {
        if self.quitting || self.hwnd.0.is_null() {
            return;
        }
        self.quitting = true;
        self.game_editing = false;
        self.quit_deadline = Some(Instant::now() + Duration::from_millis(3600));
        if self.args.simulate {
            self.tray_delete();
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
        } else {
            self.send(Command::QuitGracefully);
            self.invalidate();
        }
    }

    fn worker_stopped(&mut self) {
        self.tray_delete();
        if !self.hwnd.0.is_null() {
            unsafe {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }

    // ---------- worker events ----------

    fn process_worker(&mut self) {
        let mut changed = false;
        while let Some(ev) = self.worker.try_recv() {
            changed = true;
            match ev {
                Event::Snapshot(s) => self.on_snapshot(*s),
                Event::Log(l) => {
                    let level = l.level;
                    let msg = l.message.clone();
                    self.logs.push_back(l);
                    while self.logs.len() > 240 {
                        self.logs.pop_front();
                    }
                    if matches!(level, LogLevel::Warn | LogLevel::Error) {
                        self.toast(msg, level);
                    }
                }
                Event::Fatal(msg) => {
                    self.fatal = Some(msg.clone());
                    self.toast(msg, LogLevel::Error);
                }
                Event::Barrier(_) => {}
                Event::Stopped => {
                    self.quitting = true;
                    self.worker_stopped();
                }
            }
        }
        if changed {
            self.invalidate();
        }
        if let Some((_, at, _)) = &self.toast {
            if at.elapsed() > Duration::from_millis(4600) {
                self.toast = None;
                self.invalidate();
            }
        }
    }

    fn on_snapshot(&mut self, s: Snapshot) {
        let first = !self.synced_once;
        if first {
            self.synced_once = true;
            self.curve_draft = s.curve.clone();
            if self.curve_draft.len() != CURVE_TEMPS.len() {
                self.curve_draft = CURVE_BALANCED.to_vec();
            }
            self.curve_name = curve_name_for(&self.curve_draft);
            if s.manual.len() >= 2 {
                self.manual_draft = [s.manual[0], s.manual[1]];
            }
            self.power_draft = s.power.clone();
            self.gpu_draft_core = s.gpu.requested.core_mhz;
            self.gpu_draft_mem = s.gpu.requested.mem_mhz;
            if self.args.demo_history > 0 {
                self.seed_demo_history(&s);
                self.demo_seeded = true;
            } else {
                self.push_history(&s);
            }
        } else if self.args.demo_history == 0 || s.wall_ms != self.snap.wall_ms {
            self.push_history(&s);
        }
        let prev_error = self.snap.error.clone();
        let prev_notice = self.snap.notice.clone();
        self.snap = s;
        let page_len = self.snap.game_processes.len().max(1).div_ceil(10);
        self.game_page = self.game_page.min(page_len.saturating_sub(1));
        if !first {
            if self.snap.error.is_some() && self.snap.error != prev_error {
                if let Some(e) = self.snap.error.clone() {
                    self.toast(e, LogLevel::Error);
                }
            } else if self.snap.notice.is_some() && self.snap.notice != prev_notice {
                if let Some(n) = self.snap.notice.clone() {
                    self.toast(n, LogLevel::Action);
                }
            }
            let dragging_curve = matches!(self.drag, Some(SliderId::Curve(_)));
            if !dragging_curve && self.snap.curve.len() == CURVE_TEMPS.len() {
                self.curve_draft = self.snap.curve.clone();
                self.curve_name = curve_name_for(&self.curve_draft);
            }
            if !self.manual_dirty && self.snap.manual.len() >= 2 {
                self.manual_draft = [self.snap.manual[0], self.snap.manual[1]];
            }
            let ignore_power = self
                .power_ignore_until
                .map(|t| Instant::now() < t)
                .unwrap_or(false);
            if !self.power_dirty && !ignore_power && !matches!(self.drag, Some(d) if d.is_power()) {
                self.power_draft = self.snap.power.clone();
            }
            let ignore_gpu = self
                .gpu_ignore_until
                .map(|t| Instant::now() < t)
                .unwrap_or(false);
            let dragging_gpu = matches!(self.drag, Some(SliderId::GpuCore | SliderId::GpuMem));
            if !self.gpu_dirty && !ignore_gpu && !dragging_gpu {
                self.gpu_draft_core = self.snap.gpu.requested.core_mhz;
                self.gpu_draft_mem = self.snap.gpu.requested.mem_mhz;
            }
        }
        self.invalidate();
    }

    fn push_history(&mut self, s: &Snapshot) {
        let p = history_from_snapshot(s);
        self.history.push_back(p);
        while self.history.len() > 7200 {
            self.history.pop_front();
        }
    }

    /// Only used by the documented `--demo-history N` screenshot mode.
    fn seed_demo_history(&mut self, s: &Snapshot) {
        self.history.clear();
        let n = self.args.demo_history.max(2);
        let latest = history_from_snapshot(s);
        let cpu_base = latest.cpu_temp.unwrap_or(62.0).clamp(48.0, 82.0);
        let gpu_base = latest.gpu_temp.unwrap_or(58.0).clamp(46.0, 78.0);
        let rpm0 = latest.fan_rpms.first().copied().unwrap_or(2900).max(1200);
        let rpm1 = latest.fan_rpms.get(1).copied().unwrap_or(rpm0).max(1200);
        for i in 0..n {
            let f = i as f32 / (n - 1) as f32;
            let taper = 1.0 - f;
            let wave = (i as f32 * 0.19).sin();
            let wave2 = (i as f32 * 0.071 + 0.8).sin();
            let cpu = cpu_base + taper * (-8.0 + wave * 3.8) + wave2 * 1.1 * (1.0 - f * 0.3);
            let gpu = gpu_base + taper * (-9.0 + wave2 * 4.4) + wave * 1.2 * (1.0 - f * 0.4);
            let mut rpms = Vec::new();
            for (k, base) in [rpm0, rpm1].iter().enumerate() {
                let t = (f + (k as f32) * 0.08).clamp(0.0, 1.0);
                let val =
                    *base as f32 * (0.66 + 0.34 * t + 0.035 * (i as f32 * 0.23 + k as f32).sin());
                rpms.push(val.max(0.0) as u32);
            }
            let d0 = (36.0 + 24.0 * f + wave * 1.5).clamp(30.0, 100.0) as u8;
            let d1 = (33.0 + 20.0 * f + wave2 * 1.5).clamp(30.0, 100.0) as u8;
            let targets = if s.caps.fans.len() >= 2 {
                vec![d0, d1]
            } else {
                vec![d0]
            };
            let age = (n - i) as u64;
            let h = HistoryPoint {
                t_ms: s.uptime_ms.saturating_sub(age * 1000),
                wall_ms: s.wall_ms.saturating_sub(age * 1000),
                sample_time: clock_from_ms(s.wall_ms.saturating_sub(age * 1000)),
                cpu_temp: Some(cpu.max(38.0)),
                gpu_temp: Some(gpu.max(36.0)),
                fan_rpms: rpms,
                target_duties: targets,
                cpu_usage: (28.0 + 20.0 * wave + 14.0 * f + 9.0 * wave2).clamp(3.0, 100.0),
                gpu_util: Some((34.0 + 24.0 * wave2 + 30.0 * f + 7.0 * wave).clamp(2.0, 100.0)),
                gpu_power: Some((42.0 + 58.0 * f + 11.0 * wave2).max(8.0)),
                on_ac: s.system.on_ac,
                battery_pct: s.system.battery_pct,
                profile_id: s.thermal.profile_id,
            };
            self.history.push_back(h);
        }
        // Keep the newest synthetic point aligned with the current telemetry.
        if let Some(last) = self.history.back_mut() {
            last.cpu_temp = Some(cpu_base);
            last.gpu_temp = Some(gpu_base);
            last.fan_rpms = vec![rpm0, rpm1];
            if !latest.target_duties.is_empty() {
                last.target_duties = latest.target_duties.clone();
            }
        }
        // Documentation-only visual log sample.
        let now = s.wall_ms;
        let demo_logs = [
            (
                4000,
                LogLevel::Action,
                "GaleDeck 控制线程就绪，遥测轮询间隔 1000 ms",
            ),
            (3100, LogLevel::Info, "已识别 2 路热区传感器、2 枚可控风扇"),
            (2200, LogLevel::Good, "固件热策略读取成功：0xA0 / 均衡"),
            (
                1200,
                LogLevel::Info,
                "后台配置自动发现已启用，等待下一次采样",
            ),
            (300, LogLevel::Good, "初始遥测已就绪，实时曲线开始记录"),
        ];
        for (idx, (ago, level, msg)) in demo_logs.into_iter().enumerate() {
            let at = now.saturating_sub(ago);
            let _ = idx;
            if !self.logs.iter().any(|l| l.message == msg) {
                self.logs.push_back(LogEntry {
                    time: clock_from_ms(at),
                    level,
                    message: msg.into(),
                });
            }
        }
    }

    // ---------- interaction ----------

    fn on_click(&mut self, x: f32, y: f32) {
        let Some(region) = self.hit_at(x, y) else {
            self.drag = None;
            return;
        };
        let hit = region.hit;
        if !matches!(hit, Hit::GameFocus) {
            self.game_editing = false;
        }
        match hit {
            Hit::Nav(page) => {
                self.set_page(page);
                self.log_scroll = 0;
                self.drag = None;
                self.invalidate();
            }
            Hit::ChartTab(i) => {
                self.chart_tab = i;
                self.invalidate();
            }
            Hit::LogFilter(i) => {
                self.log_filter = i;
                self.log_scroll = 0;
                self.invalidate();
            }
            Hit::Scenario(id) => {
                self.send(Command::SetScenario(id));
            }
            Hit::FanMode(mode) => {
                self.send(Command::SetFanMode(mode));
            }
            Hit::CurvePreset(i) => {
                let presets = super::theme::curve_presets();
                if let Some((name, duties)) = presets.get(i as usize) {
                    self.curve_draft = duties.to_vec();
                    self.curve_name = (*name).into();
                    self.send(Command::SetCurve {
                        duties: duties.to_vec(),
                        name: (*name).into(),
                    });
                }
            }
            Hit::ApplyCurve => {
                self.send(Command::SetCurve {
                    duties: self.curve_draft.clone(),
                    name: self.curve_name.clone(),
                });
                self.send(Command::SetFanMode(FanMode::Adaptive));
            }
            Hit::Slider(id) => {
                if matches!(id, SliderId::GpuCore | SliderId::GpuMem) && !self.snap.gpu.supported {
                    self.toast("当前设备不支持 NVIDIA 驱动调频", LogLevel::Warn);
                    return;
                }
                self.drag = Some(id);
                self.drag_range = if let SliderId::Curve(_) = id {
                    if let Some((px, _, pw, _)) = self.curve_plot {
                        (px, px + pw)
                    } else {
                        (region.x, region.x + region.w)
                    }
                } else {
                    (region.x, region.x + region.w)
                };
                unsafe {
                    SetCapture(self.hwnd);
                }
                self.update_drag(x);
            }
            Hit::ApplyManual => {
                self.send(Command::SetManualFans {
                    cpu: self.manual_draft[0],
                    gpu: self.manual_draft[1],
                });
                self.manual_dirty = false;
            }
            Hit::Refresh => {
                self.send(Command::Refresh);
                self.toast("已请求立即刷新遥测", LogLevel::Action);
            }
            Hit::ThemeCycle => {
                let next = super::theme::ThemeId::parse(&self.snap.theme).next();
                self.send(Command::SetTheme(next.key().to_string()));
                self.toast(format!("外观主题：{}", next.name()), LogLevel::Action);
                self.invalidate();
            }
            Hit::Restore => {
                self.send(Command::Restore);
            }
            Hit::Export => {
                let name = format!("galedeck-telemetry-{}.csv", unix_ms());
                let path = self.paths.exports_dir().join(name);
                self.send(Command::ExportCsv { path });
            }
            Hit::OpenData => {
                let _ = self.paths.ensure();
                let _ = std::process::Command::new("explorer")
                    .arg(&self.paths.base)
                    .spawn();
            }
            Hit::Telemetry => {
                let on = !self.snap.telemetry_log;
                self.send(Command::SetTelemetry(on));
                self.toast(
                    if on {
                        "遥测日志记录已开启"
                    } else {
                        "遥测日志记录已暂停"
                    },
                    LogLevel::Action,
                );
            }
            Hit::ClearLogs => {
                self.logs.clear();
                self.log_scroll = 0;
                self.toast("已清空当前日志视图", LogLevel::Info);
                self.invalidate();
            }
            Hit::AutoMain => {
                let to = !self.snap.auto_enabled;
                self.send(Command::SetAuto {
                    enabled: to,
                    game: self.snap.auto_game,
                    battery: self.snap.auto_battery,
                });
            }
            Hit::AutoGame => {
                self.send(Command::SetAuto {
                    enabled: self.snap.auto_enabled,
                    game: !self.snap.auto_game,
                    battery: self.snap.auto_battery,
                });
            }
            Hit::AutoBattery => {
                self.send(Command::SetAuto {
                    enabled: self.snap.auto_enabled,
                    game: self.snap.auto_game,
                    battery: !self.snap.auto_battery,
                });
            }
            Hit::PowerLink => {
                self.send(Command::SetPowerLink(!self.snap.power_link));
            }
            Hit::PowerPreset(i) => {
                let presets = [ScenarioId::Quiet, ScenarioId::Balanced, ScenarioId::GMode];
                if let Some(Some(p)) = presets.get(i as usize).map(|s| s.power()) {
                    self.power_draft = p.clamped();
                    self.power_dirty = true;
                    self.power_ignore_until = None;
                    self.invalidate();
                }
            }
            Hit::BoostAc(v) => {
                self.ensure_power_draft();
                self.power_draft.boost_ac = v;
                self.power_dirty = true;
                self.invalidate();
            }
            Hit::BoostDc(v) => {
                self.ensure_power_draft();
                self.power_draft.boost_dc = v;
                self.power_dirty = true;
                self.invalidate();
            }
            Hit::ApplyPower => {
                self.power_draft = self.power_draft.clone().clamped();
                self.power_dirty = false;
                self.power_ignore_until = Some(Instant::now() + Duration::from_millis(2000));
                self.send(Command::ApplyPower(self.power_draft.clone()));
            }
            Hit::ResetPower => {
                self.power_draft = self.snap.power.clone();
                self.power_dirty = false;
                self.power_ignore_until = Some(Instant::now() + Duration::from_millis(800));
                self.toast("已还原为最后一次下发的调校值", LogLevel::Info);
                self.invalidate();
            }
            Hit::ToggleGpu => {
                if !self.snap.gpu.supported {
                    self.toast("当前设备不支持 NVIDIA 驱动调频", LogLevel::Warn);
                    return;
                }
                let enable = !self.snap.gpu.enabled;
                self.gpu_dirty = false;
                self.gpu_ignore_until = Some(Instant::now() + Duration::from_millis(1400));
                self.send(Command::ApplyGpuTuning {
                    enabled: enable,
                    core_mhz: self.gpu_draft_core,
                    mem_mhz: self.gpu_draft_mem,
                });
            }
            Hit::ApplyGpu => {
                if !self.snap.gpu.supported {
                    self.toast("当前设备不支持 NVIDIA 驱动调频", LogLevel::Warn);
                    return;
                }
                self.gpu_dirty = false;
                self.gpu_ignore_until = Some(Instant::now() + Duration::from_millis(1800));
                self.send(Command::ApplyGpuTuning {
                    enabled: true,
                    core_mhz: self.gpu_draft_core,
                    mem_mhz: self.gpu_draft_mem,
                });
            }
            Hit::ResetGpu => {
                if !self.snap.gpu.supported {
                    return;
                }
                self.gpu_draft_core = self.snap.gpu.requested.core_mhz;
                self.gpu_draft_mem = self.snap.gpu.requested.mem_mhz;
                self.gpu_dirty = false;
                self.toast("已还原 GPU 草稿为当前保存值", LogLevel::Info);
                self.invalidate();
            }
            Hit::CleanMemory => {
                if self.snap.memory.supported {
                    self.send(Command::CleanMemory);
                } else {
                    self.toast("当前环境无法读取物理内存", LogLevel::Warn);
                }
            }
            Hit::MemoryAuto => {
                self.send(Command::SetMemoryAuto(!self.snap.memory.auto_enabled));
            }
            Hit::MemoryThreshold(pct) => {
                self.send(Command::SetMemoryThreshold(pct));
            }
            Hit::MemoryInterval(minutes) => {
                self.send(Command::SetMemoryInterval(minutes));
            }
            Hit::MemoryScope(index) => {
                if let Some(scope) = crate::memory::SCOPES.get(index) {
                    let next = self.snap.memory.mask ^ scope.mask();
                    if next & crate::memory::MASK_ALL == 0 {
                        self.toast("至少保留一个内存清理范围", LogLevel::Warn);
                    } else {
                        self.send(Command::SetMemoryMask(next));
                    }
                }
            }
            Hit::WinMin => unsafe {
                let _ = ShowWindow(self.hwnd, SW_MINIMIZE);
            },
            Hit::WinMax => unsafe {
                if IsZoomed(self.hwnd).as_bool() {
                    let _ = ShowWindow(self.hwnd, SW_RESTORE);
                } else {
                    let _ = ShowWindow(self.hwnd, SW_MAXIMIZE);
                }
            },
            Hit::WinClose => {
                self.request_close();
            }
            Hit::ExportPreset => {
                let _ = self.paths.exports_dir();
                let name = format!("GaleDeck-preset-{}.galedeck.ini", unix_ms());
                if let Some(path) = self.file_dialog(true, &name, "导出 GaleDeck 可移植预设")
                {
                    self.send(Command::ExportPreset { path });
                }
            }
            Hit::ImportPreset => {
                if let Some(path) = self.file_dialog(false, "", "导入 GaleDeck 可移植预设") {
                    self.send(Command::ImportPreset { path });
                }
            }
            Hit::AutoDelay(ms) => {
                self.send(Command::SetAutoDelay(ms));
            }
            Hit::GameFocus => {
                self.game_editing = true;
            }
            Hit::GameAdd => self.add_game_from_input(),
            Hit::GameRemove(index) => {
                if let Some(name) = self.snap.game_processes.get(index).cloned() {
                    self.send(Command::RemoveGame { name });
                }
            }
            Hit::GamePrev => {
                self.game_page = self.game_page.saturating_sub(1);
                self.invalidate();
            }
            Hit::GameNext => {
                let last = self.snap.game_processes.len().saturating_sub(1) / GAMES_PER_PAGE;
                self.game_page = (self.game_page + 1).min(last);
                self.invalidate();
            }
            Hit::ToggleTray => {
                self.send(Command::SetCloseToTray(!self.snap.close_to_tray));
            }
        }
    }

    fn add_game_from_input(&mut self) {
        let name = self.game_input.trim().to_string();
        if name.is_empty() {
            return;
        }
        if name.chars().count() > 120 {
            self.toast(
                "进程名过长，请填写 120 个字符以内的游戏可执行文件名",
                LogLevel::Warn,
            );
            return;
        }
        self.send(Command::AddGame { name });
        self.game_input.clear();
        self.game_editing = true;
        self.invalidate();
    }

    fn file_dialog(&self, save: bool, default_name: &str, title: &str) -> Option<PathBuf> {
        let mut buffer: Vec<u16> = default_name
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        buffer.resize(32768, 0);
        let filter: Vec<u16> = "GaleDeck 预设 (*.ini)\0*.ini\0所有文件 (*.*)\0*.*\0\0"
            .encode_utf16()
            .collect();
        let initial = self.paths.exports_dir();
        let initial_w = wide_null(&initial.to_string_lossy());
        let title_w = wide_null(title);
        let mut ofn = OPENFILENAMEW {
            lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: self.hwnd,
            lpstrFilter: PCWSTR(filter.as_ptr()),
            nFilterIndex: 1,
            lpstrFile: windows::core::PWSTR(buffer.as_mut_ptr()),
            nMaxFile: buffer.len() as u32,
            lpstrInitialDir: PCWSTR(initial_w.as_ptr()),
            lpstrTitle: PCWSTR(title_w.as_ptr()),
            lpstrDefExt: PCWSTR::null(),
            Flags: if save {
                OFN_EXPLORER | OFN_PATHMUSTEXIST | OFN_OVERWRITEPROMPT | OFN_HIDEREADONLY
            } else {
                OFN_EXPLORER | OFN_PATHMUSTEXIST | OFN_FILEMUSTEXIST | OFN_HIDEREADONLY
            },
            ..Default::default()
        };
        // Keep the extension buffer alive across the API call.
        let ext = wide_null("ini");
        ofn.lpstrDefExt = PCWSTR(ext.as_ptr());
        let ok = unsafe {
            if save {
                GetSaveFileNameW(&mut ofn).as_bool()
            } else {
                GetOpenFileNameW(&mut ofn).as_bool()
            }
        };
        if !ok {
            return None;
        }
        let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
        Some(PathBuf::from(String::from_utf16_lossy(&buffer[..end])))
    }

    fn ensure_power_draft(&mut self) {
        if !self.power_dirty {
            self.power_draft = self.snap.power.clone();
            self.power_dirty = true;
        }
    }

    fn update_drag(&mut self, x: f32) {
        let Some(id) = self.drag else { return };
        let (l, r) = self.drag_range;
        let span = (r - l).max(1.0);
        let t = ((x - l) / span).clamp(0.0, 1.0);
        match id {
            SliderId::ManualCpu => {
                self.manual_draft[0] =
                    (MIN_USER_FAN as f32 + t * (100 - MIN_USER_FAN) as f32).round() as u8;
                self.manual_dirty = true;
            }
            SliderId::ManualGpu => {
                self.manual_draft[1] =
                    (MIN_USER_FAN as f32 + t * (100 - MIN_USER_FAN) as f32).round() as u8;
                self.manual_dirty = true;
            }
            SliderId::Curve(i) => {
                if i < self.curve_draft.len() {
                    self.curve_draft[i] =
                        (MIN_USER_FAN as f32 + t * (100 - MIN_USER_FAN) as f32).round() as u8;
                    self.curve_name = "自定义".into();
                }
            }
            SliderId::EppAc => {
                self.ensure_power_draft();
                self.power_draft.epp_ac = (t * 100.0).round() as u32;
            }
            SliderId::EppDc => {
                self.ensure_power_draft();
                self.power_draft.epp_dc = (t * 100.0).round() as u32;
            }
            SliderId::MaxAc => {
                self.ensure_power_draft();
                self.power_draft.max_ac = (25.0 + t * 75.0).round() as u32;
            }
            SliderId::MaxDc => {
                self.ensure_power_draft();
                self.power_draft.max_dc = (25.0 + t * 75.0).round() as u32;
            }
            SliderId::GpuCore => {
                self.gpu_draft_core = (GPU_CORE_MIN_MHZ as f32
                    + t * (GPU_CORE_MAX_MHZ - GPU_CORE_MIN_MHZ) as f32)
                    .round() as i32;
                self.gpu_dirty = true;
            }
            SliderId::GpuMem => {
                self.gpu_draft_mem = (GPU_MEM_MIN_MHZ as f32
                    + t * (GPU_MEM_MAX_MHZ - GPU_MEM_MIN_MHZ) as f32)
                    .round() as i32;
                self.gpu_dirty = true;
            }
        }
        self.invalidate();
    }

    fn end_drag(&mut self) {
        if let Some(id) = self.drag.take() {
            unsafe {
                let _ = ReleaseCapture();
            }
            if let SliderId::Curve(_) = id {
                let duties = self.curve_draft.clone();
                let name = self.curve_name.clone();
                self.send(Command::SetCurve { duties, name });
            }
            self.invalidate();
        }
    }

    fn on_wheel(&mut self, delta: i16) {
        if self.page == Page::Diagnostics {
            let filtered_len = self
                .logs
                .iter()
                .filter(|entry| log_matches_filter(self.log_filter, entry.level))
                .count();
            if delta < 0 {
                self.log_scroll = (self.log_scroll + 1).min(filtered_len.saturating_sub(1));
            } else if delta > 0 {
                self.log_scroll = self.log_scroll.saturating_sub(1);
            }
            self.invalidate();
        }
    }

    // ---------- message handling ----------

    fn handle_message(&mut self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
        match msg {
            WM_NCCALCSIZE => {
                if wparam.0 != 0 {
                    Some(LRESULT(0))
                } else {
                    None
                }
            }
            WM_NCHITTEST => Some(self.hit_test(lparam)),
            WM_GETMINMAXINFO => {
                unsafe {
                    let mmi = &mut *(lparam.0 as *mut MINMAXINFO);
                    let monitor = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
                    let mut mi = MONITORINFO {
                        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                        ..Default::default()
                    };
                    if GetMonitorInfoW(monitor, &mut mi).as_bool() {
                        mmi.ptMaxPosition.x = mi.rcWork.left - mi.rcMonitor.left;
                        mmi.ptMaxPosition.y = mi.rcWork.top - mi.rcMonitor.top;
                        mmi.ptMaxSize.x = mi.rcWork.right - mi.rcWork.left;
                        mmi.ptMaxSize.y = mi.rcWork.bottom - mi.rcWork.top;
                    }
                    let work_w = (mi.rcWork.right - mi.rcWork.left).max(1);
                    let work_h = (mi.rcWork.bottom - mi.rcWork.top).max(1);
                    // On 125%/150% panels the physical minimum grows with DPI.
                    // Clamp it to the usable desktop so high-DPI laptops remain resizable.
                    mmi.ptMinTrackSize.x = ((1120.0 * self.scale).round() as i32).min(work_w);
                    mmi.ptMinTrackSize.y = ((720.0 * self.scale).round() as i32).min(work_h);
                }
                Some(LRESULT(0))
            }
            WM_SIZE => {
                let px_w = (lparam.0 & 0xFFFF) as i32;
                let px_h = ((lparam.0 >> 16) & 0xFFFF) as i32;
                if px_w > 0 && px_h > 0 {
                    // Win32 reports physical client pixels. Layout is authored in
                    // logical DIPs, while Canvas maps it onto a native-res bitmap.
                    self.canvas_w = ((px_w as f32) / self.scale).round().max(1.0) as i32;
                    self.canvas_h = ((px_h as f32) / self.scale).round().max(1.0) as i32;
                }
                self.invalidate();
                Some(LRESULT(0))
            }
            WM_DPICHANGED => {
                let dpi = (wparam.0 & 0xFFFF) as u32;
                if dpi > 0 {
                    self.scale = (dpi as f32 / 96.0).clamp(0.5, 4.0);
                }
                unsafe {
                    let suggested = &*(lparam.0 as *const RECT);
                    let _ = SetWindowPos(
                        self.hwnd,
                        None,
                        suggested.left,
                        suggested.top,
                        suggested.right - suggested.left,
                        suggested.bottom - suggested.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                self.invalidate();
                Some(LRESULT(0))
            }
            WM_GETICON => None,
            WM_ERASEBKGND => Some(LRESULT(1)),
            WM_PAINT => {
                unsafe {
                    let mut ps = PAINTSTRUCT::default();
                    let hdc = BeginPaint(self.hwnd, &mut ps);
                    let w = self.canvas_w.max(1);
                    let h = self.canvas_h.max(1);
                    if let Some(mut canvas) = Canvas::new_scaled(w, h, self.scale) {
                        self.render(&mut canvas);
                        canvas.present(hdc);
                    }
                    let _ = EndPaint(self.hwnd, &ps);
                }
                Some(LRESULT(0))
            }
            WM_TIMER => {
                self.process_worker();
                self.timer_tick();
                Some(LRESULT(0))
            }
            WM_MOUSEMOVE => {
                let x = (lparam.0 & 0xFFFF) as i16 as f32 / self.scale;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / self.scale;
                if self.drag.is_some() {
                    self.update_drag(x);
                } else {
                    let h = self.hit_at(x, y).map(|r| r.hit);
                    if h != self.hover {
                        self.hover = h;
                        self.invalidate();
                    }
                }
                Some(LRESULT(0))
            }
            WM_LBUTTONDOWN => {
                let x = (lparam.0 & 0xFFFF) as i16 as f32 / self.scale;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / self.scale;
                // Sliders already have drag/pressed visual states of their own;
                // avoid painting a second overlay over the track and thumb.
                self.click_flash = self
                    .hit_at(x, y)
                    .filter(|region| !matches!(region.hit, Hit::Slider(_)))
                    .map(|region| (region, Instant::now()));
                self.on_click(x, y);
                self.invalidate();
                Some(LRESULT(0))
            }
            WM_LBUTTONUP => {
                self.end_drag();
                Some(LRESULT(0))
            }
            WM_MOUSEWHEEL => {
                let delta = ((wparam.0 >> 16) & 0xFFFF) as i16;
                self.on_wheel(delta);
                Some(LRESULT(0))
            }
            WM_KEYDOWN => {
                let key = wparam.0 as u32;
                if self.game_editing {
                    match key {
                        0x74 => self.send(Command::Refresh),
                        0x1B => {
                            self.game_editing = false;
                            self.invalidate();
                        }
                        // Let WM_CHAR handle digits, backspace and Enter. Global
                        // number shortcuts must never steal game process names.
                        _ => return None,
                    }
                    return Some(LRESULT(0));
                }
                match key {
                    0x74 => self.send(Command::Refresh),
                    0x31 => {
                        self.set_page(Page::Dashboard);
                    }
                    0x32 => {
                        self.set_page(Page::Cooling);
                    }
                    0x33 => {
                        self.set_page(Page::Scenarios);
                    }
                    0x34 => {
                        self.set_page(Page::Tuning);
                    }
                    0x35 => {
                        self.set_page(Page::Diagnostics);
                    }
                    0x36 => {
                        self.set_page(Page::Rules);
                    }
                    0x37 => {
                        self.set_page(Page::Memory);
                    }
                    0x1B => {
                        self.drag = None;
                        self.hover = None;
                    }
                    _ => {}
                }
                self.invalidate();
                Some(LRESULT(0))
            }
            WM_CREATE => {
                unsafe {
                    let taskbar = wide_null("TaskbarCreated");
                    self.taskbar_msg = RegisterWindowMessageW(PCWSTR(taskbar.as_ptr()));
                }
                if !self.args.simulate {
                    self.tray_add();
                }
                Some(LRESULT(0))
            }
            WM_CHAR => {
                if !self.game_editing {
                    return None;
                }
                let code = wparam.0 as u32;
                match code {
                    8 => {
                        self.game_input.pop();
                    }
                    13 => self.add_game_from_input(),
                    27 => self.game_editing = false,
                    c if c >= 32 && c != 127 => {
                        if self.game_input.chars().count() < 120 {
                            if let Some(ch) = char::from_u32(c) {
                                self.game_input.push(ch);
                            }
                        }
                    }
                    _ => {}
                }
                self.invalidate();
                Some(LRESULT(0))
            }
            WM_CLOSE => {
                self.request_close();
                Some(LRESULT(0))
            }
            WM_COMMAND => {
                let id = (wparam.0 & 0xFFFF) as u32;
                if (1001..=1003).contains(&id) {
                    self.handle_tray_command(id);
                }
                Some(LRESULT(0))
            }
            WM_DESTROY => {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), 1);
                    self.tray_delete();
                    PostQuitMessage(0);
                }
                Some(LRESULT(0))
            }
            _ if msg == WM_APP + 1 => {
                let event = lparam.0 as u32;
                if event == WM_LBUTTONUP || event == WM_LBUTTONDBLCLK {
                    self.restore_from_tray();
                } else if event == WM_RBUTTONUP || event == WM_CONTEXTMENU {
                    self.show_tray_menu();
                }
                Some(LRESULT(0))
            }
            _ if msg == self.taskbar_msg && msg != 0 => {
                // Explorer restarted: re-register the icon without disturbing control.
                self.tray_add();
                Some(LRESULT(0))
            }
            _ => None,
        }
    }

    fn hit_test(&self, lparam: LPARAM) -> LRESULT {
        unsafe {
            let mut rc = RECT::default();
            if GetWindowRect(self.hwnd, &mut rc).is_err() {
                return LRESULT(1);
            }
            let sx = (lparam.0 & 0xFFFF) as i16 as i32;
            let sy = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
            if !IsZoomed(self.hwnd).as_bool() {
                let border = ((7.0 * self.scale).round() as i32).max(4);
                let left = sx < rc.left + border;
                let right = sx >= rc.right - border;
                let top = sy < rc.top + border;
                let bottom = sy >= rc.bottom - border;
                if top && left {
                    return LRESULT(13);
                }
                if top && right {
                    return LRESULT(14);
                }
                if bottom && left {
                    return LRESULT(16);
                }
                if bottom && right {
                    return LRESULT(17);
                }
                if left {
                    return LRESULT(10);
                }
                if right {
                    return LRESULT(11);
                }
                if top {
                    return LRESULT(12);
                }
                if bottom {
                    return LRESULT(15);
                }
            }
            let cx = sx - rc.left;
            let cy = sy - rc.top;
            let local_x = cx as f32 / self.scale;
            let local_y = cy as f32 / self.scale;
            let window_w = (rc.right - rc.left) as f32 / self.scale;
            if self.drag.is_none()
                && is_caption_drag_point(&self.regions, local_x, local_y, window_w)
            {
                return LRESULT(2);
            }
            LRESULT(1)
        }
    }

    fn timer_tick(&mut self) {
        if !self.args.simulate
            && !self.tray_added
            && self
                .tray_retry_at
                .is_none_or(|deadline| Instant::now() >= deadline)
        {
            self.tray_retry_at = Some(Instant::now() + Duration::from_millis(500));
            self.tray_add();
        }
        if let Some(deadline) = self.quit_deadline {
            if Instant::now() >= deadline && !self.hwnd.0.is_null() {
                self.tray_delete();
                unsafe {
                    let _ = DestroyWindow(self.hwnd);
                }
                return;
            }
        }
        if self.quitting {
            return;
        }
        let elapsed = self.started.elapsed();
        if !self.action_sent {
            if let Some(action) = self.args.demo_action.clone() {
                if self.synced_once && elapsed >= Duration::from_millis(320) {
                    self.action_sent = true;
                    let cmds = demo_commands(&action);
                    for cmd in cmds {
                        self.send(cmd);
                    }
                }
            } else {
                self.action_sent = true;
            }
        }
        if let Some(limit) = self.args.exit_after_ms {
            if elapsed >= Duration::from_millis(limit) && !self.screenshot_done {
                if let Some(path) = self.args.screenshot.clone() {
                    self.take_screenshot(&path);
                    self.screenshot_done = true;
                }
                self.request_quit();
            }
        }
        if self.animation_active() {
            self.invalidate();
        } else if self.fan_animation_due()
            && self.last_fan_frame.elapsed() >= Duration::from_millis(65)
        {
            self.last_fan_frame = Instant::now();
            self.invalidate();
        }
    }

    fn take_screenshot(&mut self, path: &PathBuf) {
        let w = self.canvas_w.max(1);
        let h = self.canvas_h.max(1);
        // Render through an independent canvas so this can run outside WM_PAINT.
        if let Some(mut canvas) = Canvas::new_scaled(w, h, self.scale) {
            self.render(&mut canvas);
            if let Err(e) = canvas.save_png(path) {
                eprintln!("galedeck screenshot error: {e}");
            } else {
                eprintln!("galedeck screenshot saved: {}", path.display());
            }
        } else {
            eprintln!("galedeck screenshot error: cannot create canvas {w}x{h}");
        }
    }
}

#[allow(dead_code)]
fn drag_of(hit: Hit) -> Option<SliderId> {
    if let Hit::Slider(id) = hit {
        Some(id)
    } else {
        None
    }
}

const TITLE_DRAG_HEIGHT: f32 = 58.0;
const TITLE_DRAG_LEFT_RESERVED: f32 = 250.0;
const TITLE_DRAG_RIGHT_RESERVED: f32 = 220.0;

fn region_at(regions: &[Region], x: f32, y: f32) -> Option<Region> {
    regions
        .iter()
        .rev()
        .find(|r| x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h)
        .cloned()
}

fn is_caption_drag_point(regions: &[Region], x: f32, y: f32, window_w: f32) -> bool {
    if region_at(regions, x, y).is_some() {
        return false;
    }
    y < TITLE_DRAG_HEIGHT
        && x > TITLE_DRAG_LEFT_RESERVED
        && x < window_w - TITLE_DRAG_RIGHT_RESERVED
}

fn curve_name_for(curve: &[u8]) -> String {
    if curve == CURVE_QUIET {
        "静音".into()
    } else if curve == CURVE_BALANCED {
        "正常".into()
    } else if curve == CURVE_PERFORMANCE {
        "强冷".into()
    } else {
        "自定义".into()
    }
}

fn history_from_snapshot(s: &Snapshot) -> HistoryPoint {
    let cpu_temp = s
        .caps
        .sensors
        .iter()
        .find(|x| x.label.to_ascii_lowercase().contains("cpu") || x.label.contains("处理器"))
        .and_then(|info| s.thermal.sensor(info.id))
        .or_else(|| s.thermal.sensors.iter().find_map(|x| x.celsius));
    let gpu_temp = s
        .caps
        .sensors
        .iter()
        .find(|x| {
            let l = x.label.to_ascii_lowercase();
            l.contains("gpu") || l.contains("graphics") || x.label.contains("显卡")
        })
        .and_then(|info| s.thermal.sensor(info.id))
        .or_else(|| s.system.gpu.as_ref().and_then(|g| g.temp_c));
    HistoryPoint {
        t_ms: s.uptime_ms,
        wall_ms: s.wall_ms,
        sample_time: clock_from_ms(s.wall_ms),
        cpu_temp,
        gpu_temp,
        fan_rpms: s.thermal.fans.iter().filter_map(|f| f.rpm).collect(),
        target_duties: s.targets.iter().map(|t| t.percent).collect(),
        cpu_usage: s.system.cpu_usage_pct,
        gpu_util: s.system.gpu.as_ref().and_then(|g| g.util_pct),
        gpu_power: s.system.gpu.as_ref().and_then(|g| g.power_w),
        on_ac: s.system.on_ac,
        battery_pct: s.system.battery_pct,
        profile_id: s.thermal.profile_id,
    }
}

fn placeholder_snapshot() -> Snapshot {
    let mut backend = MockBackend::new();
    let caps = backend.probe().unwrap_or(DeviceCapabilities {
        vendor: "Dell".into(),
        model: "Dell G Series".into(),
        bios: "1.0.0".into(),
        backend: "mock".into(),
        admin: false,
        thermal_api: false,
        power_api: false,
        fans: vec![],
        sensors: vec![],
        profiles: vec![],
        balanced_profile: BALANCED_PROFILE,
        gmode_profile: Some(G_MODE_PROFILE),
        power_read_error: None,
        notes: vec![],
    });
    let thermal = ThermalReading {
        profile_id: caps.balanced_profile,
        fans: vec![],
        sensors: vec![],
    };
    let power = PowerSettings::default();
    Snapshot {
        seq: 0,
        wall_ms: unix_ms(),
        uptime_ms: 0,
        caps,
        thermal,
        system: SystemSample::default(),
        power: power.clone(),
        active_scenario: None,
        fan_mode: FanMode::Firmware,
        targets: vec![],
        owned: false,
        telemetry_ok: false,
        error: None,
        latency_ms: 0,
        auto_enabled: false,
        auto_game: true,
        auto_battery: true,
        power_link: true,
        curve: CURVE_BALANCED.to_vec(),
        manual: vec![58, 58],
        telemetry_log: false,
        rollback_available: false,
        fan_alert: None,
        fan_verified: false,
        auto_pending: None,
        close_to_tray: true,
        game_processes: Vec::new(),
        auto_delay_ms: 3000,
        gpu: GpuTuning {
            supported: true,
            enabled: true,
            ..GpuTuning::default()
        },
        smart: None,
        notice: None,
        control_mode: crate::policy::ControlMode::Manual,
        theme: "cool".into(),
        memory: crate::memory::MemoryStatus::default(),
    }
}

fn demo_commands(action: &str) -> Vec<Command> {
    match action.trim().to_ascii_lowercase().as_str() {
        "gmode" | "g-mode" | "g" => vec![Command::SetScenario(ScenarioId::GMode)],
        "balanced" | "profile" | "home" => vec![Command::SetScenario(ScenarioId::Balanced)],
        "quiet" => vec![Command::SetScenario(ScenarioId::Quiet)],
        "smart" | "saver" => vec![Command::SetScenario(ScenarioId::Smart)],
        "curve" => vec![
            Command::SetCurve {
                duties: CURVE_BALANCED.to_vec(),
                name: "正常".into(),
            },
            Command::SetFanMode(FanMode::Adaptive),
        ],
        "manual" => vec![Command::SetManualFans { cpu: 66, gpu: 58 }],
        "auto" => vec![Command::SetScenario(ScenarioId::Smart)],
        "theme-red" | "crimson" => vec![Command::SetTheme("crimson".into())],
        "theme-ember" | "ember" => vec![Command::SetTheme("ember".into())],
        "theme-cool" | "cool" => vec![Command::SetTheme("cool".into())],
        "telemetry" => vec![Command::SetTelemetry(true)],
        "memory" | "memclean" => vec![Command::CleanMemory],
        "memory-auto" => vec![Command::SetMemoryAuto(true)],
        "powerlink" => vec![Command::SetPowerLink(true)],
        "powertune" => vec![Command::ApplyPower(PowerSettings {
            boost_ac: 5,
            boost_dc: 2,
            epp_ac: 12,
            epp_dc: 70,
            max_ac: 100,
            max_dc: 75,
        })],
        "powertunedc" => vec![Command::ApplyPower(PowerSettings {
            boost_ac: 4,
            boost_dc: 5,
            epp_ac: 8,
            epp_dc: 15,
            max_ac: 100,
            max_dc: 100,
        })],
        "gpu" | "gtuned" => vec![Command::ApplyGpuTuning {
            enabled: true,
            core_mhz: 120,
            mem_mhz: 300,
        }],
        _ => vec![],
    }
}

fn wide_null(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        let cs = &*(lparam.0 as *const CREATESTRUCTW);
        let app = cs.lpCreateParams as *mut App;
        if app.is_null() {
            return LRESULT(0);
        }
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, app as isize);
        (*app).hwnd = hwnd;
        return LRESULT(1);
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut App;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let app = &mut *ptr;
    if let Some(res) = app.handle_message(msg, wparam, lparam) {
        res
    } else {
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

/// Angular speed (degrees/second) for a fan speed. Stopped fans stay still;
/// higher RPM spins faster with a 5000 RPM saturation for a calm visual range.
pub(crate) fn fan_speed_deg_per_sec(rpm: u32) -> f32 {
    if rpm < 100 {
        0.0
    } else {
        65.0 + (rpm as f32 / 5000.0).clamp(0.0, 1.0) * 470.0
    }
}

/// Deterministic blade angle used by both the live UI and unit tests.
pub(crate) fn fan_angle_for(rpm: u32, slot: usize, reduced_motion: bool, elapsed_s: f32) -> f32 {
    if reduced_motion {
        return 0.0;
    }
    let speed = fan_speed_deg_per_sec(rpm);
    if speed <= 0.0 {
        return 0.0;
    }
    ((elapsed_s * speed) + slot as f32 * 37.0) % 360.0
}

fn should_prompt_pending_restore(simulate: bool, screenshot: bool, has_rollback: bool) -> bool {
    !simulate && !screenshot && has_rollback
}

fn confirm_restore_pending_rollback() -> bool {
    let text: Vec<u16> = "检测到上一次接管尚未交还的硬件基线。\n\n\
        可能原因：GaleDeck 上次异常退出，或命令行客户端曾修改风扇、CPU 电源或 GPU 偏移。\n\n\
        选择“是”立即恢复接管前的热策略、风扇、电源与 GPU 偏移；\n\
        选择“否”保留当前状态，稍后可在界面中手动恢复。"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let caption: Vec<u16> = "GaleDeck · 发现未恢复的硬件状态"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let result = unsafe {
        MessageBoxW(
            None,
            PCWSTR(text.as_ptr()),
            PCWSTR(caption.as_ptr()),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
        )
    };
    result == IDYES
}

pub fn run(args: GuiArgs) -> Result<(), String> {
    let simulate = args.simulate;
    // Opt into per-monitor DPI awareness *before* creating any window or
    // querying desktop metrics. The manifest can only express system awareness;
    // the runtime opt-in also handles moving between mixed-DPI displays.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let paths = if let Some(dir) = &args.data_dir {
        AppPaths::from_base(dir.clone())
    } else if simulate {
        AppPaths::from_base(
            std::env::temp_dir().join(format!("galedeck-gui-{}", std::process::id())),
        )
    } else {
        AppPaths::default_dir()
    };
    let pending_rollback = should_prompt_pending_restore(
        simulate,
        args.screenshot.is_some(),
        Rollback::load(&paths).is_some(),
    );
    let backend: Box<dyn Backend> = if simulate {
        Box::new(MockBackend::new())
    } else {
        Box::new(RealBackend::new()?)
    };
    let worker = spawn_worker(backend, paths.clone());
    if pending_rollback && confirm_restore_pending_rollback() {
        let _ = worker.send(Command::Restore);
    }
    unsafe {
        let hinstance = GetModuleHandleW(None).map_err(|e| format!("GetModuleHandleW: {e}"))?;
        let class_name: Vec<u16> = "GaleDeckNativeWindow"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut wc: WNDCLASSEXW = std::mem::zeroed();
        wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32;
        wc.style = CS_HREDRAW | CS_VREDRAW | CS_DBLCLKS;
        wc.lpfnWndProc = Some(wndproc);
        wc.hInstance = hinstance.into();
        wc.hCursor = LoadCursorW(None, IDC_ARROW).unwrap_or_default();
        wc.hbrBackground = HBRUSH(std::ptr::null_mut());
        wc.lpszClassName = PCWSTR(class_name.as_ptr());
        let fallback_icon = LoadIconW(None, IDI_APPLICATION).unwrap_or_default();
        wc.hIcon = load_app_icon(
            GetSystemMetrics(SM_CXICON).max(32),
            GetSystemMetrics(SM_CYICON).max(32),
        )
        .unwrap_or(fallback_icon);
        wc.hIconSm = load_app_icon(
            GetSystemMetrics(SM_CXSMICON).max(16),
            GetSystemMetrics(SM_CYSMICON).max(16),
        )
        .unwrap_or(fallback_icon);
        if RegisterClassExW(&wc) == 0 {
            let err = GetLastError();
            if err != windows::Win32::Foundation::ERROR_CLASS_ALREADY_EXISTS {
                return Err(format!("RegisterClassExW failed: {err:?}"));
            }
        }
        // Work in physical pixels for sizing, but start from logical DIPs.
        // At 125% a 1440-DIP window gets a 1800-pixel backing surface, which is
        // then rendered directly at native resolution instead of being stretched.
        let dpi_scale = (GetDpiForSystem().max(96) as f32 / 96.0).clamp(0.75, 4.0);
        let sw = GetSystemMetrics(SM_CXSCREEN).max(1);
        let sh = GetSystemMetrics(SM_CYSCREEN).max(1);
        let mut work = RECT {
            left: 0,
            top: 0,
            right: sw,
            bottom: sh,
        };
        let primary = MonitorFromWindow(HWND::default(), MONITOR_DEFAULTTOPRIMARY);
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(primary, &mut mi).as_bool() {
            work = mi.rcWork;
        }
        let work_w = (work.right - work.left).max(1);
        let work_h = (work.bottom - work.top).max(1);
        let margin_w = (24.0 * dpi_scale).round() as i32;
        let margin_h = (48.0 * dpi_scale).round() as i32;
        let max_w = (work_w - margin_w).max((work_w * 9) / 10).max(1);
        let max_h = (work_h - margin_h).max((work_h * 9) / 10).max(1);
        let ww = ((args.width.max(1120) as f32 * dpi_scale).round() as i32).min(max_w);
        let wh = ((args.height.max(720) as f32 * dpi_scale).round() as i32).min(max_h);
        let work_cx = work.left + work_w / 2;
        let work_cy = work.top + work_h / 2;
        let x = work_cx - ww / 2;
        let y = work_cy - wh / 2;
        let title: Vec<u16> = "GaleDeck · 游匣性能中枢"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let mut app = App::new(HWND::default(), worker, paths, args.clone());
        app.scale = dpi_scale;
        let raw = Box::into_raw(Box::new(app));
        let hwnd = match CreateWindowExW(
            WINDOW_EX_STYLE(0),
            PCWSTR(class_name.as_ptr()),
            PCWSTR(title.as_ptr()),
            WS_POPUP
                | WS_THICKFRAME
                | WS_MINIMIZEBOX
                | WS_MAXIMIZEBOX
                | WS_SYSMENU
                | WS_CLIPCHILDREN,
            x,
            y,
            ww,
            wh,
            None,
            None,
            Some(hinstance.into()),
            Some(raw as *const c_void),
        ) {
            Ok(h) => h,
            Err(e) => {
                let _ = Box::from_raw(raw);
                return Err(format!("CreateWindowExW failed: {e}"));
            }
        };
        let mut app = Box::from_raw(raw);
        app.hwnd = hwnd;
        // Windows 11 DWM rounds the frameless window to match the rounded
        // cards inside. Older systems simply ignore the unknown attribute.
        let corner = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner as *const _ as *const c_void,
            std::mem::size_of_val(&corner) as u32,
        );
        // Screenshot mode is deliberately hidden: documentation and automated
        // visual checks must never steal focus or rearrange the user's desktop.
        if args.screenshot.is_none() {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = UpdateWindow(hwnd);
        }
        if !app.args.simulate {
            app.tray_add();
        }
        let _ = SetTimer(Some(hwnd), 1, 40, None);
        let mut msg = MSG::default();
        loop {
            let ret = GetMessageW(&mut msg, None, 0, 0);
            if ret.0 <= 0 {
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        drop(app);
    }
    Ok(())
}

#[cfg(test)]
mod startup_tests {
    use super::should_prompt_pending_restore;

    #[test]
    fn restore_prompt_is_reserved_for_interactive_launches_with_rollback() {
        assert!(should_prompt_pending_restore(false, false, true));
        assert!(!should_prompt_pending_restore(false, false, false));
        assert!(!should_prompt_pending_restore(true, false, true));
        assert!(!should_prompt_pending_restore(false, true, true));
    }

    #[test]
    fn topbar_action_is_client_not_caption_drag() {
        let regions = vec![super::Region {
            x: 520.0,
            y: 16.0,
            w: 96.0,
            h: 30.0,
            hit: super::Hit::ThemeCycle,
        }];
        assert!(!super::is_caption_drag_point(&regions, 560.0, 30.0, 1120.0));
        // Empty titlebar space remains draggable, and the sidebar remains interactive.
        assert!(super::is_caption_drag_point(&regions, 700.0, 30.0, 1120.0));
        assert!(!super::is_caption_drag_point(&regions, 120.0, 30.0, 1120.0));
    }

    #[test]
    fn page_regions_below_titlebar_do_not_block_dragging() {
        let regions = vec![super::Region {
            x: 520.0,
            y: 160.0,
            w: 200.0,
            h: 80.0,
            hit: super::Hit::Refresh,
        }];
        assert!(super::is_caption_drag_point(&regions, 560.0, 30.0, 1120.0));
    }
}

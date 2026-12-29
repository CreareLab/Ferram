pub mod icons;
pub mod logo;
pub mod renderer;
pub mod theme;
pub mod tray;

use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Graphics::DirectWrite::IDWriteBitmapRenderTarget;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM,
    LRESULT, POINT, RECT, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateSolidBrush, DeleteObject, EndPaint, InvalidateRect, SetBkColor,
    SetTextColor, HBRUSH, HDC, PAINTSTRUCT, SRCCOPY,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::ProcessStatus::EmptyWorkingSet;
use windows_sys::Win32::System::Threading::{CreateMutexW, GetCurrentProcess};
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    ChangeWindowMessageFilterEx, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow,
    DispatchMessageW, FindWindowW, GetClientRect, GetMessageW, GetWindowLongPtrW,
    GetWindowTextLengthW, GetWindowTextW, IsIconic, IsWindowVisible, KillTimer, LoadCursorW,
    MoveWindow, PostMessageW, PostQuitMessage, RegisterClassExW, SendMessageW,
    SetCoalescableTimer, SetCursor, SetForegroundWindow, SetWindowLongPtrW, SetWindowPos,
    SetWindowTextW, ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW, CW_USEDEFAULT,
    ES_AUTOHSCROLL, GWLP_USERDATA, HCURSOR, HICON, ICON_BIG, ICON_SMALL, IDC_ARROW, IDC_HAND,
    MINMAXINFO, MSG, MSGFLT_ALLOW, SIZE_MINIMIZED, SWP_NOACTIVATE, SWP_NOZORDER, SW_HIDE,
    SW_RESTORE, SW_SHOW, TIMERV_DEFAULT_COALESCING, WM_APP, WM_CAPTURECHANGED, WM_CLOSE,
    WM_CTLCOLOREDIT, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_GETMINMAXINFO,
    WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_PAINT,
    WM_RBUTTONUP, WM_SETCURSOR, WM_SETFONT, WM_SETICON, WM_SIZE, WM_TIMER, WNDCLASSEXW, WS_CHILD,
    WS_CLIPCHILDREN, WS_OVERLAPPEDWINDOW, WS_TABSTOP,
};

use crate::autostart::{self, AutoStartMode, StartupMigrationNotice};
use crate::config::{
    append_history, clear_history, default_exclusions, load_history, take_config_corrupt_warning,
    AppConfig, CleanHistoryEntry, COOLDOWN_MAX_SECS, COOLDOWN_MIN_SECS, INTERVAL_MAX_MINS,
    INTERVAL_MIN_MINS, REFRESH_MAX_MS, REFRESH_MIN_MS, THRESHOLD_MAX, THRESHOLD_MIN,
};
use crate::gui::icons::{draw_hugeicon, HugeIcon};
use crate::gui::logo::{create_ferram_window_icon, draw_ferram_logo};
use crate::gui::renderer::{
    apply_dwm_styling, Canvas, FontSet, PointF, RectF, RenderEngine, TextAlign,
};
use crate::gui::theme::{palette, telemetry_status_color, Color, Palette};
use crate::gui::tray::{
    NativeTray, TrayAction, WM_TRAYICON, WM_TRAY_ACTION, WM_TRAY_POPUP_CLOSED,
};
use crate::i18n::{self, tr, Language, Strings};
use crate::memory::cleaner::{run_clean_ext, CleanOptions, CleanReport};
use crate::memory::stats::MemoryStats;
use crate::memory::winapi::{is_elevated, relaunch_as_admin, to_wide_null};
use crate::memory::{format_bytes, format_bytes_signed};

const TIMER_REFRESH: usize = 1;
const WM_CLEAN_DONE: u32 = WM_APP + 20;
const WM_SHOW_EXISTING: u32 = WM_APP + 30;
const WM_AUTOSTART_EVENT: u32 = WM_APP + 40;
const THRESHOLD_HYSTERESIS_PCT: f32 = 3.0;

type PendingCleanOutput = (Result<CleanReport, String>, Option<Vec<CleanHistoryEntry>>);

enum AutostartAsyncEvent {
    Status {
        seq: u64,
        mode: AutoStartMode,
        notice: Option<StartupMigrationNotice>,
    },
    Toggled {
        seq: u64,
        disabling: bool,
        result: Result<(AutoStartMode, bool), String>,
    },
}
const WINDOW_CLASS_NAME: &str = "FerramGeistWin32Class";
const SINGLE_INSTANCE_MUTEX: &str = "Local\\FerramSingleInstanceMutex";
const IDC_EXCL_EDIT: usize = 2002;
const EM_SETCUEBANNER: u32 = 0x1501;
const MAX_CHART_POINTS: usize = 90;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Overview,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsPage {
    General,
    Memory,
    History,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SliderKind {
    Threshold,
    Cooldown,
    Interval,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PresetKind {
    Gentle,
    Balanced,
    Deep,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Action {
    SwitchTab(Tab),
    SwitchSettingsPage(SettingsPage),
    ToggleLanguage,
    SetLanguage(Language),
    SetDarkMode(bool),
    ToggleTheme,
    HideToTray,
    ElevateAdmin,
    DismissBanner,

    CleanNow,
    ApplyPreset(PresetKind),

    ToggleOptWorkingSets,
    ToggleOptKernelWs,
    ToggleOptStandby,
    ToggleOptStandbyLow,
    ToggleOptModified,
    ToggleOptFileCache,
    ToggleOptCombine,
    ToggleOptRegistry,

    ToggleAutoThreshold,
    ToggleAutoInterval,
    SliderTrack(SliderKind),
    ToggleAutostart,
    ToggleCloseToTray,
    ToggleStartMinimized,
    ToggleCleanOnStartup,

    AddExclusion,
    RemoveExclusion(String),
    ResetExclusions,

    ClearHistory,
}

#[derive(Clone)]
struct HitRegion {
    rect: RectF,
    action: Action,
}

#[derive(Clone)]
struct ChartSample {
    percent: f32,
    used_bytes: u64,
    time_label: String,
}

struct HeroBgCache {
    surface: IDWriteBitmapRenderTarget,
    w: i32,
    h: i32,
    dark_mode: bool,
    dpi: u32,
}

struct AppState {
    hwnd: HWND,
    dpi: u32,
    width: i32,
    height: i32,
    engine: Rc<RenderEngine>,
    fonts: FontSet,
    edit_bg_brush: HBRUSH,
    cursor_arrow: HCURSOR,
    cursor_hand: HCURSOR,

    surface: Option<IDWriteBitmapRenderTarget>,
    hero_bg_cache: Option<HeroBgCache>,
    buf_w: i32,
    buf_h: i32,
    is_background_mode: bool,

    excl_edit: HWND,

    tray: Option<NativeTray>,
    window_icon: HICON,
    instance_mutex: HANDLE,
    is_admin: bool,
    allow_close: bool,

    tab: Tab,
    settings_page: SettingsPage,
    config: AppConfig,
    stats: MemoryStats,
    chart: VecDeque<ChartSample>,
    history: Vec<CleanHistoryEntry>,
    autostart_mode: AutoStartMode,
    autostart_seq: u64,
    autostart_toggle_busy: bool,
    pending_autostart_event: Arc<Mutex<Option<AutostartAsyncEvent>>>,

    last_auto_threshold_clean: Option<Instant>,
    last_auto_interval_clean: Instant,
    threshold_rearmed: bool,
    threshold_backoff_level: u32,
    is_threshold_auto_clean: bool,
    slider_dirty: bool,

    is_cleaning: bool,
    pending_clean_result: Arc<Mutex<Option<PendingCleanOutput>>>,
    banner: Option<(String, bool)>,

    mouse_x: f32,
    mouse_y: f32,
    tracking_mouse: bool,
    hovered_idx: Option<usize>,
    hovered_chart_idx: Option<usize>,
    dragging_slider: Option<(SliderKind, RectF)>,
    chart_plot_rect: Option<RectF>,
    hits: Vec<HitRegion>,
    scroll_settings: i32,
    scroll_history: i32,
    max_scroll_settings: i32,
    max_scroll_history: i32,
}

impl AppState {
    fn scale(&self) -> f32 {
        self.dpi as f32 / 96.0
    }

    fn t(&self) -> &'static Strings {
        tr(self.config.language)
    }

    fn active_preset(&self) -> Option<PresetKind> {
        let o = &self.config.clean_options;
        let eq = |p: CleanOptions| {
            o.working_sets == p.working_sets
                && o.system_file_cache == p.system_file_cache
                && o.modified_page_list == p.modified_page_list
                && o.standby_list == p.standby_list
                && o.standby_list_low_priority == p.standby_list_low_priority
                && o.combine_memory_lists == p.combine_memory_lists
                && o.registry_cache == p.registry_cache
                && o.kernel_working_set_purge == p.kernel_working_set_purge
        };
        if eq(CleanOptions::gentle()) {
            Some(PresetKind::Gentle)
        } else if eq(CleanOptions::default()) {
            Some(PresetKind::Balanced)
        } else if eq(CleanOptions::deep()) {
            Some(PresetKind::Deep)
        } else {
            None
        }
    }

    fn active_mode_name(&self) -> &'static str {
        let st = self.t();
        match self.active_preset() {
            Some(PresetKind::Gentle) => st.preset_gentle,
            Some(PresetKind::Balanced) => st.preset_balanced,
            Some(PresetKind::Deep) => st.preset_deep,
            None => st.manual_mode,
        }
    }

    fn destroy_backbuffer(&mut self) {
        self.surface = None;
        self.hero_bg_cache = None;
        self.buf_w = 0;
        self.buf_h = 0;
    }

    fn configure_refresh_timer(&mut self, background: bool) {
        self.is_background_mode = background;
        let base_ms = self
            .config
            .refresh_interval_ms
            .clamp(REFRESH_MIN_MS, REFRESH_MAX_MS) as u32;
        let (interval, tolerance) = if background {
            (base_ms.max(3_000), 1_000)
        } else {
            (base_ms, TIMERV_DEFAULT_COALESCING)
        };
        unsafe {
            SetCoalescableTimer(self.hwnd, TIMER_REFRESH, interval, None, tolerance);
        }
    }

    fn compute_hovered_chart_idx(&self) -> Option<usize> {
        let plot = self.chart_plot_rect?;
        let n = self.chart.len();
        if n < 2 || plot.w <= 1.0 || !plot.contains(self.mouse_x, self.mouse_y) {
            return None;
        }
        let frac = ((self.mouse_x - plot.x) / plot.w).clamp(0.0, 1.0);
        Some(((frac * (n - 1) as f32).round() as usize).min(n - 1))
    }

    fn ensure_backbuffer(&mut self, screen_dc: HDC) -> bool {
        if self.width <= 0 || self.height <= 0 {
            return false;
        }
        if self.surface.is_some() && self.buf_w == self.width && self.buf_h == self.height {
            return true;
        }
        if let Some(ref target) = self.surface {
            if unsafe { target.Resize(self.width as u32, self.height as u32) }.is_ok() {
                self.buf_w = self.width;
                self.buf_h = self.height;
                return true;
            }
        }
        self.surface = self.engine.create_surface(screen_dc, self.width, self.height);
        if self.surface.is_some() {
            self.buf_w = self.width;
            self.buf_h = self.height;
            true
        } else {
            false
        }
    }

    fn rebuild_edit_brush(&mut self) {
        let p = palette(self.config.dark_mode);
        unsafe {
            if !self.edit_bg_brush.is_null() {
                DeleteObject(self.edit_bg_brush);
            }
            self.edit_bg_brush = CreateSolidBrush(p.elevated.colorref());
        }
    }

    fn update_edit_placeholders(&self) {
        let eh = to_wide_null(self.t().excl_hint);
        unsafe {
            SendMessageW(self.excl_edit, EM_SETCUEBANNER, 1, eh.as_ptr() as LPARAM);
        }
    }

    fn sync_child_controls(&self) {
        unsafe {
            ShowWindow(
                self.excl_edit,
                if self.tab == Tab::Settings && self.settings_page == SettingsPage::Memory {
                    SW_SHOW
                } else {
                    SW_HIDE
                },
            );
        }
    }

    fn update_window_icon(&self) {
        if !self.window_icon.is_null() {
            unsafe {
                SendMessageW(
                    self.hwnd,
                    WM_SETICON,
                    ICON_SMALL as WPARAM,
                    self.window_icon as LPARAM,
                );
                SendMessageW(
                    self.hwnd,
                    WM_SETICON,
                    ICON_BIG as WPARAM,
                    self.window_icon as LPARAM,
                );
            }
        }
    }

    fn hide_to_tray(&mut self) {
        unsafe {
            ShowWindow(self.hwnd, SW_HIDE);
        }
        self.destroy_backbuffer();
        self.configure_refresh_timer(true);
        unsafe {
            let _ = EmptyWorkingSet(GetCurrentProcess());
        }
    }

    fn release_instance_mutex(&mut self) {
        if !self.instance_mutex.is_null() {
            unsafe {
                CloseHandle(self.instance_mutex);
            }
            self.instance_mutex = std::ptr::null_mut();
        }
    }

    fn acquire_instance_mutex() -> Option<HANDLE> {
        let name = to_wide_null(SINGLE_INSTANCE_MUTEX);
        unsafe {
            let handle = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
            let err = GetLastError();
            if handle.is_null() {
                if err == ERROR_ACCESS_DENIED {
                    return None;
                }
                return Some(std::ptr::null_mut());
            }
            if err == ERROR_ALREADY_EXISTS {
                CloseHandle(handle);
                return None;
            }
            Some(handle)
        }
    }

    fn show_from_tray(&mut self) {
        self.configure_refresh_timer(false);
        if let Ok(stats) = MemoryStats::collect() {
            let now_label = chrono::Local::now().format("%H:%M:%S").to_string();
            self.chart.push_back(ChartSample {
                percent: stats.physical_percent,
                used_bytes: stats.physical_used,
                time_label: now_label,
            });
            while self.chart.len() > MAX_CHART_POINTS {
                self.chart.pop_front();
            }
            self.stats = stats;
            self.update_tray();
        }
        unsafe {
            ShowWindow(self.hwnd, SW_RESTORE);
            SetForegroundWindow(self.hwnd);
            InvalidateRect(self.hwnd, std::ptr::null(), 0);
        }
    }

    fn start_clean(
        &mut self,
        options: CleanOptions,
        trigger: &str,
        is_threshold_auto: bool,
        protect_foreground: bool,
    ) {
        if self.is_cleaning {
            return;
        }
        self.is_cleaning = true;
        self.is_threshold_auto_clean = is_threshold_auto;
        self.last_auto_interval_clean = Instant::now();
        self.banner = Some((self.t().msg_cleaning.to_string(), false));
        let hwnd_raw = self.hwnd as isize;
        let exclusions = self.config.exclusions.clone();
        let trig = trigger.to_string();
        let slot = Arc::clone(&self.pending_clean_result);

        std::thread::spawn(move || {
            let result = run_clean_ext(&options, &exclusions, &trig, protect_foreground);
            let updated_history = result
                .as_ref()
                .ok()
                .map(|r| append_history(CleanHistoryEntry::from(r)));
            if let Ok(mut guard) = slot.lock() {
                *guard = Some((result, updated_history));
            }
            unsafe {
                PostMessageW(hwnd_raw as HWND, WM_CLEAN_DONE, 0, 0);
            }
        });

        unsafe {
            InvalidateRect(self.hwnd, std::ptr::null(), 0);
        }
    }

    fn on_clean_done(&mut self) {
        self.is_cleaning = false;
        let was_threshold_auto = std::mem::replace(&mut self.is_threshold_auto_clean, false);
        let res = self.pending_clean_result.lock().ok().and_then(|mut g| g.take());
        let st = self.t();
        if let Some((result, updated_history)) = res {
            match result {
                Ok(report) => {
                    if was_threshold_auto {
                        let rearm_line =
                            self.config.auto_clean_threshold_percent as f32 - THRESHOLD_HYSTERESIS_PCT;
                        if report.after.physical_percent <= rearm_line {
                            self.threshold_rearmed = true;
                            self.threshold_backoff_level = 0;
                        } else {
                            self.threshold_rearmed = false;
                            self.threshold_backoff_level =
                                (self.threshold_backoff_level + 1).min(5);
                        }
                    }
                    let msg = format!(
                        "{} ({}): {:.1}% → {:.1}%  •  {} {} ({} ms)",
                        st.msg_cleaned,
                        report.trigger,
                        report.before.physical_percent,
                        report.after.physical_percent,
                        st.msg_reclaimed,
                        format_bytes_signed(report.physical_freed_bytes),
                        report.duration_ms
                    );
                    self.stats = report.after.clone();
                    if let Some(hist) = updated_history {
                        self.history = hist;
                    }
                    self.banner = Some((msg, false));
                    self.update_tray();
                }
                Err(e) => {
                    if was_threshold_auto {
                        self.threshold_rearmed = false;
                        self.threshold_backoff_level = (self.threshold_backoff_level + 1).min(5);
                    }
                    self.banner = Some((e, true));
                }
            }
        }
        unsafe {
            InvalidateRect(self.hwnd, std::ptr::null(), 0);
        }
    }

    fn tray_tooltip(&self) -> String {
        format!(
            "Ferram — {:.1}% ({} / {})",
            self.stats.physical_percent,
            format_bytes(self.stats.physical_used),
            format_bytes(self.stats.physical_total)
        )
    }

    fn update_tray(&mut self) {
        let tip = self.tray_tooltip();
        if let Some(ref mut tray) = self.tray {
            tray.update(self.stats.physical_percent, &tip);
        }
    }

    fn readd_tray(&mut self) {
        let tip = self.tray_tooltip();
        if let Some(ref mut tray) = self.tray {
            tray.readd(&tip);
        }
    }

    fn run_autostart_reconcile_async(&mut self) {
        self.autostart_seq = self.autostart_seq.wrapping_add(1);
        let seq = self.autostart_seq;
        let hwnd_raw = self.hwnd as isize;
        let slot = Arc::clone(&self.pending_autostart_event);
        std::thread::spawn(move || {
            let (mode, notice) = autostart::reconcile_on_startup();
            if let Ok(mut g) = slot.lock() {
                *g = Some(AutostartAsyncEvent::Status { seq, mode, notice });
            }
            unsafe {
                PostMessageW(hwnd_raw as HWND, WM_AUTOSTART_EVENT, 0, 0);
            }
        });
    }

    fn refresh_autostart_async(&mut self) {
        if self.autostart_toggle_busy {
            return;
        }
        self.autostart_seq = self.autostart_seq.wrapping_add(1);
        let seq = self.autostart_seq;
        let hwnd_raw = self.hwnd as isize;
        let slot = Arc::clone(&self.pending_autostart_event);
        std::thread::spawn(move || {
            let mode = autostart::status();
            if let Ok(mut g) = slot.lock() {
                *g = Some(AutostartAsyncEvent::Status {
                    seq,
                    mode,
                    notice: None,
                });
            }
            unsafe {
                PostMessageW(hwnd_raw as HWND, WM_AUTOSTART_EVENT, 0, 0);
            }
        });
    }

    fn toggle_autostart_async(&mut self) {
        if self.autostart_toggle_busy {
            return;
        }
        self.autostart_toggle_busy = true;
        self.autostart_seq = self.autostart_seq.wrapping_add(1);
        let seq = self.autostart_seq;
        let disabling = self.autostart_mode.is_enabled();
        let hwnd_raw = self.hwnd as isize;
        let slot = Arc::clone(&self.pending_autostart_event);
        std::thread::spawn(move || {
            let result = if disabling {
                autostart::disable().map(|()| (AutoStartMode::Disabled, true))
            } else {
                autostart::enable()
                    .map(|mode| (mode, autostart::is_current_exe_in_protected_dir()))
            };
            if let Ok(mut g) = slot.lock() {
                *g = Some(AutostartAsyncEvent::Toggled {
                    seq,
                    disabling,
                    result,
                });
            }
            unsafe {
                PostMessageW(hwnd_raw as HWND, WM_AUTOSTART_EVENT, 0, 0);
            }
        });
    }

    fn on_autostart_event(&mut self) {
        let ev = self
            .pending_autostart_event
            .lock()
            .ok()
            .and_then(|mut g| g.take());
        let st = self.t();
        if let Some(event) = ev {
            match event {
                AutostartAsyncEvent::Status { seq, mode, notice } => {
                    if seq == self.autostart_seq {
                        self.autostart_mode = mode;
                        if self.banner.is_none() {
                            if let Some(n) = notice {
                                let msg = match n {
                                    StartupMigrationNotice::MigratedUnsafeTaskToRegistry => {
                                        st.msg_autostart_migrated_reg
                                    }
                                    StartupMigrationNotice::LegacyTaskNeedsAdminUpgrade => {
                                        st.msg_autostart_legacy_upgrade
                                    }
                                };
                                self.banner = Some((msg.to_string(), false));
                            }
                        }
                    }
                }
                AutostartAsyncEvent::Toggled {
                    seq,
                    disabling,
                    result,
                } => {
                    self.autostart_toggle_busy = false;
                    if seq == self.autostart_seq {
                        match result {
                            Ok((mode, in_protected_dir)) => {
                                self.autostart_mode = mode;
                                if disabling {
                                    self.banner = Some((st.msg_autostart_off.to_string(), false));
                                } else {
                                    let detail = if self.is_admin
                                        && mode == AutoStartMode::RegistryCurrentUser
                                        && !in_protected_dir
                                    {
                                        st.msg_autostart_portable_note
                                    } else {
                                        self.autostart_label()
                                    };
                                    self.banner = Some((
                                        format!("{}: {}", st.msg_autostart_on, detail),
                                        false,
                                    ));
                                }
                            }
                            Err(e) => {
                                self.banner = Some((e, true));
                                self.refresh_autostart_async();
                            }
                        }
                    }
                }
            }
            unsafe {
                InvalidateRect(self.hwnd, std::ptr::null(), 0);
            }
        }
    }

    fn on_timer_tick(&mut self) {
        if let Ok(stats) = MemoryStats::collect() {
            let window_active = !self.is_background_mode
                && unsafe { IsWindowVisible(self.hwnd) != 0 && IsIconic(self.hwnd) == 0 };

            if window_active {
                let now_label = chrono::Local::now().format("%H:%M:%S").to_string();
                self.chart.push_back(ChartSample {
                    percent: stats.physical_percent,
                    used_bytes: stats.physical_used,
                    time_label: now_label,
                });
                while self.chart.len() > MAX_CHART_POINTS {
                    self.chart.pop_front();
                }
            }
            self.stats = stats;
            self.update_tray();

            let rearm_line =
                self.config.auto_clean_threshold_percent as f32 - THRESHOLD_HYSTERESIS_PCT;
            if self.stats.physical_percent <= rearm_line {
                self.threshold_rearmed = true;
                self.threshold_backoff_level = 0;
            }

            if !self.is_cleaning {
                let base_cd = self.config.auto_clean_cooldown_secs;
                let max_backoff_secs = base_cd.max(3600);
                let effective_cooldown = if self.threshold_rearmed {
                    Duration::from_secs(base_cd)
                } else {
                    let mult = 1u64 << self.threshold_backoff_level.min(5);
                    Duration::from_secs(base_cd.max(60).saturating_mul(mult).min(max_backoff_secs))
                };
                let cd_ready = self
                    .last_auto_threshold_clean
                    .map(|t| t.elapsed() >= effective_cooldown)
                    .unwrap_or(true);

                if self.config.auto_clean_threshold_enabled
                    && self.stats.physical_percent >= self.config.auto_clean_threshold_percent as f32
                    && cd_ready
                {
                    self.last_auto_threshold_clean = Some(Instant::now());
                    let opts = self.config.clean_options.clone();
                    let reason = format!(
                        "{} (≥{}%)",
                        self.t().auto_badge,
                        self.config.auto_clean_threshold_percent
                    );
                    self.start_clean(opts, &reason, true, true);
                } else if self.config.auto_clean_interval_enabled
                    && self.last_auto_interval_clean.elapsed()
                        >= Duration::from_secs(
                            self.config.auto_clean_interval_mins.saturating_mul(60),
                        )
                {
                    self.last_auto_interval_clean = Instant::now();
                    let opts = self.config.clean_options.clone();
                    let reason = format!(
                        "{} ({} {})",
                        self.t().auto_badge,
                        self.config.auto_clean_interval_mins,
                        self.t().unit_min
                    );
                    self.start_clean(opts, &reason, false, true);
                }
            }

            if window_active {
                unsafe {
                    InvalidateRect(self.hwnd, std::ptr::null(), 0);
                }
            }
        }
    }

    fn handle_tray_message(&mut self, lparam: LPARAM) {
        let ev = (lparam as u32) & 0xFFFF;
        match ev {
            WM_LBUTTONUP | WM_LBUTTONDBLCLK => self.show_from_tray(),
            WM_RBUTTONUP => {
                let strings = self.t();
                let engine = Rc::clone(&self.engine);
                if let Some(ref mut tray) = self.tray {
                    tray.open_geist_menu(
                        engine,
                        &self.fonts,
                        &self.stats,
                        self.config.dark_mode,
                        self.dpi,
                        strings,
                    );
                }
            }
            _ => {}
        }
    }

    fn handle_tray_action(&mut self, act: TrayAction) {
        let strings = self.t();
        match act {
            TrayAction::ShowWindow => self.show_from_tray(),
            TrayAction::CleanNow => {
                let opts = self.config.clean_options.clone();
                self.start_clean(opts, strings.tray_trigger, false, false);
            }
            TrayAction::Quit => {
                self.allow_close = true;
                unsafe {
                    DestroyWindow(self.hwnd);
                }
            }
        }
    }

    fn read_edit_text(edit: HWND) -> String {
        unsafe {
            let len = GetWindowTextLengthW(edit);
            if len <= 0 {
                return String::new();
            }
            let mut buf = vec![0u16; (len + 1) as usize];
            let written = GetWindowTextW(edit, buf.as_mut_ptr(), buf.len() as i32);
            String::from_utf16_lossy(&buf[..written.max(0) as usize])
        }
    }

    fn update_slider_from_x(&mut self, kind: SliderKind, rect: RectF, mx: f32) {
        let frac = ((mx - rect.x) / rect.w.max(1.0)).clamp(0.0, 1.0);
        match kind {
            SliderKind::Threshold => {
                let span = (THRESHOLD_MAX - THRESHOLD_MIN) as f32;
                let next = (THRESHOLD_MIN as f32 + frac * span).round() as u8;
                if self.config.auto_clean_threshold_percent != next {
                    self.config.auto_clean_threshold_percent =
                        next.clamp(THRESHOLD_MIN, THRESHOLD_MAX);
                    self.threshold_rearmed = true;
                    self.threshold_backoff_level = 0;
                    self.slider_dirty = true;
                }
            }
            SliderKind::Cooldown => {
                let span = (COOLDOWN_MAX_SECS - COOLDOWN_MIN_SECS) as f32;
                let val = (COOLDOWN_MIN_SECS as f32 + frac * span) / 5.0;
                let next = (val.round() as u64 * 5).clamp(COOLDOWN_MIN_SECS, COOLDOWN_MAX_SECS);
                if self.config.auto_clean_cooldown_secs != next {
                    self.config.auto_clean_cooldown_secs = next;
                    self.slider_dirty = true;
                }
            }
            SliderKind::Interval => {
                let span = (INTERVAL_MAX_MINS - INTERVAL_MIN_MINS) as f32;
                let val = (INTERVAL_MIN_MINS as f32 + frac * span) / 5.0;
                let next = (val.round() as u64 * 5).clamp(INTERVAL_MIN_MINS, INTERVAL_MAX_MINS);
                if self.config.auto_clean_interval_mins != next {
                    self.config.auto_clean_interval_mins = next;
                    self.slider_dirty = true;
                }
            }
        }
    }

    fn finish_slider_drag(&mut self) {
        if self.dragging_slider.take().is_some() {
            unsafe {
                ReleaseCapture();
            }
        }
        if self.slider_dirty {
            self.slider_dirty = false;
            let _ = self.config.save();
        }
    }

    fn autostart_label(&self) -> &'static str {
        let st = self.t();
        match self.autostart_mode {
            AutoStartMode::Disabled => st.autostart_disabled,
            AutoStartMode::RegistryCurrentUser => st.autostart_registry,
            AutoStartMode::ScheduledTaskElevated => st.autostart_task,
        }
    }

    fn execute_action(&mut self, action: Action, hit_rect: RectF) {
        let mut save_cfg = false;

        match action {
            Action::SwitchTab(t) => {
                self.tab = t;
                self.hovered_chart_idx = None;
                if t == Tab::Settings {
                    self.refresh_autostart_async();
                }
                self.sync_child_controls();
            }
            Action::SwitchSettingsPage(pg) => {
                self.settings_page = pg;
                self.scroll_settings = 0;
                self.scroll_history = 0;
                self.sync_child_controls();
            }
            Action::ToggleLanguage => {
                self.config.language = self.config.language.next();
                i18n::set_active_language(self.config.language);
                self.update_edit_placeholders();
                save_cfg = true;
            }
            Action::SetLanguage(lang) => {
                if self.config.language != lang {
                    self.config.language = lang;
                    i18n::set_active_language(lang);
                    self.update_edit_placeholders();
                    save_cfg = true;
                }
            }
            Action::SetDarkMode(dark) => {
                if self.config.dark_mode != dark {
                    self.config.dark_mode = dark;
                    let p = palette(self.config.dark_mode);
                    apply_dwm_styling(self.hwnd, self.config.dark_mode, p.canvas);
                    self.rebuild_edit_brush();
                    save_cfg = true;
                }
            }
            Action::ToggleTheme => {
                self.config.dark_mode = !self.config.dark_mode;
                let p = palette(self.config.dark_mode);
                apply_dwm_styling(self.hwnd, self.config.dark_mode, p.canvas);
                self.rebuild_edit_brush();
                save_cfg = true;
            }
            Action::HideToTray => {
                self.hide_to_tray();
                return;
            }
            Action::ElevateAdmin => {
                let lang_code = match self.config.language {
                    Language::Vi => "vi",
                    Language::En => "en",
                    Language::Zh => "zh",
                    Language::Ru => "ru",
                };
                let args = vec!["--lang".to_string(), lang_code.to_string()];
                self.release_instance_mutex();
                match relaunch_as_admin(&args) {
                    Ok(()) => {
                        self.allow_close = true;
                        unsafe {
                            DestroyWindow(self.hwnd);
                        }
                        return;
                    }
                    Err(e) => {
                        if let Some(m) = Self::acquire_instance_mutex() {
                            self.instance_mutex = m;
                        }
                        self.banner = Some((e, true));
                    }
                }
            }
            Action::DismissBanner => self.banner = None,

            Action::CleanNow => {
                let opts = self.config.clean_options.clone();
                let mode = self.active_mode_name();
                self.start_clean(opts, mode, false, false);
            }
            Action::ApplyPreset(kind) => {
                self.config.clean_options = match kind {
                    PresetKind::Gentle => CleanOptions::gentle(),
                    PresetKind::Balanced => CleanOptions::default(),
                    PresetKind::Deep => CleanOptions::deep(),
                };
                save_cfg = true;
            }

            Action::ToggleOptWorkingSets => {
                self.config.clean_options.working_sets = !self.config.clean_options.working_sets;
                save_cfg = true;
            }
            Action::ToggleOptKernelWs => {
                self.config.clean_options.kernel_working_set_purge =
                    !self.config.clean_options.kernel_working_set_purge;
                save_cfg = true;
            }
            Action::ToggleOptStandby => {
                self.config.clean_options.standby_list = !self.config.clean_options.standby_list;
                if self.config.clean_options.standby_list {
                    self.config.clean_options.standby_list_low_priority = false;
                }
                save_cfg = true;
            }
            Action::ToggleOptStandbyLow => {
                self.config.clean_options.standby_list_low_priority =
                    !self.config.clean_options.standby_list_low_priority;
                if self.config.clean_options.standby_list_low_priority {
                    self.config.clean_options.standby_list = false;
                }
                save_cfg = true;
            }
            Action::ToggleOptModified => {
                self.config.clean_options.modified_page_list =
                    !self.config.clean_options.modified_page_list;
                save_cfg = true;
            }
            Action::ToggleOptFileCache => {
                self.config.clean_options.system_file_cache =
                    !self.config.clean_options.system_file_cache;
                save_cfg = true;
            }
            Action::ToggleOptCombine => {
                self.config.clean_options.combine_memory_lists =
                    !self.config.clean_options.combine_memory_lists;
                save_cfg = true;
            }
            Action::ToggleOptRegistry => {
                self.config.clean_options.registry_cache =
                    !self.config.clean_options.registry_cache;
                save_cfg = true;
            }

            Action::ToggleAutoThreshold => {
                self.config.auto_clean_threshold_enabled =
                    !self.config.auto_clean_threshold_enabled;
                self.threshold_rearmed = true;
                self.threshold_backoff_level = 0;
                save_cfg = true;
            }
            Action::ToggleAutoInterval => {
                self.config.auto_clean_interval_enabled = !self.config.auto_clean_interval_enabled;
                self.last_auto_interval_clean = Instant::now();
                save_cfg = true;
            }
            Action::SliderTrack(kind) => {
                self.update_slider_from_x(kind, hit_rect, self.mouse_x);
                self.dragging_slider = Some((kind, hit_rect));
                unsafe {
                    SetCapture(self.hwnd);
                }
            }
            Action::ToggleAutostart => {
                self.toggle_autostart_async();
            }
            Action::ToggleCloseToTray => {
                self.config.minimize_to_tray_on_close = !self.config.minimize_to_tray_on_close;
                save_cfg = true;
            }
            Action::ToggleStartMinimized => {
                self.config.start_minimized = !self.config.start_minimized;
                save_cfg = true;
            }
            Action::ToggleCleanOnStartup => {
                self.config.clean_on_startup = !self.config.clean_on_startup;
                save_cfg = true;
            }
            Action::AddExclusion => {
                let text = Self::read_edit_text(self.excl_edit);
                if self.config.add_exclusion(&text) {
                    let empty = to_wide_null("");
                    unsafe {
                        SetWindowTextW(self.excl_edit, empty.as_ptr());
                    }
                    save_cfg = true;
                }
            }
            Action::RemoveExclusion(name) => {
                self.config.remove_exclusion(&name);
                save_cfg = true;
            }
            Action::ResetExclusions => {
                self.config.exclusions = default_exclusions();
                save_cfg = true;
            }
            Action::ClearHistory => {
                clear_history();
                self.history.clear();
                self.scroll_history = 0;
            }
        }

        if save_cfg {
            let _ = self.config.save();
        }
        unsafe {
            InvalidateRect(self.hwnd, std::ptr::null(), 0);
        }
    }

    fn paint(&mut self, hdc: HDC) {
        if !self.ensure_backbuffer(hdc) {
            return;
        }

        let w = self.width as f32;
        let h = self.height as f32;
        let p = palette(self.config.dark_mode);
        let s = self.scale();

        self.hits.clear();
        self.chart_plot_rect = None;

        let engine_rc = Rc::clone(&self.engine);
        let target = match self.surface.clone() {
            Some(t) => t,
            None => return,
        };
        let mem_dc = unsafe { target.GetMemoryDC().0 as HDC };
        let canvas = Canvas::new(&engine_rc, &target);

        canvas.fill_rect(RectF::new(0.0, 0.0, w, h), p.canvas);

        let nav_h = 56.0 * s;
        self.draw_navbar(&canvas, &p, w, nav_h);

        let banner_h = if self.banner.is_some() { 36.0 * s } else { 0.0 };
        let max_w = 960.0 * s;
        let content_w = w.min(max_w);
        let content_x = (w - content_w) * 0.5;
        let content_rect = RectF::new(
            content_x,
            nav_h,
            content_w,
            (h - nav_h - banner_h).max(120.0),
        );

        match self.tab {
            Tab::Overview => self.draw_overview(&canvas, &p, content_rect),
            Tab::Settings => self.draw_settings(&canvas, &p, content_rect),
        }

        let mut dismiss_banner_rect = None;
        if let Some((ref msg, is_err)) = self.banner {
            let br = RectF::new(0.0, h - banner_h, w, banner_h);
            canvas.fill_rect(br, if is_err { p.error_soft } else { p.elevated });
            canvas.draw_line(
                0.0,
                br.y,
                w,
                br.y,
                if is_err { p.error } else { p.hairline },
                1.0,
            );
            let dot_col = if is_err {
                p.error
            } else if self.is_cleaning {
                p.warning
            } else {
                p.link
            };
            canvas.fill_circle(content_x + 28.0 * s, br.y + br.h * 0.5, 3.5 * s, dot_col);
            canvas.draw_text(
                msg,
                RectF::new(content_x + 42.0 * s, br.y, content_w - 92.0 * s, br.h),
                &self.fonts.body_sm,
                p.ink,
                TextAlign::Left,
            );
            let close_r = RectF::new(
                content_x + content_w - 42.0 * s,
                br.y + 6.0 * s,
                24.0 * s,
                24.0 * s,
            );
            if close_r.contains(self.mouse_x, self.mouse_y) {
                canvas.fill_round_rect(close_r, 12.0 * s, p.hairline_soft);
            }
            draw_hugeicon(
                &canvas,
                HugeIcon::Cancel,
                close_r.x + close_r.w * 0.5,
                close_r.y + close_r.h * 0.5,
                13.0 * s,
                p.mute,
            );
            dismiss_banner_rect = Some(close_r);
        }
        if let Some(close_r) = dismiss_banner_rect {
            self.hits.push(HitRegion {
                rect: close_r,
                action: Action::DismissBanner,
            });
        }

        self.hovered_idx = self
            .hits
            .iter()
            .position(|hr| hr.rect.contains(self.mouse_x, self.mouse_y));

        drop(canvas);

        unsafe {
            BitBlt(hdc, 0, 0, self.width, self.height, mem_dc, 0, 0, SRCCOPY);
        }
    }

    fn draw_navbar(&mut self, c: &Canvas<'_>, p: &Palette, w: f32, nav_h: f32) {
        let s = self.scale();
        let st = self.t();
        c.fill_rect(RectF::new(0.0, 0.0, w, nav_h), p.canvas);
        c.draw_line(0.0, nav_h - 0.5, w, nav_h - 0.5, p.hairline, 1.0);

        let max_w = 960.0 * s;
        let container_w = w.min(max_w);
        let ox = (w - container_w) * 0.5;
        let pad_x = 24.0 * s;

        let bx = ox + pad_x;
        let logo_r = RectF::new(bx, (nav_h - 26.0 * s) * 0.5, 26.0 * s, 26.0 * s);
        draw_ferram_logo(c, p, logo_r);
        c.draw_text(
            "Ferram",
            RectF::new(bx + 35.0 * s, 0.0, 82.0 * s, nav_h),
            &self.fonts.heading_md,
            p.ink,
            TextAlign::Left,
        );

        let sep_x = bx + 104.0 * s;
        c.draw_line(sep_x, 19.0 * s, sep_x + 7.0 * s, 36.0 * s, p.hairline_strong, 1.2);

        let nav_items = [
            (Tab::Overview, HugeIcon::DashboardSquare, st.nav_overview, 114.0),
            (Tab::Settings, HugeIcon::SlidersHorizontal, st.nav_settings, 100.0),
        ];

        let mut nx = sep_x + 16.0 * s;
        let item_h = 32.0 * s;
        let iy = (nav_h - item_h) * 0.5;

        for (tab, icon, label, w_log) in nav_items {
            let iw = w_log * s;
            let r = RectF::new(nx, iy, iw, item_h);
            let active = self.tab == tab;
            let hovered = r.contains(self.mouse_x, self.mouse_y);

            if active {
                c.fill_round_rect(r, item_h * 0.5, p.hairline_soft);
            } else if hovered {
                c.fill_round_rect(r, item_h * 0.5, p.hover_bg);
            }

            let fg = if active { p.ink } else { p.body };
            draw_hugeicon(c, icon, r.x + 17.0 * s, r.y + r.h * 0.5, 14.5 * s, fg);
            c.draw_text(
                label,
                RectF::new(r.x + 31.0 * s, r.y, r.w - 36.0 * s, r.h),
                if active {
                    &self.fonts.label_sm
                } else {
                    &self.fonts.body_md
                },
                fg,
                TextAlign::Left,
            );
            self.hits.push(HitRegion {
                rect: r,
                action: Action::SwitchTab(tab),
            });
            nx += iw + 6.0 * s;
        }

        let rx = ox + container_w - pad_x;
        let circ = 32.0 * s;
        let cy = (nav_h - circ) * 0.5;

        let tray_r = RectF::new(rx - circ, cy, circ, circ);
        self.draw_circular_icon_button(c, p, tray_r, HugeIcon::MinimizeTray, Action::HideToTray);

        let theme_r = RectF::new(tray_r.x - 8.0 * s - circ, cy, circ, circ);
        self.draw_circular_icon_button(
            c,
            p,
            theme_r,
            if self.config.dark_mode {
                HugeIcon::Sun
            } else {
                HugeIcon::Moon
            },
            Action::ToggleTheme,
        );

        let adm_w = 138.0 * s;
        let adm_r = RectF::new(theme_r.x - 8.0 * s - adm_w, cy, adm_w, circ);
        let adm_hov = adm_r.contains(self.mouse_x, self.mouse_y);
        c.fill_round_rect(
            adm_r,
            6.0 * s,
            if !self.is_admin && adm_hov {
                p.hover_bg
            } else {
                p.elevated
            },
        );
        c.stroke_round_rect(
            adm_r,
            6.0 * s,
            if !self.is_admin && adm_hov {
                p.ink
            } else {
                p.hairline
            },
            1.0,
        );
        draw_hugeicon(
            c,
            HugeIcon::Shield,
            adm_r.x + 15.0 * s,
            adm_r.y + adm_r.h * 0.5,
            14.5 * s,
            if self.is_admin { p.link } else { p.warning },
        );
        c.draw_text(
            if self.is_admin {
                st.admin_active
            } else {
                st.admin_elevate
            },
            RectF::new(adm_r.x + 26.0 * s, adm_r.y, adm_r.w - 30.0 * s, adm_r.h),
            &self.fonts.button_md,
            p.ink,
            TextAlign::Left,
        );
        if !self.is_admin {
            self.hits.push(HitRegion {
                rect: adm_r,
                action: Action::ElevateAdmin,
            });
        }

        let lang_w = 42.0 * s;
        let lang_r = RectF::new(adm_r.x - 8.0 * s - lang_w, cy, lang_w, circ);
        let lang_hov = lang_r.contains(self.mouse_x, self.mouse_y);
        c.fill_round_rect(lang_r, 6.0 * s, if lang_hov { p.hover_bg } else { p.elevated });
        c.stroke_round_rect(
            lang_r,
            6.0 * s,
            if lang_hov { p.hairline_strong } else { p.hairline },
            1.0,
        );
        c.draw_text(
            self.config.language.code(),
            lang_r,
            &self.fonts.button_md,
            p.ink,
            TextAlign::Center,
        );
        self.hits.push(HitRegion {
            rect: lang_r,
            action: Action::ToggleLanguage,
        });
    }

    fn draw_overview(&mut self, c: &Canvas<'_>, p: &Palette, area: RectF) {
        let s = self.scale();
        let st = self.t();
        let pad = 24.0 * s;
        let x = area.x + pad;
        let w = area.w - pad * 2.0;
        let mut y = area.y + 22.0 * s;

        let hero_h = 148.0 * s;
        let hero_r = RectF::new(x, y, w, hero_h);
        let bx = (hero_r.x - 1.0).floor().max(0.0) as i32;
        let by = (hero_r.y - 1.0).floor().max(0.0) as i32;
        let bw = ((hero_r.right() + 1.0).ceil() as i32 - bx).max(1);
        let bh = ((hero_r.bottom() + 2.5 * s).ceil() as i32 - by).max(1);

        let cache_valid = self
            .hero_bg_cache
            .as_ref()
            .map(|hc| hc.w == bw && hc.h == bh && hc.dark_mode == p.dark && hc.dpi == self.dpi)
            .unwrap_or(false);

        if !cache_valid {
            self.hero_bg_cache = self.engine.create_surface(c.hdc(), bw, bh).map(|surface| {
                let local_r = RectF::new(
                    hero_r.x - bx as f32,
                    hero_r.y - by as f32,
                    hero_r.w,
                    hero_r.h,
                );
                {
                    let hc = Canvas::new(&self.engine, &surface);
                    hc.fill_rect(RectF::new(0.0, 0.0, bw as f32, bh as f32), p.canvas);
                    draw_hero_card_background(&hc, p, local_r, s);
                }
                HeroBgCache {
                    surface,
                    w: bw,
                    h: bh,
                    dark_mode: p.dark,
                    dpi: self.dpi,
                }
            });
        }

        if let Some(ref hc) = self.hero_bg_cache {
            c.blit_surface(bx, by, bw, bh, &hc.surface);
        } else {
            draw_hero_card_background(c, p, hero_r, s);
        }

        let hx = hero_r.x + 24.0 * s;
        let stat_col = telemetry_status_color(self.stats.physical_percent, p);

        c.draw_text(
            &format!("{:.1}%", self.stats.physical_percent),
            RectF::new(hx - 2.0 * s, hero_r.y + 20.0 * s, 146.0 * s, 50.0 * s),
            &self.fonts.display_xl,
            stat_col,
            TextAlign::Left,
        );
        c.draw_text(
            &format!(
                "{} / {}",
                format_bytes(self.stats.physical_used),
                format_bytes(self.stats.physical_total)
            ),
            RectF::new(hx + 150.0 * s, hero_r.y + 26.0 * s, 260.0 * s, 22.0 * s),
            &self.fonts.heading_md,
            p.ink,
            TextAlign::Left,
        );

        let mode_meta = if self.config.auto_clean_threshold_enabled {
            format!(
                "{}  •  {} ≥ {}%",
                self.active_mode_name(),
                st.auto_badge,
                self.config.auto_clean_threshold_percent
            )
        } else {
            self.active_mode_name().to_string()
        };
        c.draw_text(
            &format!(
                "{} {}  •  {}",
                st.available,
                format_bytes(self.stats.physical_available),
                mode_meta
            ),
            RectF::new(hx + 150.0 * s, hero_r.y + 50.0 * s, 320.0 * s, 18.0 * s),
            &self.fonts.body_sm,
            p.body,
            TextAlign::Left,
        );

        let pill_w = 166.0 * s;
        let pill_h = 42.0 * s;
        let pill_r = RectF::new(
            hero_r.right() - 24.0 * s - pill_w,
            hero_r.y + 24.0 * s,
            pill_w,
            pill_h,
        );
        self.draw_primary_pill_cta(
            c,
            p,
            pill_r,
            if self.is_cleaning {
                st.btn_cleaning
            } else {
                st.btn_clean_now
            },
            HugeIcon::Flash,
            Action::CleanNow,
        );

        let bar_x = hx;
        let bar_w = hero_r.w - 48.0 * s;
        let bar_y = hero_r.y + 92.0 * s;
        let bar_h = 9.0 * s;
        let bar_r = RectF::new(bar_x, bar_y, bar_w, bar_h);
        c.fill_round_rect(bar_r, bar_h * 0.5, p.hairline_soft);

        let total = self.stats.physical_total.max(1) as f32;
        let used = self.stats.physical_used as f32;
        let modified = self.stats.modified_list_bytes.unwrap_or(0) as f32;
        let standby = self.stats.standby_list_bytes.unwrap_or(0) as f32;
        let active_only = (used - modified).max(0.0);

        let w_active = (active_only / total).clamp(0.0, 1.0) * bar_w;
        let w_mod = (modified / total).clamp(0.0, 1.0) * bar_w;
        let w_standby = (standby / total).clamp(0.0, 1.0) * bar_w;

        let bar_clip = c.push_round_clip(bar_r, bar_h * 0.5);
        let mut bx = bar_x;
        if w_active > 1.0 {
            c.fill_rect(RectF::new(bx, bar_y, w_active, bar_h), p.ink);
            bx += w_active;
        }
        if w_mod > 1.0 {
            c.fill_rect(RectF::new(bx, bar_y, w_mod, bar_h), p.warning);
            bx += w_mod;
        }
        if w_standby > 1.0 {
            c.fill_rect(RectF::new(bx, bar_y, w_standby, bar_h), p.link);
        }
        c.pop_round_clip(bar_clip);

        let leg_y = bar_y + 18.0 * s;
        let legend = [
            (p.ink, format!("{} {}", st.leg_used, format_bytes(self.stats.physical_used))),
            (
                p.link,
                format!(
                    "{} {}",
                    st.leg_standby,
                    self.stats
                        .standby_list_bytes
                        .map(format_bytes)
                        .unwrap_or_else(|| "—".to_string())
                ),
            ),
            (
                p.warning,
                format!(
                    "{} {}",
                    st.leg_modified,
                    self.stats
                        .modified_list_bytes
                        .map(format_bytes)
                        .unwrap_or_else(|| "—".to_string())
                ),
            ),
            (
                p.hairline_strong,
                format!(
                    "{} {}",
                    st.leg_free,
                    self.stats
                        .free_and_zero_bytes
                        .map(format_bytes)
                        .unwrap_or_else(|| format_bytes(self.stats.physical_available))
                ),
            ),
        ];
        let step = bar_w / 4.0;
        for (i, (col, txt)) in legend.iter().enumerate() {
            let lx = bar_x + i as f32 * step;
            c.fill_circle(lx + 4.0 * s, leg_y + 9.0 * s, 3.5 * s, *col);
            c.draw_text(
                txt,
                RectF::new(lx + 14.0 * s, leg_y, step - 16.0 * s, 18.0 * s),
                &self.fonts.body_sm,
                p.body,
                TextAlign::Left,
            );
        }

        y += hero_h + 16.0 * s;

        let bot_h = (area.bottom() - y - 22.0 * s).max(250.0 * s);
        let chart_r = RectF::new(x, y, w, bot_h);
        c.fill_round_rect(chart_r, 12.0 * s, p.elevated);
        c.stroke_round_rect(chart_r, 12.0 * s, p.hairline, 1.0);

        c.draw_text(
            st.chart_title,
            RectF::new(chart_r.x + 22.0 * s, chart_r.y + 16.0 * s, 320.0 * s, 22.0 * s),
            &self.fonts.heading_md,
            p.ink,
            TextAlign::Left,
        );
        c.draw_text(
            &format!("{} {}", self.chart.len(), st.samples_unit),
            RectF::new(
                chart_r.right() - 110.0 * s,
                chart_r.y + 18.0 * s,
                88.0 * s,
                18.0 * s,
            ),
            &self.fonts.body_sm,
            p.mute,
            TextAlign::Right,
        );

        let footer_h = 58.0 * s;
        let plot_r = RectF::new(
            chart_r.x + 48.0 * s,
            chart_r.y + 54.0 * s,
            chart_r.w - 72.0 * s,
            (chart_r.h - 54.0 * s - footer_h - 16.0 * s).max(100.0 * s),
        );
        self.chart_plot_rect = Some(plot_r);
        self.draw_geist_chart(c, p, plot_r);

        let fy = chart_r.bottom() - footer_h;
        c.draw_line(chart_r.x, fy, chart_r.right(), fy, p.hairline, 1.0);
        let fw = chart_r.w / 4.0;
        let kernel_total = self
            .stats
            .kernel_paged_bytes
            .saturating_add(self.stats.kernel_nonpaged_bytes);
        let stats_footer = [
            (
                st.stat_commit,
                format!(
                    "{:.0}%  ({} / {})",
                    self.stats.commit_percent,
                    format_bytes(self.stats.commit_total),
                    format_bytes(self.stats.commit_limit)
                ),
            ),
            (st.stat_cache, format_bytes(self.stats.system_cache_bytes)),
            (st.stat_kernel, format_bytes(kernel_total)),
            (st.stat_procs, format!("{}", self.stats.process_count)),
        ];
        for (i, (lbl, val)) in stats_footer.iter().enumerate() {
            let fx = chart_r.x + i as f32 * fw;
            if i > 0 {
                c.draw_line(
                    fx,
                    fy + 12.0 * s,
                    fx,
                    chart_r.bottom() - 12.0 * s,
                    p.hairline,
                    1.0,
                );
            }
            c.draw_text(
                lbl,
                RectF::new(fx + 18.0 * s, fy + 9.0 * s, fw - 26.0 * s, 16.0 * s),
                &self.fonts.body_sm,
                p.mute,
                TextAlign::Left,
            );
            c.draw_text(
                val,
                RectF::new(fx + 18.0 * s, fy + 27.0 * s, fw - 26.0 * s, 20.0 * s),
                &self.fonts.label_sm,
                p.ink,
                TextAlign::Left,
            );
        }
    }

    fn draw_settings(&mut self, c: &Canvas<'_>, p: &Palette, area: RectF) {
        let s = self.scale();
        let st = self.t();
        let pad = 24.0 * s;
        let x = area.x + pad;
        let w = area.w - pad * 2.0;
        let y = area.y + 20.0 * s;

        c.draw_text(
            st.settings_title,
            RectF::new(x, y, 220.0 * s, 32.0 * s),
            &self.fonts.heading_lg,
            p.ink,
            TextAlign::Left,
        );

        let pill_h = 30.0 * s;
        let pill_y = y + 1.0 * s;
        let sub_items = [
            (SettingsPage::General, st.sub_general, 136.0),
            (SettingsPage::Memory, st.sub_memory, 148.0),
            (SettingsPage::History, st.sub_history, 88.0),
        ];
        let total_sub_w: f32 = sub_items.iter().map(|(_, _, wl)| wl * s).sum::<f32>() + 12.0 * s;
        let seg_bg = RectF::new(
            x + w - total_sub_w - 6.0 * s,
            pill_y - 3.0 * s,
            total_sub_w + 6.0 * s,
            pill_h + 6.0 * s,
        );
        c.fill_round_rect(seg_bg, seg_bg.h * 0.5, p.hairline_soft);

        let mut sx = seg_bg.x + 3.0 * s;
        for (pg, lbl, wl) in sub_items {
            let pw = wl * s;
            let r = RectF::new(sx, pill_y, pw, pill_h);
            let active = self.settings_page == pg;
            let hov = r.contains(self.mouse_x, self.mouse_y);
            if active {
                c.fill_round_rect(r, pill_h * 0.5, p.elevated);
                c.stroke_round_rect(r, pill_h * 0.5, p.hairline, 1.0);
            } else if hov {
                c.fill_round_rect(r, pill_h * 0.5, p.hover_bg);
            }
            c.draw_text(
                lbl,
                r,
                if active {
                    &self.fonts.button_md
                } else {
                    &self.fonts.body_sm
                },
                if active { p.ink } else { p.body },
                TextAlign::Center,
            );
            self.hits.push(HitRegion {
                rect: r,
                action: Action::SwitchSettingsPage(pg),
            });
            sx += pw + 4.0 * s;
        }

        let sub_area = RectF::new(
            area.x,
            y + 46.0 * s,
            area.w,
            (area.bottom() - (y + 46.0 * s)).max(120.0 * s),
        );

        match self.settings_page {
            SettingsPage::General => self.draw_settings_general(c, p, sub_area),
            SettingsPage::Memory => self.draw_settings_memory(c, p, sub_area),
            SettingsPage::History => self.draw_settings_history(c, p, sub_area),
        }
    }

    fn draw_settings_general(&mut self, c: &Canvas<'_>, p: &Palette, area: RectF) {
        let s = self.scale();
        let st = self.t();
        let pad = 24.0 * s;
        let x = area.x + pad;
        let w = area.w - pad * 2.0;

        c.push_clip(area);
        let start_y = area.y + 4.0 * s - self.scroll_settings as f32;
        let mut y = start_y;

        let c0_h = 84.0 * s;
        let c0 = RectF::new(x, y, w, c0_h);
        c.fill_round_rect(c0, 12.0 * s, p.elevated);
        c.stroke_round_rect(c0, 12.0 * s, p.hairline, 1.0);

        let opt_w = 100.0 * s;
        let opt_h = 26.0 * s;

        let r1_y = c0.y + 8.0 * s;
        c.draw_text(
            st.lbl_language,
            RectF::new(c0.x + 18.0 * s, r1_y, 200.0 * s, 28.0 * s),
            &self.fonts.body_md,
            p.ink,
            TextAlign::Left,
        );
        let ru_w = 78.0 * s;
        let zh_w = 56.0 * s;
        let en_w = 74.0 * s;
        let vi_w = 88.0 * s;
        let ru_r = RectF::new(c0.right() - 18.0 * s - ru_w, r1_y + 1.0 * s, ru_w, opt_h);
        let zh_r = RectF::new(ru_r.x - 6.0 * s - zh_w, r1_y + 1.0 * s, zh_w, opt_h);
        let en_r = RectF::new(zh_r.x - 6.0 * s - en_w, r1_y + 1.0 * s, en_w, opt_h);
        let vi_r = RectF::new(en_r.x - 6.0 * s - vi_w, r1_y + 1.0 * s, vi_w, opt_h);
        self.draw_app_toggle_btn(
            c,
            p,
            vi_r,
            "Tiếng Việt",
            self.config.language == Language::Vi,
            Action::SetLanguage(Language::Vi),
        );
        self.draw_app_toggle_btn(
            c,
            p,
            en_r,
            "English",
            self.config.language == Language::En,
            Action::SetLanguage(Language::En),
        );
        self.draw_app_toggle_btn(
            c,
            p,
            zh_r,
            "中文",
            self.config.language == Language::Zh,
            Action::SetLanguage(Language::Zh),
        );
        self.draw_app_toggle_btn(
            c,
            p,
            ru_r,
            "Русский",
            self.config.language == Language::Ru,
            Action::SetLanguage(Language::Ru),
        );

        let mid_y = c0.y + 42.0 * s;
        c.draw_line(c0.x + 18.0 * s, mid_y, c0.right() - 18.0 * s, mid_y, p.hairline, 1.0);

        let r2_y = mid_y + 6.0 * s;
        c.draw_text(
            st.lbl_theme,
            RectF::new(c0.x + 18.0 * s, r2_y, 240.0 * s, 28.0 * s),
            &self.fonts.body_md,
            p.ink,
            TextAlign::Left,
        );
        let dk_r = RectF::new(c0.right() - 18.0 * s - opt_w, r2_y + 1.0 * s, opt_w, opt_h);
        let lt_r = RectF::new(dk_r.x - 6.0 * s - opt_w, r2_y + 1.0 * s, opt_w, opt_h);
        self.draw_app_toggle_btn(
            c,
            p,
            lt_r,
            st.theme_light,
            !self.config.dark_mode,
            Action::SetDarkMode(false),
        );
        self.draw_app_toggle_btn(
            c,
            p,
            dk_r,
            st.theme_dark,
            self.config.dark_mode,
            Action::SetDarkMode(true),
        );

        y += c0_h + 14.0 * s;

        let c1_h = 186.0 * s;
        let c1 = RectF::new(x, y, w, c1_h);
        c.fill_round_rect(c1, 12.0 * s, p.elevated);
        c.stroke_round_rect(c1, 12.0 * s, p.hairline, 1.0);

        let mut cy = c1.y + 12.0 * s;
        self.draw_setting_toggle_row(
            c,
            p,
            RectF::new(c1.x + 14.0 * s, cy, c1.w - 28.0 * s, 30.0 * s),
            st.opt_auto_threshold,
            self.config.auto_clean_threshold_enabled,
            Action::ToggleAutoThreshold,
        );
        cy += 34.0 * s;

        let half = (c1.w - 56.0 * s) * 0.5;
        let th_frac = (self.config.auto_clean_threshold_percent as f32 - THRESHOLD_MIN as f32)
            / (THRESHOLD_MAX - THRESHOLD_MIN) as f32;
        let cd_frac = (self.config.auto_clean_cooldown_secs as f32 - COOLDOWN_MIN_SECS as f32)
            / (COOLDOWN_MAX_SECS - COOLDOWN_MIN_SECS) as f32;
        self.draw_geist_slider(
            c,
            p,
            RectF::new(c1.x + 18.0 * s, cy, half, 42.0 * s),
            st.lbl_threshold,
            &format!("{}%", self.config.auto_clean_threshold_percent),
            th_frac,
            SliderKind::Threshold,
        );
        self.draw_geist_slider(
            c,
            p,
            RectF::new(c1.x + 38.0 * s + half, cy, half, 42.0 * s),
            st.lbl_cooldown,
            &format!("{} {}", self.config.auto_clean_cooldown_secs, st.unit_sec),
            cd_frac,
            SliderKind::Cooldown,
        );
        cy += 48.0 * s;

        c.draw_line(c1.x + 18.0 * s, cy, c1.right() - 18.0 * s, cy, p.hairline, 1.0);
        cy += 10.0 * s;

        self.draw_setting_toggle_row(
            c,
            p,
            RectF::new(c1.x + 14.0 * s, cy, c1.w - 28.0 * s, 30.0 * s),
            st.opt_auto_interval,
            self.config.auto_clean_interval_enabled,
            Action::ToggleAutoInterval,
        );
        cy += 34.0 * s;
        let iv_frac = (self.config.auto_clean_interval_mins as f32 - INTERVAL_MIN_MINS as f32)
            / (INTERVAL_MAX_MINS - INTERVAL_MIN_MINS) as f32;
        self.draw_geist_slider(
            c,
            p,
            RectF::new(c1.x + 18.0 * s, cy, half, 40.0 * s),
            st.lbl_interval,
            &format!("{} {}", self.config.auto_clean_interval_mins, st.unit_min),
            iv_frac,
            SliderKind::Interval,
        );

        y += c1_h + 14.0 * s;

        let c2_h = 158.0 * s;
        let c2 = RectF::new(x, y, w, c2_h);
        c.fill_round_rect(c2, 12.0 * s, p.elevated);
        c.stroke_round_rect(c2, 12.0 * s, p.hairline, 1.0);

        let mut sy = c2.y + 8.0 * s;
        let auto_lbl = format!("{}  ({})", st.opt_autostart, self.autostart_label());
        for (idx, (lbl, checked, act)) in [
            (auto_lbl.as_str(), self.autostart_mode.is_enabled(), Action::ToggleAutostart),
            (
                st.opt_close_to_tray,
                self.config.minimize_to_tray_on_close,
                Action::ToggleCloseToTray,
            ),
            (
                st.opt_start_minimized,
                self.config.start_minimized,
                Action::ToggleStartMinimized,
            ),
            (
                st.opt_clean_startup,
                self.config.clean_on_startup,
                Action::ToggleCleanOnStartup,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            if idx > 0 {
                c.draw_line(c2.x + 18.0 * s, sy, c2.right() - 18.0 * s, sy, p.hairline, 1.0);
            }
            self.draw_setting_toggle_row(
                c,
                p,
                RectF::new(c2.x + 14.0 * s, sy + 2.0 * s, c2.w - 28.0 * s, 32.0 * s),
                lbl,
                checked,
                act,
            );
            sy += 36.0 * s;
        }

        let content_h = (y + c2_h + 24.0 * s) - start_y;
        self.max_scroll_settings = (content_h as i32 - area.h as i32).max(0);
        self.scroll_settings = self.scroll_settings.clamp(0, self.max_scroll_settings);

        c.pop_clip();
        draw_scrollbar(c, p, area, self.scroll_settings, self.max_scroll_settings, s);
    }

    fn draw_settings_memory(&mut self, c: &Canvas<'_>, p: &Palette, area: RectF) {
        let s = self.scale();
        let st = self.t();
        let pad = 24.0 * s;
        let x = area.x + pad;
        let w = area.w - pad * 2.0;

        c.push_clip(area);
        let start_y = area.y + 4.0 * s - self.scroll_settings as f32;
        let mut y = start_y;

        let c1_h = 250.0 * s;
        let c1 = RectF::new(x, y, w, c1_h);
        c.fill_round_rect(c1, 12.0 * s, p.elevated);
        c.stroke_round_rect(c1, 12.0 * s, p.hairline, 1.0);

        c.draw_text(
            st.mode_title,
            RectF::new(c1.x + 18.0 * s, c1.y + 14.0 * s, 200.0 * s, 24.0 * s),
            &self.fonts.heading_md,
            p.ink,
            TextAlign::Left,
        );

        let cur_preset = self.active_preset();
        let pw = 96.0 * s;
        let ph = 28.0 * s;
        let py_btn = c1.y + 12.0 * s;
        let p3_r = RectF::new(c1.right() - 18.0 * s - pw, py_btn, pw, ph);
        let p2_r = RectF::new(p3_r.x - 6.0 * s - pw, py_btn, pw, ph);
        let p1_r = RectF::new(p2_r.x - 6.0 * s - pw, py_btn, pw, ph);

        self.draw_app_toggle_btn(
            c,
            p,
            p1_r,
            st.preset_gentle,
            cur_preset == Some(PresetKind::Gentle),
            Action::ApplyPreset(PresetKind::Gentle),
        );
        self.draw_app_toggle_btn(
            c,
            p,
            p2_r,
            st.preset_balanced,
            cur_preset == Some(PresetKind::Balanced),
            Action::ApplyPreset(PresetKind::Balanced),
        );
        self.draw_app_toggle_btn(
            c,
            p,
            p3_r,
            st.preset_deep,
            cur_preset == Some(PresetKind::Deep),
            Action::ApplyPreset(PresetKind::Deep),
        );

        let mode_desc = match cur_preset {
            Some(PresetKind::Gentle) => st.preset_gentle_desc,
            Some(PresetKind::Balanced) => st.preset_balanced_desc,
            Some(PresetKind::Deep) => st.preset_deep_desc,
            None => st.custom_mode,
        };
        c.draw_text(
            mode_desc,
            RectF::new(c1.x + 18.0 * s, c1.y + 46.0 * s, c1.w - 36.0 * s, 20.0 * s),
            &self.fonts.body_sm,
            p.body,
            TextAlign::Left,
        );

        let sep_y = c1.y + 76.0 * s;
        c.draw_line(c1.x + 18.0 * s, sep_y, c1.right() - 18.0 * s, sep_y, p.hairline, 1.0);

        let o = self.config.clean_options.clone();
        let targets = [
            (st.tgt_working_sets, o.working_sets, Action::ToggleOptWorkingSets),
            (st.tgt_kernel_ws, o.kernel_working_set_purge, Action::ToggleOptKernelWs),
            (st.tgt_standby, o.standby_list, Action::ToggleOptStandby),
            (st.tgt_standby_low, o.standby_list_low_priority, Action::ToggleOptStandbyLow),
            (st.tgt_modified, o.modified_page_list, Action::ToggleOptModified),
            (st.tgt_file_cache, o.system_file_cache, Action::ToggleOptFileCache),
            (st.tgt_combine, o.combine_memory_lists, Action::ToggleOptCombine),
            (st.tgt_registry, o.registry_cache, Action::ToggleOptRegistry),
        ];

        let col_w = (c1.w - 52.0 * s) * 0.5;
        let row_h = 38.0 * s;
        let top_y = sep_y + 8.0 * s;

        for (i, (lbl, checked, act)) in targets.into_iter().enumerate() {
            let col = i % 2;
            let row = i / 2;
            let rx = c1.x + 16.0 * s + col as f32 * (col_w + 20.0 * s);
            let ry = top_y + row as f32 * row_h;
            if row > 0 {
                c.draw_line(rx + 4.0 * s, ry, rx + col_w - 4.0 * s, ry, p.hairline, 1.0);
            }
            self.draw_setting_toggle_row(
                c,
                p,
                RectF::new(rx, ry + 2.0 * s, col_w, row_h - 4.0 * s),
                lbl,
                checked,
                act,
            );
        }

        y += c1_h + 14.0 * s;

        let excl_rows = ((self.config.exclusions.len() as f32) / 5.0).ceil().max(1.0);
        let c2_h = 108.0 * s + excl_rows * 34.0 * s;
        let c2 = RectF::new(x, y, w, c2_h);
        c.fill_round_rect(c2, 12.0 * s, p.elevated);
        c.stroke_round_rect(c2, 12.0 * s, p.hairline, 1.0);

        c.draw_text(
            st.excl_title,
            RectF::new(c2.x + 18.0 * s, c2.y + 14.0 * s, 300.0 * s, 22.0 * s),
            &self.fonts.heading_md,
            p.ink,
            TextAlign::Left,
        );
        self.draw_table_btn(
            c,
            p,
            RectF::new(c2.right() - 102.0 * s, c2.y + 12.0 * s, 84.0 * s, 26.0 * s),
            st.btn_reset_default,
            false,
            Action::ResetExclusions,
        );

        let inp_y = c2.y + 46.0 * s;
        let inp_w = 260.0 * s;
        let inp_h = 32.0 * s;
        let inp_r = RectF::new(c2.x + 18.0 * s, inp_y, inp_w, inp_h);
        c.fill_round_rect(inp_r, 6.0 * s, p.elevated);
        c.stroke_round_rect(inp_r, 6.0 * s, p.hairline, 1.0);

        unsafe {
            let visible = inp_r.y >= area.y + 2.0 && inp_r.bottom() <= area.bottom() - 2.0;
            ShowWindow(self.excl_edit, if visible { SW_SHOW } else { SW_HIDE });
            if visible {
                MoveWindow(
                    self.excl_edit,
                    (inp_r.x + 10.0 * s) as i32,
                    (inp_r.y + 6.0 * s) as i32,
                    (inp_r.w - 20.0 * s) as i32,
                    (inp_r.h - 12.0 * s) as i32,
                    1,
                );
            }
        }

        self.draw_app_btn(
            c,
            p,
            RectF::new(inp_r.right() + 8.0 * s, inp_y, 78.0 * s, inp_h),
            None,
            st.btn_add,
            true,
            Action::AddExclusion,
        );

        let mut px = c2.x + 18.0 * s;
        let mut py = inp_y + inp_h + 14.0 * s;
        for idx in 0..self.config.exclusions.len() {
            let name = &self.config.exclusions[idx];
            let tag_w = ((name.len() as f32) * 7.2 + 34.0).clamp(76.0, 190.0) * s;
            let tag_h = 26.0 * s;
            if px + tag_w > c2.right() - 18.0 * s {
                px = c2.x + 18.0 * s;
                py += tag_h + 8.0 * s;
            }
            let tr = RectF::new(px, py, tag_w, tag_h);
            let hov = tr.contains(self.mouse_x, self.mouse_y);
            c.fill_round_rect(
                tr,
                13.0 * s,
                if hov { p.error_soft } else { p.hairline_soft },
            );
            c.stroke_round_rect(tr, 13.0 * s, if hov { p.error } else { p.hairline }, 1.0);
            c.draw_text(
                name,
                RectF::new(tr.x + 10.0 * s, tr.y, tr.w - 28.0 * s, tr.h),
                &self.fonts.body_sm,
                if hov { p.error } else { p.ink },
                TextAlign::Left,
            );
            draw_hugeicon(
                c,
                HugeIcon::Cancel,
                tr.right() - 13.0 * s,
                tr.y + tr.h * 0.5,
                11.0 * s,
                if hov { p.error } else { p.mute },
            );
            self.hits.push(HitRegion {
                rect: tr,
                action: Action::RemoveExclusion(name.clone()),
            });
            px += tag_w + 8.0 * s;
        }

        let content_h = (py + 44.0 * s) - start_y;
        self.max_scroll_settings = (content_h as i32 - area.h as i32).max(0);
        self.scroll_settings = self.scroll_settings.clamp(0, self.max_scroll_settings);

        c.pop_clip();
        draw_scrollbar(c, p, area, self.scroll_settings, self.max_scroll_settings, s);
    }

    fn draw_settings_history(&mut self, c: &Canvas<'_>, p: &Palette, area: RectF) {
        let s = self.scale();
        let st = self.t();
        let pad = 24.0 * s;
        let x = area.x + pad;
        let w = area.w - pad * 2.0;
        let y = area.y + 4.0 * s;

        let total_freed: i64 = self.history.iter().map(|h| h.freed_bytes.max(0)).sum();
        c.draw_text(
            &format!(
                "{} {}  •  {}: {}",
                self.history.len(),
                st.hist_summary_runs,
                st.hist_summary_reclaimed,
                format_bytes(total_freed as u64)
            ),
            RectF::new(x, y + 6.0 * s, w - 130.0 * s, 20.0 * s),
            &self.fonts.body_sm,
            p.body,
            TextAlign::Left,
        );
        self.draw_app_btn(
            c,
            p,
            RectF::new(x + w - 108.0 * s, y, 108.0 * s, 30.0 * s),
            Some(HugeIcon::Delete),
            st.btn_clear_history,
            false,
            Action::ClearHistory,
        );

        let tbl_y = y + 40.0 * s;
        let tbl_h = (area.bottom() - tbl_y - 18.0 * s).max(120.0 * s);
        let tbl_r = RectF::new(x, tbl_y, w, tbl_h);
        c.fill_round_rect(tbl_r, 12.0 * s, p.elevated);
        c.stroke_round_rect(tbl_r, 12.0 * s, p.hairline, 1.0);

        if self.history.is_empty() {
            c.draw_text(
                st.hist_empty,
                tbl_r,
                &self.fonts.body_md,
                p.mute,
                TextAlign::Center,
            );
            return;
        }

        let hdr_h = 34.0 * s;
        c.draw_line(tbl_r.x, tbl_r.y + hdr_h, tbl_r.right(), tbl_r.y + hdr_h, p.hairline, 1.0);

        let c0 = tbl_r.x + 16.0 * s;
        let c1 = tbl_r.x + tbl_r.w * 0.24;
        let c2 = tbl_r.x + tbl_r.w * 0.48;
        let c3 = tbl_r.x + tbl_r.w * 0.68;
        let c4 = tbl_r.x + tbl_r.w * 0.84;

        c.draw_text(st.col_time, RectF::new(c0, tbl_r.y, c1 - c0, hdr_h), &self.fonts.body_sm, p.mute, TextAlign::Left);
        c.draw_text(st.col_source, RectF::new(c1, tbl_r.y, c2 - c1, hdr_h), &self.fonts.body_sm, p.mute, TextAlign::Left);
        c.draw_text(st.col_before_after, RectF::new(c2, tbl_r.y, c3 - c2, hdr_h), &self.fonts.body_sm, p.mute, TextAlign::Left);
        c.draw_text(st.col_freed, RectF::new(c3, tbl_r.y, c4 - c3 - 10.0 * s, hdr_h), &self.fonts.body_sm, p.mute, TextAlign::Right);
        c.draw_text(st.col_procs, RectF::new(c4, tbl_r.y, tbl_r.right() - c4 - 16.0 * s, hdr_h), &self.fonts.body_sm, p.mute, TextAlign::Right);

        let body_r = RectF::new(
            tbl_r.x + 1.0,
            tbl_r.y + hdr_h + 1.0,
            tbl_r.w - 2.0,
            tbl_r.h - hdr_h - 2.0,
        );
        let row_h = 36.0 * s;
        let total_h = (self.history.len() as f32 * row_h) as i32;
        self.max_scroll_history = (total_h - body_r.h as i32).max(0);
        self.scroll_history = self.scroll_history.clamp(0, self.max_scroll_history);

        c.push_clip(body_r);
        for (i, h_item) in self.history.iter().enumerate() {
            let ry = body_r.y + i as f32 * row_h - self.scroll_history as f32;
            if ry + row_h < body_r.y || ry > body_r.bottom() {
                continue;
            }
            c.draw_line(
                body_r.x + 14.0 * s,
                ry + row_h,
                body_r.right() - 14.0 * s,
                ry + row_h,
                p.hairline,
                1.0,
            );
            c.draw_text(&h_item.timestamp, RectF::new(c0, ry, c1 - c0, row_h), &self.fonts.mono, p.mute, TextAlign::Left);
            c.draw_text(&h_item.trigger, RectF::new(c1, ry, c2 - c1, row_h), &self.fonts.body_md, p.ink, TextAlign::Left);
            c.draw_text(
                &format!("{:.1}% → {:.1}%", h_item.percent_before, h_item.percent_after),
                RectF::new(c2, ry, c3 - c2, row_h),
                &self.fonts.mono,
                p.body,
                TextAlign::Left,
            );
            c.draw_text(
                &format_bytes_signed(h_item.freed_bytes),
                RectF::new(c3, ry, c4 - c3 - 10.0 * s, row_h),
                &self.fonts.mono_med,
                if h_item.freed_bytes > 0 { p.link } else { p.mute },
                TextAlign::Right,
            );
            c.draw_text(
                &format!("{} ({}ms)", h_item.processes_trimmed, h_item.duration_ms),
                RectF::new(c4, ry, tbl_r.right() - c4 - 16.0 * s, row_h),
                &self.fonts.body_sm,
                p.mute,
                TextAlign::Right,
            );
        }
        c.pop_clip();
        draw_scrollbar(c, p, body_r, self.scroll_history, self.max_scroll_history, s);
    }

    fn draw_geist_chart(&self, c: &Canvas<'_>, p: &Palette, plot: RectF) {
        let s = self.scale();
        if plot.w < 40.0 || plot.h < 40.0 {
            return;
        }

        for pct in [0, 25, 50, 75, 100] {
            let gy = plot.bottom() - (pct as f32 / 100.0) * plot.h;
            c.draw_line(plot.x, gy, plot.right(), gy, p.hairline, 1.0);
            c.draw_text(
                &format!("{}%", pct),
                RectF::new(plot.x - 40.0 * s, gy - 8.0 * s, 32.0 * s, 16.0 * s),
                &self.fonts.body_sm,
                p.faint,
                TextAlign::Right,
            );
        }

        if self.config.auto_clean_threshold_enabled {
            let th = self.config.auto_clean_threshold_percent as f32;
            let ty = plot.bottom() - (th / 100.0) * plot.h;
            c.draw_dashed_line(plot.x, ty, plot.right(), ty, p.warning, 1.2 * s);
        }

        if self.chart.len() >= 2 {
            let n = self.chart.len();
            let mut pts = Vec::with_capacity(n);
            for (i, sample) in self.chart.iter().enumerate() {
                let px = plot.x + (i as f32 / (n - 1) as f32) * plot.w;
                let py = plot.bottom() - (sample.percent.clamp(0.0, 100.0) / 100.0) * plot.h;
                pts.push(PointF { x: px, y: py });
            }

            let mut poly = Vec::with_capacity(n + 2);
            poly.push(PointF { x: pts[0].x, y: plot.bottom() });
            poly.extend_from_slice(&pts);
            poly.push(PointF { x: pts[n - 1].x, y: plot.bottom() });
            c.fill_vertical_gradient_polygon(
                &poly,
                plot.y,
                plot.bottom(),
                p.ink.with_alpha(if p.dark { 28 } else { 18 }),
                p.ink.with_alpha(0),
            );
            c.draw_polyline(&pts, p.ink, 1.8 * s);

            if plot.contains(self.mouse_x, self.mouse_y) {
                let frac = ((self.mouse_x - plot.x) / plot.w).clamp(0.0, 1.0);
                let idx = ((frac * (n - 1) as f32).round() as usize).min(n - 1);
                let pt = pts[idx];
                let sample = &self.chart[idx];

                c.draw_line(pt.x, plot.y, pt.x, plot.bottom(), p.hairline_strong, 1.0);
                c.fill_circle(pt.x, pt.y, 4.0 * s, p.ink);
                c.stroke_circle(pt.x, pt.y, 4.0 * s, p.elevated, 1.5 * s);

                let tip = format!(
                    "{}  •  {:.1}% ({})",
                    sample.time_label,
                    sample.percent,
                    format_bytes(sample.used_bytes)
                );
                let tip_r = RectF::new(plot.x + 8.0 * s, plot.y + 6.0 * s, 210.0 * s, 26.0 * s);
                c.fill_round_rect(
                    RectF::new(tip_r.x, tip_r.y + 2.0 * s, tip_r.w, tip_r.h),
                    6.0 * s,
                    p.shadow_whisper,
                );
                c.fill_round_rect(tip_r, 6.0 * s, p.elevated);
                c.stroke_round_rect(tip_r, 6.0 * s, p.hairline, 1.0);
                c.draw_text(
                    &tip,
                    RectF::new(tip_r.x + 10.0 * s, tip_r.y, tip_r.w - 20.0 * s, tip_r.h),
                    &self.fonts.body_sm,
                    p.ink,
                    TextAlign::Left,
                );
            }
        }
    }

    fn draw_primary_pill_cta(
        &mut self,
        c: &Canvas<'_>,
        p: &Palette,
        r: RectF,
        label: &str,
        icon: HugeIcon,
        action: Action,
    ) {
        let s = self.scale();
        let hov = r.contains(self.mouse_x, self.mouse_y);
        let bg = if hov {
            if p.dark { Color::rgb(206, 206, 212) } else { Color::rgb(52, 52, 52) }
        } else {
            p.ink
        };
        c.fill_round_rect(r, r.h * 0.5, bg);
        draw_hugeicon(c, icon, r.x + 22.0 * s, r.y + r.h * 0.5, 15.5 * s, p.on_ink);
        c.draw_text(
            label,
            RectF::new(r.x + 34.0 * s, r.y, r.w - 44.0 * s, r.h),
            &self.fonts.label_sm,
            p.on_ink,
            TextAlign::Center,
        );
        self.hits.push(HitRegion { rect: r, action });
    }

    fn draw_circular_icon_button(
        &mut self,
        c: &Canvas<'_>,
        p: &Palette,
        r: RectF,
        icon: HugeIcon,
        action: Action,
    ) {
        let s = self.scale();
        let hov = r.contains(self.mouse_x, self.mouse_y);
        c.fill_round_rect(r, r.h * 0.5, if hov { p.hover_bg } else { p.elevated });
        c.stroke_round_rect(
            r,
            r.h * 0.5,
            if hov { p.hairline_strong } else { p.hairline },
            1.0,
        );
        draw_hugeicon(
            c,
            icon,
            r.x + r.w * 0.5,
            r.y + r.h * 0.5,
            14.5 * s,
            if hov { p.ink } else { p.body },
        );
        self.hits.push(HitRegion { rect: r, action });
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_app_btn(
        &mut self,
        c: &Canvas<'_>,
        p: &Palette,
        r: RectF,
        icon: Option<HugeIcon>,
        label: &str,
        primary: bool,
        action: Action,
    ) {
        let s = self.scale();
        let hov = r.contains(self.mouse_x, self.mouse_y);
        let bg = if primary {
            if hov {
                if p.dark { Color::rgb(206, 206, 212) } else { Color::rgb(52, 52, 52) }
            } else {
                p.ink
            }
        } else if hov {
            p.hover_bg
        } else {
            p.elevated
        };
        c.fill_round_rect(r, 6.0 * s, bg);
        if !primary {
            c.stroke_round_rect(
                r,
                6.0 * s,
                if hov { p.hairline_strong } else { p.hairline },
                1.0,
            );
        }
        let fg = if primary { p.on_ink } else { p.ink };
        if let Some(ic) = icon {
            draw_hugeicon(c, ic, r.x + 15.0 * s, r.y + r.h * 0.5, 14.0 * s, fg);
            c.draw_text(
                label,
                RectF::new(r.x + 26.0 * s, r.y, r.w - 32.0 * s, r.h),
                &self.fonts.button_md,
                fg,
                TextAlign::Center,
            );
        } else {
            c.draw_text(label, r, &self.fonts.button_md, fg, TextAlign::Center);
        }
        self.hits.push(HitRegion { rect: r, action });
    }

    fn draw_app_toggle_btn(
        &mut self,
        c: &Canvas<'_>,
        p: &Palette,
        r: RectF,
        label: &str,
        active: bool,
        action: Action,
    ) {
        let s = self.scale();
        let hov = r.contains(self.mouse_x, self.mouse_y);
        c.fill_round_rect(
            r,
            6.0 * s,
            if active {
                p.ink
            } else if hov {
                p.hover_bg
            } else {
                p.elevated
            },
        );
        if !active {
            c.stroke_round_rect(r, 6.0 * s, p.hairline, 1.0);
        }
        let fg = if active { p.on_ink } else { p.body };
        c.draw_text(label, r, &self.fonts.button_md, fg, TextAlign::Center);
        self.hits.push(HitRegion { rect: r, action });
    }

    fn draw_table_btn(
        &mut self,
        c: &Canvas<'_>,
        p: &Palette,
        r: RectF,
        label: &str,
        primary: bool,
        action: Action,
    ) {
        let s = self.scale();
        let hov = r.contains(self.mouse_x, self.mouse_y);
        let bg = if primary {
            if hov { p.ink } else { p.hairline_soft }
        } else if hov {
            p.hover_bg
        } else {
            p.elevated
        };
        c.fill_round_rect(r, 6.0 * s, bg);
        c.stroke_round_rect(
            r,
            6.0 * s,
            if hov && primary { p.ink } else { p.hairline },
            1.0,
        );
        c.draw_text(
            label,
            r,
            &self.fonts.body_sm,
            if primary && hov { p.on_ink } else { p.ink },
            TextAlign::Center,
        );
        self.hits.push(HitRegion { rect: r, action });
    }

    fn draw_setting_toggle_row(
        &mut self,
        c: &Canvas<'_>,
        p: &Palette,
        r: RectF,
        label: &str,
        checked: bool,
        action: Action,
    ) {
        let s = self.scale();
        if r.contains(self.mouse_x, self.mouse_y) {
            c.fill_round_rect(r, 6.0 * s, p.hover_bg);
        }
        c.draw_text(
            label,
            RectF::new(r.x + 6.0 * s, r.y, r.w - 52.0 * s, r.h),
            &self.fonts.body_md,
            p.ink,
            TextAlign::Left,
        );
        let sw_w = 34.0 * s;
        let sw_h = 18.0 * s;
        let sw_r = RectF::new(
            r.right() - sw_w - 6.0 * s,
            r.y + (r.h - sw_h) * 0.5,
            sw_w,
            sw_h,
        );
        draw_geist_switch(c, p, sw_r, checked, s);
        self.hits.push(HitRegion { rect: r, action });
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_geist_slider(
        &mut self,
        c: &Canvas<'_>,
        p: &Palette,
        r: RectF,
        label: &str,
        value_text: &str,
        frac: f32,
        kind: SliderKind,
    ) {
        let s = self.scale();
        c.draw_text(
            label,
            RectF::new(r.x + 4.0 * s, r.y, r.w - 86.0 * s, 18.0 * s),
            &self.fonts.body_sm,
            p.body,
            TextAlign::Left,
        );
        c.draw_text(
            value_text,
            RectF::new(r.right() - 84.0 * s, r.y, 80.0 * s, 18.0 * s),
            &self.fonts.mono_med,
            p.ink,
            TextAlign::Right,
        );

        let track_r = RectF::new(r.x + 4.0 * s, r.y + 24.0 * s, r.w - 8.0 * s, 4.0 * s);
        let frac = frac.clamp(0.0, 1.0);
        c.fill_round_rect(track_r, 2.0 * s, p.hairline);
        c.fill_round_rect(
            RectF::new(track_r.x, track_r.y, (track_r.w * frac).max(4.0 * s), track_r.h),
            2.0 * s,
            p.link,
        );

        let knob_x = track_r.x + track_r.w * frac;
        let knob_y = track_r.y + track_r.h * 0.5;
        c.fill_circle(knob_x, knob_y, 6.5 * s, p.elevated);
        c.stroke_circle(knob_x, knob_y, 6.5 * s, p.link, 1.8 * s);

        let hit_r = RectF::new(track_r.x, track_r.y - 8.0 * s, track_r.w, 22.0 * s);
        self.hits.push(HitRegion {
            rect: hit_r,
            action: Action::SliderTrack(kind),
        });
    }
}

fn draw_hero_card_background(c: &Canvas<'_>, p: &Palette, hero_r: RectF, s: f32) {
    c.fill_round_rect(
        RectF::new(hero_r.x, hero_r.y + 1.5 * s, hero_r.w, hero_r.h),
        16.0 * s,
        p.shadow_whisper,
    );
    c.fill_round_rect(hero_r, 16.0 * s, p.elevated);

    let clipped = c.push_round_clip(hero_r, 16.0 * s);
    let a_hi: u8 = if p.dark { 32 } else { 26 };
    let a_lo: u8 = if p.dark { 22 } else { 18 };
    c.fill_radial_bloom(
        hero_r.right() - 240.0 * s,
        hero_r.y + 14.0 * s,
        210.0 * s,
        130.0 * s,
        p.mesh_cyan.with_alpha(a_lo),
    );
    c.fill_radial_bloom(
        hero_r.right() - 140.0 * s,
        hero_r.y + 34.0 * s,
        200.0 * s,
        135.0 * s,
        p.mesh_blue.with_alpha(a_hi),
    );
    c.fill_radial_bloom(
        hero_r.right() - 72.0 * s,
        hero_r.y + 58.0 * s,
        170.0 * s,
        125.0 * s,
        p.mesh_violet.with_alpha(a_lo),
    );
    c.fill_radial_bloom(
        hero_r.right() - 22.0 * s,
        hero_r.y + 82.0 * s,
        145.0 * s,
        115.0 * s,
        p.mesh_pink.with_alpha(a_lo),
    );
    c.fill_radial_bloom(
        hero_r.right() - 14.0 * s,
        hero_r.bottom() - 14.0 * s,
        135.0 * s,
        95.0 * s,
        p.mesh_amber.with_alpha(a_lo),
    );
    c.pop_round_clip(clipped);
    c.stroke_round_rect(hero_r, 16.0 * s, p.hairline, 1.0);
}

fn draw_geist_switch(c: &Canvas<'_>, p: &Palette, r: RectF, checked: bool, s: f32) {
    let rad = r.h * 0.5;
    c.fill_round_rect(r, rad, if checked { p.link } else { p.hairline_soft });
    if !checked {
        c.stroke_round_rect(r, rad, p.hairline_strong, 1.0);
    }
    let knob_r = (r.h * 0.5) - 2.8 * s;
    let kx = if checked {
        r.right() - r.h * 0.5
    } else {
        r.x + r.h * 0.5
    };
    let knob_col = if checked {
        Color::rgb(255, 255, 255)
    } else if p.dark {
        Color::rgb(138, 138, 150)
    } else {
        p.elevated
    };
    c.fill_circle(kx, r.y + r.h * 0.5, knob_r.max(3.0), knob_col);
    if !checked && !p.dark {
        c.stroke_circle(kx, r.y + r.h * 0.5, knob_r.max(3.0), p.hairline_strong, 0.8);
    }
}

fn draw_scrollbar(c: &Canvas<'_>, p: &Palette, view: RectF, scroll: i32, max_scroll: i32, s: f32) {
    if max_scroll <= 0 {
        return;
    }
    let total = view.h + max_scroll as f32;
    let thumb_h = ((view.h / total) * view.h).max(28.0 * s);
    let frac = scroll as f32 / max_scroll as f32;
    let ty = view.y + frac * (view.h - thumb_h);
    let bar = RectF::new(view.right() - 6.0 * s, ty + 2.0 * s, 4.0 * s, thumb_h - 4.0 * s);
    c.fill_round_rect(bar, 2.0 * s, p.hairline_strong);
}

pub fn launch_gui(start_minimized_flag: bool) -> Result<(), String> {
    launch_gui_with_options(start_minimized_flag, None)
}

pub fn launch_gui_with_options(
    start_minimized_flag: bool,
    lang_override: Option<Language>,
) -> Result<(), String> {
    let instance_mutex = match AppState::acquire_instance_mutex() {
        Some(h) => h,
        None => {
            if !start_minimized_flag {
                let class_w = to_wide_null(WINDOW_CLASS_NAME);
                unsafe {
                    let existing = FindWindowW(class_w.as_ptr(), std::ptr::null());
                    if !existing.is_null() {
                        PostMessageW(existing, WM_SHOW_EXISTING, 0, 0);
                    }
                }
            }
            return Ok(());
        }
    };

    let engine = Rc::new(RenderEngine::new()?);

    let mut config = AppConfig::load();
    if let Some(lang) = lang_override {
        config.language = lang;
        i18n::set_active_language(lang);
    }
    let initial_banner = if take_config_corrupt_warning() {
        Some((tr(config.language).msg_config_corrupt.to_string(), true))
    } else {
        None
    };
    let initial_stats = MemoryStats::collect().unwrap_or_default();
    let start_hidden = start_minimized_flag || config.start_minimized;

    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        let class_name = to_wide_null(WINDOW_CLASS_NAME);
        let title = to_wide_null("Ferram");

        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: class_name.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        RegisterClassExW(&wc);

        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            860,
            580,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            if !instance_mutex.is_null() {
                CloseHandle(instance_mutex);
            }
            return Err(i18n::current().err_window_create.to_string());
        }

        let _ = ChangeWindowMessageFilterEx(hwnd, WM_SHOW_EXISTING, MSGFLT_ALLOW, std::ptr::null_mut());

        let dpi = GetDpiForWindow(hwnd).max(96);
        let scale = dpi as f32 / 96.0;
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            (860.0 * scale) as i32,
            (580.0 * scale) as i32,
            SWP_NOZORDER | SWP_NOACTIVATE | 0x0002,
        );

        let fonts = FontSet::new(&engine.dwrite, dpi);
        let p = palette(config.dark_mode);
        apply_dwm_styling(hwnd, config.dark_mode, p.canvas);

        let edit_class = to_wide_null("EDIT");
        let excl_edit = CreateWindowExW(
            0,
            edit_class.as_ptr(),
            to_wide_null("").as_ptr(),
            WS_CHILD | WS_TABSTOP | ES_AUTOHSCROLL as u32,
            0,
            0,
            100,
            24,
            hwnd,
            IDC_EXCL_EDIT as _,
            hinst,
            std::ptr::null(),
        );
        SendMessageW(excl_edit, WM_SETFONT, fonts.edit_hfont as WPARAM, 1);

        let mut chart = VecDeque::with_capacity(MAX_CHART_POINTS);
        chart.push_back(ChartSample {
            percent: initial_stats.physical_percent,
            used_bytes: initial_stats.physical_used,
            time_label: chrono::Local::now().format("%H:%M:%S").to_string(),
        });

        let tip = format!(
            "Ferram — {:.1}% ({} / {})",
            initial_stats.physical_percent,
            format_bytes(initial_stats.physical_used),
            format_bytes(initial_stats.physical_total)
        );
        let tray = NativeTray::new(hwnd, initial_stats.physical_percent, &tip);
        let window_icon = create_ferram_window_icon();

        let mut rc: RECT = std::mem::zeroed();
        GetClientRect(hwnd, &mut rc);

        let mut state = Box::new(AppState {
            hwnd,
            dpi,
            width: rc.right - rc.left,
            height: rc.bottom - rc.top,
            engine,
            fonts,
            edit_bg_brush: CreateSolidBrush(p.elevated.colorref()),
            cursor_arrow: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            cursor_hand: LoadCursorW(std::ptr::null_mut(), IDC_HAND),
            surface: None,
            hero_bg_cache: None,
            buf_w: 0,
            buf_h: 0,
            is_background_mode: start_hidden,
            excl_edit,
            tray: Some(tray),
            window_icon,
            instance_mutex,
            is_admin: is_elevated(),
            allow_close: false,
            tab: Tab::Overview,
            settings_page: SettingsPage::General,
            config: config.clone(),
            stats: initial_stats,
            chart,
            history: load_history(),
            autostart_mode: autostart::registry_status_fast(),
            autostart_seq: 0,
            autostart_toggle_busy: false,
            pending_autostart_event: Arc::new(Mutex::new(None)),
            last_auto_threshold_clean: None,
            last_auto_interval_clean: Instant::now(),
            threshold_rearmed: true,
            threshold_backoff_level: 0,
            is_threshold_auto_clean: false,
            slider_dirty: false,
            is_cleaning: false,
            pending_clean_result: Arc::new(Mutex::new(None)),
            banner: initial_banner,
            mouse_x: -1.0,
            mouse_y: -1.0,
            tracking_mouse: false,
            hovered_idx: None,
            hovered_chart_idx: None,
            dragging_slider: None,
            chart_plot_rect: None,
            hits: Vec::new(),
            scroll_settings: 0,
            scroll_history: 0,
            max_scroll_settings: 0,
            max_scroll_history: 0,
        });
        state.update_window_icon();
        state.update_edit_placeholders();
        state.sync_child_controls();
        state.run_autostart_reconcile_async();

        if config.clean_on_startup {
            let trig = tr(config.language).auto_badge;
            state.start_clean(config.clean_options.clone(), trig, false, false);
        }

        let state_ptr = Box::into_raw(state);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);

        if start_hidden {
            (*state_ptr).hide_to_tray();
        } else {
            (*state_ptr).configure_refresh_timer(false);
            ShowWindow(hwnd, SW_SHOW);
        }

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        let final_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
        if !final_ptr.is_null() {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let mut boxed = Box::from_raw(final_ptr);
            boxed.destroy_backbuffer();
            if !boxed.edit_bg_brush.is_null() {
                DeleteObject(boxed.edit_bg_brush);
            }
            if !boxed.window_icon.is_null() {
                DestroyIcon(boxed.window_icon);
            }
            boxed.release_instance_mutex();
        }
    }

    Ok(())
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let state = &mut *ptr;

    match msg {
        WM_ERASEBKGND => 1,

        WM_GETMINMAXINFO => {
            let mmi = &mut *(lparam as *mut MINMAXINFO);
            let s = state.scale();
            mmi.ptMinTrackSize = POINT {
                x: (760.0 * s) as i32,
                y: (520.0 * s) as i32,
            };
            0
        }

        WM_DPICHANGED => {
            let new_dpi = (wparam & 0xFFFF) as u32;
            if new_dpi >= 96 {
                state.dpi = new_dpi;
                let new_fonts = FontSet::new(&state.engine.dwrite, new_dpi);
                SendMessageW(state.excl_edit, WM_SETFONT, new_fonts.edit_hfont as WPARAM, 1);
                state.fonts = new_fonts;
            }
            let suggested = &*(lparam as *const RECT);
            SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                suggested.left,
                suggested.top,
                suggested.right - suggested.left,
                suggested.bottom - suggested.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            InvalidateRect(hwnd, std::ptr::null(), 0);
            0
        }

        WM_SIZE => {
            if wparam == SIZE_MINIMIZED as usize {
                state.destroy_backbuffer();
                if !state.is_background_mode {
                    state.configure_refresh_timer(true);
                }
                return 0;
            }
            if state.is_background_mode && IsWindowVisible(hwnd) != 0 {
                state.configure_refresh_timer(false);
            }
            state.width = (lparam & 0xFFFF) as i16 as i32;
            state.height = ((lparam >> 16) & 0xFFFF) as i16 as i32;
            InvalidateRect(hwnd, std::ptr::null(), 0);
            0
        }

        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            state.paint(hdc);
            EndPaint(hwnd, &ps);
            0
        }

        WM_TIMER => {
            if wparam == TIMER_REFRESH {
                state.on_timer_tick();
            }
            0
        }

        WM_TRAYICON => {
            state.handle_tray_message(lparam);
            0
        }

        WM_TRAY_ACTION => {
            if let Some(act) = TrayAction::from_wparam(wparam) {
                state.handle_tray_action(act);
            }
            0
        }

        WM_TRAY_POPUP_CLOSED => {
            if let Some(ref mut tray) = state.tray {
                tray.on_popup_closed(lparam as HWND);
            }
            0
        }

        WM_AUTOSTART_EVENT => {
            state.on_autostart_event();
            0
        }

        WM_CLEAN_DONE => {
            state.on_clean_done();
            0
        }

        WM_SHOW_EXISTING => {
            state.show_from_tray();
            0
        }

        WM_CTLCOLOREDIT => {
            let hdc = wparam as HDC;
            let p = palette(state.config.dark_mode);
            SetTextColor(hdc, p.ink.colorref());
            SetBkColor(hdc, p.elevated.colorref());
            state.edit_bg_brush as LRESULT
        }

        WM_MOUSEMOVE => {
            state.mouse_x = (lparam & 0xFFFF) as i16 as f32;
            state.mouse_y = ((lparam >> 16) & 0xFFFF) as i16 as f32;

            if !state.tracking_mouse {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut tme);
                state.tracking_mouse = true;
            }

            if let Some((kind, rect)) = state.dragging_slider {
                state.update_slider_from_x(kind, rect, state.mouse_x);
                InvalidateRect(hwnd, std::ptr::null(), 0);
                return 0;
            }

            let new_hover = state
                .hits
                .iter()
                .position(|hr| hr.rect.contains(state.mouse_x, state.mouse_y));
            let new_chart_idx = state.compute_hovered_chart_idx();

            if new_hover != state.hovered_idx || new_chart_idx != state.hovered_chart_idx {
                state.hovered_idx = new_hover;
                state.hovered_chart_idx = new_chart_idx;
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            0
        }

        WM_MOUSELEAVE => {
            state.tracking_mouse = false;
            state.mouse_x = -1.0;
            state.mouse_y = -1.0;
            state.hovered_idx = None;
            state.hovered_chart_idx = None;
            InvalidateRect(hwnd, std::ptr::null(), 0);
            0
        }

        WM_SETCURSOR => {
            if (lparam & 0xFFFF) as u32 == 1 {
                let cursor = if state.hovered_idx.is_some() || state.dragging_slider.is_some() {
                    state.cursor_hand
                } else {
                    state.cursor_arrow
                };
                SetCursor(cursor);
                return 1;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }

        WM_LBUTTONDOWN => {
            state.mouse_x = (lparam & 0xFFFF) as i16 as f32;
            state.mouse_y = ((lparam >> 16) & 0xFFFF) as i16 as f32;
            if let Some(hit) = state
                .hits
                .iter()
                .rev()
                .find(|hr| hr.rect.contains(state.mouse_x, state.mouse_y))
                .cloned()
            {
                state.execute_action(hit.action, hit.rect);
            }
            0
        }

        WM_LBUTTONUP | WM_CAPTURECHANGED => {
            if state.dragging_slider.is_some() || state.slider_dirty {
                state.finish_slider_drag();
            }
            0
        }

        WM_MOUSEWHEEL => {
            let delta = ((wparam >> 16) & 0xFFFF) as i16;
            let step = -(delta as i32 / 120) * (54.0 * state.scale()) as i32;
            if state.tab == Tab::Settings {
                match state.settings_page {
                    SettingsPage::General | SettingsPage::Memory => {
                        state.scroll_settings =
                            (state.scroll_settings + step).clamp(0, state.max_scroll_settings);
                    }
                    SettingsPage::History => {
                        state.scroll_history =
                            (state.scroll_history + step).clamp(0, state.max_scroll_history);
                    }
                }
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            0
        }

        WM_CLOSE => {
            if !state.allow_close && state.config.minimize_to_tray_on_close {
                state.hide_to_tray();
                0
            } else {
                DestroyWindow(hwnd);
                0
            }
        }

        WM_DESTROY => {
            KillTimer(hwnd, TIMER_REFRESH);
            state.tray = None;
            PostQuitMessage(0);
            0
        }

        _ => {
            let is_taskbar_created = state
                .tray
                .as_ref()
                .map(|t| t.taskbar_created_msg() != 0 && msg == t.taskbar_created_msg())
                .unwrap_or(false);
            if is_taskbar_created {
                state.readd_tray();
                return 0;
            }
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
    }
}

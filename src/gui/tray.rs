use std::ffi::c_void;

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateBitmap, CreateCompatibleDC, CreateDIBSection, DeleteDC,
    DeleteObject, EndPaint, GetMonitorInfoW, InvalidateRect, MonitorFromPoint, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, MONITORINFO, MONITOR_DEFAULTTONEAREST, PAINTSTRUCT,
    SRCCOPY,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT, VK_ESCAPE,
};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateIconIndirect, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetMessageW, GetWindowLongPtrW, LoadCursorW, RegisterClassExW,
    SetCursor, SetForegroundWindow, SetWindowLongPtrW, ShowWindow, TranslateMessage, CS_DROPSHADOW,
    CS_HREDRAW, CS_VREDRAW, GWLP_USERDATA, HICON, ICONINFO, IDC_ARROW, IDC_HAND, MSG, SW_SHOW,
    WA_INACTIVE, WM_ACTIVATE, WM_APP, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_MOUSEMOVE, WM_PAINT, WM_SETCURSOR, WNDCLASSEXW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows_sys::Win32::UI::Controls::WM_MOUSELEAVE;

use crate::gui::icons::{draw_hugeicon, HugeIcon};
use crate::gui::renderer::{Canvas, FontSet, RectF, RenderEngine, TextAlign};
use crate::gui::theme::{palette, telemetry_status_color};
use crate::i18n::Strings;
use crate::memory::stats::MemoryStats;
use crate::memory::winapi::to_wide_null;
use crate::memory::format_bytes;

pub const WM_TRAYICON: u32 = WM_APP + 10;
const TRAY_UID: u32 = 0x5241;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    ShowWindow,
    CleanNow,
    Quit,
}

pub struct NativeTray {
    hwnd: HWND,
    hicon: HICON,
    last_percent_int: i32,
    added: bool,
}

impl NativeTray {
    pub fn new(hwnd: HWND, initial_percent: f32, tooltip: &str) -> Self {
        let pct_int = initial_percent.round().clamp(0.0, 99.0) as i32;
        let hicon = create_geist_tray_icon(pct_int as u8);
        let mut tray = Self {
            hwnd,
            hicon,
            last_percent_int: pct_int,
            added: false,
        };
        tray.add(tooltip);
        tray
    }

    fn add(&mut self, tooltip: &str) {
        let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = self.hwnd;
        nid.uID = TRAY_UID;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAYICON;
        nid.hIcon = self.hicon;
        write_tip(&mut nid.szTip, tooltip);

        unsafe {
            self.added = Shell_NotifyIconW(NIM_ADD, &nid) != 0;
        }
    }

    pub fn update(&mut self, percent: f32, tooltip: &str) {
        if !self.added {
            return;
        }
        let pct_int = percent.round().clamp(0.0, 99.0) as i32;
        let icon_changed = pct_int != self.last_percent_int;
        if icon_changed {
            let new_icon = create_geist_tray_icon(pct_int as u8);
            if !new_icon.is_null() {
                if !self.hicon.is_null() {
                    unsafe {
                        DestroyIcon(self.hicon);
                    }
                }
                self.hicon = new_icon;
                self.last_percent_int = pct_int;
            }
        }

        let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = self.hwnd;
        nid.uID = TRAY_UID;
        nid.uFlags = if icon_changed {
            NIF_ICON | NIF_TIP
        } else {
            NIF_TIP
        };
        nid.hIcon = self.hicon;
        write_tip(&mut nid.szTip, tooltip);

        unsafe {
            Shell_NotifyIconW(NIM_MODIFY, &nid);
        }
    }

    pub fn show_geist_menu(
        &self,
        engine: &RenderEngine,
        fonts: &FontSet,
        stats: &MemoryStats,
        dark_mode: bool,
        dpi: u32,
        strings: &'static Strings,
    ) -> Option<TrayAction> {
        show_custom_geist_popup(engine, fonts, stats, dark_mode, dpi, strings)
    }
}

impl Drop for NativeTray {
    fn drop(&mut self) {
        unsafe {
            if self.added {
                let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
                nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
                nid.hWnd = self.hwnd;
                nid.uID = TRAY_UID;
                Shell_NotifyIconW(NIM_DELETE, &nid);
            }
            if !self.hicon.is_null() {
                DestroyIcon(self.hicon);
            }
        }
    }
}

fn write_tip(dst: &mut [u16], text: &str) {
    dst.fill(0);
    let max_chars = dst.len().saturating_sub(1);
    for (i, ch) in text.encode_utf16().take(max_chars).enumerate() {
        dst[i] = ch;
    }
}

struct PopupState<'a> {
    engine: &'a RenderEngine,
    fonts: &'a FontSet,
    stats: MemoryStats,
    dark_mode: bool,
    scale: f32,
    width: i32,
    height: i32,
    strings: &'static Strings,
    hovered: Option<usize>,
    tracking: bool,
    item_rects: [(RectF, TrayAction); 3],
    selected: Option<TrayAction>,
    done: bool,
}

fn show_custom_geist_popup(
    engine: &RenderEngine,
    fonts: &FontSet,
    stats: &MemoryStats,
    dark_mode: bool,
    dpi: u32,
    strings: &'static Strings,
) -> Option<TrayAction> {
    let s = dpi as f32 / 96.0;
    let w = (232.0 * s).round() as i32;
    let h = (182.0 * s).round() as i32;

    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        let cls = to_wide_null("RamOptimizerGeistTrayPopup");
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: CS_HREDRAW | CS_VREDRAW | CS_DROPSHADOW,
            lpfnWndProc: Some(popup_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: std::ptr::null_mut(),
            hCursor: LoadCursorW(std::ptr::null_mut(), IDC_ARROW),
            hbrBackground: std::ptr::null_mut(),
            lpszMenuName: std::ptr::null(),
            lpszClassName: cls.as_ptr(),
            hIconSm: std::ptr::null_mut(),
        };
        RegisterClassExW(&wc);

        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);

        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        let (x, y) = if GetMonitorInfoW(hmon, &mut mi) != 0 {
            let wa = mi.rcWork;
            let margin = (8.0 * s) as i32;
            let mut px = pt.x - w / 2;
            let mut py = pt.y - h - margin;
            if py < wa.top + margin {
                py = pt.y + margin;
            }
            if px + w > wa.right - margin {
                px = wa.right - margin - w;
            }
            if px < wa.left + margin {
                px = wa.left + margin;
            }
            if py + h > wa.bottom - margin {
                py = wa.bottom - margin - h;
            }
            (px, py)
        } else {
            (pt.x - w, pt.y - h)
        };

        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            cls.as_ptr(),
            to_wide_null("").as_ptr(),
            WS_POPUP,
            x,
            y,
            w,
            h,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            hinst,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return None;
        }

        let corner: i32 = 2;
        let _ = DwmSetWindowAttribute(
            hwnd,
            33,
            &corner as *const _ as *const c_void,
            std::mem::size_of::<i32>() as u32,
        );

        let pad = 6.0 * s;
        let iw = w as f32 - pad * 2.0;
        let row_h = 34.0 * s;
        let y0 = 64.0 * s;
        let item_rects = [
            (RectF::new(pad, y0, iw, row_h), TrayAction::CleanNow),
            (
                RectF::new(pad, y0 + row_h + 2.0 * s, iw, row_h),
                TrayAction::ShowWindow,
            ),
            (
                RectF::new(pad, y0 + row_h * 2.0 + 11.0 * s, iw, row_h),
                TrayAction::Quit,
            ),
        ];

        let mut state = PopupState {
            engine,
            fonts,
            stats: stats.clone(),
            dark_mode,
            scale: s,
            width: w,
            height: h,
            strings,
            hovered: None,
            tracking: false,
            item_rects,
            selected: None,
            done: false,
        };

        SetWindowLongPtrW(hwnd, GWLP_USERDATA, &mut state as *mut PopupState as isize);
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
        InvalidateRect(hwnd, std::ptr::null(), 0);

        let mut msg: MSG = std::mem::zeroed();
        while !state.done && GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        DestroyWindow(hwnd);
        state.selected
    }
}

unsafe extern "system" fn popup_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut PopupState<'_>;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let st = &mut *ptr;

    match msg {
        WM_ERASEBKGND => 1,
        WM_ACTIVATE => {
            if (wparam & 0xFFFF) as u32 == WA_INACTIVE {
                st.done = true;
            }
            0
        }
        WM_KEYDOWN => {
            if wparam == VK_ESCAPE as usize {
                st.done = true;
            }
            0
        }
        WM_MOUSEMOVE => {
            if !st.tracking {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut tme);
                st.tracking = true;
            }
            let mx = (lparam & 0xFFFF) as i16 as f32;
            let my = ((lparam >> 16) & 0xFFFF) as i16 as f32;
            let new_hov = st.item_rects.iter().position(|(r, _)| r.contains(mx, my));
            if new_hov != st.hovered {
                st.hovered = new_hov;
                InvalidateRect(hwnd, std::ptr::null(), 0);
            }
            0
        }
        WM_MOUSELEAVE => {
            st.tracking = false;
            st.hovered = None;
            InvalidateRect(hwnd, std::ptr::null(), 0);
            0
        }
        WM_SETCURSOR => {
            SetCursor(LoadCursorW(
                std::ptr::null_mut(),
                if st.hovered.is_some() {
                    IDC_HAND
                } else {
                    IDC_ARROW
                },
            ));
            1
        }
        WM_LBUTTONDOWN => {
            let mx = (lparam & 0xFFFF) as i16 as f32;
            let my = ((lparam >> 16) & 0xFFFF) as i16 as f32;
            if let Some((_, act)) = st.item_rects.iter().find(|(r, _)| r.contains(mx, my)) {
                st.selected = Some(*act);
            }
            st.done = true;
            0
        }
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let hdc = BeginPaint(hwnd, &mut ps);
            paint_popup(hdc, st);
            EndPaint(hwnd, &ps);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn paint_popup(hdc: windows_sys::Win32::Graphics::Gdi::HDC, st: &PopupState<'_>) {
    let target = match st.engine.create_surface(hdc, st.width, st.height) {
        Some(t) => t,
        None => return,
    };
    let mem_dc = target.GetMemoryDC().0 as windows_sys::Win32::Graphics::Gdi::HDC;

    let p = palette(st.dark_mode);
    let s = st.scale;
    let w = st.width as f32;
    let h = st.height as f32;

    {
        let c = Canvas::new(st.engine, &target);
        c.fill_rect(RectF::new(0.0, 0.0, w, h), p.elevated);
        c.stroke_round_rect(RectF::new(0.0, 0.0, w, h), 8.0 * s, p.hairline, 1.0);

        let pct_col = telemetry_status_color(st.stats.physical_percent, &p);
        c.draw_text(
            "RAM",
            RectF::new(14.0 * s, 10.0 * s, 50.0 * s, 20.0 * s),
            &st.fonts.label_sm,
            p.mute,
            TextAlign::Left,
        );
        c.draw_text(
            &format!("{:.1}%", st.stats.physical_percent),
            RectF::new(w - 94.0 * s, 10.0 * s, 80.0 * s, 20.0 * s),
            &st.fonts.mono_med,
            pct_col,
            TextAlign::Right,
        );
        c.draw_text(
            &format!(
                "{} / {}",
                format_bytes(st.stats.physical_used),
                format_bytes(st.stats.physical_total)
            ),
            RectF::new(14.0 * s, 28.0 * s, w - 28.0 * s, 16.0 * s),
            &st.fonts.body_sm,
            p.body,
            TextAlign::Left,
        );

        let bar_r = RectF::new(14.0 * s, 48.0 * s, w - 28.0 * s, 4.0 * s);
        c.fill_round_rect(bar_r, 2.0 * s, p.hairline_soft);
        let fill_w = (st.stats.physical_percent.clamp(0.0, 100.0) / 100.0) * bar_r.w;
        c.fill_round_rect(
            RectF::new(bar_r.x, bar_r.y, fill_w.max(4.0 * s), bar_r.h),
            2.0 * s,
            p.ink,
        );

        c.draw_line(0.0, 58.0 * s, w, 58.0 * s, p.hairline, 1.0);

        let items = [
            (HugeIcon::Flash, st.strings.tray_clean, false),
            (HugeIcon::ExternalOpen, st.strings.tray_open, false),
            (HugeIcon::PowerOff, st.strings.tray_quit, true),
        ];

        for (idx, ((r, _), (icon, label, danger))) in
            st.item_rects.iter().zip(items.iter()).enumerate()
        {
            if idx == 2 {
                let div_y = r.y - 5.0 * s;
                c.draw_line(8.0 * s, div_y, w - 8.0 * s, div_y, p.hairline, 1.0);
            }
            let hov = st.hovered == Some(idx);
            if hov {
                c.fill_round_rect(
                    *r,
                    6.0 * s,
                    if *danger { p.error_soft } else { p.hover_bg },
                );
            }
            let fg = if *danger && hov {
                p.error
            } else if *danger {
                p.body
            } else {
                p.ink
            };
            draw_hugeicon(&c, *icon, r.x + 17.0 * s, r.y + r.h * 0.5, 14.5 * s, fg);
            c.draw_text(
                label,
                RectF::new(r.x + 32.0 * s, r.y, r.w - 40.0 * s, r.h),
                &st.fonts.body_md,
                fg,
                TextAlign::Left,
            );
        }
    }

    BitBlt(hdc, 0, 0, st.width, st.height, mem_dc, 0, 0, SRCCOPY);
}

const DIGITS_5X7: [[u8; 7]; 10] = [
    [0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
    [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
    [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
    [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
    [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
    [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
    [0b01110, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110],
    [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
    [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
    [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110],
];

pub fn create_geist_tray_icon(percent: u8) -> HICON {
    const W: i32 = 32;
    const H: i32 = 32;

    let pct = percent.min(99);
    let bg: [u8; 4] = if pct >= 90 {
        [77, 72, 229, 255]
    } else if pct >= 82 {
        [35, 166, 245, 255]
    } else {
        [23, 23, 23, 255]
    };
    let border: [u8; 4] = [74, 74, 82, 255];
    let fg: [u8; 4] = [250, 250, 250, 255];

    let mut pixels = vec![0u8; (W * H * 4) as usize];

    for y in 1..31 {
        for x in 1..31 {
            let dx = if x < 6 {
                6 - x
            } else if x > 25 {
                x - 25
            } else {
                0
            };
            let dy = if y < 6 {
                6 - y
            } else if y > 25 {
                y - 25
            } else {
                0
            };
            let d2 = dx * dx + dy * dy;
            if d2 <= 28 {
                let is_border = x == 1 || x == 30 || y == 1 || y == 30 || d2 >= 20;
                let idx = ((y * W + x) * 4) as usize;
                pixels[idx..idx + 4].copy_from_slice(if is_border { &border } else { &bg });
            }
        }
    }

    let d1 = (pct / 10) as usize;
    let d2 = (pct % 10) as usize;
    let draw_digit = |pixels: &mut [u8], digit: usize, ox: i32, oy: i32| {
        let rows = DIGITS_5X7[digit];
        for (ry, &mask) in rows.iter().enumerate() {
            for rx in 0..5 {
                if (mask & (1 << (4 - rx))) != 0 {
                    for sy in 0..2 {
                        for sx in 0..2 {
                            let px = ox + rx * 2 + sx;
                            let py = oy + (ry as i32) * 2 + sy;
                            if (0..W).contains(&px) && (0..H).contains(&py) {
                                let idx = ((py * W + px) * 4) as usize;
                                pixels[idx..idx + 4].copy_from_slice(&fg);
                            }
                        }
                    }
                }
            }
        }
    };

    if pct >= 10 {
        draw_digit(&mut pixels, d1, 5, 9);
        draw_digit(&mut pixels, d2, 17, 9);
    } else {
        draw_digit(&mut pixels, d2, 11, 9);
    }

    unsafe {
        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = W;
        bmi.bmiHeader.biHeight = -H;
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;

        let hdc = CreateCompatibleDC(std::ptr::null_mut());
        let mut bits: *mut c_void = std::ptr::null_mut();
        let hbm_color = CreateDIBSection(
            hdc,
            &bmi,
            DIB_RGB_COLORS,
            &mut bits,
            std::ptr::null_mut(),
            0,
        );
        DeleteDC(hdc);

        if hbm_color.is_null() || bits.is_null() {
            return std::ptr::null_mut();
        }
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u8, pixels.len());

        let hbm_mask = CreateBitmap(W, H, 1, 1, std::ptr::null());
        let ii = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };
        let hicon = CreateIconIndirect(&ii);

        DeleteObject(hbm_color);
        DeleteObject(hbm_mask);
        hicon
    }
}

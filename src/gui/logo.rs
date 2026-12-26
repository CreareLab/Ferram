use std::ffi::c_void;

use windows_sys::Win32::Graphics::Gdi::{
    CreateBitmap, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateIconIndirect, HICON, ICONINFO};

use crate::gui::renderer::{Canvas, PointF, RectF};
use crate::gui::theme::Palette;
use crate::gui::tray::build_icon_and_mask_32x32;

pub fn draw_ferram_logo(c: &Canvas<'_>, p: &Palette, r: RectF) {
    let k = r.w / 24.0;
    let ox = r.x;
    let oy = r.y;
    let pt = |x: f32, y: f32| PointF {
        x: ox + x * k,
        y: oy + y * k,
    };

    c.fill_round_rect(r, 6.5 * k, p.ink);

    let top_bar = [
        pt(5.2, 5.4),
        pt(19.2, 5.4),
        pt(17.1, 8.9),
        pt(5.2, 8.9),
    ];
    c.fill_polygon(&top_bar, p.on_ink);

    let mid_bar = [
        pt(5.2, 10.6),
        pt(15.6, 10.6),
        pt(13.5, 14.0),
        pt(5.2, 14.0),
    ];
    c.fill_polygon(&mid_bar, p.on_ink);

    let stem = [
        pt(5.2, 15.6),
        pt(9.2, 15.6),
        pt(9.2, 18.9),
        pt(5.2, 18.9),
    ];
    c.fill_polygon(&stem, p.on_ink);

    let accent_notch = [
        pt(15.8, 15.6),
        pt(18.8, 15.6),
        pt(16.7, 18.9),
        pt(13.7, 18.9),
    ];
    c.fill_polygon(&accent_notch, p.link);
}

pub fn create_ferram_window_icon() -> HICON {
    const W: i32 = 32;
    const H: i32 = 32;
    let mut pixels = vec![0u8; (W * H * 4) as usize];

    let bg: [u8; 4] = [23, 23, 23, 255];
    let border: [u8; 4] = [68, 68, 76, 255];
    let fg: [u8; 4] = [250, 250, 250, 255];
    let accent: [u8; 4] = [243, 112, 0, 255];

    for py in 0..H {
        for px in 0..W {
            let mut acc = [0.0f32; 4];
            for sy in 0..2 {
                for sx in 0..2 {
                    let u = (px as f32 + (sx as f32 + 0.5) * 0.5) * (24.0 / 32.0);
                    let v = (py as f32 + (sy as f32 + 0.5) * 0.5) * (24.0 / 32.0);

                    let sample = sample_logo_pixel(u, v, bg, border, fg, accent);
                    for ch in 0..4 {
                        acc[ch] += sample[ch] as f32 * 0.25;
                    }
                }
            }
            let idx = ((py * W + px) * 4) as usize;
            for ch in 0..4 {
                pixels[idx + ch] = acc[ch].round().clamp(0.0, 255.0) as u8;
            }
        }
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
            if !hbm_color.is_null() {
                DeleteObject(hbm_color);
            }
            return std::ptr::null_mut();
        }
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u8, pixels.len());

        let mask_bits = build_icon_and_mask_32x32(&pixels);
        let hbm_mask = CreateBitmap(W, H, 1, 1, mask_bits.as_ptr() as *const c_void);
        if hbm_mask.is_null() {
            DeleteObject(hbm_color);
            return std::ptr::null_mut();
        }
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

fn sample_logo_pixel(
    u: f32,
    v: f32,
    bg: [u8; 4],
    border: [u8; 4],
    fg: [u8; 4],
    accent: [u8; 4],
) -> [u8; 4] {
    let cx = (u - 12.0).abs();
    let cy = (v - 12.0).abs();
    let half = 11.0;
    let rad = 5.8;
    let qx = (cx - (half - rad)).max(0.0);
    let qy = (cy - (half - rad)).max(0.0);
    let dist = (qx * qx + qy * qy).sqrt() - rad;

    if dist > 0.0 {
        return [0, 0, 0, 0];
    }

    if (5.4..=8.9).contains(&v) && u >= 5.2 && u <= 19.2 - (v - 5.4) * 0.6 {
        return fg;
    }
    if (10.6..=14.0).contains(&v) && u >= 5.2 && u <= 15.6 - (v - 10.6) * 0.6 {
        return fg;
    }
    if (15.6..=18.9).contains(&v) && (5.2..=9.2).contains(&u) {
        return fg;
    }
    if (15.6..=18.9).contains(&v) {
        let shift = (v - 15.6) * 0.62;
        if u >= 15.8 - shift && u <= 18.8 - shift {
            return accent;
        }
    }

    if dist > -0.85 {
        border
    } else {
        bg
    }
}

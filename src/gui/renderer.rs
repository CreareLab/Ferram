use std::ffi::c_void;

use windows::core::{implement, HSTRING, PCWSTR};
use windows::Win32::Foundation::{BOOL, COLORREF, RECT as WRect};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteBitmapRenderTarget, IDWriteFactory, IDWriteGdiInterop,
    IDWriteInlineObject, IDWritePixelSnapping_Impl, IDWriteRenderingParams, IDWriteTextFormat,
    IDWriteTextRenderer, IDWriteTextRenderer_Impl, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT,
    DWRITE_FONT_WEIGHT_MEDIUM, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
    DWRITE_GLYPH_RUN, DWRITE_GLYPH_RUN_DESCRIPTION, DWRITE_MATRIX, DWRITE_MEASURING_MODE,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_PIXEL_GEOMETRY_RGB,
    DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC, DWRITE_STRIKETHROUGH, DWRITE_TEXT_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TRIMMING,
    DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_UNDERLINE, DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows::Win32::Graphics::Gdi::HDC as WHDC;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateFontW, CreateRectRgn, DeleteObject, SelectClipRgn, CLEARTYPE_QUALITY,
    CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, FF_DONTCARE, FW_NORMAL, HDC, HFONT,
    OUT_DEFAULT_PRECIS, SRCCOPY,
};

use crate::gui::theme::Color;
use crate::memory::winapi::to_wide_null;

pub type GpStatus = i32;
pub type GpGraphics = c_void;
pub type GpBrush = c_void;
pub type GpSolidFill = c_void;
pub type GpLineGradient = c_void;
pub type GpPathGradient = c_void;
pub type GpPen = c_void;
pub type GpPath = c_void;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PointF {
    pub x: f32,
    pub y: f32,
}

#[repr(C)]
struct GdiplusStartupInput {
    gdiplus_version: u32,
    debug_event_callback: *const c_void,
    suppress_background_thread: i32,
    suppress_external_codecs: i32,
}

const SMOOTHING_MODE_ANTI_ALIAS: i32 = 4;
const UNIT_PIXEL: i32 = 2;
const FILL_MODE_ALTERNATE: i32 = 0;
const WRAP_MODE_TILE_FLIP_XY: i32 = 3;
const DASH_STYLE_DASH: i32 = 1;
const LINE_CAP_ROUND: i32 = 2;
const LINE_JOIN_ROUND: i32 = 2;

#[link(name = "gdiplus")]
extern "system" {
    fn GdiplusStartup(
        token: *mut usize,
        input: *const GdiplusStartupInput,
        output: *mut c_void,
    ) -> GpStatus;
    fn GdiplusShutdown(token: usize);

    fn GdipCreateFromHDC(hdc: HDC, graphics: *mut *mut GpGraphics) -> GpStatus;
    fn GdipDeleteGraphics(graphics: *mut GpGraphics) -> GpStatus;
    fn GdipFlush(graphics: *mut GpGraphics, intention: i32) -> GpStatus;
    fn GdipSetSmoothingMode(graphics: *mut GpGraphics, mode: i32) -> GpStatus;
    fn GdipSetClipRect(
        graphics: *mut GpGraphics,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        combine_mode: i32,
    ) -> GpStatus;
    fn GdipSetClipPath(
        graphics: *mut GpGraphics,
        path: *mut GpPath,
        combine_mode: i32,
    ) -> GpStatus;
    fn GdipResetClip(graphics: *mut GpGraphics) -> GpStatus;

    fn GdipCreateSolidFill(color: u32, brush: *mut *mut GpSolidFill) -> GpStatus;
    fn GdipCreateLineBrush(
        point1: *const PointF,
        point2: *const PointF,
        color1: u32,
        color2: u32,
        wrap_mode: i32,
        line_gradient: *mut *mut GpLineGradient,
    ) -> GpStatus;
    fn GdipCreatePathGradientFromPath(
        path: *const GpPath,
        poly_gradient: *mut *mut GpPathGradient,
    ) -> GpStatus;
    fn GdipSetPathGradientCenterColor(brush: *mut GpPathGradient, color: u32) -> GpStatus;
    fn GdipSetPathGradientSurroundColorsWithCount(
        brush: *mut GpPathGradient,
        colors: *const u32,
        count: *mut i32,
    ) -> GpStatus;
    fn GdipDeleteBrush(brush: *mut GpBrush) -> GpStatus;

    fn GdipCreatePen1(color: u32, width: f32, unit: i32, pen: *mut *mut GpPen) -> GpStatus;
    fn GdipSetPenDashStyle(pen: *mut GpPen, dash_style: i32) -> GpStatus;
    fn GdipSetPenStartCap(pen: *mut GpPen, cap: i32) -> GpStatus;
    fn GdipSetPenEndCap(pen: *mut GpPen, cap: i32) -> GpStatus;
    fn GdipSetPenLineJoin(pen: *mut GpPen, join: i32) -> GpStatus;
    fn GdipDeletePen(pen: *mut GpPen) -> GpStatus;

    fn GdipCreatePath(fill_mode: i32, path: *mut *mut GpPath) -> GpStatus;
    fn GdipDeletePath(path: *mut GpPath) -> GpStatus;
    fn GdipStartPathFigure(path: *mut GpPath) -> GpStatus;
    fn GdipAddPathLine(path: *mut GpPath, x1: f32, y1: f32, x2: f32, y2: f32) -> GpStatus;
    fn GdipAddPathArc(
        path: *mut GpPath,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        start_angle: f32,
        sweep_angle: f32,
    ) -> GpStatus;
    fn GdipAddPathBezier(
        path: *mut GpPath,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        x3: f32,
        y3: f32,
        x4: f32,
        y4: f32,
    ) -> GpStatus;
    fn GdipAddPathEllipse(
        path: *mut GpPath,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) -> GpStatus;
    fn GdipAddPathPolygon(path: *mut GpPath, points: *const PointF, count: i32) -> GpStatus;
    fn GdipClosePathFigure(path: *mut GpPath) -> GpStatus;

    fn GdipFillPath(graphics: *mut GpGraphics, brush: *mut GpBrush, path: *mut GpPath) -> GpStatus;
    fn GdipDrawPath(graphics: *mut GpGraphics, pen: *mut GpPen, path: *mut GpPath) -> GpStatus;
    fn GdipFillRectangle(
        graphics: *mut GpGraphics,
        brush: *mut GpBrush,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) -> GpStatus;
    fn GdipFillEllipse(
        graphics: *mut GpGraphics,
        brush: *mut GpBrush,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) -> GpStatus;
    fn GdipDrawEllipse(
        graphics: *mut GpGraphics,
        pen: *mut GpPen,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) -> GpStatus;
    fn GdipDrawLine(
        graphics: *mut GpGraphics,
        pen: *mut GpPen,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
    ) -> GpStatus;
    fn GdipDrawLines(
        graphics: *mut GpGraphics,
        pen: *mut GpPen,
        points: *const PointF,
        count: i32,
    ) -> GpStatus;
    fn GdipDrawArc(
        graphics: *mut GpGraphics,
        pen: *mut GpPen,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        start_angle: f32,
        sweep_angle: f32,
    ) -> GpStatus;
}

struct DrawContext {
    target: IDWriteBitmapRenderTarget,
    params: IDWriteRenderingParams,
    colorref: COLORREF,
}

#[implement(IDWriteTextRenderer)]
struct DWriteGdiTextRenderer;

impl IDWritePixelSnapping_Impl for DWriteGdiTextRenderer_Impl {
    fn IsPixelSnappingDisabled(
        &self,
        _clientdrawingcontext: *const c_void,
    ) -> windows::core::Result<BOOL> {
        Ok(BOOL(0))
    }

    fn GetCurrentTransform(
        &self,
        _clientdrawingcontext: *const c_void,
        transform: *mut DWRITE_MATRIX,
    ) -> windows::core::Result<()> {
        if !transform.is_null() {
            unsafe {
                *transform = DWRITE_MATRIX {
                    m11: 1.0,
                    m12: 0.0,
                    m21: 0.0,
                    m22: 1.0,
                    dx: 0.0,
                    dy: 0.0,
                };
            }
        }
        Ok(())
    }

    fn GetPixelsPerDip(
        &self,
        _clientdrawingcontext: *const c_void,
    ) -> windows::core::Result<f32> {
        Ok(1.0)
    }
}

impl IDWriteTextRenderer_Impl for DWriteGdiTextRenderer_Impl {
    fn DrawGlyphRun(
        &self,
        clientdrawingcontext: *const c_void,
        baselineoriginx: f32,
        baselineoriginy: f32,
        measuringmode: DWRITE_MEASURING_MODE,
        glyphrun: *const DWRITE_GLYPH_RUN,
        _glyphrundescription: *const DWRITE_GLYPH_RUN_DESCRIPTION,
        _clientdrawingeffect: Option<&windows::core::IUnknown>,
    ) -> windows::core::Result<()> {
        if clientdrawingcontext.is_null() {
            return Ok(());
        }
        unsafe {
            let ctx = &*(clientdrawingcontext as *const DrawContext);
            let mut dirty = WRect::default();
            ctx.target.DrawGlyphRun(
                baselineoriginx,
                baselineoriginy,
                measuringmode,
                glyphrun,
                &ctx.params,
                ctx.colorref,
                Some(&mut dirty),
            )
        }
    }

    fn DrawUnderline(
        &self,
        _clientdrawingcontext: *const c_void,
        _baselineoriginx: f32,
        _baselineoriginy: f32,
        _underline: *const DWRITE_UNDERLINE,
        _clientdrawingeffect: Option<&windows::core::IUnknown>,
    ) -> windows::core::Result<()> {
        Ok(())
    }

    fn DrawStrikethrough(
        &self,
        _clientdrawingcontext: *const c_void,
        _baselineoriginx: f32,
        _baselineoriginy: f32,
        _strikethrough: *const DWRITE_STRIKETHROUGH,
        _clientdrawingeffect: Option<&windows::core::IUnknown>,
    ) -> windows::core::Result<()> {
        Ok(())
    }

    fn DrawInlineObject(
        &self,
        _clientdrawingcontext: *const c_void,
        _originx: f32,
        _originy: f32,
        _inlineobject: Option<&IDWriteInlineObject>,
        _issideways: BOOL,
        _isrighttoleft: BOOL,
        _clientdrawingeffect: Option<&windows::core::IUnknown>,
    ) -> windows::core::Result<()> {
        Ok(())
    }
}

pub struct RenderEngine {
    gdip_token: usize,
    pub dwrite: IDWriteFactory,
    pub gdi_interop: IDWriteGdiInterop,
    pub rendering_params: IDWriteRenderingParams,
    text_renderer: IDWriteTextRenderer,
}

impl RenderEngine {
    pub fn new() -> Result<Self, String> {
        let mut gdip_token: usize = 0;
        let input = GdiplusStartupInput {
            gdiplus_version: 1,
            debug_event_callback: std::ptr::null(),
            suppress_background_thread: 0,
            suppress_external_codecs: 0,
        };
        let st = unsafe { GdiplusStartup(&mut gdip_token, &input, std::ptr::null_mut()) };
        if st != 0 {
            return Err(format!("GdiplusStartup failed ({})", st));
        }

        let dwrite: IDWriteFactory = unsafe {
            DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)
                .map_err(|e| format!("DWriteCreateFactory failed: {e}"))?
        };
        let gdi_interop = unsafe {
            dwrite
                .GetGdiInterop()
                .map_err(|e| format!("GetGdiInterop failed: {e}"))?
        };
        let rendering_params = unsafe {
            dwrite
                .CreateCustomRenderingParams(
                    1.8,
                    0.5,
                    1.0,
                    DWRITE_PIXEL_GEOMETRY_RGB,
                    DWRITE_RENDERING_MODE_NATURAL_SYMMETRIC,
                )
                .or_else(|_| dwrite.CreateRenderingParams())
                .map_err(|e| format!("CreateRenderingParams failed: {e}"))?
        };
        let text_renderer: IDWriteTextRenderer = DWriteGdiTextRenderer.into();

        Ok(Self {
            gdip_token,
            dwrite,
            gdi_interop,
            rendering_params,
            text_renderer,
        })
    }

    pub fn create_surface(
        &self,
        screen_dc: HDC,
        width: i32,
        height: i32,
    ) -> Option<IDWriteBitmapRenderTarget> {
        if width <= 0 || height <= 0 {
            return None;
        }
        unsafe {
            let target = self
                .gdi_interop
                .CreateBitmapRenderTarget(WHDC(screen_dc), width as u32, height as u32)
                .ok()?;
            let _ = target.SetPixelsPerDip(1.0);
            Some(target)
        }
    }
}

impl Drop for RenderEngine {
    fn drop(&mut self) {
        unsafe {
            GdiplusShutdown(self.gdip_token);
        }
    }
}

pub(crate) fn apply_dwm_styling(hwnd: HWND, dark: bool, caption_color: Color) {
    unsafe {
        let dark_val: i32 = if dark { 1 } else { 0 };
        let _ = DwmSetWindowAttribute(
            hwnd,
            20,
            &dark_val as *const _ as *const c_void,
            std::mem::size_of::<i32>() as u32,
        );
        let corner: i32 = 2;
        let _ = DwmSetWindowAttribute(
            hwnd,
            33,
            &corner as *const _ as *const c_void,
            std::mem::size_of::<i32>() as u32,
        );
        let cap: u32 = caption_color.colorref();
        let _ = DwmSetWindowAttribute(
            hwnd,
            35,
            &cap as *const _ as *const c_void,
            std::mem::size_of::<u32>() as u32,
        );
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

#[derive(Clone, Copy)]
pub enum TextAlign {
    Left,
    Center,
    Right,
}

pub struct FontSet {
    pub display_xl: IDWriteTextFormat,
    pub heading_lg: IDWriteTextFormat,
    pub heading_md: IDWriteTextFormat,
    pub label_sm: IDWriteTextFormat,
    pub body_md: IDWriteTextFormat,
    pub body_sm: IDWriteTextFormat,
    pub button_md: IDWriteTextFormat,
    pub mono: IDWriteTextFormat,
    pub mono_med: IDWriteTextFormat,
    pub edit_hfont: HFONT,
    pub dpi: u32,
}

impl FontSet {
    pub fn new(dwrite: &IDWriteFactory, dpi: u32) -> Self {
        let s = dpi as f32 / 96.0;

        let display_face = pick_dwrite_family(
            dwrite,
            &["Geist", "Inter", "Segoe UI Variable Display", "Segoe UI"],
        );
        let text_face = pick_dwrite_family(
            dwrite,
            &["Geist", "Inter", "Segoe UI Variable Text", "Segoe UI"],
        );
        let mono_face = pick_dwrite_family(
            dwrite,
            &["Geist Mono", "JetBrains Mono", "Consolas", "Segoe UI"],
        );

        Self {
            display_xl: make_format(dwrite, &display_face, 38.0 * s, DWRITE_FONT_WEIGHT_SEMI_BOLD),
            heading_lg: make_format(dwrite, &display_face, 20.0 * s, DWRITE_FONT_WEIGHT_SEMI_BOLD),
            heading_md: make_format(dwrite, &text_face, 15.0 * s, DWRITE_FONT_WEIGHT_SEMI_BOLD),
            label_sm: make_format(dwrite, &text_face, 13.0 * s, DWRITE_FONT_WEIGHT_MEDIUM),
            body_md: make_format(dwrite, &text_face, 13.0 * s, DWRITE_FONT_WEIGHT_NORMAL),
            body_sm: make_format(dwrite, &text_face, 12.0 * s, DWRITE_FONT_WEIGHT_NORMAL),
            button_md: make_format(dwrite, &text_face, 12.5 * s, DWRITE_FONT_WEIGHT_MEDIUM),
            mono: make_format(dwrite, &mono_face, 12.0 * s, DWRITE_FONT_WEIGHT_NORMAL),
            mono_med: make_format(dwrite, &text_face, 12.5 * s, DWRITE_FONT_WEIGHT_SEMI_BOLD),
            edit_hfont: create_gdi_font("Segoe UI", -(13.5 * s).round() as i32),
            dpi,
        }
    }
}

impl Drop for FontSet {
    fn drop(&mut self) {
        unsafe {
            if !self.edit_hfont.is_null() {
                DeleteObject(self.edit_hfont);
            }
        }
    }
}

fn pick_dwrite_family(dwrite: &IDWriteFactory, candidates: &[&str]) -> String {
    unsafe {
        let mut coll = None;
        if dwrite.GetSystemFontCollection(&mut coll, false).is_ok() {
            if let Some(c) = coll {
                for &name in candidates {
                    let mut idx = 0u32;
                    let mut exists = BOOL(0);
                    let wide = HSTRING::from(name);
                    if c.FindFamilyName(PCWSTR(wide.as_ptr()), &mut idx, &mut exists)
                        .is_ok()
                        && exists.as_bool()
                    {
                        return name.to_string();
                    }
                }
            }
        }
    }
    "Segoe UI".to_string()
}

fn make_format(
    dwrite: &IDWriteFactory,
    family: &str,
    size_px: f32,
    weight: DWRITE_FONT_WEIGHT,
) -> IDWriteTextFormat {
    let fam_w = HSTRING::from(family);
    let fallback_w = HSTRING::from("Segoe UI");
    let loc_w = HSTRING::from("");
    unsafe {
        let fmt = dwrite
            .CreateTextFormat(
                PCWSTR(fam_w.as_ptr()),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size_px,
                PCWSTR(loc_w.as_ptr()),
            )
            .or_else(|_| {
                dwrite.CreateTextFormat(
                    PCWSTR(fallback_w.as_ptr()),
                    None,
                    weight,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size_px,
                    PCWSTR(loc_w.as_ptr()),
                )
            })
            .expect("DirectWrite CreateTextFormat failed for fallback font");
        let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
        let trim = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            delimiter: 0,
            delimiterCount: 0,
        };
        if let Ok(sign) = dwrite.CreateEllipsisTrimmingSign(&fmt) {
            let _ = fmt.SetTrimming(&trim, &sign);
        }
        fmt
    }
}

fn create_gdi_font(face: &str, height_px: i32) -> HFONT {
    let wide = to_wide_null(face);
    unsafe {
        CreateFontW(
            height_px,
            0,
            0,
            0,
            FW_NORMAL as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            OUT_DEFAULT_PRECIS as u32,
            CLIP_DEFAULT_PRECIS as u32,
            CLEARTYPE_QUALITY as u32,
            (DEFAULT_PITCH | FF_DONTCARE) as u32,
            wide.as_ptr(),
        )
    }
}

pub struct Canvas<'a> {
    engine: &'a RenderEngine,
    target: &'a IDWriteBitmapRenderTarget,
    hdc: HDC,
    g: *mut GpGraphics,
}

impl<'a> Canvas<'a> {
    pub fn new(engine: &'a RenderEngine, target: &'a IDWriteBitmapRenderTarget) -> Self {
        let hdc = unsafe { target.GetMemoryDC().0 as HDC };
        let mut g: *mut GpGraphics = std::ptr::null_mut();
        unsafe {
            GdipCreateFromHDC(hdc, &mut g);
            if !g.is_null() {
                GdipSetSmoothingMode(g, SMOOTHING_MODE_ANTI_ALIAS);
            }
        }
        Self {
            engine,
            target,
            hdc,
            g,
        }
    }

    pub fn hdc(&self) -> HDC {
        self.hdc
    }

    pub fn blit_surface(
        &self,
        dst_x: i32,
        dst_y: i32,
        width: i32,
        height: i32,
        src: &IDWriteBitmapRenderTarget,
    ) {
        if width <= 0 || height <= 0 {
            return;
        }
        unsafe {
            GdipFlush(self.g, 1);
            let src_dc = src.GetMemoryDC().0 as HDC;
            BitBlt(self.hdc, dst_x, dst_y, width, height, src_dc, 0, 0, SRCCOPY);
        }
    }

    pub fn push_clip(&self, r: RectF) {
        unsafe {
            GdipSetClipRect(self.g, r.x, r.y, r.w, r.h, 0);
            let rgn = CreateRectRgn(
                r.x.floor() as i32,
                r.y.floor() as i32,
                r.right().ceil() as i32,
                r.bottom().ceil() as i32,
            );
            if !rgn.is_null() {
                SelectClipRgn(self.hdc, rgn);
                DeleteObject(rgn);
            }
        }
    }

    pub fn pop_clip(&self) {
        unsafe {
            GdipResetClip(self.g);
            SelectClipRgn(self.hdc, std::ptr::null_mut());
        }
    }

    pub fn push_round_clip(&self, r: RectF, radius: f32) -> bool {
        let path = create_round_rect_path(r, radius);
        if !path.is_null() {
            unsafe {
                GdipSetClipPath(self.g, path, 0);
                GdipDeletePath(path);
            }
            return true;
        }
        false
    }

    pub fn pop_round_clip(&self, pushed: bool) {
        if pushed {
            unsafe {
                GdipResetClip(self.g);
            }
        }
    }

    pub fn fill_rect(&self, r: RectF, color: Color) {
        unsafe {
            let mut brush: *mut GpSolidFill = std::ptr::null_mut();
            if GdipCreateSolidFill(color.argb(), &mut brush) == 0 && !brush.is_null() {
                GdipFillRectangle(self.g, brush as *mut GpBrush, r.x, r.y, r.w, r.h);
                GdipDeleteBrush(brush as *mut GpBrush);
            }
        }
    }

    pub fn fill_polygon(&self, points: &[PointF], color: Color) {
        if points.len() < 3 {
            return;
        }
        unsafe {
            let mut path: *mut GpPath = std::ptr::null_mut();
            if GdipCreatePath(FILL_MODE_ALTERNATE, &mut path) != 0 || path.is_null() {
                return;
            }
            GdipAddPathPolygon(path, points.as_ptr(), points.len() as i32);
            let mut brush: *mut GpSolidFill = std::ptr::null_mut();
            if GdipCreateSolidFill(color.argb(), &mut brush) == 0 && !brush.is_null() {
                GdipFillPath(self.g, brush as *mut GpBrush, path);
                GdipDeleteBrush(brush as *mut GpBrush);
            }
            GdipDeletePath(path);
        }
    }

    pub fn fill_round_rect(&self, r: RectF, radius: f32, color: Color) {
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let path = create_round_rect_path(r, radius);
        if path.is_null() {
            return;
        }
        unsafe {
            let mut brush: *mut GpSolidFill = std::ptr::null_mut();
            if GdipCreateSolidFill(color.argb(), &mut brush) == 0 && !brush.is_null() {
                GdipFillPath(self.g, brush as *mut GpBrush, path);
                GdipDeleteBrush(brush as *mut GpBrush);
            }
            GdipDeletePath(path);
        }
    }

    pub fn stroke_round_rect(&self, r: RectF, radius: f32, color: Color, width: f32) {
        if r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        let path = create_round_rect_path(r, radius);
        if path.is_null() {
            return;
        }
        unsafe {
            let mut pen: *mut GpPen = std::ptr::null_mut();
            if GdipCreatePen1(color.argb(), width, UNIT_PIXEL, &mut pen) == 0 && !pen.is_null() {
                GdipDrawPath(self.g, pen, path);
                GdipDeletePen(pen);
            }
            GdipDeletePath(path);
        }
    }

    pub fn fill_circle(&self, cx: f32, cy: f32, radius: f32, color: Color) {
        unsafe {
            let mut brush: *mut GpSolidFill = std::ptr::null_mut();
            if GdipCreateSolidFill(color.argb(), &mut brush) == 0 && !brush.is_null() {
                GdipFillEllipse(
                    self.g,
                    brush as *mut GpBrush,
                    cx - radius,
                    cy - radius,
                    radius * 2.0,
                    radius * 2.0,
                );
                GdipDeleteBrush(brush as *mut GpBrush);
            }
        }
    }

    pub fn stroke_circle(&self, cx: f32, cy: f32, radius: f32, color: Color, width: f32) {
        unsafe {
            let mut pen: *mut GpPen = std::ptr::null_mut();
            if GdipCreatePen1(color.argb(), width, UNIT_PIXEL, &mut pen) == 0 && !pen.is_null() {
                GdipDrawEllipse(
                    self.g,
                    pen,
                    cx - radius,
                    cy - radius,
                    radius * 2.0,
                    radius * 2.0,
                );
                GdipDeletePen(pen);
            }
        }
    }

    pub fn draw_line(&self, x1: f32, y1: f32, x2: f32, y2: f32, color: Color, width: f32) {
        unsafe {
            let mut pen: *mut GpPen = std::ptr::null_mut();
            if GdipCreatePen1(color.argb(), width, UNIT_PIXEL, &mut pen) == 0 && !pen.is_null() {
                GdipDrawLine(self.g, pen, x1, y1, x2, y2);
                GdipDeletePen(pen);
            }
        }
    }

    pub fn draw_line_round(&self, x1: f32, y1: f32, x2: f32, y2: f32, color: Color, width: f32) {
        unsafe {
            let mut pen: *mut GpPen = std::ptr::null_mut();
            if GdipCreatePen1(color.argb(), width, UNIT_PIXEL, &mut pen) == 0 && !pen.is_null() {
                GdipSetPenStartCap(pen, LINE_CAP_ROUND);
                GdipSetPenEndCap(pen, LINE_CAP_ROUND);
                GdipDrawLine(self.g, pen, x1, y1, x2, y2);
                GdipDeletePen(pen);
            }
        }
    }

    pub fn draw_dashed_line(&self, x1: f32, y1: f32, x2: f32, y2: f32, color: Color, width: f32) {
        unsafe {
            let mut pen: *mut GpPen = std::ptr::null_mut();
            if GdipCreatePen1(color.argb(), width, UNIT_PIXEL, &mut pen) == 0 && !pen.is_null() {
                GdipSetPenDashStyle(pen, DASH_STYLE_DASH);
                GdipDrawLine(self.g, pen, x1, y1, x2, y2);
                GdipDeletePen(pen);
            }
        }
    }

    pub fn draw_arc_round(
        &self,
        r: RectF,
        start_deg: f32,
        sweep_deg: f32,
        color: Color,
        width: f32,
    ) {
        unsafe {
            let mut pen: *mut GpPen = std::ptr::null_mut();
            if GdipCreatePen1(color.argb(), width, UNIT_PIXEL, &mut pen) == 0 && !pen.is_null() {
                GdipSetPenStartCap(pen, LINE_CAP_ROUND);
                GdipSetPenEndCap(pen, LINE_CAP_ROUND);
                GdipDrawArc(self.g, pen, r.x, r.y, r.w, r.h, start_deg, sweep_deg);
                GdipDeletePen(pen);
            }
        }
    }

    pub fn draw_polyline(&self, points: &[PointF], color: Color, width: f32) {
        if points.len() < 2 {
            return;
        }
        unsafe {
            let mut pen: *mut GpPen = std::ptr::null_mut();
            if GdipCreatePen1(color.argb(), width, UNIT_PIXEL, &mut pen) == 0 && !pen.is_null() {
                GdipSetPenStartCap(pen, LINE_CAP_ROUND);
                GdipSetPenEndCap(pen, LINE_CAP_ROUND);
                GdipSetPenLineJoin(pen, LINE_JOIN_ROUND);
                GdipDrawLines(self.g, pen, points.as_ptr(), points.len() as i32);
                GdipDeletePen(pen);
            }
        }
    }

    pub fn draw_path_round(&self, color: Color, width: f32, build: impl FnOnce(*mut GpPath)) {
        unsafe {
            let mut path: *mut GpPath = std::ptr::null_mut();
            if GdipCreatePath(FILL_MODE_ALTERNATE, &mut path) != 0 || path.is_null() {
                return;
            }
            build(path);
            let mut pen: *mut GpPen = std::ptr::null_mut();
            if GdipCreatePen1(color.argb(), width, UNIT_PIXEL, &mut pen) == 0 && !pen.is_null() {
                GdipSetPenStartCap(pen, LINE_CAP_ROUND);
                GdipSetPenEndCap(pen, LINE_CAP_ROUND);
                GdipSetPenLineJoin(pen, LINE_JOIN_ROUND);
                GdipDrawPath(self.g, pen, path);
                GdipDeletePen(pen);
            }
            GdipDeletePath(path);
        }
    }

    pub fn fill_radial_bloom(&self, cx: f32, cy: f32, rx: f32, ry: f32, center_color: Color) {
        if rx <= 1.0 || ry <= 1.0 {
            return;
        }
        unsafe {
            let mut path: *mut GpPath = std::ptr::null_mut();
            if GdipCreatePath(FILL_MODE_ALTERNATE, &mut path) != 0 || path.is_null() {
                return;
            }
            GdipAddPathEllipse(path, cx - rx, cy - ry, rx * 2.0, ry * 2.0);
            let mut brush: *mut GpPathGradient = std::ptr::null_mut();
            if GdipCreatePathGradientFromPath(path, &mut brush) == 0 && !brush.is_null() {
                GdipSetPathGradientCenterColor(brush, center_color.argb());
                let surround = center_color.with_alpha(0).argb();
                let mut count = 1i32;
                GdipSetPathGradientSurroundColorsWithCount(brush, &surround, &mut count);
                GdipFillPath(self.g, brush as *mut GpBrush, path);
                GdipDeleteBrush(brush as *mut GpBrush);
            }
            GdipDeletePath(path);
        }
    }

    pub fn fill_vertical_gradient_polygon(
        &self,
        points: &[PointF],
        top_y: f32,
        bottom_y: f32,
        top_color: Color,
        bottom_color: Color,
    ) {
        if points.len() < 3 {
            return;
        }
        unsafe {
            let mut path: *mut GpPath = std::ptr::null_mut();
            if GdipCreatePath(FILL_MODE_ALTERNATE, &mut path) != 0 || path.is_null() {
                return;
            }
            GdipAddPathPolygon(path, points.as_ptr(), points.len() as i32);
            let p1 = PointF { x: 0.0, y: top_y };
            let p2 = PointF {
                x: 0.0,
                y: bottom_y.max(top_y + 1.0),
            };
            let mut brush: *mut GpLineGradient = std::ptr::null_mut();
            if GdipCreateLineBrush(
                &p1,
                &p2,
                top_color.argb(),
                bottom_color.argb(),
                WRAP_MODE_TILE_FLIP_XY,
                &mut brush,
            ) == 0
                && !brush.is_null()
            {
                GdipFillPath(self.g, brush as *mut GpBrush, path);
                GdipDeleteBrush(brush as *mut GpBrush);
            }
            GdipDeletePath(path);
        }
    }

    pub fn draw_text(
        &self,
        text: &str,
        r: RectF,
        fmt: &IDWriteTextFormat,
        color: Color,
        align: TextAlign,
    ) {
        if text.is_empty() || r.w <= 1.0 || r.h <= 1.0 {
            return;
        }
        let mut stack_buf = [0u16; 128];
        let heap_buf: Vec<u16>;
        let wide: &[u16] = if text.len() <= stack_buf.len() {
            let mut n = 0usize;
            for u in text.encode_utf16() {
                stack_buf[n] = u;
                n += 1;
            }
            &stack_buf[..n]
        } else {
            heap_buf = text.encode_utf16().collect();
            &heap_buf
        };
        let d_align = match align {
            TextAlign::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
            TextAlign::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
            TextAlign::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
        };
        unsafe {
            GdipFlush(self.g, 1);
            let _ = fmt.SetTextAlignment(d_align);
            if let Ok(layout) = self.engine.dwrite.CreateTextLayout(wide, fmt, r.w, r.h) {
                let ctx = DrawContext {
                    target: self.target.clone(),
                    params: self.engine.rendering_params.clone(),
                    colorref: COLORREF(color.colorref()),
                };
                let _ = layout.Draw(
                    Some(&ctx as *const DrawContext as *const c_void),
                    &self.engine.text_renderer,
                    r.x,
                    r.y,
                );
            }
        }
    }
}

impl Drop for Canvas<'_> {
    fn drop(&mut self) {
        unsafe {
            if !self.g.is_null() {
                GdipDeleteGraphics(self.g);
            }
        }
    }
}

pub(crate) unsafe fn path_start(path: *mut GpPath) {
    GdipStartPathFigure(path);
}

pub(crate) unsafe fn path_line(path: *mut GpPath, x1: f32, y1: f32, x2: f32, y2: f32) {
    GdipAddPathLine(path, x1, y1, x2, y2);
}

#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn path_bezier(
    path: *mut GpPath,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    x3: f32,
    y3: f32,
    x4: f32,
    y4: f32,
) {
    GdipAddPathBezier(path, x1, y1, x2, y2, x3, y3, x4, y4);
}

pub(crate) unsafe fn path_close(path: *mut GpPath) {
    GdipClosePathFigure(path);
}

fn create_round_rect_path(r: RectF, radius: f32) -> *mut GpPath {
    let rad = radius.min(r.w * 0.5).min(r.h * 0.5).max(0.0);
    let d = rad * 2.0;
    unsafe {
        let mut path: *mut GpPath = std::ptr::null_mut();
        if GdipCreatePath(FILL_MODE_ALTERNATE, &mut path) != 0 || path.is_null() {
            return std::ptr::null_mut();
        }
        if rad <= 0.5 {
            let pts = [
                PointF { x: r.x, y: r.y },
                PointF { x: r.x + r.w, y: r.y },
                PointF { x: r.x + r.w, y: r.y + r.h },
                PointF { x: r.x, y: r.y + r.h },
            ];
            GdipAddPathPolygon(path, pts.as_ptr(), 4);
        } else {
            GdipAddPathArc(path, r.x, r.y, d, d, 180.0, 90.0);
            GdipAddPathArc(path, r.x + r.w - d, r.y, d, d, 270.0, 90.0);
            GdipAddPathArc(path, r.x + r.w - d, r.y + r.h - d, d, d, 0.0, 90.0);
            GdipAddPathArc(path, r.x, r.y + r.h - d, d, d, 90.0, 90.0);
            GdipClosePathFigure(path);
        }
        path
    }
}

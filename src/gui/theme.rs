#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color(pub u32);

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self(0xFF00_0000 | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32))
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self(((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32))
    }

    pub const fn with_alpha(self, a: u8) -> Self {
        Self((self.0 & 0x00FF_FFFF) | ((a as u32) << 24))
    }

    pub const fn colorref(self) -> u32 {
        let r = (self.0 >> 16) & 0xFF;
        let g = (self.0 >> 8) & 0xFF;
        let b = self.0 & 0xFF;
        (b << 16) | (g << 8) | r
    }

    pub const fn argb(self) -> u32 {
        self.0
    }
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub dark: bool,

    pub canvas: Color,
    pub elevated: Color,
    pub hairline_soft: Color,
    pub hover_bg: Color,

    pub hairline: Color,
    pub hairline_strong: Color,

    pub ink: Color,
    pub on_ink: Color,
    pub body: Color,
    pub mute: Color,
    pub faint: Color,

    pub link: Color,
    pub link_soft: Color,
    pub warning: Color,
    pub error: Color,
    pub error_soft: Color,

    pub mesh_cyan: Color,
    pub mesh_blue: Color,
    pub mesh_violet: Color,
    pub mesh_pink: Color,
    pub mesh_amber: Color,

    pub shadow_whisper: Color,
}

pub fn palette(dark: bool) -> Palette {
    if !dark {
        Palette {
            dark: false,
            canvas: Color::rgb(250, 250, 250),
            elevated: Color::rgb(255, 255, 255),
            hairline_soft: Color::rgb(242, 242, 244),
            hover_bg: Color::rgb(244, 244, 246),
            hairline: Color::rgb(235, 235, 237),
            hairline_strong: Color::rgb(212, 212, 216),
            ink: Color::rgb(23, 23, 23),
            on_ink: Color::rgb(255, 255, 255),
            body: Color::rgb(82, 82, 91),
            mute: Color::rgb(138, 138, 148),
            faint: Color::rgb(161, 161, 170),
            link: Color::rgb(0, 112, 243),
            link_soft: Color::rgba(0, 112, 243, 24),
            warning: Color::rgb(245, 166, 35),
            error: Color::rgb(229, 72, 77),
            error_soft: Color::rgba(229, 72, 77, 22),
            mesh_cyan: Color::rgb(80, 227, 194),
            mesh_blue: Color::rgb(0, 124, 240),
            mesh_violet: Color::rgb(121, 40, 202),
            mesh_pink: Color::rgb(255, 0, 128),
            mesh_amber: Color::rgb(249, 203, 40),
            shadow_whisper: Color::rgba(0, 0, 0, 10),
        }
    } else {
        Palette {
            dark: true,
            canvas: Color::rgb(14, 14, 17),
            elevated: Color::rgb(22, 22, 26),
            hairline_soft: Color::rgb(31, 31, 36),
            hover_bg: Color::rgb(36, 36, 42),
            hairline: Color::rgb(41, 41, 48),
            hairline_strong: Color::rgb(62, 62, 72),
            ink: Color::rgb(226, 226, 232),
            on_ink: Color::rgb(16, 16, 19),
            body: Color::rgb(156, 156, 168),
            mute: Color::rgb(112, 112, 124),
            faint: Color::rgb(82, 82, 92),
            link: Color::rgb(59, 130, 246),
            link_soft: Color::rgba(59, 130, 246, 32),
            warning: Color::rgb(245, 166, 35),
            error: Color::rgb(239, 95, 95),
            error_soft: Color::rgba(239, 95, 95, 28),
            mesh_cyan: Color::rgb(80, 227, 194),
            mesh_blue: Color::rgb(0, 124, 240),
            mesh_violet: Color::rgb(121, 40, 202),
            mesh_pink: Color::rgb(255, 0, 128),
            mesh_amber: Color::rgb(249, 203, 40),
            shadow_whisper: Color::rgba(0, 0, 0, 36),
        }
    }
}

pub fn telemetry_status_color(percent: f32, p: &Palette) -> Color {
    if percent >= 85.0 {
        p.error
    } else if percent >= 70.0 {
        p.warning
    } else {
        p.ink
    }
}

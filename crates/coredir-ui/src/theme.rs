//! Color tokens. One small table per theme so draw code never names colors.

use crate::scene::Role;
use coredir_core::settings::ThemeSetting;
use windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
}

impl Color {
    pub const fn rgb(hex: u32) -> Self {
        Self {
            r: ((hex >> 16) & 0xFF) as f32 / 255.0,
            g: ((hex >> 8) & 0xFF) as f32 / 255.0,
            b: (hex & 0xFF) as f32 / 255.0,
        }
    }

    pub fn d2d(self) -> D2D1_COLOR_F {
        D2D1_COLOR_F { r: self.r, g: self.g, b: self.b, a: 1.0 }
    }

    /// Windows GDI COLORREF is 0x00BBGGRR.
    pub fn colorref(self) -> u32 {
        let r = (self.r * 255.0).round() as u32;
        let g = (self.g * 255.0).round() as u32;
        let b = (self.b * 255.0).round() as u32;
        (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tokens {
    pub bg: Color,
    pub header_bg: Color,
    pub text: Color,
    pub muted: Color,
    pub selected: Color,
    pub line: Color,
    pub notice_bg: Color,
    pub notice_text: Color,
    pub accent: Color,
    /// Hover fill behind rows, tabs and buttons under the pointer.
    pub hover: Color,
}

pub static LIGHT: Tokens = Tokens {
    bg: Color::rgb(0xFFFFFF),
    header_bg: Color::rgb(0xF3F3F3),
    text: Color::rgb(0x1A1A1A),
    muted: Color::rgb(0x5F5F5F),
    selected: Color::rgb(0xCCE8FF),
    line: Color::rgb(0xE0E0E0),
    notice_bg: Color::rgb(0xFFF4CE),
    notice_text: Color::rgb(0x1A1A1A),
    accent: Color::rgb(0x0067C0),
    hover: Color::rgb(0xE8E8E8),
};

pub static DARK: Tokens = Tokens {
    bg: Color::rgb(0x202020),
    header_bg: Color::rgb(0x2B2B2B),
    text: Color::rgb(0xF2F2F2),
    muted: Color::rgb(0xA8A8A8),
    selected: Color::rgb(0x264F78),
    line: Color::rgb(0x3A3A3A),
    notice_bg: Color::rgb(0x4A3B12),
    notice_text: Color::rgb(0xF2F2F2),
    accent: Color::rgb(0x4CC2FF),
    hover: Color::rgb(0x343434),
};

impl Tokens {
    /// Color for a scene role (index order matches `Role::ALL`).
    pub fn color(&self, role: Role) -> Color {
        match role {
            Role::Bg => self.bg,
            Role::HeaderBg => self.header_bg,
            Role::Text => self.text,
            Role::Muted => self.muted,
            Role::Selected => self.selected,
            Role::Line => self.line,
            Role::NoticeBg => self.notice_bg,
            Role::NoticeText => self.notice_text,
            Role::Accent => self.accent,
            Role::Hover => self.hover,
        }
    }
}

fn blend_channel(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn blend_color(a: Color, b: Color, t: f32) -> Color {
    Color {
        r: blend_channel(a.r, b.r, t),
        g: blend_channel(a.g, b.g, t),
        b: blend_channel(a.b, b.b, t),
    }
}

/// Blend two token tables: `t = 0` gives `a`, `t = 1` gives `b`. Used by the
/// theme cross-fade in the interactive window.
pub fn blend(a: &Tokens, b: &Tokens, t: f32) -> Tokens {
    if t <= 0.0 {
        return *a;
    }
    if t >= 1.0 {
        return *b;
    }
    Tokens {
        bg: blend_color(a.bg, b.bg, t),
        header_bg: blend_color(a.header_bg, b.header_bg, t),
        text: blend_color(a.text, b.text, t),
        muted: blend_color(a.muted, b.muted, t),
        selected: blend_color(a.selected, b.selected, t),
        line: blend_color(a.line, b.line, t),
        notice_bg: blend_color(a.notice_bg, b.notice_bg, t),
        notice_text: blend_color(a.notice_text, b.notice_text, t),
        accent: blend_color(a.accent, b.accent, t),
        hover: blend_color(a.hover, b.hover, t),
    }
}

/// Resolve a theme setting to a token table. `System` follows the Windows
/// app theme: dark when `system_dark` is true, light otherwise.
pub fn resolve(theme: ThemeSetting, system_dark: bool) -> &'static Tokens {
    match theme {
        ThemeSetting::System => {
            if system_dark {
                &DARK
            } else {
                &LIGHT
            }
        }
        ThemeSetting::Light => &LIGHT,
        ThemeSetting::Dark => &DARK,
    }
}

/// Name of a token table: "light" or "dark".
pub fn name(tokens: &Tokens) -> &'static str {
    if std::ptr::eq(tokens, &LIGHT) {
        "light"
    } else {
        "dark"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colorref_is_bgr() {
        assert_eq!(Color::rgb(0x112233).colorref(), 0x00332211);
        assert_eq!(Color::rgb(0xFFFFFF).colorref(), 0x00FFFFFF);
    }

    #[test]
    fn resolve_system_follows_windows() {
        assert!(std::ptr::eq(resolve(ThemeSetting::System, false), &LIGHT));
        assert!(std::ptr::eq(resolve(ThemeSetting::System, true), &DARK));
        assert!(std::ptr::eq(resolve(ThemeSetting::Light, true), &LIGHT));
        assert!(std::ptr::eq(resolve(ThemeSetting::Dark, false), &DARK));
        // The two tables differ in background and text.
        assert_ne!(LIGHT.bg.colorref(), DARK.bg.colorref());
        assert_ne!(LIGHT.text.colorref(), DARK.text.colorref());
    }

    #[test]
    fn blend_hits_both_tables_and_the_middle() {
        assert_eq!(blend(&LIGHT, &DARK, 0.0), LIGHT);
        assert_eq!(blend(&LIGHT, &DARK, 1.0), DARK);
        assert_eq!(blend(&LIGHT, &DARK, 2.0), DARK);
        let mid = blend(&LIGHT, &DARK, 0.5);
        assert!(mid.bg.r > DARK.bg.r && mid.bg.r < LIGHT.bg.r);
        assert!(mid.text.r > LIGHT.text.r && mid.text.r < DARK.text.r);
        assert!(mid.hover.r > DARK.hover.r && mid.hover.r < LIGHT.hover.r);
    }

    #[test]
    fn name_reports_the_token_table() {
        assert_eq!(name(resolve(ThemeSetting::Light, true)), "light");
        assert_eq!(name(resolve(ThemeSetting::Dark, false)), "dark");
        assert_eq!(name(&LIGHT), "light");
        assert_eq!(name(&DARK), "dark");
    }
}

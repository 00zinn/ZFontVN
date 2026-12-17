use std::path::PathBuf;

use eframe::egui::{emath, Color32};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
}

#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub dark_mode: bool,
    pub bg_main: Color32,
    pub bg_surface: Color32,
    pub bg_surface_hover: Color32,
    pub bg_log: Color32,
    pub border: Color32,
    pub dot_grid: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub accent_text: Color32,
    pub canvas_base_fill: Color32,
    pub canvas_dim_fill: Color32,
    pub canvas_inactive_mark: Color32,
}

pub fn lerp_color(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    if t <= 0.0 {
        return a;
    }
    if t >= 1.0 {
        return b;
    }
    Color32::from_rgba_unmultiplied(
        emath::lerp(a.r() as f32..=b.r() as f32, t).round() as u8,
        emath::lerp(a.g() as f32..=b.g() as f32, t).round() as u8,
        emath::lerp(a.b() as f32..=b.b() as f32, t).round() as u8,
        emath::lerp(a.a() as f32..=b.a() as f32, t).round() as u8,
    )
}

pub fn scale_alpha(c: Color32, alpha: f32) -> Color32 {
    let a = ((c.a() as f32) * alpha.clamp(0.0, 1.0)).round() as u8;
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

impl Palette {
    pub fn lerp(a: Self, b: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        if t <= 0.0 {
            return a;
        }
        if t >= 1.0 {
            return b;
        }
        Self {
            dark_mode: t < 0.5,
            bg_main: lerp_color(a.bg_main, b.bg_main, t),
            bg_surface: lerp_color(a.bg_surface, b.bg_surface, t),
            bg_surface_hover: lerp_color(a.bg_surface_hover, b.bg_surface_hover, t),
            bg_log: lerp_color(a.bg_log, b.bg_log, t),
            border: lerp_color(a.border, b.border, t),
            dot_grid: lerp_color(a.dot_grid, b.dot_grid, t),
            accent: lerp_color(a.accent, b.accent, t),
            accent_hover: lerp_color(a.accent_hover, b.accent_hover, t),
            text_primary: lerp_color(a.text_primary, b.text_primary, t),
            text_secondary: lerp_color(a.text_secondary, b.text_secondary, t),
            accent_text: lerp_color(a.accent_text, b.accent_text, t),
            canvas_base_fill: lerp_color(a.canvas_base_fill, b.canvas_base_fill, t),
            canvas_dim_fill: lerp_color(a.canvas_dim_fill, b.canvas_dim_fill, t),
            canvas_inactive_mark: lerp_color(a.canvas_inactive_mark, b.canvas_inactive_mark, t),
        }
    }
}

impl ThemeMode {
    pub fn palette(self) -> Palette {
        match self {
            Self::Dark => Palette {
                dark_mode: true,
                bg_main: Color32::from_rgb(0x0B, 0x0D, 0x10),
                bg_surface: Color32::from_rgb(0x14, 0x18, 0x1F),
                bg_surface_hover: Color32::from_rgb(0x1B, 0x20, 0x29),
                bg_log: Color32::from_rgb(0x0E, 0x11, 0x16),
                border: Color32::from_rgb(0x26, 0x2C, 0x36),
                dot_grid: Color32::from_rgb(0x1C, 0x21, 0x29),
                accent: Color32::from_rgb(0xFF, 0x5A, 0x1F),
                accent_hover: Color32::from_rgb(0xFF, 0x70, 0x3D),
                text_primary: Color32::from_rgb(0xF3, 0xF4, 0xF6),
                text_secondary: Color32::from_rgb(0x8B, 0x95, 0xA5),
                accent_text: Color32::from_rgb(0x0B, 0x0D, 0x10),
                canvas_base_fill: Color32::from_rgb(0x16, 0x1B, 0x22),
                canvas_dim_fill: Color32::from_rgb(0x11, 0x15, 0x1B),
                canvas_inactive_mark: Color32::from_rgb(0x32, 0x3A, 0x47),
            },
            Self::Light => Palette {
                dark_mode: false,
                bg_main: Color32::from_rgb(0xEC, 0xEE, 0xF2),
                bg_surface: Color32::from_rgb(0xF8, 0xF9, 0xFB),
                bg_surface_hover: Color32::from_rgb(0xDF, 0xE3, 0xEA),
                bg_log: Color32::from_rgb(0xE3, 0xE6, 0xEC),
                border: Color32::from_rgb(0xCF, 0xD5, 0xDF),
                dot_grid: Color32::from_rgb(0xD6, 0xDC, 0xE5),
                accent: Color32::from_rgb(0xE6, 0x4A, 0x19),
                accent_hover: Color32::from_rgb(0xF2, 0x5B, 0x2A),
                text_primary: Color32::from_rgb(0x18, 0x1C, 0x24),
                text_secondary: Color32::from_rgb(0x5F, 0x69, 0x7A),
                accent_text: Color32::from_rgb(0xF8, 0xF9, 0xFB),
                canvas_base_fill: Color32::from_rgb(0xDF, 0xE3, 0xEA),
                canvas_dim_fill: Color32::from_rgb(0xE5, 0xE8, 0xEE),
                canvas_inactive_mark: Color32::from_rgb(0xBF, 0xC6, 0xD2),
            },
        }
    }
}

fn config_path() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA")
            .or_else(|| std::env::var_os("LOCALAPPDATA"))
            .map(|base| PathBuf::from(base).join("ZFontVN").join("config.ini"))
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME").map(|h| {
            PathBuf::from(h)
                .join("Library")
                .join("Application Support")
                .join("ZFontVN")
                .join("config.ini")
        })
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .map(|base| base.join("ZFontVN").join("config.ini"))
    }
}

pub fn load_theme() -> ThemeMode {
    let Some(path) = config_path() else {
        return ThemeMode::Dark;
    };
    let Ok(content) = std::fs::read_to_string(path) else {
        return ThemeMode::Dark;
    };
    for line in content.lines() {
        let mut parts = line.splitn(2, '=');
        let key = parts.next().unwrap_or("").trim();
        let val = parts.next().unwrap_or("").trim();
        if key == "theme" && val.eq_ignore_ascii_case("light") {
            return ThemeMode::Light;
        }
    }
    ThemeMode::Dark
}

pub fn save_theme(theme: ThemeMode) {
    let Some(path) = config_path() else {
        return;
    };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let t = match theme {
        ThemeMode::Dark => "dark",
        ThemeMode::Light => "light",
    };
    let _ = std::fs::write(path, format!("theme={}\n", t));
}

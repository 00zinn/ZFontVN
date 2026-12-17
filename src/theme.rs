use std::path::PathBuf;

use eframe::egui::Color32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Vi,
    En,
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
    pub pill_text: Color32,
    pub canvas_base_fill: Color32,
    pub canvas_dim_fill: Color32,
    pub canvas_inactive_mark: Color32,
}

impl ThemeMode {
    pub fn palette(self) -> Palette {
        match self {
            Self::Dark => Palette {
                dark_mode: true,
                bg_main: Color32::from_rgb(0x05, 0x05, 0x05),
                bg_surface: Color32::from_rgb(0x11, 0x11, 0x11),
                bg_surface_hover: Color32::from_rgb(0x18, 0x18, 0x18),
                bg_log: Color32::from_rgb(0x0A, 0x0A, 0x0A),
                border: Color32::from_rgb(0x22, 0x22, 0x22),
                dot_grid: Color32::from_rgb(0x1C, 0x1C, 0x1C),
                accent: Color32::from_rgb(0xFF, 0x45, 0x00),
                accent_hover: Color32::from_rgb(0xFF, 0x5C, 0x1F),
                text_primary: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                text_secondary: Color32::from_rgb(0x8A, 0x8A, 0x8A),
                pill_text: Color32::from_rgb(0x05, 0x05, 0x05),
                canvas_base_fill: Color32::from_rgb(0x1B, 0x1B, 0x1B),
                canvas_dim_fill: Color32::from_rgb(0x14, 0x14, 0x14),
                canvas_inactive_mark: Color32::from_rgb(0x3E, 0x3E, 0x3E),
            },
            Self::Light => Palette {
                dark_mode: false,
                bg_main: Color32::from_rgb(0xF7, 0xF7, 0xF7),
                bg_surface: Color32::from_rgb(0xFF, 0xFF, 0xFF),
                bg_surface_hover: Color32::from_rgb(0xEA, 0xEA, 0xEA),
                bg_log: Color32::from_rgb(0xEF, 0xEF, 0xEF),
                border: Color32::from_rgb(0xD9, 0xD9, 0xD9),
                dot_grid: Color32::from_rgb(0xE0, 0xE0, 0xE0),
                accent: Color32::from_rgb(0xFF, 0x45, 0x00),
                accent_hover: Color32::from_rgb(0xE6, 0x3E, 0x00),
                text_primary: Color32::from_rgb(0x11, 0x11, 0x11),
                text_secondary: Color32::from_rgb(0x66, 0x66, 0x66),
                pill_text: Color32::from_rgb(0x05, 0x05, 0x05),
                canvas_base_fill: Color32::from_rgb(0xE8, 0xE8, 0xE8),
                canvas_dim_fill: Color32::from_rgb(0xEC, 0xEC, 0xEC),
                canvas_inactive_mark: Color32::from_rgb(0xC6, 0xC6, 0xC6),
            },
        }
    }
}

fn config_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .or_else(|| std::env::var_os("LOCALAPPDATA"))
        .map(|base| PathBuf::from(base).join("ZFontVN").join("config.ini"))
}

pub fn load_config() -> (ThemeMode, Lang) {
    let mut theme = ThemeMode::Dark;
    let mut lang = Lang::Vi;
    let Some(path) = config_path() else {
        return (theme, lang);
    };
    let Ok(content) = std::fs::read_to_string(path) else {
        return (theme, lang);
    };
    for line in content.lines() {
        let mut parts = line.splitn(2, '=');
        let key = parts.next().unwrap_or("").trim();
        let val = parts.next().unwrap_or("").trim();
        match key {
            "theme" => {
                if val.eq_ignore_ascii_case("light") {
                    theme = ThemeMode::Light;
                } else if val.eq_ignore_ascii_case("dark") {
                    theme = ThemeMode::Dark;
                }
            }
            "lang" => {
                if val.eq_ignore_ascii_case("en") {
                    lang = Lang::En;
                } else if val.eq_ignore_ascii_case("vi") {
                    lang = Lang::Vi;
                }
            }
            _ => {}
        }
    }
    (theme, lang)
}

pub fn save_config(theme: ThemeMode, lang: Lang) {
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
    let l = match lang {
        Lang::Vi => "vi",
        Lang::En => "en",
    };
    let _ = std::fs::write(path, format!("theme={}\nlang={}\n", t, l));
}

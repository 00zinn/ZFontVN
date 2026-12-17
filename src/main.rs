#![windows_subsystem = "windows"]
#![forbid(unsafe_code)]

mod font_engine;
mod gui;
mod log;
mod theme;
mod vn_chars;

use std::path::PathBuf;

use eframe::egui;

const WINDOW_ICON_RGBA: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/window_icon_64.rgba"));

fn show_plain_text_dialog(title: &str, body: &str) {
    let _ = rfd::MessageDialog::new()
        .set_title(title)
        .set_description(body)
        .show();
}

fn load_window_icon() -> egui::IconData {
    egui::IconData {
        rgba: WINDOW_ICON_RGBA.to_vec(),
        width: 64,
        height: 64,
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    if args.first().map(|s| s.as_str()) == Some("--quick") {
        let Some(target) = args.get(1) else {
            show_plain_text_dialog(
                "ZFontVN",
                "Loi: Thieu duong dan file font cho che do --quick.",
            );
            std::process::exit(1);
        };
        let path = PathBuf::from(target);
        match font_engine::run_quick_vietnamize(&path) {
            Ok(summary) => {
                let paths_str = summary
                    .output_paths
                    .iter()
                    .map(|p| p.display().to_string())
                    .collect::<Vec<_>>()
                    .join("\n");
                let msg = format!(
                    "Trang thai: Thanh cong\nSo ky tu da tao: {}\nSo dau vector tu ve: {}\nThoi gian chay: {} ms\nFile xuat:\n{}",
                    summary.total_created,
                    summary.total_fallback_marks,
                    summary.elapsed_ms,
                    paths_str
                );
                show_plain_text_dialog("ZFontVN", &msg);
                return;
            }
            Err(err) => {
                let msg = format!(
                    "Trang thai: That bai\nFile dau vao: {}\nChi tiet loi:\n{}",
                    path.display(),
                    err
                );
                show_plain_text_dialog("ZFontVN", &msg);
                std::process::exit(1);
            }
        }
    }

    let initial_path = args.first().map(PathBuf::from);

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("ZFontVN")
            .with_inner_size([1060.0, 700.0])
            .with_min_inner_size([760.0, 480.0])
            .with_drag_and_drop(true)
            .with_icon(load_window_icon()),
        ..Default::default()
    };

    if let Err(err) = eframe::run_native(
        "ZFontVN",
        options,
        Box::new(move |cc| Ok(Box::new(gui::FontVnApp::new(cc, initial_path)))),
    ) {
        show_plain_text_dialog(
            "ZFontVN",
            &format!("Khong the khoi tao cua so GUI:\n{}", err),
        );
    }
}

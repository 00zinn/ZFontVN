use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{
    self, emath, Align, Align2, Color32, CornerRadius, CursorIcon, FontData, FontDefinitions,
    FontFamily, FontId, Frame, Id, Key, Margin, Modifiers, Painter, Pos2, Rect, Response,
    RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, TextStyle, Ui, Vec2, Visuals,
};
use kurbo::{BezPath, PathEl, Point};

use crate::font_engine::{path_bbox, translate_path, CharStatus, FontContainer, FontProject};
use crate::log::Logger;
use crate::theme::{lerp_color, load_theme, save_theme, scale_alpha, Palette, ThemeMode};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActivePart {
    Modifier,
    Tone,
}

#[derive(Clone, Copy, Debug)]
enum TabAction {
    Select(usize),
    Close(usize),
    Add,
}

struct FontTab {
    id: u64,
    path: PathBuf,
    name: String,
    subfont: u32,
    total_sub: usize,
    project: FontProject,
    selected_idx: usize,
    active_part: ActivePart,
    is_dirty: bool,
    family: FontFamily,
    data_key: String,
    preview_font: Option<Arc<FontData>>,
    pending_ready: bool,
    preview_ready: bool,
    anim_inited: bool,
}

impl FontTab {
    fn new(id: u64, path: PathBuf, subfont: u32, total_sub: usize, project: FontProject) -> Self {
        let name: String = project.full_name.chars().take(24).collect();
        let mut tab = Self {
            id,
            path,
            name,
            subfont,
            total_sub,
            project,
            selected_idx: 0,
            active_part: ActivePart::Modifier,
            is_dirty: false,
            family: FontFamily::Name(format!("LivePreview{}", id).into()),
            data_key: format!("live_preview_data_{}", id),
            preview_font: None,
            pending_ready: false,
            preview_ready: false,
            anim_inited: false,
        };
        tab.sync_active_part();
        tab
    }

    fn label(&self) -> String {
        if self.is_dirty {
            format!("{}*", self.name)
        } else {
            self.name.clone()
        }
    }

    fn sync_active_part(&mut self) {
        if let Some(entry) = self.project.entries.get(self.selected_idx) {
            match (entry.mod_slot.is_some(), entry.tone_slot.is_some()) {
                (true, false) => self.active_part = ActivePart::Modifier,
                (false, true) => self.active_part = ActivePart::Tone,
                _ => {}
            }
        }
    }
}

pub struct FontVnApp {
    logger: Logger,
    logger_seen_count: usize,
    base_fonts: FontDefinitions,
    theme: ThemeMode,
    last_theme_t: f32,
    preview_text: String,
    tabs: Vec<FontTab>,
    active_tab: usize,
    next_tab_id: u64,
    drag_target: Option<ActivePart>,
    drag_accum: Vec2,
    last_canvas_key: Option<(u64, usize)>,
    canvas_anim_inited: bool,
    auto_flash_trigger: bool,
}

impl FontVnApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial_path: Option<PathBuf>) -> Self {
        let base_fonts = build_system_font_definitions();
        cc.egui_ctx.set_fonts(base_fonts.clone());
        let theme = load_theme();
        let initial_t = if theme == ThemeMode::Light { 1.0 } else { 0.0 };
        cc.egui_ctx
            .animate_bool_with_time(Id::unique("zfontvn_theme_t"), theme == ThemeMode::Light, 0.0);
        apply_theme_style(&cc.egui_ctx, theme.palette());

        let mut logger = Logger::new();
        logger.info("Khoi dong ZFontVN");

        let mut app = Self {
            logger,
            logger_seen_count: 0,
            base_fonts,
            theme,
            last_theme_t: initial_t,
            preview_text:
                "Tiếng Việt: Ă Â Đ Ê Ô Ơ Ư ă â đ ê ô ơ ư Ấ Ầ Ẩ Ẫ Ậ Ớ Ờ Ở Ỡ Ợ Ứ Ừ Ử Ữ Ự"
                    .to_string(),
            tabs: Vec::new(),
            active_tab: 0,
            next_tab_id: 1,
            drag_target: None,
            drag_accum: Vec2::ZERO,
            last_canvas_key: None,
            canvas_anim_inited: false,
            auto_flash_trigger: false,
        };

        if let Some(p) = initial_path {
            app.open_paths(&cc.egui_ctx, vec![p]);
        }

        app
    }

    fn current_palette(&mut self, ctx: &egui::Context) -> Palette {
        let t = ctx.animate_bool_with_time(
            Id::unique("zfontvn_theme_t"),
            self.theme == ThemeMode::Light,
            0.20,
        );
        let pal = Palette::lerp(ThemeMode::Dark.palette(), ThemeMode::Light.palette(), t);
        if (t - self.last_theme_t).abs() > 1e-4 {
            apply_theme_style(ctx, pal);
            self.last_theme_t = t;
        }
        pal
    }

    fn apply_fonts(&mut self, ctx: &egui::Context) {
        let mut fonts = self.base_fonts.clone();
        let base_chain: Vec<String> = fonts
            .families
            .get(&FontFamily::Proportional)
            .cloned()
            .unwrap_or_default();
        for tab in self.tabs.iter_mut() {
            if let Some(fd) = &tab.preview_font {
                fonts.font_data.insert(tab.data_key.clone(), fd.clone());
                let mut chain = vec![tab.data_key.clone()];
                chain.extend(base_chain.iter().cloned());
                fonts.families.insert(tab.family.clone(), chain);
                if !tab.preview_ready {
                    tab.pending_ready = true;
                }
            }
        }
        ctx.set_fonts(fonts);
        ctx.request_repaint();
    }

    fn build_tab_preview(&mut self, idx: usize) {
        let Some(tab) = self.tabs.get_mut(idx) else {
            return;
        };
        match tab.project.build_ttf_bytes(None) {
            Ok(bytes) => tab.preview_font = Some(Arc::new(FontData::from_owned(bytes))),
            Err(e) => self
                .logger
                .warn(format!("Khong cap nhat duoc font xem thu: {}", e)),
        }
    }

    fn refresh_tab(&mut self, ctx: &egui::Context, idx: usize) {
        self.build_tab_preview(idx);
        self.apply_fonts(ctx);
    }

    fn open_paths(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>) {
        let mut last = None;
        for path in paths {
            match FontContainer::load(&path, &mut self.logger) {
                Ok(cont) => {
                    let total = cont.subfonts.len();
                    for sub in &cont.subfonts {
                        if let Some(pos) = self
                            .tabs
                            .iter()
                            .position(|t| t.path == path && t.subfont == sub.index)
                        {
                            last = Some(pos);
                            continue;
                        }
                        match FontProject::from_container(&cont, sub.index, &mut self.logger) {
                            Ok(proj) => {
                                let id = self.next_tab_id;
                                self.next_tab_id += 1;
                                self.tabs.push(FontTab::new(
                                    id,
                                    path.clone(),
                                    sub.index,
                                    total,
                                    proj,
                                ));
                                let idx = self.tabs.len() - 1;
                                self.logger.info(format!(
                                    "Mo tab: {} (font {}/{})",
                                    sub.full_name,
                                    sub.index + 1,
                                    total
                                ));
                                self.build_tab_preview(idx);
                                last = Some(idx);
                            }
                            Err(e) => self.logger.err(e),
                        }
                    }
                }
                Err(e) => self.logger.err(e),
            }
        }
        if let Some(i) = last {
            self.active_tab = i;
            self.apply_fonts(ctx);
        }
    }

    fn close_tab(&mut self, ctx: &egui::Context, idx: usize) {
        if idx >= self.tabs.len() {
            return;
        }
        let removed = self.tabs.remove(idx);
        self.logger.info(format!("Dong tab: {}", removed.name));
        if self.tabs.is_empty() {
            self.active_tab = 0;
        } else if self.active_tab >= self.tabs.len() {
            self.active_tab = self.tabs.len() - 1;
        } else if idx < self.active_tab {
            self.active_tab -= 1;
        }
        self.apply_fonts(ctx);
    }

    fn action_open_dialog(&mut self, ctx: &egui::Context) {
        if let Some(paths) = rfd::FileDialog::new()
            .add_filter("Font Files", &["ttf", "otf", "woff", "woff2", "ttc"])
            .pick_files()
        {
            self.open_paths(ctx, paths);
        }
    }

    fn action_auto_vietnamize(&mut self, ctx: &egui::Context) {
        let idx = self.active_tab;
        let Some(tab) = self.tabs.get_mut(idx) else {
            self.logger.warn("Chua mo file font de Viet hoa");
            return;
        };
        tab.project.auto_vietnamize(&mut self.logger);
        tab.is_dirty = true;
        tab.sync_active_part();
        self.auto_flash_trigger = true;
        self.refresh_tab(ctx, idx);
    }

    fn action_export_ttf(&mut self) {
        let idx = self.active_tab;
        let Some(tab) = self.tabs.get_mut(idx) else {
            self.logger.warn("Chua mo file font de xuat");
            return;
        };
        let default_out = tab.project.default_output_path(tab.total_sub);
        let default_name = default_out
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("font_VN.ttf")
            .to_string();
        let mut dlg = rfd::FileDialog::new()
            .add_filter("TrueType Font", &["ttf"])
            .set_file_name(&default_name);
        if let Some(dir) = default_out.parent() {
            dlg = dlg.set_directory(dir);
        }
        if let Some(save_path) = dlg.save_file() {
            let t0 = Instant::now();
            match tab.project.build_ttf_bytes(Some(&mut self.logger)) {
                Ok(bytes) => match std::fs::write(&save_path, &bytes) {
                    Ok(()) => {
                        tab.is_dirty = false;
                        self.logger.info(format!(
                            "Da xuat file: {} ({} bytes, tong thoi gian {} ms)",
                            save_path.display(),
                            bytes.len(),
                            t0.elapsed().as_millis()
                        ));
                    }
                    Err(e) => {
                        self.logger.err(format!(
                            "Khong the ghi file '{}': {}",
                            save_path.display(),
                            e
                        ));
                    }
                },
                Err(e) => self.logger.err(e),
            }
        }
    }

    fn action_export_all(&mut self) {
        if self.tabs.is_empty() {
            self.logger.warn("Chua mo file font de xuat");
            return;
        }
        let t0 = Instant::now();
        let total = self.tabs.len();
        let mut ok = 0usize;
        let mut failed = 0usize;
        self.logger
            .info(format!("Xuat tat ca: bat dau voi {} tab", total));
        for tab in self.tabs.iter_mut() {
            let out = tab.project.default_output_path(tab.total_sub);
            match tab.project.build_ttf_bytes(Some(&mut self.logger)) {
                Ok(bytes) => match std::fs::write(&out, &bytes) {
                    Ok(()) => {
                        ok += 1;
                        tab.is_dirty = false;
                        self.logger.info(format!(
                            "Da xuat '{}': {} ({} bytes)",
                            tab.name,
                            out.display(),
                            bytes.len()
                        ));
                    }
                    Err(e) => {
                        failed += 1;
                        self.logger
                            .err(format!("Khong the ghi file '{}': {}", out.display(), e));
                    }
                },
                Err(e) => {
                    failed += 1;
                    self.logger.err(format!("Loi xuat '{}': {}", tab.name, e));
                }
            }
        }
        self.logger.info(format!(
            "Xuat tat ca hoan tat: {} thanh cong, {} that bai, {} ms",
            ok,
            failed,
            t0.elapsed().as_millis()
        ));
    }

    fn toggle_theme(&mut self) {
        self.theme = match self.theme {
            ThemeMode::Dark => ThemeMode::Light,
            ThemeMode::Light => ThemeMode::Dark,
        };
        save_theme(self.theme);
        self.logger.info(match self.theme {
            ThemeMode::Dark => "Chuyen giao dien: Toi",
            ThemeMode::Light => "Chuyen giao dien: Sang",
        });
    }

    fn handle_dropped_files(&mut self, ctx: &egui::Context) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        if !dropped.is_empty() {
            self.logger
                .info(format!("Nhan {} file keo tha", dropped.len()));
            self.open_paths(ctx, dropped);
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let (open, close, prev, next) = ctx.input_mut(|i| {
            let open =
                i.consume_key(Modifiers::CTRL, Key::O) || i.consume_key(Modifiers::CTRL, Key::T);
            let close = i.consume_key(Modifiers::CTRL, Key::W);
            let prev = i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::Tab);
            let next = !prev && i.consume_key(Modifiers::CTRL, Key::Tab);
            (open, close, prev, next)
        });
        if open {
            self.action_open_dialog(ctx);
        }
        if close {
            let idx = self.active_tab;
            self.close_tab(ctx, idx);
        }
        let n = self.tabs.len();
        if n > 1 {
            if next {
                self.active_tab = (self.active_tab + 1) % n;
            } else if prev {
                self.active_tab = (self.active_tab + n - 1) % n;
            }
        }
    }

    fn handle_keyboard_nudge(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let idx = self.active_tab;
        let Some(tab) = self.tabs.get_mut(idx) else {
            return;
        };
        let Some(entry) = tab.project.entries.get_mut(tab.selected_idx) else {
            return;
        };
        if entry.status != CharStatus::TuGhep {
            return;
        }

        let mut dx = 0i16;
        let mut dy = 0i16;
        ctx.input(|i| {
            let step: i16 = if i.modifiers.shift { 1 } else { 5 };
            if i.key_pressed(Key::ArrowLeft) {
                dx -= step;
            }
            if i.key_pressed(Key::ArrowRight) {
                dx += step;
            }
            if i.key_pressed(Key::ArrowUp) {
                dy += step;
            }
            if i.key_pressed(Key::ArrowDown) {
                dy -= step;
            }
        });

        if dx != 0 || dy != 0 {
            match tab.active_part {
                ActivePart::Modifier if entry.mod_slot.is_some() => {
                    entry.mod_offset.0 = entry.mod_offset.0.saturating_add(dx);
                    entry.mod_offset.1 = entry.mod_offset.1.saturating_add(dy);
                }
                ActivePart::Tone if entry.tone_slot.is_some() => {
                    entry.tone_offset.0 = entry.tone_offset.0.saturating_add(dx);
                    entry.tone_offset.1 = entry.tone_offset.1.saturating_add(dy);
                }
                _ => {
                    if entry.mod_slot.is_some() {
                        entry.mod_offset.0 = entry.mod_offset.0.saturating_add(dx);
                        entry.mod_offset.1 = entry.mod_offset.1.saturating_add(dy);
                    } else if entry.tone_slot.is_some() {
                        entry.tone_offset.0 = entry.tone_offset.0.saturating_add(dx);
                        entry.tone_offset.1 = entry.tone_offset.1.saturating_add(dy);
                    }
                }
            }
            tab.is_dirty = true;
            self.refresh_tab(ctx, idx);
        }
    }

    fn render_tab_bar(&mut self, ui: &mut Ui, pal: &Palette) {
        let ctx = ui.ctx().clone();
        let active = self.active_tab;
        let mut tab_items: Vec<(u64, String, f32)> = Vec::with_capacity(self.tabs.len());
        for tab in self.tabs.iter_mut() {
            let appear_id = Id::unique(("zfontvn_tab_appear", tab.id));
            if !tab.anim_inited {
                ctx.animate_bool_with_time(appear_id, false, 0.0);
                tab.anim_inited = true;
            }
            let appear = ctx.animate_bool_with_time(appear_id, true, 0.16);
            tab_items.push((tab.id, tab.label(), appear));
        }
        let mut action: Option<TabAction> = None;

        egui::Panel::top("tab_bar")
            .frame(Frame::NONE.fill(pal.bg_main))
            .show_separator_line(true)
            .show(ui, |ui| {
                ScrollArea::horizontal()
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        let mut active_span: Option<(f32, f32, f32)> = None;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing = Vec2::ZERO;
                            for (i, (tab_id, label, appear)) in tab_items.iter().enumerate() {
                                let (act, rect) =
                                    draw_tab(ui, pal, i, *tab_id, label, i == active, *appear);
                                if i == active {
                                    active_span = Some((rect.left(), rect.right(), rect.top()));
                                }
                                if act.is_some() {
                                    action = act;
                                }
                            }
                            ui.add_space(6.0);
                            if draw_add_tab_button(ui, pal).clicked() {
                                action = Some(TabAction::Add);
                            }
                        });
                        if let Some((x0, x1, top_y)) = active_span {
                            let sx0 =
                                ctx.animate_value_with_time(Id::unique("zfontvn_tab_ind_x0"), x0, 0.18);
                            let sx1 =
                                ctx.animate_value_with_time(Id::unique("zfontvn_tab_ind_x1"), x1, 0.18);
                            ui.painter().rect_filled(
                                Rect::from_min_max(
                                    Pos2::new(sx0, top_y),
                                    Pos2::new(sx1, top_y + 2.0),
                                ),
                                0.0,
                                pal.accent,
                            );
                        }
                    });
            });

        match action {
            Some(TabAction::Select(i)) => self.active_tab = i,
            Some(TabAction::Close(i)) => self.close_tab(&ctx, i),
            Some(TabAction::Add) => self.action_open_dialog(&ctx),
            None => {}
        }
    }

    fn render_top_toolbar(&mut self, ui: &mut Ui, pal: &Palette) {
        let ctx = ui.ctx().clone();
        let preview_font_id = match self.tabs.get(self.active_tab) {
            Some(t) if t.preview_ready => FontId::new(30.0, t.family.clone()),
            _ => FontId::proportional(26.0),
        };
        let lbl_theme = match self.theme {
            ThemeMode::Dark => "Sang",
            ThemeMode::Light => "Toi",
        };
        let show_export_all = self.tabs.len() > 1;

        let top_frame = Frame::NONE
            .fill(pal.bg_surface)
            .inner_margin(Margin::symmetric(14, 10));

        egui::Panel::top("top_toolbar")
            .frame(top_frame)
            .show_separator_line(true)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);

                    let mut brand = LayoutJob::default();
                    brand.append(
                        "ZFontVN",
                        0.0,
                        TextFormat {
                            font_id: FontId::proportional(17.5),
                            color: pal.text_primary,
                            ..Default::default()
                        },
                    );
                    brand.append(
                        ".",
                        0.0,
                        TextFormat {
                            font_id: FontId::proportional(17.5),
                            color: pal.accent,
                            ..Default::default()
                        },
                    );
                    ui.label(brand);
                    ui.add_space(6.0);

                    if draw_secondary_button(ui, pal, "Mo font", false).clicked() {
                        self.action_open_dialog(&ctx);
                    }

                    if draw_primary_pill_button(ui, pal, "Tu dong Viet hoa").clicked() {
                        self.action_auto_vietnamize(&ctx);
                    }

                    if draw_primary_pill_button(ui, pal, "Xuat _VN.ttf").clicked() {
                        self.action_export_ttf();
                    }

                    if show_export_all && draw_secondary_button(ui, pal, "Xuat tat ca", false).clicked()
                    {
                        self.action_export_all();
                    }

                    let spacer_w =
                        (ui.available_width() - measure_secondary_button_width(ui, lbl_theme) - 4.0)
                            .max(0.0);
                    ui.add_space(spacer_w);

                    if draw_secondary_button(ui, pal, lbl_theme, false).clicked() {
                        self.toggle_theme();
                    }
                });

                ui.add_space(8.0);

                Frame::NONE
                    .fill(pal.bg_log)
                    .stroke(Stroke::new(1.0, pal.border))
                    .corner_radius(CornerRadius::same(4))
                    .inner_margin(Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.set_min_height(38.0);
                        ui.centered_and_justified(|ui| {
                            ui.add(
                                TextEdit::singleline(&mut self.preview_text)
                                    .frame(Frame::NONE)
                                    .font(preview_font_id)
                                    .text_color(pal.text_primary)
                                    .desired_width(f32::INFINITY),
                            );
                        });
                    });
            });
    }

    fn render_bottom_log(&mut self, ui: &mut Ui, pal: &Palette) {
        let ctx = ui.ctx().clone();
        let line_count = self.logger.lines().len();
        if line_count < self.logger_seen_count {
            self.logger_seen_count = 0;
        }
        for i in self.logger_seen_count..line_count {
            ctx.animate_bool_with_time(Id::unique(("zfontvn_log_line", i)), false, 0.0);
        }
        self.logger_seen_count = line_count;

        let log_frame = Frame::NONE
            .fill(pal.bg_log)
            .inner_margin(Margin::symmetric(14, 8));

        egui::Panel::bottom("bottom_log_panel")
            .resizable(true)
            .default_size(150.0)
            .min_size(80.0)
            .frame(log_frame)
            .show_separator_line(true)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                    if draw_small_outline_button(ui, pal, "Xoa log").clicked() {
                        self.logger.clear();
                        self.logger_seen_count = 0;
                    }
                    if draw_small_outline_button(ui, pal, "Copy log").clicked() {
                        ctx.copy_text(self.logger.full_text());
                    }
                });
                ui.add_space(5.0);
                paint_horizontal_rule(ui, pal.border);
                ui.add_space(5.0);

                let should_scroll = self.logger.take_dirty_scroll();
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        for (i, line) in self.logger.lines().iter().enumerate() {
                            let alpha = ctx.animate_bool_with_time(
                                Id::unique(("zfontvn_log_line", i)),
                                true,
                                0.16,
                            );
                            let base_color = if line.contains("[ERR]") {
                                pal.accent
                            } else if line.contains("[WARN]") {
                                pal.text_primary
                            } else {
                                pal.text_secondary
                            };
                            ui.label(
                                RichText::new(line)
                                    .text_style(TextStyle::Monospace)
                                    .color(scale_alpha(base_color, alpha)),
                            );
                        }
                        if should_scroll {
                            ui.scroll_to_cursor(Some(Align::BOTTOM));
                        }
                    });
            });
    }

    fn render_left_char_list(&mut self, ui: &mut Ui, pal: &Palette, auto_flash: f32) {
        let ctx = ui.ctx().clone();
        let active = self.active_tab;
        let mut refresh_after_select = false;
        let left_frame = Frame::NONE
            .fill(pal.bg_main)
            .inner_margin(Margin::symmetric(8, 8));

        egui::Panel::left("left_char_panel")
            .resizable(true)
            .default_size(198.0)
            .min_size(156.0)
            .frame(left_frame)
            .show_separator_line(true)
            .show(ui, |ui| {
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        let row_width = (ui.available_width() - 2.0).max(110.0);

                        if let Some(tab) = self.tabs.get_mut(active) {
                            let mut clicked_idx = None;
                            for (idx, entry) in tab.project.entries.iter().enumerate() {
                                let (status_str, status_color, flash_t) = match entry.status {
                                    CharStatus::Co => ("CO", pal.text_secondary, 0.0),
                                    CharStatus::TuGhep => ("TU GHEP", pal.accent, auto_flash),
                                    CharStatus::Thieu => ("THIEU", pal.text_primary, 0.0),
                                };
                                let selected = tab.selected_idx == idx;
                                if draw_char_row(
                                    ui,
                                    pal,
                                    idx,
                                    row_width,
                                    entry.spec.ch,
                                    status_str,
                                    status_color,
                                    selected,
                                    flash_t,
                                )
                                .clicked()
                                {
                                    clicked_idx = Some(idx);
                                }
                            }
                            if let Some(new_idx) = clicked_idx {
                                tab.selected_idx = new_idx;
                                if tab.project.synthesize_entry(new_idx, &mut self.logger) {
                                    refresh_after_select = true;
                                }
                                tab.sync_active_part();
                            }
                        } else {
                            for (idx, spec) in crate::vn_chars::VN_CHARS.iter().enumerate() {
                                draw_char_row(
                                    ui,
                                    pal,
                                    idx,
                                    row_width,
                                    spec.ch,
                                    "THIEU",
                                    pal.text_primary,
                                    false,
                                    0.0,
                                );
                            }
                        }
                    });
            });
        if refresh_after_select {
            self.refresh_tab(&ctx, active);
        }
    }

    fn render_center_canvas(&mut self, ui: &mut Ui, pal: &Palette) {
        let ctx = ui.ctx().clone();
        let active = self.active_tab;
        let mut need_refresh_preview = false;
        let center_frame = Frame::NONE.fill(pal.bg_main);

        let cur_key = self
            .tabs
            .get(active)
            .map(|t| (t.id, t.selected_idx));
        if cur_key != self.last_canvas_key {
            self.last_canvas_key = cur_key;
            self.canvas_anim_inited = false;
        }
        let glyph_anim = if cur_key.is_some() {
            let aid = Id::unique("zfontvn_canvas_glyph_in");
            if !self.canvas_anim_inited {
                ctx.animate_bool_with_time(aid, false, 0.0);
                self.canvas_anim_inited = true;
            }
            ctx.animate_bool_with_time(aid, true, 0.15)
        } else {
            1.0
        };

        egui::CentralPanel::default()
            .frame(center_frame)
            .show(ui, |ui| {
                if let Some(tab) = self.tabs.get_mut(active) {
                    let proj = &mut tab.project;
                    if let Some(entry) = proj.entries.get_mut(tab.selected_idx) {
                        if entry.status == CharStatus::TuGhep {
                            Frame::NONE
                                .fill(pal.bg_main)
                                .inner_margin(Margin::symmetric(12, 6))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing = Vec2::new(6.0, 4.0);
                                        if let Some(ms) = entry.mod_slot {
                                            let label = format!("Dau {}", ms.label());
                                            if draw_compact_chip_button(
                                                ui,
                                                pal,
                                                &label,
                                                tab.active_part == ActivePart::Modifier,
                                            )
                                            .clicked()
                                            {
                                                tab.active_part = ActivePart::Modifier;
                                            }
                                        }
                                        if let Some(ts) = entry.tone_slot {
                                            let label = format!("Dau {}", ts.label());
                                            if draw_compact_chip_button(
                                                ui,
                                                pal,
                                                &label,
                                                tab.active_part == ActivePart::Tone,
                                            )
                                            .clicked()
                                            {
                                                tab.active_part = ActivePart::Tone;
                                            }
                                        }
                                        if entry.mod_offset != entry.default_mod_offset
                                            || entry.tone_offset != entry.default_tone_offset
                                        {
                                            if draw_compact_chip_button(ui, pal, "Dat lai", false)
                                                .clicked()
                                            {
                                                entry.mod_offset = entry.default_mod_offset;
                                                entry.tone_offset = entry.default_tone_offset;
                                                tab.is_dirty = true;
                                                need_refresh_preview = true;
                                            }
                                        }
                                    });
                                });
                            paint_horizontal_rule(ui, pal.border);
                        }
                    }

                    let avail = ui.available_rect_before_wrap();
                    let (rect, response) =
                        ui.allocate_exact_size(avail.size(), Sense::click_and_drag());
                    let painter = ui.painter_at(rect);

                    painter.rect_filled(rect, 0.0, pal.bg_main);
                    draw_dot_grid(&painter, rect, 24.0, pal.dot_grid);

                    let upem_f = (proj.upem as f32).max(100.0);
                    let y_top = proj.ascender.max(proj.cap_height + upem_f * 0.42);
                    let y_bot = proj.descender.min(-upem_f * 0.28);
                    let total_h = (y_top - y_bot).max(upem_f);
                    let base_scale = ((rect.height() * 0.76) / total_h)
                        .min((rect.width() * 0.70) / upem_f)
                        .max(0.05);

                    let adv = proj
                        .entries
                        .get(tab.selected_idx)
                        .map(|e| e.advance as f32)
                        .unwrap_or(upem_f * 0.5);
                    let base_origin_x = rect.center().x - (adv * 0.5) * base_scale;
                    let base_baseline_y = rect.top() + rect.height() * 0.13 + y_top * base_scale;

                    let to_screen_guide = |fx: f32, fy: f32| -> Pos2 {
                        Pos2::new(
                            base_origin_x + fx * base_scale,
                            base_baseline_y - fy * base_scale,
                        )
                    };

                    for (fy, tag) in [
                        (0.0, "0"),
                        (proj.x_height, "xH"),
                        (proj.cap_height, "capH"),
                    ] {
                        let sy = to_screen_guide(0.0, fy).y;
                        if sy >= rect.top() && sy <= rect.bottom() {
                            painter.hline(rect.x_range(), sy, Stroke::new(1.0, pal.border));
                            painter.text(
                                Pos2::new(rect.left() + 12.0, sy - 4.0),
                                Align2::LEFT_BOTTOM,
                                tag,
                                FontId::monospace(10.5),
                                pal.text_secondary,
                            );
                        }
                    }

                    for fx in [0.0, adv] {
                        let sx = to_screen_guide(fx, 0.0).x;
                        if sx >= rect.left() && sx <= rect.right() {
                            painter.vline(sx, rect.y_range(), Stroke::new(1.0, pal.border));
                        }
                    }

                    let zoom = emath::lerp(0.96..=1.0, glyph_anim);
                    let scale = base_scale * zoom;
                    let pivot_x = adv * 0.5;
                    let pivot_y = proj.cap_height * 0.5;
                    let origin_x = base_origin_x + pivot_x * (base_scale - scale);
                    let baseline_y = base_baseline_y - pivot_y * (base_scale - scale);

                    let drag_t = ctx.animate_bool_with_time(
                        Id::unique("zfontvn_canvas_drag"),
                        response.dragged(),
                        0.12,
                    );

                    let mut mod_screen_rect: Option<Rect> = None;
                    let mut tone_screen_rect: Option<Rect> = None;

                    if let Some(entry) = proj.entries.get(tab.selected_idx) {
                        match entry.status {
                            CharStatus::Co => {
                                draw_bezpath_on_canvas(
                                    &painter,
                                    rect,
                                    &entry.orig_path,
                                    origin_x,
                                    baseline_y,
                                    scale,
                                    scale_alpha(pal.canvas_base_fill, glyph_anim),
                                    Stroke::new(1.5, scale_alpha(pal.text_primary, glyph_anim)),
                                );
                            }
                            CharStatus::Thieu => {
                                draw_bezpath_on_canvas(
                                    &painter,
                                    rect,
                                    &entry.base_path,
                                    origin_x,
                                    baseline_y,
                                    scale,
                                    scale_alpha(pal.canvas_dim_fill, glyph_anim),
                                    Stroke::new(1.3, scale_alpha(pal.text_secondary, glyph_anim)),
                                );
                            }
                            CharStatus::TuGhep => {
                                draw_bezpath_on_canvas(
                                    &painter,
                                    rect,
                                    &entry.base_path,
                                    origin_x,
                                    baseline_y,
                                    scale,
                                    scale_alpha(pal.canvas_base_fill, glyph_anim),
                                    Stroke::new(1.5, scale_alpha(pal.text_primary, glyph_anim)),
                                );

                                if let Some(ms) = entry.mod_slot {
                                    if let Some(ma) = proj.marks.get(&ms) {
                                        let mp = translate_path(
                                            &ma.path,
                                            entry.mod_offset.0 as f64,
                                            entry.mod_offset.1 as f64,
                                        );
                                        let is_sel = tab.active_part == ActivePart::Modifier;
                                        let mark_fill = if is_sel {
                                            lerp_color(pal.accent, pal.accent_hover, drag_t)
                                        } else {
                                            pal.canvas_inactive_mark
                                        };
                                        let mark_stroke = if is_sel {
                                            lerp_color(pal.accent, pal.text_primary, drag_t * 0.45)
                                        } else {
                                            pal.text_primary
                                        };
                                        draw_bezpath_on_canvas(
                                            &painter,
                                            rect,
                                            &mp,
                                            origin_x,
                                            baseline_y,
                                            scale,
                                            scale_alpha(mark_fill, glyph_anim),
                                            Stroke::new(
                                                if is_sel {
                                                    emath::lerp(1.8..=2.4, drag_t)
                                                } else {
                                                    1.4
                                                },
                                                scale_alpha(mark_stroke, glyph_anim),
                                            ),
                                        );
                                        if let Some(bb) = path_bbox(&mp) {
                                            let sr =
                                                font_rect_to_screen(bb, origin_x, baseline_y, scale);
                                            mod_screen_rect = Some(sr);
                                            if is_sel {
                                                painter.rect_stroke(
                                                    sr.expand(emath::lerp(4.0..=7.0, drag_t)),
                                                    CornerRadius::same(4),
                                                    Stroke::new(
                                                        emath::lerp(1.0..=1.5, drag_t),
                                                        scale_alpha(pal.accent, glyph_anim),
                                                    ),
                                                    StrokeKind::Outside,
                                                );
                                            }
                                        }
                                    }
                                }

                                if let Some(ts) = entry.tone_slot {
                                    if let Some(ta) = proj.marks.get(&ts) {
                                        let tp = translate_path(
                                            &ta.path,
                                            entry.tone_offset.0 as f64,
                                            entry.tone_offset.1 as f64,
                                        );
                                        let is_sel = tab.active_part == ActivePart::Tone;
                                        let mark_fill = if is_sel {
                                            lerp_color(pal.accent, pal.accent_hover, drag_t)
                                        } else {
                                            pal.canvas_inactive_mark
                                        };
                                        let mark_stroke = if is_sel {
                                            lerp_color(pal.accent, pal.text_primary, drag_t * 0.45)
                                        } else {
                                            pal.text_primary
                                        };
                                        draw_bezpath_on_canvas(
                                            &painter,
                                            rect,
                                            &tp,
                                            origin_x,
                                            baseline_y,
                                            scale,
                                            scale_alpha(mark_fill, glyph_anim),
                                            Stroke::new(
                                                if is_sel {
                                                    emath::lerp(1.8..=2.4, drag_t)
                                                } else {
                                                    1.4
                                                },
                                                scale_alpha(mark_stroke, glyph_anim),
                                            ),
                                        );
                                        if let Some(bb) = path_bbox(&tp) {
                                            let sr =
                                                font_rect_to_screen(bb, origin_x, baseline_y, scale);
                                            tone_screen_rect = Some(sr);
                                            if is_sel {
                                                painter.rect_stroke(
                                                    sr.expand(emath::lerp(4.0..=7.0, drag_t)),
                                                    CornerRadius::same(4),
                                                    Stroke::new(
                                                        emath::lerp(1.0..=1.5, drag_t),
                                                        scale_alpha(pal.accent, glyph_anim),
                                                    ),
                                                    StrokeKind::Outside,
                                                );
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    if let Some(entry) = proj.entries.get_mut(tab.selected_idx) {
                        if entry.status == CharStatus::TuGhep {
                            if response.clicked() || response.drag_started() {
                                if let Some(pos) = response.interact_pointer_pos() {
                                    let picked = pick_mark_at(
                                        pos,
                                        mod_screen_rect,
                                        tone_screen_rect,
                                        entry.mod_slot.is_some(),
                                        entry.tone_slot.is_some(),
                                        tab.active_part,
                                    );
                                    tab.active_part = picked;
                                    if response.drag_started() {
                                        self.drag_target = Some(picked);
                                        self.drag_accum = Vec2::ZERO;
                                    }
                                }
                            }

                            if response.dragged() {
                                ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                                let target = self.drag_target.unwrap_or(tab.active_part);
                                let delta = response.drag_delta();
                                self.drag_accum.x += delta.x / base_scale;
                                self.drag_accum.y += -delta.y / base_scale;
                                let step_x = self.drag_accum.x.trunc() as i16;
                                let step_y = self.drag_accum.y.trunc() as i16;
                                if step_x != 0 || step_y != 0 {
                                    self.drag_accum.x -= step_x as f32;
                                    self.drag_accum.y -= step_y as f32;
                                    match target {
                                        ActivePart::Modifier if entry.mod_slot.is_some() => {
                                            entry.mod_offset.0 =
                                                entry.mod_offset.0.saturating_add(step_x);
                                            entry.mod_offset.1 =
                                                entry.mod_offset.1.saturating_add(step_y);
                                            tab.is_dirty = true;
                                        }
                                        ActivePart::Tone if entry.tone_slot.is_some() => {
                                            entry.tone_offset.0 =
                                                entry.tone_offset.0.saturating_add(step_x);
                                            entry.tone_offset.1 =
                                                entry.tone_offset.1.saturating_add(step_y);
                                            tab.is_dirty = true;
                                        }
                                        _ => {}
                                    }
                                }
                            }

                            if response.drag_stopped() {
                                self.drag_target = None;
                                self.drag_accum = Vec2::ZERO;
                                need_refresh_preview = true;
                            }
                        }
                    }

                    if let Some(entry) = proj.entries.get(tab.selected_idx) {
                        let hud_text = match entry.status {
                            CharStatus::TuGhep => {
                                let (mx, my) = match tab.active_part {
                                    ActivePart::Modifier if entry.mod_slot.is_some() => {
                                        entry.mod_offset
                                    }
                                    ActivePart::Tone if entry.tone_slot.is_some() => {
                                        entry.tone_offset
                                    }
                                    _ => {
                                        if entry.mod_slot.is_some() {
                                            entry.mod_offset
                                        } else {
                                            entry.tone_offset
                                        }
                                    }
                                };
                                format!("{}   X: {}   Y: {}", entry.spec.ch, mx, my)
                            }
                            CharStatus::Co | CharStatus::Thieu => {
                                format!("{}   X: 0   Y: 0", entry.spec.ch)
                            }
                        };
                        draw_canvas_hud(
                            &painter,
                            pal,
                            rect,
                            &hud_text,
                            entry.status == CharStatus::TuGhep,
                            drag_t,
                        );
                    }
                } else {
                    let avail = ui.available_rect_before_wrap();
                    let (rect, _) = ui.allocate_exact_size(avail.size(), Sense::hover());
                    let painter = ui.painter_at(rect);
                    painter.rect_filled(rect, 0.0, pal.bg_main);
                    draw_dot_grid(&painter, rect, 24.0, pal.dot_grid);
                }
            });

        if need_refresh_preview {
            self.refresh_tab(&ctx, active);
        }
    }
}

impl eframe::App for FontVnApp {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        for tab in self.tabs.iter_mut() {
            if tab.pending_ready {
                tab.preview_ready = true;
                tab.pending_ready = false;
            }
        }
        let pal = self.current_palette(&ctx);
        let flash_id = Id::unique("zfontvn_auto_flash");
        if self.auto_flash_trigger {
            ctx.animate_bool_with_time(flash_id, true, 0.0);
            self.auto_flash_trigger = false;
        }
        let auto_flash = ctx.animate_bool_with_time(flash_id, false, 0.22);

        self.handle_dropped_files(&ctx);
        self.handle_shortcuts(&ctx);
        self.handle_keyboard_nudge(&ctx);
        self.render_tab_bar(ui, &pal);
        self.render_top_toolbar(ui, &pal);
        self.render_bottom_log(ui, &pal);
        self.render_left_char_list(ui, &pal, auto_flash);
        self.render_center_canvas(ui, &pal);
    }
}

fn draw_tab(
    ui: &mut Ui,
    pal: &Palette,
    index: usize,
    tab_id: u64,
    label: &str,
    active: bool,
    appear: f32,
) -> (Option<TabAction>, Rect) {
    let font_id = FontId::proportional(13.0);
    let size_galley =
        ui.painter()
            .layout_no_wrap(label.to_owned(), font_id.clone(), pal.text_primary);
    let width = (size_galley.size().x + 44.0).max(112.0);
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 32.0), Sense::click());
    let close_rect = Rect::from_center_size(
        Pos2::new(rect.right() - 15.0, rect.center().y),
        Vec2::splat(20.0),
    );
    let close_response = ui.interact(
        close_rect,
        ui.scope_id().with(("zfontvn_tab_close", tab_id)),
        Sense::click(),
    );

    if ui.is_rect_visible(rect) {
        let hovered = response.hovered() || close_response.hovered();
        if hovered {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let hov_t = ui.ctx().animate_bool_with_time(
            Id::unique(("zfontvn_tab_hov", tab_id)),
            hovered,
            0.12,
        );
        let act_t = ui.ctx().animate_bool_with_time(
            Id::unique(("zfontvn_tab_act", tab_id)),
            active,
            0.14,
        );
        let close_hov_t = ui.ctx().animate_bool_with_time(
            Id::unique(("zfontvn_tab_x_hov", tab_id)),
            close_response.hovered(),
            0.12,
        );
        let bg = lerp_color(
            lerp_color(pal.bg_main, pal.bg_surface_hover, hov_t * 0.6),
            pal.bg_surface,
            act_t,
        );
        let text_color = scale_alpha(
            lerp_color(pal.text_secondary, pal.text_primary, hov_t.max(act_t)),
            appear,
        );
        let galley = ui
            .painter()
            .layout_no_wrap(label.to_owned(), font_id, text_color);
        let painter = ui.painter();
        painter.rect_filled(rect, 0.0, bg);
        painter.vline(
            rect.right(),
            rect.y_range(),
            Stroke::new(1.0, scale_alpha(pal.border, appear)),
        );
        painter.galley(
            Pos2::new(rect.left() + 12.0, rect.center().y - galley.size().y * 0.5),
            galley,
            text_color,
        );
        painter.text(
            close_rect.center(),
            Align2::CENTER_CENTER,
            "x",
            FontId::monospace(12.0),
            scale_alpha(
                lerp_color(pal.text_secondary, pal.accent, close_hov_t),
                appear,
            ),
        );
    }

    let action = if close_response.clicked() || response.middle_clicked() {
        Some(TabAction::Close(index))
    } else if response.clicked() {
        Some(TabAction::Select(index))
    } else {
        None
    };
    (action, rect)
}

fn draw_add_tab_button(ui: &mut Ui, pal: &Palette) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(26.0, 24.0), Sense::click());
    if ui.is_rect_visible(rect) {
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let hov_t = ui.ctx().animate_bool_with_time(
            response.id.with("hov"),
            response.hovered(),
            0.12,
        );
        let fill = lerp_color(pal.bg_surface, pal.bg_surface_hover, hov_t);
        let border = lerp_color(pal.border, pal.accent, hov_t);
        let cr = CornerRadius::same(4);
        let painter = ui.painter();
        painter.rect_filled(rect, cr, fill);
        painter.rect_stroke(rect, cr, Stroke::new(1.0, border), StrokeKind::Inside);
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "+",
            FontId::monospace(13.5),
            lerp_color(pal.text_secondary, pal.text_primary, hov_t),
        );
    }
    response
}

fn apply_theme_style(ctx: &egui::Context, pal: Palette) {
    let mut visuals = if pal.dark_mode {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    visuals.dark_mode = pal.dark_mode;
    visuals.panel_fill = pal.bg_surface;
    visuals.window_fill = pal.bg_surface;
    visuals.window_stroke = Stroke::new(1.0, pal.border);
    visuals.extreme_bg_color = pal.bg_main;
    visuals.faint_bg_color = pal.bg_log;
    visuals.text_edit_bg_color = Some(pal.bg_log);
    visuals.override_text_color = None;
    visuals.weak_text_color = Some(pal.text_secondary);
    visuals.warn_fg_color = pal.text_primary;
    visuals.error_fg_color = pal.accent;
    visuals.hyperlink_color = pal.accent;

    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(
        pal.accent.r(),
        pal.accent.g(),
        pal.accent.b(),
        65,
    );
    visuals.selection.stroke = Stroke::new(1.0, pal.accent);
    visuals.text_cursor.stroke = Stroke::new(1.5, pal.accent);

    visuals.widgets.noninteractive.bg_fill = pal.bg_surface;
    visuals.widgets.noninteractive.weak_bg_fill = pal.bg_surface;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, pal.border);
    visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, pal.text_primary);
    visuals.widgets.noninteractive.corner_radius = CornerRadius::same(4);

    visuals.widgets.inactive.bg_fill = pal.bg_surface;
    visuals.widgets.inactive.weak_bg_fill = pal.bg_surface;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, pal.border);
    visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, pal.text_primary);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(4);

    visuals.widgets.hovered.bg_fill = pal.bg_surface_hover;
    visuals.widgets.hovered.weak_bg_fill = pal.bg_surface_hover;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, pal.accent);
    visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, pal.text_primary);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(4);

    visuals.widgets.active.bg_fill = pal.bg_surface_hover;
    visuals.widgets.active.weak_bg_fill = pal.bg_surface_hover;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0, pal.accent);
    visuals.widgets.active.fg_stroke = Stroke::new(1.0, pal.accent);
    visuals.widgets.active.corner_radius = CornerRadius::same(4);

    visuals.widgets.open = visuals.widgets.hovered;

    ctx.set_visuals(visuals);

    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = Vec2::new(6.0, 6.0);
        style.spacing.button_padding = Vec2::new(10.0, 5.0);
        style.spacing.scroll.bar_width = 5.0;
    });
}

fn measure_secondary_button_width(ui: &Ui, label: &str) -> f32 {
    let font_id = FontId::proportional(13.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font_id, Color32::WHITE);
    galley.size().x + 22.0
}

fn draw_primary_pill_button(ui: &mut Ui, pal: &Palette, label: &str) -> Response {
    let font_id = FontId::proportional(13.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font_id, pal.accent_text);
    let pad = Vec2::new(12.0, 6.0);
    let desired = Vec2::new(
        galley.size().x + pad.x * 2.0,
        (galley.size().y + pad.y * 2.0).max(28.0),
    );
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click());

    if ui.is_rect_visible(rect) {
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let hov_t = ui.ctx().animate_bool_with_time(
            response.id.with("hov"),
            response.hovered(),
            0.12,
        );
        let press_t = ui.ctx().animate_bool_with_time(
            response.id.with("press"),
            response.is_pointer_button_down_on(),
            0.08,
        );
        let fill = lerp_color(
            lerp_color(pal.accent, pal.accent_hover, hov_t),
            pal.text_primary,
            press_t,
        );
        let text_col = lerp_color(pal.accent_text, pal.bg_main, press_t);
        let cr = CornerRadius::same(4);
        ui.painter().rect_filled(rect, cr, fill);
        let text_pos = rect.center() - galley.size() * 0.5;
        ui.painter().galley(text_pos, galley.clone(), text_col);
        ui.painter()
            .galley(text_pos + Vec2::new(0.4, 0.0), galley, text_col);
    }

    response
}

fn draw_secondary_button(ui: &mut Ui, pal: &Palette, label: &str, active: bool) -> Response {
    let font_id = FontId::proportional(13.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font_id, pal.text_primary);
    let pad = Vec2::new(11.0, 6.0);
    let desired = Vec2::new(
        galley.size().x + pad.x * 2.0,
        (galley.size().y + pad.y * 2.0).max(28.0),
    );
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click());

    if ui.is_rect_visible(rect) {
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let hov_t = ui.ctx().animate_bool_with_time(
            response.id.with("hov"),
            response.hovered() || active,
            0.12,
        );
        let press_t = ui.ctx().animate_bool_with_time(
            response.id.with("press"),
            response.is_pointer_button_down_on(),
            0.08,
        );
        let act_t = ui
            .ctx()
            .animate_bool_with_time(response.id.with("act"), active, 0.12);
        let fill = lerp_color(pal.bg_surface, pal.bg_surface_hover, hov_t.max(press_t));
        let border_col = lerp_color(pal.border, pal.accent, hov_t.max(press_t));
        let text_color = lerp_color(pal.text_primary, pal.accent, act_t.max(press_t));
        let cr = CornerRadius::same(4);
        ui.painter().rect_filled(rect, cr, fill);
        ui.painter()
            .rect_stroke(rect, cr, Stroke::new(1.0, border_col), StrokeKind::Inside);
        let text_pos = rect.center() - galley.size() * 0.5;
        ui.painter().galley(text_pos, galley, text_color);
    }

    response
}

fn draw_compact_chip_button(ui: &mut Ui, pal: &Palette, label: &str, active: bool) -> Response {
    let font_id = FontId::proportional(12.0);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font_id, pal.text_primary);
    let pad = Vec2::new(10.0, 4.0);
    let desired = Vec2::new(
        galley.size().x + pad.x * 2.0,
        (galley.size().y + pad.y * 2.0).max(24.0),
    );
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click());

    if ui.is_rect_visible(rect) {
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let hov_t = ui.ctx().animate_bool_with_time(
            response.id.with("hov"),
            active || response.hovered(),
            0.12,
        );
        let act_t = ui
            .ctx()
            .animate_bool_with_time(response.id.with("act"), active, 0.12);
        let fill = lerp_color(pal.bg_surface, pal.bg_surface_hover, hov_t);
        let border_col = lerp_color(pal.border, pal.accent, hov_t);
        let text_color = lerp_color(pal.text_primary, pal.accent, act_t);
        let cr = CornerRadius::same(4);
        ui.painter().rect_filled(rect, cr, fill);
        ui.painter()
            .rect_stroke(rect, cr, Stroke::new(1.0, border_col), StrokeKind::Inside);
        let text_pos = rect.center() - galley.size() * 0.5;
        ui.painter().galley(text_pos, galley, text_color);
    }

    response
}

fn draw_small_outline_button(ui: &mut Ui, pal: &Palette, label: &str) -> Response {
    let font_id = FontId::monospace(11.5);
    let galley = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font_id, pal.text_primary);
    let pad = Vec2::new(10.0, 4.0);
    let desired = Vec2::new(
        galley.size().x + pad.x * 2.0,
        (galley.size().y + pad.y * 2.0).max(24.0),
    );
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click());

    if ui.is_rect_visible(rect) {
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let hov_t = ui.ctx().animate_bool_with_time(
            response.id.with("hov"),
            response.hovered(),
            0.12,
        );
        let press_t = ui.ctx().animate_bool_with_time(
            response.id.with("press"),
            response.is_pointer_button_down_on(),
            0.08,
        );
        let border_col = lerp_color(pal.border, pal.accent, hov_t.max(press_t));
        let fill = lerp_color(pal.bg_surface, pal.bg_surface_hover, hov_t.max(press_t));
        let text_col = lerp_color(pal.text_primary, pal.accent, press_t);
        let cr = CornerRadius::same(4);
        ui.painter().rect_filled(rect, cr, fill);
        ui.painter()
            .rect_stroke(rect, cr, Stroke::new(1.0, border_col), StrokeKind::Inside);
        let text_pos = rect.center() - galley.size() * 0.5;
        ui.painter().galley(text_pos, galley, text_col);
    }

    response
}

fn draw_char_row(
    ui: &mut Ui,
    pal: &Palette,
    idx: usize,
    width: f32,
    ch: char,
    status_text: &str,
    status_color: Color32,
    selected: bool,
    flash_t: f32,
) -> Response {
    let desired = Vec2::new(width, 30.0);
    let (rect, response) = ui.allocate_exact_size(desired, Sense::click());

    if ui.is_rect_visible(rect) {
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let hov_t = ui.ctx().animate_bool_with_time(
            Id::unique(("zfontvn_row_hov", idx)),
            response.hovered(),
            0.12,
        );
        let sel_t = ui.ctx().animate_bool_with_time(
            Id::unique(("zfontvn_row_sel", idx)),
            selected,
            0.15,
        );
        let cr = CornerRadius::same(4);
        let painter = ui.painter();
        let bg = lerp_color(
            lerp_color(Color32::TRANSPARENT, pal.bg_surface_hover, hov_t),
            lerp_color(pal.bg_surface, pal.accent, flash_t * 0.12),
            sel_t.max(flash_t * 0.5),
        );
        if bg.a() > 0 {
            painter.rect_filled(rect, cr, bg);
        }
        if sel_t > 0.01 {
            painter.rect_stroke(
                rect,
                cr,
                Stroke::new(1.0, scale_alpha(pal.accent, sel_t)),
                StrokeKind::Inside,
            );
        }

        let nudge = emath::lerp(0.0..=3.0, sel_t);
        let ch_color = lerp_color(pal.text_primary, pal.accent, sel_t);
        let st_color = lerp_color(status_color, pal.text_primary, flash_t * 0.5);
        painter.text(
            Pos2::new(rect.left() + 10.0 + nudge, rect.center().y),
            Align2::LEFT_CENTER,
            ch.to_string(),
            FontId::proportional(15.0),
            ch_color,
        );
        painter.text(
            Pos2::new(rect.right() - 10.0, rect.center().y),
            Align2::RIGHT_CENTER,
            status_text,
            FontId::monospace(11.0),
            st_color,
        );
    }

    response
}

fn paint_horizontal_rule(ui: &mut Ui, color: Color32) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
    ui.painter()
        .hline(rect.x_range(), rect.center().y, Stroke::new(1.0, color));
}

fn draw_dot_grid(painter: &Painter, rect: Rect, step: f32, color: Color32) {
    let start_x = (rect.left() / step).ceil() * step;
    let start_y = (rect.top() / step).ceil() * step;
    let mut y = start_y;
    while y < rect.bottom() {
        let mut x = start_x;
        while x < rect.right() {
            painter.circle_filled(Pos2::new(x, y), 1.0, color);
            x += step;
        }
        y += step;
    }
}

fn draw_canvas_hud(
    painter: &Painter,
    pal: &Palette,
    canvas_rect: Rect,
    text: &str,
    active_accent: bool,
    drag_t: f32,
) {
    let font_id = FontId::monospace(12.0);
    let text_col = if active_accent {
        lerp_color(pal.accent, pal.text_primary, drag_t * 0.35)
    } else {
        pal.text_secondary
    };
    let galley = painter.layout_no_wrap(text.to_owned(), font_id, text_col);
    let pad = Vec2::new(12.0, 6.0);
    let box_size = galley.size() + pad * 2.0;
    let box_min = Pos2::new(
        canvas_rect.right() - box_size.x - 14.0,
        canvas_rect.bottom() - box_size.y - 14.0,
    );
    let box_rect = Rect::from_min_size(box_min, box_size);
    let cr = CornerRadius::same(4);
    painter.rect_filled(box_rect, cr, pal.bg_surface);
    painter.rect_stroke(
        box_rect,
        cr,
        Stroke::new(
            emath::lerp(1.0..=1.4, drag_t),
            if active_accent { pal.accent } else { pal.border },
        ),
        StrokeKind::Inside,
    );
    painter.galley(box_rect.min + pad, galley, text_col);
}

fn pick_mark_at(
    pos: Pos2,
    mod_rect: Option<Rect>,
    tone_rect: Option<Rect>,
    has_mod: bool,
    has_tone: bool,
    fallback: ActivePart,
) -> ActivePart {
    let hit_tone = tone_rect.is_some_and(|r| r.expand(12.0).contains(pos));
    let hit_mod = mod_rect.is_some_and(|r| r.expand(12.0).contains(pos));
    match (hit_mod, hit_tone) {
        (false, true) => ActivePart::Tone,
        (true, false) => ActivePart::Modifier,
        (true, true) => {
            let dm = mod_rect.map_or(f32::MAX, |r| r.center().distance(pos));
            let dt = tone_rect.map_or(f32::MAX, |r| r.center().distance(pos));
            if dt <= dm {
                ActivePart::Tone
            } else {
                ActivePart::Modifier
            }
        }
        (false, false) => match (has_mod, has_tone) {
            (true, false) => ActivePart::Modifier,
            (false, true) => ActivePart::Tone,
            _ => fallback,
        },
    }
}

fn font_rect_to_screen(bb: kurbo::Rect, origin_x: f32, baseline_y: f32, scale: f32) -> Rect {
    let x0 = origin_x + (bb.x0 as f32) * scale;
    let x1 = origin_x + (bb.x1 as f32) * scale;
    let y0 = baseline_y - (bb.y1 as f32) * scale;
    let y1 = baseline_y - (bb.y0 as f32) * scale;
    Rect::from_min_max(
        Pos2::new(x0.min(x1), y0.min(y1)),
        Pos2::new(x0.max(x1), y0.max(y1)),
    )
}

fn draw_bezpath_on_canvas(
    painter: &Painter,
    clip_rect: Rect,
    path: &BezPath,
    origin_x: f32,
    baseline_y: f32,
    scale: f32,
    fill_color: Color32,
    stroke: Stroke,
) {
    if path.elements().is_empty() {
        return;
    }

    let mut contours: Vec<Vec<Pos2>> = Vec::new();
    let mut current: Vec<Pos2> = Vec::new();

    let to_pos = |p: Point| -> Pos2 {
        Pos2::new(
            origin_x + (p.x as f32) * scale,
            baseline_y - (p.y as f32) * scale,
        )
    };

    kurbo::flatten(path.iter(), 0.6 / (scale.max(0.05) as f64), |el| match el {
        PathEl::MoveTo(p) => {
            if current.len() >= 2 {
                contours.push(std::mem::take(&mut current));
            } else {
                current.clear();
            }
            current.push(to_pos(p));
        }
        PathEl::LineTo(p) => {
            current.push(to_pos(p));
        }
        PathEl::ClosePath => {
            if current.len() >= 2 {
                contours.push(std::mem::take(&mut current));
            } else {
                current.clear();
            }
        }
        _ => {}
    });
    if current.len() >= 2 {
        contours.push(current);
    }

    if contours.is_empty() {
        return;
    }

    let mut edges: Vec<(Pos2, Pos2)> = Vec::new();
    let mut min_y = f32::MAX;
    let mut max_y = f32::MIN;
    for pts in &contours {
        for i in 0..pts.len() {
            let a = pts[i];
            let b = pts[(i + 1) % pts.len()];
            min_y = min_y.min(a.y);
            max_y = max_y.max(a.y);
            if (a.y - b.y).abs() > 1e-4 {
                edges.push((a, b));
            }
        }
    }

    let y_start = (min_y.floor() as i32).max(clip_rect.top().floor() as i32);
    let y_end = (max_y.ceil() as i32).min(clip_rect.bottom().ceil() as i32);
    let mut crossings: Vec<(f32, i32)> = Vec::new();

    for yi in y_start..=y_end {
        let y = yi as f32 + 0.5;
        crossings.clear();
        for &(a, b) in &edges {
            if a.y <= y && b.y > y {
                let t = (y - a.y) / (b.y - a.y);
                crossings.push((a.x + t * (b.x - a.x), 1));
            } else if b.y <= y && a.y > y {
                let t = (y - b.y) / (a.y - b.y);
                crossings.push((b.x + t * (a.x - b.x), -1));
            }
        }
        if crossings.len() >= 2 {
            crossings.sort_by(|u, v| u.0.partial_cmp(&v.0).unwrap_or(std::cmp::Ordering::Equal));
            let mut winding = 0i32;
            let mut span_start = 0.0f32;
            for &(x, dir) in &crossings {
                if winding == 0 {
                    span_start = x;
                }
                winding += dir;
                if winding == 0 {
                    let x0 = span_start.max(clip_rect.left());
                    let x1 = x.min(clip_rect.right());
                    if x1 > x0 {
                        painter.rect_filled(
                            Rect::from_min_max(
                                Pos2::new(x0, yi as f32),
                                Pos2::new(x1, yi as f32 + 1.6),
                            ),
                            0.0,
                            fill_color,
                        );
                    }
                }
            }
        }
    }

    for pts in contours {
        painter.add(egui::Shape::closed_line(pts, stroke));
    }
}

fn build_system_font_definitions() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();

    #[cfg(target_os = "windows")]
    let ui_candidates = [
        ("sys_segoeui", "C:\\Windows\\Fonts\\segoeui.ttf"),
        ("sys_arial", "C:\\Windows\\Fonts\\arial.ttf"),
        ("sys_tahoma", "C:\\Windows\\Fonts\\tahoma.ttf"),
    ];
    #[cfg(target_os = "macos")]
    let ui_candidates = [
        ("sys_sfns", "/System/Library/Fonts/SFNS.ttf"),
        ("sys_arial", "/System/Library/Fonts/Supplemental/Arial.ttf"),
        ("sys_helv", "/Library/Fonts/Arial.ttf"),
    ];
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let ui_candidates = [
        ("sys_noto", "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf"),
        ("sys_dejavu", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"),
        ("sys_liberation", "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf"),
    ];

    let mut ui_keys: Vec<String> = Vec::new();
    for (key, path) in ui_candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert(key.to_owned(), Arc::new(FontData::from_owned(bytes)));
            ui_keys.push(key.to_owned());
        }
    }
    if let Some(fam) = fonts.families.get_mut(&FontFamily::Proportional) {
        for (i, key) in ui_keys.iter().enumerate() {
            fam.insert(i, key.clone());
        }
    }

    #[cfg(target_os = "windows")]
    let mono_candidates = [
        ("sys_consolas", "C:\\Windows\\Fonts\\consola.ttf"),
        ("sys_lucon", "C:\\Windows\\Fonts\\lucon.ttf"),
    ];
    #[cfg(target_os = "macos")]
    let mono_candidates = [
        ("sys_menlo", "/System/Library/Fonts/Menlo.ttc"),
        ("sys_monaco", "/System/Library/Fonts/Monaco.ttf"),
    ];
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    let mono_candidates = [
        ("sys_dejavumono", "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf"),
        ("sys_libmono", "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf"),
    ];

    let mut mono_keys: Vec<String> = Vec::new();
    for (key, path) in mono_candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert(key.to_owned(), Arc::new(FontData::from_owned(bytes)));
            mono_keys.push(key.to_owned());
        }
    }
    if let Some(fam) = fonts.families.get_mut(&FontFamily::Monospace) {
        for (i, key) in mono_keys.iter().enumerate() {
            fam.insert(i, key.clone());
        }
        for key in &ui_keys {
            fam.push(key.clone());
        }
    }

    fonts
}

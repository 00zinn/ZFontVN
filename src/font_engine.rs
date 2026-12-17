use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::Instant;

use kurbo::{Affine, BezPath, CubicBez, PathEl, Point, Rect, Shape};
use read_fonts::tables::glyf::Glyph as ReadGlyph;
use read_fonts::tables::name::Encoding as NameEncoding;
use read_fonts::types::{GlyphId, NameId, Tag, Version16Dot16};
use read_fonts::{FileRef, FontRef, TableProvider};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::MetadataProvider;
use write_fonts::from_obj::{FromTableRef, ToOwnedTable};
use write_fonts::tables::cmap::Cmap;
use write_fonts::tables::glyf::{
    Anchor, Bbox, Component, ComponentFlags, CompositeGlyph, GlyfLocaBuilder, Glyph as WriteGlyph,
    SimpleGlyph, Transform,
};
use write_fonts::tables::head::Head;
use write_fonts::tables::hhea::Hhea;
use write_fonts::tables::hmtx::{Hmtx, LongMetric};
use write_fonts::tables::loca::LocaFormat;
use write_fonts::tables::maxp::Maxp;
use write_fonts::tables::name::{Name, NameRecord};
use write_fonts::tables::os2::Os2;
use write_fonts::tables::post::Post;
use write_fonts::FontBuilder;

use crate::log::Logger;
use crate::vn_chars::{ModifierKind, ToneKind, VnCharSpec, VN_CHARS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputFormat {
    Ttf,
    Otf,
    Woff,
    Woff2,
    Ttc,
}

impl InputFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ttf => "TTF",
            Self::Otf => "OTF (CFF/CFF2)",
            Self::Woff => "WOFF",
            Self::Woff2 => "WOFF2",
            Self::Ttc => "TTC",
        }
    }
}

#[derive(Clone, Debug)]
pub struct SubFontMeta {
    pub index: u32,
    pub full_name: String,
}

#[derive(Clone)]
pub struct FontContainer {
    pub source_path: PathBuf,
    pub sfnt_bytes: Vec<u8>,
    pub subfonts: Vec<SubFontMeta>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CharStatus {
    Co,
    TuGhep,
    Thieu,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MarkSlot {
    Circumflex,
    Breve,
    Horn,
    CrossbarUpper,
    CrossbarLower,
    Acute,
    Grave,
    Hook,
    Tilde,
    DotBelow,
}

impl MarkSlot {
    pub fn label(self) -> &'static str {
        match self {
            Self::Circumflex => "mu",
            Self::Breve => "trang",
            Self::Horn => "rau",
            Self::CrossbarUpper => "ngang D",
            Self::CrossbarLower => "ngang d",
            Self::Acute => "sac",
            Self::Grave => "huyen",
            Self::Hook => "hoi",
            Self::Tilde => "nga",
            Self::DotBelow => "nang",
        }
    }
}

#[derive(Clone, Debug)]
pub struct MarkAsset {
    pub existing_gid: Option<GlyphId>,
    pub path: BezPath,
    pub bbox: Rect,
    pub is_fallback: bool,
}

#[derive(Clone, Debug)]
pub struct VnCharEntry {
    pub spec: VnCharSpec,
    pub status: CharStatus,
    pub orig_path: BezPath,
    pub base_gid: Option<GlyphId>,
    pub base_path: BezPath,
    pub base_bbox: Option<Rect>,
    pub advance: u16,
    pub lsb: i16,
    pub mod_slot: Option<MarkSlot>,
    pub mod_offset: (i16, i16),
    pub default_mod_offset: (i16, i16),
    pub tone_slot: Option<MarkSlot>,
    pub tone_offset: (i16, i16),
    pub default_tone_offset: (i16, i16),
}

pub struct FontProject {
    pub source_path: PathBuf,
    pub subfont_index: u32,
    pub sfnt_bytes: Vec<u8>,
    pub is_cff: bool,
    pub family_name: String,
    pub full_name: String,
    pub upem: u16,
    pub x_height: f32,
    pub cap_height: f32,
    pub ascender: f32,
    pub descender: f32,
    pub orig_num_glyphs: u16,
    pub entries: Vec<VnCharEntry>,
    pub marks: BTreeMap<MarkSlot, MarkAsset>,
    pub dotless_i_existing: Option<GlyphId>,
    pub dotless_i_synth: Option<BezPath>,
    pub dotless_i_advance: u16,
    pub dotless_i_lsb: i16,
    pub synthesized_count: usize,
    pub fallback_marks_count: usize,
}

#[derive(Clone, Debug)]
pub struct QuickExportSummary {
    pub output_paths: Vec<PathBuf>,
    pub total_created: usize,
    pub total_fallback_marks: usize,
    pub elapsed_ms: u128,
}

struct KurboPen {
    path: BezPath,
    cur: Point,
    start: Point,
    open: bool,
    seg_count: usize,
}

impl KurboPen {
    fn new() -> Self {
        Self {
            path: BezPath::new(),
            cur: Point::ZERO,
            start: Point::ZERO,
            open: false,
            seg_count: 0,
        }
    }

    fn finish(mut self) -> BezPath {
        if self.open {
            if self.seg_count > 0 {
                self.path.close_path();
            }
            self.open = false;
        }
        sanitize_bezpath(&self.path)
    }
}

impl OutlinePen for KurboPen {
    fn move_to(&mut self, x: f32, y: f32) {
        if self.open && self.seg_count > 0 {
            self.path.close_path();
        }
        let pt = Point::new(x as f64, y as f64);
        self.path.move_to(pt);
        self.cur = pt;
        self.start = pt;
        self.open = true;
        self.seg_count = 0;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        if !self.open {
            self.move_to(x, y);
            return;
        }
        let pt = Point::new(x as f64, y as f64);
        if pt.distance(self.cur) > 1e-4 {
            self.path.line_to(pt);
            self.cur = pt;
            self.seg_count += 1;
        }
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        if !self.open {
            self.move_to(x, y);
            return;
        }
        let c = Point::new(cx0 as f64, cy0 as f64);
        let p = Point::new(x as f64, y as f64);
        if p.distance(self.cur) > 1e-4 || c.distance(self.cur) > 1e-4 {
            self.path.quad_to(c, p);
            self.cur = p;
            self.seg_count += 1;
        }
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        if !self.open {
            self.move_to(x, y);
            return;
        }
        let p0 = self.cur;
        let p1 = Point::new(cx0 as f64, cy0 as f64);
        let p2 = Point::new(cx1 as f64, cy1 as f64);
        let p3 = Point::new(x as f64, y as f64);
        let cubic = CubicBez::new(p0, p1, p2, p3);
        for (_, _, q) in cubic.to_quads(0.5) {
            if q.p2.distance(self.cur) > 1e-4 || q.p1.distance(self.cur) > 1e-4 {
                self.path.quad_to(q.p1, q.p2);
                self.cur = q.p2;
                self.seg_count += 1;
            }
        }
    }

    fn close(&mut self) {
        if self.open && self.seg_count > 0 {
            self.path.close_path();
        }
        self.open = false;
        self.seg_count = 0;
        self.cur = self.start;
    }
}

pub fn sanitize_bezpath(input: &BezPath) -> BezPath {
    let mut out = BezPath::new();
    let mut sub: Vec<PathEl> = Vec::new();
    let flush = |sub: &mut Vec<PathEl>, out: &mut BezPath| {
        let draw_ops = sub
            .iter()
            .filter(|el| matches!(el, PathEl::LineTo(_) | PathEl::QuadTo(_, _)))
            .count();
        if draw_ops >= 2 {
            for el in sub.iter() {
                out.push(*el);
            }
            if !matches!(sub.last(), Some(PathEl::ClosePath)) {
                out.close_path();
            }
        }
        sub.clear();
    };

    for el in input.elements() {
        match el {
            PathEl::MoveTo(pt) => {
                if !sub.is_empty() {
                    flush(&mut sub, &mut out);
                }
                sub.push(PathEl::MoveTo(*pt));
            }
            PathEl::LineTo(pt) => {
                if !sub.is_empty() {
                    sub.push(PathEl::LineTo(*pt));
                }
            }
            PathEl::QuadTo(c, pt) => {
                if !sub.is_empty() {
                    sub.push(PathEl::QuadTo(*c, *pt));
                }
            }
            PathEl::CurveTo(c1, c2, pt) => {
                if let Some(start) = last_point_of(&sub) {
                    let cubic = CubicBez::new(start, *c1, *c2, *pt);
                    for (_, _, q) in cubic.to_quads(0.5) {
                        sub.push(PathEl::QuadTo(q.p1, q.p2));
                    }
                }
            }
            PathEl::ClosePath => {
                if !sub.is_empty() {
                    sub.push(PathEl::ClosePath);
                    flush(&mut sub, &mut out);
                }
            }
        }
    }
    if !sub.is_empty() {
        flush(&mut sub, &mut out);
    }
    out
}

fn last_point_of(els: &[PathEl]) -> Option<Point> {
    for el in els.iter().rev() {
        match el {
            PathEl::MoveTo(p) | PathEl::LineTo(p) | PathEl::QuadTo(_, p) | PathEl::CurveTo(_, _, p) => {
                return Some(*p);
            }
            PathEl::ClosePath => {}
        }
    }
    None
}

pub fn path_bbox(path: &BezPath) -> Option<Rect> {
    if path.elements().is_empty() {
        return None;
    }
    let bb = path.bounding_box();
    if bb.width() <= 0.0 && bb.height() <= 0.0 {
        None
    } else {
        Some(bb)
    }
}

pub fn translate_path(path: &BezPath, dx: f64, dy: f64) -> BezPath {
    let mut p = path.clone();
    p.apply_affine(Affine::translate((dx, dy)));
    p
}

fn read_name_string(font: &FontRef<'_>, target_id: NameId) -> Option<String> {
    let name = font.name().ok()?;
    let mut fallback: Option<String> = None;
    for rec in name.name_record() {
        if rec.name_id() == target_id {
            if let Ok(ns) = rec.string(name.string_data()) {
                let s: String = ns.chars().collect();
                let trimmed = s.trim().to_string();
                if !trimmed.is_empty() {
                    if rec.platform_id() == 3 && rec.language_id() == 0x0409 {
                        return Some(trimmed);
                    }
                    if rec.platform_id() == 3 || fallback.is_none() {
                        fallback = Some(trimmed);
                    }
                }
            }
        }
    }
    fallback
}

impl FontContainer {
    pub fn load(path: &Path, logger: &mut Logger) -> Result<Self, String> {
        let t0 = Instant::now();
        logger.info(format!("Doc file font: {}", path.display()));
        let raw = std::fs::read(path)
            .map_err(|e| format!("Khong the doc file '{}': {}", path.display(), e))?;
        if raw.len() < 4 {
            return Err("File qua nho hoac khong phai dinh dang font hop le".to_string());
        }

        let ext = path
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let magic = &raw[0..4];

        let (sfnt_bytes, mut format) = if magic == b"wOFF" || ext == "woff" {
            logger.info(format!(
                "Phat hien dinh dang WOFF ({} bytes), bat dau giai nen ve SFNT...",
                raw.len()
            ));
            let dec = wuff::decompress_woff1(&raw)
                .map_err(|e| format!("Loi giai nen WOFF: {:?}", e))?;
            logger.info(format!(
                "Giai nen WOFF thanh cong: {} bytes -> {} bytes",
                raw.len(),
                dec.len()
            ));
            (dec, InputFormat::Woff)
        } else if magic == b"wOF2" || ext == "woff2" {
            logger.info(format!(
                "Phat hien dinh dang WOFF2 ({} bytes), bat dau giai nen ve SFNT...",
                raw.len()
            ));
            let dec = wuff::decompress_woff2(&raw)
                .map_err(|e| format!("Loi giai nen WOFF2: {:?}", e))?;
            logger.info(format!(
                "Giai nen WOFF2 thanh cong: {} bytes -> {} bytes",
                raw.len(),
                dec.len()
            ));
            (dec, InputFormat::Woff2)
        } else if magic == b"ttcf" || ext == "ttc" {
            (raw, InputFormat::Ttc)
        } else if magic == b"OTTO" {
            (raw, InputFormat::Otf)
        } else {
            (raw, InputFormat::Ttf)
        };

        let file_ref = FileRef::new(&sfnt_bytes)
            .map_err(|e| format!("Khong the phan tich cau truc SFNT/TTC: {}", e))?;

        let mut subfonts = Vec::new();
        match file_ref {
            FileRef::Font(f) => {
                let is_cff = has_cff_table(&f);
                if matches!(format, InputFormat::Ttf) && is_cff {
                    format = InputFormat::Otf;
                }
                let fam = read_name_string(&f, NameId::TYPOGRAPHIC_FAMILY_NAME)
                    .or_else(|| read_name_string(&f, NameId::FAMILY_NAME))
                    .unwrap_or_else(|| "Font".to_string());
                let full = read_name_string(&f, NameId::FULL_NAME).unwrap_or_else(|| fam.clone());
                subfonts.push(SubFontMeta {
                    index: 0,
                    full_name: full,
                });
            }
            FileRef::Collection(col) => {
                format = InputFormat::Ttc;
                for idx in 0..col.len() {
                    let f = col
                        .get(idx)
                        .map_err(|e| format!("Loi doc font thu {} trong TTC: {}", idx, e))?;
                    let fam = read_name_string(&f, NameId::TYPOGRAPHIC_FAMILY_NAME)
                        .or_else(|| read_name_string(&f, NameId::FAMILY_NAME))
                        .unwrap_or_else(|| format!("Font_{}", idx + 1));
                    let full =
                        read_name_string(&f, NameId::FULL_NAME).unwrap_or_else(|| fam.clone());
                    subfonts.push(SubFontMeta {
                        index: idx,
                        full_name: full,
                    });
                }
            }
        }

        logger.info(format!(
            "Dinh dang: {} | So font ben trong: {} | Thoi gian tai: {} ms",
            format.label(),
            subfonts.len(),
            t0.elapsed().as_millis()
        ));

        Ok(Self {
            source_path: path.to_path_buf(),
            sfnt_bytes,
            subfonts,
        })
    }
}

fn has_cff_table(font: &FontRef<'_>) -> bool {
    font.table_directory()
        .table_records()
        .iter()
        .any(|r| r.tag() == Tag::new(b"CFF ") || r.tag() == Tag::new(b"CFF2"))
}

fn extract_glyph_path(font: &FontRef<'_>, gid: GlyphId) -> BezPath {
    let outlines = font.outline_glyphs();
    if let Some(g) = outlines.get(gid) {
        let mut pen = KurboPen::new();
        let settings = DrawSettings::unhinted(Size::unscaled(), LocationRef::default());
        if g.draw(settings, &mut pen).is_ok() {
            return pen.finish();
        }
    }
    BezPath::new()
}

fn estimate_stem_width(font: &FontRef<'_>, upem: f32, cap_height: f32) -> f32 {
    let cmap = font.charmap();
    let mut candidates = Vec::new();
    for ch in ['I', 'l', '|'] {
        if let Some(gid) = cmap.map(ch) {
            let p = extract_glyph_path(font, gid);
            if let Some(bb) = path_bbox(&p) {
                let w = bb.width() as f32;
                if w > upem * 0.02 && w < upem * 0.24 {
                    candidates.push(w);
                }
            }
        }
    }
    if let Some(gid) = cmap.map('H').or_else(|| cmap.map('N')) {
        let p = extract_glyph_path(font, gid);
        if let Some(w) = measure_horizontal_stem(&p, (cap_height * 0.5) as f64) {
            let wf = w as f32;
            if wf > upem * 0.025 && wf < upem * 0.28 {
                candidates.push(wf);
            }
        }
    }
    if candidates.is_empty() {
        (upem * 0.085).clamp(24.0, 220.0)
    } else {
        candidates.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        candidates[0].clamp(upem * 0.035, upem * 0.22)
    }
}

fn measure_horizontal_stem(path: &BezPath, y_probe: f64) -> Option<f64> {
    let mut xs = Vec::new();
    let mut cur = Point::ZERO;
    let mut start = Point::ZERO;
    let mut add_seg = |a: Point, b: Point| {
        if (a.y <= y_probe && b.y > y_probe) || (b.y <= y_probe && a.y > y_probe) {
            let t = (y_probe - a.y) / (b.y - a.y);
            xs.push(a.x + t * (b.x - a.x));
        }
    };
    kurbo::flatten(path.iter(), 1.0, |el| match el {
        PathEl::MoveTo(p) => {
            cur = p;
            start = p;
        }
        PathEl::LineTo(p) => {
            add_seg(cur, p);
            cur = p;
        }
        PathEl::ClosePath => {
            add_seg(cur, start);
            cur = start;
        }
        _ => {}
    });
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    if xs.len() >= 2 {
        let mut best: Option<f64> = None;
        for pair in xs.chunks_exact(2) {
            let span = (pair[1] - pair[0]).abs();
            if span > 4.0 {
                best = Some(best.map_or(span, |b| b.min(span)));
            }
        }
        best
    } else {
        None
    }
}

fn strip_dot_from_i(i_path: &BezPath, x_height: f32) -> Option<BezPath> {
    let mut contours: Vec<BezPath> = Vec::new();
    let mut cur = BezPath::new();
    for el in i_path.elements() {
        match el {
            PathEl::MoveTo(p) => {
                if !cur.elements().is_empty() {
                    contours.push(cur);
                    cur = BezPath::new();
                }
                cur.move_to(*p);
            }
            PathEl::LineTo(p) => cur.line_to(*p),
            PathEl::QuadTo(c, p) => cur.quad_to(*c, *p),
            PathEl::CurveTo(c1, c2, p) => cur.curve_to(*c1, *c2, *p),
            PathEl::ClosePath => {
                cur.close_path();
                contours.push(cur);
                cur = BezPath::new();
            }
        }
    }
    if !cur.elements().is_empty() {
        contours.push(cur);
    }
    if contours.len() < 2 {
        return None;
    }
    let threshold = (x_height * 0.72) as f64;
    let mut out = BezPath::new();
    let mut kept = 0usize;
    for c in &contours {
        if let Some(bb) = path_bbox(c) {
            if bb.min_y() > threshold {
                continue;
            }
        }
        for el in c.elements() {
            out.push(*el);
        }
        kept += 1;
    }
    if kept > 0 && kept < contours.len() {
        Some(sanitize_bezpath(&out))
    } else {
        None
    }
}

fn draw_fallback_mark(slot: MarkSlot, upem: f32, stem: f32, d_upper_w: f32) -> BezPath {
    let s = stem as f64;
    let u = upem as f64;
    let mut p = BezPath::new();
    match slot {
        MarkSlot::Circumflex => {
            let half_w = (s * 2.05).max(u * 0.13);
            let h = (s * 1.55).max(u * 0.115);
            let t_foot = (s * 0.72).max(u * 0.045);
            let t_peak = (s * 0.85).max(u * 0.055);
            let apex_half = (s * 0.36).max(u * 0.022);
            p.move_to((-half_w, 0.0));
            p.line_to((-apex_half, h));
            p.line_to((apex_half, h));
            p.line_to((half_w, 0.0));
            p.line_to((half_w - t_foot, 0.0));
            p.line_to((0.0, (h - t_peak).max(t_foot * 0.4)));
            p.line_to((-half_w + t_foot, 0.0));
            p.close_path();
        }
        MarkSlot::Breve => {
            let half_w = (s * 2.05).max(u * 0.13);
            let h = (s * 1.45).max(u * 0.105);
            let tip_t = (s * 0.58).max(u * 0.038);
            let belly_t = (s * 0.86).max(u * 0.055);
            p.move_to((-half_w, h));
            p.quad_to((-half_w * 0.88, 0.0), (0.0, 0.0));
            p.quad_to((half_w * 0.88, 0.0), (half_w, h));
            p.line_to((half_w - tip_t, h));
            p.quad_to((half_w * 0.56, belly_t), (0.0, belly_t));
            p.quad_to((-half_w * 0.56, belly_t), (-half_w + tip_t, h));
            p.close_path();
        }
        MarkSlot::Horn => {
            let r = (s * 0.52).max(u * 0.032);
            let h = (s * 1.95).max(u * 0.135);
            let w = (s * 1.55).max(u * 0.105);
            p.move_to((0.0, 0.0));
            p.quad_to((w * 0.55, h * 0.12), (w * 0.62, h * 0.68));
            p.quad_to((w * 0.66, h), (w * 0.18, h));
            p.quad_to((-r * 0.35, h * 0.96), (-r * 0.25, h * 0.68));
            p.quad_to((-r * 0.15, h * 0.48), (w * 0.14, h * 0.48));
            p.quad_to((w * 0.22, h * 0.24), (-r * 0.45, r * 0.35));
            p.close_path();
        }
        MarkSlot::CrossbarUpper => {
            let half_w = ((d_upper_w as f64) * 0.30).max(s * 1.35);
            let half_h = (s * 0.40).max(u * 0.026);
            p.move_to((-half_w, -half_h));
            p.line_to((-half_w, half_h));
            p.line_to((half_w, half_h));
            p.line_to((half_w, -half_h));
            p.close_path();
        }
        MarkSlot::CrossbarLower => {
            let half_w = (s * 1.32).max(u * 0.09);
            let half_h = (s * 0.37).max(u * 0.024);
            p.move_to((-half_w, -half_h));
            p.line_to((-half_w, half_h));
            p.line_to((half_w, half_h));
            p.line_to((half_w, -half_h));
            p.close_path();
        }
        MarkSlot::Acute => {
            let h = (s * 1.55).max(u * 0.115);
            let dx = (s * 1.35).max(u * 0.095);
            let t_bot = (s * 0.56).max(u * 0.036);
            let t_top = (s * 0.96).max(u * 0.062);
            p.move_to((-dx * 0.5, 0.0));
            p.line_to((dx * 0.5 - t_top * 0.35, h));
            p.line_to((dx * 0.5 + t_top * 0.65, h));
            p.line_to((-dx * 0.5 + t_bot, 0.0));
            p.close_path();
        }
        MarkSlot::Grave => {
            let h = (s * 1.55).max(u * 0.115);
            let dx = (s * 1.35).max(u * 0.095);
            let t_bot = (s * 0.56).max(u * 0.036);
            let t_top = (s * 0.96).max(u * 0.062);
            p.move_to((dx * 0.5 - t_bot, 0.0));
            p.line_to((-dx * 0.5 - t_top * 0.65, h));
            p.line_to((-dx * 0.5 + t_top * 0.35, h));
            p.line_to((dx * 0.5, 0.0));
            p.close_path();
        }
        MarkSlot::Hook => {
            let h = (s * 1.75).max(u * 0.13);
            let w = (s * 1.45).max(u * 0.105);
            let t = (s * 0.62).max(u * 0.04);
            p.move_to((-w * 0.45, h * 0.68));
            p.quad_to((-w * 0.42, h), (0.05 * w, h));
            p.quad_to((w * 0.58, h), (w * 0.58, h * 0.60));
            p.quad_to((w * 0.58, h * 0.34), (t * 0.45, h * 0.22));
            p.line_to((t * 0.45, 0.0));
            p.line_to((-t * 0.45, 0.0));
            p.line_to((-t * 0.45, h * 0.30));
            p.quad_to((w * 0.58 - t, h * 0.42), (w * 0.58 - t, h * 0.60));
            p.quad_to((w * 0.58 - t, h - t * 0.82), (0.02 * w, h - t * 0.82));
            p.quad_to((-w * 0.45 + t * 0.85, h - t * 0.82), (-w * 0.45 + t * 0.85, h * 0.64));
            p.close_path();
        }
        MarkSlot::Tilde => {
            let half_w = (s * 2.1).max(u * 0.135);
            let h = (s * 1.15).max(u * 0.085);
            let t = (s * 0.68).max(u * 0.044);
            p.move_to((-half_w, t * 0.15));
            p.quad_to((-half_w * 0.52, h + t * 0.35), (0.0, h * 0.58 + t * 0.3));
            p.quad_to((half_w * 0.52, t * 0.25), (half_w - t * 0.55, h));
            p.line_to((half_w, h - t * 0.25));
            p.quad_to((half_w * 0.52, -t * 0.35), (0.0, h * 0.42 - t * 0.1));
            p.quad_to((-half_w * 0.52, h - t * 0.25), (-half_w + t * 0.55, 0.0));
            p.close_path();
        }
        MarkSlot::DotBelow => {
            let r = (s * 0.56).max(u * 0.036);
            let k = r * 0.92;
            p.move_to((0.0, -r));
            p.quad_to((-k, -k), (-r, 0.0));
            p.quad_to((-k, k), (0.0, r));
            p.quad_to((k, k), (r, 0.0));
            p.quad_to((k, -k), (0.0, -r));
            p.close_path();
        }
    }
    sanitize_bezpath(&p)
}

fn find_existing_mark(
    font: &FontRef<'_>,
    is_cff: bool,
    slot: MarkSlot,
    upem: f32,
    cap_height: f32,
    stem: f32,
) -> Option<MarkAsset> {
    let candidates: &[char] = match slot {
        MarkSlot::Circumflex => &['\u{0302}', '\u{02C6}'],
        MarkSlot::Breve => &['\u{0306}', '\u{02D8}'],
        MarkSlot::Horn => &['\u{031B}'],
        MarkSlot::CrossbarUpper | MarkSlot::CrossbarLower => &[],
        MarkSlot::Acute => &['\u{0301}', '\u{00B4}', '\u{02CA}'],
        MarkSlot::Grave => &['\u{0300}', '\u{02CB}'],
        MarkSlot::Hook => &['\u{0309}'],
        MarkSlot::Tilde => &['\u{0303}', '\u{02DC}'],
        MarkSlot::DotBelow => &['\u{0323}'],
    };
    let cmap = font.charmap();
    for &ch in candidates {
        if let Some(gid) = cmap.map(ch) {
            if gid.to_u32() == 0 {
                continue;
            }
            let path = extract_glyph_path(font, gid);
            if let Some(bb) = path_bbox(&path) {
                let w = bb.width() as f32;
                let h = bb.height() as f32;
                if w >= stem * 0.25 && w <= upem * 0.72 && h >= stem * 0.25 && h <= cap_height * 0.62
                {
                    if !is_cff {
                        if let (Ok(glyf), Ok(loca)) = (font.glyf(), font.loca(None)) {
                            if let Ok(Some(ReadGlyph::Composite(_))) = loca.get_glyf(gid, &glyf) {
                                continue;
                            }
                        }
                    }
                    return Some(MarkAsset {
                        existing_gid: Some(gid),
                        path,
                        bbox: bb,
                        is_fallback: false,
                    });
                }
            }
        }
    }
    None
}

impl FontProject {
    pub fn from_container(
        container: &FontContainer,
        subfont_index: u32,
        logger: &mut Logger,
    ) -> Result<Self, String> {
        let t0 = Instant::now();
        let font = FontRef::from_index(&container.sfnt_bytes, subfont_index)
            .map_err(|e| format!("Khong the mo font index {}: {}", subfont_index, e))?;

        let is_cff = has_cff_table(&font);
        let head = font
            .head()
            .map_err(|e| format!("Thieu hoac loi bang head: {}", e))?;
        let maxp = font
            .maxp()
            .map_err(|e| format!("Thieu hoac loi bang maxp: {}", e))?;
        let hhea = font
            .hhea()
            .map_err(|e| format!("Thieu hoac loi bang hhea: {}", e))?;
        let hmtx = font
            .hmtx()
            .map_err(|e| format!("Thieu hoac loi bang hmtx: {}", e))?;

        let upem = head.units_per_em().max(64);
        let upem_f = upem as f32;
        let orig_num_glyphs = maxp.num_glyphs();
        let ascender = hhea.ascender().to_i16() as f32;
        let descender = hhea.descender().to_i16() as f32;

        let cmap = font.charmap();

        let measured_x = ['x', 'o', 'n', 'e']
            .into_iter()
            .filter_map(|c| cmap.map(c))
            .filter_map(|gid| path_bbox(&extract_glyph_path(&font, gid)))
            .map(|b| b.max_y() as f32)
            .find(|&v| v > upem_f * 0.2 && v < upem_f * 0.9);

        let measured_cap = ['H', 'I', 'O', 'A']
            .into_iter()
            .filter_map(|c| cmap.map(c))
            .filter_map(|gid| path_bbox(&extract_glyph_path(&font, gid)))
            .map(|b| b.max_y() as f32)
            .find(|&v| v > upem_f * 0.35 && v < upem_f * 1.1);

        let os2_x = font
            .os2()
            .ok()
            .and_then(|o| o.sx_height())
            .map(|v| v as f32)
            .filter(|&v| v > upem_f * 0.2);
        let os2_cap = font
            .os2()
            .ok()
            .and_then(|o| o.s_cap_height())
            .map(|v| v as f32)
            .filter(|&v| v > upem_f * 0.35);

        let x_height = measured_x.or(os2_x).unwrap_or(upem_f * 0.52);
        let cap_height = measured_cap.or(os2_cap).unwrap_or(upem_f * 0.72);
        let stem_width = estimate_stem_width(&font, upem_f, cap_height);

        let italic_angle_deg = font
            .post()
            .ok()
            .map(|p| p.italic_angle().to_f32())
            .unwrap_or(0.0);
        let italic_tan = (-italic_angle_deg.to_radians()).tan().clamp(-0.45, 0.45);

        let family_name = read_name_string(&font, NameId::TYPOGRAPHIC_FAMILY_NAME)
            .or_else(|| read_name_string(&font, NameId::FAMILY_NAME))
            .unwrap_or_else(|| "Font".to_string());
        let full_name =
            read_name_string(&font, NameId::FULL_NAME).unwrap_or_else(|| family_name.clone());

        let d_upper_w = cmap
            .map('D')
            .and_then(|g| path_bbox(&extract_glyph_path(&font, g)))
            .map(|b| b.width() as f32)
            .unwrap_or(upem_f * 0.55);

        let all_slots = [
            MarkSlot::Circumflex,
            MarkSlot::Breve,
            MarkSlot::Horn,
            MarkSlot::CrossbarUpper,
            MarkSlot::CrossbarLower,
            MarkSlot::Acute,
            MarkSlot::Grave,
            MarkSlot::Hook,
            MarkSlot::Tilde,
            MarkSlot::DotBelow,
        ];

        let mut marks = BTreeMap::new();
        for slot in all_slots {
            if let Some(found) =
                find_existing_mark(&font, is_cff, slot, upem_f, cap_height, stem_width)
            {
                marks.insert(slot, found);
            } else {
                let fb_path = draw_fallback_mark(slot, upem_f, stem_width, d_upper_w);
                let bbox = path_bbox(&fb_path).unwrap_or_else(|| Rect::new(0.0, 0.0, 10.0, 10.0));
                marks.insert(
                    slot,
                    MarkAsset {
                        existing_gid: None,
                        path: fb_path,
                        bbox,
                        is_fallback: true,
                    },
                );
            }
        }

        let mut dotless_i_existing = cmap.map('\u{0131}').filter(|g| g.to_u32() != 0);
        if let Some(dgid) = dotless_i_existing {
            if path_bbox(&extract_glyph_path(&font, dgid)).is_none() {
                dotless_i_existing = None;
            }
        }
        let mut dotless_i_synth = None;
        let mut dotless_i_advance = (upem / 3).max(1);
        let mut dotless_i_lsb = 0i16;
        if let Some(igid) = cmap.map('i').filter(|g| g.to_u32() != 0) {
            dotless_i_advance = hmtx.advance(igid).unwrap_or(upem / 3);
            dotless_i_lsb = hmtx.side_bearing(igid).unwrap_or(0);
            if dotless_i_existing.is_none() {
                let ipath = extract_glyph_path(&font, igid);
                dotless_i_synth = strip_dot_from_i(&ipath, x_height);
            }
        }

        let mut base_cache: HashMap<char, (Option<GlyphId>, BezPath, Option<Rect>, u16, i16)> =
            HashMap::new();
        for base_ch in [
            'A', 'a', 'D', 'd', 'E', 'e', 'I', 'i', 'O', 'o', 'U', 'u', 'Y', 'y',
        ] {
            let gid = cmap.map(base_ch).filter(|g| g.to_u32() != 0);
            let path = gid
                .map(|g| extract_glyph_path(&font, g))
                .unwrap_or_default();
            let bbox = path_bbox(&path);
            let adv = gid.and_then(|g| hmtx.advance(g)).unwrap_or(upem / 2);
            let lsb = gid.and_then(|g| hmtx.side_bearing(g)).unwrap_or(0);
            base_cache.insert(base_ch, (gid, path, bbox, adv, lsb));
        }

        let mut existing_vn = 0usize;
        let mut entries = Vec::with_capacity(VN_CHARS.len());

        for spec in VN_CHARS {
            let orig_gid = cmap.map(spec.ch).filter(|g| g.to_u32() != 0);
            let orig_path = orig_gid
                .map(|g| extract_glyph_path(&font, g))
                .unwrap_or_default();
            let has_orig = orig_gid.is_some() && path_bbox(&orig_path).is_some();
            if has_orig {
                existing_vn += 1;
            }

            let use_dotless_i = spec.base == 'i'
                && matches!(
                    spec.tone,
                    Some(ToneKind::Acute | ToneKind::Grave | ToneKind::Hook | ToneKind::Tilde)
                );

            let (base_gid, base_path, base_bbox, advance, lsb) = if use_dotless_i {
                if let Some(dgid) = dotless_i_existing {
                    let dp = extract_glyph_path(&font, dgid);
                    let dbb = path_bbox(&dp);
                    let adv = hmtx.advance(dgid).unwrap_or(dotless_i_advance);
                    let lsb = hmtx.side_bearing(dgid).unwrap_or(dotless_i_lsb);
                    (Some(dgid), dp, dbb, adv, lsb)
                } else if let Some(ref synth_p) = dotless_i_synth {
                    let dbb = path_bbox(synth_p);
                    (
                        None,
                        synth_p.clone(),
                        dbb,
                        dotless_i_advance,
                        dotless_i_lsb,
                    )
                } else {
                    base_cache.get(&'i').cloned().unwrap_or_default()
                }
            } else {
                base_cache.get(&spec.base).cloned().unwrap_or_default()
            };

            let mod_slot = spec.modifier.map(|m| match m {
                ModifierKind::Circumflex => MarkSlot::Circumflex,
                ModifierKind::Breve => MarkSlot::Breve,
                ModifierKind::Horn => MarkSlot::Horn,
                ModifierKind::Crossbar => {
                    if spec.is_upper {
                        MarkSlot::CrossbarUpper
                    } else {
                        MarkSlot::CrossbarLower
                    }
                }
            });

            let tone_slot = spec.tone.map(|t| match t {
                ToneKind::Acute => MarkSlot::Acute,
                ToneKind::Grave => MarkSlot::Grave,
                ToneKind::Hook => MarkSlot::Hook,
                ToneKind::Tilde => MarkSlot::Tilde,
                ToneKind::DotBelow => MarkSlot::DotBelow,
            });

            let (mod_offset, tone_offset) = compute_mark_offsets(
                &spec,
                base_bbox,
                mod_slot.and_then(|s| marks.get(&s)),
                tone_slot.and_then(|s| marks.get(&s)),
                upem_f,
                x_height,
                cap_height,
                stem_width,
                italic_tan,
            );

            entries.push(VnCharEntry {
                spec,
                status: if has_orig {
                    CharStatus::Co
                } else {
                    CharStatus::Thieu
                },
                orig_path,
                base_gid,
                base_path,
                base_bbox,
                advance,
                lsb,
                mod_slot,
                mod_offset,
                default_mod_offset: mod_offset,
                tone_slot,
                tone_offset,
                default_tone_offset: tone_offset,
            });
        }

        logger.info(format!(
            "Nap font '{}' ({}) | {} glyph | UPEM={} | xHeight={:.0} | capHeight={:.0} | stem={:.0}",
            full_name,
            if is_cff { "OTF/CFF" } else { "TTF/glyf" },
            orig_num_glyphs,
            upem,
            x_height,
            cap_height,
            stem_width
        ));
        logger.info(format!(
            "Kiem tra 134 ky tu tieng Viet: {} da co, {} con thieu ({} ms)",
            existing_vn,
            VN_CHARS.len() - existing_vn,
            t0.elapsed().as_millis()
        ));

        Ok(Self {
            source_path: container.source_path.clone(),
            subfont_index,
            sfnt_bytes: container.sfnt_bytes.clone(),
            is_cff,
            family_name,
            full_name,
            upem,
            x_height,
            cap_height,
            ascender,
            descender,
            orig_num_glyphs,
            entries,
            marks,
            dotless_i_existing,
            dotless_i_synth,
            dotless_i_advance,
            dotless_i_lsb,
            synthesized_count: 0,
            fallback_marks_count: 0,
        })
    }

    pub fn synthesize_entry(&mut self, idx: usize, logger: &mut Logger) -> bool {
        let has_synth_i = self.dotless_i_synth.is_some();
        let Some(entry) = self.entries.get_mut(idx) else {
            return false;
        };
        if entry.status != CharStatus::Thieu {
            return false;
        }
        let has_base = entry.base_gid.is_some() || (entry.spec.base == 'i' && has_synth_i);
        if !has_base || entry.base_bbox.is_none() {
            return false;
        }
        entry.status = CharStatus::TuGhep;
        entry.mod_offset = entry.default_mod_offset;
        entry.tone_offset = entry.default_tone_offset;
        let ch = entry.spec.ch;
        self.synthesized_count = self
            .entries
            .iter()
            .filter(|e| e.status == CharStatus::TuGhep)
            .count();
        logger.info(format!("Dung truoc dau ghep mac dinh cho ky tu '{}'", ch));
        true
    }

    pub fn auto_vietnamize(&mut self, logger: &mut Logger) {
        let t0 = Instant::now();
        let mut created = 0usize;
        let mut skipped_no_base = 0usize;
        let mut used_fallback_slots = std::collections::BTreeSet::new();

        for entry in &mut self.entries {
            if entry.status == CharStatus::Co {
                continue;
            }
            let has_base = entry.base_gid.is_some()
                || (entry.spec.base == 'i' && self.dotless_i_synth.is_some());
            if !has_base || entry.base_bbox.is_none() {
                skipped_no_base += 1;
                continue;
            }
            entry.status = CharStatus::TuGhep;
            entry.mod_offset = entry.default_mod_offset;
            entry.tone_offset = entry.default_tone_offset;
            if let Some(ms) = entry.mod_slot {
                if self.marks.get(&ms).is_some_and(|m| m.is_fallback) {
                    used_fallback_slots.insert(ms);
                }
            }
            if let Some(ts) = entry.tone_slot {
                if self.marks.get(&ts).is_some_and(|m| m.is_fallback) {
                    used_fallback_slots.insert(ts);
                }
            }
            created += 1;
        }

        self.synthesized_count = self
            .entries
            .iter()
            .filter(|e| e.status == CharStatus::TuGhep)
            .count();
        self.fallback_marks_count = used_fallback_slots.len();

        let fb_names: Vec<&str> = used_fallback_slots.iter().map(|s| s.label()).collect();
        if fb_names.is_empty() {
            logger.info(format!(
                "Tu dong Viet hoa: tao moi {} ky tu Composite, dung dau goc cua font ({} ms)",
                created,
                t0.elapsed().as_millis()
            ));
        } else {
            logger.info(format!(
                "Tu dong Viet hoa: tao moi {} ky tu Composite | Ve {} dau vector fallback ({}) ({} ms)",
                created,
                fb_names.len(),
                fb_names.join(", "),
                t0.elapsed().as_millis()
            ));
        }
        if skipped_no_base > 0 {
            logger.warn(format!(
                "Bo qua {} ky tu do font goc thieu chu cai Latin co so",
                skipped_no_base
            ));
        }
    }

    pub fn build_ttf_bytes(&self, logger: Option<&mut Logger>) -> Result<Vec<u8>, String> {
        let t0 = Instant::now();
        let font = FontRef::from_index(&self.sfnt_bytes, self.subfont_index)
            .map_err(|e| format!("Loi doc FontRef khi xuat: {}", e))?;

        let orig_head = font
            .head()
            .map_err(|e| format!("Loi bang head: {}", e))?;
        let orig_hhea = font
            .hhea()
            .map_err(|e| format!("Loi bang hhea: {}", e))?;
        let orig_hmtx = font
            .hmtx()
            .map_err(|e| format!("Loi bang hmtx: {}", e))?;
        let orig_maxp = font
            .maxp()
            .map_err(|e| format!("Loi bang maxp: {}", e))?;

        let mut glyf_builder = GlyfLocaBuilder::new();
        let mut h_metrics: Vec<LongMetric> = Vec::with_capacity(self.orig_num_glyphs as usize + 150);
        let mut all_glyphs_for_stats: Vec<WriteGlyph> =
            Vec::with_capacity(self.orig_num_glyphs as usize + 150);

        let mut global_bbox: Option<Bbox> = None;
        let mut update_global_bbox = |bb: Option<Bbox>| {
            if let Some(b) = bb {
                global_bbox = Some(match global_bbox {
                    Some(cur) => cur.union(b),
                    None => b,
                });
            }
        };

        if !self.is_cff {
            let rglyf = font
                .glyf()
                .map_err(|e| format!("Thieu bang glyf trong TTF: {}", e))?;
            let rloca = font
                .loca(None)
                .map_err(|e| format!("Thieu bang loca trong TTF: {}", e))?;
            for gid_u16 in 0..self.orig_num_glyphs {
                let gid = GlyphId::new(gid_u16 as u32);
                let wg = match rloca.get_glyf(gid, &rglyf) {
                    Ok(Some(rg)) => WriteGlyph::from_table_ref(&rg),
                    _ => WriteGlyph::Empty,
                };
                update_global_bbox(wg.bbox());
                glyf_builder
                    .add_glyph(&wg)
                    .map_err(|e| format!("Loi ghi glyph goc {}: {}", gid_u16, e))?;
                let adv = orig_hmtx.advance(gid).unwrap_or(self.upem / 2);
                let lsb = orig_hmtx.side_bearing(gid).unwrap_or(0);
                h_metrics.push(LongMetric::new(adv, lsb));
                all_glyphs_for_stats.push(wg);
            }
        } else {
            for gid_u16 in 0..self.orig_num_glyphs {
                let gid = GlyphId::new(gid_u16 as u32);
                let path = extract_glyph_path(&font, gid);
                let wg = if path.elements().is_empty() {
                    WriteGlyph::Empty
                } else {
                    match SimpleGlyph::from_bezpath(&path) {
                        Ok(sg) => WriteGlyph::from(sg),
                        Err(_) => WriteGlyph::Empty,
                    }
                };
                update_global_bbox(wg.bbox());
                let adv = orig_hmtx.advance(gid).unwrap_or(self.upem / 2);
                let lsb = wg
                    .bbox()
                    .map(|b| b.x_min)
                    .unwrap_or_else(|| orig_hmtx.side_bearing(gid).unwrap_or(0));
                glyf_builder
                    .add_glyph(&wg)
                    .map_err(|e| format!("Loi chuyen CFF->TTF glyph {}: {}", gid_u16, e))?;
                h_metrics.push(LongMetric::new(adv, lsb));
                all_glyphs_for_stats.push(wg);
            }
        }

        let mut next_gid: u32 = self.orig_num_glyphs as u32;

        let mut dotless_i_gid = self.dotless_i_existing;
        let needs_synth_dotless_i = dotless_i_gid.is_none()
            && self.dotless_i_synth.is_some()
            && self.entries.iter().any(|e| {
                e.status == CharStatus::TuGhep
                    && e.spec.base == 'i'
                    && matches!(
                        e.spec.tone,
                        Some(ToneKind::Acute | ToneKind::Grave | ToneKind::Hook | ToneKind::Tilde)
                    )
            });

        if needs_synth_dotless_i {
            if let Some(ref dp) = self.dotless_i_synth {
                if let Ok(sg) = SimpleGlyph::from_bezpath(dp) {
                    let wg = WriteGlyph::from(sg);
                    if !matches!(wg, WriteGlyph::Empty) {
                        let lsb = wg.bbox().map(|b| b.x_min).unwrap_or(self.dotless_i_lsb);
                        update_global_bbox(wg.bbox());
                        glyf_builder
                            .add_glyph(&wg)
                            .map_err(|e| format!("Loi tao glyph dotlessi: {}", e))?;
                        h_metrics.push(LongMetric::new(self.dotless_i_advance, lsb));
                        all_glyphs_for_stats.push(wg);
                        dotless_i_gid = Some(GlyphId::new(next_gid));
                        next_gid += 1;
                    }
                }
            }
        }

        let mut resolved_mark_gids: BTreeMap<MarkSlot, (GlyphId, Rect)> = BTreeMap::new();
        for (slot, asset) in &self.marks {
            let is_used = self.entries.iter().any(|e| {
                e.status == CharStatus::TuGhep
                    && (e.mod_slot == Some(*slot) || e.tone_slot == Some(*slot))
            });
            if !is_used {
                continue;
            }
            if let Some(egid) = asset.existing_gid {
                resolved_mark_gids.insert(*slot, (egid, asset.bbox));
            } else {
                let sg = SimpleGlyph::from_bezpath(&asset.path)
                    .map_err(|e| format!("Loi tao vector dau {}: {:?}", slot.label(), e))?;
                let wg = WriteGlyph::from(sg);
                let lsb = wg.bbox().map(|b| b.x_min).unwrap_or(0);
                update_global_bbox(wg.bbox());
                glyf_builder
                    .add_glyph(&wg)
                    .map_err(|e| format!("Loi ghi glyph dau {}: {}", slot.label(), e))?;
                h_metrics.push(LongMetric::new(0, lsb));
                all_glyphs_for_stats.push(wg);
                resolved_mark_gids.insert(*slot, (GlyphId::new(next_gid), asset.bbox));
                next_gid += 1;
            }
        }

        let mut cmap_map: BTreeMap<char, GlyphId> = BTreeMap::new();
        for (cp, gid) in font.charmap().mappings() {
            if gid.to_u32() < next_gid && gid.to_u32() > 0 {
                if let Some(ch) = char::from_u32(cp) {
                    cmap_map.insert(ch, gid);
                }
            }
        }
        if let Some(dgid) = dotless_i_gid {
            cmap_map.entry('\u{0131}').or_insert(dgid);
        }

        let mut created_composites = 0usize;
        for entry in &self.entries {
            if entry.status != CharStatus::TuGhep {
                continue;
            }
            let use_dotless = entry.spec.base == 'i'
                && matches!(
                    entry.spec.tone,
                    Some(ToneKind::Acute | ToneKind::Grave | ToneKind::Hook | ToneKind::Tilde)
                );
            let base_gid = if use_dotless {
                dotless_i_gid.or(entry.base_gid)
            } else {
                entry.base_gid
            };
            let (Some(bgid), Some(base_rect)) = (base_gid, entry.base_bbox) else {
                continue;
            };

            let base_comp = Component::new(
                bgid,
                Anchor::Offset { x: 0, y: 0 },
                Transform::default(),
                ComponentFlags {
                    round_xy_to_grid: true,
                    use_my_metrics: true,
                    overlap_compound: true,
                    ..Default::default()
                },
            );
            let mut comp_glyph = CompositeGlyph::new(base_comp, Bbox::from(base_rect));

            if let Some(ms) = entry.mod_slot {
                if let Some(&(mgid, mrect)) = resolved_mark_gids.get(&ms) {
                    let (dx, dy) = entry.mod_offset;
                    let shifted = Rect::new(
                        mrect.x0 + dx as f64,
                        mrect.y0 + dy as f64,
                        mrect.x1 + dx as f64,
                        mrect.y1 + dy as f64,
                    );
                    comp_glyph.add_component(
                        Component::new(
                            mgid,
                            Anchor::Offset { x: dx, y: dy },
                            Transform::default(),
                            ComponentFlags {
                                round_xy_to_grid: true,
                                overlap_compound: true,
                                ..Default::default()
                            },
                        ),
                        Bbox::from(shifted),
                    );
                }
            }

            if let Some(ts) = entry.tone_slot {
                if let Some(&(tgid, trect)) = resolved_mark_gids.get(&ts) {
                    let (dx, dy) = entry.tone_offset;
                    let shifted = Rect::new(
                        trect.x0 + dx as f64,
                        trect.y0 + dy as f64,
                        trect.x1 + dx as f64,
                        trect.y1 + dy as f64,
                    );
                    comp_glyph.add_component(
                        Component::new(
                            tgid,
                            Anchor::Offset { x: dx, y: dy },
                            Transform::default(),
                            ComponentFlags {
                                round_xy_to_grid: true,
                                overlap_compound: true,
                                ..Default::default()
                            },
                        ),
                        Bbox::from(shifted),
                    );
                }
            }

            let wg = WriteGlyph::Composite(comp_glyph);
            update_global_bbox(wg.bbox());
            glyf_builder
                .add_glyph(&wg)
                .map_err(|e| format!("Loi ghi Composite '{}': {}", entry.spec.ch, e))?;
            h_metrics.push(LongMetric::new(entry.advance, entry.lsb));
            all_glyphs_for_stats.push(wg);
            let new_gid = GlyphId::new(next_gid);
            next_gid += 1;
            cmap_map.insert(entry.spec.ch, new_gid);
            created_composites += 1;
        }

        if next_gid > u16::MAX as u32 {
            return Err(format!(
                "Tong so glyph ({}) vuot qua gioi han TrueType 65535",
                next_gid
            ));
        }

        let (glyf_table, loca_table, loca_format) = glyf_builder.build();

        let mut head: Head = orig_head.to_owned_table();
        head.index_to_loc_format = match loca_format {
            LocaFormat::Short => 0,
            LocaFormat::Long => 1,
        };
        if let Some(gb) = global_bbox {
            head.x_min = gb.x_min;
            head.y_min = gb.y_min;
            head.x_max = gb.x_max;
            head.y_max = gb.y_max;
        }

        let max_adv = h_metrics.iter().map(|m| m.advance).max().unwrap_or(self.upem);
        let max_extent = all_glyphs_for_stats
            .iter()
            .zip(h_metrics.iter())
            .filter_map(|(g, m)| g.bbox().map(|b| m.side_bearing.saturating_add(b.x_max - b.x_min)))
            .max()
            .unwrap_or(max_adv as i16);

        let mut hhea: Hhea = orig_hhea.to_owned_table();
        hhea.number_of_h_metrics = h_metrics.len() as u16;
        hhea.advance_width_max = max_adv.into();
        hhea.x_max_extent = max_extent.into();
        if let Some(gb) = global_bbox {
            if gb.y_max > hhea.ascender.to_i16() {
                hhea.ascender = gb.y_max.into();
            }
            if gb.y_min < hhea.descender.to_i16() {
                hhea.descender = gb.y_min.into();
            }
        }

        let hmtx_table = Hmtx::new(h_metrics, Vec::new());
        let maxp_table = build_maxp_v1(&orig_maxp, &all_glyphs_for_stats, self.is_cff);

        let cmap_table = Cmap::from_mappings(cmap_map.iter().map(|(&c, &g)| (c, g)))
            .map_err(|e| format!("Loi tao bang cmap: {}", e))?;

        let (name_table, vn_family) = build_vn_name_table(&font, &self.family_name);

        let mut builder = FontBuilder::new();
        builder
            .add_table(&head)
            .map_err(|e| format!("Loi ghi head: {}", e))?;
        builder
            .add_table(&hhea)
            .map_err(|e| format!("Loi ghi hhea: {}", e))?;
        builder
            .add_table(&maxp_table)
            .map_err(|e| format!("Loi ghi maxp: {}", e))?;
        builder
            .add_table(&hmtx_table)
            .map_err(|e| format!("Loi ghi hmtx: {}", e))?;
        builder
            .add_table(&cmap_table)
            .map_err(|e| format!("Loi ghi cmap: {}", e))?;
        builder
            .add_table(&loca_table)
            .map_err(|e| format!("Loi ghi loca: {}", e))?;
        builder
            .add_table(&glyf_table)
            .map_err(|e| format!("Loi ghi glyf: {}", e))?;
        builder
            .add_table(&name_table)
            .map_err(|e| format!("Loi ghi name: {}", e))?;

        if let Ok(orig_os2) = font.os2() {
            let mut os2: Os2 = orig_os2.to_owned_table();
            os2.ul_unicode_range_1 |= (1 << 0) | (1 << 1) | (1 << 2) | (1 << 29);
            os2.ul_code_page_range_1 = Some(os2.ul_code_page_range_1.unwrap_or(1) | (1 << 8));
            os2.us_last_char_index = os2.us_last_char_index.max(0x1EF9);
            if let Some(gb) = global_bbox {
                if gb.y_max > 0 && (gb.y_max as u16) > os2.us_win_ascent {
                    os2.us_win_ascent = gb.y_max as u16;
                }
                if gb.y_min < 0 && ((-gb.y_min) as u16) > os2.us_win_descent {
                    os2.us_win_descent = (-gb.y_min) as u16;
                }
            }
            builder
                .add_table(&os2)
                .map_err(|e| format!("Loi ghi OS/2: {}", e))?;
        }

        let post_table = if let Ok(orig_post) = font.post() {
            let mut p: Post = orig_post.to_owned_table();
            p.version = Version16Dot16::VERSION_3_0;
            p.num_glyphs = None;
            p.glyph_name_index = None;
            p.string_data = None;
            p
        } else {
            Post {
                version: Version16Dot16::VERSION_3_0,
                ..Default::default()
            }
        };
        builder
            .add_table(&post_table)
            .map_err(|e| format!("Loi ghi post: {}", e))?;

        if !self.is_cff {
            for keep_tag in [
                Tag::new(b"cvt "),
                Tag::new(b"fpgm"),
                Tag::new(b"prep"),
                Tag::new(b"gasp"),
                Tag::new(b"kern"),
                Tag::new(b"GDEF"),
                Tag::new(b"GPOS"),
                Tag::new(b"GSUB"),
            ] {
                if !builder.contains(keep_tag) {
                    if let Some(raw_tbl) = font.data_for_tag(keep_tag) {
                        builder.add_raw(keep_tag, raw_tbl.as_bytes());
                    }
                }
            }
        }

        let out_bytes = builder.build();

        if let Some(log) = logger {
            log.info(format!(
                "Cap nhat bang cmap ({} anh xa Unicode) va bang name (Family: '{}')",
                cmap_map.len(),
                vn_family
            ));
            log.info(format!(
                "Dong goi SFNT TrueType hoan tat: {} glyph ({} Composite moi), dung luong {} bytes ({} ms)",
                next_gid,
                created_composites,
                out_bytes.len(),
                t0.elapsed().as_millis()
            ));
        }

        Ok(out_bytes)
    }

    pub fn default_output_path(&self, total_subfonts: usize) -> PathBuf {
        let parent = self
            .source_path
            .parent()
            .unwrap_or_else(|| Path::new("."));
        let stem = self
            .source_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("font");
        let base_stem = stem.strip_suffix("_VN").unwrap_or(stem);
        if total_subfonts > 1 {
            let safe_sub: String = self
                .full_name
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .collect();
            let trimmed = safe_sub.trim_matches('_');
            if trimmed.is_empty() {
                parent.join(format!("{}_{}_VN.ttf", base_stem, self.subfont_index + 1))
            } else {
                parent.join(format!("{}_{}_VN.ttf", base_stem, trimmed))
            }
        } else {
            parent.join(format!("{}_VN.ttf", base_stem))
        }
    }
}

fn compute_mark_offsets(
    spec: &VnCharSpec,
    base_bbox: Option<Rect>,
    mod_asset: Option<&MarkAsset>,
    tone_asset: Option<&MarkAsset>,
    upem: f32,
    x_height: f32,
    cap_height: f32,
    stem: f32,
    italic_tan: f32,
) -> ((i16, i16), (i16, i16)) {
    let Some(bb) = base_bbox else {
        return ((0, 0), (0, 0));
    };

    let bx_min = bb.x0 as f32;
    let bx_max = bb.x1 as f32;
    let by_min = bb.y0 as f32;
    let by_max = bb.y1 as f32;
    let b_cx = (bx_min + bx_max) * 0.5;
    let b_w = (bx_max - bx_min).max(stem);
    let gap = (upem * 0.045).max(stem * 0.36);

    let mut mod_off = (0i16, 0i16);
    let mut mod_shifted_bbox: Option<Rect> = None;

    if let (Some(mod_kind), Some(ma)) = (spec.modifier, mod_asset) {
        let mx_min = ma.bbox.x0 as f32;
        let mx_max = ma.bbox.x1 as f32;
        let my_min = ma.bbox.y0 as f32;
        let my_max = ma.bbox.y1 as f32;
        let m_cx = (mx_min + mx_max) * 0.5;
        let m_cy = (my_min + my_max) * 0.5;

        let (dx, dy) = match mod_kind {
            ModifierKind::Circumflex | ModifierKind::Breve => {
                let target_y_min = by_max + gap;
                let dy = target_y_min - my_min;
                let slant_x = (target_y_min - by_max * 0.5) * italic_tan;
                let optical_x = match spec.base {
                    'A' | 'a' => b_w * 0.015,
                    'E' => -b_w * 0.02,
                    _ => 0.0,
                };
                let dx = (b_cx + slant_x + optical_x) - m_cx;
                (dx, dy)
            }
            ModifierKind::Horn => {
                let attach_x = if matches!(spec.base, 'U' | 'u') {
                    bx_max - stem * 0.35
                } else {
                    bx_max - b_w * 0.14
                };
                let attach_y = if matches!(spec.base, 'U' | 'u') {
                    by_max - stem * 0.32
                } else {
                    by_max - (by_max - by_min) * 0.14
                };
                let dx = attach_x - mx_min;
                let dy = attach_y - my_min;
                (dx, dy)
            }
            ModifierKind::Crossbar => {
                if spec.is_upper {
                    let target_cx = bx_min + stem * 0.85;
                    let target_cy = by_min + (by_max - by_min) * 0.50;
                    let slant_x = (target_cy - cap_height * 0.5) * italic_tan;
                    ((target_cx + slant_x) - m_cx, target_cy - m_cy)
                } else {
                    let target_cx = bx_max - stem * 0.65;
                    let asc_span = (by_max - x_height).max(stem * 1.5);
                    let target_cy = x_height + asc_span * 0.52;
                    let slant_x = (target_cy - x_height * 0.5) * italic_tan;
                    ((target_cx + slant_x) - m_cx, target_cy - m_cy)
                }
            }
        };

        let rx = dx.round() as i16;
        let ry = dy.round() as i16;
        mod_off = (rx, ry);
        mod_shifted_bbox = Some(Rect::new(
            ma.bbox.x0 + rx as f64,
            ma.bbox.y0 + ry as f64,
            ma.bbox.x1 + rx as f64,
            ma.bbox.y1 + ry as f64,
        ));
    }

    let mut tone_off = (0i16, 0i16);
    if let (Some(tone_kind), Some(ta)) = (spec.tone, tone_asset) {
        let tx_min = ta.bbox.x0 as f32;
        let tx_max = ta.bbox.x1 as f32;
        let ty_min = ta.bbox.y0 as f32;
        let ty_max = ta.bbox.y1 as f32;
        let t_cx = (tx_min + tx_max) * 0.5;

        let (dx, dy) = if tone_kind == ToneKind::DotBelow {
            let target_top = by_min.min(0.0) - gap;
            let dy = target_top - ty_max;
            let slant_x = (target_top - by_max * 0.5) * italic_tan;
            let optical_x = match spec.base {
                'Y' | 'y' => 0.0,
                _ => 0.0,
            };
            ((b_cx + slant_x + optical_x) - t_cx, dy)
        } else if let (Some(mod_kind), Some(mrect)) = (spec.modifier, mod_shifted_bbox) {
            let m_ymin = mrect.y0 as f32;
            let m_ymax = mrect.y1 as f32;
            let m_xmin = mrect.x0 as f32;
            let m_xmax = mrect.x1 as f32;
            let m_cx_shifted = (m_xmin + m_xmax) * 0.5;
            let m_w = (m_xmax - m_xmin).max(stem);
            let m_h = (m_ymax - m_ymin).max(stem * 0.5);

            match mod_kind {
                ModifierKind::Circumflex => match tone_kind {
                    ToneKind::Acute => {
                        let target_cx = m_cx_shifted + m_w * 0.34;
                        let target_ymin = m_ymax - m_h * 0.28 + gap * 0.35;
                        (target_cx - t_cx, target_ymin - ty_min)
                    }
                    ToneKind::Grave => {
                        let target_cx = m_cx_shifted - m_w * 0.34;
                        let target_ymin = m_ymax - m_h * 0.28 + gap * 0.35;
                        (target_cx - t_cx, target_ymin - ty_min)
                    }
                    ToneKind::Hook => {
                        let target_cx = m_cx_shifted + m_w * 0.26;
                        let target_ymin = m_ymax + gap * 0.45;
                        (target_cx - t_cx, target_ymin - ty_min)
                    }
                    ToneKind::Tilde => {
                        let target_ymin = m_ymax + gap * 0.55;
                        let slant_x = (target_ymin - m_ymin) * italic_tan;
                        ((m_cx_shifted + slant_x) - t_cx, target_ymin - ty_min)
                    }
                    ToneKind::DotBelow => (0.0, 0.0),
                },
                ModifierKind::Breve => {
                    let target_ymin = m_ymin + m_h * 0.58 + gap * 0.45;
                    let horiz_shift = match tone_kind {
                        ToneKind::Acute => m_w * 0.08,
                        ToneKind::Grave => -m_w * 0.08,
                        _ => 0.0,
                    };
                    let slant_x = (target_ymin - m_ymin) * italic_tan;
                    (
                        (m_cx_shifted + horiz_shift + slant_x) - t_cx,
                        target_ymin - ty_min,
                    )
                }
                ModifierKind::Horn => {
                    let target_ymin = by_max + gap;
                    let slant_x = (target_ymin - by_max * 0.5) * italic_tan;
                    let avoid_horn = -b_w * 0.04;
                    ((b_cx + slant_x + avoid_horn) - t_cx, target_ymin - ty_min)
                }
                ModifierKind::Crossbar => {
                    let target_ymin = by_max + gap;
                    let slant_x = (target_ymin - by_max * 0.5) * italic_tan;
                    ((b_cx + slant_x) - t_cx, target_ymin - ty_min)
                }
            }
        } else {
            let target_ymin = by_max + gap;
            let slant_x = (target_ymin - by_max * 0.5) * italic_tan;
            let optical_x = match tone_kind {
                ToneKind::Acute => stem * 0.14,
                ToneKind::Grave => -stem * 0.14,
                _ => 0.0,
            };
            ((b_cx + slant_x + optical_x) - t_cx, target_ymin - ty_min)
        };

        tone_off = (dx.round() as i16, dy.round() as i16);
    }

    (mod_off, tone_off)
}

fn build_maxp_v1(
    orig: &read_fonts::tables::maxp::Maxp<'_>,
    glyphs: &[WriteGlyph],
    was_cff: bool,
) -> Maxp {
    let mut max_pts = 0u16;
    let mut max_cnts = 0u16;
    let mut max_comp_pts = 0u16;
    let mut max_comp_cnts = 0u16;
    let mut max_comp_els = 0u16;
    let mut has_composite = false;

    let simple_counts: Vec<(u16, u16)> = glyphs
        .iter()
        .map(|g| match g {
            WriteGlyph::Simple(sg) => {
                let c = sg.contours.len() as u16;
                let pts: usize = sg.contours.iter().map(|ct| ct.len()).sum();
                (pts as u16, c)
            }
            _ => (0, 0),
        })
        .collect();

    for (idx, g) in glyphs.iter().enumerate() {
        match g {
            WriteGlyph::Empty => {}
            WriteGlyph::Simple(_) => {
                let (p, c) = simple_counts[idx];
                max_pts = max_pts.max(p);
                max_cnts = max_cnts.max(c);
            }
            WriteGlyph::Composite(cg) => {
                has_composite = true;
                let comps = cg.components();
                max_comp_els = max_comp_els.max(comps.len() as u16);
                let mut c_pts = 0u16;
                let mut c_cnts = 0u16;
                for comp in comps {
                    let cid = comp.glyph.to_u32() as usize;
                    if let Some(&(p, c)) = simple_counts.get(cid) {
                        c_pts = c_pts.saturating_add(p);
                        c_cnts = c_cnts.saturating_add(c);
                    }
                }
                max_comp_pts = max_comp_pts.max(c_pts);
                max_comp_cnts = max_comp_cnts.max(c_cnts);
            }
        }
    }

    let prev_depth = if was_cff {
        0
    } else {
        orig.max_component_depth().unwrap_or(0)
    };
    let depth = if has_composite {
        prev_depth.max(1)
    } else {
        prev_depth
    };

    Maxp {
        num_glyphs: glyphs.len() as u16,
        max_points: Some(max_pts.max(if was_cff { 0 } else { orig.max_points().unwrap_or(0) })),
        max_contours: Some(
            max_cnts.max(if was_cff {
                0
            } else {
                orig.max_contours().unwrap_or(0)
            }),
        ),
        max_composite_points: Some(max_comp_pts.max(if was_cff {
            0
        } else {
            orig.max_composite_points().unwrap_or(0)
        })),
        max_composite_contours: Some(max_comp_cnts.max(if was_cff {
            0
        } else {
            orig.max_composite_contours().unwrap_or(0)
        })),
        max_zones: Some(if was_cff {
            2
        } else {
            orig.max_zones().unwrap_or(2).max(1)
        }),
        max_twilight_points: Some(if was_cff {
            0
        } else {
            orig.max_twilight_points().unwrap_or(0)
        }),
        max_storage: Some(if was_cff {
            0
        } else {
            orig.max_storage().unwrap_or(0)
        }),
        max_function_defs: Some(if was_cff {
            0
        } else {
            orig.max_function_defs().unwrap_or(0)
        }),
        max_instruction_defs: Some(if was_cff {
            0
        } else {
            orig.max_instruction_defs().unwrap_or(0)
        }),
        max_stack_elements: Some(if was_cff {
            0
        } else {
            orig.max_stack_elements().unwrap_or(0)
        }),
        max_size_of_instructions: Some(if was_cff {
            0
        } else {
            orig.max_size_of_instructions().unwrap_or(0)
        }),
        max_component_elements: Some(max_comp_els.max(if was_cff {
            0
        } else {
            orig.max_component_elements().unwrap_or(0)
        })),
        max_component_depth: Some(depth),
    }
}

fn append_vn_label(val: &str, postscript: bool) -> String {
    let trimmed = val.trim();
    if postscript {
        let cleaned: String = trimmed
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .collect();
        let base = if cleaned.is_empty() {
            "Font".to_string()
        } else {
            cleaned
        };
        if base.ends_with("VN") || base.ends_with("-VN") {
            truncate_ascii(&base, 63)
        } else if let Some(idx) = base.rfind('-') {
            let (left, right) = base.split_at(idx);
            truncate_ascii(&format!("{}VN{}", left, right), 63)
        } else {
            truncate_ascii(&format!("{}VN", base), 63)
        }
    } else if trimmed.ends_with(" VN") || trimmed.ends_with("_VN") || trimmed.contains(" VN ") {
        trimmed.to_string()
    } else {
        format!("{} VN", trimmed)
    }
}

fn truncate_ascii(s: &str, max_len: usize) -> String {
    if s.len() <= max_len {
        s.to_string()
    } else {
        s[..max_len].to_string()
    }
}

fn sanitize_mac_roman(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_ascii() { c } else { '?' })
        .collect()
}

fn build_vn_name_table(font: &FontRef<'_>, fallback_family: &str) -> (Name, String) {
    let vn_family = append_vn_label(fallback_family, false);
    let mut records_map: BTreeMap<(u16, u16, u16, NameId), String> = BTreeMap::new();

    let subfamily = read_name_string(font, NameId::SUBFAMILY_NAME)
        .unwrap_or_else(|| "Regular".to_string());

    if let Ok(orig_name) = font.name() {
        for rec in orig_name.name_record() {
            let pid = rec.platform_id();
            let eid = rec.encoding_id();
            let lid = rec.language_id();
            let nid = rec.name_id();
            let enc = NameEncoding::new(pid, eid);
            if matches!(enc, NameEncoding::Unknown) {
                continue;
            }
            let Ok(ns) = rec.string(orig_name.string_data()) else {
                continue;
            };
            let raw_str: String = ns.chars().collect();
            let updated = match nid {
                NameId::FAMILY_NAME
                | NameId::UNIQUE_ID
                | NameId::TYPOGRAPHIC_FAMILY_NAME
                | NameId::WWS_FAMILY_NAME => append_vn_label(&raw_str, false),
                NameId::FULL_NAME => {
                    if raw_str.contains(&subfamily) && subfamily != "Regular" {
                        let base_part = raw_str.replace(&subfamily, "");
                        format!("{} {}", append_vn_label(base_part.trim(), false), subfamily)
                    } else {
                        append_vn_label(&raw_str, false)
                    }
                }
                NameId::POSTSCRIPT_NAME => append_vn_label(&raw_str, true),
                _ => raw_str,
            };
            let valid_str = if matches!(enc, NameEncoding::MacRoman) {
                sanitize_mac_roman(&updated)
            } else {
                updated
            };
            records_map.insert((pid, eid, lid, nid), valid_str);
        }
    }

    let full_vn = if subfamily.eq_ignore_ascii_case("Regular") {
        vn_family.clone()
    } else {
        format!("{} {}", vn_family, subfamily)
    };
    let ps_vn = append_vn_label(& format!("{}-{}", fallback_family, subfamily), true);

    for (nid, val) in [
        (NameId::FAMILY_NAME, vn_family.clone()),
        (NameId::SUBFAMILY_NAME, subfamily.clone()),
        (NameId::UNIQUE_ID, full_vn.clone()),
        (NameId::FULL_NAME, full_vn.clone()),
        (NameId::VERSION_STRING, "Version 1.000".to_string()),
        (NameId::POSTSCRIPT_NAME, ps_vn),
    ] {
        records_map.entry((3, 1, 0x0409, nid)).or_insert(val);
    }

    let name_records: Vec<NameRecord> = records_map
        .into_iter()
        .map(|((pid, eid, lid, nid), s)| NameRecord::new(pid, eid, lid, nid, s.into()))
        .collect();

    (Name::new(name_records), vn_family)
}

pub fn run_quick_vietnamize(path: &Path) -> Result<QuickExportSummary, String> {
    let t0 = Instant::now();
    let mut logger = Logger::new();
    let container = FontContainer::load(path, &mut logger)?;
    let total_sub = container.subfonts.len();
    if total_sub == 0 {
        return Err("Khong tim thay font nao ben trong file".to_string());
    }

    let mut output_paths = Vec::new();
    let mut total_created = 0usize;
    let mut total_fallback_marks = 0usize;

    for sub in &container.subfonts {
        let mut project = FontProject::from_container(&container, sub.index, &mut logger)?;
        project.auto_vietnamize(&mut logger);
        let bytes = project.build_ttf_bytes(Some(&mut logger))?;
        let out_path = project.default_output_path(total_sub);
        std::fs::write(&out_path, &bytes)
            .map_err(|e| format!("Khong the ghi file '{}': {}", out_path.display(), e))?;
        total_created += project.synthesized_count;
        total_fallback_marks = total_fallback_marks.max(project.fallback_marks_count);
        output_paths.push(out_path);
    }

    Ok(QuickExportSummary {
        output_paths,
        total_created,
        total_fallback_marks,
        elapsed_ms: t0.elapsed().as_millis(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verify_agency_fb_full_134_vn_synthesis() {
        let sample = Path::new("C:\\Windows\\Fonts\\AGENCYB.TTF");
        if !sample.exists() {
            return;
        }
        let mut logger = Logger::new();
        let container = FontContainer::load(sample, &mut logger).expect("load container");
        let mut proj = FontProject::from_container(&container, 0, &mut logger).expect("project");
        let initial_missing = proj
            .entries
            .iter()
            .filter(|e| e.status == CharStatus::Thieu)
            .count();
        assert!(initial_missing > 80);

        proj.auto_vietnamize(&mut logger);
        assert!(proj.synthesized_count == initial_missing);

        let out_bytes = proj.build_ttf_bytes(Some(&mut logger)).expect("build ttf");
        let out_font = FontRef::new(&out_bytes).expect("parse output ttf");
        let cmap = out_font.charmap();

        for spec in VN_CHARS {
            let gid = cmap
                .map(spec.ch)
                .unwrap_or_else(|| panic!("missing cmap for {}", spec.ch));
            assert!(gid.to_u32() > 0);
            let drawn = extract_glyph_path(&out_font, gid);
            assert!(
                path_bbox(&drawn).is_some(),
                "empty outline for {}",
                spec.ch
            );
        }

        let fam = read_name_string(&out_font, NameId::FAMILY_NAME).unwrap_or_default();
        assert!(fam.ends_with("VN"), "family name missing VN: {}", fam);
    }

    #[test]
    fn verify_ttc_collection_loading() {
        let ttc = Path::new("C:\\Windows\\Fonts\\cambria.ttc");
        if !ttc.exists() {
            return;
        }
        let mut logger = Logger::new();
        let container = FontContainer::load(ttc, &mut logger).expect("load ttc");
        assert!(container.subfonts.len() >= 2);
        let mut proj =
            FontProject::from_container(&container, 0, &mut logger).expect("load ttc index 0");
        proj.auto_vietnamize(&mut logger);
        let out_bytes = proj.build_ttf_bytes(None).expect("build ttc subfont");
        assert!(FontRef::new(&out_bytes).is_ok());
    }
}


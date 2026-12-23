//! The look: dark and quiet by default, with the accent color glowing only where it matters
//! (the page you're on, the main button, a check mark going in). Drawing helpers only.
use egui::{epaint::TextShape, Align2, Color32, CornerRadius, FontFamily, FontId, Painter, Pos2, Rect, Shape, Stroke, Vec2};

pub fn hex(s: &str) -> Color32 {
    let s = s.trim_start_matches('#');
    if s.len() != 6 { return Color32::from_rgb(91, 140, 255); }
    let v = u32::from_str_radix(s, 16).unwrap_or(0x5b8cff);
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}
pub fn alpha(c: Color32, a: u8) -> Color32 { Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a) }
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}
fn lum(c: Color32) -> f32 { (0.2126 * c.r() as f32 + 0.7152 * c.g() as f32 + 0.0722 * c.b() as f32) / 255.0 }

/// Colors for one theme. `ink` is the accent.
#[derive(Clone, Copy)]
pub struct Pal {
    pub dark: bool,
    pub paper: Color32, pub rule: Color32, pub margin: Color32,
    pub sheet: Color32, pub sheet_line: Color32, pub hover: Color32,
    pub t1: Color32, pub t2: Color32, pub t3: Color32,
    pub ink: Color32, pub on_ink: Color32, pub red: Color32, pub green: Color32,
    pub cover: Color32, pub cover_t1: Color32, pub cover_t2: Color32, pub cover_t3: Color32, pub tape: Color32, pub mark: Color32,
}

pub fn pal(dark: bool, ink: Option<Color32>) -> Pal {
    if dark {
        // Make sure the accent reads on the dark background.
        let mut ink = ink.unwrap_or(hex("#5b8cff"));
        while lum(ink) < 0.42 { ink = mix(ink, Color32::WHITE, 0.15); }
        Pal { dark, paper: hex("#121418"), rule: hex("#1c2026"), margin: hex("#262b33"), sheet: hex("#191c22"), sheet_line: hex("#262b33"), hover: hex("#1f232a"),
            t1: hex("#e8eaed"), t2: hex("#a3a9b4"), t3: hex("#6e7581"), ink, on_ink: if lum(ink) > 0.6 { hex("#0e1014") } else { Color32::WHITE }, red: hex("#f2706b"), green: hex("#4cc38a"),
            cover: hex("#0e1013"), cover_t1: hex("#e8eaed"), cover_t2: hex("#a3a9b4"), cover_t3: hex("#6e7581"), tape: ink, mark: ink }
    } else {
        let mut ink = ink.unwrap_or(hex("#2f6bff"));
        while lum(ink) > 0.55 { ink = mix(ink, Color32::BLACK, 0.15); }
        Pal { dark, paper: hex("#f5f6f8"), rule: hex("#eceef2"), margin: hex("#e2e5ea"), sheet: Color32::WHITE, sheet_line: hex("#e2e5ea"), hover: hex("#eef0f4"),
            t1: hex("#15171b"), t2: hex("#4f5560"), t3: hex("#8a909a"), ink, on_ink: Color32::WHITE, red: hex("#d63b35"), green: hex("#1f9d62"),
            cover: hex("#eceef2"), cover_t1: hex("#15171b"), cover_t2: hex("#4f5560"), cover_t3: hex("#8a909a"), tape: ink, mark: ink }
    }
}

// ---------- fonts: Segoe UI, the Windows font ----------

/// Page titles and headings (semibold).
pub fn hand(size: f32) -> FontId { FontId::new((size * 0.6).round(), FontFamily::Name("bold".into())) }
/// Medium-size labels.
pub fn hand_m(size: f32) -> FontId { FontId::new((size * 0.64).round(), FontFamily::Proportional) }
/// Small text.
pub fn note(size: f32) -> FontId { FontId::new(size * 0.88, FontFamily::Proportional) }
pub fn note_b(size: f32) -> FontId { FontId::new(size * 0.88, FontFamily::Name("bold".into())) }
pub fn plain(size: f32) -> FontId { FontId::new(size, FontFamily::Proportional) }
pub fn bold(size: f32) -> FontId { FontId::new(size, FontFamily::Name("bold".into())) }
pub fn set_clean(_on: bool) {}
pub fn clean() -> bool { true }

pub fn load_fonts(ctx: &egui::Context) {
    let mut f = egui::FontDefinitions::default();
    let try_load = |paths: &[&str]| paths.iter().find_map(|p| std::fs::read(p).ok());
    let reg = try_load(&["C:\\Windows\\Fonts\\segoeui.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"]);
    let bold = try_load(&["C:\\Windows\\Fonts\\seguisb.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"]);
    let sym = try_load(&["C:\\Windows\\Fonts\\seguisym.ttf"]);
    if let Some(r) = reg { f.font_data.insert("ui".into(), egui::FontData::from_owned(r).into()); f.families.get_mut(&FontFamily::Proportional).unwrap().insert(0, "ui".into()); }
    if let Some(s) = sym { f.font_data.insert("sym".into(), egui::FontData::from_owned(s).into()); f.families.get_mut(&FontFamily::Proportional).unwrap().push("sym".into()); }
    let mut bf = f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    if let Some(b) = bold { f.font_data.insert("uib".into(), egui::FontData::from_owned(b).into()); bf.insert(0, "uib".into()); }
    f.families.insert(FontFamily::Name("bold".into()), bf);
    ctx.set_fonts(f);
}

pub fn seed_of(s: &str) -> u32 { s.bytes().fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619)) }

// ---------- glow ----------

/// A soft halo: a few faint rings of the color. Used sparingly.
pub fn glow_circle(p: &Painter, c: Pos2, r: f32, color: Color32, strength: f32) {
    for (i, a) in [10.0f32, 7.0, 4.5, 2.5].iter().enumerate() {
        let rr = r + 2.5 + i as f32 * 3.0;
        p.circle_filled(c, rr, alpha(color, (a * strength) as u8));
    }
}
pub fn glow_rect(p: &Painter, r: Rect, radius: u8, color: Color32, strength: f32) {
    for (i, a) in [14.0f32, 9.0, 5.0, 2.5].iter().enumerate() {
        let g = 1.5 + i as f32 * 2.5;
        p.rect_filled(r.expand(g), CornerRadius::same(radius.saturating_add(g as u8)), alpha(color, (a * strength) as u8));
    }
}

// ---------- surfaces ----------

pub fn paper(p: &Painter, clip: Rect, _top: f32, _pitch: f32, _margin_x: Option<f32>, c: &Pal) { p.rect_filled(clip, CornerRadius::ZERO, c.paper); }
pub fn cover(p: &Painter, r: Rect, c: &Pal) {
    p.rect_filled(r, CornerRadius::ZERO, c.cover);
    p.vline(r.right() - 0.5, r.y_range(), Stroke::new(1.0, if c.dark { hex("#1b1f25") } else { hex("#e2e5ea") }));
}

/// Old pen marks are now quiet: nothing for squiggles, a thin accent line where it helps.
pub fn squiggle(_p: &Painter, _x: f32, _y: f32, _w: f32, _color: Color32, _width: f32, _seed: u32) {}
pub fn circle_around(_p: &Painter, _r: Rect, _color: Color32, _seed: u32) {}

/// The round check button. `check` from 0 to 1: 0 empty, a little on hover, 1 done (it glows as it fills).
pub fn sketch_box(p: &Painter, center: Pos2, size: f32, _seed: u32, stroke: Color32, check: f32, check_color: Color32) {
    let r = size * 0.5;
    if check >= 0.99 || check > 0.5 {
        let t = ((check - 0.5) * 2.0).clamp(0.0, 1.0);
        glow_circle(p, center, r, check_color, 1.0 - t * 0.4);
        p.circle_filled(center, r, check_color);
        let a = center + Vec2::new(-r * 0.45, r * 0.02);
        let b = center + Vec2::new(-r * 0.1, r * 0.38);
        let c = center + Vec2::new(r * 0.48, -r * 0.36);
        let ck = if lum(check_color) > 0.6 { hex("#0e1014") } else { Color32::WHITE };
        p.line_segment([a, b], Stroke::new(1.8, ck));
        p.line_segment([b, c], Stroke::new(1.8, ck));
    } else {
        if check > 0.0 { glow_circle(p, center, r, stroke, 0.7); }
        p.circle_stroke(center, r - 0.5, Stroke::new(1.6, stroke));
        if check > 0.0 {
            let a = center + Vec2::new(-r * 0.45, r * 0.02);
            let b = center + Vec2::new(-r * 0.1, r * 0.38);
            let c = center + Vec2::new(r * 0.48, -r * 0.36);
            p.line_segment([a, b], Stroke::new(1.6, alpha(stroke, 160)));
            p.line_segment([b, c], Stroke::new(1.6, alpha(stroke, 160)));
        }
    }
}

/// Used to be highlighter; now nothing (class names are colored text instead).
pub fn highlight(_p: &Painter, _r: Rect, _color: Color32) {}

pub fn strike(p: &Painter, x0: f32, x1: f32, y: f32, color: Color32, _seed: u32) { p.line_segment([Pos2::new(x0, y), Pos2::new(x1, y)], Stroke::new(1.4, color)); }

/// A card (the angle is ignored: everything sits straight).
pub fn tilted_card(p: &Painter, r: Rect, _angle: f32, fill: Color32, shadow: bool) {
    if shadow { p.rect_filled(r.translate(Vec2::new(0.0, 3.0)).expand(1.0), CornerRadius::same(13), Color32::from_black_alpha(28)); }
    p.rect_filled(r, CornerRadius::same(12), fill);
}
pub fn tape(_p: &Painter, _at: Pos2, _w: f32, _angle: f32, _color: Color32) {}

pub fn tilted_text(p: &Painter, center: Pos2, offset: Vec2, _angle: f32, text: &str, font: FontId, color: Color32, max_w: f32) -> f32 {
    let mut job = egui::text::LayoutJob::simple(text.to_string(), font, color, max_w);
    job.wrap.max_rows = 2;
    job.wrap.overflow_character = Some('…');
    let g = p.layout_job(job);
    let h = g.size().y;
    p.add(TextShape::new(center + offset, g, color));
    h
}

pub fn one_line(p: &Painter, text: &str, font: FontId, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = egui::text::TextWrapping { max_width: width.max(10.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    p.layout_job(job)
}

pub fn text_at(p: &Painter, pos: Pos2, align: Align2, text: &str, font: FontId, color: Color32) -> Rect { p.text(pos, align, text, font, color) }

/// Card color for the "Coming up" list.
pub fn sticky_color(_seed: u32, dark: bool) -> Color32 { if dark { hex("#191c22") } else { Color32::WHITE } }

/// A class color that reads well as text on this background.
pub fn readable(c: Color32, dark: bool) -> Color32 {
    if dark { let mut x = c; while lum(x) < 0.5 { x = mix(x, Color32::WHITE, 0.15); } x } else { let mut x = c; while lum(x) > 0.5 { x = mix(x, Color32::BLACK, 0.15); } x }
}
#[allow(dead_code)]
fn _unused(_: Shape) {}

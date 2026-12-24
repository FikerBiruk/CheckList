//! Drawing the app: sidebar, pages, rows, details, the add dialog and the undo bar.
//! The page is a sheet of ruled notebook paper; rows sit on its lines.
use crate::model::{self, Vis};
use crate::theme::{self, alpha, bold, hand, hand_m, hex, note, note_b, plain, Pal};
use crate::{canvas, desktop, open_url, update, AddForm, App, Undo, VERSION};
use chrono::{Datelike, Duration as CDur, Local, NaiveDate, Timelike};
use egui::{self, Align2, Color32, CornerRadius, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

/// Distance between the paper's ruled lines. Everything is laid out in whole lines.
pub const P: f32 = 30.0;
const SIDEBAR_W: f32 = 236.0;
const MARGIN: f32 = 12.0;
const LEAVE_MS: u128 = 650;

#[derive(Default)]
pub struct DetailEdit { pub id: String, pub title: String, pub date: String, pub time: String, pub note: String, pub step: String, pub plan: String, pub cal: Option<&'static str> }

pub struct Drag { pub id: String, pub grab: f32, pub y: f32 }

#[derive(Default)]
pub struct SettingsEdit { pub doc_link: String, pub doc_class: String, pub base: String, pub token: String, pub code: String, pub msg: String, pub msg_err: bool, pub show_qr: bool, pub renaming: Option<(String, String)>, pub confirm_off: bool }

pub enum Pill { Ink, Outline, Ghost }

// ---------- small widgets ----------

/// A rounded pen-style button.
pub fn pill(ui: &mut Ui, p: &Pal, text: &str, kind: Pill, icon: Option<fn(&egui::Painter, Pos2, f32, Color32)>) -> Response {
    let font = plain(14.0);
    let g = ui.painter().layout_no_wrap(text.to_string(), font.clone(), p.t1);
    let w = g.size().x + if icon.is_some() { 46.0 } else { 30.0 };
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 34.0), Sense::click());
    let label = text.to_string();
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &label));
    let hov = resp.hovered();
    let (fill, fg, stroke) = match kind {
        Pill::Ink => (if hov { theme::mix(p.ink, Color32::BLACK, 0.12) } else { p.ink }, p.on_ink, Stroke::NONE),
        Pill::Outline => (if hov { p.hover } else { p.sheet }, p.t1, Stroke::new(1.0, p.sheet_line)),
        Pill::Ghost => (if hov { p.hover } else { Color32::TRANSPARENT }, p.t2, Stroke::NONE),
    };
    if matches!(kind, Pill::Ink) { theme::glow_rect(ui.painter(), r, 10, p.ink, if hov { 1.0 } else { 0.6 }); }
    ui.painter().rect(r, CornerRadius::same(10), fill, stroke, egui::StrokeKind::Inside);
    let mut x = r.left() + 15.0;
    if let Some(ic) = icon { ic(ui.painter(), Pos2::new(x + 5.0, r.center().y), 12.0, fg); x += 21.0; }
    ui.painter().text(Pos2::new(x, r.center().y), Align2::LEFT_CENTER, text, font, fg);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A small choice chip.
pub fn chip(ui: &mut Ui, p: &Pal, text: &str, on: bool) -> Response {
    let font = plain(13.0);
    let g = ui.painter().layout_no_wrap(text.to_string(), font.clone(), p.t1);
    let (r, resp) = ui.allocate_exact_size(Vec2::new(g.size().x + 22.0, 28.0), Sense::click());
    let label = text.to_string();
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, on, &label));
    let fill = if on { alpha(p.ink, 40) } else if resp.hovered() { p.hover } else { p.sheet };
    ui.painter().rect(r, CornerRadius::same(8), fill, Stroke::new(1.0, if on { alpha(p.ink, 160) } else { p.sheet_line }), egui::StrokeKind::Inside);
    ui.painter().text(r.center(), Align2::CENTER_CENTER, text, font, if on { p.ink } else { p.t1 });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A round icon-only button with a name for screen readers.
pub fn icon_btn(ui: &mut Ui, p: &Pal, name: &str, icon: fn(&egui::Painter, Pos2, f32, Color32)) -> Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
    let label = name.to_string();
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &label));
    if resp.hovered() { ui.painter().circle_filled(r.center(), 17.0, p.hover); }
    icon(ui.painter(), r.center(), 14.0, p.t2);
    resp.on_hover_text(name).on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn toggle(ui: &mut Ui, p: &Pal, on: &mut bool, label: &str) -> Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(44.0, 24.0), Sense::click());
    let l = label.to_string(); let cur = *on;
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, cur, &l));
    if resp.clicked() { *on = !*on; }
    ui.painter().rect(r, CornerRadius::same(12), if *on { p.ink } else { p.sheet }, Stroke::new(1.4, if *on { p.ink } else { p.t3 }), egui::StrokeKind::Inside);
    let x = if *on { r.right() - 12.0 } else { r.left() + 12.0 };
    ui.painter().circle_filled(Pos2::new(x, r.center().y), 7.5, if *on { p.on_ink } else { p.t3 });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

// ---------- icons (drawn, so they match the pen look) ----------

pub fn ic_blank(_pt: &egui::Painter, _c: Pos2, _s: f32, _col: Color32) {}
pub fn ic_plus(pt: &egui::Painter, c: Pos2, s: f32, col: Color32) { let h = s / 2.0; pt.line_segment([c - Vec2::new(h, 0.0), c + Vec2::new(h, 0.0)], Stroke::new(2.2, col)); pt.line_segment([c - Vec2::new(0.0, h), c + Vec2::new(0.0, h)], Stroke::new(2.2, col)); }
pub fn ic_close(pt: &egui::Painter, c: Pos2, s: f32, col: Color32) { let h = s * 0.36; pt.line_segment([c - Vec2::splat(h), c + Vec2::splat(h)], Stroke::new(2.0, col)); pt.line_segment([c + Vec2::new(-h, h), c + Vec2::new(h, -h)], Stroke::new(2.0, col)); }
pub fn ic_refresh(pt: &egui::Painter, c: Pos2, s: f32, col: Color32) {
    let r = s * 0.42;
    let pts: Vec<Pos2> = (0..=20).map(|i| { let a = -0.6 + i as f32 / 20.0 * 5.0; c + Vec2::new(a.cos() * r, a.sin() * r) }).collect();
    let end = *pts.last().unwrap();
    pt.add(egui::Shape::line(pts, Stroke::new(1.9, col)));
    pt.line_segment([end, end + Vec2::new(4.5, -0.5)], Stroke::new(1.9, col)); pt.line_segment([end, end + Vec2::new(0.8, -4.5)], Stroke::new(1.9, col));
}
pub fn ic_clock(pt: &egui::Painter, c: Pos2, s: f32, col: Color32) { pt.circle_stroke(c, s * 0.45, Stroke::new(1.8, col)); pt.line_segment([c, c + Vec2::new(0.0, -s * 0.28)], Stroke::new(1.8, col)); pt.line_segment([c, c + Vec2::new(s * 0.2, s * 0.12)], Stroke::new(1.8, col)); }
pub fn ic_spark(pt: &egui::Painter, c: Pos2, s: f32, col: Color32) {
    let k = s * 0.5; let n = s * 0.14;
    let pts = vec![c + Vec2::new(0.0, -k), c + Vec2::new(n, -n), c + Vec2::new(k, 0.0), c + Vec2::new(n, n), c + Vec2::new(0.0, k), c + Vec2::new(-n, n), c + Vec2::new(-k, 0.0), c + Vec2::new(-n, -n)];
    pt.add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
}
pub fn ic_search(pt: &egui::Painter, c: Pos2, s: f32, col: Color32) { pt.circle_stroke(c - Vec2::splat(s * 0.08), s * 0.32, Stroke::new(1.8, col)); pt.line_segment([c + Vec2::splat(s * 0.16), c + Vec2::splat(s * 0.45)], Stroke::new(2.0, col)); }
pub fn ic_open(pt: &egui::Painter, c: Pos2, s: f32, col: Color32) {
    let h = s * 0.4;
    pt.rect_stroke(Rect::from_center_size(c + Vec2::new(-1.0, 1.0), Vec2::splat(h * 1.7)), CornerRadius::same(2), Stroke::new(1.6, col), egui::StrokeKind::Middle);
    pt.line_segment([c + Vec2::new(-1.0, 1.0), c + Vec2::new(h + 1.0, -h - 1.0)], Stroke::new(1.8, col));
    pt.line_segment([c + Vec2::new(h + 1.0, -h - 1.0), c + Vec2::new(h - 4.0, -h - 1.0)], Stroke::new(1.8, col));
    pt.line_segment([c + Vec2::new(h + 1.0, -h - 1.0), c + Vec2::new(h + 1.0, -h + 4.0)], Stroke::new(1.8, col));
}

fn text_w(ui: &Ui, s: &str, f: egui::FontId) -> f32 { ui.painter().layout_no_wrap(s.to_string(), f, Color32::WHITE).size().x }

/// Where a line's text sits: a little above the ruled line at `y`.
fn on_line(y: f32) -> f32 { y - 7.0 }

pub enum RowAct { None, Check, Open, DragStart(f32) }

impl App {
    pub fn draw(&mut self, root: &mut Ui) {
        let ctx = &root.ctx().clone();
        if !self.fonts_ready { theme::load_fonts(ctx); self.fonts_ready = true; ctx.request_repaint(); return; }
        self.work(ctx);
                let dark = match self.st.ui_str("look").as_str() { "light" => false, "system" => ctx.system_theme().map_or(true, |t| t == egui::Theme::Dark), _ => true };
        let acc = self.st.ui_str("accent");
        let p = theme::pal(dark, if acc.starts_with('#') { Some(hex(&acc)) } else { None });
        let key = format!("{dark}{acc}");
        if key != self.style_key {
            // Set only when it changes: setting styles every frame makes egui redraw nonstop.
            self.style_key = key;
            let mut vis = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
            vis.panel_fill = p.paper; vis.window_fill = p.sheet; vis.extreme_bg_color = p.sheet; vis.selection.bg_fill = alpha(p.ink, 90); vis.selection.stroke = Stroke::new(1.0, p.ink); vis.hyperlink_color = p.ink;
            vis.window_stroke = Stroke::new(1.0, p.sheet_line); vis.window_corner_radius = CornerRadius::same(12);
            for w in [&mut vis.widgets.inactive, &mut vis.widgets.hovered, &mut vis.widgets.active, &mut vis.widgets.open, &mut vis.widgets.noninteractive] { w.corner_radius = CornerRadius::same(8); }
            vis.widgets.inactive.bg_stroke = Stroke::new(1.0, p.sheet_line); vis.widgets.inactive.weak_bg_fill = p.sheet; vis.widgets.inactive.bg_fill = p.sheet; vis.extreme_bg_color = if dark { hex("#0f1115") } else { Color32::WHITE };
            vis.widgets.hovered.bg_fill = p.hover; vis.widgets.active.weak_bg_fill = p.hover; vis.widgets.open.weak_bg_fill = p.hover; vis.faint_bg_color = p.hover;
            vis.widgets.hovered.weak_bg_fill = p.hover; vis.widgets.hovered.bg_stroke = Stroke::new(1.0, p.t3);
            vis.text_cursor.stroke = Stroke::new(2.0, p.ink);
            vis.override_text_color = Some(p.t1);
            ctx.set_visuals(vis);
            ctx.global_style_mut(|s| { s.spacing.item_spacing = Vec2::new(8.0, 6.0); s.spacing.button_padding = Vec2::new(12.0, 6.0); s.spacing.interact_size.y = 30.0; for (k, sz) in [(egui::TextStyle::Body, 14.5), (egui::TextStyle::Button, 14.5), (egui::TextStyle::Small, 12.5)] { s.text_styles.insert(k, plain(sz)); } });
        }
        if std::env::var_os("CHECKLIST_DEBUG_REPAINT").is_some() { eprintln!("frame {:?}", ctx.repaint_causes()); }
        self.leaving.retain(|l| l.1.elapsed().as_millis() < LEAVE_MS);
        if !self.leaving.is_empty() { ctx.request_repaint(); }
        if !self.has_token { self.has_token = canvas::token().is_some(); }
        if !self.has_token { self.setup(root, &p); return; }

        if self.pad.popped { self.popped_note(root, &p); self.snack_bar(ctx, &p); return; }
        if self.add.is_none() && ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::N)) { self.open_add(); }
        if ctx.input(|i| (i.modifiers.command && i.key_pressed(egui::Key::R)) || i.key_pressed(egui::Key::F5)) { self.refresh(ctx); }
        self.sidebar(root, &p);
        if self.checky_open { self.checky_panel(root, &p); }
        if self.details.is_some() { self.details_panel(root, &p); }
        if self.timer_open { self.focus_view(root, &p); self.add_dialog(ctx, &p); self.snack_bar(ctx, &p); return; }
        let view = self.view();
        egui::CentralPanel::default().frame(egui::Frame::default().fill(p.paper)).show_inside(root, |ui| {
            let full = ui.max_rect();
            let margin_x = full.left() + MARGIN;
            egui::ScrollArea::vertical().id_salt(("page", view.clone())).auto_shrink([false, false]).show(ui, |ui| {
                let top = ui.min_rect().top();
                let clip = ui.clip_rect();
                theme::paper(ui.painter(), clip, top, P, Some(margin_x), &p);
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                let inner = Rect::from_min_max(Pos2::new(margin_x + 26.0, top), Pos2::new(full.right() - 28.0, top + 1e6));
                let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)));
                cui.spacing_mut().item_spacing = Vec2::ZERO;
                self.page(&mut cui, &p, &view);
                let used = cui.min_rect().height();
                ui.allocate_space(Vec2::new(full.width() - 20.0, (used / P).ceil() * P + 3.0 * P));
            });
        });
        self.add_dialog(ctx, &p);
        self.snack_bar(ctx, &p);
        if self.set.show_qr { self.qr_dialog(ctx, &p); }
        if self.st.s.contains_key("timer") { self.timer_tag(ctx, &p); }
    }

    // ---------- sidebar: the notebook's cover ----------
    fn sidebar(&mut self, root: &mut Ui, p: &Pal) {
        let view = self.view();
        egui::Panel::left("nav").exact_size(SIDEBAR_W).resizable(false).frame(egui::Frame::default().fill(p.cover).inner_margin(egui::Margin { left: 14, right: 14, top: 18, bottom: 14 })).show_inside(root, |ui| {
            theme::cover(ui.painter(), ui.max_rect().expand2(Vec2::new(14.0, 18.0)), p);
            // Name and logo
            let (lr, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 52.0), Sense::hover());
            let lc = Pos2::new(lr.left() + 18.0, lr.top() + 20.0);
            theme::glow_rect(ui.painter(), Rect::from_center_size(lc, Vec2::splat(26.0)), 8, p.ink, 0.6);
            ui.painter().rect_filled(Rect::from_center_size(lc, Vec2::splat(26.0)), CornerRadius::same(8), p.ink);
            ui.painter().line_segment([lc + Vec2::new(-6.0, 0.5), lc + Vec2::new(-1.5, 5.0)], Stroke::new(2.2, p.on_ink));
            ui.painter().line_segment([lc + Vec2::new(-1.5, 5.0), lc + Vec2::new(6.5, -5.0)], Stroke::new(2.2, p.on_ink));
            ui.painter().text(Pos2::new(lr.left() + 40.0, lc.y), Align2::LEFT_CENTER, "CheckList", bold(17.0), p.cover_t1);
            let who = self.st.s.get("cache").and_then(|c| c.get("me")).and_then(|v| v.as_str()).map(|n| n.split_whitespace().next().unwrap_or(n).to_string()).unwrap_or_default();
            if !who.is_empty() { ui.painter().text(Pos2::new(lr.left() + 40.0, lc.y + 18.0), Align2::LEFT_CENTER, format!("Hi, {who}"), plain(12.5), p.cover_t3); }
            ui.add_space(10.0);
            let counts = |k: Option<&str>| self.vis.iter().filter(|v| k.map_or(true, |k| v.k == k)).count();
            let anns_new = self.unread_anns();
            let grades_new = self.unseen_grades().len();
            let docs = self.st.obj("schedules").map_or(false, |m| !m.is_empty()) || !self.need_date().is_empty();
            let mut nav: Vec<(String, String, Option<usize>)> = vec![("today".into(), "Today".into(), None), ("plan".into(), "Plan".into(), None), ("notes".into(), "Notes".into(), None)];
            nav.push(("upcoming".into(), "Assignments".into(), Some(counts(Some("hw")))));
            nav.push(("tests".into(), "Tests".into(), Some(counts(Some("test")))));
            nav.push(("all".into(), "Everything".into(), None));
            nav.push(("ann".into(), "Announcements".into(), Some(anns_new)));
            nav.push(("grades".into(), "Grades".into(), Some(grades_new)));
            if docs { nav.push(("docs".into(), "From teachers".into(), None)); }
            let mut go_to = None;
            egui::ScrollArea::vertical().id_salt("navscroll").auto_shrink([false, false]).max_height(ui.available_height() - 44.0).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (i, (v, label, n)) in nav.iter().enumerate() {
                    if i == 3 { ui.add_space(8.0); }
                    if nav_item(ui, p, label, *n, view == *v, None) { go_to = Some(v.clone()); }
                }
                if !self.classes.is_empty() {
                    ui.add_space(12.0);
                    ui.add_space(4.0); ui.label(egui::RichText::new("Classes").font(plain(12.0)).color(p.cover_t3));
                    ui.add_space(2.0);
                    for (id, name) in self.classes.clone() { let v = format!("class:{id}"); if nav_item(ui, p, &name, None, view == v, Some(self.ccolor(&id))) { go_to = Some(v); } }
                }
            });
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(egui::RichText::new(format!("v{VERSION}")).font(note(11.5)).color(p.cover_t3));
                if nav_item(ui, p, "Settings", None, view == "settings", None) { go_to = Some("settings".into()); }
            });
            if let Some(v) = go_to { self.go(&v); self.drag = None; }
        });
    }

    // ---------- the page ----------
    fn page(&mut self, ui: &mut Ui, p: &Pal, view: &str) {
        match view {
            "today" => self.today_page(ui, p),
            "settings" => self.settings_page(ui, p),
            "plan" => self.plan_page(ui, p),
            "ann" => self.ann_page(ui, p),
            "grades" => self.grades_page(ui, p),
            "notes" => self.notes_page(ui, p),
            "docs" => self.docs_page(ui, p),
            _ => self.list_page(ui, p, view),
        }
    }

    /// The big handwritten title with a pen squiggle under it, a line of notes, and the page's buttons.
    /// Takes four ruled lines.
    pub fn header(&mut self, ui: &mut Ui, p: &Pal, title: &str, sub: &str, tools: bool) {
        let ctx = ui.ctx().clone();
        let w = ui.available_width();
        let (r, _) = ui.allocate_exact_size(Vec2::new(w, 104.0), Sense::hover());
        let pt = ui.painter();
        let tf = bold(28.0);
        let narrow = w < 820.0;
        let tr = theme::one_line(pt, title, tf, p.t1, w - if tools { if narrow { 200.0 } else { 470.0 } } else { 10.0 });
        pt.galley(Pos2::new(r.left(), r.top() + 30.0), tr, p.t1);
        if !sub.is_empty() { pt.galley(Pos2::new(r.left(), r.top() + 72.0), theme::one_line(pt, sub, plain(13.5), p.t2, w - 10.0), p.t2); }
        if tools {
            let br = Rect::from_min_max(Pos2::new(r.right() - 470.0, r.top() + 30.0), Pos2::new(r.right(), r.top() + 68.0));
            let mut bui = ui.new_child(egui::UiBuilder::new().max_rect(br).layout(egui::Layout::right_to_left(egui::Align::Center)));
            bui.spacing_mut().item_spacing.x = 10.0;
            if pill(&mut bui, p, "New", Pill::Ink, Some(ic_plus)).clicked() { self.open_add(); }
            if narrow {
                if icon_btn(&mut bui, p, "Focus", ic_clock).clicked() { self.timer_open = true; }
                if icon_btn(&mut bui, p, "Ask Checky", ic_spark).clicked() { self.checky_open = !self.checky_open; }
            } else {
                if pill(&mut bui, p, "Focus", Pill::Outline, Some(ic_clock)).clicked() { self.timer_open = true; }
                if pill(&mut bui, p, "Ask Checky", Pill::Outline, Some(ic_spark)).clicked() { self.checky_open = !self.checky_open; }
            }
            let busy = self.busy;
            let rb = icon_btn(&mut bui, p, if busy { "Refreshing" } else { "Refresh" }, if busy { ic_blank } else { ic_refresh });
            if busy {
                // spin while Canvas is being read
                let t = bui.input(|i| i.time) as f32 * 6.0;
                let c = rb.rect.center();
                let pts: Vec<Pos2> = (0..=16).map(|i| { let a = t + i as f32 / 16.0 * 4.4; c + Vec2::new(a.cos() * 6.0, a.sin() * 6.0) }).collect();
                bui.painter().add(egui::Shape::line(pts, Stroke::new(1.9, p.ink)));
                self.waker.wake_in(40);
            }
            if rb.clicked() && !busy { self.refresh(&ctx); }
        }
    }

    pub fn open_add(&mut self) {
        let view = self.view();
        let t = Local::now().date_naive() + CDur::days(1);
        let course = view.strip_prefix("class:").unwrap_or("").to_string();
        self.add = Some(AddForm { title: String::new(), course, date: t.format("%Y-%m-%d").to_string(), time: String::new(), test: view == "tests", err: String::new(), focused: false });
    }

    /// Messages that sit at the top of a page: errors and a ready update.
    fn banners(&mut self, ui: &mut Ui, p: &Pal) {
        if !self.err.is_empty() {
            let e = self.err.clone();
            sticky_line(ui, p, &format!("Couldn't refresh. {e}"), p.red);
        }
        if let Some(v) = self.updated.clone() {
            let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), P), Sense::hover());
            ui.painter().text(Pos2::new(r.left(), on_line(r.bottom())), Align2::LEFT_BOTTOM, format!("CheckList {v} is ready."), note_b(15.0), p.ink);
            let br = Rect::from_min_size(Pos2::new(r.left() + 230.0, r.top() - 2.0), Vec2::new(320.0, 32.0));
            let mut b = ui.new_child(egui::UiBuilder::new().max_rect(br).layout(egui::Layout::left_to_right(egui::Align::Center)));
            if chip(&mut b, p, "Restart now", true).clicked() { update::restart(); }
            b.add_space(6.0);
            if chip(&mut b, p, "Later", false).clicked() { self.updated = None; }
        }
    }

    // ---------- Today ----------
    fn today_page(&mut self, ui: &mut Ui, p: &Pal) {
        let ctx = ui.ctx().clone();
        let today = Local::now().format("%Y-%m-%d").to_string();
        let planned_today = |s: &crate::state::Store, id: &str| s.obj("plan").and_then(|m| m.get(id)).and_then(|v| v.as_str()) == Some(today.as_str());
        let vis = self.with_leaving(&self.vis.clone());
        let is_today = |v: &Vis| model::day_diff(v.d) == 0 || planned_today(&self.st, &v.it.id);
        let over: Vec<Vis> = self.ordered(vis.iter().filter(|v| v.over).cloned().collect());
        let now: Vec<Vis> = self.ordered(vis.iter().filter(|v| !v.over && is_today(v)).cloned().collect());
        let tmr: Vec<Vis> = self.ordered(vis.iter().filter(|v| !v.over && !is_today(v) && model::day_diff(v.d) == 1).cloned().collect());
        let done = self.st.obj("log").and_then(|l| l.get(&today)).and_then(|v| v.as_i64()).unwrap_or(0);
        let left = (over.len() + now.len()) as i64;
        // The line under the date says what matters most.
        let mut bits = vec![];
        if done + left == 0 { bits.push("Nothing due today".to_string()); } else if left == 0 { bits.push(format!("All {done} done for today")); } else { bits.push(format!("{done} of {} done today", done + left)); }
        if !over.is_empty() { bits.push(format!("{} to catch up", over.len())); }
        if !tmr.is_empty() { bits.push(format!("{} for tomorrow", tmr.len())); }
        if let Some(t) = tmr.iter().find(|v| v.k == "test") { bits.push(format!("{} in {} tomorrow!", t.it.title, self.cname(&t.it.course))); }
        let title = Local::now().format("%A, %b %-d").to_string();
        self.header(ui, p, &title, &bits.join("  ·  "), true);
        self.banners(ui, p);
        let w = ui.available_width();
        let side = w >= 760.0;
        let list_w = if side { (w - 320.0).min(820.0) } else { w };
        let top = ui.cursor().top();
        let mut lui = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(Pos2::new(ui.cursor().left(), top), Vec2::new(list_w, 1e6))).layout(egui::Layout::top_down(egui::Align::Min)));
        lui.spacing_mut().item_spacing = Vec2::ZERO;
        let mut any = false;
        let groups: [(&str, String, &Vec<Vis>, bool); 3] = [("over", "Catch up".into(), &over, true), ("now", "Today".into(), &now, false), ("tmr", format!("Tomorrow  ({})", (Local::now() + CDur::days(1)).format("%A")), &tmr, false)];
        for (key, head, items, red) in groups {
            if items.is_empty() { continue; }
            any = true;
            let hr = self.section(&mut lui, p, &head, items.len(), red);
            if key == "over" && items.len() > 1 {
                let br = Rect::from_min_max(Pos2::new(hr.right() - 320.0, hr.bottom() - 26.0), Pos2::new(hr.right(), hr.bottom() + 2.0));
                let mut b = lui.new_child(egui::UiBuilder::new().max_rect(br).layout(egui::Layout::right_to_left(egui::Align::Center)));
                let cid = egui::Id::new("catchall");
                let confirm: bool = b.data(|d| d.get_temp(cid)).unwrap_or(false);
                if confirm {
                    if chip(&mut b, p, "Cancel", false).clicked() { b.data_mut(|d| d.insert_temp(cid, false)); }
                    if chip(&mut b, p, &format!("Check off all {}", items.len()), true).clicked() {
                        let ids: Vec<String> = items.iter().map(|v| v.it.id.clone()).collect();
                        for id in &ids { self.st.set_done(id, true); self.canvas_mark(id, true, &ctx); }
                        self.commit(&ctx);
                        self.snack(format!("Checked off {}", ids.len()), Some(Undo::DoneMany(ids)), &ctx);
                        b.data_mut(|d| d.insert_temp(cid, false));
                    }
                } else if chip(&mut b, p, "Check off all", false).on_hover_text("Already did these? Clear them in one go").clicked() { b.data_mut(|d| d.insert_temp(cid, true)); }
            }
            self.rows(&mut lui, p, items, true, Some(key));
        }
        if !any {
            let (msg, sub) = if done > 0 { ("You cleared today!", "Take a break, you earned it.") } else { ("Nothing due today or tomorrow", "Plan something on the Plan page, or enjoy it.") };
            empty(&mut lui, p, msg, sub);
        }
        let list_h = lui.min_rect().height();
        let mut side_h = 0.0;
        if side {
            let mut sui = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(Pos2::new(ui.cursor().left() + w - 280.0, top), Vec2::new(280.0, 1e6))).layout(egui::Layout::top_down(egui::Align::Min)));
            sui.spacing_mut().item_spacing = Vec2::ZERO;
            self.today_side(&mut sui, p, done, left);
            side_h = sui.min_rect().height();
        }
        ui.allocate_space(Vec2::new(w, list_h.max(side_h)));
    }

    /// The side of Today: how the day is going, tests coming up, new grades and announcements.
    fn today_side(&mut self, ui: &mut Ui, p: &Pal, done: i64, left: i64) {
        let w = ui.available_width();
        // progress
        let (r, _) = ui.allocate_exact_size(Vec2::new(w, 46.0), Sense::hover());
        ui.painter().text(Pos2::new(r.left(), r.bottom() - 12.0), Align2::LEFT_CENTER, "Today", bold(14.0), p.t1);
        let (r, _) = ui.allocate_exact_size(Vec2::new(w, 70.0), Sense::hover());
        let card = r.shrink2(Vec2::new(0.0, 3.0));
        ui.painter().rect_filled(card, CornerRadius::same(12), p.sheet);
        let total = (done + left).max(1);
        let frac = done as f32 / total as f32;
        let c = Pos2::new(card.left() + 34.0, card.center().y);
        // a ring that fills as you finish things
        let pts = |f: f32| -> Vec<Pos2> { let n = (60.0 * f).ceil().max(2.0) as usize; (0..=n).map(|i| { let a = -std::f32::consts::FRAC_PI_2 + i as f32 / n as f32 * f * std::f32::consts::TAU; c + Vec2::new(a.cos() * 18.0, a.sin() * 18.0) }).collect() };
        ui.painter().add(egui::Shape::line(pts(1.0), Stroke::new(4.0, p.hover)));
        if frac > 0.0 { ui.painter().add(egui::Shape::line(pts(frac), Stroke::new(4.0, p.ink))); }
        if left == 0 && done > 0 { theme::glow_circle(ui.painter(), c, 20.0, p.ink, 0.5); }
        let (big, small) = if done + left == 0 { ("Nothing due".to_string(), "Enjoy the free time".to_string()) } else if left == 0 { (format!("All {done} done"), "Nice work".to_string()) } else { (format!("{done} of {} done", done + left), format!("{left} left for today")) };
        ui.painter().text(Pos2::new(card.left() + 66.0, card.center().y - 9.0), Align2::LEFT_CENTER, big, bold(15.0), p.t1);
        ui.painter().text(Pos2::new(card.left() + 66.0, card.center().y + 11.0), Align2::LEFT_CENTER, small, plain(12.5), p.t2);
        self.coming_up(ui, p);
        // newly graded
        let ng = self.unseen_grades();
        if !ng.is_empty() {
            let (r, _) = ui.allocate_exact_size(Vec2::new(w, 46.0), Sense::hover());
            ui.painter().text(Pos2::new(r.left(), r.bottom() - 12.0), Align2::LEFT_CENTER, "Newly graded", bold(14.0), p.t1);
            for g in ng.iter().take(3) {
                let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 50.0), Sense::click());
                let card = r.shrink2(Vec2::new(0.0, 2.0));
                ui.painter().rect_filled(card, CornerRadius::same(10), if resp.hovered() { p.hover } else { p.sheet });
                let sc = crate::fetch::score_text(g);
                let sw = ui.painter().layout_no_wrap(sc.clone(), bold(14.0), p.t1).size().x;
                let tg = theme::one_line(ui.painter(), g["title"].as_str().unwrap_or(""), plain(13.5), p.t1, card.width() - sw - 36.0);
                ui.painter().galley(Pos2::new(card.left() + 12.0, card.center().y - 17.0), tg, p.t1);
                ui.painter().text(Pos2::new(card.left() + 12.0, card.center().y + 9.0), Align2::LEFT_CENTER, self.cname(g["course"].as_str().unwrap_or("")), plain(12.0), p.t2);
                let pc = crate::fetch::percent(g);
                let col = pc.map(|x| if x >= 90.0 { p.green } else if x < 70.0 { p.red } else { p.t1 }).unwrap_or(p.t1);
                ui.painter().text(Pos2::new(card.right() - 12.0, card.center().y), Align2::RIGHT_CENTER, sc, bold(14.0), col);
                let l = g["title"].as_str().unwrap_or("").to_string(); resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &l));
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { self.go("grades"); }
            }
        }
        let na = self.unread_anns();
        if na > 0 {
            ui.add_space(10.0);
            let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 44.0), Sense::click());
            ui.painter().rect_filled(r, CornerRadius::same(10), if resp.hovered() { p.hover } else { p.sheet });
            ui.painter().text(Pos2::new(r.left() + 12.0, r.center().y), Align2::LEFT_CENTER, format!("{na} new announcement{}", if na == 1 { "" } else { "s" }), plain(13.5), p.t1);
            ui.painter().text(Pos2::new(r.right() - 12.0, r.center().y), Align2::RIGHT_CENTER, "Read", plain(13.0), p.ink);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { self.go("ann"); }
        }
    }

    /// Tests coming up.
    fn coming_up(&mut self, ui: &mut Ui, p: &Pal) {
        let mut notes: Vec<(String, String, String, Color32, Option<String>, i64)> = vec![];
        for c in self.st.s.get("countdowns").and_then(|v| v.as_array()).cloned().unwrap_or_default() {
            let Some(d) = c.get("date").and_then(|v| v.as_str()).and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()) else { continue };
            let n = (d - Local::now().date_naive()).num_days();
            if n < 0 { continue; }
            notes.push((c.get("title").and_then(|v| v.as_str()).unwrap_or("").into(), d.format("%a, %b %-d").to_string(), String::new(), p.ink, None, n));
        }
        if self.ui_bool("autoCountdowns", true) {
            for v in self.vis.iter().filter(|v| v.k == "test" && !v.over && model::day_diff(v.d) >= 2 && model::day_diff(v.d) <= 14).take(5) {
                notes.push((v.it.title.clone(), format!("{} · {}", self.cname(&v.it.course), v.d.format("%a")), String::new(), self.ccolor(&v.it.course), Some(v.it.id.clone()), model::day_diff(v.d)));
            }
        }
        notes.sort_by_key(|n| n.5);
        let (hr, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 46.0), Sense::hover());
        ui.painter().text(Pos2::new(hr.left(), hr.bottom() - 12.0), Align2::LEFT_CENTER, "Coming up", bold(14.0), p.t1);
        if notes.is_empty() {
            let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 30.0), Sense::hover());
            ui.painter().text(Pos2::new(r.left(), r.center().y), Align2::LEFT_CENTER, "No tests in the next two weeks.", plain(13.0), p.t2);
            return;
        }
        for (title, sub, _x, color, id, n) in notes.into_iter().take(5) {
            let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 72.0), Sense::click());
            let card = r.shrink2(Vec2::new(0.0, 4.0));
            let soon = n <= 3;
            if soon { theme::glow_rect(ui.painter(), card, 12, color, if p.dark { 0.55 } else { 0.35 }); }
            ui.painter().rect(card, CornerRadius::same(12), if resp.hovered() { p.hover } else { p.sheet }, Stroke::new(1.0, if soon { alpha(color, 150) } else { p.sheet_line }), egui::StrokeKind::Inside);
            // the count of days, big, in the class color
            let num = if n == 0 { "today".to_string() } else if n == 1 { "1".into() } else { n.to_string() };
            let col = theme::readable(color, p.dark);
            let nr = ui.painter().text(Pos2::new(card.left() + 16.0, card.center().y - 2.0), Align2::LEFT_CENTER, &num, bold(if n <= 1 && n == 0 { 18.0 } else { 26.0 }), col);
            if n > 0 { ui.painter().text(Pos2::new(nr.center().x, nr.bottom() + 6.0), Align2::CENTER_CENTER, if n == 1 { "day" } else { "days" }, plain(11.0), p.t3); }
            let tx = card.left() + 64.0;
            let g = theme::one_line(ui.painter(), &title, bold(14.0), p.t1, card.right() - tx - 10.0);
            ui.painter().galley(Pos2::new(tx, card.center().y - 19.0), g, p.t1);
            ui.painter().text(Pos2::new(tx, card.center().y + 10.0), Align2::LEFT_CENTER, &sub, plain(12.0), p.t2);
            if let Some(id) = id { let l = title.clone(); resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Open {l}"))); if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { self.open_details(&id); } }
        }
    }

    // ---------- lists: Assignments, Tests, Everything, a class ----------
    fn list_page(&mut self, ui: &mut Ui, p: &Pal, view: &str) {
        let inv = |v: &Vis| match view { "upcoming" => v.k == "hw", "tests" => v.k == "test", "all" => true, c => c.strip_prefix("class:").map_or(false, |c| v.it.course == c) };
        let q = self.search.trim().to_lowercase();
        let vis: Vec<Vis> = self.with_leaving(&self.vis.clone()).into_iter().filter(|v| inv(v)).filter(|v| q.is_empty() || v.it.title.to_lowercase().contains(&q) || self.cname(&v.it.course).to_lowercase().contains(&q)).collect();
        let (title, sub) = match view {
            "upcoming" => ("Assignments".to_string(), format!("{} to do in the next {} days", vis.len(), self.st.num("aheadDays", 14))),
            "tests" => ("Tests".to_string(), if vis.is_empty() { "No tests coming up".into() } else { format!("{} coming up", vis.len()) }),
            "all" => ("Everything".to_string(), format!("{} things", vis.len())),
            c => { let id = c.strip_prefix("class:").unwrap_or(""); (self.cname(id), format!("{} to do", vis.len())) }
        };
        self.header(ui, p, &title, &format!("{sub}  ·  {}", self.updated_text()), true);
        self.banners(ui, p);
        // search
        let (sr, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::hover());
        let field = Rect::from_min_size(Pos2::new(sr.left() - 6.0, sr.top() + 2.0), Vec2::new(300.0, 32.0));
        ui.painter().rect(field, CornerRadius::same(8), p.sheet, Stroke::new(1.0, p.sheet_line), egui::StrokeKind::Inside);
        ic_search(ui.painter(), Pos2::new(field.left() + 16.0, field.center().y), 13.0, p.t3);
        let mut sui = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(Pos2::new(field.left() + 30.0, field.top() + 6.0), Pos2::new(field.right() - 8.0, field.bottom() - 4.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
        let sl = sui.label(egui::RichText::new("").size(1.0));
        sui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Search this list").font(plain(13.5)).frame(egui::Frame::NONE).desired_width(250.0)).labelled_by(sl.id);
        ui.set_max_width(ui.available_width().min(880.0));
        let mut groups: Vec<(String, bool, Vec<Vis>)> = vec![];
        let over: Vec<Vis> = vis.iter().filter(|v| v.over).cloned().collect();
        if !over.is_empty() { groups.push(("Overdue".into(), true, over)); }
        for v in vis.into_iter().filter(|v| !v.over) {
            let h = model::day_name(v.d);
            match groups.last_mut() { Some(last) if last.0 == h => last.2.push(v), _ => groups.push((h, false, vec![v])) }
        }
        if groups.is_empty() {
            if q.is_empty() { empty(ui, p, "All caught up", if self.busy { "Getting your work from Canvas…" } else { "Nothing to do here right now." }); } else { empty(ui, p, "Nothing matches", "Try a different search."); }
        }
        for (head, red, items) in groups {
            self.section(ui, p, &head, items.len(), red);
            self.rows(ui, p, &items, !view.starts_with("class:"), None);
        }
    }

    pub fn updated_text(&self) -> String {
        if self.busy { return "Refreshing…".into(); }
        let at = self.st.s.get("cache").and_then(|c| c.get("at")).and_then(|v| v.as_i64());
        at.map(|t| { let m = (crate::state::Store::now_ms() - t) / 60000; if m < 1 { "Updated just now".to_string() } else if m < 60 { format!("Updated {m} min ago") } else { format!("Updated {} hr ago", m / 60) } }).unwrap_or_default()
    }

    /// Checked-off rows stay for a moment so you see the check go in.
    fn with_leaving(&self, vis: &[Vis]) -> Vec<Vis> {
        let mut v = vis.to_vec();
        for (l, _) in &self.leaving { if !v.iter().any(|x| x.it.id == l.it.id) { v.push(l.clone()); } }
        v.sort_by_key(|x| x.d);
        v
    }
    fn ordered(&self, mut v: Vec<Vis>) -> Vec<Vis> {
        let ord: Vec<String> = self.st.s.get("todayOrder").and_then(|o| o.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
        v.sort_by_key(|x| ord.iter().position(|o| o == &x.it.id).unwrap_or(usize::MAX));
        v
    }

    /// A small heading above a group, with its count.
    pub fn section(&self, ui: &mut Ui, p: &Pal, head: &str, n: usize, red: bool) -> Rect {
        let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 46.0), Sense::hover());
        let y = r.bottom() - 12.0;
        let tr = ui.painter().text(Pos2::new(r.left(), y), Align2::LEFT_CENTER, head, bold(14.0), if red { p.red } else { p.t1 });
        if n > 0 {
            let s = n.to_string();
            let g = ui.painter().layout_no_wrap(s.clone(), plain(11.5), p.t2);
            let pr = Rect::from_min_size(Pos2::new(tr.right() + 8.0, y - 9.0), Vec2::new(g.size().x + 12.0, 18.0));
            ui.painter().rect_filled(pr, CornerRadius::same(9), if red { alpha(p.red, 34) } else { p.hover });
            ui.painter().text(pr.center(), Align2::CENTER_CENTER, s, plain(11.5), if red { p.red } else { p.t2 });
        }
        r
    }

    /// Rows for a list; `drag_group` turns on drag-to-reorder (Today).
    fn rows(&mut self, ui: &mut Ui, p: &Pal, items: &[Vis], show_class: bool, drag_group: Option<&str>) {
        let ctx = ui.ctx().clone();
        let compact = self.st.ui_str("density") == "compact";
        let h = if compact { 38.0 } else { 54.0 };
        let mut act: Option<(String, String, RowAct)> = None;
        let start_y = ui.cursor().top();
        let mut slots: Vec<(String, f32)> = vec![];
        let dragging = self.drag.as_ref().map(|d| d.id.clone());
        // the group sits on one card, with thin lines between rows
        let bg = ui.painter().add(egui::Shape::Noop);
        let left = ui.cursor().left();
        let width = ui.available_width();
        for (i, v) in items.iter().enumerate() {
            let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), if drag_group.is_some() { Sense::click_and_drag() } else { Sense::click() });
            if i > 0 { ui.painter().hline((r.left() + 44.0)..=(r.right() - 12.0), r.top(), Stroke::new(1.0, alpha(p.sheet_line, 160))); }
            slots.push((v.it.id.clone(), r.center().y));
            if dragging.as_deref() == Some(v.it.id.as_str()) {
                // leave a gap where it was
                ui.painter().rect_stroke(r.shrink2(Vec2::new(0.0, 6.0)), CornerRadius::same(8), Stroke::new(1.2, alpha(p.ink, 90)), egui::StrokeKind::Inside);
                continue;
            }
            let a = self.row(ui, p, v, r, &resp, show_class, compact);
            if !matches!(a, RowAct::None) { act = Some((v.it.id.clone(), v.it.title.clone(), a)); }
        }
        let card = Rect::from_min_size(Pos2::new(left - 6.0, start_y), Vec2::new(width + 12.0, h * items.len() as f32));
        ui.painter().set(bg, egui::Shape::rect_filled(card, CornerRadius::same(12), p.sheet));
        ui.add_space(4.0);
        // Dragging on Today: the row follows the pointer; dropping saves the new order.
        if let (Some(group), Some(dd)) = (drag_group, self.drag.as_ref().map(|d| (d.id.clone(), d.grab))) {
            if let Some(v) = items.iter().find(|v| v.it.id == dd.0) {
                if let (Some(pos), Some(d)) = (ctx.pointer_latest_pos(), self.drag.as_mut()) { d.y = pos.y; }
                let dy = self.drag.as_ref().map_or(0.0, |d| d.y);
                let r = Rect::from_min_size(Pos2::new(ui.min_rect().left(), dy - dd.1), Vec2::new(ui.available_width(), h));
                let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::new(("drag", group)));
                let pt = ui.ctx().layer_painter(layer);
                theme::tilted_card(&pt, r, -0.01, alpha(p.sheet, 245), true);
                let fake = ui.interact(Rect::NOTHING, egui::Id::new("dragfake"), Sense::hover());
                let mut cui = ui.new_child(egui::UiBuilder::new().layer_id(layer).max_rect(r));
                self.row(&mut cui, p, v, r, &fake, show_class, compact);
                if !ctx.input(|i| i.pointer.any_down()) {
                    let y = dy;
                    let id = dd.0.clone();
                    let mut ids: Vec<String> = slots.iter().filter(|s| s.0 != id).map(|s| s.0.clone()).collect();
                    let at = slots.iter().filter(|s| s.0 != id && s.1 < y).count();
                    ids.insert(at.min(ids.len()), id);
                    let mut ord: Vec<Value> = ids.iter().map(|s| Value::from(s.as_str())).collect();
                    for o in self.st.s.get("todayOrder").and_then(|o| o.as_array()).cloned().unwrap_or_default() { if !ord.contains(&o) { ord.push(o); } }
                    ord.truncate(300);
                    self.st.s.insert("todayOrder".into(), Value::Array(ord));
                    self.drag = None;
                    self.commit(&ctx);
                }
                ctx.request_repaint();
            }
        }
        match act {
            Some((id, title, RowAct::Check)) => self.toggle(&id, &title, &ctx),
            Some((id, _, RowAct::Open)) => self.open_details(&id),
            Some((id, _, RowAct::DragStart(grab))) => { if let Some(pos) = ctx.pointer_latest_pos() { self.drag = Some(Drag { id, grab, y: pos.y }); } }
            _ => {}
        }
    }

    /// One item: a round check, the title, and the class (in its color) with when it's due.
    fn row(&self, ui: &mut Ui, p: &Pal, v: &Vis, r: Rect, resp: &Response, show_class: bool, compact: bool) -> RowAct {
        let pt = ui.painter_at(r.expand2(Vec2::new(24.0, 6.0)));
        let leaving = self.leaving.iter().find(|l| l.0.it.id == v.it.id).map(|l| (l.1.elapsed().as_millis() as f32 / 320.0).min(1.0));
        let cc = self.ccolor(&v.it.course);
        let card = Rect::from_min_max(Pos2::new(r.left() - 4.0, r.top() + 3.0), Pos2::new(r.right() + 4.0, r.bottom() - 3.0));
        if resp.hovered() && leaving.is_none() { pt.rect_filled(card, CornerRadius::same(9), p.hover); }
        let bx = Pos2::new(r.left() + 18.0, r.center().y);
        let ck = ui.interact(Rect::from_center_size(bx, Vec2::splat(34.0)), resp.id.with("ck"), Sense::click());
        let t1 = v.it.title.clone(); let done_label = leaving.is_some();
        ck.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Checkbox, true, if done_label { format!("Checked off {t1}") } else { format!("Check off {t1}") }));
        let t2 = v.it.title.clone();
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Open {t2}")));
        let hov_ck = ck.hovered();
        let check = match leaving { Some(t) => 0.5 + t * 0.5, None => if hov_ck { 0.3 } else { 0.0 } };
        theme::sketch_box(&pt, bx, 18.0, 0, if hov_ck { p.ink } else { p.t3 }, check, p.ink);
        let tx = r.left() + 42.0;
        let late = (Local::now().date_naive() - v.d.date_naive()).num_days();
        let when = if v.over { match late { 0 => { let t = model::time_of(v.d); if t.is_empty() { "due today".into() } else { format!("was due at {t}") } } 1 => "1 day late".into(), n => format!("{n} days late") } } else { let t = model::time_of(v.d); match (v.k == "test", model::day_diff(v.d)) { (true, 0) => "test today".into(), (true, 1) => "test tomorrow".into(), (true, _) => format!("test {}", model::day_name(v.d)), (false, _) => if t.is_empty() { model::day_name(v.d) } else { format!("{} {}", model::day_name(v.d), t) } } };
        let urgent = v.over || (v.k == "test" && model::day_diff(v.d) <= 1);
        let cname = self.cname(&v.it.course);
        let ccol = theme::readable(cc, p.dark);
        let meta_f = plain(12.5);
        let title_f = plain(15.0);
        let tcol = if leaving.is_some() { p.t3 } else { p.t1 };
        let mut extra = vec![];
        if self.st.has("alarms", &v.it.id) { extra.push("alarm set".to_string()); }
        if let Some(n) = self.st.obj("notes").and_then(|m| m.get(&v.it.id)) { let subs = n.get("subs").and_then(|s| s.as_array()).map(|a| (a.iter().filter(|x| x.get("d").and_then(|d| d.as_bool()).unwrap_or(false)).count(), a.len())).unwrap_or((0, 0)); if subs.1 > 0 { extra.push(format!("{}/{} steps", subs.0, subs.1)); } }
        if compact {
            // one line: title on the left, class and when on the right
            let right = format!("{}{}", if show_class { format!("{cname}  ·  ") } else { String::new() }, when);
            let rw = text_w(ui, &right, meta_f.clone());
            let g = theme::one_line(&pt, &v.it.title, title_f, tcol, r.width() - 60.0 - rw);
            let tw = g.size().x;
            pt.galley(Pos2::new(tx, r.center().y - g.size().y / 2.0), g, tcol);
            let mut x = r.right() - 8.0 - rw;
            if show_class { let cr = pt.text(Pos2::new(x, r.center().y), Align2::LEFT_CENTER, format!("{cname}  ·  "), meta_f.clone(), p.t2); x = cr.right(); let _ = ccol; }
            pt.text(Pos2::new(x, r.center().y), Align2::LEFT_CENTER, &when, meta_f, if urgent { p.red } else { p.t2 });
            if let Some(t) = leaving { theme::strike(&pt, tx, tx + tw * t, r.center().y, p.t3, 0); }
        } else {
            let g = theme::one_line(&pt, &v.it.title, title_f, tcol, r.width() - 60.0);
            let tw = g.size().x;
            let ty = r.center().y - 19.0;
            pt.galley(Pos2::new(tx, ty), g, tcol);
            let y2 = r.center().y + 11.0;
            let mut mx = tx;
            if show_class { pt.circle_filled(Pos2::new(mx + 3.0, y2), 3.0, cc); let cr = pt.text(Pos2::new(mx + 11.0, y2), Align2::LEFT_CENTER, &cname, meta_f.clone(), p.t2); mx = cr.right() + 10.0; let _ = ccol; }
            let wr = pt.text(Pos2::new(mx, y2), Align2::LEFT_CENTER, &when, meta_f.clone(), if urgent { p.red } else { p.t2 });
            if !extra.is_empty() { pt.text(Pos2::new(wr.right() + 10.0, y2), Align2::LEFT_CENTER, extra.join("  ·  "), meta_f, p.t3); }
            if let Some(t) = leaving { theme::strike(&pt, tx, tx + tw * t, ty + 10.0, p.t3, 0); }
        }
        if leaving.is_some() { return RowAct::None; }
        if ck.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { return RowAct::Check; }
        if resp.drag_started() { if let Some(pos) = resp.interact_pointer_pos() { return RowAct::DragStart(pos.y - r.top()); } }
        if resp.clicked() { return RowAct::Open; }
        if resp.hovered() { ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand); }
        RowAct::None
    }

    // ---------- details ----------
    pub fn open_details(&mut self, id: &str) {
        let Some(it) = model::all_items(&self.st).into_iter().find(|i| i.id == id) else { return };
        let d = it.due.unwrap_or_else(Local::now);
        let n = self.st.obj("notes").and_then(|m| m.get(id)).and_then(|n| n.get("text")).and_then(|t| t.as_str()).unwrap_or("").to_string();
        self.det = DetailEdit { id: id.into(), title: it.title.clone(), date: d.format("%Y-%m-%d").to_string(), time: model::clock_text(d.hour(), d.minute()), note: n, step: String::new(), plan: String::new(), cal: None };
        self.details = Some(id.into());
    }

    fn details_panel(&mut self, root: &mut Ui, p: &Pal) {
        let ctx = root.ctx().clone();
        let id = self.details.clone().unwrap();
        let Some(it) = model::all_items(&self.st).into_iter().find(|i| i.id == id) else { self.details = None; return };
        if self.det.id != id { self.open_details(&id); }
        let mut close = false;
        egui::Panel::right("details").exact_size(380.0).resizable(false).frame(egui::Frame::default().fill(p.sheet).stroke(Stroke::new(1.0, p.sheet_line)).inner_margin(egui::Margin { left: 22, right: 20, top: 16, bottom: 14 })).show_inside(root, |ui| {
            let cc = self.ccolor(&it.course);
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::new(14.0, 14.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 6.0, cc);
                ui.label(egui::RichText::new(self.cname(&it.course)).font(note_b(15.0)).color(p.t2));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| { if icon_btn(ui, p, "Close details", ic_close).clicked() { close = true; } });
            });
            ui.add_space(4.0);
            let done = self.st.has("done", &id);
            let k = model::kind_of(&self.st, &it);
            ui.horizontal(|ui| {
                let (r, ck) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::click());
                let l = if done { "Mark not done" } else { "Mark done" };
                ck.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Checkbox, true, l));
                theme::sketch_box(ui.painter(), r.center() + Vec2::new(0.0, 4.0), 21.0, theme::seed_of(&id), if ck.hovered() { p.ink } else { p.t1 }, if done { 1.0 } else { 0.0 }, p.green);
                if ck.clicked() { let t = it.title.clone(); self.toggle(&id, &t, &ctx); }
                if it.typ == "manual" {
                    let te = ui.add(egui::TextEdit::singleline(&mut self.det.title).font(hand(28.0)).frame(egui::Frame::NONE).desired_width(f32::INFINITY));
                    if te.lost_focus() && !self.det.title.trim().is_empty() {
                        if let Some(m) = self.st.s.get_mut("manual").and_then(|v| v.as_array_mut()).and_then(|a| a.iter_mut().find(|m| m.get("id").and_then(|v| v.as_str()) == Some(id.as_str()))) { m["title"] = self.det.title.trim().into(); m["raw"] = self.det.title.trim().into(); }
                        self.commit(&ctx);
                    }
                } else { ui.add(egui::Label::new(egui::RichText::new(&it.title).font(hand(28.0)).color(p.ink)).wrap()); }
            });
            ui.add_space(10.0);
            egui::ScrollArea::vertical().auto_shrink([false, false]).max_height(ui.available_height() - 50.0).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                // Due
                field(ui, p, "Due");
                let canvas_due = model::all_items(&self.st).into_iter().find(|i| i.id == id).and_then(|_| None::<()>);
                let _ = canvas_due;
                let edited = self.st.has("dueOverride", &id);
                ui.horizontal(|ui| {
                    let dl = NaiveDate::parse_from_str(&self.det.date, "%Y-%m-%d").map(|d| d.format("%a, %b %-d").to_string()).unwrap_or_else(|_| "Pick a day".into());
                    let b = ui.add(egui::Button::new(dl).min_size(Vec2::new(150.0, 30.0)));
                    if b.clicked() { self.det.cal = if self.det.cal == Some("due") { None } else { Some("due") }; }
                    let te = ui.add(egui::TextEdit::singleline(&mut self.det.time).desired_width(92.0).hint_text("11:59 PM"));
                    let apply = te.lost_focus();
                    if apply { self.apply_due(&id, &ctx); }
                    if edited && ui.add(egui::Button::new("Reset").frame(false)).on_hover_text("Go back to the date Canvas has").clicked() { self.set_due(&id, None, &ctx); self.open_details(&id); }
                });
                if self.det.cal == Some("due") {
                    let mut d = NaiveDate::parse_from_str(&self.det.date, "%Y-%m-%d").unwrap_or_else(|_| Local::now().date_naive());
                    if calendar(ui, p, &mut d, "due") { self.det.date = d.format("%Y-%m-%d").to_string(); self.det.cal = None; self.apply_due(&id, &ctx); }
                }
                if edited { ui.label(egui::RichText::new("You changed this date.").font(note(13.0)).color(p.t3)); }
                // Type
                field(ui, p, "Type");
                ui.horizontal(|ui| {
                    if chip(ui, p, "Assignment", k == "hw").clicked() { self.set_kind(&id, "hw", &ctx); }
                    if chip(ui, p, "Test or quiz", k == "test").clicked() { self.set_kind(&id, "test", &ctx); }
                });
                // Plan
                field(ui, p, "Plan to do it on");
                let planned = self.st.obj("plan").and_then(|m| m.get(&id)).and_then(|v| v.as_str()).map(String::from);
                ui.horizontal_wrapped(|ui| {
                    let today = Local::now().date_naive();
                    for (label, off) in [("Today", 0), ("Tomorrow", 1)] {
                        let k = (today + CDur::days(off)).format("%Y-%m-%d").to_string();
                        if chip(ui, p, label, planned.as_deref() == Some(k.as_str())).clicked() { self.set_plan(&id, if planned.as_deref() == Some(k.as_str()) { None } else { Some(k) }, &ctx); }
                    }
                    let other = planned.as_ref().and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()).filter(|d| (*d - today).num_days() > 1 || (*d - today).num_days() < 0);
                    if chip(ui, p, &other.map(|d| d.format("%a, %b %-d").to_string()).unwrap_or_else(|| "Another day…".into()), other.is_some()).clicked() { self.det.cal = if self.det.cal == Some("plan") { None } else { Some("plan") }; }
                    if planned.is_some() && ui.add(egui::Button::new("Clear").frame(false)).clicked() { self.set_plan(&id, None, &ctx); }
                });
                if self.det.cal == Some("plan") {
                    let mut d = planned.as_ref().and_then(|s| NaiveDate::parse_from_str(s, "%Y-%m-%d").ok()).unwrap_or_else(|| Local::now().date_naive());
                    if calendar(ui, p, &mut d, "plan") { self.set_plan(&id, Some(d.format("%Y-%m-%d").to_string()), &ctx); self.det.cal = None; }
                }
                // Alarm
                field(ui, p, "Alarm");
                let alarm = self.st.obj("alarms").and_then(|m| m.get(&id)).and_then(|a| a.get("at")).and_then(|v| v.as_str()).and_then(model::parse_time);
                if let Some(a) = alarm {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(format!("Rings {} at {}", model::day_name(a).to_lowercase(), a.format("%-I:%M %p"))).font(note(14.5)).color(p.ink));
                        if ui.add(egui::Button::new("Remove").frame(false)).clicked() { self.set_alarm(&id, None, &ctx); }
                    });
                }
                ui.horizontal_wrapped(|ui| {
                    let now = Local::now();
                    let tonight = model::at_time(if now.hour() >= 20 { now.date_naive() + CDur::days(1) } else { now.date_naive() }, 20, 0);
                    let morning = model::at_time(now.date_naive() + CDur::days(1), 7, 0);
                    let mut opts = vec![("In 1 hour", now + CDur::hours(1)), ("Tonight 8 PM", tonight), ("Tomorrow 7 AM", morning)];
                    if let Some(d) = it.due { if !model::time_of(d).is_empty() { opts.push(("1 hour before", d - CDur::hours(1))); } }
                    for (l, at) in opts { if chip(ui, p, l, false).clicked() { if at <= Local::now() { self.snack("That time has already passed.".into(), None, &ctx); } else { self.set_alarm(&id, Some(at), &ctx); } } }
                });
                // Focus
                field(ui, p, "Focus timer");
                ui.horizontal(|ui| {
                    let running = self.timer_for().as_deref() == Some(id.as_str());
                    for m in [15u32, 25, 45] { if chip(ui, p, &format!("{m} min"), false).clicked() { self.start_timer(m as f64, Some(id.clone()), &ctx); } }
                    if running { ui.label(egui::RichText::new("running").font(note(14.0)).color(p.ink)); }
                });
                // Steps
                let steps_l = field(ui, p, "Steps");
                let subs: Vec<(String, bool)> = self.st.obj("notes").and_then(|m| m.get(&id)).and_then(|n| n.get("subs")).and_then(|s| s.as_array()).map(|a| a.iter().map(|x| (x.get("t").and_then(|t| t.as_str()).unwrap_or("").to_string(), x.get("d").and_then(|d| d.as_bool()).unwrap_or(false))).collect()).unwrap_or_default();
                let mut flip = None; let mut del = None;
                for (i, (t, d)) in subs.iter().enumerate() {
                    ui.horizontal(|ui| {
                        let (r, ck) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
                        let l = format!("{} step {t}", if *d { "Un-check" } else { "Check" });
                        ck.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Checkbox, true, &l));
                        theme::sketch_box(ui.painter(), r.center(), 15.0, theme::seed_of(t), p.t2, if *d { 1.0 } else { 0.0 }, p.green);
                        if ck.clicked() { flip = Some(i); }
                        ui.label(egui::RichText::new(t).font(note(15.0)).color(if *d { p.t3 } else { p.t1 }).strikethrough());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| { if ui.add(egui::Button::new(egui::RichText::new("×").size(16.0)).frame(false)).on_hover_text("Delete step").clicked() { del = Some(i); } });
                    });
                }
                let step_id = egui::Id::new(("stepin", &id));
                let enter = ui.memory(|m| m.has_focus(step_id)) && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let te = ui.add(egui::TextEdit::singleline(&mut self.det.step).id(step_id).hint_text("Add a step, then press Enter").desired_width(f32::INFINITY)).labelled_by(steps_l.id);
                let add_step = enter && !self.det.step.trim().is_empty();
                if flip.is_some() || del.is_some() || add_step {
                    let step = self.det.step.trim().to_string();
                    let n = self.note_mut(&id);
                    let subs = n.entry("subs").or_insert(json!([])).as_array_mut().unwrap();
                    if let Some(i) = flip { if let Some(x) = subs.get_mut(i) { let d = x.get("d").and_then(|d| d.as_bool()).unwrap_or(false); x["d"] = (!d).into(); } }
                    if let Some(i) = del { if i < subs.len() { subs.remove(i); } }
                    if add_step { subs.push(json!({"t": step, "d": false})); }
                    if add_step { self.det.step.clear(); te.request_focus(); }
                    self.commit(&ctx);
                }
                // Notes
                let notes_l = field(ui, p, "Notes");
                let te = ui.add(egui::TextEdit::multiline(&mut self.det.note).hint_text("Anything to remember about this").desired_rows(4).desired_width(f32::INFINITY)).labelled_by(notes_l.id);
                if te.lost_focus() { let t = self.det.note.clone(); self.note_mut(&id).insert("text".into(), t.into()); self.commit(&ctx); }
            });
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                ui.horizontal(|ui| {
                    if it.url.starts_with("https://") && pill(ui, p, "Open in Canvas", Pill::Outline, Some(ic_open)).clicked() { open_url(&it.url); }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if it.typ == "manual" { if pill(ui, p, "Delete", Pill::Ghost, None).clicked() { let t = it.title.clone(); self.delete_manual(&id, &t, &ctx); } }
                        else if pill(ui, p, "Hide", Pill::Ghost, None).clicked() { let t = it.title.clone(); self.hide(&id, &t, &ctx); }
                    });
                });
            });
        });
        if close || ctx.input(|i| i.key_pressed(egui::Key::Escape)) && self.add.is_none() { self.details = None; }
    }

    fn apply_due(&mut self, id: &str, ctx: &egui::Context) {
        let Ok(day) = NaiveDate::parse_from_str(&self.det.date, "%Y-%m-%d") else { return };
        let (h, m) = if self.det.time.trim().is_empty() { (23, 59) } else { match model::parse_clock(&self.det.time) { Some(x) => x, None => { self.snack("Use a time like 3:30 PM.".into(), None, ctx); return; } } };
        let at = model::at_time(day, h, m);
        let cur = model::all_items(&self.st).into_iter().find(|i| i.id == id).and_then(|i| i.due);
        if cur.map_or(true, |c| (c - at).num_minutes().abs() >= 1) { self.set_due(id, Some(at), ctx); self.snack(format!("Due {}", model::due_label(at)), None, ctx); }
        self.det.time = model::clock_text(h, m);
    }

    fn note_mut(&mut self, id: &str) -> &mut serde_json::Map<String, Value> {
        let notes = self.st.obj_mut("notes");
        if !notes.get(id).map_or(false, |v| v.is_object()) { notes.insert(id.into(), json!({"text": "", "subs": []})); }
        notes.get_mut(id).unwrap().as_object_mut().unwrap()
    }

    // ---------- add your own ----------
    fn add_dialog(&mut self, ctx: &egui::Context, p: &Pal) {
        if self.add.is_none() { return; }
        let mut close_add = false; let mut cancel = false;
        let classes = self.classes.clone();
        egui::Area::new("scrim".into()).order(egui::Order::Middle).fixed_pos(Pos2::ZERO).show(ctx, |ui| {
            let r = ctx.content_rect();
            ui.painter().rect_filled(r, CornerRadius::ZERO, Color32::from_black_alpha(70));
            if ui.allocate_rect(r, Sense::click()).clicked() { cancel = true; }
        });
        egui::Window::new("add").title_bar(false).collapsible(false).resizable(false).order(egui::Order::Foreground).anchor(Align2::CENTER_CENTER, Vec2::ZERO).frame(egui::Frame::window(&ctx.global_style()).fill(p.sheet).inner_margin(egui::Margin::same(22))).show(ctx, |ui| {
            ui.set_width(380.0);
            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.label(egui::RichText::new("Add to your list").font(hand(32.0)).color(p.t1));
            ui.add_space(6.0);
            let f = self.add.as_mut().unwrap();
            let l = ui.label(egui::RichText::new("What is it?").font(note(14.5)).color(p.t2));
            let te = ui.add(egui::TextEdit::singleline(&mut f.title).hint_text("Bio lab write-up").desired_width(f32::INFINITY)).labelled_by(l.id);
            if !f.focused { te.request_focus(); f.focused = true; }
            ui.add_space(4.0);
            ui.label(egui::RichText::new("Class").font(note(14.5)).color(p.t2));
            let cur = classes.iter().find(|c| c.0 == f.course).map(|c| c.1.clone()).unwrap_or_else(|| "Personal".into());
            egui::ComboBox::from_id_salt("cls").selected_text(cur).width(380.0).show_ui(ui, |ui| { ui.selectable_value(&mut f.course, String::new(), "Personal"); for (id, n) in &classes { ui.selectable_value(&mut f.course, id.clone(), n); } });
            ui.add_space(4.0);
            ui.label(egui::RichText::new("Due").font(note(14.5)).color(p.t2));
            let mut d = NaiveDate::parse_from_str(&f.date, "%Y-%m-%d").unwrap_or_else(|_| Local::now().date_naive());
            ui.horizontal_wrapped(|ui| {
                let today = Local::now().date_naive();
                for (label, off) in [("Today", 0), ("Tomorrow", 1)] { let k = today + CDur::days(off); if chip(ui, p, label, d == k).clicked() { d = k; } }
                let l = ui.label(egui::RichText::new("at").font(note(14.5)).color(p.t2));
                ui.add(egui::TextEdit::singleline(&mut f.time).hint_text("11:59 PM").desired_width(90.0)).labelled_by(l.id);
            });
            if calendar(ui, p, &mut d, "add") {}
            f.date = d.format("%Y-%m-%d").to_string();
            ui.add_space(2.0);
            ui.horizontal(|ui| { let mut t = f.test; toggle(ui, p, &mut t, "It's a test or quiz"); f.test = t; ui.label(egui::RichText::new("It's a test or quiz").font(note(14.5)).color(p.t1)); });
            if !f.err.is_empty() { ui.label(egui::RichText::new(&f.err).font(note(14.0)).color(p.red)); }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if pill(ui, p, "Add", Pill::Ink, None).clicked() || enter { close_add = true; }
                if pill(ui, p, "Cancel", Pill::Ghost, None).clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) { cancel = true; }
            });
        });
        if cancel { self.add = None; }
        if close_add { match self.add_item() { Ok(()) => { self.add = None; self.changed(ctx); } Err(e) => if let Some(f) = self.add.as_mut() { f.err = e } } }
    }

    // ---------- undo bar ----------
    fn snack_bar(&mut self, ctx: &egui::Context, p: &Pal) {
        let mut undo: Option<Undo> = None;
        if let Some(s) = &self.snack {
            if Instant::now() > s.until { self.snack = None; return; }
            egui::Area::new("snack".into()).order(egui::Order::Foreground).anchor(Align2::CENTER_BOTTOM, Vec2::new(SIDEBAR_W / 2.0, -22.0)).show(ctx, |ui| {
                let fill = if p.dark { hex("#eceae5") } else { hex("#25262b") };
                let fg = if p.dark { hex("#16181d") } else { Color32::WHITE };
                egui::Frame::default().fill(fill).corner_radius(CornerRadius::same(12)).inner_margin(egui::Margin::symmetric(18, 10)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(&s.text).font(note(15.0)).color(fg));
                        if let Some(u) = &s.undo { ui.add_space(8.0); if ui.add(egui::Button::new(egui::RichText::new("Undo").font(note_b(15.0)).color(if p.dark { theme::mix(p.ink, Color32::BLACK, 0.3) } else { hex("#9cc0ff") })).frame(false)).clicked() { undo = Some(u.clone()); } }
                    });
                });
            });
        }
        if let Some(u) = undo { self.undo(u, ctx); }
    }

    // ---------- first run ----------
    fn setup(&mut self, root: &mut Ui, p: &Pal) {
        let ctx = root.ctx().clone();
        if self.set.base.is_empty() { self.set.base = self.st.str("base"); }
        egui::CentralPanel::default().frame(egui::Frame::default().fill(p.paper)).show_inside(root, |ui| {
            let r = ui.max_rect();
            theme::paper(ui.painter(), r, r.top(), P, Some(r.left() + MARGIN), p);
            ui.vertical_centered(|ui| {
                ui.add_space(60.0);
                ui.label(egui::RichText::new("Welcome to CheckList").font(hand(54.0)).color(p.t1));
                ui.label(egui::RichText::new("Your Canvas homework and tests, as one to-do list.").font(note(16.0)).color(p.t2));
                ui.add_space(24.0);
                egui::Frame::default().fill(p.sheet).corner_radius(CornerRadius::same(12)).stroke(Stroke::new(1.0, p.sheet_line)).inner_margin(egui::Margin::same(22)).show(ui, |ui| {
                    ui.set_width(460.0);
                    ui.label(egui::RichText::new("1. In Canvas, open Account, then Settings, then + New Access Token. Name it CheckList and copy it.").font(note(15.0)).color(p.t1));
                    ui.add_space(10.0);
                    ui.label(egui::RichText::new("Your school's Canvas address").font(note(14.0)).color(p.t2));
                    ui.add(egui::TextEdit::singleline(&mut self.set.base).desired_width(f32::INFINITY));
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new("2. Paste the token here").font(note(14.0)).color(p.t2));
                    ui.add(egui::TextEdit::singleline(&mut self.set.token).password(true).hint_text("Access token").desired_width(f32::INFINITY));
                    if !self.set.msg.is_empty() { ui.label(egui::RichText::new(&self.set.msg).font(note(14.0)).color(p.red)); }
                    ui.add_space(10.0);
                    if pill(ui, p, "Connect", Pill::Ink, None).clicked() { self.connect_canvas(&ctx); }
                });
            });
        });
    }

    pub fn connect_canvas(&mut self, ctx: &egui::Context) {
        let b = self.set.base.trim().trim_end_matches('/').to_string();
        if !b.starts_with("https://") { self.set.msg = "The address should start with https://".into(); return; }
        if self.set.token.trim().len() < 20 { self.set.msg = "Paste your whole access token.".into(); return; }
        if canvas::save_token(&self.set.token).is_err() { self.set.msg = "Couldn't save the token.".into(); return; }
        self.st.s.insert("base".into(), b.into()); self.st.save(); self.set.token.clear(); self.set.msg.clear(); self.refresh(ctx);
    }
}

/// A label above a field in the details panel.
fn field(ui: &mut Ui, p: &Pal, label: &str) -> Response { ui.add_space(4.0); ui.label(egui::RichText::new(label).font(note_b(14.5)).color(p.t2)) }

pub fn empty(ui: &mut Ui, p: &Pal, title: &str, sub: &str) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 120.0), Sense::hover());
    ui.painter().text(Pos2::new(r.left(), r.top() + 48.0), Align2::LEFT_CENTER, title, bold(17.0), p.t1);
    ui.painter().text(Pos2::new(r.left(), r.top() + 74.0), Align2::LEFT_CENTER, sub, plain(13.5), p.t2);
}

/// A one-line note on the paper, in a color.
pub fn sticky_line(ui: &mut Ui, p: &Pal, text: &str, color: Color32) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), P), Sense::hover());
    let g = theme::one_line(ui.painter(), text, plain(13.5), color, r.width());
    ui.painter().galley(Pos2::new(r.left(), r.center().y - g.size().y / 2.0), g, color);
    let _ = p;
}

pub fn line_text(ui: &mut Ui, text: &str, font: egui::FontId, color: Color32) -> Rect {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), P), Sense::hover());
    let g = theme::one_line(ui.painter(), text, font, color, r.width());
    let rr = Rect::from_min_size(Pos2::new(r.left(), r.center().y - g.size().y / 2.0), g.size());
    ui.painter().galley(rr.min, g, color);
    rr
}

pub fn nav_item(ui: &mut Ui, p: &Pal, label: &str, n: Option<usize>, sel: bool, dot: Option<Color32>) -> bool {
    let h = if dot.is_some() { 32.0 } else { 36.0 };
    let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::click());
    let l = label.to_string(); resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, sel, &l));
    let bg = r.shrink2(Vec2::new(0.0, 2.0));
    if sel {
        ui.painter().rect_filled(bg, CornerRadius::same(8), alpha(p.ink, if p.dark { 26 } else { 22 }));
        let bar = Rect::from_min_size(Pos2::new(bg.left(), bg.center().y - 8.0), Vec2::new(3.0, 16.0));
        theme::glow_rect(ui.painter(), bar, 2, p.ink, 0.9);
        ui.painter().rect_filled(bar, CornerRadius::same(2), p.ink);
    } else if resp.hovered() { ui.painter().rect_filled(bg, CornerRadius::same(8), if p.dark { hex("#171a1f") } else { hex("#e3e6ea") }); }
    let mut x = r.min.x + 14.0;
    if let Some(c) = dot { ui.painter().circle_filled(Pos2::new(x + 4.0, r.center().y), 4.0, c); x += 18.0; }
    ui.painter().text(Pos2::new(x, r.center().y), Align2::LEFT_CENTER, label, if sel { bold(14.0) } else { plain(14.0) }, if sel { p.cover_t1 } else { p.cover_t2 });
    if let Some(n) = n.filter(|n| *n > 0) { ui.painter().text(Pos2::new(r.max.x - 10.0, r.center().y), Align2::RIGHT_CENTER, n.to_string(), plain(12.0), if sel { p.ink } else { p.cover_t3 }); }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// A small month calendar. Returns true when a day was picked.
pub fn calendar(ui: &mut Ui, p: &Pal, d: &mut NaiveDate, salt: &str) -> bool {
    let id = ui.make_persistent_id(("cal", salt));
    let mut month: NaiveDate = ui.data(|m| m.get_temp(id)).unwrap_or_else(|| d.with_day(1).unwrap());
    let mut picked = false;
    egui::Frame::default().fill(p.sheet).stroke(Stroke::new(1.0, p.sheet_line)).corner_radius(CornerRadius::same(10)).inner_margin(egui::Margin::same(10)).show(ui, |ui| {
        ui.horizontal(|ui| {
            if ui.add(egui::Button::new("‹").frame(false)).on_hover_text("Previous month").clicked() { month = (month - CDur::days(1)).with_day(1).unwrap(); }
            ui.label(egui::RichText::new(month.format("%B %Y").to_string()).font(note_b(15.0)).color(p.t1));
            if ui.add(egui::Button::new("›").frame(false)).on_hover_text("Next month").clicked() { month = (month + CDur::days(32)).with_day(1).unwrap(); }
        });
        let today = Local::now().date_naive();
        egui::Grid::new(("calg", salt)).spacing(Vec2::new(2.0, 2.0)).show(ui, |ui| {
            for w in ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"] { ui.label(egui::RichText::new(w).font(note(12.0)).color(p.t3)); }
            ui.end_row();
            let lead = month.weekday().num_days_from_monday() as i64;
            let start = month - CDur::days(lead);
            for wk in 0..6 {
                for dd in 0..7 {
                    let day = start + CDur::days(wk * 7 + dd);
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(36.0, 28.0), Sense::click());
                    let l = day.format("%A, %B %-d").to_string(); let sel = day == *d;
                    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, sel, &l));
                    if sel { ui.painter().circle_filled(r.center(), 13.0, p.ink); } else if resp.hovered() { ui.painter().circle_filled(r.center(), 13.0, p.hover); }
                    if day == today && !sel { ui.painter().circle_stroke(r.center(), 13.0, Stroke::new(1.3, p.ink)); }
                    let col = if sel { p.on_ink } else if day.month() != month.month() { p.t3 } else { p.t1 };
                    ui.painter().text(r.center(), Align2::CENTER_CENTER, day.day().to_string(), plain(13.5), col);
                    if resp.clicked() { *d = day; picked = true; }
                }
                ui.end_row();
                if (start + CDur::days(wk * 7 + 7)).month() != month.month() && wk >= 3 { break; }
            }
        });
    });
    ui.data_mut(|m| m.insert_temp(id, month));
    picked
}

pub fn _unused(_: &App) { let _ = desktop::tray_ok; let _ = Duration::from_secs(1); }

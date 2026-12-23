#![cfg_attr(windows, windows_subsystem = "windows")]
//! CheckList, native edition: Canvas homework as a to-do list, without a browser engine inside.
mod canvas;
mod desktop;
mod model;
mod remind;
mod state;
mod sync;
mod update;

use chrono::{Duration as CDur, Local};
use egui::{self, Align2, Color32, CornerRadius, FontFamily, FontId, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use model::{Item, Vis};
use serde_json::{json, Value};
use state::Store;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn hex(s: &str) -> Color32 {
    let s = s.trim_start_matches('#');
    if s.len() != 6 { return Color32::from_rgb(79, 107, 237); }
    let v = u32::from_str_radix(s, 16).unwrap_or(0x4f6bed);
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

enum Msg {
    Refreshed(Result<(Vec<(Item, Option<Value>, bool)>, Vec<Value>), String>),
    OverrideId(String, Value),
    SyncGot(Result<(i64, Option<Value>), String>),
    SyncPut(Result<Option<i64>, String>, Value),
    CanvasPushed(String),
    Updated(Result<String, String>),
}

struct Snack { text: String, undo: Option<String>, until: Instant }

struct AddForm { title: String, course: String, date: String, time: String, test: bool, err: String, focused: bool }

struct App {
    st: Store,
    vis: Vec<Vis>,
    classes: Vec<(String, String)>,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    busy: bool,
    err: String,
    last_refresh: Instant,
    snack: Option<Snack>,
    add: Option<AddForm>,
    setup_base: String,
    setup_tok: String,
    setup_err: String,
    search: String,
    fonts_ready: bool,
    style_key: String,
    online: bool,
    sync_cfg: Option<sync::Cfg>,
    syncing: bool,
    sync_tries: u8,
    last_sync: Instant,
    sync_soon: Option<Instant>,
    last_remind: Instant,
    last_update_check: Option<Instant>,
    updated: Option<String>,
    tray_ready: bool,
}

impl App {
    fn with_store(ctx: &egui::Context, st: Store, go_online: bool) -> Self {
        let (tx, rx) = channel();
        let base = st.str("base");
        let mut a = App { st, vis: vec![], classes: vec![], tx, rx, busy: false, err: String::new(), last_refresh: Instant::now(), snack: None, add: None, setup_base: base, setup_tok: String::new(), setup_err: String::new(), search: String::new(), fonts_ready: false, style_key: String::new(),
            online: go_online, sync_cfg: if go_online { sync::cfg() } else { None }, syncing: false, sync_tries: 0, last_sync: Instant::now() - Duration::from_secs(3600), sync_soon: None,
            last_remind: Instant::now() - Duration::from_secs(60), last_update_check: None, updated: None, tray_ready: false };
        a.recompute();
        if go_online && canvas::token().is_some() { a.refresh(ctx); }
        // The drawing backend redraws right away when asked to "redraw later", so a plain timer wakes it instead.
        // Each wake-up also runs `tick` (sync, reminders, updates), even while the window is hidden in the tray.
        if go_online { let c = ctx.clone(); std::thread::spawn(move || { std::thread::sleep(Duration::from_secs(1)); loop { c.request_repaint(); std::thread::sleep(Duration::from_secs(30)); } }); }
        a
    }

    /// Background work: runs on every wake-up, window shown or not.
    fn work(&mut self, ctx: &egui::Context) {
        if !self.online { while let Ok(m) = self.rx.try_recv() { self.got(m, ctx); } return; }
        if !self.tray_ready { self.tray_ready = true; desktop::setup(ctx); }
        while let Ok(m) = self.rx.try_recv() { self.got(m, ctx); }
        if canvas::token().is_some() && !self.busy && self.last_refresh.elapsed() > Duration::from_secs(self.st.obj("ui").and_then(|u| u.get("refreshMin")).and_then(|v| v.as_u64()).unwrap_or(15).clamp(5, 240) * 60) { self.refresh(ctx); }
        let soon = self.sync_soon.map_or(false, |t| Instant::now() >= t);
        if self.sync_cfg.is_some() && !self.syncing && (soon || self.last_sync.elapsed() > Duration::from_secs(90)) { self.sync_soon = None; self.sync_tries = 0; self.sync_start(ctx); }
        if self.last_remind.elapsed() > Duration::from_secs(25) {
            self.last_remind = Instant::now();
            let vis = model::visible(&self.st);
            let msgs = remind::due(&mut self.st, &vis, Local::now());
            if !msgs.is_empty() { self.st.save(); self.recompute(); for (t, b) in msgs { desktop::notify(&t, &b); } }
        }
        // Updates: shortly after starting, then every 6 hours. Only the installed copy updates itself.
        let due = self.last_update_check.map_or(true, |t| t.elapsed() > Duration::from_secs(6 * 3600));
        if due && update::can_update() {
            self.last_update_check = Some(Instant::now());
            let (tx, c) = (self.tx.clone(), ctx.clone());
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(8));
                let r = update::fetch().and_then(|r| if update::newer(&r.version, VERSION) { update::apply(&r).map(|_| r.version) } else { Err(String::new()) });
                if !matches!(&r, Err(e) if e.is_empty()) { let _ = tx.send(Msg::Updated(r)); c.request_repaint(); }
            });
        }
    }

    /// Something changed here: sync it in a few seconds (changes made close together go together).
    fn changed(&mut self, ctx: &egui::Context) {
        if self.sync_cfg.is_none() { return; }
        self.sync_soon = Some(Instant::now() + Duration::from_secs(3));
        let c = ctx.clone(); std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(3200)); c.request_repaint(); });
    }

    fn sync_start(&mut self, ctx: &egui::Context) {
        let Some(cfg) = self.sync_cfg.clone() else { return };
        self.syncing = true; self.sync_tries += 1;
        let (tx, c) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || { let _ = tx.send(Msg::SyncGot(sync::get_file(&cfg, "state"))); c.request_repaint(); });
    }

    fn sync_fail(&mut self, e: String) {
        self.syncing = false; self.last_sync = Instant::now();
        self.st.s.insert("syncErr".into(), e.into()); self.st.save();
    }

    /// Same steps as the earlier app's syncNow: read, merge both ways, write back if anything is new.
    fn sync_got(&mut self, ver: i64, theirs: Option<Value>, ctx: &egui::Context) {
        let snap = sync::view(&self.st.s);
        let merged = match (&theirs, self.st.s.get("syncBase")) {
            (None, _) => snap.clone(),
            (Some(t), None) => sync::merge3(Some(&json!({})), t, &snap),
            (Some(t), Some(b)) => sync::merge3(Some(b), &snap, t),
        };
        if merged != snap { sync::apply(&mut self.st.s, &snap, &merged); self.recompute(); }
        if theirs.as_ref() == Some(&merged) { self.sync_done(merged); return; }
        let Some(cfg) = self.sync_cfg.clone() else { return };
        let (tx, c) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || { let r = sync::put_file(&cfg, "state", &merged, ver); let _ = tx.send(Msg::SyncPut(r, merged)); c.request_repaint(); });
    }
    fn sync_done(&mut self, merged: Value) {
        self.syncing = false; self.last_sync = Instant::now();
        self.st.s.insert("syncBase".into(), merged);
        self.st.s.remove("syncErr");
        self.st.s.insert("syncOkAt".into(), Store::now_ms().into());
        self.st.save();
    }

    /// Shares the Canvas list with the phone, like before (skipped when nothing changed in the last 30 minutes).
    fn push_canvas(&mut self, ctx: &egui::Context) {
        let Some(cfg) = self.sync_cfg.clone() else { return };
        let Some(cache) = self.st.s.get("cache").cloned() else { return };
        let items = cache.get("items").cloned().unwrap_or(json!([]));
        let sig = format!("{}:{}", json!([items, cache.get("anns").cloned().unwrap_or(Value::Null), cache.get("grades").cloned().unwrap_or(Value::Null)]).to_string().encode_utf16().count(),
            items.as_array().into_iter().flatten().map(|i| format!("{}{}", i.get("id").and_then(|v| v.as_str()).unwrap_or(""), if i.get("submitted").and_then(|v| v.as_bool()).unwrap_or(false) { 1 } else { 0 })).collect::<Vec<_>>().join(","));
        if let Some(up) = self.st.obj("canvasUp") { if up.get("sig").and_then(|v| v.as_str()) == Some(&sig) && Store::now_ms() - up.get("at").and_then(|v| v.as_i64()).unwrap_or(0) < 30 * 60_000 { return; } }
        let body = json!({"at": cache.get("at").cloned().unwrap_or(Value::Null), "src": "pc", "items": items, "anns": cache.get("anns").cloned().unwrap_or(json!([])), "grades": cache.get("grades").cloned().unwrap_or(json!([])), "courses": self.st.s.get("courses").cloned().unwrap_or(json!([]))});
        let (tx, c) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            for _ in 0..3 {
                let Ok((ver, _)) = sync::get_file(&cfg, "pc-canvas") else { return };
                match sync::put_file(&cfg, "pc-canvas", &body, ver) { Ok(Some(_)) => { let _ = tx.send(Msg::CanvasPushed(sig)); c.request_repaint(); return; } Ok(None) => continue, Err(_) => return }
            }
        });
    }
    fn recompute(&mut self) { self.vis = model::visible(&self.st); self.classes = model::real_classes(&self.st); }
    fn view(&self) -> String { let v = self.st.str("view"); if v.is_empty() { "today".into() } else { v } }
    fn go(&mut self, v: &str) { self.st.s.insert("view".into(), v.into()); self.st.save(); }

    fn refresh(&mut self, ctx: &egui::Context) {
        if self.busy { return; }
        self.busy = true; self.last_refresh = Instant::now();
        let (base, miss, ahead) = (self.st.str("base"), self.st.num("missingDays", 14), self.st.num("aheadDays", 14));
        let sync = self.st.obj("ui").and_then(|u| u.get("syncCanvas")).and_then(|v| v.as_bool()).unwrap_or(true);
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let r = canvas::fetch_items(&base, miss, ahead, sync).and_then(|items| Ok((items, canvas::fetch_courses(&base).unwrap_or_default())));
            let _ = tx.send(Msg::Refreshed(r)); ctx.request_repaint();
        });
    }

    fn got(&mut self, m: Msg, ctx: &egui::Context) {
        match m {
            Msg::Refreshed(Ok((items, courses))) => {
                self.busy = false; self.err.clear();
                let sync = self.st.obj("ui").and_then(|u| u.get("syncCanvas")).and_then(|v| v.as_bool()).unwrap_or(true);
                // Keep what this version doesn't download itself yet (class-module finds, announcements, grades).
                let old = self.st.s.get("cache").cloned().unwrap_or(json!({}));
                let mut list: Vec<Value> = vec![];
                for (it, ov, ov_done) in &items {
                    if let Some(o) = ov { self.st.obj_mut("ovIds").insert(it.id.clone(), o.clone()); }
                    if sync && *ov_done && !self.st.has("done", &it.id) { self.st.obj_mut("done").insert(it.id.clone(), Store::now_ms().into()); }
                    list.push(model::item_value(it));
                }
                for v in old.get("items").and_then(|v| v.as_array()).into_iter().flatten() { if v.get("type").and_then(|t| t.as_str()) == Some("module") { list.push(v.clone()); } }
                let mut cache = old.as_object().cloned().unwrap_or_default();
                cache.insert("items".into(), Value::Array(list));
                cache.insert("at".into(), Store::now_ms().into());
                self.st.s.insert("cache".into(), Value::Object(cache));
                if !courses.is_empty() {
                    let cs: Vec<Value> = courses.iter().filter_map(|c| Some(json!({"id": c.get("id")?.to_string().trim_matches('"'), "name": c.get("name").and_then(|v| v.as_str()).unwrap_or("Class"), "end": c.pointer("/term/end_at").cloned().unwrap_or(Value::Null)}))).collect();
                    self.st.s.insert("courses".into(), Value::Array(cs));
                }
                self.st.save(); self.recompute();
                self.push_canvas(ctx);
            }
            Msg::Refreshed(Err(e)) => { self.busy = false; self.err = e; }
            Msg::OverrideId(id, ov) => { self.st.obj_mut("ovIds").insert(id, ov); self.st.save(); self.changed(ctx); }
            Msg::SyncGot(Ok((ver, theirs))) => self.sync_got(ver, theirs, ctx),
            Msg::SyncGot(Err(e)) => self.sync_fail(e),
            Msg::SyncPut(Ok(Some(_)), merged) => self.sync_done(merged),
            Msg::SyncPut(Ok(None), _) => { if self.sync_tries < 4 { self.sync_start(ctx); } else { self.sync_fail("Couldn't sync: too many changes at once. Will try again.".into()); } }
            Msg::SyncPut(Err(e), _) => self.sync_fail(e),
            Msg::CanvasPushed(sig) => { self.st.s.insert("canvasUp".into(), json!({"sig": sig, "at": Store::now_ms()})); self.st.save(); }
            Msg::Updated(Ok(v)) => { if desktop::window_visible() { self.updated = Some(v); } else { update::restart(); } }
            Msg::Updated(Err(_)) => {}
        }
    }

    fn toggle(&mut self, id: &str, title: &str, ctx: &egui::Context) {
        let on = !self.st.has("done", id);
        self.st.set_done(id, on); self.st.save(); self.recompute(); self.changed(ctx);
        if on { self.snack = Some(Snack { text: format!("Done: {title}"), undo: Some(id.into()), until: Instant::now() + Duration::from_secs(5) }); let c = ctx.clone(); std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(5100)); c.request_repaint(); }); }
        self.canvas_mark(id, on, ctx);
    }
    /// Also marks it done in Canvas's planner, when that setting is on (same as before).
    fn canvas_mark(&self, id: &str, on: bool, ctx: &egui::Context) {
        if !self.st.obj("ui").and_then(|u| u.get("syncCanvas")).and_then(|v| v.as_bool()).unwrap_or(true) { return; }
        let Some((typ, pid)) = id.split_once(':') else { return };
        if !["assignment", "quiz", "discussion_topic", "sub_assignment", "calendar_event", "assessment_request", "wiki_page"].contains(&typ) || !pid.chars().all(|c| c.is_ascii_digit()) { return; }
        let (base, ov, typ, pid, id) = (self.st.str("base"), self.st.obj("ovIds").and_then(|m| m.get(id)).cloned(), typ.to_string(), pid.to_string(), id.to_string());
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || { if let Ok(Some(o)) = canvas::write_override(&base, ov.as_ref(), &typ, &pid, on) { let _ = tx.send(Msg::OverrideId(id, o)); ctx.request_repaint(); } });
    }

    fn add_item(&mut self) -> Result<(), String> {
        let f = self.add.as_ref().unwrap();
        if f.title.trim().is_empty() { return Err("Give it a name.".into()); }
        let day = chrono::NaiveDate::parse_from_str(f.date.trim(), "%Y-%m-%d").map_err(|_| "Use a date like 2026-12-24.".to_string())?;
        let (h, m) = chrono::NaiveTime::parse_from_str(f.time.trim(), "%H:%M").map(|t| (chrono::Timelike::hour(&t), chrono::Timelike::minute(&t))).unwrap_or((23, 59));
        let due = model::at_time(day, h, m);
        let id = format!("manual:{}", Store::now_ms());
        let course = if f.course.is_empty() { "personal".to_string() } else { f.course.clone() };
        let cname = if course == "personal" { "Personal".to_string() } else { model::course_name(&self.st, &course) };
        let v = json!({"id": id, "type": "manual", "raw": f.title.trim(), "title": f.title.trim(), "course": course, "courseName": cname, "due": due.to_rfc3339(), "url": "", "submitted": false, "submittable": true});
        if f.test { self.st.obj_mut("kind").insert(id.clone(), "test".into()); }
        if let Some(Value::Array(a)) = self.st.s.get_mut("manual") { a.push(v); }
        self.st.save(); self.recompute();
        Ok(())
    }
}

fn fonts(ctx: &egui::Context) {
    let mut f = egui::FontDefinitions::default();
    let try_load = |paths: &[&str]| paths.iter().find_map(|p| std::fs::read(p).ok());
    let reg = try_load(&["C:\\Windows\\Fonts\\segoeui.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"]);
    let bold = try_load(&["C:\\Windows\\Fonts\\seguisb.ttf", "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"]);
    if let Some(r) = reg { f.font_data.insert("ui".into(), egui::FontData::from_owned(r).into()); f.families.get_mut(&FontFamily::Proportional).unwrap().insert(0, "ui".into()); }
    let mut bf = f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    if let Some(b) = bold { f.font_data.insert("uib".into(), egui::FontData::from_owned(b).into()); bf.insert(0, "uib".into()); }
    f.families.insert(FontFamily::Name("bold".into()), bf);
    ctx.set_fonts(f);
}
fn bold(size: f32) -> FontId { FontId::new(size, FontFamily::Name("bold".into())) }

fn open_url(u: &str) {
    if !u.starts_with("https://") { return; }
    #[cfg(windows)] { let _ = std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", u]).spawn(); }
    #[cfg(not(windows))] { let _ = std::process::Command::new("xdg-open").arg(u).spawn(); }
}

struct Pal { bg: Color32, side: Color32, card: Color32, hover: Color32, t1: Color32, t2: Color32, t3: Color32, line: Color32, acc: Color32, red: Color32 }
fn pal(dark: bool, acc: Color32) -> Pal {
    if dark { Pal { bg: hex("#18191c"), side: hex("#1f2024"), card: hex("#24262b"), hover: hex("#2c2f35"), t1: hex("#eceef2"), t2: hex("#b0b4bd"), t3: hex("#868b95"), line: hex("#34373e"), acc, red: hex("#ff8787") } }
    else { Pal { bg: hex("#f6f7f9"), side: hex("#eef0f3"), card: Color32::WHITE, hover: hex("#f1f3f6"), t1: hex("#16181d"), t2: hex("#4b5160"), t3: hex("#6b7180"), line: hex("#e3e6eb"), acc, red: hex("#c92a2a") } }
}

impl egui_software_backend::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _b: &mut egui_software_backend::SoftwareBackend) { self.draw(ui); }
    fn tick(&mut self, ctx: &egui::Context) { self.work(ctx); }
    /// Closing the window keeps CheckList in the tray (for reminders and sync), unless that's turned off.
    fn on_close_requested(&mut self, _ctx: &egui::Context) -> bool {
        let to_tray = self.st.obj("ui").and_then(|u| u.get("closeToTray")).and_then(|v| v.as_bool()).unwrap_or(true);
        if to_tray && desktop::tray_ok() { desktop::hide_main(); false } else { desktop::remove_tray(); true }
    }
    fn on_exit(&mut self, _ctx: &egui::Context) { desktop::remove_tray(); }
}

impl App {
    fn draw(&mut self, root: &mut egui::Ui) {
        let ctx = &root.ctx().clone();
        // Fonts load on the first frame and take effect from the next one.
        if !self.fonts_ready { fonts(ctx); self.fonts_ready = true; ctx.request_repaint(); return; }
        self.work(ctx);
        let theme = self.st.ui_str("theme");
        let dark = match theme.as_str() { "dark" => true, "light" => false, _ => ctx.style().visuals.dark_mode };
        let acc = { let a = self.st.ui_str("accent"); if a.starts_with('#') { hex(&a) } else { hex("#0f6cbd") } };
        let p = pal(dark, acc);
        // Colors and spacing are set only when they change: setting them every frame makes egui redraw nonstop.
        let key = format!("{dark}{acc:?}");
        if key != self.style_key {
            self.style_key = key;
            let mut vis = if dark { egui::Visuals::dark() } else { egui::Visuals::light() };
            vis.panel_fill = p.bg; vis.window_fill = p.card; vis.selection.bg_fill = acc; vis.hyperlink_color = acc;
            vis.widgets.inactive.corner_radius = CornerRadius::same(8); vis.widgets.hovered.corner_radius = CornerRadius::same(8); vis.widgets.active.corner_radius = CornerRadius::same(8);
            ctx.set_visuals(vis);
            ctx.style_mut(|s| { s.spacing.item_spacing = Vec2::new(8.0, 6.0); s.spacing.button_padding = Vec2::new(12.0, 6.0); s.text_styles.insert(egui::TextStyle::Body, FontId::proportional(14.5)); s.text_styles.insert(egui::TextStyle::Button, FontId::proportional(14.5)); });
        }
        if std::env::var_os("CHECKLIST_DEBUG_REPAINT").is_some() { eprintln!("frame {:?}", ctx.repaint_causes()); }
        if canvas::token().is_none() { self.setup(root, &p); return; }

        let view = self.view();
        egui::SidePanel::left("nav").exact_width(224.0).resizable(false).frame(egui::Frame::default().fill(p.side).inner_margin(egui::Margin::symmetric(12, 16))).show_inside(root, |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::hover());
                ui.painter().rect_filled(r, CornerRadius::same(6), acc);
                ui.painter().line_segment([r.left_center() + Vec2::new(6.0, 0.5), r.center() + Vec2::new(-1.0, 5.0)], Stroke::new(2.2, Color32::WHITE));
                ui.painter().line_segment([r.center() + Vec2::new(-1.0, 5.0), r.right_center() + Vec2::new(-5.0, -5.0)], Stroke::new(2.2, Color32::WHITE));
                ui.label(RichText::new("CheckList").font(bold(17.0)).color(p.t1));
            });
            ui.add_space(14.0);
            let counts = |k: Option<&str>| self.vis.iter().filter(|v| k.map_or(true, |k| v.k == k)).count();
            let nav: [(&str, &str, Option<usize>); 4] = [("today", "Today", None), ("upcoming", "Assignments", Some(counts(Some("hw")))), ("tests", "Tests", Some(counts(Some("test")))), ("all", "Everything", Some(counts(None)))];
            let mut go_to = None;
            for (v, label, n) in nav { if nav_item(ui, &p, label, n, view == v, None) { go_to = Some(v.to_string()); } }
            if !self.classes.is_empty() {
                ui.add_space(10.0); ui.label(RichText::new("Classes").size(12.5).color(p.t3)); ui.add_space(2.0);
                for (id, name) in self.classes.clone() { let v = format!("class:{id}"); if nav_item(ui, &p, &name, None, view == v, Some(hex(&model::color_for(&self.st, &id)))) { go_to = Some(v); } }
            }
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| { ui.label(RichText::new(format!("Native preview · v{VERSION}")).size(11.5).color(p.t3)); });
            if let Some(v) = go_to { self.go(&v); }
        });

        let mut toggle: Option<(String, String)> = None;
        egui::CentralPanel::default().frame(egui::Frame::default().fill(p.bg).inner_margin(egui::Margin { left: 32, right: 32, top: 22, bottom: 0 })).show_inside(root, |ui| {
            let (title, sub) = header_text(&self.st, &view, &self.vis);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new(&title).font(bold(30.0)).color(p.t1));
                    ui.label(RichText::new(&sub).size(13.5).color(p.t2));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let rb = ui.add_enabled(!self.busy, egui::Button::new(if self.busy { "Refreshing…" } else { "↻  Refresh" }).fill(p.card));
                    if rb.clicked() { self.refresh(ctx); }
                    if ui.add(egui::Button::new(RichText::new("+  New").color(Color32::WHITE)).fill(acc)).clicked() {
                        let t = Local::now().date_naive() + CDur::days(1);
                        let course = view.strip_prefix("class:").unwrap_or("").to_string();
                        self.add = Some(AddForm { title: String::new(), course, date: t.format("%Y-%m-%d").to_string(), time: "23:59".into(), test: view == "tests", err: String::new(), focused: false });
                    }
                    ui.add(egui::TextEdit::singleline(&mut self.search).hint_text("Search").desired_width(180.0));
                });
            });
            if !self.err.is_empty() {
                ui.add_space(8.0);
                egui::Frame::default().fill(if dark { hex("#3a1f22") } else { hex("#fdecec") }).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| { ui.label(RichText::new(&self.err).color(p.red)); });
            }
            if let Some(v) = self.updated.clone() {
                ui.add_space(8.0);
                egui::Frame::default().fill(p.card).stroke(Stroke::new(1.0, p.line)).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::symmetric(12, 6)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("CheckList {v} is ready.")).color(p.t1));
                        if ui.button("Restart now").clicked() { update::restart(); }
                        if ui.button("Later").clicked() { self.updated = None; }
                    });
                });
            }
            ui.add_space(12.0);
            let q = self.search.trim().to_lowercase();
            let vis: Vec<Vis> = self.vis.iter().filter(|v| q.is_empty() || v.it.title.to_lowercase().contains(&q) || model::course_name(&self.st, &v.it.course).to_lowercase().contains(&q)).cloned().collect();
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(980.0));
                for (head, red, items) in sections(&view, &vis) {
                    if items.is_empty() { continue; }
                    ui.add_space(6.0);
                    ui.horizontal(|ui| { ui.label(RichText::new(&head).font(bold(15.5)).color(if red { p.red } else { p.t1 })); ui.label(RichText::new(items.len().to_string()).size(13.0).color(p.t3)); });
                    ui.add_space(4.0);
                    egui::Frame::default().fill(p.card).corner_radius(CornerRadius::same(10)).stroke(Stroke::new(1.0, p.line)).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for (n, v) in items.iter().enumerate() {
                            match row(ui, &self.st, &p, v, n > 0) { RowHit::Check => toggle = Some((v.it.id.clone(), v.it.title.clone())), RowHit::Open => open_url(&v.it.url), RowHit::None => {} }
                        }
                    });
                    ui.add_space(14.0);
                }
                if vis.is_empty() {
                    ui.add_space(60.0);
                    ui.vertical_centered(|ui| { ui.label(RichText::new(if q.is_empty() { "You're all caught up" } else { "Nothing matches" }).font(bold(18.0)).color(p.t1)); ui.label(RichText::new(if self.busy { "Getting your assignments from Canvas…" } else { "Nothing to do here right now." }).color(p.t2)); });
                }
                ui.add_space(40.0);
            });
        });
        if let Some((id, t)) = toggle { self.toggle(&id, &t, ctx); }

        // Add your own
        let mut close_add = false;
        if self.add.is_some() {
            let classes = self.classes.clone();
            egui::Window::new("Add to your list").collapsible(false).resizable(false).anchor(Align2::CENTER_CENTER, Vec2::ZERO).show(ctx, |ui| {
                let f = self.add.as_mut().unwrap();
                let l = ui.label("What is it?");
                let te = ui.add(egui::TextEdit::singleline(&mut f.title).hint_text("Bio lab write-up").desired_width(320.0)).labelled_by(l.id);
                if !f.focused { te.request_focus(); f.focused = true; }
                ui.add_space(4.0); ui.label("Class");
                let cur = classes.iter().find(|c| c.0 == f.course).map(|c| c.1.clone()).unwrap_or_else(|| "Personal".into());
                egui::ComboBox::from_id_salt("cls").selected_text(cur).width(320.0).show_ui(ui, |ui| { ui.selectable_value(&mut f.course, String::new(), "Personal"); for (id, n) in &classes { ui.selectable_value(&mut f.course, id.clone(), n); } });
                ui.add_space(4.0);
                ui.horizontal(|ui| { ui.vertical(|ui| { let l = ui.label("Due date (year-month-day)"); ui.add(egui::TextEdit::singleline(&mut f.date).desired_width(170.0)).labelled_by(l.id); }); ui.vertical(|ui| { let l = ui.label("Time (24-hour)"); ui.add(egui::TextEdit::singleline(&mut f.time).desired_width(100.0)).labelled_by(l.id); }); });
                ui.checkbox(&mut f.test, "It's a test or quiz");
                if !f.err.is_empty() { ui.label(RichText::new(&f.err).color(hex("#c92a2a"))); }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.add(egui::Button::new(RichText::new("Add").color(Color32::WHITE)).fill(acc)).clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter)) { close_add = true; }
                    if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) { self.add = None; }
                });
            });
        }
        if close_add { match self.add_item() { Ok(()) => { self.add = None; self.changed(ctx); } Err(e) => if let Some(f) = self.add.as_mut() { f.err = e } } }

        // Undo bar
        let mut undo = None;
        if let Some(s) = &self.snack {
            if Instant::now() > s.until { self.snack = None; } else {
                egui::Area::new("snack".into()).anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -22.0)).show(ctx, |ui| {
                    egui::Frame::default().fill(if dark { hex("#eceef2") } else { hex("#25272d") }).corner_radius(CornerRadius::same(10)).inner_margin(egui::Margin::symmetric(16, 10)).show(ui, |ui| {
                        ui.horizontal(|ui| { ui.label(RichText::new(&s.text).color(if dark { hex("#16181d") } else { Color32::WHITE })); if let Some(id) = &s.undo { if ui.add(egui::Button::new(RichText::new("Undo").color(acc).strong()).frame(false)).clicked() { undo = Some(id.clone()); } } });
                    });
                });
            }
        }
        if let Some(id) = undo { self.st.set_done(&id, false); self.st.save(); self.recompute(); self.snack = None; self.canvas_mark(&id, false, ctx); }
    }
}

impl App {
    fn setup(&mut self, root: &mut egui::Ui, p: &Pal) {
        let ctx = &root.ctx().clone();
        egui::CentralPanel::default().frame(egui::Frame::default().fill(p.bg)).show_inside(root, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(70.0);
                ui.label(RichText::new("Welcome to CheckList").font(bold(28.0)).color(p.t1));
                ui.label(RichText::new("Your Canvas homework and tests as one to-do list.").color(p.t2));
                ui.add_space(24.0);
                egui::Frame::default().fill(p.card).corner_radius(CornerRadius::same(12)).stroke(Stroke::new(1.0, p.line)).inner_margin(egui::Margin::same(20)).show(ui, |ui| {
                    ui.set_width(440.0);
                    ui.label(RichText::new("1. In Canvas, go to Account → Settings → + New Access Token, name it CheckList, and copy it.").color(p.t2));
                    ui.add_space(10.0);
                    ui.label("Your school's Canvas address"); ui.add(egui::TextEdit::singleline(&mut self.setup_base).desired_width(f32::INFINITY));
                    ui.add_space(6.0);
                    ui.label("2. Paste the token here"); ui.add(egui::TextEdit::singleline(&mut self.setup_tok).password(true).hint_text("Access token").desired_width(f32::INFINITY));
                    if !self.setup_err.is_empty() { ui.label(RichText::new(&self.setup_err).color(p.red)); }
                    ui.add_space(10.0);
                    if ui.add(egui::Button::new(RichText::new("Connect").color(Color32::WHITE)).fill(p.acc).min_size(Vec2::new(120.0, 34.0))).clicked() {
                        let b = self.setup_base.trim().trim_end_matches('/').to_string();
                        if !b.starts_with("https://") { self.setup_err = "The address should start with https://".into(); }
                        else if self.setup_tok.trim().len() < 20 { self.setup_err = "Paste your whole access token.".into(); }
                        else if canvas::save_token(&self.setup_tok).is_err() { self.setup_err = "Couldn't save the token.".into(); }
                        else { self.st.s.insert("base".into(), b.into()); self.st.save(); self.setup_tok.clear(); self.refresh(ctx); }
                    }
                });
            });
        });
    }
}

fn header_text(st: &Store, view: &str, vis: &[Vis]) -> (String, String) {
    let at = st.s.get("cache").and_then(|c| c.get("at")).and_then(|v| v.as_i64());
    let upd = at.map(|t| { let m = (Store::now_ms() - t) / 60000; if m < 1 { "Updated just now".to_string() } else if m < 60 { format!("Updated {m} min ago") } else { format!("Updated {} hr ago", m / 60) } }).unwrap_or_default();
    let today = Local::now().format("%Y-%m-%d").to_string();
    match view {
        "today" => {
            let done = st.obj("log").and_then(|l| l.get(&today)).and_then(|v| v.as_i64()).unwrap_or(0);
            let left = vis.iter().filter(|v| v.over || model::day_diff(v.d) == 0).count() as i64;
            (Local::now().format("%A, %B %-d").to_string(), format!("{} · {}", if done + left == 0 { "Nothing due today".to_string() } else if left == 0 { "All done for today".to_string() } else { format!("{done} of {} done today", done + left) }, upd))
        }
        "upcoming" => ("Assignments".into(), upd), "tests" => ("Tests".into(), upd), "all" => ("Everything".into(), upd),
        v => (v.strip_prefix("class:").map(|c| model::course_name(st, c)).unwrap_or_else(|| "Today".into()), upd),
    }
}

/// Groups for each page. Today follows the earlier app: overdue, today, tomorrow; lists go by day.
fn sections(view: &str, vis: &[Vis]) -> Vec<(String, bool, Vec<Vis>)> {
    let pick = |f: &dyn Fn(&Vis) -> bool| vis.iter().filter(|v| f(v)).cloned().collect::<Vec<_>>();
    if view == "today" || view.is_empty() {
        let dd = |v: &Vis| model::day_diff(v.d);
        return vec![
            ("Overdue".into(), true, pick(&|v| v.over && v.k == "hw")),
            ("Missed tests".into(), true, pick(&|v| v.over && v.k == "test")),
            ("Tests today".into(), false, pick(&|v| !v.over && dd(v) == 0 && v.k == "test")),
            ("Due today".into(), false, pick(&|v| !v.over && dd(v) == 0 && v.k == "hw")),
            ("Due tomorrow".into(), false, pick(&|v| !v.over && dd(v) == 1)),
        ];
    }
    let inv = |v: &Vis| match view { "upcoming" => v.k == "hw", "tests" => v.k == "test", "all" => true, c => c.strip_prefix("class:").map_or(false, |c| v.it.course == c) };
    let items: Vec<Vis> = vis.iter().filter(|v| inv(v)).cloned().collect();
    let mut out: Vec<(String, bool, Vec<Vis>)> = vec![];
    let over: Vec<Vis> = items.iter().filter(|v| v.over).cloned().collect();
    if !over.is_empty() { out.push(("Overdue".into(), true, over)); }
    for v in items.into_iter().filter(|v| !v.over) {
        let h = model::day_name(v.d);
        match out.last_mut() { Some(last) if last.0 == h => last.2.push(v), _ => out.push((h, false, vec![v])) }
    }
    out
}

fn nav_item(ui: &mut egui::Ui, p: &Pal, label: &str, n: Option<usize>, sel: bool, dot: Option<Color32>) -> bool {
    let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
    let l = label.to_string(); resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, sel, &l));
    if sel || resp.hovered() { ui.painter().rect_filled(r, CornerRadius::same(8), if sel { p.card } else { p.hover }); }
    if sel { ui.painter().rect_filled(Rect::from_min_size(r.min + Vec2::new(0.0, 9.0), Vec2::new(3.0, 16.0)), CornerRadius::same(2), p.acc); }
    let mut x = r.min.x + 12.0;
    if let Some(c) = dot { ui.painter().circle_filled(Pos2::new(x + 5.0, r.center().y), 5.0, c); x += 18.0; }
    ui.painter().text(Pos2::new(x, r.center().y), Align2::LEFT_CENTER, label, if sel { bold(14.5) } else { FontId::proportional(14.5) }, if sel { p.t1 } else { p.t2 });
    if let Some(n) = n.filter(|n| *n > 0) { ui.painter().text(Pos2::new(r.max.x - 10.0, r.center().y), Align2::RIGHT_CENTER, n.to_string(), FontId::proportional(12.5), p.t3); }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

enum RowHit { None, Check, Open }
fn one_line(ui: &egui::Ui, text: &str, font: FontId, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, color);
    job.wrap = egui::text::TextWrapping { max_width: width.max(10.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    ui.painter().layout_job(job)
}
fn row(ui: &mut egui::Ui, st: &Store, p: &Pal, v: &Vis, divider: bool) -> RowHit {
    let w = ui.available_width();
    let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 60.0), Sense::click());
    let cc = hex(&model::color_for(st, &v.it.course));
    let painter = ui.painter_at(r);
    if resp.hovered() { painter.rect_filled(r.shrink(1.0), CornerRadius::same(9), p.hover); }
    if divider { painter.line_segment([Pos2::new(r.min.x + 56.0, r.min.y), Pos2::new(r.max.x, r.min.y)], Stroke::new(1.0, p.line)); }
    painter.rect_filled(Rect::from_min_size(Pos2::new(r.min.x, r.min.y + 10.0), Vec2::new(3.0, 40.0)), CornerRadius::same(2), cc);
    let c = Pos2::new(r.min.x + 30.0, r.center().y);
    let check_r = Rect::from_center_size(c, Vec2::splat(36.0));
    let ck = ui.interact(check_r, resp.id.with("ck"), Sense::click());
    let t_label = v.it.title.clone();
    ck.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Checkbox, true, format!("Check off {t_label}")));
    let t_label2 = v.it.title.clone();
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Open {t_label2}")));
    let over_check = ck.hovered();
    painter.circle_stroke(c, 10.0, Stroke::new(2.0, if over_check { p.acc } else { cc }));
    if over_check { painter.line_segment([c + Vec2::new(-4.5, 0.5), c + Vec2::new(-1.0, 4.0)], Stroke::new(2.0, p.acc)); painter.line_segment([c + Vec2::new(-1.0, 4.0), c + Vec2::new(5.0, -3.5)], Stroke::new(2.0, p.acc)); }
    let due = model::due_label(v.d);
    let due_g = one_line(ui, &if v.over { format!("Overdue · {}", model::day_name(v.d)) } else { due }, FontId::proportional(13.0), if v.over { p.red } else { p.t2 }, 220.0);
    let tx = r.min.x + 56.0; let tw = r.max.x - tx - due_g.size().x - 28.0;
    let title = if v.k == "test" { format!("{}  ·  Test", v.it.title) } else { v.it.title.clone() };
    painter.galley(Pos2::new(tx, r.min.y + 11.0), one_line(ui, &title, bold(15.0), p.t1, tw), p.t1);
    let cname = model::course_name(st, &v.it.course);
    painter.circle_filled(Pos2::new(tx + 4.0, r.min.y + 41.0), 4.0, cc);
    painter.galley(Pos2::new(tx + 14.0, r.min.y + 33.0), one_line(ui, &cname, FontId::proportional(13.0), p.t2, tw - 14.0), p.t2);
    painter.galley(Pos2::new(r.max.x - 16.0 - due_g.size().x, r.center().y - due_g.size().y / 2.0), due_g.clone(), p.t2);
    if ck.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { return RowHit::Check; }
    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !v.it.url.is_empty() { return RowHit::Open; }
    RowHit::None
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--uninstall") { desktop::uninstall(); return; }
    if desktop::already_running() { return; }
    if desktop::install_if_needed() { return; }
    // Started with Windows: stay in the tray until opened.
    let background = args.iter().any(|a| a == "--background");
    let cfg = egui_software_backend::SoftwareBackendAppConfiguration::new()
        .viewport_builder(egui::ViewportBuilder::default().with_title("CheckList").with_inner_size([1180.0, 780.0]).with_min_inner_size([560.0, 420.0]).with_visible(!background));
    if let Err(e) = egui_software_backend::run_app_with_software_backend(cfg, |ctx| App::with_store(&ctx, Store::load(), true)) { eprintln!("CheckList couldn't open its window: {e:?}"); }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{kittest::Queryable, Harness};

    fn sample_dir() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        let at = |days: i64, h: u32, m: u32| model::at_time(Local::now().date_naive() + CDur::days(days), h, m).to_rfc3339();
        let it = |i: u32, t: &str, c: &str, cn: &str, d: i64| json!({"id": format!("assignment:{i}"), "type": "assignment", "raw": t, "title": t, "course": c, "courseName": cn, "due": at(d, 23, 59), "url": "", "submitted": false, "submittable": true});
        let st = json!({"base": "https://example.instructure.com", "view": "today", "ui": {"theme": "light", "webOnly": 7}, "done": {},
            "cache": {"items": [it(1, "Gallery Walk", "77", "CERAMIC SCULPTURE - Lee", -2), it(2, "Rolling without Slipping", "55", "AP PHYSICS C MECH - Ross", 1), it(3, "7.1 Quiz", "33", "AP CALCULUS BC - Park", 3)], "anns": [{"id": "a1"}]},
            "pads": [{"id": "pad:x", "html": "<h1>Keep me</h1>"}]});
        std::fs::write(d.path().join("state.json"), st.to_string()).unwrap();
        std::fs::write(d.path().join("auth.txt"), "tok_xxxxxxxxxxxxxxxxxxxxxxxxxxxxxx").unwrap();
        d
    }

    #[test]
    fn check_off_undo_add_and_keep_other_settings() {
        let d = sample_dir();
        std::env::set_var("CHECKLIST_DIR", d.path());
        let ctx = egui::Context::default();
        let app = App::with_store(&ctx, Store::load(), false);
        let mut h = Harness::builder().with_size(Vec2::new(1180.0, 780.0)).build_ui_state(|ui, app: &mut App| app.draw(ui), app);
        h.run_steps(4);
        h.get_by_label("Check off Gallery Walk").click();
        h.run_steps(4);
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(d.path().join("state.json")).unwrap()).unwrap();
        assert!(saved["done"]["assignment:1"].is_i64(), "checked off and saved");
        assert_eq!(saved["ui"]["webOnly"], 7, "settings this version doesn't use are kept");
        assert_eq!(saved["pads"][0]["html"], "<h1>Keep me</h1>", "notes are kept");
        assert_eq!(saved["cache"]["anns"][0]["id"], "a1", "announcements are kept");
        assert!(h.query_by_label("Check off Gallery Walk").is_none(), "it leaves the list");
        h.get_by_label("Undo").click(); h.run_steps(4);
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(d.path().join("state.json")).unwrap()).unwrap();
        assert!(saved["done"].get("assignment:1").is_none(), "undo puts it back");
        assert!(h.query_by_label("Check off Gallery Walk").is_some());
        // Tests page and a class page
        h.get_by_label("Tests").click(); h.run_steps(4);
        assert!(h.query_by_label("Check off 7.1 Quiz").is_some() && h.query_by_label("Check off Gallery Walk").is_none());
        // add your own
        h.get_by_label("+  New").click(); h.run_steps(4);
        h.get_by_role_and_label(egui::accesskit::Role::TextInput, "What is it?").type_text("Buy M3 screws"); h.run_steps(4);
        h.get_by_label("Add").click(); h.run_steps(4);
        h.get_by_label("Everything").click(); h.run_steps(4);
        assert!(h.query_by_label("Check off Buy M3 screws").is_some(), "added item shows up");
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(d.path().join("state.json")).unwrap()).unwrap();
        assert_eq!(saved["manual"][0]["title"], "Buy M3 screws");
        assert_eq!(saved["kind"].as_object().unwrap().values().next().and_then(|v| v.as_str()), Some("test"), "added from Tests counts as a test");
    }

    #[test]
    fn titles_and_class_names_match_the_old_app() {
        assert_eq!(model::clean_title("7.1 Quiz (NR) [Period 3]"), "7.1 Quiz");
        assert_eq!(model::clean_title("— Unit Four - Progress Check MC —"), "Unit Four - Progress Check MC");
        let st = Store::load();
        assert_eq!(model::short_course(&st, "1", "AP CALCULUS BC - Park"), "AP Calc BC");
        assert_eq!(model::short_course(&st, "2", "CERAMIC SCULPTURE - Lee"), "Ceramic Sculpture");
        assert_eq!(model::short_course(&st, "3", "Spanish 4 (2026) S1"), "Spanish 4");
        assert!(model::is_test_name("5.1-5.7 Test") && !model::is_test_name("Gallery Walk"));
    }
}

#![cfg_attr(windows, windows_subsystem = "windows")]
//! CheckList, native edition: Canvas homework as a to-do list, without a browser engine inside.
mod canvas;
mod checky;
mod desktop;
mod docs;
mod fetch;
mod pages;
mod settings;
mod model;
mod remind;
mod sched;
mod state;
mod sync;
mod theme;
mod ui;
mod update;
mod waker;

use chrono::Local;
#[cfg(test)]
use chrono::Duration as CDur;
use egui::{self, Color32, Vec2};
use model::Vis;
use std::collections::HashMap;
use serde_json::{json, Value};
use state::Store;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

const VERSION: &str = env!("CARGO_PKG_VERSION");


enum Msg {
    Refreshed(Box<Result<fetch::Bundle, String>>),
    SyncSetup(Result<Option<sync::Cfg>, String>),
    Ask(Result<String, String>),
    OverrideId(String, Value),
    SyncGot(Result<(i64, Option<Value>), String>),
    SyncPut(Result<Option<i64>, String>, Value),
    CanvasPushed(String),
    Updated(Result<String, String>),
}

/// What Undo puts back.
#[derive(Clone)]
enum Undo { Done(String), DoneMany(Vec<String>), Hidden(String), Deleted(usize, Value) }

struct Snack { text: String, undo: Option<Undo>, until: Instant }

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
    // drawing
    names: HashMap<String, (String, Color32)>,
    details: Option<String>,
    det: ui::DetailEdit,
    leaving: Vec<(Vis, Instant)>,
    drag: Option<ui::Drag>,
    plan_week: i64,
    set: ui::SettingsEdit,
    ctx: Option<egui::Context>,
    mod_cache: Option<(Instant, Value)>,
    has_token: bool,
    timer_open: bool,
    checky_open: bool,
    checky: checky::Chat,
    pad: pages::PadEdit,
    pad_prev: Option<Vec2>,
    started: Instant,
    doc_win: Option<docs::DocWin>,
    doc_queue: Vec<String>,
    doc_cur: Option<(String, Instant)>,
    doc_visible: bool,
    doc_last: Option<Instant>,
    waker: waker::Waker,
}

impl App {
    fn with_store(ctx: &egui::Context, st: Store, go_online: bool) -> Self {
        let (tx, rx) = channel();
        let base = st.str("base");
        let mut a = App { st, vis: vec![], classes: vec![], tx, rx, busy: false, err: String::new(), last_refresh: Instant::now(), snack: None, add: None, setup_base: base, setup_tok: String::new(), setup_err: String::new(), search: String::new(), fonts_ready: false, style_key: String::new(),
            online: go_online, sync_cfg: if go_online { sync::cfg() } else { None }, syncing: false, sync_tries: 0, last_sync: Instant::now() - Duration::from_secs(3600), sync_soon: None,
            last_remind: Instant::now() - Duration::from_secs(60), last_update_check: None, updated: None, tray_ready: false,
            names: HashMap::new(), details: None, det: Default::default(), leaving: vec![], drag: None, plan_week: 0, set: Default::default(),
            ctx: Some(ctx.clone()), mod_cache: None, has_token: canvas::token().is_some(), timer_open: false, checky_open: false, checky: Default::default(), pad: Default::default(), pad_prev: None,
            started: Instant::now(), doc_win: None, doc_queue: vec![], doc_cur: None, doc_visible: false, doc_last: None, waker: waker::Waker::new(if go_online { Some(ctx.clone()) } else { None }) };
        a.recompute();
        // For screenshots in tests: open a panel at start (only with a test data folder).
        if std::env::var_os("CHECKLIST_DIR").is_some() {
            if let Some(id) = std::env::var_os("CHECKLIST_OPEN") { a.open_details(&id.to_string_lossy()); }
            a.checky_open = std::env::var_os("CHECKLIST_CHECKY").is_some();
            a.timer_open = std::env::var_os("CHECKLIST_FOCUS").is_some();
        }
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
        self.timer_check(ctx);
        self.docs_tick(ctx);
        if desktop::take_hotkey() { self.open_add(); ctx.request_repaint(); }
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
        let _ = ctx; self.waker.wake_in(3200);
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
    fn recompute(&mut self) {
        self.vis = model::visible(&self.st);
        self.classes = model::real_classes(&self.st);
        self.names = model::course_ids(&self.st).into_iter().map(|id| { let n = model::course_name(&self.st, &id); let c = theme::hex(&model::color_for(&self.st, &id)); (id, (n, c)) }).collect();
        self.names.insert("personal".into(), ("Personal".into(), theme::hex("#868e96")));
    }
    fn cname(&self, id: &str) -> String { self.names.get(id).map(|x| x.0.clone()).unwrap_or_else(|| model::course_name(&self.st, id)) }
    fn ccolor(&self, id: &str) -> Color32 { self.names.get(id).map(|x| x.1).unwrap_or(theme::hex("#868e96")) }
    fn ui_bool(&self, k: &str, d: bool) -> bool { self.st.obj("ui").and_then(|u| u.get(k)).and_then(|v| v.as_bool()).unwrap_or(d) }
    fn set_ui(&mut self, k: &str, v: Value, ctx: &egui::Context) { self.st.obj_mut("ui").insert(k.into(), v); self.st.save(); self.style_key.clear(); self.recompute(); self.changed(ctx); }
    /// Save, recount, and sync soon: after any change the person makes.
    fn commit(&mut self, ctx: &egui::Context) { self.st.save(); self.recompute(); self.changed(ctx); }
    fn snack(&mut self, text: String, undo: Option<Undo>, ctx: &egui::Context) {
        self.snack = Some(Snack { text, undo, until: Instant::now() + Duration::from_secs(5) });
        let _ = ctx; self.waker.wake_in(5100);
    }
    fn view(&self) -> String { let v = self.st.str("view"); if v.is_empty() { "today".into() } else { v } }
    fn go(&mut self, v: &str) { self.st.s.insert("view".into(), v.into()); self.st.save(); }

    fn refresh(&mut self, ctx: &egui::Context) {
        if self.busy || canvas::token().is_none() { return; }
        self.busy = true; self.last_refresh = Instant::now();
        let known_tests: Vec<(String, String, String)> = model::all_items(&self.st).into_iter().filter(|i| i.typ == "doc" || i.typ == "manual").map(|i| (i.id, i.course, i.raw)).collect();
        let ask = fetch::Ask {
            base: self.st.str("base"), missing: self.st.num("missingDays", 14), ahead: self.st.num("aheadDays", 14), sync_canvas: self.ui_bool("syncCanvas", true),
            hidden_classes: self.st.obj("hiddenClasses").map(|m| m.keys().cloned().collect()).unwrap_or_default(),
            mod_raw: self.mod_cache.as_ref().filter(|m| m.0.elapsed() < Duration::from_secs(45 * 60)).map(|m| m.1.clone()),
            known_tests, want_me: self.st.s.get("cache").and_then(|c| c.get("me")).is_none(),
        };
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || { let r = fetch::run(ask); let _ = tx.send(Msg::Refreshed(Box::new(r))); ctx.request_repaint(); });
    }

    fn got(&mut self, m: Msg, ctx: &egui::Context) {
        match m {
            Msg::Refreshed(r) => match *r {
                Ok(b) => { self.busy = false; self.err.clear(); self.got_canvas(b, ctx); }
                Err(e) => { self.busy = false; self.err = e; }
            },
            Msg::OverrideId(id, ov) => { self.st.obj_mut("ovIds").insert(id, ov); self.st.save(); self.changed(ctx); }
            Msg::SyncGot(Ok((ver, theirs))) => self.sync_got(ver, theirs, ctx),
            Msg::SyncGot(Err(e)) => self.sync_fail(e),
            Msg::SyncPut(Ok(Some(_)), merged) => self.sync_done(merged),
            Msg::SyncPut(Ok(None), _) => { if self.sync_tries < 4 { self.sync_start(ctx); } else { self.sync_fail("Couldn't sync: too many changes at once. Will try again.".into()); } }
            Msg::SyncPut(Err(e), _) => self.sync_fail(e),
            Msg::CanvasPushed(sig) => { self.st.s.insert("canvasUp".into(), json!({"sig": sig, "at": Store::now_ms()})); self.st.save(); }
            Msg::Updated(Ok(v)) => { if desktop::window_visible() { self.updated = Some(v); } else { update::restart(); } }
            Msg::Updated(Err(_)) => {}
            Msg::SyncSetup(Ok(Some(c))) => { self.sync_cfg = Some(c); self.set.msg = "Sync is on.".into(); self.set.msg_err = false; self.set.code.clear(); self.sync_soon = Some(Instant::now()); self.sync_tries = 0; self.sync_start(ctx); }
            Msg::SyncSetup(Ok(None)) => { self.set.msg = "Done. Your phone can read Canvas now.".into(); self.set.msg_err = false; }
            Msg::SyncSetup(Err(e)) => { self.set.msg = e; self.set.msg_err = true; }
            Msg::Ask(r) => self.checky_got(r, ctx),
        }
    }

    fn toggle(&mut self, id: &str, title: &str, ctx: &egui::Context) {
        let on = !self.st.has("done", id);
        // The row stays a moment to show the check mark and the line through it.
        if on { if let Some(v) = self.vis.iter().find(|v| v.it.id == id).cloned() { self.leaving.push((v, Instant::now())); ctx.request_repaint(); } }
        self.st.set_done(id, on); self.commit(ctx);
        if on { self.snack(format!("Done: {title}"), Some(Undo::Done(id.into())), ctx); }
        self.canvas_mark(id, on, ctx);
    }
    fn undo(&mut self, u: Undo, ctx: &egui::Context) {
        match u {
            Undo::Done(id) => { self.st.set_done(&id, false); self.leaving.retain(|l| l.0.it.id != id); self.canvas_mark(&id, false, ctx); }
            Undo::DoneMany(ids) => { for id in ids { self.st.set_done(&id, false); self.canvas_mark(&id, false, ctx); } }
            Undo::Hidden(id) => { self.st.obj_mut("hidden").remove(&id); }
            Undo::Deleted(i, v) => { if let Some(Value::Array(a)) = self.st.s.get_mut("manual") { a.insert(i.min(a.len()), v); } }
        }
        self.snack = None; self.commit(ctx);
    }
    fn hide(&mut self, id: &str, title: &str, ctx: &egui::Context) {
        self.st.obj_mut("hidden").insert(id.into(), Store::now_ms().into());
        if self.details.as_deref() == Some(id) { self.details = None; }
        self.commit(ctx); self.snack(format!("Hidden: {title}"), Some(Undo::Hidden(id.into())), ctx);
    }
    fn delete_manual(&mut self, id: &str, title: &str, ctx: &egui::Context) {
        let Some(Value::Array(a)) = self.st.s.get_mut("manual") else { return };
        let Some(i) = a.iter().position(|m| m.get("id").and_then(|v| v.as_str()) == Some(id)) else { return };
        let was = a.remove(i);
        if self.details.as_deref() == Some(id) { self.details = None; }
        self.commit(ctx); self.snack(format!("Deleted: {title}"), Some(Undo::Deleted(i, was)), ctx);
    }
    fn set_plan(&mut self, id: &str, day: Option<String>, ctx: &egui::Context) {
        match day { Some(d) => { self.st.obj_mut("plan").insert(id.into(), d.into()); } None => { self.st.obj_mut("plan").remove(id); } }
        self.commit(ctx);
    }
    fn set_kind(&mut self, id: &str, k: &str, ctx: &egui::Context) { self.st.obj_mut("kind").insert(id.into(), k.into()); self.commit(ctx); }
    /// A new due date: for your own items it's the item's date; for Canvas items it's an override you can reset.
    fn set_due(&mut self, id: &str, at: Option<chrono::DateTime<Local>>, ctx: &egui::Context) {
        let manual = self.st.s.get_mut("manual").and_then(|v| v.as_array_mut()).and_then(|a| a.iter_mut().find(|m| m.get("id").and_then(|v| v.as_str()) == Some(id)));
        match (manual, at) {
            (Some(m), Some(at)) => { m["due"] = at.to_rfc3339().into(); }
            (None, Some(at)) => { self.st.obj_mut("dueOverride").insert(id.into(), at.to_rfc3339().into()); }
            (_, None) => { self.st.obj_mut("dueOverride").remove(id); }
        }
        self.commit(ctx);
    }
    fn set_alarm(&mut self, id: &str, at: Option<chrono::DateTime<Local>>, ctx: &egui::Context) {
        match at {
            Some(at) => {
                let it = model::all_items(&self.st).into_iter().find(|i| i.id == id);
                let v = json!({"at": at.to_rfc3339(), "title": it.as_ref().map(|i| i.title.clone()).unwrap_or_else(|| "Alarm".into()), "course": it.as_ref().map(|i| self.cname(&i.course)).unwrap_or_default()});
                self.st.obj_mut("alarms").insert(id.into(), v);
                let when = format!("Rings {} at {}", model::day_name(at).to_lowercase().replace("today", "today"), at.format("%-I:%M %p"));
                self.commit(ctx); self.snack(when, None, ctx);
            }
            None => { self.st.obj_mut("alarms").remove(id); self.commit(ctx); }
        }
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
        let day = chrono::NaiveDate::parse_from_str(f.date.trim(), "%Y-%m-%d").map_err(|_| "Pick a day.".to_string())?;
        let (h, m) = if f.time.trim().is_empty() { (23, 59) } else { model::parse_clock(&f.time).ok_or_else(|| "Use a time like 3:30 PM, or leave it empty.".to_string())? };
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

fn open_url(u: &str) {
    if !u.starts_with("https://") { return; }
    #[cfg(windows)] { let _ = std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", u]).spawn(); }
    #[cfg(not(windows))] { let _ = std::process::Command::new("xdg-open").arg(u).spawn(); }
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


fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--uninstall") { desktop::uninstall(); return; }
    if desktop::already_running() { return; }
    if desktop::install_if_needed() { return; }
    // Started with Windows: stay in the tray until opened.
    let background = args.iter().any(|a| a == "--background");
    let cfg = egui_software_backend::SoftwareBackendAppConfiguration::new()
        .viewport_builder(egui::ViewportBuilder::default().with_title("CheckList").with_inner_size([1180.0, 780.0]).with_min_inner_size([560.0, 420.0]).with_visible(!background));
    if let Err(e) = egui_software_backend::run_app_with_software_backend(cfg, |ctx| App::with_store(&ctx, Store::load(), std::env::var_os("CHECKLIST_OFFLINE").is_none())) { eprintln!("CheckList couldn't open its window: {e:?}"); }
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
        h.get_by_label("New").click(); h.run_steps(4);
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

    fn saved(d: &tempfile::TempDir) -> Value { serde_json::from_str(&std::fs::read_to_string(d.path().join("state.json")).unwrap()).unwrap() }

    /// Walks through the app like a person would: every page, details, steps, plan, alarm, notes, settings.
    #[test]
    fn use_the_app_like_a_person() {
        let d = sample_dir();
        std::env::set_var("CHECKLIST_DIR", d.path());
        let ctx = egui::Context::default();
        let app = App::with_store(&ctx, Store::load(), false);
        let mut h = Harness::builder().with_size(Vec2::new(1180.0, 780.0)).build_ui_state(|ui, app: &mut App| app.draw(ui), app);
        h.run_steps(4);
        for page in ["Plan", "Notes", "Assignments", "Tests", "Everything", "Announcements", "Grades", "Settings", "Today"] { h.get_by_label(page).click(); h.run_steps(4); }
        // details
        h.get_by_label("Open Rolling without Slipping").click(); h.run_steps(4);
        h.get_by_label("Test or quiz").click(); h.run_steps(4);
        assert_eq!(saved(&d)["kind"]["assignment:2"], "test", "type changed");
        h.get_by_label("Tomorrow").click(); h.run_steps(4);
        assert!(saved(&d)["plan"]["assignment:2"].is_string(), "planned");
        h.get_by_label("Tonight 8 PM").click(); h.run_steps(4);
        assert!(saved(&d)["alarms"]["assignment:2"]["at"].is_string(), "alarm set");
        h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Steps").click(); h.run_steps(2);
        h.get_by_role_and_label(egui::accesskit::Role::TextInput, "Steps").type_text("read the notes"); h.run_steps(2);
        h.key_press(egui::Key::Enter); h.run_steps(4);
        assert_eq!(saved(&d)["notes"]["assignment:2"]["subs"][0]["t"], "read the notes", "step added");
        h.get_by_label("Close details").click(); h.run_steps(4);
        // notes page keeps the old note and saves edits as html
        h.get_by_label("Notes").click(); h.run_steps(4);
        h.get_by_label("New note").click(); h.run_steps(4);
        assert_eq!(saved(&d)["pads"].as_array().unwrap().len(), 2, "a new note");
        // settings
        h.get_by_label("Settings").click(); h.run_steps(4);
        h.get_by_label("Light").click(); h.run_steps(4);
        assert_eq!(saved(&d)["ui"]["look"], "light");
        h.get_by_label("Compact").click(); h.run_steps(4);
        h.get_by_label("Today").click(); h.run_steps(4);
        assert!(h.query_by_label("Check off Rolling without Slipping").is_some(), "still on Today in compact rows");
        assert_eq!(saved(&d)["pads"][1]["html"], "<h1>Keep me</h1>", "old note untouched");
    }
}
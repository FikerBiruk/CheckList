//! Checky: questions about your own schoolwork, answered by the CheckList server's AI, with the
//! same context and actions as the earlier app ({{done | …}}, {{add | …}}, and so on).
use crate::fetch::score_text;
use crate::model;
use crate::state::Store;
use crate::theme::{self, alpha, hand, note, note_b, plain, Pal};
use crate::ui::{chip, icon_btn, ic_close, ic_spark, P};
use crate::{sync, App, Msg};
use chrono::{Duration as CDur, Local, NaiveDate};
use egui::{self, Align2, Color32, CornerRadius, Pos2, Sense, Stroke, Ui, Vec2};
use regex::Regex;
use serde_json::{json, Value};
use std::sync::OnceLock;

#[derive(Default)]
pub struct Chat { pub log: Vec<Line>, pub busy: bool, pub input: String, pub scroll_end: bool }
pub struct Line { pub me: bool, pub text: String, pub err: bool, pub acts: Vec<Act>, pub left: Option<i64> }
pub struct Act { pub kind: String, pub id: Option<String>, pub was: Value, pub ok: bool, pub text: String, pub undone: bool }

fn act_re() -> &'static Regex { static R: OnceLock<Regex> = OnceLock::new(); R.get_or_init(|| Regex::new(r"(?i)\{\{\s*(add|done|undone|timer|alarm|hide)\s*\|([^{}]*)\}\}").unwrap()) }
const SUGG: [&str; 4] = ["What homework do I have for chapter 6?", "What's due tomorrow?", "Do I have any tests this week?", "What did I get on my last quiz?"];

impl App {
    pub fn checky_panel(&mut self, root: &mut Ui, p: &Pal) {
        let ctx = root.ctx().clone();
        let mut close = false;
        let mut send: Option<String> = None;
        let mut open_item: Option<String> = None;
        let mut toggle_item: Option<String> = None;
        let mut undo: Option<(usize, usize)> = None;
        egui::Panel::right("checky").exact_size(400.0).resizable(false).frame(egui::Frame::default().fill(p.sheet).stroke(Stroke::new(1.0, p.sheet_line)).inner_margin(egui::Margin { left: 18, right: 16, top: 14, bottom: 14 })).show_inside(root, |ui| {
            ui.horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
                ui.painter().circle_filled(r.center(), 14.0, p.ink);
                ic_spark(ui.painter(), r.center(), 14.0, p.on_ink);
                ui.label(egui::RichText::new("Checky").font(hand(30.0)).color(p.t1));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icon_btn(ui, p, "Close Checky", ic_close).clicked() { close = true; }
                    if !self.checky.log.is_empty() && !self.checky.busy && chip(ui, p, "New chat", false).clicked() { self.checky.log.clear(); }
                });
            });
            ui.add_space(6.0);
            let bottom_h = 96.0;
            egui::ScrollArea::vertical().id_salt("checkyscroll").auto_shrink([false, false]).max_height(ui.available_height() - bottom_h).stick_to_bottom(true).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 10.0;
                if self.sync_cfg.is_none() {
                    ui.label(egui::RichText::new("Checky uses the CheckList server, so it needs sync turned on. Sync is free and keeps your list on your phone too.").font(note(15.0)).color(p.t2));
                    if chip(ui, p, "Go to sync settings", true).clicked() { self.go("settings"); close = true; }
                } else if self.checky.log.is_empty() {
                    ui.label(egui::RichText::new("Ask anything about your schoolwork, like what's in a chapter's homework check or what's due this week.").font(note(15.0)).color(p.t2));
                    for q in SUGG { if chip(ui, p, q, false).clicked() { send = Some(q.into()); } }
                }
                for (mi, m) in self.checky.log.iter().enumerate() {
                    if m.me {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                            egui::Frame::default().fill(alpha(p.ink, 34)).corner_radius(CornerRadius::same(12)).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| { ui.set_max_width(290.0); ui.add(egui::Label::new(egui::RichText::new(&m.text).font(plain(14.5)).color(p.t1)).wrap()); });
                        });
                        continue;
                    }
                    if m.err { ui.label(egui::RichText::new(&m.text).font(note(14.5)).color(p.red)); continue; }
                    let body = act_re().replace_all(&m.text, "").to_string();
                    for line in body.lines() {
                        let t = line.trim();
                        if t.is_empty() { continue; }
                        let bullet = Regex::new(r"^(?:(?:[-*•]|\d+[.)])\s+)+").unwrap();
                        let is_b = bullet.is_match(t);
                        let t = bullet.replace(t, "").to_string();
                        let t = t.trim_start_matches('#').trim().to_string();
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 3.0;
                            if is_b { ui.label(egui::RichText::new("•").font(plain(14.5)).color(p.ink)); }
                            // [[item]] links become check-off-able chips
                            let mut rest = t.as_str();
                            while let Some(a) = rest.find("[[") {
                                let Some(b) = rest[a..].find("]]") else { break };
                                rich(ui, &rest[..a], p);
                                let name = &rest[a + 2..a + b];
                                match self.find_item(name) {
                                    Some(it) => {
                                        let dn = self.st.has("done", &it.id) || it.submitted;
                                        let (r, ck) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
                                        let l = format!("{}: {}", if dn { "Mark not done" } else { "Mark done" }, it.title);
                                        ck.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Checkbox, true, &l));
                                        theme::sketch_box(ui.painter(), r.center(), 13.0, theme::seed_of(&it.id), if ck.hovered() { p.ink } else { p.t2 }, if dn { 1.0 } else { 0.0 }, p.green);
                                        if ck.clicked() { toggle_item = Some(it.id.clone()); }
                                        let lr = ui.add(egui::Label::new(egui::RichText::new(name.trim_start_matches("HW:").trim()).font(note_b(14.5)).color(if dn { p.t3 } else { p.ink }).strikethrough_if(dn)).sense(Sense::click()));
                                        if lr.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { open_item = Some(it.id.clone()); }
                                    }
                                    None => { ui.label(egui::RichText::new(name).font(note_b(14.5)).color(p.t1)); }
                                }
                                rest = &rest[a + b + 2..];
                            }
                            rich(ui, rest, p);
                        });
                    }
                    for (ai, a) in m.acts.iter().enumerate() {
                        egui::Frame::default().fill(if a.ok { alpha(p.green, 28) } else { alpha(p.red, 24) }).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(egui::RichText::new(&a.text).font(note(14.0)).color(if a.undone { p.t3 } else { p.t1 }).strikethrough_if(a.undone));
                                if a.ok && !a.undone && ui.add(egui::Button::new(egui::RichText::new("Undo").font(note_b(14.0)).color(p.ink)).frame(false)).clicked() { undo = Some((mi, ai)); }
                            });
                        });
                    }
                    if let Some(l) = m.left.filter(|l| *l <= 5) { ui.label(egui::RichText::new(format!("{l} question{} left today", if l == 1 { "" } else { "s" })).font(note(12.5)).color(p.t3)); }
                }
                if self.checky.busy {
                    let t = ui.input(|i| i.time) as f32;
                    let (r, _) = ui.allocate_exact_size(Vec2::new(60.0, 20.0), Sense::hover());
                    for k in 0..3 { let y = (t * 5.0 + k as f32 * 0.8).sin() * 3.0; ui.painter().circle_filled(Pos2::new(r.left() + 10.0 + k as f32 * 14.0, r.center().y + y), 4.0, alpha(p.ink, 180)); }
                    self.waker.wake_in(80);
                }
            });
            ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                let can = self.sync_cfg.is_some() && !self.checky.busy;
                ui.horizontal(|ui| {
                    let qid = egui::Id::new("checkyq");
                    let enter = ui.memory(|m| m.has_focus(qid)) && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift);
                    let te = ui.add_enabled(self.sync_cfg.is_some(), egui::TextEdit::multiline(&mut self.checky.input).id(qid).hint_text("Ask Checky…").desired_rows(2).desired_width(ui.available_width() - 70.0).return_key(egui::KeyboardShortcut::new(egui::Modifiers::SHIFT, egui::Key::Enter)));
                    if enter { self.checky.input = self.checky.input.trim_end_matches('\n').to_string(); }
                    if (ui.add_enabled(can, egui::Button::new("Ask")).clicked() || enter) && can { send = Some(self.checky.input.clone()); }
                    if self.checky.log.is_empty() && self.sync_cfg.is_some() { te.request_focus(); }
                });
            });
        });
        if let Some(q) = send { self.ask(q.trim().to_string(), &ctx); }
        if let Some(id) = toggle_item { let t = model::all_items(&self.st).into_iter().find(|i| i.id == id).map(|i| i.title).unwrap_or_default(); self.toggle(&id, &t, &ctx); }
        if let Some(id) = open_item { self.open_details(&id); }
        if let Some((mi, ai)) = undo { self.checky_undo(mi, ai, &ctx); }
        if close || (ctx.input(|i| i.key_pressed(egui::Key::Escape)) && self.details.is_none()) { self.checky_open = false; }
    }

    fn ask(&mut self, q: String, ctx: &egui::Context) {
        if q.is_empty() || self.checky.busy { return; }
        let Some(cfg) = self.sync_cfg.clone() else { return };
        let history: Vec<Value> = self.checky.log.iter().filter(|m| !m.err).rev().take(6).collect::<Vec<_>>().into_iter().rev().map(|m| json!({"role": if m.me { "user" } else { "assistant" }, "content": m.text})).collect();
        let prior: String = self.checky.log.iter().filter(|m| m.me).map(|m| m.text.clone()).collect::<Vec<_>>().join(" ");
        let context = self.ask_context(&format!("{q} {prior}"));
        self.checky.log.push(Line { me: true, text: q.clone(), err: false, acts: vec![], left: None });
        self.checky.busy = true; self.checky.input.clear();
        let body = json!({"question": q, "context": context, "history": history}).to_string();
        let (tx, c) = (self.tx.clone(), ctx.clone());
        std::thread::spawn(move || {
            let (st, resp) = sync::srv(&cfg, "POST", "ask", Some(&body));
            let j: Value = serde_json::from_str(&resp).unwrap_or(Value::Null);
            let r = if st == 200 { Ok(j.to_string()) } else { Err(j["error"].as_str().map(String::from).unwrap_or_else(|| match st { 0 => "You're offline. Try again when you're connected.".into(), 404 => "Checky isn't on the server yet. Try again in a few minutes.".into(), s => format!("Checky had a problem ({s}). Try again.") })) };
            let _ = tx.send(Msg::Ask(r)); c.request_repaint();
        });
    }

    pub fn checky_got(&mut self, r: Result<String, String>, ctx: &egui::Context) {
        self.checky.busy = false;
        match r {
            Ok(j) => {
                let j: Value = serde_json::from_str(&j).unwrap_or(Value::Null);
                let answer = j["answer"].as_str().unwrap_or("").to_string();
                let acts = self.run_acts(&answer, ctx);
                self.checky.log.push(Line { me: false, text: answer, err: false, acts, left: j["left"].as_i64() });
            }
            Err(e) => self.checky.log.push(Line { me: false, text: e, err: true, acts: vec![], left: None }),
        }
    }

    /// Finds an item by the name Checky wrote.
    fn find_item(&self, name: &str) -> Option<model::Item> {
        let n = name.trim().trim_start_matches("HW:").trim().to_lowercase();
        let its: Vec<model::Item> = model::all_items(&self.st).into_iter().filter(|i| !self.st.has("hidden", &i.id)).collect();
        its.iter().find(|i| i.title.to_lowercase() == n).or_else(|| its.iter().find(|i| i.raw.to_lowercase() == n))
            .or_else(|| if n.len() > 5 { its.iter().find(|i| i.title.to_lowercase().contains(&n) || (i.title.len() > 6 && n.contains(&i.title.to_lowercase()))) } else { None }).cloned()
    }

    fn run_acts(&mut self, text: &str, ctx: &egui::Context) -> Vec<Act> {
        let mut acts = vec![];
        let caps: Vec<(String, Vec<String>)> = act_re().captures_iter(text).take(20).map(|c| (c[1].to_lowercase(), c[2].split('|').map(|x| x.trim().to_string()).collect())).collect();
        for (k, a) in caps {
            let a0 = a.first().cloned().unwrap_or_default();
            match k.as_str() {
                "add" => {
                    if a0.is_empty() { continue; }
                    let course = a.get(1).filter(|c| !c.is_empty() && !["none", "personal", "-"].contains(&c.to_lowercase().as_str())).and_then(|c| self.match_class(c)).unwrap_or_else(|| "personal".into());
                    let due = a.get(2).and_then(|w| when(w)).unwrap_or_else(|| model::at_time(Local::now().date_naive() + CDur::days(1), 23, 59));
                    let id = format!("manual:{}{}", Store::now_ms(), acts.len());
                    let v = json!({"id": id, "type": "manual", "raw": a0, "title": a0, "course": course, "courseName": self.cname(&course), "due": due.to_rfc3339(), "url": "", "submitted": false, "submittable": true});
                    if let Some(Value::Array(m)) = self.st.s.get_mut("manual") { m.push(v); }
                    let test = a.get(3).map_or(false, |x| Regex::new(r"(?i)test|quiz|exam").unwrap().is_match(x));
                    self.st.obj_mut("kind").insert(id.clone(), if test { "test" } else { "hw" }.into());
                    acts.push(Act { kind: k, id: Some(id), was: Value::Null, ok: true, text: format!("Added {a0}, {}, due {}", self.cname(&course), model::due_label(due)), undone: false });
                }
                "timer" => {
                    let min = a0.parse::<f64>().unwrap_or(25.0).round().clamp(1.0, 240.0);
                    let it = a.get(1).filter(|s| !s.is_empty()).and_then(|n| self.find_item(n));
                    self.start_timer(min, it.as_ref().map(|i| i.id.clone()), ctx);
                    acts.push(Act { kind: k, id: None, was: Value::Null, ok: true, text: format!("Timer started: {min} min{}", it.map(|i| format!(" for {}", i.title)).unwrap_or_default()), undone: false });
                }
                _ => {
                    let Some(it) = self.find_item(&a0) else { acts.push(Act { kind: k, id: None, was: Value::Null, ok: false, text: format!("Couldn't find \"{a0}\" in your list"), undone: false }); continue };
                    match k.as_str() {
                        "done" | "undone" => { let was = self.st.has("done", &it.id); self.st.set_done(&it.id, k == "done"); self.canvas_mark(&it.id, k == "done", ctx); acts.push(Act { text: format!("{} {}", if k == "done" { "Checked off" } else { "Unchecked" }, it.title), kind: k, id: Some(it.id), was: was.into(), ok: true, undone: false }); }
                        "alarm" => {
                            match a.get(1).and_then(|w| when(w)).filter(|t| *t > Local::now()) {
                                Some(at) => { let was = self.st.obj("alarms").and_then(|m| m.get(&it.id)).and_then(|x| x["at"].as_str()).map(Value::from).unwrap_or(Value::Null); self.set_alarm(&it.id, Some(at), ctx); acts.push(Act { text: format!("Reminder set for {}: {}", it.title, at.format("%a, %b %-d %-I:%M %p")), kind: k, id: Some(it.id), was, ok: true, undone: false }); }
                                None => acts.push(Act { text: format!("That reminder time for {} has already passed", it.title), kind: k, id: None, was: Value::Null, ok: false, undone: false }),
                            }
                        }
                        "hide" => { self.st.obj_mut("hidden").insert(it.id.clone(), 1.into()); acts.push(Act { text: format!("Hid {}", it.title), kind: k, id: Some(it.id), was: Value::Null, ok: true, undone: false }); }
                        _ => {}
                    }
                }
            }
        }
        if acts.iter().any(|a| a.ok) { self.commit(ctx); }
        acts
    }

    fn checky_undo(&mut self, mi: usize, ai: usize, ctx: &egui::Context) {
        let Some(a) = self.checky.log.get(mi).and_then(|m| m.acts.get(ai)) else { return };
        let (k, id, was) = (a.kind.clone(), a.id.clone(), a.was.clone());
        match (k.as_str(), id) {
            ("add", Some(id)) => { if let Some(Value::Array(m)) = self.st.s.get_mut("manual") { m.retain(|x| x["id"].as_str() != Some(id.as_str())); } }
            ("done" | "undone", Some(id)) => { let w = was.as_bool().unwrap_or(false); self.st.set_done(&id, w); self.canvas_mark(&id, w, ctx); }
            ("alarm", Some(id)) => { let at = was.as_str().and_then(model::parse_time); self.set_alarm(&id, at, ctx); }
            ("hide", Some(id)) => { self.st.obj_mut("hidden").remove(&id); }
            ("timer", _) => { self.st.s.remove("timer"); }
            _ => {}
        }
        if let Some(a) = self.checky.log.get_mut(mi).and_then(|m| m.acts.get_mut(ai)) { a.undone = true; }
        self.commit(ctx);
    }

    fn match_class(&self, name: &str) -> Option<String> { let c = self.ask_classes(name); c.into_iter().next() }

    /// Classes a question names, like "bc calc" or "stats". Empty means every class.
    fn ask_classes(&self, q: &str) -> Vec<String> {
        let stop = Regex::new(r"^(the|for|and|my|do|i|to|have|what|whats|is|on|in|of|a|an|hw|homework|check|chapter|ch|unit|test|quiz|due|class|week|this|next|all|any|homeworks|assignments|complete|finish|need|left|be|will|checked|going|get|from|about|which|ones|tomorrow|today|tonight)$").unwrap();
        let words: Vec<String> = Regex::new(r"[^a-z0-9 ]").unwrap().replace_all(&q.to_lowercase(), " ").split_whitespace().filter(|w| w.len() >= 2 && !stop.is_match(w)).map(String::from).collect();
        let ids: Vec<String> = model::course_ids(&self.st).into_iter().filter(|i| i != "other").collect();
        let mut scored: Vec<(String, usize)> = ids.iter().map(|id| {
            let full = self.st.s.get("courses").and_then(|c| c.as_array()).and_then(|a| a.iter().find(|c| c["id"].as_str() == Some(id.as_str()))).and_then(|c| c["name"].as_str()).unwrap_or("").to_string();
            let doc = self.st.obj("schedules").and_then(|s| s.get(id)).and_then(|s| s["docTitle"].as_str()).unwrap_or("").to_string();
            let name = Regex::new(r"[^a-z0-9 ]").unwrap().replace_all(&format!("{} {full} {doc}", self.cname(id)).to_lowercase(), " ").to_string();
            let toks: Vec<&str> = name.split_whitespace().collect();
            let n = words.iter().filter(|w| toks.iter().any(|t| *t == w.as_str() || (t.len() >= 4 && ((t.starts_with(w.as_str()) && w.len() >= 4) || (w.starts_with(t) && w.len() - t.len() <= 2))))).count();
            (id.clone(), n)
        }).collect();
        let best = scored.iter().map(|s| s.1).max().unwrap_or(0);
        if best == 0 { return vec![]; }
        scored.retain(|s| s.1 == best);
        scored.into_iter().map(|s| s.0).collect()
    }

    /// For "chapter 6 homework check": the app goes through the teacher's doc itself, so nothing is skipped.
    fn hw_check(&self, q: &str, cls: &[String]) -> String {
        let Some(c) = Regex::new(r"(?i)\b(?:chapter|ch\.?|unit)\s*(\d{1,2})\b").unwrap().captures(q) else { return String::new() };
        let n = c[1].to_string();
        let lesson = Regex::new(&format!(r"(^|[^\d.]){n}\.\d")).unwrap();
        let rev = Regex::new(&format!(r"(?i)\bchapter\s*{n}\b")).unwrap();
        let rev_not = Regex::new(&format!(r"(?i)\bchapter\s*{n}\b\s*(test|quiz|random|hw)")).unwrap();
        let is_rev = |s: &str| rev.is_match(s) && !rev_not.is_match(s);
        let chk_re = Regex::new(&format!(r"(?i)chapter\s*{n}\b.*\b(hw|homework)\s*check")).unwrap();
        let hw_re = Regex::new(r"(?i)^HW\s*:\s*(.+)$").unwrap();
        let mut out = vec![];
        for (id, sc) in self.st.obj("schedules").cloned().unwrap_or_default() {
            if (!cls.is_empty() && !cls.contains(&id)) || self.st.has("hiddenClasses", &id) { continue; }
            let days: Vec<(String, Vec<String>)> = sc["days"].as_array().into_iter().flatten().map(|d| (d["d"].as_str().unwrap_or("").to_string(), d["l"].as_array().into_iter().flatten().filter_map(|l| l.as_str().map(String::from)).collect())).collect();
            if days.is_empty() { continue; }
            let chk = days.iter().find(|d| d.1.iter().any(|l| chk_re.is_match(l))).map(|d| d.0.clone());
            let mut found = vec![];
            for (d, ls) in &days {
                if chk.as_ref().map_or(false, |c| d > c) { break; }
                let hw: Vec<String> = ls.iter().filter_map(|l| hw_re.captures(l).map(|c| c[1].trim().to_string())).filter(|h| !Regex::new(r"(?i)^(study|none|n/a)\b").unwrap().is_match(h)).collect();
                if hw.is_empty() { continue; }
                let les: Vec<String> = ls.iter().filter(|l| !Regex::new(r"(?i)^(HW|DUE|DEADLINE)\s*:").unwrap().is_match(l) && !Regex::new(r"(?i)early release|no school").unwrap().is_match(l) && !Regex::new(r"(?i)^\(\s*N?R\s*\)").unwrap().is_match(l))
                    .map(|l| Regex::new(r"\s+").unwrap().replace_all(&Regex::new(r"(?i)\bgo over\b.*?\b(quiz|test|mcq|problems)\b").unwrap().replace_all(l, " "), " ").trim().to_string()).filter(|l| !l.is_empty()).collect();
                let why: Vec<String> = les.iter().filter(|l| lesson.is_match(l) || is_rev(l)).cloned().collect();
                for h in &hw { if !why.is_empty() || is_rev(h) { found.push(format!("- {}, {}: HW: {h}", ask_label(d), if why.is_empty() { les.join(" / ") } else { why.join(" / ") })); } }
            }
            if !found.is_empty() { out.push(format!("{}{}, {} homeworks:\n{}", self.cname(&id), chk.map(|c| format!(" (Chapter {n} HW check is {})", ask_label(&c))).unwrap_or_default(), found.len(), found.join("\n"))); }
        }
        if out.is_empty() { String::new() } else { format!("CHAPTER {n} HOMEWORK THE APP FOUND IN THE TEACHER'S SCHEDULE DOC (every HW line from days with chapter {n} lessons or chapter {n} review, in order. Treat this as the complete list for a chapter {n} HW check: list every one, with page numbers and problems exactly as written):\n{}", out.join("\n\n")) }
    }

    fn ask_context(&self, q: &str) -> String {
        let now = Local::now();
        let cls = self.ask_classes(q);
        let in_cls = |id: &str| cls.is_empty() || cls.iter().any(|c| c == id);
        let mut head = vec![format!("Now: {}.", now.format("%A, %B %-d, %Y, %-I:%M %p")), format!("CLASSES: {}", model::course_ids(&self.st).into_iter().filter(|i| i != "other" && !self.st.has("hiddenClasses", i)).map(|i| self.cname(&i)).chain(std::iter::once("Personal".to_string())).collect::<Vec<_>>().join(", "))];
        if !cls.is_empty() { head.push(format!("The question seems to be about: {}. Only that class is included below.", cls.iter().map(|c| self.cname(c)).collect::<Vec<_>>().join(", "))); }
        let hint = self.hw_check(q, &cls);
        let mut docs = vec![];
        let (from, to) = ((now - CDur::days(75)).format("%Y-%m-%d").to_string(), (now + CDur::days(35)).format("%Y-%m-%d").to_string());
        for (id, sc) in self.st.obj("schedules").cloned().unwrap_or_default() {
            if !in_cls(&id) || self.st.has("hiddenClasses", &id) { continue; }
            let ds: Vec<String> = sc["days"].as_array().into_iter().flatten().filter(|d| d["d"].as_str().map_or(false, |x| x >= from.as_str() && x <= to.as_str())).map(|d| format!("{}: {}", ask_label(d["d"].as_str().unwrap_or("")), d["l"].as_array().into_iter().flatten().filter_map(|l| l.as_str()).collect::<Vec<_>>().join(" / "))).collect();
            if !ds.is_empty() { docs.push(format!("{} (from \"{}\"; each day lists what happened in class, and its \"HW:\" line is homework assigned that day, due next class):\n{}", self.cname(&id), sc["docTitle"].as_str().unwrap_or("the teacher's schedule doc"), ds.join("\n"))); }
        }
        let mut its: Vec<model::Item> = model::all_items(&self.st).into_iter().filter(|i| in_cls(&i.course) && !self.st.has("hidden", &i.id) && !self.st.has("hiddenClasses", &i.course) && i.due.map_or(true, |d| d > now - CDur::days(50) && d < now + CDur::days(75))).collect();
        its.sort_by_key(|i| i.due.map(|d| d.timestamp()).unwrap_or(i64::MAX));
        let skip = its.len().saturating_sub(300);
        let lines: Vec<String> = its.iter().skip(skip).map(|i| {
            let done = self.st.has("done", &i.id) || i.submitted; let late = i.due.map_or(false, |d| d < now);
            let mut l = format!("- {} | {} | due {} | {} | {}", if i.typ == "doc" && !i.raw.is_empty() { &i.raw } else { &i.title }, self.cname(&i.course), i.due.map(|d| d.format("%a, %b %-d").to_string()).unwrap_or_else(|| "no date".into()), if model::kind_of(&self.st, i) == "test" { "test/quiz" } else { "homework" }, if done { "done" } else if late { "past due" } else { "to do" });
            if !i.ctx.is_empty() { l += &format!(" | assigned in class {}", Regex::new(r"^([\d/]+): ").unwrap().replace(&i.ctx, "on $1 with: ")); }
            if i.typ == "doc" { l += " | from the schedule doc"; }
            if !i.module.is_empty() { l += &format!(" | module: {}", i.module); }
            if i.raw != i.title && i.typ != "doc" && !i.raw.is_empty() { l += &format!(" | full name: {}", i.raw); }
            l
        }).collect();
        let gs: Vec<String> = self.grades().into_iter().filter(|g| in_cls(g["course"].as_str().unwrap_or(""))).take(30).map(|g| format!("- {} | {} | {} | graded {}", g["title"].as_str().unwrap_or(""), self.cname(g["course"].as_str().unwrap_or("")), score_text(&g), g["at"].as_str().and_then(model::parse_time).map(|d| d.format("%a, %b %-d").to_string()).unwrap_or_default())).collect();
        let an: Vec<String> = self.anns().into_iter().filter(|a| in_cls(a["course"].as_str().unwrap_or(""))).take(10).map(|a| format!("- {}: {}: {}", self.cname(a["course"].as_str().unwrap_or("")), a["title"].as_str().unwrap_or(""), a["text"].as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect::<String>())).collect();
        let mut left: i64 = 23000;
        let mut take = |t: String, max: usize| -> String { let n = (max as i64).min(left.max(0)) as usize; let s: String = t.chars().take(n).collect(); left -= s.len() as i64; s };
        let mut parts = vec![head.join("\n")];
        if !hint.is_empty() { parts.push(take(hint, 6000)); }
        if !docs.is_empty() { parts.push(take(format!("TEACHER SCHEDULE DOCS:\n{}", docs.join("\n\n")), 9000)); }
        let g_t = if gs.is_empty() { String::new() } else { format!("RECENT GRADES:\n{}", gs.join("\n")) };
        let a_t = if an.is_empty() { String::new() } else { format!("ANNOUNCEMENTS (last 7 days):\n{}", an.join("\n")) };
        left -= g_t.len().min(2500) as i64 + a_t.len().min(2000) as i64;
        let mut i_t = format!("ASSIGNMENTS AND TESTS IN CHECKLIST (title | class | due | type | status | extra):\n{}", if lines.is_empty() { "(nothing)".to_string() } else { lines.join("\n") });
        if i_t.len() as i64 > left { let mut keep: Vec<&String> = vec![]; let mut n = 90i64; for l in lines.iter().rev() { if n + l.len() as i64 + 1 > left { break; } keep.insert(0, l); n += l.len() as i64 + 1; } i_t = format!("ASSIGNMENTS AND TESTS IN CHECKLIST (title | class | due | type | status | extra; older ones left out):\n{}", keep.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n")); }
        parts.push(i_t); parts.push(g_t.chars().take(2500).collect()); parts.push(a_t.chars().take(2000).collect());
        parts.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n\n")
    }
}

fn ask_label(ymd: &str) -> String { NaiveDate::parse_from_str(ymd, "%Y-%m-%d").map(|d| d.format("%a %-m/%-d").to_string()).unwrap_or_else(|_| ymd.to_string()) }

/// A time Checky wrote: "2026-12-15 08:00", "2026-12-15", or words like "tomorrow 7pm".
fn when(x: &str) -> Option<chrono::DateTime<Local>> {
    if let Some(c) = Regex::new(r"(\d{4})-(\d{1,2})-(\d{1,2})(?:[ T](\d{1,2}):(\d{2}))?").unwrap().captures(x) {
        let d = NaiveDate::from_ymd_opt(c[1].parse().ok()?, c[2].parse().ok()?, c[3].parse().ok()?)?;
        let (h, m) = (c.get(4).and_then(|v| v.as_str().parse().ok()).unwrap_or(23), c.get(5).and_then(|v| v.as_str().parse().ok()).unwrap_or(59));
        return Some(model::at_time(d, h, m));
    }
    let low = x.to_lowercase();
    let today = Local::now().date_naive();
    let day = if low.contains("tomorrow") { Some(today + CDur::days(1)) } else if low.contains("today") || low.contains("tonight") { Some(today) } else { None }?;
    let t = Regex::new(r"(\d{1,2})(?::(\d{2}))?\s*(am|pm)?").unwrap().captures(&low).and_then(|c| model::parse_clock(&c[0]));
    let (h, m) = t.unwrap_or(if low.contains("tonight") { (20, 0) } else { (23, 59) });
    Some(model::at_time(day, h, m))
}

/// Text with **bold** parts.
fn rich(ui: &mut Ui, t: &str, p: &Pal) {
    for (i, part) in t.split("**").enumerate() {
        if part.is_empty() { continue; }
        ui.label(egui::RichText::new(part).font(if i % 2 == 1 { theme::bold(14.5) } else { plain(14.5) }).color(p.t1));
    }
}

trait StrikeIf { fn strikethrough_if(self, on: bool) -> Self; }
impl StrikeIf for egui::RichText { fn strikethrough_if(self, on: bool) -> Self { if on { self.strikethrough() } else { self } } }

#[allow(dead_code)]
fn _unused(_: Color32, _: Align2, _: f32) { let _ = P; let _ = note_b; }

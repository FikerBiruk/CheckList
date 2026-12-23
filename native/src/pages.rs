//! The other pages: Plan, Announcements, Grades, From teachers, Notes, and the focus timer.
//! Also what happens with each Canvas download (grades to tell you about, cleanup).
use crate::fetch::{self, grade_key, percent, score_text, Bundle};
use crate::model::{self, Vis};
use crate::state::Store;
use crate::theme::{self, alpha, hand, hand_m, hex, note, note_b, plain, Pal};
use crate::ui::{chip, empty, icon_btn, ic_close, ic_open, line_text, pill, Pill, P};
use crate::{desktop, open_url, App};
use chrono::{Duration as CDur, Local, NaiveDate};
use egui::{self, Align2, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use serde_json::{json, Value};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct PadEdit { pub id: String, pub text: String, pub dirty: Option<Instant>, pub popped: bool }

impl App {
    // ---------- after each Canvas download ----------
    pub fn got_canvas(&mut self, b: Bundle, ctx: &egui::Context) {
        let sync = self.ui_bool("syncCanvas", true);
        let old = self.st.s.get("cache").cloned().unwrap_or(json!({}));
        let mut list: Vec<Value> = vec![];
        for (it, ov, ov_done) in &b.items {
            if let Some(o) = ov { self.st.obj_mut("ovIds").insert(it.id.clone(), o.clone()); }
            if sync && *ov_done && !self.st.has("done", &it.id) { self.st.obj_mut("done").insert(it.id.clone(), Store::now_ms().into()); }
            list.push(model::item_value(it));
        }
        list.extend(b.modules.into_iter());
        if let Some(r) = b.mod_raw { self.mod_cache = Some((Instant::now(), r)); }
        let mut cache = old.as_object().cloned().unwrap_or_default();
        cache.insert("items".into(), Value::Array(list));
        cache.insert("at".into(), Store::now_ms().into());
        if let Some(a) = b.anns { cache.insert("anns".into(), Value::Array(a)); }
        if let Some(n) = b.me { cache.insert("me".into(), n.into()); }
        if let Some(g) = b.grades { self.note_grades(&g); cache.insert("grades".into(), Value::Array(g)); }
        self.st.s.insert("cache".into(), Value::Object(cache));
        if !b.courses.is_empty() { self.st.s.insert("courses".into(), Value::Array(b.courses)); }
        self.prune_old();
        self.st.save(); self.recompute();
        self.push_canvas(ctx);
    }

    /// New and changed grades: remembers each grade's last score and tells you about new ones.
    fn note_grades(&mut self, grades: &[Value]) {
        for g in grades {
            let id = g["id"].as_str().unwrap_or("").to_string();
            let now = score_text(g);
            let h = self.st.obj("gradeHist").and_then(|m| m.get(&id)).cloned();
            match h {
                None => { self.st.obj_mut("gradeHist").insert(id, json!({"at": g["at"], "s": now})); }
                Some(h) if h["at"] != g["at"] => { let prev = if h["s"].as_str() != Some(now.as_str()) { h["s"].clone() } else { h["prev"].clone() }; self.st.obj_mut("gradeHist").insert(id, json!({"at": g["at"], "s": now, "prev": prev})); }
                _ => {}
            }
        }
        if !self.st.s.get("gradesInit").map_or(false, |v| v.as_i64().unwrap_or(0) > 0 || v.as_bool().unwrap_or(false)) {
            for g in grades { self.st.obj_mut("gradeSeen").insert(grade_key(g), Store::now_ms().into()); }
            self.st.s.insert("gradesInit".into(), 1.into());
            return;
        }
        if !self.ui_bool("notifyGrades", true) { return; }
        let fresh: Vec<&Value> = grades.iter().filter(|g| { let k = grade_key(g); !self.st.has("gradeSeen", &k) && !self.st.has("gradeNotified", &k) && g["at"].as_str().and_then(model::parse_time).map_or(false, |a| Local::now() - a < CDur::days(3)) }).collect();
        if fresh.is_empty() { return; }
        for g in &fresh { self.st.obj_mut("gradeNotified").insert(grade_key(g), Store::now_ms().into()); }
        if fresh.len() > 2 { desktop::notify(&format!("{} new grades", fresh.len()), &fresh.iter().map(|g| g["title"].as_str().unwrap_or("")).collect::<Vec<_>>().join(", ")); }
        else { for g in fresh { let prev = self.st.obj("gradeHist").and_then(|m| m.get(g["id"].as_str().unwrap_or(""))).and_then(|h| h["prev"].as_str().map(String::from)); let t = match prev { Some(p) => format!("Grade changed: {p} → {}", score_text(g)), None => format!("New grade: {}", score_text(g)) }; desktop::notify(&t, &format!("{} · {}", g["title"].as_str().unwrap_or(""), self.cname(g["course"].as_str().unwrap_or("")))); } }
    }

    /// Same cleanup as before: forget old check-offs and grades so the saved file stays small.
    fn prune_old(&mut self) {
        let live: std::collections::HashSet<String> = model::all_items(&self.st).into_iter().map(|i| i.id).collect();
        if live.is_empty() { return; }
        let now = Store::now_ms();
        let cut = now - 45 * 86_400_000;
        if let Some(Value::Array(o)) = self.st.s.get_mut("todayOrder") { o.retain(|x| x.as_str().map_or(false, |s| live.contains(s))); o.truncate(300); }
        for k in ["gradeSeen", "gradeNotified"] { self.st.obj_mut(k).retain(|_, v| v.as_i64().map_or(true, |t| t >= now - 120 * 86_400_000)); }
        for k in ["done", "kind", "hidden", "annDone"] { self.st.obj_mut(k).retain(|id, v| live.contains(id) || v.as_i64().map_or(false, |t| t >= cut)); }
        let done = self.st.obj("done").cloned().unwrap_or_default();
        if let Some(Value::Array(m)) = self.st.s.get_mut("manual") { m.retain(|x| { let id = x["id"].as_str().unwrap_or(""); !done.get(id).and_then(|v| v.as_i64()).map_or(false, |t| t < now - 30 * 86_400_000) }); }
    }

    pub fn unread_anns(&self) -> usize { self.anns().len() }
    pub fn anns(&self) -> Vec<Value> {
        let real: Vec<&String> = self.classes.iter().map(|c| &c.0).collect();
        self.st.s.get("cache").and_then(|c| c.get("anns")).and_then(|a| a.as_array()).cloned().unwrap_or_default().into_iter()
            .filter(|a| { let id = a["id"].as_str().unwrap_or(""); !self.st.has("annDone", id) && real.iter().any(|r| Some(r.as_str()) == a["course"].as_str()) }).collect()
    }
    pub fn grades(&self) -> Vec<Value> { self.st.s.get("cache").and_then(|c| c.get("grades")).and_then(|a| a.as_array()).cloned().unwrap_or_default().into_iter().filter(|g| !self.st.has("hiddenClasses", g["course"].as_str().unwrap_or(""))).collect() }
    pub fn unseen_grades(&self) -> Vec<Value> { self.grades().into_iter().filter(|g| !self.st.has("gradeSeen", &grade_key(g)) && g["at"].as_str().and_then(model::parse_time).map_or(false, |a| Local::now() - a < CDur::days(21))).collect() }
    /// Quizzes and tests found in class modules that have no date yet.
    pub fn need_date(&self) -> Vec<model::Item> { model::all_items(&self.st).into_iter().filter(|i| i.typ == "module" && i.due.is_none() && !self.st.has("hidden", &i.id) && !self.st.has("hiddenClasses", &i.course)).collect() }

    // ---------- Plan ----------
    pub fn plan_page(&mut self, ui: &mut Ui, p: &Pal) {
        let ctx = ui.ctx().clone();
        let start = Local::now().date_naive() + CDur::days(self.plan_week * 7);
        let label = format!("{} – {}", start.format("%b %-d"), (start + CDur::days(6)).format("%b %-d"));
        let title = match self.plan_week { 0 => "Next 7 days".to_string(), 1 => "The week after".into(), -1 => "Past 7 days".into(), _ => label.clone() };
        self.header(ui, p, "Plan", &format!("{title}  ·  {label}  ·  drag things onto the day you'll do them"), true);
        let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), P), Sense::hover());
        let mut wui = ui.new_child(egui::UiBuilder::new().max_rect(r).layout(egui::Layout::left_to_right(egui::Align::Center)));
        if chip(&mut wui, p, "‹ Earlier", false).clicked() { self.plan_week -= 1; }
        wui.add_space(6.0);
        if self.plan_week != 0 && chip(&mut wui, p, "This week", false).clicked() { self.plan_week = 0; }
        wui.add_space(6.0);
        if chip(&mut wui, p, "Later ›", false).clicked() { self.plan_week += 1; }
        ui.add_space(P * 0.5);
        let vis = self.vis.clone();
        let plan = self.st.obj("plan").cloned().unwrap_or_default();
        let planned = |v: &Vis| plan.get(&v.it.id).and_then(|x| x.as_str()).map(String::from);
        let days: Vec<NaiveDate> = (0..7).map(|i| start + CDur::days(i)).collect();
        let mut drop: Option<(String, Option<String>)> = None;
        let mut open: Option<String> = None;
        let card_w = 200.0;
        // A weekly page: each day is a line of the notebook, with work dropped onto it.
        let mut day_row = |ui: &mut Ui, head: String, sub: String, key: Option<String>, items: Vec<Vis>, today: bool| {
            let w = ui.available_width();
            let top = ui.cursor().top();
            let (hr, _) = ui.allocate_exact_size(Vec2::new(w, P), Sense::hover());
            let tr = ui.painter().text(Pos2::new(hr.left(), hr.bottom() - 2.0), Align2::LEFT_BOTTOM, &head, hand(27.0), if today { p.ink } else { p.t1 });
            ui.painter().text(Pos2::new(tr.right() + 10.0, hr.bottom() - 4.0), Align2::LEFT_BOTTOM, &sub, note(13.5), p.t3);
            let frame = egui::Frame::default().fill(alpha(p.sheet, if p.dark { 120 } else { 150 })).stroke(Stroke::new(if today { 1.5 } else { 1.0 }, if today { p.ink } else { alpha(p.sheet_line, 200) })).corner_radius(CornerRadius::same(10)).inner_margin(egui::Margin::same(6));
            let (_, payload) = ui.dnd_drop_zone::<String, ()>(frame, |ui| {
                ui.set_min_size(Vec2::new(w - 16.0, 46.0)); ui.set_max_width(w - 16.0);
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 8.0);
                if items.is_empty() { ui.label(egui::RichText::new(if key.is_none() { "Everything due soon is planned. Nice." } else { "Drag work here" }).font(note(13.5)).color(p.t3)); }
                let per = (((w - 14.0) + 8.0) / (card_w + 8.0)).floor().max(1.0) as usize;
                for chunk in items.chunks(per) {
                    ui.horizontal(|ui| {
                        for v in chunk {
                            let id = egui::Id::new(("pc", &v.it.id));
                            let resp = ui.dnd_drag_source(id, v.it.id.clone(), |ui| { plan_card(ui, p, v, &self.cname(&v.it.course), self.ccolor(&v.it.course), card_w); }).response;
                            if resp.clicked() { open = Some(v.it.id.clone()); }
                        }
                    });
                }
            });
            if let Some(pl) = payload { drop = Some(((*pl).clone(), key.clone())); }
            let _ = top;
            ui.add_space(P * 0.4);
        };
        let un: Vec<Vis> = vis.iter().filter(|v| planned(v).is_none()).cloned().collect();
        let n_un = un.len();
        day_row(ui, "Not planned yet".into(), format!("{n_un} due soon"), None, un, false);
        for d in &days {
            let k = d.format("%Y-%m-%d").to_string();
            let its: Vec<Vis> = vis.iter().filter(|v| planned(v).as_deref() == Some(k.as_str())).cloned().collect();
            let dd = (*d - Local::now().date_naive()).num_days();
            let head = match dd { 0 => "Today".to_string(), 1 => "Tomorrow".into(), _ => d.format("%A").to_string() };
            let due_n = vis.iter().filter(|v| v.d.date_naive() == *d).count();
            day_row(ui, head, format!("{}{}", d.format("%b %-d"), if due_n > 0 { format!(" · {due_n} due") } else { String::new() }), Some(k), its, dd == 0);
        }
        if let Some((id, day)) = drop { self.set_plan(&id, day, &ctx); }
        if let Some(id) = open { self.open_details(&id); }
    }

    // ---------- Announcements ----------
    pub fn ann_page(&mut self, ui: &mut Ui, p: &Pal) {
        let ctx = ui.ctx().clone();
        let list = self.anns();
        self.header(ui, p, "Announcements", &format!("From your classes in the last 7 days  ·  {}", self.updated_text()), true);
        if list.is_empty() { empty(ui, p, "No new announcements", "Nothing from your classes in the last 7 days."); return; }
        let mut dismiss = None; let mut add: Option<(String, String)> = None;
        for a in list {
            let id = a["id"].as_str().unwrap_or("").to_string();
            let course = a["course"].as_str().unwrap_or("").to_string();
            let when = a["posted"].as_str().and_then(model::parse_time).map(|d| d.format("%a, %b %-d").to_string()).unwrap_or_default();
            ui.add_space(P * 0.5);
            egui::Frame::default().fill(p.sheet).stroke(Stroke::new(1.0, p.sheet_line)).corner_radius(CornerRadius::same(12)).inner_margin(egui::Margin::same(16)).show(ui, |ui| {
                ui.set_width(ui.available_width().min(780.0));
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 5.0, self.ccolor(&course));
                    ui.label(egui::RichText::new(format!("{} · {when}", self.cname(&course))).font(note(13.5)).color(p.t2));
                });
                ui.label(egui::RichText::new(a["title"].as_str().unwrap_or("")).font(hand(28.0)).color(p.t1));
                for (i, f) in a["flags"].as_array().into_iter().flatten().enumerate() {
                    ui.horizontal_wrapped(|ui| {
                        let t = f.as_str().unwrap_or("");
                        let resp = ui.add(egui::Label::new(egui::RichText::new(t).font(note(15.0)).color(p.t1).background_color(alpha(p.mark, 90))).wrap());
                        let _ = resp;
                        if chip(ui, p, "+ Add", false).clicked() { add = Some((t.to_string(), course.clone())); }
                        let _ = i;
                    });
                }
                let text = a["text"].as_str().unwrap_or("").to_string();
                egui::CollapsingHeader::new(egui::RichText::new(if a["flags"].as_array().map_or(true, |f| f.is_empty()) { "Nothing here looks like a task. Read it anyway" } else { "Read the whole announcement" }).font(note(13.5)).color(p.t2)).id_salt(("ann", &id)).show(ui, |ui| { ui.label(egui::RichText::new(&text).font(plain(14.0)).color(p.t1)); });
                ui.horizontal(|ui| {
                    let url = a["url"].as_str().unwrap_or("").to_string();
                    if url.starts_with("https://") && chip(ui, p, "Open in Canvas", false).clicked() { open_url(&url); }
                    if chip(ui, p, "Dismiss", false).clicked() { dismiss = Some(id.clone()); }
                });
            });
        }
        if let Some(id) = dismiss { self.st.obj_mut("annDone").insert(id, Store::now_ms().into()); self.commit(&ctx); self.snack("Announcement dismissed".into(), None, &ctx); }
        if let Some((t, course)) = add {
            let due = guess_date(&t);
            let id = format!("manual:{}", Store::now_ms());
            let title: String = t.chars().take(120).collect();
            let v = json!({"id": id, "type": "manual", "raw": title, "title": title, "course": course, "courseName": self.cname(&course), "due": due.to_rfc3339(), "url": "", "submitted": false, "submittable": true});
            if let Some(Value::Array(m)) = self.st.s.get_mut("manual") { m.push(v); }
            self.commit(&ctx); self.snack(format!("Added, due {}", model::due_label(due)), None, &ctx);
        }
    }

    // ---------- Grades ----------
    pub fn grades_page(&mut self, ui: &mut Ui, p: &Pal) {
        let ctx = ui.ctx().clone();
        let gs = self.grades();
        let unseen: Vec<String> = self.unseen_grades().iter().map(grade_key).collect();
        self.header(ui, p, "Grades", &format!("Your graded work from the last two months  ·  {}", self.updated_text()), true);
        if gs.is_empty() { empty(ui, p, "No grades yet", "Graded work from the last two months shows up here."); return; }
        if !unseen.is_empty() {
            let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), P), Sense::hover());
            let mut b = ui.new_child(egui::UiBuilder::new().max_rect(r).layout(egui::Layout::left_to_right(egui::Align::Center)));
            b.label(egui::RichText::new(format!("{} new", unseen.len())).font(note_b(15.0)).color(p.ink));
            b.add_space(8.0);
            if chip(&mut b, p, "Mark all seen", false).clicked() { for k in &unseen { self.st.obj_mut("gradeSeen").insert(k.clone(), Store::now_ms().into()); } self.commit(&ctx); }
        }
        let wk = Local::now() - CDur::days(7);
        let mut groups: Vec<(&str, Vec<Value>)> = vec![("This week", vec![]), ("Earlier", vec![])];
        for g in gs { let at = g["at"].as_str().and_then(model::parse_time).unwrap_or_else(Local::now); groups[if at >= wk { 0 } else { 1 }].1.push(g); }
        let open_id = egui::Id::new("gradeopen");
        let mut open: Option<String> = ui.data(|d| d.get_temp(open_id)).unwrap_or(None);
        for (head, list) in groups {
            if list.is_empty() { continue; }
            self.section(ui, p, head, list.len(), false);
            for g in list {
                let key = grade_key(&g);
                let isnew = unseen.contains(&key);
                let gid = g["id"].as_str().unwrap_or("").to_string();
                let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 2.0 * P), Sense::click());
                let pt = ui.painter();
                let course = g["course"].as_str().unwrap_or("");
                if resp.hovered() { pt.rect_filled(r.shrink2(Vec2::new(-8.0, 3.0)), CornerRadius::same(8), alpha(p.ink, 14)); }
                if isnew { pt.circle_filled(Pos2::new(r.left() + 8.0, r.top() + P * 0.7), 5.0, p.ink); }
                let tx = r.left() + 26.0;
                let sc = score_text(&g);
                let pc = percent(&g).map(|x| format!("{}%", x.round()));
                let score_f = hand(30.0);
                let sw = pt.layout_no_wrap(sc.clone(), score_f.clone(), p.t1).size().x;
                let title = theme::one_line(pt, g["title"].as_str().unwrap_or(""), hand(25.0), p.ink, r.width() - sw - 110.0);
                pt.galley(Pos2::new(tx, r.top() + P - title.size().y + 2.0), title, p.ink);
                let prev = self.st.obj("gradeHist").and_then(|m| m.get(&gid)).and_then(|h| h["prev"].as_str().map(String::from));
                let when = g["at"].as_str().and_then(model::parse_time).map(|d| { let n = model::day_name(d); if ["Today", "Yesterday"].contains(&n.as_str()) { n.to_lowercase() } else { n } }).unwrap_or_default();
                let cr = pt.text(Pos2::new(tx + 2.0, r.bottom() - 3.0), Align2::LEFT_BOTTOM, self.cname(course), note(14.0), p.t2);
                theme::highlight(pt, cr, self.ccolor(course));
                let mut meta = format!("{} {}", if prev.is_some() { "regraded" } else { "graded" }, when);
                if let Some(pv) = &prev { meta += &format!(" · was {pv}"); }
                let ncm = g["comments"].as_array().map_or(0, |a| a.len());
                if ncm > 0 { meta += &format!(" · {ncm} comment{}", if ncm == 1 { "" } else { "s" }); }
                if g["late"].as_bool().unwrap_or(false) { meta += " · late"; }
                pt.text(Pos2::new(cr.right() + 12.0, r.bottom() - 3.0), Align2::LEFT_BOTTOM, meta, note(14.0), p.t3);
                let pcol = percent(&g).map(|x| if x >= 90.0 { p.green } else if x >= 70.0 { p.t1 } else { p.red }).unwrap_or(p.t1);
                pt.text(Pos2::new(r.right() - 64.0, r.top() + P + 4.0), Align2::RIGHT_BOTTOM, &sc, score_f, pcol);
                if let Some(pc) = pc { pt.text(Pos2::new(r.right() - 4.0, r.top() + P), Align2::RIGHT_BOTTOM, pc, note(14.0), p.t2); }
                let l = format!("{}, {sc}{}", g["title"].as_str().unwrap_or(""), if isnew { ", new" } else { "" });
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &l));
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                    open = if open.as_deref() == Some(gid.as_str()) { None } else { Some(gid.clone()) };
                    if isnew { self.st.obj_mut("gradeSeen").insert(key.clone(), Store::now_ms().into()); self.commit(&ctx); }
                }
                if open.as_deref() == Some(gid.as_str()) {
                    egui::Frame::default().fill(p.sheet).stroke(Stroke::new(1.0, p.sheet_line)).corner_radius(CornerRadius::same(10)).inner_margin(egui::Margin::same(12)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        for c in g["comments"].as_array().into_iter().flatten() { ui.label(egui::RichText::new(format!("{}: {}", c["who"].as_str().unwrap_or("Teacher"), c["text"].as_str().unwrap_or(""))).font(plain(14.0)).color(p.t1)); }
                        if ncm == 0 { ui.label(egui::RichText::new("No comments from your teacher.").font(note(14.0)).color(p.t2)); }
                        let url = g["url"].as_str().unwrap_or("").to_string();
                        if url.starts_with("https://") && pill(ui, p, "Open in Canvas", Pill::Outline, Some(ic_open)).clicked() { open_url(&url); }
                    });
                    let h = ui.min_rect().bottom() - ui.cursor().top();
                    let _ = h;
                    let rem = (ui.cursor().top() - ui.min_rect().top()) % P;
                    if rem > 0.5 { ui.add_space(P - rem); }
                }
            }
        }
        ui.data_mut(|d| d.insert_temp(open_id, open));
    }

    // ---------- From teachers ----------
    pub fn docs_page(&mut self, ui: &mut Ui, p: &Pal) {
        let ctx = ui.ctx().clone();
        self.header(ui, p, "From teachers", "Homework and tests from your teachers' schedule docs, and tests found in class modules", true);
        let nd = self.need_date();
        if !nd.is_empty() {
            self.section(ui, p, "Found in class modules", nd.len(), false);
            line_text(ui, "Give it a date and it shows up in Tests.", note(14.0), p.t2);
            for it in nd {
                let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), P * 2.0), Sense::hover());
                let pt = ui.painter();
                let g = theme::one_line(pt, &it.title, hand(25.0), p.ink, r.width() - 360.0);
                pt.galley(Pos2::new(r.left() + 6.0, r.top() + P - g.size().y + 2.0), g, p.ink);
                let cr = pt.text(Pos2::new(r.left() + 8.0, r.bottom() - 3.0), Align2::LEFT_BOTTOM, format!("{}{}", self.cname(&it.course), if it.module.is_empty() { String::new() } else { format!(" · {}", it.module) }), note(13.5), p.t2);
                let _ = cr;
                let mut b = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(Pos2::new(r.right() - 340.0, r.top() + 8.0), r.max)).layout(egui::Layout::right_to_left(egui::Align::Center)));
                if chip(&mut b, p, "Not a test", false).clicked() { let t = it.title.clone(); self.hide(&it.id, &t, &ctx); }
                if chip(&mut b, p, "Pick a day", false).clicked() { self.open_details(&it.id); }
                let tmr = Local::now().date_naive() + CDur::days(1);
                if chip(&mut b, p, "Tomorrow", false).clicked() { self.set_due(&it.id, Some(model::at_time(tmr, 7, 45)), &ctx); }
            }
        }
        let scheds = self.st.obj("schedules").cloned().unwrap_or_default();
        if scheds.is_empty() && self.need_date().is_empty() { empty(ui, p, "No teacher docs yet", "Teacher schedules you connected before show up here."); return; }
        let from = Local::now().date_naive() - CDur::days(2);
        let to = Local::now().date_naive() + CDur::days(28);
        let all = model::all_items(&self.st);
        for (cid, sc) in scheds {
            if self.st.has("hiddenClasses", &cid) { continue; }
            let its: Vec<&model::Item> = all.iter().filter(|i| i.typ == "doc" && i.course == cid && i.due.map_or(false, |d| d.date_naive() >= from && d.date_naive() < to) && !self.st.has("hidden", &i.id)).collect();
            let open_n = its.iter().filter(|i| !self.st.has("imported", &i.id) && !self.st.has("done", &i.id) && i.due.map_or(false, |d| model::day_diff(d) >= 0)).count();
            self.section(ui, p, &self.cname(&cid), its.len(), false);
            let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), P), Sense::hover());
            let mut b = ui.new_child(egui::UiBuilder::new().max_rect(r).layout(egui::Layout::left_to_right(egui::Align::Center)));
            let at = sc.get("at").and_then(|v| v.as_i64()).map(|t| { let d = (Store::now_ms() - t) / 86_400_000; if d < 1 { "updated today".to_string() } else { format!("updated {d} days ago") } }).unwrap_or_default();
            b.label(egui::RichText::new(format!("from \"{}\" {at}", sc.get("docTitle").and_then(|v| v.as_str()).unwrap_or("the teacher's doc"))).font(note(13.5)).color(p.t3));
            b.add_space(10.0);
            if let Some(u) = sc.get("url").and_then(|v| v.as_str()).filter(|u| u.starts_with("https://")) { let u = u.to_string(); if chip(&mut b, p, "Open doc", false).clicked() { open_url(&u); } }
            if open_n > 0 && chip(&mut b, p, &format!("Add all {open_n}"), true).clicked() {
                for i in &its { if !self.st.has("done", &i.id) && i.due.map_or(false, |d| model::day_diff(d) >= 0) { self.st.obj_mut("imported").insert(i.id.clone(), Store::now_ms().into()); } }
                self.commit(&ctx);
            }
            if its.is_empty() { line_text(ui, "Nothing in the next four weeks.", note(14.0), p.t2); }
            let mut last_day = String::new();
            for it in its {
                let d = it.due.unwrap();
                let day = model::day_name(d);
                if day != last_day { line_text(ui, &day, note_b(15.0), p.t2); last_day = day; }
                let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), P), Sense::hover());
                let on = self.st.has("imported", &it.id); let dn = self.st.has("done", &it.id);
                let k = model::kind_of(&self.st, it);
                let pt = ui.painter();
                let mut x = r.left() + 6.0;
                if k == "test" { let tr = pt.text(Pos2::new(x, r.bottom() - 4.0), Align2::LEFT_BOTTOM, "TEST", note_b(12.0), p.red); x = tr.right() + 8.0; }
                let g = theme::one_line(pt, &it.title, hand(23.0), if dn { p.t3 } else { p.t1 }, r.width() - 200.0);
                pt.galley(Pos2::new(x, r.bottom() + 1.0 - g.size().y), g, if dn { p.t3 } else { p.t1 });
                let mut b = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(Pos2::new(r.right() - 180.0, r.top() + 1.0), r.max)).layout(egui::Layout::right_to_left(egui::Align::Center)));
                if dn { b.label(egui::RichText::new("done").font(note(13.0)).color(p.green)); }
                else if on { if chip(&mut b, p, "On your list", true).clicked() { self.st.obj_mut("imported").remove(&it.id); self.commit(&ctx); } }
                else if chip(&mut b, p, "+ Add", false).clicked() { self.st.obj_mut("imported").insert(it.id.clone(), Store::now_ms().into()); self.commit(&ctx); }
            }
        }
    }

    pub fn docs_settings(&mut self, ui: &mut Ui, p: &Pal) { self.docs_settings_ui(ui, p); }

    // ---------- Notes ----------
    pub fn notes_page(&mut self, ui: &mut Ui, p: &Pal) {
        let ctx = ui.ctx().clone();
        let pads: Vec<Value> = self.st.s.get("pads").and_then(|v| v.as_array()).cloned().unwrap_or_default();
        if pads.is_empty() { self.new_pad(&ctx); return; }
        let cur = { let c = self.st.str("padCur"); if pads.iter().any(|x| x["id"].as_str() == Some(c.as_str())) { c } else { pads[0]["id"].as_str().unwrap_or("").to_string() } };
        if self.pad.id != cur { self.save_pad(&ctx); let html = pads.iter().find(|x| x["id"].as_str() == Some(cur.as_str())).and_then(|x| x["html"].as_str()).unwrap_or(""); self.pad = PadEdit { id: cur.clone(), text: html_to_text(html), dirty: None, popped: self.pad.popped }; }
        if !self.pad.popped { self.header(ui, p, "Notes", "Type # for a heading, - for a bullet, [ ] for a checkbox", false); }
        let w = ui.available_width();
        let list_w = if self.pad.popped || w < 640.0 { 0.0 } else { 220.0 };
        let top = ui.cursor().top();
        let mut pick = None; let mut del = None;
        if list_w > 0.0 {
            let mut lui = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(Pos2::new(ui.cursor().left(), top), Vec2::new(list_w, 1e6))).layout(egui::Layout::top_down(egui::Align::Min)));
            lui.spacing_mut().item_spacing.y = 0.0;
            if pill(&mut lui, p, "New note", Pill::Ink, Some(crate::ui::ic_plus)).clicked() { self.new_pad(&ctx); }
            lui.add_space(10.0);
            for x in &pads {
                let id = x["id"].as_str().unwrap_or("").to_string();
                let t = if id == self.pad.id { first_line(&self.pad.text) } else { first_line(&html_to_text(x["html"].as_str().unwrap_or(""))) };
                let (r, resp) = lui.allocate_exact_size(Vec2::new(list_w - 10.0, P), Sense::click());
                let sel = id == self.pad.id;
                if sel { lui.painter().rect_filled(r.shrink2(Vec2::new(0.0, 3.0)), CornerRadius::same(6), alpha(p.ink, 30)); } else if resp.hovered() { lui.painter().rect_filled(r.shrink2(Vec2::new(0.0, 3.0)), CornerRadius::same(6), alpha(p.ink, 14)); }
                let g = theme::one_line(lui.painter(), if t.is_empty() { "Untitled note" } else { &t }, hand_m(22.0), if sel { p.ink } else { p.t1 }, r.width() - 12.0);
                lui.painter().galley(Pos2::new(r.left() + 6.0, r.bottom() + 1.0 - g.size().y), g, p.t1);
                let l = t.clone(); resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, sel, &l));
                if resp.clicked() { pick = Some(id.clone()); }
                resp.context_menu(|ui| { if ui.button("Delete note").clicked() { del = Some(id.clone()); ui.close(); } });
            }
        }
        let ex = ui.cursor().left() + list_w + if list_w > 0.0 { 20.0 } else { 0.0 };
        let mut eui = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(Pos2::new(ex, top), Vec2::new(w - (ex - ui.cursor().left()), 1e6))).layout(egui::Layout::top_down(egui::Align::Min)));
        eui.spacing_mut().item_spacing.y = 0.0;
        // toolbar
        let (tr, _) = eui.allocate_exact_size(Vec2::new(eui.available_width(), P), Sense::hover());
        let mut tui = eui.new_child(egui::UiBuilder::new().max_rect(tr).layout(egui::Layout::left_to_right(egui::Align::Center)));
        tui.spacing_mut().item_spacing.x = 4.0;
        let mut insert: Option<&str> = None;
        for (label, ins, tip) in [("H1", "# ", "Heading"), ("H2", "## ", "Smaller heading"), ("•", "- ", "Bullet"), ("1.", "1. ", "Numbered"), ("☐", "[ ] ", "Checkbox"), ("“", "> ", "Quote")] { if chip(&mut tui, p, label, false).on_hover_text(tip).clicked() { insert = Some(ins); } }
        tui.add_space(10.0);
        let words = self.pad.text.split_whitespace().count();
        let boxes = self.pad.text.lines().filter(|l| l.trim_start().starts_with("[ ]") || l.trim_start().starts_with("[x]")).count();
        let ticked = self.pad.text.lines().filter(|l| l.trim_start().starts_with("[x]")).count();
        tui.label(egui::RichText::new(format!("{words} words{}", if boxes > 0 { format!(" · {ticked}/{boxes} checked") } else { String::new() })).font(note(13.0)).color(p.t3));
        tui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if self.pad.popped { if chip(ui, p, "Back to CheckList", true).clicked() { self.pop_pad(false, &ctx); } }
            else if chip(ui, p, "Pop out", false).on_hover_text("A small window that stays on top of other apps").clicked() { self.pop_pad(true, &ctx); }
        });
        eui.add_space(12.0);
        // the page itself
        let te_id = egui::Id::new(("pad", &self.pad.id));
        let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, wrap: f32| { let mut job = pad_layout(buf.as_str(), p); job.wrap.max_width = wrap; ui.fonts_mut(|f| f.layout_job(job)) };
        let te = egui::TextEdit::multiline(&mut self.pad.text).id(te_id).frame(egui::Frame::NONE).desired_width(f32::INFINITY).desired_rows(18).layouter(&mut layouter).hint_text("Start typing…");
        let out = te.show(&mut eui);
        if out.response.changed() { self.pad.dirty = Some(Instant::now()); let c = ctx.clone(); std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(900)); c.request_repaint(); }); }
        // click a checkbox to tick it
        if out.response.clicked() {
            if let Some(cr) = out.cursor_range {
                let idx = cr.primary.index;
                let start = self.pad.text.char_indices().map(|(i, _)| i).take_while(|_| true).collect::<Vec<_>>();
                let byte = start.get(idx).copied().unwrap_or(self.pad.text.len());
                let ls = self.pad.text[..byte].rfind('\n').map_or(0, |i| i + 1);
                let rest = &self.pad.text[ls..];
                let ind = rest.len() - rest.trim_start().len();
                let col = byte - ls;
                if col <= ind + 3 && (rest.trim_start().starts_with("[ ]") || rest.trim_start().starts_with("[x]")) {
                    let at = ls + ind + 1;
                    let ch = if &self.pad.text[at..at + 1] == "x" { " " } else { "x" };
                    self.pad.text.replace_range(at..at + 1, ch);
                    self.pad.dirty = Some(Instant::now());
                }
            }
        }
        if let Some(ins) = insert {
            let byte = out.cursor_range.map(|cr| { let i = cr.primary.index; self.pad.text.char_indices().nth(i).map(|(b, _)| b).unwrap_or(self.pad.text.len()) }).unwrap_or(self.pad.text.len());
            let ls = self.pad.text[..byte].rfind('\n').map_or(0, |i| i + 1);
            let line = &self.pad.text[ls..];
            let marker_len = ["### ", "## ", "# ", "- ", "1. ", "[ ] ", "[x] ", "> "].iter().find(|m| line.starts_with(**m)).map_or(0, |m| m.len());
            self.pad.text.replace_range(ls..ls + marker_len, ins);
            self.pad.dirty = Some(Instant::now());
            out.response.request_focus();
        }
        // Enter continues a list
        if out.response.has_focus() && eui.input(|i| i.key_pressed(egui::Key::Enter)) {
            if let Some(cr) = out.cursor_range {
                let byte = self.pad.text.char_indices().nth(cr.primary.index).map(|(b, _)| b).unwrap_or(self.pad.text.len());
                let prev_end = self.pad.text[..byte].trim_end_matches('\n').len();
                let ls = self.pad.text[..prev_end].rfind('\n').map_or(0, |i| i + 1);
                let prev = self.pad.text[ls..prev_end].to_string();
                let cont = if prev.starts_with("- ") && prev.len() > 2 { Some("- ".to_string()) } else if prev.starts_with("[ ] ") || prev.starts_with("[x] ") { if prev.len() > 4 { Some("[ ] ".into()) } else { None } } else if let Some(n) = prev.split_once(". ").and_then(|(n, r)| if r.is_empty() { None } else { n.parse::<u32>().ok() }) { Some(format!("{}. ", n + 1)) } else { None };
                if let Some(c) = cont {
                    self.pad.text.insert_str(byte, &c);
                    let mut st = out.state.clone();
                    let ni = cr.primary.index + c.chars().count();
                    st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(ni))));
                    st.store(&ctx, te_id);
                    self.pad.dirty = Some(Instant::now());
                }
            }
        }
        let used = eui.min_rect().bottom().max(ui.min_rect().bottom()) - top;
        ui.allocate_space(Vec2::new(w, used));
        if let Some(id) = pick { self.save_pad(&ctx); self.st.s.insert("padCur".into(), id.into()); self.st.save(); }
        if let Some(id) = del { if let Some(Value::Array(a)) = self.st.s.get_mut("pads") { a.retain(|x| x["id"].as_str() != Some(id.as_str())); } if self.pad.id == id { self.pad.id.clear(); } self.commit(&ctx); }
        if self.pad.dirty.map_or(false, |t| t.elapsed() > Duration::from_millis(800)) { self.save_pad(&ctx); }
    }

    fn new_pad(&mut self, ctx: &egui::Context) {
        self.save_pad(ctx);
        let id = format!("pad:{}", Store::now_ms());
        if !self.st.s.get("pads").map_or(false, |v| v.is_array()) { self.st.s.insert("pads".into(), json!([])); }
        if let Some(Value::Array(a)) = self.st.s.get_mut("pads") { a.insert(0, json!({"id": id, "html": "", "at": Store::now_ms(), "paper": "auto", "font": "sans", "size": "m"})); }
        self.st.s.insert("padCur".into(), id.into());
        self.commit(ctx);
    }
    pub fn save_pad(&mut self, ctx: &egui::Context) {
        if self.pad.dirty.is_none() || self.pad.id.is_empty() { return; }
        self.pad.dirty = None;
        let html = text_to_html(&self.pad.text);
        let id = self.pad.id.clone();
        if let Some(x) = self.st.s.get_mut("pads").and_then(|v| v.as_array_mut()).and_then(|a| a.iter_mut().find(|x| x["id"].as_str() == Some(id.as_str()))) { x["html"] = html.into(); x["at"] = Store::now_ms().into(); }
        self.commit(ctx);
    }
    /// Pop out: the window shrinks to just this note and stays on top of other apps.
    fn pop_pad(&mut self, on: bool, ctx: &egui::Context) {
        self.pad.popped = on;
        if on {
            self.pad_prev = Some(ctx.input(|i| i.viewport().inner_rect.map(|r| r.size()).unwrap_or(Vec2::new(1180.0, 780.0))));
            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(Vec2::new(300.0, 300.0)));
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(Vec2::new(440.0, 640.0)));
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(egui::WindowLevel::AlwaysOnTop));
        } else {
            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(egui::WindowLevel::Normal));
            ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(self.pad_prev.take().unwrap_or(Vec2::new(1180.0, 780.0))));
            ctx.send_viewport_cmd(egui::ViewportCommand::MinInnerSize(Vec2::new(560.0, 420.0)));
        }
    }

    /// The popped-out note: the whole window is the note.
    pub fn popped_note(&mut self, root: &mut Ui, p: &Pal) {
        egui::CentralPanel::default().frame(egui::Frame::default().fill(p.paper)).show_inside(root, |ui| {
            let full = ui.max_rect();
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let top = ui.min_rect().top();
                theme::paper(ui.painter(), ui.clip_rect(), top, P, Some(full.left() + 30.0), p);
                let inner = Rect::from_min_max(Pos2::new(full.left() + 44.0, top + P * 0.0), Pos2::new(full.right() - 14.0, top + 1e6));
                let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(egui::Align::Min)));
                self.notes_page(&mut cui, p);
                ui.allocate_space(Vec2::new(full.width() - 20.0, cui.min_rect().height() + P));
            });
        });
    }

    // ---------- focus timer ----------
    pub fn timer_for(&self) -> Option<String> { self.st.s.get("timer").and_then(|t| t["id"].as_str()).map(String::from) }
    fn timer_left_ms(&self) -> Option<i64> {
        let t = self.st.s.get("timer")?;
        if let Some(l) = t["left"].as_i64() { return Some(l.max(0)); }
        t["ends"].as_i64().map(|e| (e - Store::now_ms()).max(0))
    }
    pub fn start_timer(&mut self, min: f64, id: Option<String>, ctx: &egui::Context) {
        let it = id.as_ref().and_then(|i| model::all_items(&self.st).into_iter().find(|x| &x.id == i));
        let dur = (min * 60_000.0).round() as i64;
        self.st.s.insert("timer".into(), json!({"id": it.as_ref().map(|i| i.id.clone()), "title": it.as_ref().map(|i| i.title.clone()).unwrap_or_default(), "dur": dur, "ends": Store::now_ms() + dur}));
        self.st.obj_mut("ui").insert("timerMin".into(), min.into());
        self.st.save(); self.timer_open = true; self.timer_tick(ctx);
    }
    fn timer_tick(&self, ctx: &egui::Context) { let c = ctx.clone(); std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(1000)); c.request_repaint(); }); }
    /// Called from background work: rings when time's up, even with the window hidden.
    pub fn timer_check(&mut self, ctx: &egui::Context) {
        let Some(t) = self.st.s.get("timer").cloned() else { return };
        if t["left"].is_number() || t["rang"].as_bool().unwrap_or(false) { return; }
        let Some(e) = t["ends"].as_i64() else { return };
        if Store::now_ms() >= e {
            let title = t["title"].as_str().unwrap_or("");
            desktop::notify("Time's up!", if title.is_empty() { "Your focus timer finished." } else { title });
            desktop::beep();
            if let Some(x) = self.st.s.get_mut("timer") { x["rang"] = true.into(); }
            self.st.save();
            self.timer_open = true;
            desktop::show_main();
        } else if e - Store::now_ms() < 31_000 { let c = ctx.clone(); let wait = (e - Store::now_ms()).max(0) as u64; std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(wait + 50)); c.request_repaint(); }); }
    }

    /// The focus screen: a big countdown, and today's list on the side.
    pub fn focus_view(&mut self, root: &mut Ui, p: &Pal) {
        let ctx = root.ctx().clone();
        egui::CentralPanel::default().frame(egui::Frame::default().fill(p.paper)).show_inside(root, |ui| {
            let r = ui.max_rect();
            theme::paper(ui.painter(), r, r.top(), P, Some(r.left() + 62.0), p);
            let mut close = false;
            let tr = Rect::from_min_size(Pos2::new(r.right() - 50.0, r.top() + 12.0), Vec2::splat(36.0));
            let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(tr));
            if icon_btn(&mut cui, p, "Close focus", ic_close).clicked() { close = true; }
            let left = self.timer_left_ms();
            let running = self.st.s.get("timer").map_or(false, |t| t["ends"].is_number() && !t["left"].is_number());
            let rang = self.st.s.get("timer").map_or(false, |t| t["rang"].as_bool().unwrap_or(false));
            let title = self.st.s.get("timer").and_then(|t| t["title"].as_str().map(String::from)).unwrap_or_default();
            let c = Pos2::new(r.center().x, r.top() + r.height() * 0.36);
            let big = match left { Some(ms) => mmss(ms), None => "Focus timer".into() };
            if running { theme::glow_circle(ui.painter(), c, 4.0, p.ink, 0.0); }
            ui.painter().text(c, Align2::CENTER_CENTER, &big, plain(if left.is_some() { 112.0 } else { 64.0 }), if rang { p.red } else { p.t1 });
            let sub = if rang { "Time's up! Take a short break.".to_string() } else if left.is_none() { "Pick how long to focus.".into() } else if title.is_empty() { if running { "Focusing".into() } else { "Paused".into() } } else { format!("Working on {title}") };
            ui.painter().text(c + Vec2::new(0.0, 90.0), Align2::CENTER_CENTER, &sub, note(18.0), p.t2);
            if let (Some(ms), Some(dur)) = (left, self.st.s.get("timer").and_then(|t| t["dur"].as_i64())) {
                // a pencil line that shrinks as time passes
                let w = 420.0; let frac = (ms as f32 / dur.max(1) as f32).clamp(0.0, 1.0);
                let y = c.y + 128.0;
                ui.painter().line_segment([Pos2::new(c.x - w / 2.0, y), Pos2::new(c.x + w / 2.0, y)], Stroke::new(3.0, alpha(p.t3, 80)));
                ui.painter().line_segment([Pos2::new(c.x - w / 2.0, y), Pos2::new(c.x - w / 2.0 + w * frac, y)], Stroke::new(3.5, p.ink));
            }
            let br = Rect::from_center_size(c + Vec2::new(0.0, 190.0), Vec2::new(520.0, 40.0));
            let mut bui = ui.new_child(egui::UiBuilder::new().max_rect(br).layout(egui::Layout::left_to_right(egui::Align::Center)));
            bui.spacing_mut().item_spacing.x = 8.0;
            let sel_id = self.st.s.get("timer").and_then(|t| t["id"].as_str().map(String::from));
            if left.is_some() && !rang {
                let pad: f32 = (520.0 - 3.0 * 120.0) / 2.0; bui.add_space(pad.max(0.0));
                if running { if pill(&mut bui, p, "Pause", Pill::Outline, None).clicked() { if let (Some(ms), Some(t)) = (left, self.st.s.get_mut("timer")) { t["left"] = ms.into(); t.as_object_mut().unwrap().remove("ends"); } self.st.save(); } }
                else if pill(&mut bui, p, "Resume", Pill::Ink, None).clicked() { if let (Some(ms), Some(t)) = (left, self.st.s.get_mut("timer")) { t["ends"] = (Store::now_ms() + ms).into(); t.as_object_mut().unwrap().remove("left"); } self.st.save(); }
                if pill(&mut bui, p, "+5 min", Pill::Outline, None).clicked() { if let Some(t) = self.st.s.get_mut("timer") { if let Some(e) = t["ends"].as_i64() { t["ends"] = (e + 300_000).into(); } if let Some(l) = t["left"].as_i64() { t["left"] = (l + 300_000).into(); } let d = t["dur"].as_i64().unwrap_or(0); t["dur"] = (d + 300_000).into(); } self.st.save(); }
                if pill(&mut bui, p, "Stop", Pill::Ghost, None).clicked() { self.st.s.remove("timer"); self.st.save(); }
            } else {
                bui.add_space(40.0);
                for m in [5.0, 15.0, 25.0, 45.0, 60.0] { if pill(&mut bui, p, &format!("{m} min"), if m == 25.0 { Pill::Ink } else { Pill::Outline }, None).clicked() { self.start_timer(m, sel_id.clone(), &ctx); } }
            }
            if running { self.timer_tick(&ctx); }
            if close || ctx.input(|i| i.key_pressed(egui::Key::Escape)) { self.timer_open = false; }
        });
    }

    /// A small "focus 12:34" tag in the corner while a timer runs.
    pub fn timer_tag(&mut self, ctx: &egui::Context, p: &Pal) {
        let Some(ms) = self.timer_left_ms() else { return };
        let running = self.st.s.get("timer").map_or(false, |t| t["ends"].is_number() && !t["left"].is_number());
        egui::Area::new("timertag".into()).order(egui::Order::Foreground).anchor(Align2::RIGHT_BOTTOM, Vec2::new(-22.0, -22.0)).show(ctx, |ui| {
            let r = pill(ui, p, &format!("{}  {}", if running { "Focus" } else { "Paused" }, mmss(ms)), Pill::Outline, Some(crate::ui::ic_clock));
            if r.clicked() { self.timer_open = true; }
        });
        if running { self.timer_tick(ctx); }
    }
}

fn plan_card(ui: &mut Ui, p: &Pal, v: &Vis, cname: &str, cc: Color32, w: f32) {
    egui::Frame::default().fill(p.sheet).stroke(Stroke::new(1.0, if v.over { p.red } else { p.sheet_line })).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
        ui.set_width(w - 16.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let r = ui.max_rect();
            ui.add(egui::Label::new(egui::RichText::new(&v.it.title).font(hand_m(20.0)).color(p.ink)).truncate());
            ui.add(egui::Label::new(egui::RichText::new(format!("{cname} · {}", if v.over { "overdue".to_string() } else { format!("due {}", model::day_name(v.d).to_lowercase()) })).font(note(12.0)).color(if v.over { p.red } else { p.t2 })).truncate());
            let h = ui.min_rect().height();
            ui.painter().rect_filled(Rect::from_min_size(Pos2::new(r.left() - 8.0, r.top() - 6.0), Vec2::new(3.0, h + 12.0)), CornerRadius::same(2), cc);
        });
    });
}

pub fn mmss(ms: i64) -> String { let t = (ms + 999) / 1000; let (h, m, s) = (t / 3600, (t % 3600) / 60, t % 60); if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") } }

/// A due date read from an announcement sentence ("by 12/5", "Friday", "tonight"); tomorrow if none.
fn guess_date(t: &str) -> chrono::DateTime<Local> {
    let low = t.to_lowercase();
    let now = Local::now().date_naive();
    let d = fetch::text_date(&low).or_else(|| if low.contains("today") || low.contains("tonight") { Some(now) } else { None }).or_else(|| {
        let names = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"];
        names.iter().position(|n| low.contains(*n)).map(|w| { let cur = chrono::Datelike::weekday(&now).num_days_from_sunday() as i64; let diff = (w as i64 - cur + 7) % 7; now + CDur::days(if diff == 0 { 7 } else { diff }) })
    }).unwrap_or(now + CDur::days(1));
    model::at_time(d, 23, 59)
}

// ---------- notes: saved as simple HTML so the phone shows them the same ----------

fn first_line(t: &str) -> String { t.lines().map(|l| l.trim_start_matches(['#', '-', '>', ' ']).trim_start_matches("[ ]").trim_start_matches("[x]").trim().to_string()).find(|l| !l.is_empty()).unwrap_or_default() }

fn esc(s: &str) -> String { s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;") }
fn inline_html(s: &str) -> String {
    let e = esc(s);
    let re = regex::Regex::new(r"\*\*(.+?)\*\*").unwrap();
    re.replace_all(&e, "<b>$1</b>").into_owned()
}

pub fn text_to_html(t: &str) -> String {
    let mut out = String::new();
    let mut list: Option<&str> = None;
    let close = |out: &mut String, list: &mut Option<&str>| { if let Some(l) = list.take() { out.push_str(if l == "ol" { "</ol>" } else { "</ul>" }); } };
    for line in t.lines() {
        let (kind, body) = if let Some(b) = line.strip_prefix("### ") { ("h3", b) } else if let Some(b) = line.strip_prefix("## ") { ("h2", b) } else if let Some(b) = line.strip_prefix("# ") { ("h1", b) }
            else if let Some(b) = line.strip_prefix("[ ] ") { ("cl0", b) } else if let Some(b) = line.strip_prefix("[x] ") { ("cl1", b) } else if let Some(b) = line.strip_prefix("- ") { ("ul", b) }
            else if let Some((n, b)) = line.split_once(". ").filter(|(n, _)| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit())) { let _ = n; ("ol", b) }
            else if let Some(b) = line.strip_prefix("> ") { ("q", b) } else if line.trim() == "---" { ("hr", "") } else { ("p", line) };
        let lk = match kind { "ul" => Some("ul"), "ol" => Some("ol"), "cl0" | "cl1" => Some("cl"), _ => None };
        if lk != list { close(&mut out, &mut list); if let Some(l) = lk { out.push_str(match l { "ol" => "<ol>", "cl" => "<ul class=\"cl\">", _ => "<ul>" }); list = Some(l); } }
        match kind {
            "h1" | "h2" | "h3" => out.push_str(&format!("<{kind}>{}</{kind}>", inline_html(body))),
            "ul" | "ol" => out.push_str(&format!("<li>{}</li>", inline_html(body))),
            "cl0" => out.push_str(&format!("<li data-c=\"0\">{}</li>", inline_html(body))),
            "cl1" => out.push_str(&format!("<li data-c=\"1\">{}</li>", inline_html(body))),
            "q" => out.push_str(&format!("<blockquote>{}</blockquote>", inline_html(body))),
            "hr" => out.push_str("<hr>"),
            _ => out.push_str(&format!("<p>{}</p>", if body.is_empty() { "<br>".into() } else { inline_html(body) })),
        }
    }
    close(&mut out, &mut list);
    out
}

pub fn html_to_text(h: &str) -> String {
    let re = |p: &str| regex::Regex::new(p).unwrap();
    let s = h.replace('\r', "").replace('\n', " ");
    let inline = |x: &str| -> String {
        let x = re(r"(?i)<(b|strong)>(.*?)</(b|strong)>").replace_all(x, "**$2**");
        let x = re(r"(?i)<br\s*/?>").replace_all(&x, " ");
        let x = re(r"(?s)<[^>]*>").replace_all(&x, "");
        x.replace("&nbsp;", " ").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&").trim().to_string()
    };
    let block = re(r#"(?is)<(h[1-3]|ul|ol|blockquote|p|div)([^>]*)>(.*?)</(h[1-3]|ul|ol|blockquote|p|div)>|<hr[^>]*>|([^<]+)"#);
    let li = re(r"(?is)<li([^>]*)>(.*?)</li>");
    let mut out: Vec<String> = vec![];
    for c in block.captures_iter(&s) {
        if let Some(t) = c.get(5) { let t = inline(t.as_str()); if !t.is_empty() { out.push(t); } continue; }
        let Some(tag) = c.get(1) else { out.push("---".into()); continue };
        let (tag, attrs, body) = (tag.as_str().to_lowercase(), c.get(2).map_or("", |m| m.as_str()), c.get(3).map_or("", |m| m.as_str()));
        match tag.as_str() {
            "h1" => out.push(format!("# {}", inline(body))), "h2" => out.push(format!("## {}", inline(body))), "h3" => out.push(format!("### {}", inline(body))),
            "blockquote" => out.push(format!("> {}", inline(body))),
            "ul" if attrs.contains("cl") => for l in li.captures_iter(body) { out.push(format!("{} {}", if l[1].contains("data-c=\"1\"") { "[x]" } else { "[ ]" }, inline(&l[2]))); },
            "ul" => for l in li.captures_iter(body) { out.push(format!("- {}", inline(&l[2]))); },
            "ol" => for (n, l) in li.captures_iter(body).enumerate() { out.push(format!("{}. {}", n + 1, inline(&l[2]))); },
            _ => out.push(inline(body)),
        }
    }
    while out.last().map_or(false, |l| l.is_empty()) { out.pop(); }
    out.join("\n")
}

/// How the note looks while you type: headings big, checkboxes and bullets in pen.
fn pad_layout(text: &str, p: &Pal) -> egui::text::LayoutJob {
    let mut job = egui::text::LayoutJob::default();
    let body = egui::TextFormat { font_id: note(17.0), color: p.t1, line_height: Some(P), valign: egui::Align::BOTTOM, ..Default::default() };
    for (i, line) in text.split_inclusive('\n').enumerate() {
        let _ = i;
        let (marker, rest, fmt): (&str, &str, egui::TextFormat) = if let Some(r) = line.strip_prefix("# ") { ("# ", r, egui::TextFormat { font_id: hand(34.0), color: p.t1, line_height: Some(2.0 * P), ..body.clone() }) }
            else if let Some(r) = line.strip_prefix("## ") { ("## ", r, egui::TextFormat { font_id: hand(28.0), color: p.t1, line_height: Some(P), ..body.clone() }) }
            else if let Some(r) = line.strip_prefix("### ") { ("### ", r, egui::TextFormat { font_id: hand(24.0), color: p.t2, line_height: Some(P), ..body.clone() }) }
            else if let Some(r) = line.strip_prefix("[x] ") { ("[x] ", r, egui::TextFormat { color: p.t3, strikethrough: Stroke::new(1.2, p.t3), ..body.clone() }) }
            else if let Some(r) = line.strip_prefix("[ ] ") { ("[ ] ", r, body.clone()) }
            else if let Some(r) = line.strip_prefix("- ") { ("- ", r, body.clone()) }
            else if let Some(r) = line.strip_prefix("> ") { ("> ", r, egui::TextFormat { color: p.t2, italics: true, ..body.clone() }) }
            else { ("", line, body.clone()) };
        if !marker.is_empty() {
            let mf = egui::TextFormat { color: if marker.starts_with('#') { alpha(p.t3, 120) } else { p.ink }, font_id: if marker.starts_with('[') || marker == "- " { egui::FontId::monospace(15.0) } else { fmt.font_id.clone() }, ..fmt.clone() };
            job.append(marker, 0.0, mf);
        }
        // **bold**
        let mut rest_s = rest;
        while let Some(a) = rest_s.find("**") {
            if let Some(b) = rest_s[a + 2..].find("**") {
                job.append(&rest_s[..a], 0.0, fmt.clone());
                job.append("**", 0.0, egui::TextFormat { color: alpha(p.t3, 90), ..fmt.clone() });
                job.append(&rest_s[a + 2..a + 2 + b], 0.0, egui::TextFormat { font_id: if theme::clean() { theme::bold(fmt.font_id.size) } else { note_b(fmt.font_id.size) }, ..fmt.clone() });
                job.append("**", 0.0, egui::TextFormat { color: alpha(p.t3, 90), ..fmt.clone() });
                rest_s = &rest_s[a + 2 + b + 2..];
            } else { break; }
        }
        job.append(rest_s, 0.0, fmt);
    }
    if text.is_empty() { job.append("", 0.0, body); }
    let _ = hex("#000000");
    job
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn notes_round_trip_with_the_phone_format() {
        let t = "# Physics\nRead **ch 7** tonight\n- bring calculator\n[ ] lab report\n[x] quiz corrections\n1. first\n2. second\n> quote\n---\nend";
        let h = text_to_html(t);
        assert!(h.contains("<ul class=\"cl\"><li data-c=\"0\">lab report</li><li data-c=\"1\">quiz corrections</li></ul>"), "{h}");
        assert_eq!(html_to_text(&h), t);
        assert_eq!(html_to_text("<h1>Keep me</h1>"), "# Keep me");
        assert_eq!(mmss(65_000), "1:05");
    }
}

// ---------- keeping teacher docs up to date ----------
impl App {
    fn doc_ids(&self) -> Vec<String> {
        let mut v: Vec<String> = self.st.obj("schedules").map(|m| m.values().filter_map(|s| s["url"].as_str().and_then(crate::sched::doc_id)).collect()).unwrap_or_default();
        v.sort(); v.dedup(); v
    }
    /// Called from background work.
    pub fn docs_tick(&mut self, ctx: &egui::Context) {
        let due = self.doc_last.map_or(self.started.elapsed() > Duration::from_secs(25), |t| t.elapsed() > Duration::from_secs(3 * 3600));
        if due && self.doc_win.is_none() && !self.doc_ids().is_empty() && !self.st.s.get("needsSignIn").and_then(|v| v.as_bool()).unwrap_or(false) {
            self.doc_last = Some(Instant::now());
            self.doc_queue = self.doc_ids();
            self.doc_next(ctx);
        }
        let pages: Vec<crate::docs::Page> = match &self.doc_win { Some(w) => w.rx.try_iter().collect(), None => vec![] };
        for pg in pages { self.doc_page(pg, ctx); }
        if let Some(w) = &self.doc_win { if w.closed() { self.doc_visible = false; self.doc_win = None; self.doc_cur = None; } }
        if let Some((_, t)) = &self.doc_cur { if !self.doc_visible && t.elapsed() > Duration::from_secs(60) { self.doc_next(ctx); } }
        if self.doc_win.is_some() { let c = ctx.clone(); std::thread::spawn(move || { std::thread::sleep(Duration::from_secs(2)); c.request_repaint(); }); }
    }
    fn doc_url(id: &str) -> String { format!("https://docs.google.com/document/d/{id}/mobilebasic") }
    fn doc_next(&mut self, ctx: &egui::Context) {
        if self.doc_queue.is_empty() { self.doc_cur = None; if !self.doc_visible { self.doc_win = None; } return; }
        let id = self.doc_queue.remove(0);
        if self.doc_win.is_none() { match crate::docs::DocWin::open(ctx.clone()) { Ok(w) => self.doc_win = Some(w), Err(e) => { self.st.s.insert("syncErr".into(), e.into()); self.doc_queue.clear(); return; } } }
        if let Some(w) = &self.doc_win { w.go(&Self::doc_url(&id)); }
        self.doc_cur = Some((id, Instant::now()));
    }
    /// Shows the Google window on a doc so you can sign in (only needed once).
    pub fn doc_sign_in(&mut self, id: &str, ctx: &egui::Context) {
        if self.doc_win.is_none() { match crate::docs::DocWin::open(ctx.clone()) { Ok(w) => self.doc_win = Some(w), Err(e) => { self.snack(e, None, ctx); return; } } }
        self.doc_queue.clear();
        self.doc_cur = Some((id.to_string(), Instant::now()));
        self.doc_visible = true;
        if let Some(w) = &self.doc_win { w.go(&Self::doc_url(id)); w.show(true); }
    }
    fn doc_page(&mut self, pg: crate::docs::Page, ctx: &egui::Context) {
        let on_doc = pg.url.starts_with("https://docs.google.com/") && pg.url.split('?').next().unwrap_or("").ends_with("/mobilebasic");
        if on_doc {
            let Some(id) = crate::sched::doc_id(&pg.url) else { return };
            let (title, items, days) = crate::sched::parse(&pg.html);
            self.st.s.insert("googleOk".into(), true.into());
            self.st.s.remove("needsSignIn");
            let keys: Vec<String> = self.st.obj("schedules").map(|m| m.iter().filter(|(_, s)| s["url"].as_str().and_then(crate::sched::doc_id).as_deref() == Some(id.as_str())).map(|(k, _)| k.clone()).collect()).unwrap_or_default();
            for k in &keys {
                let name = self.cname(k);
                if let Some(sc) = self.st.obj_mut("schedules").get_mut(k) {
                    sc["docTitle"] = title.clone().into();
                    if !items.is_empty() { sc["items"] = Value::Array(items.clone()); sc["days"] = Value::Array(days.clone()); sc["at"] = Store::now_ms().into(); sc["name"] = name.into(); }
                }
            }
            if items.is_empty() { self.st.s.insert("syncErr".into(), format!("Signed in, but \"{}\" has no \"Week of…\" table CheckList can read.", if title.is_empty() { "that doc" } else { &title }).into()); }
            else { self.st.s.insert("syncAt".into(), Store::now_ms().into()); if self.doc_visible { self.snack(format!("Connected \"{title}\". It stays up to date on its own now."), None, ctx); } }
            self.commit(ctx);
            if self.doc_visible { self.doc_visible = false; if let Some(w) = &self.doc_win { w.show(false); } }
            if self.doc_cur.as_ref().map_or(false, |c| c.0 == id) { self.doc_next(ctx); }
            return;
        }
        // A background read that lands anywhere else was sent to Google's sign-in page.
        if !self.doc_visible && self.doc_cur.is_some() && !pg.url.starts_with("https://docs.google.com/") {
            self.st.s.insert("needsSignIn".into(), true.into());
            self.doc_queue.clear(); self.doc_cur = None; self.doc_win = None;
            self.st.save();
        }
    }

    /// Settings: connect a teacher's doc to a class, and see the ones you have.
    pub fn docs_settings_ui(&mut self, ui: &mut Ui, p: &Pal) {
        let ctx = ui.ctx().clone();
        crate::settings::sec(ui, p, "Teacher schedules");
        let scheds = self.st.obj("schedules").cloned().unwrap_or_default();
        if self.st.s.get("needsSignIn").and_then(|v| v.as_bool()).unwrap_or(false) {
            if let Some(id) = self.doc_ids().into_iter().next() {
                crate::settings::row(ui, p, "Google signed you out", "Sign in again so your teacher docs keep updating", |ui| { if chip(ui, p, "Sign in", true).clicked() { self.st.s.remove("needsSignIn"); self.doc_sign_in(&id, &ctx); } });
            }
        }
        for (cid, sc) in scheds {
            let at = sc["at"].as_i64().filter(|t| *t > 0).map(|t| { let d = (Store::now_ms() - t) / 86_400_000; if d < 1 { "updated today".to_string() } else { format!("updated {d} days ago") } }).unwrap_or_else(|| "not read yet".into());
            let title = sc["docTitle"].as_str().unwrap_or("").to_string();
            let name = self.cname(&cid);
            let url = sc["url"].as_str().unwrap_or("").to_string();
            let id = crate::sched::doc_id(&url);
            crate::settings::row(ui, p, &name, &format!("{}{at}", if title.is_empty() { String::new() } else { format!("\"{title}\", ") }), |ui| {
                if url.starts_with("https://") && chip(ui, p, "Open", false).clicked() { open_url(&url); }
                if let Some(id) = &id { if chip(ui, p, "Update now", false).clicked() { self.doc_queue = vec![id.clone()]; self.doc_next(&ctx); self.snack("Reading the doc…".into(), None, &ctx); } }
                if chip(ui, p, "Remove", false).clicked() { self.st.obj_mut("schedules").remove(&cid); self.commit(&ctx); }
            });
        }
        let classes = self.classes.clone();
        crate::settings::row(ui, p, "Add a teacher's Google Doc", "Paste the doc's link and pick its class. It keeps itself up to date.", |ui| {
            ui.add(egui::TextEdit::singleline(&mut self.set.doc_link).hint_text("https://docs.google.com/document/d/…").desired_width(200.0));
            let cur = classes.iter().find(|c| c.0 == self.set.doc_class).map(|c| c.1.clone()).unwrap_or_else(|| "Class".into());
            egui::ComboBox::from_id_salt("doccls").selected_text(cur).width(120.0).show_ui(ui, |ui| { for (id, n) in &classes { ui.selectable_value(&mut self.set.doc_class, id.clone(), n); } });
            let ok = crate::sched::doc_id(&self.set.doc_link).is_some() && !self.set.doc_class.is_empty();
            if ui.add_enabled(ok, egui::Button::new("Connect")).clicked() {
                let id = crate::sched::doc_id(&self.set.doc_link).unwrap();
                let c = self.set.doc_class.clone();
                let name = self.cname(&c);
                let old = self.st.obj("schedules").and_then(|m| m.get(&c)).cloned().unwrap_or(json!({"items": [], "at": 0}));
                let mut sc = old.as_object().cloned().unwrap_or_default();
                sc.insert("name".into(), name.into()); sc.insert("url".into(), format!("https://docs.google.com/document/d/{id}/edit").into());
                self.st.obj_mut("schedules").insert(c, Value::Object(sc));
                self.set.doc_link.clear(); self.commit(&ctx);
                if self.st.s.get("googleOk").and_then(|v| v.as_bool()).unwrap_or(false) { self.doc_queue = vec![id]; self.doc_next(&ctx); self.snack("Reading the doc…".into(), None, &ctx); }
                else { self.doc_sign_in(&id, &ctx); }
            }
        });
        if !cfg!(windows) { line_text(ui, "Teacher docs are read on Windows.", note(14.0), p.t3); }
        let err = self.st.str("syncErr");
        if !err.is_empty() && err.contains("doc") { line_text(ui, &err, note(14.0), p.red); }
    }
}

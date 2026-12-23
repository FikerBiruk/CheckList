//! The Settings page.
use crate::model;
use crate::theme::{self, hand, hex, note, note_b, Pal};
use crate::ui::{chip, line_text, pill, toggle, Pill, P};
use crate::{desktop, sync, App, Msg, VERSION};
use egui::{self, Color32, CornerRadius, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use serde_json::Value;

const PENS: [(&str, &str); 8] = [("#5b8cff", "Blue"), ("#8b7bff", "Violet"), ("#e879c6", "Pink"), ("#ff7a6b", "Coral"), ("#f5a524", "Amber"), ("#4cc38a", "Green"), ("#2ec5d3", "Cyan"), ("#c3c8d1", "Silver")];
const CLASS_COLORS: [&str; 12] = ["#3b5bdb", "#e03131", "#2f9e44", "#e8710a", "#8e44d8", "#d6336c", "#0c8599", "#f08c00", "#5c940d", "#c2255c", "#1971c2", "#868e96"];

impl App {
    pub fn settings_page(&mut self, ui: &mut Ui, p: &Pal) {
        let ctx = ui.ctx().clone();
        self.header(ui, p, "Settings", "Everything is saved as you change it.", false);
        let w = ui.available_width().min(760.0);
        ui.set_max_width(w);

        // ----- Look -----
        sec(ui, p, "How it looks");
        row(ui, p, "Theme", "Dark, light, or follow Windows", |ui| {
            let cur = self.st.ui_str("look");
            for (v, l) in [("dark", "Dark"), ("light", "Light"), ("system", "System")] { if chip(ui, p, l, cur == v || (cur.is_empty() && v == "dark")).clicked() { self.set_ui("look", v.into(), &ctx); } }
        });
        row(ui, p, "Accent color", "The glow on buttons, check marks and the page you're on", |ui| {
            let cur = self.st.ui_str("accent");
            for (c, name) in PENS { if swatch(ui, hex(c), cur.eq_ignore_ascii_case(c) || (!cur.starts_with('#') && c == "#5b8cff"), name).clicked() { self.set_ui("accent", c.into(), &ctx); } }
        });
        row(ui, p, "Rows", "How much room each item gets", |ui| {
            let compact = self.st.ui_str("density") == "compact";
            if chip(ui, p, "Comfortable", !compact).clicked() { self.set_ui("density", "comfy".into(), &ctx); }
            if chip(ui, p, "Compact", compact).clicked() { self.set_ui("density", "compact".into(), &ctx); }
        });
        row(ui, p, "Countdowns for tests", "Upcoming tests on the side of Today", |ui| {
            let mut on = self.ui_bool("autoCountdowns", true);
            if toggle(ui, p, &mut on, "Countdowns for tests").clicked() { self.set_ui("autoCountdowns", on.into(), &ctx); }
        });

        // ----- Reminders -----
        sec(ui, p, "Reminders");
        for (key, tkey, def_on, def_t, label, sub) in [("remind", "remindTime", true, "19:00", "Evening reminder", "What's due tomorrow"), ("morning", "morningTime", false, "07:00", "Morning summary", "What's due and planned today")] {
            row(ui, p, label, sub, |ui| {
                let mut on = self.ui_bool(key, def_on);
                if toggle(ui, p, &mut on, label).clicked() { self.set_ui(key, on.into(), &ctx); }
                ui.add_space(6.0);
                let t = { let s = self.st.ui_str(tkey); if s.is_empty() { def_t.to_string() } else { s } };
                let (h, m) = model::parse_clock(&t).unwrap_or((19, 0));
                let mut txt = model::clock_text(h, m);
                let id = egui::Id::new(("rt", key));
                let mut buf: String = ui.data(|d| d.get_temp(id)).unwrap_or(txt.clone());
                let te = ui.add_enabled(on, egui::TextEdit::singleline(&mut buf).font(note(15.0)).desired_width(84.0));
                if te.lost_focus() { if let Some((h, m)) = model::parse_clock(&buf) { txt = model::clock_text(h, m); self.set_ui(tkey, format!("{h:02}:{m:02}").into(), &ctx); } buf = txt; }
                ui.data_mut(|d| d.insert_temp(id, buf));
            });
        }
        row(ui, p, "New grades", "Tell me when a teacher grades something", |ui| {
            let mut on = self.ui_bool("notifyGrades", true);
            if toggle(ui, p, &mut on, "New grade notifications").clicked() { self.set_ui("notifyGrades", on.into(), &ctx); }
        });
        row(ui, p, "Try it", "Reminders pop up near the clock, even with the window closed", |ui| {
            if chip(ui, p, "Send a test reminder", false).clicked() {
                let vis = model::visible(&self.st);
                let (t, b) = crate::remind::message(&self.st, &vis, "eve", true).unwrap_or(("CheckList".into(), "Reminders are working.".into()));
                desktop::notify(&t, &b);
                if !desktop::tray_ok() { self.snack("Reminders show up on Windows, from the tray icon.".into(), None, &ctx); }
            }
        });

        // ----- Window -----
        sec(ui, p, "Window");
        row(ui, p, "Keep running in the tray", "Closing the window keeps CheckList next to the clock, so reminders still come", |ui| {
            let mut on = self.ui_bool("closeToTray", true);
            if toggle(ui, p, &mut on, "Keep running in the tray").clicked() { self.set_ui("closeToTray", on.into(), &ctx); }
        });
        row(ui, p, "Open at sign-in", "Start CheckList in the tray when you sign in to Windows", |ui| {
            let id = egui::Id::new("autostart");
            let mut on: bool = ui.data(|d| d.get_temp(id)).unwrap_or_else(desktop::autostart);
            if toggle(ui, p, &mut on, "Open at sign-in").clicked() { desktop::set_autostart(on); }
            ui.data_mut(|d| d.insert_temp(id, on));
        });

        // ----- Canvas -----
        sec(ui, p, "Canvas");
        row(ui, p, "Check off in Canvas too", "Checking something off here also marks it done in Canvas's To Do", |ui| {
            let mut on = self.ui_bool("syncCanvas", true);
            if toggle(ui, p, &mut on, "Check off in Canvas too").clicked() { self.set_ui("syncCanvas", on.into(), &ctx); }
        });
        row(ui, p, "Look ahead", "How far ahead to show work", |ui| {
            let cur = self.st.num("aheadDays", 14);
            for n in [7, 14, 21, 30] { if chip(ui, p, &format!("{n} days"), cur == n).clicked() { self.st.s.insert("aheadDays".into(), n.into()); self.commit(&ctx); self.refresh(&ctx); } }
        });
        row(ui, p, "Overdue window", "Older missing work stays hidden", |ui| {
            let cur = self.st.num("missingDays", 14);
            for n in [3, 7, 14, 30] { if chip(ui, p, &format!("{n} days"), cur == n).clicked() { self.st.s.insert("missingDays".into(), n.into()); self.commit(&ctx); self.refresh(&ctx); } }
        });
        row(ui, p, "Hide exit tickets", "Leave out exit cards and exit tickets", |ui| {
            let mut on = self.st.s.get("hideExit").and_then(|v| v.as_bool()).unwrap_or(false);
            if toggle(ui, p, &mut on, "Hide exit tickets").clicked() { self.st.s.insert("hideExit".into(), on.into()); self.commit(&ctx); }
        });
        row(ui, p, "Check Canvas every", "While CheckList is running", |ui| {
            let cur = self.st.obj("ui").and_then(|u| u.get("refreshMin")).and_then(|v| v.as_u64()).unwrap_or(15);
            for (n, l) in [(5u64, "5 min"), (15, "15 min"), (30, "30 min"), (60, "hour")] { if chip(ui, p, l, cur == n).clicked() { self.set_ui("refreshMin", n.into(), &ctx); } }
        });
        row(ui, p, "Access token", "Saved on this PC. Replace it if Canvas stops accepting it", |ui| {
            ui.add(egui::TextEdit::singleline(&mut self.set.token).password(true).hint_text("Paste a new token").desired_width(200.0));
            if !self.set.token.is_empty() && chip(ui, p, "Save", true).clicked() { if self.set.base.is_empty() { self.set.base = self.st.str("base"); } self.connect_canvas(&ctx); self.snack("Token saved".into(), None, &ctx); }
        });

        // ----- Classes -----
        sec(ui, p, "Classes");
        let mut ids = model::course_ids(&self.st); ids.retain(|i| i != "other" && i != "personal");
        let real: Vec<String> = self.classes.iter().map(|c| c.0.clone()).collect();
        ids.sort_by_key(|i| (!real.contains(i), self.cname(i)));
        if ids.is_empty() { line_text(ui, "Your classes show up here after CheckList connects to Canvas.", note(14.5), p.t2); }
        for id in ids {
            let name = self.cname(&id);
            let hidden = self.st.has("hiddenClasses", &id);
            let shown = real.contains(&id);
            let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), P), Sense::hover());
            let mut rui = ui.new_child(egui::UiBuilder::new().max_rect(r).layout(egui::Layout::left_to_right(egui::Align::Center)));
            // color dot opens a palette
            let cid = egui::Id::new(("cc", &id));
            let dot = rui.allocate_exact_size(Vec2::splat(24.0), Sense::click()).1;
            let col = self.ccolor(&id);
            rui.painter().circle_filled(dot.rect.center(), 8.0, col);
            let nm = name.clone(); dot.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Change {nm}'s color")));
            if dot.clicked() { rui.data_mut(|d| { let o: bool = d.get_temp(cid).unwrap_or(false); d.insert_temp(cid, !o); }); }
            rui.add_space(6.0);
            let renaming = self.set.renaming.as_ref().map_or(false, |r| r.0 == id);
            if renaming {
                let mut txt = self.set.renaming.as_ref().unwrap().1.clone();
                let te = rui.add(egui::TextEdit::singleline(&mut txt).desired_width(200.0));
                te.request_focus();
                if te.lost_focus() {
                    let t = txt.trim().to_string();
                    if t.is_empty() { self.st.obj_mut("renames").remove(&id); } else { self.st.obj_mut("renames").insert(id.clone(), t.into()); }
                    self.set.renaming = None; self.commit(&ctx);
                } else { self.set.renaming = Some((id.clone(), txt)); }
            } else {
                rui.label(egui::RichText::new(&name).font(theme::plain(14.0)).color(if hidden || !shown { p.t3 } else { p.t1 }));
                rui.add_space(8.0);
                let why = if hidden { "hidden by you".to_string() } else if !shown { "ended, hidden automatically".into() } else { let n = self.vis.iter().filter(|v| v.it.course == id).count(); if n == 0 { "nothing due right now".into() } else { format!("{n} to do") } };
                rui.label(egui::RichText::new(why).font(note(13.0)).color(p.t3));
            }
            rui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mut on = !hidden && (shown || self.st.has("shownClasses", &id));
                if toggle(ui, p, &mut on, &format!("Show {name}")).clicked() {
                    if on { self.st.obj_mut("hiddenClasses").remove(&id); if !shown { self.st.obj_mut("shownClasses").insert(id.clone(), true.into()); } }
                    else { self.st.obj_mut("hiddenClasses").insert(id.clone(), crate::state::Store::now_ms().into()); self.st.obj_mut("shownClasses").remove(&id); }
                    self.commit(&ctx);
                }
                if !renaming && ui.add(egui::Button::new(egui::RichText::new("Rename").font(note(13.5))).frame(false)).clicked() { self.set.renaming = Some((id.clone(), name.clone())); }
            });
            if ui.data(|d| d.get_temp::<bool>(cid)).unwrap_or(false) {
                let (r2, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), P), Sense::hover());
                let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(r2.translate(Vec2::new(30.0, 0.0))).layout(egui::Layout::left_to_right(egui::Align::Center)));
                for c in CLASS_COLORS { if swatch(&mut cui, hex(c), col == hex(c), c).clicked() { self.st.obj_mut("classColors").insert(id.clone(), c.into()); ui.data_mut(|d| d.insert_temp(cid, false)); self.commit(&ctx); } }
            }
        }

        // ----- Teacher docs -----
        self.docs_settings(ui, p);

        // ----- Sync -----
        sec(ui, p, "Phone and other computers");
        match self.sync_cfg.clone() {
            None => {
                line_text(ui, "Sync your list with your phone and other computers. Your check-offs, notes and settings follow you.", note(14.5), p.t2);
                row(ui, p, "Turn on sync", "Makes a private sync space for you", |ui| {
                    if chip(ui, p, "Turn on", true).clicked() { self.set.msg = "Setting up…".into(); self.set.msg_err = false; self.job(Job::NewAccount); }
                });
                row(ui, p, "Already set up somewhere else?", "Paste the setup code from your other device", |ui| {
                    ui.add(egui::TextEdit::singleline(&mut self.set.code).hint_text("Setup code").desired_width(220.0));
                    if !self.set.code.trim().is_empty() && chip(ui, p, "Join", true).clicked() { let c = self.set.code.clone(); self.set.msg = "Connecting…".into(); self.set.msg_err = false; self.job(Job::Join(c)); }
                });
            }
            Some(c) => {
                let at = self.st.s.get("syncOkAt").and_then(|v| v.as_i64()).map(|t| { let m = (crate::state::Store::now_ms() - t) / 60000; if m < 1 { "just now".to_string() } else if m < 60 { format!("{m} min ago") } else { format!("{} hr ago", m / 60) } });
                let err = self.st.str("syncErr");
                let status = if !err.is_empty() { err.clone() } else { format!("On. Last synced {}.", at.unwrap_or_else(|| "not yet".into())) };
                line_text(ui, &status, note_b(15.0), if err.is_empty() { p.green } else { p.red });
                row(ui, p, "Set up your phone", "Scan a code with your phone's camera", |ui| {
                    if chip(ui, p, "Show code", true).clicked() { self.set.show_qr = true; }
                });
                row(ui, p, "Another computer", "Copy the setup code and paste it in CheckList there. It works like a password", |ui| {
                    if chip(ui, p, "Copy setup code", false).clicked() { ui.ctx().copy_text(sync::code(&c)); self.snack("Setup code copied. Keep it private.".into(), None, &ctx); }
                });
                row(ui, p, "Let your phone read Canvas", "So the phone stays up to date when this PC is off", |ui| {
                    if chip(ui, p, "Do it", false).clicked() { self.job(Job::CanvasKey); }
                });
                row(ui, p, "Sync now", "", |ui| {
                    if chip(ui, p, "Sync now", false).clicked() { self.sync_soon = Some(std::time::Instant::now()); ctx.request_repaint(); }
                    ui.add_space(12.0);
                    if self.set.confirm_off {
                        if chip(ui, p, "Yes, turn it off", true).clicked() { sync::off(); self.sync_cfg = None; self.st.s.remove("syncBase"); self.st.save(); self.set.confirm_off = false; self.snack("Sync is off on this PC".into(), None, &ctx); }
                        if chip(ui, p, "Keep it", false).clicked() { self.set.confirm_off = false; }
                    } else if chip(ui, p, "Turn off on this PC", false).clicked() { self.set.confirm_off = true; }
                });
            }
        }
        if !self.set.msg.is_empty() { let (m, e) = (self.set.msg.clone(), self.set.msg_err); line_text(ui, &m, note(14.5), if e { p.red } else { p.t2 }); }

        // ----- Updates and reset -----
        sec(ui, p, "Updates");
        row(ui, p, &format!("CheckList {VERSION}"), "Updates download by themselves and install when you restart", |ui| {
            if chip(ui, p, "Check now", false).clicked() { self.last_update_check = None; self.snack("Checking for updates…".into(), None, &ctx); }
        });
        sec(ui, p, "Start fresh");
        row(ui, p, "Hidden items", "Bring back everything you hid", |ui| {
            let n = self.st.obj("hidden").map_or(0, |m| m.len());
            if chip(ui, p, &format!("Show {n} hidden"), false).clicked() { self.st.s.insert("hidden".into(), Value::Object(Default::default())); self.commit(&ctx); self.snack("Hidden items are back".into(), None, &ctx); }
        });
        row(ui, p, "Look", "Theme, accent and rows go back to normal", |ui| {
            if chip(ui, p, "Reset look", false).clicked() { for k in ["look", "accent", "density"] { self.st.obj_mut("ui").remove(k); } self.style_key.clear(); self.commit(&ctx); }
        });
    }

    pub fn job(&mut self, j: Job) {
        let tx = self.tx.clone();
        let base = self.st.str("base");
        let cfg = self.sync_cfg.clone();
        let ctx = self.ctx.clone();
        std::thread::spawn(move || {
            let r = match j {
                Job::NewAccount => sync::new_account().map(|c| { if let Err(e) = sync::give_canvas_key(&c, &base) { eprintln!("canvas key: {e}"); } Some(c) }),
                Job::Join(code) => sync::join(&code).map(Some),
                Job::CanvasKey => cfg.ok_or("Sync isn't on".to_string()).and_then(|c| sync::give_canvas_key(&c, &base)).map(|_| None),
            };
            let _ = tx.send(Msg::SyncSetup(r));
            if let Some(c) = ctx { c.request_repaint(); }
        });
    }

    pub fn qr_dialog(&mut self, ctx: &egui::Context, p: &Pal) {
        let Some(c) = self.sync_cfg.clone() else { self.set.show_qr = false; return };
        let url = format!("{}/#pair={}", c.server, sync::code(&c));
        let mut close = false;
        egui::Area::new("qrscrim".into()).order(egui::Order::Middle).fixed_pos(Pos2::ZERO).show(ctx, |ui| {
            let r = ctx.content_rect();
            ui.painter().rect_filled(r, CornerRadius::ZERO, Color32::from_black_alpha(80));
            if ui.allocate_rect(r, Sense::click()).clicked() { close = true; }
        });
        egui::Window::new("qr").title_bar(false).resizable(false).order(egui::Order::Foreground).anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO).frame(egui::Frame::window(&ctx.global_style()).fill(p.sheet).inner_margin(egui::Margin::same(24))).show(ctx, |ui| {
            ui.set_width(340.0);
            ui.label(egui::RichText::new("Set up your phone").font(hand(34.0)).color(p.t1));
            ui.label(egui::RichText::new("Point your phone's camera at this code and open the link.").font(note(14.5)).color(p.t2));
            ui.add_space(10.0);
            if let Ok(q) = qrcode::QrCode::new(url.as_bytes()) {
                let n = q.width(); let quiet = 3;
                let cell = (300.0 / (n + quiet * 2) as f32).floor();
                let size = cell * (n + quiet * 2) as f32;
                let (r, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
                ui.painter().rect_filled(r, CornerRadius::same(6), Color32::WHITE);
                let colors = q.to_colors();
                for y in 0..n { for x in 0..n { if colors[y * n + x] == qrcode::Color::Dark { ui.painter().rect_filled(Rect::from_min_size(r.min + Vec2::new((x + quiet) as f32 * cell, (y + quiet) as f32 * cell), Vec2::splat(cell)), CornerRadius::ZERO, Color32::BLACK); } } }
            }
            ui.add_space(10.0);
            ui.label(egui::RichText::new("iPhone: when it opens in Safari, tap Share, then Add to Home Screen.").font(note(14.0)).color(p.t1));
            ui.label(egui::RichText::new("Android: tap ⋮, then Add to Home screen.").font(note(14.0)).color(p.t1));
            ui.label(egui::RichText::new("This code works like a password. Don't share it.").font(note(13.0)).color(p.t3));
            ui.add_space(10.0);
            if pill(ui, p, "Done", Pill::Ink, None).clicked() { close = true; }
        });
        if close || ctx.input(|i| i.key_pressed(egui::Key::Escape)) { self.set.show_qr = false; }
    }
}

pub enum Job { NewAccount, Join(String), CanvasKey }

/// A section title on the paper.
pub fn sec(ui: &mut Ui, p: &Pal, title: &str) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 56.0), Sense::hover());
    ui.painter().text(Pos2::new(r.left(), r.bottom() - 14.0), egui::Align2::LEFT_CENTER, title, theme::bold(16.0), p.t1);
    ui.painter().hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, p.sheet_line));
}

/// One setting: name and a short explanation on the left, the control on the right. Two lines tall.
pub fn row(ui: &mut Ui, p: &Pal, label: &str, sub: &str, f: impl FnOnce(&mut Ui)) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 58.0), Sense::hover());
    let left_w = (r.width() * 0.5).max(260.0);
    let g = theme::one_line(ui.painter(), label, theme::plain(14.0), p.t1, left_w);
    let two = !sub.is_empty();
    ui.painter().galley(Pos2::new(r.left(), if two { r.center().y - 19.0 } else { r.center().y - g.size().y / 2.0 }), g, p.t1);
    if two { let g = theme::one_line(ui.painter(), sub, theme::plain(12.5), p.t3, left_w); ui.painter().galley(Pos2::new(r.left(), r.center().y + 2.0), g, p.t3); }
    let cr = Rect::from_min_max(Pos2::new(r.left() + left_w + 16.0, r.top() + 6.0), Pos2::new(r.right(), r.bottom() - 6.0));
    let mut cui = ui.new_child(egui::UiBuilder::new().max_rect(cr).layout(egui::Layout::left_to_right(egui::Align::Center)));
    cui.spacing_mut().item_spacing.x = 6.0;
    f(&mut cui);
}

pub fn swatch(ui: &mut Ui, c: Color32, on: bool, name: &str) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
    let n = name.to_string();
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, on, &n));
    if on { theme::glow_circle(ui.painter(), r.center(), 10.0, c, 0.8); }
    ui.painter().circle_filled(r.center(), 10.0, c);
    if on { ui.painter().circle_stroke(r.center(), 13.5, Stroke::new(1.5, c)); }
    resp.on_hover_text(name).on_hover_cursor(egui::CursorIcon::PointingHand)
}

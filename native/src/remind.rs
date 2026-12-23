//! Evening and morning reminders and alarms, with the same wording and timing as the earlier app.
use crate::model::{self, Vis};
use crate::state::Store;
use chrono::{DateTime, Local, Timelike};

fn mins(s: &str) -> Option<i64> { let (h, m) = s.trim().split_once(':')?; Some(h.parse::<i64>().ok()? * 60 + m.parse::<i64>().ok()?) }
fn plural(n: usize, w: &str) -> String { format!("{n} {w}{}", if n == 1 { "" } else { "s" }) }

fn line(st: &Store, its: &[&Vis]) -> String {
    let mut s = its.iter().take(3).map(|v| format!("{}: {}", model::course_name(st, &v.it.course), v.it.title)).collect::<Vec<_>>().join(" · ");
    if its.len() > 3 { s += &format!(" · +{} more", its.len() - 3); }
    s
}

/// The reminder's title and text, or None when there's nothing to say.
pub fn message(st: &Store, vis: &[Vis], key: &str, force: bool) -> Option<(String, String)> {
    let over = vis.iter().filter(|v| v.over).count();
    if key == "eve" {
        let its: Vec<&Vis> = vis.iter().filter(|v| !v.over && model::day_diff(v.d) == 1).collect();
        let tests = its.iter().filter(|v| v.k == "test").count();
        if its.is_empty() && over == 0 && !force { return None; }
        let title = if !its.is_empty() { format!("{} due tomorrow{}", plural(its.len(), "thing"), if tests > 0 { format!(" ({})", plural(tests, "test")) } else { String::new() }) } else if over > 0 { format!("{over} overdue") } else { "Nothing due tomorrow".into() };
        let mut body = if its.is_empty() { "You're all set for tomorrow.".to_string() } else { line(st, &its) };
        if over > 0 && !its.is_empty() { body += &format!(" · {over} overdue"); }
        Some((title, body))
    } else {
        let today = Local::now().format("%Y-%m-%d").to_string();
        let plan = st.obj("plan");
        let its: Vec<&Vis> = vis.iter().filter(|v| v.over || model::day_diff(v.d) == 0 || plan.and_then(|p| p.get(&v.it.id)).and_then(|x| x.as_str()) == Some(&today)).collect();
        if its.is_empty() && !force { return None; }
        Some(if its.is_empty() { ("Nothing due today".into(), "Enjoy the day.".into()) } else { (format!("Today: {} to do", plural(its.len(), "thing")), line(st, &its)) })
    }
}

/// Reminders that are due now. Marks them as sent in the state (caller saves).
pub fn due(st: &mut Store, vis: &[Vis], now: DateTime<Local>) -> Vec<(String, String)> {
    let mut out = vec![];
    if !st.s.contains_key("cache") { return out; }
    let t = now.format("%Y-%m-%d").to_string();
    let cur = (now.hour() * 60 + now.minute()) as i64;
    let ui = st.obj("ui").cloned().unwrap_or_default();
    for (key, on_key, on_def, at_key, at_def) in [("eve", "remind", true, "remindTime", "19:00"), ("morn", "morning", false, "morningTime", "07:00")] {
        let on = ui.get(on_key).and_then(|v| v.as_bool()).unwrap_or(on_def);
        if !on || st.obj("lastNotified").and_then(|l| l.get(key)).and_then(|v| v.as_str()) == Some(&t) { continue; }
        let Some(m) = mins(ui.get(at_key).and_then(|v| v.as_str()).unwrap_or(at_def)) else { continue };
        if cur < m || cur > m + 180 { continue; }
        st.obj_mut("lastNotified").insert(key.into(), t.clone().into());
        if let Some(msg) = message(st, vis, key, false) { out.push(msg); }
    }
    // Alarms set on an assignment: ring once, up to 6 hours late; drop older ones.
    let alarms = st.obj("alarms").cloned().unwrap_or_default();
    for (id, a) in alarms {
        let Some(at) = a.get("at").and_then(|v| v.as_str()).and_then(|s| DateTime::parse_from_rfc3339(s).ok()) else { st.obj_mut("alarms").remove(&id); continue };
        let late = now.signed_duration_since(at).num_minutes();
        if late >= 0 {
            st.obj_mut("alarms").remove(&id);
            if late < 360 {
                let title = a.get("title").and_then(|v| v.as_str()).unwrap_or("Alarm");
                let course = a.get("course").and_then(|v| v.as_str()).map(|c| model::course_name(st, c)).unwrap_or_default();
                out.push((format!("Alarm: {title}"), if course.is_empty() { "Time's up.".into() } else { course }));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn evening_reminder_like_the_old_app() {
        let dir = tempfile::tempdir().unwrap();
        let tomorrow = (Local::now() + chrono::Duration::days(1)).date_naive().and_hms_opt(23, 59, 0).unwrap().and_local_timezone(Local).unwrap().to_rfc3339();
        let st_json = json!({"cache": {"items": [
            {"id": "assignment:1", "type": "assignment", "raw": "Worksheet 4", "title": "Worksheet 4", "course": "11", "courseName": "AP Calc", "due": tomorrow, "url": "", "submitted": false, "submittable": true},
            {"id": "quiz:2", "type": "quiz", "raw": "Unit 3 Test", "title": "Unit 3 Test", "course": "11", "courseName": "AP Calc", "due": tomorrow, "url": "", "submitted": false, "submittable": true}
        ]}, "courses": [{"id": "11", "name": "AP Calc"}]});
        std::fs::write(dir.path().join("state.json"), st_json.to_string()).unwrap();
        let mut st = Store::load_from(dir.path().join("state.json"));
        let vis = model::visible(&st);
        let (t, b) = message(&st, &vis, "eve", false).unwrap();
        assert_eq!(t, "2 things due tomorrow (1 test)");
        assert!(b.contains("Worksheet 4") && b.contains(" · "), "{b}");
        let at7 = Local::now().with_hour(19).unwrap().with_minute(5).unwrap();
        assert_eq!(due(&mut st, &vis, at7).len(), 1);
        assert_eq!(due(&mut st, &vis, at7).len(), 0, "only once a day");
    }
}

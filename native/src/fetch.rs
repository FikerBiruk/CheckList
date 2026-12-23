//! Everything one refresh downloads from Canvas: planner items, classes, announcements, grades,
//! quizzes and tests found in class modules, and your name. Same rules as the earlier app.
use crate::canvas::{self, get, get_all};
use crate::model::{self, clean_title, parse_time, Item};
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate};
use regex::Regex;
use serde_json::{json, Value};
use std::sync::OnceLock;

pub struct Bundle {
    pub items: Vec<(Item, Option<Value>, bool)>,
    pub courses: Vec<Value>,
    pub anns: Option<Vec<Value>>,
    pub grades: Option<Vec<Value>>,
    pub modules: Vec<Value>,
    pub mod_raw: Option<Value>,
    pub me: Option<String>,
}

pub struct Ask { pub base: String, pub missing: i64, pub ahead: i64, pub sync_canvas: bool, pub hidden_classes: Vec<String>, pub mod_raw: Option<Value>, pub known_tests: Vec<(String, String, String)>, pub want_me: bool }

fn rx(cell: &'static OnceLock<Regex>, p: &str) -> &'static Regex { cell.get_or_init(|| Regex::new(p).unwrap()) }
macro_rules! re { ($p:expr) => {{ static C: OnceLock<Regex> = OnceLock::new(); rx(&C, $p) }}; }

fn sid(v: &Value) -> String { match v { Value::Number(n) => n.to_string(), Value::String(s) => s.clone(), _ => String::new() } }

pub fn run(a: Ask) -> Result<Bundle, String> {
    let base = a.base.trim_end_matches('/').to_string();
    let items = canvas::fetch_items(&base, a.missing, a.ahead, a.sync_canvas)?;
    let courses: Vec<Value> = canvas::fetch_courses(&base).unwrap_or_default().into_iter().filter(|c| !c["id"].is_null() && c["name"].is_string())
        .map(|c| json!({"id": sid(&c["id"]), "name": c["name"], "start": c.pointer("/term/start_at").cloned().filter(|v| !v.is_null()).or(c.get("start_at").cloned()).unwrap_or(Value::Null), "end": c.pointer("/term/end_at").cloned().filter(|v| !v.is_null()).or(c.get("end_at").cloned()).unwrap_or(Value::Null)})).collect();
    // Classes worth scanning: current ones you haven't hidden.
    let scan: Vec<String> = courses.iter().filter(|c| !a.hidden_classes.contains(&c["id"].as_str().unwrap_or("").to_string()))
        .filter(|c| c["end"].as_str().and_then(parse_time).map_or(true, |e| e > Local::now() - Duration::days(1))).map(|c| c["id"].as_str().unwrap_or("").to_string()).take(15).collect();
    let anns = if courses.is_empty() { Some(vec![]) } else { fetch_anns(&base, &courses).ok() };
    let grades = fetch_grades(&base, &scan).ok();
    let (mod_raw, fresh) = match a.mod_raw { Some(r) => (r, false), None => (fetch_module_raw(&base, &scan), true) };
    let known: Vec<(String, String, String)> = items.iter().map(|(i, _, _)| (i.id.clone(), i.course.clone(), i.raw.clone())).chain(a.known_tests.into_iter()).collect();
    let modules = map_modules(&mod_raw, &known, a.missing);
    let me = if a.want_me { get(&base, &format!("{base}/api/v1/users/self")).ok().and_then(|(j, _)| j["short_name"].as_str().or(j["name"].as_str()).map(String::from)) } else { None };
    Ok(Bundle { items, courses, anns, grades, modules, mod_raw: if fresh { Some(mod_raw) } else { None }, me })
}

// ---------- announcements ----------

pub fn html_text(h: &str) -> String {
    let s = re!(r"(?i)<br\s*/?>").replace_all(h, "\n");
    let s = re!(r"(?i)</(p|div|li|h[1-6]|tr)>").replace_all(&s, "\n");
    let s = re!(r"(?s)<[^>]*>").replace_all(&s, "");
    let s = s.replace("&nbsp;", " ").replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace('\u{a0}', " ");
    let s = re!(r"[ \t]+").replace_all(&s, " ");
    re!(r"\n\s*\n+").replace_all(&s, "\n").trim().to_string()
}

fn fetch_anns(base: &str, courses: &[Value]) -> Result<Vec<Value>, String> {
    let t = Local::now().date_naive();
    let qs: Vec<String> = courses.iter().map(|c| format!("context_codes%5B%5D=course_{}", c["id"].as_str().unwrap_or(""))).collect();
    let (j, _) = get(base, &format!("{base}/api/v1/announcements?{}&start_date={}&end_date={}&per_page=50", qs.join("&"), t - Duration::days(7), t + Duration::days(1)))?;
    let cut = Local::now() - Duration::days(7);
    let action = re!(r"(?i)\b(due|bring|test|quiz|exam|finish|complete|turn(ed)? in|submit|study|read|sign(ed)?|return|deadline|tomorrow|tonight|make sure|don'?t forget|remember to|needs? to|must|by (mon|tues|wednes|thurs|fri|satur|sun)day)\b|\b\d{1,2}/\d{1,2}\b");
    let mut out: Vec<Value> = j.as_array().cloned().unwrap_or_default().into_iter().filter(|x| x["posted_at"].as_str().and_then(parse_time).map_or(false, |d| d >= cut)).map(|x| {
        let course = x["context_code"].as_str().unwrap_or("").trim_start_matches("course_").to_string();
        let text = html_text(x["message"].as_str().unwrap_or(""));
        let flags: Vec<String> = re!(r"(?:[.!?])\s+|\n+").split(&text).map(|z| z.trim().to_string()).filter(|z| z.len() > 8 && z.len() < 320 && action.is_match(z)).collect();
        let cname = courses.iter().find(|c| c["id"].as_str() == Some(course.as_str())).and_then(|c| c["name"].as_str()).unwrap_or("Class");
        json!({"id": format!("ann:{}", sid(&x["id"])), "course": course, "courseName": cname, "title": x["title"].as_str().unwrap_or("Announcement"), "posted": x["posted_at"], "url": x["html_url"].as_str().unwrap_or(""), "text": text, "flags": flags})
    }).collect();
    out.sort_by(|a, b| b["posted"].as_str().cmp(&a["posted"].as_str()));
    Ok(out)
}

// ---------- grades ----------

fn fetch_grades(base: &str, scan: &[String]) -> Result<Vec<Value>, String> {
    let since = (chrono::Utc::now() - Duration::days(60)).to_rfc3339_opts(chrono::SecondsFormat::Secs, true).replace(':', "%3A").replace('+', "%2B");
    let mut all = vec![];
    for c in scan {
        let url = format!("{base}/api/v1/courses/{c}/students/submissions?student_ids%5B%5D=self&include%5B%5D=assignment&include%5B%5D=submission_comments&graded_since={since}&per_page=100");
        if let Ok(list) = get_all(base, url) { for mut x in list { x["course_id"] = c.clone().into(); all.push(x); } }
    }
    let mut out: Vec<Value> = all.into_iter().filter(|x| x["graded_at"].is_string() && x["assignment"].is_object() && (!x["score"].is_null() || x["excused"].as_bool().unwrap_or(false))).map(|x| {
        let a = &x["assignment"];
        let html = a["html_url"].as_str().unwrap_or("");
        let comments: Vec<Value> = x["submission_comments"].as_array().cloned().unwrap_or_default().into_iter().filter(|c| c["comment"].is_string()).map(|c| json!({"who": c["author_name"].as_str().unwrap_or("Teacher"), "text": c["comment"], "at": c["created_at"]})).collect();
        json!({"id": format!("g:{}", sid(&x["id"])), "course": x["course_id"].as_str().map(String::from).unwrap_or_else(|| sid(&a["course_id"])), "title": clean_title(a["name"].as_str().unwrap_or("Untitled")),
            "score": x["score"], "grade": x["grade"], "out": a["points_possible"], "type": a["grading_type"].as_str().unwrap_or("points"), "at": x["graded_at"],
            "excused": x["excused"].as_bool().unwrap_or(false), "late": x["late"].as_bool().unwrap_or(false), "missing": x["missing"].as_bool().unwrap_or(false), "due": a["due_at"],
            "url": if html.starts_with("http") { html.to_string() } else if html.is_empty() { String::new() } else { format!("{base}{html}") }, "comments": comments})
    }).collect();
    out.sort_by(|a, b| b["at"].as_str().cmp(&a["at"].as_str()));
    Ok(out)
}

fn num(v: &Value) -> String { v.as_f64().map(|n| { let r = (n * 100.0).round() / 100.0; if r.fract() == 0.0 { format!("{}", r as i64) } else { format!("{r}") } }).unwrap_or_default() }
pub fn score_text(g: &Value) -> String {
    if g["excused"].as_bool().unwrap_or(false) { return "Excused".into(); }
    match g["type"].as_str().unwrap_or("points") {
        "pass_fail" => if g["grade"].as_str() == Some("complete") { "Complete".into() } else { "Incomplete".into() },
        "letter_grade" | "gpa_scale" => format!("{} ({}/{})", g["grade"].as_str().unwrap_or(""), num(&g["score"]), num(&g["out"])),
        _ => if g["out"].as_f64().map_or(false, |o| o > 0.0) { format!("{}/{}", num(&g["score"]), num(&g["out"])) } else { format!("{} pts", num(&g["score"])) },
    }
}
pub fn percent(g: &Value) -> Option<f64> { let (s, o) = (g["score"].as_f64()?, g["out"].as_f64()?); if o > 0.0 { Some(s / o * 100.0) } else { None } }
pub fn grade_key(g: &Value) -> String { format!("{}@{}", g["id"].as_str().unwrap_or(""), g["at"].as_str().unwrap_or("")) }

// ---------- quizzes and tests in class modules ----------

fn fetch_module_raw(base: &str, scan: &[String]) -> Value {
    let mut raw = serde_json::Map::new();
    for c in scan {
        let url = format!("{base}/api/v1/courses/{c}/modules?include%5B%5D=items&include%5B%5D=content_details&per_page=50");
        match get_all(base, url) {
            Ok(mods) => { raw.insert(c.clone(), Value::Array(mods.into_iter().map(|m| json!({"id": m["id"], "name": m["name"], "items": m["items"].as_array().cloned().unwrap_or_default().into_iter().map(|x| json!({"id": x["id"], "title": x["title"], "type": x["type"], "content_id": x["content_id"], "html_url": x["html_url"], "due_at": x.pointer("/content_details/due_at").cloned().filter(|v| !v.is_null()).or(x.pointer("/content_details/lock_at").cloned()).unwrap_or(Value::Null)})).collect::<Vec<_>>()})).collect())); }
            Err(e) => { raw.insert(c.clone(), json!({"err": e})); }
        }
    }
    Value::Object(raw)
}

fn infer_date(m: u32, d: u32) -> Option<NaiveDate> {
    let now = Local::now().date_naive();
    [now.year() - 1, now.year(), now.year() + 1].into_iter().filter_map(|y| NaiveDate::from_ymd_opt(y, m, d)).min_by_key(|c| (*c - now).num_days().abs())
}
pub fn text_date(low: &str) -> Option<NaiveDate> {
    if let Some(c) = re!(r"(?:^|[^\d.])(\d{1,2})/(\d{1,2})(?:/\d{2,4})?(?:[^\d/]|$)").captures(low) {
        let (m, d) = (c[1].parse::<u32>().ok()?, c[2].parse::<u32>().ok()?);
        if (1..=12).contains(&m) && (1..=31).contains(&d) { return infer_date(m, d); }
    }
    let c = re!(r"\b(jan|feb|mar|apr|may|jun|jul|aug|sep|oct|nov|dec)[a-z]*\.?\s+(\d{1,2})(?:st|nd|rd|th)?\b").captures(low)?;
    let m = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"].iter().position(|x| *x == &c[1])? as u32 + 1;
    infer_date(m, c[2].parse().ok()?)
}
fn title_date(t: &str, module: &str) -> Option<DateTime<Local>> {
    let (low, md) = (t.to_lowercase(), module.to_lowercase());
    let week_mod = re!(r"\bweek\b").is_match(&md) || re!(r"\d/\d+\s*[-–]\s*\d").is_match(&md);
    let mut d = text_date(&low);
    if d.is_none() {
        if let Some(c) = re!(r"\b(sun|mon|tue|tues|wed|weds|thu|thur|thurs|fri|sat)(?:day|nesday|sday|urday|s)?\b\.?").captures(&low) {
            let want = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"].iter().position(|w| c[1].starts_with(w)).unwrap_or(0) as i64;
            let start = if week_mod { text_date(&md) } else { None }.unwrap_or_else(|| Local::now().date_naive());
            let cur = start.weekday().num_days_from_sunday() as i64;
            d = Some(start + Duration::days((want - cur + 7) % 7));
        } else if !md.is_empty() && !week_mod { d = text_date(&md); }
    }
    let d = d?;
    let dd = (d - Local::now().date_naive()).num_days();
    if !(-14..=90).contains(&dd) { return None; }
    Some(model::at_time(d, 7, 45))
}

fn norm_key(t: &str) -> Option<String> {
    let s = t.to_lowercase();
    let r = re!(r"(\d+\.\d+)(\s*-\s*\d+\.\d+)?").find(&s)?;
    let w = re!(r"\b(quiz|test|review|homework|hw)\b").captures(&s)?;
    Some(format!("{}:{}", if &w[1] == "hw" { "homework" } else { &w[1] }, r.as_str().replace(char::is_whitespace, "")))
}

/// Quizzes and tests listed in class modules that aren't already on your list.
fn map_modules(raw: &Value, known: &[(String, String, String)], missing: i64) -> Vec<Value> {
    let test = re!(r"(?i)\b(test|exam|quiz|quizzes|assessment|midterm|final|summative|frq|mcq|lab practical)\b");
    let not_test = re!(r"(?i)\b(exit|warm[-\s]?up|practice|review|study guide|retake form|corrections?|check[-\s]?in)\b");
    let mut out = vec![]; let mut seen = std::collections::HashSet::new();
    let Some(by) = raw.as_object() else { return out };
    for (cid, mods) in by {
        let Some(mods) = mods.as_array() else { continue };
        let with_items: Vec<&Value> = mods.iter().filter(|m| m["items"].as_array().map_or(false, |a| !a.is_empty())).collect();
        let mut recent: Vec<String> = with_items.iter().rev().take(3).map(|m| sid(&m["id"])).collect();
        for m in &with_items { if let Some(d) = text_date(&m["name"].as_str().unwrap_or("").to_lowercase()) { if (d - Local::now().date_naive()).num_days().abs() <= 21 { recent.push(sid(&m["id"])); } } }
        for m in mods {
            let mname = m["name"].as_str().unwrap_or("");
            for x in m["items"].as_array().into_iter().flatten() {
                let t = x["title"].as_str().unwrap_or("").trim().to_string();
                if t.is_empty() || !test.is_match(&t) || not_test.is_match(&t) { continue; }
                let typ = x["type"].as_str().unwrap_or("");
                if !["Quiz", "Assignment", "SubHeader", "Page", "Discussion", "ExternalTool", "ExternalUrl", "File"].contains(&typ) { continue; }
                if typ == "File" && !re!(r"(?i)\b(test|exam|quiz)\b.*\b(on|is|date|day)\b|\d/\d").is_match(&t) { continue; }
                let cid_s = sid(&x["content_id"]);
                let pid = match typ { "Quiz" => Some(format!("quiz:{cid_s}")), "Assignment" => Some(format!("assignment:{cid_s}")), "Discussion" => Some(format!("discussion_topic:{cid_s}")), _ => None };
                if pid.as_ref().map_or(false, |p| known.iter().any(|k| &k.0 == p)) { continue; }
                if let Some(k) = norm_key(&t) { if known.iter().any(|kk| &kk.1 == cid && norm_key(&kk.2).as_deref() == Some(&k) && crate::model::is_test_name(&kk.2)) { continue; } }
                let dup = format!("{cid}|{}", re!(r"\s+").replace_all(&t.to_lowercase(), " "));
                if seen.contains(&dup) { continue; }
                let mut due = x["due_at"].as_str().and_then(parse_time);
                let from = if due.is_some() { "canvas" } else { due = title_date(&t, mname); if due.is_some() { "title" } else { "" } };
                if due.is_none() && !recent.contains(&sid(&m["id"])) { continue; }
                if let Some(d) = due { if (d.date_naive() - Local::now().date_naive()).num_days() < -missing { continue; } }
                seen.insert(dup);
                let title = re!(r"\s+").replace_all(&re!(r"(?i)^\s*\((N?R)\)\s*").replace(&t, ""), " ").into_owned();
                out.push(json!({"id": format!("mod:{cid}:{}", sid(&x["id"])), "type": "module", "raw": t, "title": title, "course": cid, "due": due.map(|d| d.to_rfc3339()), "url": x["html_url"].as_str().unwrap_or(""), "k0": "test", "module": mname, "dateFrom": from, "submittable": false}));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finds_tests_in_modules_and_reads_dates() {
        let raw = json!({"5": [{"id": 1, "name": "Unit 3", "items": [{"id": 10, "title": "Unit 3 Test 12/12", "type": "SubHeader", "content_id": 0}, {"id": 11, "title": "Unit 3 Review", "type": "Page"}, {"id": 12, "title": "Quiz 3.2", "type": "Quiz", "content_id": 77}]}]});
        let out = map_modules(&raw, &[("quiz:77".into(), "5".into(), "Quiz 3.2".into())], 14);
        assert_eq!(out.len(), 1, "{out:?}");
        assert_eq!(out[0]["title"], "Unit 3 Test 12/12");
        assert!(out[0]["due"].as_str().unwrap().contains("-12-12T07:45"));
        assert_eq!(html_text("<p>Bring your <b>calculator</b>&nbsp;tomorrow</p><p>Thanks</p>"), "Bring your calculator tomorrow\nThanks");
        assert_eq!(score_text(&json!({"score": 9.5, "out": 10, "type": "points"})), "9.5/10");
    }
}

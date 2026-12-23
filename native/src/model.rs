//! What to show: the same rules the earlier app used to turn Canvas data into a list.
use crate::state::Store;
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, TimeZone};
use regex::Regex;
use serde_json::Value;
use std::sync::OnceLock;

pub const PALETTE: [&str; 10] = ["#4f6bed", "#e3008c", "#00a36c", "#ca5010", "#0099bc", "#8764b8", "#d13438", "#498205", "#c19c00", "#038387"];

fn re(cell: &'static OnceLock<Regex>, pat: &str) -> &'static Regex { cell.get_or_init(|| Regex::new(pat).unwrap()) }
macro_rules! rx { ($p:expr) => {{ static C: OnceLock<Regex> = OnceLock::new(); re(&C, $p) }}; }

pub fn is_test_name(s: &str) -> bool { rx!(r"(?i)\b(test|exam|quiz|quizzes|assessment|midterm|final|summative|frq|mcq|lab practical)\b").is_match(s) }
fn not_test_name(s: &str) -> bool { rx!(r"(?i)\b(exit|warm[-\s]?up|practice|review|study guide|retake form|corrections?|check[-\s]?in)\b").is_match(s) }
fn exit_name(s: &str) -> bool { rx!(r"(?i)\bexit\s*(card|ticket|slip)?\b").is_match(s) }

pub fn clean_title(t: &str) -> String {
    let mut s = t.to_string();
    for _ in 0..3 { s = rx!(r"\([^()]*\)").replace_all(&s, " ").into_owned(); s = rx!(r"\[[^\[\]]*\]").replace_all(&s, " ").into_owned(); }
    let s = rx!(r"\s+").replace_all(&s, " ");
    let s = s.trim_matches(|c: char| c.is_whitespace() || "-–—:|".contains(c)).to_string();
    if s.is_empty() { if t.is_empty() { "Untitled".into() } else { t.into() } } else { s }
}

const SHORT: [(&str, &str); 17] = [(r"(?i)AP.*LANG", "AP Lang"), (r"(?i)AP.*LIT", "AP Lit"), (r"(?i)AP.*CALC.*BC", "AP Calc BC"), (r"(?i)AP.*CALC", "AP Calc"), (r"(?i)AP.*STAT", "AP Stat"), (r"(?i)AP.*PHYS", "AP Physics"), (r"(?i)AP.*CHEM", "AP Chem"), (r"(?i)AP.*BIO", "AP Bio"), (r"(?i)AP.*(US|U\.S\.|UNITED STATES).*HIST", "APUSH"), (r"(?i)AP.*WORLD", "AP World"), (r"(?i)AP.*GOV", "AP Gov"), (r"(?i)AP.*PSYCH", "AP Psych"), (r"(?i)AP.*COMP.*SCI.*P", "AP CSP"), (r"(?i)AP.*COMP.*SCI", "AP CSA"), (r"(?i)AP.*SPAN", "AP Spanish"), (r"(?i)AP.*FREN", "AP French"), (r"(?i)AP.*ECON|AP.*MACRO|AP.*MICRO", "AP Econ")];
fn short_rx() -> &'static Vec<(Regex, &'static str)> { static C: OnceLock<Vec<(Regex, &'static str)>> = OnceLock::new(); C.get_or_init(|| SHORT.iter().map(|(p, v)| (Regex::new(p).unwrap(), *v)).collect()) }

pub fn short_course(st: &Store, id: &str, name: &str) -> String {
    if let Some(r) = st.obj("renames").and_then(|m| m.get(id)).and_then(|v| v.as_str()) { return r.into(); }
    let n = if name.is_empty() { "Other" } else { name };
    for (r, v) in short_rx() { if r.is_match(n) { return (*v).into(); } }
    let first = rx!(r"\s[-–|]\s|\(").split(n).next().unwrap_or(n);
    let mut s = rx!(r"(?i)\b(\d{4}|S[12]|Q[1-4]|Sem(ester)? ?\d|Period ?\d+|P\d)\b").replace_all(first, "").into_owned();
    s = rx!(r"\s+").replace_all(&s, " ").trim().to_string();
    if !s.is_empty() && s == s.to_uppercase() {
        s = s.to_lowercase().split(' ').map(|w| { let mut c = w.chars(); c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default() }).collect::<Vec<_>>().join(" ");
        s = rx!(r"\bAp\b").replace_all(&s, "AP").into_owned();
    }
    if s.chars().count() > 28 { s.chars().take(26).collect::<String>() + "…" } else if s.is_empty() { n.into() } else { s }
}

#[derive(Clone, Debug, Default)]
pub struct Item {
    pub id: String,
    pub typ: String,
    pub raw: String,
    pub title: String,
    pub course: String,
    pub course_name: String,
    pub due: Option<DateTime<Local>>,
    pub url: String,
    pub submitted: bool,
    pub submittable: bool,
    pub k0: String,
    pub module: String,
    /// For homework from a teacher's doc: what happened in class that day.
    pub ctx: String,
}

pub fn parse_time(s: &str) -> Option<DateTime<Local>> { DateTime::parse_from_rfc3339(s).ok().map(|d| d.with_timezone(&Local)) }

fn from_value(v: &Value) -> Option<Item> {
    let g = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    let course = match v.get("course") { Some(Value::String(s)) => s.clone(), Some(Value::Number(n)) => n.to_string(), _ => "other".into() };
    Some(Item {
        id: g("id"), typ: g("type"), raw: g("raw"), title: g("title"), course, course_name: g("courseName"),
        due: v.get("due").and_then(|x| x.as_str()).and_then(parse_time), url: g("url"),
        submitted: v.get("submitted").and_then(|x| x.as_bool()).unwrap_or(false),
        submittable: v.get("submittable").and_then(|x| x.as_bool()).unwrap_or(true),
        k0: g("k0"), module: g("module"), ctx: g("ctx"),
    }).filter(|i| !i.id.is_empty())
}

pub fn item_value(i: &Item) -> Value {
    serde_json::json!({"id": i.id, "type": i.typ, "raw": i.raw, "title": i.title, "course": i.course, "courseName": i.course_name,
        "due": i.due.map(|d| d.to_rfc3339()), "url": i.url, "submitted": i.submitted, "submittable": i.submittable})
}

fn norm_key(t: &str) -> Option<String> {
    let s = t.to_lowercase();
    let r = rx!(r"(\d+\.\d+)(\s*-\s*\d+\.\d+)?").find(&s)?;
    let w = rx!(r"\b(quiz|test|review|homework|hw)\b").captures(&s)?;
    let w = &w[1];
    Some(format!("{}:{}", if w == "hw" { "homework" } else { w }, r.as_str().replace(char::is_whitespace, "")))
}

/// Homework and tests read from teachers' schedule docs (the earlier app saved them already parsed).
fn sched_items(st: &Store, canvas: &[Item]) -> Vec<Item> {
    let mut out = vec![];
    let Some(scheds) = st.obj("schedules") else { return out };
    for (course, sc) in scheds {
        let name = sc.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
        for o in sc.get("items").and_then(|v| v.as_array()).into_iter().flatten() {
            let title = o.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let Some(due) = o.get("date").and_then(|v| v.as_str()).and_then(parse_time) else { continue };
            if let Some(key) = norm_key(&title) {
                if canvas.iter().any(|c| &c.course == course && norm_key(&c.raw).as_deref() == Some(&key) && c.due.map_or(false, |cd| (cd - due).num_hours().abs() < 8 * 24)) { continue; }
            }
            let k = o.get("k").and_then(|v| v.as_str()).unwrap_or("");
            let slug: String = title.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' { c } else { ' ' }).collect::<String>().split_whitespace().collect();
            let id = format!("doc:{}:{}:{}", course, due.format("%Y-%m-%d"), slug);
            let shown = if k == "hw" { rx!(r"\s+").replace_all(title.trim(), " ").into_owned() } else { clean_title(&title) };
            let shown = rx!(r"(?i)^AP\s+[A-Za-z]+\.?\s+(lesson|unit|chapter|ch\b)").replace(&shown, "$1").into_owned();
            out.push(Item { id, typ: "doc".into(), raw: title.clone(), title: shown, course: course.clone(), course_name: name.clone(), due: Some(due), url: String::new(), submitted: false, submittable: true, k0: if k == "test" { "test".into() } else { String::new() }, module: String::new(), ctx: o.get("ctx").and_then(|v| v.as_str()).unwrap_or("").into() });
        }
    }
    out
}

pub fn all_items(st: &Store) -> Vec<Item> {
    let canvas: Vec<Item> = st.s.get("cache").and_then(|c| c.get("items")).and_then(|v| v.as_array()).into_iter().flatten().filter_map(from_value).collect();
    let manual: Vec<Item> = st.s.get("manual").and_then(|v| v.as_array()).into_iter().flatten().filter_map(from_value).collect();
    let docs = sched_items(st, &canvas);
    let ov = st.obj("dueOverride");
    canvas.into_iter().chain(manual).chain(docs).map(|mut i| {
        if let Some(d) = ov.and_then(|m| m.get(&i.id)).and_then(|v| v.as_str()).and_then(parse_time) { i.due = Some(d); }
        i
    }).collect()
}

pub fn kind_of(st: &Store, it: &Item) -> &'static str {
    match st.obj("kind").and_then(|m| m.get(&it.id)).and_then(|v| v.as_str()) {
        Some("test") => "test", Some(_) => "hw",
        None => if it.k0 == "test" || (it.k0.is_empty() && is_test_name(&it.raw) && !not_test_name(&it.raw)) { "test" } else { "hw" },
    }
}

#[derive(Clone)]
pub struct Vis { pub it: Item, pub d: DateTime<Local>, pub k: &'static str, pub over: bool }

pub fn day_start(d: DateTime<Local>) -> NaiveDate { d.date_naive() }
pub fn day_diff(d: DateTime<Local>) -> i64 { (d.date_naive() - Local::now().date_naive()).num_days() }

pub fn visible(st: &Store) -> Vec<Vis> {
    let now = Local::now();
    let today = now.date_naive();
    let floor = today - Duration::days(st.num("missingDays", 14));
    let ceil = today + Duration::days(st.num("aheadDays", 14) + 1);
    let hide_exit = st.s.get("hideExit").and_then(|v| v.as_bool()).unwrap_or(false);
    let mut v: Vec<Vis> = all_items(st).into_iter().filter_map(|it| {
        if it.submitted || st.has("done", &it.id) || st.has("hidden", &it.id) || st.has("hiddenClasses", &it.course) { return None; }
        if it.typ == "doc" && !st.has("imported", &it.id) { return None; }
        let d = it.due?;
        if d.date_naive() < floor || d.date_naive() >= ceil { return None; }
        if d < now && !it.submittable && it.typ != "quiz" { return None; }
        if hide_exit && exit_name(&it.raw) { return None; }
        let k = kind_of(st, &it);
        if it.typ == "doc" && d < now && k == "test" { return None; }
        Some(Vis { d, k, over: d < now, it })
    }).collect();
    v.sort_by_key(|x| x.d);
    v
}

pub fn course_ids(st: &Store) -> Vec<String> {
    let mut ids: Vec<String> = st.s.get("courses").and_then(|v| v.as_array()).into_iter().flatten().filter_map(|c| c.get("id").map(|x| x.as_str().map(String::from).unwrap_or_else(|| x.to_string()))).collect();
    for i in all_items(st) { ids.push(i.course); }
    ids.sort(); ids.dedup(); ids
}

pub fn course_name(st: &Store, id: &str) -> String {
    let c = st.s.get("courses").and_then(|v| v.as_array()).and_then(|a| a.iter().find(|c| c.get("id").map(|x| x.as_str().map(String::from).unwrap_or_else(|| x.to_string())).as_deref() == Some(id)));
    if let Some(c) = c { return short_course(st, id, c.get("name").and_then(|v| v.as_str()).unwrap_or("Class")); }
    let n = all_items(st).into_iter().find(|i| i.course == id).map(|i| i.course_name).unwrap_or_else(|| "Class".into());
    short_course(st, id, &n)
}

pub fn color_for(st: &Store, id: &str) -> String {
    if let Some(c) = st.obj("classColors").and_then(|m| m.get(id)).and_then(|v| v.as_str()) { return c.into(); }
    let ids = course_ids(st);
    PALETTE[ids.iter().position(|x| x == id).unwrap_or(0) % PALETTE.len()].into()
}

/// Classes to list in the sidebar: the same rule as before (has work, or is a current class you haven't hidden).
pub fn real_classes(st: &Store) -> Vec<(String, String)> {
    let items = all_items(st);
    let mut v: Vec<(String, String)> = course_ids(st).into_iter().filter(|id| id != "other").filter(|id| {
        if st.has("hiddenClasses", id) { return false; }
        if st.has("shownClasses", id) || items.iter().any(|i| &i.course == id && !st.has("hidden", &i.id)) { return true; }
        st.s.get("courses").and_then(|v| v.as_array()).map_or(false, |a| a.iter().any(|c| c.get("id").and_then(|x| x.as_str()) == Some(id.as_str()) && c.get("end").and_then(|e| e.as_str()).and_then(parse_time).map_or(true, |e| e > Local::now())))
    }).map(|id| { let n = course_name(st, &id); (id, n) }).collect();
    v.sort_by(|a, b| a.1.cmp(&b.1));
    v
}

pub fn day_name(d: DateTime<Local>) -> String {
    let x = day_diff(d);
    match x { 0 => "Today".into(), 1 => "Tomorrow".into(), -1 => "Yesterday".into(), 2..=6 => d.format("%A").to_string(), _ => d.format("%a, %b %-d").to_string() }
}
pub fn time_of(d: DateTime<Local>) -> String { if d.format("%H:%M").to_string() == "23:59" { String::new() } else { d.format("%-I:%M %p").to_string() } }
pub fn due_label(d: DateTime<Local>) -> String { let t = time_of(d); if t.is_empty() { day_name(d) } else { format!("{} · {}", day_name(d), t) } }

pub fn at_time(day: NaiveDate, h: u32, m: u32) -> DateTime<Local> { Local.from_local_datetime(&day.and_hms_opt(h, m, 0).unwrap()).earliest().unwrap_or_else(Local::now) }
pub fn weekday_name(d: NaiveDate) -> String { d.weekday().to_string() }

/// Reads a time the way people type it: "7", "7pm", "7:30 pm", "19:30", "noon".
pub fn parse_clock(s: &str) -> Option<(u32, u32)> {
    let t = s.trim().to_lowercase().replace('.', "");
    if t.is_empty() { return None; }
    if t == "noon" { return Some((12, 0)); }
    if t == "midnight" { return Some((0, 0)); }
    let pm = t.ends_with("pm") || t.ends_with('p');
    let am = t.ends_with("am") || t.ends_with('a');
    let core = t.trim_end_matches("pm").trim_end_matches("am").trim_end_matches(['p', 'a']).trim();
    let (h, m) = match core.split_once(':') { Some((h, m)) => (h.trim().parse::<u32>().ok()?, m.trim().parse::<u32>().ok()?), None => (core.parse::<u32>().ok()?, 0) };
    if m > 59 { return None; }
    let h = if pm && h < 12 { h + 12 } else if am && h == 12 { 0 } else { h };
    if h > 23 { None } else { Some((h, m)) }
}
pub fn clock_text(h: u32, m: u32) -> String { let h12 = if h % 12 == 0 { 12 } else { h % 12 }; format!("{h12}:{m:02} {}", if h < 12 { "AM" } else { "PM" }) }

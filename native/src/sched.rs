//! Teachers' schedule docs: reads the "Week of 12/7" tables into tests and homework, with the
//! same rules as the earlier app (so "(NR) FCQ 12" is a test that day, "HW: p. 338" is due next class).
use crate::model;
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate};
use regex::Regex;
use serde_json::{json, Value};
use std::sync::OnceLock;

fn rx(cell: &'static OnceLock<Regex>, p: &str) -> &'static Regex { cell.get_or_init(|| Regex::new(p).unwrap()) }
macro_rules! re { ($p:expr) => {{ static C: OnceLock<Regex> = OnceLock::new(); rx(&C, $p) }}; }

fn infer_date(m: u32, d: u32) -> Option<NaiveDate> {
    let now = Local::now().date_naive();
    [now.year() - 1, now.year(), now.year() + 1].into_iter().filter_map(|y| NaiveDate::from_ymd_opt(y, m, d)).min_by_key(|c| (*c - now).num_days().abs())
}
fn text_of(h: &str) -> String {
    let s = re!(r"(?s)<[^>]*>").replace_all(h, "");
    s.replace("&nbsp;", " ").replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&#x27;", "'").replace('\u{a0}', " ")
}

/// Table rows from a doc's HTML: the first cell as text, the others as their lines (paragraphs).
pub fn table_rows(html: &str) -> Vec<Vec<Vec<String>>> {
    let mut rows = vec![];
    for tr in re!(r"(?is)<tr[^>]*>(.*?)</tr>").captures_iter(html) {
        let mut cells = vec![];
        for (i, td) in re!(r"(?is)<t[dh][^>]*>(.*?)</t[dh]>").captures_iter(&tr[1]).enumerate() {
            let c = &td[1];
            if i == 0 { cells.push(vec![text_of(c)]); continue; }
            let ps: Vec<String> = re!(r"(?is)<(p|li)[^>]*>(.*?)</(p|li)>").captures_iter(c).map(|p| text_of(&p[2])).collect();
            cells.push(if ps.is_empty() { text_of(&re!(r"(?i)<br\s*/?>").replace_all(c, "\n")).split('\n').map(String::from).collect() } else { ps });
        }
        rows.push(cells);
    }
    rows
}

pub fn doc_title(html: &str) -> String {
    re!(r"(?is)<title[^>]*>(.*?)</title>").captures(html).map(|c| re!(r"(?i)\s*-\s*Google Docs\s*$").replace(&text_of(&c[1]), "").trim().to_string()).unwrap_or_default()
}

/// School days from the "Week of M/D" rows (Monday to Friday), leaving out days off.
pub fn days_from_rows(rows: &[Vec<Vec<String>>]) -> Vec<(NaiveDate, Vec<String>)> {
    let mut days = vec![];
    for r in rows {
        let first = r.first().and_then(|c| c.first()).cloned().unwrap_or_default();
        let Some(m) = re!(r"(?i)week of\s*(\d{1,2})\s*/\s*(\d{1,2})").captures(&first) else { continue };
        let Some(mon) = infer_date(m[1].parse().unwrap_or(0), m[2].parse().unwrap_or(0)) else { continue };
        for i in 0..5 {
            let lines: Vec<String> = r.get(i + 1).cloned().unwrap_or_default().into_iter().map(|t| re!(r"\s+").replace_all(&t, " ").trim().to_string()).filter(|t| !t.is_empty()).collect();
            let off = lines.is_empty() || lines.iter().all(|l| l.to_lowercase().contains("no school"));
            if !off { days.push((mon + Duration::days(i as i64), lines)); }
        }
    }
    days
}

/// Tests and homework from the school days.
pub fn from_days(school: &[(NaiveDate, Vec<String>)]) -> Vec<Value> {
    let at = |d: NaiveDate, h: u32, m: u32| -> DateTime<Local> { model::at_time(d, h, m) };
    let mut out: Vec<Value> = vec![];
    for (i, (d, ls)) in school.iter().enumerate() {
        let txt = ls.join("\n");
        let next = school.get(i + 1).map(|x| x.0);
        let lesson: String = ls.iter().filter(|l| !re!(r"(?i)^(HW|DUE|DEADLINE)\s*:").is_match(l) && !l.to_lowercase().contains("early release")).cloned().collect::<Vec<_>>().join("; ").chars().take(160).collect();
        for l in ls {
            if let Some(c) = re!(r"(?i)^\(\s*N?R\s*\)\s*(.+)$").captures(l) {
                let t = re!(r"(?i)\s*DEADLINE:.*$").replace(&c[1], "").trim().to_string();
                if !t.is_empty() { out.push(json!({"k": "test", "title": t, "date": at(*d, 23, 59).to_rfc3339()})); continue; }
            }
            if re!(r"(?i)\bhw check\b").is_match(l) && !re!(r"(?i)eligib").is_match(l) { out.push(json!({"k": "test", "title": l.trim(), "date": at(*d, 23, 59).to_rfc3339()})); }
        }
        if let Some(due) = re!(r"(?i)DUE:\s*(?:end of class\s*)?(\d{1,2})\s*/\s*(\d{1,2})").captures(&txt) {
            let dl = re!(r"(?i)DEADLINE:\s*([\d:]+\s*[AP]M\s*)?(\d{1,2}/\d{1,2})").captures(&txt);
            let title = ls.iter().find(|l| !re!(r"(?i)^(DUE|DEADLINE|HW)\s*:").is_match(l) && !re!(r"(?i)^\(\s*N?R\s*\)").is_match(l) && !l.to_lowercase().contains("early release")).cloned().unwrap_or_else(|| "Assignment".into());
            if let Some(dd) = infer_date(due[1].parse().unwrap_or(0), due[2].parse().unwrap_or(0)) {
                let note = dl.map(|c| format!("Deadline {}{}", c.get(1).map(|x| format!("{} ", x.as_str().trim())).unwrap_or_default(), &c[2])).unwrap_or_default();
                out.push(json!({"k": "hw", "title": title, "date": at(dd, 23, 59).to_rfc3339(), "note": note}));
            }
        }
        for l in ls {
            if let Some(h) = re!(r"(?i)^HW\s*:\s*(.+)$").captures(l) {
                let hw = h[1].trim();
                if let Some(n) = next { if !re!(r"(?i)^(none|study\b|n/a)").is_match(hw) { out.push(json!({"k": "hw", "title": hw, "date": at(n, 7, 45).to_rfc3339(), "ctx": format!("{}/{}: {lesson}", d.month(), d.day())})); } }
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|o| seen.insert(format!("{}{}{}", o["k"], o["title"], o["date"])));
    out
}

/// Everything saved for a doc: its items, and its days (for Checky and for reading again later).
pub fn parse(html: &str) -> (String, Vec<Value>, Vec<Value>) {
    let days = days_from_rows(&table_rows(html));
    let items = from_days(&days);
    let dj: Vec<Value> = days.iter().map(|(d, l)| json!({"d": d.format("%Y-%m-%d").to_string(), "l": l.iter().take(12).map(|x| x.chars().take(140).collect::<String>()).collect::<Vec<_>>()})).collect();
    (doc_title(html), items, dj)
}

pub fn doc_id(url: &str) -> Option<String> {
    re!(r"/document/(?:u/\d+/)?d/([\w-]{20,})").captures(url).map(|c| c[1].to_string()).or_else(|| if re!(r"^[\w-]{20,}$").is_match(url.trim()) { Some(url.trim().to_string()) } else { None })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_a_teacher_schedule_like_before() {
        let mon = Local::now().date_naive() - Duration::days(Local::now().date_naive().weekday().num_days_from_monday() as i64);
        let html = format!(r#"<html><head><title>AP Calc BC Schedule - Google Docs</title></head><body><table>
            <tr><td>Week of {}/{}</td><td><p>6.1 Notes</p><p>HW: p. 338 (25-43 odd)</p></td><td><p>(NR) FCQ 12</p><p>6.2 Notes</p><p>HW: p. 345 (1-9)</p></td><td><p>No School</p></td><td><p>Chapter 6 HW Check</p></td><td><p>Lab DUE: {}/{}</p></td></tr></table></body></html>"#, mon.month(), mon.day(), (mon + Duration::days(6)).month(), (mon + Duration::days(6)).day());
        let (title, items, days) = parse(&html);
        assert_eq!(title, "AP Calc BC Schedule");
        assert_eq!(days.len(), 4, "the day off is left out");
        let t = |s: &str| items.iter().find(|i| i["title"] == s).cloned().unwrap_or(Value::Null);
        assert_eq!(t("FCQ 12")["k"], "test");
        assert!(t("p. 338 (25-43 odd)")["date"].as_str().unwrap().starts_with(&(mon + Duration::days(1)).format("%Y-%m-%d").to_string()), "homework is due next class");
        assert!(t("p. 338 (25-43 odd)")["ctx"].as_str().unwrap().contains("6.1 Notes"));
        assert_eq!(t("Chapter 6 HW Check")["k"], "test");
        assert_eq!(doc_id("https://docs.google.com/document/d/1AbCdEfGhIjKlMnOpQrStUvWxYz/edit"), Some("1AbCdEfGhIjKlMnOpQrStUvWxYz".into()));
    }
}

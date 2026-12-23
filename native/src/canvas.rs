//! Canvas: the same token file and the same requests as the earlier app.
use crate::model::{clean_title, is_test_name, Item, parse_time};
use crate::state::data_dir;
use serde_json::Value;

pub fn token() -> Option<String> {
    let t = std::fs::read_to_string(data_dir().join("auth.txt")).ok()?;
    let t = t.trim().trim_start_matches("Authorization: Bearer").trim().to_string();
    if t.is_empty() { None } else { Some(t) }
}
pub fn save_token(tok: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(data_dir())?;
    std::fs::write(data_dir().join("auth.txt"), tok.trim())
}

fn agent() -> ureq::Agent { ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(30)).user_agent(concat!("CheckList/", env!("CARGO_PKG_VERSION"))).build() }

pub fn get(base: &str, url: &str) -> Result<(Value, Option<String>), String> {
    if !base.starts_with("https://") || !url.starts_with(&format!("{}/api/v1/", base.trim_end_matches('/'))) { return Err("Bad Canvas address".into()); }
    let tok = token().ok_or("Canvas didn't accept your access token. It may have expired.")?;
    match agent().get(url).set("Authorization", &format!("Bearer {tok}")).call() {
        Ok(r) => {
            let next = r.header("Link").and_then(|l| l.split(',').find(|p| p.contains("rel=\"next\"")).and_then(|p| p.split(['<', '>']).nth(1)).map(String::from));
            r.into_json::<Value>().map(|j| (j, next)).map_err(|e| e.to_string())
        }
        Err(ureq::Error::Status(401, _)) => Err("Canvas didn't accept your access token. It may have expired.".into()),
        Err(ureq::Error::Status(c, _)) => Err(format!("Canvas returned error {c}. Check the Canvas address in Settings.")),
        Err(_) => Err("Couldn't reach Canvas. Check your internet connection.".into()),
    }
}

pub fn get_all(base: &str, mut url: String) -> Result<Vec<Value>, String> {
    let mut all = vec![];
    for _ in 0..10 {
        let (j, next) = get(base, &url)?;
        if let Value::Array(a) = j { all.extend(a); }
        match next { Some(n) => url = n, None => break }
    }
    Ok(all)
}

/// Planner items, shaped the same way as before.
pub fn fetch_items(base: &str, missing: i64, ahead: i64, sync_canvas: bool) -> Result<Vec<(Item, Option<Value>, bool)>, String> {
    let t = chrono::Local::now().date_naive();
    let url = format!("{base}/api/v1/planner/items?start_date={}&end_date={}&per_page=100", t - chrono::Duration::days(missing), t + chrono::Duration::days(ahead + 1));
    let all = get_all(base, url)?;
    let keep = ["assignment", "quiz", "discussion_topic", "sub_assignment", "calendar_event", "assessment_request"];
    Ok(all.into_iter().filter(|p| keep.contains(&p["plannable_type"].as_str().unwrap_or(""))).filter_map(|p| {
        let typ = p["plannable_type"].as_str()?.to_string();
        let raw = p["plannable"]["title"].as_str().or(p["plannable"]["name"].as_str()).unwrap_or("Untitled").to_string();
        let sub = &p["submissions"];
        let ov = p.get("planner_override").filter(|v| !v.is_null()).cloned();
        let ov_done = ov.as_ref().and_then(|o| o["marked_complete"].as_bool()).unwrap_or(false);
        let due = p["plannable_date"].as_str().or(p["plannable"]["due_at"].as_str()).and_then(parse_time)?;
        if typ == "calendar_event" && !is_test_name(&raw) { return None; }
        let html = p["html_url"].as_str().unwrap_or("");
        let course = match &p["course_id"] { Value::Number(n) => n.to_string(), Value::String(s) => s.clone(), _ => "other".into() };
        let it = Item {
            id: format!("{}:{}", typ, match &p["plannable_id"] { Value::Number(n) => n.to_string(), v => v.as_str().unwrap_or("").to_string() }),
            typ, title: clean_title(&raw), raw, course, course_name: p["context_name"].as_str().unwrap_or("Other").to_string(), due: Some(due),
            url: if html.starts_with("http") { html.into() } else if html.is_empty() { String::new() } else { format!("{base}{html}") },
            submitted: sub["submitted"].as_bool().unwrap_or(false) || sub["excused"].as_bool().unwrap_or(false) || sub["graded"].as_bool().unwrap_or(false) || (ov_done && !sync_canvas),
            submittable: sub.is_object(), k0: String::new(), module: String::new(),
        };
        Some((it, ov.and_then(|o| o.get("id").cloned()), ov_done))
    }).collect())
}

pub fn fetch_courses(base: &str) -> Result<Vec<Value>, String> {
    get_all(base, format!("{base}/api/v1/courses?enrollment_state=active&include%5B%5D=term&per_page=100"))
}

/// Marks an item done or not done in Canvas's own planner (only that endpoint is allowed).
pub fn write_override(base: &str, ov_id: Option<&Value>, typ: &str, pid: &str, done: bool) -> Result<Option<Value>, String> {
    let tok = token().ok_or("no token")?;
    let a = agent();
    let r = match ov_id {
        Some(id) => a.put(&format!("{base}/api/v1/planner/overrides/{}", id.as_i64().map(|n| n.to_string()).unwrap_or_else(|| id.as_str().unwrap_or("").into()))).set("Authorization", &format!("Bearer {tok}")).send_json(serde_json::json!({"marked_complete": done})),
        None => a.post(&format!("{base}/api/v1/planner/overrides")).set("Authorization", &format!("Bearer {tok}")).send_json(serde_json::json!({"plannable_type": typ, "plannable_id": pid.parse::<i64>().unwrap_or(0), "marked_complete": done})),
    };
    match r { Ok(r) => Ok(r.into_json::<Value>().ok().and_then(|j| j.get("id").cloned())), Err(e) => Err(e.to_string()) }
}

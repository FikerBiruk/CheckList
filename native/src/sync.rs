//! Sync with the phone and other computers, through the same CheckList sync server and the same
//! rules as the earlier app: a three-way merge where this device wins when both changed the same thing.
use crate::state::data_dir;
use serde_json::{Map, Value};

/// Settings that stay on each device and never sync (same list as the earlier app).
pub const SKIP: [&str; 22] = ["padCur", "tourSeen", "timer", "gradeNotified", "modCache", "pushTipDone", "view", "navCompact", "cache", "lastNotified", "seenToday", "importMigrated", "googleOk", "needsSignIn", "syncAt", "syncErr", "navClassesOpen", "syncBase", "syncOkAt", "syncFirst", "canvasUp", "lastParty"];
pub const UI_LOCAL: [&str; 4] = ["zoom", "closeToTray", "quickKey", "nav"];

#[derive(Clone)]
pub struct Cfg { pub server: String, pub id: String, pub key: String }

pub fn cfg() -> Option<Cfg> {
    let t = std::fs::read_to_string(data_dir().join("sync.json")).ok()?;
    let v: Value = serde_json::from_str(&t).ok()?;
    let g = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    let c = Cfg { server: g("server").trim_end_matches('/').to_string(), id: g("id"), key: g("key") };
    // Only the CheckList server (on workers.dev), over https.
    let ok_host = c.server.strip_prefix("https://").map_or(false, |h| !h.contains('/') && h.ends_with(".workers.dev"));
    // Tests run a local copy of the server (only with a test data folder).
    let ok_host = ok_host || (std::env::var_os("CHECKLIST_DIR").is_some() && c.server.starts_with("http://127.0.0.1:"));
    if ok_host && !c.id.is_empty() && !c.key.is_empty() { Some(c) } else { None }
}

fn agent() -> ureq::Agent { ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(30)).user_agent(concat!("CheckList/", env!("CARGO_PKG_VERSION"))).build() }

pub fn srv(c: &Cfg, method: &str, path: &str, body: Option<&str>) -> (u16, String) {
    let req = agent().request(method, &format!("{}/api/{}", c.server, path)).set("Authorization", &format!("Bearer {}.{}", c.id, c.key));
    let r = match body { Some(b) => req.set("Content-Type", "application/json").send_string(b), None => req.call() };
    match r {
        Ok(r) => { let s = r.status(); (s, r.into_string().unwrap_or_default()) }
        Err(ureq::Error::Status(s, r)) => (s, r.into_string().unwrap_or_default()),
        Err(_) => (0, String::new()),
    }
}

pub fn err_text(st: u16) -> String {
    match st { 401 => "This computer was disconnected from sync. Turn sync on again in Settings.".into(), 0 => "Offline. Will sync when you're back online.".into(), 413 => "Your list is too big to sync.".into(), s => format!("The sync server had a problem ({s}). Will try again.") }
}

/// A synced file: its version on the server and what's in it.
pub fn get_file(c: &Cfg, name: &str) -> Result<(i64, Option<Value>), String> {
    let (st, body) = srv(c, "GET", &format!("file/{name}"), None);
    if st == 404 { return Ok((0, None)); }
    if st != 200 { return Err(err_text(st)); }
    let j: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    let data = j.get("data").and_then(|d| d.as_str()).and_then(|d| serde_json::from_str(d).ok());
    Ok((j.get("ver").and_then(|v| v.as_i64()).unwrap_or(0), data))
}
/// Saves a synced file if nobody else saved since `ver`. None means someone did: read it again and retry.
pub fn put_file(c: &Cfg, name: &str, data: &Value, ver: i64) -> Result<Option<i64>, String> {
    let body = serde_json::json!({"ver": ver, "data": data.to_string()}).to_string();
    let (st, resp) = srv(c, "PUT", &format!("file/{name}"), Some(&body));
    if st == 409 { return Ok(None); }
    if st != 200 { return Err(err_text(st)); }
    Ok(serde_json::from_str::<Value>(&resp).ok().and_then(|j| j.get("ver").and_then(|v| v.as_i64())))
}

/// The part of the saved state that syncs.
pub fn view(st: &Map<String, Value>) -> Value {
    let mut o = Map::new();
    for (k, v) in st { if !SKIP.contains(&k.as_str()) { o.insert(k.clone(), v.clone()); } }
    if let Some(Value::Object(ui)) = o.get_mut("ui") { for k in UI_LOCAL { ui.remove(k); } }
    Value::Object(o)
}

fn by_id_arr(v: &Value) -> bool { v.as_array().map_or(false, |a| a.iter().all(|x| x.is_object() && x.get("id").map_or(false, |i| !i.is_null()))) }
fn id_of(x: &Value) -> String { match x.get("id") { Some(Value::String(s)) => s.clone(), Some(v) => v.to_string(), None => String::new() } }
fn id_map(v: &Value) -> Value { Value::Object(v.as_array().into_iter().flatten().map(|x| (id_of(x), x.clone())).collect()) }

/// Three-way merge: what changed here since the last sync, plus what changed elsewhere.
/// When both sides changed the same thing, `mine` wins. Same rules as the earlier app.
pub fn merge3(base: Option<&Value>, mine: &Value, theirs: &Value) -> Value {
    if mine == theirs { return mine.clone(); }
    if let Some(b) = base { if mine == b { return theirs.clone(); } if theirs == b { return mine.clone(); } }
    if let (Value::Object(m), Value::Object(t)) = (mine, theirs) {
        let empty = Map::new();
        let b = base.and_then(|b| b.as_object()).unwrap_or(&empty);
        let mut out = Map::new();
        let mut keys: Vec<&String> = t.keys().collect();
        for k in m.keys() { if !t.contains_key(k) { keys.push(k); } }
        for k in keys {
            match (m.get(k), t.get(k)) {
                (Some(mv), Some(tv)) => { out.insert(k.clone(), merge3(b.get(k), mv, tv)); }
                (Some(mv), None) => { if b.get(k).map_or(true, |bv| bv != mv) { out.insert(k.clone(), mv.clone()); } }
                (None, Some(tv)) => { if b.get(k).map_or(true, |bv| bv != tv) { out.insert(k.clone(), tv.clone()); } }
                _ => {}
            }
        }
        return Value::Object(out);
    }
    if by_id_arr(mine) && by_id_arr(theirs) {
        let bm = base.filter(|b| by_id_arr(b)).map(id_map);
        let m = merge3(bm.as_ref(), &id_map(mine), &id_map(theirs));
        let mut order: Vec<String> = theirs.as_array().unwrap().iter().map(id_of).collect();
        for x in mine.as_array().unwrap() { let i = id_of(x); if !order.contains(&i) { order.push(i); } }
        let mo = m.as_object().unwrap();
        return Value::Array(order.into_iter().filter_map(|k| mo.get(&k).cloned()).collect());
    }
    mine.clone()
}

/// Puts merged synced settings into the local state, keeping this device's own settings.
pub fn apply(st: &mut Map<String, Value>, snapshot: &Value, merged: &Value) {
    let fin = merge3(Some(snapshot), &view(st), merged);
    let keep_ui: Vec<(String, Value)> = st.get("ui").and_then(|u| u.as_object()).map(|u| UI_LOCAL.iter().filter_map(|k| u.get(*k).map(|v| (k.to_string(), v.clone()))).collect()).unwrap_or_default();
    let synced_keys: Vec<String> = view(st).as_object().unwrap().keys().cloned().collect();
    let fo = fin.as_object().cloned().unwrap_or_default();
    for k in synced_keys { if !fo.contains_key(&k) { st.remove(&k); } }
    for (k, v) in fo { st.insert(k, v); }
    if let Some(Value::Object(ui)) = st.get_mut("ui") { for (k, v) in keep_ui { ui.insert(k, v); } }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn merges_like_the_old_app() {
        let base = json!({"done": {"a": 1}, "ui": {"theme": "light"}, "manual": [{"id": "m1", "title": "x"}]});
        let mine = json!({"done": {"a": 1, "b": 2}, "ui": {"theme": "dark"}, "manual": [{"id": "m1", "title": "x"}, {"id": "m2", "title": "mine"}]});
        let theirs = json!({"done": {"c": 3}, "ui": {"theme": "light", "accent": "#f00"}, "manual": [{"id": "m1", "title": "renamed"}]});
        let m = merge3(Some(&base), &mine, &theirs);
        assert_eq!(m["done"], json!({"b": 2, "c": 3}), "phone un-checked a, PC checked b, phone checked c");
        assert_eq!(m["ui"], json!({"theme": "dark", "accent": "#f00"}));
        assert_eq!(m["manual"], json!([{"id": "m1", "title": "renamed"}, {"id": "m2", "title": "mine"}]));
        let mut st = json!({"done": {"a": 1}, "ui": {"theme": "light", "zoom": 1.2}, "cache": {"items": []}, "view": "tests"}).as_object().unwrap().clone();
        let snap = view(&st);
        apply(&mut st, &snap, &json!({"done": {"z": 9}, "ui": {"theme": "dark"}}));
        assert_eq!(st["done"], json!({"z": 9}));
        assert_eq!(st["ui"]["zoom"], 1.2, "this device's own settings stay");
        assert_eq!(st["view"], "tests"); assert!(st.contains_key("cache"));
    }
}

// ---------- turning sync on and off (same steps as the earlier app) ----------

pub fn save_cfg(c: &Cfg) -> Result<(), String> {
    let j = serde_json::json!({"server": c.server, "id": c.id, "key": c.key});
    std::fs::create_dir_all(data_dir()).map_err(|e| e.to_string())?;
    std::fs::write(data_dir().join("sync.json"), j.to_string()).map_err(|e| e.to_string())
}
pub fn off() { let _ = std::fs::remove_file(data_dir().join("sync.json")); }

fn ok_id(s: &str) -> bool { (10..=20).contains(&s.len()) && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()) }
fn ok_key(s: &str) -> bool { (20..=80).contains(&s.len()) && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') }

/// The sync server's address, published in the CheckList repo.
pub fn server_url() -> Result<String, String> {
    if let Some(s) = std::env::var_os("CHECKLIST_SERVER").filter(|_| std::env::var_os("CHECKLIST_DIR").is_some()) { return Ok(s.to_string_lossy().into()); }
    let j: Value = agent().get("https://raw.githubusercontent.com/FikerBiruk/CheckList/main/server.json").call().map_err(|_| "Couldn't reach the internet".to_string())?.into_json().map_err(|_| "Sync isn't available yet".to_string())?;
    let u = j.get("url").and_then(|v| v.as_str()).unwrap_or("").trim_end_matches('/').to_string();
    if u.strip_prefix("https://").map_or(false, |h| !h.contains('/') && h.ends_with(".workers.dev")) { Ok(u) } else { Err("Sync isn't available yet".into()) }
}

/// A new sync account for this person.
pub fn new_account() -> Result<Cfg, String> {
    let server = server_url()?;
    let r = agent().post(&format!("{server}/api/account")).call();
    let j: Value = match r {
        Ok(r) => r.into_json().map_err(|_| "The sync server sent something odd. Try again.".to_string())?,
        Err(ureq::Error::Status(_, r)) => { let e: Value = r.into_json().unwrap_or(Value::Null); return Err(e.get("error").and_then(|v| v.as_str()).unwrap_or("Couldn't reach the sync server. Try again in a minute.").to_string()); }
        Err(_) => return Err("Couldn't reach the sync server. Try again in a minute.".into()),
    };
    let c = Cfg { server, id: j.get("id").and_then(|v| v.as_str()).unwrap_or("").into(), key: j.get("key").and_then(|v| v.as_str()).unwrap_or("").into() };
    if !ok_id(&c.id) || !ok_key(&c.key) { return Err("The sync server sent something odd. Try again.".into()); }
    save_cfg(&c)?;
    Ok(c)
}

/// The setup code another device pastes to join (or the phone link holds).
pub fn code(c: &Cfg) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(serde_json::json!({"i": c.id, "k": c.key}).to_string())
}
pub fn decode(code: &str) -> Option<(String, String)> {
    use base64::Engine;
    let s = code.trim();
    let s = s.rsplit("pair=").next().unwrap_or(s).trim();
    let b = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(s.trim_end_matches('=').replace('+', "-").replace('/', "_")).ok()?;
    let j: Value = serde_json::from_slice(&b).ok()?;
    let (i, k) = (j.get("i")?.as_str()?.to_string(), j.get("k")?.as_str()?.to_string());
    if ok_id(&i) && ok_key(&k) { Some((i, k)) } else { None }
}

/// Joins the sync account from another device's setup code.
pub fn join(code: &str) -> Result<Cfg, String> {
    let (id, key) = decode(code).ok_or("That doesn't look like a setup code.")?;
    let c = Cfg { server: server_url()?, id, key };
    let (st, _) = srv(&c, "GET", "canvas-key", None);
    if st == 0 { return Err("Couldn't reach the sync server.".into()); }
    if st != 200 { return Err("That setup code doesn't work. Copy a fresh one from your other device.".into()); }
    save_cfg(&c)?;
    Ok(c)
}

/// Gives the server this PC's Canvas key, so the phone can read Canvas on its own.
pub fn give_canvas_key(c: &Cfg, base: &str) -> Result<(), String> {
    let tok = crate::canvas::token().ok_or("Connect Canvas on this PC first")?;
    let body = serde_json::json!({"base": base, "token": tok}).to_string();
    match srv(c, "PUT", "canvas-key", Some(&body)).0 { 204 | 200 => Ok(()), 0 => Err("Couldn't reach the sync server.".into()), s => Err(format!("The sync server said {s}.")) }
}

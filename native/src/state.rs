//! The saved state: the same %USERPROFILE%\.canvas-todo\state.json the earlier app used.
//! Everything is kept as JSON, so settings this version doesn't use yet are never lost.
use chrono::Local;
use serde_json::{Map, Value};
use std::path::PathBuf;

pub fn data_dir() -> PathBuf {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    if let Some(d) = std::env::var_os("CHECKLIST_DIR") { return PathBuf::from(d); }
    home.join(".canvas-todo")
}

pub struct Store {
    pub s: Map<String, Value>,
    path: PathBuf,
}

impl Store {
    pub fn load() -> Self { Self::load_from(data_dir().join("state.json")) }
    pub fn load_from(path: PathBuf) -> Self {
        let s = std::fs::read_to_string(&path).ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|v| if let Value::Object(m) = v { Some(m) } else { None })
            .unwrap_or_default();
        let mut st = Store { s, path };
        st.defaults();
        st
    }
    fn defaults(&mut self) {
        let d: [(&str, Value); 6] = [("base", "https://mcpsmd.instructure.com".into()), ("missingDays", 14.into()), ("aheadDays", 14.into()), ("hideExit", false.into()), ("view", "today".into()), ("manual", Value::Array(vec![]))];
        for (k, v) in d { self.s.entry(k).or_insert(v); }
        for k in ["ui", "classColors", "done", "renames", "kind", "hidden", "hiddenClasses", "shownClasses", "dueOverride", "plan", "log", "imported", "ovIds", "schedules"] {
            if !self.s.get(k).map_or(false, |v| v.is_object()) { self.s.insert(k.into(), Value::Object(Map::new())); }
        }
    }
    pub fn save(&self) {
        let _ = std::fs::create_dir_all(self.path.parent().unwrap());
        let tmp = self.path.with_extension("json.tmp");
        if let Ok(t) = serde_json::to_string(&Value::Object(self.s.clone())) {
            if std::fs::write(&tmp, t).is_ok() { let _ = std::fs::rename(&tmp, &self.path); }
        }
    }
    pub fn obj(&self, k: &str) -> Option<&Map<String, Value>> { self.s.get(k).and_then(|v| v.as_object()) }
    pub fn obj_mut(&mut self, k: &str) -> &mut Map<String, Value> {
        if !self.s.get(k).map_or(false, |v| v.is_object()) { self.s.insert(k.into(), Value::Object(Map::new())); }
        self.s.get_mut(k).unwrap().as_object_mut().unwrap()
    }
    pub fn has(&self, map: &str, id: &str) -> bool { self.obj(map).map_or(false, |m| m.get(id).map_or(false, |v| !v.is_null() && v != &Value::Bool(false))) }
    pub fn str(&self, k: &str) -> String { self.s.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string() }
    pub fn num(&self, k: &str, d: i64) -> i64 { self.s.get(k).and_then(|v| v.as_i64()).unwrap_or(d) }
    pub fn ui_str(&self, k: &str) -> String { self.obj("ui").and_then(|u| u.get(k)).and_then(|v| v.as_str()).unwrap_or("").to_string() }
    pub fn now_ms() -> i64 { Local::now().timestamp_millis() }

    /// Same as the earlier app: done items keep the time they were checked, and today's count goes up.
    pub fn set_done(&mut self, id: &str, on: bool) {
        let today = Local::now().format("%Y-%m-%d").to_string();
        let was = self.obj("done").and_then(|m| m.get(id)).and_then(|v| v.as_i64());
        if on {
            if was.is_some() { return; }
            self.obj_mut("done").insert(id.into(), Store::now_ms().into());
            let n = self.obj("log").and_then(|l| l.get(&today)).and_then(|v| v.as_i64()).unwrap_or(0);
            self.obj_mut("log").insert(today, (n + 1).into());
        } else {
            let Some(t) = was else { return };
            self.obj_mut("done").remove(id);
            let day = chrono::DateTime::from_timestamp_millis(t).map(|d| d.with_timezone(&Local).format("%Y-%m-%d").to_string());
            if day.as_deref() == Some(today.as_str()) {
                let n = self.obj("log").and_then(|l| l.get(&today)).and_then(|v| v.as_i64()).unwrap_or(0);
                self.obj_mut("log").insert(today, (n - 1).max(0).into());
            }
        }
    }
}

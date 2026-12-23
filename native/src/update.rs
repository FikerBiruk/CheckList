//! Updates from github.com/FikerBiruk/CheckList (latest.json), the same way the earlier app did:
//! download, check the SHA-256, swap the program, restart.
use serde_json::Value;
use sha2::{Digest, Sha256};

pub const REPO: &str = "FikerBiruk/CheckList";

pub struct Release { pub version: String, pub url: String, pub sha256: String, pub notes: String }

fn agent() -> ureq::Agent { ureq::AgentBuilder::new().timeout(std::time::Duration::from_secs(120)).user_agent(concat!("CheckList/", env!("CARGO_PKG_VERSION"))).build() }

pub fn newer(a: &str, b: &str) -> bool {
    let p = |s: &str| -> Vec<i64> { s.split('.').map(|x| x.trim().parse().unwrap_or(0)).chain(std::iter::repeat(0)).take(3).collect() };
    p(a) > p(b)
}

/// Only the installed copy (in %LOCALAPPDATA%\\Programs\\CheckList) updates itself, never a test build.
pub fn can_update() -> bool {
    if !cfg!(windows) || cfg!(debug_assertions) || std::env::var_os("CHECKLIST_DIR").is_some() { return false; }
    let (Ok(me), Some(la)) = (std::env::current_exe(), std::env::var_os("LOCALAPPDATA")) else { return false };
    let want = std::path::PathBuf::from(la).join("Programs").join("CheckList").join("CheckList.exe");
    me.to_string_lossy().eq_ignore_ascii_case(&want.to_string_lossy())
}

pub fn fetch() -> Result<Release, String> {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let j: Value = agent().get(&format!("https://raw.githubusercontent.com/{REPO}/main/latest.json?t={t}")).call().map_err(|e| e.to_string())?.into_json().map_err(|e| e.to_string())?;
    let g = |k: &str| j.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
    Ok(Release { version: g("version"), url: g("url"), sha256: g("sha256"), notes: g("notes") })
}

/// Downloads the new version next to this one and swaps them. Returns the new version on success.
pub fn apply(r: &Release) -> Result<(), String> {
    if !r.url.starts_with(&format!("https://github.com/{REPO}/")) && !r.url.starts_with(&format!("https://raw.githubusercontent.com/{REPO}/")) { return Err("Update link isn't from the CheckList repo".into()); }
    let resp = agent().get(&r.url).call().map_err(|e| format!("Download failed: {e}"))?;
    let mut bytes = vec![];
    std::io::Read::read_to_end(&mut resp.into_reader().take(80 << 20), &mut bytes).map_err(|e| e.to_string())?;
    let sum = hex::encode(Sha256::digest(&bytes));
    if !sum.eq_ignore_ascii_case(&r.sha256) { return Err("The downloaded update failed its safety check".into()); }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or("no folder")?;
    let new_p = dir.join("CheckList.new.exe");
    let old_p = dir.join("CheckList.old.exe");
    std::fs::write(&new_p, &bytes).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&old_p);
    std::fs::rename(&exe, &old_p).map_err(|e| { let _ = std::fs::remove_file(&new_p); e.to_string() })?;
    if let Err(e) = std::fs::rename(&new_p, &exe) { let _ = std::fs::rename(&old_p, &exe); return Err(e.to_string()); }
    Ok(())
}

use std::io::Read as _;

/// Starts the program again after a second, so this copy can exit first.
pub fn restart() {
    if let Ok(exe) = std::env::current_exe() {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let _ = std::process::Command::new("cmd").args(["/c", "timeout", "/t", "1", "/nobreak", ">nul", "&", "start", ""]).arg(&exe).creation_flags(0x08000000).spawn();
        }
        #[cfg(not(windows))]
        { let _ = std::process::Command::new(exe).spawn(); }
    }
    std::process::exit(0);
}

#[cfg(test)]
mod tests {
    #[test]
    fn versions() { assert!(super::newer("3.0.1", "3.0.0") && super::newer("3.0.0", "2.10.0") && !super::newer("2.10.0", "3.0.0") && !super::newer("3.0.0", "3.0.0")); }
}

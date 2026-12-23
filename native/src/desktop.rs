//! Windows parts: tray icon and menu, pop-up notifications, one window at a time,
//! and installing/uninstalling. Ported from the earlier app's Windows code.
#[cfg(windows)]
mod win {
    use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
    use std::sync::OnceLock;
    use windows_sys::Win32::Foundation::{GetLastError, HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Threading::{CreateMutexW, GetCurrentProcessId};
    use windows_sys::Win32::UI::Shell::{Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_LARGE_ICON, NIIF_USER, NIM_ADD, NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    const WM_TRAY: u32 = WM_APP + 1;
    const NIN_BALLOONUSERCLICK: u32 = 0x405;
    static TRAY: AtomicIsize = AtomicIsize::new(0);
    static TRAY_OK: AtomicBool = AtomicBool::new(false);
    static TASKBAR_MSG: AtomicIsize = AtomicIsize::new(0);
    static ICON: AtomicIsize = AtomicIsize::new(0);
    static CTX: OnceLock<egui::Context> = OnceLock::new();
    static HOTKEY: AtomicBool = AtomicBool::new(false);
    pub fn take_hotkey() -> bool { HOTKEY.swap(false, Ordering::Relaxed) }

    fn w(s: &str) -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() }
    fn copy_into(dst: &mut [u16], s: &str) { let v: Vec<u16> = s.encode_utf16().take(dst.len() - 1).collect(); dst[..v.len()].copy_from_slice(&v); dst[v.len()] = 0; }

    /// This program's own main window (titled "CheckList").
    pub fn main_window() -> HWND {
        unsafe extern "system" fn each(h: HWND, lp: LPARAM) -> i32 {
            let mut pid = 0u32;
            unsafe { GetWindowThreadProcessId(h, &mut pid) };
            if pid != unsafe { GetCurrentProcessId() } || h as isize == TRAY.load(Ordering::Relaxed) { return 1; }
            let mut buf = [0u16; 64];
            let n = unsafe { GetWindowTextW(h, buf.as_mut_ptr(), 64) } as usize;
            if String::from_utf16_lossy(&buf[..n]) == "CheckList" { unsafe { *(lp as *mut isize) = h as isize }; return 0; }
            1
        }
        let mut found: isize = 0;
        unsafe { EnumWindows(Some(each), &mut found as *mut isize as LPARAM) };
        found as HWND
    }

    pub fn hide_main() { let h = main_window(); if !h.is_null() { unsafe { ShowWindow(h, SW_HIDE) }; } }

    pub fn window_visible() -> bool { let h = main_window(); !h.is_null() && unsafe { IsWindowVisible(h) } != 0 }

    pub fn show_main() {
        let h = main_window();
        if h.is_null() { return; }
        unsafe { if IsIconic(h) != 0 { ShowWindow(h, SW_RESTORE); } else { ShowWindow(h, SW_SHOW); } SetForegroundWindow(h); }
        if let Some(c) = CTX.get() { c.request_repaint(); }
    }

    fn icon_data(flags: u32) -> NOTIFYICONDATAW {
        let mut d: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        d.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        d.hWnd = TRAY.load(Ordering::Relaxed) as HWND;
        d.uID = 1; d.uFlags = flags; d.uCallbackMessage = WM_TRAY; d.hIcon = ICON.load(Ordering::Relaxed) as HICON;
        copy_into(&mut d.szTip, "CheckList");
        d
    }
    fn add_tray() -> bool { let d = icon_data(NIF_MESSAGE | NIF_ICON | NIF_TIP); unsafe { Shell_NotifyIconW(NIM_ADD, &d) != 0 } }
    pub fn remove_tray() { let d = icon_data(0); unsafe { Shell_NotifyIconW(NIM_DELETE, &d) }; }

    fn menu() {
        unsafe {
            let m = CreatePopupMenu();
            AppendMenuW(m, MF_STRING, 1, w("Open CheckList").as_ptr());
            AppendMenuW(m, MF_SEPARATOR, 0, std::ptr::null());
            AppendMenuW(m, MF_STRING, 2, w("Quit CheckList").as_ptr());
            let mut pt = POINT { x: 0, y: 0 };
            GetCursorPos(&mut pt);
            let tray = TRAY.load(Ordering::Relaxed) as HWND;
            SetForegroundWindow(tray);
            let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, 0, tray, std::ptr::null());
            PostMessageW(tray, WM_NULL, 0, 0);
            DestroyMenu(m);
            match cmd { 1 => show_main(), 2 => { remove_tray(); std::process::exit(0); } _ => {} }
        }
    }

    unsafe extern "system" fn tray_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        let ev = (lp & 0xffff) as u32;
        if msg == WM_TRAY && (ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK || ev == NIN_BALLOONUSERCLICK) { show_main(); return 0; }
        if msg == WM_TRAY && ev == WM_RBUTTONUP { menu(); return 0; }
        if msg == WM_HOTKEY { HOTKEY.store(true, Ordering::Relaxed); show_main(); return 0; }
        let tb = TASKBAR_MSG.load(Ordering::Relaxed);
        if tb != 0 && msg == tb as u32 { add_tray(); return 0; }
        unsafe { DefWindowProcW(h, msg, wp, lp) }
    }

    /// Sets up the tray icon. Runs on the window's thread, after the window exists.
    pub fn setup(ctx: &egui::Context) {
        if TRAY.load(Ordering::Relaxed) != 0 { return; }
        let _ = CTX.set(ctx.clone());
        unsafe {
            let inst = GetModuleHandleW(std::ptr::null());
            let cls = w("CheckListNativeTray");
            let mut wc: WNDCLASSEXW = std::mem::zeroed();
            wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32; wc.lpfnWndProc = Some(tray_proc); wc.hInstance = inst; wc.lpszClassName = cls.as_ptr();
            RegisterClassExW(&wc);
            let h = CreateWindowExW(WS_EX_TOOLWINDOW, cls.as_ptr(), cls.as_ptr(), 0, 0, 0, 0, 0, std::ptr::null_mut(), std::ptr::null_mut(), inst, std::ptr::null());
            TRAY.store(h as isize, Ordering::Relaxed);
            let sm = GetSystemMetrics(SM_CXSMICON);
            let mut icon = LoadImageW(inst, 1 as *const u16, IMAGE_ICON, sm, sm, 0);
            // Never add an empty tray icon: fall back to the standard program icon.
            if icon.is_null() { icon = LoadIconW(std::ptr::null_mut(), IDI_APPLICATION) as _; }
            ICON.store(icon as isize, Ordering::Relaxed);
            TASKBAR_MSG.store(RegisterWindowMessageW(w("TaskbarCreated").as_ptr()) as isize, Ordering::Relaxed);
            TRAY_OK.store(add_tray(), Ordering::Relaxed);
            // Quick add from anywhere: Ctrl+Shift+Space, same as before.
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, VK_SPACE};
            RegisterHotKey(h, 1, MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT, VK_SPACE as u32);
            // The window's own icon, from the program's icon.
            let main = main_window();
            if !main.is_null() {
                let big = LoadImageW(inst, 1 as *const u16, IMAGE_ICON, 32, 32, 0);
                SendMessageW(main, WM_SETICON, ICON_SMALL as usize, icon as isize);
                SendMessageW(main, WM_SETICON, ICON_BIG as usize, big as isize);
            }
        }
    }
    pub fn tray_ok() -> bool { TRAY_OK.load(Ordering::Relaxed) }

    /// A Windows pop-up from the tray icon. Clicking it opens CheckList.
    pub fn notify(title: &str, body: &str) {
        if !tray_ok() { return; }
        let mut d = icon_data(NIF_INFO | NIF_ICON | NIF_TIP);
        copy_into(&mut d.szInfoTitle, title); copy_into(&mut d.szInfo, body);
        d.dwInfoFlags = NIIF_USER | NIIF_LARGE_ICON;
        unsafe { d.hBalloonIcon = LoadImageW(GetModuleHandleW(std::ptr::null()), 1 as *const u16, IMAGE_ICON, 64, 64, 0) as HICON; }
        unsafe { if Shell_NotifyIconW(NIM_MODIFY, &d) == 0 { add_tray(); Shell_NotifyIconW(NIM_MODIFY, &d); } }
    }

    /// One CheckList at a time (shared with the earlier app): if one is open, bring it forward.
    pub fn already_running() -> bool {
        unsafe {
            CreateMutexW(std::ptr::null(), 0, w("Local\\CheckListSingleInstance").as_ptr());
            if GetLastError() == 183 /* ERROR_ALREADY_EXISTS */ {
                unsafe extern "system" fn each(h: HWND, _: LPARAM) -> i32 {
                    let mut buf = [0u16; 64];
                    let n = unsafe { GetWindowTextW(h, buf.as_mut_ptr(), 64) } as usize;
                    let mut pid = 0u32; unsafe { GetWindowThreadProcessId(h, &mut pid) };
                    if String::from_utf16_lossy(&buf[..n]) == "CheckList" && pid != unsafe { GetCurrentProcessId() } { unsafe { ShowWindow(h, SW_SHOW); ShowWindow(h, SW_RESTORE); SetForegroundWindow(h); } return 0; }
                    1
                }
                EnumWindows(Some(each), 0);
                return true;
            }
        }
        false
    }

    pub fn message(text: &str, question: bool) -> bool {
        unsafe { MessageBoxW(std::ptr::null_mut(), w(text).as_ptr(), w("CheckList").as_ptr(), if question { MB_YESNO | MB_ICONQUESTION } else { MB_OK | MB_ICONWARNING }) == IDYES }
    }
}

#[cfg(windows)]
pub use win::{already_running, message, notify, remove_tray, setup, show_main, tray_ok, window_visible, hide_main, take_hotkey};

#[cfg(not(windows))]
mod other {
    pub fn setup(_: &egui::Context) {}
    pub fn notify(title: &str, body: &str) { eprintln!("[notification] {title}: {body}"); }
    pub fn tray_ok() -> bool { false }
    pub fn already_running() -> bool { false }

    pub fn show_main() {}
    pub fn window_visible() -> bool { true }
    pub fn hide_main() {}
    pub fn take_hotkey() -> bool { false }
    pub fn remove_tray() {}
    pub fn message(text: &str, _q: bool) -> bool { eprintln!("{text}"); false }
}
#[cfg(not(windows))]
#[allow(unused_imports)]
pub use other::{already_running, message, notify, remove_tray, setup, show_main, tray_ok, window_visible, hide_main, take_hotkey};

// ---------- install / uninstall (same places as the earlier app) ----------

#[cfg(windows)]
fn install_dir() -> std::path::PathBuf { std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Programs").join("CheckList") }

#[cfg(windows)]
fn hidden(cmd: &mut std::process::Command) -> &mut std::process::Command { use std::os::windows::process::CommandExt; cmd.creation_flags(0x08000000) }
#[cfg(windows)]
fn ps(script: &str) { let _ = hidden(std::process::Command::new("powershell").args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])).status(); }
#[cfg(windows)]
fn reg(args: &[&str]) { let _ = hidden(std::process::Command::new("reg").args(args)).status(); }

/// Run from anywhere but the install folder: copy itself there, add shortcuts, and start from there.
/// Returns true when this copy should exit.
#[cfg(windows)]
pub fn install_if_needed() -> bool {
    let Ok(me) = std::env::current_exe() else { return false };
    let dir = install_dir();
    let exe = dir.join("CheckList.exe");
    if me.to_string_lossy().eq_ignore_ascii_case(&exe.to_string_lossy()) { let _ = std::fs::remove_file(dir.join("CheckList.old.exe")); return false; }
    let r = std::fs::create_dir_all(&dir).and_then(|_| std::fs::copy(&me, &exe).map(|_| ()));
    if let Err(e) = r { message(&format!("CheckList couldn't install itself:\n\n{e}\n\nIf CheckList is open, close it and try again. It will run from where it is for now."), false); return false; }
    let e = exe.to_string_lossy().replace('\'', "''"); let d = dir.to_string_lossy().replace('\'', "''");
    ps(&format!("$s=New-Object -ComObject WScript.Shell; foreach($p in @([Environment]::GetFolderPath('Programs'),[Environment]::GetFolderPath('Desktop'))){{ $l=$s.CreateShortcut((Join-Path $p 'CheckList.lnk')); $l.TargetPath='{e}'; $l.WorkingDirectory='{d}'; $l.Save() }}"));
    let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\CheckList";
    let ex = exe.to_string_lossy().to_string();
    for (n, v) in [("DisplayName", "CheckList".to_string()), ("DisplayVersion", env!("CARGO_PKG_VERSION").to_string()), ("Publisher", "CheckList".to_string()), ("DisplayIcon", ex.clone()), ("InstallLocation", dir.to_string_lossy().to_string()), ("UninstallString", format!("\"{ex}\" --uninstall"))] { reg(&["add", key, "/v", n, "/t", "REG_SZ", "/d", &v, "/f"]); }
    let _ = std::process::Command::new(&exe).spawn();
    true
}
#[cfg(not(windows))]
pub fn install_if_needed() -> bool { false }

#[cfg(windows)]
pub fn uninstall() {
    if !message("Uninstall CheckList?\n\nYour Canvas token and checked-off items stay saved in your .canvas-todo folder, so reinstalling picks up where you left off.", true) { return; }
    ps("foreach($p in @([Environment]::GetFolderPath('Programs'),[Environment]::GetFolderPath('Desktop'))){ $f=Join-Path $p 'CheckList.lnk'; if(Test-Path $f){ Remove-Item $f } }");
    reg(&["delete", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\CheckList", "/f"]);
    reg(&["delete", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", "/v", "CheckList", "/f"]);
    let d = install_dir().to_string_lossy().to_string();
    let _ = hidden(std::process::Command::new("cmd").args(["/c", "timeout", "/t", "2", "/nobreak", ">nul", "&", "rmdir", "/s", "/q", &d])).spawn();
}
#[cfg(not(windows))]
pub fn uninstall() {}

// ---------- open at sign-in (same Run entry as the earlier app) ----------
#[cfg(windows)]
pub fn autostart() -> bool {
    hidden(std::process::Command::new("reg").args(["query", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", "/v", "CheckList"])).output().map_or(false, |o| o.status.success())
}
#[cfg(windows)]
pub fn set_autostart(on: bool) {
    let key = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    if on { let exe = install_dir().join("CheckList.exe"); reg(&["add", key, "/v", "CheckList", "/t", "REG_SZ", "/d", &format!("\"{}\" --background", exe.display()), "/f"]); }
    else { reg(&["delete", key, "/v", "CheckList", "/f"]); }
}
#[cfg(not(windows))]
pub fn autostart() -> bool { false }
#[cfg(not(windows))]
pub fn set_autostart(_on: bool) {}

/// A short sound for alarms and the timer.
#[cfg(windows)]
pub fn beep() { unsafe { windows_sys::Win32::System::Diagnostics::Debug::MessageBeep(windows_sys::Win32::UI::WindowsAndMessaging::MB_ICONASTERISK); } }
#[cfg(not(windows))]
pub fn beep() {}

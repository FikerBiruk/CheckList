//! Reading teachers' Google Docs. School docs need a Google sign-in, so CheckList keeps a small
//! hidden browser window (Microsoft's WebView2, which ships with Windows) only while it reads them,
//! using the same sign-in folder as the earlier app, so you don't have to sign in again.
//! It's closed again when it's done, so it costs no memory the rest of the time.

/// A page the Google window loaded: its address and HTML.
pub struct Page { pub url: String, pub html: String }

#[cfg(windows)]
mod win {
    use super::Page;
    use raw_window_handle::{HandleError, HasWindowHandle, RawWindowHandle, Win32WindowHandle, WindowHandle};
    use std::num::NonZeroIsize;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{channel, Receiver};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::*;

    static CLOSED: AtomicBool = AtomicBool::new(false);
    fn w(s: &str) -> Vec<u16> { s.encode_utf16().chain(std::iter::once(0)).collect() }

    struct Hw(isize);
    impl HasWindowHandle for Hw {
        fn window_handle(&self) -> Result<WindowHandle<'_>, HandleError> {
            let h = Win32WindowHandle::new(NonZeroIsize::new(self.0).ok_or(HandleError::Unavailable)?);
            Ok(unsafe { WindowHandle::borrow_raw(RawWindowHandle::Win32(h)) })
        }
    }

    unsafe extern "system" fn proc_(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        // Closing only hides it: CheckList decides when to really close it.
        if msg == WM_CLOSE { unsafe { ShowWindow(h, SW_HIDE) }; CLOSED.store(true, Ordering::Relaxed); return 0; }
        unsafe { DefWindowProcW(h, msg, wp, lp) }
    }

    pub struct DocWin { hwnd: isize, view: wry::WebView, _ctx: wry::WebContext, pub rx: Receiver<Page> }

    const SCRIPT: &str = "(function(){if(window.top!==window)return;var s=function(){try{window.ipc.postMessage(JSON.stringify({u:location.href,h:document.documentElement.outerHTML}))}catch(e){}};if(document.readyState==='loading')document.addEventListener('DOMContentLoaded',s);else s();})();";

    impl DocWin {
        pub fn open(repaint: egui::Context) -> Result<DocWin, String> {
            unsafe {
                let inst = GetModuleHandleW(std::ptr::null());
                let cls = w("CheckListGoogle");
                let mut wc: WNDCLASSEXW = std::mem::zeroed();
                wc.cbSize = std::mem::size_of::<WNDCLASSEXW>() as u32; wc.lpfnWndProc = Some(proc_); wc.hInstance = inst; wc.lpszClassName = cls.as_ptr();
                wc.hIcon = LoadImageW(inst, 1 as *const u16, IMAGE_ICON, 32, 32, 0) as HICON;
                RegisterClassExW(&wc);
                let sw = GetSystemMetrics(SM_CXSCREEN); let sh = GetSystemMetrics(SM_CYSCREEN);
                let (ww, wh) = (540, 760);
                let h = CreateWindowExW(0, cls.as_ptr(), w("Sign in to Google - CheckList").as_ptr(), WS_OVERLAPPEDWINDOW, (sw - ww) / 2, (sh - wh) / 2, ww, wh, std::ptr::null_mut(), std::ptr::null_mut(), inst, std::ptr::null());
                if h.is_null() { return Err("Couldn't open the Google window".into()); }
                CLOSED.store(false, Ordering::Relaxed);
                let dir = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("CheckList").join("WebView2");
                let mut ctx = wry::WebContext::new(Some(dir));
                let (tx, rx) = channel();
                let view = wry::WebViewBuilder::new_with_web_context(&mut ctx)
                    .with_initialization_script(SCRIPT)
                    .with_ipc_handler(move |req: wry::http::Request<String>| {
                        if let Ok(v) = serde_json::from_str::<serde_json::Value>(req.body()) {
                            let _ = tx.send(Page { url: v["u"].as_str().unwrap_or("").into(), html: v["h"].as_str().unwrap_or("").into() });
                            repaint.request_repaint();
                        }
                    })
                    .build(&Hw(h as isize)).map_err(|e| format!("Couldn't start the Google window: {e}"))?;
                Ok(DocWin { hwnd: h as isize, view, _ctx: ctx, rx })
            }
        }
        pub fn go(&self, url: &str) { let _ = self.view.load_url(url); }
        pub fn show(&self, on: bool) { unsafe { ShowWindow(self.hwnd as HWND, if on { SW_SHOW } else { SW_HIDE }); if on { SetForegroundWindow(self.hwnd as HWND); } } }
        /// The person closed the window.
        pub fn closed(&self) -> bool { CLOSED.swap(false, Ordering::Relaxed) }
    }
    impl Drop for DocWin { fn drop(&mut self) { unsafe { DestroyWindow(self.hwnd as HWND); } } }
}

#[cfg(windows)]
pub use win::DocWin;

#[cfg(not(windows))]
pub struct DocWin { pub rx: std::sync::mpsc::Receiver<Page> }
#[cfg(not(windows))]
impl DocWin {
    pub fn open(_repaint: egui::Context) -> Result<DocWin, String> { Err("Teacher docs are read on Windows".into()) }
    pub fn go(&self, _url: &str) {}
    pub fn show(&self, _on: bool) {}
    pub fn closed(&self) -> bool { false }
}

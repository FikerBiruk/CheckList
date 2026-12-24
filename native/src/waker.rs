//! One background thread that wakes the window at the times asked for. (The drawing library
//! redraws right away when asked to "redraw later", so this does the waiting instead.)
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone)]
pub struct Waker { inner: Arc<(Mutex<Vec<Instant>>, Condvar)> }

impl Waker {
    pub fn new(ctx: Option<egui::Context>) -> Self {
        let w = Waker { inner: Arc::new((Mutex::new(vec![]), Condvar::new())) };
        if let Some(ctx) = ctx {
            let inner = w.inner.clone();
            std::thread::spawn(move || {
                let (m, cv) = &*inner;
                let mut q = m.lock().unwrap();
                loop {
                    q.sort();
                    let now = Instant::now();
                    if let Some(&t) = q.first() {
                        if t <= now { q.retain(|x| *x > now); ctx.request_repaint(); continue; }
                        q = cv.wait_timeout(q, t - now).unwrap().0;
                    } else { q = cv.wait(q).unwrap(); }
                }
            });
        }
        w
    }
    /// Wake the window after `ms` milliseconds (asking twice for about the same time wakes once).
    pub fn wake_in(&self, ms: u64) {
        let t = Instant::now() + Duration::from_millis(ms);
        let (m, cv) = &*self.inner;
        let mut q = m.lock().unwrap();
        if q.iter().any(|x| (*x).max(t) - (*x).min(t) < Duration::from_millis(40)) { return; }
        q.push(t);
        cv.notify_one();
    }
}

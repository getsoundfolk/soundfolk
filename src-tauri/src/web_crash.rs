// SPDX-License-Identifier: MPL-2.0
//! The page comes back when its web process dies: WebKit leaves a blank window otherwise, while
//! the music plays on in the app's own process.
//!
//! Linux only: on macOS Tauri already reloads the page, and nothing is done on Windows.

#![cfg(any(target_os = "linux", test))]

#[cfg(target_os = "linux")]
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// A page that dies more than [`MAX_RELOADS`] times within this long is left blank: it would only
/// die again. Opening the window again starts afresh.
const WINDOW: Duration = Duration::from_secs(60);
const MAX_RELOADS: usize = 3;

/// Whether the main window's page was left blank: closing that window then frees it.
#[cfg(target_os = "linux")]
static MAIN_PAGE_DEAD: AtomicBool = AtomicBool::new(false);

#[cfg(target_os = "linux")]
pub fn main_page_dead() -> bool {
    MAIN_PAGE_DEAD.load(Ordering::Relaxed)
}

/// The reloads of one window's page, the recent ones.
#[derive(Default)]
struct Reloads(Vec<Instant>);

impl Reloads {
    /// Whether the page may be reloaded now; counts the reload if so.
    fn allow(&mut self, now: Instant) -> bool {
        self.0.retain(|&at| now.duration_since(at) < WINDOW);
        let allowed = self.0.len() < MAX_RELOADS;
        if allowed {
            self.0.push(now);
        }
        allowed
    }
}

/// Reloads the window's page each time its web process dies (a crash, or the system short of memory).
#[cfg(target_os = "linux")]
pub fn reload_page(window: &tauri::WebviewWindow) {
    use webkit2gtk::WebViewExt;

    let label = window.label().to_owned();
    let main = label == crate::windows::MAIN_WINDOW;
    if main {
        MAIN_PAGE_DEAD.store(false, Ordering::Relaxed);
    }
    let watched = window.with_webview(move |webview| {
        let reloads = std::cell::RefCell::new(Reloads::default());
        webview
            .inner()
            .connect_web_process_terminated(move |view, reason| {
                if reloads.borrow_mut().allow(Instant::now()) {
                    tracing::warn!("{label} window: web process gone ({reason:?}), page reloaded");
                    view.reload();
                } else {
                    if main {
                        MAIN_PAGE_DEAD.store(true, Ordering::Relaxed);
                    }
                    tracing::error!(
                        "{label} window: web process gone again ({reason:?}), page left blank"
                    );
                }
            });
    });
    if let Err(e) = watched {
        tracing::warn!("page not reloaded if its web process dies: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_dying_in_a_loop_is_given_up() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut reloads = Reloads::default();
        assert!(reloads.allow(at(0)));
        assert!(reloads.allow(at(1)));
        assert!(reloads.allow(at(2)));
        assert!(!reloads.allow(at(3)));
        // The oldest reload is a minute old: one more is allowed, a single one.
        assert!(reloads.allow(at(60)));
        assert!(!reloads.allow(at(60)));
    }
}

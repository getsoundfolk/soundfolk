// SPDX-License-Identifier: MPL-2.0
//! What the core asks of this app: its events go to the [`View`] the window draws, its requests to
//! the event loop.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use soundfolk_core::app::Host;
use soundfolk_core::events::Event;
use tokio::sync::watch;

use crate::player::{self, View};
use crate::shell::{Request, Requests};

/// The window as the event loop last saw it: read from any thread, without waiting for it.
#[derive(Default)]
pub struct WindowState {
    pub shown: AtomicBool,
    pub focused: AtomicBool,
}

pub struct BlitzHost {
    requests: Requests,
    view: watch::Sender<View>,
    window: Arc<WindowState>,
}

impl BlitzHost {
    pub fn new(requests: Requests, view: watch::Sender<View>, window: Arc<WindowState>) -> Self {
        Self {
            requests,
            view,
            window,
        }
    }
}

impl Host for BlitzHost {
    fn name(&self) -> &str {
        "Soundfolk (Blitz)"
    }

    fn bus_name(&self) -> &str {
        "soundfolk_blitz"
    }

    fn emit(&self, event: Event) {
        player::hear(&self.view, event);
    }

    fn show_window(&self) {
        self.requests.send(Request::Open);
    }

    fn toggle_window(&self) {
        self.requests.send(Request::Toggle);
    }

    fn window_shown(&self) -> bool {
        self.window.shown.load(Ordering::Relaxed)
    }

    fn keep_window(&self) {
        self.requests.send(Request::Open);
    }

    fn quit(&self) {
        self.requests.send(Request::Quit);
    }

    fn player_shown(&self) -> bool {
        self.window.focused.load(Ordering::Relaxed)
    }

    fn run_on_main_thread(&self, job: Box<dyn FnOnce() + Send>) -> Result<(), String> {
        self.requests.send(Request::Run(job));
        Ok(())
    }

    /// Opens its folder: `xdg-open` selects no file.
    fn reveal(&self, path: &Path) -> Result<(), String> {
        let folder = path.parent().unwrap_or(path);
        let mut opener = std::process::Command::new("xdg-open")
            .arg(folder)
            .spawn()
            .map_err(|e| e.to_string())?;
        // It may last as long as the file manager.
        std::thread::spawn(move || match opener.wait() {
            Ok(status) if status.success() => {}
            Ok(status) => tracing::warn!("folder not opened: {status}"),
            Err(e) => tracing::warn!("folder not opened: {e}"),
        });
        Ok(())
    }

    /// Not installed under a name of its own.
    fn identifier(&self) -> Option<&str> {
        None
    }
}

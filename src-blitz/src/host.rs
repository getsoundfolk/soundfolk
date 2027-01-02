// SPDX-License-Identifier: MPL-2.0
//! What the core asks of this app: its events go to the [`View`] the window draws, its requests to
//! the event loop.

use std::ffi::OsStr;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use soundfolk_core::app::Host;
use soundfolk_core::events::Event;
use tokio::sync::watch;

use crate::player::{self, View};
use crate::shell::{Asker, Request, Requests, Which};

/// The window as the event loop last saw it: read from any thread, without waiting for it.
#[derive(Default)]
pub struct WindowState {
    pub shown: AtomicBool,
    pub focused: AtomicBool,
    /// It is the mini player.
    pub mini: AtomicBool,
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

/// Opens a folder or a web address in the app the desktop has for it. `failed` is told of a failure
/// that comes later.
fn open(target: &OsStr, failed: impl FnOnce(String) + Send + 'static) -> Result<(), String> {
    let mut opener = std::process::Command::new("xdg-open")
        .arg(target)
        .spawn()
        .map_err(|e| e.to_string())?;
    // It may last as long as the app it opens.
    std::thread::spawn(move || match opener.wait() {
        Ok(status) if status.success() => {}
        Ok(status) => failed(status.to_string()),
        Err(e) => failed(e.to_string()),
    });
    Ok(())
}

/// Shows a folder in the file manager.
pub fn open_folder(folder: &Path) -> Result<(), String> {
    open(folder.as_os_str(), |e| {
        tracing::warn!("folder not opened: {e}");
    })
}

/// Opens a text file in the user's editor. `failed` is told of a failure that comes later.
pub fn open_file(file: &Path, failed: impl FnOnce(String) + Send + 'static) -> Result<(), String> {
    open(file.as_os_str(), failed)
}

/// Opens a web address in the browser. It may be written by others: nothing else is opened.
pub fn open_link(url: &str, failed: impl FnOnce(String) + Send + 'static) -> Result<(), String> {
    if !is_web_address(url) {
        return Err("it is not a web address".into());
    }
    open(url.as_ref(), failed)
}

fn is_web_address(url: &str) -> bool {
    let scheme = url.split_once("://").map(|(scheme, _)| scheme);
    scheme.is_some_and(|s| s.eq_ignore_ascii_case("https") || s.eq_ignore_ascii_case("http"))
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
        self.requests.send(Request::Open(Which::Last));
    }

    fn toggle_window(&self) {
        self.requests.send(Request::Toggle(Asker::Menu));
    }

    fn icon_clicked(&self) {
        self.requests.send(Request::Toggle(Asker::Icon));
    }

    fn window_shown(&self) -> bool {
        self.window.shown.load(Ordering::Relaxed)
    }

    fn keep_window(&self) {
        // Whether one is up is for the event loop to say: at launch, it is about to be.
        self.requests.send(Request::Keep);
    }

    fn quit(&self) {
        self.requests.send(Request::Quit);
    }

    fn player_shown(&self) -> bool {
        // The mini player shows the title already, over every other window.
        self.window.focused.load(Ordering::Relaxed) || self.window.mini.load(Ordering::Relaxed)
    }

    fn run_on_main_thread(&self, job: Box<dyn FnOnce() + Send>) -> Result<(), String> {
        self.requests.send(Request::Run(job));
        Ok(())
    }

    /// Opens its folder: `xdg-open` selects no file.
    fn reveal(&self, path: &Path) -> Result<(), String> {
        open_folder(path.parent().unwrap_or(path))
    }

    /// Not installed under a name of its own.
    fn identifier(&self) -> Option<&str> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_web_addresses_are_opened_as_links() {
        assert!(is_web_address("https://www.fip.fr/"));
        assert!(is_web_address("HTTP://fip.fr"));
        // Written by others: nothing that opens a file or another app.
        for other in [
            "file:///etc/passwd",
            "--help",
            "soundfolk://x",
            "fip.fr",
            "",
            "é",
        ] {
            assert!(!is_web_address(other), "{other}");
        }
    }
}

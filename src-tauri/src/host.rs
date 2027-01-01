// SPDX-License-Identifier: MPL-2.0
//! What the core asks of Tauri: the events for the windows, the windows themselves, the file
//! manager, the main thread. And the `soundfolk://` links, which a plugin hands over.

use std::path::Path;

use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_opener::OpenerExt;

use crate::events::Event;
use crate::{mini, windows};
use soundfolk_core::app::{Host, Paths};

pub struct TauriHost {
    app: AppHandle,
    identifier: Option<String>,
}

impl TauriHost {
    pub fn new(app: &AppHandle) -> Self {
        Self {
            app: app.clone(),
            identifier: (!tauri::is_dev()).then(|| app.config().identifier.clone()),
        }
    }
}

impl Host for TauriHost {
    fn emit(&self, event: Event) {
        if let Err(e) = self.app.emit(event.name(), &event) {
            tracing::warn!("failed to emit {}: {e}", event.name());
        }
    }

    fn show_window(&self) {
        windows::show_last_window(&self.app);
    }

    fn toggle_window(&self) {
        windows::toggle_window(&self.app);
    }

    fn window_shown(&self) -> bool {
        windows::window_shown(&self.app)
    }

    fn keep_window(&self) {
        let main = self.app.get_webview_window(windows::MAIN_WINDOW);
        if main.is_none() {
            windows::show_main_window(&self.app);
        }
    }

    #[cfg(not(target_os = "linux"))]
    fn menu_changed(&self) {
        crate::tray::refresh(&self.app);
    }

    fn quit(&self) {
        self.app.exit(0);
    }

    fn player_shown(&self) -> bool {
        // The mini player shows the title already, over every other window.
        windows::in_foreground() || mini::is_open()
    }

    fn run_on_main_thread(&self, job: Box<dyn FnOnce() + Send>) -> Result<(), String> {
        self.app.run_on_main_thread(job).map_err(|e| e.to_string())
    }

    fn reveal(&self, path: &Path) -> Result<(), String> {
        let opener = self.app.opener();
        opener.reveal_item_in_dir(path).map_err(|e| e.to_string())
    }

    fn identifier(&self) -> Option<&str> {
        self.identifier.as_deref()
    }
}

/// The folders Tauri gives the app.
pub fn paths(app: &AppHandle) -> Paths {
    let path = app.path();
    let downloads = path.download_dir().or_else(|_| path.home_dir());
    Paths {
        config: path.app_config_dir().ok(),
        data: path.app_data_dir().ok(),
        cache: path.app_cache_dir().ok(),
        downloads: downloads.ok(),
    }
}

/// `soundfolk://` links (docs/16-sharing.md §3.1): the one Soundfolk was started with, and the
/// ones opened while it runs (a second launch hands them over through single-instance). The
/// scheme is registered again at every launch on Linux and Windows, which covers the AppImage and
/// development builds; the `.deb` declares it too.
#[cfg(desktop)]
pub fn watch_links(app: &tauri::App, services: &crate::App) {
    use crate::share::opened;
    use tauri_plugin_deep_link::DeepLinkExt;
    let handle = app.handle().clone();
    let listener = services.clone();
    app.deep_link().on_open_url(move |event| {
        if let Some(url) = event.urls().last()
            && opened(&listener, url.as_str())
        {
            windows::show_main_window(&handle);
        }
    });
    if let Ok(Some(urls)) = app.deep_link().get_current()
        && let Some(url) = urls.last()
    {
        opened(services, url.as_str());
    }
    #[cfg(any(target_os = "linux", windows))]
    {
        // Runs `update-desktop-database` and `xdg-mime` on Linux: not on the startup path.
        let handle = app.handle().clone();
        std::thread::spawn(move || {
            if let Err(e) = handle.deep_link().register_all() {
                tracing::warn!("soundfolk:// links not registered: {e}");
            }
        });
    }
}

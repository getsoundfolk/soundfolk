// SPDX-License-Identifier: MPL-2.0
// Tests may build their own HTTP clients and blocking tasks (local servers, no debug check needed):
// `clippy.toml` refuses them only in the app.
#![cfg_attr(test, allow(clippy::disallowed_methods))]
mod bindings;
mod commands;
mod files;
mod host;
mod memory;
mod mini;
mod state;
mod tray;
#[cfg(desktop)]
mod updates;
mod web_crash;
mod windows;

#[cfg(desktop)]
use std::sync::Arc;

use soundfolk_core::app::App;
use soundfolk_core::tray::show_window_state;
use soundfolk_core::{
    audio, catalog, covers, curated_lists, daily_list, db, donations, error, events, export, http,
    media_controls, notifications, now_playing, player, recipes, share, startup, track_services,
    volume,
};
use tauri::Manager;
use tracing_subscriber::EnvFilter;

/// Argument of the launch at login (Settings): the app starts in the notification area, without
/// its window, and does not play.
const HIDDEN_ARG: &str = "--hidden";

/// The tray icon, and the window used last unless the app was launched at login. Without an icon,
/// the main window: the mini player has no title bar to quit from.
fn open_windows(app: &tauri::App, services: &App) -> tauri::Result<()> {
    windows::read_theme(app.handle());
    // Launched at login: no window, so no web view, until the icon is clicked. If the icon turns
    // out to show nowhere, the window opens after all (`Host::keep_window`).
    let hidden = std::env::args().skip(1).any(|arg| arg == HIDDEN_ARG);
    if hidden {
        show_window_state(services, false);
    }
    // Without an icon, closing the window quits: there would be no way back to it
    if let Err(e) = tray::init(app, services) {
        tracing::warn!("no notification area icon: {e}");
        services.menu().set_available(false);
    }
    if !services.menu().available() {
        windows::open_main_window(app.handle())?;
    } else if hidden {
        // Show (tray) still needs to know which window to bring back.
        mini::read_last(app.handle());
    } else {
        windows::open_last_window(app.handle())?;
    }
    Ok(())
}

fn setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let host = Box::new(host::TauriHost::new(app.handle()));
    let services = startup::open(host, host::paths(app.handle()))?;
    app.manage(services.db().clone());
    app.manage(windows::WindowGeometry::default());
    app.manage(services.clone());
    #[cfg(desktop)]
    host::watch_links(app, &services);
    startup::start(&services)?;
    #[cfg(desktop)]
    {
        let updates = Arc::new(updates::Updates::new(app.handle()));
        app.manage(updates.clone());
        let cache = services.paths().cache.as_ref();
        updates::start(app.handle(), updates, cache.map(|dir| dir.join("updates")));
    }

    open_windows(app, &services)?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("soundfolk_lib=info,soundfolk_core=info")),
        )
        .init();
    // SAFETY: no other thread exists yet (the subscriber above starts none).
    unsafe { windows::software_rendering() };

    // One async runtime for Tauri, its plugins and the core.
    tauri::async_runtime::set(state::runtime().clone());

    let builder = tauri::Builder::default();
    // Registered first, as the plugin asks: a second launch hands over to the running copy
    // (which keeps playing and shows the window used last) and exits before opening the database or the audio
    #[cfg(desktop)]
    let builder = builder
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            windows::show_last_window(app)
        }))
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![HIDDEN_ARG]),
        ))
        // Used by Settings › About only, from Rust (updates.rs): no permission for the web view
        .plugin(tauri_plugin_updater::Builder::new().build());

    builder
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .setup(setup)
        .on_window_event(windows::on_window_event)
        .invoke_handler(bindings::builder().invoke_handler())
        .build(tauri::generate_context!())
        .expect("error while building Soundfolk")
        .run(|app, event| {
            // The last window closing does not end the app (no exit code): it goes on in the tray,
            // when there is one to come back from
            if let tauri::RunEvent::ExitRequested {
                code: None, api, ..
            } = &event
                && app.state::<App>().menu().available()
            {
                api.prevent_exit();
            }
            if let tauri::RunEvent::Exit = event {
                before_exit(app);
            }
        });
}

/// What the app saves when it ends: on exit, and before an update restarts it (updates.rs), which
/// bypasses the exit event. Uses the database: not on an async worker.
pub(crate) fn before_exit(app: &tauri::AppHandle) {
    mini::save_position(app);
    startup::end(&app.state::<App>());
}

// SPDX-License-Identifier: MPL-2.0
//! The main window: opened, shown, toggled and closed from anywhere (tray, media keys, a second
//! launch, the mini player), and opened again where it was when it was closed. Show (tray), a
//! second launch and the launch itself bring back the window used last, main or mini player.
//!
//! On Linux, closing the window only hides it: starting WebKit again takes half a second or more, and
//! showing a window that is ready takes none. The price is the memory of its web view (WebKit, most
//! of the app's), kept while the app plays from the notification area (docs/02-architecture.md §6).
//! Elsewhere, closing it frees the web view.

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
use std::time::Duration;

use tauri::{
    webview::PageLoadEvent, window::Color, Manager, PhysicalPosition, PhysicalSize,
    WebviewWindowBuilder, WindowEvent,
};

use crate::{
    db::{settings, Database},
    mini, show_window_state, App,
};

/// Label of the main window, as declared in `tauri.conf.json` (`create: false`: opened in `setup`).
pub const MAIN_WINDOW: &str = "main";

/// Size and position of the main window when it was last closed, to open it again in the same place.
#[derive(Default)]
pub struct WindowGeometry(Mutex<Option<(PhysicalPosition<i32>, PhysicalSize<u32>)>>);

/// Whether the theme last shown was the light one, as [`settings::LIGHT_THEME`] keeps it. Read from
/// the database once at launch ([`read_theme`]), then followed here: the main thread, which opens
/// the window, must not wait for the database.
static LIGHT: AtomicBool = AtomicBool::new(false);

/// Whether the main window has the focus. Followed from its events, never asked from Tauri: a title
/// arrives on the audio thread, which must not wait for the main thread.
static FOREGROUND: AtomicBool = AtomicBool::new(false);

pub fn in_foreground() -> bool {
    FOREGROUND.load(Ordering::Relaxed)
}

/// The page's background in each theme: `--color-bg` in `app.css`.
fn background(light: bool) -> Color {
    if light {
        Color(0xf6, 0xf8, 0xfa, 0xff)
    } else {
        Color(0x12, 0x12, 0x13, 0xff)
    }
}

/// Sets the theme before the page's style sheet applies, which is before `theme.ts` runs: the
/// light theme would open on the dark one, the default. WebView2 runs it before `<html>` exists.
fn theme_script(light: bool) -> String {
    let theme = if light { "light" } else { "dark" };
    format!(
        "(() => {{
           const set = () => {{
             const html = document.documentElement;
             if (html) html.dataset.theme = '{theme}';
             return !!html;
           }};
           if (!set())
             new MutationObserver((_, seen) => set() && seen.disconnect())
               .observe(document, {{ childList: true }});
         }})()"
    )
}

/// Reads which theme was shown last, at launch.
pub fn read_theme(app: &tauri::AppHandle) {
    let light = app
        .state::<Database>()
        .flag(settings::LIGHT_THEME)
        .unwrap_or_else(|e| {
            tracing::warn!("last theme not read: {e}");
            settings::LIGHT_THEME.default
        });
    LIGHT.store(light, Ordering::Relaxed);
}

/// Keeps the theme the front end shows, for the next window to open in its color. Saved from a
/// blocking thread, and only when it changes.
#[tauri::command]
pub fn remember_theme(app: tauri::AppHandle, light: bool) {
    if LIGHT.swap(light, Ordering::Relaxed) == light {
        return;
    }
    crate::state::spawn_blocking(move || {
        if let Err(e) = app
            .state::<Database>()
            .set_flag(settings::LIGHT_THEME, light)
        {
            tracing::warn!("last theme not saved: {e}");
        }
    });
}

/// Whether the main window is closed for the user but kept hidden, ready to show ([`keep`]).
static KEPT: AtomicBool = AtomicBool::new(false);

/// Whether closing the main window keeps it: only if something brings it back (the notification
/// area's icon or the mini player), and if its page is alive: a new window starts a dead one afresh.
fn kept_on_close(tray: bool, mini: bool, page_dead: bool) -> bool {
    cfg!(target_os = "linux") && (tray || mini) && !page_dead
}

/// Hides the main window in place of closing it. `false` if it could not be hidden.
fn keep(window: &tauri::Window) -> bool {
    if let Err(e) = window.hide() {
        tracing::warn!("main window closed, as it could not be hidden: {e}");
        return false;
    }
    KEPT.store(true, Ordering::Relaxed);
    FOREGROUND.store(false, Ordering::Relaxed);
    show_window_state(&window.state::<App>(), mini::is_open());
    true
}

/// Whether the main window is closed for the user: gone, or kept hidden.
pub fn main_window_closed(app: &tauri::AppHandle) -> bool {
    KEPT.load(Ordering::Relaxed) || app.get_webview_window(MAIN_WINDOW).is_none()
}

/// Whether the main window is open, visible and not minimized.
pub fn main_window_shown(app: &tauri::AppHandle) -> bool {
    app.get_webview_window(MAIN_WINDOW).is_some_and(|window| {
        window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(false)
    })
}

/// Whether a window of the app is up: the main one, or the mini player standing in for it (only
/// one of them at a time).
pub fn window_shown(app: &tauri::AppHandle) -> bool {
    mini::is_open() || main_window_shown(app)
}

/// The tray's Show / Hide: hides the window that is up, the main one or the mini player; shows
/// the last one used otherwise.
pub fn toggle_window(app: &tauri::AppHandle) {
    if mini::is_open() {
        let handle = app.clone();
        if let Err(e) = app.run_on_main_thread(move || mini::close(&handle)) {
            tracing::warn!("failed to hide the mini player: {e}");
        }
        return;
    }
    match app.get_webview_window(MAIN_WINDOW) {
        Some(window) if main_window_shown(app) => {
            if let Err(e) = window.close() {
                tracing::warn!("failed to close the main window: {e}");
            }
        }
        _ => show_last_window(app),
    }
}

/// Brings back the window last used: the mini player if the user left the main window for it,
/// the main window otherwise (tray, second launch, the desktop's Raise).
pub fn show_last_window(app: &tauri::AppHandle) {
    if mini::last() {
        mini::show(app);
    } else {
        show_main_window(app);
    }
}

/// At launch, the window used last. The main window if the mini player cannot be built.
pub fn open_last_window(app: &tauri::AppHandle) -> tauri::Result<()> {
    if mini::read_last(app) {
        match mini::open(app, &mini::Remembered::read(app)) {
            Ok(()) => return Ok(()),
            Err(e) => tracing::warn!("mini player not opened at launch: {e}"),
        }
    }
    open_main_window(app).map(drop)
}

/// Brings the main window to the front, even from the notification area: once closed it no longer
/// exists, so it is created again (from any thread: windows are built on the main thread).
pub fn show_main_window(app: &tauri::AppHandle) {
    let handle = app.clone();
    let shown = app.run_on_main_thread(move || {
        match handle.get_webview_window(MAIN_WINDOW) {
            Some(window) => reveal(&window),
            None => match open_main_window(&handle) {
                // It shows itself once its page is loaded.
                Ok(_) if SHOWN_ONCE_LOADED => {}
                Ok(window) => reveal(&window),
                Err(e) => return tracing::warn!("failed to open the main window: {e}"),
            },
        }
        mini::remember_last(&handle, false);
    });
    if let Err(e) = shown {
        tracing::warn!("failed to show the main window: {e}");
    }
}

/// Whether the main window stays hidden until its page is loaded. On Linux, GTK draws nothing of a
/// new window, not even its background, until WebKit answers: half a second or more during which the
/// window shows what is behind it.
const SHOWN_ONCE_LOADED: bool = cfg!(target_os = "linux");

/// A page that takes longer than this to load does not keep its window hidden.
const LOAD_WAIT: Duration = Duration::from_secs(3);

/// Shows the main window in front, in place of the mini player. On the main thread.
fn reveal(window: &tauri::WebviewWindow) {
    // The window manager forgets where a hidden window was.
    if KEPT.swap(false, Ordering::Relaxed) {
        restore_geometry(window);
    }
    if let Err(e) = window
        .show()
        .and_then(|()| window.unminimize())
        .and_then(|()| window.set_focus())
    {
        tracing::warn!("failed to show the main window: {e}");
    }
    // `set_focus` does nothing on a window still hidden, and `show` only takes effect later: a kept
    // window would come back without the keyboard.
    #[cfg(target_os = "linux")]
    match window.gtk_window() {
        Ok(window) => {
            use gtk::prelude::{GtkWindowExt, WidgetExt};
            window.show_all();
            window.present();
        }
        Err(e) => tracing::warn!("main window shown without the focus: {e}"),
    }
    // Only once the main window is there: the mini player is the app's last window otherwise.
    mini::close(window.app_handle());
}

/// Shows a new main window after [`LOAD_WAIT`], if its page has not done it before.
fn reveal_at_the_latest(window: &tauri::WebviewWindow, revealed: Arc<AtomicBool>) {
    let window = window.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(LOAD_WAIT).await;
        let app = window.app_handle().clone();
        let late = app.run_on_main_thread(move || {
            // Closed in the meantime: nothing to show, and the mini player may be up instead.
            let open = window
                .app_handle()
                .get_webview_window(MAIN_WINDOW)
                .is_some();
            if open && !revealed.swap(true, Ordering::Relaxed) {
                tracing::warn!("main window shown before its page is loaded");
                reveal(&window);
            }
        });
        if let Err(e) = late {
            tracing::warn!("failed to show the main window: {e}");
        }
    });
}

/// Creates the main window as `tauri.conf.json` declares it, where it was when it was closed and in
/// the theme last shown: without its color, it flashes until the page is drawn.
pub fn open_main_window(app: &tauri::AppHandle) -> tauri::Result<tauri::WebviewWindow> {
    let windows = &app.config().app.windows;
    let config = windows
        .iter()
        .find(|w| w.label == MAIN_WINDOW)
        .cloned()
        .ok_or(tauri::Error::WindowNotFound)?;
    let light = LIGHT.load(Ordering::Relaxed);
    let mut builder = WebviewWindowBuilder::from_config(app, &config)?
        .background_color(background(light))
        .initialization_script(theme_script(light));
    let revealed = Arc::new(AtomicBool::new(false));
    if SHOWN_ONCE_LOADED {
        let revealed = revealed.clone();
        builder = builder.visible(false).on_page_load(move |window, load| {
            // Once: a page reloaded later (`web_crash`) leaves the window as the user left it.
            if load.event() == PageLoadEvent::Finished && !revealed.swap(true, Ordering::Relaxed) {
                reveal(&window);
            }
        });
    }
    let window = builder.build()?;
    if SHOWN_ONCE_LOADED {
        reveal_at_the_latest(&window, revealed);
    }
    #[cfg(target_os = "linux")]
    crate::web_crash::reload_page(&window);
    restore_geometry(&window);
    Ok(window)
}

/// Puts the main window back where it was when it was last closed.
fn restore_geometry(window: &tauri::WebviewWindow) {
    let geometry = *window
        .state::<WindowGeometry>()
        .0
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    if let Some((position, size)) = geometry
        && let Err(e) = window
            .set_size(size)
            .and_then(|()| window.set_position(position))
    {
        tracing::debug!("previous window geometry not restored: {e}");
    }
}

/// Whether the main window's page was given up after too many crashes ([`crate::web_crash`]).
fn web_page_dead() -> bool {
    #[cfg(target_os = "linux")]
    return crate::web_crash::main_page_dead();
    #[cfg(not(target_os = "linux"))]
    false
}

/// The app's window events: the main window's geometry kept when it closes, the tray and the track
/// notifications told whether it is shown, the mini player's close turned into a return.
pub fn on_window_event(window: &tauri::Window, event: &WindowEvent) {
    // Nothing in the mini player closes it, but a window manager shortcut can: that is a
    // return to the main window, or the app would play on with no window to come back to.
    if let WindowEvent::Destroyed = event {
        crate::memory::after_window_closed(window.app_handle());
    }
    if window.label() == mini::LABEL {
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            show_main_window(window.app_handle());
        }
        return;
    }
    if let WindowEvent::CloseRequested { api, .. } = event {
        // Asked again while hidden, it has no position to keep.
        if !KEPT.load(Ordering::Relaxed)
            && let (Ok(position), Ok(size)) = (window.outer_position(), window.inner_size())
        {
            let geometry = window.app_handle().state::<WindowGeometry>();
            *geometry.0.lock().unwrap_or_else(|p| p.into_inner()) = Some((position, size));
        }
        if window.label() == MAIN_WINDOW
            && kept_on_close(
                window.state::<App>().menu().available(),
                mini::is_open(),
                web_page_dead(),
            )
            && keep(window)
        {
            api.prevent_close();
            return;
        }
    }
    // The tray menu offers to show the window or to hide it, whichever it would do. Being
    // minimized or restored comes as a resize (or a focus change), closing as `Destroyed`. The
    // main window also closes when the mini player takes over: still a window shown.
    // Track notifications are only for when the window does not have the focus.
    if window.label() == MAIN_WINDOW {
        match event {
            WindowEvent::Focused(focused) => FOREGROUND.store(*focused, Ordering::Relaxed),
            WindowEvent::Destroyed => {
                KEPT.store(false, Ordering::Relaxed);
                FOREGROUND.store(false, Ordering::Relaxed);
            }
            _ => {}
        }
        match event {
            WindowEvent::Destroyed => show_window_state(&window.state::<App>(), mini::is_open()),
            WindowEvent::Resized(_) | WindowEvent::Focused(_) => {
                show_window_state(&window.state::<App>(), window_shown(window.app_handle()))
            }
            _ => {}
        }
    }
}

/// Opting out of [`software_rendering`]: set to anything, the GPU draws the windows again.
#[cfg(target_os = "linux")]
const GPU_RENDERING_VAR: &str = "SOUNDFOLK_GPU_RENDERING";

/// WebKitGTK's own switch: set when its first settings are made, it makes *never* the hardware
/// acceleration policy of every web view of the process.
#[cfg(target_os = "linux")]
const WEBKIT_VAR: &str = "WEBKIT_DISABLE_COMPOSITING_MODE";

/// On Linux, WebKit draws the web views without the GPU: ~22 MB less while a window is open, and no
/// cost measured, since the interface barely animates (docs/02-architecture.md §6).
///
/// The policy has to be in place before a web view loads its first page. Set afterwards, as
/// `with_webview` alone allows (wry loads the page while it builds the view), it leaves the view
/// deaf to the mouse wheel: no scrolling, no volume. WebKit reads `WEBKIT_DISABLE_COMPOSITING_MODE`
/// once, when its first settings are made: the variable is set, a settings object is made, and the
/// variable is removed at once, so that no program the app starts (a browser for a donation page)
/// inherits it.
///
/// # Safety
///
/// Changes the environment: to be called first thing in `run`, before any other thread exists.
pub(crate) unsafe fn software_rendering() {
    #[cfg(target_os = "linux")]
    {
        use webkit2gtk::{HardwareAccelerationPolicy, SettingsExt};
        if std::env::var_os(GPU_RENDERING_VAR).is_some() || std::env::var_os(WEBKIT_VAR).is_some() {
            return;
        }
        // WebKit wants GTK first; Tauri's own `gtk::init` later finds it done.
        if let Err(e) = gtk::init() {
            tracing::warn!("web views left to GPU rendering: {e}");
            return;
        }
        // SAFETY: the caller guarantees that no other thread reads or writes the environment.
        unsafe { std::env::set_var(WEBKIT_VAR, "1") };
        let policy = webkit2gtk::Settings::new().hardware_acceleration_policy();
        // SAFETY: as above.
        unsafe { std::env::remove_var(WEBKIT_VAR) };
        if policy != HardwareAccelerationPolicy::Never {
            tracing::warn!("web views left to GPU rendering: WebKit kept the policy {policy:?}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn a_closed_window_is_kept_only_if_it_can_come_back() {
        assert!(kept_on_close(true, false, false));
        assert!(kept_on_close(false, true, false));
        // Nothing to bring it back: closing it quits the app.
        assert!(!kept_on_close(false, false, false));
        // A blank page starts afresh in a new window.
        assert!(!kept_on_close(true, false, true));
    }

    /// The window opens on the color the page then paints: two different ones would flash.
    #[test]
    fn backgrounds_are_those_of_app_css() {
        let css = include_str!("../../src/app.css");
        let (dark, light) = css.split_once(":root[data-theme='light'] {").unwrap();
        for (theme, is_light) in [(dark, false), (light, true)] {
            let color = background(is_light);
            let expected = format!(
                "--color-bg: #{:02x}{:02x}{:02x};",
                color.0, color.1, color.2
            );
            assert!(theme.contains(&expected), "{expected} not in app.css");
        }
    }
}

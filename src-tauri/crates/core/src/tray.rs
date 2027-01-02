// SPDX-License-Identifier: MPL-2.0
//! The notification area icon's menu: the app keeps playing in the background once its window is
//! closed, so this is the way back to the window, a remote for the player, and the way to really
//! quit. On Linux, the icon too ([`icon`]): it speaks StatusNotifierItem itself through [`ksni`],
//! as the desktops expect: a left click shows or hides the window, a middle click plays or pauses,
//! a right click opens the menu. Elsewhere the toolkit draws the icon, with these [`entries`],
//! reads them again on [`Host::menu_changed`](crate::app::Host::menu_changed), and passes the
//! clicks to [`run`].
//!
//! "The window" is the one used last, main or mini player: only one is up at a time, so Hide needs
//! no name. Items that would do nothing are greyed out: Play before any station was chosen,
//! Previous and Next with fewer than two favorites.
//!
//! The menu's actions go through the same [`control`] as the desktop's media keys (MPRIS), so the
//! two can never behave differently.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

use crate::app::App;
use crate::audio::PlayerState;
use crate::events::Event;
use crate::media_controls::{control, Command};

/// What the menu shows, and whether there is an icon to open it from.
pub struct Menu {
    state: Mutex<MenuState>,
    available: AtomicBool,
    /// Set once the icon is registered.
    #[cfg(target_os = "linux")]
    icon: std::sync::OnceLock<icon::IconHandle>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MenuState {
    /// Whether a window (main or mini player) is shown: Hide or Show.
    window_shown: bool,
    /// Whether the player is playing: Pause or Play.
    playing: bool,
    /// Whether the sound is cut: Unmute or Mute.
    muted: bool,
    /// Whether the player has a station: Play is greyed out without one. Never lost once there:
    /// the player keeps the last station.
    has_station: bool,
    /// How many favorites there are: Previous and Next need two to switch between.
    favorites: usize,
}

impl Default for Menu {
    fn default() -> Self {
        Self {
            // A window opens at launch, unless the app starts hidden.
            state: Mutex::new(MenuState {
                window_shown: true,
                ..MenuState::default()
            }),
            available: AtomicBool::new(true),
            #[cfg(target_os = "linux")]
            icon: std::sync::OnceLock::new(),
        }
    }
}

impl Menu {
    fn lock(&self) -> MutexGuard<'_, MenuState> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn state(&self) -> MenuState {
        *self.lock()
    }

    /// Whether an icon actually exists for the user to click: can the window be brought back from
    /// the notification area?
    ///
    /// On Linux, a panel that only knows the older XEmbed tray (i3bar, dwm, xfce4-panel without its
    /// StatusNotifier plugin) runs no `StatusNotifierWatcher`: no icon ever shows. Closing the
    /// window would then leave the app playing with no way back, so the app quits instead.
    /// Optimistic: cleared once the Linux icon knows there is no watcher, or when the toolkit
    /// could not make its own.
    pub fn available(&self) -> bool {
        self.available.load(Ordering::Relaxed)
    }

    pub fn set_available(&self, available: bool) {
        self.available.store(available, Ordering::Relaxed);
    }
}

/// Changes what the menu shows, and the menu with it if it is different.
fn update(app: &App, change: impl FnOnce(&mut MenuState)) {
    let changed = {
        let mut state = app.menu().lock();
        let before = *state;
        change(&mut state);
        *state != before
    };
    if changed {
        #[cfg(target_os = "linux")]
        icon::refresh(app);
        #[cfg(not(target_os = "linux"))]
        app.host().menu_changed();
    }
}

/// Follows the player, so that the menu offers Pause while it plays and Play otherwise, and the
/// mute. Any state but `Idle` means a station was chosen.
pub(crate) fn follow(app: &App, event: &Event) {
    match event {
        Event::PlayerState(player) => update(app, |menu| {
            menu.playing = matches!(
                player,
                PlayerState::Playing | PlayerState::Connecting | PlayerState::Reconnecting(_)
            );
            menu.has_station |= !matches!(player, PlayerState::Idle);
        }),
        Event::Muted(muted) => update(app, |menu| menu.muted = *muted),
        _ => {}
    }
}

/// At launch, before the icon: whether the player starts with a station (the last one played), and
/// how many favorites there are.
pub(crate) fn show_launch_state(app: &App) {
    let favorites = app.db().list_favorites().map(|favorites| favorites.len());
    // Read before the menu's lock: the player tells the menu its state, maybe under its own lock
    let has_station = app.player().station().is_some();
    let mut menu = app.menu().lock();
    menu.has_station = has_station;
    menu.favorites = favorites.unwrap_or_else(|e| {
        tracing::warn!("favorites not counted for the tray: {e}");
        0
    });
}

/// Follows the favorites, so that Previous and Next are greyed out with fewer than two.
pub fn show_favorites(app: &App, count: usize) {
    update(app, |menu| menu.favorites = count);
}

/// Follows the windows, so that the menu offers to hide the one shown, to show the last one used
/// otherwise (closed or minimized).
pub fn show_window_state(app: &App, shown: bool) {
    update(app, |menu| menu.window_shown = shown);
}

/// An item of the menu. Its id is the contract between the backends and [`run`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Entry {
    pub id: &'static str,
    pub label: &'static str,
    pub enabled: bool,
}

/// The menu, top to bottom, `None` for a separator. Always the same items, so that the backends
/// only change labels and greying.
pub fn entries(state: MenuState) -> [Option<Entry>; 8] {
    let entry = |id, label, enabled| Some(Entry { id, label, enabled });
    let can_switch = state.favorites >= 2;
    [
        entry("toggle", toggle_label(state.window_shown), true),
        None,
        entry(
            "play_pause",
            play_pause_label(state.playing),
            state.playing || state.has_station,
        ),
        entry("previous", "Previous favorite", can_switch),
        entry("next", "Next favorite", can_switch),
        entry("mute", mute_label(state.muted), true),
        None,
        entry("quit", "Quit", true),
    ]
}

fn play_pause_label(playing: bool) -> &'static str {
    if playing {
        "Pause"
    } else {
        "Play"
    }
}

fn mute_label(muted: bool) -> &'static str {
    if muted {
        "Unmute"
    } else {
        "Mute"
    }
}

fn toggle_label(window_shown: bool) -> &'static str {
    if window_shown {
        "Hide"
    } else {
        "Show"
    }
}

/// Does what the item `id` of the menu says.
pub fn run(app: &App, id: &str) {
    let command = match id {
        "toggle" => return app.host().toggle_window(),
        "quit" => return app.host().quit(),
        "mute" => {
            let app = app.clone();
            crate::state::spawn_blocking(move || crate::volume::toggle_mute(&app));
            return;
        }
        "play_pause" => Command::Toggle,
        "next" => Command::Next,
        "previous" => Command::Previous,
        _ => return,
    };
    // The engine may block for a while: not on the thread that delivers the menu events
    let app = app.clone();
    crate::state::spawn_blocking(move || control(&app, command));
}

#[cfg(target_os = "linux")]
pub mod icon {
    use ksni::menu::{MenuItem, StandardItem};
    use ksni::{Handle, Icon, OfflineReason, ToolTip, Tray, TrayMethods};

    use super::{entries, run};
    use crate::app::App;

    /// The menu is built from [`super::Menu`] each time it is asked for: the tray holds no
    /// state of its own.
    pub struct SoundfolkTray {
        pub(super) app: App,
        pub(super) icon: Vec<Icon>,
        /// The icon as a PNG file ([`write_icon`]), empty if it could not be written.
        pub(super) icon_file: String,
    }

    impl Tray for SoundfolkTray {
        fn id(&self) -> String {
            self.app.host().bus_name().into()
        }

        fn title(&self) -> String {
            self.app.host().name().into()
        }

        fn tool_tip(&self) -> ToolTip {
            ToolTip {
                title: self.title(),
                ..Default::default()
            }
        }

        /// The icon as a file, by its full path, as libappindicator gives it. Some hosts read
        /// nothing else: ayatana-indicator-application (the Xfce, MATE and Budgie "Indicator"
        /// panels) ignores the pixmap and shows a missing-icon sign for an item without a name.
        /// Not a name looked up in an `IconThemePath`: that panel then draws the PNG at its
        /// own 256 px and shows only its middle, an orange square, where a path is scaled.
        fn icon_name(&self) -> String {
            self.icon_file.clone()
        }

        /// The icon in pixels, for the hosts that read no file (or when it could not be written).
        fn icon_pixmap(&self) -> Vec<Icon> {
            self.icon.clone()
        }

        /// Left click.
        fn activate(&mut self, _x: i32, _y: i32) {
            self.app.host().icon_clicked();
        }

        /// Middle click.
        fn secondary_activate(&mut self, _x: i32, _y: i32) {
            run(&self.app, "play_pause");
        }

        /// A window event may have been missed (a minimize the window manager did not report):
        /// the label is checked again as the menu opens. Some panels show the menu before the
        /// update arrives, hence the window events too.
        fn menu_about_to_show(&mut self) {
            let shown = self.app.host().window_shown();
            self.app.menu().lock().window_shown = shown;
        }

        fn watcher_online(&self) {
            self.app.menu().set_available(true);
        }

        /// No watcher on the bus: the icon shows nowhere. Returning `true` keeps the service
        /// running, so that a watcher that starts later (a restarted panel, `snixembed`) still gets
        /// the icon, and `watcher_online` makes it available again.
        fn watcher_offline(&self, reason: OfflineReason) -> bool {
            tracing::warn!(
                "tray: no StatusNotifierWatcher ({reason:?}), closing the window will quit"
            );
            unavailable(&self.app);
            true
        }

        fn menu(&self) -> Vec<MenuItem<Self>> {
            entries(self.app.menu().state())
                .into_iter()
                .map(|entry| match entry {
                    Some(entry) => MenuItem::from(StandardItem {
                        label: entry.label.into(),
                        enabled: entry.enabled,
                        activate: Box::new(move |tray: &mut Self| run(&tray.app, entry.id)),
                        ..Default::default()
                    }),
                    None => MenuItem::Separator,
                })
                .collect()
        }
    }

    /// No icon to come back from: after a launch hidden in the notification area, the window opens
    /// after all, or the app would play on with no way back to it.
    fn unavailable(app: &App) {
        app.menu().set_available(false);
        app.host().keep_window();
    }

    /// Writes the app icon to a file (once) and returns its path, empty if it could not be
    /// written.
    fn write_icon(app: &App) -> String {
        let Some(dir) = &app.paths().cache else {
            return String::new();
        };
        let path = dir.join("tray-icon.png");
        let icon = crate::covers::APP_ICON;
        if !std::fs::read(&path).is_ok_and(|bytes| bytes == icon) {
            let written = std::fs::create_dir_all(dir).and_then(|()| std::fs::write(&path, icon));
            if let Err(e) = written {
                tracing::warn!("tray: icon not written, shown by its pixels only: {e}");
                return String::new();
            }
        }
        path.to_str().map(str::to_owned).unwrap_or_default()
    }

    /// The icon's pixels, as the toolkits give them: four bytes each, red, green, blue, alpha.
    pub struct Rgba<'a> {
        pub pixels: &'a [u8],
        pub width: u32,
        pub height: u32,
    }

    /// StatusNotifierItem wants ARGB32 in network byte order.
    pub(super) fn pixmap(image: &Rgba<'_>) -> Vec<Icon> {
        let mut data = image.pixels.to_vec();
        for pixel in data.as_chunks_mut::<4>().0 {
            pixel.rotate_right(1);
        }
        vec![Icon {
            width: image.width as i32,
            height: image.height as i32,
            data,
        }]
    }

    /// Shows the icon.
    pub fn start(app: &App, image: Option<Rgba<'_>>) {
        let tray = SoundfolkTray {
            app: app.clone(),
            icon: image.as_ref().map(pixmap).unwrap_or_default(),
            icon_file: write_icon(app),
        };
        let app = app.clone();
        // Registering is asynchronous: a failure costs the icon, not the app, so it is logged.
        // `assume_sni_available`: no watcher yet becomes a `watcher_offline` call rather than an
        // error, which keeps the service waiting for one.
        crate::state::spawn(async move {
            match tray.assume_sni_available(true).spawn().await {
                Ok(handle) => {
                    if app.menu().icon.set(handle).is_err() {
                        tracing::warn!("tray: a second icon was started");
                    }
                }
                Err(e) => {
                    tracing::warn!("tray: StatusNotifierItem not registered: {e}");
                    unavailable(&app);
                }
            }
        });
    }

    /// The menu is read again: an empty update is enough for ksni to compare it with the one shown
    /// and send the change.
    pub(super) fn refresh(app: &App) {
        let app = app.clone();
        crate::state::spawn(async move {
            if let Some(handle) = app.menu().icon.get() {
                handle.update(|_| {}).await;
            }
        });
    }

    pub(super) type IconHandle = Handle<SoundfolkTray>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing;

    fn labels(state: MenuState) -> Vec<Option<(&'static str, bool)>> {
        entries(state)
            .into_iter()
            .map(|e| e.map(|e| (e.label, e.enabled)))
            .collect()
    }

    #[test]
    fn menu_says_what_a_click_does() {
        let state = MenuState {
            window_shown: true,
            playing: true,
            muted: true,
            has_station: true,
            favorites: 3,
        };
        assert_eq!(
            labels(state),
            [
                Some(("Hide", true)),
                None,
                Some(("Pause", true)),
                Some(("Previous favorite", true)),
                Some(("Next favorite", true)),
                Some(("Unmute", true)),
                None,
                Some(("Quit", true)),
            ]
        );
        let hidden = labels(MenuState {
            window_shown: false,
            playing: false,
            muted: false,
            ..state
        });
        assert_eq!(hidden[0], Some(("Show", true)));
        assert_eq!(hidden[2], Some(("Play", true)));
        assert_eq!(hidden[5], Some(("Mute", true)));
    }

    #[test]
    fn items_that_would_do_nothing_are_greyed_out() {
        // First launch: no station yet, no favorites.
        let empty = labels(MenuState::default());
        assert_eq!(empty[2], Some(("Play", false)));
        assert_eq!(empty[3], Some(("Previous favorite", false)));
        assert_eq!(empty[4], Some(("Next favorite", false)));
        // One favorite: nothing to switch to.
        let one = labels(MenuState {
            has_station: true,
            favorites: 1,
            ..MenuState::default()
        });
        assert_eq!(one[2], Some(("Play", true)));
        assert_eq!(one[4], Some(("Next favorite", false)));
        assert_eq!(
            labels(MenuState {
                favorites: 2,
                ..MenuState::default()
            })[4],
            Some(("Next favorite", true))
        );
    }

    #[test]
    fn the_menu_follows_the_player_and_the_mute() {
        let (app, _) = testing::app(Default::default());
        let playing = |state| {
            app.emit(Event::PlayerState(state));
            let menu = app.menu().state();
            (menu.playing, menu.has_station)
        };
        assert_eq!(playing(PlayerState::Idle), (false, false));
        assert_eq!(playing(PlayerState::Connecting), (true, true));
        assert_eq!(playing(PlayerState::Paused), (false, true));
        // Stopped: Play starts the last station again
        assert_eq!(playing(PlayerState::Idle), (false, true));
        app.emit(Event::Muted(true));
        assert!(app.menu().state().muted);
    }

    #[test]
    fn show_and_quit_are_the_toolkits() {
        let (app, log) = testing::app(Default::default());
        run(&app, "toggle");
        run(&app, "quit");
        run(&app, "unknown");
        assert_eq!(log.take(), ["toggle window", "quit"]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_click_on_the_icon_is_not_the_menus_show_or_hide() {
        let (app, log) = testing::app(Default::default());
        let mut tray = icon::SoundfolkTray {
            app,
            icon: Vec::new(),
            icon_file: String::new(),
        };
        ksni::Tray::activate(&mut tray, 0, 0);
        assert_eq!(log.take(), ["icon clicked"]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn icon_pixels_go_from_rgba_to_argb() {
        let icons = icon::pixmap(&icon::Rgba {
            pixels: &[1, 2, 3, 4, 5, 6, 7, 8],
            width: 2,
            height: 1,
        });
        assert_eq!((icons[0].width, icons[0].height), (2, 1));
        assert_eq!(icons[0].data, [4, 1, 2, 3, 8, 5, 6, 7]);
    }
}

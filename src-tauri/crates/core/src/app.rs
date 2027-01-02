// SPDX-License-Identifier: MPL-2.0
//! The running app, whatever draws it: its services in one handle ([`App`]), its folders
//! ([`Paths`]), and what only the toolkit can do ([`Host`]).

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use tokio::sync::Notify;

use crate::catalog::CatalogSource;
use crate::covers::Covers;
use crate::curated_lists::CuratedLists;
use crate::db::Database;
use crate::donations::Donations;
use crate::events::Event;
use crate::favorite_repair::FavoriteRepair;
use crate::media_controls::Zap;
use crate::notifications::TrackNotifications;
use crate::now_playing::WebTitles;
use crate::player::AudioState;
use crate::share::OpenedLink;
use crate::tray::{self, Menu};
use crate::volume::Sound;

/// Where the app keeps its files. `None`: the platform gives no such folder.
#[derive(Debug, Clone, Default)]
pub struct Paths {
    pub config: Option<PathBuf>,
    pub data: Option<PathBuf>,
    pub cache: Option<PathBuf>,
    /// Where the exports go: the Downloads folder, else the home folder.
    pub downloads: Option<PathBuf>,
}

impl Paths {
    /// Cache of what soundfolk-stations publishes: donation links, curated lists.
    pub fn stations(&self) -> Option<PathBuf> {
        self.cache.as_ref().map(|dir| dir.join("stations"))
    }
}

/// What the toolkit does for the services. Called from any thread, the audio threads and the
/// player's listeners included: an implementation never waits for the main thread, except where it
/// says so.
pub trait Host: Send + Sync {
    /// The app's name, as the notification area and the media controls show it.
    fn name(&self) -> &str {
        "Soundfolk"
    }
    /// Its name on D-Bus (letters, digits, `_`): two apps running together need two.
    fn bus_name(&self) -> &str {
        "soundfolk"
    }
    /// Tells the windows.
    fn emit(&self, event: Event);
    /// Shows the window used last.
    fn show_window(&self);
    /// Shows the window used last, or closes the one shown.
    fn toggle_window(&self);
    /// Left click on the icon: as [`Host::toggle_window`], unless the toolkit has to tell them apart.
    fn icon_clicked(&self) {
        self.toggle_window();
    }
    /// Whether a window is shown. Asked as the menu opens, never by the player: it may wait for the
    /// main thread.
    fn window_shown(&self) -> bool;
    /// There is no icon to come back from: a window must be open.
    fn keep_window(&self);
    /// The menu of the icon changed (`tray::entries`), for a toolkit that draws it: everywhere but on
    /// Linux.
    fn menu_changed(&self) {}
    fn quit(&self);
    /// Whether the user already sees what is on air, in the focused window or in the mini player.
    fn player_shown(&self) -> bool;
    /// Runs `job` on the main thread, in the order of the calls.
    fn run_on_main_thread(&self, job: Box<dyn FnOnce() + Send>) -> Result<(), String>;
    /// Shows a file in the file manager.
    fn reveal(&self, path: &Path) -> Result<(), String>;
    /// The app's identity for the system (`io.github.…`), `None` for a development build: it is not
    /// installed under that name.
    fn identifier(&self) -> Option<&str>;
}

/// Handle on the running app, cheap to clone.
#[derive(Clone)]
pub struct App(Arc<Services>);

struct Services {
    host: Box<dyn Host>,
    paths: Paths,
    db: Database,
    catalog: Arc<dyn CatalogSource>,
    repair: FavoriteRepair,
    zap: Zap,
    sound: Sound,
    opened_link: OpenedLink,
    donations: Donations,
    lists: CuratedLists,
    menu: Menu,
    identify: Arc<Notify>,
    // These need the app itself, so they come after it, during the startup.
    player: OnceLock<AudioState>,
    covers: OnceLock<Arc<Covers>>,
    web_titles: OnceLock<Arc<WebTitles>>,
    notifications: OnceLock<TrackNotifications>,
}

/// The services set during the startup: `$set` once, then `$get`. `$try_get` is for the code that
/// can run before.
macro_rules! late {
    ($($(#[doc = $doc:literal])* $set:ident, $get:ident, $try_get:ident: $service:ty;)*) => {
        impl App {
            $(
                /// Once, during the startup: a second call changes nothing.
                pub fn $set(&self, service: $service) {
                    if self.0.$get.set(service).is_err() {
                        tracing::warn!("{} set twice", stringify!($get));
                    }
                }

                $(#[doc = $doc])*
                ///
                /// # Panics
                /// Before the startup set it.
                pub fn $get(&self) -> &$service {
                    self.$try_get().expect(concat!(stringify!($get), " not started"))
                }

                pub fn $try_get(&self) -> Option<&$service> {
                    self.0.$get.get()
                }
            )*
        }
    };
}

late! {
    /// The audio engine and the station on air.
    set_player, player, try_player: AudioState;
    /// Cover art of the track on air, chosen from the sources the user put in order.
    set_covers, covers, try_covers: Arc<Covers>;
    /// Web title sources, to turn them on or off from the settings.
    set_web_titles, web_titles, try_web_titles: Arc<WebTitles>;
    /// Track notifications.
    set_notifications, notifications, try_notifications: TrackNotifications;
}

impl App {
    pub fn new(
        host: Box<dyn Host>,
        paths: Paths,
        db: Database,
        catalog: Arc<dyn CatalogSource>,
    ) -> Self {
        Self(Arc::new(Services {
            host,
            paths,
            db,
            catalog,
            repair: FavoriteRepair::default(),
            zap: Zap::default(),
            sound: Sound::default(),
            opened_link: OpenedLink::default(),
            donations: Donations::default(),
            lists: CuratedLists::default(),
            menu: Menu::default(),
            identify: Arc::default(),
            player: OnceLock::new(),
            covers: OnceLock::new(),
            web_titles: OnceLock::new(),
            notifications: OnceLock::new(),
        }))
    }

    /// Tells the icon's menu, then the windows.
    pub fn emit(&self, event: Event) {
        tray::follow(self, &event);
        self.0.host.emit(event);
    }

    pub fn host(&self) -> &dyn Host {
        self.0.host.as_ref()
    }

    pub fn paths(&self) -> &Paths {
        &self.0.paths
    }

    pub fn db(&self) -> &Database {
        &self.0.db
    }

    /// Station catalog (today Radio-Browser, behind `CatalogSource`).
    pub fn catalog(&self) -> &Arc<dyn CatalogSource> {
        &self.0.catalog
    }

    pub fn repair(&self) -> &FavoriteRepair {
        &self.0.repair
    }

    pub fn zap(&self) -> &Zap {
        &self.0.zap
    }

    pub fn sound(&self) -> &Sound {
        &self.0.sound
    }

    pub fn opened_link(&self) -> &OpenedLink {
        &self.0.opened_link
    }

    pub fn donations(&self) -> &Donations {
        &self.0.donations
    }

    pub fn lists(&self) -> &CuratedLists {
        &self.0.lists
    }

    /// The menu of the notification area icon.
    pub fn menu(&self) -> &Menu {
        &self.0.menu
    }

    /// Wakes the MusicBrainz worker (a track was liked, the setting was turned on).
    pub fn identify(&self) -> &Arc<Notify> {
        &self.0.identify
    }
}

/// An app without a window, for the services' tests: what it was asked is written down.
#[cfg(test)]
pub(crate) mod testing {
    use std::sync::Mutex;

    use super::*;
    use crate::catalog::radio_browser::RadioBrowser;

    #[derive(Clone, Default)]
    pub struct Log(Arc<Mutex<Vec<String>>>);

    impl Log {
        fn add(&self, line: String) {
            self.0.lock().unwrap().push(line);
        }

        /// What was asked since the last call: `<event> <payload>`, or the name of the request.
        pub fn take(&self) -> Vec<String> {
            std::mem::take(&mut self.0.lock().unwrap())
        }
    }

    struct TestHost(Log);

    impl Host for TestHost {
        fn emit(&self, event: Event) {
            let payload = serde_json::to_string(&event).unwrap();
            self.0.add(format!("{} {payload}", event.name()));
        }
        fn show_window(&self) {
            self.0.add("show window".into());
        }
        fn toggle_window(&self) {
            self.0.add("toggle window".into());
        }
        fn icon_clicked(&self) {
            self.0.add("icon clicked".into());
        }
        fn window_shown(&self) -> bool {
            false
        }
        fn keep_window(&self) {
            self.0.add("keep window".into());
        }
        fn quit(&self) {
            self.0.add("quit".into());
        }
        fn player_shown(&self) -> bool {
            false
        }
        fn run_on_main_thread(&self, job: Box<dyn FnOnce() + Send>) -> Result<(), String> {
            job();
            Ok(())
        }
        fn reveal(&self, path: &Path) -> Result<(), String> {
            self.0.add(format!("reveal {}", path.display()));
            Ok(())
        }
        fn identifier(&self) -> Option<&str> {
            None
        }
    }

    pub fn host() -> Box<dyn Host> {
        Box::new(TestHost(Log::default()))
    }

    pub fn app(paths: Paths) -> (App, Log) {
        let log = Log::default();
        let db = Database::open_in_memory().unwrap();
        let host = Box::new(TestHost(log.clone()));
        let app = App::new(host, paths, db, Arc::new(RadioBrowser::default()));
        (app, log)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_service_started_later_is_absent_until_then() {
        let (app, _) = testing::app(Paths::default());
        assert!(app.try_notifications().is_none());
        app.set_notifications(TrackNotifications::new(&app, None));
        assert!(app.try_notifications().is_some());
    }
}

// SPDX-License-Identifier: MPL-2.0
//! What stands between the window and the core: it lives as long as the app, while windows come and
//! go. The window draws a [`View`], which the core's events keep up to date, and calls the methods
//! of [`Player`].

use std::sync::{Arc, OnceLock};

use soundfolk_core::app::App;
use soundfolk_core::audio::{NowPlaying, PlayerState};
use soundfolk_core::catalog::{SearchPage, SearchQuery, Station};
use soundfolk_core::db::{Favorite, HistoryEntry, settings};
use soundfolk_core::error::AppResult;
use soundfolk_core::events::Event;
use soundfolk_core::export;
use soundfolk_core::files::save_download;
use soundfolk_core::media_controls::{Command, Skipped, control, switch_favorite};
use soundfolk_core::player::{OnAir, click_counting, set_click_counting, start_station};
use soundfolk_core::{desktop_theme, startup, state, tray, volume};
use tokio::sync::watch;

use crate::ui::history::{Kind, Track};

/// A station the player can start.
#[derive(Debug, Clone, PartialEq)]
pub struct Playable {
    pub id: String,
    pub name: String,
    pub url: String,
    pub genre: Option<String>,
}

impl From<&Favorite> for Playable {
    fn from(f: &Favorite) -> Self {
        Self {
            id: f.station_id.clone(),
            name: f.name.clone(),
            url: f.stream_url.clone(),
            genre: f.genre.clone(),
        }
    }
}

impl From<&Station> for Playable {
    fn from(s: &Station) -> Self {
        Self {
            id: s.id.clone(),
            name: s.name.clone(),
            url: s.url.clone(),
            genre: s.tags.first().cloned(),
        }
    }
}

impl From<OnAir> for Playable {
    fn from(s: OnAir) -> Self {
        Self {
            id: s.id,
            name: s.name.unwrap_or_else(|| s.url.clone()),
            url: s.url,
            genre: None,
        }
    }
}

/// The theme chosen in the settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Theme {
    System,
    Light,
    Dark,
}

impl Theme {
    fn saved(text: Option<&str>) -> Self {
        match text {
            Some("light") => Self::Light,
            Some("dark") => Self::Dark,
            _ => Self::System,
        }
    }

    fn text(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }
}

/// What the window shows.
#[derive(Debug, Clone)]
pub struct View {
    pub state: PlayerState,
    pub now_playing: NowPlaying,
    pub station: Option<Playable>,
    pub favorites: Vec<Favorite>,
    pub volume: f32,
    pub muted: bool,
    /// The last command that failed, until the next station.
    pub error: Option<String>,
    /// Favorites passed over by Next / Previous on the way to the station on air.
    pub skipped: Vec<Skipped>,
    /// The notice about listens reported to the catalog, until it is answered.
    pub click_notice: bool,
    pub click_counting: bool,
    /// The last track logged: the one on air, when its title is the one announced.
    pub latest: Option<HistoryEntry>,
    /// Moves on when the history or the likes change.
    pub history: u32,
    pub theme: Theme,
    /// What the desktop prefers, for [`Theme::System`].
    pub desktop_light: bool,
    /// Whether the last press came from the keyboard: the focus then shows (see `scope.rs`).
    pub keyboard: bool,
}

impl View {
    /// Playing, or on the way to it: the main button then pauses.
    pub fn active(&self) -> bool {
        matches!(
            self.state,
            PlayerState::Playing | PlayerState::Connecting | PlayerState::Reconnecting(_)
        )
    }

    pub fn is_favorite(&self, id: &str) -> bool {
        self.favorites.iter().any(|f| f.station_id == id)
    }

    pub fn light(&self) -> bool {
        match self.theme {
            Theme::System => self.desktop_light,
            theme => theme == Theme::Light,
        }
    }

    /// The track on air as the history has it. `None` when it was not logged (the station's own
    /// name between two tracks).
    pub fn track_on_air(&self) -> Option<&HistoryEntry> {
        let title = self.now_playing.title.as_deref()?.trim();
        let station = &self.station.as_ref()?.id;
        self.latest
            .as_ref()
            .filter(|track| track.track_title == title && track.station_id == *station)
    }

    /// Takes in what the core announces.
    fn hear(&mut self, event: Event) {
        match event {
            Event::PlayerState(state) => self.state = state,
            Event::NowPlaying(now) => self.now_playing = now,
            Event::Muted(muted) => self.muted = muted,
            Event::Station(change) => {
                self.station = Some(Playable {
                    id: change.id,
                    name: change.name,
                    url: change.url,
                    genre: change.genre,
                });
                self.click_notice |= change.show_click_notice;
                self.skipped = change.skipped;
                self.error = None;
            }
            // Not shown in this app (yet): covers, title sources, lists, donations, links…
            _ => {}
        }
    }
}

pub struct Player {
    app: App,
    /// Never locked while calling the core: its listeners take it too.
    view: watch::Sender<View>,
}

static PLAYER: OnceLock<Arc<Player>> = OnceLock::new();

/// The app's player.
pub fn player() -> &'static Arc<Player> {
    PLAYER.get().expect("started in main")
}

/// The view before the app has started.
pub fn new_view() -> watch::Sender<View> {
    watch::Sender::new(View {
        state: PlayerState::Idle,
        now_playing: NowPlaying::default(),
        station: None,
        favorites: Vec::new(),
        volume: 1.0,
        muted: false,
        error: None,
        skipped: Vec::new(),
        click_notice: false,
        click_counting: true,
        latest: None,
        history: 0,
        theme: Theme::System,
        desktop_light: false,
        keyboard: false,
    })
}

/// An event of the core, from any thread.
pub fn hear(view: &watch::Sender<View>, event: Event) {
    let titled = matches!(event, Event::NowPlaying(_));
    let favorites = matches!(event, Event::FavoritesChanged(()));
    view.send_modify(|v| v.hear(event));
    let Some(player) = PLAYER.get() else { return };
    if titled {
        // The journal logs a title before it is announced.
        player.run(Player::read_latest);
    } else if favorites {
        player.run(Player::read_favorites);
    }
}

/// Starts the services, with the volume, the favorites, the station and the theme of the last run.
pub fn start(app: &App, view: watch::Sender<View>) -> AppResult<()> {
    let player = Arc::new(Player {
        app: app.clone(),
        view,
    });
    PLAYER
        .set(player.clone())
        .map_err(|_| "the player is already started".to_owned())?;
    startup::start(app).map_err(|e| e.to_string())?;

    let db = app.db();
    let level = state::runtime().block_on(volume::saved(db))?;
    if let Some(level) = level {
        volume::set_level(app, level)?;
    }
    let counting = click_counting(db)?;
    let theme = Theme::saved(db.text(settings::THEME)?.as_deref());
    let desktop_light = db.flag(settings::DESKTOP_LIGHT)?;
    player.view.send_modify(|v| {
        v.volume = level.unwrap_or(1.0);
        v.station = app.player().station().map(Playable::from);
        v.click_counting = counting;
        v.theme = theme;
        v.desktop_light = desktop_light;
    });
    player.read_favorites()?;
    desktop_theme::follow(move |light| {
        player.view.send_modify(|v| v.desktop_light = light);
        // For the next launch, whose window may open before the desktop answers.
        player.run(move |p| Ok(p.app.db().set_flag(settings::DESKTOP_LIGHT, light)?));
    });
    Ok(())
}

impl Player {
    pub fn view(&self) -> View {
        self.view.borrow().clone()
    }

    /// Follows the changes of the [`View`].
    pub fn watch(&self) -> watch::Receiver<View> {
        self.view.subscribe()
    }

    /// Runs a command off the calling thread, its failure shown in the window.
    fn run(self: &Arc<Self>, command: impl FnOnce(&Self) -> AppResult<()> + Send + 'static) {
        let player = self.clone();
        // Nothing awaits it: the outcome goes to the view.
        drop(state::spawn_blocking(move || {
            if let Err(e) = command(&player) {
                player.failed(e.to_string());
            }
        }));
    }

    fn failed(&self, error: String) {
        tracing::warn!("{error}");
        self.view.send_modify(|v| v.error = Some(error));
    }

    fn read_favorites(&self) -> AppResult<()> {
        let favorites = self.app.db().list_favorites()?;
        self.view.send_modify(|v| v.favorites = favorites);
        Ok(())
    }

    fn read_latest(&self) -> AppResult<()> {
        let latest = self.app.db().recent_history(1, None)?.pop();
        self.view.send_modify(|v| {
            v.latest = latest;
            v.history += 1;
        });
        Ok(())
    }

    pub fn set_keyboard(&self, keyboard: bool) {
        self.view.send_if_modified(|v| {
            let changed = v.keyboard != keyboard;
            v.keyboard = keyboard;
            changed
        });
    }

    // ── Listening ──────────────────────────────────────────────────────────

    pub fn play(self: &Arc<Self>, station: Playable) {
        self.view.send_modify(|v| {
            v.station = Some(station.clone());
            v.skipped.clear();
            v.error = None;
        });
        self.run(move |player| {
            let Playable { id, name, url, .. } = station;
            let outcome = start_station(&player.app, url, Some(id), Some(name))?;
            player
                .view
                .send_modify(|v| v.click_notice |= outcome.show_click_notice);
            Ok(())
        });
    }

    /// The main button: pause and resume; a station that connects stops, one that is stopped or
    /// failed starts again.
    pub fn toggle(self: &Arc<Self>) {
        let view = self.view();
        match (view.state, view.station) {
            // Here rather than in `control`, which has no window for the click notice.
            (PlayerState::Idle | PlayerState::Error(_), Some(station)) => self.play(station),
            _ => self.run(|player| {
                control(&player.app, Command::Toggle);
                Ok(())
            }),
        }
    }

    /// Plays the favorite after the station on air, or before it, past those off the air.
    pub fn skip(self: &Arc<Self>, forward: bool) {
        self.run(move |player| switch_favorite(&player.app, forward));
    }

    pub fn toggle_favorite(self: &Arc<Self>, station: Playable) {
        self.run(move |player| {
            let db = player.app.db();
            if !db.remove_favorite(&station.id)? {
                db.add_favorite(&Favorite {
                    station_id: station.id,
                    name: station.name,
                    stream_url: station.url,
                    genre: station.genre,
                    added_at: None,
                })?;
            }
            player.read_favorites()?;
            tray::show_favorites(&player.app, player.view.borrow().favorites.len());
            Ok(())
        });
    }

    /// Moving the slider also brings the sound back after a mute. Applied at once, in order.
    pub fn set_volume(&self, level: f32) {
        let level = level.clamp(0.0, 1.0);
        let muted = self.view.borrow().muted;
        let applied = volume::set_level(&self.app, level).and_then(|()| match muted {
            true => volume::mute(&self.app, false),
            false => Ok(()),
        });
        match applied {
            Ok(()) => self.view.send_modify(|v| v.volume = level),
            Err(e) => self.failed(e.to_string()),
        }
    }

    pub fn toggle_mute(&self) {
        volume::toggle_mute(&self.app);
    }

    /// Remembers the volume for the next launch, once the slider is released.
    pub fn save_volume(self: &Arc<Self>) {
        let player = self.clone();
        state::spawn(async move {
            let level = player.view.borrow().volume;
            if let Err(e) = volume::save(player.app.db(), level).await {
                player.failed(e.to_string());
            }
        });
    }

    // ── Catalog ────────────────────────────────────────────────────────────

    /// Stations of the catalog with this name, the most popular ones without a text. `offset` is
    /// the page before's `next_offset`.
    pub async fn search(&self, text: String, offset: u32) -> Result<SearchPage, String> {
        let favorites = &self.view().favorites;
        let query = SearchQuery {
            text: Some(text),
            offset: Some(offset),
            favorites: favorites.iter().map(|f| f.station_id.clone()).collect(),
            ..Default::default()
        };
        let query = query.sanitized().map_err(|e| e.to_string())?;
        let page = self.app.catalog().search(&query).await;
        page.map_err(|e| e.to_string())
    }

    // ── History ────────────────────────────────────────────────────────────

    /// The last tracks heard or liked, newest first, narrowed by `text`.
    pub async fn history(&self, kind: Kind, text: String) -> Result<Vec<Track>, String> {
        let read = state::with_db(self.app.db(), move |db| Ok(Track::read(db, kind, &text)?));
        read.await.map_err(|e| e.to_string())
    }

    /// Likes the track of a history entry, or takes the like back.
    pub fn toggle_like(self: &Arc<Self>, liked: bool, key: String, entry: Option<i64>) {
        self.run(move |player| {
            let db = player.app.db();
            if liked {
                db.unlike_track(&key)?;
            } else if let Some(entry) = entry {
                db.like_track(entry)?;
                player.app.identify().notify_one();
            }
            player.read_latest()
        });
    }

    /// Saves the whole list, narrowed by `text`, to the Downloads folder. Returns what to say.
    pub async fn export(
        &self,
        kind: Kind,
        format: export::Format,
        text: String,
    ) -> Result<String, String> {
        let app = self.app.clone();
        let list = match kind {
            Kind::All => export::List::History,
            Kind::Liked => export::List::Likes,
        };
        // On the app's runtime: the window's tasks, which call this, have none.
        let saved = state::spawn_blocking(move || -> AppResult<_> {
            let (content, count) = export::render(app.db(), list, format, Some(&text))?;
            save_download(&app, list.file_stem(), format.extension(), &content, count)
        });
        let file = saved.await.map_err(|e| e.to_string())?;
        let file = file.map_err(|e| e.to_string())?;
        let tracks = if file.count == 1 { "track" } else { "tracks" };
        Ok(format!(
            "{} {tracks} saved to Downloads: {}",
            file.count, file.file_name
        ))
    }

    // ── Settings ───────────────────────────────────────────────────────────

    pub fn set_theme(self: &Arc<Self>, theme: Theme) {
        self.view.send_modify(|v| v.theme = theme);
        self.run(move |player| Ok(player.app.db().set_text(settings::THEME, theme.text())?));
    }

    /// Whether listens are reported to the catalog. Answers the notice too.
    pub fn set_click_counting(self: &Arc<Self>, enabled: bool) {
        self.run(move |player| {
            set_click_counting(player.app.db(), enabled)?;
            player.view.send_modify(|v| {
                v.click_counting = enabled;
                v.click_notice &= enabled;
            });
            Ok(())
        });
    }

    pub fn hide_click_notice(&self) {
        self.view.send_modify(|v| v.click_notice = false);
    }
}

#[cfg(test)]
mod tests {
    use soundfolk_core::db::Database;
    use soundfolk_core::media_controls::StationChange;

    use super::*;

    fn view() -> View {
        new_view().borrow().clone()
    }

    fn change(id: &str, show_click_notice: bool) -> Event {
        Event::Station(StationChange {
            id: id.into(),
            name: id.to_uppercase(),
            url: format!("https://example.org/{id}"),
            genre: None,
            show_click_notice,
            skipped: Vec::new(),
        })
    }

    #[test]
    fn a_station_switched_by_the_core_is_shown() {
        let mut view = view();
        view.error = Some("off the air".into());
        view.hear(change("fip", true));
        // Told again without the notice: it stays until it is answered.
        view.hear(change("fip", false));
        assert_eq!(view.station.as_ref().unwrap().name, "FIP");
        assert!(view.click_notice && view.error.is_none());
        view.hear(Event::PlayerState(PlayerState::Connecting));
        view.hear(Event::Muted(true));
        assert!(view.active() && view.muted);
    }

    #[test]
    fn the_theme_follows_the_desktop_until_one_is_chosen() {
        let mut view = view();
        for theme in [Theme::System, Theme::Light, Theme::Dark] {
            assert_eq!(Theme::saved(Some(theme.text())), theme);
        }
        assert_eq!(Theme::saved(None), Theme::System);
        view.desktop_light = true;
        assert!(view.light());
        view.theme = Theme::Dark;
        assert!(!view.light());
        (view.theme, view.desktop_light) = (Theme::Light, false);
        assert!(view.light());
    }

    #[test]
    fn the_like_is_for_the_track_on_air_only() {
        let db = Database::open_in_memory().unwrap();
        db.log_track("fip", Some("FIP"), "Air - Sexy Boy", true)
            .unwrap();
        let mut view = view();
        view.latest = db.recent_history(1, None).unwrap().pop();
        view.hear(change("fip", false));
        assert!(view.track_on_air().is_none());
        view.now_playing.title = Some(" Air - Sexy Boy ".into());
        assert!(view.track_on_air().is_some());
        // The same title on another station is another entry.
        view.hear(change("nova", false));
        assert!(view.track_on_air().is_none());
    }
}

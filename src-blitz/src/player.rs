// SPDX-License-Identifier: MPL-2.0
//! What stands between the window and the core: it lives as long as the app, while windows come and
//! go. The window draws a [`View`], which the core's events keep up to date, and calls the methods
//! of [`Player`].

pub mod lists;
pub mod prefs;
pub mod services;
pub mod share;
pub mod stations;
pub mod windows;

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use soundfolk_core::app::App;
use soundfolk_core::audio::{NowPlaying, PlayerState};
use soundfolk_core::catalog::{SearchPage, SearchQuery, Station};
use soundfolk_core::covers::Cover;
use soundfolk_core::curated_lists::CuratedList;
use soundfolk_core::db::{Favorite, HistoryEntry, PersonalStation, Stats, settings};
use soundfolk_core::donations::DonationLink;
use soundfolk_core::error::AppResult;
use soundfolk_core::events::Event;
use soundfolk_core::export;
use soundfolk_core::files::save_download;
use soundfolk_core::media_controls::{Command, Skipped, control, switch_favorite};
use soundfolk_core::now_playing::{RecipeNotice, TitleStatus};
use soundfolk_core::player::{OnAir, start_station};
use soundfolk_core::tracks::ParsedTitle;
use soundfolk_core::{desktop_theme, startup, state, tray, volume};
use tokio::sync::{broadcast, oneshot, watch};

use prefs::{Prefs, tracks};

use crate::host;
use crate::ui::history::{Kind, Track};
use crate::ui::keys::Shortcut;

/// The volume until the slider is first moved, as in the Svelte app.
const FIRST_VOLUME: f32 = 0.8;

/// A station the player can start.
#[derive(Debug, Clone, PartialEq)]
pub struct Playable {
    pub id: String,
    pub name: String,
    pub url: String,
    pub genre: Option<String>,
    /// Known for a station of the catalog only.
    pub homepage: Option<String>,
}

impl From<&Favorite> for Playable {
    fn from(f: &Favorite) -> Self {
        Self {
            id: f.station_id.clone(),
            name: f.name.clone(),
            url: f.stream_url.clone(),
            genre: f.genre.clone(),
            homepage: None,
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
            homepage: s.homepage.clone(),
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
            homepage: None,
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

/// A picture for the player: the cover of the track on air, or the station's logo.
#[derive(Debug, Clone, PartialEq)]
pub struct Art {
    /// A web address, or a `data:` one.
    pub url: Arc<str>,
    pub logo: bool,
}

/// What the window shows.
#[derive(Debug, Clone)]
pub struct View {
    pub state: PlayerState,
    pub now_playing: NowPlaying,
    pub station: Option<Playable>,
    pub favorites: Vec<Favorite>,
    /// The stations the user added by their address.
    pub personal: Vec<PersonalStation>,
    /// The curated lists, by title.
    pub lists: Arc<[CuratedList]>,
    /// The IDs of those marked as favorites, in the order they were marked.
    favorite_lists: Vec<String>,
    /// *Surprise me* is looking for a station that plays.
    pub surprising: bool,
    /// The names the user gave stations, by ID ([`View::shown`]).
    names: HashMap<String, String>,
    /// Where the titles come from.
    pub titles: TitleStatus,
    /// What became of the recipe just saved.
    pub recipe_notice: Option<Arc<RecipeNotice>>,
    pub volume: f32,
    pub muted: bool,
    /// The last command that failed, until the next station.
    pub error: Option<String>,
    /// Favorites passed over by Next / Previous on the way to the station on air.
    pub skipped: Vec<Skipped>,
    /// The favorite that just failed because the catalog lost it (its ID).
    gone: Option<String>,
    /// The notice about listens reported to the catalog, until it is answered.
    pub click_notice: bool,
    /// What the settings page shows.
    pub prefs: Prefs,
    /// The last track logged: the one on air, when its title is the one announced.
    pub latest: Option<HistoryEntry>,
    /// The title the core found a picture for, and that picture.
    cover: (Option<String>, Option<Art>),
    /// The donation page of the station on air.
    pub donation: Option<DonationLink>,
    /// When the next track starts: the date the station gives, and the time on the local clock.
    next_clock: Option<(String, String)>,
    /// Moves on when the history or the likes change.
    pub history: u32,
    /// Moves on when a `soundfolk://` link is opened ([`Player::take_link`]).
    pub links: u32,
    /// The mini player has its small size.
    pub compact: bool,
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

    /// Artist and title on air: apart from the source when it gives them that way, else as the
    /// history split them. A title that was not logged (a jingle) is whole, and one that only
    /// repeats the station's name is no track (`onAirTrack.ts`).
    pub fn on_air(&self) -> Option<ParsedTitle> {
        let raw = self.now_playing.title.as_ref()?;
        let (artist, title) = match (&self.now_playing.track, self.track_on_air()) {
            (Some(track), _) => (track.artist.clone(), &track.title),
            (None, Some(logged)) => (logged.artist.clone(), &logged.title),
            (None, None) => (None, raw),
        };
        let plain = |name: &str| name.trim().to_lowercase();
        let station = self.station_name().map(|name| plain(&name));
        (station != Some(plain(title))).then(|| ParsedTitle {
            artist,
            title: title.clone(),
        })
    }

    /// The picture of the player, `Some(None)` when there is none. `None` between a new title and
    /// its picture: the one shown stays.
    pub fn art(&self) -> Option<Option<Art>> {
        let (title, art) = &self.cover;
        (*title == self.now_playing.title).then(|| art.clone())
    }

    /// "Up next at 10:00: Air - Sexy Boy".
    pub fn up_next(&self) -> Option<String> {
        let next = self.now_playing.next.as_ref()?;
        let clock = self.next_clock.as_ref();
        let clock = clock.filter(|(date, _)| Some(date) == next.started_at.as_ref());
        let at = clock.map_or(String::new(), |(_, clock)| format!(" at {clock}"));
        let artist = next.artist.as_ref();
        let artist = artist.map_or(String::new(), |artist| format!("{artist} - "));
        Some(format!("Up next{at}: {artist}{}", next.title))
    }

    /// Another station starts: nothing of what the last one played stays.
    fn tune(&mut self, station: Playable) {
        if self.station.as_ref().is_none_or(|s| s.id != station.id) {
            self.now_playing = NowPlaying::default();
            self.donation = None;
            // A logo told without a title stays: the core says nothing when the next station has
            // the same one.
            if self.cover.0.is_some() {
                self.cover = (None, None);
            }
        }
        self.station = Some(station);
    }

    /// The favorite to offer for removal, under the error of a station the catalog lost.
    pub fn gone_favorite(&self) -> Option<&str> {
        let failed = self.error.is_some() || matches!(self.state, PlayerState::Error(_));
        let gone = self.gone.as_deref()?;
        (failed && self.is_favorite(gone)).then_some(gone)
    }

    /// Takes in what the core announces.
    fn hear(&mut self, event: Event) {
        match event {
            Event::PlayerState(state) => {
                if !matches!(state, PlayerState::Error(_)) {
                    self.gone = None;
                }
                self.state = state;
            }
            Event::FavoriteGone(id) => self.gone = Some(id),
            Event::NowPlaying(now) => self.now_playing = now,
            Event::Cover(Cover { title, url, logo }) => {
                let art = url.map(|url| Art {
                    url: url.into(),
                    logo,
                });
                self.cover = (title, art);
            }
            Event::Muted(muted) => self.muted = muted,
            Event::Station(change) => {
                self.tune(Playable {
                    id: change.id,
                    name: change.name,
                    url: change.url,
                    genre: change.genre,
                    homepage: None,
                });
                self.click_notice |= change.show_click_notice;
                self.skipped = change.skipped;
                self.error = None;
            }
            Event::TitleStatus(status) => self.titles = status,
            Event::RecipeNotice(notice) => self.recipe_notice = Some(Arc::new(notice)),
            Event::ShareOpened(()) => self.links += 1,
            // Not for this app: updates…
            _ => {}
        }
    }
}

pub struct Player {
    app: App,
    /// Never locked while calling the core: its listeners take it too.
    view: watch::Sender<View>,
    /// Pressed while nothing in the page has the focus.
    shortcuts: broadcast::Sender<Shortcut>,
    discovery: lists::Discovery,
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
        personal: Vec::new(),
        lists: Arc::new([]),
        favorite_lists: Vec::new(),
        surprising: false,
        names: HashMap::new(),
        titles: TitleStatus::default(),
        recipe_notice: None,
        volume: FIRST_VOLUME,
        muted: false,
        error: None,
        skipped: Vec::new(),
        gone: None,
        click_notice: false,
        prefs: Prefs::default(),
        latest: None,
        cover: (None, None),
        donation: None,
        next_clock: None,
        history: 0,
        links: 0,
        compact: false,
        theme: Theme::System,
        desktop_light: false,
        keyboard: false,
    })
}

/// An event of the core, from any thread.
pub fn hear(view: &watch::Sender<View>, event: Event) {
    let titled = matches!(event, Event::NowPlaying(_));
    let favorites = matches!(event, Event::FavoritesChanged(()));
    let recipe = matches!(event, Event::RecipeNotice(_));
    let donation = matches!(event, Event::Station(_) | Event::DonationsUpdated(()));
    let lists = matches!(event, Event::ListsUpdated(()));
    view.send_modify(|v| v.hear(event));
    let Some(player) = PLAYER.get() else { return };
    if titled {
        // The journal logs a title before it is announced.
        player.run(Player::read_latest);
        player.run(Player::read_next_clock);
    } else if favorites {
        player.run(Player::read_favorites);
    } else if recipe {
        player.time_notice();
        player.run(Player::read_recipes);
    } else if lists {
        player.read_lists();
    } else if donation {
        player.run(|player| {
            player.read_donation();
            Ok(())
        });
    }
}

/// Starts the services, with the volume, the favorites, the station and the theme of the last run.
pub fn start(app: &App, view: watch::Sender<View>) -> AppResult<()> {
    let player = Arc::new(Player {
        app: app.clone(),
        view,
        shortcuts: broadcast::Sender::new(8),
        discovery: lists::Discovery::default(),
    });
    PLAYER
        .set(player.clone())
        .map_err(|_| "the player is already started".to_owned())?;
    startup::start(app).map_err(|e| e.to_string())?;

    let db = app.db();
    let level = state::runtime().block_on(volume::saved(db))?;
    let level = level.unwrap_or(FIRST_VOLUME);
    volume::set_level(app, level)?;
    let theme = Theme::saved(db.text(settings::THEME)?.as_deref());
    let desktop_light = db.flag(settings::DESKTOP_LIGHT)?;
    player.view.send_modify(|v| {
        v.volume = level;
        v.station = app.player().station().map(Playable::from);
        v.theme = theme;
        v.desktop_light = desktop_light;
    });
    player.read_donation();
    player.read_favorites()?;
    player.read_personal()?;
    player.read_names()?;
    player.read_lists();
    player.read_favorite_lists()?;
    player.read_prefs()?;
    player.read_compact()?;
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

    /// Shows a failure in the player.
    pub fn failed(&self, error: String) {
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

    fn read_next_clock(&self) -> AppResult<()> {
        let next = self.view.borrow().now_playing.next.clone();
        let Some(date) = next.and_then(|next| next.started_at) else {
            return Ok(());
        };
        let time = self.app.db().local_times([date.as_str()])?.pop().flatten();
        let clock = time.map(|time| (date, time.clock));
        self.view.send_modify(|v| v.next_clock = clock);
        Ok(())
    }

    /// Reads a list kept in memory.
    fn read_donation(&self) {
        let Some(Playable { id, url, .. }) = self.view.borrow().station.clone() else {
            return;
        };
        let link = self.app.donations().find(Some(&id), &url);
        self.view.send_modify(|v| {
            // Another station may have started meanwhile.
            if v.station.as_ref().is_some_and(|s| s.id == id) {
                v.donation = link;
            }
        });
    }

    pub fn set_keyboard(&self, keyboard: bool) {
        self.view.send_if_modified(|v| {
            let changed = v.keyboard != keyboard;
            v.keyboard = keyboard;
            changed
        });
    }

    /// A shortcut the page did not get.
    pub fn press(&self, shortcut: Shortcut) {
        // No window listens any more: it is closing.
        let _ = self.shortcuts.send(shortcut);
    }

    pub fn shortcuts(&self) -> broadcast::Receiver<Shortcut> {
        self.shortcuts.subscribe()
    }

    // ── Listening ──────────────────────────────────────────────────────────

    pub fn play(self: &Arc<Self>, station: Playable) {
        self.show(&station);
        self.run(move |player| player.start(station));
    }

    /// Puts a station in the player, before it starts.
    fn show(&self, station: &Playable) {
        self.view.send_modify(|v| {
            v.tune(station.clone());
            v.skipped.clear();
            v.error = None;
        });
        self.read_donation();
    }

    fn start(&self, station: Playable) -> AppResult<()> {
        let Playable { id, name, url, .. } = station;
        let outcome = start_station(&self.app, url, Some(id), Some(name))?;
        self.view
            .send_modify(|v| v.click_notice |= outcome.show_click_notice);
        Ok(())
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

    pub fn remove_favorite(self: &Arc<Self>, id: String) {
        self.run(move |player| {
            player.app.db().remove_favorite(&id)?;
            player.favorites_changed()
        });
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
            player.favorites_changed()
        });
    }

    /// The favorites were changed here: shown in the window and counted by the icon's menu.
    fn favorites_changed(&self) -> AppResult<()> {
        self.read_favorites()?;
        tray::show_favorites(&self.app, self.view.borrow().favorites.len());
        Ok(())
    }

    /// Answers "Remove it from your favorites?", about a favorite gone from the catalog.
    pub fn answer_gone_favorite(self: &Arc<Self>, remove: bool) {
        let mut gone = None;
        self.view.send_modify(|v| gone = v.gone.take());
        if let (true, Some(id)) = (remove, gone) {
            self.run(move |player| {
                player.app.db().remove_favorite(&id)?;
                player.favorites_changed()
            });
        }
    }

    pub fn volume(&self) -> f32 {
        self.view.borrow().volume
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

    /// Opens a web address in the browser. Ends with the command that opens it, which may last as
    /// long as the browser.
    pub async fn open_link(&self, url: String) -> Result<(), String> {
        let (tell, failure) = oneshot::channel();
        // On the app's runtime: the window's tasks, which call this, have none.
        let started = state::spawn_blocking(move || {
            host::open_link(&url, move |e| {
                tracing::warn!("link not opened: {e}");
                // Nobody listens any more: what showed the link is closed.
                let _ = tell.send(e);
            })
        });
        let started = started.await.map_err(|e| e.to_string());
        let outcome = match started.and_then(|started| started) {
            // Dropped without a word once it is opened.
            Ok(()) => failure.await.map_or(Ok(()), Err),
            failed => failed,
        };
        outcome.map_err(|e| format!("The link could not be opened: {e}"))
    }

    /// Opens the donation page of the station on air.
    pub fn donate(self: &Arc<Self>) {
        let Some(link) = self.view.borrow().donation.clone() else {
            return;
        };
        let player = self.clone();
        state::spawn(async move {
            if let Err(e) = player.open_link(link.url).await {
                player.failed(e);
            }
        });
    }

    /// The picture at `url`, as a `data:` address. On the app's runtime only.
    pub async fn inline(&self, url: &str) -> Result<String, String> {
        self.app.covers().inline(url).await
    }

    /// The image the user chose as a station's logo, as a `data:` address.
    pub async fn chosen_logo(&self, id: String) -> Option<String> {
        let covers = self.app.covers().clone();
        // On the app's runtime: the window's tasks, which call this, have none.
        let read = state::spawn_blocking(move || covers.chosen_logo(&id)).await;
        read.unwrap_or_else(|e| {
            tracing::warn!("logo not read: {e}");
            None
        })
    }

    // ── History ────────────────────────────────────────────────────────────

    /// The last tracks heard or liked, newest first, narrowed by `text`.
    pub async fn history(&self, kind: Kind, text: String) -> Result<Vec<Track>, String> {
        let read = state::with_db(self.app.db(), move |db| Ok(Track::read(db, kind, &text)?));
        read.await.map_err(|e| e.to_string())
    }

    /// The figures of the last `days` days, or of all time.
    pub async fn stats(&self, days: Option<u32>) -> Result<Stats, String> {
        let db = self.app.db().clone();
        stations::done(async move { state::with_db(&db, move |db| Ok(db.stats(days)?)).await })
            .await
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
        Ok(format!(
            "{} saved to Downloads: {}",
            tracks(file.count),
            file.file_name
        ))
    }

    // ── Settings ───────────────────────────────────────────────────────────

    pub fn set_theme(self: &Arc<Self>, theme: Theme) {
        self.view.send_modify(|v| v.theme = theme);
        self.run(move |player| Ok(player.app.db().set_text(settings::THEME, theme.text())?));
    }

    pub fn hide_click_notice(&self) {
        self.view.send_modify(|v| v.click_notice = false);
    }
}

#[cfg(test)]
mod tests {
    use soundfolk_core::audio::TrackInfo;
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

    fn titled(title: &str, track: Option<(&str, &str)>) -> Event {
        Event::NowPlaying(NowPlaying {
            title: Some(title.into()),
            track: track.map(|(artist, title)| TrackInfo {
                artist: Some(artist.into()),
                title: title.into(),
                started_at: None,
                duration_secs: None,
                cover: None,
            }),
            ..NowPlaying::default()
        })
    }

    #[test]
    fn the_track_on_air_is_split_by_its_source_or_by_the_history() {
        let shown = |view: &View| view.on_air().map(|t| (t.artist, t.title));
        let split = |artist: &str, title: &str| Some((Some(artist.into()), title.into()));
        let mut view = view();
        view.hear(change("fip", false));
        assert_eq!(shown(&view), None);
        view.hear(titled("Air - Sexy Boy", Some(("Air", "Sexy Boy (live)"))));
        assert_eq!(shown(&view), split("Air", "Sexy Boy (live)"));
        // Not logged (a jingle): whole.
        view.hear(titled("Jingle - Promo", None));
        assert_eq!(shown(&view), Some((None, "Jingle - Promo".into())));
        let db = Database::open_in_memory().unwrap();
        db.log_track("fip", Some("FIP"), "Jingle - Promo", true)
            .unwrap();
        view.latest = db.recent_history(1, None).unwrap().pop();
        assert_eq!(shown(&view), split("Jingle", "Promo"));
    }

    #[test]
    fn a_title_that_repeats_the_station_is_no_track() {
        let mut view = view();
        view.hear(change("fip", false));
        view.hear(titled(" fip ", None));
        assert!(view.on_air().is_none());
        view.hear(titled("x", Some(("FIP", "Fip"))));
        assert!(view.on_air().is_none());
    }

    #[test]
    fn a_favorite_gone_from_the_catalog_is_offered_for_removal() {
        let mut view = view();
        view.favorites = vec![Favorite {
            station_id: "fip".into(),
            name: "FIP".into(),
            stream_url: String::new(),
            genre: None,
            added_at: None,
        }];
        view.hear(Event::PlayerState(PlayerState::Error("404".into())));
        assert_eq!(view.gone_favorite(), None);
        view.hear(Event::FavoriteGone("fip".into()));
        assert_eq!(view.gone_favorite(), Some("fip"));
        // Another station plays: nothing to ask any more, nor when it fails in turn.
        view.hear(Event::PlayerState(PlayerState::Connecting));
        view.hear(Event::PlayerState(PlayerState::Error("404".into())));
        assert_eq!(view.gone_favorite(), None);
        // Removed meanwhile, with its star.
        view.hear(Event::FavoriteGone("fip".into()));
        view.favorites.clear();
        assert_eq!(view.gone_favorite(), None);
    }

    fn cover(title: Option<&str>, url: Option<&str>, logo: bool) -> Event {
        Event::Cover(Cover {
            title: title.map(Into::into),
            url: url.map(Into::into),
            logo,
        })
    }

    #[test]
    fn the_cover_is_for_the_title_on_air() {
        let art = |url: &str, logo| {
            Some(Some(Art {
                url: url.into(),
                logo,
            }))
        };
        let mut view = view();
        assert_eq!(view.art(), Some(None));
        view.hear(change("fip", false));
        view.hear(cover(None, Some("data:image/png;base64,AA"), true));
        assert_eq!(view.art(), art("data:image/png;base64,AA", true));
        // The cover is told before its title: what is shown stays meanwhile.
        view.hear(cover(
            Some("Air - Sexy Boy"),
            Some("https://a.org/c.jpg"),
            false,
        ));
        assert_eq!(view.art(), None);
        view.hear(titled("Air - Sexy Boy", None));
        assert_eq!(view.art(), art("https://a.org/c.jpg", false));
        view.hear(cover(Some("Air - Sexy Boy"), None, false));
        assert_eq!(view.art(), Some(None));
    }

    #[test]
    fn a_new_station_never_shows_what_the_last_one_played() {
        let mut view = view();
        view.hear(change("fip", false));
        view.hear(cover(
            Some("Air - Sexy Boy"),
            Some("https://a.org/c"),
            false,
        ));
        view.hear(titled("Air - Sexy Boy", None));
        // The same one again: nothing changes.
        view.hear(change("fip", false));
        assert!(view.on_air().is_some() && view.art() != Some(None));
        view.hear(change("nova", false));
        assert!(view.on_air().is_none() && view.up_next().is_none());
        assert_eq!(view.art(), Some(None));
        // Told for the new station before the old title is cleared.
        view.hear(cover(
            Some("Air - Sexy Boy"),
            Some("https://a.org/c"),
            false,
        ));
        assert_eq!(view.art(), None);
        // The core does not tell a logo again when the next station has the same.
        view.hear(cover(None, Some("data:image/png;base64,AA"), true));
        view.hear(change("fip", false));
        assert!(view.art().flatten().is_some_and(|art| art.logo));
    }

    #[test]
    fn the_next_track_comes_with_its_time() {
        let next = |artist: Option<&str>, started_at: Option<&str>| {
            Event::NowPlaying(NowPlaying {
                next: Some(TrackInfo {
                    artist: artist.map(Into::into),
                    title: "Sexy Boy".into(),
                    started_at: started_at.map(Into::into),
                    duration_secs: None,
                    cover: None,
                }),
                ..NowPlaying::default()
            })
        };
        let mut view = view();
        assert_eq!(view.up_next(), None);
        view.hear(next(None, None));
        assert_eq!(view.up_next().as_deref(), Some("Up next: Sexy Boy"));
        let at = "2027-01-02T10:00:00+01:00";
        view.hear(next(Some("Air"), Some(at)));
        // Its time is not read yet.
        assert_eq!(view.up_next().as_deref(), Some("Up next: Air - Sexy Boy"));
        view.next_clock = Some((at.into(), "10:00".into()));
        assert_eq!(
            view.up_next().as_deref(),
            Some("Up next at 10:00: Air - Sexy Boy")
        );
        // That of another track.
        view.hear(next(Some("Air"), Some("2027-01-02T10:04:00+01:00")));
        assert_eq!(view.up_next().as_deref(), Some("Up next: Air - Sexy Boy"));
    }
}

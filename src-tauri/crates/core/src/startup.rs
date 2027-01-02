// SPDX-License-Identifier: MPL-2.0
//! Starting and ending the app, whatever draws it: [`open`] the database, [`start`] the services,
//! then the toolkit opens its icon and its windows; [`end`] when it quits.

use std::sync::{Arc, Mutex};

use crate::app::{App, Host, Paths};
use crate::audio::{DesktopAudioEngine, NowPlaying};
use crate::catalog::radio_browser::RadioBrowser;
use crate::covers::{self, Covers};
use crate::db::{self, Database};
use crate::error::{AppResult, IoContext};
use crate::events::Event;
use crate::media_controls::{self, SystemMedia};
use crate::musicbrainz::{self, MusicBrainz};
use crate::notifications::TrackNotifications;
use crate::now_playing::{WebEvent, WebTitles};
use crate::player::{self, AudioState, OnAir};
use crate::{
    curated_lists, donations, favorite_repair, listening, recipe_list, recipes, tray, volume,
};

/// Opens the database in the data folder (created if needed). Nothing runs yet: the app can be
/// handed what came with its launch, a link for instance.
pub fn open(host: Box<dyn Host>, paths: Paths) -> AppResult<App> {
    let data_dir = paths.data.as_ref();
    let data_dir = data_dir.ok_or_else(|| "no folder for the app's data".to_owned())?;
    std::fs::create_dir_all(data_dir).at(data_dir)?;
    let db = Database::open(data_dir.join("soundfolk.db"))?;
    db.reparse_history_in_background();
    Ok(App::new(host, paths, db, Arc::new(RadioBrowser::default())))
}

/// Starts every service. Called once, from the main thread (see [`SystemMedia::new`]).
pub fn start(app: &App) -> std::io::Result<()> {
    // The last station is in the player from launch: Play (window, tray, media keys) starts it.
    let on_air = Arc::new(Mutex::new(player::saved_station(app.db())));

    let media = Arc::new(SystemMedia::new(app.clone()));
    let musicbrainz = MusicBrainz::new()
        .map(Arc::new)
        .inspect_err(|e| tracing::warn!("MusicBrainz lookups disabled: {e}"))
        .ok();
    app.set_covers(Covers::new(app.clone(), musicbrainz.clone(), media.clone()));
    app.set_notifications(TrackNotifications::new(app, covers::app_icon_file(app)));
    start_web_titles(app);
    donations::start(app.clone());
    curated_lists::start(app.clone());
    start_player(app, on_air, media)?;
    if let Some(mb) = musicbrainz {
        musicbrainz::spawn_worker(app.db().clone(), mb, app.identify().clone());
    }
    tray::show_launch_state(app);
    Ok(())
}

/// What the services save when the app ends. Uses the database: not on an async worker.
pub fn end(app: &App) {
    if let Err(e) = app.db().end_session() {
        tracing::warn!("listening session not closed: {e}");
    }
}

/// The web titles (station recipes): the bundled and local recipes, the recipe list kept up to
/// date in the background, and their events sent to the window.
fn start_web_titles(app: &App) {
    let local_recipes = app.paths().config.as_ref().map(|dir| dir.join("recipes"));
    let events = app.clone();
    let web_titles = Arc::new(WebTitles::new(
        Arc::new(recipes::Recipes::new(local_recipes)),
        // A setting that cannot be read takes its default, as Constant volume does: it
        // is no reason not to start.
        app.db().flag(db::settings::WEB_TITLES).unwrap_or_else(|e| {
            tracing::warn!("web titles setting not read: {e}");
            true
        }),
        Box::new(move |event| {
            events.emit(match event {
                WebEvent::Status(status) => Event::TitleStatus(status),
                WebEvent::Notice(notice) => Event::RecipeNotice(notice),
            })
        }),
    ));
    app.set_web_titles(web_titles.clone());
    let cache = app.paths().cache.as_ref();
    recipe_list::start(web_titles, cache.map(|dir| dir.join("recipes")));
}

/// The audio engine, and everything that follows its state: favorite repair, media controls,
/// listening journal, click counting, then the tray and the windows
/// ([`App::emit`]).
fn start_player(
    app: &App,
    on_air: Arc<Mutex<Option<OnAir>>>,
    media: Arc<SystemMedia>,
) -> std::io::Result<()> {
    let journal = listening::Journal::start(app.clone(), on_air.clone())?;
    let state_journal = journal.clone();
    let services = app.clone();
    let engine = DesktopAudioEngine::new(
        Arc::new(move |state| {
            let state = favorite_repair::on_state(&services, state);
            let state = media_controls::on_state(&services, state);
            state_journal.state(&state);
            player::schedule_click(&services, &state);
            media.show_state(&state);
            services.emit(Event::PlayerState(state));
        }),
        // Logged, then announced, on the `listening` thread: never waits here.
        Arc::new(move |now_playing: NowPlaying| journal.title(now_playing)),
        app.web_titles().clone(),
    );
    engine.set_normalize(volume::constant_volume(app.db()));
    engine.set_level_memory(Arc::new(app.db().clone()));
    app.set_player(AudioState::new(engine, on_air));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing;

    /// Ends the app and waits for its database to be closed.
    fn close(app: App) {
        let db = app.db().clone();
        drop(app);
        db.close();
    }

    #[test]
    fn the_database_is_opened_in_a_new_data_folder() {
        let root = std::env::temp_dir().join(format!("soundfolk-open-{}", std::process::id()));
        let paths = Paths {
            data: Some(root.join("data")),
            ..Paths::default()
        };
        let app = open(testing::host(), paths.clone()).unwrap();
        app.db().set_text(db::settings::VOLUME, "0.5").unwrap();
        close(app);
        let app = open(testing::host(), paths).unwrap();
        let volume = app.db().text(db::settings::VOLUME).unwrap();
        assert_eq!(volume.as_deref(), Some("0.5"));
        close(app);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn without_a_data_folder_the_app_does_not_open() {
        assert!(open(testing::host(), Paths::default()).is_err());
    }
}

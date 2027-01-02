// SPDX-License-Identifier: MPL-2.0
//! The listener's side of the stations: their own ones, the names and logos given, the order of the
//! favorites, and the recipes that read the titles.

use std::sync::Arc;
use std::time::Duration;

use soundfolk_core::audio::TrackInfo;
use soundfolk_core::catalog::Station;
use soundfolk_core::curated_lists::{MyList, export_mine};
use soundfolk_core::db::PersonalStation;
use soundfolk_core::error::AppResult;
use soundfolk_core::now_playing::{RecipeNotice, RecipeTest};
use soundfolk_core::player::catalog_ref;
use soundfolk_core::recipes::PreparedShare;
use soundfolk_core::{state, stations, volume};

use super::{Playable, Player, View};
use crate::host;
use crate::ui::station_text::{file_name, stations as counted, utc};

/// How long the notice of a recipe that works stays.
const NOTICE: Duration = Duration::from_secs(10);

impl From<&PersonalStation> for Playable {
    fn from(s: &PersonalStation) -> Self {
        Self {
            id: s.station_id.clone(),
            name: s.name.clone(),
            url: s.stream_url.clone(),
            genre: s.genre.clone(),
            homepage: None,
        }
    }
}

/// What a test reading of a recipe found.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reading {
    pub lines: Vec<(&'static str, String)>,
    pub error: Option<String>,
}

impl Reading {
    /// `clocks`: when the track on air and the next one start, on the local clock.
    fn new(test: RecipeTest, clocks: [Option<String>; 2]) -> Self {
        let track = |t: &TrackInfo| match &t.artist {
            Some(artist) => format!("{artist} - {}", t.title),
            None => t.title.clone(),
        };
        let mut lines = Vec::new();
        if let Some(on_air) = &test.track {
            let [started, next_at] = clocks;
            let next = test.next.as_ref().map(|next| {
                let at = next_at.map_or(String::new(), |at| format!(" at {at}"));
                track(next) + &at
            });
            lines = [
                ("Reads", Some(track(on_air))),
                ("Started", started),
                ("Next", next),
                ("Show", test.show),
                ("Page time", test.utc_offset_minutes.map(utc)),
            ]
            .into_iter()
            .filter_map(|(label, text)| Some((label, text?)))
            .collect();
        }
        Self {
            lines,
            error: test.error,
        }
    }
}

impl View {
    /// The name a station is shown under: the one the user gave it, or its own.
    pub fn shown(&self, id: &str, own: &str) -> String {
        self.names.get(id).map_or(own, String::as_str).to_owned()
    }

    /// The name of the station in the player.
    pub fn station_name(&self) -> Option<String> {
        self.station.as_ref().map(|s| self.shown(&s.id, &s.name))
    }

    /// The user's own stations with this text in their name, given or not.
    pub fn personal_named(&self, text: &str) -> Vec<Playable> {
        let text = text.trim().to_lowercase();
        let named = |name: &str| !text.is_empty() && name.to_lowercase().contains(&text);
        let found = self
            .personal
            .iter()
            .filter(|s| named(&s.name) || named(&self.shown(&s.station_id, &s.name)));
        found.map(Playable::from).collect()
    }

    /// The favorites in this order; those it does not name stay last.
    fn order_favorites(&mut self, ids: &[String]) {
        let place = |id: &String| ids.iter().position(|i| i == id).unwrap_or(ids.len());
        self.favorites.sort_by_key(|f| place(&f.station_id));
    }
}

/// Runs `task` on the app's runtime: the window's tasks, which wait for it, have none. It goes on
/// if they no longer do.
pub(super) async fn done<T: Send + 'static>(
    task: impl Future<Output = AppResult<T>> + Send + 'static,
) -> Result<T, String> {
    let done = state::spawn(task).await.map_err(|e| e.to_string())?;
    done.map_err(|e| e.to_string())
}

impl Player {
    pub(super) fn read_names(&self) -> AppResult<()> {
        let names = self.app.db().station_names()?;
        self.view.send_modify(|v| v.names = names);
        Ok(())
    }

    pub(super) fn read_personal(&self) -> AppResult<()> {
        let personal = self.app.db().list_personal_stations()?;
        self.view.send_modify(|v| v.personal = personal);
        Ok(())
    }

    // ── Names, logos ───────────────────────────────────────────────────────

    /// Shows a station under another name; a blank one gives it back its own.
    pub fn rename(self: &Arc<Self>, id: String, name: String) {
        self.run(move |player| {
            stations::rename(&player.app, &id, Some(&name))?;
            player.read_names()?;
            // The history and the likes show it too.
            player.view.send_modify(|v| v.history += 1);
            Ok(())
        });
    }

    /// Gives a station back its own logo.
    pub async fn clear_logo(&self, id: String) -> Result<(), String> {
        let covers = self.app.covers().clone();
        let cleared = state::blocking(move || Ok(covers.choose_logo(&id, None)?));
        done(cleared).await.map(|_| ())
    }

    // ── My stations, favorites ─────────────────────────────────────────────

    /// Adds a station once its stream is tested, which takes a few seconds. One received in a link
    /// may only reach public addresses.
    pub async fn add_personal(
        self: &Arc<Self>,
        url: String,
        name: String,
        from_link: bool,
    ) -> Result<Playable, String> {
        let player = self.clone();
        done(async move {
            let added = stations::add_personal(player.app.db(), &url, &name, from_link).await?;
            state::blocking(move || player.read_personal()).await?;
            Ok(Playable::from(&added))
        })
        .await
    }

    /// Removes one of the user's stations, from the favorites too.
    pub fn remove_personal(self: &Arc<Self>, id: String) {
        self.run(move |player| {
            player.app.db().remove_personal_station(&id)?;
            player.read_personal()?;
            if player.app.db().remove_favorite(&id)? {
                player.favorites_changed()?;
            }
            Ok(())
        });
    }

    /// Shown at once, and taken back if it cannot be saved.
    pub fn reorder_favorites(self: &Arc<Self>, ids: Vec<String>) {
        self.view.send_modify(|v| v.order_favorites(&ids));
        self.run(move |player| {
            let saved = player.app.db().reorder_favorites(&ids);
            player.read_favorites()?;
            Ok(saved?)
        });
    }

    /// Saves the favorites or the user's stations as an M3U playlist. Returns what to say.
    pub async fn export_stations(&self, list: MyList) -> Result<String, String> {
        let app = self.app.clone();
        let file = done(async move { export_mine(&app, list).await }).await?;
        Ok(format!(
            "{} saved to Downloads: {}",
            counted(file.count),
            file.file_name
        ))
    }

    // ── Details ────────────────────────────────────────────────────────────

    /// A station as the catalog has it. `None` too when it does not answer: the sheet then shows
    /// what the player knows.
    pub async fn catalog_station(&self, id: String) -> Option<Station> {
        self.find_station(id).await.unwrap_or_else(|e| {
            tracing::warn!("station details not read: {e}");
            None
        })
    }

    /// The gain *Constant volume* applies to the station playing, in dB, after this delay.
    pub async fn level(&self, delay: Duration) -> Option<i32> {
        let app = self.app.clone();
        let read = done(async move {
            tokio::time::sleep(delay).await;
            state::blocking(move || Ok(volume::level_adjustment(&app))).await
        });
        read.await.unwrap_or_else(|e| {
            tracing::warn!("level not read: {e}");
            None
        })
    }

    // ── Recipes ────────────────────────────────────────────────────────────

    /// Picks up the recipes saved since: the window gets the focus back, maybe from the editor.
    pub fn reload_recipes(self: &Arc<Self>) {
        self.run(|player| {
            player.app.web_titles().reload_recipes();
            Ok(())
        });
    }

    /// Opens the recipe of this station in the user's editor. Returns its file's name.
    pub async fn edit_recipe(self: &Arc<Self>, station: Playable) -> Result<String, String> {
        let player = self.clone();
        done(state::blocking(move || {
            let Playable { id, url, name, .. } = station;
            let path = player.app.web_titles().file_to_edit(
                &catalog_ref(Some(id)),
                &url,
                Some(&name),
                station.homepage.as_deref(),
            )?;
            let told = player.clone();
            // Not waited for: it may last as long as the editor.
            host::open_file(&path, move |e| {
                told.failed(format!("The recipe could not be opened: {e}"));
            })?;
            Ok(file_name(&path.display().to_string()))
        }))
        .await
    }

    /// Reads the page of this station's recipe now.
    pub async fn test_recipe(&self, station: Playable) -> Result<Reading, String> {
        let app = self.app.clone();
        done(async move {
            let titles = app.web_titles().clone();
            let reloaded = titles.clone();
            state::blocking(move || {
                reloaded.reload_recipes();
                Ok(())
            })
            .await?;
            let station_ref = catalog_ref(Some(station.id));
            let test = titles.test(&station_ref, &station.url).await;
            state::with_db(app.db(), move |db| {
                let date = |track: &Option<TrackInfo>| track.as_ref()?.started_at.clone();
                let dates = [date(&test.track), date(&test.next)];
                let read =
                    db.local_times(dates.iter().map(|d| d.as_deref().unwrap_or_default()))?;
                let mut clocks = read.into_iter().map(|at| at.map(|at| at.clock));
                let clocks = [(); 2].map(|()| clocks.next().flatten());
                Ok(Reading::new(test, clocks))
            })
            .await
        })
        .await
    }

    /// Prepares this station's recipe for the shared list: the form to open, and what to paste in
    /// it.
    pub async fn share_recipe(&self, station: Playable) -> Result<PreparedShare, String> {
        let titles = self.app.web_titles().clone();
        done(async move {
            let id = catalog_ref(Some(station.id));
            let (_, prepared) = titles.prepare_share(&id, &station.url).await?;
            Ok(prepared)
        })
        .await
    }

    /// The notice of a recipe that works goes away by itself; an error stays until it is closed.
    pub(super) fn time_notice(self: &Arc<Self>) {
        let notice = self.view.borrow().recipe_notice.clone();
        let Some(notice) = notice.filter(|notice| notice.ok) else {
            return;
        };
        let player = self.clone();
        state::spawn(async move {
            tokio::time::sleep(NOTICE).await;
            player.dismiss_notice(Some(&notice));
        });
    }

    /// Closes the recipe notice; with `notice`, only if it is still that one.
    pub fn dismiss_notice(&self, notice: Option<&Arc<RecipeNotice>>) {
        self.view.send_if_modified(|v| {
            let shown = v.recipe_notice.as_ref();
            let close = shown.is_some_and(|shown| notice.is_none_or(|n| Arc::ptr_eq(shown, n)));
            if close {
                v.recipe_notice = None;
            }
            close
        });
    }
}

#[cfg(test)]
mod tests {
    use soundfolk_core::db::Favorite;

    use super::*;
    use crate::player::new_view;

    fn view() -> View {
        new_view().borrow().clone()
    }

    fn personal(id: &str, name: &str) -> PersonalStation {
        PersonalStation {
            station_id: id.into(),
            name: name.into(),
            stream_url: String::new(),
            genre: None,
        }
    }

    #[test]
    fn a_station_is_shown_under_the_name_it_was_given() {
        let mut view = view();
        view.station = Some(Playable::from(&personal("user:1", "FIP (128k MP3)")));
        assert_eq!(view.station_name().as_deref(), Some("FIP (128k MP3)"));
        view.names.insert("user:1".into(), "FIP".into());
        assert_eq!(view.station_name().as_deref(), Some("FIP"));
        assert_eq!(view.shown("user:2", "Nova"), "Nova");
        // A title that repeats the name given is no track either.
        view.now_playing.title = Some("fip".into());
        assert!(view.on_air().is_none());
    }

    #[test]
    fn my_stations_are_found_by_either_name() {
        let mut view = view();
        view.personal = vec![personal("user:1", "Studio"), personal("user:2", "Nova")];
        view.names.insert("user:1".into(), "My radio".into());
        let found = |text: &str| -> Vec<String> {
            let found = view.personal_named(text);
            found.into_iter().map(|s| s.id).collect()
        };
        assert_eq!(found("studio"), ["user:1"]);
        assert_eq!(found(" RADIO "), ["user:1"]);
        assert_eq!(found("o"), ["user:1", "user:2"]);
        assert!(found(" ").is_empty() && found("jazz").is_empty());
    }

    #[test]
    fn the_favorites_take_their_new_order() {
        let mut view = view();
        view.favorites = ["a", "b", "c", "d"]
            .map(|id| Favorite {
                station_id: id.into(),
                name: id.into(),
                stream_url: String::new(),
                genre: None,
                added_at: None,
            })
            .into();
        // One was added meanwhile, another removed.
        view.order_favorites(&["c", "x", "a", "b"].map(String::from));
        let ids: Vec<_> = view.favorites.iter().map(|f| &*f.station_id).collect();
        assert_eq!(ids, ["c", "a", "b", "d"]);
    }

    #[test]
    fn what_a_recipe_reads_is_said_line_by_line() {
        let track = |artist: Option<&str>, title: &str| TrackInfo {
            artist: artist.map(Into::into),
            title: title.into(),
            started_at: None,
            duration_secs: None,
            cover: None,
        };
        let test = RecipeTest {
            track: Some(track(Some("Air"), "Sexy Boy")),
            next: Some(track(None, "Porcelain")),
            utc_offset_minutes: Some(120),
            ..Default::default()
        };
        let said = |clocks| -> Vec<(&str, String)> { Reading::new(test.clone(), clocks).lines };
        assert_eq!(
            said([Some("10:00".into()), Some("10:04".into())]),
            [
                ("Reads", "Air - Sexy Boy".to_owned()),
                ("Started", "10:00".to_owned()),
                ("Next", "Porcelain at 10:04".to_owned()),
                ("Page time", "UTC+2".to_owned()),
            ]
        );
        assert_eq!(said([None, None])[1], ("Next", "Porcelain".to_owned()));
        let failed = RecipeTest {
            error: Some("No recipe matches this station.".into()),
            ..Default::default()
        };
        let failed = Reading::new(failed, [None, None]);
        assert!(failed.lines.is_empty() && failed.error.is_some());
    }
}

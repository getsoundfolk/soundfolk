// SPDX-License-Identifier: MPL-2.0
//! What others offer: the curated lists, and *Surprise me*.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use soundfolk_core::audio::PlayerState;
use soundfolk_core::catalog::Station;
use soundfolk_core::catalog::surprise::{self, Surprise, Trial, pick};
use soundfolk_core::curated_lists::{self, CuratedList, ListRef};
use soundfolk_core::media_controls::{Command, control};
use soundfolk_core::state;
use tokio::sync::OnceCell;

use super::stations::done;
use super::{AppResult, Playable, Player, View};
use crate::ui::station_text::stations as counted;

/// The stations of a list, asked once of the catalog.
type Asked = Arc<OnceCell<Arc<[Station]>>>;

#[derive(Default)]
pub(super) struct Discovery {
    /// By list, until new lists arrive.
    stations: Mutex<HashMap<String, Asked>>,
    /// Locked during a search.
    surprise: tokio::sync::Mutex<Surprise>,
}

impl View {
    pub fn list(&self, id: &str) -> Option<&CuratedList> {
        self.lists.iter().find(|l| l.id == id)
    }

    pub fn is_favorite_list(&self, id: &str) -> bool {
        self.favorite_lists.iter().any(|i| i == id)
    }

    /// The favorite lists still published, the last one marked first.
    pub fn favorite_lists(&self) -> Vec<CuratedList> {
        let ids = self.favorite_lists.iter().rev();
        ids.filter_map(|id| self.list(id)).cloned().collect()
    }

    /// What became of a station tried by *Surprise me*. `None` while it connects.
    fn trial(&self, id: &str) -> Option<Trial> {
        if self.station.as_ref().is_none_or(|s| s.id != id) {
            return Some(Trial::Left);
        }
        match self.state {
            PlayerState::Playing | PlayerState::Paused => Some(Trial::Heard),
            // Right after a start, the stream failed and the engine retries: the next station is
            // quicker.
            PlayerState::Error(_) | PlayerState::Reconnecting(_) => Some(Trial::Silent),
            PlayerState::Connecting => None,
            // Stopped by the listener.
            PlayerState::Idle => Some(Trial::Left),
        }
    }
}

impl Player {
    // ── Curated lists ──────────────────────────────────────────────────────

    /// Reads the lists, kept in memory. Their stations are asked again.
    pub(super) fn read_lists(&self) {
        let asked = &self.discovery.stations;
        asked.lock().unwrap_or_else(|e| e.into_inner()).clear();
        let lists = self.app.lists().by_title().into();
        self.view.send_modify(|v| v.lists = lists);
    }

    pub(super) fn read_favorite_lists(&self) -> AppResult<()> {
        let ids = state::runtime().block_on(curated_lists::favorites(self.app.db()))?;
        self.view.send_modify(|v| v.favorite_lists = ids);
        Ok(())
    }

    pub fn toggle_favorite_list(self: &Arc<Self>, id: String) {
        let player = self.clone();
        state::spawn(async move {
            let favorite = !player.view.borrow().is_favorite_list(&id);
            match curated_lists::set_favorite(player.app.db(), id, favorite).await {
                Ok(ids) => player.view.send_modify(|v| v.favorite_lists = ids),
                Err(e) => player.failed(e.to_string()),
            }
        });
    }

    /// The stations of a list as the catalog has them, in the curator's order.
    pub async fn list_stations(&self, id: String) -> Result<Arc<[Station]>, String> {
        let asked: Asked = {
            let asked = &self.discovery.stations;
            let mut asked = asked.lock().unwrap_or_else(|e| e.into_inner());
            asked.entry(id.clone()).or_default().clone()
        };
        let app = self.app.clone();
        done(async move {
            // A failure is not kept: the next one asks again.
            let found = asked.get_or_try_init(|| async {
                let found = curated_lists::stations(&app, &id).await?;
                AppResult::Ok(found.into())
            });
            Ok(found.await?.clone())
        })
        .await
    }

    /// The lists this station is in, by title.
    pub fn lists_of(&self, station: &Playable) -> Vec<ListRef> {
        let mut found = self
            .app
            .lists()
            .for_station(Some(&station.id), &station.url);
        let view = self.view.borrow();
        found.sort_by_key(|found| view.lists.iter().position(|l| l.id == found.id));
        found
    }

    /// Saves a list as an M3U playlist. Returns what to say.
    pub async fn export_list(&self, id: String) -> Result<String, String> {
        let app = self.app.clone();
        let file = done(async move { curated_lists::export(&app, &id).await }).await?;
        Ok(format!(
            "{} saved to Downloads: {}",
            counted(file.count),
            file.file_name
        ))
    }

    // ── Surprise me ────────────────────────────────────────────────────────

    /// Plays one of these at random, not the one in the player if there is another.
    pub fn surprise_from(self: &Arc<Self>, pool: &[Playable]) {
        let playing = self.view.borrow().station.as_ref().map(|s| s.id.clone());
        if let Some(station) = pick(pool, |s| Some(&s.id) == playing.as_ref()) {
            self.play(station.clone());
        }
    }

    /// Plays a random music station of the catalog that is actually heard. Those that are not are
    /// passed over silently. Choosing a station meanwhile stops the search.
    pub fn surprise(self: &Arc<Self>) {
        let player = self.clone();
        state::spawn(async move {
            // One search at a time.
            let Ok(mut surprise) = player.discovery.surprise.try_lock() else {
                return;
            };
            player.view.send_modify(|v| v.surprising = true);
            let start = player.view.borrow().station.as_ref().map(|s| s.id.clone());
            // The station the search left in the player.
            let left = Mutex::new(start.clone());
            let found = surprise.find(
                || surprise::draw(player.app.catalog().as_ref(), start.as_deref()),
                |station| {
                    let mut left = left.lock().unwrap_or_else(|e| e.into_inner());
                    let before = left.replace(station.id.clone());
                    player.try_station(Playable::from(&station), before)
                },
            );
            match found.await {
                Ok(true) => {}
                Ok(false) => {
                    player.run(|player| {
                        control(&player.app, Command::Stop);
                        Ok(())
                    });
                    player.failed("Nothing playable came up. Try Surprise me again.".into());
                }
                Err(e) => player.failed(e.to_string()),
            }
            player.view.send_modify(|v| v.surprising = false);
        });
    }

    /// Starts a station and waits until it is heard, unless the one in the player is no longer
    /// `before`: the listener chose another.
    async fn try_station(self: &Arc<Self>, station: Playable, before: Option<String>) -> Trial {
        let mut changes = self.watch();
        if changes.borrow().station.as_ref().map(|s| &s.id) != before.as_ref() {
            return Trial::Left;
        }
        let id = station.id.clone();
        self.show(&station);
        let player = self.clone();
        if let Err(e) = state::blocking(move || player.start(station)).await {
            tracing::info!("surprise passed over: {e}");
            return Trial::Silent;
        }
        let heard = changes.wait_for(|v| v.trial(&id).is_some());
        match tokio::time::timeout(surprise::WAIT, heard).await {
            Ok(Ok(view)) => view.trial(&id).unwrap_or(Trial::Silent),
            _ => Trial::Silent,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::player::new_view;
    use crate::ui::search::tests::station;

    fn view() -> View {
        new_view().borrow().clone()
    }

    #[test]
    fn the_favorite_lists_are_those_published_last_marked_first() {
        let mut view = view();
        view.lists = ["a", "b", "c"]
            .map(|id| CuratedList {
                id: id.into(),
                title: id.into(),
                description: String::new(),
                curators: Vec::new(),
                uses: Vec::new(),
                genres: Vec::new(),
                countries: Vec::new(),
                items: Vec::new(),
            })
            .into();
        view.favorite_lists = ["a", "gone", "c"].map(String::from).into();
        let shown: Vec<_> = view.favorite_lists().into_iter().map(|l| l.id).collect();
        assert_eq!(shown, ["c", "a"]);
        assert!(view.is_favorite_list("a") && !view.is_favorite_list("b"));
    }

    #[test]
    fn a_station_tried_is_heard_silent_or_left() {
        let mut view = view();
        view.station = Some(Playable::from(&station("a")));
        let mut trial = |state| {
            view.state = state;
            view.trial("a")
        };
        assert_eq!(trial(PlayerState::Connecting), None);
        assert_eq!(trial(PlayerState::Playing), Some(Trial::Heard));
        assert_eq!(trial(PlayerState::Error("404".into())), Some(Trial::Silent));
        assert_eq!(trial(PlayerState::Idle), Some(Trial::Left));
        // Another one was chosen.
        view.state = PlayerState::Playing;
        assert_eq!(view.trial("b"), Some(Trial::Left));
    }
}

// SPDX-License-Identifier: MPL-2.0
//! The settings page's side of the player: what it shows, and what it saves.

use std::sync::Arc;

use soundfolk_core::app::App;
use soundfolk_core::covers::{self, CoverSource};
use soundfolk_core::db::{Database, settings};
use soundfolk_core::error::AppResult;
use soundfolk_core::player::{click_counting, set_click_counting};
use soundfolk_core::recipes::{self, Recipes};
use soundfolk_core::{notifications, share, state, volume};

use super::Player;
use super::services::Services;
use crate::ui::history::date;
use crate::ui::station_text::grouped;
use crate::{autostart, host};

/// The on/off settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Switch {
    Autostart,
    ConstantVolume,
    Notifications,
    /// Listens reported to the catalog.
    ClickCounting,
    /// Titles read on the stations' websites.
    WebTitles,
    /// Liked tracks looked up on MusicBrainz.
    Identify,
}

/// What the settings page shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Prefs {
    autostart: bool,
    constant_volume: bool,
    notifications: bool,
    click_counting: bool,
    web_titles: bool,
    identify: bool,
    /// The sender's name in share links.
    pub share_name: String,
    /// Where covers are looked for, in order.
    pub cover_sources: Vec<CoverSource>,
    /// Where a track can be looked for.
    pub services: Services,
    pub recipes: LocalRecipes,
    pub heard: Heard,
}

/// The user's own recipes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LocalRecipes {
    /// Files in the folder, valid or not.
    count: usize,
    /// Those not used, and why.
    pub errors: Vec<String>,
}

/// The listening history.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Heard {
    pub count: usize,
    /// The day of the oldest track.
    pub since: Option<String>,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            autostart: false,
            constant_volume: settings::CONSTANT_VOLUME.default,
            notifications: settings::TRACK_NOTIFICATIONS.default,
            click_counting: settings::CLICK_COUNTING.default,
            web_titles: settings::WEB_TITLES.default,
            identify: settings::IDENTIFY_TRACKS.default,
            share_name: String::new(),
            cover_sources: covers::normalize(Vec::new()),
            services: Services::default(),
            recipes: LocalRecipes::default(),
            heard: Heard::default(),
        }
    }
}

impl Prefs {
    /// What the database has of them.
    fn read(db: &Database) -> AppResult<Self> {
        Ok(Self {
            constant_volume: db.flag(settings::CONSTANT_VOLUME)?,
            notifications: db.flag(settings::TRACK_NOTIFICATIONS)?,
            click_counting: click_counting(db)?,
            web_titles: db.flag(settings::WEB_TITLES)?,
            identify: db.flag(settings::IDENTIFY_TRACKS)?,
            share_name: db.text(settings::SHARE_FROM)?.unwrap_or_default(),
            cover_sources: covers::load_sources(db)?,
            services: Services::read(db)?,
            heard: Heard::read(db)?,
            ..Self::default()
        })
    }

    /// Whether the cover sources are those of a fresh install.
    pub fn default_sources(&self) -> bool {
        self.cover_sources == covers::normalize(Vec::new())
    }

    pub fn is_on(&self, switch: Switch) -> bool {
        match switch {
            Switch::Autostart => self.autostart,
            Switch::ConstantVolume => self.constant_volume,
            Switch::Notifications => self.notifications,
            Switch::ClickCounting => self.click_counting,
            Switch::WebTitles => self.web_titles,
            Switch::Identify => self.identify,
        }
    }

    fn set(&mut self, switch: Switch, on: bool) {
        *match switch {
            Switch::Autostart => &mut self.autostart,
            Switch::ConstantVolume => &mut self.constant_volume,
            Switch::Notifications => &mut self.notifications,
            Switch::ClickCounting => &mut self.click_counting,
            Switch::WebTitles => &mut self.web_titles,
            Switch::Identify => &mut self.identify,
        } = on;
    }
}

impl Heard {
    fn read(db: &Database) -> AppResult<Self> {
        let summary = db.history_summary()?;
        let since = db.local_times(summary.since.as_deref())?.pop().flatten();
        Ok(Self {
            count: usize::try_from(summary.count).unwrap_or_default(),
            since: since.as_ref().map(date),
        })
    }
}

impl LocalRecipes {
    fn read(recipes: &Recipes) -> Self {
        let set = recipes.current();
        let said = |e: &recipes::FileError| {
            let file = e.path.file_name().unwrap_or_default();
            format!("{}: {}", file.display(), e.error)
        };
        Self {
            count: set.local_count(),
            errors: set.errors().iter().map(said).collect(),
        }
    }

    pub fn summary(&self) -> String {
        let count = match self.count {
            0 => {
                return "Recipes you write to read a station's website. Start from Station details \
                        in the player."
                    .into();
            }
            1 => "1 recipe".into(),
            count => format!("{count} recipes"),
        };
        match self.errors.len() {
            0 => format!("{count}."),
            broken => format!("{count}, {broken} not used."),
        }
    }
}

/// "1,234 tracks".
pub fn tracks(count: usize) -> String {
    grouped(count) + if count == 1 { " track" } else { " tracks" }
}

/// The desktop's file for launch at login.
fn login_file(app: &App) -> AppResult<std::path::PathBuf> {
    let config = app.paths().config.as_deref().and_then(|dir| dir.parent());
    let config = config.ok_or_else(|| "no configuration folder on this system".to_owned())?;
    Ok(autostart::file(config))
}

fn set_autostart(app: &App, enabled: bool) -> AppResult<()> {
    let program = std::env::current_exe().map_err(|e| e.to_string())?;
    let program = program
        .to_str()
        .ok_or_else(|| "the app's path is not text".to_owned())?;
    autostart::set(&login_file(app)?, program, enabled)
}

/// Saves a setting, and applies it.
async fn save(app: App, switch: Switch, on: bool) -> AppResult<()> {
    let flag = match switch {
        Switch::Autostart => return state::blocking(move || set_autostart(&app, on)).await,
        Switch::ConstantVolume => return volume::set_constant_volume(&app, on).await,
        Switch::Notifications => return notifications::set_enabled(&app, on).await,
        Switch::ClickCounting => {
            return state::with_db(app.db(), move |db| set_click_counting(db, on)).await;
        }
        Switch::WebTitles => settings::WEB_TITLES,
        Switch::Identify => settings::IDENTIFY_TRACKS,
    };
    state::with_db(app.db(), move |db| Ok(db.set_flag(flag, on)?)).await?;
    match switch {
        Switch::WebTitles => app.web_titles().set_enabled(on),
        _ => app.identify().notify_one(),
    }
    Ok(())
}

impl Player {
    pub(super) fn read_prefs(&self) -> AppResult<()> {
        let mut prefs = Prefs::read(self.app.db())?;
        prefs.autostart = login_file(&self.app).is_ok_and(|file| file.exists());
        prefs.recipes = LocalRecipes::read(self.app.web_titles().recipes());
        self.view.send_modify(|v| v.prefs = prefs);
        Ok(())
    }

    /// For a page that opens: what else changes them (the desktop, the history) is not followed.
    pub fn refresh_prefs(self: &Arc<Self>) {
        self.run(Self::read_prefs);
    }

    pub(super) fn read_recipes(&self) -> AppResult<()> {
        let recipes = LocalRecipes::read(self.app.web_titles().recipes());
        self.view.send_modify(|v| v.prefs.recipes = recipes);
        Ok(())
    }

    /// Shown at once, and taken back if it cannot be saved.
    pub fn set_switch(self: &Arc<Self>, switch: Switch, on: bool) {
        self.view.send_modify(|v| {
            v.prefs.set(switch, on);
            if switch == Switch::ClickCounting {
                // It answers the notice too.
                v.click_notice &= on;
            }
        });
        let player = self.clone();
        state::spawn(async move {
            if let Err(e) = save(player.app.clone(), switch, on).await {
                player.view.send_modify(|v| v.prefs.set(switch, !on));
                player.failed(e.to_string());
            }
        });
    }

    /// Shown at once, and taken back if they cannot be saved. The cover of the track on air is
    /// chosen again.
    pub fn set_cover_sources(self: &Arc<Self>, sources: Vec<CoverSource>) {
        let mut before = Vec::new();
        self.view.send_modify(|v| {
            before = std::mem::replace(&mut v.prefs.cover_sources, sources);
        });
        self.run(move |player| {
            // What is shown by now: of two quick changes, the last one is kept.
            let sources = player.view.borrow().prefs.cover_sources.clone();
            match covers::save_sources(player.app.db(), sources) {
                Ok(saved) => player.app.covers().set_sources(saved),
                Err(e) => {
                    player.view.send_modify(|v| v.prefs.cover_sources = before);
                    return Err(e.into());
                }
            }
            Ok(())
        });
    }

    pub fn reset_cover_sources(self: &Arc<Self>) {
        self.set_cover_sources(covers::normalize(Vec::new()));
    }

    /// The name comes back cleaned, and cut to what a link carries.
    pub fn set_share_name(self: &Arc<Self>, name: String) {
        let player = self.clone();
        state::spawn(async move {
            match share::set_sender(player.app.db(), &name).await {
                Ok(kept) => player.view.send_modify(|v| v.prefs.share_name = kept),
                Err(e) => player.failed(e.to_string()),
            }
        });
    }

    pub fn open_recipes_folder(self: &Arc<Self>) {
        self.run(|player| {
            let folder = recipes::folder(player.app.web_titles().recipes())?;
            Ok(host::open_folder(&folder)?)
        });
    }

    /// Deletes the whole history. Returns what to say.
    pub async fn clear_history(self: &Arc<Self>) -> Result<String, String> {
        let player = self.clone();
        // On the app's runtime: the window's tasks, which call this, have none.
        let cleared = state::spawn_blocking(move || -> AppResult<_> {
            let removed = player.app.db().clear_history()?;
            player.read_latest()?;
            let heard = Heard::read(player.app.db())?;
            player.view.send_modify(|v| v.prefs.heard = heard);
            Ok(removed)
        });
        let removed = cleared.await.map_err(|e| e.to_string())?;
        let removed = removed.map_err(|e| e.to_string())?;
        Ok(format!("{} deleted.", tracks(removed)))
    }
}

#[cfg(test)]
mod tests {
    use soundfolk_core::covers::SourceId;
    use soundfolk_core::db::Database;

    use super::*;

    #[test]
    fn the_settings_start_as_in_the_svelte_app() {
        let db = Database::open_in_memory().unwrap();
        let prefs = Prefs::read(&db).unwrap();
        assert_eq!(prefs, Prefs::default());
        assert!(prefs.is_on(Switch::ClickCounting) && prefs.is_on(Switch::WebTitles));
        assert!(prefs.is_on(Switch::ConstantVolume));
        assert!(!prefs.is_on(Switch::Identify) && !prefs.is_on(Switch::Notifications));
        assert!(!prefs.is_on(Switch::Autostart));
    }

    #[test]
    fn the_settings_saved_are_read_back() {
        let db = Database::open_in_memory().unwrap();
        db.set_flag(settings::CLICK_COUNTING, false).unwrap();
        db.set_flag(settings::WEB_TITLES, false).unwrap();
        db.set_flag(settings::CONSTANT_VOLUME, false).unwrap();
        db.set_flag(settings::IDENTIFY_TRACKS, true).unwrap();
        db.set_flag(settings::TRACK_NOTIFICATIONS, true).unwrap();
        db.set_text(settings::SHARE_FROM, "Ana").unwrap();
        let prefs = Prefs::read(&db).unwrap();
        assert!(!prefs.is_on(Switch::ClickCounting) && !prefs.is_on(Switch::WebTitles));
        assert!(!prefs.is_on(Switch::ConstantVolume));
        assert!(prefs.is_on(Switch::Identify) && prefs.is_on(Switch::Notifications));
        assert_eq!(prefs.share_name, "Ana");
    }

    #[test]
    fn the_cover_sources_are_read_in_their_order() {
        let db = Database::open_in_memory().unwrap();
        let prefs = Prefs::read(&db).unwrap();
        assert!(prefs.default_sources());
        // Only what sends nothing more.
        let on = prefs.cover_sources.iter().filter(|s| s.enabled);
        assert!(on.map(|s| s.id).eq([SourceId::Station]));
        let mut sources = prefs.cover_sources.clone();
        sources.reverse();
        covers::save_sources(&db, sources.clone()).unwrap();
        let prefs = Prefs::read(&db).unwrap();
        assert_eq!(prefs.cover_sources, sources);
        assert!(!prefs.default_sources());
    }

    #[test]
    fn the_history_is_summed_up() {
        let db = Database::open_in_memory().unwrap();
        assert_eq!(Prefs::read(&db).unwrap().heard, Heard::default());
        db.log_track("fip", Some("FIP"), "Air - Sexy Boy", true)
            .unwrap();
        let heard = Prefs::read(&db).unwrap().heard;
        assert_eq!(heard.count, 1);
        // Its year: "1 January 2027".
        assert_eq!(heard.since.unwrap().split(' ').count(), 3);
    }

    #[test]
    fn tracks_are_counted_in_words() {
        assert_eq!(tracks(0), "0 tracks");
        assert_eq!(tracks(1), "1 track");
        assert_eq!(tracks(999), "999 tracks");
        assert_eq!(tracks(1000), "1,000 tracks");
        assert_eq!(tracks(1_234_567), "1,234,567 tracks");
    }

    #[test]
    fn local_recipes_are_summed_up() {
        let said = |count, broken: usize| {
            LocalRecipes {
                count,
                errors: vec!["a.toml: not TOML".into(); broken],
            }
            .summary()
        };
        assert!(said(0, 0).starts_with("Recipes you write"));
        assert_eq!(said(1, 0), "1 recipe.");
        assert_eq!(said(3, 2), "3 recipes, 2 not used.");
    }
}

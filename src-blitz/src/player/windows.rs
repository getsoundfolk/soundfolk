// SPDX-License-Identifier: MPL-2.0
//! What the app keeps of its windows, and what only the mini player shows.

use std::sync::Arc;

use soundfolk_core::db::{Database, HistoryEntry, SqlResult, settings};
use soundfolk_core::error::AppResult;
use soundfolk_core::state;
use winit::dpi::PhysicalPosition;

use super::{Player, stations};
use crate::mini::{parse_position, position_text};
use crate::shell::{self, Request};

/// Tracks shown as recently heard, before the repeats are left out.
const RECENT: u32 = 12;

/// The same track twice in a row (heard again after a stop) is one line.
fn without_repeats(mut heard: Vec<HistoryEntry>) -> Vec<HistoryEntry> {
    heard.dedup_by(|next, kept| next.track_key == kept.track_key);
    heard
}

/// The windows as the last run left them.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Windows {
    /// The mini player was the last one shown.
    pub mini: bool,
    /// Where the mini player was.
    pub position: Option<PhysicalPosition<i32>>,
}

impl Windows {
    fn read(db: &Database) -> SqlResult<Self> {
        let position = db.text(settings::MINI_POSITION)?;
        Ok(Self {
            mini: db.flag(settings::MINI_LAST)?,
            position: position.as_deref().and_then(parse_position),
        })
    }
}

impl Player {
    pub(super) fn read_compact(&self) -> AppResult<()> {
        let compact = self.app.db().flag(settings::MINI_COMPACT)?;
        self.view.send_modify(|v| v.compact = compact);
        Ok(())
    }

    /// For the launch only: the event loop then follows them itself.
    pub fn windows(&self) -> Windows {
        Windows::read(self.app.db()).unwrap_or_else(|e| {
            tracing::warn!("last window not read: {e}");
            Windows::default()
        })
    }

    /// Keeps which window is shown, for the next launch.
    pub fn save_last_window(self: &Arc<Self>, mini: bool) {
        self.run(move |p| Ok(p.app.db().set_flag(settings::MINI_LAST, mini)?));
    }

    /// Keeps where the mini player is. Waits for the database only when the app is `quitting`: a
    /// command in the background would be lost.
    pub fn save_mini_position(self: &Arc<Self>, at: PhysicalPosition<i32>, quitting: bool) {
        let save = move |p: &Self| {
            let text = position_text(at);
            Ok(p.app.db().set_text(settings::MINI_POSITION, &text)?)
        };
        if !quitting {
            self.run(save);
        } else if let Err(e) = save(self) {
            tracing::warn!("mini player position not saved: {e}");
        }
    }

    /// Switches the mini player between its two sizes, and keeps the choice.
    pub fn set_compact(self: &Arc<Self>, compact: bool) {
        self.view.send_modify(|v| v.compact = compact);
        shell::ask(Request::Compact(compact));
        self.run(move |p| Ok(p.app.db().set_flag(settings::MINI_COMPACT, compact)?));
    }

    /// The last tracks heard, newest first.
    pub async fn recently_heard(&self) -> Result<Vec<HistoryEntry>, String> {
        let db = self.app.db().clone();
        let read =
            async move { state::with_db(&db, |db| Ok(db.recent_history(RECENT, None)?)).await };
        stations::done(read).await.map(without_repeats)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_track_heard_twice_in_a_row_is_one_line() {
        let db = Database::open_in_memory().unwrap();
        for title in ["Air - Sexy Boy", "Moby - Porcelain", "Moby - Porcelain"] {
            db.log_track("fip", Some("FIP"), title, true).unwrap();
        }
        // Logged once by the database itself: repeated here by hand.
        let mut heard = db.recent_history(RECENT, None).unwrap();
        heard.insert(0, heard[0].clone());
        heard.push(heard[0].clone());
        let titles: Vec<_> = without_repeats(heard)
            .into_iter()
            .map(|e| e.title)
            .collect();
        assert_eq!(titles, ["Porcelain", "Sexy Boy", "Porcelain"]);
    }

    #[test]
    fn the_windows_come_back_as_they_were_left() {
        let db = Database::open_in_memory().unwrap();
        assert_eq!(Windows::read(&db).unwrap(), Windows::default());
        db.set_flag(settings::MINI_LAST, true).unwrap();
        db.set_text(settings::MINI_POSITION, "-12,40").unwrap();
        let left = Windows {
            mini: true,
            position: Some(PhysicalPosition::new(-12, 40)),
        };
        assert_eq!(Windows::read(&db).unwrap(), left);
    }
}

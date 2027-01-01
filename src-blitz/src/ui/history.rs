// SPDX-License-Identifier: MPL-2.0
//! The tracks heard and the liked ones, by day (`HistoryPanel`).

use std::time::Duration;

use dioxus_native::prelude::*;
use soundfolk_core::db::{Database, LocalTime, SqlResult};
use soundfolk_core::export::Format;
use soundfolk_core::state;

use super::Abort;
use super::button::Button;
use crate::icons::{HEART, icon};
use crate::player::{View, player};

/// Rows shown; an export has them all.
const LIMIT: u32 = 200;
/// Time without a key before the list is filtered.
const DELAY: Duration = Duration::from_millis(250);
/// How long the outcome of an export stays.
const NOTICE: Duration = Duration::from_secs(4);

const WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    All,
    Liked,
}

/// A track of the history, or a liked one, as a row shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    /// The history entry; `None` for a liked track, which outlives it.
    entry: Option<i64>,
    key: String,
    title: String,
    /// Artist, station and time.
    meta: String,
    day: String,
    liked: bool,
}

impl Track {
    pub fn read(db: &Database, kind: Kind, text: &str) -> SqlResult<Vec<Self>> {
        // (entry, key, title, artist, station, date, liked)
        let rows: Vec<_> = match kind {
            Kind::All => db
                .recent_history(LIMIT, Some(text))?
                .into_iter()
                .map(|e| {
                    let (entry, liked) = (Some(e.id), e.liked);
                    let station = e.station_name;
                    (
                        entry,
                        e.track_key,
                        e.title,
                        e.artist,
                        station,
                        e.played_at,
                        liked,
                    )
                })
                .collect(),
            Kind::Liked => db
                .list_likes(LIMIT, Some(text))?
                .into_iter()
                .map(|l| {
                    let station = l.station_name;
                    (
                        None,
                        l.track_key,
                        l.title,
                        l.artist,
                        station,
                        l.liked_at,
                        true,
                    )
                })
                .collect(),
        };
        let times = db.local_times(rows.iter().map(|row| row.5.as_str()))?;
        Ok(rows
            .into_iter()
            .zip(times)
            .map(|((entry, key, title, artist, station, _, liked), at)| {
                let clock = at.as_ref().map(|at| at.clock.clone());
                let meta = [artist, station, clock].into_iter().flatten();
                Self {
                    entry,
                    key,
                    title,
                    meta: meta.collect::<Vec<_>>().join(" · "),
                    day: at.map(day_label).unwrap_or_default(),
                    liked,
                }
            })
            .collect())
    }
}

/// The heading of a day: Today, Yesterday, or the date.
fn day_label(at: LocalTime) -> String {
    match at.days_ago {
        0 => "Today".into(),
        1 => "Yesterday".into(),
        _ => format!(
            "{} {} {}",
            WEEKDAYS[usize::from(at.weekday)],
            at.day,
            MONTHS[usize::from(at.month) - 1]
        ),
    }
}

#[component]
pub fn History(view: Signal<View>) -> Element {
    let mut kind = use_signal(|| Kind::All);
    let mut text = use_signal(String::new);
    // Read again when a title is logged or a like changes.
    let version = use_memo(move || view.read().history);
    let tracks = use_resource(move || {
        version();
        let (kind, text) = (kind(), text.read().trim().to_owned());
        async move {
            let mut read = Abort(state::spawn(async move {
                if !text.is_empty() {
                    tokio::time::sleep(DELAY).await;
                }
                player().history(kind, text).await
            }));
            (&mut read.0).await.unwrap_or_else(|e| Err(e.to_string()))
        }
    });
    rsx! {
        div { class: "HistoryPanel-bar",
            div { class: "HistoryPanel-views", role: "radiogroup", "aria-label": "Show",
                for (id, label) in [(Kind::All, "All"), (Kind::Liked, "Liked")] {
                    Button {
                        key: "{label}",
                        class: "HistoryPanel-view",
                        role: "radio",
                        checked: kind() == id,
                        onpress: move |()| kind.set(id),
                        "{label}"
                    }
                }
            }
            div { class: "field",
                input {
                    class: "HistoryPanel-filter",
                    r#type: "text",
                    "aria-label": "Filter the history",
                    value: "{text}",
                    oninput: move |e| text.set(e.value()),
                }
                if text.read().is_empty() {
                    span { class: "placeholder", "Filter" }
                }
            }
        }
        match &*tracks.read() {
            None => rsx! {},
            Some(Err(e)) => rsx! {
                p { class: "HistoryPanel-loadError", role: "alert", "{e}" }
            },
            Some(Ok(tracks)) if tracks.is_empty() => rsx! {
                p { class: "HistoryPanel-empty", {nothing(kind(), text.read().trim())} }
            },
            Some(Ok(tracks)) => rsx! {
                for day in tracks.chunk_by(|a, b| a.day == b.day) {
                    section { key: "{day[0].day}", class: "HistoryPanel-group",
                        h3 { class: "HistoryPanel-day", "{day[0].day}" }
                        ul { class: "HistoryPanel-list",
                            for track in day {
                                TrackRow {
                                    key: "{track.entry:?} {track.key}",
                                    track: track.clone(),
                                }
                            }
                        }
                    }
                }
                Exports { kind: kind(), text: text.read().trim().to_owned() }
            },
        }
    }
}

fn nothing(kind: Kind, text: &str) -> String {
    match kind {
        _ if !text.is_empty() => format!("Nothing matches “{text}”."),
        Kind::Liked => "No liked tracks yet. Like a title to keep it here.".into(),
        Kind::All => "No tracks yet. The titles announced by the stations you listen to will \
                      appear here."
            .into(),
    }
}

#[component]
fn TrackRow(track: Track) -> Element {
    let Track { liked, entry, .. } = track;
    let like = if liked { "Unlike" } else { "Like" };
    let key = track.key;
    rsx! {
        li { class: "HistoryPanel-row",
            Button {
                class: "HistoryPanel-like",
                label: "{like} {track.title}",
                pressed: liked,
                icon: icon(HEART, 16, liked),
                onpress: move |()| player().toggle_like(liked, key.clone(), entry),
            }
            div { class: "HistoryPanel-text",
                p { class: "HistoryPanel-title", "{track.title}" }
                p { class: "HistoryPanel-meta", "{track.meta}" }
            }
        }
    }
}

/// Saves the whole list, with its filter, to a file.
#[component]
fn Exports(kind: Kind, text: String) -> Element {
    let mut exporting = use_signal(|| false);
    let mut notice = use_signal(|| None::<String>);
    let export = move |format: Format, text: String| async move {
        exporting.set(true);
        let said = player().export(kind, format, text).await;
        notice.set(Some(said.unwrap_or_else(|e| e)));
        exporting.set(false);
        // On the app's runtime, the call included: the window's tasks have no timer.
        let shown = state::spawn(async { tokio::time::sleep(NOTICE).await });
        if shown.await.is_ok() {
            notice.set(None);
        }
    };
    rsx! {
        div { class: "HistoryPanel-footer",
            for (format, label) in [(Format::Csv, "Export CSV"), (Format::Json, "Export JSON")] {
                Button {
                    key: "{label}",
                    class: "HistoryPanel-export",
                    disabled: exporting(),
                    onpress: {
                        let text = text.clone();
                        move |()| {
                            spawn(export(format, text.clone()));
                        }
                    },
                    "{label}"
                }
            }
        }
        if let Some(notice) = notice() {
            p { class: "HistoryPanel-toast", role: "status", "data-visible": "true", "{notice}" }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heard_and_liked_tracks_are_read_with_their_day() {
        let db = Database::open_in_memory().unwrap();
        db.log_track("fip", Some("FIP"), "Air - Sexy Boy", true)
            .unwrap();
        db.log_track("fip", Some("FIP"), "Moby - Porcelain", true)
            .unwrap();
        let heard = Track::read(&db, Kind::All, "").unwrap();
        assert_eq!(heard[0].title, "Porcelain");
        assert!(heard[0].meta.starts_with("Moby · FIP · "));
        assert_eq!(heard[0].day, "Today");

        db.like_track(heard[1].entry.unwrap()).unwrap();
        let liked = Track::read(&db, Kind::Liked, "").unwrap();
        assert_eq!((liked.len(), liked[0].title.as_str()), (1, "Sexy Boy"));
        assert!(liked[0].liked && liked[0].entry.is_none());

        let found = Track::read(&db, Kind::All, "sexy").unwrap();
        assert_eq!((found.len(), found[0].liked), (1, true));
    }

    #[test]
    fn older_days_have_their_date() {
        let at = |days_ago| LocalTime {
            clock: "08:30".into(),
            days_ago,
            weekday: 4,
            day: 5,
            month: 11,
        };
        assert_eq!(day_label(at(1)), "Yesterday");
        assert_eq!(day_label(at(2)), "Thursday 5 November");
    }
}

// SPDX-License-Identifier: MPL-2.0
//! The tracks heard and the liked ones, by day (`HistoryPanel`), and what a track's menu does
//! (`TrackMenu`).

use std::rc::Rc;
use std::time::Duration;

use dioxus_native::prelude::*;
use soundfolk_core::db::{Database, LocalTime, SqlResult};
use soundfolk_core::export::Format;
use soundfolk_core::state;

use super::Abort;
use super::button::Button;
use super::keys::{self, Group};
use super::overlay::{Item, overlays};
use super::share::sharing;
use super::stats::StatsPanel;
use crate::icons::{HEART, MORE, icon};
use crate::player::services::address;
use crate::player::{View, player};

/// Rows shown; an export has them all.
const LIMIT: u32 = 200;
/// Time without a key before the list is filtered.
const DELAY: Duration = Duration::from_millis(250);
/// How long a message (a copy, an export) stays.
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
pub const MONTHS: [&str; 12] = [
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

/// What the tab shows; `None`: the stats.
const VIEWS: [(Option<Kind>, &str); 3] = [
    (Some(Kind::All), "All"),
    (Some(Kind::Liked), "Liked"),
    (None, "Stats"),
];

/// A track of the history, or a liked one, as a row shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Track {
    /// The history entry; `None` for a liked track, which outlives it.
    entry: Option<i64>,
    key: String,
    artist: Option<String>,
    title: String,
    station_id: String,
    station: Option<String>,
    /// What to look for it with, on a site.
    query: String,
    /// Artist, station and time.
    meta: String,
    day: String,
    liked: bool,
}

impl Track {
    pub fn read(db: &Database, kind: Kind, text: &str) -> SqlResult<Vec<Self>> {
        // With its date, the rest to fill in.
        let rows: Vec<(String, Self)> = match kind {
            Kind::All => db
                .recent_history(LIMIT, Some(text))?
                .into_iter()
                .map(|e| {
                    let track = Self {
                        entry: Some(e.id),
                        key: e.track_key,
                        artist: e.artist,
                        title: e.title,
                        station_id: e.station_id,
                        station: e.station_name,
                        query: e.search_query,
                        meta: String::new(),
                        day: String::new(),
                        liked: e.liked,
                    };
                    (e.played_at, track)
                })
                .collect(),
            Kind::Liked => db
                .list_likes(LIMIT, Some(text))?
                .into_iter()
                .map(|l| {
                    let track = Self {
                        entry: None,
                        key: l.track_key,
                        artist: l.artist,
                        title: l.title,
                        station_id: l.station_id,
                        station: l.station_name,
                        query: l.search_query,
                        meta: String::new(),
                        day: String::new(),
                        liked: true,
                    };
                    (l.liked_at, track)
                })
                .collect(),
        };
        let times = db.local_times(rows.iter().map(|(date, _)| date.as_str()))?;
        Ok(rows
            .into_iter()
            .zip(times)
            .map(|((_, track), at)| {
                let clock = at.as_ref().map(|at| at.clock.clone());
                let meta = [track.artist.clone(), track.station.clone(), clock];
                let meta: Vec<_> = meta.into_iter().flatten().collect();
                Self {
                    meta: meta.join(" · "),
                    day: at.map(day_label).unwrap_or_default(),
                    ..track
                }
            })
            .collect())
    }

    /// "Artist - Title" (`displayTitle`).
    fn full(&self) -> String {
        match &self.artist {
            Some(artist) => format!("{artist} - {}", self.title),
            None => self.title.clone(),
        }
    }

    /// To paste in a message: the track, the station it was heard on, and where (`shareText`).
    fn to_share(&self) -> String {
        let heard = self.station.iter().map(|s| format!(" — heard on {s}"));
        let heard: String = heard.collect();
        format!("{}{heard} (via Soundfolk)", self.full())
    }
}

/// "5 November 2026".
pub fn date(at: &LocalTime) -> String {
    let month = MONTHS[usize::from(at.month) - 1];
    format!("{} {month} {}", at.day, at.year)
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
    let mut shown = use_signal(|| Some(Kind::All));
    let mut text = use_signal(String::new);
    let mut notice = use_signal(|| None::<String>);
    // Only the last message's time takes it away.
    let mut said = use_signal(|| 0);
    let notify = use_callback(move |message: String| {
        said += 1;
        let turn = *said.peek();
        notice.set(Some(message));
        spawn(async move {
            // On the app's runtime, the call included: the window's tasks have no timer.
            let shown = state::spawn(async { tokio::time::sleep(NOTICE).await });
            if shown.await.is_ok() && *said.peek() == turn {
                notice.set(None);
            }
        });
    });
    let mut error = use_signal(|| None::<String>);
    // Both done here: the row they come from may be gone before the end.
    let copy = use_callback(move |(text, done): (String, &'static str)| {
        overlays().copy(text, move |copied| {
            let failed = "The clipboard did not take it";
            notify.call(if copied { done } else { failed }.to_owned());
        });
    });
    let act = use_callback(move |(track, act): (Track, Act)| {
        error.set(None);
        spawn(async move {
            match act.run(track, view).await {
                Ok(Some(done)) => notify.call(done.to_owned()),
                Ok(None) => {}
                Err(e) => error.set(Some(e)),
            }
        });
    });
    // Read again when a title is logged or a like changes.
    let version = use_memo(move || view.read().history);
    let tracks = use_resource(move || {
        version();
        let (shown, text) = (shown(), text.read().trim().to_owned());
        async move {
            let Some(kind) = shown else {
                return Ok(Vec::new());
            };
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
            Group {
                class: "HistoryPanel-views",
                role: "radiogroup",
                label: "Show",
                current: VIEWS.iter().position(|(id, _)| *id == shown()).unwrap_or_default(),
                count: VIEWS.len(),
                onpick: move |next: usize| shown.set(VIEWS[next].0),
                for (id, label) in VIEWS {
                    Button {
                        key: "{label}",
                        class: "HistoryPanel-view",
                        role: "radio",
                        checked: shown() == id,
                        onpress: move |()| shown.set(id),
                        "{label}"
                    }
                }
            }
            if shown().is_some() {
                div { class: "field",
                    input {
                        class: "HistoryPanel-filter",
                        r#type: "text",
                        "aria-label": "Filter the history",
                        value: "{text}",
                        onkeydown: keys::typing,
                        oninput: move |e| text.set(e.value()),
                    }
                    if text.read().is_empty() {
                        span { class: "placeholder", "Filter" }
                    }
                }
            }
        }
        if let Some(error) = error() {
            p { class: "StationBrowser-error", role: "alert", "{error}" }
        }
        if let Some(kind) = shown() {
            match &*tracks.read() {
                None => rsx! {},
                Some(Err(e)) => rsx! {
                    p { class: "HistoryPanel-loadError", role: "alert", "{e}" }
                },
                Some(Ok(tracks)) if tracks.is_empty() => rsx! {
                    p { class: "HistoryPanel-empty", {nothing(kind, text.read().trim())} }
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
                                        view,
                                        act,
                                        copy,
                                    }
                                }
                            }
                        }
                    }
                    Exports { kind, text: text.read().trim().to_owned(), notify }
                },
            }
        } else {
            StatsPanel { view }
        }
        if let Some(notice) = notice() {
            p { class: "HistoryPanel-toast", role: "status", "data-visible": "true", "{notice}" }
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

/// What a track's menu does besides copying.
#[derive(Clone)]
enum Act {
    /// Opens the search page of a site.
    Find(String),
    Share,
    Play,
    Star,
}

impl Act {
    /// Returns what to say once it is done.
    async fn run(self, track: Track, view: Signal<View>) -> Result<Option<&'static str>, String> {
        let player = player();
        let station = match self {
            Self::Find(address) => return player.open_link(address).await.map(|()| None),
            _ => player.resolve(track.station_id.clone(), track.station.clone()),
        };
        let favorite = view.peek().is_favorite(&track.station_id);
        if let (Self::Star, true) = (&self, favorite) {
            // Even one the catalog no longer has.
            player.remove_favorite(track.station_id);
            return Ok(Some("Station removed from favorites"));
        }
        let station = station.await?;
        match self {
            Self::Share => {
                let name = view.peek().shown(&station.id, &station.name);
                sharing().station(&station, name, Some(track.full()));
                Ok(None)
            }
            Self::Star => {
                player.toggle_favorite(station);
                Ok(Some("Station added to favorites"))
            }
            _ => {
                player.play(station);
                Ok(None)
            }
        }
    }
}

/// The sites to look for a track on, then what to do with it and with its station.
fn menu(
    track: &Track,
    view: &View,
    act: Callback<(Track, Act)>,
    copy: Callback<(String, &'static str)>,
) -> Vec<Item> {
    let does = |label: String, what: Act| {
        let track = track.clone();
        Item::action(label, move || act.call((track.clone(), what.clone())))
    };
    let copies = |label: &str, text: String, done: &'static str| {
        Item::action(label, move || copy.call((text.clone(), done)))
    };
    let sites = view.prefs.services.enabled();
    let mut items: Vec<_> = sites
        .map(|(name, template)| does(name.into(), Act::Find(address(template, &track.query))))
        .collect();
    if !items.is_empty() {
        items.insert(0, Item::Heading("Find this track on"));
        items.push(Item::Separator);
    }
    let station = track.station.as_deref().unwrap_or("the station");
    let star = if view.is_favorite(&track.station_id) {
        "Remove station from favorites"
    } else {
        "Add station to favorites"
    };
    items.extend([
        copies("Copy title", track.full(), "Title copied"),
        copies("Copy to share", track.to_share(), "Copied, ready to share"),
        does("Share link…".into(), Act::Share),
        Item::Separator,
        does(format!("Play {station}"), Act::Play),
        does(star.into(), Act::Star),
    ]);
    items
}

#[component]
fn TrackRow(
    track: Track,
    view: Signal<View>,
    act: Callback<(Track, Act)>,
    copy: Callback<(String, &'static str)>,
) -> Element {
    let mut actions = use_signal(|| None::<Rc<MountedData>>);
    let opened = use_signal(|| false);
    let about = format!("Actions for {}", track.title);
    let menu = {
        let (about, track) = (about.clone(), track.clone());
        move |()| {
            let items = menu(&track, &view.peek(), act, copy);
            overlays().open_menu(actions(), about.clone(), items, opened);
        }
    };
    let full = track.full();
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
            div {
                class: "HistoryPanel-text",
                title: "Double-click to copy",
                ondoubleclick: move |_| copy.call((full.clone(), "Title copied")),
                p { class: "HistoryPanel-title", title: "{track.title}", "{track.title}" }
                p { class: "HistoryPanel-meta", title: "{track.meta}", "{track.meta}" }
            }
            div {
                class: "TrackMenu-actions",
                onmounted: move |e| actions.set(Some(e.data())),
                Button {
                    class: "TrackMenu-more",
                    label: about,
                    popup: "menu",
                    expanded: opened(),
                    icon: icon(MORE, 16, false),
                    onpress: menu,
                }
            }
        }
    }
}

/// Saves the whole list, with its filter, to a file.
#[component]
fn Exports(kind: Kind, text: String, notify: Callback<String>) -> Element {
    let mut exporting = use_signal(|| false);
    let tip = if text.is_empty() {
        "Save to the Downloads folder".to_owned()
    } else {
        format!("Save the tracks matching “{text}” to Downloads")
    };
    let export = move |format: Format, text: String| async move {
        exporting.set(true);
        let said = player().export(kind, format, text).await;
        notify.call(said.unwrap_or_else(|e| e));
        exporting.set(false);
    };
    rsx! {
        div { class: "HistoryPanel-footer",
            for (format, label) in [(Format::Csv, "Export CSV"), (Format::Json, "Export JSON")] {
                Button {
                    key: "{label}",
                    class: "HistoryPanel-export",
                    title: tip.clone(),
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
        assert_eq!(heard[0].full(), "Moby - Porcelain");
        assert_eq!(
            heard[0].to_share(),
            "Moby - Porcelain — heard on FIP (via Soundfolk)"
        );

        db.like_track(heard[1].entry.unwrap()).unwrap();
        let liked = Track::read(&db, Kind::Liked, "").unwrap();
        assert_eq!((liked.len(), liked[0].title.as_str()), (1, "Sexy Boy"));
        assert!(liked[0].liked && liked[0].entry.is_none());

        let found = Track::read(&db, Kind::All, "sexy").unwrap();
        assert_eq!((found.len(), found[0].liked), (1, true));
    }

    #[test]
    fn a_track_keeps_its_station_and_what_to_search() {
        let db = Database::open_in_memory().unwrap();
        db.log_track("fip", Some("FIP"), "Air - Sexy Boy (Live)", true)
            .unwrap();
        let heard = Track::read(&db, Kind::All, "").unwrap();
        db.like_track(heard[0].entry.unwrap()).unwrap();
        let liked = Track::read(&db, Kind::Liked, "").unwrap();
        for track in [&heard[0], &liked[0]] {
            assert_eq!(track.station_id, "fip");
            assert!(track.query.contains("Sexy Boy"), "{}", track.query);
        }
    }

    #[test]
    fn a_track_without_artist_or_station_is_copied_as_it_is() {
        let db = Database::open_in_memory().unwrap();
        db.log_track("x", None, "Porcelain", true).unwrap();
        let heard = Track::read(&db, Kind::All, "").unwrap();
        assert_eq!(heard[0].full(), "Porcelain");
        assert_eq!(heard[0].to_share(), "Porcelain (via Soundfolk)");
    }

    #[test]
    fn older_days_have_their_date() {
        let at = |days_ago| LocalTime {
            clock: "08:30".into(),
            days_ago,
            weekday: 4,
            day: 5,
            month: 11,
            year: 2026,
        };
        assert_eq!(day_label(at(1)), "Yesterday");
        assert_eq!(day_label(at(2)), "Thursday 5 November");
        assert_eq!(date(&at(2)), "5 November 2026");
    }
}

// SPDX-License-Identifier: MPL-2.0
//! What the history and the likes add up to (`StatsPanel`, `StationRanking`).

use dioxus_native::prelude::*;
use soundfolk_core::db::{Count, StationStats, Stats};

use super::button::Button;
use super::countries::country;
use super::history::MONTHS;
use super::keys::Group;
use crate::player::prefs::Switch;
use crate::player::{View, player};

const PERIODS: [(Option<u32>, &str); 3] = [
    (Some(7), "7 days"),
    (Some(30), "30 days"),
    (None, "All time"),
];
const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
/// Stations in a ranking.
const TOP: usize = 10;
/// Under this listening time, a rate per hour is noise.
const MIN_HOURS: f64 = 1.0;
/// Under this many tracks, so are a station's repetition and diversity.
const MIN_TRACKS: u32 = 20;

/// "45 min", "3.2 h", "12 h".
fn hours(hours: f64) -> String {
    match hours {
        ..1.0 => format!("{:.0} min", (hours * 60.0).round()),
        ..10.0 => format!("{hours:.1} h"),
        _ => format!("{hours:.0} h"),
    }
}

fn percent(share: f64) -> String {
    let percent = share * 100.0;
    let digits = usize::from(percent < 10.0);
    format!("{percent:.digits$} %")
}

fn plural(count: u32, what: &str) -> String {
    format!("{count} {what}{}", if count == 1 { "" } else { "s" })
}

/// "Nov 26", from "2026-11".
fn month(date: &str) -> String {
    let short = || {
        let (year, month) = date.split_once('-')?;
        let name = MONTHS.get(month.parse::<usize>().ok()?.checked_sub(1)?)?;
        Some(format!("{} {}", name.get(..3)?, year.get(2..)?))
    };
    short().unwrap_or_else(|| date.to_owned())
}

/// How much of its track a bar fills, in %: a small value still shows.
fn width(value: f64, top: f64) -> f64 {
    if top > 0.0 {
        (value / top * 100.0).max(2.0)
    } else {
        0.0
    }
}

/// The stations by likes, as the core gives them, or by likes per hour of listening.
fn ranked(stations: &[StationStats], by_rate: bool) -> Vec<&StationStats> {
    let mut ranked: Vec<_> = stations
        .iter()
        .filter(|s| {
            if by_rate {
                s.listening_hours >= MIN_HOURS && s.likes_per_hour.is_some()
            } else {
                s.likes > 0 || s.listening_hours > 0.0
            }
        })
        .collect();
    if by_rate {
        let rate = |s: &StationStats| s.likes_per_hour.unwrap_or_default();
        ranked.sort_by(|a, b| rate(b).total_cmp(&rate(a)));
    }
    ranked.truncate(TOP);
    ranked
}

/// What is said of a station under its name.
fn about(s: &StationStats) -> String {
    let heard = (s.listening_hours > 0.0).then(|| hours(s.listening_hours));
    let rate = s.likes_per_hour.filter(|_| s.listening_hours >= MIN_HOURS);
    let said = [
        Some(plural(s.likes, "like")),
        heard,
        rate.map(|rate| format!("{rate:.1}/h")),
        s.like_rate
            .map(|rate| format!("{} of tracks", percent(rate))),
    ];
    said.into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// The stations heard enough to say how they are, the most heard first.
fn profiled(stations: &[StationStats]) -> Vec<&StationStats> {
    let enough = stations.iter().filter(|s| s.tracks_heard >= MIN_TRACKS);
    let mut enough: Vec<_> = enough.collect();
    enough.sort_by_key(|s| std::cmp::Reverse(s.tracks_heard));
    enough.truncate(TOP);
    enough
}

#[component]
pub fn StatsPanel(view: Signal<View>) -> Element {
    let mut period = use_signal(|| Some(30));
    // Read again when a title is logged or a like changes, and once the likes are identified.
    let version = use_memo(move || view.read().history);
    let enabled = use_memo(move || view.read().prefs.is_on(Switch::Identify));
    let stats = use_resource(move || {
        version();
        enabled();
        player().stats(period())
    });
    let current = PERIODS.iter().position(|(days, _)| *days == period());
    rsx! {
        Group {
            class: "StatsPanel-periods",
            role: "radiogroup",
            label: "Period",
            current: current.unwrap_or_default(),
            count: PERIODS.len(),
            onpick: move |next: usize| period.set(PERIODS[next].0),
            for (days, label) in PERIODS {
                Button {
                    key: "{label}",
                    class: "StatsPanel-period",
                    role: "radio",
                    checked: period() == days,
                    onpress: move |()| period.set(days),
                    "{label}"
                }
            }
        }
        match &*stats.read() {
            None => rsx! {},
            Some(Err(e)) => rsx! {
                p { class: "StatsPanel-loadError", role: "alert", "{e}" }
            },
            Some(Ok(stats)) => rsx! {
                Figures { stats: stats.clone(), enabled: enabled() }
            },
        }
    }
}

#[component]
fn Figures(stats: Stats, enabled: bool) -> Element {
    let totals = &stats.totals;
    let listened = totals.listening_hours > 0.0;
    let identification = &stats.identification;
    let (not_found, pending) = (identification.not_found, identification.pending);
    let left_out = not_found + pending;
    let named = enabled && (identification.matched > 0 || left_out > 0) && totals.likes > 0;
    let tiles = [
        (hours(totals.listening_hours), "listened"),
        (totals.tracks_heard.to_string(), "tracks heard"),
        (totals.likes.to_string(), "liked"),
    ];
    let months = &stats.new_artists_by_month;
    let countries: Vec<_> = stats
        .countries
        .iter()
        .map(|c| Count {
            label: country(&c.label).to_owned(),
            ..c.clone()
        })
        .collect();
    let profiles = profiled(&stats.stations);
    let figure = |value: Option<f64>, digits: usize| {
        value.map_or_else(|| "–".to_owned(), |v| format!("{v:.digits$}"))
    };
    rsx! {
        div { class: "StatsPanel-tiles",
            for (value, label) in tiles {
                div { key: "{label}", class: "StatsPanel-tile",
                    span { class: "StatsPanel-big", "{value}" }
                    "{label}"
                }
            }
        }
        if !enabled {
            div { class: "StatsPanel-notice",
                p {
                    "Artists, albums, genres, decades and countries need your liked tracks to be \
                     identified on MusicBrainz, the open music database. Only the artist and title of \
                     liked tracks are sent."
                }
                Button {
                    class: "StatsPanel-action",
                    onpress: |()| player().set_switch(Switch::Identify, true),
                    "Turn on identification"
                }
            }
        } else if pending > 0 {
            p { class: "StatsPanel-note",
                {format!("Identifying {} on MusicBrainz…", plural(pending, "liked track"))}
            }
        }
        if totals.likes == 0 && !listened && totals.tracks_heard == 0 {
            p { class: "StatsPanel-empty", "Nothing to show for this period yet." }
        }
        Ranking { stations: stats.stations.clone() }
        if named {
            Bars { title: "Artists", items: stats.artists.clone() }
            Bars { title: "Albums", items: stats.albums.clone() }
            if left_out > 0 {
                p { class: "StatsPanel-note",
                    {plural(left_out, "liked track")}
                    " not counted in artists, albums, genres, decades and countries ({not_found} not \
                     found on MusicBrainz, {pending} waiting)."
                }
            }
        }
        Bars {
            title: "Where you discover artists",
            note: "Station of the first like of each artist.",
            items: stats.discovery_stations.clone(),
        }
        if months.len() > 1 {
            section { class: "StatsPanel-section",
                h3 { class: "StatsPanel-title", "New artists liked per month" }
                Columns {
                    bars: months
                        .iter()
                        .map(|m| (month(&m.label), f64::from(m.count), plural(m.count, "artist")))
                        .collect::<Vec<_>>(),
                    every: months.len().div_ceil(6),
                }
            }
        }
        Bars { title: "Heard on several stations", items: stats.shared_tracks.clone() }
        if listened {
            section { class: "StatsPanel-section",
                h3 { class: "StatsPanel-title", "When you listen" }
                p { class: "StatsPanel-note",
                    "Listening time by hour of the day, then by day of the week."
                }
                Columns {
                    bars: stats
                        .hours_by_hour
                        .iter()
                        .enumerate()
                        .map(|(at, time)| (format!("{at}h"), *time, hours(*time)))
                        .collect::<Vec<_>>(),
                    every: 6,
                }
                Columns {
                    bars: WEEKDAYS
                        .iter()
                        .zip(stats.hours_by_weekday)
                        .map(|(day, time)| (day.to_string(), time, hours(time)))
                        .collect::<Vec<_>>(),
                    every: 1,
                }
            }
        }
        Bars { title: "Decades of your liked tracks", items: stats.decades.clone() }
        Bars { title: "Genres", items: stats.genres.clone() }
        Bars { title: "Artists' countries", items: countries }
        if !profiles.is_empty() {
            section { class: "StatsPanel-section",
                h3 { class: "StatsPanel-title", "Station profiles" }
                p { class: "StatsPanel-note",
                    "Stations with at least {MIN_TRACKS} tracks heard. Repetition: plays per distinct \
                     track. Diversity: distinct artists per 100 tracks. Unrecognised: titles without an \
                     artist (ads, jingles, missing metadata)."
                }
                table { class: "StatsPanel-table",
                    thead {
                        tr {
                            for name in ["Station", "Repetition", "Diversity", "Unrecognised"] {
                                th { key: "{name}", scope: "col", "{name}" }
                            }
                        }
                    }
                    tbody {
                        for s in profiles {
                            tr { key: "{s.station_id}",
                                th { scope: "row", title: "{s.name}", "{s.name}" }
                                td { {figure(s.repetition, 1)} "×" }
                                td { {figure(s.diversity, 0)} }
                                td { {s.unrecognised_share.map_or_else(|| "–".to_owned(), percent)} }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn Ranking(stations: Vec<StationStats>) -> Element {
    let mut by_rate = use_signal(|| false);
    let shown = ranked(&stations, by_rate());
    let value = |s: &StationStats| {
        if by_rate() {
            s.likes_per_hour.unwrap_or_default()
        } else {
            f64::from(s.likes)
        }
    };
    let top = shown.iter().map(|s| value(s)).fold(0.0, f64::max);
    if shown.is_empty() && (stations.is_empty() || !by_rate()) {
        return rsx! {};
    }
    rsx! {
        section { class: "StatsPanel-section",
            header { class: "StatsPanel-head",
                h3 { class: "StatsPanel-title", "Stations" }
                Group {
                    class: "StatsPanel-switch",
                    role: "radiogroup",
                    label: "Rank stations by",
                    current: usize::from(by_rate()),
                    count: 2,
                    onpick: move |next: usize| by_rate.set(next == 1),
                    for (rate, label) in [(false, "Likes"), (true, "Per hour")] {
                        Button {
                            key: "{label}",
                            class: "StatsPanel-order",
                            role: "radio",
                            checked: by_rate() == rate,
                            onpress: move |()| by_rate.set(rate),
                            "{label}"
                        }
                    }
                }
            }
            if by_rate() {
                p { class: "StatsPanel-note",
                    "Fairer than raw counts: the station you listen to most is not always the one you \
                     like most. Stations with at least {MIN_HOURS} h of listening."
                }
            }
            if shown.is_empty() {
                p { class: "StatsPanel-note", "No station has enough listening time yet." }
            }
            ul { class: "StatsPanel-bars",
                for s in shown {
                    Bar {
                        key: "{s.station_id}",
                        label: s.name.clone(),
                        detail: about(s),
                        tip: format!("{}: {}", s.name, about(s)),
                        value: value(s),
                        said: if by_rate() { format!("{:.1}", value(s)) } else { s.likes.to_string() },
                        top,
                    }
                }
            }
        }
    }
}

/// A titled list of counts, when there are any.
#[component]
fn Bars(title: &'static str, note: Option<&'static str>, items: Vec<Count>) -> Element {
    let top = items.iter().map(|item| item.count).max();
    let top = f64::from(top.unwrap_or_default());
    rsx! {
        if !items.is_empty() {
            section { class: "StatsPanel-section",
                h3 { class: "StatsPanel-title", "{title}" }
                if let Some(note) = note {
                    p { class: "StatsPanel-note", "{note}" }
                }
                ul { class: "StatsPanel-bars",
                    for Count { label, detail, count } in items {
                        Bar {
                            key: "{label} {detail:?}",
                            tip: match &detail {
                                Some(detail) => format!("{label} — {detail}: {count}"),
                                None => format!("{label}: {count}"),
                            },
                            label,
                            detail,
                            value: f64::from(count),
                            said: count.to_string(),
                            top,
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn Bar(
    label: String,
    detail: Option<String>,
    tip: String,
    value: f64,
    said: String,
    top: f64,
) -> Element {
    let width = width(value, top);
    rsx! {
        li {
            class: "StatsPanel-bar",
            title: "{tip}",
            "data-peak": "{top > 0.0 && value == top}",
            span { class: "StatsPanel-label",
                "{label}"
                if let Some(detail) = detail {
                    span { class: "StatsPanel-detail", "{detail}" }
                }
            }
            span { class: "StatsPanel-track",
                span { class: "StatsPanel-fill", style: "width: {width}%" }
            }
            span { class: "StatsPanel-value", "{said}" }
        }
    }
}

/// Values over time: a label, a value and how it is said. One label in `every` is written.
#[component]
fn Columns(bars: Vec<(String, f64, String)>, every: usize) -> Element {
    let top = bars.iter().map(|(_, value, _)| *value).fold(0.0, f64::max);
    let count = bars.len();
    rsx! {
        div { class: "StatsPanel-columns", style: "--count: {count}",
            for (at, (label, value, said)) in bars.into_iter().enumerate() {
                div {
                    key: "{at}",
                    class: "StatsPanel-column",
                    title: "{label}: {said}",
                    "data-peak": "{top > 0.0 && value == top}",
                    span { class: "StatsPanel-stick",
                        span {
                            class: "StatsPanel-rise",
                            style: "height: {height(value, top)}%",
                        }
                    }
                    span { class: "StatsPanel-tick",
                        if at.is_multiple_of(every) {
                            "{label}"
                        }
                    }
                }
            }
        }
    }
}

fn height(value: f64, top: f64) -> f64 {
    if top > 0.0 { value / top * 100.0 } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn figures_are_said_as_in_the_svelte_app() {
        assert_eq!(hours(0.0), "0 min");
        assert_eq!(hours(0.5), "30 min");
        assert_eq!(hours(1.24), "1.2 h");
        assert_eq!(hours(12.6), "13 h");
        assert_eq!(percent(0.034), "3.4 %");
        assert_eq!(percent(0.5), "50 %");
        assert_eq!(plural(1, "like"), "1 like");
        assert_eq!(plural(0, "like"), "0 likes");
        assert_eq!(month("2026-11"), "Nov 26");
        assert_eq!(month("?"), "?");
    }

    #[test]
    fn a_small_value_still_shows_in_a_bar() {
        assert_eq!(width(5.0, 10.0), 50.0);
        assert_eq!(width(1.0, 1000.0), 2.0);
        assert_eq!(width(0.0, 0.0), 0.0);
    }

    fn station(name: &str, likes: u32, hours: f64, heard: u32) -> StationStats {
        StationStats {
            station_id: name.into(),
            name: name.into(),
            likes,
            tracks_heard: heard,
            listening_hours: hours,
            likes_per_hour: (hours > 0.0).then(|| f64::from(likes) / hours),
            like_rate: (heard > 0).then(|| f64::from(likes) / f64::from(heard)),
            repetition: None,
            diversity: None,
            unrecognised_share: None,
        }
    }

    #[test]
    fn stations_are_ranked_by_likes_or_by_rate() {
        // As the core gives them: by likes.
        let all = [
            station("often", 10, 100.0, 1000),
            station("rarely", 4, 2.0, 40),
            station("brief", 1, 0.1, 2),
            station("never", 0, 0.0, 1),
        ];
        let names = |by_rate| -> Vec<&str> {
            let ranked = ranked(&all, by_rate);
            ranked.into_iter().map(|s| s.name.as_str()).collect()
        };
        assert_eq!(names(false), ["often", "rarely", "brief"]);
        // Under an hour, a rate means nothing.
        assert_eq!(names(true), ["rarely", "often"]);
        assert_eq!(about(&all[1]), "4 likes · 2.0 h · 2.0/h · 10 % of tracks");
        assert_eq!(about(&all[2]), "1 like · 6 min · 50 % of tracks");
    }

    #[test]
    fn profiles_need_enough_tracks() {
        let all = [
            station("few", 9, 1.0, 19),
            station("some", 1, 1.0, 20),
            station("many", 0, 1.0, 50),
        ];
        let names: Vec<_> = profiled(&all).into_iter().map(|s| &s.name).collect();
        assert_eq!(names, ["many", "some"]);
    }
}

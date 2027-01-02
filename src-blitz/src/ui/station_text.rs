// SPDX-License-Identifier: MPL-2.0
//! What is said of a station, in words (`stations.ts`, and the texts of `StationSheet` and
//! `RecipeSection`).

use std::path::Path;

use soundfolk_core::audio::Url;
use soundfolk_core::catalog::{Health, Station};
use soundfolk_core::curated_lists::CuratedList;
use soundfolk_core::now_playing::{SourceState, TitleStatus};
use soundfolk_core::player::is_catalog_id;
use soundfolk_core::recipes::{Origin, REPOSITORY};

use super::history::MONTHS;
use crate::player::Playable;

/// The page of a station of the catalog on Radio-Browser: its changes, clicks and checks.
pub fn catalog_page(id: &str) -> String {
    format!("https://www.radio-browser.info/history/{id}")
}

/// "Good quality — MP3 128 kbit/s": in words, then the figures the catalog gives.
pub fn quality(station: &Station) -> Option<String> {
    let codec = station.codec.as_deref().map_or("", str::trim);
    let bitrate = station.bitrate;
    let is = |names: &[&str]| {
        let codec = codec.to_ascii_lowercase();
        names.iter().any(|name| codec.contains(name))
    };
    let figures = match bitrate {
        0 => codec.to_owned(),
        _ => format!("{codec} {bitrate} kbit/s").trim().to_owned(),
    };
    // Those sound as good as MP3 at about half the bitrate.
    let efficient = is(&["aac", "opus", "ogg", "vorbis"]);
    let words = match if efficient { bitrate * 2 } else { bitrate } {
        _ if is(&["flac", "alac", "wav"]) => "Lossless",
        0 => return Some(figures).filter(|figures| !figures.is_empty()),
        192.. => "High quality",
        128.. => "Good quality",
        _ => "Low quality",
    };
    Some(format!("{words} — {figures}"))
}

/// "8 November 2026", from the date the catalog gives.
fn day(date: &str) -> Option<String> {
    let mut parts = date.get(..10)?.splitn(3, '-');
    let year = parts.next()?;
    let month = parts.next()?.parse::<usize>().ok()?.checked_sub(1)?;
    let day: u8 = parts.next()?.parse().ok()?;
    Some(format!("{day} {} {year}", MONTHS.get(month)?))
}

/// What is said of a stream the catalog could not reach.
pub fn warning(station: &Station) -> Option<String> {
    let Health::Unreachable { last_ok } = &station.health else {
        return None;
    };
    let last = last_ok.as_deref().and_then(day);
    let last = last.map_or(String::new(), |day| format!(" (last success: {day})"));
    Some(format!("Unreachable at last check{last}"))
}

/// The catalog's last check of the stream.
pub fn health(station: &Station) -> String {
    match &station.health {
        Health::Unsupported { reason } => format!("Not playable here: {reason}"),
        _ => warning(station).unwrap_or_else(|| "Reachable at last check".into()),
    }
}

/// An address without what every address has.
pub fn short_address(url: &str) -> &str {
    let (_, rest) = url.split_once("://").unwrap_or(("", url));
    rest.strip_suffix('/').unwrap_or(rest)
}

/// The host of a stream address, or the address itself when it cannot be read.
pub fn host_of(url: &str) -> String {
    let parsed = url.parse::<Url>().ok();
    let host = parsed.as_ref().and_then(|url| {
        let host = url.host_str()?;
        Some(
            url.port()
                .map_or(host.into(), |port| format!("{host}:{port}")),
        )
    });
    host.unwrap_or_else(|| url.to_owned())
}

/// The gain *Constant volume* applies, in dB.
pub fn level(db: i32) -> String {
    match db {
        0 => "Level not adjusted".into(),
        1.. => format!("Level adjusted: +{db} dB"),
        _ => format!("Level adjusted: −{} dB", db.unsigned_abs()),
    }
}

/// "1,234".
pub fn grouped(count: usize) -> String {
    let digits = count.to_string();
    let mut said = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            said.push(',');
        }
        said.push(digit);
    }
    said
}

/// "1,234 stations".
pub fn stations(count: usize) -> String {
    grouped(count) + if count == 1 { " station" } else { " stations" }
}

/// "@ann, @bob": the curators of a list.
pub fn curators(list: &CuratedList) -> String {
    let logins: Vec<_> = list.curators.iter().map(|c| format!("@{c}")).collect();
    logins.join(", ")
}

/// The name of the file at `path`.
pub fn file_name(path: &str) -> String {
    let name = Path::new(path).file_name();
    name.map_or(path.into(), |name| name.display().to_string())
}

/// Where the track on air comes from. `None`: the station is not playing.
pub fn describe(status: Option<&TitleStatus>) -> String {
    let adapter = status.and_then(|s| s.adapter.as_deref());
    let recipe = status.and_then(|s| s.recipe.as_ref());
    let website = "Read from the station's website with";
    match (status.map_or(SourceState::Idle, |s| s.state), recipe) {
        (SourceState::Idle, _) => {
            "Play the station to see where its track on air comes from.".into()
        }
        (SourceState::Off, _) => {
            "Reading station websites is turned off in the settings (Privacy).".into()
        }
        (SourceState::Searching, _) => "Looking for it…".into(),
        (SourceState::Stream, _) => match adapter {
            Some(adapter) => format!(
                "Announced by the stream itself; artist, title and next track from the streaming \
                 server ({adapter})."
            ),
            None => "Announced by the stream itself.".into(),
        },
        (SourceState::Recipe, Some(recipe)) => match recipe.origin {
            Origin::Local => {
                let file = file_name(recipe.path.as_deref().unwrap_or_default());
                format!("{website} your recipe {file}.")
            }
            Origin::Shared => format!("{website} the shared recipe “{}”.", recipe.name),
            _ => format!(
                "{website} the recipe “{}” shipped with Soundfolk.",
                recipe.name
            ),
        },
        (SourceState::Recipe, None) => "Read from the station's website.".into(),
        (SourceState::Server, _) => format!(
            "Read from the streaming server's status page ({}).",
            adapter.unwrap_or("unknown")
        ),
        (SourceState::None, _) => {
            "Not available: the stream doesn't announce it, and no recipe reads it from the \
             station's website."
                .into()
        }
    }
}

/// "UTC+2", "UTC−3:30".
pub fn utc(minutes: i32) -> String {
    let sign = if minutes < 0 { '−' } else { '+' };
    let (hours, rest) = (minutes.unsigned_abs() / 60, minutes.unsigned_abs() % 60);
    match rest {
        0 => format!("UTC{sign}{hours}"),
        _ => format!("UTC{sign}{hours}:{rest:02}"),
    }
}

/// The "ask for a recipe" issue form, filled in (`recipeRequestLink` of `api.ts`).
pub fn request_link(station: &Playable) -> String {
    let Playable { id, name, url, .. } = station;
    let known = match is_catalog_id(id) {
        true => format!("{name} ({})", catalog_page(id)),
        false => name.clone(),
    };
    let website = station.homepage.as_ref();
    let website = website.map_or(String::new(), |page| format!("\nWebsite: {page}"));
    let form = [
        ("template", "station.yml".into()),
        ("title", format!("Station: {name}")),
        ("station", known),
        ("page", String::new()),
        ("notes", format!("Stream: {url}{website}")),
    ];
    Url::parse_with_params(&format!("{REPOSITORY}/issues/new"), &form)
        .expect("a valid address")
        .into()
}

#[cfg(test)]
mod tests {
    use soundfolk_core::now_playing::RecipeRef;

    use super::*;

    fn station(codec: &str, bitrate: u32) -> Station {
        Station {
            codec: Some(codec.into()),
            bitrate,
            ..crate::ui::search::tests::station("a")
        }
    }

    #[test]
    fn the_quality_is_said_in_words_then_in_figures() {
        let said = |codec, bitrate| quality(&station(codec, bitrate));
        assert_eq!(
            said("AAC", 128).as_deref(),
            Some("High quality — AAC 128 kbit/s")
        );
        assert_eq!(
            said("MP3", 128).as_deref(),
            Some("Good quality — MP3 128 kbit/s")
        );
        assert_eq!(
            said("MP3", 64).as_deref(),
            Some("Low quality — MP3 64 kbit/s")
        );
        assert_eq!(said("FLAC", 0).as_deref(), Some("Lossless — FLAC"));
        assert_eq!(said("MP3", 0).as_deref(), Some("MP3"));
        assert_eq!(said(" ", 0), None);
        assert_eq!(said("", 96).as_deref(), Some("Low quality — 96 kbit/s"));
    }

    #[test]
    fn the_last_check_of_a_stream_is_said() {
        let mut station = station("MP3", 128);
        assert_eq!(warning(&station), None);
        assert_eq!(health(&station), "Reachable at last check");
        station.health = Health::Unreachable { last_ok: None };
        assert_eq!(
            warning(&station).as_deref(),
            Some("Unreachable at last check")
        );
        station.health = Health::Unreachable {
            last_ok: Some("2026-11-08T10:00:00Z".into()),
        };
        assert_eq!(
            health(&station),
            "Unreachable at last check (last success: 8 November 2026)"
        );
        station.health = Health::Unreachable {
            last_ok: Some("2026-13-08".into()),
        };
        assert_eq!(health(&station), "Unreachable at last check");
        station.health = Health::Unsupported {
            reason: "HLS".into(),
        };
        assert_eq!(health(&station), "Not playable here: HLS");
        assert_eq!(warning(&station), None);
    }

    #[test]
    fn an_address_is_shown_without_its_scheme() {
        assert_eq!(short_address("https://www.fip.fr/"), "www.fip.fr");
        assert_eq!(short_address("http://fip.fr/live/"), "fip.fr/live");
        assert_eq!(short_address("fip.fr"), "fip.fr");
    }

    #[test]
    fn a_stream_is_known_by_its_host() {
        assert_eq!(
            host_of("http://radio.example.org:8000/live"),
            "radio.example.org:8000"
        );
        assert_eq!(host_of("https://example.org/live"), "example.org");
        assert_eq!(host_of("not an address"), "not an address");
    }

    #[test]
    fn the_level_is_said_with_its_sign() {
        assert_eq!(level(0), "Level not adjusted");
        assert_eq!(level(3), "Level adjusted: +3 dB");
        assert_eq!(level(-6), "Level adjusted: −6 dB");
    }

    #[test]
    fn numbers_are_grouped_by_thousands() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1_234_567), "1,234,567");
    }

    #[test]
    fn stations_are_counted_in_words() {
        assert_eq!(stations(1), "1 station");
        assert_eq!(stations(1200), "1,200 stations");
    }

    #[test]
    fn the_source_of_the_titles_is_said() {
        let said = |state, adapter: Option<&str>, origin: Option<Origin>| {
            describe(Some(&TitleStatus {
                state,
                adapter: adapter.map(Into::into),
                recipe: origin.map(|origin| RecipeRef {
                    id: "fip".into(),
                    name: "FIP".into(),
                    origin,
                    path: Some("/home/me/recipes/fip.toml".into()),
                }),
                ..Default::default()
            }))
        };
        assert!(describe(None).starts_with("Play the station"));
        assert!(said(SourceState::Idle, None, None).starts_with("Play the station"));
        assert!(said(SourceState::Off, None, None).contains("turned off"));
        assert_eq!(
            said(SourceState::Stream, None, None),
            "Announced by the stream itself."
        );
        assert!(said(SourceState::Stream, Some("azuracast"), None).ends_with("(azuracast)."));
        assert!(said(SourceState::Server, Some("icecast"), None).ends_with("(icecast)."));
        assert!(said(SourceState::None, None, None).starts_with("Not available"));
        let recipe = |origin| said(SourceState::Recipe, None, Some(origin));
        assert!(recipe(Origin::Local).ends_with("with your recipe fip.toml."));
        assert!(recipe(Origin::Shared).ends_with("with the shared recipe “FIP”."));
        assert!(recipe(Origin::Bundled).ends_with("“FIP” shipped with Soundfolk."));
    }

    #[test]
    fn the_time_of_a_page_is_said_from_utc() {
        assert_eq!(utc(120), "UTC+2");
        assert_eq!(utc(0), "UTC+0");
        assert_eq!(utc(-210), "UTC−3:30");
        assert_eq!(utc(330), "UTC+5:30");
    }

    #[test]
    fn a_recipe_is_asked_for_with_the_station_filled_in() {
        let asked = |id: &str, homepage: Option<&str>| {
            let link = request_link(&Playable {
                id: id.into(),
                name: "Radio & co".into(),
                url: "https://example.org/live".into(),
                genre: None,
                homepage: homepage.map(Into::into),
            });
            let link: Url = link.parse().unwrap();
            assert!(link.as_str().starts_with(REPOSITORY));
            link.query_pairs().into_owned().collect::<Vec<_>>()
        };
        let pair = |name: &str, value: &str| (name.to_owned(), value.to_owned());
        let id = "429e18ff-2486-400b-9e0d-0b7932a38cc0";
        let catalog = asked(id, Some("https://example.org/"));
        assert!(catalog.contains(&pair("template", "station.yml")));
        assert!(catalog.contains(&pair("title", "Station: Radio & co")));
        assert!(catalog.contains(&pair(
            "station",
            &format!("Radio & co (https://www.radio-browser.info/history/{id})")
        )));
        assert!(catalog.contains(&pair(
            "notes",
            "Stream: https://example.org/live\nWebsite: https://example.org/"
        )));
        let personal = asked("user:1", None);
        assert!(personal.contains(&pair("station", "Radio & co")));
        assert!(personal.contains(&pair("notes", "Stream: https://example.org/live")));
    }
}

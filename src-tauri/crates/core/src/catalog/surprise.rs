// SPDX-License-Identifier: MPL-2.0
//! Surprise me (docs/10-discovery.md §4.1): which stations of a random catalog draw may be offered.
//!
//! The catalog cannot say whether a station plays music. Its tags can, roughly: a candidate needs
//! at least one music tag and no talk tag. A station without tags is left out, as is one the
//! catalog's last check found down. Whether the stream really plays is the player's test: the
//! window tries the candidates in order until one is heard ([`Surprise`]; the Tauri app has its own
//! in `player.svelte.ts`).

use std::collections::HashSet;
use std::hash::{BuildHasher, RandomState};
use std::time::Duration;

use super::{CatalogError, CatalogSource, Health, Station};

/// How many stations one draw asks for: about half pass the filters.
const DRAW: u32 = 60;
/// Draws one search may make before it gives up.
const DRAWS: usize = 3;
/// How long a station has to be heard before the next one is tried. Working streams were measured
/// at 0.6 to 1 s to the first sound (SomaFM near 1 s): twice the slowest.
pub const WAIT: Duration = Duration::from_secs(2);

/// Below this bitrate the stream is not worth a surprise (0: unknown, kept).
const MIN_BITRATE: u32 = 64;

/// Fragments of tags that mean music. Matched inside each tag, so `jazz` also covers
/// `smooth jazz` and `acid jazz`.
const MUSIC: &[&str] = &[
    "music",
    "musique",
    "musik",
    "música",
    "musica",
    "jazz",
    "blues",
    "soul",
    "funk",
    "rock",
    "pop",
    "metal",
    "punk",
    "indie",
    "alternative",
    "folk",
    "country",
    "classical",
    "classic",
    "baroque",
    "opera",
    "piano",
    "instrumental",
    "soundtrack",
    "electro",
    "techno",
    "house",
    "trance",
    "ambient",
    "chill",
    "lounge",
    "lofi",
    "lo-fi",
    "downtempo",
    "dub",
    "drum and bass",
    "dnb",
    "edm",
    "dance",
    "disco",
    "synth",
    "hip hop",
    "hip-hop",
    "hiphop",
    "rap",
    "r&b",
    "rnb",
    "reggae",
    "ska",
    "latin",
    "salsa",
    "bossa",
    "samba",
    "tango",
    "flamenco",
    "cumbia",
    "world",
    "afro",
    "celtic",
    "chanson",
    "schlager",
    "oldies",
    "hits",
    "top 40",
    "60s",
    "70s",
    "80s",
    "90s",
    "00s",
    "eclectic",
    "gospel",
    "swing",
    "bebop",
    "fusion",
    "experimental",
    "noise",
    "grunge",
    "new wave",
    "k-pop",
    "j-pop",
    "kpop",
    "jpop",
    "bollywood",
    "kizomba",
    "zouk",
];

/// Fragments of tags that mean talk, which win over any music tag: a "news and music" station
/// talks between the songs.
const TALK: &[&str] = &[
    "news",
    "talk",
    "sport",
    "podcast",
    "politic",
    "information",
    "actualit",
    "nachrichten",
    "noticias",
    "comedy",
    "spoken",
    "audiobook",
    "sermon",
    "preach",
    "bible",
    "quran",
    "koran",
    "religio",
    "catholic",
    "church",
    "islam",
    "education",
    "weather",
    "traffic",
    "police",
    "scanner",
    "emergency",
];

/// Whether the station's tags say it plays music and not talk.
pub fn plays_music(station: &Station) -> bool {
    let tags: Vec<String> = station.tags.iter().map(|t| t.to_lowercase()).collect();
    let has = |words: &[&str]| tags.iter().any(|t| words.iter().any(|w| t.contains(w)));
    has(MUSIC) && !has(TALK)
}

/// The candidates of a random draw, in the order to try them: healthy music stations of a
/// decent bitrate, never `exclude` (the station on air). Within the catalog's random order, those
/// with a homepage and a favicon come first: someone looks after the entry.
pub fn candidates(draw: Vec<Station>, exclude: Option<&str>) -> Vec<Station> {
    let mut kept: Vec<Station> = draw
        .into_iter()
        .filter(|s| {
            s.health == Health::Ok
                && (s.bitrate == 0 || s.bitrate >= MIN_BITRATE)
                && Some(s.id.as_str()) != exclude
                && plays_music(s)
        })
        .collect();
    kept.sort_by_key(|s| !(s.homepage.is_some() && s.favicon.is_some()));
    kept
}

/// Draws stations in the catalog: the [`candidates`], maybe none.
pub async fn draw(
    catalog: &dyn CatalogSource,
    exclude: Option<&str>,
) -> Result<Vec<Station>, CatalogError> {
    Ok(candidates(catalog.random(DRAW).await?, exclude))
}

/// What became of a station tried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Trial {
    Heard,
    /// It failed, or stayed silent for [`WAIT`].
    Silent,
    /// The listener chose something else meanwhile.
    Left,
}

/// The searches of a run of the app, which never offer a station twice.
#[derive(Debug, Default)]
pub struct Surprise {
    offered: HashSet<String>,
}

impl Surprise {
    /// Tries stations one after the other until one is heard, or the listener chooses another.
    /// Returns `false` when nothing playable came up.
    pub async fn find<D, T>(
        &mut self,
        mut draw: impl FnMut() -> D,
        mut play: impl FnMut(Station) -> T,
    ) -> Result<bool, CatalogError>
    where
        D: Future<Output = Result<Vec<Station>, CatalogError>>,
        T: Future<Output = Trial>,
    {
        for _ in 0..DRAWS {
            for station in draw().await? {
                if !self.offered.insert(station.id.clone()) {
                    continue;
                }
                if play(station).await != Trial::Silent {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
}

/// One of `pool` at random, never one that `excluded` names unless there is no other.
pub fn pick<T>(pool: &[T], excluded: impl Fn(&T) -> bool) -> Option<&T> {
    let others: Vec<&T> = pool.iter().filter(|t| !excluded(t)).collect();
    let from = if others.is_empty() {
        pool.iter().collect()
    } else {
        others
    };
    // Random enough here, without a dependency: each `RandomState` has keys of its own.
    let random = RandomState::new().hash_one(0) as usize;
    from.get(random.checked_rem(from.len())?).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn station(id: &str, tags: &[&str]) -> Station {
        Station {
            id: id.to_owned(),
            name: id.to_owned(),
            url: format!("http://{id}.example/stream"),
            homepage: None,
            favicon: None,
            tags: tags.iter().map(|t| (*t).to_owned()).collect(),
            country: None,
            country_code: None,
            language: None,
            codec: None,
            bitrate: 128,
            votes: 0,
            health: Health::Ok,
        }
    }

    #[test]
    fn music_tags_are_needed_and_talk_tags_win() {
        assert!(plays_music(&station("a", &["Smooth Jazz"])));
        assert!(plays_music(&station("b", &["80s", "hits"])));
        assert!(!plays_music(&station("c", &[])));
        assert!(!plays_music(&station("d", &["news", "talk"])));
        assert!(!plays_music(&station("e", &["news", "pop"])));
        assert!(!plays_music(&station("f", &["catholic", "music"])));
        assert!(!plays_music(&station("g", &["local", "community"])));
    }

    #[test]
    fn candidates_skip_the_unfit_and_put_maintained_entries_first() {
        let mut down = station("down", &["rock"]);
        down.health = Health::Unreachable { last_ok: None };
        let mut low = station("low", &["rock"]);
        low.bitrate = 32;
        let mut unknown = station("unknown", &["rock"]);
        unknown.bitrate = 0;
        let mut kept = station("kept", &["rock"]);
        kept.homepage = Some("https://kept.example".into());
        kept.favicon = Some("https://kept.example/icon.png".into());
        let draw = vec![
            station("plain", &["rock"]),
            down,
            low,
            station("talk", &["talk"]),
            station("on-air", &["rock"]),
            unknown,
            kept,
        ];

        let ids: Vec<String> = candidates(draw, Some("on-air"))
            .into_iter()
            .map(|s| s.id)
            .collect();
        assert_eq!(ids, ["kept", "plain", "unknown"]);
    }

    /// Runs a search over these draws, where only `plays` are heard. Returns what it tried, and
    /// whether it found one.
    fn search(
        surprise: &mut Surprise,
        draws: &[&[&str]],
        trial: impl Fn(&str) -> Trial,
    ) -> (Vec<String>, bool) {
        let mut draws = draws.iter();
        let mut tried = Vec::new();
        let found = crate::state::runtime().block_on(surprise.find(
            || {
                let ids = draws.next().copied().unwrap_or_default();
                std::future::ready(Ok(ids.iter().map(|id| station(id, &["rock"])).collect()))
            },
            |s| {
                tried.push(s.id.clone());
                std::future::ready(trial(&s.id))
            },
        ));
        (tried, found.unwrap())
    }

    fn heard(plays: &'static [&str]) -> impl Fn(&str) -> Trial {
        |id| {
            if plays.contains(&id) {
                Trial::Heard
            } else {
                Trial::Silent
            }
        }
    }

    #[test]
    fn a_surprise_goes_on_to_a_station_that_is_heard() {
        let mut surprise = Surprise::default();
        let draws: &[&[&str]] = &[&["a", "b"], &["b", "c", "d"]];
        let (tried, found) = search(&mut surprise, draws, heard(&["c"]));
        assert_eq!(tried, ["a", "b", "c"]);
        assert!(found);
        // The next one offers none of them again.
        let (tried, _) = search(&mut surprise, &[&["a", "c", "e"]], heard(&["e"]));
        assert_eq!(tried, ["e"]);
    }

    #[test]
    fn a_surprise_gives_up_after_a_few_draws() {
        let draws: &[&[&str]] = &[&["a"], &[], &["b"], &["c"]];
        let (tried, found) = search(&mut Surprise::default(), draws, heard(&["c"]));
        assert_eq!(tried, ["a", "b"]);
        assert!(!found);
    }

    #[test]
    fn a_surprise_stops_once_the_listener_chooses() {
        let (tried, found) = search(&mut Surprise::default(), &[&["a", "b"]], |_| Trial::Left);
        assert_eq!(tried, ["a"]);
        assert!(found);
    }

    #[test]
    fn a_pick_is_another_one_when_there_is_one() {
        for _ in 0..50 {
            assert_ne!(pick(&[1, 2, 3], |n| *n == 2), Some(&2));
        }
        assert_eq!(pick(&[2], |n| *n == 2), Some(&2));
        assert_eq!(pick(&[], |_: &i32| false), None);
        // All come up.
        let seen: HashSet<_> = (0..200)
            .filter_map(|_| pick(&[1, 2, 3], |_| false))
            .collect();
        assert_eq!(seen.len(), 3);
    }
}

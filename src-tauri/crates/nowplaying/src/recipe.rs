// SPDX-License-Identifier: MPL-2.0
//! Recipes: one TOML file per station saying where its current track is published and how to
//! read it. Recipes are data, not code: no scripting, one URL each.
//!
//! ```toml
//! schema = 1
//! name = "Fréquence 7"
//! match = { streams = ["live.aurafm.org/Frequence7"] }
//! fetch = { url = "https://www.frequence7.net/player/" }
//!
//! [extract]
//! type = "html"
//! item = "li.event_0"
//! artist = ".artist"
//! title = ".title"
//! ```
//!
//! A recipe may also read no page (no `fetch`, no `extract`), for a stream that announces its
//! titles itself: its `ignore` says which of them are not tracks, and its `order` that they are
//! written `Title - Artist`.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::tracker::Policy;
use crate::value::clean_text;
use crate::SignedDuration;

/// The newest recipe format version this crate reads (older ones are read too). Recipes declaring
/// a newer one are skipped. 2 adds `separator` and `end`; 3, recipes without a page, `order` and
/// tests of titles.
pub const SCHEMA_VERSION: u32 = 3;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    /// Recipe format version: 1, 2 for a recipe using `separator` or `end`, or 3 for one without a
    /// page, with `order`, or with `ignored` or `kept` in a test (older apps skip it).
    pub schema: u32,
    /// Station name, for people reading the recipe.
    pub name: String,
    /// Which stations the recipe applies to.
    #[serde(rename = "match")]
    pub matches: Match,
    /// The page to read. Without it (nor `extract`), the recipe only says how to read the titles of
    /// the stream (`order`) and which to ignore.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fetch: Option<Fetch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extract: Option<Extract>,
    /// Regular expressions: a title matching one of them (jingle, ad, show, station ID) is not a
    /// track, wherever it comes from, the stream included. It is never logged in the history.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ignore: Vec<String>,
    /// How the stream writes its titles, when it is not `Artist - Title`. Only for a recipe without
    /// a page. Needs `schema = 3`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<Order>,
    /// Fixtures checked by `recipe-check test`; stripped from the published list.
    #[serde(default, rename = "test", skip_serializing_if = "Vec::is_empty")]
    pub tests: Vec<Test>,
}

/// What a stream puts on each side of the dash.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "kebab-case")]
pub enum Order {
    /// `Title - Artist`, split at the last dash.
    TitleArtist,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Match {
    /// Radio-Browser station UUIDs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stations: Vec<String>,
    /// Stream URLs without the scheme (`host/path`), case-insensitive. A trailing `*` matches
    /// any path starting with what precedes it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub streams: Vec<String>,
}

impl Match {
    /// Whether this station (Radio-Browser UUID) or stream URL is one of those listed. Also used
    /// by the app for the donation links of `soundfolk-stations`, whose `match` is the same.
    pub fn matches(&self, station_id: Option<&str>, stream: &str) -> bool {
        if let Some(id) = station_id
            && self.stations.iter().any(|s| s.eq_ignore_ascii_case(id))
        {
            return true;
        }
        let Some(stream) = normalize_stream(stream) else {
            return false;
        };
        self.streams.iter().any(|pattern| {
            let pattern = pattern.trim().to_ascii_lowercase();
            match pattern.strip_suffix('*') {
                Some(prefix) => stream.starts_with(prefix),
                None => stream == pattern.trim_end_matches('/'),
            }
        })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Fetch {
    /// The page to read (http or https).
    pub url: String,
    /// How often to read the page when the end of the track is unknown (`"30s"`, `"1m"`).
    /// Only a hint: the engine enforces its own minimum and adapts to the track times.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every: Option<String>,
}

impl Fetch {
    fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if !(self.url.starts_with("https://") || self.url.starts_with("http://")) {
            problems.push("`fetch.url` must be http or https".into());
        }
        if let Some(every) = &self.every {
            match parse_every(every) {
                None => problems.push(format!("`fetch.every`: cannot read {every:?}")),
                Some(d) if d < Policy::default().floor => problems.push(format!(
                    "`fetch.every` is below the minimum of {}s",
                    Policy::default().floor.as_secs()
                )),
                Some(_) => {}
            }
        }
        problems
    }
}

/// How to read the page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Extract {
    /// CSS selectors. A field is `selector`, `selector@attribute` or `@attribute` (attribute of
    /// the item itself); otherwise the element's text.
    Html(Fields),
    /// Dotted paths (`now_playing.song.title`, `items.0.title`).
    Json(Fields),
    /// One regular expression over the whole document, with named groups `artist`, `title`,
    /// `text`, `start`, `duration`.
    Text(Pattern),
}

/// Where each value is, relative to `item` (and to each `next` element for upcoming tracks).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Fields {
    /// The element holding the track on air; the whole document when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// `Artist - Title` in one value, when the page does not split them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// What stands between artist and title in `text`, spaces included (`" • "`), when it is not
    /// a dash. A `text` without it is not a track (a show, a slogan). Needs `schema = 2`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub separator: Option<String>,
    /// Start time: Unix timestamp, ISO 8601, or the station's local `HH:MM:SS`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<String>,
    /// Duration: seconds, `MM:SS` or ISO 8601.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration: Option<String>,
    /// End time, in the same formats as `start`, for a page that gives no duration. Needs `start`
    /// and `schema = 2`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<String>,
    /// Cover art URL.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<String>,
    /// Name of the show on air (absolute, not relative to `item`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show: Option<String>,
    /// The upcoming track(s), read with the same fields. Several matches = several tracks,
    /// in order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Pattern {
    pub pattern: String,
}

/// A saved page and what the recipe must read from it, or titles and what `ignore` makes of them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Test {
    /// Path of the saved page, relative to the recipe file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    /// When the page was saved (RFC 3339), used to resolve local times.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Expected start, RFC 3339 (requires `at`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<String>,
    /// Expected title of the next track.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_title: Option<String>,
    /// Instead of `page`: titles that `ignore` must match. Needs `schema = 3`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ignored: Vec<String>,
    /// Instead of `page`: titles that `ignore` must leave alone. Needs `schema = 3`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept: Vec<String>,
}

/// Why a recipe file was not loaded.
#[derive(Debug, Clone, PartialEq)]
pub enum LoadError {
    /// Written for a newer format: not an error, the app is too old for it.
    NewerSchema(u32),
    Invalid(String),
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NewerSchema(v) => write!(
                f,
                "written for recipe schema {v}, this app reads {SCHEMA_VERSION}"
            ),
            Self::Invalid(e) => f.write_str(e),
        }
    }
}

impl Recipe {
    /// Parses and validates a TOML recipe.
    pub fn from_toml(text: &str) -> Result<Self, LoadError> {
        // The version is read first: a newer recipe may have fields this version rejects.
        #[derive(Deserialize)]
        struct Version {
            schema: Option<u32>,
        }
        let version: Version =
            toml::from_str(text).map_err(|e| LoadError::Invalid(e.to_string()))?;
        match version.schema {
            Some(v) if v > SCHEMA_VERSION => return Err(LoadError::NewerSchema(v)),
            Some(_) => {}
            None => return Err(LoadError::Invalid("missing `schema`".into())),
        }
        let recipe: Recipe = toml::from_str(text).map_err(|e| LoadError::Invalid(e.to_string()))?;
        let problems = recipe.problems();
        if problems.is_empty() {
            Ok(recipe)
        } else {
            Err(LoadError::Invalid(problems.join("; ")))
        }
    }

    /// Everything wrong with the recipe (empty when valid).
    pub fn problems(&self) -> Vec<String> {
        let mut problems = Vec::new();
        if self.schema == 0 || self.schema > SCHEMA_VERSION {
            problems.push(format!("unsupported schema {}", self.schema));
        }
        if self.name.trim().is_empty() {
            problems.push("`name` is empty".into());
        }
        if self.matches.stations.is_empty() && self.matches.streams.is_empty() {
            problems.push("`match` needs `stations` or `streams`".into());
        }
        if self.matches.streams.iter().any(|s| s.contains("://")) {
            problems.push("`match.streams` are written without the scheme (`host/path`)".into());
        }
        for pattern in &self.ignore {
            if let Err(e) = regex_lite::Regex::new(pattern) {
                problems.push(format!("`ignore` {pattern:?}: {e}"));
            }
        }
        if self.order.is_some() {
            if self.schema < 3 {
                problems.push("`order` needs `schema = 3`".into());
            }
            if self.page().is_some() {
                problems.push("`order` is for a recipe without a page".into());
            }
        }
        for test in &self.tests {
            problems.extend(self.test_problem(test).map(str::to_owned));
        }
        match (&self.fetch, &self.extract) {
            (Some(fetch), Some(extract)) => {
                problems.extend(fetch.problems());
                problems.extend(self.extract_problems(extract));
            }
            (None, None) => {
                if self.schema < 3 {
                    problems.push(
                        "missing `fetch` and `extract` (a recipe without a page needs `schema = 3`)"
                            .into(),
                    );
                }
                if self.ignore.is_empty() && self.order.is_none() {
                    problems.push(
                        "a recipe without `fetch` and `extract` needs `ignore` or `order`".into(),
                    );
                }
            }
            _ => problems.push("`fetch` and `extract` go together: give both or neither".into()),
        }
        problems
    }

    fn test_problem(&self, test: &Test) -> Option<&'static str> {
        let on_titles = !test.ignored.is_empty() || !test.kept.is_empty();
        let on_page = test.page.is_some()
            || [
                &test.at,
                &test.artist,
                &test.title,
                &test.started_at,
                &test.next_title,
            ]
            .iter()
            .any(|f| f.is_some());
        if on_titles && on_page {
            Some("a `[[test]]` is on a `page` or on titles (`ignored`, `kept`), not both")
        } else if on_titles {
            (self.schema < 3).then_some("`ignored` and `kept` need `schema = 3`")
        } else if test.page.is_none() {
            Some("a `[[test]]` needs `page`, or `ignored` or `kept`")
        } else {
            (self.fetch.is_none() && self.extract.is_none())
                .then_some("a `[[test]]` has a `page`, but the recipe reads no page")
        }
    }

    fn extract_problems(&self, extract: &Extract) -> Vec<String> {
        let mut problems = Vec::new();
        match extract {
            Extract::Html(f) | Extract::Json(f) => {
                let named = [
                    ("item", &f.item),
                    ("artist", &f.artist),
                    ("title", &f.title),
                    ("text", &f.text),
                    ("separator", &f.separator),
                    ("start", &f.start),
                    ("duration", &f.duration),
                    ("end", &f.end),
                    ("cover", &f.cover),
                    ("show", &f.show),
                    ("next", &f.next),
                ];
                let empty: Vec<&str> = named
                    .iter()
                    .filter(|(_, v)| v.as_deref().is_some_and(|v| v.trim().is_empty()))
                    .map(|(n, _)| *n)
                    .collect();
                if !empty.is_empty() {
                    problems.push(format!(
                        "fill in or remove the empty `extract` field(s): {}",
                        empty.join(", ")
                    ));
                    // Empty selectors would only add confusing errors below.
                    return problems;
                }
                if f.title.is_none() && f.text.is_none() {
                    problems.push("`extract` needs `title` or `text`".into());
                }
                if f.separator.is_some() {
                    if self.schema < 2 {
                        problems.push("`separator` needs `schema = 2`".into());
                    }
                    if f.text.is_none() || f.artist.is_some() || f.title.is_some() {
                        problems.push(
                            "`separator` splits `text`: give `text`, without `artist` or `title`"
                                .into(),
                        );
                    }
                }
                if f.end.is_some() {
                    if self.schema < 2 {
                        problems.push("`end` needs `schema = 2`".into());
                    }
                    if f.start.is_none() || f.duration.is_some() {
                        problems.push(
                            "`end` gives the duration: give `start`, without `duration`".into(),
                        );
                    }
                }
            }
            Extract::Text(p) => {
                if !["title", "text"]
                    .iter()
                    .any(|g| p.pattern.contains(&format!("(?P<{g}>")))
                    && !["title", "text"]
                        .iter()
                        .any(|g| p.pattern.contains(&format!("(?<{g}>")))
                {
                    problems.push("`extract.pattern` needs a `title` or `text` group".into());
                }
            }
        }
        if let Err(e) = crate::extract::check(extract) {
            problems.push(e.to_string());
        }
        problems
    }

    /// The page to read and how; `None` for a recipe about the titles of the stream.
    pub fn page(&self) -> Option<(&Fetch, &Extract)> {
        self.fetch.as_ref().zip(self.extract.as_ref())
    }

    /// Whether the recipe applies to this station (Radio-Browser UUID) or stream URL.
    pub fn matches(&self, station_id: Option<&str>, stream: &str) -> bool {
        self.matches.matches(station_id, stream)
    }

    /// The polling hint, if the recipe gives one.
    pub fn every(&self) -> Option<SignedDuration> {
        self.fetch.as_ref()?.every.as_deref().and_then(parse_every)
    }

    /// Whether a title is not a track (jingle, ad, show…) according to `ignore`.
    pub fn ignores(&self, title: &str) -> bool {
        self.ignore.iter().any(|p| pattern_matches(p, title))
    }

    /// Artist and title of a title announced by the stream, when the recipe says they are not in the
    /// usual order; `None` otherwise, for a title it ignores, and for one without a dash.
    ///
    /// The artist is what follows the last dash, whatever it looks like: no station signature is
    /// looked for there.
    pub fn split_title(&self, text: &str) -> Option<(String, String)> {
        let Order::TitleArtist = self.order?;
        if self.ignores(text) {
            return None;
        }
        let (at, dash) = [" - ", " – ", " — "]
            .iter()
            .filter_map(|dash| Some((text.rfind(dash)?, *dash)))
            .max_by_key(|(at, _)| *at)?;
        let title = clean_text(&text[..at])?;
        let artist = clean_text(&text[at + dash.len()..])?;
        Some((artist, title))
    }

    /// The recipe without its tests, as published in `recipes.json`.
    pub fn published(&self) -> Recipe {
        Recipe {
            tests: Vec::new(),
            ..self.clone()
        }
    }

    /// The recipe as a TOML file (comments are not kept: written from a published list).
    pub fn to_toml(&self) -> String {
        toml::to_string_pretty(self).expect("recipe serializes to TOML")
    }
}

/// Whether the text matches a recipe pattern, compiled once per run (an invalid one, which
/// `problems` reports, matches nothing). Recipes are read on every poll; their patterns are few.
fn pattern_matches(pattern: &str, text: &str) -> bool {
    static CACHE: LazyLock<Mutex<HashMap<String, Option<regex_lite::Regex>>>> =
        LazyLock::new(Mutex::default);
    let mut cache = CACHE.lock().unwrap_or_else(|p| p.into_inner());
    if !cache.contains_key(pattern) {
        cache.insert(pattern.to_owned(), regex_lite::Regex::new(pattern).ok());
    }
    cache[pattern].as_ref().is_some_and(|re| re.is_match(text))
}

/// The form `match.streams` uses for a stream URL (`host[:port]/path`), to write a recipe for it.
pub fn stream_pattern(url: &str) -> Option<String> {
    normalize_stream(url)
}

/// `host[:port]/path`, lowercase, without scheme, query or trailing slash.
fn normalize_stream(url: &str) -> Option<String> {
    let rest = url
        .trim()
        .split_once("://")
        .map_or(url.trim(), |(_, rest)| rest);
    let rest = rest.split(['?', '#']).next()?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host.rsplit('@').next()?; // drop credentials
    let host = host
        .strip_suffix(":80")
        .or_else(|| host.strip_suffix(":443"))
        .unwrap_or(host);
    if host.is_empty() {
        return None;
    }
    Some(
        format!("{host}/{path}")
            .trim_end_matches('/')
            .to_ascii_lowercase(),
    )
}

fn parse_every(text: &str) -> Option<SignedDuration> {
    text.trim()
        .parse::<SignedDuration>()
        .ok()
        .filter(|d| d.is_positive())
}

/// JSON Schema of the recipe format (also valid for the TOML files, e.g. with Taplo).
pub fn json_schema() -> serde_json::Value {
    serde_json::to_value(schemars::schema_for!(Recipe)).expect("schema serializes")
}

#[cfg(test)]
mod tests {
    use super::*;

    const FREQUENCE7: &str = r#"
        schema = 1
        name = "Fréquence 7"
        match = { streams = ["live.aurafm.org/Frequence7"] }
        fetch = { url = "https://www.frequence7.net/player/", every = "30s" }
        ignore = ["^Fréquence 7"]

        [extract]
        type = "html"
        item = "li.event_0"
        artist = ".artist"
        title = ".title"
        start = ".played-at"
        duration = "@data-duration"
        next = "li.event_1"
    "#;

    #[test]
    fn reads_a_recipe() {
        let recipe = Recipe::from_toml(FREQUENCE7).unwrap();
        assert_eq!(recipe.name, "Fréquence 7");
        assert_eq!(recipe.every(), Some(SignedDuration::from_secs(30)));
        let Some(Extract::Html(fields)) = &recipe.extract else {
            panic!("html")
        };
        assert_eq!(fields.duration.as_deref(), Some("@data-duration"));
        assert!(recipe.ignores("Fréquence 7 - le direct"));
        assert!(!recipe.ignores("BLACK RAINBOWS - Children Of Fire"));
    }

    #[test]
    fn matches_streams_and_stations() {
        let mut recipe = Recipe::from_toml(FREQUENCE7).unwrap();
        recipe
            .matches
            .stations
            .push("96202f73-0601-11e8-ae97-52543be04c81".into());
        assert!(recipe.matches(None, "https://live.aurafm.org/Frequence7"));
        assert!(recipe.matches(None, "http://LIVE.aurafm.org:80/frequence7/"));
        assert!(recipe.matches(None, "https://live.aurafm.org/Frequence7?listener=1"));
        assert!(!recipe.matches(None, "https://live.aurafm.org/Frequence7HD"));
        assert!(!recipe.matches(None, "https://example.com/Frequence7"));
        assert!(recipe.matches(
            Some("96202F73-0601-11E8-AE97-52543BE04C81"),
            "https://cdn.example/x"
        ));

        recipe.matches.streams = vec!["stream.example.org/radio/*".into()];
        assert!(recipe.matches(None, "https://stream.example.org/radio/hd.mp3"));
        assert!(!recipe.matches(None, "https://stream.example.org/other"));
    }

    #[test]
    fn rejects_bad_recipes() {
        let bad =
            |from: &str, to: &str| Recipe::from_toml(&FREQUENCE7.replace(from, to)).unwrap_err();
        assert!(matches!(
            bad("schema = 1", "schema = 7"),
            LoadError::NewerSchema(7)
        ));
        assert!(matches!(bad("schema = 1", ""), LoadError::Invalid(_)));
        let LoadError::Invalid(e) = bad("every = \"30s\"", "every = \"2s\"") else {
            panic!()
        };
        assert!(e.contains("minimum"), "{e}");
        let LoadError::Invalid(e) = bad("\"live.aurafm", "\"https://live.aurafm") else {
            panic!()
        };
        assert!(e.contains("scheme"), "{e}");
        let LoadError::Invalid(e) = bad("li.event_0", "li[[") else {
            panic!()
        };
        assert!(e.contains("selector"), "{e}");
        let LoadError::Invalid(e) = bad("type = \"html\"", "type = \"html\"\ncolour = \"red\"")
        else {
            panic!()
        };
        assert!(e.contains("colour"), "{e}");
    }

    #[test]
    fn separator_needs_schema_2_and_text_alone() {
        let recipe = |schema: u32, fields: &str| {
            Recipe::from_toml(&format!(
                r#"schema = {schema}
name = "Mouv'"
match = {{ streams = ["example.org/live"] }}
fetch = {{ url = "https://example.org/live" }}
[extract]
type = "json"
{fields}
"#
            ))
        };
        let invalid = |schema: u32, fields: &str| match recipe(schema, fields) {
            Err(LoadError::Invalid(e)) => e,
            other => panic!("{fields}: {other:?}"),
        };
        assert!(recipe(2, "text = \"line\"\nseparator = \" • \"").is_ok());
        assert!(recipe(2, "title = \"title\"").is_ok());
        let e = invalid(1, "text = \"line\"\nseparator = \" • \"");
        assert!(e.contains("schema = 2"), "{e}");
        let e = invalid(2, "text = \"line\"\nseparator = \" \"");
        assert!(e.contains("empty") && e.contains("separator"), "{e}");
        for fields in [
            "title = \"title\"\nseparator = \" • \"",
            "text = \"line\"\ntitle = \"title\"\nseparator = \" • \"",
            "text = \"line\"\nartist = \"artist\"\nseparator = \" • \"",
        ] {
            let e = invalid(2, fields);
            assert!(e.contains("splits `text`"), "{e}");
        }
    }

    #[test]
    fn end_needs_schema_2_and_a_start_without_duration() {
        let recipe = |schema: u32, fields: &str| {
            Recipe::from_toml(&format!(
                r#"schema = {schema}
name = "FIP"
match = {{ streams = ["example.org/live"] }}
fetch = {{ url = "https://example.org/live" }}
[extract]
type = "json"
title = "title"
{fields}
"#
            ))
        };
        let invalid = |schema, fields: &str| match recipe(schema, fields) {
            Err(LoadError::Invalid(e)) => e,
            other => panic!("{fields}: {other:?}"),
        };
        assert!(recipe(2, "start = \"start\"\nend = \"end\"").is_ok());
        let e = invalid(1, "start = \"start\"\nend = \"end\"");
        assert!(e.contains("`end` needs `schema = 2`"), "{e}");
        let e = invalid(2, "end = \"end\"");
        assert!(e.contains("give `start`"), "{e}");
        let e = invalid(2, "start = \"start\"\nduration = \"d\"\nend = \"end\"");
        assert!(e.contains("without `duration`"), "{e}");
        let e = invalid(2, "start = \"start\"\nend = \"\"");
        assert!(e.contains("empty") && e.contains("end"), "{e}");
    }

    const BLV: &str = r#"
        schema = 3
        name = "Radio BLV"
        match = { streams = ["live.aurafm.org/RadioBLV"] }
        ignore = ['^Jingle Radio BLV$', '(?i)^\[([ée]mission|spot)\]']

        [[test]]
        ignored = ["Jingle Radio BLV", "[Emission] Chez Tonton"]
        kept = ["Kalandra - Till The End"]
    "#;

    fn invalid(text: &str) -> String {
        match Recipe::from_toml(text) {
            Err(LoadError::Invalid(e)) => e,
            other => panic!("{text}: {other:?}"),
        }
    }

    #[test]
    fn a_recipe_without_a_page_only_ignores_titles() {
        let recipe = Recipe::from_toml(BLV).unwrap();
        assert!(recipe.page().is_none());
        assert_eq!(recipe.every(), None);
        assert!(recipe.ignores("[Emission] Chez Tonton"));
        assert!(!recipe.ignores("Kalandra - Till The End"));
        let published = recipe.published();
        assert_eq!(Recipe::from_toml(&published.to_toml()).unwrap(), published);

        let e = invalid(&BLV.replace("schema = 3", "schema = 2"));
        assert!(e.contains("schema = 3"), "{e}");
        let without_ignore: String = BLV
            .lines()
            .filter(|l| !l.contains("ignore = "))
            .map(|l| format!("{l}\n"))
            .collect();
        let e = invalid(&without_ignore);
        assert!(e.contains("needs `ignore` or `order`"), "{e}");
    }

    const TITLE_FIRST: &str = r#"
        schema = 3
        name = "RDB"
        match = { streams = ["vps.cbad.fr/rdb.mp3"] }
        order = "title-artist"
        ignore = [' - RDB$']
    "#;

    #[test]
    fn titles_announced_before_their_artist_are_split_that_way() {
        let recipe = Recipe::from_toml(TITLE_FIRST).unwrap();
        let split = |text: &str| recipe.split_title(text);
        let parts = |artist: &str, title: &str| Some((artist.to_owned(), title.to_owned()));
        assert_eq!(
            split("Californication - Red Hot Chili Peppers"),
            parts("Red Hot Chili Peppers", "Californication")
        );
        // The artist comes last: a dash in the title stays there.
        assert_eq!(
            split("O Cantar De Traballo - Manana - Radio Tutti (St Etienne)"),
            parts("Radio Tutti (St Etienne)", "O Cantar De Traballo - Manana")
        );
        assert_eq!(
            split(" Feeling  \u{2013} will.i.am "),
            parts("will.i.am", "Feeling")
        );
        // Not a track, no dash, a side missing: nothing to split.
        for text in [
            "Flash infos - RDB",
            "RDB RADIO DES BOUTIERES",
            " - Air",
            "Air - ",
        ] {
            assert_eq!(split(text), None, "{text}");
        }
        // Without `order`, the app reads the title as usual.
        let usual = Recipe::from_toml(BLV).unwrap();
        assert_eq!(usual.split_title("Kalandra - Till The End"), None);
        assert_eq!(Recipe::from_toml(&recipe.to_toml()).unwrap(), recipe);
    }

    #[test]
    fn order_needs_schema_3_and_no_page() {
        let alone = TITLE_FIRST.replace("ignore = [' - RDB$']", "");
        assert!(Recipe::from_toml(&alone).is_ok(), "`ignore` is optional");
        let e = invalid(&TITLE_FIRST.replace("title-artist", "sideways"));
        assert!(e.contains("title-artist"), "{e}");
        let order = "order = \"title-artist\"\n";
        let e = invalid(&format!("{order}{FREQUENCE7}"));
        assert!(e.contains("`order` needs `schema = 3`"), "{e}");
        let newer = FREQUENCE7.replace("schema = 1", "schema = 3");
        let e = invalid(&format!("{order}{newer}"));
        assert!(e.contains("without a page"), "{e}");
    }

    #[test]
    fn fetch_and_extract_go_together() {
        let fetch_only = BLV.replace(
            "ignore = ",
            "fetch = { url = \"https://example.org/\" }\n        ignore = ",
        );
        let e = invalid(&fetch_only);
        assert!(e.contains("go together"), "{e}");
        let extract_only = format!("{BLV}\n[extract]\ntype = \"html\"\ntitle = \".t\"\n");
        let e = invalid(&extract_only);
        assert!(e.contains("go together"), "{e}");
    }

    #[test]
    fn a_test_has_a_page_or_titles() {
        let with_test = |test: &str| {
            format!(
                "{}\n[[test]]\n{test}\n",
                BLV.split("[[test]]").next().unwrap()
            )
        };
        let e = invalid(&with_test(""));
        assert!(e.contains("`page`, or `ignored` or `kept`"), "{e}");
        let e = invalid(&with_test("page = \"a.html\"\nkept = [\"A - B\"]"));
        assert!(e.contains("not both"), "{e}");
        let e = invalid(&with_test("kept = [\"A - B\"]\ntitle = \"B\""));
        assert!(e.contains("not both"), "{e}");
        let e = invalid(&with_test("page = \"a.html\""));
        assert!(e.contains("reads no page"), "{e}");
        let titles = "\n[[test]]\nkept = [\"A - B\"]\n";
        let e = invalid(&format!("{FREQUENCE7}{titles}"));
        assert!(e.contains("schema = 3"), "{e}");
        let newer = FREQUENCE7.replace("schema = 1", "schema = 3");
        assert!(Recipe::from_toml(&format!("{newer}{titles}")).is_ok());
    }

    #[test]
    fn schema_describes_the_format() {
        let schema = json_schema().to_string();
        assert!(
            schema.contains("\"streams\"") && schema.contains("\"html\""),
            "{schema}"
        );
    }

    #[test]
    fn toml_export_reads_back() {
        let recipe = Recipe::from_toml(FREQUENCE7).unwrap().published();
        let text = recipe.to_toml();
        assert_eq!(Recipe::from_toml(&text).unwrap(), recipe, "{text}");
    }
}

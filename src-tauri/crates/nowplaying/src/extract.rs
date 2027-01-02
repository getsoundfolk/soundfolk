// SPDX-License-Identifier: MPL-2.0
//! Reading a page as a recipe says.

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex};

use regex_lite::Regex;
use scraper::{ElementRef, Html, Selector};
use serde_json::Value;

use crate::recipe::{Extract, Fields, Recipe};
use crate::value::{
    clean_text, collapse, duration_from_secs, parse_duration, parse_start, start_from_number,
};
use crate::{clock, ExtractError, RawTrack, Snapshot, Start};
use jiff::SignedDuration;

/// Reads the page with the recipe, and drops the titles the recipe ignores.
pub fn read(recipe: &Recipe, page: &str) -> Result<Snapshot, ExtractError> {
    let (_, how) = recipe
        .page()
        .ok_or_else(|| ExtractError::Recipe("no page to read".into()))?;
    let mut snapshot = extract(how, page)?;
    let separator = match how {
        Extract::Html(fields) | Extract::Json(fields) => fields.separator.as_deref(),
        Extract::Text(_) => None,
    };
    if let Some(separator) = separator {
        for track in snapshot.current.iter_mut().chain(&mut snapshot.next) {
            split(track, separator);
        }
    }
    let ignored = |t: &RawTrack| {
        // No artist after the split: a show or a slogan, not a track.
        (separator.is_some() && t.artist.is_none())
            || t.title.as_deref().is_some_and(|title| {
                let shown = crate::artist_title(t.artist.as_deref(), title);
                recipe.ignores(&shown) || recipe.ignores(title)
            })
    };
    if snapshot.current.as_ref().is_some_and(ignored) {
        snapshot.current = None;
    }
    // An ignored next track (a jingle, a show hours away) only says when the current one ends at
    // the latest: other tracks may come before it.
    if let (Some(current), Some(first)) = (&snapshot.current, snapshot.next.first())
        && current.duration.is_none()
        && ignored(first)
    {
        snapshot.current_at_most = gap(current.start, first.start);
    }
    snapshot.next.retain(|t| !ignored(t));
    Ok(snapshot)
}

/// Splits a whole text, read as the title, at the first separator; left as it is without one, or
/// when a side is empty.
fn split(track: &mut RawTrack, separator: &str) {
    let parts = track
        .title
        .as_deref()
        .and_then(|text| text.split_once(separator))
        .and_then(|(artist, title)| Some((collapse(artist)?, collapse(title)?)));
    if let Some((artist, title)) = parts {
        track.artist = Some(artist);
        track.title = Some(title);
    }
}

/// The time from one start to the next, when both are of the same kind.
fn gap(from: Option<Start>, to: Option<Start>) -> Option<SignedDuration> {
    let gap = match (from?, to?) {
        (Start::At(a), Start::At(b)) => b.duration_since(a),
        (Start::Local(a), Start::Local(b)) => clock::forward_gap(a, b),
        _ => return None,
    };
    gap.is_positive().then_some(gap)
}

/// The duration from `start` to `end`. A longer one is an end before the start on a 24-hour clock,
/// or a mistake: no track lasts 12 hours.
fn until_end(start: Option<Start>, end: Option<Start>) -> Option<SignedDuration> {
    gap(start, end).filter(|d| *d < SignedDuration::from_hours(12))
}

/// Reads the page as `extract` says. Selectors and patterns are compiled on the first read and
/// kept: a recipe is read on every poll.
pub fn extract(extract: &Extract, page: &str) -> Result<Snapshot, ExtractError> {
    match extract {
        Extract::Html(fields) => Ok(read_html(cached_html(fields)?.as_ref(), page)),
        Extract::Json(fields) => read_json(fields, page),
        Extract::Text(p) => Ok(read_text(cached_pattern(&p.pattern)?.as_ref(), page)),
    }
}

/// A recipe's HTML fields, compiled once per run (keyed by what they say). An invalid one is
/// compiled again on each read, as it errors at once; recipes are few.
fn cached_html(fields: &Fields) -> Result<Arc<HtmlFields>, ExtractError> {
    static CACHE: LazyLock<Mutex<HashMap<String, Arc<HtmlFields>>>> = LazyLock::new(Mutex::default);
    let key = format!("{fields:?}");
    if let Some(found) = CACHE.lock().unwrap_or_else(|p| p.into_inner()).get(&key) {
        return Ok(found.clone());
    }
    let compiled = Arc::new(HtmlFields::new(fields)?);
    CACHE
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .insert(key, compiled.clone());
    Ok(compiled)
}

/// A recipe's text pattern, compiled once per run.
fn cached_pattern(pattern: &str) -> Result<Arc<Regex>, ExtractError> {
    static CACHE: LazyLock<Mutex<HashMap<String, Arc<Regex>>>> = LazyLock::new(Mutex::default);
    if let Some(found) = CACHE.lock().unwrap_or_else(|p| p.into_inner()).get(pattern) {
        return Ok(found.clone());
    }
    let compiled =
        Arc::new(Regex::new(pattern).map_err(|e| ExtractError::Recipe(format!("pattern: {e}")))?);
    CACHE
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .insert(pattern.to_owned(), compiled.clone());
    Ok(compiled)
}

/// Whether the selectors and the pattern compile (for `Recipe::problems`).
pub(crate) fn check(extract: &Extract) -> Result<(), ExtractError> {
    match extract {
        Extract::Html(fields) => HtmlFields::new(fields).map(drop),
        Extract::Json(_) => Ok(()),
        Extract::Text(p) => Regex::new(&p.pattern)
            .map(drop)
            .map_err(|e| ExtractError::Recipe(format!("pattern: {e}"))),
    }
}

// ── HTML ────────────────────────────────────────────────────────────────────

/// `selector`, `selector@attribute` or `@attribute`.
pub(crate) struct HtmlField {
    selector: Option<Selector>,
    attribute: Option<String>,
}

impl HtmlField {
    fn parse(spec: &str) -> Result<Self, ExtractError> {
        let spec = spec.trim();
        let (selector, attribute) = match spec.rsplit_once('@') {
            Some((sel, attr))
                if !attr.is_empty()
                    && attr
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ':')) =>
            {
                (sel.trim(), Some(attr.to_owned()))
            }
            _ => (spec, None),
        };
        let selector = if selector.is_empty() {
            None
        } else {
            Some(selector_of(selector)?)
        };
        Ok(Self {
            selector,
            attribute,
        })
    }

    /// First value found under `scope` (the scope itself when there is no selector). The HTML parser
    /// already decoded its references.
    fn value(&self, scope: ElementRef<'_>) -> Option<String> {
        let element = match &self.selector {
            Some(selector) => scope.select(selector).next()?,
            None => scope,
        };
        match &self.attribute {
            Some(name) => element.value().attr(name).and_then(collapse),
            None => collapse(&element.text().collect::<String>()),
        }
    }
}

fn selector_of(text: &str) -> Result<Selector, ExtractError> {
    Selector::parse(text).map_err(|e| ExtractError::Recipe(format!("CSS selector {text:?}: {e}")))
}

pub(crate) struct HtmlFields {
    item: Option<Selector>,
    artist: Option<HtmlField>,
    title: Option<HtmlField>,
    text: Option<HtmlField>,
    start: Option<HtmlField>,
    duration: Option<HtmlField>,
    end: Option<HtmlField>,
    cover: Option<HtmlField>,
    show: Option<HtmlField>,
    next: Option<Selector>,
}

impl HtmlFields {
    fn new(f: &Fields) -> Result<Self, ExtractError> {
        let field = |spec: &Option<String>| spec.as_deref().map(HtmlField::parse).transpose();
        let selector = |spec: &Option<String>| spec.as_deref().map(selector_of).transpose();
        Ok(Self {
            item: selector(&f.item)?,
            artist: field(&f.artist)?,
            title: field(&f.title)?,
            text: field(&f.text)?,
            start: field(&f.start)?,
            duration: field(&f.duration)?,
            end: field(&f.end)?,
            cover: field(&f.cover)?,
            show: field(&f.show)?,
            next: selector(&f.next)?,
        })
    }

    fn track(&self, scope: ElementRef<'_>) -> Option<RawTrack> {
        let get = |field: &Option<HtmlField>| field.as_ref().and_then(|f| f.value(scope));
        let time = |field| get(field).and_then(|s| parse_start(&s));
        let start = time(&self.start);
        let track = raw_track(
            get(&self.artist),
            get(&self.title),
            get(&self.text),
            start,
            get(&self.duration)
                .and_then(|d| parse_duration(&d))
                .or_else(|| until_end(start, time(&self.end))),
            get(&self.cover),
        );
        (!track.is_empty()).then_some(track)
    }
}

fn read_html(fields: &HtmlFields, page: &str) -> Snapshot {
    let document = Html::parse_document(page);
    let root = document.root_element();
    let current = match &fields.item {
        Some(item) => root.select(item).next().and_then(|el| fields.track(el)),
        None => fields.track(root),
    };
    let next = fields
        .next
        .as_ref()
        .map(|sel| root.select(sel).filter_map(|el| fields.track(el)).collect())
        .unwrap_or_default();
    let show = fields.show.as_ref().and_then(|f| f.value(root));
    Snapshot {
        current,
        next,
        show,
        ..Snapshot::default()
    }
}

/// A track from its fields; `text` (`Artist - Title` in one value) fills in a missing title.
fn raw_track(
    artist: Option<String>,
    title: Option<String>,
    text: Option<String>,
    start: Option<crate::Start>,
    duration: Option<crate::SignedDuration>,
    cover: Option<String>,
) -> RawTrack {
    let (artist, title) = match (artist, title) {
        (artist, Some(title)) => (artist, Some(title)),
        // Artist alone: still a track, e.g. a page listing only the performer.
        (Some(artist), None) if text.is_none() => (None, Some(artist)),
        (_, None) => (None, text),
    };
    RawTrack {
        artist,
        title,
        start,
        duration,
        cover,
    }
}

// ── JSON ────────────────────────────────────────────────────────────────────

fn read_json(fields: &Fields, page: &str) -> Result<Snapshot, ExtractError> {
    let document: Value =
        serde_json::from_str(page).map_err(|e| ExtractError::Json(e.to_string()))?;
    let scope = match &fields.item {
        Some(path) => lookup(&document, path),
        None => Some(&document),
    };
    let current = scope.and_then(|item| json_track(fields, item));
    let next = match fields.next.as_deref().and_then(|p| lookup(&document, p)) {
        Some(Value::Array(items)) => items.iter().filter_map(|i| json_track(fields, i)).collect(),
        Some(item) => json_track(fields, item).into_iter().collect(),
        None => Vec::new(),
    };
    let show = fields
        .show
        .as_deref()
        .and_then(|p| lookup(&document, p))
        .and_then(json_text);
    Ok(Snapshot {
        current,
        next,
        show,
        ..Snapshot::default()
    })
}

fn json_track(fields: &Fields, item: &Value) -> Option<RawTrack> {
    let get = |path: &Option<String>| path.as_deref().and_then(|p| lookup(item, p));
    let text = |path: &Option<String>| get(path).and_then(json_text);
    let time = |path: &Option<String>| {
        get(path).and_then(|v| match v {
            Value::Number(n) => n.as_f64().and_then(start_from_number),
            Value::String(s) => parse_start(s),
            _ => None,
        })
    };
    let start = time(&fields.start);
    let duration = get(&fields.duration)
        .and_then(|v| match v {
            Value::Number(n) => n.as_f64().and_then(duration_from_secs),
            Value::String(s) => parse_duration(s),
            _ => None,
        })
        .or_else(|| until_end(start, time(&fields.end)));
    let track = raw_track(
        text(&fields.artist),
        text(&fields.title),
        text(&fields.text),
        start,
        duration,
        text(&fields.cover),
    );
    (!track.is_empty()).then_some(track)
}

/// `a.b.0.c`: object keys and array indexes.
fn lookup<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.')
        .filter(|s| !s.is_empty())
        .try_fold(value, |v, key| match v {
            Value::Object(map) => map.get(key),
            Value::Array(items) => items.get(key.parse::<usize>().ok()?),
            _ => None,
        })
}

fn json_text(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => clean_text(s),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

// ── Text ────────────────────────────────────────────────────────────────────

/// A pattern may read a JSON page, whose strings escape accents and quotes (`\u00ed`, `\"`). A text
/// that is not the inside of a JSON string is left as written.
fn decode_json_escapes(text: &str) -> Cow<'_, str> {
    if !text.contains('\\') {
        return Cow::Borrowed(text);
    }
    serde_json::from_str(&format!("\"{text}\"")).map_or(Cow::Borrowed(text), Cow::Owned)
}

fn read_text(re: &Regex, page: &str) -> Snapshot {
    let Some(caps) = re.captures(page) else {
        return Snapshot::default();
    };
    let group = |name: &str| {
        caps.name(name)
            .and_then(|m| clean_text(&decode_json_escapes(m.as_str())))
    };
    let track = raw_track(
        group("artist"),
        group("title"),
        group("text"),
        group("start").and_then(|s| parse_start(&s)),
        group("duration").and_then(|d| parse_duration(&d)),
        None,
    );
    Snapshot {
        current: (!track.is_empty()).then_some(track),
        ..Snapshot::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recipe::Pattern;
    use crate::{SignedDuration, Start, Time};

    const PLAYLIST: &str = r#"<ul class="current-playlist">
        <li class="event_-1 track" data-duration="229">
            <span class="played-at">22:32:40</span>
            <span class="artist">AFRO CUBAN ALL STARS</span>
            <span class="title">Elubé chango</span>
        </li>
        <li class="event_0 track" data-duration="276">
            <span class="played-at">22:36:51</span>
            <span class="artist">MELLOW MOOD / ANTHONY B</span>
            <span class="title">Home or Abroad (feat Anthony B &amp; Dub Inc)</span>
        </li>
        <li class="event_1 track" data-duration="103">
            <span class="played-at">22:41:27</span>
            <span class="artist">THE LINDA LINDAS</span>
            <span class="title">Nino</span>
        </li></ul>"#;

    fn html_fields() -> Fields {
        Fields {
            item: Some("li.event_0".into()),
            artist: Some(".artist".into()),
            title: Some(".title".into()),
            start: Some(".played-at".into()),
            duration: Some("@data-duration".into()),
            next: Some("li.event_1, li.event_2".into()),
            ..Fields::default()
        }
    }

    #[test]
    fn html_reads_current_and_next() {
        let snapshot = extract(&Extract::Html(html_fields()), PLAYLIST).unwrap();
        let current = snapshot.current.unwrap();
        assert_eq!(current.artist.as_deref(), Some("MELLOW MOOD / ANTHONY B"));
        assert_eq!(
            current.title.as_deref(),
            Some("Home or Abroad (feat Anthony B & Dub Inc)")
        );
        assert_eq!(
            current.start,
            Some(Start::Local(Time::constant(22, 36, 51, 0)))
        );
        assert_eq!(current.duration, Some(SignedDuration::from_secs(276)));
        assert_eq!(snapshot.next.len(), 1);
        assert_eq!(snapshot.next[0].title.as_deref(), Some("Nino"));
    }

    #[test]
    fn html_missing_item_gives_nothing() {
        let snapshot = extract(&Extract::Html(html_fields()), "<ul></ul>").unwrap();
        assert_eq!(snapshot, Snapshot::default());
    }

    #[test]
    fn html_text_field_and_attribute_on_child() {
        let fields = Fields {
            text: Some("#now".into()),
            cover: Some("img.cover@src".into()),
            ..Fields::default()
        };
        let page = r#"<p id="now"> Air -  Sexy Boy </p><img class="cover" src="https://x/c.jpg">"#;
        let current = extract(&Extract::Html(fields), page)
            .unwrap()
            .current
            .unwrap();
        assert_eq!(
            (current.artist, current.title.as_deref()),
            (None, Some("Air - Sexy Boy"))
        );
        assert_eq!(current.cover.as_deref(), Some("https://x/c.jpg"));
    }

    #[test]
    fn json_reads_paths_numbers_and_arrays() {
        let fields = Fields {
            item: Some("now_playing.song".into()),
            artist: Some("artist".into()),
            title: Some("title".into()),
            start: Some("played_at".into()),
            duration: Some("duration".into()),
            next: Some("upcoming".into()),
            show: Some("show.name".into()),
            ..Fields::default()
        };
        let page = r#"{"now_playing": {"song": {"artist": "Air", "title": "Sexy Boy",
            "played_at": 1793828211, "duration": 298}},
            "upcoming": [{"artist": "Moby", "title": "Porcelain"}, {"title": 1999}],
            "show": {"name": "Morning"}}"#;
        let snapshot = extract(&Extract::Json(fields), page).unwrap();
        let current = snapshot.current.unwrap();
        assert_eq!(current.title.as_deref(), Some("Sexy Boy"));
        assert_eq!(
            current.start,
            Some(Start::At(
                crate::Timestamp::from_second(1_793_828_211).unwrap()
            ))
        );
        assert_eq!(current.duration, Some(SignedDuration::from_secs(298)));
        assert_eq!(snapshot.next.len(), 2);
        assert_eq!(snapshot.next[1].title.as_deref(), Some("1999"));
        assert_eq!(snapshot.show.as_deref(), Some("Morning"));
        assert!(matches!(
            extract(&Extract::Json(Fields::default()), "<html>"),
            Err(ExtractError::Json(_))
        ));
    }

    #[test]
    fn text_pattern() {
        let pattern = Pattern {
            pattern: r"Now: (?<artist>[^/]+) / (?<title>[^<]+)<".into(),
        };
        let current = extract(&Extract::Text(pattern), "<b>Now: Air / Sexy Boy</b>")
            .unwrap()
            .current
            .unwrap();
        assert_eq!(
            (current.artist.as_deref(), current.title.as_deref()),
            (Some("Air"), Some("Sexy Boy"))
        );
    }

    #[test]
    fn text_decodes_json_escapes() {
        let read = |page: &str| {
            let pattern = Pattern {
                pattern: r#""title":"(?<title>(?:[^"\\]|\\.)*)""#.into(),
            };
            let snapshot = extract(&Extract::Text(pattern), page).unwrap();
            snapshot.current.unwrap().title.unwrap()
        };
        assert_eq!(read(r#"{"title":"Rosal\u00eda"}"#), "Rosalía");
        assert_eq!(
            read(r#"{"title":"\"Heroes\" \/ Live \ud83c\udfb8"}"#),
            "\"Heroes\" / Live 🎸"
        );
        assert_eq!(
            read(r#"{"title":"Guns N\u0026#039; Roses"}"#),
            "Guns N' Roses"
        );
        // Not JSON escapes: left as written.
        assert_eq!(read(r#"{"title":"Low \ High"}"#), r"Low \ High");
        assert_eq!(read(r#"{"title":"Half \ud83c"}"#), r"Half \ud83c");
    }

    fn names(track: &RawTrack) -> (Option<&str>, Option<&str>) {
        (track.artist.as_deref(), track.title.as_deref())
    }

    #[test]
    fn separator_splits_text_and_drops_what_has_none() {
        let recipe = crate::recipe::Recipe::from_toml(
            r#"schema = 2
name = "Mouv'"
match = { streams = ["example.org/live"] }
fetch = { url = "https://example.org/live" }
ignore = ["^Mouv' - "]
[extract]
type = "json"
item = "now"
text = "line"
separator = " • "
start = "start"
next = "next"
"#,
        )
        .unwrap();
        let page = |now: &str, next: &str| {
            format!(
                r#"{{"now": {{"line": "{now}", "start": 1798803016}},
                "next": [{{"line": "{next}", "start": 1798803286}}]}}"#
            )
        };

        // The first separator splits; quotes and dashes stay as they are.
        let snapshot = read(
            &recipe,
            &page(r#"A - B • Say \"hi\" • live"#, "JHENE AIKO • So good"),
        )
        .unwrap();
        let current = snapshot.current.unwrap();
        assert_eq!(names(&current), (Some("A - B"), Some("Say \"hi\" • live")));
        assert_eq!(current.duration, None);
        assert_eq!(
            names(&snapshot.next[0]),
            (Some("JHENE AIKO"), Some("So good"))
        );

        // Without it, or with nothing on one side: a show, not a track.
        for line in ["Ici on parle d'ici", "Ici • ", " • Ici", ""] {
            let snapshot = read(&recipe, &page(line, "A • B")).unwrap();
            assert_eq!(snapshot.current, None, "{line:?}");
            assert_eq!(snapshot.next.len(), 1);
        }

        // A show coming up still says when the current track ends at the latest.
        let snapshot = read(&recipe, &page("A • B", "Ici on parle d'ici")).unwrap();
        assert!(snapshot.next.is_empty());
        assert_eq!(
            snapshot.current_at_most,
            Some(SignedDuration::from_secs(270))
        );

        // `ignore` sees the track once split.
        let snapshot = read(&recipe, &page("Mouv' • La Playlist", "A • B")).unwrap();
        assert_eq!(snapshot.current, None);
    }

    #[test]
    fn separator_splits_html_text() {
        let recipe = crate::recipe::Recipe::from_toml(
            r#"schema = 2
name = "X"
match = { streams = ["example.org/live"] }
fetch = { url = "https://example.org/live" }
[extract]
type = "html"
text = ".now"
separator = " / "
"#,
        )
        .unwrap();
        let snapshot = read(&recipe, "<p class=now>Air\n / <b>Sexy Boy</b></p>").unwrap();
        assert_eq!(
            names(&snapshot.current.unwrap()),
            (Some("Air"), Some("Sexy Boy"))
        );
    }

    #[test]
    fn ignored_next_track_bounds_the_current_one() {
        let recipe = crate::recipe::Recipe::from_toml(
            r#"schema = 1
name = "LibreTime"
match = { streams = ["example.org/live"] }
fetch = { url = "https://example.org/live-info" }
ignore = ["(?i)^top"]
[extract]
type = "json"
item = "current"
title = "title"
start = "starts"
next = "next"
"#,
        )
        .unwrap();
        let page = |next: &str| {
            format!(
                r#"{{"current": {{"title": "Les douze maisons", "starts": "2026-11-06 09:57:52"}},
                "next": {{"title": "{next}", "starts": "2026-11-06 10:00:00"}}}}"#
            )
        };
        let snapshot = read(&recipe, &page("top 10h")).unwrap();
        assert!(snapshot.next.is_empty());
        assert_eq!(
            snapshot.current_at_most,
            Some(SignedDuration::from_secs(128))
        );
        // Other tracks may come before it: no duration made up.
        assert_eq!(snapshot.current.unwrap().duration, None);
        // A next track that is kept gives the end itself.
        let snapshot = read(&recipe, &page("Nino")).unwrap();
        assert_eq!(snapshot.current_at_most, None);
        assert_eq!(snapshot.current.unwrap().duration, None);
    }

    #[test]
    fn json_end_gives_the_duration() {
        let recipe = crate::recipe::Recipe::from_toml(
            r#"schema = 2
name = "FIP"
match = { streams = ["example.org/live"] }
fetch = { url = "https://example.org/live" }
ignore = ["^La radio - "]
[extract]
type = "json"
item = "now"
title = "title"
artist = "artist"
start = "start"
end = "end"
next = "next"
"#,
        )
        .unwrap();
        // FIP at 16:05: the next entry is the show of 19:00, other tracks come before it.
        let page = |end: &str| {
            format!(
                r#"{{"now": {{"title": "Freeway", "artist": "Vince Guaraldi",
                "start": 1798815694, "end": {end}}},
                "next": [{{"title": "Club Jazzafip", "artist": "La radio",
                "start": 1798826400, "end": 1798830000}}]}}"#
            )
        };
        let snapshot = read(&recipe, &page("1798815916")).unwrap();
        assert_eq!(snapshot.current_at_most, None);
        assert_eq!(
            snapshot.current.unwrap().duration,
            Some(SignedDuration::from_secs(222))
        );
        // No end, or one that makes no sense: unknown, but before the show.
        for end in ["null", "1798815694", "1798815000", "1798915694"] {
            let snapshot = read(&recipe, &page(end)).unwrap();
            assert_eq!(snapshot.current.unwrap().duration, None, "{end}");
            assert_eq!(
                snapshot.current_at_most,
                Some(SignedDuration::from_secs(10_706)),
                "{end}"
            );
        }
    }

    #[test]
    fn html_end_gives_the_duration() {
        let fields = Fields {
            title: Some("b".into()),
            start: Some(".from".into()),
            end: Some(".to".into()),
            ..Fields::default()
        };
        let duration = |to: &str| {
            let page = format!("<i class=from>23:58:00</i><b>Nino</b><i class=to>{to}</i>");
            let snapshot = extract(&Extract::Html(fields.clone()), &page).unwrap();
            snapshot.current.unwrap().duration
        };
        assert_eq!(duration("00:03:00"), Some(SignedDuration::from_secs(300)));
        // Just before the start: not a track of almost a day.
        assert_eq!(duration("23:57:58"), None);
    }

    #[test]
    fn json_and_text_decode_html_references_once() {
        let fields = Fields {
            artist: Some("artist".into()),
            title: Some("title".into()),
            ..Fields::default()
        };
        let page = r#"{"artist": "Simon &amp; Garfunkel", "title": "A &amp;lt; B"}"#;
        let current = extract(&Extract::Json(fields), page)
            .unwrap()
            .current
            .unwrap();
        assert_eq!(current.artist.as_deref(), Some("Simon & Garfunkel"));
        assert_eq!(current.title.as_deref(), Some("A &lt; B"));

        let pattern = Pattern {
            pattern: "now: (?P<text>.+)".into(),
        };
        let current = extract(
            &Extract::Text(pattern),
            "now: Guns N&#039; Roses - Patience",
        )
        .unwrap()
        .current
        .unwrap();
        assert_eq!(current.title.as_deref(), Some("Guns N' Roses - Patience"));
    }

    /// The HTML parser already decoded the page: what is left is the title's own text.
    #[test]
    fn html_is_not_decoded_twice() {
        let fields = Fields {
            title: Some("p".into()),
            ..Fields::default()
        };
        let current = extract(&Extract::Html(fields), "<p>Writing &amp;amp; in HTML</p>")
            .unwrap()
            .current
            .unwrap();
        assert_eq!(current.title.as_deref(), Some("Writing &amp; in HTML"));
    }
}

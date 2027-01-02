// SPDX-License-Identifier: MPL-2.0
//! Title from the web, for streams that do not announce it (see `docs/08-now-playing.md`).
//!
//! For each playback, in this order:
//! 1. a **recipe** matching the station (local recipes first, then the shipped ones): its page
//!    is read from the start;
//! 2. otherwise, once the stream is open and has announced nothing for a while, the streaming
//!    **server's status page** (Icecast, Shoutcast), if it has the expected shape.
//!
//! A title announced by the stream itself always wins: the task stops as soon as one arrives.
//! An **AzuraCast** server's API is still read then, once per ICY title, for the details of the
//! track heard (artist and title apart, start, length, cover, next track); the title shown stays
//! the stream's.
//! The page is read only while the station plays, at the rate the tracker decides (minimum
//! interval, hourly cap, jitter), with an identifiable User-Agent.
//!
//! When the recipes change (the user saved a local file), the playback switches to the new
//! recipe at once, without interrupting the sound, and the user is told what it read.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use reqwest::{Client, Url};
use soundfolk_nowplaying::adapters::Adapter;
use soundfolk_nowplaying::check;
use soundfolk_nowplaying::clock::Offset;
use soundfolk_nowplaying::tracker::{OnAir, Policy, Scheduled, Tracker};
use soundfolk_nowplaying::{extract, RawTrack, SignedDuration, Snapshot, Start, Timestamp};

use crate::audio::{Cancel, Reporter, StationRef, TitleSource, TrackInfo};
use crate::http::page::fetch;
use crate::http::public_net;
use crate::recipes::{Change, Entry, RecipeSet, Recipes};

mod server;
mod share;
mod status;
mod wait;

pub use status::{
    LocalError, RecipeNotice, RecipeRef, RecipeTest, SourceState, TitleStatus, WebEvent,
    WebListener,
};
use wait::{until, Changes};

/// Network and audio buffers between the broadcast and what the listener hears (the output
/// buffer holds up to 2 s, servers send a few seconds in a burst on connect).
const AUDIO_LATENCY: SignedDuration = SignedDuration::from_secs(3);

/// The playback being followed.
#[derive(Clone)]
struct Session {
    id: u64,
    station: StationRef,
    stream: Url,
}

/// Web title sources, shared by every playback.
pub struct WebTitles {
    recipes: Arc<Recipes>,
    enabled: AtomicBool,
    /// UTC offset learned per station (station ID or stream URL), for local `HH:MM:SS` times.
    offsets: Mutex<HashMap<String, Offset>>,
    /// Server status adapter found per stream origin (`None`: none works).
    servers: Mutex<HashMap<String, Option<Adapter>>>,
    /// Streams whose AzuraCast API turned out not to describe them: not read again for details.
    no_details: Mutex<std::collections::HashSet<String>>,
    sessions: AtomicU64,
    current: Mutex<Option<Session>>,
    status: Mutex<TitleStatus>,
    /// Recipe files saved while their station plays: told what they read at the next fetch.
    saved: Mutex<Vec<String>>,
    /// When each page was last read: the minimum interval holds across playbacks and recipe
    /// changes.
    last_fetch: Mutex<HashMap<String, Timestamp>>,
    listener: WebListener,
}

enum Source {
    Recipe(Entry),
    Server(Adapter),
}

impl WebTitles {
    pub fn new(recipes: Arc<Recipes>, enabled: bool, listener: WebListener) -> Self {
        Self {
            recipes,
            enabled: AtomicBool::new(enabled),
            offsets: Mutex::default(),
            servers: Mutex::default(),
            no_details: Mutex::default(),
            sessions: AtomicU64::new(0),
            current: Mutex::default(),
            status: Mutex::default(),
            saved: Mutex::default(),
            last_fetch: Mutex::default(),
            listener,
        }
    }

    pub fn recipes(&self) -> &Arc<Recipes> {
        &self.recipes
    }

    /// Whether station websites (and the shared recipe list) may be read.
    pub fn is_enabled(&self) -> bool {
        self.enabled.load(Ordering::SeqCst)
    }

    /// Turns web titles on or off (applies from the next playback).
    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::SeqCst);
    }

    /// Whether the station's recipe says this title is not a track (a jingle, an ad, a show).
    /// Nothing is fetched: it holds with web titles turned off too.
    pub fn ignores(&self, station_id: Option<&str>, stream: &str, title: &str) -> bool {
        let set = self.recipes.current();
        set.find(station_id, stream)
            .is_some_and(|e| e.recipe.ignores(title))
    }

    /// Artist and title of a title the stream announces, when the station's recipe says it does not
    /// write them in the usual order. Nothing is fetched, as for [`Self::ignores`].
    pub fn split_title(
        &self,
        station_id: Option<&str>,
        stream: &str,
        title: &str,
    ) -> Option<(String, String)> {
        let set = self.recipes.current();
        set.find(station_id, stream)?.recipe.split_title(title)
    }

    /// Where the title of the current playback comes from.
    pub fn status(&self) -> TitleStatus {
        lock(&self.status).clone()
    }

    pub(crate) fn spawn(
        self: &Arc<Self>,
        stream: Url,
        station: StationRef,
        reporter: Reporter,
        cancel: Arc<Cancel>,
        runtime: &tokio::runtime::Handle,
    ) {
        let session = Session {
            id: self.sessions.fetch_add(1, Ordering::SeqCst) + 1,
            station,
            stream,
        };
        *lock(&self.current) = Some(session.clone());
        if !self.enabled.load(Ordering::SeqCst) {
            self.set_status(
                &session,
                TitleStatus {
                    state: SourceState::Off,
                    ..self.expected(&session)
                },
            );
            return;
        }
        self.set_status(
            &session,
            TitleStatus {
                state: SourceState::Searching,
                ..self.expected(&session)
            },
        );
        let this = self.clone();
        runtime.spawn(async move { this.run(session, reporter, cancel).await });
    }

    /// Playback stopped: no station is playing any more, and the title has no source. A session
    /// still running publishes nothing from now on (`is_current`).
    pub fn stop(&self) {
        if lock(&self.current).take().is_none() {
            return;
        }
        let status = TitleStatus::default();
        let mut current = lock(&self.status);
        if *current != status {
            *current = status.clone();
            drop(current);
            (self.listener)(WebEvent::Status(status));
        }
    }

    /// Reloads the local recipes if a file changed, and applies them (playback, notices).
    pub fn reload_recipes(&self) {
        if let Some(changes) = self.recipes.reload_if_changed() {
            self.recipes_changed(&changes);
        }
    }

    /// The local recipes changed: tells the user what became of the files they saved.
    pub fn recipes_changed(&self, changes: &[Change]) {
        let current = lock(&self.current).clone();
        let set = self.recipes.current();
        let playing = current
            .as_ref()
            .and_then(|s| set.find(s.station.id.as_deref(), s.stream.as_str()));
        for change in changes {
            let file = file_name(&change.path);
            let message = match (&change.error, playing) {
                (Some(error), _) => {
                    self.notify(&file, false, format!("Not used: {error}"));
                    continue;
                }
                (None, Some(entry)) if entry.id == change.id && entry.recipe.page().is_none() => {
                    format!("Loaded. {NO_PAGE}")
                }
                // The station playing uses it: told what it reads at the next fetch.
                (None, Some(entry))
                    if entry.id == change.id && self.enabled.load(Ordering::SeqCst) =>
                {
                    lock(&self.saved).push(change.id.clone());
                    continue;
                }
                (None, _) if current.is_some() => {
                    "Loaded; it does not apply to the station playing".to_owned()
                }
                (None, _) => "Loaded".to_owned(),
            };
            self.notify(&file, true, message);
        }
        if let Some(session) = current {
            // Refreshes the local error shown for the station.
            let mut status = lock(&self.status).clone();
            status.local_error = self.local_error(&session);
            if status.state != SourceState::Recipe && status.state != SourceState::Server {
                status.recipe = self.expected(&session).recipe;
            }
            self.set_status(&session, status);
        }
    }

    /// Reads a page now: its text and HTTP `Date` (to save it as a recipe's fixture).
    pub async fn read_page(&self, url: &str) -> Result<(String, Option<Timestamp>), String> {
        let client = self.client().ok_or("cannot make web requests")?;
        fetch(client, url).await
    }

    /// Reads the station's recipe page now and says what it finds, for the station sheet.
    pub async fn test(&self, station: &StationRef, stream: &str) -> RecipeTest {
        let set = self.recipes.current();
        let entry = set.find(station.id.as_deref(), stream).cloned();
        let local_error = entry
            .as_ref()
            .and_then(|e| set.error_for(&e.id))
            .map(|e| LocalError {
                path: e.path.display().to_string(),
                error: e.error.clone(),
            });
        let mut report = RecipeTest {
            recipe: entry.as_ref().map(RecipeRef::from),
            local_error,
            ..Default::default()
        };
        let Some(entry) = entry else {
            report.error = Some("No recipe matches this station.".into());
            return report;
        };
        let Some((page, _)) = entry.recipe.page() else {
            report.error = Some(format!("{NO_PAGE}."));
            return report;
        };
        let url = page.url.clone();
        let Some(client) = self.client() else {
            report.error = Some("Cannot make web requests.".into());
            return report;
        };
        report.url = Some(url.clone());
        let (page, date) = match fetch(client, &url).await {
            Ok(page) => page,
            Err(e) => {
                report.error = Some(format!("Could not read the page: {e}."));
                return report;
            }
        };
        let reading = match check::read(&entry.recipe, &page, date.unwrap_or_else(Timestamp::now)) {
            Ok(reading) => reading,
            Err(e) => {
                report.error = Some(format!("The page was read, but: {e}."));
                return report;
            }
        };
        report.utc_offset_minutes = reading.offset.map(|o| o / 60);
        match reading.on_air {
            Some(on_air) => {
                report.track = Some((&on_air.current).into());
                report.next = on_air.next.as_ref().map(TrackInfo::from);
                report.show = on_air.show;
            }
            None => report.error = Some(nothing_found(&reading.snapshot)),
        }
        report
    }

    fn client(&self) -> Option<&'static Client> {
        crate::http::client()
            .inspect_err(|e| tracing::warn!("web titles unavailable: {e}"))
            .ok()
    }

    /// The client of a playback's title task. A station kept off the local network (a catalog
    /// one, or one received in a link) keeps its title requests there too: the servers probed
    /// are found from its stream address, which anyone can write in the catalog.
    fn session_client(&self, session: &Session) -> Option<SessionClient> {
        let public_only = session.station.public_only;
        let client = if public_only {
            crate::http::public_client()
        } else {
            crate::http::client()
        };
        let client = client
            .inspect_err(|e| tracing::warn!("web titles unavailable: {e}"))
            .ok()?;
        Some(SessionClient {
            client,
            public_only,
        })
    }

    /// The recipe that applies to the session, before anything is read.
    fn expected(&self, session: &Session) -> TitleStatus {
        let set = self.recipes.current();
        TitleStatus {
            recipe: set
                .find(session.station.id.as_deref(), session.stream.as_str())
                .map(RecipeRef::from),
            local_error: self.local_error(session),
            ..Default::default()
        }
    }

    fn local_error(&self, session: &Session) -> Option<LocalError> {
        self.local_error_for(&session.station, session.stream.as_str())
    }

    /// The station's local file that cannot be used: the one replacing the matching shipped
    /// recipe, or an invalid file naming this stream or station. No file is read: the async title
    /// tasks call it, so it works from the text kept when the recipes were loaded.
    pub fn local_error_for(&self, station: &StationRef, stream: &str) -> Option<LocalError> {
        let set = self.recipes.current();
        let by_id = set
            .find(station.id.as_deref(), stream)
            .and_then(|e| set.error_for(&e.id));
        let stream = soundfolk_nowplaying::recipe::stream_pattern(stream);
        let mentions = |text: &str| {
            let text = text.to_ascii_lowercase();
            stream.as_deref().is_some_and(|s| text.contains(s))
                || station
                    .id
                    .as_deref()
                    .is_some_and(|id| text.contains(&id.to_ascii_lowercase()))
        };
        by_id
            .or_else(|| set.errors().iter().find(|e| mentions(&e.text)))
            .map(|e| LocalError {
                path: e.path.display().to_string(),
                error: e.error.clone(),
            })
    }

    fn is_current(&self, session: &Session) -> bool {
        lock(&self.current)
            .as_ref()
            .is_some_and(|s| s.id == session.id)
    }

    fn set_status(&self, session: &Session, status: TitleStatus) {
        if !self.is_current(session) {
            return;
        }
        let mut current = lock(&self.status);
        if *current != status {
            *current = status.clone();
            drop(current);
            (self.listener)(WebEvent::Status(status));
        }
    }

    fn update_status(&self, session: &Session, change: impl FnOnce(&mut TitleStatus)) {
        let mut status = lock(&self.status).clone();
        change(&mut status);
        self.set_status(session, status);
    }

    fn notify(&self, file: &str, ok: bool, message: String) {
        (self.listener)(WebEvent::Notice(RecipeNotice {
            file: file.to_owned(),
            ok,
            message,
        }));
    }

    /// Tells the user what a recipe they just saved reads.
    fn notify_saved(&self, entry: &Entry, outcome: Result<&OnAir, &str>) {
        let saved = {
            let mut saved = lock(&self.saved);
            let before = saved.len();
            saved.retain(|id| *id != entry.id);
            saved.len() != before
        };
        if !saved {
            return;
        }
        let file = entry
            .path
            .as_deref()
            .map(file_name)
            .unwrap_or_else(|| format!("{}.toml", entry.id));
        match outcome {
            Ok(on_air) => self.notify(&file, true, format!("Reads: {}", on_air.current.display())),
            Err(error) => self.notify(&file, false, error.to_owned()),
        }
    }

    async fn run(self: Arc<Self>, session: Session, reporter: Reporter, cancel: Arc<Cancel>) {
        let Some(client) = self.session_client(&session) else {
            return;
        };
        let mut server: Option<Option<Adapter>> = None;
        let mut changes = Changes::new(&self.recipes, &reporter, &cancel);
        loop {
            if cancel.is_cancelled() {
                return;
            }
            if reporter.stream_meta().has_inband_title() {
                self.set_status(
                    &session,
                    TitleStatus {
                        state: SourceState::Stream,
                        ..self.expected(&session)
                    },
                );
                self.icy_details(&session, &client, &reporter, &cancel)
                    .await;
                return;
            }
            let generation = self.recipes.generation();
            let set = self.recipes.current();
            let source = match page_recipe(&set, &session) {
                Some(entry) => Some(Source::Recipe(entry.clone())),
                None => {
                    if server.is_none() {
                        server = Some(
                            self.find_server(&client, &session.stream, &reporter, &cancel)
                                .await,
                        );
                    }
                    server.flatten().map(Source::Server)
                }
            };
            match source {
                Some(source) => {
                    self.follow(&session, &client, source, generation, &reporter, &cancel)
                        .await
                }
                None => {
                    if !cancel.is_cancelled() && !reporter.stream_meta().has_inband_title() {
                        self.set_status(
                            &session,
                            TitleStatus {
                                state: SourceState::None,
                                ..self.expected(&session)
                            },
                        );
                    }
                    // A recipe may still be written for the station.
                    while self.recipes.generation() == generation
                        && !cancel.is_cancelled()
                        && !reporter.stream_meta().has_inband_title()
                    {
                        changes.next(None).await;
                    }
                }
            }
        }
    }

    /// Reads the source until the playback ends, the stream announces a title or the recipes
    /// change.
    async fn follow(
        &self,
        session: &Session,
        client: &SessionClient,
        source: Source,
        generation: u64,
        reporter: &Reporter,
        cancel: &Cancel,
    ) {
        let stream = session.stream.as_str();
        let (url, every, kind) = match &source {
            Source::Recipe(entry) => {
                let Some((page, _)) = entry.recipe.page() else {
                    return;
                };
                tracing::info!(recipe = %entry.id, "title from the station's web page");
                (page.url.clone(), entry.recipe.every(), TitleSource::Recipe)
            }
            Source::Server(adapter) => {
                tracing::info!(
                    adapter = adapter.name(),
                    "title from the server's status page"
                );
                let Some(probe) = adapter.probe(stream) else {
                    return;
                };
                (probe.url, None, TitleSource::Server)
            }
        };
        self.set_status(
            session,
            match &source {
                Source::Recipe(entry) => TitleStatus {
                    state: SourceState::Recipe,
                    recipe: Some(entry.into()),
                    local_error: self.local_error(session),
                    ..Default::default()
                },
                Source::Server(adapter) => TitleStatus {
                    state: SourceState::Server,
                    adapter: Some(adapter.name().to_owned()),
                    local_error: self.local_error(session),
                    ..Default::default()
                },
            },
        );

        let key = session
            .station
            .id
            .clone()
            .unwrap_or_else(|| stream.to_owned());
        let remembered = lock(&self.offsets).get(&key).copied();
        let policy = Policy {
            latency: AUDIO_LATENCY,
            ..Policy::default()
        };
        let mut tracker = Tracker::new(policy, every, remembered, seed(&key));
        let mut pending: VecDeque<Scheduled> = VecDeque::new();
        let floor = Policy::default().floor;
        let mut next_fetch = lock(&self.last_fetch)
            .get(&url)
            .and_then(|last| last.checked_add(floor).ok())
            .map_or_else(Timestamp::now, |earliest| earliest.max(Timestamp::now()));
        let mut generation = generation;
        let mut changes = Changes::new(&self.recipes, reporter, cancel);

        while !cancel.is_cancelled() && !reporter.stream_meta().has_inband_title() {
            if self.recipes.generation() != generation {
                // Keeps going when the recipes changed but not the one in use.
                let set = self.recipes.current();
                let same = match (&source, page_recipe(&set, session)) {
                    (Source::Recipe(entry), Some(now)) => {
                        entry.id == now.id && entry.recipe == now.recipe
                    }
                    (Source::Server(_), None) => true,
                    _ => false,
                };
                if !same {
                    return;
                }
                generation = self.recipes.generation();
            }
            let now = Timestamp::now();
            // Only the latest due change matters.
            let mut due = None;
            while pending.front().is_some_and(|s| s.at <= now) {
                due = pending.pop_front();
            }
            if let Some(scheduled) = due {
                reporter.web_title(&scheduled.on_air, kind);
            }

            if now >= next_fetch {
                lock(&self.last_fetch).insert(url.clone(), now);
                let snapshot = match client.fetch(&url).await {
                    Ok((page, date)) => read(&source, stream, &page).map(|s| (s, date)),
                    Err(e) => Err(format!("could not read {url}: {e}")),
                };
                match snapshot {
                    Ok((snapshot, date)) => {
                        let found = snapshot.current.is_some();
                        let error = (!found).then(|| nothing_found(&snapshot));
                        let plan = tracker.on_snapshot(snapshot, Timestamp::now(), date);
                        if let Source::Recipe(entry) = &source {
                            match plan.publish.last() {
                                Some(scheduled) => self.notify_saved(entry, Ok(&scheduled.on_air)),
                                None => self.notify_saved(
                                    entry,
                                    Err(error.as_deref().unwrap_or("Nothing on air")),
                                ),
                            }
                        }
                        self.update_status(session, |s| s.error = error);
                        pending = plan.publish.into();
                        next_fetch = plan.next_fetch;
                        if let Some(offset) = tracker.offset() {
                            lock(&self.offsets).insert(key.clone(), offset);
                        }
                    }
                    Err(e) => {
                        tracing::debug!(%url, "web title unavailable: {e}");
                        if let Source::Recipe(entry) = &source {
                            self.notify_saved(entry, Err(&e));
                        }
                        self.update_status(session, |s| s.error = Some(e));
                        next_fetch = tracker.on_failure(now);
                    }
                }
                continue; // what is due right away is published at once
            }

            let wake = pending.front().map_or(next_fetch, |s| s.at.min(next_fetch));
            changes.next(Some(until(wake, now))).await;
        }
        if reporter.stream_meta().has_inband_title() && !cancel.is_cancelled() {
            self.update_status(session, |s| s.state = SourceState::Stream);
        }
    }
}

/// Said of a recipe without `fetch`, where its page would be read.
const NO_PAGE: &str = "It reads no page: it is only about the titles of the stream";

/// The session's recipe, if it reads a page: one about the titles of the stream is not a source.
fn page_recipe<'a>(set: &'a RecipeSet, session: &Session) -> Option<&'a Entry> {
    set.find(session.station.id.as_deref(), session.stream.as_str())
        .filter(|e| e.recipe.page().is_some())
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

fn file_name(path: &std::path::Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// A track as a source gave it, for the player (AzuraCast gives absolute starts only).
fn track_info(raw: &RawTrack) -> Option<TrackInfo> {
    Some(TrackInfo {
        artist: raw.artist.clone(),
        title: raw.title.clone()?,
        started_at: match raw.start {
            Some(Start::At(at)) => Some(at.to_string()),
            _ => None,
        },
        duration_secs: raw.duration.and_then(|d| u32::try_from(d.as_secs()).ok()),
        cover: raw.cover.clone(),
    })
}

/// Why a page that was read gave no track, in words a recipe author can act on.
fn nothing_found(snapshot: &Snapshot) -> String {
    if snapshot.next.is_empty() {
        "The page was read, but nothing matched: check `item` and `title` (or `text`)".into()
    } else {
        "Upcoming tracks were found, but not the one on air: check `item`".into()
    }
}

fn read(source: &Source, stream: &str, page: &str) -> Result<Snapshot, String> {
    match source {
        Source::Recipe(entry) => extract::read(&entry.recipe, page),
        Source::Server(adapter) => adapter.read(stream, page),
    }
    .map_err(|e| e.to_string())
}

/// The HTTP client of a playback's title task, and the address rule it keeps.
struct SessionClient {
    client: &'static Client,
    /// Only public addresses: the client checks names once resolved, and redirects; an IP in the
    /// address is never resolved, so [`SessionClient::fetch`] checks it.
    public_only: bool,
}

impl SessionClient {
    async fn fetch(&self, url: &str) -> Result<(String, Option<Timestamp>), String> {
        if self.public_only {
            public_net::check(&Url::parse(url).map_err(|e| e.to_string())?)?;
        }
        fetch(self.client, url).await
    }
}

/// Jitter seed: different for every playback and station.
fn seed(key: &str) -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write(key.as_bytes());
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::server::origin_key;
    use super::wait::CLOCK_CHECK;
    use super::*;

    #[test]
    fn tracks_keep_only_what_the_player_can_use() {
        let at: Timestamp = "2026-11-08T12:00:00Z".parse().unwrap();
        let raw = RawTrack {
            artist: Some("Air".into()),
            title: Some("Sexy Boy".into()),
            start: Some(Start::At(at)),
            duration: Some(SignedDuration::from_secs(298)),
            cover: None,
        };
        let info = track_info(&raw).unwrap();
        assert_eq!(info.started_at.as_deref(), Some("2026-11-08T12:00:00Z"));
        assert_eq!(info.duration_secs, Some(298));
        // A wall-clock start has no date: the player is not given it.
        let local = RawTrack {
            start: Some(Start::Local("12:00".parse().unwrap())),
            ..raw.clone()
        };
        assert_eq!(track_info(&local).unwrap().started_at, None);
        // A negative duration is no duration; no title, no track.
        let odd = RawTrack {
            duration: Some(SignedDuration::from_secs(-5)),
            ..raw.clone()
        };
        assert_eq!(track_info(&odd).unwrap().duration_secs, None);
        let untitled = RawTrack { title: None, ..raw };
        assert!(track_info(&untitled).is_none());
    }

    #[test]
    fn an_empty_read_says_what_to_check() {
        assert!(nothing_found(&Snapshot::default()).contains("`item` and `title`"));
        let only_next = Snapshot {
            next: vec![RawTrack::default()],
            ..Snapshot::default()
        };
        assert!(nothing_found(&only_next).contains("not the one on air"));
    }

    #[test]
    fn waits_are_capped_and_never_negative() {
        let now: Timestamp = "2026-11-08T12:00:00Z".parse().unwrap();
        assert_eq!(
            until(now - SignedDuration::from_secs(10), now),
            Duration::ZERO
        );
        assert_eq!(
            until(now + SignedDuration::from_secs(2), now),
            Duration::from_secs(2)
        );
        assert_eq!(until(now + SignedDuration::from_hours(1), now), CLOCK_CHECK);
    }

    #[tokio::test]
    async fn a_public_only_station_keeps_its_title_requests_off_the_local_network() {
        let page = b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok".to_vec();
        let url = crate::http::serve(page.clone()).await;
        let public = SessionClient {
            client: crate::http::public_client().unwrap(),
            public_only: true,
        };
        assert!(public.fetch(&url).await.is_err(), "{url} reached");
        // A personal station may well be on the local network.
        let url = crate::http::serve(page).await;
        let any = SessionClient {
            client: crate::http::client().unwrap(),
            public_only: false,
        };
        assert_eq!(any.fetch(&url).await.unwrap().0, "ok");
    }

    #[test]
    fn origins_ignore_paths() {
        let a: Url = "https://radio.example.org/live.mp3".parse().unwrap();
        let b: Url = "https://radio.example.org:443/hd.aac".parse().unwrap();
        assert_eq!(origin_key(&a), origin_key(&b));
    }

    fn web(dir: Option<std::path::PathBuf>) -> (Arc<WebTitles>, Arc<Mutex<Vec<RecipeNotice>>>) {
        let notices = Arc::new(Mutex::new(Vec::new()));
        let sink = notices.clone();
        let web = WebTitles::new(
            Arc::new(Recipes::new(dir)),
            true,
            Box::new(move |event| {
                if let WebEvent::Notice(n) = event {
                    sink.lock().unwrap().push(n);
                }
            }),
        );
        (Arc::new(web), notices)
    }

    #[test]
    fn saving_a_recipe_tells_whether_it_applies() {
        let dir =
            std::env::temp_dir().join(format!("soundfolk-web-notices-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (web, notices) = web(Some(dir.clone()));
        *lock(&web.current) = Some(Session {
            id: 1,
            station: StationRef::default(),
            stream: "https://live.aurafm.org/Frequence7".parse().unwrap(),
        });

        std::fs::write(dir.join("broken.toml"), "schema = 1\nname = ").unwrap();
        let other = crate::recipes::template(&crate::recipes::Template {
            name: "Other",
            station_id: None,
            stream: "https://example.org/live",
            homepage: Some("https://example.org/"),
        })
        .replace("item = \"\"", "item = \"li\"")
        .replace("artist = \"\"", "artist = \".a\"")
        .replace("title = \"\"", "title = \".t\"");
        std::fs::write(dir.join("other.toml"), other).unwrap();
        std::fs::write(
            dir.join("frequence7.toml"),
            crate::recipes::local_copy(web.recipes.bundled_text("frequence7").unwrap()),
        )
        .unwrap();
        let changes = web.recipes.reload_if_changed().unwrap();
        web.recipes_changed(&changes);

        let notices = notices.lock().unwrap();
        let by_file = |f: &str| notices.iter().find(|n| n.file == f).cloned();
        assert!(!by_file("broken.toml").unwrap().ok);
        assert!(by_file("other.toml")
            .unwrap()
            .message
            .contains("does not apply"));
        // The station's own recipe: reported after the next reading of its page.
        assert_eq!(by_file("frequence7.toml"), None);
        assert_eq!(*lock(&web.saved), vec!["frequence7".to_owned()]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    const BLV: &str = "schema = 3\nname = \"Radio BLV\"\n\
        match = { stations = [\"429e18ff-2486-400b-9e0d-0b7932a38cc0\"], \
        streams = [\"live.aurafm.org/RadioBLV\"] }\nignore = [\"^Jingle Radio BLV$\"]\n";

    #[test]
    fn a_recipe_splits_the_titles_of_its_station() {
        let (web, _) = web(None);
        let text = "schema = 3\nname = \"RDB\"\norder = \"title-artist\"\n\
            match = { stations = [\"96446569-0948-4852-9e3e-bde5271debf3\"] }\n";
        let recipe = soundfolk_nowplaying::recipe::Recipe::from_toml(text).unwrap();
        web.recipes.set_shared(vec![("rdb".into(), recipe)]);
        let (stream, title) = ("https://vps.cbad.fr/rdb.mp3", "Creep - Radiohead");
        assert_eq!(
            web.split_title(Some("96446569-0948-4852-9e3e-bde5271debf3"), stream, title),
            Some(("Radiohead".to_owned(), "Creep".to_owned()))
        );
        assert_eq!(web.split_title(None, stream, title), None);
    }

    #[test]
    fn a_recipe_without_a_page_ignores_the_titles_of_its_station() {
        let (web, _) = web(None);
        let recipe = soundfolk_nowplaying::recipe::Recipe::from_toml(BLV).unwrap();
        web.recipes.set_shared(vec![("radio-blv".into(), recipe)]);
        let id = Some("429e18ff-2486-400b-9e0d-0b7932a38cc0");
        let stream = "https://live.aurafm.org/RadioBLV";
        assert!(web.ignores(id, "https://example.org/moved", "Jingle Radio BLV"));
        assert!(web.ignores(None, stream, "Jingle Radio BLV"));
        assert!(!web.ignores(id, stream, "Kalandra - Till The End"));
        assert!(!web.ignores(None, "https://example.org/live", "Jingle Radio BLV"));
        // Nothing to read on a page: the server's status page is still tried.
        let session = Session {
            id: 1,
            station: StationRef::default(),
            stream: stream.parse().unwrap(),
        };
        let set = web.recipes.current();
        assert!(page_recipe(&set, &session).is_none());
        assert!(set.find(None, stream).is_some());
    }

    #[test]
    fn saving_a_recipe_without_a_page_is_told_at_once() {
        let dir =
            std::env::temp_dir().join(format!("soundfolk-web-no-page-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (web, notices) = web(Some(dir.clone()));
        *lock(&web.current) = Some(Session {
            id: 1,
            station: StationRef::default(),
            stream: "https://live.aurafm.org/RadioBLV".parse().unwrap(),
        });
        std::fs::write(dir.join("radio-blv.toml"), BLV).unwrap();
        web.reload_recipes();
        let notices = notices.lock().unwrap();
        assert!(notices[0].ok, "{notices:?}");
        assert!(notices[0].message.contains("reads no page"), "{notices:?}");
        assert!(lock(&web.saved).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn stop_forgets_the_station_and_its_source() {
        let (web, _) = web(None);
        let session = Session {
            id: 1,
            station: StationRef::default(),
            stream: "https://live.aurafm.org/Frequence7".parse().unwrap(),
        };
        *lock(&web.current) = Some(session.clone());
        web.set_status(
            &session,
            TitleStatus {
                state: SourceState::Stream,
                ..Default::default()
            },
        );
        web.stop();
        assert!(lock(&web.current).is_none());
        assert_eq!(web.status(), TitleStatus::default());
        // The session stopped publishes nothing any more.
        web.set_status(
            &session,
            TitleStatus {
                state: SourceState::Stream,
                ..Default::default()
            },
        );
        assert_eq!(web.status(), TitleStatus::default());
    }

    #[test]
    fn invalid_local_files_naming_the_stream_are_shown_for_the_station() {
        let dir =
            std::env::temp_dir().join(format!("soundfolk-web-local-error-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("my-radio.toml"),
            "schema = 1\nmatch = { streams = [\"example.org/live\"] }\n",
        )
        .unwrap();
        let (web, _) = web(Some(dir.clone()));
        let session = Session {
            id: 1,
            station: StationRef::default(),
            stream: "http://example.org/live".parse().unwrap(),
        };
        let error = web.local_error(&session).unwrap();
        assert!(error.path.ends_with("my-radio.toml"));

        // Told from the text kept at load time: no file is read again (the async title tasks
        // ask this on every status update).
        std::fs::remove_dir_all(&dir).unwrap();
        let error = web.local_error(&session).unwrap();
        assert!(error.path.ends_with("my-radio.toml"));
    }
}

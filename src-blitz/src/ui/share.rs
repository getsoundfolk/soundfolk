// SPDX-License-Identifier: MPL-2.0
//! Share links (docs/16-sharing.md): the panel that offers one (`SharePanel`), and what a received
//! one opens (`share.svelte.ts`, `SharedSheet`).

use std::collections::HashMap;
use std::rc::Rc;

use dioxus_native::prelude::*;
use soundfolk_core::catalog::Station;
use soundfolk_core::share::{PersonalEntry, Shared, SharedLink, read};

use super::button::Button;
use super::keys;
use super::lists::Browser;
use super::overlay::{Overlays, Sheet, Shown};
use super::station_text::{host_of, stations as counted};
use crate::icons::{CHECK, PLAY, icon};
use crate::player::share::{Note, Offer, notice, pasted, shared_of};
use crate::player::{Playable, View, player};

/// What a link opens in the shared sheet: all but a station of the catalog and a published list.
#[derive(Debug, Clone, PartialEq)]
pub enum Received {
    /// A station the catalog no longer has.
    Gone(String),
    UnknownList(String),
    Station(PersonalEntry),
    List {
        title: String,
        stations: Vec<String>,
        personal: Vec<PersonalEntry>,
    },
    /// Not a link this version reads, or it could not be looked up.
    Invalid(String),
}

impl Received {
    fn title(&self) -> &str {
        match self {
            Self::Gone(_) => "Station not found",
            Self::UnknownList(_) => "List not found",
            Self::Station(station) => &station.name,
            Self::List { title, .. } => title,
            Self::Invalid(_) => "Link",
        }
    }
}

/// Makes links and opens them, for the whole window ([`sharing`]).
#[derive(Clone, Copy, PartialEq)]
pub struct Sharing {
    make: Callback<(String, Shared, Option<String>)>,
    open: Callback<Result<SharedLink, String>>,
    /// One at a time: the share buttons wait.
    busy: Signal<bool>,
}

pub fn sharing() -> Sharing {
    consume_context()
}

pub fn use_sharing(view: Signal<View>, over: Overlays, browser: Browser) -> Sharing {
    let mut busy = use_signal(|| false);
    // Callbacks run here: what asked for them may be gone before the answer.
    let make = use_callback(move |(name, item, track)| {
        busy.set(true);
        spawn(async move {
            over.offer(player().offer(name, item, track).await);
            busy.set(false);
        });
    });
    // Another link takes the place of the one being looked up.
    let mut looking = use_signal(|| None::<dioxus_vdom::Task>);
    let open = use_callback(move |link: Result<SharedLink, String>| {
        if let Some(task) = looking.take() {
            task.cancel();
        }
        busy.set(true);
        looking.set(Some(spawn(async move {
            let note = link.as_ref().map(Note::from).unwrap_or_default();
            match named(link).await {
                Opened::Station(station) => over.open_station(Shown::Listed(station, note)),
                Opened::List(id) => {
                    over.close_all();
                    browser.open_list(id);
                }
                Opened::Sheet(received) => over.open_station(Shown::Received(received, note)),
            }
            busy.set(false);
        })));
    });
    let links = use_memo(move || view.read().links);
    use_effect(move || {
        links();
        // Once the window is there to show it.
        if over.ready()
            && let Some(text) = player().take_link()
        {
            match read(&text) {
                Ok(Some(link)) => open.call(Ok(link)),
                Ok(None) => tracing::warn!("opened with a text that is no link"),
                Err(e) => open.call(Err(e.to_string())),
            }
        }
    });
    use_context_provider(|| Sharing { make, open, busy })
}

/// What a link names, once it is looked up.
enum Opened {
    Station(Box<Station>),
    List(String),
    Sheet(Received),
}

async fn named(link: Result<SharedLink, String>) -> Opened {
    let item = match link {
        Ok(link) => link.item,
        Err(e) => return Opened::Sheet(Received::Invalid(e)),
    };
    Opened::Sheet(match item {
        Shared::Station { id } => match player().find_station(id.clone()).await {
            Ok(Some(station)) => return Opened::Station(station.into()),
            Ok(None) => Received::Gone(id),
            Err(e) => Received::Invalid(e),
        },
        Shared::List { id } => {
            if player().find_list(id.clone()).await {
                return Opened::List(id);
            }
            Received::UnknownList(id)
        }
        Shared::PersonalStation { name, url } => Received::Station(PersonalEntry { name, url }),
        Shared::PersonalList {
            title,
            stations,
            personal,
        } => Received::List {
            title,
            stations,
            personal,
        },
    })
}

impl Sharing {
    /// Offers the link of a station, shown as `name`, with the track on air when there is one.
    pub fn station(self, station: &Playable, name: String, track: Option<String>) {
        self.make.call((name, shared_of(station), track));
    }

    pub fn list(self, id: String, title: String) {
        self.make.call((title, Shared::List { id }, None));
    }

    pub fn busy(self) -> bool {
        (self.busy)()
    }

    /// Opens the link just pasted in a field whose text went from `before` to `after`. Returns
    /// whether there was one.
    pub fn open_pasted(self, before: &str, after: &str) -> bool {
        let Some(text) = pasted(before, after) else {
            return false;
        };
        let link = match read(text) {
            Ok(None) => return false,
            Ok(Some(link)) => Ok(link),
            Err(e) => Err(e.to_string()),
        };
        self.open.call(link);
        true
    }
}

/// The link to copy, its QR code to send it to a phone, and what leaves the device.
#[component]
pub fn SharePanel(over: Overlays) -> Element {
    let Some(offer) = over.offered() else {
        return rsx! {};
    };
    let title = match &*offer {
        Ok(offer) => format!("Share {}", offer.name),
        Err(_) => "Share".to_owned(),
    };
    rsx! {
        Sheet {
            title,
            class: "StationSheet-sheet SharePanel-panel",
            onclose: move |()| {
                over.close_offer();
            },
            actions: rsx! {},
            match &*offer {
                Ok(offer) => rsx! {
                    div { class: "SharePanel-body",
                        Link { over, url: offer.out.url.clone(), about: about(offer) }
                        if let Some(qr) = &offer.out.qr {
                            // At least 4 px per module: a phone reads it from a screen.
                            for size in [(offer.out.qr_modules * 4).max(160)] {
                                div { class: "SharePanel-qr",
                                    img {
                                        src: "{qr}",
                                        width: "{size}",
                                        height: "{size}",
                                        alt: "QR code of the link",
                                    }
                                    p { class: "StationSheet-hint",
                                        "Scan it to open the link on a phone."
                                    }
                                }
                            }
                        }
                    }
                },
                Err(e) => rsx! {
                    p { class: "StationSheet-warning SharePanel-body", role: "alert", "{e}" }
                },
            }
        }
    }
}

/// What is said above and under the link.
fn about(offer: &Offer) -> (Option<String>, Option<String>) {
    let track = offer.track.as_ref();
    let track = track.map(|track| format!("With the track on air: {track}"));
    (track, notice(&offer.out))
}

#[component]
fn Link(over: Overlays, url: String, about: (Option<String>, Option<String>)) -> Element {
    let mut field = use_signal(|| None::<Rc<MountedData>>);
    // Written again after a key: the link is there to be copied, not changed.
    let mut shown = use_signal(|| url.clone());
    let mut copied = use_signal(|| None::<bool>);
    let (track, notice) = about;
    let text = url.clone();
    rsx! {
            if let Some(track) = track {
                p { class: "StationSheet-text", "{track}" }
            }
            div { class: "SharePanel-linkRow",
                input {
                    class: "StationSheet-input StationSheet-mono",
                    r#type: "text",
                    "aria-label": "Link",
                    value: "{shown}",
                    onmounted: move |e| field.set(Some(e.data())),
                    onfocus: move |_| {
                        if let Some(field) = field.peek().clone() {
                            keys::select_text(field);
                        }
                    },
                    onkeydown: keys::typing,
                    oninput: move |_| shown.set(url.clone()),
                }
                Button {
                    class: "StationSheet-primary",
                    onpress: move |()| over.copy(text.clone(), move |done| copied.set(Some(done))),
                    if copied() == Some(true) {
                        span { class: "glyph", dangerous_inner_html: icon(CHECK, 14, false) }
                        "Link copied"
                    } else {
                        "Copy link"
                    }
                }
            }
            if copied() == Some(false) {
                p { class: "StationSheet-warning", role: "alert", "The clipboard did not take it" }
            }
            if let Some(notice) = notice {
                p { class: "StationSheet-hint", "{notice}" }
            }
    }
}

/// What a link says of who sent it.
#[component]
pub fn Sender(note: Note) -> Element {
    rsx! {
        for line in note.lines() {
            p { key: "{line}", class: "StationSheet-text", "{line}" }
        }
    }
}

/// A received link that is no station of the catalog nor a published list. Nothing plays or is
/// saved until it is asked for.
#[component]
pub fn SharedSheet(received: Received, note: Note, over: Overlays) -> Element {
    rsx! {
        Sheet {
            title: received.title(),
            onclose: move |()| {
                over.close_sheet();
            },
            actions: rsx! {},
            div { class: "StationSheet-section",
                Sender { note }
                match received {
                    Received::Invalid(e) => rsx! {
                        p { class: "StationSheet-warning", role: "alert", "{e}" }
                    },
                    Received::Gone(id) => rsx! {
                        p { class: "StationSheet-text", "This station is no longer in the catalog." }
                        p { class: "StationSheet-hint StationSheet-mono", "{id}" }
                    },
                    Received::UnknownList(id) => rsx! {
                        p { class: "StationSheet-text",
                            "This list is not published: it was removed, or it is not merged yet."
                        }
                        p { class: "StationSheet-hint StationSheet-mono", "{id}" }
                    },
                    Received::Station(entry) => rsx! {
                        for entry in [entry] {
                            SharedStation { key: "{entry.url}", entry, over }
                        }
                    },
                    Received::List { title, stations, personal } => rsx! {
                        for stations in [stations] {
                            SharedList { key: "{title} {stations:?}", stations, personal: personal.clone(), over }
                        }
                    },
                }
            }
        }
    }
}

#[component]
fn SharedStation(entry: PersonalEntry, over: Overlays) -> Element {
    let url = entry.url.clone();
    let found = use_resource(move || player().find_stream(url.clone()));
    rsx! {
        p { class: "StationSheet-text",
            "Added by hand by whoever sent the link: it is not in the catalog under this address."
        }
        dl { class: "StationSheet-details",
            div {
                dt { "Stream from" }
                dd { class: "StationSheet-mono", {host_of(&entry.url)} }
            }
        }
        if let Some(Some(station)) = found() {
            p { class: "StationSheet-text", "The catalog has this stream as {station.name}." }
            div { class: "StationSheet-actions",
                Button {
                    class: "StationSheet-primary",
                    onpress: {
                        let station = station.clone();
                        move |()| over.open_listed(station.clone())
                    },
                    "Open {station.name}"
                }
            }
        }
        Add { entry }
        p { class: "StationSheet-hint",
            "The stream is tested before it is added. A station from a link cannot reach your local \
             network."
        }
    }
}

#[component]
fn SharedList(stations: Vec<String>, personal: Vec<PersonalEntry>, over: Overlays) -> Element {
    let asked = stations.len();
    let found = use_resource(move || player().find_stations(stations.clone()));
    let count = counted(asked + personal.len());
    // The same one twice in a list is two rows.
    let mut seen = HashMap::new();
    let personal = personal.into_iter().map(|entry| {
        let times = seen.entry(entry.url.clone()).or_insert(0);
        *times += 1;
        (format!("{} {times}", entry.url), entry)
    });
    rsx! {
        p { class: "StationSheet-text",
            "A list of {count}. Saving a list as yours comes later: open its stations one by one."
        }
        match &*found.read() {
            _ if asked == 0 => rsx! {},
            None => rsx! {
                p { class: "StationSheet-hint", "Reading the stations from the catalog…" }
            },
            Some(Err(e)) => rsx! {
                p { class: "StationSheet-warning", role: "alert", "{e}" }
            },
            Some(Ok(stations)) => rsx! {
                div { class: "StationSheet-actions",
                    for station in stations.iter().cloned() {
                        Button {
                            key: "{station.id}",
                            class: "StationSheet-chip",
                            onpress: {
                                let station = station.clone();
                                move |()| over.open_listed(station.clone())
                            },
                            "{station.name}"
                        }
                    }
                }
                if stations.len() < asked {
                    p { class: "StationSheet-hint",
                        "{asked - stations.len()} of its stations are no longer in the catalog."
                    }
                }
            },
        }
        for (key, entry) in personal {
            div { key: "{key}", class: "StationSheet-result",
                p {
                    "{entry.name} "
                    span { class: "StationSheet-hint", "· {host_of(&entry.url)}" }
                }
                Add { entry }
            }
        }
    }
}

/// Where adding a station of a link stands.
#[derive(Clone, PartialEq)]
enum Adding {
    No,
    Testing,
    Added(Playable),
    Failed(String),
}

#[component]
fn Add(entry: PersonalEntry) -> Element {
    let mut state = use_signal(|| Adding::No);
    let add = move |()| {
        let PersonalEntry { name, url } = entry.clone();
        state.set(Adding::Testing);
        spawn(async move {
            let added = player().add_personal(url, name, true).await;
            state.set(added.map_or_else(Adding::Failed, Adding::Added));
        });
    };
    let testing = state() == Adding::Testing;
    rsx! {
        div { class: "StationSheet-actions",
            if let Adding::Added(station) = state() {
                Button {
                    class: "StationSheet-primary",
                    onpress: move |()| player().play(station.clone()),
                    span { class: "glyph", dangerous_inner_html: icon(PLAY, 14, false) }
                    "Play"
                }
                span { class: "StationSheet-saved", "Added to My stations" }
            } else {
                Button {
                    class: "StationSheet-button",
                    disabled: testing,
                    onpress: add,
                    if testing { "Testing the stream…" } else { "Add to My stations" }
                }
            }
        }
        if let Adding::Failed(e) = state() {
            p { class: "StationSheet-warning", role: "alert", "{e}" }
        }
    }
}

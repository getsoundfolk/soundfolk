// SPDX-License-Identifier: MPL-2.0
//! Discover (`DiscoverPanel`): the curated lists, and a search of the lists and of the online
//! catalog, page by page.

use std::rc::Rc;
use std::time::Duration;

use dioxus_native::prelude::*;
use soundfolk_core::catalog::Station;
use soundfolk_core::state;

use super::Abort;
use super::button::Button;
use super::kept;
use super::keys;
use super::lists::{FoundList, ListRow, Strip};
use super::overlay::overlays;
use super::share::sharing;
use super::station_text::warning;
use super::stations::Row;
use crate::icons::{SHUFFLE, icon};
use crate::player::{Playable, View, player};

/// Time without a key before a search is sent, as in the Svelte app: it spares the catalog.
const DELAY: Duration = Duration::from_millis(300);

/// What is asked of the catalog.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    text: String,
    /// 0 for a new search, else where the next page starts.
    offset: u32,
}

/// What a search found.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Found {
    /// The last one answered.
    request: Option<Request>,
    results: Vec<Station>,
    next: Option<u32>,
}

/// The search of Discover. Lives as long as the window, and what it found longer.
#[derive(Clone, Copy, PartialEq)]
pub struct Search {
    /// As typed.
    text: Signal<String>,
    /// `None` without a text: Discover then shows the lists.
    request: Signal<Option<Request>>,
    results: Signal<Vec<Station>>,
    next: Signal<Option<u32>>,
    loading: Signal<bool>,
    error: Signal<Option<String>>,
    /// The text field, while Discover shows it.
    field: Signal<Option<Rc<MountedData>>>,
    /// Asked to focus the field, once it is there.
    wanted: Signal<bool>,
}

pub fn use_search() -> Search {
    let found = use_hook(|| kept::read(|k| k.found.clone()));
    let mut search = Search {
        text: use_signal(|| kept::read(|k| k.text.clone())),
        request: use_signal(|| found.request.clone()),
        results: use_signal(|| found.results.clone()),
        next: use_signal(|| found.next),
        loading: use_signal(|| false),
        error: use_signal(|| None),
        field: use_signal(|| None),
        wanted: use_signal(|| false),
    };
    use_effect(move || kept::write(|k| k.text = search.text.read().clone()));
    // A new request drops the one before, its answer with it.
    use_resource(move || {
        let request = search.request.read().clone();
        // Of the window before this one: its answer is there already.
        let answered = request.is_some() && kept::read(|k| k.found.request == request);
        async move {
            if answered {
                return;
            }
            let Some(Request { text, offset }) = request else {
                search.results.set(Vec::new());
                search.next.set(None);
                search.error.set(None);
                search.loading.set(false);
                kept::write(|k| k.found = Found::default());
                return;
            };
            search.loading.set(true);
            search.error.set(None);
            let mut asked = Abort(state::spawn(async move {
                if offset == 0 {
                    tokio::time::sleep(DELAY).await;
                }
                let page = player().search(text.clone(), offset).await;
                page.map(|page| (Request { text, offset }, page))
            }));
            let answer = (&mut asked.0).await;
            match answer.unwrap_or_else(|e| Err(e.to_string())) {
                Ok((request, page)) => {
                    search.next.set(page.next_offset);
                    if offset == 0 {
                        search.results.set(page.stations);
                    } else {
                        append(&mut search.results.write(), page.stations);
                    }
                    kept::write(|k| {
                        k.found = Found {
                            request: Some(request),
                            results: search.results.peek().clone(),
                            next: page.next_offset,
                        };
                    });
                }
                Err(e) => search.error.set(Some(e)),
            }
            search.loading.set(false);
        }
    });
    search
}

/// The next page after the ones shown. The catalog may have moved in between: a station already
/// there is not shown twice.
fn append(shown: &mut Vec<Station>, page: Vec<Station>) {
    for station in page {
        if !shown.iter().any(|s| s.id == station.id) {
            shown.push(station);
        }
    }
}

impl Search {
    /// Focuses the text field, now or when Discover opens.
    pub fn focus(&mut self) {
        self.wanted.set(true);
    }

    /// Searches what is typed. The same text is not searched again, unless it failed.
    fn ask(&mut self) {
        let text = self.text.peek().trim().to_owned();
        let asked = self.request.peek().as_ref().map(|r| r.text.clone());
        if asked.unwrap_or_default() != text || self.error.peek().is_some() {
            let request = (!text.is_empty()).then_some(Request { text, offset: 0 });
            self.request.set(request);
        }
    }

    fn more(&mut self) {
        let text = self.request.peek().as_ref().map(|r| r.text.clone());
        if let (Some(text), Some(offset)) = (text, *self.next.peek()) {
            self.request.set(Some(Request { text, offset }));
        }
    }
}

#[component]
pub fn Discover(view: Signal<View>, mut search: Search) -> Element {
    use_hook(|| search.ask());
    use_effect(move || {
        let field = search.field.read().clone();
        if let (true, Some(field)) = ((search.wanted)(), field) {
            search.wanted.set(false);
            keys::focus_text(field);
        }
    });
    use_drop(move || search.field.set(None));
    let typed = search.text.read().trim().to_owned();
    let surprising = view.read().surprising;
    rsx! {
        div { class: "StationBrowser-searchRow",
            div { class: "field grows",
                input {
                    class: "StationBrowser-search",
                    r#type: "text",
                    "aria-label": "Search stations and lists",
                    value: "{search.text}",
                    onmounted: move |e| search.field.set(Some(e.data())),
                    onkeydown: keys::typing,
                    oninput: move |e| {
                        let before = search.text.peek().clone();
                        if sharing().open_pasted(&before, &e.value()) {
                            // The field shows again what was typed.
                            search.text.set(before);
                            return;
                        }
                        search.text.set(e.value());
                        search.ask();
                    },
                }
                if search.text.read().is_empty() {
                    span { class: "placeholder", "Search stations and lists" }
                }
            }
            Button {
                class: "StationBrowser-surprise",
                disabled: surprising,
                title: if surprising { "Finding a station…" } else { "Play a random station" },
                onpress: |()| player().surprise(),
                span { class: "glyph", dangerous_inner_html: icon(SHUFFLE, 16, false) }
                "Surprise me"
            }
        }
        if typed.is_empty() {
            for list in view.read().lists.iter() {
                ListRow { key: "{list.id}", list: list.clone(), view }
            }
            if view.read().lists.is_empty() {
                p { class: "StationBrowser-empty",
                    "No lists yet. They are downloaded once a day from soundfolk-stations; type a \
                     name to search the stations."
                }
            }
        } else {
            Results { typed, search, view }
        }
    }
}

/// What the text typed finds: the lists, then the stations.
#[component]
fn Results(typed: String, search: Search, view: Signal<View>) -> Element {
    let v = view.read();
    let lists: Vec<_> = v.lists.iter().filter(|l| l.matches(&typed)).collect();
    let mine = v.personal_named(&typed);
    let results = search.results.read();
    let loading = (search.loading)();
    let error = search.error.read();
    rsx! {
        if !lists.is_empty() {
            h2 { class: "StationBrowser-resultsTitle", "Lists" }
            Strip { class: "StationBrowser-cardStrip", label: "Matching lists",
                for list in lists.iter().copied() {
                    FoundList { key: "{list.id}", list: list.clone() }
                }
            }
            h2 { class: "StationBrowser-resultsTitle", "Stations" }
        }
        ul { class: "StationBrowser-list",
            // Mine first: they are looked for here too.
            for s in mine.clone() {
                Row { key: "{s.id}", station: s, view }
            }
            for s in results.iter() {
                CatalogRow { key: "{s.id}", station: s.clone(), view }
            }
        }
        if let Some(error) = &*error {
            p { class: "StationBrowser-error", role: "alert", "{error}" }
        } else if results.is_empty() && (loading || mine.is_empty()) {
            p { class: "StationBrowser-empty",
                if loading { "Searching…" } else { "No stations found." }
            }
        }
        if (search.next)().is_some() && error.is_none() {
            Button {
                class: "StationBrowser-more",
                disabled: loading,
                onpress: move |()| search.more(),
                "Show more"
            }
        }
    }
}

/// A station of the catalog in a list, with its details one click away.
#[component]
pub fn CatalogRow(station: Station, view: Signal<View>) -> Element {
    rsx! {
        Row {
            station: Playable::from(&station),
            meta: meta(&station),
            warning: warning(&station),
            oninfo: move |()| {
                overlays().open_listed(station.clone());
            },
            view,
        }
    }
}

/// What a row says besides the name: the country. Codec and bitrate belong to a station's details
/// (docs/06-ui-principles.md §5).
fn meta(station: &Station) -> String {
    station.country_code.clone().unwrap_or_default()
}

#[cfg(test)]
pub mod tests {
    use soundfolk_core::catalog::Health;

    use super::*;

    pub fn station(id: &str) -> Station {
        Station {
            id: id.into(),
            name: id.into(),
            url: String::new(),
            homepage: None,
            favicon: None,
            tags: Vec::new(),
            country: None,
            country_code: None,
            language: None,
            codec: None,
            bitrate: 0,
            votes: 0,
            health: Health::Ok,
        }
    }

    #[test]
    fn a_page_adds_only_new_stations() {
        let mut shown = vec![station("a"), station("b")];
        append(&mut shown, vec![station("b"), station("c")]);
        let ids: Vec<_> = shown.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["a", "b", "c"]);
    }
}

// SPDX-License-Identifier: MPL-2.0
//! Discover: the search of the online catalog, page by page (`DiscoverPanel`).

use std::time::Duration;

use dioxus_native::prelude::*;
use soundfolk_core::catalog::{Health, Station};
use soundfolk_core::state;

use super::Abort;
use super::button::Button;
use super::stations::Row;
use crate::player::{Playable, View, player};

/// Time without a key before a search is sent, as in the Svelte app: it spares the catalog.
const DELAY: Duration = Duration::from_millis(300);

/// What is asked of the catalog.
#[derive(Clone, PartialEq)]
struct Request {
    text: String,
    /// 0 for a new search, else where the next page starts.
    offset: u32,
}

/// The search of Discover. Lives as long as the window.
#[derive(Clone, Copy, PartialEq)]
pub struct Search {
    /// As typed.
    text: Signal<String>,
    /// `None` until Discover first opens.
    request: Signal<Option<Request>>,
    results: Signal<Vec<Station>>,
    next: Signal<Option<u32>>,
    loading: Signal<bool>,
    error: Signal<Option<String>>,
}

pub fn use_search() -> Search {
    let mut search = Search {
        text: use_signal(String::new),
        request: use_signal(|| None),
        results: use_signal(Vec::new),
        next: use_signal(|| None),
        loading: use_signal(|| false),
        error: use_signal(|| None),
    };
    // A new request drops the one before, its answer with it.
    use_resource(move || {
        let request = search.request.read().clone();
        async move {
            let Some(Request { text, offset }) = request else {
                return;
            };
            search.loading.set(true);
            search.error.set(None);
            let mut asked = Abort(state::spawn(async move {
                if offset == 0 && !text.is_empty() {
                    tokio::time::sleep(DELAY).await;
                }
                player().search(text, offset).await
            }));
            let answer = (&mut asked.0).await;
            match answer.unwrap_or_else(|e| Err(e.to_string())) {
                Ok(page) => {
                    search.next.set(page.next_offset);
                    if offset == 0 {
                        search.results.set(page.stations);
                    } else {
                        append(&mut search.results.write(), page.stations);
                    }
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
    /// Searches what is typed. The same text is not searched again, unless it failed.
    fn ask(&mut self) {
        let request = Request {
            text: self.text.peek().trim().to_owned(),
            offset: 0,
        };
        let same = (self.request.peek().as_ref()).is_some_and(|r| r.text == request.text);
        if !same || self.error.peek().is_some() {
            self.request.set(Some(request));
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
    let results = search.results.read();
    let loading = (search.loading)();
    let error = search.error.read();
    rsx! {
        div { class: "field",
            input {
                class: "StationBrowser-search",
                r#type: "text",
                "aria-label": "Search stations",
                value: "{search.text}",
                oninput: move |e| {
                    search.text.set(e.value());
                    search.ask();
                },
            }
            if search.text.read().is_empty() {
                span { class: "placeholder", "Search stations" }
            }
        }
        ul { class: "StationBrowser-list",
            for s in results.iter() {
                Row {
                    key: "{s.id}",
                    station: Playable::from(s),
                    meta: meta(s),
                    warning: warning(s),
                    view,
                }
            }
        }
        if let Some(error) = &*error {
            p { class: "StationBrowser-error", role: "alert", "{error}" }
        } else if results.is_empty() {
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

/// What a row says besides the name: the country. Codec and bitrate belong to a station's details
/// (docs/06-ui-principles.md §5).
fn meta(station: &Station) -> String {
    station.country_code.clone().unwrap_or_default()
}

fn warning(station: &Station) -> Option<&'static str> {
    matches!(station.health, Health::Unreachable { .. }).then_some("Unreachable at last check")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn station(id: &str) -> Station {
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

    #[test]
    fn a_station_the_catalog_lost_is_marked() {
        let mut lost = station("a");
        assert_eq!(warning(&lost), None);
        lost.health = Health::Unreachable { last_ok: None };
        assert!(warning(&lost).is_some());
    }
}

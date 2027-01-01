// SPDX-License-Identifier: MPL-2.0
//! The window, with the classes of the Svelte components each part stands for.

mod button;
mod controls;
pub mod history;
mod search;
mod settings;
mod slider;
mod stations;

use dioxus_native::prelude::*;

use crate::icons::{SETTINGS, icon};
use crate::player::{View, player};
use button::Button;
use controls::{ClickNotice, Controls};
use history::History;
use search::{Discover, use_search};
use settings::Settings;
use stations::Favorites;

/// The Svelte app's style sheets and `blitz.css`, put together by `build.rs`.
const APP_CSS: &str = include_str!(concat!(env!("OUT_DIR"), "/app.css"));

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Listen,
    Discover,
    History,
}

const TABS: [(Tab, &str); 3] = [
    (Tab::Listen, "Listen"),
    (Tab::Discover, "Discover"),
    (Tab::History, "History"),
];

/// A task stopped when what waits for it goes away, requests included.
struct Abort<T>(tokio::task::JoinHandle<T>);

impl<T> Drop for Abort<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub fn app() -> Element {
    let mut view = use_signal(|| player().view());
    use_future(move || async move {
        let mut changes = player().watch();
        while changes.changed().await.is_ok() {
            let now = changes.borrow_and_update().clone();
            view.set(now);
        }
    });
    let mut settings = use_signal(|| false);
    let tab = use_signal(|| Tab::Listen);
    let View { keyboard, .. } = *view.read();
    let light = view.read().light();
    rsx! {
        style { {APP_CSS} }
        div {
            class: "app",
            "data-theme": if light { "light" } else { "dark" },
            "data-keyboard": "{keyboard}",
            if settings() {
                Settings { view, onclose: move |()| settings.set(false) }
            } else {
                if view.read().click_notice {
                    ClickNotice {}
                }
                Controls { view }
                Stations { view, tab, onsettings: move |()| settings.set(true) }
            }
        }
    }
}

#[component]
fn Stations(view: Signal<View>, tab: Signal<Tab>, onsettings: EventHandler<()>) -> Element {
    // Kept here: back on Discover, the text and its results are still there.
    let search = use_search();
    let count = view.read().favorites.len();
    rsx! {
        section { class: "StationBrowser-root", "aria-label": "Stations",
            div { class: "StationBrowser-bar",
                div { class: "StationBrowser-tabs", role: "tablist",
                    for (id, label) in TABS {
                        Button {
                            key: "{label}",
                            class: "StationBrowser-tab",
                            role: "tab",
                            selected: tab() == id,
                            onpress: move |()| tab.set(id),
                            "{label} "
                            if id == Tab::Listen && count > 0 {
                                span { class: "StationBrowser-count", "{count}" }
                            }
                        }
                    }
                }
                Button {
                    class: "StationBrowser-tool",
                    label: "Settings",
                    icon: icon(SETTINGS, 18, false),
                    onpress: onsettings,
                }
            }
            // A new panel for each tab: it opens at its top.
            div { key: "{tab() as u8}", class: "StationBrowser-panel", role: "tabpanel",
                match tab() {
                    Tab::Listen => rsx! { Favorites { view } },
                    Tab::Discover => rsx! { Discover { view, search } },
                    Tab::History => rsx! { History { view } },
                }
            }
        }
    }
}

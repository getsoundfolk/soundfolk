// SPDX-License-Identifier: MPL-2.0
//! The window, with the classes of the Svelte components each part stands for.

mod button;
mod controls;
mod countries;
mod data;
pub mod history;
mod kept;
pub mod keys;
mod listen;
mod lists;
pub mod mini;
mod overlay;
mod picture;
mod place;
mod recipe_section;
mod reorder;
pub mod search;
mod services;
mod settings;
mod share;
mod slider;
mod sources;
mod station_sheet;
pub mod station_text;
mod stations;
mod stats;
mod tips;

use std::rc::Rc;

use dioxus_native::prelude::*;
use tokio::sync::broadcast::error::RecvError;

use crate::icons::{MINI, SETTINGS, icon};
use crate::player::{View, player};
use crate::shell::{Request, Which, ask, use_window};
use button::Button;
use controls::{ClickNotice, Controls};
use history::History;
use keys::{Group, Shortcut};
use listen::Listen;
use lists::{Browser, ListScreen, use_browser};
use overlay::{MenuLayer, Shown, use_overlays};
use recipe_section::RecipeNotice;
use search::{Discover, Search, use_search};
use settings::Settings;
use share::{SharePanel, SharedSheet, use_sharing};
use station_sheet::StationSheet;
use tips::{TipLayer, use_tips};

/// The Svelte app's style sheets and `blitz.css`, put together by `build.rs`.
const APP_CSS: &str = include_str!(concat!(env!("OUT_DIR"), "/app.css"));

#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum Tab {
    #[default]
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

/// What the page shows, kept up to date.
fn use_view() -> Signal<View> {
    let mut view = use_signal(|| player().view());
    use_future(move || async move {
        let mut changes = player().watch();
        while changes.changed().await.is_ok() {
            let now = changes.borrow_and_update().clone();
            view.set(now);
        }
    });
    view
}

/// Runs the shortcuts pressed while nothing has the focus.
fn use_shortcuts(mut act: impl FnMut(Shortcut) + Copy + 'static) {
    use_future(move || async move {
        let mut shortcuts = player().shortcuts();
        loop {
            match shortcuts.recv().await {
                Ok(shortcut) => act(shortcut),
                Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => return,
            }
        }
    });
}

/// The main window.
pub fn app() -> Element {
    use_window();
    let view = use_view();
    let mut page = use_signal(|| None::<Rc<MountedData>>);
    let over = use_overlays(page);
    let tips = use_tips(page);
    let browser = use_browser();
    let Browser {
        mut tab,
        mut settings,
        ..
    } = browser;
    // The deletion of the history waits for its confirmation: Escape cancels it first.
    let mut confirming = use_signal(|| false);
    use_sharing(view, over, browser);
    // Kept here: back on Discover, the text and its results are still there.
    let mut search = use_search();
    let mut act = move |shortcut| match shortcut {
        Shortcut::Toggle => player().toggle(),
        Shortcut::Mute => player().toggle_mute(),
        Shortcut::Search => {
            over.close_all();
            settings.set(false);
            browser.close_list();
            tab.set(Tab::Discover);
            search.focus();
        }
        Shortcut::Close if over.close_menu() || over.close_offer() || over.close_sheet() => {}
        Shortcut::Close if confirming() => confirming.set(false),
        Shortcut::Close => settings.set(false),
    };
    use_shortcuts(act);
    let View { keyboard, .. } = *view.read();
    let light = view.read().light();
    rsx! {
        style { {APP_CSS} }
        div {
            class: "app",
            "data-theme": if light { "light" } else { "dark" },
            "data-keyboard": "{keyboard}",
            onmounted: move |e| page.set(Some(e.data())),
            onmouseover: move |_| tips.moved(),
            onmouseleave: move |_| tips.moved(),
            onpointerdown: move |_| tips.hide(),
            onwheel: move |_| tips.hide(),
            onkeydown: move |e| {
                tips.hide();
                keys::follow_tab(&e, page());
                if let Some(shortcut) = keys::pressed(&e) {
                    e.prevent_default();
                    act(shortcut);
                }
            },
            if settings() {
                Settings { view, confirming, onclose: move |()| settings.set(false) }
            } else {
                if view.read().click_notice {
                    ClickNotice {}
                }
                Controls { view }
                Stations { view, browser, search, onsettings: move |()| settings.set(true) }
            }
            match over.station() {
                Some(Shown::Received(received, note)) => rsx! {
                    SharedSheet { received, note, over }
                },
                Some(shown) => rsx! {
                    StationSheet { shown, over, view }
                },
                None => rsx! {
                    RecipeNotice { over, view }
                },
            }
            SharePanel { over }
            MenuLayer { over }
            TipLayer { tips }
        }
    }
}

#[component]
fn Stations(
    view: Signal<View>,
    browser: Browser,
    search: Search,
    onsettings: EventHandler<()>,
) -> Element {
    let Browser { mut tab, .. } = browser;
    let list = browser.open(view);
    let (_, back) = TABS[tab() as usize];
    let count = view.read().favorites.len() + view.read().favorite_lists().len();
    rsx! {
        section { class: "StationBrowser-root", "aria-label": "Stations",
            div { class: "StationBrowser-bar",
                Group {
                    class: "StationBrowser-tabs",
                    role: "tablist",
                    current: tab() as usize,
                    count: TABS.len(),
                    onpick: move |next: usize| tab.set(TABS[next].0),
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
                    label: "Mini player",
                    title: "Mini player",
                    icon: icon(MINI, 18, false),
                    onpress: |()| ask(Request::Open(Which::Mini)),
                }
                Button {
                    class: "StationBrowser-tool",
                    label: "Settings",
                    title: "Settings",
                    icon: icon(SETTINGS, 18, false),
                    onpress: onsettings,
                }
            }
            // A new panel for each tab and list: it opens at its top. In a loop, as a key counts
            // only there.
            for opened in [list.as_ref().map(|l| l.id.clone())] {
                div {
                    key: "{tab() as u8} {opened:?}",
                    class: "StationBrowser-panel",
                    role: "tabpanel",
                    "data-scrolls": "true",
                    match tab() {
                        _ if list.is_some() => rsx! {
                            for list in list.clone() {
                                ListScreen { key: "{list.id}", list, back, view }
                            }
                        },
                        Tab::Listen => rsx! {
                            Listen { view, ondiscover: move |()| tab.set(Tab::Discover) }
                        },
                        Tab::Discover => rsx! {
                            Discover { view, search }
                        },
                        Tab::History => rsx! {
                            History { view }
                        },
                    }
                }
            }
        }
    }
}

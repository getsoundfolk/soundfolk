// SPDX-License-Identifier: MPL-2.0
//! The curated lists: a row of Discover (`ListRow`), a card of the search and of the favorites, and
//! a list's own screen (`ListScreen`).

use std::rc::Rc;
use std::sync::Arc;

use blitz_dom::ScrollBehavior;
use dioxus_native::prelude::*;
use soundfolk_core::catalog::{Health, Station};
use soundfolk_core::curated_lists::CuratedList;

use super::Tab;
use super::button::Button;
use super::kept;
use super::keys;
use super::overlay::overlays;
use super::search::CatalogRow;
use super::share::sharing;
use super::slider::wheel_pixels;
use super::station_text::{curators, stations as counted};
use crate::icons::{BACK, STAR, icon};
use crate::player::{Playable, View, player};

/// Stations in a row of Discover; the list's screen has them all.
const SHOWN: usize = 10;

/// What the window shows under the player.
#[derive(Clone, Copy, PartialEq)]
pub struct Browser {
    pub tab: Signal<Tab>,
    pub settings: Signal<bool>,
    /// The list open, and the tab it was opened in.
    list: Signal<Option<(String, Tab)>>,
}

pub fn use_browser() -> Browser {
    let tab = use_signal(|| kept::read(|k| k.tab));
    let settings = use_signal(|| false);
    let list = use_signal(|| kept::read(|k| k.list.clone()));
    use_effect(move || {
        kept::write(|k| (k.tab, k.list) = (tab(), list()));
    });
    use_context_provider(|| Browser {
        tab,
        settings,
        list,
    })
}

pub fn browser() -> Browser {
    consume_context()
}

impl Browser {
    /// Opens a list in the tab it is asked from: a favorite in Listen, the others in Discover.
    pub fn open_list(mut self, id: String) {
        overlays().close_sheet();
        let tab = match *self.tab.peek() {
            Tab::Listen => Tab::Listen,
            Tab::Discover | Tab::History => Tab::Discover,
        };
        self.list.set(Some((id, tab)));
        self.settings.set(false);
        self.tab.set(tab);
    }

    pub fn close_list(mut self) {
        self.list.set(None);
    }

    /// The list this tab shows, unless it is no longer published.
    pub fn open(self, view: Signal<View>) -> Option<CuratedList> {
        let list = self.list.read();
        let (id, _) = list.as_ref().filter(|(_, tab)| *tab == (self.tab)())?;
        view.read().list(id).cloned()
    }
}

/// The stations of a list, asked again once new lists arrive.
fn use_stations(id: String, view: Signal<View>) -> Resource<Result<Arc<[Station]>, String>> {
    let lists = use_memo(move || view.read().lists.as_ptr() as usize);
    use_resource(move || {
        lists();
        player().list_stations(id.clone())
    })
}

#[component]
fn Star(class: &'static str, list: CuratedList, size: u32, view: Signal<View>) -> Element {
    let CuratedList { id, title, .. } = list;
    let favorite = view.read().is_favorite_list(&id);
    let (label, tip) = if favorite {
        (
            format!("Remove {title} from favorites"),
            "Remove from favorites",
        )
    } else {
        (format!("Add {title} to favorites"), "Add to favorites")
    };
    rsx! {
        Button {
            class,
            label,
            title: tip,
            pressed: favorite,
            icon: icon(STAR, size, favorite),
            onpress: move |()| player().toggle_favorite_list(id.clone()),
        }
    }
}

/// A list in Discover, with its first stations to play in one click.
#[component]
pub fn ListRow(list: CuratedList, view: Signal<View>) -> Element {
    let stations = use_stations(list.id.clone(), view);
    let browser = browser();
    let CuratedList {
        id,
        title,
        description,
        ..
    } = list.clone();
    let open = use_callback(move |()| browser.open_list(id.clone()));
    let by = curators(&list);
    let all = list.items.len();
    let v = view.read();
    rsx! {
        section { class: "ListRow-row", "aria-label": "{title}",
            header { class: "ListRow-header",
                div { class: "ListRow-text",
                    h3 { class: "ListRow-heading",
                        Button { class: "ListRow-title", onpress: open, "{title}" }
                        span { class: "ListRow-by", "by {by}" }
                    }
                    p { class: "ListRow-description", title: "{description}", "{description}" }
                }
                Button {
                    class: "ListRow-link",
                    label: "See all {all} stations of {title}",
                    onpress: open,
                    "See all {all}"
                }
                Star { class: "ListRow-star", list, size: 16, view }
            }
            Strip { class: "ListRow-strip", label: "Stations of {title}",
                match &*stations.read() {
                    Some(Ok(stations)) => rsx! {
                        for s in stations.iter().take(SHOWN) {
                            li { key: "{s.id}",
                                Tile {
                                    station: Playable::from(s),
                                    country: s.country_code.clone().unwrap_or_default(),
                                    down: matches!(s.health, Health::Unreachable { .. }),
                                    active: v.station.as_ref().is_some_and(|on_air| on_air.id == s.id),
                                    name: v.shown(&s.id, &s.name),
                                }
                            }
                        }
                    },
                    Some(Err(_)) => rsx! {
                        li { class: "ListRow-placeholder", "The stations could not be loaded." }
                    },
                    None => rsx! {
                        li { class: "ListRow-placeholder", "Loading the stations…" }
                    },
                }
            }
        }
    }
}

/// A list that goes sideways, with Shift and the wheel too: Blitz only knows a wheel that does.
#[component]
pub fn Strip(class: &'static str, label: String, children: Element) -> Element {
    let mut strip = use_signal(|| None::<Rc<MountedData>>);
    rsx! {
        ul {
            class,
            "aria-label": label,
            "data-scrolls": "x",
            onmounted: move |e| strip.set(Some(e.data())),
            onwheel: move |e| {
                if e.modifiers().shift() {
                    e.prevent_default();
                    let by = -wheel_pixels(e.delta());
                    keys::on_node(strip(), move |doc, node| {
                        doc.scroll_by(node, by, 0.0, ScrollBehavior::Instant);
                    });
                }
            },
            {children}
        }
    }
}

#[component]
fn Tile(station: Playable, name: String, country: String, down: bool, active: bool) -> Element {
    let class: &'static str = if down {
        "ListRow-tile down"
    } else {
        "ListRow-tile"
    };
    rsx! {
        Button {
            class,
            title: "Play {name}",
            active,
            onpress: move |()| player().play(station.clone()),
            span { class: "ListRow-name", "{name}" }
            span { class: "ListRow-small",
                if active {
                    span { class: "ListRow-onAir" }
                    "On air"
                } else {
                    "{country}"
                }
            }
        }
    }
}

/// A list found by the search.
#[component]
pub fn FoundList(list: CuratedList) -> Element {
    let browser = browser();
    let CuratedList {
        id, title, items, ..
    } = list;
    rsx! {
        li { class: "StationBrowser-card",
            Button {
                class: "StationBrowser-cardOpen",
                onpress: move |()| browser.open_list(id.clone()),
                span { class: "StationBrowser-cardTitle", "{title}" }
                span { class: "StationBrowser-cardMeta", "List · {counted(items.len())}" }
            }
        }
    }
}

/// A list among the favorites.
#[component]
pub fn FavoriteList(list: CuratedList, view: Signal<View>) -> Element {
    let browser = browser();
    let about = format!(
        "List by {} · {}",
        curators(&list),
        counted(list.items.len())
    );
    let CuratedList { id, title, .. } = list.clone();
    rsx! {
        li { class: "StationBrowser-card",
            Button {
                class: "StationBrowser-cardOpen",
                onpress: move |()| browser.open_list(id.clone()),
                span { class: "StationBrowser-cardTitle", "{title}" }
                span { class: "StationBrowser-cardMeta", "{about}" }
            }
            Star { class: "StationBrowser-star", list, size: 16, view }
        }
    }
}

/// All the stations of a list, in the curator's order. `back` names the tab it was opened in.
#[component]
pub fn ListScreen(list: CuratedList, back: &'static str, view: Signal<View>) -> Element {
    let browser = browser();
    let stations = use_stations(list.id.clone(), view);
    let mut exporting = use_signal(|| false);
    let mut notice = use_signal(|| None::<String>);
    let mut error = use_signal(|| None::<String>);
    let ready = matches!(&*stations.read(), Some(Ok(found)) if !found.is_empty());
    let surprise = move |()| {
        if let Some(Ok(stations)) = &*stations.peek() {
            player().surprise_from(&healthy(stations));
        }
    };
    let id = list.id.clone();
    let export = move |()| {
        let id = id.clone();
        exporting.set(true);
        error.set(None);
        spawn(async move {
            match player().export_list(id).await {
                Ok(said) => notice.set(Some(said)),
                Err(e) => error.set(Some(e)),
            }
            exporting.set(false);
        });
    };
    let open = use_callback(move |login: String| {
        error.set(None);
        spawn(async move {
            let opened = player().open_link(format!("https://github.com/{login}"));
            error.set(opened.await.err());
        });
    });
    rsx! {
        div { class: "ListScreen-screen",
            Button {
                class: "ListScreen-back iconed",
                onpress: move |()| browser.close_list(),
                span { dangerous_inner_html: icon(BACK, 16, false) }
                "{back}"
            }
            header { class: "ListScreen-header",
                div { class: "ListScreen-titleLine",
                    h2 { class: "ListScreen-title", "{list.title}" }
                    Star { class: "ListScreen-star", list: list.clone(), size: 18, view }
                }
                p { class: "ListScreen-description", "{list.description}" }
                p { class: "ListScreen-meta",
                    "by "
                    for (at, login) in list.curators.iter().cloned().enumerate() {
                        Button {
                            key: "{login}",
                            class: "ListScreen-curator",
                            title: "github.com/{login}",
                            onpress: {
                                let login = login.clone();
                                move |()| open.call(login.clone())
                            },
                            "@{login}"
                        }
                        if at + 1 < list.curators.len() {
                            ", "
                        }
                    }
                    " · {counted(list.items.len())}"
                }
            }
            div { class: "ListScreen-actions",
                Button {
                    class: "ListScreen-button",
                    disabled: !ready,
                    onpress: surprise,
                    "Surprise me"
                }
                Button {
                    class: "ListScreen-button",
                    disabled: !ready || exporting(),
                    onpress: export,
                    "Export M3U"
                }
                Button {
                    class: "ListScreen-button",
                    disabled: sharing().busy(),
                    onpress: {
                        let CuratedList { id, title, .. } = list.clone();
                        move |()| sharing().list(id.clone(), title.clone())
                    },
                    "Share"
                }
            }
            if let Some(notice) = notice() {
                p { class: "ListScreen-notice", role: "status", "{notice}" }
            }
            if let Some(error) = error() {
                p { class: "ListScreen-error", role: "alert", "{error}" }
            }
            match &*stations.read() {
                None => rsx! {
                    p { class: "ListScreen-empty", "Loading the stations…" }
                },
                Some(Err(e)) => rsx! {
                    p { class: "ListScreen-error", role: "alert", "{e}" }
                },
                Some(Ok(stations)) => rsx! {
                    ul { class: "ListScreen-stations",
                        for s in stations.iter() {
                            CatalogRow { key: "{s.id}", station: s.clone(), view }
                        }
                    }
                },
            }
        }
    }
}

/// Those the catalog's last check could reach, or all when it reached none.
fn healthy(stations: &[Station]) -> Vec<Playable> {
    let up = stations.iter().filter(|s| s.health == Health::Ok);
    let up: Vec<_> = up.map(Playable::from).collect();
    if up.is_empty() {
        stations.iter().map(Playable::from).collect()
    } else {
        up
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::search::tests::station;

    #[test]
    fn a_surprise_comes_from_the_stations_that_are_up() {
        let mut down = station("down");
        down.health = Health::Unreachable { last_ok: None };
        let ids = |stations: &[Station]| -> Vec<String> {
            healthy(stations).into_iter().map(|s| s.id).collect()
        };
        assert_eq!(ids(&[down.clone(), station("up")]), ["up"]);
        assert_eq!(ids(&[down]), ["down"]);
    }
}

// SPDX-License-Identifier: MPL-2.0
//! Listen: what is mine (`ListenPanel`), the favorites, then the stations added by their address.

use dioxus_native::prelude::keyboard_types::NamedKey;
use dioxus_native::prelude::*;
use soundfolk_core::curated_lists::MyList;

use super::button::Button;
use super::keys;
use super::lists::FavoriteList;
use super::reorder::{OrderedList, moved, use_reorder};
use super::station_text::host_of;
use super::stations::{Row, is_personal};
use crate::icons::{PLUS, icon};
use crate::player::{Playable, View, player};

#[component]
pub fn Listen(view: Signal<View>, ondiscover: EventHandler<()>) -> Element {
    // What the last export did, or why it did not.
    let mut exported = use_signal(|| None::<Result<String, String>>);
    let export = use_callback(move |list: MyList| {
        exported.set(None);
        spawn(async move {
            let outcome = player().export_stations(list).await;
            exported.set(Some(outcome));
        });
    });
    rsx! {
        match exported() {
            None => rsx! {},
            Some(Ok(said)) => rsx! {
                p { class: "StationBrowser-notice", role: "status", "{said}" }
            },
            Some(Err(e)) => rsx! {
                p { class: "StationBrowser-error", role: "alert", "{e}" }
            },
        }
        Favorites { view, ondiscover, export }
        MyStations { view, export }
    }
}

#[component]
fn Favorites(
    view: Signal<View>,
    ondiscover: EventHandler<()>,
    export: Callback<MyList>,
) -> Element {
    let v = view.read();
    let rows = v.favorites.iter().map(|f| {
        let name = v.shown(&f.station_id, &f.name);
        (f.station_id.clone(), name)
    });
    let order = use_reorder(rows.collect(), move |(from, to)| {
        let ids = view.peek();
        let ids: Vec<_> = ids.favorites.iter().map(|f| f.station_id.clone()).collect();
        player().reorder_favorites(moved(&ids, from, to));
    });
    let several = v.favorites.len() > 1;
    let lists = v.favorite_lists();
    rsx! {
        section { class: "StationBrowser-section", "aria-label": "Favorites",
            header { class: "StationBrowser-sectionHeader",
                h2 { class: "StationBrowser-sectionTitle", "Favorites" }
                if !v.favorites.is_empty() {
                    Button {
                        class: "StationBrowser-link",
                        onpress: move |()| {
                            let pool: Vec<_> = view.peek().favorites.iter().map(Playable::from).collect();
                            player().surprise_from(&pool);
                        },
                        "Surprise me"
                    }
                    Button {
                        class: "StationBrowser-link",
                        onpress: move |()| export.call(MyList::Favorites),
                        "Export M3U"
                    }
                }
            }
            if v.favorites.is_empty() && lists.is_empty() {
                p { class: "StationBrowser-hint",
                    "Star a station or a list to keep it here. "
                    Button { class: "StationBrowser-link", onpress: ondiscover, "Discover stations" }
                }
            }
            if !lists.is_empty() {
                ul { class: "StationBrowser-cards",
                    for list in lists {
                        FavoriteList { key: "{list.id}", list, view }
                    }
                }
            }
            if !v.favorites.is_empty() {
                OrderedList { order, class: "StationBrowser-list",
                    for (index, f) in order.shown(&v.favorites) {
                        Row {
                            key: "{f.station_id}",
                            station: Playable::from(&f),
                            meta: f.genre.clone().filter(|_| is_personal(&f.station_id)).unwrap_or_default(),
                            place: several.then_some((order, index)),
                            view,
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn MyStations(view: Signal<View>, export: Callback<MyList>) -> Element {
    let mut adding = use_signal(|| false);
    let v = view.read();
    rsx! {
        section { class: "StationBrowser-section", "aria-label": "My stations",
            header { class: "StationBrowser-sectionHeader",
                h2 { class: "StationBrowser-sectionTitle", "My stations" }
                if !v.personal.is_empty() {
                    Button {
                        class: "StationBrowser-link",
                        onpress: move |()| {
                            let pool: Vec<_> = view.peek().personal.iter().map(Playable::from).collect();
                            player().surprise_from(&pool);
                        },
                        "Surprise me"
                    }
                    Button {
                        class: "StationBrowser-link",
                        onpress: move |()| export.call(MyList::MyStations),
                        "Export M3U"
                    }
                }
                Button {
                    class: "StationBrowser-link add",
                    expanded: adding(),
                    onpress: move |()| adding.toggle(),
                    if adding() {
                        "Cancel"
                    } else {
                        span { dangerous_inner_html: icon(PLUS, 14, false) }
                        "Add a station"
                    }
                }
            }
            if adding() {
                AddStation { onadded: move |()| adding.set(false) }
            }
            if v.personal.is_empty() && !adding() {
                p { class: "StationBrowser-hint",
                    "Stations you add by their stream address. They stay on this device."
                }
            }
            ul { class: "StationBrowser-list",
                for s in &v.personal {
                    Row {
                        key: "{s.station_id}",
                        station: Playable::from(s),
                        meta: s.genre.clone().unwrap_or_else(|| host_of(&s.stream_url)),
                        onremove: {
                            let id = s.station_id.clone();
                            move |()| player().remove_personal(id.clone())
                        },
                        view,
                    }
                }
            }
        }
    }
}

/// `AddStationForm`.
#[component]
fn AddStation(onadded: EventHandler<()>) -> Element {
    let url = use_signal(String::new);
    let name = use_signal(String::new);
    let mut pending = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let ready =
        move || !pending() && !url.read().trim().is_empty() && !name.read().trim().is_empty();
    let submit = use_callback(move |()| {
        if !ready() {
            return;
        }
        pending.set(true);
        error.set(None);
        spawn(async move {
            match player().add_personal(url(), name(), false).await {
                Ok(_) => onadded.call(()),
                Err(e) => {
                    error.set(Some(e));
                    pending.set(false);
                }
            }
        });
    });
    let fields = [
        ("Stream URL", "Stream URL, .m3u or .pls", url),
        ("Station name", "Name", name),
    ];
    rsx! {
        div { class: "AddStationForm-form", role: "form", "aria-label": "Add a station",
            for (at, (label, hint, mut text)) in fields.into_iter().enumerate() {
                div { key: "{label}", class: "field",
                    input {
                        class: "AddStationForm-input",
                        r#type: "text",
                        "aria-label": label,
                        value: "{text}",
                        disabled: pending(),
                        onmounted: move |e| {
                            if at == 0 {
                                keys::focus(e.data());
                            }
                        },
                        oninput: move |e| text.set(e.value()),
                        onkeydown: move |e: KeyboardEvent| {
                            if e.key() == Key::Named(NamedKey::Enter) {
                                submit.call(());
                            }
                            keys::typing(e);
                        },
                    }
                    if text.read().is_empty() {
                        span { class: "placeholder", "{hint}" }
                    }
                }
            }
            Button {
                class: "AddStationForm-button",
                disabled: !ready(),
                onpress: submit,
                if pending() { "Testing stream…" } else { "Add" }
            }
            p { class: "AddStationForm-hint",
                "The stream is tested before it is saved. The station stays on this device."
            }
            if let Some(error) = error() {
                p { class: "AddStationForm-error", role: "alert", "{error}" }
            }
        }
    }
}

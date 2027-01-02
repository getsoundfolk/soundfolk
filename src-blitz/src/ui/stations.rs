// SPDX-License-Identifier: MPL-2.0
//! A station in a list (`StationRow`).

use std::rc::Rc;

use dioxus_native::prelude::*;

use super::button::Button;
use super::keys;
use super::reorder::{Handle, Reorder};
use crate::icons::{CLOSE, INFO, PLAY, STAR, icon};
use crate::player::{Playable, View, player};

/// A station the user added by its address.
pub fn is_personal(id: &str) -> bool {
    id.starts_with("user:")
}

#[component]
pub fn Row(
    station: Playable,
    #[props(default)] meta: String,
    warning: Option<String>,
    /// Shows its details: from its button, or a right click on the row.
    oninfo: Option<EventHandler<()>>,
    onremove: Option<EventHandler<()>>,
    /// In a list put in order by hand: that list, and the row's place as saved.
    place: Option<(Reorder, usize)>,
    view: Signal<View>,
) -> Element {
    let mut row = use_signal(|| None::<Rc<MountedData>>);
    let v = view.read();
    let active = v.station.as_ref().is_some_and(|s| s.id == station.id);
    let favorite = v.is_favorite(&station.id);
    let name = v.shown(&station.id, &station.name);
    let (to_play, to_star) = (station.clone(), station.clone());
    let star = if favorite {
        format!("Remove {name} from favorites")
    } else {
        format!("Add {name} to favorites")
    };
    rsx! {
        li {
            class: "StationRow-row",
            "data-active": "{active}",
            "data-dragged": "{place.is_some_and(|(order, index)| order.is_dragged(index))}",
            onmounted: move |e| row.set(Some(e.data())),
            onkeydown: move |e| keys::row_keydown(&e, row()),
            oncontextmenu: move |_| {
                if let Some(oninfo) = oninfo {
                    oninfo.call(());
                }
            },
            if let Some((order, index)) = place {
                Handle { order, class: "StationRow-handle", name: name.clone(), index }
            }
            Button {
                class: "StationRow-play",
                label: "Play {name}",
                title: "Play {name}",
                icon: icon(PLAY, 14, false),
                onpress: move |()| player().play(to_play.clone()),
            }
            div { class: "StationRow-text",
                p { class: "StationRow-name", title: "{name}",
                    if active {
                        span { class: "StationRow-onAir" }
                    }
                    "{name}"
                    if is_personal(&station.id) {
                        span { class: "StationRow-badge", "personal" }
                    }
                }
                if !meta.is_empty() {
                    p { class: "StationRow-meta", title: "{meta}", "{meta}" }
                }
                if let Some(warning) = warning {
                    p { class: "StationRow-warning", "{warning}" }
                }
            }
            if let Some(oninfo) = oninfo {
                Button {
                    class: "StationRow-icon",
                    label: "Details of {name}",
                    title: "Details",
                    icon: icon(INFO, 16, false),
                    onpress: oninfo,
                }
            }
            if let Some(onremove) = onremove {
                Button {
                    class: "StationRow-icon",
                    label: "Remove {name}",
                    title: "Remove",
                    icon: icon(CLOSE, 16, false),
                    onpress: onremove,
                }
            }
            Button {
                class: "StationRow-icon",
                label: star,
                pressed: favorite,
                icon: icon(STAR, 16, favorite),
                onpress: move |()| player().toggle_favorite(to_star.clone()),
            }
        }
    }
}

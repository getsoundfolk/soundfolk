// SPDX-License-Identifier: MPL-2.0
//! The favorites, and a station in a list (`StationRow`).

use dioxus_native::prelude::*;

use super::button::Button;
use crate::icons::{PLAY, STAR, icon};
use crate::player::{Playable, View, player};

#[component]
pub fn Favorites(view: Signal<View>) -> Element {
    let v = view();
    rsx! {
        if v.favorites.is_empty() {
            p { class: "StationBrowser-empty", "No favorites yet: star a station in Discover." }
        }
        ul { class: "StationBrowser-list",
            for f in &v.favorites {
                Row { key: "{f.station_id}", station: Playable::from(f), view }
            }
        }
    }
}

#[component]
pub fn Row(
    station: Playable,
    #[props(default)] meta: String,
    warning: Option<&'static str>,
    view: Signal<View>,
) -> Element {
    let v = view.read();
    let active = v.station.as_ref().is_some_and(|s| s.id == station.id);
    let favorite = v.is_favorite(&station.id);
    let (to_play, to_star) = (station.clone(), station.clone());
    let star = if favorite {
        format!("Remove {} from favorites", station.name)
    } else {
        format!("Add {} to favorites", station.name)
    };
    rsx! {
        li { class: "StationRow-row", "data-active": "{active}",
            Button {
                class: "StationRow-play",
                label: "Play {station.name}",
                icon: icon(PLAY, 14, false),
                onpress: move |()| player().play(to_play.clone()),
            }
            div { class: "StationRow-text",
                p { class: "StationRow-name",
                    if active {
                        span { class: "StationRow-onAir" }
                    }
                    "{station.name}"
                }
                if !meta.is_empty() {
                    p { class: "StationRow-meta", "{meta}" }
                }
                if let Some(warning) = warning {
                    p { class: "StationRow-warning", "{warning}" }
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

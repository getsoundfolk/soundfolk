// SPDX-License-Identifier: MPL-2.0
//! The mini player (`MiniPlayer`): the whole window, which has no title bar. All of it moves the
//! window but the controls.

use std::rc::Rc;
use std::sync::Weak;

use blitz_dom::{BaseDocument, Node, NodeId};
use dioxus_native::prelude::dioxus_html::input_data::MouseButton;
use dioxus_native::prelude::*;
use soundfolk_core::db::HistoryEntry;
use winit::window::Window;

use super::button::Button;
use super::controls::{Like, Play, Skip, status};
use super::keys::{self, Shortcut, on_node};
use super::picture::Picture;
use super::slider::{Slider, Speaker, use_wheel};
use super::tips::{TipLayer, use_tips};
use super::{APP_CSS, use_shortcuts, use_view};
use crate::icons::{EXPAND, HISTORY, SHRINK, WINDOW, icon};
use crate::player::{Playable, View, player};
use crate::shell::{Request, Which, ask, use_window};

/// Whether `node` is in something that takes the press for itself.
fn in_control(doc: &BaseDocument, node: Option<NodeId>) -> bool {
    let controls = |node: &Node| {
        node.is_focussable()
            || node
                .element_data()
                .is_some_and(|e| &*e.name.local == "button")
    };
    let mut node = node.and_then(|id| doc.get_node(id));
    while let Some(element) = node {
        if controls(element) {
            return true;
        }
        node = element.parent_node();
    }
    false
}

/// Moves the window with the pointer, when it is pressed on no control.
fn drag(page: Option<Rc<MountedData>>, window: Weak<dyn Window>) {
    on_node(page, move |doc, _| {
        if in_control(doc, doc.get_hover_node_id()) {
            return;
        }
        // The window manager takes the pointer: the page never hears of its release.
        doc.set_mousedown_node_id(None);
        if let Some(window) = window.upgrade()
            && let Err(e) = window.drag_window()
        {
            tracing::warn!("the mini player does not move: {e}");
        }
    });
}

pub fn app() -> Element {
    let window = use_window();
    let view = use_view();
    let mut page = use_signal(|| None::<Rc<MountedData>>);
    let tips = use_tips(page);
    let act = move |shortcut| match shortcut {
        Shortcut::Toggle => player().toggle(),
        Shortcut::Mute => player().toggle_mute(),
        // Nothing here to search in, nor to close.
        Shortcut::Search | Shortcut::Close => {}
    };
    use_shortcuts(act);
    let v = view.read();
    let (light, compact) = (v.light(), v.compact);
    let art = if compact {
        "MiniPlayer-compactArt"
    } else {
        "MiniPlayer-art"
    };
    rsx! {
        style { {APP_CSS} }
        div {
            class: "app mini",
            "data-theme": if light { "light" } else { "dark" },
            "data-keyboard": "{v.keyboard}",
            onmounted: move |e| page.set(Some(e.data())),
            onmouseover: move |_| tips.moved(),
            onmouseleave: move |_| tips.moved(),
            onwheel: move |_| tips.hide(),
            onpointerdown: move |e| {
                tips.hide();
                if e.trigger_button() == Some(MouseButton::Primary) {
                    drag(page(), window.clone());
                }
            },
            onkeydown: move |e| {
                tips.hide();
                keys::follow_tab(&e, page());
                if let Some(shortcut) = keys::pressed(&e) {
                    e.prevent_default();
                    act(shortcut);
                }
            },
            div { class: "MiniPlayer-root", "data-compact": "{compact}",
                Picture {
                    class: art,
                    enough: 320,
                    view,
                }
                if compact {
                    Compact { view }
                } else {
                    Full { view }
                }
            }
            TipLayer { tips }
        }
    }
}

#[component]
fn Compact(view: Signal<View>) -> Element {
    let v = view.read();
    let station = v.station_name().unwrap_or_else(|| "No station yet".into());
    // Said only while it matters, as in the player.
    let line = status(&v).or_else(|| {
        let track = v.on_air()?;
        let artist = track.artist.map_or(String::new(), |a| format!("{a} - "));
        Some(("playing", format!("{artist}{}", track.title)))
    });
    rsx! {
        Button {
            class: "MiniPlayer-corner",
            label: "Enlarge the mini player",
            title: "Enlarge the mini player",
            icon: icon(EXPAND, 14, false),
            onpress: |()| player().set_compact(false),
        }
        div { class: "MiniPlayer-compactBody",
            p { class: "MiniPlayer-compactTitle", title: "{station}", "{station}" }
            if let Some((kind, text)) = line {
                p {
                    class: "MiniPlayer-compactLine",
                    "data-error": "{kind == \"error\"}",
                    title: "{text}",
                    "{text}"
                }
            }
            div { class: "MiniPlayer-compactRow",
                Skip { class: "MiniPlayer-control", size: 16, forward: false, view }
                Play { class: "MiniPlayer-play", size: 14, view }
                Skip { class: "MiniPlayer-control", size: 16, forward: true, view }
                span { class: "MiniPlayer-push" }
                Like { class: "MiniPlayer-control", view }
            }
        }
    }
}

#[component]
fn Full(view: Signal<View>) -> Element {
    let wheel = use_wheel();
    let v = view.read();
    let station = v.station_name().unwrap_or_else(|| "No station yet".into());
    let (title, artist) = v
        .on_air()
        .map_or((None, None), |t| (Some(t.title), t.artist));
    let message = status(&v).or_else(|| v.up_next().map(|next| ("next", next)));
    rsx! {
        div { class: "MiniPlayer-shade" }
        Button {
            class: "MiniPlayer-back",
            label: "Back to the full player",
            title: "Back to the full player",
            icon: icon(WINDOW, 14, false),
            onpress: |()| ask(Request::Open(Which::Main)),
        }
        section { class: "MiniPlayer-left", "aria-label": "Player",
            div { class: "MiniPlayer-tools",
                div { class: "MiniPlayer-volume", role: "group", "aria-label": "Volume", onwheel: wheel,
                    Slider { class: "slider miniSlider", volume: v.volume, muted: v.muted }
                    Speaker { class: "MiniPlayer-artButton", size: 16, muted: v.muted }
                }
                Button {
                    class: "MiniPlayer-artButton",
                    label: "Shrink the mini player",
                    title: "Shrink the mini player",
                    icon: icon(SHRINK, 16, false),
                    onpress: |()| player().set_compact(true),
                }
                Like { class: "MiniPlayer-artButton", view }
            }
            div { class: "MiniPlayer-text",
                p { class: "MiniPlayer-station", title: "{station}", "{station}" }
                if let Some(title) = title {
                    p { class: "MiniPlayer-title", title: "{title}", "{title}" }
                }
                if let Some(artist) = artist {
                    p { class: "MiniPlayer-artist", title: "{artist}", "{artist}" }
                }
                if let Some((kind, text)) = message {
                    p {
                        class: "MiniPlayer-message",
                        "data-error": "{kind == \"error\"}",
                        title: "{text}",
                        "{text}"
                    }
                }
            }
            div { class: "MiniPlayer-transport",
                Skip { class: "MiniPlayer-artButton", size: 16, forward: false, view }
                Play { class: "MiniPlayer-play", size: 16, view }
                Skip { class: "MiniPlayer-artButton", size: 16, forward: true, view }
            }
        }
        Side { view }
    }
}

/// The right column: the favorites (a click plays one) or the titles heard lately. Which is not
/// kept: the favorites are the useful default.
#[component]
fn Side(view: Signal<View>) -> Element {
    let mut recent = use_signal(|| false);
    let mut list = use_signal(|| None::<Rc<MountedData>>);
    let current = use_memo(move || view.read().station.as_ref().map(|s| s.id.clone()));
    // The station on air stays in sight.
    use_effect(move || {
        current();
        recent();
        on_node(list(), |doc, list| {
            let found = doc.query_selector_all_in(list, "[aria-current=\"true\"]");
            let first = found.ok().and_then(|found| found.first().copied());
            if let Some(item) = first {
                // It has no place yet: the next frame would give it one.
                doc.resolve(0.0);
                keys::reveal(doc, item);
            }
        });
    });
    rsx! {
        section {
            class: "MiniPlayer-right",
            "aria-label": if recent() { "Recently heard" } else { "Favorites" },
            div {
                class: "MiniPlayer-list",
                "data-scrolls": "true",
                onmounted: move |e| list.set(Some(e.data())),
                if recent() {
                    Recent { view }
                } else {
                    Favorites { view, current: current() }
                }
            }
            Button {
                class: "MiniPlayer-control MiniPlayer-tab",
                label: "Recently heard",
                title: "Recently heard",
                pressed: recent(),
                icon: icon(HISTORY, 16, false),
                onpress: move |()| recent.toggle(),
            }
        }
    }
}

#[component]
fn Favorites(view: Signal<View>, current: Option<String>) -> Element {
    let v = view.read();
    rsx! {
        for favorite in &v.favorites {
            Favorite {
                key: "{favorite.station_id}",
                name: v.shown(&favorite.station_id, &favorite.name),
                current: current.as_ref() == Some(&favorite.station_id),
                station: Playable::from(favorite),
            }
        }
        if v.favorites.is_empty() {
            p { class: "MiniPlayer-empty", "No favorites yet: star a station in the full player." }
        }
    }
}

#[component]
fn Favorite(name: String, current: bool, station: Playable) -> Element {
    rsx! {
        Button {
            class: "MiniPlayer-item",
            title: name.clone(),
            current,
            onpress: move |()| player().play(station.clone()),
            "{name}"
        }
    }
}

/// "Artist - Title" (`displayTitle`).
fn full(entry: &HistoryEntry) -> String {
    match &entry.artist {
        Some(artist) => format!("{artist} - {}", entry.title),
        None => entry.title.clone(),
    }
}

#[component]
fn Recent(view: Signal<View>) -> Element {
    // Moves on with each title logged.
    let heard = use_memo(move || view.read().history);
    let mut entries = use_signal(|| None::<Vec<HistoryEntry>>);
    use_resource(move || {
        heard();
        async move {
            match player().recently_heard().await {
                Ok(read) => entries.set(Some(read)),
                Err(e) => player().failed(e),
            }
        }
    });
    let entries = entries.read();
    let Some(entries) = &*entries else {
        return rsx! {};
    };
    rsx! {
        for entry in entries {
            p { key: "{entry.id}", class: "MiniPlayer-entry",
                title: full(entry),
                span { class: "MiniPlayer-entryTitle", "{entry.title}" }
                if let Some(artist) = &entry.artist {
                    span { class: "MiniPlayer-entryArtist", "{artist}" }
                }
            }
        }
        if entries.is_empty() {
            p { class: "MiniPlayer-empty", "Nothing heard yet." }
        }
    }
}

#[cfg(test)]
mod tests {
    use blitz_dom::DocumentConfig;
    use blitz_html::HtmlDocument;

    use super::*;

    #[test]
    fn the_window_moves_from_anywhere_but_its_controls() {
        let doc = HtmlDocument::from_html(
            "<div id=root><p id=text>x</p><button><i id=icon></i></button>
             <button disabled=true><i id=off></i></button>
             <div tabindex=0><div id=knob></div></div></div>",
            DocumentConfig::default(),
        );
        let on = |id: &str| in_control(&doc, doc.query_selector(id).unwrap());
        assert!(!on("#root") && !on("#text"));
        assert!(on("#icon") && on("#off") && on("#knob"));
        assert!(!in_control(&doc, None));
    }
}

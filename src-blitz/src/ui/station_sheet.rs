// SPDX-License-Identifier: MPL-2.0
//! The details of a station (`StationSheet`, `StationIdentity`): from a list, to know it before
//! playing it; from the player, also where its titles come from. Not there yet: an image to choose
//! as its logo.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use dioxus_native::prelude::keyboard_types::NamedKey;
use dioxus_native::prelude::*;
use soundfolk_core::catalog::{Health, Station};
use soundfolk_core::player::is_catalog_id;

use super::button::Button;
use super::keys;
use super::lists::browser;
use super::overlay::{Overlays, Sheet, Shown};
use super::recipe_section::RecipeSection;
use super::share::{Sender, sharing};
use super::station_text::{catalog_page, grouped, health, level, quality, short_address};
use crate::icons::{PLAY, SHARE, STAR, icon};
use crate::player::share::Note;
use crate::player::{Playable, View, player};

/// The gain moves while the station plays: read again after this.
const LEVEL_EVERY: Duration = Duration::from_secs(2);

#[component]
pub fn StationSheet(shown: Shown, over: Overlays, view: Signal<View>) -> Element {
    let on_air = use_memo(move || view.read().station.clone());
    let follows = shown == Shown::OnAir;
    // Opened from the player: the same details as from a list, once the catalog answers.
    let asked = use_memo(move || {
        let id = on_air.read().as_ref().map(|s| s.id.clone());
        id.filter(|id| follows && is_catalog_id(id))
    });
    let found = use_resource(move || async move { player().catalog_station(asked()?).await });
    let mut link_error = use_signal(|| None::<String>);
    let open = use_callback(move |url: String| {
        link_error.set(None);
        spawn(async move { link_error.set(player().open_link(url).await.err()) });
    });
    // Seen in the sheet: not shown again in the window.
    use_effect(move || over.see(view.read().recipe_notice.clone()));
    use_drop(|| player().dismiss_notice(None));

    let (catalog, note) = match shown {
        Shown::Listed(station, note) => (Some(*station), note),
        // Not the one of the station before.
        _ => {
            let found = found().flatten();
            let same = found.filter(|s| Some(&s.id) == asked().as_ref());
            (same, Note::default())
        }
    };
    let Some(station) = catalog
        .as_ref()
        .map(Playable::from)
        .or_else(|| on_air.read().clone())
    else {
        return rsx! {};
    };
    let playing = on_air.read().as_ref().is_some_and(|s| s.id == station.id);
    let lists = player().lists_of(&station);
    let v = view.read();
    rsx! {
        Sheet {
            title: v.shown(&station.id, &station.name),
            onclose: move |()| {
                over.close_sheet();
            },
            actions: rsx! {
                Actions { station: station.clone(), listed: catalog.is_some(), playing, view }
            },
            // The player, which shows it too, is under the sheet.
            for error in [v.error.clone(), link_error()].into_iter().flatten() {
                p { class: "StationSheet-alert sheetAlert", role: "alert", "{error}" }
            }
            if note != Note::default() {
                div { class: "StationSheet-section", Sender { note } }
            }
            dl { class: "StationSheet-details",
                // In a loop, as a key counts only there: what these two keep is for one station. Its
                // own name too: the catalog's comes after the player's, and may differ.
                for Playable { id, name: own, .. } in [station.clone()] {
                    Fragment { key: "{id} {own}",
                        Name { id: id.clone(), own, view }
                        if is_catalog_id(&id) {
                            Logo { id }
                        }
                    }
                }
                if let Some(s) = &catalog {
                    Line { name: "Country", text: s.country.clone().or_else(|| s.country_code.clone()) }
                    Line { name: "Language", text: s.language.clone() }
                    Line { name: "Quality", text: quality(s) }
                    if s.health != Health::Ok {
                        div {
                            dt { "Status" }
                            dd { class: "StationSheet-warning", {health(s)} }
                        }
                    }
                }
                if let Some(homepage) = station.homepage.clone() {
                    div {
                        dt { "Website" }
                        dd {
                            Button {
                                class: "StationSheet-link",
                                onpress: {
                                    let homepage = homepage.clone();
                                    move |()| open.call(homepage.clone())
                                },
                                {short_address(&homepage)}
                            }
                        }
                    }
                }
                div {
                    dt { "Stream" }
                    dd { class: "StationSheet-mono", "{station.url}" }
                }
                if playing {
                    Level {}
                }
            }
            if let Some(s) = catalog {
                Technical { station: s, open }
            }
            if !lists.is_empty() {
                section { class: "StationSheet-section", "aria-label": "In these lists",
                    h3 { class: "StationSheet-sectionTitle", "In these lists" }
                    div { class: "StationSheet-actions",
                        for list in lists {
                            Button {
                                key: "{list.id}",
                                class: "StationSheet-chip",
                                onpress: move |()| browser().open_list(list.id.clone()),
                                "{list.title}"
                            }
                        }
                    }
                }
            }
            for station in playing.then_some(station) {
                RecipeSection { key: "{station.id}", station, over, open, view }
            }
        }
    }
}

/// Plays it and keeps it, when the catalog has it, and shares it.
#[component]
fn Actions(station: Playable, listed: bool, playing: bool, view: Signal<View>) -> Element {
    let v = view.read();
    let favorite = v.is_favorite(&station.id);
    let name = v.shown(&station.id, &station.name);
    let track = v.now_playing.title.clone().filter(|_| playing);
    let to_share = station.clone();
    let star = if favorite {
        "Remove from favorites"
    } else {
        "Add to favorites"
    };
    let to_star = station.clone();
    rsx! {
        div { class: "StationSheet-headerActions",
            if listed && !playing {
                Button {
                    class: "StationSheet-primary",
                    onpress: move |()| player().play(station.clone()),
                    span { dangerous_inner_html: icon(PLAY, 14, false) }
                    "Play"
                }
            }
            if listed {
                Button {
                    class: "StationSheet-close",
                    label: star,
                    title: star,
                    pressed: favorite,
                    icon: icon(STAR, 16, favorite),
                    onpress: move |()| player().toggle_favorite(to_star.clone()),
                }
            }
            Button {
                class: "StationSheet-close",
                label: "Share {name}",
                title: "Share",
                disabled: sharing().busy(),
                icon: icon(SHARE, 16, false),
                onpress: move |()| sharing().station(&to_share, name.clone(), track.clone()),
            }
        }
    }
}

#[component]
fn Line(name: &'static str, text: Option<String>) -> Element {
    rsx! {
        if let Some(text) = text {
            div {
                dt { "{name}" }
                dd { "{text}" }
            }
        }
    }
}

/// The name it is shown under, saved on Enter or when the field is left. Its own name, or none,
/// gives it back its own.
#[component]
fn Name(id: String, own: String, view: Signal<View>) -> Element {
    let shown = use_memo({
        let (id, own) = (id.clone(), own.clone());
        move || view.read().shown(&id, &own)
    });
    let mut text = use_signal(|| shown.peek().clone());
    use_effect(move || text.set(shown()));
    let typed = use_hook(|| Rc::new(RefCell::new(None::<String>)));
    // Returns what the field shows then.
    let save = {
        let (id, own, typed) = (id.clone(), own.clone(), typed.clone());
        move || {
            let name = typed.take()?.trim().to_owned();
            let name = if name == own.trim() {
                String::new()
            } else {
                name
            };
            player().rename(id.clone(), name.clone());
            Some(if name.is_empty() { own.clone() } else { name })
        }
    };
    let mut leave = {
        let save = save.clone();
        move || {
            if let Some(name) = save() {
                text.set(name);
            }
        }
    };
    use_drop(move || {
        save();
    });
    let given = *shown.read() != own;
    rsx! {
        div {
            dt { "Name" }
            dd {
                input {
                    class: "StationSheet-input",
                    r#type: "text",
                    "aria-label": "Name",
                    value: "{text}",
                    oninput: {
                        let typed = typed.clone();
                        move |e: FormEvent| {
                            text.set(e.value());
                            typed.replace(Some(e.value()));
                        }
                    },
                    onkeydown: {
                        let mut leave = leave.clone();
                        move |e: KeyboardEvent| {
                            match e.key() {
                                Key::Named(NamedKey::Enter) => leave(),
                                // It closes the sheet: the name typed is dropped.
                                Key::Named(NamedKey::Escape) => drop(typed.take()),
                                _ => {}
                            }
                            keys::typing(e);
                        }
                    },
                    onblur: move |_| leave(),
                }
                p { class: "StationSheet-hint",
                    if given {
                        "Shown instead of its own name, {own}. "
                        Button {
                            class: "StationSheet-inline",
                            onpress: move |()| player().rename(id.clone(), String::new()),
                            "Use its own name"
                        }
                    } else {
                        "Change it to see this station under another name."
                    }
                }
            }
        }
    }
}

/// The image the user chose for it, if any.
#[component]
fn Logo(id: String) -> Element {
    let mut logo = use_resource({
        let id = id.clone();
        move || player().chosen_logo(id.clone())
    });
    let mut error = use_signal(|| None::<String>);
    let clear = move || {
        let id = id.clone();
        spawn(async move {
            error.set(player().clear_logo(id).await.err());
            logo.restart();
        });
    };
    rsx! {
        if let Some(Some(image)) = &*logo.read() {
            div {
                dt { "Logo" }
                dd {
                    div { class: "StationSheet-logoRow",
                        img { class: "StationSheet-logo", src: "{image}", alt: "" }
                    }
                    p { class: "StationSheet-hint",
                        "Shown instead of its own logo. "
                        Button {
                            class: "StationSheet-inline",
                            onpress: move |()| clear(),
                            "Use its own logo"
                        }
                    }
                    if let Some(error) = error() {
                        p { class: "StationSheet-warning", role: "alert", "{error}" }
                    }
                }
            }
        }
    }
}

/// What *Constant volume* does to the station playing.
#[component]
fn Level() -> Element {
    let mut gain = use_signal(|| None::<i32>);
    use_future(move || async move {
        let mut delay = Duration::ZERO;
        loop {
            let now = player().level(delay).await;
            if *gain.peek() != now {
                gain.set(now);
            }
            delay = LEVEL_EVERY;
        }
    });
    rsx! {
        Line { name: "Volume", text: gain().map(level) }
    }
}

/// What the catalog has of it besides, folded: Blitz does not fold a `<details>`.
#[component]
fn Technical(station: Station, open: Callback<String>) -> Element {
    let mut unfolded = use_signal(|| false);
    let tags = Some(station.tags.join(", ")).filter(|tags| !tags.is_empty());
    let votes = grouped(station.votes as usize);
    let checked = health(&station);
    let id = station.id;
    rsx! {
        div { class: "StationSheet-technical",
            Button {
                class: "summary",
                expanded: unfolded(),
                onpress: move |()| unfolded.toggle(),
                if unfolded() { "▾ Technical details" } else { "▸ Technical details" }
            }
            if unfolded() {
                dl { class: "StationSheet-details",
                    if let Some(tags) = tags {
                        div {
                            dt { "Tags" }
                            dd { class: "StationSheet-mono", "{tags}" }
                        }
                    }
                    Line { name: "Votes", text: votes }
                    Line { name: "Last check", text: checked }
                    div {
                        dt { "Catalog id" }
                        dd { class: "StationSheet-mono",
                            if is_catalog_id(&id) {
                                Button {
                                    class: "StationSheet-link",
                                    title: "Open on Radio-Browser",
                                    onpress: {
                                        let id = id.clone();
                                        move |()| open.call(catalog_page(&id))
                                    },
                                    "{id}"
                                }
                            } else {
                                "{id}"
                            }
                        }
                    }
                }
            }
        }
    }
}

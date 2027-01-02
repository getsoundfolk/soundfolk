// SPDX-License-Identifier: MPL-2.0
//! The settings (`SettingsPage`, `PrivacySettings`). New versions are not checked: this app is not
//! published.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus_native::prelude::keyboard_types::NamedKey;
use dioxus_native::prelude::*;
use soundfolk_core::covers::SourceId;

use super::button::Button;
use super::data::YourData;
use super::keys::{self, Group};
use super::reorder::moved;
use super::services::ServiceSettings;
use super::sources::{OrderedSources, Source};
use crate::icons::{BACK, icon};
use crate::player::prefs::{Prefs, Switch};
use crate::player::{Theme, View, player};

const THEMES: [(Theme, &str); 3] = [
    (Theme::System, "System"),
    (Theme::Light, "Light"),
    (Theme::Dark, "Dark"),
];

const ABOUT: [(&str, &str); 4] = [
    ("Version", soundfolk_core::VERSION),
    ("License", "MPL-2.0"),
    ("Station catalog", "Radio-Browser"),
    (
        "Now-playing recipes",
        "soundfolk-recipes contributors (ODbL)",
    ),
];

#[component]
pub fn Settings(
    view: Signal<View>,
    confirming: Signal<bool>,
    onclose: EventHandler<()>,
) -> Element {
    use_hook(|| player().refresh_prefs());
    let theme = view.read().theme;
    rsx! {
        section { class: "SettingsPage-root", "aria-label": "Settings",
            header { class: "SettingsPage-header",
                Button {
                    class: "SettingsPage-back",
                    label: "Back",
                    icon: icon(BACK, 16, false),
                    onpress: onclose,
                }
                h1 { class: "SettingsPage-heading", "Settings" }
            }
            if let Some(error) = &view.read().error {
                p { class: "StationBrowser-error", role: "alert", "{error}" }
            }
            div { class: "SettingsPage-body", "data-scrolls": "true",
                section { class: "SettingsPage-group",
                    h2 { class: "SettingsPage-groupTitle", "Appearance" }
                    div { class: "SettingsPage-option", "data-static": "true",
                        span { class: "SettingsPage-text",
                            span { class: "SettingsPage-name", "Theme" }
                            span { class: "SettingsPage-detail",
                                "System follows the light or dark setting of your desktop."
                            }
                        }
                        Group {
                            class: "SettingsPage-segmented",
                            role: "radiogroup",
                            label: "Theme",
                            current: theme as usize,
                            count: THEMES.len(),
                            onpick: move |next: usize| player().set_theme(THEMES[next].0),
                            for (id, label) in THEMES {
                                Button {
                                    key: "{label}",
                                    class: "SettingsPage-segment",
                                    role: "radio",
                                    checked: theme == id,
                                    onpress: move |()| player().set_theme(id),
                                    "{label}"
                                }
                            }
                        }
                    }
                }
                section { class: "SettingsPage-group",
                    h2 { class: "SettingsPage-groupTitle", "Startup" }
                    SettingSwitch {
                        view,
                        switch: Switch::Autostart,
                        name: "Launch at login",
                        detail: "Soundfolk starts in the notification area when you log in, without \
                                 opening its window or playing.",
                    }
                }
                section { class: "SettingsPage-group",
                    h2 { class: "SettingsPage-groupTitle", "Playback" }
                    SettingSwitch {
                        view,
                        switch: Switch::ConstantVolume,
                        name: "Constant volume",
                        detail: "Keeps the same level from one station to the next.",
                    }
                }
                section { class: "SettingsPage-group",
                    h2 { class: "SettingsPage-groupTitle", "Notifications" }
                    SettingSwitch {
                        view,
                        switch: Switch::Notifications,
                        name: "Track notifications",
                        detail: "Shows a notification when a new track starts and the Soundfolk \
                                 window is in the background.",
                    }
                }
                Privacy { view }
                CoverArt { view }
                ServiceSettings { view }
                YourData { view, confirming }
                section { class: "SettingsPage-group",
                    h2 { class: "SettingsPage-groupTitle", "About" }
                    dl { class: "SettingsPage-about",
                        for (name, value) in ABOUT {
                            div { key: "{name}",
                                dt { "{name}" }
                                dd { "{value}" }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Everything that sends something off this device.
#[component]
fn Privacy(view: Signal<View>) -> Element {
    let Prefs { recipes, .. } = view.read().prefs.clone();
    rsx! {
        section { class: "SettingsPage-group",
            h2 { class: "SettingsPage-groupTitle", "Privacy" }
            p { class: "SettingsPage-groupIntro",
                "Soundfolk sends nothing about you unless you allow it here. Your history, likes \
                 and stations stay on this device."
            }
            SettingSwitch {
                view,
                switch: Switch::ClickCounting,
                name: "Report my listens to Radio-Browser",
                detail: "Each station you start is counted (station + IP address) in the open \
                         Radio-Browser catalog, which helps small radios get discovered.",
            }
            SettingSwitch {
                view,
                switch: Switch::WebTitles,
                name: "Find the track on air on the station's website",
                detail: "When a stream doesn't announce its tracks, Soundfolk reads the station's \
                         web page or its streaming server's status, only while you listen to it. \
                         That site sees your IP address. The list of recipes that say where to look \
                         is downloaded from GitHub once a day. Applies from the next station you \
                         play.",
            }
            if view.read().prefs.is_on(Switch::WebTitles) {
                div { class: "SettingsPage-option", "data-static": "true",
                    span { class: "SettingsPage-text",
                        span { class: "SettingsPage-name", "My recipes" }
                        span { class: "SettingsPage-detail", {recipes.summary()} }
                        for problem in recipes.errors {
                            span { key: "{problem}", class: "SettingsPage-recipeError", "{problem}" }
                        }
                    }
                    span { class: "SettingsPage-folder",
                        Button {
                            class: "SettingsPage-link",
                            onpress: |()| player().open_recipes_folder(),
                            "Open folder"
                        }
                    }
                }
            }
            SettingSwitch {
                view,
                switch: Switch::Identify,
                name: "Identify my liked tracks on MusicBrainz",
                detail: "The artist and title of tracks you like (+ IP address) are looked up in \
                         the open MusicBrainz database to show artist, album, genre, decade and \
                         country stats.",
            }
            ShareName { view }
        }
    }
}

fn cover_source(id: SourceId, enabled: bool) -> Source {
    let (name, badge, detail) = match id {
        SourceId::Station => (
            "Station",
            "Nothing sent",
            "The cover the station's website or streaming server gives with the title. Few stations \
             do. Needs “Find the track on air on the station's website” above.",
        ),
        SourceId::Deezer => (
            "Deezer",
            "Sends artist & title",
            "The artist and title of each track on air (+ IP address) are looked up on Deezer's \
             public search, and its album's cover is loaded from Deezer. Fast; best on well-known \
             music. Once per track.",
        ),
        SourceId::Itunes => (
            "iTunes",
            "Sends artist & title",
            "The artist and title of each track on air (+ IP address) are looked up on Apple's \
             iTunes Search, and its album's artwork is loaded from Apple. Fast; best on well-known \
             music. Once per track.",
        ),
        SourceId::CoverArtArchive => (
            "Cover Art Archive",
            "Sends artist & title",
            "The artist and title of each track on air (+ IP address) are looked up on MusicBrainz, \
             then the front cover of its album is loaded from the Cover Art Archive (Internet \
             Archive). Covers more independent and older music, but often takes several seconds. \
             Once per track.",
        ),
    };
    Source {
        name,
        badge,
        detail,
        enabled,
    }
}

#[component]
fn CoverArt(view: Signal<View>) -> Element {
    let sources = use_memo(move || view.read().prefs.cover_sources.clone());
    let items: Vec<Source> = sources()
        .iter()
        .map(|source| cover_source(source.id, source.enabled))
        .collect();
    rsx! {
        section { class: "SettingsPage-group",
            h2 { class: "SettingsPage-groupTitle", "Cover art" }
            OrderedSources {
                title: "Cover art sources",
                intro: "Asked from top to bottom: the first cover found is shown in the player. A \
                        disabled source is never asked. Without a cover, the station's logo is \
                        shown. The desktop's media controls always show the station's logo.",
                items,
                default: view.read().prefs.default_sources(),
                onmove: move |(from, to)| {
                    player().set_cover_sources(moved(&sources.peek(), from, to));
                },
                ontoggle: move |at: usize| {
                    let mut sources = sources.peek().clone();
                    sources[at].enabled = !sources[at].enabled;
                    player().set_cover_sources(sources);
                },
                onreset: |()| player().reset_cover_sources(),
            }
        }
    }
}

/// One on/off setting: its name, what it does, and the switch. The whole row takes the click.
#[component]
fn SettingSwitch(
    view: Signal<View>,
    switch: Switch,
    name: &'static str,
    detail: &'static str,
) -> Element {
    let on = view.read().prefs.is_on(switch);
    rsx! {
        div {
            class: "SettingsPage-option",
            onclick: move |_| player().set_switch(switch, !on),
            span { class: "SettingsPage-text",
                span { class: "SettingsPage-name", "{name}" }
                span { class: "SettingsPage-detail", "{detail}" }
            }
            Button {
                class: "SettingsPage-toggle",
                role: "switch",
                label: name,
                checked: on,
                onpress: move |()| player().set_switch(switch, !on),
            }
        }
    }
}

/// The name put in share links, saved once it is typed: on Enter, or when the field is left.
#[component]
fn ShareName(view: Signal<View>) -> Element {
    let mut text = use_signal(|| view.peek().prefs.share_name.clone());
    let typed = use_hook(|| Rc::new(RefCell::new(None::<String>)));
    let save = {
        let typed = typed.clone();
        move || {
            if let Some(name) = typed.take() {
                player().set_share_name(name);
            }
        }
    };
    // The name as it was kept: cleaned, and cut.
    let kept = use_memo(move || view.read().prefs.share_name.clone());
    use_effect(move || text.set(kept()));
    use_drop(save.clone());
    rsx! {
        div { class: "SettingsPage-option", "data-static": "true",
            div { class: "SettingsPage-field shareName",
                span { class: "SettingsPage-name", "Your name in shared links" }
                div { class: "field",
                    input {
                        r#type: "text",
                        "aria-label": "Your name in shared links",
                        value: "{text}",
                        oninput: move |e| {
                            text.set(e.value());
                            typed.replace(Some(e.value()));
                        },
                        onkeydown: {
                            let save = save.clone();
                            move |e: KeyboardEvent| {
                                if e.key() == Key::Named(NamedKey::Enter) {
                                    save();
                                }
                                keys::typing(e);
                            }
                        },
                        onblur: move |_| save(),
                    }
                    if text.read().is_empty() {
                        span { class: "placeholder", "Empty: links don't say who sent them" }
                    }
                }
                span { class: "SettingsPage-detail",
                    "Every link you share then says it comes from you. Whoever opens it sees the \
                     name as you typed it."
                }
            }
        }
    }
}

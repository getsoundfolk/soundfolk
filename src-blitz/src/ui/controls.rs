// SPDX-License-Identifier: MPL-2.0
//! The player (`PlayerControls`), and the notice above it (`ClickNotice`).

use dioxus_native::prelude::*;
use soundfolk_core::audio::PlayerState;

use super::button::Button;
use super::overlay::{Shown, overlays};
use super::picture::Picture;
use super::share::sharing;
use super::slider::Volume;
use crate::icons::{HEART, INFO, NEXT, PAUSE, PLAY, PREVIOUS, SHARE, icon};
use crate::player::prefs::Switch;
use crate::player::{View, player};

/// The line under the station: an error, or what the player waits for. Nothing while it plays.
pub fn status(view: &View) -> Option<(&'static str, String)> {
    if let Some(error) = &view.error {
        return Some(("error", error.clone()));
    }
    match &view.state {
        PlayerState::Connecting => Some(("connecting", "Connecting…".into())),
        PlayerState::Reconnecting(message) => Some(("reconnecting", message.clone())),
        PlayerState::Error(message) => Some(("error", message.clone())),
        PlayerState::Idle | PlayerState::Playing | PlayerState::Paused => None,
    }
}

/// Shown at the first listen that would be reported, which is not.
#[component]
pub fn ClickNotice() -> Element {
    rsx! {
        aside { class: "ClickNotice-notice", "aria-label": "Information about listen counting",
            p { class: "ClickNotice-text",
                "This listen is reported to Radio-Browser (station + IP) to help radios get discovered."
            }
            div { class: "ClickNotice-actions",
                Button {
                    class: "ClickNotice-primary",
                    onpress: |()| player().hide_click_notice(),
                    "OK"
                }
                Button {
                    class: "ClickNotice-secondary",
                    onpress: |()| player().set_switch(Switch::ClickCounting, false),
                    "Turn off"
                }
            }
        }
    }
}

/// Previous or next favorite: it changes the station, not the track.
#[component]
pub fn Skip(class: &'static str, size: u32, forward: bool, view: Signal<View>) -> Element {
    let (label, shape) = if forward {
        ("Next favorite", NEXT)
    } else {
        ("Previous favorite", PREVIOUS)
    };
    rsx! {
        Button {
            class,
            label,
            title: label,
            disabled: view.read().favorites.is_empty(),
            icon: icon(shape, size, false),
            onpress: move |()| player().skip(forward),
        }
    }
}

#[component]
pub fn Play(class: &'static str, size: u32, view: Signal<View>) -> Element {
    let active = view.read().active();
    let (label, shape) = if active {
        ("Pause", PAUSE)
    } else {
        ("Play", PLAY)
    };
    rsx! {
        Button {
            class,
            label,
            title: label,
            active,
            disabled: view.read().station.is_none(),
            icon: icon(shape, size, false),
            onpress: |()| player().toggle(),
        }
    }
}

/// The like of the track on air, once the history has logged it.
#[component]
pub fn Like(class: &'static str, view: Signal<View>) -> Element {
    let v = view.read();
    let Some(track) = v.track_on_air() else {
        return rsx! {};
    };
    let (liked, key, entry) = (track.liked, track.track_key.clone(), track.id);
    rsx! {
        Button {
            class,
            label: if liked { "Unlike this track" } else { "Like this track" },
            title: if liked { "Unlike" } else { "Like" },
            pressed: liked,
            icon: icon(HEART, 16, liked),
            onpress: move |()| player().toggle_like(liked, key.clone(), Some(entry)),
        }
    }
}

#[component]
pub fn Controls(view: Signal<View>) -> Element {
    let v = view();
    let on_air = v.on_air();
    let logged = v.track_on_air().is_some();
    let lists = v.station.as_ref().map_or(0, |s| player().lists_of(s).len());
    let name = v.station_name().unwrap_or_else(|| "No station yet".into());
    rsx! {
        section { class: "PlayerControls-root", "aria-label": "Player",
            div { class: "PlayerControls-top",
                Picture { class: "PlayerControls-art", enough: 224, view }
                div { class: "PlayerControls-body",
                    div { class: "PlayerControls-info",
                        div { class: "PlayerControls-line",
                            p { class: "PlayerControls-station", title: "{name}", "{name}" }
                            if let Some(station) = v.station.clone() {
                                Button {
                                    class: "PlayerControls-gear",
                                    label: if v.now_playing.title.is_some() {
                                        format!("Share {name} with the track on air")
                                    } else {
                                        format!("Share {name}")
                                    },
                                    title: "Share",
                                    disabled: sharing().busy(),
                                    icon: icon(SHARE, 16, false),
                                    onpress: {
                                        let (name, track) = (name.clone(), v.now_playing.title.clone());
                                        move |()| {
                                            sharing().station(&station, name.clone(), track.clone());
                                        }
                                    },
                                }
                                Button {
                                    class: "PlayerControls-gear",
                                    label: "Station details",
                                    title: "Station details",
                                    icon: icon(INFO, 16, false),
                                    onpress: |()| overlays().open_station(Shown::OnAir),
                                }
                            }
                        }
                        if let Some((kind, text)) = status(&v) {
                            p { class: "PlayerControls-status", role: "status", "data-status": kind,
                                span { class: "PlayerControls-dot" }
                                "{text}"
                            }
                        }
                        if let Some(shown) = on_air {
                            div { class: "PlayerControls-line",
                                p { class: "PlayerControls-title", title: "{shown.title}", "{shown.title}" }
                                // Its place is kept while the title is being logged.
                                if logged {
                                    Like { class: "PlayerControls-like", view }
                                } else {
                                    span { class: "PlayerControls-slot" }
                                }
                            }
                            if let Some(artist) = shown.artist {
                                p { class: "PlayerControls-artist", title: "{artist}", "{artist}" }
                            }
                        }
                        if v.donation.is_some() || lists > 0 {
                            p { class: "PlayerControls-links",
                                if let Some(link) = &v.donation {
                                    Button {
                                        class: "PlayerControls-donate",
                                        title: "Donate to {name} ({link.domain})",
                                        onpress: |()| player().donate(),
                                        "Donate"
                                    }
                                }
                                if lists > 0 {
                                    Button {
                                        class: "PlayerControls-inLists",
                                        onpress: |()| overlays().open_station(Shown::OnAir),
                                        if lists == 1 { "In 1 list" } else { "In {lists} lists" }
                                    }
                                }
                            }
                        }
                        if let Some(next) = v.up_next() {
                            p { class: "PlayerControls-next", title: "{next}", "{next}" }
                        }
                    }
                    div { class: "PlayerControls-row",
                        div { class: "PlayerControls-transport",
                            Skip { class: "PlayerControls-skip", size: 18, forward: false, view }
                            Play { class: "PlayerControls-button", size: 22, view }
                            Skip { class: "PlayerControls-skip", size: 18, forward: true, view }
                        }
                        Volume { volume: v.volume, muted: v.muted }
                    }
                }
            }
            for s in &v.skipped {
                p { key: "{s.station_id}", class: "PlayerControls-skipped",
                    "Skipped {s.name}: {s.reason}"
                }
            }
            if v.gone_favorite().is_some() {
                p { class: "PlayerControls-ask",
                    "Remove it from your favorites?"
                    for (label, remove) in [("Yes", true), ("No", false)] {
                        Button {
                            key: "{label}",
                            class: "PlayerControls-answer",
                            onpress: move |()| player().answer_gone_favorite(remove),
                            "{label}"
                        }
                    }
                }
            }
        }
    }
}

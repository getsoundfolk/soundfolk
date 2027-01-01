// SPDX-License-Identifier: MPL-2.0
//! The player (`PlayerControls`), and the notice above it (`ClickNotice`).

use dioxus_native::prelude::*;
use soundfolk_core::audio::PlayerState;

use super::button::Button;
use super::slider::Volume;
use crate::icons::{HEART, NEXT, PAUSE, PLAY, PREVIOUS, icon, waves};
use crate::player::{View, player};

/// The line under the station: an error, or what the player waits for. Nothing while it plays.
fn status(view: &View) -> Option<(&'static str, String)> {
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
                    onpress: |()| player().set_click_counting(false),
                    "Turn off"
                }
            }
        }
    }
}

#[component]
pub fn Controls(view: Signal<View>) -> Element {
    let v = view();
    let station = v.station.as_ref().map(|s| s.name.clone());
    let on_air = v
        .now_playing
        .title
        .as_deref()
        .map(|raw| v.now_playing.parsed(raw, station.as_deref()));
    let track = v
        .track_on_air()
        .map(|t| (t.liked, t.track_key.clone(), t.id));
    let active = v.active();
    let alone = v.favorites.is_empty();
    let name = station.unwrap_or_else(|| "No station yet".into());
    rsx! {
        section { class: "PlayerControls-root", "aria-label": "Player",
            div { class: "PlayerControls-top",
                div { class: "PlayerControls-art art", dangerous_inner_html: waves() }
                div { class: "PlayerControls-body",
                    div { class: "PlayerControls-info",
                        div { class: "PlayerControls-line",
                            p { class: "PlayerControls-station", "{name}" }
                        }
                        if let Some((kind, text)) = status(&v) {
                            p { class: "PlayerControls-status", role: "status", "data-status": kind,
                                span { class: "PlayerControls-dot" }
                                "{text}"
                            }
                        }
                        if let Some(shown) = on_air {
                            div { class: "PlayerControls-line",
                                p { class: "PlayerControls-title", "{shown.title}" }
                                // Its place is kept while the title is being logged.
                                if let Some((liked, key, entry)) = track {
                                    Button {
                                        class: "PlayerControls-like",
                                        label: if liked { "Unlike this track" } else { "Like this track" },
                                        pressed: liked,
                                        icon: icon(HEART, 16, liked),
                                        onpress: move |()| {
                                            player().toggle_like(liked, key.clone(), Some(entry));
                                        },
                                    }
                                } else {
                                    span { class: "PlayerControls-slot" }
                                }
                            }
                            if let Some(artist) = shown.artist {
                                p { class: "PlayerControls-artist", "{artist}" }
                            }
                        }
                    }
                    div { class: "PlayerControls-row",
                        div { class: "PlayerControls-transport",
                            Button {
                                class: "PlayerControls-skip",
                                label: "Previous favorite",
                                disabled: alone,
                                icon: icon(PREVIOUS, 18, false),
                                onpress: |()| player().skip(false),
                            }
                            Button {
                                class: "PlayerControls-button",
                                label: if active { "Pause" } else { "Play" },
                                active,
                                disabled: v.station.is_none(),
                                icon: icon(if active { PAUSE } else { PLAY }, 22, false),
                                onpress: |()| player().toggle(),
                            }
                            Button {
                                class: "PlayerControls-skip",
                                label: "Next favorite",
                                disabled: alone,
                                icon: icon(NEXT, 18, false),
                                onpress: |()| player().skip(true),
                            }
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
        }
    }
}

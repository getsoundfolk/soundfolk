// SPDX-License-Identifier: MPL-2.0
//! Settings › Your data: export or clear the listening history (`DataSettings`).

use dioxus_native::prelude::*;
use soundfolk_core::export::Format;

use super::button::Button;
use super::history::Kind;
use crate::player::prefs::{Heard, tracks};
use crate::player::{View, player};

#[component]
pub fn YourData(view: Signal<View>, confirming: Signal<bool>) -> Element {
    let mut busy = use_signal(|| false);
    let mut said = use_signal(|| None::<String>);
    // Left open by a page closed meanwhile.
    use_hook(|| confirming.set(false));
    let Heard { count, since } = view.read().prefs.heard.clone();
    let none = count == 0;
    let heard = match since {
        _ if none => "The history is empty.".to_owned(),
        Some(since) => format!("{} since {since}. Liked tracks are kept.", tracks(count)),
        None => format!("{}. Liked tracks are kept.", tracks(count)),
    };
    let export = move |format: Format| async move {
        busy.set(true);
        let outcome = player().export(Kind::All, format, String::new()).await;
        said.set(Some(outcome.unwrap_or_else(|e| e)));
        busy.set(false);
    };
    let clear = move || async move {
        busy.set(true);
        let outcome = player().clear_history().await;
        if outcome.is_ok() {
            confirming.set(false);
        }
        said.set(Some(outcome.unwrap_or_else(|e| e)));
        busy.set(false);
    };
    rsx! {
        section { class: "SettingsPage-group",
            h2 { class: "SettingsPage-groupTitle", "Your data" }
            p { class: "SettingsPage-groupIntro",
                "Your listening history is kept on this device only. It feeds the History tab."
            }
            div { class: "SettingsPage-dataRow",
                span { class: "SettingsPage-text",
                    span { class: "SettingsPage-name", "Export my history" }
                    span { class: "SettingsPage-detail",
                        "Every track heard, with its station and time, as a file in your Downloads \
                         folder. Liked tracks alone can be exported from History › Liked."
                    }
                }
                span { class: "SettingsPage-dataActions",
                    for (format, label) in [(Format::Csv, "CSV"), (Format::Json, "JSON")] {
                        Button {
                            key: "{label}",
                            class: "SettingsPage-link",
                            disabled: busy() || none,
                            onpress: move |()| {
                                said.set(None);
                                spawn(export(format));
                            },
                            "{label}"
                        }
                    }
                }
            }
            div { class: "SettingsPage-dataRow", "data-danger": "{confirming}",
                span { class: "SettingsPage-text",
                    span { class: "SettingsPage-name", "Clear my history" }
                    span { class: "SettingsPage-detail", "{heard}" }
                    if confirming() && !none {
                        span { class: "SettingsPage-warning", role: "alert",
                            "This deletes for good: {tracks(count)}, the listening time of every \
                             station, and the volume Constant volume learned for each station. \
                             Liked tracks are kept. This cannot be undone: export first if you may \
                             want the tracks back."
                        }
                        span { class: "SettingsPage-formActions",
                            // The safe answer has the focus: Enter does not delete.
                            Button {
                                class: "SettingsPage-link",
                                autofocus: true,
                                onpress: move |()| confirming.set(false),
                                "Cancel"
                            }
                            Button {
                                class: "SettingsPage-danger",
                                disabled: busy(),
                                onpress: move |()| {
                                    spawn(clear());
                                },
                                "Delete {tracks(count)}"
                            }
                        }
                    }
                }
                if !confirming() {
                    span { class: "SettingsPage-dataActions",
                        Button {
                            class: "SettingsPage-link",
                            disabled: busy() || none,
                            onpress: move |()| {
                                said.set(None);
                                confirming.set(true);
                            },
                            "Clear…"
                        }
                    }
                }
            }
            if let Some(said) = said() {
                p { class: "SettingsPage-hint", role: "status", "{said}" }
            }
        }
    }
}

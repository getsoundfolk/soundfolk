// SPDX-License-Identifier: MPL-2.0
//! The settings this app has: the theme, and the listens reported to the catalog (`SettingsPage`).

use dioxus_native::prelude::*;

use super::button::Button;
use crate::icons::{BACK, icon};
use crate::player::{Theme, View, player};

const THEMES: [(Theme, &str); 3] = [
    (Theme::System, "System"),
    (Theme::Light, "Light"),
    (Theme::Dark, "Dark"),
];

#[component]
pub fn Settings(view: Signal<View>, onclose: EventHandler<()>) -> Element {
    let (theme, counting) = {
        let view = view.read();
        (view.theme, view.click_counting)
    };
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
            div { class: "SettingsPage-body",
                section { class: "SettingsPage-group",
                    h2 { class: "SettingsPage-groupTitle", "Appearance" }
                    div { class: "SettingsPage-option", "data-static": "true",
                        span { class: "SettingsPage-text",
                            span { class: "SettingsPage-name", "Theme" }
                            span { class: "SettingsPage-detail",
                                "System follows the light or dark setting of your desktop."
                            }
                        }
                        div {
                            class: "SettingsPage-segmented",
                            role: "radiogroup",
                            "aria-label": "Theme",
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
                    h2 { class: "SettingsPage-groupTitle", "Privacy" }
                    div { class: "SettingsPage-option", "data-static": "true",
                        span { class: "SettingsPage-text",
                            span { class: "SettingsPage-name", "Report my listens to Radio-Browser" }
                            span { class: "SettingsPage-detail",
                                "Each station you start is counted (station + IP address) in the \
                                 open Radio-Browser catalog, which helps small radios get discovered."
                            }
                        }
                        Button {
                            class: "SettingsPage-toggle",
                            role: "switch",
                            label: "Report my listens to Radio-Browser",
                            checked: counting,
                            onpress: move |()| player().set_click_counting(!counting),
                        }
                    }
                }
            }
        }
    }
}

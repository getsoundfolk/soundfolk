// SPDX-License-Identifier: MPL-2.0
//! *Find this track on* (`ServiceSettings`): the sites in a track's menu, the user's own included.

use dioxus_native::prelude::keyboard_types::NamedKey;
use dioxus_native::prelude::*;
use soundfolk_core::track_services::{CustomService, MAX_CUSTOM};

use super::button::Button;
use super::keys;
use crate::icons::{CLOSE, PLUS, icon};
use crate::player::services::{CATALOG, GROUPS, address, problem};
use crate::player::{View, player};

#[component]
pub fn ServiceSettings(view: Signal<View>) -> Element {
    let mut adding = use_signal(|| false);
    let services = use_memo(move || view.read().prefs.services.clone());
    let services = services.read();
    let shown = services.enabled().count();
    rsx! {
        section { class: "SettingsPage-group",
            h2 { class: "SettingsPage-groupTitle", "Find this track on" }
            p { class: "SettingsPage-groupIntro",
                "Choose the sites listed in the menu of a track in your history. They open a search \
                 in your browser: no account, nothing sent until you click."
            }
            for (group, name, detail) in GROUPS {
                Sites { key: "{name}", name, detail,
                    div { class: "SettingsPage-chips",
                        for site in CATALOG.iter().filter(|site| site.group == group) {
                            Chip {
                                key: "{site.id}",
                                id: site.id,
                                name: site.name,
                                on: services.is_on(site.id),
                            }
                        }
                    }
                }
            }
            Sites {
                name: "Your sites",
                detail: "Any site with a search page, such as your Invidious or PeerTube instance",
                if !services.custom.is_empty() {
                    div { class: "SettingsPage-chips",
                        for CustomService { id, name, template } in services.custom.clone() {
                            span { key: "{id}", class: "SettingsPage-customChip",
                                Chip { id: id.clone(), name: name.clone(), on: services.is_on(&id) }
                                Button {
                                    class: "SettingsPage-remove",
                                    label: "Remove {name}",
                                    title: template,
                                    icon: icon(CLOSE, 14, false),
                                    onpress: move |()| player().remove_service(id.clone()),
                                }
                            }
                        }
                    }
                }
                if adding() {
                    AddSite { onclose: move |()| adding.set(false) }
                } else if services.custom.len() < MAX_CUSTOM {
                    Button {
                        class: "SettingsPage-addSite iconed",
                        onpress: move |()| adding.set(true),
                        span { dangerous_inner_html: icon(PLUS, 14, false) }
                        "Add a site"
                    }
                } else {
                    p { class: "SettingsPage-hint", "You can add up to {MAX_CUSTOM} sites." }
                }
            }
            div { class: "SettingsPage-servicesFooter",
                span {
                    if shown == 0 { "The menu shows no site." } else { "{shown} shown in the menu." }
                }
                if !services.is_default() {
                    Button {
                        class: "SettingsPage-link",
                        onpress: |()| player().reset_services(),
                        "Restore the default list"
                    }
                }
            }
        }
    }
}

#[component]
fn Sites(name: &'static str, detail: &'static str, children: Element) -> Element {
    rsx! {
        div { class: "SettingsPage-services", role: "group", "aria-label": name,
            span { class: "SettingsPage-text",
                span { class: "SettingsPage-name", "{name}" }
                span { class: "SettingsPage-detail", "{detail}" }
            }
            {children}
        }
    }
}

/// In the menu or not. A button: Blitz gives a checkbox no keyboard.
#[component]
fn Chip(#[props(into)] id: String, #[props(into)] name: String, on: bool) -> Element {
    rsx! {
        Button {
            class: "SettingsPage-chip",
            role: "checkbox",
            checked: on,
            onpress: move |()| player().toggle_service(&id),
            "{name}"
        }
    }
}

#[component]
fn AddSite(onclose: EventHandler<()>) -> Element {
    let name = use_signal(String::new);
    let template = use_signal(String::new);
    // What is wrong is said once an add is tried, then follows what is typed.
    let mut tried = use_signal(|| false);
    let mut saving = use_signal(|| false);
    let mut error = use_signal(|| None::<String>);
    let wrong = problem(&name.read(), &template.read());
    let submit = use_callback(move |()| {
        tried.set(true);
        error.set(None);
        if saving() || problem(&name.peek(), &template.peek()).is_some() {
            return;
        }
        saving.set(true);
        spawn(async move {
            match player().add_service(name(), template()).await {
                Ok(()) => onclose.call(()),
                Err(e) => {
                    error.set(Some(e));
                    saving.set(false);
                }
            }
        });
    });
    let fields = [
        ("Name", "Invidious", name),
        (
            "Search address",
            "https://yewtu.be/search?q={query}",
            template,
        ),
    ];
    rsx! {
        div { class: "SettingsPage-siteForm",
            for (at, (label, example, mut text)) in fields.into_iter().enumerate() {
                div { key: "{label}", class: "SettingsPage-field siteField",
                    span { "{label}" }
                    div { class: "field",
                        input {
                            r#type: "text",
                            "aria-label": label,
                            value: "{text}",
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
                            span { class: "placeholder", "{example}" }
                        }
                    }
                }
            }
            p { class: "SettingsPage-hint",
                "Search for any word on the site, copy the address of the results page, and replace \
                 your word with {{query}}. Only https:// addresses."
            }
            match (tried(), wrong.map(String::from).or(error())) {
                (true, Some(wrong)) => rsx! {
                    p { class: "SettingsPage-formError", role: "alert", "{wrong}" }
                },
                _ if wrong.is_none() => rsx! {
                    p { class: "SettingsPage-hint",
                        "Opens "
                        {address(template.read().trim(), "Artist - Title")}
                    }
                },
                _ => rsx! {},
            }
            div { class: "SettingsPage-formActions",
                Button { class: "SettingsPage-link", onpress: onclose, "Cancel" }
                Button {
                    class: "SettingsPage-primary",
                    disabled: saving(),
                    onpress: submit,
                    "Add"
                }
            }
        }
    }
}

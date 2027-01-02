// SPDX-License-Identifier: MPL-2.0
//! Where the track on air comes from, and the recipe tools to fix it when it is wrong or missing
//! (`RecipeSection`); and what became of a recipe just saved (`RecipeNotice`).

use std::sync::Arc;

use dioxus_native::prelude::*;
use soundfolk_core::now_playing::SourceState;
use soundfolk_core::recipes::Origin;

use super::button::Button;
use super::overlay::Overlays;
use super::station_text::{describe, file_name, request_link};
use crate::icons::{CLOSE, icon};
use crate::player::stations::Reading;
use crate::player::{Playable, View, player};

/// A recipe ready to propose on GitHub.
#[derive(Debug, Clone, PartialEq)]
struct Shared {
    folder: String,
    /// What the recipe reads was too long for the link.
    in_clipboard: bool,
}

/// `station` is the one playing.
#[component]
pub fn RecipeSection(
    station: Playable,
    over: Overlays,
    open: Callback<String>,
    view: Signal<View>,
) -> Element {
    let mut test = use_signal(|| None::<Reading>);
    let mut opened = use_signal(|| None::<String>);
    let mut shared = use_signal(|| None::<Shared>);
    let mut error = use_signal(|| None::<String>);
    let mut busy = use_signal(|| false);
    let notice = use_memo(move || view.read().recipe_notice.clone());
    // Saved again, with the same words: another notice.
    let saved = use_memo(move || {
        let v = view.read();
        v.recipe_notice.as_ref().map(|n| Arc::as_ptr(n) as usize)
    });
    // A recipe was saved: what was read before no longer applies.
    use_effect(move || {
        saved();
        test.set(None);
    });
    let edit = use_callback(move |station: Playable| {
        error.set(None);
        spawn(async move {
            match player().edit_recipe(station).await {
                Ok(file) => opened.set(Some(file)),
                Err(e) => error.set(Some(e)),
            }
        });
    });
    let run_test = use_callback(move |station: Playable| {
        error.set(None);
        busy.set(true);
        spawn(async move {
            match player().test_recipe(station).await {
                Ok(read) => test.set(Some(read)),
                Err(e) => error.set(Some(e)),
            }
            busy.set(false);
        });
    });
    let share = use_callback(move |station: Playable| {
        error.set(None);
        shared.set(None);
        busy.set(true);
        spawn(async move {
            let prepared = player().share_recipe(station).await;
            busy.set(false);
            let prepared = match prepared {
                Ok(prepared) => prepared,
                Err(e) => return error.set(Some(e)),
            };
            let outcome = Shared {
                folder: prepared.folder.display().to_string(),
                in_clipboard: prepared.fixture_to_paste.is_some(),
            };
            let form = prepared.link;
            let go = move |copied: bool| {
                if copied {
                    shared.set(Some(outcome));
                    open.call(form);
                } else {
                    error.set(Some("The excerpt could not be copied.".into()));
                }
            };
            match prepared.fixture_to_paste {
                Some(excerpt) => over.copy(excerpt, go),
                None => go(true),
            }
        });
    });

    let status = view.read().titles.clone();
    let recipe = status.recipe.as_ref();
    let mine = recipe.is_some() || status.local_error.is_some();
    let complete = status.state == SourceState::Stream && status.adapter.is_some();
    let actions: [(&str, bool, Callback<Playable>); 3] = [
        // Nothing to add where the stream announces its titles and the server completes them.
        (
            if mine {
                "Edit locally"
            } else {
                "Create a recipe"
            },
            mine || !complete,
            edit,
        ),
        ("Test", recipe.is_some(), run_test),
        (
            "Share this recipe",
            recipe.is_some_and(|r| r.origin == Origin::Local),
            share,
        ),
    ];
    let request = request_link(&station);
    rsx! {
        section { class: "StationSheet-section", "aria-label": "Track on air",
            h3 { class: "StationSheet-sectionTitle", "Track on air" }
            p { class: "StationSheet-text", {describe(Some(&status))} }
            if let Some(error) = &status.error {
                p { class: "StationSheet-warning", "{error}" }
            }
            if let Some(local) = &status.local_error {
                p { class: "StationSheet-warning",
                    "Your recipe {file_name(&local.path)} isn't used: {local.error}"
                }
            }
            div { class: "StationSheet-actions",
                for (label, _, run) in actions.into_iter().filter(|(_, offered, _)| *offered) {
                    Button {
                        key: "{label}",
                        class: "StationSheet-button",
                        disabled: busy(),
                        onpress: {
                            let station = station.clone();
                            move |()| run.call(station.clone())
                        },
                        "{label}"
                    }
                }
                if status.state == SourceState::None && recipe.is_none() {
                    Button {
                        class: "StationSheet-button",
                        onpress: move |()| open.call(request.clone()),
                        "Ask for a recipe"
                    }
                }
            }
            if let Some(Shared { folder, in_clipboard }) = shared() {
                p { class: "StationSheet-hint", role: "status",
                    "GitHub is open with your recipe and an excerpt of the page filled in. Submit \
                     the form: a bot checks the recipe and proposes it for every listener. "
                    if in_clipboard {
                        strong {
                            "The excerpt is too long for the link: it is in your clipboard, paste \
                             it into the Fixture field. "
                        }
                    }
                    "A copy is in {folder}."
                }
            }
            if let Some(file) = opened() {
                p { class: "StationSheet-hint",
                    "{file} is open in your editor. Save it and come back here: Soundfolk reloads \
                     it and reads the page again."
                }
            }
            if let Some(error) = error() {
                p { class: "StationSheet-warning", role: "alert", "{error}" }
            }
            if let Some(notice) = notice() {
                p {
                    class: if notice.ok { "StationSheet-saved" } else { "StationSheet-warning" },
                    role: "status",
                    "Saved {notice.file}: {notice.message}"
                }
            }
            if let Some(Reading { lines, error }) = test() {
                div { class: "StationSheet-result", role: "status",
                    for (label, text) in lines {
                        p { key: "{label}",
                            span { class: "StationSheet-label", "{label}" }
                            " {text}"
                        }
                    }
                    if let Some(error) = error {
                        p { class: "StationSheet-warning", "{error}" }
                    }
                }
            }
        }
    }
}

/// Over the window, unless the sheet is open, which shows it itself.
#[component]
pub fn RecipeNotice(over: Overlays, view: Signal<View>) -> Element {
    let notice = view.read().recipe_notice.clone();
    let Some(notice) = notice.filter(|notice| !over.has_seen(notice)) else {
        return rsx! {};
    };
    rsx! {
        aside {
            class: "RecipeNotice-notice",
            "data-ok": "{notice.ok}",
            role: "status",
            "aria-label": "Recipe saved",
            p { class: "RecipeNotice-text",
                span { class: "RecipeNotice-file", "{notice.file}" }
                "{notice.message}"
            }
            Button {
                class: "RecipeNotice-close",
                label: "Dismiss",
                icon: icon(CLOSE, 16, false),
                onpress: |()| player().dismiss_notice(None),
            }
        }
    }
}

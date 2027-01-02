// SPDX-License-Identifier: MPL-2.0
//! Sources asked in order (`OrderedSources`): a handle to move each ([`super::reorder`]), and a
//! switch.

use dioxus_native::prelude::*;

use super::button::Button;
use super::reorder::{Handle, OrderedList, use_reorder};
use crate::icons::{RESET, icon};

#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    pub name: &'static str,
    /// What it sends.
    pub badge: &'static str,
    pub detail: &'static str,
    pub enabled: bool,
}

#[component]
pub fn OrderedSources(
    title: &'static str,
    intro: &'static str,
    items: Vec<Source>,
    /// The order and the switches are those of a fresh install: nothing to restore.
    default: bool,
    /// From a row to another.
    onmove: EventHandler<(usize, usize)>,
    ontoggle: EventHandler<usize>,
    onreset: EventHandler<()>,
) -> Element {
    let rows = items.iter().map(|i| (i.name.into(), i.name.into()));
    let order = use_reorder(rows.collect(), move |to| onmove.call(to));
    rsx! {
        div { class: "OrderedSources-box",
            div { class: "OrderedSources-head",
                span { class: "OrderedSources-text",
                    span { class: "OrderedSources-title", "{title}" }
                    span { class: "OrderedSources-detail", "{intro}" }
                }
                if !default {
                    Button { class: "OrderedSources-reset reset", onpress: onreset,
                        span { dangerous_inner_html: icon(RESET, 14, false) }
                        "Restore defaults"
                    }
                }
            }
            OrderedList { order, class: "OrderedSources-list",
                for (at, (index, item)) in order.shown(&items).into_iter().enumerate() {
                    li {
                        key: "{item.name}",
                        class: "OrderedSources-row",
                        "data-dragged": "{order.is_dragged(index)}",
                        Handle { order, class: "OrderedSources-handle", name: item.name, index }
                        span { class: "OrderedSources-rank", "aria-hidden": "true", "{at + 1}" }
                        div {
                            class: "OrderedSources-option",
                            onclick: move |_| ontoggle.call(index),
                            span { class: "OrderedSources-text",
                                span { class: "OrderedSources-name",
                                    "{item.name}"
                                    span { class: "OrderedSources-badge", "{item.badge}" }
                                }
                                span { class: "OrderedSources-detail", "{item.detail}" }
                            }
                            Button {
                                class: "SettingsPage-toggle",
                                role: "switch",
                                label: item.name,
                                checked: item.enabled,
                                onpress: move |()| ontoggle.call(index),
                            }
                        }
                    }
                }
            }
        }
    }
}

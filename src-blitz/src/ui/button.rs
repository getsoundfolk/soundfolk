// SPDX-License-Identifier: MPL-2.0
//! A button that Enter and Space press too: Blitz only knows the mouse.

use dioxus_native::prelude::keyboard_types::NamedKey;
use dioxus_native::prelude::*;

use super::keys;

fn presses(key: &Key) -> bool {
    match key {
        Key::Named(NamedKey::Enter) => true,
        Key::Character(text) => text == " ",
        _ => false,
    }
}

/// Shows its `icon` (SVG), or its children. `label` names it when it has no text.
#[component]
pub fn Button(
    class: &'static str,
    #[props(into)] label: Option<String>,
    /// A tip, shown when the pointer stays on it.
    #[props(into)]
    title: Option<String>,
    role: Option<&'static str>,
    icon: Option<String>,
    /// On or off: a favorite, a like, the mute.
    pressed: Option<bool>,
    /// A radio button or a switch.
    checked: Option<bool>,
    /// A tab.
    selected: Option<bool>,
    /// The one of a list that is playing.
    current: Option<bool>,
    /// What the style sheets call `data-active`.
    active: Option<bool>,
    /// What it opens, when that is not under it.
    popup: Option<&'static str>,
    /// Whether what it opens is open.
    expanded: Option<bool>,
    #[props(default)] disabled: bool,
    /// Takes the focus when it appears.
    #[props(default)]
    autofocus: bool,
    onpress: EventHandler<()>,
    children: Element,
) -> Element {
    // Of a group, Tab reaches the chosen one only (`keys::Group`).
    let chosen = match role {
        Some("tab") => selected,
        Some("radio") => checked,
        _ => None,
    };
    let tabindex = chosen.map(|chosen| if chosen { "0" } else { "-1" });
    let said = |state: Option<bool>| state.map(|on| on.to_string());
    let press = move || {
        if !disabled {
            onpress.call(());
        }
    };
    rsx! {
        button {
            class,
            role,
            disabled,
            tabindex,
            onmounted: move |e| {
                if autofocus {
                    keys::focus(e.data());
                }
            },
            title,
            "aria-label": label,
            "aria-pressed": said(pressed),
            "aria-checked": said(checked),
            "aria-selected": said(selected),
            "aria-current": said(current),
            "aria-haspopup": popup,
            "aria-expanded": said(expanded),
            "data-on": said(pressed),
            "data-active": said(active),
            onclick: move |e| {
                // Not a click on what is around it: the row of a switch.
                e.stop_propagation();
                press();
            },
            onkeydown: move |e| {
                if presses(&e.key()) {
                    e.prevent_default();
                    press();
                }
            },
            dangerous_inner_html: icon,
            {children}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enter_and_space_press() {
        assert!(presses(&Key::Named(NamedKey::Enter)));
        assert!(presses(&Key::Character(" ".into())));
        assert!(!presses(&Key::Character("a".into())));
        assert!(!presses(&Key::Named(NamedKey::Tab)));
    }
}

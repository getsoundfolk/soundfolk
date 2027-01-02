// SPDX-License-Identifier: MPL-2.0
//! The keyboard of the window, as in `shortcuts.ts` and `a11y.ts`.

use std::cell::Cell;
use std::rc::Rc;

use blitz_dom::{BaseDocument, Node, NodeId, ScrollBehavior};
use dioxus_native::NodeHandle;
use dioxus_native::prelude::keyboard_types::NamedKey;
use dioxus_native::prelude::*;

/// What a key does wherever the focus is, unless the control that has it takes the key.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shortcut {
    /// Space plays or pauses.
    Toggle,
    Mute,
    /// Ctrl+F or Ctrl+K go to the search.
    Search,
    /// Escape closes what is open, or leaves the settings.
    Close,
}

pub fn shortcut(key: &Key, modifiers: Modifiers) -> Option<Shortcut> {
    let typed = |text: &str| matches!(key, Key::Character(c) if c.eq_ignore_ascii_case(text));
    if modifiers.intersects(Modifiers::CONTROL | Modifiers::META) {
        let alone = !modifiers.intersects(Modifiers::ALT | Modifiers::SHIFT);
        return (alone && (typed("f") || typed("k"))).then_some(Shortcut::Search);
    }
    match key {
        _ if modifiers.contains(Modifiers::ALT) => None,
        Key::Named(NamedKey::Escape) => Some(Shortcut::Close),
        _ if typed(" ") => Some(Shortcut::Toggle),
        _ if typed("m") => Some(Shortcut::Mute),
        _ => None,
    }
}

thread_local! {
    /// Whether the page got the last key. Window and page share the main thread.
    static SEEN: Cell<bool> = const { Cell::new(false) };
}

/// Runs `deliver`, which gives a key to the page. Returns whether it got there: Blitz gives the
/// page no key while nothing has the focus.
pub fn reaches_page(deliver: impl FnOnce()) -> bool {
    SEEN.set(false);
    deliver();
    SEEN.get()
}

/// The shortcut of a key no control took, for the page's root.
pub fn pressed(e: &KeyboardEvent) -> Option<Shortcut> {
    SEEN.set(true);
    if !e.default_action_enabled() || e.is_composing() {
        return None;
    }
    shortcut(&e.key(), e.modifiers())
}

/// For a text field: what is typed there is no command.
pub fn typing(e: KeyboardEvent) {
    if let Some(Shortcut::Toggle | Shortcut::Mute) = shortcut(&e.key(), e.modifiers()) {
        SEEN.set(true);
        e.stop_propagation();
    }
}

/// The arrows a group answers.
#[derive(Clone, Copy, PartialEq)]
enum Axis {
    Row,
    Column,
    Both,
}

/// The item a key moves to in a group, round and round.
fn target(key: &Key, current: usize, count: usize, axis: Axis) -> Option<usize> {
    let Key::Named(key) = key else { return None };
    match key {
        NamedKey::ArrowUp | NamedKey::ArrowDown if axis == Axis::Row => None,
        NamedKey::ArrowLeft | NamedKey::ArrowRight if axis == Axis::Column => None,
        NamedKey::ArrowLeft | NamedKey::ArrowUp => Some((current + count - 1) % count),
        NamedKey::ArrowRight | NamedKey::ArrowDown => Some((current + 1) % count),
        NamedKey::Home => Some(0),
        NamedKey::End => Some(count - 1),
        _ => None,
    }
}

/// Runs `job` on the page and the node of `element`, once the event being handled is over, even if
/// what asked for it is gone by then.
pub fn on_node(
    element: Option<Rc<MountedData>>,
    job: impl FnOnce(&mut BaseDocument, NodeId) + 'static,
) {
    dioxus_vdom::spawn_forever(async move {
        if let Some(node) = element.as_ref().and_then(|e| e.downcast::<NodeHandle>()) {
            job(&mut node.doc_mut(), node.node_id());
        }
    });
}

/// What has the focus. Blitz answers the root of the page when nothing has it.
pub fn focused(doc: &BaseDocument) -> Option<NodeId> {
    let root = doc.try_root_element().map(|root| root.id);
    doc.get_focussed_node_id().filter(|id| Some(*id) != root)
}

fn buttons(doc: &BaseDocument, parent: NodeId) -> Vec<NodeId> {
    doc.query_selector_all_in(parent, "button")
        .map(|found| found.to_vec())
        .unwrap_or_default()
}

fn focus_button(doc: &mut BaseDocument, parent: NodeId, index: usize) {
    if let Some(button) = buttons(doc, parent).get(index) {
        doc.set_focus_to(*button);
    }
}

/// From a button of a row to the same one of the next row, or of the one before.
fn focus_next_row(doc: &mut BaseDocument, row: NodeId, down: bool) {
    let element = |id: &NodeId| doc.get_node(*id).is_some_and(|n| n.is_element());
    let list = doc.get_node(row).and_then(|n| n.parent_node());
    let rows = list.map_or(Vec::new(), |list| {
        list.children.iter().copied().filter(element).collect()
    });
    let Some(at) = rows.iter().position(|id| *id == row) else {
        return;
    };
    let next = if down {
        Some(at + 1)
    } else {
        at.checked_sub(1)
    };
    let Some(next) = next.and_then(|at| rows.get(at)) else {
        return;
    };
    let focus = focused(doc);
    let column = buttons(doc, row).iter().position(|id| Some(*id) == focus);
    let candidates = buttons(doc, *next);
    let last = candidates.len().saturating_sub(1);
    if let Some(button) = candidates.get(column.unwrap_or(0).min(last)) {
        doc.set_focus_to(*button);
        reveal(doc, *button);
    }
}

/// After Tab, which Blitz lets go out of sight: `page` shows what has the focus now.
pub fn follow_tab(e: &KeyboardEvent, page: Option<Rc<MountedData>>) {
    if e.key() == Key::Named(NamedKey::Tab) {
        on_node(page, |doc, _| {
            if let Some(focus) = focused(doc) {
                reveal(doc, focus);
            }
        });
    }
}

/// Scrolls what is around `node` just enough to show it: the panels (`data-scrolls`), and the strips,
/// which go sideways (`data-scrolls="x"`). Blitz's own `scroll_into_view` only scrolls the whole page.
pub fn reveal(doc: &mut BaseDocument, node: NodeId) {
    let mut around = Vec::new();
    let mut above = doc.get_node(node).and_then(|n| n.parent_node());
    while let Some(parent) = above {
        around.extend(scrolls(parent).map(|sideways| (parent.id, sideways)));
        above = parent.parent_node();
    }
    for (scroller, sideways) in around {
        let rect = |id| doc.get_client_bounding_rect(id);
        let (Some(item), Some(view)) = (rect(node), rect(scroller)) else {
            return;
        };
        // Blitz moves a box by its own scrolling too, not only by that of what is around it.
        let scrolled = doc.get_node(scroller).map(|n| *n.scroll_offset());
        let (right, down) = scrolled.map_or((0.0, 0.0), |by| (by.x, by.y));
        let (by_x, by_y) = if sideways {
            let left = view.x + right;
            let by = nearest((item.x, item.x + item.width), (left, left + view.width));
            (by, 0.0)
        } else {
            let top = view.y + down;
            let by = nearest((item.y, item.y + item.height), (top, top + view.height));
            (0.0, by)
        };
        doc.scroll_by(scroller, by_x, by_y, ScrollBehavior::Instant);
    }
}

/// Whether a node scrolls, and then whether it goes sideways.
fn scrolls(node: &Node) -> Option<bool> {
    let attrs = node.attrs().unwrap_or_default();
    let found = attrs.iter().find(|a| &*a.name.local == "data-scrolls")?;
    Some(&*found.value == "x")
}

/// How far to scroll for `item` (its two ends) to come into `view`, with the focus ring around
/// it. 0 when it is there already.
fn nearest(item: (f64, f64), view: (f64, f64)) -> f64 {
    const RING: f64 = 8.0;
    let (over, under) = (item.0 - RING - view.0, item.1 + RING - view.1);
    if over < 0.0 { over } else { under.max(0.0) }
}

/// For a row of a list: Tab goes through its buttons, Up and Down through the rows.
pub fn row_keydown(e: &KeyboardEvent, row: Option<Rc<MountedData>>) {
    // Taken by what has the focus: a handle moves its row.
    if !e.default_action_enabled() {
        return;
    }
    let down = match e.key() {
        Key::Named(NamedKey::ArrowDown) => true,
        Key::Named(NamedKey::ArrowUp) => false,
        _ => return,
    };
    if e.modifiers().is_empty() {
        e.prevent_default();
        on_node(row, move |doc, row| focus_next_row(doc, row, down));
    }
}

/// Focuses an element that has just appeared, and shows it.
pub fn focus(element: Rc<MountedData>) {
    on_node(Some(element), |doc, node| {
        doc.set_focus_to(node);
        // It has no place yet: the next frame would give it one.
        doc.resolve(0.0);
        reveal(doc, node);
    });
}

/// Focuses the first button of what has just appeared.
pub fn focus_first(element: Rc<MountedData>) {
    on_node(Some(element), |doc, parent| focus_button(doc, parent, 0));
}

/// Gives the focus back to what had it before something opened, or to nothing.
pub fn restore_focus(doc: &mut BaseDocument, focus: Option<NodeId>) {
    match focus {
        Some(node) => {
            doc.set_focus_to(node);
        }
        None => doc.clear_focus(),
    }
}

/// Focuses `element` when nothing has the focus any more.
pub fn keep_focus(element: Option<Rc<MountedData>>) {
    on_node(element, |doc, node| {
        if focused(doc).is_none() {
            doc.set_focus_to(node);
        }
    });
}

/// From one control of `parent` to the next, or the one before, round and round.
fn focus_within(doc: &mut BaseDocument, parent: NodeId, back: bool) {
    let found = doc.query_selector_all_in(parent, "button, input, [tabindex]");
    let controls: Vec<NodeId> = found
        .map(|found| found.to_vec())
        .unwrap_or_default()
        .into_iter()
        .filter(|id| doc.get_node(*id).is_some_and(Node::is_focussable))
        .collect();
    let focus = focused(doc);
    let at = controls.iter().position(|id| Some(*id) == focus);
    let count = controls.len();
    let next = match (at, back) {
        _ if count == 0 => return,
        (None, false) => 0,
        (None, true) => count - 1,
        (Some(at), false) => (at + 1) % count,
        (Some(at), true) => (at + count - 1) % count,
    };
    doc.set_focus_to(controls[next]);
    reveal(doc, controls[next]);
}

/// For a sheet: Tab goes through its controls only.
pub fn stay_within(e: &KeyboardEvent, sheet: Option<Rc<MountedData>>) {
    if e.key() == Key::Named(NamedKey::Tab) {
        e.prevent_default();
        let back = e.modifiers().contains(Modifiers::SHIFT);
        on_node(sheet, move |doc, sheet| focus_within(doc, sheet, back));
    }
}

/// For a menu: Up, Down, Home and End go through its items. Returns whether the key closes it: Tab
/// does (Escape is a [`Shortcut`]).
pub fn menu_keydown(e: &KeyboardEvent, menu: Option<Rc<MountedData>>) -> bool {
    let key = e.key();
    if key == Key::Named(NamedKey::Tab) {
        e.prevent_default();
        return true;
    }
    if target(&key, 0, 1, Axis::Column).is_some() {
        e.prevent_default();
        on_node(menu, move |doc, menu| {
            let items = buttons(doc, menu);
            let focus = focused(doc);
            let at = items.iter().position(|id| Some(*id) == focus);
            if let Some(next) = target(&key, at.unwrap_or(0), items.len(), Axis::Column) {
                doc.set_focus_to(items[next]);
                reveal(doc, items[next]);
            }
        });
    }
    false
}

/// Focuses a text field, its text selected.
pub fn focus_text(field: Rc<MountedData>) {
    on_node(Some(field), |doc, field| {
        doc.set_focus_to(field);
        doc.with_text_input(field, |mut driver| driver.select_all());
    });
}

/// Selects the text of a field that has just taken the focus.
pub fn select_text(field: Rc<MountedData>) {
    on_node(Some(field), |doc, field| {
        doc.with_text_input(field, |mut driver| driver.select_all());
    });
}

/// Tabs or radio buttons: the arrows, Home and End choose one and focus it. Only the chosen one is
/// reached by Tab ([`super::button::Button`]), which then leaves the group.
#[component]
pub fn Group(
    class: &'static str,
    role: &'static str,
    label: Option<&'static str>,
    /// The item chosen, among `count`.
    current: usize,
    count: usize,
    onpick: EventHandler<usize>,
    children: Element,
) -> Element {
    let mut mounted = use_signal(|| None::<Rc<MountedData>>);
    let axis = if role == "radiogroup" {
        Axis::Both
    } else {
        Axis::Row
    };
    rsx! {
        div {
            class,
            role,
            "aria-label": label,
            onmounted: move |e| mounted.set(Some(e.data())),
            onkeydown: move |e| {
                if let Some(next) = target(&e.key(), current, count, axis) {
                    e.prevent_default();
                    onpick.call(next);
                    on_node(mounted(), move |doc, group| focus_button(doc, group, next));
                }
            },
            {children}
        }
    }
}

#[cfg(test)]
mod tests {
    use blitz_dom::DocumentConfig;
    use blitz_html::HtmlDocument;

    use super::*;

    fn character(text: &str) -> Key {
        Key::Character(text.into())
    }

    #[test]
    fn keys_of_the_window() {
        let none = Modifiers::empty();
        let (ctrl, shift) = (Modifiers::CONTROL, Modifiers::SHIFT);
        assert_eq!(shortcut(&character(" "), none), Some(Shortcut::Toggle));
        assert_eq!(shortcut(&character("m"), none), Some(Shortcut::Mute));
        assert_eq!(shortcut(&character("M"), shift), Some(Shortcut::Mute));
        assert_eq!(shortcut(&character("f"), ctrl), Some(Shortcut::Search));
        assert_eq!(shortcut(&character("k"), ctrl), Some(Shortcut::Search));
        let escape = Key::Named(NamedKey::Escape);
        assert_eq!(shortcut(&escape, none), Some(Shortcut::Close));
        for (key, modifiers) in [
            ("f", none),
            ("m", ctrl),
            ("m", Modifiers::ALT),
            ("f", ctrl | shift),
            (" ", ctrl),
        ] {
            assert_eq!(shortcut(&character(key), modifiers), None);
        }
    }

    #[test]
    fn arrows_go_round_a_group() {
        use Axis::{Both, Column, Row};
        let to = |key, current, axis| target(&Key::Named(key), current, 3, axis);
        assert_eq!(to(NamedKey::ArrowRight, 2, Row), Some(0));
        assert_eq!(to(NamedKey::ArrowLeft, 0, Row), Some(2));
        assert_eq!(to(NamedKey::Home, 2, Row), Some(0));
        assert_eq!(to(NamedKey::End, 0, Row), Some(2));
        // Tabs answer one axis, a menu the other, radio buttons both.
        assert_eq!(to(NamedKey::ArrowDown, 0, Row), None);
        assert_eq!(to(NamedKey::ArrowRight, 0, Column), None);
        assert_eq!(to(NamedKey::ArrowUp, 0, Column), Some(2));
        assert_eq!(to(NamedKey::ArrowDown, 0, Both), Some(1));
        assert_eq!(to(NamedKey::ArrowUp, 0, Both), Some(2));
        assert_eq!(to(NamedKey::Tab, 0, Both), None);
    }

    #[test]
    fn a_row_out_of_sight_is_scrolled_to() {
        let view = (100.0, 300.0);
        assert_eq!(nearest((150.0, 180.0), view), 0.0);
        assert_eq!(nearest((290.0, 320.0), view), 28.0);
        assert_eq!(nearest((90.0, 120.0), view), -18.0);
    }

    #[test]
    fn arrows_keep_the_button_from_row_to_row() {
        let mut doc = HtmlDocument::from_html(
            "<ul><li id=a><button id=a1></button><p></p><button id=a2></button></li>
             <li id=b><button id=b1></button><p></p><button id=b2></button></li></ul>",
            DocumentConfig::default(),
        );
        let id =
            |doc: &BaseDocument, id: &str| doc.query_selector(&format!("#{id}")).unwrap().unwrap();
        let (a, b, a2, b2) = (id(&doc, "a"), id(&doc, "b"), id(&doc, "a2"), id(&doc, "b2"));
        doc.set_focus_to(a2);
        focus_next_row(&mut doc, a, true);
        assert_eq!(doc.get_focussed_node_id(), Some(b2));
        // The last row: the focus stays.
        focus_next_row(&mut doc, b, true);
        assert_eq!(doc.get_focussed_node_id(), Some(b2));
        focus_next_row(&mut doc, b, false);
        assert_eq!(doc.get_focussed_node_id(), Some(a2));
        let first = id(&doc, "a1");
        focus_button(&mut doc, a, 0);
        assert_eq!(doc.get_focussed_node_id(), Some(first));
    }

    #[test]
    fn tab_stays_in_a_sheet() {
        let mut doc = HtmlDocument::from_html(
            "<button id=out></button><div id=sheet><button id=a></button>
             <button disabled=true></button><p></p><button tabindex=-1></button>
             <input id=b></div><button></button>",
            DocumentConfig::default(),
        );
        let id =
            |doc: &BaseDocument, id: &str| doc.query_selector(&format!("#{id}")).unwrap().unwrap();
        let (sheet, a, b) = (id(&doc, "sheet"), id(&doc, "a"), id(&doc, "b"));
        let mut to = |from: NodeId, back: bool| {
            doc.set_focus_to(from);
            focus_within(&mut doc, sheet, back);
            doc.get_focussed_node_id().unwrap()
        };
        assert_eq!(to(a, false), b);
        assert_eq!(to(b, false), a);
        assert_eq!(to(a, true), b);
        // From the sheet itself: its first control, or its last one.
        assert_eq!(to(sheet, false), a);
        assert_eq!(to(sheet, true), b);
    }

    #[test]
    fn the_focus_goes_back_where_it_was() {
        let mut doc = HtmlDocument::from_html(
            "<button id=a></button><button id=b></button>",
            DocumentConfig::default(),
        );
        let id =
            |doc: &BaseDocument, id: &str| doc.query_selector(&format!("#{id}")).unwrap().unwrap();
        let (a, b) = (id(&doc, "a"), id(&doc, "b"));
        doc.set_focus_to(b);
        restore_focus(&mut doc, Some(a));
        assert_eq!(doc.get_focussed_node_id(), Some(a));
        // Nothing had it: opened with the mouse.
        restore_focus(&mut doc, None);
        assert_eq!(focused(&doc), None);
    }
}

// SPDX-License-Identifier: MPL-2.0
//! A list put in order by hand (`reorder.svelte.ts`): each row has a handle to drag, or to move with
//! the arrows. The rows move while one is dragged; the new order is told on release.

use std::rc::Rc;

use blitz_dom::{BaseDocument, NodeId};
use dioxus_native::prelude::dioxus_html::input_data::MouseButton;
use dioxus_native::prelude::keyboard_types::NamedKey;
use dioxus_native::prelude::*;

use super::keys::{on_node, reveal};
use crate::icons::{GRIP, icon};

/// The list once the item at `from` is at `to`.
pub fn moved<T: Clone>(list: &[T], from: usize, to: usize) -> Vec<T> {
    let mut list = list.to_vec();
    let item = list.remove(from);
    list.insert(to, item);
    list
}

/// Where an arrow moves the row at `at`.
fn stepped(key: &Key, at: usize, count: usize) -> Option<usize> {
    match key {
        Key::Named(NamedKey::ArrowUp) => at.checked_sub(1),
        Key::Named(NamedKey::ArrowDown) => Some(at + 1).filter(|to| *to < count),
        _ => None,
    }
}

/// The row at this height, among their tops and bottoms.
fn row_at(rows: &[(f64, f64)], y: f64) -> Option<usize> {
    rows.iter()
        .position(|(top, bottom)| y >= *top && y < *bottom)
}

fn rows(doc: &BaseDocument, list: NodeId) -> Vec<NodeId> {
    let rows = doc.query_selector_all_in(list, "li");
    rows.map(|rows| rows.to_vec()).unwrap_or_default()
}

/// The tops and bottoms of the rows in the window.
fn places(doc: &BaseDocument, list: NodeId) -> Vec<(f64, f64)> {
    let place = |row: NodeId| {
        let rect = doc.get_client_bounding_rect(row)?;
        Some((rect.y, rect.y + rect.height))
    };
    rows(doc, list).into_iter().filter_map(place).collect()
}

/// Gives the focus back to the handle of the row now at `at`: moving it takes it away.
fn focus_handle(list: Option<Rc<MountedData>>, at: usize) {
    on_node(list, move |doc, list| {
        let row = rows(doc, list).get(at).copied();
        let handle = row.and_then(|row| doc.query_selector_all_in(row, "button").ok());
        if let Some(handle) = handle.and_then(|found| found.first().copied()) {
            doc.set_focus_to(handle);
            // Its new place is that of the next frame.
            doc.resolve(0.0);
            reveal(doc, handle);
        }
    });
}

/// The order of a list while it changes ([`use_reorder`]).
#[derive(Clone, Copy, PartialEq)]
pub struct Reorder {
    list: Signal<Option<Rc<MountedData>>>,
    /// The row dragged: where it was, and where it is now.
    dragged: Signal<Option<(usize, usize)>>,
    /// For screen readers.
    said: Signal<String>,
    /// The row moved with an arrow, until the list is drawn in its new order: it keeps the focus.
    followed: CopyValue<Option<String>>,
    /// Each row, and its name.
    rows: CopyValue<Vec<(String, String)>>,
    /// From a row to another.
    onmove: Callback<(usize, usize)>,
}

/// `rows`: each row's key and name, as saved.
pub fn use_reorder(
    rows: Vec<(String, String)>,
    onmove: impl FnMut((usize, usize)) + 'static,
) -> Reorder {
    let keys: Vec<String> = rows.iter().map(|(key, _)| key.clone()).collect();
    let mut order = Reorder {
        list: use_signal(|| None),
        dragged: use_signal(|| None),
        said: use_signal(String::new),
        followed: use_hook(|| CopyValue::new(None)),
        rows: use_hook(|| CopyValue::new(Vec::new())),
        onmove: use_callback(onmove),
    };
    order.rows.set(rows);
    use_effect(use_reactive(&keys, move |keys| {
        let moved = order.followed.take();
        if let Some(at) = keys.iter().position(|key| Some(key) == moved.as_ref()) {
            focus_handle((order.list)(), at);
        }
    }));
    order
}

impl Reorder {
    /// Each item with its place in the list as saved, in the order to show.
    pub fn shown<T: Clone>(self, items: &[T]) -> Vec<(usize, T)> {
        let items: Vec<_> = items.iter().cloned().enumerate().collect();
        match (self.dragged)() {
            // The list may have changed under the drag.
            Some((from, to)) if from.max(to) < items.len() => moved(&items, from, to),
            _ => items,
        }
    }

    /// Whether the row of this place, as saved, is dragged.
    pub fn is_dragged(self, index: usize) -> bool {
        (self.dragged)().is_some_and(|(from, _)| from == index)
    }

    fn place(mut self, from: usize, to: usize) {
        let (name, count) = {
            let rows = self.rows.read();
            let Some((_, name)) = rows.get(from).filter(|_| to < rows.len()) else {
                return;
            };
            (name.clone(), rows.len())
        };
        self.said
            .set(format!("{name}, position {} of {count}", to + 1));
        self.onmove.call((from, to));
    }

    fn drop_row(mut self) {
        if let Some((from, to)) = self.dragged.take()
            && from != to
        {
            self.place(from, to);
        }
    }
}

/// The list: it takes the moves of the pointer, as the rows change places under it.
#[component]
pub fn OrderedList(order: Reorder, class: &'static str, children: Element) -> Element {
    let Reorder {
        mut list,
        mut dragged,
        said,
        ..
    } = order;
    rsx! {
        ol {
            class,
            onmounted: move |e| list.set(Some(e.data())),
            onpointermove: move |e| {
                if dragged.peek().is_none() {
                    return;
                }
                let y = e.client_coordinates().y;
                on_node(list(), move |doc, list| {
                    let at = row_at(&places(doc, list), y);
                    let now = *dragged.peek();
                    if let (Some(at), Some((from, to))) = (at, now)
                        && at != to
                    {
                        dragged.set(Some((from, at)));
                    }
                });
            },
            onpointerup: move |_| order.drop_row(),
            onpointercancel: move |_| order.drop_row(),
            {children}
        }
        p { class: "StationBrowser-live", "aria-live": "polite", "{said}" }
    }
}

/// The handle of the row at `index` in the list as saved.
#[component]
pub fn Handle(order: Reorder, class: &'static str, name: String, index: usize) -> Element {
    let Reorder {
        list, mut dragged, ..
    } = order;
    rsx! {
        button {
            class,
            "aria-label": "Move {name}",
            title: "Drag, or use ↑ ↓, to reorder",
            onpointerdown: move |e| async move {
                if e.trigger_button() != Some(MouseButton::Primary) {
                    return;
                }
                dragged.set(Some((index, index)));
                let Some(list) = list() else { return };
                if let Err(e) = list.set_pointer_capture(e.pointer_id()).await {
                    tracing::warn!("the drag stops at the edge of the list: {e}");
                }
            },
            onkeydown: move |e: KeyboardEvent| {
                let mut order = order;
                let count = order.rows.read().len();
                if let Some(to) = stepped(&e.key(), index, count) {
                    let key = order.rows.read().get(index).map(|(key, _)| key.clone());
                    order.followed.set(key);
                    order.place(index, to);
                } else if e.key() != Key::Character(" ".into()) {
                    return;
                }
                e.prevent_default();
            },
            dangerous_inner_html: icon(GRIP, 16, false),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_item_moves_and_the_others_make_room() {
        assert_eq!(moved(&[1, 2, 3, 4], 0, 2), [2, 3, 1, 4]);
        assert_eq!(moved(&[1, 2, 3, 4], 3, 0), [4, 1, 2, 3]);
        assert_eq!(moved(&[1, 2], 1, 1), [1, 2]);
    }

    #[test]
    fn the_arrows_stop_at_both_ends() {
        let arrow = |key, at| stepped(&Key::Named(key), at, 4);
        assert_eq!(arrow(NamedKey::ArrowDown, 0), Some(1));
        assert_eq!(arrow(NamedKey::ArrowDown, 3), None);
        assert_eq!(arrow(NamedKey::ArrowUp, 3), Some(2));
        assert_eq!(arrow(NamedKey::ArrowUp, 0), None);
        assert_eq!(arrow(NamedKey::ArrowLeft, 1), None);
    }

    #[test]
    fn the_row_under_the_pointer_is_found() {
        let rows = [(10.0, 30.0), (30.0, 80.0)];
        assert_eq!(row_at(&rows, 9.0), None);
        assert_eq!(row_at(&rows, 10.0), Some(0));
        assert_eq!(row_at(&rows, 30.0), Some(1));
        assert_eq!(row_at(&rows, 80.0), None);
    }
}

// SPDX-License-Identifier: MPL-2.0
//! The tips of the elements with a `title`, which Blitz does not show.

use std::rc::Rc;
use std::time::Duration;

use blitz_dom::{BaseDocument, NodeId};
use dioxus_native::prelude::*;
use soundfolk_core::state;

use super::keys::on_node;
use super::place::beside_node;

/// How long the pointer stays on an element before its tip shows.
const DELAY: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, PartialEq)]
struct Tip {
    text: String,
    place: String,
}

/// The tip of the window: one at most.
#[derive(Clone, Copy, PartialEq)]
pub struct Tips {
    page: Signal<Option<Rc<MountedData>>>,
    /// The element under the pointer, when it has a tip.
    over: Signal<Option<NodeId>>,
    /// Moves on when the tip being waited for is no longer wanted.
    turn: Signal<u32>,
    shown: Signal<Option<Tip>>,
}

/// The element `node` is in that has a tip, and its text.
fn titled(doc: &BaseDocument, node: Option<NodeId>) -> Option<(NodeId, String)> {
    let mut node = doc.get_node(node?);
    while let Some(element) = node {
        let attrs = element.attrs().unwrap_or_default();
        if let Some(title) = attrs.iter().find(|a| &*a.name.local == "title") {
            return (!title.value.is_empty()).then(|| (element.id, title.value.to_string()));
        }
        node = element.parent_node();
    }
    None
}

pub fn use_tips(page: Signal<Option<Rc<MountedData>>>) -> Tips {
    Tips {
        page,
        over: use_signal(|| None),
        turn: use_signal(|| 0),
        shown: use_signal(|| None),
    }
}

impl Tips {
    /// The pointer went to another element, or left the window.
    pub fn moved(mut self) {
        on_node((self.page)(), move |doc, _| {
            let over = titled(doc, doc.get_hover_node_id()).map(|(id, _)| id);
            if over == *self.over.peek() {
                return;
            }
            self.hide();
            self.over.set(over);
            if over.is_some() {
                self.show_later();
            }
        });
    }

    /// A press, a key or the wheel: no tip until the pointer goes to another element.
    pub fn hide(mut self) {
        self.turn += 1;
        if self.shown.peek().is_some() {
            self.shown.set(None);
        }
    }

    fn show_later(mut self) {
        let turn = *self.turn.peek();
        spawn(async move {
            // On the app's runtime: the window's tasks have no timer.
            let waited = state::spawn(async { tokio::time::sleep(DELAY).await }).await;
            if waited.is_err() || *self.turn.peek() != turn {
                return;
            }
            on_node((self.page)(), move |doc, _| {
                // Read now: it may have changed, or gone.
                let found = titled(doc, doc.get_hover_node_id());
                if let Some((node, text)) = found
                    && let Some(place) = beside_node(doc, node)
                {
                    self.shown.set(Some(Tip { text, place }));
                }
            });
        });
    }
}

#[component]
pub fn TipLayer(tips: Tips) -> Element {
    let shown = tips.shown.read();
    rsx! {
        if let Some(Tip { text, place }) = &*shown {
            div { class: "tip", role: "tooltip", style: "{place}", "{text}" }
        }
    }
}

#[cfg(test)]
mod tests {
    use blitz_dom::DocumentConfig;
    use blitz_html::HtmlDocument;

    use super::*;

    #[test]
    fn a_tip_is_that_of_the_closest_element_with_one() {
        let doc = HtmlDocument::from_html(
            "<div title=Row><p id=a>x</p><button id=b title=Play><i id=c></i></button>
             <p id=d title=''>y</p></div><p id=e>z</p>",
            DocumentConfig::default(),
        );
        let tip = |id: &str| {
            let node = doc.query_selector(id).unwrap();
            titled(&doc, node).map(|(_, text)| text)
        };
        assert_eq!(tip("#a").as_deref(), Some("Row"));
        assert_eq!(tip("#c").as_deref(), Some("Play"));
        // Empty: none, not that of what is around it.
        assert_eq!(tip("#d"), None);
        assert_eq!(tip("#e"), None);
        assert_eq!(titled(&doc, None), None);
    }
}

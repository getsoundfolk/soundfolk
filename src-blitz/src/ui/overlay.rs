// SPDX-License-Identifier: MPL-2.0
//! What opens over the window, drawn at its root so that no scrolling panel cuts it: one menu and
//! one sheet at a time, with the share panel over it. Blitz has no `<dialog>`: these are blocks, which keep the focus themselves.

use std::rc::Rc;
use std::sync::Arc;

use blitz_dom::NodeId;
use dioxus_native::prelude::*;
use soundfolk_core::catalog::Station;
use soundfolk_core::now_playing::RecipeNotice;

use super::button::Button;
use super::keys::{self, on_node};
use super::place::beside_node;
use super::share::Received;
use crate::icons::{CLOSE, icon};
use crate::player::player;
use crate::player::share::{Note, Offer};

/// A line of a menu.
#[derive(Clone)]
pub enum Item {
    /// The name of the lines after it.
    Heading(&'static str),
    Separator,
    /// What it says, and does. Not a `Callback`: the row that made it may be gone by then.
    Action(String, Rc<dyn Fn()>),
}

impl Item {
    pub fn action(label: impl Into<String>, run: impl Fn() + 'static) -> Self {
        Self::Action(label.into(), Rc::new(run))
    }
}

#[derive(Clone)]
struct Menu {
    label: String,
    items: Vec<Item>,
    place: String,
    /// For the button it opened from: whether it is open.
    opened: Signal<bool>,
    /// What had the focus.
    back: Option<NodeId>,
}

/// What the sheet shows.
#[derive(Clone, PartialEq)]
pub enum Shown {
    /// A station of a list, as the catalog has it, or of a link, with what that says.
    Listed(Box<Station>, Note),
    /// The one in the player, whichever it is.
    OnAir,
    /// What else a link names.
    Received(Received, Note),
}

/// The share link made, or why it was not.
type Offered = Rc<Result<Offer, String>>;

#[derive(Clone, Copy, PartialEq)]
pub struct Overlays {
    page: Signal<Option<Rc<MountedData>>>,
    menu: Signal<Option<Menu>>,
    /// What the sheet shows, and what had the focus.
    sheet: Signal<Option<(Shown, Option<NodeId>)>>,
    /// What the share panel shows, and what had the focus.
    offer: Signal<Option<(Offered, Option<NodeId>)>>,
    /// The recipe notice the sheet has shown, which the window does not show again.
    seen: Signal<Option<Arc<RecipeNotice>>>,
}

/// The overlays of the window, for all its components ([`overlays`]).
pub fn use_overlays(page: Signal<Option<Rc<MountedData>>>) -> Overlays {
    let menu = use_signal(|| None);
    let sheet = use_signal(|| None);
    let offer = use_signal(|| None);
    let seen = use_signal(|| None);
    use_context_provider(|| Overlays {
        page,
        menu,
        sheet,
        offer,
        seen,
    })
}

pub fn overlays() -> Overlays {
    consume_context()
}

impl Overlays {
    /// Opens a menu next to `anchor`.
    pub fn open_menu(
        mut self,
        anchor: Option<Rc<MountedData>>,
        label: String,
        items: Vec<Item>,
        mut opened: Signal<bool>,
    ) {
        on_node(anchor, move |doc, node| {
            let Some(place) = beside_node(doc, node) else {
                return;
            };
            opened.set(true);
            self.menu.set(Some(Menu {
                label,
                items,
                place,
                opened,
                back: keys::focused(doc),
            }));
        });
    }

    /// Closes the menu. Returns whether one was open.
    pub fn close_menu(mut self) -> bool {
        let Some(mut menu) = self.menu.take() else {
            return false;
        };
        // Its row may be gone: the history was read again meanwhile.
        if let Ok(mut opened) = menu.opened.try_write() {
            *opened = false;
        }
        self.give_back(menu.back);
        true
    }

    /// Whether the page is there to open something over it.
    pub fn ready(self) -> bool {
        self.page.read().is_some()
    }

    pub fn open_station(mut self, station: Shown) {
        self.close_menu();
        self.close_offer();
        on_node((self.page)(), move |doc, _| {
            // In place of another: what has the focus goes with that one.
            let before = self.sheet.take();
            let back = before.map_or_else(|| keys::focused(doc), |(_, back)| back);
            self.sheet.set(Some((station, back)));
        });
    }

    pub fn open_listed(self, station: Station) {
        self.open_station(Shown::Listed(station.into(), Note::default()));
    }

    /// Shows the share link just made, or why it was not.
    pub fn offer(mut self, offer: Result<Offer, String>) {
        on_node((self.page)(), move |doc, _| {
            self.offer.set(Some((Rc::new(offer), keys::focused(doc))));
        });
    }

    pub fn offered(self) -> Option<Offered> {
        self.offer.read().as_ref().map(|(offer, _)| offer.clone())
    }

    /// Closes the share panel. Returns whether it was open.
    pub fn close_offer(mut self) -> bool {
        let Some((_, back)) = self.offer.take() else {
            return false;
        };
        self.give_back(back);
        true
    }

    pub fn close_all(self) {
        self.close_menu();
        self.close_offer();
        self.close_sheet();
    }

    /// What the sheet shows, when it is open.
    pub fn station(self) -> Option<Shown> {
        self.sheet.read().as_ref().map(|(s, _)| s.clone())
    }

    /// Notes that the sheet shows this recipe notice.
    pub fn see(mut self, notice: Option<Arc<RecipeNotice>>) {
        self.seen.set(notice);
    }

    /// Whether the sheet has shown this very notice. The window must not even start to show it as
    /// the sheet closes: Blitz panics on a button added and removed at once.
    pub fn has_seen(self, notice: &Arc<RecipeNotice>) -> bool {
        let seen = self.seen.read();
        seen.as_ref().is_some_and(|seen| Arc::ptr_eq(seen, notice))
    }

    /// Closes the sheet. Returns whether one was open.
    pub fn close_sheet(mut self) -> bool {
        let Some((_, back)) = self.sheet.take() else {
            return false;
        };
        self.give_back(back);
        true
    }

    fn give_back(self, focus: Option<NodeId>) {
        on_node((self.page)(), move |doc, _| {
            keys::restore_focus(doc, focus);
        });
    }

    /// Puts `text` in the clipboard, then tells whether it could.
    pub fn copy(self, text: String, done: impl FnOnce(bool) + 'static) {
        on_node((self.page)(), move |doc, _| {
            let copied = doc.shell_provider.set_clipboard_text(text).is_ok();
            if !copied {
                tracing::warn!("the clipboard did not take the text");
            }
            done(copied);
        });
    }
}

/// The menu open, if any (`TrackMenu`). A press elsewhere or the wheel closes it.
#[component]
pub fn MenuLayer(over: Overlays) -> Element {
    let mut element = use_signal(|| None::<Rc<MountedData>>);
    // The size of the window while it is open: it would be out of place in another.
    let mut size = use_signal(|| None);
    let close = move || {
        over.close_menu();
    };
    let Some(menu) = over.menu.read().clone() else {
        return rsx! {};
    };
    rsx! {
        div {
            class: "behindMenu",
            onmounted: move |_| size.set(None),
            onresize: move |e| {
                let now = e.get_border_box_size().ok();
                if size.peek().is_some() && *size.peek() != now {
                    close();
                }
                size.set(now);
            },
            onpointerdown: move |_| close(),
            onwheel: move |_| close(),
        }
        div {
            class: "TrackMenu-menu",
            role: "menu",
            "aria-label": "{menu.label}",
            style: "{menu.place}",
            "data-scrolls": "true",
            onmounted: move |e| {
                element.set(Some(e.data()));
                keys::focus_first(e.data());
            },
            onkeydown: move |e| {
                if keys::menu_keydown(&e, element()) {
                    close();
                }
            },
            for item in menu.items {
                match item {
                    Item::Heading(text) => rsx! {
                        p { class: "TrackMenu-heading", "{text}" }
                    },
                    Item::Separator => rsx! {
                        div { class: "TrackMenu-separator", role: "separator" }
                    },
                    Item::Action(label, run) => rsx! {
                        Button {
                            class: "TrackMenu-item",
                            role: "menuitem",
                            onpress: move |()| {
                                close();
                                run();
                            },
                            "{label}"
                        }
                    },
                }
            }
        }
    }
}

/// A sheet over the window, which it covers: Tab stays in it. A press around it closes it.
#[component]
pub fn Sheet(
    title: String,
    #[props(default = "StationSheet-sheet")] class: &'static str,
    onclose: EventHandler<()>,
    /// Buttons before the one that closes it.
    actions: Element,
    children: Element,
) -> Element {
    let mut element = use_signal(|| None::<Rc<MountedData>>);
    rsx! {
        div { class: "behindSheet", onclick: move |_| onclose.call(()),
            div {
                class,
                role: "dialog",
                "aria-modal": "true",
                "aria-label": "{title}",
                tabindex: "-1",
                "data-scrolls": "true",
                onmounted: move |e| {
                    element.set(Some(e.data()));
                    // With the mouse the sheet itself has it: Space still plays or pauses.
                    if player().view().keyboard {
                        keys::focus_first(e.data());
                    } else {
                        keys::focus(e.data());
                    }
                },
                onclick: move |e| e.stop_propagation(),
                // Blitz takes the focus away from what is pressed: Tab would then do nothing.
                onpointerup: move |_| keys::keep_focus(element()),
                onkeydown: move |e| keys::stay_within(&e, element()),
                header { class: "StationSheet-header",
                    h2 { class: "StationSheet-title", "{title}" }
                    {actions}
                    Button {
                        class: "StationSheet-close",
                        label: "Close",
                        icon: icon(CLOSE, 16, false),
                        onpress: onclose,
                    }
                }
                {children}
            }
        }
    }
}

// SPDX-License-Identifier: MPL-2.0
//! What the main window shows again when it comes back: closing it, or leaving it for the mini
//! player, frees everything else it drew.

use std::cell::RefCell;

use super::Tab;
use super::search::Found;

#[derive(Default)]
pub struct Kept {
    pub tab: Tab,
    /// The list open, and its tab.
    pub list: Option<(String, Tab)>,
    /// What is typed in the search.
    pub text: String,
    pub found: Found,
}

thread_local! {
    /// The windows all draw on the main thread.
    static KEPT: RefCell<Kept> = RefCell::default();
}

pub fn read<T>(of: impl FnOnce(&Kept) -> T) -> T {
    KEPT.with_borrow(of)
}

pub fn write(change: impl FnOnce(&mut Kept)) {
    KEPT.with_borrow_mut(change);
}

// SPDX-License-Identifier: MPL-2.0
//! Soundfolk without its window: the audio engine, the database, the catalog and the titles. Knows
//! no toolkit, so that the same code serves the app drawn by WebKit (Tauri, `src-tauri/src`) and
//! the one drawn by Blitz (`src-blitz`).

// Tests may build their own HTTP clients and blocking tasks (local servers, no debug check needed):
// `clippy.toml` refuses them only in the app.
#![cfg_attr(test, allow(clippy::disallowed_methods))]

pub mod app;
pub mod audio;
pub mod catalog;
pub mod covers;
pub mod curated_lists;
pub mod daily_list;
pub mod db;
pub mod desktop_theme;
pub mod donations;
pub mod error;
pub mod events;
pub mod export;
pub mod favorite_repair;
pub mod files;
pub mod http;
pub mod listening;
pub mod media_controls;
pub mod musicbrainz;
pub mod notifications;
pub mod now_playing;
pub mod player;
pub mod recipe_list;
pub mod recipes;
pub mod share;
pub mod startup;
pub mod state;
pub mod stations;
pub mod track_services;
pub mod tracks;
pub mod tray;
pub mod volume;

/// The version of the app, one for the whole workspace.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// A float the window receives as a plain `number`. Specta types every float as `number | null`
/// (serde writes NaN and the infinities as `null`): `#[specta(type = Number)]` on one that is never
/// NaN or infinite.
pub type Number = i32;

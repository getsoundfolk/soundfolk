// SPDX-License-Identifier: MPL-2.0
//! What the services announce to the app's windows, in one table. It gives each event its name and
//! its payload, and `EventPayloads`, the map the TypeScript bindings carry (`listen` in `api.ts`
//! is typed by it), so a name exists once and the front end cannot misspell it.

use serde::Serialize;
use specta::Type;

use crate::audio::{NowPlaying, PlayerState as State};
use crate::covers::Cover as CoverArt;
use crate::media_controls::StationChange;
use crate::now_playing::{RecipeNotice as Notice, TitleStatus as Status};

macro_rules! events {
    ($($(#[doc = $doc:literal])* $event:ident = $name:literal: $payload:ty,)*) => {
        /// Something the windows should know. Sent with [`App::emit`](crate::app::App::emit);
        /// serialized, it is its payload alone.
        #[derive(Debug, Clone, Serialize)]
        #[serde(untagged)]
        pub enum Event {
            $($(#[doc = $doc])* $event($payload),)*
        }

        impl Event {
            /// The name the web view listens to.
            pub fn name(&self) -> &'static str {
                match self {
                    $(Self::$event(_) => $name,)*
                }
            }
        }

        /// The events sent to the windows, by name, with their payload: the front end listens to
        /// them through this map (`listen` in `api.ts`). `null` is an event without payload.
        #[derive(Serialize, Type)]
        #[allow(dead_code, non_snake_case)] // Only its type is used.
        pub struct EventPayloads {
            $(
                #[serde(rename = $name)]
                $event: $payload,
            )*
        }
    };
}

events! {
    /// Every player state change.
    PlayerState = "player:state": State,
    /// The on-air station or title changed.
    NowPlaying = "player:now-playing": NowPlaying,
    /// The cover of the track on air changed.
    Cover = "player:cover": CoverArt,
    /// The sound is cut or comes back (payload: whether it is cut).
    Muted = "player:muted": bool,
    /// The source of the title changed.
    TitleStatus = "player:title-status": Status,
    /// The media controls or a favorite's repair switched station, so that the window shows the
    /// station on air.
    Station = "player:station": StationChange,
    /// A local recipe file was saved.
    RecipeNotice = "recipes:notice": Notice,
    /// The favorite on air is no longer in the catalog (payload: its ID).
    FavoriteGone = "favorite:gone": String,
    /// The window should read the favorites again (one of them has a new address).
    FavoritesChanged = "favorites:changed": (),
    /// A new list of donation links was downloaded.
    DonationsUpdated = "donations:updated": (),
    /// New curated lists were downloaded.
    ListsUpdated = "lists:updated": (),
    /// A `soundfolk://` link was opened: the window takes it with `take_opened_link`, also when it
    /// opens later.
    ShareOpened = "share:opened": (),
    /// A newer version was found: the window asks `get_update`.
    UpdateAvailable = "updates:available": (),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_event_is_its_name_and_its_payload() {
        let sent = |event: Event| (event.name(), serde_json::to_value(&event).unwrap());
        assert_eq!(
            sent(Event::PlayerState(State::Error("no".into()))),
            (
                "player:state",
                serde_json::json!({ "status": "error", "message": "no" })
            )
        );
        assert_eq!(sent(Event::Muted(true)), ("player:muted", true.into()));
        assert_eq!(
            sent(Event::FavoritesChanged(())),
            ("favorites:changed", serde_json::Value::Null)
        );
    }
}

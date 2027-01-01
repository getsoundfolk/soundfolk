// SPDX-License-Identifier: MPL-2.0
//! Commands of the share links: thin adapters over `soundfolk_core::share`.

use tauri::State;

use crate::catalog::Station;
use crate::db::Database;
use crate::error::AppResult;
use crate::share::{self, ShareOut, Shared, SharedLink};
use crate::App;

/// The link opened from outside since the last call, if any.
#[tauri::command]
pub fn take_opened_link(services: State<'_, App>) -> Option<String> {
    services.opened_link().take()
}

/// Reads a pasted, dropped or opened text. `None`: not a Soundfolk link (a search, say); an
/// error: a Soundfolk link that cannot be read, with the reason.
#[tauri::command]
pub fn read_share_link(text: String) -> AppResult<Option<SharedLink>> {
    share::read(&text)
}

/// The link for `item`, with the track on air and the sender's name when set. A station added by
/// hand is looked up in the catalog by its stream first (§2.2): found there, the link names the
/// catalog station and carries no address.
#[tauri::command]
pub async fn make_share_link(
    services: State<'_, App>,
    item: Shared,
    track: Option<String>,
) -> AppResult<ShareOut> {
    share::make(&services, item, track).await
}

/// The catalog station with this stream, offered in place of a personal station received in a
/// link (§3.3).
#[tauri::command]
pub async fn catalog_station_for_stream(
    services: State<'_, App>,
    url: String,
) -> AppResult<Option<Station>> {
    Ok(services.catalog().by_stream(&url).await?)
}

#[tauri::command]
pub async fn get_share_name(db: State<'_, Database>) -> AppResult<String> {
    share::sender(&db).await
}

/// Saves the sender's name, cleaned and cut to what a link carries; returns it.
#[tauri::command]
pub async fn set_share_name(db: State<'_, Database>, name: String) -> AppResult<String> {
    share::set_sender(&db, &name).await
}

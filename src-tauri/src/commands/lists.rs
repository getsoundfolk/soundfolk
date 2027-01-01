// SPDX-License-Identifier: MPL-2.0
//! Commands of the curated lists and the donation links: thin adapters over
//! `soundfolk_core::{curated_lists, donations}`.

use tauri::State;

use crate::catalog::Station;
use crate::curated_lists::{self, CuratedList, ListRef, MyList};
use crate::db::Database;
use crate::donations::DonationLink;
use crate::error::AppResult;
use crate::files::ExportedFile;
use crate::App;

/// The donation page of the station being played or shown, if the list has one.
#[tauri::command]
pub async fn get_donation_link(
    services: State<'_, App>,
    station_id: Option<String>,
    url: String,
) -> AppResult<Option<DonationLink>> {
    Ok(services.donations().find(station_id.as_deref(), &url))
}

/// Downloads the lists now, when a link names a list this copy does not have: it may have been
/// published since the last daily check (docs/16-sharing.md §3.3). At most once a minute, since
/// links can come in bursts. Returns whether new lists arrived.
#[tauri::command]
pub async fn refresh_curated_lists(services: State<'_, App>) -> AppResult<bool> {
    curated_lists::refresh_now(&services).await
}

/// Every list, in the published order (the app sorts them by title).
#[tauri::command]
pub async fn get_curated_lists(services: State<'_, App>) -> AppResult<Vec<CuratedList>> {
    Ok(services.lists().all())
}

/// The lists the station being played or shown is in.
#[tauri::command]
pub async fn get_lists_for_station(
    services: State<'_, App>,
    station_id: Option<String>,
    url: String,
) -> AppResult<Vec<ListRef>> {
    Ok(services.lists().for_station(station_id.as_deref(), &url))
}

/// A list's stations from the catalog, in the curator's order, the ones the catalog's last check
/// could not reach ranked last (shown with a warning).
#[tauri::command]
pub async fn get_curated_list_stations(
    services: State<'_, App>,
    id: String,
) -> AppResult<Vec<Station>> {
    curated_lists::stations(&services, &id).await
}

/// Saves a list as an M3U playlist in the Downloads folder, for another player.
#[tauri::command]
pub async fn export_curated_list(services: State<'_, App>, id: String) -> AppResult<ExportedFile> {
    curated_lists::export(&services, &id).await
}

/// The ids of the lists the listener marked as favorites (14 §6.4). Only the id is kept: a list
/// that left `lists.json` is simply not shown, and comes back if it is published again.
#[tauri::command]
pub async fn get_favorite_lists(db: State<'_, Database>) -> AppResult<Vec<String>> {
    curated_lists::favorites(&db).await
}

/// Marks or unmarks a list as a favorite; returns the favorite list ids.
#[tauri::command]
pub async fn set_favorite_list(
    db: State<'_, Database>,
    id: String,
    favorite: bool,
) -> AppResult<Vec<String>> {
    curated_lists::set_favorite(&db, id, favorite).await
}

/// Saves the favorites (stations only) or the personal stations as an M3U playlist.
#[tauri::command]
pub async fn export_my_list(services: State<'_, App>, list: MyList) -> AppResult<ExportedFile> {
    curated_lists::export_mine(&services, list).await
}

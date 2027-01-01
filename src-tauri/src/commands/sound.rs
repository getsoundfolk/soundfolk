// SPDX-License-Identifier: MPL-2.0
//! Commands of the volume, the mute, *Constant volume* and the track notifications: thin adapters
//! over `soundfolk_core::{volume, notifications}`.

use tauri::State;

use crate::db::{settings, Database};
use crate::error::AppResult;
use crate::state::with_db;
use crate::{notifications, volume, App};

#[tauri::command]
pub async fn get_constant_volume(db: State<'_, Database>) -> AppResult<bool> {
    with_db(&db, |db| Ok(db.flag(settings::CONSTANT_VOLUME)?)).await
}

#[tauri::command]
pub async fn set_constant_volume(services: State<'_, App>, enabled: bool) -> AppResult<()> {
    volume::set_constant_volume(&services, enabled).await
}

/// Gain *Constant volume* applies to the station playing, dB, rounded; `None` when it is off or
/// nothing plays.
#[tauri::command]
pub async fn get_level_adjustment(services: State<'_, App>) -> AppResult<Option<i32>> {
    Ok(volume::level_adjustment(&services))
}

#[tauri::command]
pub async fn set_volume(services: State<'_, App>, volume: f32) -> AppResult<()> {
    volume::set_level(&services, volume)
}

/// Volume saved by `save_volume`, or `None` if the user never moved the slider.
#[tauri::command]
pub async fn get_volume(db: State<'_, Database>) -> AppResult<Option<f32>> {
    volume::saved(&db).await
}

/// Remembers the volume for the next launch. Called once the slider is released, not on every
/// step of a drag: concurrent commands could otherwise land out of order and keep a stale value.
#[tauri::command]
pub async fn save_volume(db: State<'_, Database>, volume: f32) -> AppResult<()> {
    volume::save(&db, volume).await
}

#[tauri::command]
pub async fn get_muted(services: State<'_, App>) -> AppResult<bool> {
    Ok(services.sound().muted())
}

#[tauri::command]
pub async fn set_muted(services: State<'_, App>, muted: bool) -> AppResult<()> {
    volume::mute(&services, muted)
}

#[tauri::command]
pub async fn get_track_notifications(db: State<'_, Database>) -> AppResult<bool> {
    with_db(&db, |db| Ok(db.flag(settings::TRACK_NOTIFICATIONS)?)).await
}

#[tauri::command]
pub async fn set_track_notifications(services: State<'_, App>, enabled: bool) -> AppResult<()> {
    notifications::set_enabled(&services, enabled).await
}

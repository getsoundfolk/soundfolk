// SPDX-License-Identifier: MPL-2.0
//! Blocking work goes through the helpers of `soundfolk_core::state`, re-exported here. The
//! services are in [`crate::App`], which Tauri's state holds with the database.

pub(crate) use soundfolk_core::state::{blocking, runtime, spawn_blocking, with_db};

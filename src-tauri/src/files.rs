// SPDX-License-Identifier: MPL-2.0
//! Files the app opens for the user: in their editor, in the file manager.

use std::path::Path;

use tauri::AppHandle;
use tauri_plugin_opener::OpenerExt;

pub(crate) use soundfolk_core::files::{save_download, ExportedFile};

use crate::error::{AppError, AppResult};

/// Opens a file in the user's editor, or a folder in the file manager.
pub(crate) fn open_path(app: &AppHandle, path: &Path) -> AppResult<()> {
    app.opener()
        .open_path(path.display().to_string(), None::<&str>)
        .map_err(|e| AppError::from(format!("could not open {}: {e}", path.display())))
}

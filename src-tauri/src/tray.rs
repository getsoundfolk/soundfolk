// SPDX-License-Identifier: MPL-2.0
//! Notification area icon. What its menu shows and does is in `soundfolk_core::tray`.
//!
//! Two backends, because a click on the icon never reaches the app on Linux otherwise: Tauri's
//! icon goes through libappindicator, which declares the item a menu and nothing else
//! (`ItemIsMenu`), so every click opens the menu and no `TrayIconEvent` ever fires. On Linux, the
//! core speaks StatusNotifierItem itself. Windows and macOS keep Tauri's icon.

pub use imp::*;

#[cfg(target_os = "linux")]
mod imp {
    use soundfolk_core::tray::icon::{self, Rgba};

    use crate::App;

    pub fn init(app: &tauri::App, services: &App) -> tauri::Result<()> {
        let image = app.default_window_icon().map(|image| Rgba {
            pixels: image.rgba(),
            width: image.width(),
            height: image.height(),
        });
        icon::start(services, image);
        Ok(())
    }
}

#[cfg(not(target_os = "linux"))]
mod imp {
    use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
    use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
    use tauri::{AppHandle, Manager, Wry};

    use soundfolk_core::tray::{entries, run};

    use crate::App;

    /// The menu's items, by id, to change their label and greying.
    struct Items(Vec<(&'static str, MenuItem<Wry>)>);

    pub fn init(app: &tauri::App, services: &App) -> tauri::Result<()> {
        let menu = Menu::new(app)?;
        let mut items = Vec::new();
        for entry in entries(services.menu().state()) {
            match entry {
                Some(entry) => {
                    let item =
                        MenuItem::with_id(app, entry.id, entry.label, entry.enabled, None::<&str>)?;
                    menu.append(&item)?;
                    items.push((entry.id, item));
                }
                None => menu.append(&PredefinedMenuItem::separator(app)?)?,
            }
        }
        let mut tray = TrayIconBuilder::with_id("main")
            .tooltip("Soundfolk")
            .menu(&menu)
            // The menu on a right click only: a left click shows or hides the window
            .show_menu_on_left_click(false)
            .on_menu_event(|app, event| run(&app.state::<App>(), event.id.as_ref()))
            .on_tray_icon_event(|tray, event| {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } = event
                {
                    crate::windows::toggle_window(tray.app_handle());
                }
            });
        if let Some(icon) = app.default_window_icon() {
            tray = tray.icon(icon.clone());
        }
        tray.build(app)?;
        app.manage(Items(items));
        Ok(())
    }

    /// Sets every label and greying again.
    pub fn refresh(app: &AppHandle) {
        let (Some(items), Some(services)) = (app.try_state::<Items>(), app.try_state::<App>())
        else {
            return;
        };
        for entry in entries(services.menu().state()).into_iter().flatten() {
            let Some((_, item)) = items.0.iter().find(|(id, _)| *id == entry.id) else {
                continue;
            };
            if let Err(e) = item
                .set_text(entry.label)
                .and_then(|()| item.set_enabled(entry.enabled))
            {
                tracing::debug!("tray: {} not updated: {e}", entry.id);
            }
        }
    }
}

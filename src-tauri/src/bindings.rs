// SPDX-License-Identifier: MPL-2.0
//! The commands the window can call, and the TypeScript bindings generated from them
//! (`src/lib/bindings.ts`): the types the front end uses are the Rust ones, never written by hand.
//!
//! The `bindings` test writes the file again; it fails when the file changed, so a stale copy does
//! not get past the CI. Run `cargo test bindings` after changing a command or a type it carries.

use tauri_specta::{collect_commands, Builder, ErrorHandlingMode};

use crate::*;

/// Every command, for the invoke handler and the bindings. `collect_commands!` takes no `#[cfg]`:
/// the desktop-only ones come as extra tokens.
macro_rules! commands {
    ($($extra:tt)*) => {
        collect_commands![
            commands::play_stream,
            commands::stop_stream,
            commands::pause_stream,
            commands::resume_stream,
            commands::sound::set_volume,
            commands::sound::get_volume,
            commands::sound::save_volume,
            commands::get_player_state,
            commands::get_now_playing,
            commands::get_current_station,
            commands::add_favorite,
            commands::remove_favorite,
            commands::list_favorites,
            commands::reorder_favorites,
            commands::get_listening_history,
            commands::get_history_summary,
            commands::clear_listening_history,
            commands::export_history,
            commands::like_track,
            commands::unlike_track,
            commands::list_likes,
            commands::get_stats,
            commands::get_track_identification,
            commands::get_cover_sources,
            commands::set_cover_sources,
            commands::get_cover,
            commands::set_track_identification,
            commands::search_stations,
            commands::get_station,
            commands::surprise_candidates,
            commands::resolve_station,
            commands::get_click_counting,
            commands::set_click_counting,
            commands::get_web_titles,
            commands::set_web_titles,
            commands::get_autostart,
            commands::set_autostart,
            commands::sound::get_track_notifications,
            commands::sound::set_track_notifications,
            commands::sound::get_constant_volume,
            commands::sound::set_constant_volume,
            commands::sound::get_level_adjustment,
            commands::sound::get_muted,
            commands::sound::set_muted,
            commands::get_title_status,
            commands::reload_recipes,
            commands::test_recipe,
            commands::edit_recipe,
            commands::share_recipe,
            commands::get_local_recipes,
            commands::open_recipes_folder,
            commands::get_track_services,
            commands::set_track_services,
            commands::get_custom_track_services,
            commands::set_custom_track_services,
            commands::add_personal_station,
            commands::list_personal_stations,
            commands::remove_personal_station,
            commands::get_station_names,
            commands::set_station_name,
            commands::get_station_logo,
            commands::set_station_logo,
            commands::lists::get_donation_link,
            commands::lists::get_curated_lists,
            commands::lists::get_lists_for_station,
            commands::lists::get_curated_list_stations,
            commands::lists::export_curated_list,
            commands::lists::get_favorite_lists,
            commands::lists::set_favorite_list,
            commands::lists::export_my_list,
            commands::lists::refresh_curated_lists,
            commands::share::read_share_link,
            commands::share::make_share_link,
            commands::share::get_share_name,
            commands::share::set_share_name,
            commands::share::take_opened_link,
            commands::share::catalog_station_for_stream,
            mini::open_mini_player,
            mini::close_mini_player,
            mini::set_mini_compact,
            mini::switch_favorite,
            windows::remember_theme,
            $($extra)*
        ]
    };
}

pub fn builder() -> Builder<tauri::Wry> {
    #[cfg(desktop)]
    let commands = commands!(
        updates::get_update_check,
        updates::set_update_check,
        updates::get_update,
        updates::install_update,
        updates::skip_update
    );
    #[cfg(not(desktop))]
    let commands = commands!();
    Builder::new()
        .commands(commands)
        // A failed command rejects its promise with an `AppError`, as `invoke` does.
        .error_handling(ErrorHandlingMode::Throw)
        // Database ids and counts are `i64` and `usize`: far below 2^53, a JavaScript number holds
        // them exactly.
        .dangerously_cast_bigints_to_number()
        // One type per Rust type, not one per direction.
        .disable_serde_phases()
        .typ::<events::EventPayloads>()
        .typ::<error::AppError>()
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../src/lib/bindings.ts");

    /// The bindings as generated now.
    fn generated(name: &str) -> String {
        let path = std::env::temp_dir().join(format!("soundfolk-{name}-{}.ts", std::process::id()));
        builder()
            .export(
                specta_typescript::Typescript::default().header(
                    "// SPDX-License-Identifier: MPL-2.0\n\
                     // Generated by `cargo test bindings` (src-tauri/src/bindings.rs): do not edit.",
                ),
                &path,
            )
            .expect("TypeScript bindings not written");
        let text = std::fs::read_to_string(&path).expect("bindings not read back");
        let _ = std::fs::remove_file(&path);
        text
    }

    /// Writes `src/lib/bindings.ts` when it is not up to date, and fails then.
    #[test]
    fn bindings() {
        let now = generated("bindings");
        let committed = std::fs::read_to_string(PATH).unwrap_or_default();
        // Git may check the file out with CRLF line ends on Windows.
        if committed.replace("\r\n", "\n") != now {
            std::fs::write(PATH, &now).expect("bindings.ts not written");
            panic!("src/lib/bindings.ts was out of date: written again, commit it");
        }
    }
}

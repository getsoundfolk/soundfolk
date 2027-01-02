// SPDX-License-Identifier: MPL-2.0
//! Gathers the Svelte app's style sheets into one, for the components drawn here with the same
//! classes: `.root` of `StationRow.module.css` becomes `.StationRow-root`.

use std::path::Path;

#[path = "src/scope.rs"]
mod scope;

const MODULES: [&str; 16] = [
    "AddStationForm",
    "ClickNotice",
    "HistoryPanel",
    "ListRow",
    "ListScreen",
    "MiniPlayer",
    "OrderedSources",
    "PlayerControls",
    "RecipeNotice",
    "SettingsPage",
    "StationBrowser",
    "StationRow",
    "StationSheet",
    // After the sheet it narrows.
    "SharePanel",
    "StatsPanel",
    "TrackMenu",
];

fn main() {
    let src = Path::new(&std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo")).join("../src");
    let read = |path: &str| {
        let path = src.join(path);
        println!("cargo:rerun-if-changed={}", path.display());
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    };
    // Dioxus draws inside the page: the theme (`data-theme`) is on its first element, not on <html>.
    let mut css = read("app.css").replace(":root", ".app");
    for module in MODULES {
        let sheet = read(&format!("lib/components/{module}.module.css"));
        css.push_str(&scope::scoped(module, &sheet));
    }
    // Last: it adapts the sheets above to Blitz.
    css.push_str(&read("../src-blitz/src/ui/blitz.css"));
    let out = Path::new(&std::env::var("OUT_DIR").expect("set by cargo")).join("app.css");
    std::fs::write(out, scope::with_focus_visible(&css)).expect("write app.css");
}

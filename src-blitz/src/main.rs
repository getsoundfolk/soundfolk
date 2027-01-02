// SPDX-License-Identifier: MPL-2.0
//! Soundfolk drawn by Blitz: the services of the Tauri app (`soundfolk-core`) under an interface in
//! Dioxus, without a web view. Experimental. Its data is kept apart from the real app's.

mod autostart;
mod folders;
mod host;
mod icons;
mod instance;
mod mini;
mod player;
#[cfg(test)]
mod scope;
mod shell;
mod ui;

use std::error::Error;

use shell::{Pages, Request, Shell, Which};
use soundfolk_core::{share, startup};
use tracing_subscriber::EnvFilter;

/// Starts in the notification area, without a window.
const HIDDEN_ARG: &str = "--hidden";

fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("soundfolk_blitz=info,soundfolk_core=info")),
        )
        .init();
    let paths = folders::paths();
    let data = paths
        .data
        .clone()
        .ok_or("no home folder to keep the data in")?;
    std::fs::create_dir_all(&data)?;
    let link = std::env::args().skip(1).find(|arg| arg.contains("://"));
    let Some(instance) = instance::claim(&data, link.as_deref())? else {
        tracing::info!("already running: its window opens");
        return Ok(());
    };

    let hidden = std::env::args().skip(1).any(|arg| arg == HIDDEN_ARG);
    let pages = Pages {
        main: ui::app,
        mini: ui::mini::app,
    };
    // A link opens in the main window.
    let first = match &link {
        Some(_) => Some(Which::Main),
        None => (!hidden).then_some(Which::Last),
    };
    let (shell, requests) = Shell::new(pages, first);
    let view = player::new_view();
    let host = host::BlitzHost::new(requests.clone(), view.clone(), shell.window_state());
    let app = startup::open(Box::new(host), paths)?;
    player::start(&app, view)?;
    // Kept for the window, which takes it once it is there. Only `soundfolk://` links are.
    if let Some(link) = link {
        share::opened(&app, &link);
    }
    let launched = app.clone();
    instance.listen(move |link| {
        let opened = link.is_some_and(|link| share::opened(&launched, &link));
        let which = if opened { Which::Main } else { Which::Last };
        requests.send(Request::Open(which));
    });
    shell.run(&app)?;
    startup::end(&app);
    Ok(())
}

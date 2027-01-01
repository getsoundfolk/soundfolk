// SPDX-License-Identifier: MPL-2.0
//! Soundfolk drawn by Blitz: the services of the Tauri app (`soundfolk-core`) under an interface in
//! Dioxus, without a web view. Experimental. Its data is kept apart from the real app's.

mod folders;
mod host;
mod icons;
mod instance;
mod player;
#[cfg(test)]
mod scope;
mod shell;
mod ui;

use std::error::Error;

use soundfolk_core::startup;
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
    let Some(instance) = instance::claim(&data)? else {
        tracing::info!("already running: its window opens");
        return Ok(());
    };

    let hidden = std::env::args().skip(1).any(|arg| arg == HIDDEN_ARG);
    let (shell, requests) = shell::Shell::new(ui::app, hidden);
    let view = player::new_view();
    let host = host::BlitzHost::new(requests.clone(), view.clone(), shell.window_state());
    let app = startup::open(Box::new(host), paths)?;
    player::start(&app, view)?;
    instance.listen(move || requests.send(shell::Request::Open));
    shell.run(&app)?;
    startup::end(&app);
    Ok(())
}

// SPDX-License-Identifier: MPL-2.0
//! Where the app keeps its files, as the XDG base directories say.

use std::path::{Path, PathBuf};

use soundfolk_core::app::Paths;

/// Name of the app's folders, never the one of the real app.
const FOLDER: &str = "soundfolk-blitz";

pub fn paths() -> Paths {
    let absolute = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    };
    let home = absolute("HOME");
    let base = |variable, default| {
        absolute(variable).or_else(|| home.as_ref().map(|home| home.join(default)))
    };
    let config = base("XDG_CONFIG_HOME", ".config");
    let downloads = home.as_ref().map(|home| {
        config
            .as_ref()
            // No such file: the desktop did not set its folders up.
            .and_then(|dir| std::fs::read_to_string(dir.join("user-dirs.dirs")).ok())
            .and_then(|dirs| download_dir(&dirs, home))
            .unwrap_or_else(|| home.clone())
    });
    Paths {
        config: config.map(|dir| dir.join(FOLDER)),
        data: base("XDG_DATA_HOME", ".local/share").map(|dir| dir.join(FOLDER)),
        cache: base("XDG_CACHE_HOME", ".cache").map(|dir| dir.join(FOLDER)),
        downloads,
    }
}

/// The Downloads folder in `user-dirs.dirs`, whose paths are absolute or start with `$HOME/`.
fn download_dir(dirs: &str, home: &Path) -> Option<PathBuf> {
    let value = dirs
        .lines()
        .find_map(|line| line.trim().strip_prefix("XDG_DOWNLOAD_DIR="))?
        .trim_matches('"');
    match value.strip_prefix("$HOME/") {
        Some(inside) => Some(home.join(inside)),
        None => Some(PathBuf::from(value)).filter(|path| path.is_absolute()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downloads_go_where_the_desktop_says() {
        let found = |dirs| download_dir(dirs, Path::new("/home/me"));
        assert_eq!(
            found(
                "# comment\nXDG_MUSIC_DIR=\"$HOME/Music\"\nXDG_DOWNLOAD_DIR=\"$HOME/Téléchargements\"\n"
            ),
            Some("/home/me/Téléchargements".into())
        );
        assert_eq!(
            found("XDG_DOWNLOAD_DIR=\"/data/in\""),
            Some("/data/in".into())
        );
        assert_eq!(found("XDG_DOWNLOAD_DIR=\"in\""), None);
        assert_eq!(found(""), None);
    }
}

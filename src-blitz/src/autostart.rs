// SPDX-License-Identifier: MPL-2.0
//! Launch at login: a file in the desktop's `autostart` folder, read each time rather than kept in
//! the database, since the desktop's own settings remove it too.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use soundfolk_core::error::{AppResult, IoContext};

use crate::HIDDEN_ARG;

/// The file that launches this app at login, in `config` (`~/.config`).
pub fn file(config: &Path) -> PathBuf {
    config.join("autostart/soundfolk-blitz.desktop")
}

/// Launches `program` at login, hidden, or no longer does.
pub fn set(file: &Path, program: &str, enabled: bool) -> AppResult<()> {
    if !enabled {
        return match std::fs::remove_file(file) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e).at(file),
            _ => Ok(()),
        };
    }
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder).at(folder)?;
    }
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName=Soundfolk (Blitz)\n\
         Exec={} {HIDDEN_ARG}\nStartupNotify=false\nTerminal=false\n",
        quoted(program)
    );
    std::fs::write(file, entry).at(file)
}

/// A program's path in an `Exec` line: quoted for the command line, then escaped as any text of the
/// file (Desktop Entry Specification, "The Exec key").
fn quoted(program: &str) -> String {
    let mut quoted = String::from('"');
    for c in program.chars() {
        match c {
            '\\' => quoted.push_str(r"\\\\"),
            '"' | '`' | '$' => quoted.extend(['\\', '\\', c]),
            '%' => quoted.push_str("%%"),
            _ => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_quoted_as_the_desktop_reads_it() {
        assert_eq!(quoted("/opt/a b/app"), r#""/opt/a b/app""#);
        // Escaped once for the command line, once more for the file, and `%` starts a field code.
        assert_eq!(quoted(r#"/a"$\%"#), r#""/a\\"\\$\\\\%%""#);
    }

    #[test]
    fn launch_at_login_is_the_file_itself() {
        let config = std::env::temp_dir().join(format!("soundfolk-login-{}", std::process::id()));
        let file = file(&config);
        assert!(!file.exists());
        // Off already: nothing to remove.
        set(&file, "/opt/app", false).unwrap();
        // The `autostart` folder is created, and an older path replaced.
        set(&file, "/old/app", true).unwrap();
        set(&file, "/opt/app", true).unwrap();
        let entry = std::fs::read_to_string(&file).unwrap();
        assert!(entry.starts_with("[Desktop Entry]\n"));
        assert!(entry.contains("\nExec=\"/opt/app\" --hidden\n"));
        set(&file, "/opt/app", false).unwrap();
        assert!(!file.exists());
        std::fs::remove_dir_all(&config).unwrap();
    }
}

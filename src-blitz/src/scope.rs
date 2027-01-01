// SPDX-License-Identifier: MPL-2.0
//! Class names of a CSS module made unique, as Vite does for the Svelte app. Used by `build.rs`.

/// Prefixes each class of `css` with `module`: `.root` becomes `.StationRow-root`. Comments are
/// dropped, and numbers (`.5rem`) left alone.
pub fn scoped(module: &str, css: &str) -> String {
    let mut out = String::with_capacity(css.len() * 2);
    let mut rest = css;
    while let Some(c) = rest.chars().next() {
        if rest.starts_with("/*") {
            rest = rest.find("*/").map_or("", |end| &rest[end + 2..]);
            continue;
        }
        out.push(c);
        rest = &rest[c.len_utf8()..];
        if c == '.' && rest.starts_with(|next: char| next.is_ascii_alphabetic() || next == '_') {
            out.push_str(module);
            out.push('-');
        }
    }
    out
}

/// Blitz never matches `:focus-visible`: it becomes what it means, the focus of a text field, or any
/// focus while the keyboard is in use (`data-keyboard`, which `shell` keeps).
pub fn with_focus_visible(css: &str) -> String {
    css.replace(
        ":focus-visible",
        ":focus:is(input, [data-keyboard='true'] *)",
    )
}

#[cfg(test)]
mod tests {
    use super::{scoped, with_focus_visible};

    #[test]
    fn the_keyboard_focus_is_spelled_out() {
        assert_eq!(
            with_focus_visible(".a:focus-visible, .b:focus { c: d }"),
            ".a:focus:is(input, [data-keyboard='true'] *), .b:focus { c: d }"
        );
    }

    #[test]
    fn classes_take_the_name_of_their_module() {
        assert_eq!(
            scoped(
                "Row",
                ".row:hover .icon[data-on='true'],\n.row.big { a: b }"
            ),
            ".Row-row:hover .Row-icon[data-on='true'],\n.Row-row.Row-big { a: b }"
        );
    }

    #[test]
    fn numbers_and_comments_are_not_classes() {
        assert_eq!(
            scoped("Row", "/* see .row */.a { gap: 0.5rem; top: -.25rem }"),
            ".Row-a { gap: 0.5rem; top: -.25rem }"
        );
    }
}

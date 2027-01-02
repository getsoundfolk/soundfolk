// SPDX-License-Identifier: MPL-2.0
//! What stations leave in their titles: HTML character references, invisible characters.

use unicode_normalization::UnicodeNormalization;

/// Some stations send titles escaped for HTML (`Chevauche&#769;e`, `Simon &amp; Garfunkel`).
/// Decodes numeric references and XML's five names, once; anything else stays as sent,
/// without its invisible characters ([`drop_invisible`]).
pub fn decode_references(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut decoded = false;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let reference = rest
            .find(';')
            .and_then(|end| Some((reference_char(&rest[1..end])?, end + 1)));
        let (c, len) = reference.unwrap_or(('&', 1));
        decoded |= reference.is_some();
        out.push(c);
        rest = &rest[len..];
    }
    out.push_str(rest);
    drop_invisible(&mut out);
    // A combining accent sent as a reference joins its letter: the same text as any other station's.
    if decoded {
        out.nfc().collect()
    } else {
        out
    }
}

/// Drops the characters that show nothing (a byte order mark before the title) and make it another
/// text for the searches and the history. Joiners stay: emoji and some scripts need them.
pub(crate) fn drop_invisible(text: &mut String) {
    text.retain(|c| {
        !matches!(c,
            '\u{00AD}' // soft hyphen
            | '\u{200B}' // zero-width space
            | '\u{200E}' | '\u{200F}' // left-to-right and right-to-left marks
            | '\u{202A}'..='\u{202E}' // bidirectional embeddings and overrides
            | '\u{2060}'..='\u{2064}' // word joiner, invisible operators
            | '\u{2066}'..='\u{2069}' // bidirectional isolates
            | '\u{FEFF}' // byte order mark
        )
    });
}

/// The character of a reference written without its `&` and `;`.
fn reference_char(name: &str) -> Option<char> {
    let Some(number) = name.strip_prefix('#') else {
        return match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => None,
        };
    };
    let (digits, radix) = match number.strip_prefix(['x', 'X']) {
        Some(hex) => (hex, 16),
        None => (number, 10),
    };
    // `from_str_radix` also takes a sign.
    if !digits.chars().all(|c| c.is_digit(radix)) {
        return None;
    }
    let c = char::from_u32(u32::from_str_radix(digits, radix).ok()?)?;
    (!c.is_control()).then_some(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_html_references() {
        // Sent by Beaub'FM: "e", then a combining acute accent.
        assert_eq!(
            decode_references("Turzi - Chevauche&#769;e"),
            "Turzi - Chevauch\u{e9}e"
        );
        assert_eq!(
            decode_references("Guns N&#039; Roses - Don&#x27;t Cry"),
            "Guns N' Roses - Don't Cry"
        );
        assert_eq!(
            decode_references("Simon &amp; Garfunkel - &quot;America&quot;"),
            "Simon & Garfunkel - \"America\""
        );
        // Decoded once only.
        assert_eq!(decode_references("A &amp;lt; B"), "A &lt; B");
        // Everything else stays as sent.
        for kept in [
            "Simon & Garfunkel - America",
            "R&B; Soul",
            "A &#; B",
            "A &#0; B",
            "A &#+65; B",
            "A &#xD800; B",
            "A &#99999999999; B",
            "A &#769",
        ] {
            assert_eq!(decode_references(kept), kept);
        }
    }

    #[test]
    fn drops_invisible_characters() {
        // Sent by Radio Grand Lac: a byte order mark before every title.
        assert_eq!(
            decode_references("\u{feff}Indochine - No Name"),
            "Indochine - No Name"
        );
        assert_eq!(
            decode_references("Moby\u{200b} - \u{200e}Porce\u{ad}lain&#xFEFF;"),
            "Moby - Porcelain"
        );
        assert_eq!(decode_references("\u{feff}"), "");
        // Joiners are part of emoji and of some scripts' spelling.
        for kept in [
            "Live \u{1f469}\u{200d}\u{1f3a4}",
            "\u{645}\u{6cc}\u{200c}\u{62e}",
        ] {
            assert_eq!(decode_references(kept), kept);
        }
    }
}

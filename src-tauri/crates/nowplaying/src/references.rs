// SPDX-License-Identifier: MPL-2.0
//! HTML character references left in titles that are not HTML.

use unicode_normalization::UnicodeNormalization;

/// Some stations send titles escaped for HTML (`Chevauche&#769;e`, `Simon &amp; Garfunkel`).
/// Decodes numeric references and XML's five names, once; anything else stays as sent.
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
    // A combining accent sent as a reference joins its letter: the same text as any other station's.
    if decoded {
        out.nfc().collect()
    } else {
        out
    }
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
}

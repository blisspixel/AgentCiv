//! Plain text that cannot move the cursor, recolor the screen or reorder itself.

/// Unicode format characters (general category Cf) that this client shows as escapes.
/// The list is explicit so the crate needs no Unicode table dependency. It covers the
/// soft hyphen, Arabic and Syriac format marks, zero width and directional marks, the
/// bidirectional embeddings, overrides and isolates, the byte order mark, interlinear
/// annotation marks, shorthand and musical format controls, and the tag block.
const FORMAT_RANGES: &[(u32, u32)] = &[
    (0x00AD, 0x00AD),
    (0x0600, 0x0605),
    (0x061C, 0x061C),
    (0x06DD, 0x06DD),
    (0x070F, 0x070F),
    (0x0890, 0x0891),
    (0x08E2, 0x08E2),
    (0x180E, 0x180E),
    (0x200B, 0x200F),
    (0x202A, 0x202E),
    (0x2060, 0x2064),
    (0x2066, 0x206F),
    (0xFEFF, 0xFEFF),
    (0xFFF9, 0xFFFB),
    (0x110BD, 0x110BD),
    (0x110CD, 0x110CD),
    (0x13430, 0x1343F),
    (0x1BCA0, 0x1BCA3),
    (0x1D173, 0x1D17A),
    (0xE0001, 0xE0001),
    (0xE0020, 0xE007F),
];

/// True for a control character (C0, DEL, C1), a format character from the list above, or
/// a line or paragraph separator.
pub fn is_hidden(character: char) -> bool {
    let code = character as u32;
    character.is_control()
        || code == 0x2028
        || code == 0x2029
        || FORMAT_RANGES
            .iter()
            .any(|&(first, last)| (first..=last).contains(&code))
}

/// Show hidden characters as visible backslash escapes. A line feed stays a line break
/// only when `multiline` is set; the renderer then prefixes every line.
pub fn plain(value: &str, multiline: bool) -> String {
    let mut out = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '\n' if multiline => out.push('\n'),
            '\n' => out.push_str("\\n"),
            '\t' if multiline => out.push_str("    "),
            '\t' => out.push(' '),
            other if is_hidden(other) => {
                let code = other as u32;
                if code < 0x100 {
                    out.push_str(&format!("\\x{code:02x}"));
                } else if code < 0x10000 {
                    out.push_str(&format!("\\u{code:04x}"));
                } else {
                    out.push_str(&format!("\\U{code:08x}"));
                }
            }
            other => out.push(other),
        }
    }
    out
}

/// A non-empty single line of at most `maximum` bytes with nothing hidden in it.
pub fn clean_line(value: &str, maximum: usize) -> bool {
    !value.is_empty() && value.len() <= maximum && plain(value, false) == value
}

/// Wrap one already-plain line to `width` columns, breaking at spaces where possible.
pub fn wrap(line: &str, width: usize) -> Vec<String> {
    let mut rows = Vec::new();
    let mut current = String::new();
    let mut count = 0;
    for word in line.split(' ') {
        let length = word.chars().count();
        if count > 0 && count + 1 + length > width {
            rows.push(std::mem::take(&mut current));
            count = 0;
        }
        if count > 0 {
            current.push(' ');
            count += 1;
        }
        let mut rest = word;
        while rest.chars().count() > width {
            let cut = rest
                .char_indices()
                .nth(width - count)
                .map_or(rest.len(), |(index, _)| index);
            current.push_str(&rest[..cut]);
            rows.push(std::mem::take(&mut current));
            count = 0;
            rest = &rest[cut..];
        }
        current.push_str(rest);
        count += rest.chars().count();
    }
    rows.push(current);
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hidden_characters_become_visible_escapes() {
        assert_eq!(plain("a\x1b[31mb", false), "a\\x1b[31mb");
        assert_eq!(plain("x\u{202e}y\u{200b}z", false), "x\\u202ey\\u200bz");
        assert_eq!(plain("t\u{e0041}", false), "t\\U000e0041");
        assert_eq!(plain("a\nb\tc", false), "a\\nb c");
        assert_eq!(plain("a\nb\tc", true), "a\nb    c");
        assert_eq!(plain("\u{2028}\u{9b}\r", true), "\\u2028\\x9b\\x0d");
        assert_eq!(
            plain("plain text, accents \u{e9}", true),
            "plain text, accents \u{e9}"
        );
    }

    #[test]
    fn clean_line_refuses_empty_long_and_hidden() {
        assert!(clean_line("agent:a", 16));
        assert!(!clean_line("", 16));
        assert!(!clean_line("0123456789abcdefg", 16));
        assert!(!clean_line("a\u{feff}", 16));
        assert!(!clean_line("a\nb", 16));
    }

    #[test]
    fn wrap_breaks_at_spaces_and_splits_long_words() {
        assert_eq!(wrap("one two three", 7), ["one two", "three"]);
        assert_eq!(wrap("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        assert_eq!(wrap("", 4), [""]);
        assert_eq!(wrap("ab cdefgh", 4), ["ab", "cdef", "gh"]);
    }
}

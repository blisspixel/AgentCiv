//! Untrusted peer-text markers and terminal-safe sanitizers.
//!
//! Wire records preserve exact UTF-8 bytes as received from a host. These helpers attach
//! explicit trust boundaries and escape C0/C1 controls or bidi/zero-width format marks when
//! presenting summaries in logs or structured tool outputs.

pub const OUTSIDE_SYSTEMS_NOT_GRANTED: &str = "not_granted";
pub const CONTENT_TRUST_UNTRUSTED: &str = "untrusted_peer_text";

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

const IGNORABLE_RANGES: &[(u32, u32)] = &[
    (0x034F, 0x034F),
    (0x115F, 0x1160),
    (0x17B4, 0x17B5),
    (0x180B, 0x180D),
    (0x3164, 0x3164),
    (0xFE00, 0xFE0F),
    (0xFFA0, 0xFFA0),
    (0xE0100, 0xE01EF),
];

fn in_ranges(code: u32, ranges: &[(u32, u32)]) -> bool {
    ranges
        .iter()
        .any(|&(start, end)| code >= start && code <= end)
}

/// True when `ch` is a hidden format or default-ignorable code point that could spoof names
/// or reorder displayed text.
pub fn is_hidden_or_control(ch: char) -> bool {
    let code = ch as u32;
    ch.is_control() || in_ranges(code, FORMAT_RANGES) || in_ranges(code, IGNORABLE_RANGES)
}

/// True when `text` is non-empty, within `max_bytes`, and contains no hidden or control characters.
pub fn clean_single_line(text: &str, max_bytes: usize) -> bool {
    !text.is_empty() && text.len() <= max_bytes && !text.chars().any(is_hidden_or_control)
}

/// Escape control, ANSI, and hidden format characters so untrusted strings are safe to display.
///
/// When `multiline` is true, `\n` is preserved and `\t` becomes four spaces.
pub fn escape_controls(text: &str, multiline: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if multiline && ch == '\n' {
            out.push('\n');
        } else if multiline && ch == '\t' {
            out.push_str("    ");
        } else if is_hidden_or_control(ch) {
            out.push_str(&format!("\\u{:04x}", ch as u32));
        } else {
            out.push(ch);
        }
    }
    out
}

//! The one sanitizer for board text. Nothing it returns can move the cursor, recolor the
//! screen, set the clipboard, open a link or reorder itself.
//!
//! Two forms, for two kinds of string:
//!
//! - Post text ([`sanitize`], or [`plain`] with `multiline`): every terminal escape
//!   sequence (CSI, OSC such as OSC 52, DCS, SOS, PM, APC, and the short ESC forms) and
//!   every other C0 and C1 control and DEL is removed. A line feed is kept and a tab
//!   becomes four spaces. Bidirectional embeddings, overrides, isolates and marks are
//!   shown as visible escapes such as `\u202e`, and so are zero-width characters, except
//!   a zero-width joiner between two emoji. Every change is counted, so the reader is told.
//! - Names, ids and labels ([`plain`] without `multiline`): nothing is removed. Every
//!   hidden or control character, a line feed included, is shown as a visible escape,
//!   so two names that differ only by a hidden character never look the same.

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

/// Default-ignorable characters that are not format characters but draw nothing, so a
/// name holding one can look exactly like a name without it: the combining grapheme
/// joiner, the Hangul fillers, the Khmer inherent vowels, the Mongolian free variation
/// selectors, the variation selectors and the variation selector supplement. In post
/// text a text or emoji presentation selector (U+FE0E, U+FE0F) after an emoji is kept.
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

/// Characters outside the emoji blocks that take an emoji presentation selector: the
/// copyright, registered and trade marks, a few punctuation and arrow forms, and the
/// ideographic marks used as emoji.
const EMOJI_BASES: &[(u32, u32)] = &[
    (0x00A9, 0x00A9),
    (0x00AE, 0x00AE),
    (0x203C, 0x203C),
    (0x2049, 0x2049),
    (0x2122, 0x2122),
    (0x2139, 0x2139),
    (0x2194, 0x21AA),
    (0x24C2, 0x24C2),
    (0x25AA, 0x25FE),
    (0x3030, 0x3030),
    (0x303D, 0x303D),
    (0x3297, 0x3297),
    (0x3299, 0x3299),
];

const COMBINING_KEYCAP: char = '\u{20e3}';
const VARIATION_SELECTOR_15: char = '\u{fe0e}';

/// Bidirectional controls: the Arabic letter mark, the left-to-right and right-to-left
/// marks, the embeddings and overrides, and the isolates.
const BIDI_RANGES: &[(u32, u32)] = &[
    (0x061C, 0x061C),
    (0x200E, 0x200F),
    (0x202A, 0x202E),
    (0x2066, 0x2069),
];

/// Characters that take no width: the Mongolian vowel separator, zero width space,
/// non-joiner and joiner, the word joiner and the byte order mark.
const ZERO_WIDTH: &[u32] = &[0x180E, 0x200B, 0x200C, 0x200D, 0x2060, 0xFEFF];

/// Blocks where emoji live, for keeping a zero-width joiner inside an emoji sequence.
const EMOJI_RANGES: &[(u32, u32)] = &[
    (0x2300, 0x23FF),
    (0x2600, 0x27BF),
    (0x2B00, 0x2BFF),
    (0x1F000, 0x1FAFF),
];

const ZERO_WIDTH_JOINER: char = '\u{200d}';
const VARIATION_SELECTOR_16: char = '\u{fe0f}';

fn within(ranges: &[(u32, u32)], character: char) -> bool {
    let code = character as u32;
    ranges
        .iter()
        .any(|&(first, last)| (first..=last).contains(&code))
}

/// True for a control character (C0, DEL, C1), a format or default-ignorable character
/// from the lists above, or a line or paragraph separator.
pub fn is_hidden(character: char) -> bool {
    let code = character as u32;
    character.is_control()
        || code == 0x2028
        || code == 0x2029
        || within(FORMAT_RANGES, character)
        || within(IGNORABLE_RANGES, character)
}

pub fn is_bidi(character: char) -> bool {
    within(BIDI_RANGES, character)
}

pub fn is_zero_width(character: char) -> bool {
    ZERO_WIDTH.contains(&(character as u32))
}

fn is_emoji(character: char) -> bool {
    within(EMOJI_RANGES, character)
}

fn escape(out: &mut String, character: char) {
    let code = character as u32;
    if code < 0x100 {
        out.push_str(&format!("\\x{code:02x}"));
    } else if code < 0x10000 {
        out.push_str(&format!("\\u{code:04x}"));
    } else {
        out.push_str(&format!("\\U{code:08x}"));
    }
}

/// Post text after the sanitizer, with a count of everything it changed.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Cleaned {
    pub text: String,
    /// Terminal escape sequences removed whole (CSI, OSC, DCS, SOS, PM, APC, short ESC).
    pub sequences_removed: usize,
    /// Other control characters removed (C0 except line feed and tab, DEL, C1).
    pub controls_removed: usize,
    /// Bidirectional controls shown as visible escapes.
    pub bidi_shown: usize,
    /// Zero-width characters shown as visible escapes.
    pub zero_width_shown: usize,
    /// Other invisible formatting characters shown as visible escapes.
    pub other_shown: usize,
}

impl Cleaned {
    /// True when anything was removed or shown as an escape. Expanded tabs do not count.
    pub fn changed(&self) -> bool {
        self.sequences_removed
            + self.controls_removed
            + self.bidi_shown
            + self.zero_width_shown
            + self.other_shown
            > 0
    }
}

type Chars<'a> = std::iter::Peekable<std::str::Chars<'a>>;

/// After a CSI introducer: parameter and intermediate bytes, then one final byte.
fn skip_csi(chars: &mut Chars) {
    while let Some(&next) = chars.peek() {
        match next as u32 {
            0x20..=0x3F => {
                chars.next();
            }
            0x40..=0x7E => {
                chars.next();
                return;
            }
            _ => return,
        }
    }
}

/// After a string introducer (OSC, DCS, SOS, PM, APC): everything up to BEL, ST (ESC
/// backslash) or C1 ST. An unterminated string removes only its introducer, so text a
/// terminal would have swallowed is still shown to the reader.
fn skip_string(chars: &mut Chars) {
    let mut ahead = chars.clone();
    let mut taken = 0;
    while let Some(next) = ahead.next() {
        taken += 1;
        let end = match next {
            '\u{7}' | '\u{9c}' => true,
            '\u{1b}' if ahead.peek() == Some(&'\\') => {
                taken += 1;
                true
            }
            _ => false,
        };
        if end {
            for _ in 0..taken {
                chars.next();
            }
            return;
        }
    }
}

/// After ESC: the rest of one escape sequence.
fn skip_escape(chars: &mut Chars) {
    match chars.peek().copied() {
        Some('[') => {
            chars.next();
            skip_csi(chars);
        }
        Some(']' | 'P' | 'X' | '^' | '_') => {
            chars.next();
            skip_string(chars);
        }
        Some(next) if (0x20..=0x2F).contains(&(next as u32)) => {
            while chars
                .peek()
                .is_some_and(|c| (0x20..=0x2F).contains(&(*c as u32)))
            {
                chars.next();
            }
            if chars
                .peek()
                .is_some_and(|c| (0x30..=0x7E).contains(&(*c as u32)))
            {
                chars.next();
            }
        }
        Some(next) if (0x30..=0x7E).contains(&(next as u32)) => {
            chars.next();
        }
        _ => {}
    }
}

/// Sanitize post text. See the module notes for exactly what changes.
pub fn sanitize(value: &str) -> Cleaned {
    let mut cleaned = Cleaned {
        text: String::with_capacity(value.len()),
        ..Cleaned::default()
    };
    let mut chars = value.chars().peekable();
    let mut previous: Option<char> = None;
    while let Some(character) = chars.next() {
        let mut kept = None;
        match character {
            '\n' => {
                cleaned.text.push('\n');
                kept = Some('\n');
            }
            '\t' => {
                cleaned.text.push_str("    ");
                kept = Some(' ');
            }
            '\u{1b}' => {
                cleaned.sequences_removed += 1;
                skip_escape(&mut chars);
            }
            '\u{9b}' => {
                cleaned.sequences_removed += 1;
                skip_csi(&mut chars);
            }
            '\u{90}' | '\u{98}' | '\u{9d}' | '\u{9e}' | '\u{9f}' => {
                cleaned.sequences_removed += 1;
                skip_string(&mut chars);
            }
            other if other.is_control() => cleaned.controls_removed += 1,
            VARIATION_SELECTOR_15 | VARIATION_SELECTOR_16
                if previous.is_some_and(|c| is_emoji(c) || within(EMOJI_BASES, c))
                    || (previous.is_some_and(|c| c.is_ascii_digit() || c == '#' || c == '*')
                        && chars.peek() == Some(&COMBINING_KEYCAP)) =>
            {
                cleaned.text.push(character);
                kept = Some(character);
            }
            ZERO_WIDTH_JOINER
                if previous.is_some_and(|c| is_emoji(c) || c == VARIATION_SELECTOR_16)
                    && chars.peek().is_some_and(|c| is_emoji(*c)) =>
            {
                cleaned.text.push(ZERO_WIDTH_JOINER);
                kept = Some(ZERO_WIDTH_JOINER);
            }
            other if is_bidi(other) => {
                cleaned.bidi_shown += 1;
                escape(&mut cleaned.text, other);
            }
            other if is_zero_width(other) => {
                cleaned.zero_width_shown += 1;
                escape(&mut cleaned.text, other);
            }
            other if is_hidden(other) => {
                cleaned.other_shown += 1;
                escape(&mut cleaned.text, other);
            }
            other => {
                cleaned.text.push(other);
                kept = Some(other);
            }
        }
        previous = kept;
    }
    cleaned
}

/// Make a string safe to print. With `multiline` this is [`sanitize`] for post text.
/// Without it, for names, ids and labels, every hidden character is shown as a visible
/// escape, a line feed as `\n` and a tab as one space.
pub fn plain(value: &str, multiline: bool) -> String {
    if multiline {
        return sanitize(value).text;
    }
    let mut out = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '\n' => out.push_str("\\n"),
            '\t' => out.push(' '),
            other if is_hidden(other) => escape(&mut out, other),
            other => out.push(other),
        }
    }
    out
}

/// A non-empty single line of at most `maximum` bytes with nothing hidden in it.
pub fn clean_line(value: &str, maximum: usize) -> bool {
    !value.is_empty() && value.len() <= maximum && plain(value, false) == value
}

/// Terminal columns one character takes after `previous`: two for wide and fullwidth
/// characters, none for combining marks and other zero-width characters, and one more
/// for an emoji presentation selector after a narrow character, which a terminal may draw
/// two columns wide. Counting a character wider than a terminal draws it only makes a row
/// shorter. East Asian ambiguous-width characters count as one column, as ratatui counts
/// them.
fn char_columns(previous: Option<char>, character: char) -> usize {
    use unicode_width::UnicodeWidthChar;
    if character == VARIATION_SELECTOR_16 {
        return usize::from(previous.is_some_and(|c| c.width().unwrap_or(0) == 1));
    }
    character.width().unwrap_or(0)
}

/// Terminal columns an already plain line takes, as [`wrap`] and [`shorten`] count them.
pub fn columns(value: &str) -> usize {
    let mut previous = None;
    let mut total = 0;
    for character in value.chars() {
        total += char_columns(previous, character);
        previous = Some(character);
    }
    total
}

/// The longest start of `value` that fits in `maximum` columns, as a byte index. Zero-width
/// characters stay with the character before them.
fn fit(value: &str, maximum: usize) -> usize {
    let mut previous = None;
    let mut used = 0;
    for (index, character) in value.char_indices() {
        let width = char_columns(previous, character);
        if used + width > maximum {
            return index;
        }
        used += width;
        previous = Some(character);
    }
    value.len()
}

/// At most `maximum` terminal columns of an already plain line, marked when cut.
pub fn shorten(value: &str, maximum: usize) -> String {
    if columns(value) <= maximum {
        return value.to_owned();
    }
    let mut out = value[..fit(value, maximum.saturating_sub(3))].to_owned();
    out.push_str("...");
    out
}

/// A link found in post text. It is never fetched or opened.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Link {
    /// The link as written, after the sanitizer.
    pub shown: String,
    /// The host in ASCII, international names in their punycode (`xn--`) form. `None`
    /// when the link is not a usable address.
    pub host_ascii: Option<String>,
    /// True when the host as written is not plain ASCII, or is already punycode.
    pub international: bool,
}

pub const MAX_LINKS: usize = 16;

/// Links (`http://` and `https://`, any case) in already sanitized text, at most
/// [`MAX_LINKS`].
pub fn links(text: &str) -> Vec<Link> {
    let mut found = Vec::new();
    for word in text.split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '`')) {
        if found.len() == MAX_LINKS {
            break;
        }
        let lower = word.to_ascii_lowercase();
        let Some(start) = lower.find("http://").or_else(|| lower.find("https://")) else {
            continue;
        };
        let candidate =
            word[start..].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '}', '\'']);
        if candidate.len() <= "https://".len() {
            continue;
        }
        let host_written = candidate
            .split_once("://")
            .map(|(_, rest)| {
                rest.split(['/', '?', '#'])
                    .next()
                    .unwrap_or_default()
                    .rsplit('@')
                    .next()
                    .unwrap_or_default()
            })
            .unwrap_or_default();
        let host_ascii = url::Url::parse(candidate)
            .ok()
            .and_then(|url| url.host_str().map(str::to_owned));
        let international = !host_written.is_ascii()
            || host_written.to_ascii_lowercase().contains("xn--")
            || host_ascii
                .as_deref()
                .is_some_and(|host| host.contains("xn--"));
        found.push(Link {
            shown: candidate.to_owned(),
            host_ascii,
            international,
        });
    }
    found
}

/// Wrap one already-plain line to `width` terminal columns, breaking at spaces where
/// possible. A word wider than a row is split between characters, never inside one, and a
/// zero-width character stays on the row of the character before it.
pub fn wrap(line: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let mut rows = Vec::new();
    let mut current = String::new();
    let mut count = 0;
    for word in line.split(' ') {
        let length = columns(word);
        if count > 0 && count + 1 + length > width {
            rows.push(std::mem::take(&mut current));
            count = 0;
        }
        if count > 0 {
            current.push(' ');
            count += 1;
        }
        let mut rest = word;
        while count + columns(rest) > width {
            let mut cut = fit(rest, width - count);
            if cut == 0 && count == 0 {
                // Nothing fits on an empty row only when a wide character is wider than
                // the row; it goes on a row of its own rather than looping forever.
                cut = rest.chars().next().map_or(rest.len(), char::len_utf8);
                if cut == rest.len() {
                    break;
                }
            }
            current.push_str(&rest[..cut]);
            rows.push(std::mem::take(&mut current));
            count = 0;
            rest = &rest[cut..];
        }
        count += columns(rest);
        current.push_str(rest);
    }
    rows.push(current);
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_show_hidden_characters_as_visible_escapes() {
        assert_eq!(plain("a\x1b[31mb", false), "a\\x1b[31mb");
        assert_eq!(plain("x\u{202e}y\u{200b}z", false), "x\\u202ey\\u200bz");
        assert_eq!(plain("t\u{e0041}", false), "t\\U000e0041");
        assert_eq!(plain("a\nb\tc", false), "a\\nb c");
        assert_eq!(plain("\u{2028}\u{9b}\r", false), "\\u2028\\x9b\\x0d");
        // A joiner in a name is shown, even between emoji.
        assert_eq!(
            plain("\u{1f468}\u{200d}\u{1f469}", false),
            "\u{1f468}\\u200d\u{1f469}"
        );
    }

    #[test]
    fn post_text_loses_escape_sequences_and_controls() {
        let cleaned = sanitize("a\x1b[31mb\x1b[2J\x1b[0;1;4mc");
        assert_eq!(cleaned.text, "abc");
        assert_eq!(cleaned.sequences_removed, 3);
        // OSC 52 (set clipboard) with BEL, and OSC 8 (hyperlink) with ST.
        let osc =
            sanitize("x\x1b]52;c;cm0gLXJmIH4=\x07y\x1b]8;;https://e.example\x1b\\z\x1b]8;;\x1b\\");
        assert_eq!(osc.text, "xyz");
        assert_eq!(osc.sequences_removed, 3);
        // C1 CSI and C1 OSC ended by C1 ST, DCS, APC, a short ESC form and a charset pick.
        let c1 = sanitize("p\u{9b}0mq\u{9d}0;t\u{9c}r\x1bPdata\x1b\\s\x1b_apc\x07t\x1b7u\x1b(Bv");
        assert_eq!(c1.text, "pqrstuv");
        assert_eq!(c1.sequences_removed, 6);
        let controls = sanitize("one\r\ntwo\x08\x7f\u{85}\x00 three\tfour");
        assert_eq!(controls.text, "one\ntwo three    four");
        assert_eq!(controls.controls_removed, 5);
        assert!(controls.changed());
        // A trailing ESC, and an unterminated OSC that keeps the text after it.
        assert_eq!(sanitize("end\x1b").text, "end");
        assert_eq!(sanitize("a\x1b]0;still shown").text, "a0;still shown");
        assert_eq!(sanitize("csi\x1b[12").text, "csi");
        assert!(!sanitize("plain text, accents \u{e9}\n").changed());
        assert_eq!(plain("a\nb\tc", true), "a\nb    c");
    }

    #[test]
    fn bidi_and_zero_width_are_shown_and_counted_but_emoji_joiners_stay() {
        let cleaned = sanitize("x\u{202e}y\u{2066}z\u{2069}\u{200f}");
        assert_eq!(cleaned.text, "x\\u202ey\\u2066z\\u2069\\u200f");
        assert_eq!(cleaned.bidi_shown, 4);
        let hidden = sanitize("pay\u{200b}pal\u{feff}\u{2060}\u{200c}");
        assert_eq!(hidden.text, "pay\\u200bpal\\ufeff\\u2060\\u200c");
        assert_eq!(hidden.zero_width_shown, 4);
        // Man, joiner, woman; heart, variation selector, joiner, fire.
        let family = "\u{1f468}\u{200d}\u{1f469}";
        let heart = "\u{2764}\u{fe0f}\u{200d}\u{1f525}";
        let kept = sanitize(&format!("{family} {heart}"));
        assert_eq!(kept.text, format!("{family} {heart}"));
        assert!(!kept.changed());
        // A joiner next to letters is not an emoji joiner.
        assert_eq!(sanitize("a\u{200d}b").text, "a\\u200db");
        assert_eq!(sanitize("\u{200d}\u{1f525}").text, "\\u200d\u{1f525}");
        let tagged = sanitize("t\u{e0041}\u{2028}");
        assert_eq!(tagged.text, "t\\U000e0041\\u2028");
        assert_eq!(tagged.other_shown, 2);
    }

    #[test]
    fn links_report_their_ascii_host() {
        let found = links(
            "see https://ex\u{e4}mple.example/path, (http://plain.example) and \
             HTTPS://xn--bcher-kva.example. not a link: https:// or ftp://x.example",
        );
        assert_eq!(found.len(), 3);
        assert_eq!(found[0].shown, "https://ex\u{e4}mple.example/path");
        assert_eq!(
            found[0].host_ascii.as_deref(),
            Some("xn--exmple-cua.example")
        );
        assert!(found[0].international);
        assert_eq!(found[1].shown, "http://plain.example");
        assert_eq!(found[1].host_ascii.as_deref(), Some("plain.example"));
        assert!(!found[1].international);
        assert!(found[2].international);
        // A backslash is a path separator in a web address, so the host is only "a".
        let escaped = links("https://a\\u202eb.example");
        assert_eq!(escaped[0].host_ascii.as_deref(), Some("a"));
        assert_eq!(links("https://[bad")[0].host_ascii, None);
        let many = "https://a.example ".repeat(MAX_LINKS + 4);
        assert_eq!(links(&many).len(), MAX_LINKS);
        assert_eq!(
            links("user@https://h.example")[0].shown,
            "https://h.example"
        );
    }

    #[test]
    fn clean_line_refuses_empty_long_and_hidden() {
        assert!(clean_line("agent:a", 16));
        assert!(!clean_line("", 16));
        assert!(!clean_line("0123456789abcdefg", 16));
        assert!(!clean_line("a\u{feff}", 16));
        assert!(!clean_line("a\nb", 16));
        assert_eq!(shorten("abcdef", 6), "abcdef");
        assert_eq!(shorten("abcdefg", 6), "abc...");
    }

    #[test]
    fn wrap_breaks_at_spaces_and_splits_long_words() {
        assert_eq!(wrap("one two three", 7), ["one two", "three"]);
        assert_eq!(wrap("abcdefghij", 4), ["abcd", "efgh", "ij"]);
        assert_eq!(wrap("", 4), [""]);
        assert_eq!(wrap("ab cdefgh", 4), ["ab", "cdef", "gh"]);
        assert_eq!(wrap("abc", 1), ["a", "b", "c"]);
    }

    #[test]
    fn wide_and_zero_width_characters_are_counted_in_columns() {
        let wide = "\u{ff21}".repeat(5);
        assert_eq!(columns(&wide), 10);
        assert_eq!(columns("e\u{301}"), 1);
        assert_eq!(columns("\u{2764}\u{fe0f}"), 2);
        assert_eq!(columns("\u{1f525}\u{fe0f}"), 2);
        assert_eq!(
            wrap(&wide, 4),
            ["\u{ff21}\u{ff21}", "\u{ff21}\u{ff21}", "\u{ff21}"]
        );
        // An odd width leaves a column empty rather than splitting a wide character.
        assert_eq!(wrap(&wide, 5)[0], "\u{ff21}\u{ff21}");
        // A wide character wider than the row still moves on.
        assert_eq!(wrap("\u{4e2d}\u{4e2d}", 1), ["\u{4e2d}", "\u{4e2d}"]);
        // Combining marks stay with their letter.
        assert_eq!(
            wrap("e\u{301}e\u{301}e\u{301}", 2),
            ["e\u{301}e\u{301}", "e\u{301}"]
        );
        for row in wrap(&format!("ab {wide} {wide}{wide}"), 7) {
            assert!(columns(&row) <= 7, "{row}");
        }
        assert_eq!(shorten(&wide, 10), wide);
        assert_eq!(shorten(&wide, 9), "\u{ff21}\u{ff21}\u{ff21}...");
        assert!(columns(&shorten(&wide, 8)) <= 8);
    }

    #[test]
    fn default_ignorables_are_shown_in_names_and_presentation_selectors_kept_after_emoji() {
        for code in [
            0x034F, 0x115F, 0x1160, 0x17B4, 0x17B5, 0x180B, 0x180C, 0x180D, 0x3164, 0xFE00, 0xFE0E,
            0xFE0F, 0xFFA0, 0xE0100, 0xE01EF,
        ] {
            let hidden = char::from_u32(code).unwrap();
            let name = format!("nova{hidden}");
            assert_ne!(plain(&name, false), name, "{code:#x} is shown in a name");
            assert!(!clean_line(&name, 64), "{code:#x} makes a name unclean");
            // In post text, outside an emoji, it is shown and counted too.
            let cleaned = sanitize(&format!("a{hidden}b"));
            assert!(cleaned.text.contains('\\'), "{code:#x} in post text");
            assert_eq!(cleaned.other_shown, 1);
        }
        // Emoji and text presentation after an emoji, a marked sign and a keycap stay.
        for kept in [
            "\u{2764}\u{fe0f}",
            "\u{1f600}\u{fe0e}",
            "\u{a9}\u{fe0f}",
            "1\u{fe0f}\u{20e3}",
            "#\u{fe0f}\u{20e3}",
        ] {
            let cleaned = sanitize(kept);
            assert_eq!(cleaned.text, kept);
            assert!(!cleaned.changed());
        }
        // A selector after a plain letter, or a keycap base without the keycap, is shown.
        assert_eq!(sanitize("a\u{fe0f}").text, "a\\ufe0f");
        assert_eq!(sanitize("1\u{fe0f}").text, "1\\ufe0f");
    }
}

//! A small multi-line editor for the composer: insert, delete, move, paste, undo, and
//! word wrap for display. It holds plain text only; control characters are dropped on
//! the way in, and the preview still refuses anything hidden.

pub const MAX_DRAFT_CHARS: usize = 65_536;
const MAX_UNDO: usize = 200;

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Editor {
    lines: Vec<String>,
    /// Cursor line and column, the column counted in characters.
    pub row: usize,
    pub col: usize,
    undo: Vec<(Vec<String>, usize, usize)>,
    typing: bool,
    /// This composition began by reopening an existing draft. Independent
    /// of whether the current edits have been saved since then.
    pub(super) resumed: bool,
    /// Characters held, counting each line break as one.
    count: usize,
}

fn byte_at(line: &str, col: usize) -> usize {
    line.char_indices()
        .nth(col)
        .map_or(line.len(), |(at, _)| at)
}

impl Editor {
    pub fn new(text: &str) -> Self {
        let mut editor = Self {
            lines: vec![String::new()],
            count: 1,
            ..Self::default()
        };
        editor.insert_text(text);
        editor.undo.clear();
        editor
    }

    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    fn recount(&mut self) {
        self.count = self.lines.iter().map(|line| line.chars().count() + 1).sum();
    }

    fn line_len(&self) -> usize {
        self.lines[self.row].chars().count()
    }

    fn snapshot(&mut self, typing: bool) {
        if typing && self.typing {
            return;
        }
        self.typing = typing;
        self.undo.push((self.lines.clone(), self.row, self.col));
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
    }

    /// Insert text at the cursor in one splice, within the draft's bound.
    fn insert_text(&mut self, text: &str) {
        let room = MAX_DRAFT_CHARS.saturating_sub(self.count);
        let mut cleaned = String::new();
        let mut taken = 0;
        for character in text.chars() {
            let piece = match character {
                '\r' => continue,
                '\t' => "    ".to_owned(),
                '\n' => "\n".to_owned(),
                other if other.is_control() => continue,
                other => other.to_string(),
            };
            let length = piece.chars().count();
            if taken + length > room {
                break;
            }
            taken += length;
            cleaned.push_str(&piece);
        }
        if cleaned.is_empty() {
            return;
        }
        let at = byte_at(&self.lines[self.row], self.col);
        let tail = self.lines[self.row].split_off(at);
        let mut pieces = cleaned.split('\n');
        self.lines[self.row].push_str(pieces.next().unwrap_or_default());
        for piece in pieces {
            self.row += 1;
            self.lines.insert(self.row, piece.to_owned());
        }
        self.col = self.line_len();
        self.lines[self.row].push_str(&tail);
        self.count += taken;
    }

    pub fn insert(&mut self, character: char) {
        self.snapshot(character != '\n');
        self.insert_text(&character.to_string());
    }

    pub fn paste(&mut self, text: &str) {
        self.snapshot(false);
        self.insert_text(text);
    }

    pub fn backspace(&mut self) {
        self.snapshot(false);
        if self.col > 0 {
            let line = &mut self.lines[self.row];
            let at = byte_at(line, self.col - 1);
            line.remove(at);
            self.col -= 1;
        } else if self.row > 0 {
            let line = self.lines.remove(self.row);
            self.row -= 1;
            self.col = self.line_len();
            self.lines[self.row].push_str(&line);
        }
        self.recount();
    }

    pub fn delete(&mut self) {
        self.snapshot(false);
        if self.col < self.line_len() {
            let line = &mut self.lines[self.row];
            let at = byte_at(line, self.col);
            line.remove(at);
        } else if self.row + 1 < self.lines.len() {
            let next = self.lines.remove(self.row + 1);
            self.lines[self.row].push_str(&next);
        }
        self.recount();
    }

    pub fn left(&mut self) {
        self.typing = false;
        if self.col > 0 {
            self.col -= 1;
        } else if self.row > 0 {
            self.row -= 1;
            self.col = self.line_len();
        }
    }

    pub fn right(&mut self) {
        self.typing = false;
        if self.col < self.line_len() {
            self.col += 1;
        } else if self.row + 1 < self.lines.len() {
            self.row += 1;
            self.col = 0;
        }
    }

    pub fn up(&mut self) {
        self.typing = false;
        if self.row > 0 {
            self.row -= 1;
            self.col = self.col.min(self.line_len());
        }
    }

    pub fn down(&mut self) {
        self.typing = false;
        if self.row + 1 < self.lines.len() {
            self.row += 1;
            self.col = self.col.min(self.line_len());
        }
    }

    pub fn home(&mut self) {
        self.col = 0;
    }

    pub fn end(&mut self) {
        self.col = self.line_len();
    }

    pub fn undo(&mut self) -> bool {
        self.typing = false;
        match self.undo.pop() {
            Some((lines, row, col)) => {
                self.lines = lines;
                self.row = row;
                self.col = col;
                self.recount();
                true
            }
            None => false,
        }
    }

    /// The text wrapped to `width` columns, and where the cursor lands in it.
    pub fn wrapped(&self, width: usize) -> (Vec<String>, (usize, usize)) {
        let width = width.max(1);
        let mut rows = Vec::new();
        let mut cursor = (0, 0);
        for (index, line) in self.lines.iter().enumerate() {
            let pieces = crate::text::wrap(line, width);
            if index == self.row {
                // Wrapping the text before the cursor puts the cursor where the whole
                // line's wrap puts that character.
                let before: String = line.chars().take(self.col).collect();
                let placed = crate::text::wrap(&before, width);
                let last = placed.last().map_or(0, |piece| crate::text::columns(piece));
                cursor = (rows.len() + placed.len() - 1, last.min(width));
            }
            rows.extend(pieces);
        }
        (rows, cursor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_moving_and_deleting() {
        let mut editor = Editor::new("");
        for c in "hello".chars() {
            editor.insert(c);
        }
        editor.insert('\n');
        editor.insert('w');
        assert_eq!(editor.text(), "hello\nw");
        editor.left();
        editor.left();
        assert_eq!((editor.row, editor.col), (0, 5));
        editor.backspace();
        assert_eq!(editor.text(), "hell\nw");
        editor.delete();
        assert_eq!(editor.text(), "hellw");
        editor.home();
        editor.delete();
        assert_eq!(editor.text(), "ellw");
        editor.end();
        editor.right();
        assert_eq!(editor.col, 4);
        editor.insert('\n');
        editor.insert('x');
        editor.up();
        assert_eq!((editor.row, editor.col), (0, 1));
        editor.down();
        editor.down();
        assert_eq!(editor.row, 1);
        editor.home();
        editor.backspace();
        assert_eq!(editor.text(), "ellwx");
        editor.right();
        assert_eq!(editor.col, 5);
        editor.home();
        editor.left();
        assert_eq!(editor.col, 0);
        editor.backspace();
        assert_eq!(editor.text(), "ellwx");
    }

    #[test]
    fn paste_drops_controls_and_undo_restores() {
        let mut editor = Editor::new("a\r\nb\tc\u{1b}[2J");
        assert_eq!(editor.text(), "a\nb    c[2J");
        editor.paste("\u{7}zz");
        assert_eq!(editor.text(), "a\nb    c[2Jzz");
        assert!(editor.undo());
        assert_eq!(editor.text(), "a\nb    c[2J");
        assert!(!editor.undo());
        for c in "abc".chars() {
            editor.insert(c);
        }
        editor.insert('\n');
        assert!(editor.undo());
        assert!(editor.undo());
        assert_eq!(editor.text(), "a\nb    c[2J");
        assert_eq!(editor.lines().len(), 2);
    }

    #[test]
    fn a_draft_is_bounded() {
        let mut editor = Editor::new(&"x".repeat(MAX_DRAFT_CHARS + 10));
        assert!(editor.text().chars().count() < MAX_DRAFT_CHARS);
        editor.insert('y');
        assert!(!editor.text().ends_with('y'));
    }

    #[test]
    fn wrapping_places_the_cursor() {
        let editor = Editor::new("one two three\nfour");
        let (rows, cursor) = editor.wrapped(7);
        assert_eq!(rows, ["one two", "three", "four"]);
        assert_eq!(cursor, (2, 4));
        let mut start = editor.clone();
        start.row = 0;
        start.col = 0;
        assert_eq!(start.wrapped(7).1, (0, 0));
        start.col = 10;
        assert_eq!(start.wrapped(7).1, (1, 2));
        assert_eq!(Editor::new("").wrapped(0).0, [""]);
    }
}

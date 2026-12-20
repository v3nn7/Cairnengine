//! Pure-Rust code editor buffer model.
//!
//! Provides line/column indexing, cursor and selection state, bracket matching,
//! a Rust syntax tokenizer, and find/replace operations without any UI
//! framework dependency.
//!
//! Positions use 0-based `(line, col)` coordinates where `col` is measured in
//! Unicode scalar values (`char`s) from the start of the line. Line endings are
//! normalized to `\n` when loaded or inserted.

use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

/// A 0-based line and character-column position inside a [`CodeEditorBuffer`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TextPos {
    /// 0-based line index.
    pub line: usize,
    /// 0-based Unicode scalar value offset within `line`.
    pub col: usize,
}

impl TextPos {
    /// Creates a new position.
    #[must_use]
    pub const fn new(line: usize, col: usize) -> Self {
        Self { line, col }
    }

    /// Position at the start of the buffer (`line = 0, col = 0`).
    pub const ZERO: Self = Self { line: 0, col: 0 };
}

impl Ord for TextPos {
    fn cmp(&self, other: &Self) -> Ordering {
        self.line.cmp(&other.line).then(self.col.cmp(&other.col))
    }
}

impl PartialOrd for TextPos {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// A half-open ordered range `[start, end)` in a [`CodeEditorBuffer`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TextRange {
    /// Inclusive start position.
    pub start: TextPos,
    /// Exclusive end position.
    pub end: TextPos,
}

impl TextRange {
    /// Creates an ordered range from two endpoints.
    #[must_use]
    pub fn new(a: TextPos, b: TextPos) -> Self {
        if a <= b {
            Self { start: a, end: b }
        } else {
            Self { start: b, end: a }
        }
    }

    /// Returns `true` if `start == end`.
    #[must_use]
    pub fn is_empty(self) -> bool {
        self.start == self.end
    }

    /// Returns `true` if `pos` lies within `[start, end)`.
    #[must_use]
    pub fn contains(self, pos: TextPos) -> bool {
        pos >= self.start && pos < self.end
    }
}

/// A cursor and optional selection represented by an `anchor` and a moving `head`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Selection {
    /// Stationary end of the selection.
    pub anchor: TextPos,
    /// Active cursor end of the selection.
    pub head: TextPos,
}

impl Selection {
    /// Creates a collapsed caret at `pos`.
    #[must_use]
    pub const fn collapsed(pos: TextPos) -> Self {
        Self {
            anchor: pos,
            head: pos,
        }
    }

    /// Creates a selection spanning from `anchor` to `head`.
    #[must_use]
    pub const fn new(anchor: TextPos, head: TextPos) -> Self {
        Self { anchor, head }
    }

    /// Returns `true` when there is no selected text (`anchor == head`).
    #[must_use]
    pub fn is_collapsed(self) -> bool {
        self.anchor == self.head
    }

    /// Returns the selection normalized so `start <= end`.
    #[must_use]
    pub fn ordered(self) -> TextRange {
        TextRange::new(self.anchor, self.head)
    }
}

/// A matched pair of delimiter brackets (`()`, `[]`, or `{}`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BracketPair {
    /// Position of the opening bracket.
    pub open: TextPos,
    /// Position of the closing bracket.
    pub close: TextPos,
    /// Opening bracket character (`'('`, `'['`, or `'{'`).
    pub bracket: char,
}

/// Syntax token classification for Rust source code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TokenKind {
    /// Language keyword (`fn`, `let`, `struct`, `impl`, ...).
    Keyword,
    /// Primitive type keyword (`bool`, `u32`, `f64`, `str`, ...).
    TypeKeyword,
    /// Literal keyword (`true`, `false`).
    Literal,
    /// String or raw/byte string literal.
    String,
    /// Character or byte-character literal.
    Char,
    /// Line (`//`) or block (`/* ... */`) comment, including doc comments.
    Comment,
    /// Identifier.
    Identifier,
    /// Macro invocation name including trailing `!`.
    Macro,
    /// Lifetime label (e.g., `'a`, `'static`).
    Lifetime,
    /// Attribute (`#[...]` or `#![...]`).
    Attribute,
    /// Numeric literal.
    Number,
    /// Operator symbol sequence.
    Operator,
    /// Delimiter or punctuation character.
    Punctuation,
    /// Run of whitespace characters.
    Whitespace,
}

/// A single syntax token with both character and byte offsets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Token {
    /// Kind of token.
    pub kind: TokenKind,
    /// Line/column range covering the token.
    pub range: TextRange,
    /// Inclusive start byte offset in the source string.
    pub start_byte: usize,
    /// Exclusive end byte offset in the source string.
    pub end_byte: usize,
}

/// Options controlling find and replace behavior.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FindOptions {
    /// Match character casing exactly when `true`.
    pub case_sensitive: bool,
    /// Require word boundaries on both sides of a match when `true`.
    pub whole_word: bool,
    /// Wrap around buffer boundaries in `find_next` / `find_prev`.
    pub wrap_around: bool,
}

impl Default for FindOptions {
    fn default() -> Self {
        Self {
            case_sensitive: false,
            whole_word: false,
            wrap_around: true,
        }
    }
}

/// A pure-Rust text buffer and view model for a code editor.
#[derive(Debug, Clone)]
pub struct CodeEditorBuffer {
    text: String,
    line_starts: Vec<usize>,
    selection: Selection,
    preferred_col: Option<usize>,
    dirty: bool,
    revision: u64,
}

impl Default for CodeEditorBuffer {
    fn default() -> Self {
        Self::new("")
    }
}

impl CodeEditorBuffer {
    /// Creates a new buffer initialized with `text`.
    ///
    /// `\r\n` and lone `\r` line endings are normalized to `\n`.
    #[must_use]
    pub fn new(text: &str) -> Self {
        let normalized = normalize_newlines(text);
        let line_starts = compute_line_starts(&normalized);
        Self {
            text: normalized,
            line_starts,
            selection: Selection::collapsed(TextPos::ZERO),
            preferred_col: None,
            dirty: false,
            revision: 0,
        }
    }

    /// Replaces the entire buffer contents, resetting the cursor to the start.
    pub fn set_text(&mut self, text: &str) {
        self.text = normalize_newlines(text);
        self.line_starts = compute_line_starts(&self.text);
        self.selection = Selection::collapsed(TextPos::ZERO);
        self.preferred_col = None;
        self.dirty = false;
        self.revision = self.revision.wrapping_add(1);
    }

    /// Returns the full buffer text.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Returns `true` if the buffer contains no text.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Returns the buffer length in UTF-8 bytes.
    #[must_use]
    pub fn len_bytes(&self) -> usize {
        self.text.len()
    }

    /// Returns the buffer length in Unicode scalar values.
    #[must_use]
    pub fn len_chars(&self) -> usize {
        self.text.chars().count()
    }

    /// Returns `true` if the buffer has been modified since creation or [`Self::mark_clean`].
    #[must_use]
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Marks the buffer as clean (e.g., after saving).
    pub fn mark_clean(&mut self) {
        self.dirty = false;
    }

    /// Returns a monotonically increasing revision counter incremented on every edit.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Returns the number of lines in the buffer (always at least 1).
    #[must_use]
    pub fn line_count(&self) -> usize {
        self.line_starts.len()
    }

    /// Returns the text of `line_idx` without its trailing `\n`, or `None` if out of bounds.
    #[must_use]
    pub fn line(&self, line_idx: usize) -> Option<&str> {
        let &start = self.line_starts.get(line_idx)?;
        let end = self
            .line_starts
            .get(line_idx + 1)
            .map_or(self.text.len(), |&next| next.saturating_sub(1));
        Some(&self.text[start..end])
    }

    /// Returns the number of Unicode scalar values on `line_idx`, or `0` if out of bounds.
    #[must_use]
    pub fn line_len_chars(&self, line_idx: usize) -> usize {
        self.line(line_idx).map_or(0, |l| l.chars().count())
    }

    /// Clamps `pos` to valid line and column bounds in the buffer.
    #[must_use]
    pub fn clamp_pos(&self, pos: TextPos) -> TextPos {
        let line = pos.line.min(self.line_count().saturating_sub(1));
        let col = pos.col.min(self.line_len_chars(line));
        TextPos::new(line, col)
    }

    /// Converts a [`TextPos`] to a valid UTF-8 byte offset, clamping out-of-bounds positions.
    #[must_use]
    pub fn pos_to_byte(&self, pos: TextPos) -> usize {
        let clamped = self.clamp_pos(pos);
        let line_start = self.line_starts[clamped.line];
        let line_text = self.line(clamped.line).unwrap_or("");
        let col_bytes = char_index_to_byte_offset(line_text, clamped.col);
        line_start + col_bytes
    }

    /// Converts a UTF-8 byte offset to a [`TextPos`].
    ///
    /// Out-of-bounds offsets are clamped to the end of the buffer. If `byte_offset`
    /// falls inside a multi-byte character, it snaps backward to the char boundary.
    #[must_use]
    pub fn byte_to_pos(&self, byte_offset: usize) -> TextPos {
        let clamped = byte_offset.min(self.text.len());
        let line = match self.line_starts.binary_search(&clamped) {
            Ok(idx) => idx,
            Err(idx) => idx.saturating_sub(1),
        };
        let line_start = self.line_starts[line];
        let line_end = self
            .line_starts
            .get(line + 1)
            .map_or(self.text.len(), |&next| next.saturating_sub(1));
        let mut target = clamped.min(line_end);
        while target > line_start && !self.text.is_char_boundary(target) {
            target -= 1;
        }
        let col = self.text[line_start..target].chars().count();
        TextPos::new(line, col)
    }

    /// Returns the active selection.
    #[must_use]
    pub fn selection(&self) -> Selection {
        self.selection
    }

    /// Returns the active cursor position (`selection().head`).
    #[must_use]
    pub fn cursor(&self) -> TextPos {
        self.selection.head
    }

    /// Returns the currently selected text slice (empty if selection is collapsed).
    #[must_use]
    pub fn selected_text(&self) -> &str {
        let range = self.selection.ordered();
        let start = self.pos_to_byte(range.start);
        let end = self.pos_to_byte(range.end);
        &self.text[start..end]
    }

    /// Places a collapsed cursor at `pos` (clamped to buffer bounds).
    pub fn set_cursor(&mut self, pos: TextPos) {
        let clamped = self.clamp_pos(pos);
        self.selection = Selection::collapsed(clamped);
        self.preferred_col = None;
    }

    /// Sets the selection explicitly (clamping both endpoints to buffer bounds).
    pub fn set_selection(&mut self, selection: Selection) {
        self.selection = Selection::new(
            self.clamp_pos(selection.anchor),
            self.clamp_pos(selection.head),
        );
        self.preferred_col = None;
    }

    /// Moves the cursor to `pos`, extending the selection when `extend` is `true`.
    pub fn move_cursor(&mut self, pos: TextPos, extend: bool) {
        let clamped = self.clamp_pos(pos);
        if extend {
            self.selection.head = clamped;
        } else {
            self.selection = Selection::collapsed(clamped);
        }
        self.preferred_col = None;
    }

    /// Selects the entire buffer.
    pub fn select_all(&mut self) {
        let end = self.byte_to_pos(self.text.len());
        self.selection = Selection::new(TextPos::ZERO, end);
        self.preferred_col = None;
    }

    /// Moves the cursor one character to the left.
    pub fn move_left(&mut self, extend: bool) {
        if !extend && !self.selection.is_collapsed() {
            let start = self.selection.ordered().start;
            self.selection = Selection::collapsed(start);
            self.preferred_col = None;
            return;
        }
        let head = self.selection.head;
        let next = if head.col > 0 {
            TextPos::new(head.line, head.col - 1)
        } else if head.line > 0 {
            let prev_line = head.line - 1;
            TextPos::new(prev_line, self.line_len_chars(prev_line))
        } else {
            head
        };
        self.move_cursor(next, extend);
    }

    /// Moves the cursor one character to the right.
    pub fn move_right(&mut self, extend: bool) {
        if !extend && !self.selection.is_collapsed() {
            let end = self.selection.ordered().end;
            self.selection = Selection::collapsed(end);
            self.preferred_col = None;
            return;
        }
        let head = self.selection.head;
        let line_len = self.line_len_chars(head.line);
        let next = if head.col < line_len {
            TextPos::new(head.line, head.col + 1)
        } else if head.line + 1 < self.line_count() {
            TextPos::new(head.line + 1, 0)
        } else {
            head
        };
        self.move_cursor(next, extend);
    }

    /// Moves the cursor one line up, preserving the preferred column across short lines.
    pub fn move_up(&mut self, extend: bool) {
        let head = self.selection.head;
        let target_col = self.preferred_col.unwrap_or(head.col);
        let next = if head.line > 0 {
            let new_line = head.line - 1;
            TextPos::new(new_line, target_col.min(self.line_len_chars(new_line)))
        } else {
            TextPos::ZERO
        };
        if extend {
            self.selection.head = next;
        } else {
            self.selection = Selection::collapsed(next);
        }
        self.preferred_col = Some(target_col);
    }

    /// Moves the cursor one line down, preserving the preferred column across short lines.
    pub fn move_down(&mut self, extend: bool) {
        let head = self.selection.head;
        let target_col = self.preferred_col.unwrap_or(head.col);
        let last_line = self.line_count().saturating_sub(1);
        let next = if head.line < last_line {
            let new_line = head.line + 1;
            TextPos::new(new_line, target_col.min(self.line_len_chars(new_line)))
        } else {
            TextPos::new(last_line, self.line_len_chars(last_line))
        };
        if extend {
            self.selection.head = next;
        } else {
            self.selection = Selection::collapsed(next);
        }
        self.preferred_col = Some(target_col);
    }

    /// Moves the cursor to the beginning of the current line.
    pub fn move_line_start(&mut self, extend: bool) {
        let target = TextPos::new(self.selection.head.line, 0);
        self.move_cursor(target, extend);
    }

    /// Moves the cursor to the end of the current line.
    pub fn move_line_end(&mut self, extend: bool) {
        let line = self.selection.head.line;
        let target = TextPos::new(line, self.line_len_chars(line));
        self.move_cursor(target, extend);
    }

    /// Moves the cursor to the beginning of the buffer.
    pub fn move_buffer_start(&mut self, extend: bool) {
        self.move_cursor(TextPos::ZERO, extend);
    }

    /// Moves the cursor to the end of the buffer.
    pub fn move_buffer_end(&mut self, extend: bool) {
        let end = self.byte_to_pos(self.text.len());
        self.move_cursor(end, extend);
    }

    /// Inserts `text` at the cursor, replacing any active selection.
    pub fn insert_text(&mut self, text: &str) {
        let range = self.selection.ordered();
        self.replace_range(range, text);
    }

    /// Inserts a single character at the cursor, replacing any active selection.
    pub fn insert_char(&mut self, ch: char) {
        let mut buf = [0u8; 4];
        self.insert_text(ch.encode_utf8(&mut buf));
    }

    /// Deletes the active selection, or the character before the cursor if collapsed.
    pub fn backspace(&mut self) {
        if !self.selection.is_collapsed() {
            let range = self.selection.ordered();
            self.replace_range(range, "");
            return;
        }
        let end = self.selection.head;
        let end_byte = self.pos_to_byte(end);
        if end_byte == 0 {
            return;
        }
        let prev_char_len = self.text[..end_byte]
            .chars()
            .next_back()
            .map_or(0, char::len_utf8);
        let start = self.byte_to_pos(end_byte - prev_char_len);
        self.replace_range(TextRange::new(start, end), "");
    }

    /// Deletes the active selection, or the character after the cursor if collapsed.
    pub fn delete_forward(&mut self) {
        if !self.selection.is_collapsed() {
            let range = self.selection.ordered();
            self.replace_range(range, "");
            return;
        }
        let start = self.selection.head;
        let start_byte = self.pos_to_byte(start);
        if start_byte >= self.text.len() {
            return;
        }
        let next_char_len = self.text[start_byte..]
            .chars()
            .next()
            .map_or(0, char::len_utf8);
        let end = self.byte_to_pos(start_byte + next_char_len);
        self.replace_range(TextRange::new(start, end), "");
    }

    /// Replaces `range` with `replacement` and places a collapsed cursor at the end
    /// of the inserted text.
    pub fn replace_range(&mut self, range: TextRange, replacement: &str) {
        let normalized = normalize_newlines(replacement);
        let start_byte = self.pos_to_byte(range.start);
        let end_byte = self.pos_to_byte(range.end);
        self.text.replace_range(start_byte..end_byte, &normalized);
        self.line_starts = compute_line_starts(&self.text);
        let new_cursor = self.byte_to_pos(start_byte + normalized.len());
        self.selection = Selection::collapsed(new_cursor);
        self.preferred_col = None;
        self.dirty = true;
        self.revision = self.revision.wrapping_add(1);
    }

    /// Matches a bracket adjacent to the current cursor position.
    ///
    /// Checks the character at the cursor first, then the character immediately
    /// before the cursor. Comments and string/character literals are ignored.
    #[must_use]
    pub fn match_bracket_at_cursor(&self) -> Option<BracketPair> {
        let cursor = self.cursor();
        if let Some(pair) = self.match_bracket_at(cursor) {
            return Some(pair);
        }
        let cursor_byte = self.pos_to_byte(cursor);
        if cursor_byte > 0 {
            let prev_len = self.text[..cursor_byte]
                .chars()
                .next_back()
                .map_or(0, char::len_utf8);
            let prev_pos = self.byte_to_pos(cursor_byte - prev_len);
            return self.match_bracket_at(prev_pos);
        }
        None
    }

    /// Matches the bracket located at `pos`, ignoring brackets inside Rust comments
    /// or string/character literals.
    #[must_use]
    pub fn match_bracket_at(&self, pos: TextPos) -> Option<BracketPair> {
        let target_byte = self.pos_to_byte(pos);
        let ch = self.text[target_byte..].chars().next()?;
        let (is_open, open_ch, close_ch) = match ch {
            '(' => (true, '(', ')'),
            '[' => (true, '[', ']'),
            '{' => (true, '{', '}'),
            ')' => (false, '(', ')'),
            ']' => (false, '[', ']'),
            '}' => (false, '{', '}'),
            _ => return None,
        };

        let tokens = tokenize_rust(&self.text);
        // Only match punctuation brackets (not inside comments/strings/chars).
        let target_idx = tokens.iter().position(|tok| {
            tok.kind == TokenKind::Punctuation
                && tok.start_byte == target_byte
                && tok.end_byte == target_byte + ch.len_utf8()
        })?;

        if is_open {
            let mut depth = 0usize;
            for tok in &tokens[target_idx..] {
                if tok.kind != TokenKind::Punctuation {
                    continue;
                }
                let tok_ch = self.text[tok.start_byte..tok.end_byte].chars().next();
                if tok_ch == Some(open_ch) {
                    depth += 1;
                } else if tok_ch == Some(close_ch) {
                    depth -= 1;
                    if depth == 0 {
                        return Some(BracketPair {
                            open: tokens[target_idx].range.start,
                            close: tok.range.start,
                            bracket: open_ch,
                        });
                    }
                }
            }
        } else {
            let mut depth = 0usize;
            for tok in tokens[..=target_idx].iter().rev() {
                if tok.kind != TokenKind::Punctuation {
                    continue;
                }
                let tok_ch = self.text[tok.start_byte..tok.end_byte].chars().next();
                if tok_ch == Some(close_ch) {
                    depth += 1;
                } else if tok_ch == Some(open_ch) {
                    depth -= 1;
                    if depth == 0 {
                        return Some(BracketPair {
                            open: tok.range.start,
                            close: tokens[target_idx].range.start,
                            bracket: open_ch,
                        });
                    }
                }
            }
        }

        None
    }

    /// Tokenizes the entire buffer as Rust source code.
    #[must_use]
    pub fn tokenize_rust(&self) -> Vec<Token> {
        tokenize_rust(&self.text)
    }

    /// Returns all Rust syntax tokens that intersect `line_idx`.
    #[must_use]
    pub fn tokens_for_line(&self, line_idx: usize) -> Vec<Token> {
        if line_idx >= self.line_count() {
            return Vec::new();
        }
        tokenize_rust(&self.text)
            .into_iter()
            .filter(|tok| {
                let starts_on_or_before = tok.range.start.line <= line_idx;
                let ends_after_start = tok.range.end.line > line_idx
                    || (tok.range.end.line == line_idx && tok.range.end.col > 0);
                starts_on_or_before && ends_after_start
            })
            .collect()
    }

    /// Finds all non-overlapping occurrences of `query` in the buffer.
    #[must_use]
    pub fn find_all(&self, query: &str, options: FindOptions) -> Vec<TextRange> {
        find_match_byte_ranges(&self.text, query, options)
            .into_iter()
            .map(|(start, end)| TextRange::new(self.byte_to_pos(start), self.byte_to_pos(end)))
            .collect()
    }

    /// Finds the next occurrence of `query` starting at or after `from`.
    #[must_use]
    pub fn find_next(&self, query: &str, from: TextPos, options: FindOptions) -> Option<TextRange> {
        let matches = self.find_all(query, options);
        if matches.is_empty() {
            return None;
        }
        if let Some(m) = matches.iter().copied().find(|r| r.start >= from) {
            return Some(m);
        }
        if options.wrap_around {
            matches.into_iter().next()
        } else {
            None
        }
    }

    /// Finds the previous occurrence of `query` strictly before `from`.
    #[must_use]
    pub fn find_prev(&self, query: &str, from: TextPos, options: FindOptions) -> Option<TextRange> {
        let matches = self.find_all(query, options);
        if matches.is_empty() {
            return None;
        }
        if let Some(m) = matches.iter().copied().rev().find(|r| r.end <= from) {
            return Some(m);
        }
        if options.wrap_around {
            matches.into_iter().next_back()
        } else {
            None
        }
    }

    /// Finds the next match from the end of the current selection and selects it.
    pub fn find_and_select_next(&mut self, query: &str, options: FindOptions) -> Option<TextRange> {
        let from = self.selection.ordered().end;
        let found = self.find_next(query, from, options)?;
        self.selection = Selection::new(found.start, found.end);
        self.preferred_col = None;
        Some(found)
    }

    /// Replaces the current selection with `replacement` if it matches `query`
    /// under `options`. Returns `true` if a replacement was performed.
    pub fn replace_current(
        &mut self,
        query: &str,
        replacement: &str,
        options: FindOptions,
    ) -> bool {
        if query.is_empty() || self.selection.is_collapsed() {
            return false;
        }
        let range = self.selection.ordered();
        let selected = self.selected_text();
        let is_match = if options.case_sensitive {
            selected == query
        } else {
            eq_case_insensitive(selected, query)
        };
        if !is_match {
            return false;
        }
        if options.whole_word {
            let start_byte = self.pos_to_byte(range.start);
            let end_byte = self.pos_to_byte(range.end);
            if !is_word_boundary(&self.text, start_byte, end_byte) {
                return false;
            }
        }
        self.replace_range(range, replacement);
        true
    }

    /// Replaces all non-overlapping occurrences of `query` with `replacement`.
    /// Returns the number of replacements made.
    pub fn replace_all(&mut self, query: &str, replacement: &str, options: FindOptions) -> usize {
        let matches = find_match_byte_ranges(&self.text, query, options);
        if matches.is_empty() {
            return 0;
        }
        let normalized_replacement = normalize_newlines(replacement);
        let mut output = String::with_capacity(self.text.len());
        let mut last = 0usize;
        for &(start, end) in &matches {
            output.push_str(&self.text[last..start]);
            output.push_str(&normalized_replacement);
            last = end;
        }
        output.push_str(&self.text[last..]);
        let count = matches.len();
        self.text = output;
        self.line_starts = compute_line_starts(&self.text);
        let clamped_cursor = self.clamp_pos(self.selection.head);
        self.selection = Selection::collapsed(clamped_cursor);
        self.preferred_col = None;
        self.dirty = true;
        self.revision = self.revision.wrapping_add(1);
        count
    }
}

/// Tokenizes Rust source code into a complete, non-overlapping sequence of [`Token`]s.
///
/// Handles line/doc comments, nested block comments, strings, raw strings, byte
/// strings, char literals, lifetimes, attributes, numeric literals, macros,
/// keywords, primitive types, operators, punctuation, and whitespace.
#[must_use]
pub fn tokenize_rust(source: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut line = 0usize;
    let mut col = 0usize;

    let advance_slice = |slice: &str, line: &mut usize, col: &mut usize| {
        for ch in slice.chars() {
            if ch == '\n' {
                *line += 1;
                *col = 0;
            } else {
                *col += 1;
            }
        }
    };

    let push_token = |tokens: &mut Vec<Token>,
                      kind: TokenKind,
                      start_byte: usize,
                      end_byte: usize,
                      start_pos: TextPos,
                      line: &mut usize,
                      col: &mut usize| {
        advance_slice(&source[start_byte..end_byte], line, col);
        tokens.push(Token {
            kind,
            range: TextRange::new(start_pos, TextPos::new(*line, *col)),
            start_byte,
            end_byte,
        });
    };

    while i < len {
        let start = i;
        let start_pos = TextPos::new(line, col);
        let rest = &source[i..];
        let b = bytes[i];

        // Whitespace
        if rest.chars().next().is_some_and(char::is_whitespace) {
            let mut end = i;
            for (rel, ch) in rest.char_indices() {
                if !ch.is_whitespace() {
                    break;
                }
                end = i + rel + ch.len_utf8();
            }
            push_token(
                &mut tokens,
                TokenKind::Whitespace,
                start,
                end,
                start_pos,
                &mut line,
                &mut col,
            );
            i = end;
            continue;
        }

        // Line comment: // ...
        if b == b'/' && bytes.get(i + 1) == Some(&b'/') {
            let end = rest.find('\n').map_or(len, |rel| i + rel);
            push_token(
                &mut tokens,
                TokenKind::Comment,
                start,
                end,
                start_pos,
                &mut line,
                &mut col,
            );
            i = end;
            continue;
        }

        // Block comment (supports nesting): /* ... */
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            let mut j = i + 2;
            let mut depth = 1usize;
            while j < len && depth > 0 {
                if bytes[j] == b'/' && bytes.get(j + 1) == Some(&b'*') {
                    depth += 1;
                    j += 2;
                } else if bytes[j] == b'*' && bytes.get(j + 1) == Some(&b'/') {
                    depth -= 1;
                    j += 2;
                } else {
                    j += 1;
                }
            }
            push_token(
                &mut tokens,
                TokenKind::Comment,
                start,
                j,
                start_pos,
                &mut line,
                &mut col,
            );
            i = j;
            continue;
        }

        // Attribute: #[...] or #![...]
        if b == b'#'
            && (bytes.get(i + 1) == Some(&b'[')
                || (bytes.get(i + 1) == Some(&b'!') && bytes.get(i + 2) == Some(&b'[')))
        {
            let bracket_start = if bytes[i + 1] == b'!' { i + 2 } else { i + 1 };
            let mut j = bracket_start + 1;
            let mut depth = 1usize;
            while j < len && depth > 0 {
                match bytes[j] {
                    b'"' => {
                        j = scan_quoted_string(bytes, j);
                    }
                    b'[' => {
                        depth += 1;
                        j += 1;
                    }
                    b']' => {
                        depth -= 1;
                        j += 1;
                    }
                    _ => {
                        j += 1;
                    }
                }
            }
            push_token(
                &mut tokens,
                TokenKind::Attribute,
                start,
                j,
                start_pos,
                &mut line,
                &mut col,
            );
            i = j;
            continue;
        }

        // Raw string: r"...", r#"..."#, br"...", br#"..."#
        if let Some(end) = try_scan_raw_string(bytes, i) {
            push_token(
                &mut tokens,
                TokenKind::String,
                start,
                end,
                start_pos,
                &mut line,
                &mut col,
            );
            i = end;
            continue;
        }

        // Byte string: b"..."
        if b == b'b' && bytes.get(i + 1) == Some(&b'"') {
            let end = scan_quoted_string(bytes, i + 1);
            push_token(
                &mut tokens,
                TokenKind::String,
                start,
                end,
                start_pos,
                &mut line,
                &mut col,
            );
            i = end;
            continue;
        }

        // Regular string: "..."
        if b == b'"' {
            let end = scan_quoted_string(bytes, i);
            push_token(
                &mut tokens,
                TokenKind::String,
                start,
                end,
                start_pos,
                &mut line,
                &mut col,
            );
            i = end;
            continue;
        }

        // Byte char literal: b'a'
        if b == b'b' && bytes.get(i + 1) == Some(&b'\'') {
            if let Some(end) = try_scan_char_literal(source, i + 1) {
                push_token(
                    &mut tokens,
                    TokenKind::Char,
                    start,
                    end,
                    start_pos,
                    &mut line,
                    &mut col,
                );
                i = end;
                continue;
            }
        }

        // Char literal or lifetime
        if b == b'\'' {
            if let Some(end) = try_scan_char_literal(source, i) {
                push_token(
                    &mut tokens,
                    TokenKind::Char,
                    start,
                    end,
                    start_pos,
                    &mut line,
                    &mut col,
                );
                i = end;
                continue;
            }
            if let Some(first_after) = source[i + 1..].chars().next() {
                if is_ident_start(first_after) {
                    let mut end = i + 1 + first_after.len_utf8();
                    for (rel, ch) in source[end..].char_indices() {
                        if !is_ident_continue(ch) {
                            break;
                        }
                        end = i + 1 + first_after.len_utf8() + rel + ch.len_utf8();
                    }
                    push_token(
                        &mut tokens,
                        TokenKind::Lifetime,
                        start,
                        end,
                        start_pos,
                        &mut line,
                        &mut col,
                    );
                    i = end;
                    continue;
                }
            }
        }

        // Numeric literal
        if b.is_ascii_digit() {
            let end = scan_number_literal(bytes, i);
            push_token(
                &mut tokens,
                TokenKind::Number,
                start,
                end,
                start_pos,
                &mut line,
                &mut col,
            );
            i = end;
            continue;
        }

        // Identifier / keyword / primitive type / boolean literal / macro
        if let Some(ch) = rest.chars().next() {
            if is_ident_start(ch) {
                let mut end = i + ch.len_utf8();
                for (rel, c) in source[end..].char_indices() {
                    if !is_ident_continue(c) {
                        break;
                    }
                    end = i + ch.len_utf8() + rel + c.len_utf8();
                }
                let word = &source[start..end];
                if bytes.get(end) == Some(&b'!') && bytes.get(end + 1) != Some(&b'=') {
                    let macro_end = end + 1;
                    push_token(
                        &mut tokens,
                        TokenKind::Macro,
                        start,
                        macro_end,
                        start_pos,
                        &mut line,
                        &mut col,
                    );
                    i = macro_end;
                } else {
                    let kind = classify_word(word);
                    push_token(
                        &mut tokens,
                        kind,
                        start,
                        end,
                        start_pos,
                        &mut line,
                        &mut col,
                    );
                    i = end;
                }
                continue;
            }
        }

        // Multi-character operators
        if let Some(op_len) = match_operator(bytes, i) {
            let end = i + op_len;
            push_token(
                &mut tokens,
                TokenKind::Operator,
                start,
                end,
                start_pos,
                &mut line,
                &mut col,
            );
            i = end;
            continue;
        }

        // Single-character punctuation or fallback
        let ch_len = rest.chars().next().map_or(1, char::len_utf8);
        let end = i + ch_len;
        push_token(
            &mut tokens,
            TokenKind::Punctuation,
            start,
            end,
            start_pos,
            &mut line,
            &mut col,
        );
        i = end;
    }

    tokens
}

fn normalize_newlines(input: &str) -> String {
    if !input.contains('\r') {
        return input.to_owned();
    }
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            out.push('\n');
        } else {
            out.push(ch);
        }
    }
    out
}

fn compute_line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    for (idx, b) in text.bytes().enumerate() {
        if b == b'\n' {
            starts.push(idx + 1);
        }
    }
    starts
}

fn char_index_to_byte_offset(text: &str, char_idx: usize) -> usize {
    if char_idx == 0 {
        return 0;
    }
    text.char_indices()
        .nth(char_idx)
        .map_or(text.len(), |(byte_idx, _)| byte_idx)
}

fn is_ident_start(ch: char) -> bool {
    ch == '_' || ch.is_alphabetic()
}

fn is_ident_continue(ch: char) -> bool {
    ch == '_' || ch.is_alphanumeric()
}

fn is_word_char(ch: char) -> bool {
    ch == '_' || ch.is_alphanumeric()
}

fn classify_word(word: &str) -> TokenKind {
    match word {
        "true" | "false" => TokenKind::Literal,
        "bool" | "char" | "str" | "i8" | "i16" | "i32" | "i64" | "i128" | "isize" | "u8"
        | "u16" | "u32" | "u64" | "u128" | "usize" | "f16" | "f32" | "f64" | "f128" => {
            TokenKind::TypeKeyword
        }
        "as" | "async" | "await" | "break" | "const" | "continue" | "crate" | "dyn" | "else"
        | "enum" | "extern" | "fn" | "for" | "gen" | "if" | "impl" | "in" | "let" | "loop"
        | "match" | "mod" | "move" | "mut" | "pub" | "ref" | "return" | "self" | "Self"
        | "static" | "struct" | "super" | "trait" | "type" | "unsafe" | "use" | "where"
        | "while" => TokenKind::Keyword,
        _ => TokenKind::Identifier,
    }
}

fn scan_quoted_string(bytes: &[u8], quote_pos: usize) -> usize {
    let len = bytes.len();
    let mut j = quote_pos + 1;
    while j < len {
        match bytes[j] {
            b'\\' => j = (j + 2).min(len),
            b'"' => return j + 1,
            _ => j += 1,
        }
    }
    len
}

fn try_scan_raw_string(bytes: &[u8], start: usize) -> Option<usize> {
    let len = bytes.len();
    let mut j = start;
    if bytes.get(j) == Some(&b'b') && bytes.get(j + 1) == Some(&b'r') {
        j += 2;
    } else if bytes.get(j) == Some(&b'r') {
        j += 1;
    } else {
        return None;
    }

    let mut hashes = 0usize;
    while bytes.get(j) == Some(&b'#') {
        hashes += 1;
        j += 1;
    }
    if bytes.get(j) != Some(&b'"') {
        return None;
    }
    j += 1;

    while j < len {
        if bytes[j] == b'"' {
            let mut matched = 0usize;
            while matched < hashes && bytes.get(j + 1 + matched) == Some(&b'#') {
                matched += 1;
            }
            if matched == hashes {
                return Some(j + 1 + hashes);
            }
        }
        j += 1;
    }
    Some(len)
}

fn try_scan_char_literal(source: &str, quote_pos: usize) -> Option<usize> {
    let rest = &source[quote_pos + 1..];
    let mut chars = rest.char_indices();
    let (_, first) = chars.next()?;
    if first == '\'' {
        return None;
    }
    if first == '\\' {
        let (_, esc) = chars.next()?;
        if esc == 'u' {
            // \u{...}
            let (_, open_brace) = chars.next()?;
            if open_brace != '{' {
                return None;
            }
            for (rel, ch) in chars.by_ref() {
                if ch == '}' {
                    let after_brace = quote_pos + 1 + rel + ch.len_utf8();
                    return if source[after_brace..].starts_with('\'') {
                        Some(after_brace + 1)
                    } else {
                        None
                    };
                }
            }
            return None;
        }
        if esc == 'x' {
            // \xNN
            chars.next()?;
            let (last_rel, last_ch) = chars.next()?;
            let after = quote_pos + 1 + last_rel + last_ch.len_utf8();
            return if source[after..].starts_with('\'') {
                Some(after + 1)
            } else {
                None
            };
        }
        let (close_rel, close_ch) = chars.next()?;
        if close_ch == '\'' {
            return Some(quote_pos + 1 + close_rel + 1);
        }
        return None;
    }
    let (close_rel, close_ch) = chars.next()?;
    if close_ch == '\'' {
        Some(quote_pos + 1 + close_rel + 1)
    } else {
        None
    }
}

fn scan_number_literal(bytes: &[u8], start: usize) -> usize {
    let len = bytes.len();
    let mut j = start;
    if bytes[j] == b'0' {
        if let Some(&prefix) = bytes.get(j + 1) {
            if matches!(prefix, b'x' | b'X' | b'o' | b'O' | b'b' | b'B') {
                j += 2;
                while j < len && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
                    j += 1;
                }
                return j;
            }
        }
    }
    while j < len && (bytes[j].is_ascii_digit() || bytes[j] == b'_') {
        j += 1;
    }
    // Fractional part (avoid consuming range operator `..`)
    if bytes.get(j) == Some(&b'.') && bytes.get(j + 1).is_some_and(u8::is_ascii_digit) {
        j += 1;
        while j < len && (bytes[j].is_ascii_digit() || bytes[j] == b'_') {
            j += 1;
        }
    }
    // Exponent part
    if let Some(&e) = bytes.get(j) {
        if e == b'e' || e == b'E' {
            j += 1;
            if matches!(bytes.get(j), Some(b'+' | b'-')) {
                j += 1;
            }
            while j < len && (bytes[j].is_ascii_digit() || bytes[j] == b'_') {
                j += 1;
            }
        }
    }
    // Optional numeric type suffix (e.g., u32, f64, usize)
    while j < len && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
        j += 1;
    }
    j
}

fn match_operator(bytes: &[u8], i: usize) -> Option<usize> {
    let rest = &bytes[i..];
    if rest.starts_with(b"..=") || rest.starts_with(b"<<=") || rest.starts_with(b">>=") {
        return Some(3);
    }
    const TWO_CHAR: &[&[u8; 2]] = &[
        b"==", b"!=", b"<=", b">=", b"&&", b"||", b"=>", b"->", b"::", b"..", b"+=", b"-=", b"*=",
        b"/=", b"%=", b"&=", b"|=", b"^=", b"<<", b">>",
    ];
    for op in TWO_CHAR {
        if rest.starts_with(*op) {
            return Some(2);
        }
    }
    if matches!(
        bytes[i],
        b'+' | b'-' | b'*' | b'/' | b'%' | b'=' | b'!' | b'<' | b'>' | b'&' | b'|' | b'^' | b'~'
    ) {
        return Some(1);
    }
    None
}

fn eq_case_insensitive(a: &str, b: &str) -> bool {
    let mut a_it = a.chars().flat_map(char::to_lowercase);
    let mut b_it = b.chars().flat_map(char::to_lowercase);
    loop {
        match (a_it.next(), b_it.next()) {
            (Some(ca), Some(cb)) if ca == cb => continue,
            (None, None) => return true,
            _ => return false,
        }
    }
}

fn is_word_boundary(text: &str, start: usize, end: usize) -> bool {
    let left_ok = text[..start]
        .chars()
        .next_back()
        .is_none_or(|ch| !is_word_char(ch));
    let right_ok = text[end..]
        .chars()
        .next()
        .is_none_or(|ch| !is_word_char(ch));
    left_ok && right_ok
}

fn find_match_byte_ranges(text: &str, query: &str, options: FindOptions) -> Vec<(usize, usize)> {
    if query.is_empty() || text.is_empty() {
        return Vec::new();
    }

    let mut results = Vec::new();
    if options.case_sensitive {
        let mut offset = 0usize;
        while offset <= text.len() {
            let Some(rel) = text[offset..].find(query) else {
                break;
            };
            let start = offset + rel;
            let end = start + query.len();
            if !options.whole_word || is_word_boundary(text, start, end) {
                results.push((start, end));
                offset = end;
            } else {
                let step = text[start..].chars().next().map_or(1, char::len_utf8);
                offset = start + step;
            }
        }
        return results;
    }

    // Unicode-safe case-insensitive search operating on char boundaries.
    let query_lower: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
    if query_lower.is_empty() {
        return Vec::new();
    }

    let text_chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut idx = 0usize;
    while idx < text_chars.len() {
        let start_byte = text_chars[idx].0;
        if let Some(end_byte) =
            match_case_insensitive_at(&text_chars, idx, text.len(), &query_lower)
        {
            if !options.whole_word || is_word_boundary(text, start_byte, end_byte) {
                results.push((start_byte, end_byte));
                // Advance past the matched range without overlapping.
                while idx < text_chars.len() && text_chars[idx].0 < end_byte {
                    idx += 1;
                }
                continue;
            }
        }
        idx += 1;
    }
    results
}

fn match_case_insensitive_at(
    text_chars: &[(usize, char)],
    start_idx: usize,
    text_len: usize,
    query_lower: &[char],
) -> Option<usize> {
    let mut q_pos = 0usize;
    let mut t_idx = start_idx;
    while q_pos < query_lower.len() {
        let &(_, ch) = text_chars.get(t_idx)?;
        for lc in ch.to_lowercase() {
            if query_lower.get(q_pos) != Some(&lc) {
                return None;
            }
            q_pos += 1;
        }
        t_idx += 1;
    }
    let end_byte = text_chars
        .get(t_idx)
        .map_or(text_len, |&(byte_idx, _)| byte_idx);
    Some(end_byte)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_column_indexing_and_newline_normalization() {
        let buf = CodeEditorBuffer::new("alpha\r\nbéta\rgamma");
        assert_eq!(buf.line_count(), 3);
        assert_eq!(buf.line(0), Some("alpha"));
        assert_eq!(buf.line(1), Some("béta"));
        assert_eq!(buf.line(2), Some("gamma"));
        assert_eq!(buf.line(3), None);
        assert_eq!(buf.line_len_chars(1), 4);

        let pos = TextPos::new(1, 2); // 't' after multi-byte 'é'
        let byte = buf.pos_to_byte(pos);
        assert_eq!(&buf.text()[byte..byte + 1], "t");
        assert_eq!(buf.byte_to_pos(byte), pos);
        // Mid-char byte offset snaps backward to 'é'
        assert_eq!(buf.byte_to_pos(byte - 1), TextPos::new(1, 1));
    }

    #[test]
    fn cursor_movement_and_preferred_col() {
        let mut buf = CodeEditorBuffer::new("0123456\nab\n0123456");
        buf.set_cursor(TextPos::new(0, 5));
        buf.move_down(false);
        assert_eq!(buf.cursor(), TextPos::new(1, 2));
        buf.move_down(false);
        assert_eq!(buf.cursor(), TextPos::new(2, 5));
        buf.move_up(false);
        assert_eq!(buf.cursor(), TextPos::new(1, 2));

        buf.move_line_start(false);
        assert_eq!(buf.cursor(), TextPos::new(1, 0));
        buf.move_line_end(true);
        assert_eq!(buf.selected_text(), "ab");
    }

    #[test]
    fn editing_insert_backspace_delete() {
        let mut buf = CodeEditorBuffer::new("hello world");
        assert!(!buf.is_dirty());
        buf.set_selection(Selection::new(TextPos::new(0, 6), TextPos::new(0, 11)));
        buf.insert_text("rust");
        assert_eq!(buf.text(), "hello rust");
        assert!(buf.is_dirty());
        assert_eq!(buf.revision(), 1);
        assert_eq!(buf.cursor(), TextPos::new(0, 10));

        buf.backspace();
        assert_eq!(buf.text(), "hello rus");
        buf.move_left(false);
        buf.delete_forward();
        assert_eq!(buf.text(), "hello ru");
        buf.insert_char('!');
        assert_eq!(buf.text(), "hello ru!");
        buf.mark_clean();
        assert!(!buf.is_dirty());
    }

    #[test]
    fn bracket_matching_skips_comments_and_strings() {
        let src = "fn main() {\n    let s = \"}\"; // )\n    let x = [1, (2 + 3)];\n}";
        let mut buf = CodeEditorBuffer::new(src);

        // Cursor on opening `{` at end of line 0
        buf.set_cursor(TextPos::new(0, 10));
        let pair = buf
            .match_bracket_at_cursor()
            .expect("should match outer braces");
        assert_eq!(pair.open, TextPos::new(0, 10));
        assert_eq!(pair.close, TextPos::new(3, 0));
        assert_eq!(pair.bracket, '{');

        // Cursor right after closing `}` on line 3
        buf.set_cursor(TextPos::new(3, 1));
        let rev_pair = buf
            .match_bracket_at_cursor()
            .expect("should match backward");
        assert_eq!(rev_pair, pair);

        // Inside string literal: should not match
        buf.set_cursor(TextPos::new(1, 13));
        assert_eq!(buf.match_bracket_at_cursor(), None);

        // Inner paren
        buf.set_cursor(TextPos::new(2, 16));
        let paren = buf.match_bracket_at_cursor().expect("should match parens");
        assert_eq!(paren.open, TextPos::new(2, 16));
        assert_eq!(paren.close, TextPos::new(2, 22));
    }

    #[test]
    fn rust_tokenizer_covers_core_constructs() {
        let src = concat!(
            "#[derive(Debug)]\n",
            "pub fn greet<'a>(name: &'a str) -> bool {\n",
            "    /* outer /* inner */ end */\n",
            "    let count: u32 = 42;\n",
            "    let raw = r#\"hello \"world\"\"#;\n",
            "    let ch = '\\n';\n",
            "    println!(\"{} {}\", name, count); // comment\n",
            "    true\n",
            "}\n",
        );
        let tokens = tokenize_rust(src);

        // Tokens must tile the entire source string contiguously.
        let mut expected_byte = 0usize;
        for tok in &tokens {
            assert_eq!(tok.start_byte, expected_byte);
            assert!(tok.end_byte > tok.start_byte);
            expected_byte = tok.end_byte;
        }
        assert_eq!(expected_byte, src.len());

        let has = |kind: TokenKind, slice: &str| {
            tokens
                .iter()
                .any(|t| t.kind == kind && &src[t.start_byte..t.end_byte] == slice)
        };

        assert!(has(TokenKind::Attribute, "#[derive(Debug)]"));
        assert!(has(TokenKind::Keyword, "pub"));
        assert!(has(TokenKind::Keyword, "fn"));
        assert!(has(TokenKind::Lifetime, "'a"));
        assert!(has(TokenKind::TypeKeyword, "str"));
        assert!(has(TokenKind::TypeKeyword, "bool"));
        assert!(has(TokenKind::TypeKeyword, "u32"));
        assert!(has(TokenKind::Comment, "/* outer /* inner */ end */"));
        assert!(has(TokenKind::Comment, "// comment"));
        assert!(has(TokenKind::Number, "42"));
        assert!(has(TokenKind::String, "r#\"hello \"world\"\"#"));
        assert!(has(TokenKind::Char, "'\\n'"));
        assert!(has(TokenKind::Macro, "println!"));
        assert!(has(TokenKind::Literal, "true"));
        assert!(has(TokenKind::Operator, "->"));
    }

    #[test]
    fn find_and_replace_operations() {
        let mut buf = CodeEditorBuffer::new("Foo foo foobar FOO");

        let opts_ci = FindOptions {
            case_sensitive: false,
            whole_word: false,
            wrap_around: true,
        };
        assert_eq!(buf.find_all("foo", opts_ci).len(), 4);

        let opts_word = FindOptions {
            case_sensitive: false,
            whole_word: true,
            wrap_around: true,
        };
        let word_matches = buf.find_all("foo", opts_word);
        assert_eq!(word_matches.len(), 3);
        assert_eq!(
            word_matches[0],
            TextRange::new(TextPos::new(0, 0), TextPos::new(0, 3))
        );
        assert_eq!(
            word_matches[1],
            TextRange::new(TextPos::new(0, 4), TextPos::new(0, 7))
        );
        assert_eq!(
            word_matches[2],
            TextRange::new(TextPos::new(0, 15), TextPos::new(0, 18))
        );

        // Wrap-around find_next & find_prev
        let last_end = TextPos::new(0, 18);
        assert_eq!(
            buf.find_next("foo", last_end, opts_word),
            Some(word_matches[0])
        );
        assert_eq!(
            buf.find_prev("foo", TextPos::ZERO, opts_word),
            Some(word_matches[2])
        );

        // Select and replace current
        buf.set_cursor(TextPos::ZERO);
        let found = buf.find_and_select_next("foo", opts_word);
        assert_eq!(found, Some(word_matches[0]));
        assert!(buf.replace_current("foo", "bar", opts_word));
        assert_eq!(buf.text(), "bar foo foobar FOO");

        // Replace all whole-word matches
        let replaced = buf.replace_all("foo", "baz", opts_word);
        assert_eq!(replaced, 2);
        assert_eq!(buf.text(), "bar baz foobar baz");
    }

    #[test]
    fn tokens_for_line_filters_multiline_tokens() {
        let buf = CodeEditorBuffer::new("let x = 1;\n/* line1\nline2 */\nlet y = 2;");
        let line1_tokens = buf.tokens_for_line(1);
        assert!(line1_tokens.iter().any(|t| t.kind == TokenKind::Comment));
        let line2_tokens = buf.tokens_for_line(2);
        assert!(line2_tokens.iter().any(|t| t.kind == TokenKind::Comment));
        assert!(buf.tokens_for_line(99).is_empty());
    }
}

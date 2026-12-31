//! Reusable pure text editing model (Stage E / E10; multiline in Stage F).
//!
//! View modules keep their own draft `String` buffers (so existing filtering,
//! dirty tracking, redaction and projection sync stay untouched) and hold one
//! [`Caret`] per editable field. The functions in this module are the shared
//! editing model: caret movement (Left / Right / Home / End / word jumps with
//! Shift selection), select-all, insert-at-caret (typing, paste, IME commit,
//! replacing the selection), Backspace / Delete, and copy / cut of the
//! selection. Positions are Unicode scalar values (`char` counts), never UTF-8
//! byte offsets, so CJK text and surrogate-pair characters edit correctly.
//!
//! The same model covers multiline buffers: `Up` / `Down` move by logical
//! line (keeping the column where possible), `Home` / `End` stop at the
//! current line's edges, and `DocHome` / `DocEnd` jump to the whole buffer.
//! [`multiline_with_caret`] is the matching paint helper.
//!
//! A selection exists whenever `anchor != pos`; `anchor == pos` is a collapsed
//! caret. `pos` is always the moving end, `anchor` the fixed end (GPUI
//! `UTF16Selection` convention), and [`Caret::selected_range`] returns the
//! ordered range.
//!
//! The model is pure (no clipboard / OS): callers perform the clipboard side
//! themselves after [`cut`] / [`Caret::selection`]. [`line_with_caret`] is the
//! matching paint helper for a focused single-line field (text pieces, a
//! selection wash and a 1px caret at the real caret position).

/// Caret + selection anchor of one text buffer, in `char` indices.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Caret {
    /// Moving end of the selection (or the caret when collapsed).
    pub pos: usize,
    /// Fixed end of the selection; equal to `pos` when nothing is selected.
    pub anchor: usize,
}

/// Caret motions understood by [`move_caret`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motion {
    Left,
    Right,
    Home,
    End,
    WordLeft,
    WordRight,
    /// One logical line up, keeping the column where possible.
    Up,
    /// One logical line down, keeping the column where possible.
    Down,
    /// Start of the whole buffer (`Ctrl+Home`).
    DocHome,
    /// End of the whole buffer (`Ctrl+End`).
    DocEnd,
}

/// Number of Unicode scalar values in `text`.
#[must_use]
pub fn char_len(text: &str) -> usize {
    text.chars().count()
}

/// Byte offset of the `char_idx`-th character (clamped to `text.len()`).
#[must_use]
pub fn byte_index(text: &str, char_idx: usize) -> usize {
    text.char_indices()
        .nth(char_idx)
        .map_or(text.len(), |(byte, _)| byte)
}

impl Caret {
    /// Collapsed caret at `pos` (clamped later by [`Self::clamp`]).
    #[must_use]
    pub fn at(pos: usize) -> Self {
        Self { pos, anchor: pos }
    }

    /// Collapsed caret at the end of `text`.
    #[must_use]
    pub fn end_of(text: &str) -> Self {
        let end = char_len(text);
        Self {
            pos: end,
            anchor: end,
        }
    }

    /// Clamp both ends into `0..=char_len(text)` (and keep `anchor` valid).
    pub fn clamp(&mut self, text: &str) {
        let len = char_len(text);
        self.pos = self.pos.min(len);
        self.anchor = self.anchor.min(len);
    }

    /// Drop any selection, keeping the caret where it is.
    pub fn collapse(&mut self) {
        self.anchor = self.pos;
    }

    /// Whether a non-empty selection exists.
    #[must_use]
    pub fn has_selection(&self) -> bool {
        self.anchor != self.pos
    }

    /// Ordered selected char range, or `None` when collapsed.
    #[must_use]
    pub fn selected_range(&self) -> Option<(usize, usize)> {
        if self.anchor == self.pos {
            None
        } else if self.anchor < self.pos {
            Some((self.anchor, self.pos))
        } else {
            Some((self.pos, self.anchor))
        }
    }

    /// Selected substring of `text` (clamped to the buffer), if any.
    #[must_use]
    pub fn selection<'a>(&self, text: &'a str) -> Option<&'a str> {
        let (start, end) = self.selected_range()?;
        let len = char_len(text);
        let (start, end) = (start.min(len), end.min(len));
        if start >= end {
            return None;
        }
        Some(&text[byte_index(text, start)..byte_index(text, end)])
    }
}

/// Insert `addition` at the caret, replacing the selection (if any). The caret
/// collapses just after the inserted text. Returns `true` when the buffer
/// changed; an empty `addition` is a no-op.
pub fn insert(text: &mut String, caret: &mut Caret, addition: &str) -> bool {
    if addition.is_empty() {
        return false;
    }
    caret.clamp(text);
    let (start, end) = caret.selected_range().unwrap_or((caret.pos, caret.pos));
    let (start, end) = (start.min(char_len(text)), end.min(char_len(text)));
    let from = byte_index(text, start);
    let to = byte_index(text, end);
    text.replace_range(from..to, addition);
    let new_pos = start + char_len(addition);
    *caret = Caret::at(new_pos);
    true
}

/// Backspace: delete the selection, or the character before the caret.
pub fn backspace(text: &mut String, caret: &mut Caret) -> bool {
    caret.clamp(text);
    if let Some((start, end)) = caret.selected_range() {
        let from = byte_index(text, start.min(char_len(text)));
        let to = byte_index(text, end.min(char_len(text)));
        if from < to {
            text.replace_range(from..to, "");
        }
        *caret = Caret::at(start);
        return true;
    }
    if caret.pos == 0 {
        return false;
    }
    let pos = caret.pos.min(char_len(text));
    if pos == 0 {
        return false;
    }
    let from = byte_index(text, pos - 1);
    let to = byte_index(text, pos);
    text.replace_range(from..to, "");
    *caret = Caret::at(pos - 1);
    true
}

/// Delete forward: delete the selection, or the character at the caret.
pub fn delete(text: &mut String, caret: &mut Caret) -> bool {
    caret.clamp(text);
    let len = char_len(text);
    if let Some((start, end)) = caret.selected_range() {
        let from = byte_index(text, start.min(len));
        let to = byte_index(text, end.min(len));
        if from < to {
            text.replace_range(from..to, "");
        }
        *caret = Caret::at(start.min(len));
        return true;
    }
    if caret.pos >= len {
        return false;
    }
    let from = byte_index(text, caret.pos);
    let to = byte_index(text, caret.pos + 1);
    text.replace_range(from..to, "");
    caret.anchor = caret.pos;
    true
}

/// Move the caret by `motion`. With `extend` the fixed anchor is kept (Shift
/// selection); without it the selection (if any) collapses and the caret moves.
/// Returns `true` when the caret / selection changed.
pub fn move_caret(text: &str, caret: &mut Caret, motion: Motion, extend: bool) -> bool {
    caret.clamp(text);
    let len = char_len(text);
    let before = *caret;
    let selection = caret.selected_range();
    // With a selection and no Shift, Left/Right collapse to the selection edge
    // instead of stepping from the moving end (Windows edit-control contract).
    if !extend {
        if let Some((start, end)) = selection {
            let collapsed = match motion {
                Motion::Left => start,
                Motion::Right => end,
                Motion::Home => logical_line_start(text, start),
                Motion::End => logical_line_end(text, end),
                Motion::WordLeft => {
                    caret.pos = start;
                    word_boundary(text, start, true, len)
                }
                Motion::WordRight => {
                    caret.pos = end;
                    word_boundary(text, end, false, len)
                }
                Motion::Up => vertical_target(text, start, true).unwrap_or(start),
                Motion::Down => vertical_target(text, end, false).unwrap_or(end),
                Motion::DocHome => 0,
                Motion::DocEnd => len,
            };
            *caret = Caret::at(collapsed);
        } else {
            let target = match motion {
                Motion::Left => caret.pos.saturating_sub(1),
                Motion::Right => (caret.pos + 1).min(len),
                Motion::Home => logical_line_start(text, caret.pos),
                Motion::End => logical_line_end(text, caret.pos),
                Motion::WordLeft => word_boundary(text, caret.pos, true, len),
                Motion::WordRight => word_boundary(text, caret.pos, false, len),
                Motion::Up => vertical_target(text, caret.pos, true).unwrap_or(caret.pos),
                Motion::Down => vertical_target(text, caret.pos, false).unwrap_or(caret.pos),
                Motion::DocHome => 0,
                Motion::DocEnd => len,
            };
            *caret = Caret::at(target);
        }
    } else {
        // Shift+move: keep the anchor (a collapsed caret's anchor is its old
        // position, so the selection grows from where the caret was).
        let from = caret.pos;
        let target = match motion {
            Motion::Left => from.saturating_sub(1),
            Motion::Right => (from + 1).min(len),
            Motion::Home => logical_line_start(text, from),
            Motion::End => logical_line_end(text, from),
            Motion::WordLeft => word_boundary(text, from, true, len),
            Motion::WordRight => word_boundary(text, from, false, len),
            Motion::Up => vertical_target(text, from, true).unwrap_or(from),
            Motion::Down => vertical_target(text, from, false).unwrap_or(from),
            Motion::DocHome => 0,
            Motion::DocEnd => len,
        };
        caret.pos = target;
    }
    *caret != before
}

/// Start char index of the logical line containing `pos` (`0` or just after a
/// newline).
fn logical_line_start(text: &str, pos: usize) -> usize {
    let pos = pos.min(char_len(text));
    text.chars()
        .take(pos)
        .collect::<Vec<_>>()
        .iter()
        .rposition(|character| *character == '\n')
        .map_or(0, |index| index + 1)
}

/// Char index of the newline ending the logical line containing `pos`, or the
/// buffer length for the last line.
fn logical_line_end(text: &str, pos: usize) -> usize {
    let len = char_len(text);
    let pos = pos.min(len);
    text.chars()
        .skip(pos)
        .position(|character| character == '\n')
        .map_or(len, |offset| pos + offset)
}

/// Move one logical line up or down, keeping the column (clamped to the
/// target line's length). `None` at the first / last line, so callers keep the
/// caret in place without consuming a selection.
fn vertical_target(text: &str, pos: usize, up: bool) -> Option<usize> {
    let len = char_len(text);
    let pos = pos.min(len);
    let start = logical_line_start(text, pos);
    let end = logical_line_end(text, pos);
    let column = pos - start;
    if up {
        if start == 0 {
            return None;
        }
        let previous_end = start - 1;
        let previous_start = logical_line_start(text, previous_end);
        Some(previous_start + column.min(previous_end - previous_start))
    } else {
        if end >= len {
            return None;
        }
        let next_start = end + 1;
        let next_end = logical_line_end(text, next_start);
        Some(next_start + column.min(next_end - next_start))
    }
}

/// Word boundary from `from` in `left`/`right` direction: skip whitespace,
/// then skip the run of non-whitespace characters (so Ctrl+Left/Right lands on
/// the edge of a word; punctuation is grouped with the word it touches).
fn word_boundary(text: &str, from: usize, left: bool, len: usize) -> usize {
    let chars: Vec<char> = text.chars().collect();
    let from = from.min(chars.len());
    if left {
        let mut i = from;
        while i > 0 && chars[i - 1].is_whitespace() {
            i -= 1;
        }
        while i > 0 && !chars[i - 1].is_whitespace() {
            i -= 1;
        }
        i
    } else {
        let mut i = from.min(len);
        while i < len && chars[i].is_whitespace() {
            i += 1;
        }
        while i < len && !chars[i].is_whitespace() {
            i += 1;
        }
        i
    }
}

/// Select the whole buffer (`anchor = 0`, `pos = len`). Returns `true` when the
/// buffer is non-empty.
pub fn select_all(text: &str, caret: &mut Caret) -> bool {
    let len = char_len(text);
    if len == 0 {
        *caret = Caret::default();
        return false;
    }
    *caret = Caret {
        pos: len,
        anchor: 0,
    };
    true
}

/// Cut the selected text out of `text`: returns the removed substring and
/// collapses the caret to the cut start. `None` when nothing is selected.
pub fn cut(text: &mut String, caret: &mut Caret) -> Option<String> {
    let selected = caret.selection(text).map(str::to_owned)?;
    let (start, end) = caret.selected_range()?;
    let len = char_len(text);
    let (start, end) = (start.min(len), end.min(len));
    let from = byte_index(text, start);
    let to = byte_index(text, end);
    if from < to {
        text.replace_range(from..to, "");
    }
    *caret = Caret::at(start);
    Some(selected)
}

/// Paint a focused single-line buffer as a flex row of text pieces with a
/// selection wash and a 1px caret at the model's caret position.
///
/// `display` is what is painted: the plain draft text, or the already-masked
/// bullets of a secret field (one bullet per buffer character, so the
/// char-indexed `caret` maps 1:1 and the raw secret never reaches this
/// helper). The returned row is `flex_1` / `min_w_0` / `overflow_hidden`; the
/// caller wraps it in its own fixed-width/background field container.
#[must_use]
pub fn line_with_caret(
    display: &str,
    caret: Caret,
    font_size: f32,
    text_color: gpui::Rgba,
    caret_color: gpui::Rgba,
    selection_color: gpui::Rgba,
) -> gpui::Div {
    // Stage F / task-4: inside a tool window's IME paint scope this row is
    // rendered by the preedit-aware helper (composing text at the caret, plus
    // the caret bounds probe). Outside a scope the code below is unchanged.
    if let Some(preedit) = super::ime_preedit::current_preedit() {
        return super::ime_preedit::line_with_caret_and_preedit(
            display,
            caret,
            &preedit,
            font_size,
            text_color,
            caret_color,
            selection_color,
        );
    }
    use gpui::{div, prelude::*, px, SharedString};
    let chars: Vec<char> = display.chars().collect();
    let len = chars.len();
    let mut state = caret;
    state.clamp(display);
    let (sel_start, sel_end) = state
        .selected_range()
        .map_or((state.pos, state.pos), |(start, end)| {
            (start.min(len), end.min(len))
        });
    let pos = state.pos.min(len);
    let text_at =
        |from: usize, to: usize| -> String { chars[from.min(len)..to.min(len)].iter().collect() };
    let piece = |range: (usize, usize), selected: bool| -> gpui::Div {
        let mut d = div()
            .flex_none()
            .text_size(px(font_size))
            .text_color(text_color);
        if selected {
            d = d.bg(selection_color);
        }
        d.child(SharedString::from(text_at(range.0, range.1)))
    };
    let caret_bar = || div().flex_none().w(px(1.0)).h(px(16.0)).bg(caret_color);
    let mut inner = div()
        .flex()
        .flex_row()
        .items_center()
        .flex_1()
        .min_w_0()
        .overflow_hidden();
    if sel_start < sel_end {
        // Caret sits at the moving end of the selection: before the wash when
        // the selection starts at the caret, after it when anchored.
        let caret_at_start = pos <= sel_start;
        if sel_start > 0 {
            inner = inner.child(piece((0, sel_start), false));
        }
        if caret_at_start {
            inner = inner.child(caret_bar());
        }
        inner = inner.child(piece((sel_start, sel_end), true));
        if !caret_at_start {
            inner = inner.child(caret_bar());
        }
        if sel_end < len {
            inner = inner.child(piece((sel_end, len), false));
        }
    } else if pos == len {
        inner = inner.child(piece((0, len), false)).child(caret_bar());
    } else if pos == 0 {
        inner = inner.child(caret_bar()).child(piece((0, len), false));
    } else {
        inner = inner
            .child(piece((0, pos), false))
            .child(caret_bar())
            .child(piece((pos, len), false));
    }
    inner
}

/// Paint a focused multiline buffer: one flex-wrap row per logical line, one
/// cell per character (masked fields pass bullets, so the raw secret never
/// reaches this helper), a selection wash per character and a 1px caret at the
/// model's caret position. Splitting cells at character boundaries lets the
/// caret and selection wrap together with long lines.
///
/// `Caret` uses the same `char` indices as [`line_with_caret`], including
/// newlines; a position at a line's end sits before that line's newline and a
/// position right after it starts the next line.
#[must_use]
pub fn multiline_with_caret(
    display: &str,
    caret: Caret,
    font_size: f32,
    text_color: gpui::Rgba,
    caret_color: gpui::Rgba,
    selection_color: gpui::Rgba,
) -> gpui::Div {
    use gpui::{div, prelude::*, px, SharedString};
    let chars: Vec<char> = display.chars().collect();
    let len = chars.len();
    let mut state = caret;
    state.clamp(display);
    let (sel_start, sel_end) = state
        .selected_range()
        .map_or((state.pos, state.pos), |(start, end)| {
            (start.min(len), end.min(len))
        });
    let pos = state.pos.min(len);
    let row_height = (font_size * 1.5).max(18.0);
    let mut lines: Vec<(usize, usize)> = Vec::new();
    let mut line_start = 0;
    for (index, character) in chars.iter().enumerate() {
        if *character == '\n' {
            lines.push((line_start, index));
            line_start = index + 1;
        }
    }
    lines.push((line_start, len));

    let mut outer = div()
        .flex()
        .flex_col()
        .items_start()
        .w_full()
        .flex_1()
        .min_w_0()
        .text_size(px(font_size));
    for (line_start, line_end) in lines {
        let mut row = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .w_full()
            .min_h(px(row_height));
        let caret_here = pos >= line_start && pos <= line_end;
        let caret_local = if caret_here {
            Some(pos - line_start)
        } else {
            None
        };
        let line_len = line_end - line_start;
        for offset in 0..line_len {
            if caret_local == Some(offset) {
                row = row.child(div().flex_none().w(px(1.0)).h(px(16.0)).bg(caret_color));
            }
            let index = line_start + offset;
            let mut cell = div()
                .flex_none()
                .text_size(px(font_size))
                .text_color(text_color)
                .child(SharedString::from(chars[index].to_string()));
            if (sel_start..sel_end).contains(&index) {
                cell = cell.bg(selection_color);
            }
            row = row.child(cell);
        }
        if caret_local == Some(line_len) {
            row = row.child(div().flex_none().w(px(1.0)).h(px(16.0)).bg(caret_color));
        }
        // A selected newline is invisible; paint a selected trailing space so
        // the selection visibly spans line breaks too.
        if line_end < len && (sel_start..sel_end).contains(&line_end) {
            row = row.child(
                div()
                    .flex_none()
                    .text_size(px(font_size))
                    .bg(selection_color)
                    .child(SharedString::from(" ")),
            );
        }
        outer = outer.child(row);
    }
    outer
}

#[cfg(test)]
mod tests {
    use super::*;

    // Test helper mirrors `move_caret`'s `&str` input; the `&mut String` call
    // sites only need shared text, so the `ptr_arg` lint is not useful here.
    #[allow(clippy::ptr_arg)]
    fn edit(text: &mut String, caret: &mut Caret, key: Motion, extend: bool) -> bool {
        move_caret(text, caret, key, extend)
    }

    #[test]
    fn insert_at_caret_middle_and_end_handles_unicode() {
        let mut text = "你好世界".to_owned();
        let mut caret = Caret::end_of(&text);
        assert!(insert(&mut text, &mut caret, "！"));
        assert_eq!(text, "你好世界！");
        assert_eq!(caret, Caret::at(5));
        edit(&mut text, &mut caret, Motion::Left, false);
        edit(&mut text, &mut caret, Motion::Left, false);
        assert_eq!(caret, Caret::at(3));
        assert!(insert(&mut text, &mut caret, "美丽"));
        assert_eq!(text, "你好世美丽界！");
        assert_eq!(caret, Caret::at(5));
        // surrogate-pair / 4-byte scalar: one caret step, never splits bytes
        let mut emoji = "a😀b".to_owned();
        let mut c = Caret::end_of(&emoji);
        assert!(move_caret(&emoji, &mut c, Motion::Left, false));
        assert_eq!(c, Caret::at(2));
        assert!(backspace(&mut emoji, &mut c));
        assert_eq!(emoji, "ab");
        assert_eq!(c, Caret::at(1));
    }

    #[test]
    fn typing_paste_or_ime_commit_replaces_the_selection() {
        let mut text = "abcde".to_owned();
        let mut caret = Caret::end_of(&text);
        edit(&mut text, &mut caret, Motion::Home, false);
        edit(&mut text, &mut caret, Motion::Right, true);
        edit(&mut text, &mut caret, Motion::Right, true);
        assert_eq!(caret.selection(&text), Some("ab"));
        // multi-character IME commit replaces "ab" as one edit
        assert!(insert(&mut text, &mut caret, "你好"));
        assert_eq!(text, "你好cde");
        assert_eq!(caret, Caret::at(2));
        assert!(!caret.has_selection());
    }

    #[test]
    fn backspace_and_delete_cover_selection_and_boundaries() {
        let mut text = "abc".to_owned();
        let mut caret = Caret::at(0);
        assert!(!backspace(&mut text, &mut caret));
        assert!(delete(&mut text, &mut caret));
        assert_eq!(text, "bc");
        assert_eq!(caret, Caret::at(0));
        caret = Caret::at(2);
        assert!(!delete(&mut text, &mut caret));
        assert!(backspace(&mut text, &mut caret));
        assert_eq!(text, "b");
        assert_eq!(caret, Caret::at(1));
        // selection: Delete removes "b" without moving past the end
        let mut text = "abcdef".to_owned();
        let mut caret = Caret::end_of(&text);
        edit(&mut text, &mut caret, Motion::Home, false);
        for _ in 0..2 {
            edit(&mut text, &mut caret, Motion::Right, true);
        }
        assert!(delete(&mut text, &mut caret));
        assert_eq!(text, "cdef");
        assert_eq!(caret, Caret::at(0));
        assert!(!caret.has_selection());
    }

    #[test]
    fn shift_arrows_home_end_selection_and_collapse() {
        let mut text = "hello world".to_owned();
        let mut caret = Caret::at(5);
        assert!(edit(&mut text, &mut caret, Motion::Left, true));
        assert_eq!(caret.selection(&text), Some("o"));
        assert_eq!(caret, Caret { pos: 4, anchor: 5 });
        // Anchor is the original caret (5): Shift+End extends from there.
        assert!(edit(&mut text, &mut caret, Motion::End, true));
        assert_eq!(caret.selection(&text), Some(" world"));
        // non-extending Left collapses to the selection start
        assert!(edit(&mut text, &mut caret, Motion::Left, false));
        assert_eq!(caret, Caret::at(5));
        // extending past the end clamps
        edit(&mut text, &mut caret, Motion::End, true);
        assert_eq!(caret.selection(&text), Some(" world"));
        edit(&mut text, &mut caret, Motion::Home, false);
        assert_eq!(caret, Caret::at(0));
        assert!(edit(&mut text, &mut caret, Motion::Right, true));
        assert_eq!(caret.selection(&text), Some("h"));
        assert!(edit(&mut text, &mut caret, Motion::Right, true));
        assert_eq!(caret.selection(&text), Some("he"));
    }

    #[test]
    fn word_motion_skips_whitespace_and_selects_words() {
        let mut text = "alpha beta  gamma".to_owned();
        let mut caret = Caret::at(0);
        edit(&mut text, &mut caret, Motion::WordRight, false);
        assert_eq!(caret, Caret::at(5));
        edit(&mut text, &mut caret, Motion::WordRight, false);
        assert_eq!(caret, Caret::at(10));
        edit(&mut text, &mut caret, Motion::WordRight, false);
        assert_eq!(caret, Caret::at(17));
        edit(&mut text, &mut caret, Motion::WordLeft, false);
        assert_eq!(caret, Caret::at(12));
        // Ctrl+Shift+Right selects the next word
        caret = Caret::at(0);
        edit(&mut text, &mut caret, Motion::WordRight, true);
        assert_eq!(caret.selection(&text), Some("alpha"));
    }

    #[test]
    fn select_all_copy_cut_and_paste_roundtrip() {
        let mut text = "one two".to_owned();
        let mut caret = Caret::default();
        assert!(select_all(&text, &mut caret));
        assert_eq!(caret.selection(&text), Some("one two"));
        // copy leaves the buffer intact
        let copied = caret.selection(&text).map(str::to_owned);
        assert_eq!(copied.as_deref(), Some("one two"));
        // cut removes the selection and collapses at its start
        let cut_text = cut(&mut text, &mut caret);
        assert_eq!(cut_text.as_deref(), Some("one two"));
        assert_eq!(text, "");
        assert_eq!(caret, Caret::at(0));
        // paste (insert-at-caret) restores it
        assert!(insert(&mut text, &mut caret, "one two"));
        assert_eq!(text, "one two");
        assert_eq!(caret, Caret::at(7));
        // cut with nothing selected is a no-op
        assert!(cut(&mut text, &mut caret).is_none());
        assert_eq!(text, "one two");
    }

    #[test]
    fn clamp_handles_shrinking_buffers_and_empty_text() {
        let mut caret = Caret { pos: 9, anchor: 99 };
        caret.clamp("ab");
        assert_eq!(caret, Caret { pos: 2, anchor: 2 });
        let mut text = String::new();
        let mut empty = Caret::default();
        assert!(!backspace(&mut text, &mut empty));
        assert!(!delete(&mut text, &mut empty));
        assert!(!select_all(&text, &mut empty));
        assert!(!move_caret(&text, &mut empty, Motion::Left, false));
        assert!(!insert(&mut text, &mut empty, ""));
        assert_eq!(text, "");
    }

    #[test]
    fn multiline_motions_cross_lines_and_home_end_stay_in_the_logical_line() {
        let mut text = "alpha\nb\nhello world".to_owned();
        let mut caret = Caret::end_of(&text);
        assert_eq!(caret.pos, 19);
        // End sits at the last line's end; Home goes to its start (not 0).
        edit(&mut text, &mut caret, Motion::Home, false);
        assert_eq!(caret.pos, 8);
        // Start the vertical walk again from the last line's end (column 11).
        edit(&mut text, &mut caret, Motion::End, false);
        edit(&mut text, &mut caret, Motion::Up, false);
        // Short middle line clamps the column to its end.
        assert_eq!(caret.pos, 7);
        edit(&mut text, &mut caret, Motion::Up, false);
        assert_eq!(caret.pos, 1);
        // Up on the first line is a no-op; Down then keeps the clamped column.
        assert!(!edit(&mut text, &mut caret, Motion::Up, false));
        edit(&mut text, &mut caret, Motion::Down, false);
        assert_eq!(caret.pos, 7);
        edit(&mut text, &mut caret, Motion::Down, false);
        assert_eq!(caret.pos, 9);
        // Shift+Down extends from the anchor and Shift+Home to the line start.
        caret = Caret::at(2);
        edit(&mut text, &mut caret, Motion::Down, true);
        assert_eq!(caret.selection(&text), Some("pha\nb"));
        edit(&mut text, &mut caret, Motion::Home, true);
        assert_eq!(caret.selection(&text), Some("pha\n"));
        // Ctrl+Home / Ctrl+End reach the whole-buffer edges.
        edit(&mut text, &mut caret, Motion::DocEnd, true);
        assert_eq!(caret.selection(&text), Some("pha\nb\nhello world"));
        edit(&mut text, &mut caret, Motion::DocHome, false);
        assert_eq!(caret, Caret::at(0));
        // Left / Right cross newlines one scalar at a time.
        edit(&mut text, &mut caret, Motion::End, false);
        assert_eq!(caret.pos, 5);
        edit(&mut text, &mut caret, Motion::Right, false);
        assert_eq!(caret.pos, 6);
        edit(&mut text, &mut caret, Motion::Left, false);
        assert_eq!(caret.pos, 5);
    }

    #[test]
    fn multiline_selection_survives_edit_operations_and_caret_clamps() {
        let mut text = "one\ntwo\nthree".to_owned();
        let mut caret = Caret::at(2);
        edit(&mut text, &mut caret, Motion::Down, true);
        edit(&mut text, &mut caret, Motion::End, true);
        assert_eq!(caret.selection(&text), Some("e\ntwo"));
        assert!(insert(&mut text, &mut caret, "X"));
        assert_eq!(text, "onX\nthree");
        assert_eq!(caret, Caret::at(3));
        // Delete / Backspace operate at the model caret and on selections.
        let mut caret = Caret::at(2);
        assert!(delete(&mut text, &mut caret));
        assert_eq!(text, "on\nthree");
        assert!(select_all(&text, &mut caret));
        assert!(backspace(&mut text, &mut caret));
        assert_eq!(text, "");
        let mut clamped = Caret {
            pos: 99,
            anchor: 50,
        };
        clamped.clamp(&text);
        assert_eq!(clamped, Caret::at(0));
        // Empty text has one empty line; all motions are stable no-ops.
        let mut empty_caret = Caret::at(0);
        assert!(!move_caret("", &mut empty_caret, Motion::Up, false));
        assert!(!move_caret("", &mut empty_caret, Motion::Down, false));
        assert!(!move_caret("", &mut empty_caret, Motion::Home, false));
        assert!(!move_caret("", &mut empty_caret, Motion::End, false));
    }

    #[test]
    fn multiline_paint_helper_handles_carets_on_every_line_boundary() {
        // Regression: `caret_here.then_some(pos - line_start)` evaluated its
        // subtraction eagerly and panicked with overflow whenever the caret
        // was not on the current line (for example at position 0 on "ab\ncd").
        let color = gpui::Rgba {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 1.0,
        };
        for text in ["ab\ncd", "one\ntwo\nthree", "\n", "a\n\nb"] {
            for pos in 0..=char_len(text) {
                let caret = Caret::at(pos);
                let _ = multiline_with_caret(text, caret, 12.0, color, color, color);
                let selected = Caret {
                    pos,
                    anchor: pos.min(1),
                };
                let _ = multiline_with_caret(text, selected, 12.0, color, color, color);
            }
        }
    }
}

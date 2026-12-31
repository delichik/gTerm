//! Inline IME preedit for GPUI text surfaces (Stage F / task-4).
//!
//! Until Stage F the GPUI shell was **commit-only**: the Windows backend has
//! always forwarded `WM_IME_COMPOSITION` (`GCS_COMPSTR`) through
//! `EntityInputHandler::replace_and_mark_text_in_range`, but `ShellView` only
//! remembered the string and painted nothing. This module adds the missing
//! piece without touching the Host or the editable buffers:
//!
//! * [`ImePreedit`] is the composing text + caret for one window. The window's
//!   preedit lives in `ShellView::ime_preedit`; it is **never** written into a
//!   terminal, a field buffer, or a Host UI call, so a half-composed `nihao`
//!   cannot leak to the PTY or to a Host-projected value.
//! * [`line_with_caret_and_preedit`] paints a single-line field's composing
//!   text at the caret (underlined), between the text before and after it. It
//!   mirrors [`super::text_edit::line_with_caret`] and is selected through the
//!   thread-local paint scope below, so every field that already paints its
//!   focused buffer with `line_with_caret` gets inline preedit without a
//!   per-field render rewrite.
//! * [`terminal_preedit_layer`] builds the absolute overlay painted over the
//!   terminal bitmap at the Host-reported cursor cell (the terminal cursor is
//!   carried on `TerminalSlot::Image`; no PTY bytes are involved).
//!
//! Scope of the paint scope: `ShellView::render_tool` enters
//! [`paint_scope`] before building a tool window's overlay and drops the guard
//! afterwards. Dialogs' `if value.is_empty()` placeholder branches only consult
//! [`is_painting`] in fields wired for inline preedit (Auth + Logging today);
//! a non-empty focused field in any dialog using `line_with_caret` already
//! paints the preedit through the shared helper.
//!
//! Commit/cancel stays with the platform callback: on `GCS_RESULTSTR` the
//! backend calls `replace_text_in_range(None, result)` (the existing commit
//! path: Host `send_active_terminal_input` in the terminal, the tool field's
//! synthetic `ime-commit` key in a tool window) and `ShellView` clears the
//! preedit; on `Esc` Microsoft Pinyin sends an empty `GCS_COMPSTR`
//! (`replace_and_mark_text_in_range(None, "", ...)`), which clears it as well.
//! `WM_IME_ENDCOMPOSITION` additionally calls `unmark_text`.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use gpui::{div, prelude::*, px, Bounds, Div, Pixels, Rgba, SharedString};

use super::text_edit::Caret;
use super::theme::Theme;

/// Active IME composition of one window: composing text + caret position
/// (Unicode scalar values inside `text`).
///
/// `text` is the full composition string the IME reported (Windows sends the
/// cumulative `GCS_COMPSTR` on every update), not a delta.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImePreedit {
    text: String,
    cursor: usize,
}

impl ImePreedit {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The composing text (empty when no composition is active).
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Caret inside [`Self::text`] in `char` indices (`0..=char_len`).
    #[must_use]
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Whether non-empty composing text is shown at the caret.
    #[must_use]
    pub fn is_active(&self) -> bool {
        !self.text.is_empty()
    }

    /// Drop the composition. Returns `true` when something was active.
    pub fn clear(&mut self) -> bool {
        let was_active = !self.text.is_empty();
        self.text.clear();
        self.cursor = 0;
        was_active
    }

    /// Apply one `replace_and_mark_text_in_range` update.
    ///
    /// * `new_text` replaces the previous composition (the Windows backend
    ///   always passes the whole current `GCS_COMPSTR`; an empty string is how
    ///   Microsoft Pinyin reports a cancelled composition).
    /// * `new_selected_range`, when present, is the IME caret inside `new_text`
    ///   in **UTF-16 code units** (GPUI's input-handler contract); it is
    ///   converted to a `char` index. Without it the caret sits at the end.
    ///
    /// Returns `true` when the stored preedit changed.
    pub fn mark(&mut self, new_text: &str, new_selected_range: Option<Range<usize>>) -> bool {
        let next = if new_text.is_empty() {
            Self::default()
        } else {
            let len = new_text.chars().count();
            let cursor = new_selected_range
                .map_or(len, |range| utf16_to_char_index(new_text, range.start))
                .min(len);
            Self {
                text: new_text.to_owned(),
                cursor,
            }
        };
        let changed = *self != next;
        *self = next;
        changed
    }
}

/// Convert a UTF-16 code-unit offset inside `text` into a `char` index.
///
/// Out-of-range offsets clamp to the end; an offset inside a surrogate pair
/// clamps to the boundary after that scalar (never splits a character).
#[must_use]
pub fn utf16_to_char_index(text: &str, utf16_index: usize) -> usize {
    let mut units = 0usize;
    for (char_index, ch) in text.chars().enumerate() {
        if units >= utf16_index {
            return char_index;
        }
        units += ch.len_utf16();
    }
    text.chars().count()
}

/// One painted piece of a focused single-line field (see [`display_pieces`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisplayPiece {
    /// Committed buffer text; `true` when it lies inside the selection wash.
    Text(String, bool),
    /// Composing (preedit) text, painted underlined.
    Preedit(String),
    /// The 1px caret bar.
    Caret,
}

/// Split a focused field's `display` + `caret` + active `preedit` into paint
/// pieces.
///
/// With an active preedit the composition is shown at the caret (replacing the
/// selection visually when one exists: a commit will replace it). The caret
/// sits at the IME cursor inside the composition. Without a preedit the order
/// matches [`super::text_edit::line_with_caret`] exactly (caret at the moving
/// end of a selection).
#[must_use]
pub fn display_pieces(display: &str, caret: Caret, preedit: &ImePreedit) -> Vec<DisplayPiece> {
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
    let mut pieces = Vec::new();
    let push_text = |pieces: &mut Vec<DisplayPiece>, from: usize, to: usize, sel: bool| {
        if from < to {
            pieces.push(DisplayPiece::Text(text_at(from, to), sel));
        }
    };
    if preedit.is_active() {
        let (anchor, tail) = if sel_start < sel_end {
            (sel_start, sel_end)
        } else {
            (pos, pos)
        };
        push_text(&mut pieces, 0, anchor, false);
        let pchars: Vec<char> = preedit.text.chars().collect();
        let cursor = preedit.cursor.min(pchars.len());
        if cursor > 0 {
            pieces.push(DisplayPiece::Preedit(pchars[..cursor].iter().collect()));
        }
        pieces.push(DisplayPiece::Caret);
        if cursor < pchars.len() {
            pieces.push(DisplayPiece::Preedit(pchars[cursor..].iter().collect()));
        }
        push_text(&mut pieces, tail, len, false);
        return pieces;
    }
    if sel_start < sel_end {
        let caret_at_start = pos <= sel_start;
        push_text(&mut pieces, 0, sel_start, false);
        if caret_at_start {
            pieces.push(DisplayPiece::Caret);
        }
        push_text(&mut pieces, sel_start, sel_end, true);
        if !caret_at_start {
            pieces.push(DisplayPiece::Caret);
        }
        push_text(&mut pieces, sel_end, len, false);
    } else if pos == len {
        push_text(&mut pieces, 0, len, false);
        pieces.push(DisplayPiece::Caret);
    } else if pos == 0 {
        pieces.push(DisplayPiece::Caret);
        push_text(&mut pieces, 0, len, false);
    } else {
        push_text(&mut pieces, 0, pos, false);
        pieces.push(DisplayPiece::Caret);
        push_text(&mut pieces, pos, len, false);
    }
    pieces
}

/// Paint a focused single-line field with inline IME preedit.
///
/// Mirrors `text_edit::line_with_caret` (same row layout, selection wash,
/// 1px caret, font size, colours). The composing text is underlined and split
/// around the caret at the IME cursor. `selection_color` is unused while a
/// preedit is active (the composition is drawn in its place).
#[must_use]
pub fn line_with_caret_and_preedit(
    display: &str,
    caret: Caret,
    preedit: &ImePreedit,
    font_size: f32,
    text_color: Rgba,
    caret_color: Rgba,
    selection_color: Rgba,
) -> Div {
    let mut inner = div()
        .flex()
        .flex_row()
        .items_center()
        .flex_1()
        .min_w_0()
        .overflow_hidden();
    for piece in display_pieces(display, caret, preedit) {
        match piece {
            DisplayPiece::Text(text, selected) => {
                let mut cell = div()
                    .flex_none()
                    .text_size(px(font_size))
                    .text_color(text_color);
                if selected {
                    cell = cell.bg(selection_color);
                }
                inner = inner.child(cell.child(SharedString::from(text)));
            }
            DisplayPiece::Preedit(text) => {
                inner = inner.child(
                    div()
                        .flex_none()
                        .text_size(px(font_size))
                        .text_color(text_color)
                        .underline()
                        .text_decoration_color(caret_color)
                        .child(SharedString::from(text)),
                );
            }
            DisplayPiece::Caret => inner = inner.child(caret_element(caret_color)),
        }
    }
    inner
}

/// Paint one focused text field row for a dialog that opts into inline preedit
/// (Auth, Logging): inside a tool-window paint scope this is the preedit-aware
/// row (which also records the caret probe even when no composition is active);
/// outside a scope it is the plain `text_edit::line_with_caret`.
#[must_use]
pub(crate) fn field_row(
    display: &str,
    caret: Caret,
    font_size: f32,
    text_color: Rgba,
    caret_color: Rgba,
    selection_color: Rgba,
) -> Div {
    match current_preedit() {
        Some(preedit) => line_with_caret_and_preedit(
            display,
            caret,
            &preedit,
            font_size,
            text_color,
            caret_color,
            selection_color,
        ),
        None => super::text_edit::line_with_caret(
            display,
            caret,
            font_size,
            text_color,
            caret_color,
            selection_color,
        ),
    }
}

/// The 1px caret bar. When a tool-window paint scope recorded a caret probe,
/// the bar is a tiny `canvas` that reports its laid-out bounds so the IME
/// candidate window can be placed at the real field caret.
fn caret_element(caret_color: Rgba) -> gpui::AnyElement {
    if let Some(probe) = current_caret_probe() {
        return gpui::canvas(
            move |bounds, _window, _cx| {
                *probe.borrow_mut() = Some(bounds);
            },
            |_bounds, _state, _window, _cx| {},
        )
        .flex_none()
        .w(px(1.0))
        .h(px(16.0))
        .bg(caret_color)
        .into_any_element();
    }
    div()
        .flex_none()
        .w(px(1.0))
        .h(px(16.0))
        .bg(caret_color)
        .into_any_element()
}

// ---------------------------------------------------------------------------
// Per-thread paint scope: the tool window's active preedit + caret probe.
// ---------------------------------------------------------------------------

struct ActivePaint {
    preedit: ImePreedit,
    caret_probe: Option<Rc<RefCell<Option<Bounds<Pixels>>>>>,
}

thread_local! {
    static ACTIVE: RefCell<Option<ActivePaint>> = const { RefCell::new(None) };
}

/// RAII guard returned by [`paint_scope`]; restores the previous scope on drop.
pub(crate) struct PaintScope {
    previous: Option<ActivePaint>,
}

impl Drop for PaintScope {
    fn drop(&mut self) {
        let previous = self.previous.take();
        ACTIVE.with(|active| *active.borrow_mut() = previous);
    }
}

/// Enter a tool-window paint scope for the duration of one overlay build.
///
/// While active, `text_edit::line_with_caret` delegates here and paints
/// `preedit` at the caret; the caret bar reports its bounds through
/// `caret_probe` (used by `ShellView::bounds_for_range` to position the IME
/// candidate window at the focused field).
pub(crate) fn paint_scope(
    preedit: ImePreedit,
    caret_probe: Rc<RefCell<Option<Bounds<Pixels>>>>,
) -> PaintScope {
    let previous = ACTIVE.with(|active| {
        active.borrow_mut().replace(ActivePaint {
            preedit,
            caret_probe: Some(caret_probe),
        })
    });
    PaintScope { previous }
}

/// The preedit of the active paint scope, if any (even when empty: an active
/// scope still routes `line_with_caret` through the probe-aware helper).
pub(crate) fn current_preedit() -> Option<ImePreedit> {
    ACTIVE.with(|active| active.borrow().as_ref().map(|paint| paint.preedit.clone()))
}

fn current_caret_probe() -> Option<Rc<RefCell<Option<Bounds<Pixels>>>>> {
    ACTIVE.with(|active| {
        active
            .borrow()
            .as_ref()
            .and_then(|paint| paint.caret_probe.clone())
    })
}

/// Whether the current paint scope has non-empty composing text.
pub(crate) fn is_painting() -> bool {
    ACTIVE.with(|active| {
        active
            .borrow()
            .as_ref()
            .is_some_and(|paint| paint.preedit.is_active())
    })
}

/// Painted geometry of the terminal preedit overlay, in workspace-local logical
/// pixels. Pure so the placement can be unit-tested.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TerminalPreeditGeometry {
    pub x: f32,
    pub y: f32,
    pub cell_width: f32,
    pub cell_height: f32,
    pub font_size: f32,
}

/// Compute the terminal preedit overlay geometry from the Host cursor cell and
/// the renderer cell size (physical pixels) at `window_scale`.
pub(crate) fn terminal_preedit_geometry(
    cursor: Option<(u16, u16)>,
    cell_size: (u32, u32),
    window_scale: f32,
) -> Option<TerminalPreeditGeometry> {
    let (column, row) = cursor?;
    let scale = if window_scale.is_finite() && window_scale > 0.0 {
        window_scale
    } else {
        1.0
    };
    let cell_width = cell_size.0 as f32 / scale;
    let cell_height = cell_size.1 as f32 / scale;
    if !(cell_width > 0.5) || !(cell_height > 0.5) {
        return None;
    }
    Some(TerminalPreeditGeometry {
        x: column as f32 * cell_width,
        y: row as f32 * cell_height,
        cell_width,
        cell_height,
        font_size: (cell_height * 0.82).max(8.0),
    })
}

/// Inline terminal preedit overlay: the composing text painted over the
/// terminal bitmap at the Host cursor cell (absolute, workspace-relative).
///
/// The terminal palette is not carried on `TerminalSlot::Image`; the overlay
/// uses the shell's terminal colours (`theme.terminal_fg` on the slot's own
/// surface background, so an OSC 11 / program background stays coherent) and
/// Consolas, matching the renderer's bundled monospace face. Returns `None`
/// while no composition is active, when the Host reported no cursor, or when
/// the cell metrics are unusable.
#[must_use]
pub(crate) fn terminal_preedit_layer(
    preedit: &ImePreedit,
    cursor: Option<(u16, u16)>,
    cell_size: (u32, u32),
    background: Option<Rgba>,
    theme: &Theme,
    window_scale: f32,
) -> Option<Div> {
    if !preedit.is_active() {
        return None;
    }
    let geometry = terminal_preedit_geometry(cursor, cell_size, window_scale)?;
    let pchars: Vec<char> = preedit.text.chars().collect();
    let cursor_index = preedit.cursor.min(pchars.len());
    let preedit_piece = |text: String| -> Div {
        div()
            .flex_none()
            .underline()
            .text_decoration_color(theme.accent)
            .child(SharedString::from(text))
    };
    let mut row = div()
        .absolute()
        .left(px(geometry.x))
        .top(px(geometry.y))
        .h(px(geometry.cell_height))
        .flex()
        .flex_row()
        .items_center()
        .font_family("Consolas")
        .text_size(px(geometry.font_size))
        .line_height(px(geometry.cell_height))
        .text_color(theme.terminal_fg)
        .bg(background.unwrap_or(theme.terminal_bg))
        .overflow_hidden();
    if cursor_index > 0 {
        row = row.child(preedit_piece(pchars[..cursor_index].iter().collect()));
    }
    row = row.child(
        div()
            .flex_none()
            .w(px(1.0))
            .h(px(geometry.cell_height.max(8.0)))
            .bg(theme.accent),
    );
    if cursor_index < pchars.len() {
        row = row.child(preedit_piece(pchars[cursor_index..].iter().collect()));
    }
    Some(row)
}

/// Shared probe slot stored on `ShellView`; the same `Rc` is handed to
/// [`paint_scope`] and read by `bounds_for_range`.
pub(crate) type CaretProbe = Rc<RefCell<Option<Bounds<Pixels>>>>;

/// A fresh, empty caret probe.
pub(crate) fn new_caret_probe() -> CaretProbe {
    Rc::new(RefCell::new(None))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::text_edit::Caret;

    #[test]
    fn mark_tracks_cumulative_composition_and_utf16_caret() {
        let mut preedit = ImePreedit::new();
        assert!(!preedit.is_active());
        assert!(preedit.mark("n", Some(1..1)));
        assert_eq!(preedit.text(), "n");
        assert_eq!(preedit.cursor(), 1);
        assert!(preedit.mark("ni'hao", Some(6..6)));
        assert_eq!(preedit.text(), "ni'hao");
        assert_eq!(preedit.cursor(), 6);
        // Same text and caret again is not a change (no repaint needed).
        assert!(!preedit.mark("ni'hao", Some(6..6)));
        // A caret in the middle of the composition.
        assert!(preedit.mark("ni'hao", Some(2..2)));
        assert_eq!(preedit.cursor(), 2);
        // No cursor range from the backend: caret sits at the end again.
        assert!(preedit.mark("ni'hao", None));
        assert_eq!(preedit.cursor(), 6);
        // Now identical, so it is not a change.
        assert!(!preedit.mark("ni'hao", None));
    }

    #[test]
    fn windows_cursor_units_are_utf16_and_cjk_compositions_map_to_chars() {
        let mut preedit = ImePreedit::new();
        // "にほ" is 3 UTF-16 units / 3 chars; "😀a" is 3 units / 2 chars.
        assert!(preedit.mark("にほ", Some(2..2)));
        assert_eq!(preedit.cursor(), 2);
        assert!(preedit.mark("😀a", Some(2..2)));
        assert_eq!(preedit.text(), "😀a");
        assert_eq!(preedit.cursor(), 1);
        assert!(preedit.mark("😀a", Some(3..3)));
        assert_eq!(preedit.cursor(), 2);
        // Out-of-range and mid-surrogate offsets clamp safely.
        assert_eq!(utf16_to_char_index("😀a", 99), 2);
        assert_eq!(utf16_to_char_index("😀a", 1), 1);
        assert_eq!(utf16_to_char_index("abc", 0), 0);
        assert_eq!(utf16_to_char_index("", 0), 0);
    }

    #[test]
    fn empty_mark_is_the_cancel_path_and_never_leaves_stale_text() {
        let mut preedit = ImePreedit::new();
        assert!(preedit.mark("ni'hao", Some(6..6)));
        // Microsoft Pinyin Esc: WM_IME_COMPOSITION GCS_COMPSTR with "".
        assert!(preedit.mark("", None));
        assert!(!preedit.is_active());
        assert_eq!(preedit.text(), "");
        assert_eq!(preedit.cursor(), 0);
        // A second empty mark is not a change.
        assert!(!preedit.mark("", None));
        // clear() mirrors unmark_text.
        assert!(preedit.mark("z", Some(1..1)));
        assert!(preedit.clear());
        assert!(!preedit.is_active());
        assert!(!preedit.clear());
    }

    #[test]
    fn display_pieces_insert_preedit_at_caret_and_keep_committed_text() {
        let preedit = ImePreedit {
            text: "ni'hao".into(),
            cursor: 6,
        };
        // Mid-buffer caret: text before + preedit + caret + text after.
        assert_eq!(
            display_pieces("abc", Caret::at(1), &preedit),
            vec![
                DisplayPiece::Text("a".into(), false),
                DisplayPiece::Preedit("ni'hao".into()),
                DisplayPiece::Caret,
                DisplayPiece::Text("bc".into(), false),
            ]
        );
        // Empty buffer (placeholder hidden while composing): preedit then caret.
        assert_eq!(
            display_pieces("", Caret::at(0), &preedit),
            vec![DisplayPiece::Preedit("ni'hao".into()), DisplayPiece::Caret,]
        );
        // Caret at the end of the buffer.
        assert_eq!(
            display_pieces("ab", Caret::end_of("ab"), &preedit),
            vec![
                DisplayPiece::Text("ab".into(), false),
                DisplayPiece::Preedit("ni'hao".into()),
                DisplayPiece::Caret,
            ]
        );
        // A mask field passes bullets as `display`; preedit stays readable.
        assert_eq!(
            display_pieces("••", Caret::end_of("••"), &preedit),
            vec![
                DisplayPiece::Text("••".into(), false),
                DisplayPiece::Preedit("ni'hao".into()),
                DisplayPiece::Caret,
            ]
        );
    }

    #[test]
    fn display_pieces_split_preedit_around_ime_cursor_and_replace_selection() {
        let preedit = ImePreedit {
            text: "nihao".into(),
            cursor: 3,
        };
        assert_eq!(
            display_pieces("XY", Caret::at(1), &preedit),
            vec![
                DisplayPiece::Text("X".into(), false),
                DisplayPiece::Preedit("nih".into()),
                DisplayPiece::Caret,
                DisplayPiece::Preedit("ao".into()),
                DisplayPiece::Text("Y".into(), false),
            ]
        );
        // Selection 1..3 is replaced visually by the composition (a commit will
        // replace it in the buffer); text outside the selection remains.
        let selected = Caret { pos: 3, anchor: 1 };
        assert_eq!(
            display_pieces("abcd", selected, &preedit),
            vec![
                DisplayPiece::Text("a".into(), false),
                DisplayPiece::Preedit("nih".into()),
                DisplayPiece::Caret,
                DisplayPiece::Preedit("ao".into()),
                DisplayPiece::Text("d".into(), false),
            ]
        );
        // Anchor at the other end of the selection: same visual replacement.
        let reversed = Caret { pos: 1, anchor: 3 };
        assert_eq!(
            display_pieces("abcd", reversed, &preedit),
            vec![
                DisplayPiece::Text("a".into(), false),
                DisplayPiece::Preedit("nih".into()),
                DisplayPiece::Caret,
                DisplayPiece::Preedit("ao".into()),
                DisplayPiece::Text("d".into(), false),
            ]
        );
    }

    #[test]
    fn display_pieces_without_preedit_match_line_with_caret_order() {
        let inactive = ImePreedit::new();
        // Collapsed caret in the middle.
        assert_eq!(
            display_pieces("abc", Caret::at(1), &inactive),
            vec![
                DisplayPiece::Text("a".into(), false),
                DisplayPiece::Caret,
                DisplayPiece::Text("bc".into(), false),
            ]
        );
        assert_eq!(
            display_pieces("abc", Caret::end_of("abc"), &inactive),
            vec![DisplayPiece::Text("abc".into(), false), DisplayPiece::Caret,]
        );
        assert_eq!(
            display_pieces("abc", Caret::at(0), &inactive),
            vec![DisplayPiece::Caret, DisplayPiece::Text("abc".into(), false),]
        );
        // Selection with the moving end at the right: wash then caret.
        let forward = Caret { pos: 3, anchor: 1 };
        assert_eq!(
            display_pieces("abcd", forward, &inactive),
            vec![
                DisplayPiece::Text("a".into(), false),
                DisplayPiece::Text("bc".into(), true),
                DisplayPiece::Caret,
                DisplayPiece::Text("d".into(), false),
            ]
        );
        // Selection with the moving end at the left: caret then wash.
        let reversed = Caret { pos: 1, anchor: 3 };
        assert_eq!(
            display_pieces("abcd", reversed, &inactive),
            vec![
                DisplayPiece::Text("a".into(), false),
                DisplayPiece::Caret,
                DisplayPiece::Text("bc".into(), true),
                DisplayPiece::Text("d".into(), false),
            ]
        );
        // Empty display: a lone caret.
        assert_eq!(
            display_pieces("", Caret::default(), &inactive),
            vec![DisplayPiece::Caret]
        );
    }

    #[test]
    fn terminal_geometry_uses_host_cursor_cell_and_logical_cell_size() {
        let geometry = terminal_preedit_geometry(Some((12, 5)), (18, 40), 2.0).unwrap();
        assert_eq!(geometry.x, 108.0);
        assert_eq!(geometry.y, 100.0);
        assert_eq!(geometry.cell_width, 9.0);
        assert_eq!(geometry.cell_height, 20.0);
        assert!(geometry.font_size > 8.0 && geometry.font_size < 20.0);

        // No cursor, zero cells or a bad scale: no overlay geometry (the
        // preedit is still tracked; the commit path is unaffected).
        assert!(terminal_preedit_geometry(None, (18, 40), 1.0).is_none());
        assert!(terminal_preedit_geometry(Some((0, 0)), (0, 0), 1.0).is_none());
        let fallback = terminal_preedit_geometry(Some((1, 1)), (10, 20), 0.0).unwrap();
        assert_eq!((fallback.x, fallback.y), (10.0, 20.0));
    }

    #[test]
    fn paint_scope_exposes_preedit_and_is_painting_only_when_active() {
        let probe = new_caret_probe();
        assert!(!is_painting());
        assert!(current_preedit().is_none());
        {
            let _scope = paint_scope(ImePreedit::new(), probe.clone());
            assert!(current_preedit().is_some());
            assert!(!is_painting());
        }
        assert!(current_preedit().is_none());
        {
            let mut preedit = ImePreedit::new();
            preedit.mark("nihao", Some(5..5));
            let _scope = paint_scope(preedit.clone(), probe);
            assert!(is_painting());
            assert_eq!(current_preedit().unwrap().text(), "nihao");
        }
        assert!(!is_painting());
        assert!(current_preedit().is_none());
    }
}

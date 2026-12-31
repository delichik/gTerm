//! Pure terminal pointer geometry and selection gesture logic for the GPUI shell.
//!
//! This module is the GPUI counterpart of the Slint Shell's pointer wiring. It
//! never talks to the Host: `ShellView` turns the commands produced here into
//! Host UI calls (`begin_active_terminal_selection_at_fast`,
//! `update_active_terminal_selection_at_fast`,
//! `select_word_in_active_terminal_at_fast`,
//! `finish_active_terminal_selection_fast`, then `auto_copy_terminal_selection`)
//! and the binary forwards them to the IPC worker.
//!
//! ## Behaviour sources (Slint Shell, the only reference)
//!
//! * `ui/components/terminal_view.slint` (`surface_touch`):
//!   - left button down  -> `selection-begin(x, y)`;
//!   - move while held   -> `selection-update(x, y)` (the button is grabbed, so
//!     this keeps arriving after the pointer leaves the text area);
//!   - left button up    -> `selection-end(x, y)`;
//!   - a release inside the touch area whose zero-based click count is odd
//!     (the 2nd, 4th, … click) first fires `double-clicked` ->
//!     `select-word-at(x, y)` and then the `pointer-event` up -> `selection-end`.
//!   - right button up only requests the context menu; the Slint surface has
//!     no middle-button or triple-click handler. The GPUI shell extends that
//!     reference with the product settings the Host already persists
//!     (`settings_terminal_middle_click_index` / `_right_click_index`, see
//!     [`middle_click_action`] / [`right_click_action`]) and with the
//!     triple-click "select whole line" gesture ([`TerminalPointerCommand::SelectLine`]).
//!     The fourth click keeps the old Slint even/odd quirk and selects a word
//!     again, so the two behaviours stay compatible.
//! * `crates/yshell-app/src/remote_shell.rs` (the out-of-process Shell that the
//!   GPUI shell replaces), `terminal_cell_at` and the pointer-selection block:
//!   - coordinates are logical pixels relative to the bitmap's top-left;
//!   - the cell is `floor(max(coord, 0) * scale / cell_px)` clamped to
//!     `columns - 1` / `rows - 1`, where `cell_px` is the renderer's physical
//!     cell size and `columns` / `rows` are the Host-reported terminal viewport
//!     dimensions. The Host adds `top_absolute_row` to the viewport row.
//!   - `selection-end` first applies the release cell when it maps, then
//!     finishes the selection and asks for the auto-copy text;
//!   - `select-word-at` sets a one-shot `suppress_selection_end` flag so the
//!     release that follows the word selection does not overwrite it with an
//!     empty drag range (no `finish` and no auto-copy on that release).
//! * `crates/yshell-app/src/bootstrap.rs` (`terminal_grid_cell`,
//!   `sanitize_scale_factor`): the exact clamp / zero-grid / non-finite scale
//!   rules implemented by [`terminal_grid_cell`].
//!
//! Wide characters need no special case here: the mapping is purely geometric
//! (one grid cell per cell index), exactly like `terminal_grid_cell`. Word
//! boundaries, wide-character cell ownership and copy text are Host concerns.
//!
//! Platform nuance: while a button is held, GPUI on Windows captures the mouse
//! (`SetCapture`), so move events keep arriving outside the window. We clamp
//! them like the Slint Shell clamps a release outside the surface. The Slint
//! `TouchArea` drops `pressed` on window exit and therefore stops intermediate
//! updates there; this edge is not observable in the pure logic and is called
//! out in the delivery notes rather than guessed at with extra state.

/// Snapshot of everything the pointer→grid mapping needs at the moment of an
/// event. Built by `ShellView` from live state: Host-reported viewport grid
/// (`ShellState.status.cols/rows`), the renderer's physical cell size (carried
/// by `TerminalSlot::Image`), the window scale factor at event time, and the
/// terminal viewport rectangle in window logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TerminalPointerMetrics {
    /// Host-reported terminal viewport columns (`terminal_viewport_columns`).
    /// `0` means the Host has not reported a focused terminal grid: no mapping.
    pub columns: u16,
    /// Host-reported terminal viewport rows (`terminal_viewport_rows`).
    pub rows: u16,
    /// Renderer cell size in **physical** pixels (`TerminalPainter::cell_size`).
    pub cell_size: (u32, u32),
    /// Window scale factor at event time (logical → physical).
    pub scale_factor: f32,
    /// Top-left of the terminal bitmap/viewport in window logical pixels. The
    /// bitmap is pinned to the workspace top-left, so this is also the origin
    /// that pointer coordinates are made relative to.
    pub origin: (f32, f32),
    /// Logical size of the terminal viewport (the workspace) in window logical
    /// pixels. Used only for the Slint "release inside the TouchArea" check
    /// that decides whether a click may become a double-click word selection.
    pub surface_size: (f32, f32),
}

impl TerminalPointerMetrics {
    /// Map a window-space logical position to the Host viewport cell.
    ///
    /// The origin subtraction is what turns window coordinates into the
    /// "logical pixels relative to the bitmap top-left" that Slint forwards.
    pub fn grid_cell(&self, window_position: (f32, f32)) -> Option<(u16, u16)> {
        terminal_grid_cell(
            window_position.0 - self.origin.0,
            window_position.1 - self.origin.1,
            self.cell_size,
            self.scale_factor,
            self.columns,
            self.rows,
        )
    }

    /// Whether a window-space logical position lies inside the terminal
    /// viewport rectangle. Slint's `TouchArea` only reports `clicked` /
    /// `double-clicked` for releases inside its bounds; a release dragged
    /// outside is still a plain `selection-end`.
    pub fn contains(&self, window_position: (f32, f32)) -> bool {
        let width = self.surface_size.0.max(0.0);
        let height = self.surface_size.1.max(0.0);
        if width <= 0.0 || height <= 0.0 {
            return false;
        }
        let x = window_position.0 - self.origin.0;
        let y = window_position.1 - self.origin.1;
        x >= 0.0 && x < width && y >= 0.0 && y < height
    }
}

/// Coerce a window scale factor into a usable value
/// (`bootstrap.rs::sanitize_scale_factor`).
pub fn sanitize_scale_factor(scale_factor: f32) -> f32 {
    if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    }
}

/// Physical-pixel mapping of a logical position onto the terminal grid.
///
/// Direct counterpart of `bootstrap.rs::terminal_grid_cell` (which
/// `remote_shell.rs::terminal_cell_at` duplicates inline for the out-of-process
/// Shell). `x` / `y` are logical pixels relative to the bitmap top-left.
///
/// * A zero-column or zero-row grid has no cell (`None`) - the caller sends
///   nothing for the gesture point, but the slot is still considered shown.
/// * Negative coordinates clamp to column/row 0; coordinates past the grid
///   clamp to the last column/row.
/// * `cell_size` is physical; the logical position is multiplied by the
///   sanitized window scale before dividing by the physical cell size.
/// * Non-finite scales (0, negative, NaN, ±inf) fall back to `1.0`; zero cell
///   metrics are treated as `1` pixel (so a degenerate renderer never divides
///   by zero or reports every position out of range).
/// * Fractional positions floor into the cell that contains them.
pub fn terminal_grid_cell(
    x: f32,
    y: f32,
    cell_size: (u32, u32),
    scale_factor: f32,
    columns: u16,
    rows: u16,
) -> Option<(u16, u16)> {
    if columns == 0 || rows == 0 {
        return None;
    }
    let scale_factor = sanitize_scale_factor(scale_factor);
    let cell_width = cell_size.0.max(1) as f32;
    let cell_height = cell_size.1.max(1) as f32;
    // `f32::max` maps NaN to the other operand, so NaN coordinates become 0;
    // `as u32` saturates ±inf and huge values before the clamp to the grid.
    let column =
        ((x.max(0.0) * scale_factor / cell_width).floor() as u32).min(u32::from(columns - 1));
    let row = ((y.max(0.0) * scale_factor / cell_height).floor() as u32).min(u32::from(rows - 1));
    Some((column as u16, row as u16))
}

/// One Host intent produced by the terminal pointer. `ShellView` forwards it to
/// the binary, which maps:
///
/// * `Begin`     -> `begin_active_terminal_selection_at_fast([column, row])`
/// * `Update`    -> `update_active_terminal_selection_at_fast([column, row])`
/// * `SelectWord`-> `select_word_in_active_terminal_at_fast([column, row])`
/// * `SelectLine`-> `select_line_in_active_terminal_at_fast([column, row])`
/// * `Finish`    -> `finish_active_terminal_selection_fast([])` followed by
///                  `HostCommand::AutoCopySelection` (`auto_copy_terminal_selection`)
/// * `ScrollToLine { line, pane_id: None }` -> `scroll_active_terminal_to_line_fast([line])`
///   (single-pane scrollbar drag / track click; `line` is the absolute line
///   that should become the viewport top, `0` = oldest scrollback line)
/// * `ScrollToLine { line, pane_id: Some(pane) }` ->
///   `scroll_pane_terminal_to_line_fast([window_id, pane, line])` (split-leaf
///   scrollbar; scrolls that leaf's session without changing pane focus)
///
/// The row is the **viewport** row, exactly what `remote_shell.rs` sends; the
/// Host maps it to the scrollback-absolute row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalPointerCommand {
    Begin { column: u16, row: u16 },
    Update { column: u16, row: u16 },
    SelectWord { column: u16, row: u16 },
    SelectLine { column: u16, row: u16 },
    Finish,
    ScrollToLine { line: u32, pane_id: Option<i32> },
}

/// What a middle/right click on the terminal surface should do.
///
/// Mirrors the Host's `runtime/terminal_input.rs` policy mapping for the two
/// settings the Settings → Terminal page persists:
///
/// * middle click (`settings_terminal_middle_click_index`): `0` paste,
///   `1` (and anything unknown) do nothing;
/// * right click (`settings_terminal_right_click_index`): `0` (and unknown)
///   context menu, `1` paste, `2` do nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalClickAction {
    Ignore,
    Paste,
    ContextMenu,
}

/// Map the Host-projected middle-click setting index to a click action.
#[must_use]
pub fn middle_click_action(index: i32) -> TerminalClickAction {
    match index {
        0 => TerminalClickAction::Paste,
        _ => TerminalClickAction::Ignore,
    }
}

/// Map the Host-projected right-click setting index to a click action.
#[must_use]
pub fn right_click_action(index: i32) -> TerminalClickAction {
    match index {
        1 => TerminalClickAction::Paste,
        2 => TerminalClickAction::Ignore,
        _ => TerminalClickAction::ContextMenu,
    }
}

/// Pointer-selection state for the active terminal gesture.
///
/// Mirrors the observable Slint `TouchArea` behaviour for the gestures the
/// Slint Shell implements:
///
/// | GPUI event | Slint equivalent | result |
/// |---|---|---|
/// | left down on shown terminal | `pointer-event` Down | `Begin(cell)` if the grid maps |
/// | move while left held | `pointer-event` Move with `pressed` | `Update(cell)` if the grid maps |
/// | left up, ordinary click count | `pointer-event` Up | `Update(cell)` if mapped, then `Finish` |
/// | left up inside surface, 2nd/4th/… click | `double-clicked` then `pointer-event` Up | `SelectWord(cell)`; no `Finish` |
/// | left up inside surface, 3rd click | (Slint: ordinary click) | `SelectLine(cell)`; no `Finish`, no auto-copy |
///
/// Notes:
/// * Every left down sends `Begin` (it clears the previous selection on the
///   Host). This includes the second press of a double-click: Slint sends
///   `selection-begin` for that press too, and the word selection is applied
///   only when that press is released.
/// * A release with an even GPUI click count (2, 4, … - GPUI counts from 1,
///   Slint's click count in `input_items.rs` is zero-based, so its
///   `(click_count % 2) == 1` check lands on those) does **not** clear the
///   previous word selection: it re-selects the word at the release cell. This
///   reproduces Slint's release ordering and its `suppress_selection_end` flag
///   in one place.
/// * The third click (GPUI count 3) is the product-level triple-click: on a
///   release inside the surface with a mappable cell it selects the whole
///   visual line under the release cell through [`TerminalPointerCommand::SelectLine`]
///   (Host `select_line_in_active_terminal_at_fast`). Like the word selection,
///   the following pointer-up `selection-end` is suppressed: no `Update`, no
///   `Finish`, no auto-copy / no `finish_active_terminal_selection_fast` call
///   on that release. If the release is outside the surface or the cell does
///   not map, the triple click falls back to the ordinary update+finish path.
///   The fourth click still hits the even-count branch and selects a word
///   again (Slint compatibility quirk, covered by the tests).
/// * If the double-click release cell cannot be mapped (zero grid / missing
///   metrics) or the release is outside the terminal surface, Slint never
///   reaches `select-word-at` / never sets its suppress flag, so the release
///   falls through to the ordinary `selection-end` path (`Finish`), which is
///   what this state machine does as well.
/// * `Finish` is emitted even when the release cell does not map: Slint's
///   `selection_end` calls `finish_active_terminal_selection` unconditionally
///   once its handler runs.
/// * A press that starts on the terminal always ends with the matching release
///   even if the terminal stops being shown mid-drag: the view passes `None`
///   metrics then, moves produce nothing and the release produces `Finish`
///   without an `Update`.
#[derive(Debug, Default)]
pub struct TerminalPointer {
    left_pressed: bool,
}

impl TerminalPointer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether a terminal selection press is currently being tracked. Only
    /// while this is true does `ShellView` route window mouse moves/releases
    /// into the gesture.
    pub fn is_pressed(&self) -> bool {
        self.left_pressed
    }

    /// Left button down on the shown terminal surface.
    ///
    /// `metrics` is `None` when the terminal bitmaps/grid cannot currently be
    /// mapped; the press is still tracked so the matching release can finish
    /// the gesture, but no `Begin` is sent without a cell (Slint's
    /// `terminal_cell_at` returns early in that case).
    pub fn mouse_down(
        &mut self,
        metrics: Option<&TerminalPointerMetrics>,
        window_position: (f32, f32),
    ) -> Option<TerminalPointerCommand> {
        self.left_pressed = true;
        let (column, row) = metrics?.grid_cell(window_position)?;
        Some(TerminalPointerCommand::Begin { column, row })
    }

    /// Pointer moved while the left button is held after a terminal down.
    /// Slint sends `selection-update` for every move while grabbed, wherever
    /// the pointer is (coordinates clamp in `terminal_grid_cell`). Nothing is
    /// sent when no terminal press is active or the grid does not map.
    pub fn mouse_move(
        &mut self,
        metrics: Option<&TerminalPointerMetrics>,
        window_position: (f32, f32),
    ) -> Option<TerminalPointerCommand> {
        if !self.left_pressed {
            return None;
        }
        let (column, row) = metrics?.grid_cell(window_position)?;
        Some(TerminalPointerCommand::Update { column, row })
    }

    /// Left button up. `click_count` is GPUI's count for this press (1 = single
    /// click, 2 = double click, …). Returns the ordered Host commands; empty
    /// when no terminal press is active.
    ///
    /// The double-click test reproduces Slint `TouchArea`'s release ordering:
    /// `double-clicked` is only emitted when the release is inside the surface
    /// and the zero-based click count is odd (`(count % 2) == 1`), i.e. GPUI's
    /// count is non-zero even. `select-word-at` arms the one-shot suppression
    /// of the `selection-end` that follows it in the same release, so the
    /// result is `SelectWord` alone (no `Update`, no `Finish`, no auto-copy).
    /// If the cell cannot be mapped the word selection never happens and the
    /// suppression is never armed, so the ordinary end path runs.
    pub fn mouse_up(
        &mut self,
        metrics: Option<&TerminalPointerMetrics>,
        window_position: (f32, f32),
        click_count: usize,
    ) -> Vec<TerminalPointerCommand> {
        if !self.left_pressed {
            return Vec::new();
        }
        self.left_pressed = false;

        let cell = metrics.and_then(|metrics| metrics.grid_cell(window_position));
        let inside = metrics.is_some_and(|metrics| metrics.contains(window_position));
        // Third click: select the whole visual line under the release cell.
        // This extends the Slint two-gesture reference (click / word) with the
        // product triple-click line selection; the same one-shot suppression of
        // the trailing `selection-end` applies (no Update/Finish/auto-copy).
        if click_count == 3 && inside {
            if let Some((column, row)) = cell {
                return vec![TerminalPointerCommand::SelectLine { column, row }];
            }
            // Unmappable cell: no line selection; fall through to the ordinary
            // end path so a pending drag still finishes.
        }
        // Slint 1.18.1 `TouchArea`: on a release inside the area, `clicked`
        // fires and `double_clicked` fires when `(click_count % 2) == 1`
        // (zero-based count: the 2nd, 4th, ... click) *before* the pointer-up
        // event. `select-word-at` sets `suppress_selection_end`, so the
        // pointer-up handling returns before `update`/`finish`/auto-copy.
        let is_double_click_release = click_count >= 2 && click_count % 2 == 0 && inside;
        if is_double_click_release {
            if let Some((column, row)) = cell {
                return vec![TerminalPointerCommand::SelectWord { column, row }];
            }
            // `select_word_at` early-returns on an unmappable point and never
            // sets the suppress flag: fall through to the ordinary end.
        }

        let mut commands = Vec::new();
        // "Apply the release cell first (in case the last move was missed),
        // then finish: a click that never left the anchor clears the
        // selection." (remote_shell.rs)
        if let Some((column, row)) = cell {
            commands.push(TerminalPointerCommand::Update { column, row });
        }
        commands.push(TerminalPointerCommand::Finish);
        commands
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CELL: (u32, u32) = (10, 20);

    fn metrics(columns: u16, rows: u16, scale: f32) -> TerminalPointerMetrics {
        TerminalPointerMetrics {
            columns,
            rows,
            cell_size: CELL,
            scale_factor: scale,
            origin: (100.0, 50.0),
            surface_size: (columns as f32 * 10.0, rows as f32 * 20.0),
        }
    }

    fn at(column: u16, row: u16) -> (f32, f32) {
        (
            100.0 + column as f32 * 10.0 + 3.0,
            50.0 + row as f32 * 20.0 + 7.0,
        )
    }

    // ---- geometry ---------------------------------------------------------

    #[test]
    fn grid_cell_matches_slint_floor_scale_and_clamp_rules() {
        // Logical pixels are scaled before dividing by the physical cell size.
        assert_eq!(
            terminal_grid_cell(0.0, 0.0, CELL, 1.0, 80, 24),
            Some((0, 0))
        );
        assert_eq!(
            terminal_grid_cell(9.99, 19.99, CELL, 1.0, 80, 24),
            Some((0, 0))
        );
        assert_eq!(
            terminal_grid_cell(10.0, 20.0, CELL, 1.0, 80, 24),
            Some((1, 1))
        );
        assert_eq!(
            terminal_grid_cell(15.0, 47.0, CELL, 1.5, 80, 24),
            Some((2, 3))
        );
        // 1.25 scale: 12.5 logical px -> 15.625 physical -> column 1.
        assert_eq!(
            terminal_grid_cell(12.5, 22.0, CELL, 1.25, 80, 24),
            Some((1, 1))
        );
        // An odd physical cell size is never rounded up.
        assert_eq!(
            terminal_grid_cell(8.0, 18.0, (9, 18), 1.25, 80, 24),
            Some((1, 1))
        );
        assert_eq!(
            terminal_grid_cell(7.19, 14.39, (9, 18), 1.25, 80, 24),
            Some((0, 0))
        );
    }

    #[test]
    fn grid_cell_clamps_negative_bottom_and_right_edges() {
        // Slint clamps both ends: negative -> first cell, past the grid -> last.
        assert_eq!(
            terminal_grid_cell(-50.0, -20.0, CELL, 1.0, 80, 24),
            Some((0, 0))
        );
        assert_eq!(
            terminal_grid_cell(10_000.0, 10_000.0, CELL, 1.0, 80, 24),
            Some((79, 23))
        );
        // Exactly the right/bottom edge belongs to the next (clamped last) cell.
        assert_eq!(
            terminal_grid_cell(800.0, 480.0, CELL, 1.0, 80, 24),
            Some((79, 23))
        );
        // Infinite positions saturate into the last cell instead of wrapping.
        assert_eq!(
            terminal_grid_cell(f32::INFINITY, f32::INFINITY, CELL, 1.0, 80, 24),
            Some((79, 23))
        );
        // NaN coordinates behave like 0 (`f32::max` picks the non-NaN operand),
        // matching `x.max(0.0)` in the Slint implementations.
        assert_eq!(
            terminal_grid_cell(f32::NAN, f32::NAN, CELL, 1.0, 80, 24),
            Some((0, 0))
        );
    }

    #[test]
    fn grid_cell_requires_a_reported_grid_and_sanitizes_bad_metrics() {
        // Host has not reported a focused terminal grid: no cell at all.
        assert_eq!(terminal_grid_cell(5.0, 5.0, CELL, 1.0, 0, 24), None);
        assert_eq!(terminal_grid_cell(5.0, 5.0, CELL, 1.0, 80, 0), None);
        assert_eq!(terminal_grid_cell(5.0, 5.0, CELL, 1.0, 0, 0), None);
        // Non-finite / non-positive scales fall back to 1.0.
        for bad in [0.0, -2.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            assert_eq!(
                terminal_grid_cell(15.0, 27.0, CELL, bad, 80, 24),
                Some((1, 1)),
                "scale {bad} must be sanitized to 1.0"
            );
        }
        assert_eq!(sanitize_scale_factor(1.5), 1.5);
        // Zero cell metrics are treated as one pixel, like `cell_size.max(1)`.
        assert_eq!(
            terminal_grid_cell(3.0, 4.0, (0, 0), 1.0, 80, 24),
            Some((3, 4))
        );
        // A single-cell grid clamps everything onto (0, 0).
        assert_eq!(
            terminal_grid_cell(999.0, 999.0, CELL, 1.0, 1, 1),
            Some((0, 0))
        );
    }

    #[test]
    fn wide_characters_are_geometric_cells_not_special_cases() {
        // Slint's terminal_grid_cell has no wide-character branch: the second
        // cell of a wide glyph (and the continuation cell) is just column+1.
        // Selecting a half of a wide glyph and expanding to whole glyphs is
        // the Host's SelectionRange concern, so the mapping must stay purely
        // geometric.
        let wide_at_column_2 = 100.0 + 2.0 * 10.0;
        assert_eq!(
            metrics(80, 24, 1.0).grid_cell((wide_at_column_2 + 1.0, 57.0)),
            Some((2, 0))
        );
        assert_eq!(
            metrics(80, 24, 1.0).grid_cell((wide_at_column_2 + 10.0 + 1.0, 57.0)),
            Some((3, 0))
        );
    }

    #[test]
    fn window_positions_are_made_relative_to_the_bitmap_origin() {
        let m = metrics(80, 24, 1.0);
        // Window (100, 50) is the bitmap's top-left -> (0, 0).
        assert_eq!(m.grid_cell((100.0, 50.0)), Some((0, 0)));
        assert_eq!(m.grid_cell((113.0, 57.0)), Some((1, 0)));
        // Left/above the bitmap clamps to (0, 0), never negative.
        assert_eq!(m.grid_cell((0.0, 0.0)), Some((0, 0)));
        // A position inside the bitmap margin still clamps to the last cell.
        assert_eq!(m.grid_cell((901.0, 551.0)), Some((79, 23)));
    }

    #[test]
    fn metrics_containment_uses_the_surface_rectangle_only() {
        let m = metrics(80, 24, 1.0);
        assert!(m.contains((100.0, 50.0)));
        assert!(m.contains((899.9, 529.9)));
        assert!(!m.contains((99.9, 50.0)));
        assert!(!m.contains((100.0, 49.9)));
        // Half-open far edge: the first pixel past the surface is outside.
        assert!(!m.contains((900.0, 50.0)));
        assert!(!m.contains((100.0, 530.0)));
        // An unmeasured (zero-size) surface never claims a release.
        let mut zero = m;
        zero.surface_size = (0.0, 0.0);
        assert!(!zero.contains((100.0, 50.0)));
        // Negative size is not a surface either.
        zero.surface_size = (-10.0, 20.0);
        assert!(!zero.contains((101.0, 51.0)));
        // The pointer and the surface rectangle both speak logical pixels. At
        // scale 2 each 10x20 physical cell is 5x10 logical pixels, so a
        // logical offset of (20, 40) inside the bitmap maps to cell (4, 4)
        // (20 * 2 / 10 = 4, 40 * 2 / 20 = 4). This is the scale path that
        // distinguishes the GPUI/Slint mapping from a physical-pixel one.
        let scaled = TerminalPointerMetrics {
            scale_factor: 2.0,
            surface_size: (400.0, 240.0),
            ..m
        };
        assert_eq!(scaled.grid_cell((100.0 + 20.0, 50.0 + 40.0)), Some((4, 4)));
        assert!(scaled.contains((100.0 + 399.0, 50.0 + 239.0)));
        assert!(!scaled.contains((100.0 + 400.0, 50.0 + 40.0)));
    }

    // ---- gesture state machine -------------------------------------------

    #[test]
    fn single_click_and_drag_send_begin_update_finish_in_slint_order() {
        let m = metrics(80, 24, 1.0);
        let mut pointer = TerminalPointer::new();
        assert!(!pointer.is_pressed());

        // Press on cell (2, 1): begin only.
        assert_eq!(
            pointer.mouse_down(Some(&m), at(2, 1)),
            Some(TerminalPointerCommand::Begin { column: 2, row: 1 })
        );
        assert!(pointer.is_pressed());
        // Moves extend the drag; every move maps, including repeats.
        assert_eq!(
            pointer.mouse_move(Some(&m), at(5, 3)),
            Some(TerminalPointerCommand::Update { column: 5, row: 3 })
        );
        assert_eq!(
            pointer.mouse_move(Some(&m), at(5, 3)),
            Some(TerminalPointerCommand::Update { column: 5, row: 3 })
        );
        // Release cell is applied first even though the last move already
        // reported it, then Finish (the binary finishes and auto-copies).
        assert_eq!(
            pointer.mouse_up(Some(&m), at(7, 4), 1),
            vec![
                TerminalPointerCommand::Update { column: 7, row: 4 },
                TerminalPointerCommand::Finish,
            ]
        );
        assert!(!pointer.is_pressed());
        // Nothing after the release: no stray update/finish/auto-copy.
        assert_eq!(pointer.mouse_move(Some(&m), at(8, 5)), None);
        assert!(pointer.mouse_up(Some(&m), at(8, 5), 1).is_empty());
    }

    #[test]
    fn plain_click_without_moving_still_updates_finish_and_autocopies() {
        // Slint's selection_end always applies the release cell and calls
        // finish + auto-copy; the Host decides that a click without movement
        // clears the selection and yields no copy text.
        let m = metrics(80, 24, 1.0);
        let mut pointer = TerminalPointer::new();
        pointer.mouse_down(Some(&m), at(4, 2));
        assert_eq!(
            pointer.mouse_up(Some(&m), at(4, 2), 1),
            vec![
                TerminalPointerCommand::Update { column: 4, row: 2 },
                TerminalPointerCommand::Finish,
            ]
        );
    }

    #[test]
    fn move_without_a_terminal_press_is_ignored() {
        let m = metrics(80, 24, 1.0);
        let mut pointer = TerminalPointer::new();
        assert_eq!(pointer.mouse_move(Some(&m), at(1, 1)), None);
        assert!(pointer.mouse_up(Some(&m), at(1, 1), 1).is_empty());
        assert!(!pointer.is_pressed());
    }

    #[test]
    fn drag_outside_the_surface_keeps_updating_with_clamped_coordinates() {
        let m = metrics(80, 24, 1.0);
        let mut pointer = TerminalPointer::new();
        pointer.mouse_down(Some(&m), at(2, 1));
        // The button is grabbed: moves over the dock/status bar/outside the
        // window keep extending the selection, clamped like terminal_grid_cell.
        assert_eq!(
            pointer.mouse_move(Some(&m), (10.0, 10_000.0)),
            Some(TerminalPointerCommand::Update { column: 0, row: 23 })
        );
        // Releasing over the status bar / outside the window is a normal end
        // (Slint's pointer-event Up still reaches selection-end): update the
        // clamped release cell, then finish + auto-copy.
        assert_eq!(
            pointer.mouse_up(Some(&m), (-50.0, 10_000.0), 1),
            vec![
                TerminalPointerCommand::Update { column: 0, row: 23 },
                TerminalPointerCommand::Finish,
            ]
        );
    }

    #[test]
    fn double_click_selects_the_word_on_release_and_suppresses_finish() {
        // First click: begin, release -> update + finish (+ auto-copy).
        let m = metrics(80, 24, 1.0);
        let mut pointer = TerminalPointer::new();
        assert_eq!(
            pointer.mouse_down(Some(&m), at(3, 2)),
            Some(TerminalPointerCommand::Begin { column: 3, row: 2 })
        );
        assert_eq!(
            pointer.mouse_up(Some(&m), at(3, 2), 1),
            vec![
                TerminalPointerCommand::Update { column: 3, row: 2 },
                TerminalPointerCommand::Finish,
            ]
        );

        // Second press (GPUI click count 2): Slint still sends selection-begin
        // on the down; the word selection lands on the release.
        assert_eq!(
            pointer.mouse_down(Some(&m), at(4, 2)),
            Some(TerminalPointerCommand::Begin { column: 4, row: 2 })
        );
        // Moving while the second press is held is an ordinary drag update in
        // Slint (the release then selects the word under the release point).
        assert_eq!(
            pointer.mouse_move(Some(&m), at(5, 2)),
            Some(TerminalPointerCommand::Update { column: 5, row: 2 })
        );
        // The release that follows the double-click must not override the word
        // selection with an empty drag range: SelectWord only, no Update, no
        // Finish, no auto-copy. This is Slint's suppress_selection_end.
        assert_eq!(
            pointer.mouse_up(Some(&m), at(5, 2), 2),
            vec![TerminalPointerCommand::SelectWord { column: 5, row: 2 }]
        );
        assert!(!pointer.is_pressed());
        // The word selection stays; the next move/up does nothing.
        assert_eq!(pointer.mouse_move(Some(&m), at(6, 2)), None);
        assert!(pointer.mouse_up(Some(&m), at(6, 2), 2).is_empty());
    }

    #[test]
    fn double_click_released_outside_the_surface_is_a_plain_end() {
        // Slint fires double_clicked only when the release is inside the
        // TouchArea; otherwise the pointer-up runs selection-end normally.
        let m = metrics(80, 24, 1.0);
        let mut pointer = TerminalPointer::new();
        pointer.mouse_down(Some(&m), at(3, 2));
        assert!(pointer.mouse_up(Some(&m), at(3, 2), 1).len() == 2);
        pointer.mouse_down(Some(&m), at(3, 2));
        // Released over the status bar (below the surface, clamped to row 23):
        // no word selection, no suppression: update + finish.
        assert_eq!(
            pointer.mouse_up(Some(&m), (130.0, 10_000.0), 2),
            vec![
                TerminalPointerCommand::Update { column: 3, row: 23 },
                TerminalPointerCommand::Finish,
            ]
        );
        // Released left of the surface: same ordinary end, clamped to column 0.
        pointer.mouse_down(Some(&m), at(3, 2));
        assert_eq!(
            pointer.mouse_up(Some(&m), (50.0, 50.0 + 27.0), 2),
            vec![
                TerminalPointerCommand::Update { column: 0, row: 1 },
                TerminalPointerCommand::Finish,
            ]
        );
    }

    #[test]
    fn double_click_with_an_unmappable_grid_falls_back_to_finish_only() {
        // cols/rows = 0: `select_word_at` early-returns before setting the
        // suppress flag, so the release reaches selection-end: no update (no
        // cell), but finish still runs unconditionally.
        let zero = metrics(0, 0, 1.0);
        let mut pointer = TerminalPointer::new();
        assert_eq!(pointer.mouse_down(Some(&zero), at(3, 2)), None);
        assert!(pointer.is_pressed());
        assert_eq!(pointer.mouse_move(Some(&zero), at(4, 2)), None);
        assert_eq!(
            pointer.mouse_up(Some(&zero), at(3, 2), 2),
            vec![TerminalPointerCommand::Finish]
        );
        assert!(!pointer.is_pressed());

        // Missing metrics (terminal hidden mid-gesture) behave the same: no
        // mapping, but the tracked press still finishes on release.
        pointer.mouse_down(Some(&metrics(80, 24, 1.0)), at(1, 1));
        assert_eq!(pointer.mouse_move(None, at(2, 2)), None);
        assert_eq!(
            pointer.mouse_up(None, at(2, 2), 1),
            vec![TerminalPointerCommand::Finish]
        );
    }

    #[test]
    fn triple_click_selects_the_whole_line_and_a_fourth_click_selects_a_word() {
        // GPUI counts clicks from 1: 2nd = word, 3rd = whole line (product
        // extension), 4th = word again (Slint's even/odd quirk kept for compat),
        // 5th = ordinary click.
        let m = metrics(80, 24, 1.0);
        let mut pointer = TerminalPointer::new();

        // 2nd click -> word selection.
        pointer.mouse_down(Some(&m), at(3, 2));
        assert_eq!(
            pointer.mouse_up(Some(&m), at(3, 2), 2),
            vec![TerminalPointerCommand::SelectWord { column: 3, row: 2 }]
        );

        // 3rd click: down still sends Begin (clears the old selection on the
        // Host); the release selects the whole line and suppresses the trailing
        // selection-end: SelectLine only, no Update/Finish/auto-copy.
        assert_eq!(
            pointer.mouse_down(Some(&m), at(4, 2)),
            Some(TerminalPointerCommand::Begin { column: 4, row: 2 })
        );
        assert_eq!(
            pointer.mouse_up(Some(&m), at(4, 2), 3),
            vec![TerminalPointerCommand::SelectLine { column: 4, row: 2 }]
        );
        assert!(!pointer.is_pressed());
        assert!(pointer.mouse_up(Some(&m), at(4, 2), 3).is_empty());
        // The cell used is the release cell (after any move while held).
        pointer.mouse_down(Some(&m), at(4, 2));
        assert_eq!(
            pointer.mouse_move(Some(&m), at(7, 5)),
            Some(TerminalPointerCommand::Update { column: 7, row: 5 })
        );
        assert_eq!(
            pointer.mouse_up(Some(&m), at(9, 6), 3),
            vec![TerminalPointerCommand::SelectLine { column: 9, row: 6 }]
        );

        // 4th click (GPUI count 4) -> Slint's even/odd quirk selects the word
        // again. It is reproduced rather than "fixed", since the Slint Shell
        // is the behavioural reference.
        pointer.mouse_down(Some(&m), at(5, 2));
        assert_eq!(
            pointer.mouse_up(Some(&m), at(5, 2), 4),
            vec![TerminalPointerCommand::SelectWord { column: 5, row: 2 }]
        );

        // 5th click is ordinary again; a 0 count (not produced by GPUI) is
        // treated like a single click.
        pointer.mouse_down(Some(&m), at(5, 2));
        assert_eq!(
            pointer.mouse_up(Some(&m), at(5, 2), 5),
            vec![
                TerminalPointerCommand::Update { column: 5, row: 2 },
                TerminalPointerCommand::Finish,
            ]
        );
        pointer.mouse_down(Some(&m), at(6, 2));
        assert_eq!(
            pointer.mouse_up(Some(&m), at(6, 2), 0),
            vec![
                TerminalPointerCommand::Update { column: 6, row: 2 },
                TerminalPointerCommand::Finish,
            ]
        );
    }

    #[test]
    fn triple_click_outside_or_unmapped_falls_back_to_the_ordinary_end() {
        let m = metrics(80, 24, 1.0);
        let mut pointer = TerminalPointer::new();
        // Release over the status bar (outside the surface): no line selection,
        // no suppression -> update (clamped) + finish.
        pointer.mouse_down(Some(&m), at(4, 2));
        assert_eq!(
            pointer.mouse_up(Some(&m), (130.0, 10_000.0), 3),
            vec![
                TerminalPointerCommand::Update { column: 3, row: 23 },
                TerminalPointerCommand::Finish,
            ]
        );
        // Zero grid: the line cannot be mapped, finish still runs.
        let zero = metrics(0, 0, 1.0);
        pointer.mouse_down(Some(&zero), at(4, 2));
        assert_eq!(
            pointer.mouse_up(Some(&zero), at(4, 2), 3),
            vec![TerminalPointerCommand::Finish]
        );
    }

    #[test]
    fn middle_and_right_click_actions_follow_the_host_settings_indices() {
        // Settings → Terminal: middle click 0 = paste, 1 = do nothing.
        assert_eq!(middle_click_action(0), TerminalClickAction::Paste);
        assert_eq!(middle_click_action(1), TerminalClickAction::Ignore);
        // Unknown values are treated as "do nothing" (no invented action).
        assert_eq!(middle_click_action(-1), TerminalClickAction::Ignore);
        assert_eq!(middle_click_action(7), TerminalClickAction::Ignore);
        // Right click: 0 = context menu, 1 = paste, 2 = do nothing.
        assert_eq!(right_click_action(0), TerminalClickAction::ContextMenu);
        assert_eq!(right_click_action(1), TerminalClickAction::Paste);
        assert_eq!(right_click_action(2), TerminalClickAction::Ignore);
        // An unknown right-click index keeps the historical context menu
        // rather than silently disabling right click.
        assert_eq!(right_click_action(-1), TerminalClickAction::ContextMenu);
        assert_eq!(right_click_action(9), TerminalClickAction::ContextMenu);
    }

    #[test]
    fn double_click_on_surface_edge_clamps_like_a_drag() {
        // Slint maps the release cell with the same clamp rules for words.
        let m = metrics(80, 24, 1.0);
        let mut pointer = TerminalPointer::new();
        pointer.mouse_down(Some(&m), (899.0, 529.0));
        assert_eq!(
            pointer.mouse_up(Some(&m), (899.0, 529.0), 2),
            vec![TerminalPointerCommand::SelectWord {
                column: 79,
                row: 23
            }]
        );
    }
}

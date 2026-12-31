//! Terminal screen grid and scrollback.

use std::collections::VecDeque;
use std::sync::Arc;

use unicode_width::UnicodeWidthChar;

use crate::cell::{CellStyle, TerminalCell};
use crate::color::TerminalColor;

/// Default scrollback line limit used by [`TerminalGrid::new`].
pub const DEFAULT_SCROLLBACK_LINES: usize = 10_000;
/// Default scrollback cell limit used by [`TerminalGrid::new`].
pub const DEFAULT_SCROLLBACK_MAX_CELLS: usize = 2_000_000;

/// A run of columns that share one style inside a [`ScrollbackLine`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct StyleSpan {
    start: u16,
    len: u16,
    style: CellStyle,
}

/// A run of columns that share one OSC 8 hyperlink inside a [`ScrollbackLine`].
#[derive(Debug, Clone, PartialEq, Eq)]
struct HyperlinkSpan {
    start: u16,
    len: u16,
    uri: Arc<str>,
}

/// One scrollback line in compressed form.
///
/// Glyphs are stored in column order inside `text`. `glyph_lens` holds each
/// glyph's UTF-8 byte length and `glyph_widths` the columns it consumes:
/// `0` marks an orphan wide continuation cell, `1` a normal cell and `2` a
/// wide glyph whose second column is re-created as a continuation cell.
/// Trailing blank cells never enter `text`; their styles stay in `spans` so
/// background colors survive the round trip.
#[derive(Debug, Clone, PartialEq, Eq)]
struct ScrollbackLine {
    columns: u16,
    wrapped_from_prev: bool,
    trailing_wrap_pad: bool,
    text: String,
    glyph_lens: Vec<u8>,
    glyph_widths: Vec<u8>,
    spans: Vec<StyleSpan>,
    links: Vec<HyperlinkSpan>,
}

impl ScrollbackLine {
    fn compress(cells: &[TerminalCell]) -> Self {
        Self::compress_wrapped(cells, false, false)
    }

    fn compress_wrapped(
        cells: &[TerminalCell],
        wrapped_from_prev: bool,
        trailing_wrap_pad: bool,
    ) -> Self {
        let mut line = Self {
            columns: u16::try_from(cells.len()).unwrap_or(u16::MAX),
            wrapped_from_prev,
            trailing_wrap_pad,
            text: String::new(),
            glyph_lens: Vec::new(),
            glyph_widths: Vec::new(),
            spans: compress_spans(cells),
            links: compress_links(cells),
        };
        // Blank cells at the end never enter `text`; only their styles (kept
        // by `spans`) matter, so stop before they grow the arrays.
        let mut end = cells.len();
        while end > 0 {
            let cell = &cells[end - 1];
            if cell.wide_continuation || cell.grapheme != " " {
                break;
            }
            end -= 1;
        }
        let mut column = 0;
        while column < end {
            let cell = &cells[column];
            let (grapheme, width) = if cell.wide_continuation {
                // Orphan continuation: keep it so the round trip stays lossless.
                (cell.grapheme.as_str(), 0u8)
            } else if glyph_is_wide(cell)
                && cells
                    .get(column + 1)
                    .is_some_and(|next| next.wide_continuation)
            {
                (cell.grapheme.as_str(), 2u8)
            } else {
                (cell.grapheme.as_str(), 1u8)
            };
            line.push_glyph(grapheme, width);
            column += if width == 2 { 2 } else { 1 };
        }
        line
    }

    fn materialize(&self) -> Vec<TerminalCell> {
        let columns = usize::from(self.columns);
        let mut cells = vec![TerminalCell::default(); columns];
        for span in &self.spans {
            let start = usize::from(span.start).min(columns);
            let end = start.saturating_add(usize::from(span.len)).min(columns);
            let blank = TerminalCell::blank_with_style(&span.style);
            for cell in &mut cells[start..end] {
                *cell = blank.clone();
            }
        }

        let mut column = 0usize;
        let mut offset = 0usize;
        for (index, glyph_len) in self.glyph_lens.iter().enumerate() {
            let Some(&width) = self.glyph_widths.get(index) else {
                break;
            };
            let byte_len = usize::from(*glyph_len);
            let Some(grapheme) = self.text.get(offset..offset + byte_len) else {
                break;
            };
            offset += byte_len;
            if column >= cells.len() {
                break;
            }
            match width {
                0 => {
                    let mut cell = cells[column].clone();
                    cell.grapheme = grapheme.to_owned();
                    cell.wide_continuation = true;
                    cells[column] = cell;
                    column += 1;
                }
                2 => {
                    let mut cell = cells[column].clone();
                    cell.grapheme = grapheme.to_owned();
                    cells[column] = cell;
                    if column + 1 < cells.len() {
                        let mut continuation = cells[column + 1].clone();
                        continuation.grapheme = " ".to_owned();
                        continuation.wide_continuation = true;
                        cells[column + 1] = continuation;
                    }
                    column += 2;
                }
                _ => {
                    let mut cell = cells[column].clone();
                    cell.grapheme = grapheme.to_owned();
                    cells[column] = cell;
                    column += 1;
                }
            }
        }
        for link in &self.links {
            let start = usize::from(link.start).min(cells.len());
            let end = start.saturating_add(usize::from(link.len)).min(cells.len());
            for cell in &mut cells[start..end] {
                cell.hyperlink = Some(Arc::clone(&link.uri));
            }
        }
        cells
    }

    fn push_glyph(&mut self, grapheme: &str, width: u8) {
        self.text.push_str(grapheme);
        self.glyph_lens
            .push(u8::try_from(grapheme.len()).unwrap_or(u8::MAX));
        self.glyph_widths.push(width);
    }

    fn heap_bytes(&self) -> usize {
        self.text.capacity()
            + self.glyph_lens.capacity()
            + self.glyph_widths.capacity()
            + self.spans.capacity() * std::mem::size_of::<StyleSpan>()
            + self.links.capacity() * std::mem::size_of::<HyperlinkSpan>()
    }
}

fn compress_links(cells: &[TerminalCell]) -> Vec<HyperlinkSpan> {
    let mut spans: Vec<HyperlinkSpan> = Vec::new();
    let mut column = 0usize;
    while column < cells.len() {
        let Some(uri) = cells[column].hyperlink.as_ref() else {
            column += 1;
            continue;
        };
        let start = column;
        while column < cells.len() && cells[column].hyperlink.as_ref() == Some(uri) {
            column += 1;
        }
        spans.push(HyperlinkSpan {
            start: u16::try_from(start).unwrap_or(u16::MAX),
            len: u16::try_from(column - start).unwrap_or(u16::MAX),
            uri: Arc::clone(uri),
        });
    }
    spans
}

fn compress_spans(cells: &[TerminalCell]) -> Vec<StyleSpan> {
    let default = CellStyle::default();
    let mut spans: Vec<StyleSpan> = Vec::new();
    let mut column = 0usize;
    while column < cells.len() {
        let style = cell_style(&cells[column]);
        let start = column;
        while column < cells.len() && cell_style(&cells[column]) == style {
            column += 1;
        }
        if style != default {
            spans.push(StyleSpan {
                start: u16::try_from(start).unwrap_or(u16::MAX),
                len: u16::try_from(column - start).unwrap_or(u16::MAX),
                style,
            });
        }
    }
    spans
}

fn cell_style(cell: &TerminalCell) -> CellStyle {
    CellStyle {
        foreground: cell.foreground,
        background: cell.background,
        bold: cell.bold,
        dim: cell.dim,
        italic: cell.italic,
        underline: cell.underline,
        reverse: cell.reverse,
        hidden: cell.hidden,
        strikethrough: cell.strikethrough,
    }
}

fn glyph_is_wide(cell: &TerminalCell) -> bool {
    cell.grapheme
        .chars()
        .next()
        .map(|character| UnicodeWidthChar::width(character).unwrap_or(1) >= 2)
        .unwrap_or(false)
}

/// Normalizes one row of cells to `target_columns`.
///
/// Narrower rows keep their existing left-aligned cells and are padded with
/// default blanks on the right. Wider rows are truncated to `target_columns`
/// without leaving a split wide glyph at the right boundary.
pub fn normalize_line_width(cells: &mut Vec<TerminalCell>, target_columns: usize) {
    if target_columns == 0 {
        cells.clear();
        return;
    }
    if cells.len() > target_columns {
        let split_wide = cells
            .get(target_columns)
            .is_some_and(|next| next.wide_continuation);
        cells.truncate(target_columns);
        if split_wide {
            let style = cell_style(&cells[target_columns - 1]);
            cells[target_columns - 1] = TerminalCell::blank_with_style(&style);
        }
    } else if cells.len() < target_columns {
        cells.resize(target_columns, TerminalCell::default());
    }
}

fn content_end(cells: &[TerminalCell]) -> usize {
    let mut end = cells.len();
    while end > 0 {
        let cell = &cells[end - 1];
        if cell.wide_continuation || cell.grapheme != " " {
            break;
        }
        end -= 1;
    }
    end
}

/// Count the contiguous blank rows at the bottom of `lines` that sit strictly
/// below `cursor_row`.
///
/// A shrink can give up those rows without losing visible output or moving the
/// cursor. Callers consume them before scrolling rows above the cursor into
/// scrollback, so opening a bottom dock only trims the empty area below the
/// prompt instead of pushing the visible output off the top of the screen.
fn trailing_blank_rows_below(lines: &[Vec<TerminalCell>], cursor_row: usize) -> usize {
    let mut blank = 0usize;
    let mut row = lines.len();
    while row > cursor_row.saturating_add(1) {
        row -= 1;
        if content_end(&lines[row]) != 0 {
            break;
        }
        blank += 1;
    }
    blank
}

fn wrap_cells_with_ranges(
    cells: &[TerminalCell],
    width: usize,
    active_end: usize,
) -> Vec<(Vec<TerminalCell>, bool, usize, usize)> {
    if width == 0 {
        return Vec::new();
    }
    let end = active_end.min(cells.len());
    if end <= width {
        let mut single = cells.to_vec();
        if single.len() > width {
            normalize_line_width(&mut single, width);
        }
        let taken = single.len();
        return vec![(single, false, 0, taken)];
    }

    let mut chunks = Vec::new();
    let mut offset = 0usize;
    while offset < end {
        let remaining = end - offset;
        let mut take = remaining.min(width);
        let trailing_pad = offset + take < end
            && cells
                .get(offset + take)
                .is_some_and(|next| next.wide_continuation)
            && take > 1;
        if trailing_pad {
            take -= 1;
        }
        let mut chunk = cells[offset..offset + take].to_vec();
        if trailing_pad {
            let style = cell_style(chunk.last().unwrap_or(&cells[offset]));
            chunk.push(TerminalCell::blank_with_style(&style));
        }
        chunks.push((chunk, trailing_pad, offset, take));
        offset += take;
    }
    chunks
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalModes {
    pub application_cursor: bool,
    pub auto_wrap: bool,
    pub cursor_visible: bool,
    pub bracketed_paste: bool,
    pub origin_mode: bool,
    pub newline_mode: bool,
    pub alternate_screen: bool,
}

impl Default for TerminalModes {
    fn default() -> Self {
        Self {
            application_cursor: false,
            auto_wrap: true,
            cursor_visible: true,
            bracketed_paste: false,
            origin_mode: false,
            newline_mode: false,
            alternate_screen: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SavedCursor {
    column: u16,
    row: u16,
    style: CellStyle,
    origin_mode: bool,
    auto_wrap: bool,
    pending_wrap: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct MainScreenBackup {
    cells: Vec<TerminalCell>,
    wrap_flags: Vec<bool>,
    columns: u16,
    rows: u16,
    cursor_column: u16,
    cursor_row: u16,
    pending_wrap: bool,
    saved_cursor: Option<SavedCursor>,
    scroll_top: u16,
    scroll_bottom: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalGrid {
    pub columns: u16,
    pub rows: u16,
    pub cells: Vec<TerminalCell>,
    pub cursor_column: u16,
    pub cursor_row: u16,
    scrollback: VecDeque<ScrollbackLine>,
    scrollback_cells: usize,
    scrollback_line_limit: usize,
    scrollback_cell_limit: usize,
    wrap_on_resize: bool,
    modes: TerminalModes,
    pending_wrap: bool,
    scroll_top: u16,
    scroll_bottom: u16,
    saved_cursor: Option<SavedCursor>,
    alt_saved_main: Option<MainScreenBackup>,
    default_background: Option<TerminalColor>,
    /// OSC 8 hyperlink currently open in the output stream; stamped onto cells
    /// printed from now on (like SGR style, but kept on the grid so
    /// [`Self::write_grapheme`] does not need another argument).
    active_hyperlink: Option<Arc<str>>,
    /// Per visible row: `true` when this row is a soft-wrapped continuation of
    /// the row above (the logical line started on an earlier row).
    wrap_flags: Vec<bool>,
    /// Working directory last reported by the shell via OSC 7 / OSC 9;9.
    /// `None` until reported and after a terminal reset. The alternate screen
    /// shares the shell, so entering/leaving it keeps this value.
    reported_cwd: Option<String>,
}

impl TerminalGrid {
    #[must_use]
    pub fn new(columns: u16, rows: u16) -> Self {
        Self::with_limits(
            columns,
            rows,
            DEFAULT_SCROLLBACK_LINES,
            DEFAULT_SCROLLBACK_MAX_CELLS,
        )
    }

    /// Compatibility constructor: only the line limit is capped.
    #[must_use]
    pub fn with_scrollback_limit(columns: u16, rows: u16, scrollback_limit: usize) -> Self {
        Self::with_limits(columns, rows, scrollback_limit, usize::MAX)
    }

    /// Build a grid with both a line and a total-cell scrollback cap.
    #[must_use]
    pub fn with_limits(columns: u16, rows: u16, line_limit: usize, cell_limit: usize) -> Self {
        let len = usize::from(columns) * usize::from(rows);
        Self {
            columns,
            rows,
            cells: vec![TerminalCell::default(); len],
            cursor_column: 0,
            cursor_row: 0,
            scrollback: VecDeque::new(),
            scrollback_cells: 0,
            scrollback_line_limit: line_limit,
            scrollback_cell_limit: cell_limit,
            wrap_on_resize: false,
            modes: TerminalModes::default(),
            pending_wrap: false,
            scroll_top: 0,
            scroll_bottom: rows.saturating_sub(1),
            saved_cursor: None,
            alt_saved_main: None,
            default_background: None,
            active_hyperlink: None,
            wrap_flags: vec![false; usize::from(rows)],
            reported_cwd: None,
        }
    }

    #[must_use]
    pub const fn default_background(&self) -> Option<TerminalColor> {
        self.default_background
    }

    pub fn set_default_background(&mut self, color: Option<TerminalColor>) {
        self.default_background = color;
    }

    /// Set (or close, with `None`) the active OSC 8 hyperlink. Cells printed
    /// while a hyperlink is open carry its URI.
    pub fn set_active_hyperlink(&mut self, uri: Option<Arc<str>>) {
        self.active_hyperlink = uri;
    }

    /// Working directory last reported by the shell (OSC 7 / OSC 9;9).
    #[must_use]
    pub fn reported_cwd(&self) -> Option<&str> {
        self.reported_cwd.as_deref()
    }

    /// Record (or clear, with `None`) the shell-reported working directory.
    pub fn set_reported_cwd(&mut self, cwd: Option<String>) {
        self.reported_cwd = cwd;
    }

    /// The OSC 8 hyperlink currently open in the output stream.
    #[must_use]
    pub fn active_hyperlink(&self) -> Option<&Arc<str>> {
        self.active_hyperlink.as_ref()
    }

    #[must_use]
    pub const fn modes(&self) -> TerminalModes {
        self.modes
    }

    pub fn modes_mut(&mut self) -> &mut TerminalModes {
        &mut self.modes
    }

    #[must_use]
    pub const fn scroll_region(&self) -> (u16, u16) {
        (self.scroll_top, self.scroll_bottom)
    }

    /// Replace both scrollback caps and evict overflow immediately.
    pub fn set_scrollback_limits(&mut self, line_limit: usize, cell_limit: usize) {
        self.scrollback_line_limit = line_limit;
        self.scrollback_cell_limit = cell_limit;
        self.evict_scrollback();
    }

    /// Current `(line_limit, cell_limit)` scrollback caps.
    #[must_use]
    pub const fn scrollback_limits(&self) -> (usize, usize) {
        (self.scrollback_line_limit, self.scrollback_cell_limit)
    }

    /// Whether wide lines wrap to fit the current viewport width on resize.
    #[must_use]
    pub const fn wrap_on_resize(&self) -> bool {
        self.wrap_on_resize
    }

    /// Toggle whether wide lines wrap or stay truncated at historical capture width.
    pub fn set_wrap_on_resize(&mut self, enabled: bool) {
        if self.wrap_on_resize == enabled {
            return;
        }
        self.wrap_on_resize = enabled;
        if enabled {
            self.reflow_scrollback_to_width(usize::from(self.columns));
        } else {
            self.unwrap_scrollback();
        }
    }

    fn reflow_scrollback_to_width(&mut self, width: usize) {
        if width == 0 || self.scrollback.is_empty() {
            return;
        }
        let old = std::mem::take(&mut self.scrollback);
        self.scrollback_cells = 0;

        let mut logical_lines: Vec<(Vec<TerminalCell>, bool)> = Vec::with_capacity(old.len());
        for line in old {
            let cells = line.materialize();
            if line.wrapped_from_prev {
                if let Some((prev_cells, prev_trailing_pad)) = logical_lines.last_mut() {
                    if *prev_trailing_pad {
                        prev_cells.pop();
                    }
                    prev_cells.extend(cells);
                    *prev_trailing_pad = line.trailing_wrap_pad;
                    continue;
                }
            }
            logical_lines.push((cells, line.trailing_wrap_pad));
        }

        for (cells, _) in logical_lines {
            let active_end = content_end(&cells);
            let chunks = wrap_cells_with_ranges(&cells, width, active_end);
            for (index, (chunk, trailing_pad, _, _)) in chunks.into_iter().enumerate() {
                if chunk.is_empty() {
                    continue;
                }
                let compressed = ScrollbackLine::compress_wrapped(&chunk, index > 0, trailing_pad);
                self.scrollback_cells = self
                    .scrollback_cells
                    .saturating_add(usize::from(compressed.columns));
                self.scrollback.push_back(compressed);
            }
        }
        self.evict_scrollback();
    }

    fn unwrap_scrollback(&mut self) {
        if !self.scrollback.iter().any(|line| line.wrapped_from_prev) {
            return;
        }
        let old = std::mem::take(&mut self.scrollback);
        self.scrollback_cells = 0;

        let mut logical_lines: Vec<(Vec<TerminalCell>, bool)> = Vec::with_capacity(old.len());
        for line in old {
            let cells = line.materialize();
            if line.wrapped_from_prev {
                if let Some((prev_cells, prev_trailing_pad)) = logical_lines.last_mut() {
                    if *prev_trailing_pad {
                        prev_cells.pop();
                    }
                    prev_cells.extend(cells);
                    *prev_trailing_pad = line.trailing_wrap_pad;
                    continue;
                }
            }
            logical_lines.push((cells, line.trailing_wrap_pad));
        }

        for (cells, _) in logical_lines {
            let compressed = ScrollbackLine::compress(&cells);
            self.scrollback_cells = self
                .scrollback_cells
                .saturating_add(usize::from(compressed.columns));
            self.scrollback.push_back(compressed);
        }
        self.evict_scrollback();
    }

    #[must_use]
    pub fn cell(&self, column: u16, row: u16) -> Option<&TerminalCell> {
        self.index(column, row)
            .and_then(|index| self.cells.get(index))
    }

    fn clear_wide_overlap(&mut self, column: u16, row: u16) {
        let Some(index) = self.index(column, row) else {
            return;
        };
        if self.cells[index].wide_continuation && column > 0 {
            if let Some(prev) = self.index(column - 1, row) {
                let style = cell_style(&self.cells[prev]);
                self.cells[prev] = TerminalCell::blank_with_style(&style);
            }
            self.cells[index].wide_continuation = false;
        }
        if column + 1 < self.columns {
            if let Some(next) = self.index(column + 1, row) {
                if self.cells[next].wide_continuation {
                    let style = cell_style(&self.cells[next]);
                    self.cells[next] = TerminalCell::blank_with_style(&style);
                }
            }
        }
    }

    fn clear_row_range(&mut self, row: u16, start_col: u16, end_col: u16, blank: &TerminalCell) {
        if row >= self.rows || self.columns == 0 {
            return;
        }
        let start = start_col.min(self.columns);
        let end = end_col.min(self.columns);
        if start >= end {
            return;
        }
        if let Some(idx) = self.index(start, row) {
            if self.cells[idx].wide_continuation && start > 0 {
                if let Some(prev) = self.index(start - 1, row) {
                    let style = cell_style(&self.cells[prev]);
                    self.cells[prev] = TerminalCell::blank_with_style(&style);
                }
            }
        }
        if end < self.columns {
            if let Some(idx) = self.index(end, row) {
                if self.cells[idx].wide_continuation {
                    let style = cell_style(&self.cells[idx]);
                    self.cells[idx] = TerminalCell::blank_with_style(&style);
                }
            }
        }
        let row_start = usize::from(row) * usize::from(self.columns);
        for cell in &mut self.cells[row_start + usize::from(start)..row_start + usize::from(end)] {
            *cell = blank.clone();
        }
    }

    pub fn put_cell(&mut self, column: u16, row: u16, cell: TerminalCell) {
        debug_assert_eq!(
            self.cells.len(),
            usize::from(self.rows) * usize::from(self.columns),
            "grid cells must stay exactly rows * columns"
        );
        if !cell.wide_continuation {
            self.clear_wide_overlap(column, row);
        }
        if let Some(index) = self.index(column, row) {
            self.cells[index] = cell;
        }
    }

    pub fn clear_screen(&mut self, style: &CellStyle) {
        self.cells.fill(TerminalCell::blank_with_style(style));
        self.cursor_column = 0;
        self.cursor_row = 0;
        self.pending_wrap = false;
        self.debug_assert_shape();
    }

    /// Absolute cursor position (0-based, clamped to the screen).
    pub fn set_cursor(&mut self, column: u16, row: u16) {
        self.cursor_column = column.min(self.columns.saturating_sub(1));
        self.cursor_row = row.min(self.rows.saturating_sub(1));
        self.pending_wrap = false;
    }

    /// Origin-mode-aware absolute cursor position (0-based relative to origin).
    pub fn set_cursor_origin_aware(&mut self, column: u16, row: u16) {
        self.cursor_column = column.min(self.columns.saturating_sub(1));
        if self.modes.origin_mode && self.rows > 0 {
            let top = self.scroll_top.min(self.rows - 1);
            let bottom = self.scroll_bottom.min(self.rows - 1).max(top);
            self.cursor_row = top.saturating_add(row).min(bottom);
        } else {
            self.cursor_row = row.min(self.rows.saturating_sub(1));
        }
        self.pending_wrap = false;
    }

    /// Move the cursor by `(d_col, d_row)` without wrapping; clamped to the screen.
    pub fn move_cursor(&mut self, d_col: i32, d_row: i32) {
        let column = (i32::from(self.cursor_column) + d_col)
            .clamp(0, i32::from(self.columns.saturating_sub(1)));
        let row =
            (i32::from(self.cursor_row) + d_row).clamp(0, i32::from(self.rows.saturating_sub(1)));
        self.cursor_column = column as u16;
        self.cursor_row = row as u16;
        self.pending_wrap = false;
    }

    /// Move vertically respecting active DECSTBM scroll region boundaries (CUU/CUD).
    pub fn move_cursor_in_scroll_region(&mut self, d_row: i32) {
        self.pending_wrap = false;
        if self.rows == 0 || d_row == 0 {
            return;
        }
        let top = self.scroll_top.min(self.rows - 1);
        let bottom = self.scroll_bottom.min(self.rows - 1).max(top);
        let min_row = if d_row < 0 && self.cursor_row >= top {
            top
        } else {
            0
        };
        let max_row = if d_row > 0 && self.cursor_row <= bottom {
            bottom
        } else {
            self.rows - 1
        };
        let row =
            (i32::from(self.cursor_row) + d_row).clamp(i32::from(min_row), i32::from(max_row));
        self.cursor_row = row as u16;
    }

    /// Erase in display (`CSI n J`). Does not move the cursor.
    ///
    /// - `0`: cursor through end of screen
    /// - `1`: start of screen through cursor
    /// - `2` / `3`: entire screen (`3` also clears scrollback)
    pub fn erase_in_display(&mut self, mode: u16, style: &CellStyle) {
        let blank = TerminalCell::blank_with_style(style);
        if self.rows == 0 || self.columns == 0 {
            if mode == 3 {
                self.clear_scrollback();
            }
            return;
        }
        let cols = usize::from(self.columns);
        match mode {
            0 => {
                self.clear_row_range(self.cursor_row, self.cursor_column, self.columns, &blank);
                let next_row_start = usize::from(self.cursor_row + 1) * cols;
                if next_row_start < self.cells.len() {
                    self.cells[next_row_start..].fill(blank);
                }
            }
            1 => {
                let prev_rows_end = usize::from(self.cursor_row) * cols;
                if prev_rows_end > 0 {
                    let end = prev_rows_end.min(self.cells.len());
                    self.cells[..end].fill(blank.clone());
                }
                self.clear_row_range(
                    self.cursor_row,
                    0,
                    self.cursor_column.saturating_add(1),
                    &blank,
                );
            }
            2 => {
                self.cells.fill(blank);
            }
            3 => {
                self.cells.fill(blank);
                self.clear_scrollback();
            }
            _ => {}
        }
        match mode {
            0 => {
                let start = usize::from(self.cursor_row) + usize::from(self.cursor_column > 0);
                for flag in self.wrap_flags.iter_mut().skip(start) {
                    *flag = false;
                }
            }
            1 => {
                for flag in self
                    .wrap_flags
                    .iter_mut()
                    .take(usize::from(self.cursor_row) + 1)
                {
                    *flag = false;
                }
            }
            2 | 3 => self.wrap_flags.fill(false),
            _ => {}
        }
        self.debug_assert_shape();
    }

    /// Erase in line (`CSI n K`). Does not move the cursor.
    ///
    /// - `0`: cursor through end of line
    /// - `1`: start of line through cursor
    /// - `2`: entire line
    pub fn erase_in_line(&mut self, mode: u16, style: &CellStyle) {
        let blank = TerminalCell::blank_with_style(style);
        let (start, end) = match mode {
            0 => (self.cursor_column, self.columns),
            1 => (0, self.cursor_column.saturating_add(1)),
            2 => (0, self.columns),
            _ => return,
        };
        self.clear_row_range(self.cursor_row, start, end, &blank);
    }

    /// Erase `count` characters starting at cursor without moving cursor (`CSI n X`).
    pub fn erase_chars(&mut self, count: u16, style: &CellStyle) {
        self.pending_wrap = false;
        if self.rows == 0 || self.columns == 0 || count == 0 {
            return;
        }
        let blank = TerminalCell::blank_with_style(style);
        let start = self.cursor_column.min(self.columns);
        let end = start.saturating_add(count).min(self.columns);
        self.clear_row_range(self.cursor_row, start, end, &blank);
    }

    /// Insert `count` blank characters at cursor (`CSI n @`), shifting right.
    pub fn insert_chars(&mut self, count: u16, style: &CellStyle) {
        self.pending_wrap = false;
        if self.rows == 0 || self.columns == 0 || count == 0 {
            return;
        }
        let row = self.cursor_row.min(self.rows - 1);
        let col = usize::from(self.cursor_column.min(self.columns - 1));
        let cols = usize::from(self.columns);
        let n = usize::from(count).min(cols - col);
        if n == 0 {
            return;
        }
        self.clear_wide_overlap(col as u16, row);
        let drop_start = cols - n;
        if drop_start > col {
            self.clear_wide_overlap(drop_start as u16, row);
        }
        let row_start = usize::from(row) * cols;
        self.cells[row_start + col..row_start + cols].rotate_right(n);
        self.cells[row_start + col..row_start + col + n]
            .fill(TerminalCell::blank_with_style(style));
    }

    /// Delete `count` characters at cursor (`CSI n P`), shifting left.
    pub fn delete_chars(&mut self, count: u16, style: &CellStyle) {
        self.pending_wrap = false;
        if self.rows == 0 || self.columns == 0 || count == 0 {
            return;
        }
        let row = self.cursor_row.min(self.rows - 1);
        let col = usize::from(self.cursor_column.min(self.columns - 1));
        let cols = usize::from(self.columns);
        let n = usize::from(count).min(cols - col);
        if n == 0 {
            return;
        }
        self.clear_wide_overlap(col as u16, row);
        if col + n < cols {
            let row_start = usize::from(row) * cols;
            if self.cells[row_start + col + n].wide_continuation {
                let s = cell_style(&self.cells[row_start + col + n]);
                self.cells[row_start + col + n] = TerminalCell::blank_with_style(&s);
            }
        }
        let row_start = usize::from(row) * cols;
        self.cells[row_start + col..row_start + cols].rotate_left(n);
        self.cells[row_start + cols - n..row_start + cols]
            .fill(TerminalCell::blank_with_style(style));
    }

    /// Set scrolling region (`CSI top;bottom r`, 1-based). 0 means default bound.
    pub fn set_scroll_region(&mut self, top_1: u16, bottom_1: u16) {
        self.pending_wrap = false;
        if self.rows == 0 {
            self.scroll_top = 0;
            self.scroll_bottom = 0;
            return;
        }
        let top = if top_1 == 0 { 1 } else { top_1 };
        let bottom = if bottom_1 == 0 {
            self.rows
        } else {
            bottom_1.min(self.rows)
        };
        if top < bottom {
            self.scroll_top = top - 1;
            self.scroll_bottom = bottom - 1;
        } else {
            self.scroll_top = 0;
            self.scroll_bottom = self.rows - 1;
        }
        let row = if self.modes.origin_mode {
            self.scroll_top
        } else {
            0
        };
        self.set_cursor(0, row);
    }

    /// Scroll active region up by `count` lines (`CSI n S` / bottom LF).
    pub fn scroll_region_up(&mut self, count: u16, style: &CellStyle) {
        if self.rows == 0 || self.columns == 0 || count == 0 {
            return;
        }
        let top = usize::from(self.scroll_top.min(self.rows - 1));
        let bottom = usize::from(self.scroll_bottom.min(self.rows - 1));
        if top > bottom {
            return;
        }
        let region_len = bottom - top + 1;
        let n = usize::from(count).min(region_len);
        let cols = usize::from(self.columns);
        if !self.modes.alternate_screen && top == 0 && bottom + 1 == usize::from(self.rows) {
            for r in 0..n {
                let line = self.cells[r * cols..(r + 1) * cols].to_vec();
                let wrapped_from_prev = self.wrap_flags.get(r).copied().unwrap_or(false);
                self.push_scrollback_line_with_wrap(line, wrapped_from_prev, false);
            }
        }
        let row_start = top * cols;
        let row_end = (bottom + 1) * cols;
        self.cells[row_start..row_end].rotate_left(n * cols);
        self.cells[row_end - n * cols..row_end].fill(TerminalCell::blank_with_style(style));
        let mut flags: Vec<bool> = (top..=bottom)
            .map(|r| self.wrap_flags.get(r).copied().unwrap_or(false))
            .collect();
        flags.rotate_left(n);
        for flag in flags.iter_mut().skip(region_len - n) {
            *flag = false;
        }
        for (offset, flag) in flags.into_iter().enumerate() {
            if let Some(slot) = self.wrap_flags.get_mut(top + offset) {
                *slot = flag;
            }
        }
        self.debug_assert_shape();
    }

    /// Scroll active region down by `count` lines (`CSI n T` / top RI).
    pub fn scroll_region_down(&mut self, count: u16, style: &CellStyle) {
        if self.rows == 0 || self.columns == 0 || count == 0 {
            return;
        }
        let top = usize::from(self.scroll_top.min(self.rows - 1));
        let bottom = usize::from(self.scroll_bottom.min(self.rows - 1));
        if top > bottom {
            return;
        }
        let region_len = bottom - top + 1;
        let n = usize::from(count).min(region_len);
        let cols = usize::from(self.columns);
        let row_start = top * cols;
        let row_end = (bottom + 1) * cols;
        self.cells[row_start..row_end].rotate_right(n * cols);
        self.cells[row_start..row_start + n * cols].fill(TerminalCell::blank_with_style(style));
        let mut flags: Vec<bool> = (top..=bottom)
            .map(|r| self.wrap_flags.get(r).copied().unwrap_or(false))
            .collect();
        flags.rotate_right(n);
        for flag in flags.iter_mut().take(n) {
            *flag = false;
        }
        for (offset, flag) in flags.into_iter().enumerate() {
            if let Some(slot) = self.wrap_flags.get_mut(top + offset) {
                *slot = flag;
            }
        }
        self.debug_assert_shape();
    }

    /// Insert `count` blank lines at cursor row inside scroll region (`CSI n L`).
    pub fn insert_lines(&mut self, count: u16, style: &CellStyle) {
        self.pending_wrap = false;
        if self.rows == 0 || self.columns == 0 || count == 0 {
            return;
        }
        let top = self.scroll_top.min(self.rows - 1);
        let bottom = self.scroll_bottom.min(self.rows - 1);
        if self.cursor_row < top || self.cursor_row > bottom {
            return;
        }
        let saved_top = self.scroll_top;
        self.scroll_top = self.cursor_row;
        self.scroll_region_down(count, style);
        self.scroll_top = saved_top;
        self.cursor_column = 0;
    }

    /// Delete `count` lines at cursor row inside scroll region (`CSI n M`).
    pub fn delete_lines(&mut self, count: u16, style: &CellStyle) {
        self.pending_wrap = false;
        if self.rows == 0 || self.columns == 0 || count == 0 {
            return;
        }
        let top = self.scroll_top.min(self.rows - 1);
        let bottom = self.scroll_bottom.min(self.rows - 1);
        if self.cursor_row < top || self.cursor_row > bottom {
            return;
        }
        let cols = usize::from(self.columns);
        let cur = usize::from(self.cursor_row);
        let bot = usize::from(bottom);
        let n = usize::from(count).min(bot - cur + 1);
        let row_start = cur * cols;
        let row_end = (bot + 1) * cols;
        self.cells[row_start..row_end].rotate_left(n * cols);
        self.cells[row_end - n * cols..row_end].fill(TerminalCell::blank_with_style(style));
        let region_len = bot - cur + 1;
        let mut flags: Vec<bool> = (cur..=bot)
            .map(|r| self.wrap_flags.get(r).copied().unwrap_or(false))
            .collect();
        flags.rotate_left(n);
        for flag in flags.iter_mut().skip(region_len - n) {
            *flag = false;
        }
        for (offset, flag) in flags.into_iter().enumerate() {
            if let Some(slot) = self.wrap_flags.get_mut(cur + offset) {
                *slot = flag;
            }
        }
        self.cursor_column = 0;
        self.debug_assert_shape();
    }

    /// CR + LF (legacy helper kept for direct callers).
    pub fn newline(&mut self, style: &CellStyle) {
        self.carriage_return();
        self.linefeed(style);
    }

    /// Line feed (`\n` / VT / FF / IND): moves down within scroll region without
    /// resetting column unless LNM (`modes.newline_mode`) is active.
    pub fn linefeed(&mut self, style: &CellStyle) {
        self.pending_wrap = false;
        if self.modes.newline_mode {
            self.cursor_column = 0;
        }
        if self.rows == 0 {
            return;
        }
        let bottom = self.scroll_bottom.min(self.rows - 1);
        if self.cursor_row == bottom {
            self.scroll_region_up(1, style);
        } else if self.cursor_row + 1 < self.rows {
            self.cursor_row += 1;
        }
    }

    /// Reverse index (`ESC M`): moves cursor up, or scrolls scroll region down at top.
    pub fn reverse_index(&mut self, style: &CellStyle) {
        self.pending_wrap = false;
        if self.rows == 0 {
            return;
        }
        let top = self.scroll_top.min(self.rows - 1);
        if self.cursor_row == top {
            self.scroll_region_down(1, style);
        } else {
            self.cursor_row = self.cursor_row.saturating_sub(1);
        }
    }

    pub fn carriage_return(&mut self) {
        self.cursor_column = 0;
        self.pending_wrap = false;
    }

    pub fn backspace(&mut self) {
        if self.pending_wrap {
            self.pending_wrap = false;
        } else {
            self.cursor_column = self.cursor_column.saturating_sub(1);
        }
    }

    /// Move cursor forward `count` 8-column tab stops without overwriting cells.
    pub fn tab_forward(&mut self, count: u16) {
        self.pending_wrap = false;
        if self.columns == 0 {
            return;
        }
        let stops = count.max(1);
        let mut col = self.cursor_column;
        for _ in 0..stops {
            col = (((col / 8) + 1) * 8).min(self.columns - 1);
        }
        self.cursor_column = col;
    }

    /// Move cursor backward `count` 8-column tab stops (`CSI n Z`).
    pub fn tab_backward(&mut self, count: u16) {
        self.pending_wrap = false;
        let stops = count.max(1);
        let mut col = self.cursor_column;
        for _ in 0..stops {
            if col == 0 {
                break;
            }
            col = ((col - 1) / 8) * 8;
        }
        self.cursor_column = col;
    }

    pub fn save_cursor(&mut self, style: CellStyle) {
        self.saved_cursor = Some(SavedCursor {
            column: self.cursor_column,
            row: self.cursor_row,
            style,
            origin_mode: self.modes.origin_mode,
            auto_wrap: self.modes.auto_wrap,
            pending_wrap: self.pending_wrap,
        });
    }

    pub fn restore_cursor(&mut self) -> Option<CellStyle> {
        let saved = self.saved_cursor?;
        self.cursor_column = saved.column.min(self.columns.saturating_sub(1));
        self.cursor_row = saved.row.min(self.rows.saturating_sub(1));
        self.modes.origin_mode = saved.origin_mode;
        self.modes.auto_wrap = saved.auto_wrap;
        self.pending_wrap = saved.pending_wrap && self.cursor_column + 1 >= self.columns;
        Some(saved.style)
    }

    pub fn enter_alternate_screen(&mut self, save_cursor: bool, clear: bool, style: &CellStyle) {
        if save_cursor {
            self.save_cursor(*style);
        }
        if !self.modes.alternate_screen {
            let backup = MainScreenBackup {
                cells: std::mem::replace(
                    &mut self.cells,
                    vec![
                        TerminalCell::default();
                        usize::from(self.columns) * usize::from(self.rows)
                    ],
                ),
                wrap_flags: std::mem::take(&mut self.wrap_flags),
                columns: self.columns,
                rows: self.rows,
                cursor_column: self.cursor_column,
                cursor_row: self.cursor_row,
                pending_wrap: self.pending_wrap,
                saved_cursor: self.saved_cursor,
                scroll_top: self.scroll_top,
                scroll_bottom: self.scroll_bottom,
            };
            self.alt_saved_main = Some(backup);
            self.wrap_flags = vec![false; usize::from(self.rows)];
            self.modes.alternate_screen = true;
            self.scroll_top = 0;
            self.scroll_bottom = self.rows.saturating_sub(1);
            self.pending_wrap = false;
            if clear {
                self.cursor_column = 0;
                self.cursor_row = 0;
            }
        } else if clear {
            self.cells.fill(TerminalCell::default());
            self.wrap_flags.fill(false);
            self.cursor_column = 0;
            self.cursor_row = 0;
            self.pending_wrap = false;
        }
        self.debug_assert_shape();
    }

    pub fn leave_alternate_screen(&mut self, restore_cursor: bool) -> Option<CellStyle> {
        let Some(main) = self.alt_saved_main.take() else {
            self.modes.alternate_screen = false;
            return None;
        };
        let target_cols = usize::from(self.columns);
        let target_rows = usize::from(self.rows);
        let mut restored_cursor_row = main.cursor_row;
        if main.columns == self.columns && main.rows == self.rows {
            self.cells = main.cells;
            self.wrap_flags = main.wrap_flags;
            self.scroll_top = main.scroll_top.min(self.rows.saturating_sub(1));
            self.scroll_bottom = main
                .scroll_bottom
                .min(self.rows.saturating_sub(1))
                .max(self.scroll_top);
        } else {
            let old_cols = usize::from(main.columns);
            let mut lines: Vec<Vec<TerminalCell>> = if old_cols == 0 {
                Vec::new()
            } else {
                main.cells
                    .chunks(old_cols)
                    .map(<[TerminalCell]>::to_vec)
                    .collect()
            };
            let mut flags = main.wrap_flags;
            let main_rows = lines.len();
            let main_cursor_row = usize::from(main.cursor_row).min(main_rows.saturating_sub(1));
            let mut dropped_top = 0usize;
            if lines.len() > target_rows {
                let extra = lines.len() - target_rows;
                // The window may have been shrunk while the fullscreen app was
                // active. Trim the restored main screen's trailing blank rows
                // below its cursor first; only rows above the cursor that no
                // longer fit are moved into scrollback, never silently lost.
                let blank_below = trailing_blank_rows_below(&lines, main_cursor_row);
                dropped_top = extra.saturating_sub(blank_below).min(main_cursor_row);
                for _ in 0..dropped_top {
                    let line = lines.remove(0);
                    let wrapped_from_prev = if flags.is_empty() {
                        false
                    } else {
                        flags.remove(0)
                    };
                    self.push_scrollback_line_with_wrap(line, wrapped_from_prev, false);
                }
            }
            lines.resize_with(target_rows, || vec![TerminalCell::default(); target_cols]);
            for line in &mut lines {
                normalize_line_width(line, target_cols);
            }
            self.cells = lines.into_iter().flatten().collect();
            flags.resize(target_rows, false);
            self.wrap_flags = flags;
            self.scroll_top = 0;
            self.scroll_bottom = self.rows.saturating_sub(1);
            restored_cursor_row =
                u16::try_from(main_cursor_row.saturating_sub(dropped_top)).unwrap_or(u16::MAX);
        }
        self.cursor_column = main.cursor_column.min(self.columns.saturating_sub(1));
        self.cursor_row = restored_cursor_row.min(self.rows.saturating_sub(1));
        self.pending_wrap = main.pending_wrap && self.cursor_column + 1 >= self.columns;
        self.saved_cursor = main.saved_cursor;
        self.modes.alternate_screen = false;
        self.debug_assert_shape();
        if restore_cursor {
            self.restore_cursor()
        } else {
            None
        }
    }

    pub fn reset(&mut self) {
        if self.modes.alternate_screen {
            let _ = self.leave_alternate_screen(false);
        }
        self.cells.fill(TerminalCell::default());
        self.wrap_flags.fill(false);
        self.active_hyperlink = None;
        self.cursor_column = 0;
        self.cursor_row = 0;
        self.modes = TerminalModes::default();
        self.pending_wrap = false;
        self.scroll_top = 0;
        self.scroll_bottom = self.rows.saturating_sub(1);
        self.saved_cursor = None;
        self.default_background = None;
        self.reported_cwd = None;
        self.debug_assert_shape();
    }

    pub fn write_grapheme(&mut self, grapheme: String, width: usize, style: &CellStyle) {
        if self.columns == 0 || self.rows == 0 {
            return;
        }
        let width = width.clamp(1, 2);
        if self.pending_wrap {
            if self.modes.auto_wrap {
                self.cursor_column = 0;
                self.linefeed(style);
                if let Some(flag) = self.wrap_flags.get_mut(
                    usize::from(self.cursor_row).min(usize::from(self.rows.saturating_sub(1))),
                ) {
                    *flag = true;
                }
            } else {
                self.cursor_column = self.columns.saturating_sub(1);
            }
            self.pending_wrap = false;
        }
        if width == 2 && usize::from(self.cursor_column) + 2 > usize::from(self.columns) {
            if self.modes.auto_wrap && self.columns >= 2 {
                let col = self.cursor_column;
                let row = self.cursor_row;
                self.clear_wide_overlap(col, row);
                if let Some(idx) = self.index(col, row) {
                    self.cells[idx] = TerminalCell::blank_with_style(style);
                }
                self.cursor_column = 0;
                self.linefeed(style);
                if let Some(flag) = self.wrap_flags.get_mut(
                    usize::from(self.cursor_row).min(usize::from(self.rows.saturating_sub(1))),
                ) {
                    *flag = true;
                }
            } else if self.columns < 2 {
                return;
            }
        }

        let col = self.cursor_column.min(self.columns - 1);
        let row = self.cursor_row.min(self.rows - 1);
        self.clear_wide_overlap(col, row);
        let mut cell = TerminalCell::blank_with_style(style);
        cell.grapheme = grapheme;
        cell.hyperlink = self.active_hyperlink.clone();
        if let Some(idx) = self.index(col, row) {
            self.cells[idx] = cell;
        }

        if width == 2 && col + 1 < self.columns {
            self.clear_wide_overlap(col + 1, row);
            let mut continuation = TerminalCell::blank_with_style(style);
            continuation.wide_continuation = true;
            continuation.hyperlink = self.active_hyperlink.clone();
            if let Some(idx) = self.index(col + 1, row) {
                self.cells[idx] = continuation;
            }
        }

        if usize::from(col) + width >= usize::from(self.columns) {
            self.cursor_column = self.columns - 1;
            self.pending_wrap = self.modes.auto_wrap;
        } else {
            self.cursor_column = col + width as u16;
            self.pending_wrap = false;
        }
    }

    /// Append a zero-width combining character / variation selector to the previous cell.
    pub fn append_combining_char(&mut self, character: char) {
        if self.columns == 0 || self.rows == 0 {
            return;
        }
        let mut col = if self.pending_wrap {
            self.columns - 1
        } else if self.cursor_column > 0 {
            self.cursor_column - 1
        } else {
            return;
        };
        let row = self.cursor_row.min(self.rows - 1);
        if let Some(idx) = self.index(col, row) {
            if self.cells[idx].wide_continuation && col > 0 {
                col -= 1;
            }
        }
        if let Some(idx) = self.index(col, row) {
            let grapheme = &mut self.cells[idx].grapheme;
            if grapheme.len() + character.len_utf8() <= 64 {
                grapheme.push(character);
            }
        }
    }

    /// Number of lines currently held in the scrollback buffer.
    #[must_use]
    pub fn scrollback_len(&self) -> usize {
        self.scrollback.len()
    }

    /// Drop scrollback only; keep the live screen and cursor intact.
    pub fn clear_scrollback(&mut self) {
        self.scrollback.clear();
        self.scrollback_cells = 0;
    }

    /// Total addressable lines: scrollback plus the visible screen.
    #[must_use]
    pub fn total_lines(&self) -> usize {
        self.scrollback.len() + usize::from(self.rows)
    }

    /// Read a line by absolute index (`0` = oldest scrollback line).
    ///
    /// Scrollback lines are expanded from their compressed form, so the
    /// returned slice is owned.
    #[must_use]
    pub fn line_cells(&self, absolute_line: usize) -> Option<Vec<TerminalCell>> {
        if absolute_line < self.scrollback.len() {
            return self
                .scrollback
                .get(absolute_line)
                .map(ScrollbackLine::materialize);
        }
        let row = u16::try_from(absolute_line - self.scrollback.len()).ok()?;
        self.visible_cells(row).map(<[TerminalCell]>::to_vec)
    }

    /// Zero-copy access to a visible screen row.
    #[must_use]
    pub fn visible_cells(&self, row: u16) -> Option<&[TerminalCell]> {
        if row >= self.rows || self.columns == 0 {
            return None;
        }
        let columns = usize::from(self.columns);
        let start = usize::from(row) * columns;
        self.cells.get(start..start + columns)
    }

    /// Whether absolute line `absolute_line` is a soft-wrapped continuation of
    /// the line above it (the logical line started on an earlier row).
    #[must_use]
    pub fn line_wraps_from_prev(&self, absolute_line: usize) -> bool {
        if absolute_line < self.scrollback.len() {
            return self
                .scrollback
                .get(absolute_line)
                .is_some_and(|line| line.wrapped_from_prev);
        }
        let row = absolute_line - self.scrollback.len();
        if row >= usize::from(self.rows) {
            return false;
        }
        self.wrap_flags.get(row).copied().unwrap_or(false)
    }

    /// Whether absolute line `absolute_line` soft-wraps into the next line.
    #[must_use]
    pub fn line_wraps_to_next(&self, absolute_line: usize) -> bool {
        if absolute_line.saturating_add(1) >= self.total_lines() {
            return false;
        }
        self.line_wraps_from_prev(absolute_line + 1)
    }

    /// Text of a line by absolute index, trimmed like [`Self::line_text`].
    #[must_use]
    pub fn line_text_absolute(&self, absolute_line: usize) -> Option<String> {
        if let Some(line) = self.scrollback.get(absolute_line) {
            return Some(line.text.trim_end().to_owned());
        }
        let row = absolute_line - self.scrollback.len();
        if row >= usize::from(self.rows) || self.columns == 0 {
            return None;
        }
        Some(self.line_text(u16::try_from(row).unwrap_or(u16::MAX)))
    }

    /// Estimated heap footprint of the compressed scrollback buffer.
    ///
    /// Counts the `VecDeque` slots plus each line's allocated text, glyph
    /// metadata and style spans.
    #[must_use]
    pub fn scrollback_bytes_estimate(&self) -> usize {
        self.scrollback.len() * std::mem::size_of::<ScrollbackLine>()
            + self
                .scrollback
                .iter()
                .map(ScrollbackLine::heap_bytes)
                .sum::<usize>()
    }

    /// Resize the screen while keeping the visible content and scrollback.
    ///
    /// When the screen shrinks, trailing blank rows below the cursor are
    /// dropped first; only when those cannot absorb the whole shrink are rows
    /// above the cursor moved into scrollback (keeping the cursor on screen).
    ///
    /// When `wrap_on_resize` is enabled and `columns > 0`, historical scrollback
    /// and visible rows reflow to the new width without splitting wide glyphs.
    /// Otherwise scrollback lines keep their captured width and visible rows
    /// pad or truncate at the column boundary.
    pub fn resize(&mut self, columns: u16, rows: u16) {
        if columns == self.columns && rows == self.rows {
            return;
        }

        if self.modes.alternate_screen {
            let old_cols = usize::from(self.columns);
            let new_rows = usize::from(rows);
            let new_columns = usize::from(columns);
            let mut visible: Vec<Vec<TerminalCell>> = if old_cols == 0 {
                Vec::new()
            } else {
                self.cells
                    .chunks(old_cols)
                    .map(<[TerminalCell]>::to_vec)
                    .collect()
            };
            let mut cursor_row_after = usize::from(self.cursor_row);
            let mut alt_flags = std::mem::take(&mut self.wrap_flags);
            alt_flags.resize(visible.len(), false);
            if visible.len() > new_rows {
                let extra = visible.len() - new_rows;
                // Like the main-screen shrink, give up trailing blank rows
                // below the cursor first: a fullscreen app keeps its top lines
                // (and its cursor in view) while the empty bottom area shrinks.
                let blank_below = trailing_blank_rows_below(&visible, cursor_row_after);
                let drop_top = extra.saturating_sub(blank_below).min(cursor_row_after);
                if drop_top > 0 {
                    visible.drain(0..drop_top);
                    alt_flags.drain(0..drop_top);
                    cursor_row_after = cursor_row_after.saturating_sub(drop_top);
                }
                visible.truncate(new_rows);
            }
            visible.resize_with(new_rows, || vec![TerminalCell::default(); new_columns]);
            alt_flags.resize(new_rows, false);
            for line in &mut visible {
                normalize_line_width(line, new_columns);
            }
            self.columns = columns;
            self.rows = rows;
            self.cells = visible.into_iter().flatten().collect();
            self.wrap_flags = alt_flags;
            self.cursor_row = u16::try_from(cursor_row_after)
                .unwrap_or(u16::MAX)
                .min(rows.saturating_sub(1));
            self.cursor_column = self.cursor_column.min(columns.saturating_sub(1));
            self.scroll_top = 0;
            self.scroll_bottom = rows.saturating_sub(1);
            self.pending_wrap = false;
            self.debug_assert_shape();
            return;
        }

        let old_rows = usize::from(self.rows);
        let new_rows = usize::from(rows);
        let new_columns = usize::from(columns);
        let cursor_row = usize::from(self.cursor_row).min(old_rows.saturating_sub(1));

        let mut visible = self.visible_line_buffers();
        visible.resize_with(old_rows, Vec::new);

        if self.wrap_on_resize && new_columns > 0 {
            if columns != self.columns {
                self.reflow_scrollback_to_width(new_columns);
            }

            let cursor_col = usize::from(self.cursor_column);
            let mut wrapped_visible: Vec<(Vec<TerminalCell>, bool, bool)> =
                Vec::with_capacity(visible.len());
            let mut cursor_row_after = 0usize;
            let mut cursor_col_after = cursor_col.min(new_columns.saturating_sub(1));
            let mut cursor_placed = false;

            for (row_idx, row_cells) in visible.into_iter().enumerate() {
                let row_wrapped_from_prev = self.wrap_flags.get(row_idx).copied().unwrap_or(false);
                let active_end = if row_idx == cursor_row {
                    content_end(&row_cells).max(cursor_col.min(row_cells.len()))
                } else {
                    content_end(&row_cells)
                };
                let chunks = wrap_cells_with_ranges(&row_cells, new_columns, active_end);
                let last_chunk_idx = chunks.len().saturating_sub(1);
                for (chunk_idx, (mut chunk, trailing_pad, offset, take)) in
                    chunks.into_iter().enumerate()
                {
                    if row_idx == cursor_row
                        && !cursor_placed
                        && (chunk_idx == last_chunk_idx || cursor_col < offset + take)
                    {
                        cursor_row_after = wrapped_visible.len();
                        cursor_col_after = cursor_col
                            .saturating_sub(offset)
                            .min(new_columns.saturating_sub(1));
                        cursor_placed = true;
                    }
                    normalize_line_width(&mut chunk, new_columns);
                    wrapped_visible.push((
                        chunk,
                        chunk_idx > 0 || (chunk_idx == 0 && row_wrapped_from_prev),
                        trailing_pad,
                    ));
                }
            }

            while wrapped_visible.len() > new_rows
                && wrapped_visible.len().saturating_sub(1) > cursor_row_after
                && wrapped_visible
                    .last()
                    .is_some_and(|(line, _, _)| content_end(line) == 0)
            {
                wrapped_visible.pop();
            }

            let current_rows = wrapped_visible.len();
            if new_rows >= current_rows {
                let growth = new_rows - current_rows;
                let pulled = growth.min(self.scrollback.len());
                if pulled > 0 {
                    let mut restored = Vec::with_capacity(pulled + wrapped_visible.len());
                    for _ in 0..pulled {
                        let Some(line) = self.scrollback.pop_back() else {
                            break;
                        };
                        self.scrollback_cells = self
                            .scrollback_cells
                            .saturating_sub(usize::from(line.columns));
                        let mut cells = line.materialize();
                        normalize_line_width(&mut cells, new_columns);
                        restored.push((cells, line.wrapped_from_prev, line.trailing_wrap_pad));
                    }
                    restored.reverse();
                    restored.extend(wrapped_visible);
                    wrapped_visible = restored;
                }
                cursor_row_after += pulled;
            } else {
                let remove = current_rows - new_rows;
                let remove_top = remove.min(cursor_row_after);
                for _ in 0..remove_top {
                    if wrapped_visible.is_empty() {
                        break;
                    }
                    let (line, wrapped_from_prev, trailing_wrap_pad) = wrapped_visible.remove(0);
                    self.push_scrollback_line_with_wrap(line, wrapped_from_prev, trailing_wrap_pad);
                    cursor_row_after = cursor_row_after.saturating_sub(1);
                }
                wrapped_visible.truncate(new_rows);
            }

            wrapped_visible.resize_with(new_rows, || {
                (vec![TerminalCell::default(); new_columns], false, false)
            });

            self.columns = columns;
            self.rows = rows;
            let new_flags: Vec<bool> = wrapped_visible
                .iter()
                .map(|(_, wrapped_from_prev, _)| *wrapped_from_prev)
                .collect();
            self.cells = wrapped_visible
                .into_iter()
                .flat_map(|(mut line, _, _)| {
                    normalize_line_width(&mut line, new_columns);
                    line
                })
                .collect();
            self.wrap_flags = new_flags;
            self.cursor_row = u16::try_from(cursor_row_after)
                .unwrap_or(u16::MAX)
                .min(rows.saturating_sub(1));
            self.cursor_column = u16::try_from(cursor_col_after)
                .unwrap_or(u16::MAX)
                .min(columns.saturating_sub(1));
            self.scroll_top = 0;
            self.scroll_bottom = rows.saturating_sub(1);
            self.pending_wrap = false;
            self.debug_assert_shape();
            return;
        }

        let mut cursor_row_after = cursor_row;
        let mut resize_flags = std::mem::take(&mut self.wrap_flags);

        if new_rows >= old_rows {
            let growth = new_rows - old_rows;
            let pulled = growth.min(self.scrollback.len());
            if pulled > 0 {
                let mut restored = Vec::with_capacity(pulled + visible.len());
                let mut pulled_flags = Vec::with_capacity(pulled);
                for _ in 0..pulled {
                    let Some(line) = self.scrollback.pop_back() else {
                        break;
                    };
                    self.scrollback_cells = self
                        .scrollback_cells
                        .saturating_sub(usize::from(line.columns));
                    pulled_flags.push(line.wrapped_from_prev);
                    restored.push(line.materialize());
                }
                pulled_flags.reverse();
                pulled_flags.extend(resize_flags);
                resize_flags = pulled_flags;
                // `pop_back` yields the newest line first; the screen is ordered
                // oldest-first, so the pulled block has to be flipped back.
                restored.reverse();
                restored.extend(visible);
                visible = restored;
            }
            cursor_row_after = cursor_row + pulled;
        } else {
            let remove = old_rows - new_rows;
            // Opening a bottom dock / shrinking the window must trim the blank
            // rows below the cursor first. Only when those cannot absorb the
            // whole shrink are rows above the cursor moved into scrollback, so
            // the visible output stays in place instead of collapsing to the
            // cursor line with blank rows underneath.
            let blank_below = trailing_blank_rows_below(&visible, cursor_row);
            let remove_top = remove.saturating_sub(blank_below).min(cursor_row);
            for _ in 0..remove_top {
                if visible.is_empty() {
                    break;
                }
                let line = visible.remove(0);
                let wrapped_from_prev = if resize_flags.is_empty() {
                    false
                } else {
                    resize_flags.remove(0)
                };
                self.push_scrollback_line_with_wrap(line, wrapped_from_prev, false);
                cursor_row_after = cursor_row_after.saturating_sub(1);
            }
            visible.truncate(new_rows);
        }

        // Pad/truncate the screen to exactly `new_rows` *before* flattening, and
        // give every padded row a full-width blank buffer. Padding with empty
        // buffers used to leave `cells.len() == old_rows * new_columns` while
        // `rows` already reported the new height, so the first write into one of
        // the new rows panicked with `index out of bounds` (see
        // `resize_growth_with_empty_scrollback_keeps_shape_invariant`).
        visible.resize_with(new_rows, || vec![TerminalCell::default(); new_columns]);
        for line in &mut visible {
            normalize_line_width(line, new_columns);
        }

        self.columns = columns;
        self.rows = rows;
        self.cells = visible.into_iter().flatten().collect();
        resize_flags.resize(new_rows, false);
        self.wrap_flags = resize_flags;
        self.cursor_row = u16::try_from(cursor_row_after)
            .unwrap_or(u16::MAX)
            .min(rows.saturating_sub(1));
        self.cursor_column = self.cursor_column.min(columns.saturating_sub(1));
        self.scroll_top = 0;
        self.scroll_bottom = rows.saturating_sub(1);
        self.pending_wrap = false;
        self.debug_assert_shape();
    }

    /// Debug-only guard for the structural invariant: the cell buffer must hold
    /// exactly `rows * columns` cells, so any row in `0..rows` is a full buffer.
    fn debug_assert_shape(&self) {
        debug_assert_eq!(
            self.cells.len(),
            usize::from(self.rows) * usize::from(self.columns),
            "grid cells must stay exactly rows * columns"
        );
    }

    #[must_use]
    pub fn line_text(&self, row: u16) -> String {
        (0..self.columns)
            .filter_map(|column| self.cell(column, row))
            .filter(|cell| !cell.wide_continuation)
            .map(|cell| cell.grapheme.as_str())
            .collect::<String>()
            .trim_end()
            .to_owned()
    }

    #[must_use]
    pub fn visible_lines(&self) -> Vec<String> {
        (0..self.rows).map(|row| self.line_text(row)).collect()
    }

    #[allow(dead_code)]
    fn scroll_up(&mut self, style: &CellStyle) {
        self.scroll_region_up(1, style);
    }

    fn visible_line_buffers(&self) -> Vec<Vec<TerminalCell>> {
        if self.columns == 0 {
            return Vec::new();
        }
        self.cells
            .chunks(usize::from(self.columns))
            .map(<[TerminalCell]>::to_vec)
            .collect()
    }

    fn push_scrollback_line_with_wrap(
        &mut self,
        cells: Vec<TerminalCell>,
        wrapped_from_prev: bool,
        trailing_wrap_pad: bool,
    ) {
        if cells.is_empty() {
            return;
        }
        let line = ScrollbackLine::compress_wrapped(&cells, wrapped_from_prev, trailing_wrap_pad);
        self.scrollback_cells = self
            .scrollback_cells
            .saturating_add(usize::from(line.columns));
        self.scrollback.push_back(line);
        self.evict_scrollback();
    }

    fn evict_scrollback(&mut self) {
        while self.scrollback.len() > self.scrollback_line_limit
            || self.scrollback_cells > self.scrollback_cell_limit
        {
            let Some(line) = self.scrollback.pop_front() else {
                break;
            };
            self.scrollback_cells = self
                .scrollback_cells
                .saturating_sub(usize::from(line.columns));
        }
        if let Some(front) = self.scrollback.front_mut() {
            front.wrapped_from_prev = false;
        }
    }

    fn index(&self, column: u16, row: u16) -> Option<usize> {
        if column < self.columns && row < self.rows {
            Some(usize::from(row) * usize::from(self.columns) + usize::from(column))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{color::CellColor, parser::TerminalParser};

    fn put_line(grid: &mut TerminalGrid, row: u16, text: &str) {
        for (column, character) in text.chars().enumerate() {
            let mut cell = TerminalCell::blank_with_style(&CellStyle::default());
            cell.grapheme = character.to_string();
            grid.put_cell(column as u16, row, cell);
        }
    }

    fn cells_text(cells: &[TerminalCell]) -> String {
        cells
            .iter()
            .filter(|cell| !cell.wide_continuation)
            .map(|cell| cell.grapheme.as_str())
            .collect::<String>()
            .trim_end()
            .to_owned()
    }

    fn styled_cell(grapheme: &str, style: &CellStyle) -> TerminalCell {
        let mut cell = TerminalCell::blank_with_style(style);
        cell.grapheme = grapheme.to_owned();
        cell
    }

    #[test]
    fn absolute_line_helpers_cover_scrollback_and_screen() {
        let mut grid = TerminalGrid::with_scrollback_limit(4, 2, 8);
        put_line(&mut grid, 0, "one");
        grid.newline(&CellStyle::default());
        put_line(&mut grid, 1, "two");
        grid.newline(&CellStyle::default());
        put_line(&mut grid, 1, "thr");

        assert_eq!(grid.scrollback_len(), 1);
        assert_eq!(grid.total_lines(), 3);
        assert_eq!(
            grid.line_cells(0).map(|cells| cells_text(&cells)),
            Some("one".to_owned())
        );
        assert_eq!(
            grid.line_cells(1).map(|cells| cells_text(&cells)),
            Some("two".to_owned())
        );
        assert_eq!(
            grid.line_cells(2).map(|cells| cells_text(&cells)),
            Some("thr".to_owned())
        );
        assert!(grid.line_cells(3).is_none());
    }

    #[test]
    fn parser_written_scrollback_stays_addressable_by_absolute_line() {
        let mut grid = TerminalGrid::with_scrollback_limit(10, 2, 8);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, b"one\r\ntwo\r\nthree\r\nfour");

        let lines = (0..grid.total_lines())
            .map(|line| {
                grid.line_cells(line)
                    .map(|cells| cells_text(&cells))
                    .unwrap_or_default()
            })
            .collect::<Vec<_>>();
        assert_eq!(lines, vec!["one", "two", "three", "four"]);
    }

    #[test]
    fn line_text_absolute_matches_scrollback_and_screen() {
        let mut grid = TerminalGrid::with_scrollback_limit(8, 2, 8);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, b"one\r\ntwo\r\nthree\r\nfour");

        assert_eq!(grid.line_text_absolute(0).as_deref(), Some("one"));
        assert_eq!(grid.line_text_absolute(1).as_deref(), Some("two"));
        assert_eq!(grid.line_text_absolute(2).as_deref(), Some("three"));
        assert_eq!(grid.line_text_absolute(3).as_deref(), Some("four"));
        assert_eq!(grid.line_text_absolute(4), None);
    }

    #[test]
    fn compressed_lines_round_trip_losslessly() {
        let styled_background = CellStyle {
            background: CellColor::ansi(4),
            ..CellStyle::default()
        };
        let bold = CellStyle {
            bold: true,
            foreground: CellColor::ansi(1),
            ..CellStyle::default()
        };
        let underlined = CellStyle {
            underline: true,
            foreground: CellColor::ansi(2),
            ..CellStyle::default()
        };

        let mut cells = vec![TerminalCell::default(); 12];
        cells[0] = styled_cell("H", &CellStyle::default());
        cells[1] = styled_cell("i", &bold);
        cells[2] = styled_cell(" ", &CellStyle::default());
        cells[3] = styled_cell("\u{597d}", &underlined);
        cells[4] = styled_cell(" ", &underlined);
        cells[4].wide_continuation = true;
        for cell in &mut cells[5..] {
            *cell = styled_cell(" ", &styled_background);
        }

        let line = ScrollbackLine::compress(&cells);

        assert_eq!(line.columns, 12);
        // Trailing blanks are represented by spans only.
        assert_eq!(line.text, "Hi \u{597d}");
        assert_eq!(line.glyph_lens.len(), 4);
        assert_eq!(line.glyph_widths, vec![1, 1, 1, 2]);
        assert_eq!(line.materialize(), cells);
        assert!(line.heap_bytes() > 0);
    }

    #[test]
    fn compressed_lines_round_trip_orphan_continuations() {
        let mut cells = vec![TerminalCell::default(); 4];
        let mut wide = styled_cell("\u{597d}", &CellStyle::default());
        wide.foreground = CellColor::ansi(5);
        cells[0] = wide;
        cells[1] = styled_cell(" ", &CellStyle::default());
        cells[1].wide_continuation = true;
        cells[2] = styled_cell("x", &CellStyle::default());
        // Overwrite the wide glyph but leave its continuation cell orphaned.
        cells[0] = styled_cell("a", &CellStyle::default());
        cells[1].foreground = CellColor::ansi(6);

        let line = ScrollbackLine::compress(&cells);

        assert_eq!(line.text, "a x");
        assert_eq!(line.glyph_widths, vec![1, 0, 1]);
        assert_eq!(line.materialize(), cells);
    }

    #[test]
    fn scroll_up_compresses_lines_losslessly() {
        let mut grid = TerminalGrid::with_scrollback_limit(4, 1, 8);
        let bold = CellStyle {
            bold: true,
            ..CellStyle::default()
        };

        for column in 0..4u16 {
            grid.put_cell(column, 0, styled_cell(" ", &bold));
        }
        let original = (0..4)
            .map(|column| grid.cell(column, 0).expect("cell").clone())
            .collect::<Vec<_>>();
        grid.newline(&CellStyle::default());

        assert_eq!(grid.scrollback_len(), 1);
        assert_eq!(grid.line_cells(0), Some(original));
    }

    #[test]
    fn scrollback_limits_evict_oldest_lines_and_cells() {
        let mut by_lines = TerminalGrid::with_limits(4, 1, 2, usize::MAX);
        for line in 0..3 {
            put_line(&mut by_lines, 0, &format!("l{line}"));
            by_lines.newline(&CellStyle::default());
        }
        assert_eq!(by_lines.scrollback_len(), 2);
        assert_eq!(
            by_lines.line_text_absolute(0).as_deref(),
            Some("l1"),
            "oldest line is evicted first"
        );

        let mut by_cells = TerminalGrid::with_limits(4, 1, 100, 8);
        for line in 0..3 {
            put_line(&mut by_cells, 0, &format!("c{line}"));
            by_cells.newline(&CellStyle::default());
        }
        assert_eq!(by_cells.scrollback_len(), 2);
        assert_eq!(by_cells.line_text_absolute(0).as_deref(), Some("c1"));

        by_cells.set_scrollback_limits(1, usize::MAX);
        assert_eq!(by_cells.scrollback_len(), 1);
        assert_eq!(by_cells.line_text_absolute(0).as_deref(), Some("c2"));

        by_cells.set_scrollback_limits(1, 0);
        assert_eq!(by_cells.scrollback_len(), 0);

        let mut unlimited = TerminalGrid::with_limits(4, 1, 8, usize::MAX);
        unlimited.newline(&CellStyle::default());
        assert_eq!(unlimited.scrollback_len(), 1);
        assert_eq!(unlimited.scrollback_limits(), (8, usize::MAX));
    }

    #[test]
    fn scrollback_memory_estimate_stays_below_four_megabytes() {
        let mut grid = TerminalGrid::with_limits(120, 32, 10_000, 2_000_000);
        let mut parser = TerminalParser::new();
        for index in 0..12_000 {
            let line = format!("line {index:>5} scrollback sample output with a few words\r\n");
            parser.advance(&mut grid, line.as_bytes());
        }

        assert_eq!(grid.scrollback_len(), 10_000);
        let estimate = grid.scrollback_bytes_estimate();
        assert!(
            estimate < 4 * 1024 * 1024,
            "scrollback estimate {estimate} bytes exceeds 4 MiB"
        );
        let uncompressed = grid.scrollback_len() * 120 * std::mem::size_of::<TerminalCell>();
        assert!(
            estimate * 4 < uncompressed,
            "compressed estimate {estimate} should stay well below {uncompressed}"
        );
    }

    #[test]
    fn resize_growth_keeps_content_and_cursor_position() {
        let mut grid = TerminalGrid::new(4, 2);
        put_line(&mut grid, 0, "one");
        put_line(&mut grid, 1, "two");
        grid.cursor_row = 1;

        grid.resize(4, 4);

        assert_eq!(grid.rows, 4);
        assert_eq!(grid.line_text(0), "one");
        assert_eq!(grid.line_text(1), "two");
        assert_eq!(grid.line_text(3), "");
        assert_eq!(grid.cursor_row, 1);
        assert_eq!(grid.total_lines(), 4);
    }

    #[test]
    fn resize_keeps_scrollback_capture_width_and_reflows_visible_screen() {
        let mut grid = TerminalGrid::with_scrollback_limit(6, 1, 4);
        put_line(&mut grid, 0, "scroll");
        grid.newline(&CellStyle::default());
        put_line(&mut grid, 0, "screen");

        assert_eq!(grid.scrollback_len(), 1);
        grid.resize(3, 1);

        assert_eq!(grid.line_text(0), "scr");
        assert_eq!(
            grid.line_cells(0).map(|cells| cells_text(&cells)),
            Some("scroll".to_owned())
        );
        assert_eq!(grid.line_cells(0).map(|cells| cells.len()), Some(6));

        grid.resize(5, 1);

        assert_eq!(grid.line_text(0), "scr");
        assert_eq!(grid.line_cells(0).map(|cells| cells.len()), Some(6));
        assert_eq!(grid.columns, 5);
    }

    #[test]
    fn resize_shrink_keeps_cursor_line_and_scrollback() {
        let mut grid = TerminalGrid::with_scrollback_limit(4, 3, 8);
        put_line(&mut grid, 0, "one");
        put_line(&mut grid, 1, "two");
        put_line(&mut grid, 2, "tri");
        grid.cursor_row = 2;
        grid.newline(&CellStyle::default());

        assert_eq!(grid.scrollback_len(), 1);
        grid.cursor_row = 0;
        grid.resize(4, 2);

        assert_eq!(grid.rows, 2);
        assert_eq!(grid.scrollback_len(), 1);
        assert_eq!(grid.line_text(0), "two");
        assert_eq!(grid.line_text(1), "tri");
        assert_eq!(grid.cursor_row, 0);
    }

    #[test]
    fn resize_moves_lines_between_scrollback_and_screen() {
        let mut grid = TerminalGrid::with_scrollback_limit(4, 3, 8);
        put_line(&mut grid, 0, "one");
        put_line(&mut grid, 1, "two");
        put_line(&mut grid, 2, "tri");
        grid.cursor_row = 2;
        grid.newline(&CellStyle::default());

        // Shrinking pushes the row above the cursor into scrollback.
        grid.resize(4, 2);
        assert_eq!(grid.scrollback_len(), 2);
        assert_eq!(grid.line_text_absolute(0).as_deref(), Some("one"));
        assert_eq!(grid.line_text_absolute(1).as_deref(), Some("two"));
        assert_eq!(grid.line_text(0), "tri");
        assert_eq!(grid.cursor_row, 1);

        // Growing pulls it back out of the scrollback tail.
        grid.resize(4, 3);
        assert_eq!(grid.scrollback_len(), 1);
        assert_eq!(grid.line_text_absolute(0).as_deref(), Some("one"));
        assert_eq!(grid.line_text(0), "two");
        assert_eq!(grid.line_text(1), "tri");
        assert_eq!(grid.cursor_row, 2);
    }

    /// The reported bottom-dock bug: a 30-row grid holding 10 lines of output,
    /// a prompt/cursor on row 10 and 19 blank rows below shrinks to 20 rows.
    /// The blank rows below the cursor must be consumed first: all 10 lines
    /// and the prompt stay visible, the cursor keeps its row, nothing is
    /// pushed into scrollback and the remaining 9 rows stay blank.
    #[test]
    fn resize_shrink_consumes_blank_rows_below_cursor_before_scrolling_content() {
        let mut grid = TerminalGrid::with_scrollback_limit(12, 30, 64);
        let mut parser = TerminalParser::new();
        for index in 0..10 {
            parser.advance(&mut grid, format!("line {index}\r\n").as_bytes());
        }
        parser.advance(&mut grid, b"$ ");
        assert_eq!(grid.rows, 30);
        assert_eq!(grid.cursor_row, 10);
        assert_eq!(grid.scrollback_len(), 0);

        // Bottom dock opens: the viewport shrinks 30 -> 20 rows.
        grid.resize(12, 20);

        assert_shape(&grid);
        assert_eq!(grid.columns, 12);
        assert_eq!(grid.rows, 20);
        assert_eq!(grid.cursor_row, 10, "the cursor keeps its row");
        assert_eq!(
            grid.scrollback_len(),
            0,
            "no visible line is pushed into scrollback"
        );
        for index in 0..10u16 {
            assert_eq!(grid.line_text(index), format!("line {index}"));
        }
        assert_eq!(grid.line_text(10), "$");
        for row in 11..20u16 {
            assert_eq!(grid.line_text(row), "", "row {row} is blank");
        }

        // Closing the dock grows the grid back; the blank rows return below
        // the untouched content and the cursor still sits on its prompt.
        grid.resize(12, 30);
        assert_shape(&grid);
        assert_eq!(grid.scrollback_len(), 0);
        assert_eq!(grid.line_text(0), "line 0");
        assert_eq!(grid.line_text(10), "$");
        assert_eq!(grid.cursor_row, 10);
        for row in 11..30u16 {
            assert_eq!(grid.line_text(row), "", "row {row} is blank again");
        }
    }

    /// With fewer blank rows than the shrink needs, the blank rows below the
    /// cursor are still consumed first and only the overflow scrolls rows
    /// above the cursor into scrollback (the cursor stays on the bottom row).
    #[test]
    fn resize_shrink_consumes_blank_rows_then_scrolls_only_the_overflow() {
        let mut grid = TerminalGrid::with_scrollback_limit(6, 6, 32);
        put_line(&mut grid, 0, "row0");
        put_line(&mut grid, 1, "row1");
        put_line(&mut grid, 2, "row2");
        put_line(&mut grid, 3, "row3");
        grid.cursor_row = 3;

        grid.resize(6, 5);
        assert_shape(&grid);
        assert_eq!(grid.scrollback_len(), 0);
        assert_eq!(grid.line_text(0), "row0");
        assert_eq!(grid.line_text(3), "row3");
        assert_eq!(grid.line_text(4), "");
        assert_eq!(grid.cursor_row, 3);

        grid.resize(6, 4);
        assert_shape(&grid);
        assert_eq!(grid.scrollback_len(), 0);
        assert_eq!(grid.line_text(0), "row0");
        assert_eq!(grid.line_text(3), "row3");
        assert_eq!(grid.cursor_row, 3);

        // No blank row is left below the cursor: one row scrolls off the top
        // and the cursor follows the content up.
        grid.resize(6, 3);
        assert_shape(&grid);
        assert_eq!(grid.scrollback_len(), 1);
        assert_eq!(grid.line_text_absolute(0).as_deref(), Some("row0"));
        assert_eq!(grid.line_text(0), "row1");
        assert_eq!(grid.line_text(1), "row2");
        assert_eq!(grid.line_text(2), "row3");
        assert_eq!(grid.cursor_row, 2);
    }

    /// Shrinking while a fullscreen (alternate-screen) app is active and then
    /// leaving it must restore the main screen the same way: trim the blank
    /// rows below its cursor first instead of draining the top lines, and move
    /// any rows that truly no longer fit into scrollback.
    #[test]
    fn alternate_screen_shrink_and_leave_trim_blank_rows_before_scrolling_main() {
        let mut grid = TerminalGrid::with_scrollback_limit(8, 30, 64);
        let mut parser = TerminalParser::new();
        for index in 0..10 {
            parser.advance(&mut grid, format!("main {index}\r\n").as_bytes());
        }
        assert_eq!(grid.cursor_row, 10);
        assert_eq!(grid.scrollback_len(), 0);

        parser.advance(&mut grid, b"\x1b[?1049h\x1b[2J\x1b[Halt");
        assert!(grid.modes().alternate_screen);
        // Dock opens while the fullscreen app is active: 30 -> 20 rows.
        grid.resize(8, 20);
        assert_shape(&grid);
        assert_eq!(grid.line_text(0), "alt");
        assert_eq!(grid.line_text(1), "");
        assert_eq!(grid.cursor_row, 0);

        // Quitting the app restores the main screen at 20 rows: the blank
        // rows below the prompt are dropped, all 10 lines and the cursor row
        // survive and nothing leaks into scrollback.
        parser.advance(&mut grid, b"\x1b[?1049l");
        assert!(!grid.modes().alternate_screen);
        assert_eq!(grid.rows, 20);
        assert_eq!(grid.scrollback_len(), 0);
        for index in 0..10u16 {
            assert_eq!(grid.line_text(index), format!("main {index}"));
        }
        assert_eq!(grid.cursor_row, 10);
        assert_eq!(grid.line_text(10), "");
        assert_eq!(grid.line_text(19), "");

        // Same flow, but the main screen has no blank rows left: leaving the
        // app pushes the overflow rows above the cursor into scrollback and
        // keeps the cursor on its content row.
        let mut full = TerminalGrid::with_scrollback_limit(6, 5, 32);
        for row in 0..5u16 {
            put_line(&mut full, row, &format!("m{row}"));
        }
        full.cursor_row = 4;
        let mut parser = TerminalParser::new();
        parser.advance(&mut full, b"\x1b[?1049h\x1b[2J\x1b[Halt");
        full.resize(6, 3);
        assert_shape(&full);
        assert_eq!(full.line_text(0), "alt");
        parser.advance(&mut full, b"\x1b[?1049l");
        assert_shape(&full);
        assert_eq!(full.rows, 3);
        assert_eq!(full.scrollback_len(), 2);
        assert_eq!(full.line_text_absolute(0).as_deref(), Some("m0"));
        assert_eq!(full.line_text_absolute(1).as_deref(), Some("m1"));
        assert_eq!(full.line_text(0), "m2");
        assert_eq!(full.line_text(1), "m3");
        assert_eq!(full.line_text(2), "m4");
        assert_eq!(full.cursor_row, 2);
    }

    #[test]
    fn resize_after_scrollback_keeps_absolute_access() {
        let mut grid = TerminalGrid::with_scrollback_limit(10, 3, 8);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, b"one\r\ntwo\r\nthree\r\nfour\r\nfive");
        assert_eq!(grid.scrollback_len(), 2);

        grid.resize(6, 2);

        assert_eq!(grid.scrollback_len(), 3, "shrunk row moves into scrollback");
        assert_eq!(grid.line_text_absolute(0).as_deref(), Some("one"));
        assert_eq!(grid.line_text_absolute(1).as_deref(), Some("two"));
        assert_eq!(grid.line_text_absolute(2).as_deref(), Some("three"));
        assert_eq!(grid.line_text(0), "four");
        assert_eq!(grid.line_text(1), "five");

        grid.resize(4, 4);

        // Growing pulls the two most recent scrollback lines back on screen, in
        // chronological order above the rows that were already visible.
        assert_eq!(grid.scrollback_len(), 1);
        assert_eq!(grid.line_text_absolute(0).as_deref(), Some("one"));
        assert_eq!(grid.line_text(0), "two");
        assert_eq!(
            grid.line_text(1),
            "thre",
            "visible lines reflow to 4 columns"
        );
        assert_eq!(grid.line_text(2), "four");
        assert_eq!(grid.line_text(3), "five");
        assert_eq!(
            grid.visible_cells(0).map(cells_text),
            Some("two".to_owned())
        );
        assert!(grid.visible_cells(4).is_none());
        // Scrollback keeps the width it was captured with.
        assert_eq!(grid.line_cells(0).map(|cells| cells.len()), Some(10));
    }

    /// Structural invariant every resize path must keep:
    /// `cells.len() == rows * columns`, so every visible row is a full buffer.
    fn assert_shape(grid: &TerminalGrid) {
        assert_eq!(
            grid.cells.len(),
            usize::from(grid.rows) * usize::from(grid.columns),
            "cells must be exactly rows * columns"
        );
        if grid.columns == 0 {
            return;
        }
        for row in 0..grid.rows {
            assert_eq!(
                grid.visible_cells(row).map(<[TerminalCell]>::len),
                Some(usize::from(grid.columns)),
                "visible row {row} must be a full-width buffer"
            );
        }
    }

    /// Regression for the app crash: growing the screen with an empty scrollback
    /// used to pad the extra rows with *empty* line buffers, so `cells.len()`
    /// stayed at `old_rows * new_columns` while `rows` already reported the new
    /// height. The next write into one of the padded rows panicked with
    /// `index out of bounds: the len is 2496 but the index is 2496`.
    #[test]
    fn resize_growth_with_empty_scrollback_keeps_shape_invariant() {
        let mut grid = TerminalGrid::new(78, 32);
        put_line(&mut grid, 0, "prompt");
        assert_eq!(grid.scrollback_len(), 0);

        grid.resize(78, 36);

        // Write into the row the growth added *before* checking anything else:
        // on the buggy implementation this is where the app crashed with
        // `index out of bounds: the len is 2496 but the index is 2496`.
        put_line(&mut grid, 35, "tail");
        assert_eq!(grid.line_text(35), "tail");

        assert_shape(&grid);
        assert_eq!(grid.scrollback_len(), 0);
        assert_eq!(grid.cells.len(), 36 * 78);
        assert_eq!(grid.line_text(0), "prompt");
        assert_eq!(grid.line_text(34), "");

        grid.cursor_row = 35;
        grid.cursor_column = 4;
        grid.write_grapheme("!".to_owned(), 1, &CellStyle::default());
        assert_eq!(grid.line_text(35), "tail!");

        // The parser write path that crashed in the app must be safe as well.
        let mut parser = TerminalParser::new();
        grid.cursor_column = 0;
        parser.advance(&mut grid, b"more");
        assert_eq!(
            grid.line_text(35),
            "more!",
            "parser overwrote the first cells"
        );
        assert_shape(&grid);
    }

    /// The app sequence that reproduced the crash: banner parsed into an 80x24
    /// grid, viewport grown to 78x36 while the scrollback is still empty, then
    /// the shell keeps printing.
    #[test]
    fn parser_output_after_growing_the_screen_does_not_panic() {
        let mut grid = TerminalGrid::new(80, 24);
        let mut parser = TerminalParser::new();
        parser.advance(
            &mut grid,
            b"Connecting to example.com:2200 as alice\r\nTest shell established\r\n$ ",
        );

        grid.resize(78, 36);

        for index in 0..80 {
            parser.advance(
                &mut grid,
                format!("fake-shell received input: {index}\r\n").as_bytes(),
            );
        }

        assert_shape(&grid);
        assert!(grid.scrollback_len() > 0, "long output must scroll off");
        assert!(
            grid.visible_lines()
                .iter()
                .any(|line| line == "fake-shell received input: 79"),
            "the newest echoed line must be on screen"
        );
    }

    /// Column growth extends every row with blank cells; column shrinking drops
    /// the tail, matching the reflow semantics the scrollback tests pin down.
    #[test]
    fn resize_column_changes_keep_shape_invariant() {
        let mut grid = TerminalGrid::new(4, 2);
        put_line(&mut grid, 0, "ab");
        put_line(&mut grid, 1, "cd");

        grid.resize(8, 2);

        assert_shape(&grid);
        assert_eq!(grid.line_text(0), "ab");
        assert_eq!(grid.line_text(1), "cd");
        assert_eq!(
            grid.cell(7, 0).map(|cell| cell.grapheme.clone()),
            Some(" ".to_owned()),
            "new cells are blank"
        );

        grid.resize(3, 2);

        assert_shape(&grid);
        assert_eq!(grid.line_text(0), "ab");
        assert_eq!(grid.line_text(1), "cd");

        let mut long = TerminalGrid::new(6, 1);
        put_line(&mut long, 0, "abcdef");
        long.resize(3, 1);
        assert_shape(&long);
        assert_eq!(long.line_text(0), "abc", "shrink truncates the line tail");
    }

    /// Shrinking then growing again (with and without column changes) must keep
    /// the shape invariant at every step.
    #[test]
    fn resize_shrink_then_grow_keeps_shape_invariant() {
        let mut grid = TerminalGrid::new(10, 3);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, b"one\r\ntwo\r\nthree\r\nfour\r\nfive");
        assert_shape(&grid);

        for (columns, rows) in [
            (10, 2),
            (10, 6),
            (4, 6),
            (7, 1),
            (1, 1),
            (12, 4),
            (0, 5),
            (3, 0),
            (0, 0),
        ] {
            grid.resize(columns, rows);
            assert_shape(&grid);
            assert_eq!(grid.columns, columns);
            assert_eq!(grid.rows, rows);
        }
    }

    /// Growing with a non-empty scrollback pulls the newest lines back on screen
    /// and keeps the invariant (the order they land in is covered by the
    /// scrollback resize tests).
    #[test]
    fn resize_growth_with_scrollback_pulls_lines_back_and_keeps_shape() {
        let mut grid = TerminalGrid::with_scrollback_limit(10, 3, 8);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, b"one\r\ntwo\r\nthree\r\nfour\r\nfive");
        assert_eq!(grid.scrollback_len(), 2);

        grid.resize(10, 5);

        assert_shape(&grid);
        assert_eq!(grid.scrollback_len(), 0, "growth pulls the scrollback back");
        assert_eq!(grid.total_lines(), 5);
        let visible = grid.visible_lines();
        for line in ["one", "two", "three", "four", "five"] {
            assert!(
                visible.iter().any(|visible| visible.as_str() == line),
                "{line} is missing from the grown screen"
            );
        }
    }

    #[test]
    fn normalize_line_width_pads_shorter_and_truncates_wider_without_splitting_wide_chars() {
        let mut short = vec![
            styled_cell("a", &CellStyle::default()),
            styled_cell("b", &CellStyle::default()),
        ];
        normalize_line_width(&mut short, 5);
        assert_eq!(short.len(), 5);
        assert_eq!(cells_text(&short), "ab");
        assert_eq!(short[4].grapheme, " ");

        let cjk_style = CellStyle {
            foreground: CellColor::rgb(12, 34, 56),
            ..CellStyle::default()
        };
        let wide_lead = styled_cell("你", &cjk_style);
        let mut wide_cont = TerminalCell::blank_with_style(&cjk_style);
        wide_cont.wide_continuation = true;
        let row = vec![
            styled_cell("a", &CellStyle::default()),
            wide_lead,
            wide_cont,
            styled_cell("b", &CellStyle::default()),
        ];

        let mut cut_inside_wide = row.clone();
        normalize_line_width(&mut cut_inside_wide, 2);
        assert_eq!(cut_inside_wide.len(), 2);
        assert_eq!(cut_inside_wide[0].grapheme, "a");
        assert_eq!(cut_inside_wide[1].grapheme, " ");
        assert!(!cut_inside_wide[1].wide_continuation);
        assert_eq!(cut_inside_wide[1].foreground, cjk_style.foreground);

        let mut keep_wide = row.clone();
        normalize_line_width(&mut keep_wide, 3);
        assert_eq!(keep_wide.len(), 3);
        assert_eq!(cells_text(&keep_wide), "a你");

        let mut zero = row;
        normalize_line_width(&mut zero, 0);
        assert!(zero.is_empty());
    }

    #[test]
    fn wrap_mode_resize_wraps_and_reflows_scrollback_across_shrink_and_widen() {
        let mut grid = TerminalGrid::with_scrollback_limit(8, 2, 32);
        grid.set_wrap_on_resize(true);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, b"12345678\r\nABCDEF\r\nbottom");
        assert_eq!(grid.scrollback_len(), 1);

        grid.resize(4, 2);
        assert_shape(&grid);
        let wrapped_scrollback = (0..grid.scrollback_len())
            .filter_map(|line| grid.line_cells(line))
            .map(|cells| cells_text(&cells))
            .collect::<Vec<_>>();
        assert_eq!(
            wrapped_scrollback.get(0..2),
            Some(["1234".to_owned(), "5678".to_owned()].as_slice())
        );

        grid.resize(8, 2);
        assert_shape(&grid);
        let widened_first = grid.line_cells(0).map(|cells| cells_text(&cells));
        assert_eq!(widened_first.as_deref(), Some("12345678"));
    }

    #[test]
    fn wrap_mode_cjk_wide_glyph_does_not_split_across_wrapped_rows_and_round_trips() {
        let mut grid = TerminalGrid::with_scrollback_limit(6, 2, 32);
        grid.set_wrap_on_resize(true);
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, "a你好b\r\nrow2\r\nrow3".as_bytes());
        assert_eq!(grid.scrollback_len(), 1);

        grid.resize(4, 2);
        assert_shape(&grid);
        assert_eq!(
            grid.line_cells(0).map(|cells| cells_text(&cells)),
            Some("a你".to_owned())
        );
        assert_eq!(
            grid.line_cells(1).map(|cells| cells_text(&cells)),
            Some("好b".to_owned())
        );

        grid.resize(6, 2);
        assert_shape(&grid);
        assert_eq!(
            grid.line_cells(0).map(|cells| cells_text(&cells)),
            Some("a你好b".to_owned())
        );
    }

    #[test]
    fn toggling_wrap_on_resize_round_trips_scrollback() {
        let mut grid = TerminalGrid::with_scrollback_limit(8, 2, 32);
        assert!(!grid.wrap_on_resize());
        let mut parser = TerminalParser::new();
        parser.advance(&mut grid, b"abcdefgh\r\nxy\r\nzz");
        assert_eq!(grid.scrollback_len(), 1);

        grid.resize(4, 2);
        assert_shape(&grid);
        assert_eq!(grid.scrollback_len(), 1);
        assert_eq!(grid.line_cells(0).map(|c| c.len()), Some(8));

        grid.set_wrap_on_resize(true);
        assert_eq!(grid.scrollback_len(), 2);
        assert_eq!(
            grid.line_cells(0).map(|cells| cells_text(&cells)),
            Some("abcd".to_owned())
        );
        assert_eq!(
            grid.line_cells(1).map(|cells| cells_text(&cells)),
            Some("efgh".to_owned())
        );

        grid.set_wrap_on_resize(false);
        assert_eq!(grid.scrollback_len(), 1);
        assert_eq!(
            grid.line_cells(0).map(|cells| cells_text(&cells)),
            Some("abcdefgh".to_owned())
        );
    }

    #[test]
    fn wrap_mode_visible_cursor_tracks_wrapped_row_and_column() {
        let mut grid = TerminalGrid::with_scrollback_limit(8, 3, 32);
        grid.set_wrap_on_resize(true);
        put_line(&mut grid, 0, "abcdefgh");
        put_line(&mut grid, 1, "ijklmn");
        grid.set_cursor(5, 1);

        grid.resize(4, 3);
        assert_shape(&grid);
        assert_eq!(grid.cursor_column, 1);
        assert_eq!(
            grid.cell(grid.cursor_column, grid.cursor_row)
                .map(|cell| cell.grapheme.as_str()),
            Some("n")
        );
    }
}

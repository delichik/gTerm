//! Bridges Host terminal snapshots and renderer RGBA frames into the GPUI view.
//!
//! `yshell-gpui-host` decodes the unchanged Host wire snapshot into
//! `yshell_terminal::{CellColor, FontSelection, TerminalPalette}`. This module
//! only converts that data into the renderer's snapshot shape and a GPUI
//! `RenderImage` (BGRA). No terminal parsing / font shaping is duplicated here.
//!
//! # Main-window wiring contract
//!
//! * `TerminalPainter::set_scale(window_scale_factor)` on DPI changes; it
//!   returns `true` when the effective scale changed.
//! * `TerminalPainter::update_snapshot(&snapshot)` / `update_shared_snapshot`
//!   on every `HostEvent::Snapshot`. `true` means the image changed (or the
//!   grid became empty) and the view's terminal slot must be replaced.
//!   Identical snapshots are skipped by a [`SnapshotKey`] that covers session,
//!   frame id, grid size, cursor, selection and default background, so a
//!   tab/session switch with a coincident frame id, a selection change or an
//!   OSC 11 background change still repaints.
//! * `TerminalPainter::repaint()` re-renders the cached snapshot after a DPI
//!   change even if the Host sends no new snapshot; `TerminalPainter::clear()`
//!   drops the image/background (and the cached snapshot) for
//!   `HostEvent::Snapshot(None)` / "no active terminal".
//! * After `update_snapshot`, [`TerminalPainter::columns`],
//!   [`TerminalPainter::rows`], [`TerminalPainter::background`],
//!   [`TerminalPainter::has_selection`], [`TerminalPainter::logical_size`] and
//!   [`TerminalPainter::image`] describe the latest snapshot.
//! * [`TerminalPainter::metrics_revision`] advances whenever the renderer
//!   inputs that affect cell metrics changed (DPI scale, font size, font
//!   selection). When it advances, the caller re-evaluates
//!   [`terminal_size_from_viewport`] with the viewport's logical size and
//!   `painter.cell_size()` / `painter.scale()`, then forwards the result with
//!   the Host UI call `sync_window_terminal_size([window_id, columns, rows])`
//!   (and `note_terminal_viewport_size` / `note_ui_scale_factor` for the
//!   focused window, mirroring `remote_shell::sync_window_viewport`).
//! * [`TerminalPainter::logical_size`] is the bitmap's display size in logical
//!   pixels (`physical bitmap px / scale`). GPUI 0.3.0 keys the bitmap and
//!   scales/letterboxes an `img(...).size_full()` element; to match the Slint
//!   Shell (1 image pixel = 1 device pixel, top-left anchored, remainder blank)
//!   the view must use this logical size with `ObjectFit::None` and paint
//!   [`TerminalPainter::background`] behind it.
//! * [`terminal_input_state`] builds the per-key `TerminalInputState` from the
//!   latest projection + painter (selection flag, viewport rows, focus); never
//!   use `TerminalInputState::default()` inside the key handler.

use std::borrow::Cow;
use std::sync::Arc;

use gpui::RenderImage;
use image::{Frame, ImageBuffer, Rgba};
use yshell_gpui_host::{
    WireFontSelection, WireSelection, WireTerminalAppearance, WireTerminalCell,
    WireTerminalPalette, WireTerminalSnapshot,
};
use yshell_gpui_wire::ShellProjection;
use yshell_terminal::{
    SelectionRange, TerminalCell, TerminalColor, TerminalRenderer, TerminalSnapshot,
};

/// Smallest grid reported to the Host when the viewport is tiny. Mirrors the
/// local Slint Shell's `bootstrap::terminal_size_from_viewport` (20 columns).
pub const MIN_TERMINAL_COLUMNS: u16 = 20;
/// Smallest grid reported to the Host when the viewport is tiny. Mirrors the
/// local Slint Shell's `bootstrap::terminal_size_from_viewport` (4 rows).
pub const MIN_TERMINAL_ROWS: u16 = 4;

/// Mirrors `bootstrap::sanitize_scale_factor`: non-finite / non-positive
/// factors fall back to `1.0` instead of poisoning the cell metrics.
fn sanitize_scale_factor(scale_factor: f32) -> f32 {
    if scale_factor.is_finite() && scale_factor > 0.0 {
        scale_factor
    } else {
        1.0
    }
}

/// Map a logical-pixel viewport onto terminal columns/rows.
///
/// Byte-for-byte behaviour of the existing Shell
/// (`crates/yshell-app/src/bootstrap.rs::terminal_size_from_viewport`):
///
/// * `cell_size` is in **physical** pixels (the renderer rasterizes at
///   `font_size * scale_factor`) while the viewport is in logical pixels, so
///   the viewport is scaled up first;
/// * the grid rounds **down** (`floor`) so only fully visible cells are
///   reported to the PTY and the fractional remainder becomes a blank margin
///   (matching xterm / Alacritty / Windows Terminal / Xshell);
/// * the result is clamped to at least 20 columns x 4 rows;
/// * an invalid scale factor is treated as `1.0` and a zero cell dimension as
///   `1` (never divide by zero or panic).
///
/// The caller feeds this the terminal viewport's *logical* size (excluding any
/// padding the view itself applies, exactly like Slint's
/// `terminal-viewport-width-px`), the painter's current `cell_size()` and
/// `scale()`. Never hard-code a grid: report this result to the Host with
/// `sync_window_terminal_size` and let the projection's
/// `terminal_viewport_columns/rows` drive the status bar.
#[must_use]
pub fn terminal_size_from_viewport(
    width_px: f32,
    height_px: f32,
    cell_size: (u32, u32),
    scale_factor: f32,
) -> (u16, u16) {
    let scale_factor = sanitize_scale_factor(scale_factor);
    let cell_width = cell_size.0.max(1) as f32;
    let cell_height = cell_size.1.max(1) as f32;
    let physical_width = width_px.max(0.0) * scale_factor;
    let physical_height = height_px.max(0.0) * scale_factor;
    let columns = ((physical_width / cell_width).floor() as u16).max(MIN_TERMINAL_COLUMNS);
    let rows = ((physical_height / cell_height).floor() as u16).max(MIN_TERMINAL_ROWS);
    (columns, rows)
}

/// Complete identity of the renderer configuration last applied.
///
/// The previous version only tracked the font size, so a palette-only or
/// font-selection-only appearance change (same font size) was silently ignored
/// and the stale colours/faces stayed on screen. Font size is compared by bit
/// pattern so a NaN payload cannot compare equal to itself, while palette and
/// font selection use their structural equality.
#[derive(Debug, Clone, PartialEq, Eq)]
struct AppearanceSignature {
    font_size_bits: u32,
    palette: WireTerminalPalette,
    font: WireFontSelection,
}

impl AppearanceSignature {
    fn from_wire(appearance: &WireTerminalAppearance) -> Self {
        Self {
            font_size_bits: appearance.font_size.to_bits(),
            palette: appearance.palette,
            font: appearance.font.clone(),
        }
    }

    /// Whether applying `self` over `previous` can change cell metrics (and
    /// therefore the cols/rows the Host must be told). Palette-only changes
    /// are paint-time only and do not affect the grid.
    fn changes_metrics_from(&self, previous: Option<&Self>) -> bool {
        match previous {
            None => true,
            Some(previous) => {
                previous.font_size_bits != self.font_size_bits || previous.font != self.font
            }
        }
    }
}

/// Everything besides the appearance that decides whether a snapshot produces
/// a different bitmap. `frame_id` alone is not sufficient: the Slint Shell
/// resets its `last_frame` on a tab/session change because two sessions can
/// report the same frame id, and selection / OSC 11 background / cursor can
/// change while a payload keeps its id. `empty` makes the transition between
/// "no drawable grid" and a real frame (and vice versa) always repaint.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SnapshotKey {
    session_key: String,
    frame_id: u64,
    columns: u16,
    rows: u16,
    cursor: Option<(u16, u16)>,
    selection: Option<WireSelection>,
    default_background: Option<[u8; 3]>,
    empty: bool,
}

/// Owns the native renderer and the last frame handed to GPUI. All methods are
/// called from the GPUI foreground thread inside the window entity.
pub struct TerminalPainter {
    renderer: TerminalRenderer,
    signature: Option<AppearanceSignature>,
    last_snapshot: Option<SnapshotKey>,
    /// The last snapshot that produced a repaint, kept so [`Self::repaint`] can
    /// re-render it after a DPI change when the Host does not send a fresh
    /// snapshot (it may not be dirty for a pure DPI change). Shared (usually
    /// with the main-window event plumbing) instead of deep-cloning the whole
    /// cell grid for every repaint.
    cached_snapshot: Option<Arc<WireTerminalSnapshot>>,
    /// Link regions of the snapshot that produced the current bitmap; detected
    /// once per repaint instead of rescanning the whole grid for every
    /// `TerminalSlot` rebuilt from this painter.
    cached_links: Vec<crate::terminal_links::LinkSpan>,
    last_image: Option<Arc<RenderImage>>,
    last_background: Option<gpui::Rgba>,
    /// Physical pixel dimensions of the last rendered bitmap (0x0 when empty).
    last_pixel_size: (u32, u32),
    last_columns: u16,
    last_rows: u16,
    last_selection_active: bool,
    scale: f32,
    metrics_revision: u64,
}

impl Default for TerminalPainter {
    fn default() -> Self {
        Self {
            // 16px logical font at scale 1.0, matching `DEFAULT_FONT_SIZE`.
            renderer: TerminalRenderer::new(),
            signature: None,
            last_snapshot: None,
            cached_snapshot: None,
            cached_links: Vec::new(),
            last_image: None,
            last_background: None,
            last_pixel_size: (0, 0),
            last_columns: 0,
            last_rows: 0,
            last_selection_active: false,
            scale: 1.0,
            metrics_revision: 0,
        }
    }
}

impl TerminalPainter {
    pub fn new() -> Self {
        Self::default()
    }

    /// Install the device scale factor used to rasterize glyphs.
    ///
    /// Invalid values fall back to `1.0` exactly like the Slint Shell's
    /// `sanitize_scale_factor`. Returns `true` when the effective scale
    /// changed; the next [`Self::update_snapshot`] is then guaranteed to
    /// repaint even when the Host frame id is unchanged, and
    /// [`Self::metrics_revision`] advances so the caller re-evaluates the grid.
    /// A DPI change may not make the Host dirty, so call [`Self::repaint`]
    /// right away to refresh the cached snapshot at the new scale.
    pub fn set_scale(&mut self, scale: f32) -> bool {
        let scale = sanitize_scale_factor(scale);
        if (scale - self.scale).abs() <= f32::EPSILON {
            return false;
        }
        self.scale = scale;
        self.renderer.set_scale_factor(scale);
        // Scale affects glyph raster metrics: force the next snapshot to
        // repaint even when its Host frame id is unchanged.
        self.last_snapshot = None;
        self.metrics_revision = self.metrics_revision.wrapping_add(1);
        true
    }

    /// Effective device scale factor used by the renderer. The GPUI main
    /// window passes the window scale through [`Self::set_scale`] and gets the
    /// current value back from its view metrics, so this accessor is kept for
    /// callers/tests that compute their own grid or display size.
    #[allow(dead_code)]
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// Width and height of one character cell in **physical** pixels.
    pub fn cell_size(&self) -> (u32, u32) {
        self.renderer.cell_size()
    }

    /// Columns/rows the Host should be told for a logical-pixel viewport,
    /// using the renderer's current cell metrics and scale. Same pure
    /// calculation as [`terminal_size_from_viewport`].
    #[must_use]
    pub fn terminal_size(&self, width_px: f32, height_px: f32) -> (u16, u16) {
        terminal_size_from_viewport(width_px, height_px, self.cell_size(), self.scale)
    }

    /// Advances whenever the renderer inputs that can change cell metrics
    /// changed: DPI scale, or an appearance whose font size / font selection
    /// differs from the last applied one. Palette-only changes and selection /
    /// frame repaints keep the revision stable. Starts at 0.
    ///
    /// Not required by the current GPUI main wiring, which re-evaluates the
    /// grid on its 192 ms viewport tick; kept for an event-driven sync (recompute
    /// only when the revision advances) and covered by tests.
    #[allow(dead_code)]
    pub fn metrics_revision(&self) -> u64 {
        self.metrics_revision
    }

    pub fn image(&self) -> Option<Arc<RenderImage>> {
        self.last_image.clone()
    }

    /// Surface background of the last rendered frame (`frame.surface_background`
    /// from the renderer: palette background, OSC 11 override, or the dominant
    /// program background), or `None` while there is no drawable frame.
    pub fn background(&self) -> Option<gpui::Rgba> {
        self.last_background
    }

    /// Bitmap size in logical pixels (`physical bitmap px / scale`) for a
    /// 1 image pixel = 1 device pixel display, or `None` when there is no
    /// drawable frame. The Slint Shell draws the bitmap top-left at exactly
    /// this size; see the module docs for why GPUI needs it explicitly.
    pub fn logical_size(&self) -> Option<(f32, f32)> {
        if self.last_pixel_size == (0, 0) {
            return None;
        }
        let scale = self.scale;
        Some((
            self.last_pixel_size.0 as f32 / scale,
            self.last_pixel_size.1 as f32 / scale,
        ))
    }

    /// Authoritative grid width of the last drawable snapshot (`columns` sent
    /// by the Host). 0 when the last snapshot had no drawable grid (empty or
    /// malformed payload) or after [`Self::clear`].
    ///
    /// The status bar reads the Host projection's
    /// `terminal_viewport_columns/rows` instead; this accessor exposes the
    /// snapshot's own grid to callers that need it without a projection.
    #[allow(dead_code)]
    pub fn columns(&self) -> u16 {
        self.last_columns
    }

    /// Authoritative grid height of the last drawable snapshot (`rows` sent
    /// by the Host). 0 when the last snapshot had no drawable grid (empty or
    /// malformed payload) or after [`Self::clear`].
    pub fn rows(&self) -> u16 {
        self.last_rows
    }

    /// Whether the last drawable snapshot carried a Host selection. Empty or
    /// malformed snapshots report `false`. Feed this into
    /// `TerminalInputState::has_selection` so Ctrl+C copies with a selection
    /// and sends `^C` otherwise (existing Slint Shell behaviour).
    pub fn has_selection(&self) -> bool {
        self.last_selection_active
    }

    /// Host cursor cell `(column, row)` of the last drawable snapshot, or
    /// `None` when the snapshot hid the cursor / had no drawable grid. Used
    /// for the inline IME preedit overlay and the candidate-window placement
    /// hint; `clear()` drops it with the cached snapshot.
    pub fn cursor(&self) -> Option<(u16, u16)> {
        let snapshot = self.cached_snapshot.as_deref()?;
        if snapshot.columns == 0 || snapshot.rows == 0 || snapshot.cells.is_empty() {
            return None;
        }
        snapshot.cursor
    }

    /// Link regions visible in the last drawable snapshot (viewport cells →
    /// [`crate::terminal_links::LinkSpan`]): OSC 8 hyperlink metadata first,
    /// then plain-text http(s) URLs in cells without an OSC 8 hyperlink.
    /// Detected once when the cached snapshot produces a new bitmap (see
    /// [`Self::apply_snapshot`]); this returns that cached result instead of
    /// rescanning the grid for every `TerminalSlot::Image`. Empty after
    /// `clear()`, for an empty snapshot, or while no frame has been rendered.
    pub fn links(&self) -> Vec<crate::terminal_links::LinkSpan> {
        self.cached_links.clone()
    }

    /// The shared snapshot that produced the current bitmap. Used by the window
    /// plumbing to re-seed a split leaf from the focused pane's frame when
    /// focus moves to another leaf (same `Arc`, no grid clone).
    pub fn shared_snapshot(&self) -> Option<Arc<WireTerminalSnapshot>> {
        self.cached_snapshot.clone()
    }

    /// Re-render the most recent snapshot at the current renderer metrics
    /// (scale / appearance), even when the Host frame id is unchanged.
    ///
    /// Call this after [`Self::set_scale`] returned `true` (a DPI change is not
    /// necessarily a Host-dirty event), or when the caller otherwise needs to
    /// force a fresh bitmap from the cached snapshot. Returns `true` when a
    /// cached snapshot was re-rendered and the view's terminal slot should be
    /// refreshed from [`Self::image`] / [`Self::background`]; `false` when no
    /// snapshot has been received yet or after [`Self::clear`].
    pub fn repaint(&mut self) -> bool {
        let Some(snapshot) = self.cached_snapshot.take() else {
            return false;
        };
        // Drop the dedup key so `apply_snapshot` renders unconditionally.
        self.last_snapshot = None;
        let repainted = self.apply_snapshot(&snapshot);
        self.cached_snapshot = Some(snapshot);
        repainted
    }

    /// Drop the current bitmap, surface background, grid and selection state
    /// and forget the cached snapshot. Used for `HostEvent::Snapshot(None)`
    /// ("no active terminal", e.g. the last tab closed or the workspace moved
    /// to a New/Quick Connect tab) so a stale image from the previous session
    /// cannot remain on screen.
    ///
    /// The renderer, applied appearance, DPI scale and `metrics_revision` are
    /// kept: they are window/renderer configuration, not terminal content, so
    /// the next real snapshot reuses them without re-loading fonts. Returns
    /// `true` when there was something to clear (image/background/grid/selection
    /// or a cached snapshot); repeated clears return `false`.
    pub fn clear(&mut self) -> bool {
        let had_state = self.last_image.is_some()
            || self.last_background.is_some()
            || self.last_pixel_size != (0, 0)
            || self.last_columns != 0
            || self.last_rows != 0
            || self.last_selection_active
            || self.cached_snapshot.is_some();
        self.cached_snapshot = None;
        self.cached_links.clear();
        self.last_snapshot = None;
        self.last_image = None;
        self.last_background = None;
        self.last_pixel_size = (0, 0);
        self.last_columns = 0;
        self.last_rows = 0;
        self.last_selection_active = false;
        had_state
    }

    /// Applies the session appearance (font size, palette, font selection) if
    /// any of them changed, then renders a new image only when the rendered
    /// content or renderer inputs actually changed. Returns `true` when a
    /// repaint is needed.
    ///
    /// An empty snapshot (`columns == 0`, `rows == 0` or no cells) clears the
    /// image/background, resets [`Self::columns`] / [`Self::rows`] to 0 and
    /// [`Self::has_selection`] to `false`, and returns `true`, so the view
    /// shows its empty state instead of a stale bitmap/grid/selection from a
    /// previous session. A snapshot without `appearance` keeps the last
    /// applied appearance (older Host payloads).
    pub fn update_snapshot(&mut self, snapshot: &WireTerminalSnapshot) -> bool {
        let repainted = self.apply_snapshot(snapshot);
        if repainted {
            // Keep the snapshot that produced the current bitmap so a later
            // `repaint()` (DPI change) can re-render it without a Host tick.
            self.cached_snapshot = Some(Arc::new(snapshot.clone()));
        }
        repainted
    }

    /// Apply a snapshot the caller already owns behind an `Arc`. On a repaint
    /// the painter shares that exact `Arc` as its cached snapshot instead of
    /// deep-cloning the whole cell grid; a deduped snapshot leaves the old
    /// cached snapshot and links untouched (same contract as
    /// [`Self::update_snapshot`]).
    pub fn update_shared_snapshot(&mut self, snapshot: &Arc<WireTerminalSnapshot>) -> bool {
        let repainted = self.apply_snapshot(snapshot);
        if repainted {
            self.cached_snapshot = Some(Arc::clone(snapshot));
        }
        repainted
    }

    /// Apply one snapshot to the renderer / GPUI image; `update_snapshot` and
    /// `repaint` share this path so both honour the same appearance and
    /// dedup rules.
    fn apply_snapshot(&mut self, snapshot: &WireTerminalSnapshot) -> bool {
        let mut appearance_changed = false;
        let mut metrics_changed = false;
        if let Some(appearance) = snapshot.appearance.as_deref() {
            let signature = AppearanceSignature::from_wire(appearance);
            if self.signature.as_ref() != Some(&signature) {
                metrics_changed = signature.changes_metrics_from(self.signature.as_ref());
                let (palette, fonts) = appearance.renderer_inputs();
                // Same order as `remote_shell::apply_wire_appearance`: font
                // size first, then palette + font faces. Rejected font files
                // fall back to the bundled faces (never to a fake terminal).
                self.renderer.set_font_size(appearance.font_size);
                let rejected = self.renderer.apply_appearance(palette, fonts);
                for error in &rejected {
                    eprintln!(
                        "terminal font face rejected ({}): {}; bundled faces kept",
                        error.face_name(),
                        error.reason()
                    );
                }
                self.signature = Some(signature);
                self.last_snapshot = None;
                appearance_changed = true;
            }
        }
        if metrics_changed {
            self.metrics_revision = self.metrics_revision.wrapping_add(1);
        }

        // A payload with no drawable grid is "empty": columns/rows 0 (Host's
        // no-focused-terminal capture) or a malformed payload without cells.
        let empty = snapshot.columns == 0 || snapshot.rows == 0 || snapshot.cells.is_empty();
        let key = SnapshotKey {
            session_key: snapshot.session_key.clone(),
            frame_id: snapshot.frame_id,
            columns: snapshot.columns,
            rows: snapshot.rows,
            cursor: snapshot.cursor,
            selection: snapshot.selection,
            default_background: snapshot.default_background,
            empty,
        };

        // Appearance changes cleared `last_snapshot`; keep the explicit flag so
        // the intent stays obvious if that invalidation is ever refactored.
        if !appearance_changed && self.last_snapshot.as_ref() == Some(&key) {
            return false;
        }
        self.last_snapshot = Some(key);
        // The links belong to the snapshot that produces this bitmap: scan the
        // grid once here, not again for every slot rebuilt from this painter.
        self.cached_links = if empty {
            Vec::new()
        } else {
            crate::terminal_links::detect_links(
                snapshot.columns,
                snapshot.rows,
                &snapshot.cells,
                &snapshot.hyperlinks,
            )
        };

        if empty {
            // No terminal / no cells: drop the stale bitmap and surface colour
            // so the view paints its empty state, never the previous session.
            // The reported grid and selection reset to zero too: a malformed
            // payload (columns/rows > 0 without cells, or a stray selection on
            // an empty grid) must not leak a half-grid into `columns()` /
            // `rows()` / `terminal_input_state`, nor let Ctrl+C take the copy
            // branch through `has_selection()` when there is no terminal.
            self.last_columns = 0;
            self.last_rows = 0;
            self.last_selection_active = false;
            self.last_image = None;
            self.last_background = None;
            self.last_pixel_size = (0, 0);
            return true;
        }
        self.last_columns = snapshot.columns;
        self.last_rows = snapshot.rows;
        self.last_selection_active = snapshot.selection.is_some();

        let columns = usize::from(snapshot.columns);
        let rows = usize::from(snapshot.rows);
        let mut lines: Vec<Cow<'_, [TerminalCell]>> = Vec::with_capacity(rows);
        for row in 0..rows {
            let start = row.saturating_mul(columns);
            if start >= snapshot.cells.len() {
                // Missing trailing rows are not invented: the Slint Shell's
                // `render_wire_snapshot` stops here too.
                break;
            }
            let end = start.saturating_add(columns).min(snapshot.cells.len());
            let mut cells: Vec<TerminalCell> = snapshot.cells[start..end]
                .iter()
                .map(|cell| wire_cell_to_terminal(cell, &snapshot.hyperlinks))
                .collect();
            // A partially delivered row is blank-padded to the full grid width
            // like the Slint Shell (`while cells.len() < cols`). The Host always
            // emits complete rows; this only keeps an older/truncated payload
            // from shifting the rows that follow it.
            while cells.len() < columns {
                cells.push(TerminalCell::default());
            }
            lines.push(Cow::Owned(cells));
        }

        let selection = snapshot.selection.map(|selection| SelectionRange {
            start: yshell_terminal::GridPoint {
                column: selection.start.0,
                row: selection.start.1,
            },
            end: yshell_terminal::GridPoint {
                column: selection.end.0,
                row: selection.end.1,
            },
        });
        let default_background = snapshot
            .default_background
            .map(|[red, green, blue]| TerminalColor { red, green, blue });
        let render_snapshot = TerminalSnapshot {
            lines,
            cursor: snapshot.cursor,
            selection,
            default_background,
        };
        let frame = self.renderer.render(&render_snapshot);

        if frame.width == 0 || frame.height == 0 || frame.rgba.len() < 4 {
            self.last_image = None;
            self.last_background = None;
            self.last_pixel_size = (0, 0);
            return true;
        }
        // yshell-terminal emits opaque RGBA8 (alpha is always 255); GPUI's
        // RenderImage is BGRA8 (see gpui `assets.rs` / D3D11 atlas), so swap the
        // red and blue channels. No premultiplication is needed for alpha 255.
        let mut pixels = frame.rgba;
        for pixel in pixels.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        let buffer = match ImageBuffer::<Rgba<u8>, _>::from_raw(frame.width, frame.height, pixels) {
            Some(buffer) => buffer,
            None => {
                self.last_image = None;
                self.last_background = None;
                self.last_pixel_size = (0, 0);
                return true;
            }
        };
        let image = RenderImage::new([Frame::new(buffer)]);
        self.last_pixel_size = (frame.width, frame.height);
        self.last_image = Some(Arc::new(image));
        self.last_background = Some(gpui::Rgba {
            r: frame.surface_background.red as f32 / 255.0,
            g: frame.surface_background.green as f32 / 255.0,
            b: frame.surface_background.blue as f32 / 255.0,
            a: 1.0,
        });
        true
    }
}

fn wire_cell_to_terminal(cell: &WireTerminalCell, hyperlinks: &[String]) -> TerminalCell {
    TerminalCell {
        grapheme: cell.grapheme.clone(),
        foreground: cell.fg,
        background: cell.bg,
        bold: cell.bold,
        dim: cell.dim,
        italic: cell.italic,
        underline: cell.underline,
        reverse: cell.reverse,
        hidden: cell.hidden,
        strikethrough: cell.strikethrough,
        wide_continuation: cell.wide_continuation,
        hyperlink: cell
            .hyperlink_id
            .and_then(|id| hyperlinks.get(id as usize))
            .map(|uri| std::sync::Arc::<str>::from(uri.as_str())),
    }
}

/// Convert a Host projection grid dimension (`i32`) into the view's `u16`.
/// 0 means "no focused terminal" and stays 0; negative values clamp to 0 and
/// oversized values saturate instead of wrapping.
fn projection_dimension(value: i32) -> u16 {
    u16::try_from(value.max(0)).unwrap_or(u16::MAX)
}

/// Builds the `ShellState` snapshot from a decoded projection. This is the
/// only projection→view mapping; all text is the Host's text, and the tabs
/// come from `tabs` + `active_tab_id`.
pub fn state_from_projection(
    projection: &ShellProjection,
    previous: &crate::view::ShellState,
) -> crate::view::ShellState {
    use crate::view::{
        ConnectionState, DockPanel, DockSlot, DockState, StatusInfo, TabItem, TabMode,
    };

    let tabs: Vec<TabItem> = projection
        .tabs
        .iter()
        .map(|tab| {
            let mut item = TabItem::new(
                tab.id.clone(),
                if tab.title.is_empty() {
                    tab.id.clone()
                } else {
                    tab.title.clone()
                },
                TabMode::from_wire(&tab.mode_text),
            );
            item.ai_origin = tab.ai_origin;
            item.connected = tab.connected;
            item.sync_role_text = tab.sync_role_text.clone();
            item.icon_name = tab.icon_name.clone();
            item.connection_badge = tab.connection_badge.clone();
            item.local_shell_fallback = tab.local_shell_fallback;
            item
        })
        .collect();
    let active = projection
        .active_tab()
        .map(|tab| tab.id.clone())
        .or_else(|| tabs.first().map(|tab| tab.id.clone()));

    let visible = |id: &str| projection.panels().get(id).unwrap_or(false);
    let mut docks = DockState::default();
    for panel in DockPanel::ALL {
        if let Some(flag) = match panel {
            DockPanel::Sessions => Some(visible("sessions")),
            DockPanel::Sftp => Some(visible("sftp")),
            DockPanel::Transfers => Some(visible("transfers")),
            DockPanel::Tunnels => Some(visible("tunnels")),
            DockPanel::QuickCommands => Some(visible("commands")),
            DockPanel::Plugins => Some(visible("plugins")),
        } {
            // The Host sends per-panel visibility; mirror it rather than the
            // prototype defaults so the view cannot disagree with Host state.
            docks.set(panel, flag);
        }
    }

    // Start from an empty state and carry over only the fields the Host
    // projection does not own (the old code cloned the whole `ShellState` and
    // then overwrote nearly every field). Local-only fields keep their previous
    // value; they are never fabricated.
    let mut state = crate::view::ShellState::default();
    // Local dock/focus toggles: not in the read-only wire slice.
    state.sidebar_visible = previous.sidebar_visible;
    state.right_dock_visible = previous.right_dock_visible;
    state.focus_mode = previous.focus_mode;
    // Local dock sizes survive until the Host reports a positive width/height.
    state.left_dock_width = previous.left_dock_width;
    state.right_dock_width = previous.right_dock_width;
    state.bottom_dock_height = previous.bottom_dock_height;
    // Quick Connect's view-local echo/typing state: the previous form fields
    // (stale-echo comparison), pending text guards, keyboard focus and caret
    // are carried into `merge_host_fields`; everything else is Host-owned.
    state.quick_connect.fields = previous.quick_connect.fields.clone();
    state.quick_connect.pending_fields = previous.quick_connect.pending_fields.clone();
    state.quick_connect.focus = previous.quick_connect.focus.clone();
    state.quick_connect.caret = previous.quick_connect.caret;
    state.window_title = projection.window_title().to_owned();
    state.keymap =
        crate::view::shortcuts::ResolvedKeymap::from_overrides(&projection.keymap_overrides);
    state.set_tabs(tabs, active);
    state.docks = docks;
    // D40 six-slot layout: `layout.stripe_buttons[]` reports each dockable
    // panel's Host-assigned anchor slot and whether it is the active panel of
    // that slot (`panel_slots` / `active_slots`). Map them into `panel_slots`
    // so `DockLayout` and the tool stripes follow the Host layout instead of
    // the fixed default slots; a `panel_action` move then visibly lands the
    // panel in its new dock on the next projection. Unknown panel ids or slot
    // spellings are skipped (nothing fabricated); an empty projection leaves
    // `panel_slots` empty and keeps the fixed-slot fallback.
    state.panel_slots = projection
        .layout
        .stripe_buttons
        .iter()
        .filter_map(|button| {
            let panel = DockPanel::from_wire_id(&button.panel_id)?;
            let slot = DockSlot::from_host_name(&button.slot)?;
            Some(crate::view::PanelSlot {
                panel,
                slot,
                active: button.active,
            })
        })
        .collect();
    // Task-53: the positional drag/indicator fields of the Host layout
    // (`layout.drag_indicator`, `layout.layout_drag_scale_permille`) are no
    // longer mapped into the view. PANEs are not draggable; the only drag is
    // the tool-stripe visibility button, whose button-sized targets are
    // computed from the rendered stripe geometry (`view/panel_drag.rs`).
    // Host-driven close-tab(s) confirmation. Visible/single/name/count/
    // active_count/details/note all come verbatim from the projection; the
    // view composes the Slint title/message from these fields. The "Don't ask
    // again" checkbox is view-local: a newly shown confirm starts unchecked
    // (Slint's freshly shown CompactConfirmWindow reads a main-window flag that
    // is never set), and its value survives projection refreshes only while the
    // same confirm remains visible.
    let previous_confirm = &previous.close_tabs_confirm;
    let confirm_visible = projection.close_tabs_confirm_visible;
    state.close_tabs_confirm = crate::view::CloseTabsConfirmState {
        visible: confirm_visible,
        single: projection.close_tabs_confirm_single,
        name_text: projection.close_tabs_confirm_name_text.clone(),
        count: projection.close_tabs_confirm_count,
        active_count: projection.close_tabs_confirm_active_count,
        details: projection.close_tabs_confirm_details.clone(),
        note_text: projection.close_tabs_confirm_note_text.clone(),
        dont_ask_again: confirm_visible
            && previous_confirm.visible
            && previous_confirm.dont_ask_again,
    };
    // The Host sends the saved-session tree as a flat array in display order
    // (collapsed folders emit no children). Pass kind/depth/label/detail/id/
    // expanded/selected/icon_name straight through in order; never build or
    // reorder a tree here, and never derive rows from `tabs`.
    state.session_tree = projection
        .session_tree_rows
        .iter()
        .map(|row| crate::view::SessionTreeRow {
            kind: row.kind.clone(),
            depth: row.depth,
            label: row.label.clone(),
            detail: row.detail.clone(),
            id: row.id.clone(),
            expanded: row.expanded,
            selected: row.selected,
            icon_name: row.icon_name.clone(),
            session_type: row.session_type.clone(),
        })
        .collect();
    // Tunnels dock: Host tunnel_rows + summary kind, passed through verbatim.
    // Empty rows mean the Host reported none; the summary kind decides between
    // "no configured tunnels" and "no active session" exactly like Slint.
    let tunnels = projection.tunnels();
    state.tunnels = crate::view::TunnelsState {
        summary_kind_text: tunnels.summary_kind_text,
        summary_rows_text: tunnels.summary_rows_text,
        rows: tunnels
            .rows
            .into_iter()
            .map(|row| crate::view::TunnelRow {
                id: row.id,
                name_text: row.name_text,
                kind_id: row.kind_id,
                kind_text: row.kind_text,
                summary_text: row.summary_text,
                status_id: row.status_id,
                status_text: row.status_text,
                detail_text: row.detail_text,
                can_start: row.can_start,
                can_stop: row.can_stop,
            })
            .collect(),
    };
    // App theme mode + resolved light/dark accents. The OS dark flag is added by
    // the view at render/observer time; terminal cell colours stay untouched.
    let app_theme = projection.app_theme();
    state.app_theme = crate::view::AppThemeState {
        mode_index: app_theme.mode_index,
        accent_light: app_theme.active_accent_light,
        accent_dark: app_theme.active_accent_dark,
    };
    // Host enablement / status flags for the main-shell menus, context menus
    // and status-bar chips. These are real Host projection fields; the view
    // never fabricates enabled/checked states.
    state.flags = crate::view::ShellFlags {
        has_active_session: projection.has_active_session,
        active_session_connected: projection.active_session_connected,
        has_saved_selection: projection.has_saved_selection,
        terminal_has_selection: projection.terminal_has_selection
            || projection.terminal_selection_active,
        terminal_has_scrollback: projection.terminal_has_scrollback,
        terminal_has_screen_content: projection.terminal_has_screen_content,
        active_tab_can_switch_to_sftp: projection.active_tab_can_switch_to_sftp,
        close_window_confirm_visible: projection.close_window_confirm_visible,
        close_window_confirm_active_count: projection.close_window_confirm_active_count,
        session_search_text: projection.session_search_text.clone(),
        saved_session_selection_id_text: projection.saved_session_selection_id_text.clone(),
        tab_menu_close_others_enabled: projection.tab_menu_close_others_enabled,
        tab_menu_close_left_enabled: projection.tab_menu_close_left_enabled,
        tab_menu_close_right_enabled: projection.tab_menu_close_right_enabled,
        tab_menu_close_all_enabled: projection.tab_menu_close_all_enabled,
        tab_menu_close_disconnected_enabled: projection.tab_menu_close_disconnected_enabled,
        tab_menu_reconnect_enabled: projection.tab_menu_reconnect_enabled,
        tab_menu_disconnect_enabled: projection.tab_menu_disconnect_enabled,
        tab_menu_move_to_new_window_enabled: projection.tab_menu_move_to_new_window_enabled,
        tab_menu_move_to_main_window_enabled: projection.tab_menu_move_to_main_window_enabled,
        tab_menu_mode_text: projection.tab_menu_mode_text.clone(),
        tab_menu_switch_mode_enabled: projection.tab_menu_switch_mode_enabled,
        tab_menu_split_enabled: projection.tab_menu_split_enabled,
        tab_menu_close_pane_enabled: projection.tab_menu_close_pane_enabled,
        tab_menu_receive_key_input_enabled: projection.tab_menu_receive_key_input_enabled,
        tab_menu_receives_key_input_checked: projection.tab_menu_receives_key_input_checked,
        tab_menu_receive_key_input_reason_text: projection
            .tab_menu_receive_key_input_reason_text
            .clone(),
        input_sync_active: projection.input_sync_active,
        input_sync_mode_text: projection.input_sync_mode_text.clone(),
        input_sync_target_count: projection.input_sync_target_count,
        logging_active: projection.logging_active,
        logging_file_name_text: projection.logging_file_name_text.clone(),
        terminal_logging_start_enabled: projection.terminal_logging_start_enabled,
        terminal_logging_stop_enabled: projection.terminal_logging_stop_enabled,
        quit_confirm_details: projection.quit_confirm_details.clone(),
        quit_confirm_note_text: projection.quit_confirm_note_text.clone(),
        app_version_text: projection.app_version_text.clone(),
    };
    // Connection toolbar (main window, below the menu bar at the top of the
    // central workspace). Every enablement flag and the selected encoding id
    // mirror the Host projection; nothing is derived locally.
    state.connection_toolbar = crate::view::ConnectionToolbarState {
        disconnect_enabled: projection.connection_toolbar_disconnect_enabled,
        reconnect_enabled: projection.connection_toolbar_reconnect_enabled,
        save_session_enabled: projection.connection_toolbar_save_session_enabled,
        encoding_enabled: projection.connection_toolbar_encoding_enabled,
        encoding_id: if projection.connection_toolbar_encoding_id.is_empty() {
            "utf-8".to_owned()
        } else {
            projection.connection_toolbar_encoding_id.clone()
        },
    };
    // Serial advanced strip: Host-projected only for the focused tab's
    // connected serial terminal; a local fallback / other protocol / SFTP
    // projects visible=false and empty defaults. No field is derived locally.
    state.serial_advanced = crate::view::SerialAdvancedState {
        visible: projection.serial_advanced_visible,
        dtr: projection.serial_dtr,
        rts: projection.serial_rts,
        hex_display: projection.serial_hex_display,
        hex_text: projection.serial_hex_text.clone(),
        hex_send_newline_id: if projection.serial_hex_send_newline_id.is_empty() {
            "cr".to_owned()
        } else {
            projection.serial_hex_send_newline_id.clone()
        },
        error_text: projection.serial_advanced_error_text.clone(),
    };
    // N9 Sync Input (group model): active/mode/targets/source/notice, the
    // terminal_sync_* menu enablement flags and the per-leaf membership rows
    // are copied verbatim from the real Host projection. Nothing is derived or
    // optimistically patched here; the next projection is authoritative.
    state.sync_input = crate::view::SyncInputView::from_projection(projection);
    state.auth = crate::view::AuthView::from_projection(projection);
    state.settings = crate::view::SettingsView::from_projection(projection);
    state.editor = crate::view::SessionEditorView::from_projection(projection);
    state.folder_editor = crate::view::FolderEditorView::from_projection(projection);
    // Phase 13: Known Hosts manager modal + its Add / Import / Export
    // sub-dialogs (`host_keys_*` / `hosts_add_*` / `hosts_import_*` /
    // `hosts_export_*`). Rows are copied verbatim even while hidden; the view
    // gates every render/key/input path on `known_hosts.visible`.
    state.known_hosts = crate::view::KnownHostsView::from_projection(projection);
    // Phase 14: Proxies manager (`proxies_*`, NET-1) with its Host-projected
    // editor and remove confirmation / blocked warning. Rows and drafts are
    // copied verbatim even while hidden; the view gates every render/key/input
    // path on `proxies.visible`.
    state.proxies = crate::view::ProxiesView::from_projection(projection);
    // Phase 14: Terminal Styles manager (`theme_manager_*`) and its
    // Host-projected editor draft (`theme_editor_*`). Rows / preview / editor
    // draft are copied verbatim even while hidden; every render/key/input path
    // gates on `theme_manager.visible`.
    state.theme_manager = crate::view::ThemeManagerView::from_projection(projection);
    // Phase 15: Private Keys manager (`private_keys_*`) + Generate / Import /
    // Export / Deploy sub-dialogs (`keys_generate_*` / `keys_import_*` /
    // `keys_export_*` / `keys_deploy_*`). All 48 flat fields and the rows are
    // copied verbatim even while hidden; every render/key/input path gates on
    // `private_keys.private_keys_modal_visible`.
    state.private_keys = crate::view::PrivateKeysView::from_projection(projection);
    state.find = crate::view::FindView::from_projection(projection);
    state.logging = crate::view::LoggingView::from_projection(projection);
    // D40 SFTP dock + Transfers dock + their Host-projected sub-dialogs. Every
    // field is copied from the real projection (`sftp_*` / `local_*` /
    // `transfer_*` / `sftp_conflict_*` / `sftp_properties_*` / `sftp_chmod_*`).
    state.sftp = crate::view::SftpView::from_projection(projection);
    state.transfers = crate::view::TransfersView::from_projection(projection);
    // Quick Commands: Host-persisted rows + Host dialog state, preserving the
    // echo-guarded local drafts only while the same editor dialog stays open.
    state.quick_commands =
        crate::view::QuickCommandsView::from_projection(projection, &previous.quick_commands);
    // Sessions Manager: saved-session count and per-saved-session live status
    // rows, copied verbatim from the Host projection (`saved_session_*`).
    state.sessions_manager = crate::view::SessionsManagerView::from_projection(projection);
    // Split workspace: the Host's `workspace_split` projection (active flag,
    // focused pane, laid-out leaves with their own tab rows, splitters). When
    // the Host reports no active multi-leaf split the state stays empty and the
    // single-pane workspace renders exactly as before.
    state.split = crate::view::SplitWorkspaceState::from_projection(projection);
    // MCP control: the Host owns these fields. `mcp_controlling` drives the
    // foreground terminal aura/exit ribbon, `mcp_controlling_tab_id` marks the
    // controlled tab even in the background, and `mcp_consent_visible` drives
    // the modal consent dialog (no local optimistic clearing).
    state.mcp_controlling = projection.mcp_controlling;
    state.mcp_controlling_tab_id = projection.mcp_controlling_tab_id.clone();
    state.mcp_consent_visible = projection.mcp_consent_visible;
    state.mcp_controlling_agent_name = projection.mcp_controlling_agent_name.clone();
    state.mcp_controlling_agent_icon = projection.mcp_controlling_agent_icon.clone();
    state.mcp_consent_agent_name = projection.mcp_consent_agent_name.clone();
    state.mcp_consent_agent_icon = projection.mcp_consent_agent_icon.clone();
    state.mcp_consent_target_title = projection.mcp_consent_target_title.clone();
    state.mcp_consent_target_detail = projection.mcp_consent_target_detail.clone();
    state.mcp_consent_kind = projection.mcp_consent_kind.clone();
    state.mcp_control_grant_minutes = projection.mcp_control_grant_minutes;
    state.mcp_consent_timeout_secs = projection.mcp_consent_timeout_secs;
    state.mcp_consent_timeout_allow = projection.mcp_consent_timeout_allow;
    state.plugin_ui = projection.plugin_ui.clone();
    state.status = StatusInfo {
        connection: ConnectionState::from_wire(&projection.status_connection_state_text),
        connection_text: projection.status_connection_state_text.clone(),
        connection_target: projection.status_connection_target_text.clone(),
        status_text: projection.status_text.clone(),
        status_kind: projection.status_kind.clone(),
        status_param_1: projection.status_param_1.clone(),
        status_param_2: projection.status_param_2.clone(),
        terminal_selection_characters: projection.terminal_selection_characters.max(0),
        terminal_selection_lines: projection.terminal_selection_lines.max(0),
        // Host-authoritative terminal data-flow flags for the projected
        // window's active terminal (500 ms activity hold + tick decay on the
        // Host side). Absent on older Host payloads -> both idle.
        terminal_input_activity: projection.terminal_input_activity,
        terminal_output_activity: projection.terminal_output_activity,
        // The Host's runtime grid for the focused terminal (the same values
        // Slint binds to `terminal_viewport_columns/rows` and the status bar).
        // 0 when there is no focused terminal: never substitute the previous
        // value or the 80x24 placeholder, the view hides 0 dimensions.
        cols: projection_dimension(projection.terminal_viewport_columns),
        rows: projection_dimension(projection.terminal_viewport_rows),
        encoding: previous.status.encoding.clone(),
        backend: previous.status.backend.clone(),
    };
    // Terminal interaction settings + scroll geometry, straight from the Host
    // projection (never invented): middle/right click policy for the pointer
    // handler and the scrollbar position (`terminal_scroll_offset` from the
    // live bottom + total addressable lines; viewport rows live in
    // `state.status.rows`). `terminal_scrollback_lines <= rows` means there is
    // no scrollback, so no scrollbar is shown.
    state.terminal_middle_click_index = projection.settings_terminal_middle_click_index;
    state.terminal_right_click_index = projection.settings_terminal_right_click_index;
    state.terminal_scroll_offset = projection.terminal_scroll_offset;
    state.terminal_scrollback_lines = projection.terminal_scrollback_lines;
    let layout = &projection.layout;
    if layout.left_width_px > 0 {
        state.left_dock_width = layout.left_width_px as f32;
    }
    if layout.right_width_px > 0 {
        state.right_dock_width = layout.right_width_px as f32;
    }
    if layout.bottom_height_px > 0 {
        state.bottom_dock_height = layout.bottom_height_px as f32;
    }
    // Paired-split ratios + effective side widths are Host-owned; clamp ratios
    // to the Host range (missing fields already default in the wire type).
    state.left_split_ratio =
        crate::view::dock_resize::clamp_split_ratio(layout.left_split_ratio, 0.5);
    state.right_split_ratio =
        crate::view::dock_resize::clamp_split_ratio(layout.right_split_ratio, 0.5);
    state.bottom_split_ratio =
        crate::view::dock_resize::clamp_split_ratio(layout.bottom_split_ratio, 0.62);
    state.left_effective_width = layout.left_effective_width_px.max(0) as f32;
    state.right_effective_width = layout.right_effective_width_px.max(0) as f32;
    let qc = projection.quick_connect();
    let visible_changed = previous.quick_connect.visible != qc.visible;
    let active_changed = previous.active_tab != state.active_tab;
    state.quick_connect.visible = qc.visible;
    // Quick Connect input: the Host remains authoritative, but each typed
    // prefix may produce a projection echo that arrives after a later keystroke.
    // While a local edit is pending, only the matching Host echo confirms it;
    // older prefix echoes must not roll the field back (that dropped characters
    // on fast typing). With no pending edit, or when the overlay/tab changed,
    // the Host value wins — including clear/shorter/replacement values.
    let host_input = qc.input_text.clone();
    let pending = previous.quick_connect.pending_input.as_deref();
    let host_authoritative = !qc.visible || visible_changed || active_changed || pending.is_none();
    if host_authoritative {
        state.quick_connect.input = host_input;
        state.quick_connect.pending_input = None;
    } else if pending == Some(host_input.as_str()) {
        // The Host confirmed the latest local edit.
        state.quick_connect.input = host_input;
        state.quick_connect.pending_input = None;
    } else {
        // Stale echo for an earlier prefix: keep the optimistic local text.
        state.quick_connect.input = previous.quick_connect.input.clone();
        state.quick_connect.pending_input = previous.quick_connect.pending_input.clone();
    }
    state.quick_connect.error = if qc.error_text.is_empty() {
        None
    } else {
        Some(qc.error_text.clone())
    };
    state.quick_connect.history_enabled = qc.history_enabled;
    state.quick_connect.rows = qc
        .rows
        .iter()
        .map(|row| crate::view::QuickConnectRow {
            kind: row.kind.clone(),
            title: row.title.clone(),
            target: row.target.clone(),
            last_used: row.last_used_text.clone(),
        })
        .collect();
    // Quick Connect protocol tabs + dynamic form fields. Protocol switches and
    // choice edits are Host-owned (never optimistic). Only a currently pending
    // text-field echo may preserve the local text across a stale projection.
    let protocol = if projection.quick_connect_protocol.is_empty() {
        "ssh".to_owned()
    } else {
        projection.quick_connect_protocol.clone()
    };
    let normalized_protocol = match protocol.as_str() {
        "telnet" | "serial" | "ssh" => protocol.as_str(),
        _ => "ssh",
    };
    let protocol_changed = previous.quick_connect.protocol_id() != normalized_protocol;
    let host_fields: Vec<crate::view::QuickConnectField> = projection
        .quick_connect_fields
        .iter()
        .map(|field| crate::view::QuickConnectField {
            id: field.id.clone(),
            label: field.label.clone(),
            value: field.value.clone(),
            kind: field.kind.clone(),
            placeholder: field.placeholder.clone(),
            options: field
                .options
                .iter()
                .map(|option| crate::view::QuickConnectOption {
                    id: option.id.clone(),
                    label: option.label.clone(),
                })
                .collect(),
        })
        .collect();
    let force_host_fields = !qc.visible
        || visible_changed
        || active_changed
        || protocol_changed
        || !qc.error_text.is_empty()
        || !previous.quick_connect.has_pending_fields();
    state
        .quick_connect
        .merge_host_fields(protocol, host_fields, force_host_fields);
    state
}

/// Build the per-key [`crate::terminal_input::TerminalInputState`] from the
/// latest Host projection and the painter's latest snapshot.
///
/// The key handler must not build `TerminalInputState::default()` on every
/// key press: that loses `has_selection` (so Ctrl+C can never copy),
/// `viewport_rows` and focus state. Keep the result in shared state, or rebuild
/// it at key time from the latest projection + painter, and pass it to
/// `map_key`.
///
/// * `focused`: `true` only while the terminal itself owns keyboard focus. A
///   focused Quick Connect text field / dialog is not terminal input.
/// * `has_selection`: the Host projection's `terminal_selection_active` /
///   `terminal_has_selection` (the selection overlay / Edit > Copy flags, the
///   same source as Slint's terminal selection state), OR the selection
///   carried by the latest snapshot (the snapshot is fetched after the
///   projection in the same refresh, so it is at least as fresh).
/// * `viewport_rows`: the latest snapshot's rows, used by the local
///   Shift+PageUp/PageDown chords when enabled.
/// * `find_visible`: `false` — the GPUI shell has no inline find bar by design
///   (D-design: Find is an Xshell-style modeless **native tool window**, Stage
///   D `ToolWindowKind::Find`, opened by Ctrl+F / Edit → Find… / the terminal
///   context menu). That window owns its own key handler: F3 / Shift+F3 /
///   Enter / Esc are routed to the Find window while it is focused, so in the
///   main terminal F3 and Esc remain ordinary keys for the PTY (Esc in vim etc.
///   is never swallowed). This flag therefore stays `false` in the terminal;
///   it is not a missing feature.
/// * `scrollback_shortcuts`: `false` — matches the existing remote
///   `remote_shell.rs` router, which forwards Shift+PageUp/PageDown/Home/End
///   to the PTY as modified keys. The local `bootstrap.rs` router's scrollback
///   chords are opt-in; enabling them for the GPUI Shell is an open product
///   question rather than something assumed here.
#[must_use]
pub fn terminal_input_state(
    projection: &ShellProjection,
    painter: &TerminalPainter,
    focused: bool,
) -> crate::terminal_input::TerminalInputState {
    crate::terminal_input::TerminalInputState {
        focused,
        has_selection: projection.terminal_selection_active
            || projection.terminal_has_selection
            || painter.has_selection(),
        find_visible: false,
        application_cursor: false,
        viewport_rows: painter.rows(),
        scrollback_shortcuts: false,
        // Copy/paste are Terminal-scope keymap bindings now (Xshell 8
        // defaults Ctrl+Insert / Shift+Insert); the raw key handler must not
        // duplicate the old Ctrl+C / Ctrl+V behavior behind the router.
        clipboard_shortcuts: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::DockPanel;
    use std::path::PathBuf;
    use yshell_gpui_host::WirePrimaryFont;
    use yshell_terminal::{CellColor, FontSelection, TerminalPalette};

    fn appearance(font_size: f32) -> WireTerminalAppearance {
        WireTerminalAppearance {
            font_size,
            palette: WireTerminalPalette::from_palette(TerminalPalette::DEFAULT),
            font: WireFontSelection::from_font_selection(&FontSelection::default()),
        }
    }

    fn cell(grapheme: &str) -> WireTerminalCell {
        WireTerminalCell {
            grapheme: grapheme.to_owned(),
            fg: CellColor::Default,
            bg: CellColor::Default,
            bold: false,
            dim: false,
            italic: false,
            underline: false,
            reverse: false,
            hidden: false,
            strikethrough: false,
            wide_continuation: false,
            hyperlink_id: None,
        }
    }

    fn snapshot(
        session_key: &str,
        frame_id: u64,
        columns: u16,
        rows: u16,
        cells: Vec<WireTerminalCell>,
    ) -> WireTerminalSnapshot {
        WireTerminalSnapshot {
            session_key: session_key.to_owned(),
            frame_id,
            columns,
            rows,
            cursor: None,
            cells,
            selection: None,
            appearance: None,
            default_background: None,
            hyperlinks: Vec::new(),
        }
    }

    fn bgra(r: u8, g: u8, b: u8) -> [u8; 4] {
        [b, g, r, 255]
    }

    fn rgba(r: u8, g: u8, b: u8) -> gpui::Rgba {
        gpui::Rgba {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a: 1.0,
        }
    }

    // --- terminal size -----------------------------------------------------

    #[test]
    fn terminal_size_floors_like_the_host_and_scales_logical_pixels_first() {
        // floor: only fully visible cells are reported (fractional remainder is
        // a blank margin, exactly like bootstrap::terminal_size_from_viewport).
        assert_eq!(
            terminal_size_from_viewport(800.0, 600.0, (10, 20), 1.0),
            (80, 30)
        );
        assert_eq!(
            terminal_size_from_viewport(809.9, 619.9, (10, 20), 1.0),
            (80, 30)
        );
        // Logical viewport -> physical pixels before dividing by physical cells.
        assert_eq!(
            terminal_size_from_viewport(800.0, 600.0, (10, 20), 1.5),
            (120, 45)
        );
        assert_eq!(
            terminal_size_from_viewport(800.0, 600.0, (10, 20), 1.25),
            (100, 37) // 1000x750 physical / 10x20 cells = 100 x 37.5 -> 37
        );
        assert_eq!(
            terminal_size_from_viewport(800.0, 600.0, (9, 18), 1.25),
            (111, 41) // 1000/9 = 111.1, 750/18 = 41.6
        );
    }

    #[test]
    fn terminal_size_clamps_minimums_and_sanitizes_bad_metrics() {
        // min 20x4
        assert_eq!(
            terminal_size_from_viewport(100.0, 50.0, (10, 20), 1.0),
            (20, 4)
        );
        assert_eq!(
            terminal_size_from_viewport(0.0, 0.0, (10, 20), 1.0),
            (20, 4)
        );
        assert_eq!(
            terminal_size_from_viewport(-50.0, -20.0, (10, 20), 1.0),
            (20, 4)
        );
        // NaN dimensions count as 0 (f32::max ignores NaN); an infinite
        // dimension saturates at u16::MAX just like the bootstrap `as u16`.
        assert_eq!(
            terminal_size_from_viewport(f32::NAN, 0.0, (10, 20), 1.0),
            (20, 4)
        );
        assert_eq!(
            terminal_size_from_viewport(f32::INFINITY, 0.0, (10, 20), 1.0),
            (u16::MAX, 4)
        );
        // Invalid scale factors fall back to 1.0 (bootstrap::sanitize_scale_factor).
        assert_eq!(
            terminal_size_from_viewport(800.0, 600.0, (10, 20), 0.0),
            (80, 30)
        );
        assert_eq!(
            terminal_size_from_viewport(800.0, 600.0, (10, 20), f32::NAN),
            (80, 30)
        );
        assert_eq!(
            terminal_size_from_viewport(800.0, 600.0, (10, 20), -2.0),
            (80, 30)
        );
        // Zero cell metrics count as 1x1 instead of dividing by zero.
        assert_eq!(terminal_size_from_viewport(40.0, 8.0, (0, 0), 1.0), (40, 8));
    }

    // --- frame / appearance / background / channel order --------------------

    #[test]
    fn renders_rgba_as_bgra_render_image_with_surface_background() {
        let mut painter = TerminalPainter::new();
        let mut snap = snapshot(
            "s1",
            1,
            2,
            2,
            vec![cell(" "), cell(" "), cell(" "), cell(" ")],
        );
        // OSC 11-style runtime default background override.
        snap.default_background = Some([0x12, 0x34, 0x56]);
        assert!(painter.update_snapshot(&snap));

        let cell_size = painter.cell_size();
        let image = painter.image().expect("frame image");
        assert_eq!(image.size(0).width.0, 2 * cell_size.0 as i32);
        assert_eq!(image.size(0).height.0, 2 * cell_size.1 as i32);
        let bytes = image.as_bytes(0).expect("frame bytes");
        // Renderer emits RGBA (0x12, 0x34, 0x56, 0xff); GPUI wants BGRA.
        assert_eq!(&bytes[0..4], &bgra(0x12, 0x34, 0x56));
        let last = bytes.len() - 4;
        assert_eq!(&bytes[last..], &bgra(0x12, 0x34, 0x56));
        assert_eq!(painter.background(), Some(rgba(0x12, 0x34, 0x56)));
        assert_eq!(painter.columns(), 2);
        assert_eq!(painter.rows(), 2);
        assert_eq!(
            painter.logical_size(),
            Some((
                image.size(0).width.0 as f32 / painter.scale(),
                image.size(0).height.0 as f32 / painter.scale(),
            ))
        );
        // Unchanged snapshot -> no repaint.
        assert!(!painter.update_snapshot(&snap));
        assert_eq!(painter.image().unwrap().id, image.id);
    }

    /// Bottom-dock shrink on the render side: after the Host resizes 30 -> 20
    /// rows the snapshot carries 20 rows (same top content, blank rows below)
    /// and the painter must produce a 20-row bitmap instead of keeping the
    /// stale 30-row frame. Growing back repaints at 30 rows.
    #[test]
    fn snapshot_rows_shrink_repaints_bitmap_at_the_new_grid_height() {
        let mut painter = TerminalPainter::new();
        let columns = 4u16;
        let rows = 30u16;
        let mut cells = Vec::with_capacity(usize::from(columns) * usize::from(rows));
        for row in 0..rows {
            cells.push(cell(&(row % 10).to_string()));
            cells.extend((1..columns).map(|_| cell(" ")));
        }
        let tall = snapshot("s1", 1, columns, rows, cells.clone());
        assert!(painter.update_snapshot(&tall));
        let (cell_width, cell_height) = painter.cell_size();
        assert_eq!(painter.rows(), 30);
        assert_eq!(
            painter.image().expect("tall image").size(0).height.0,
            30 * cell_height as i32
        );

        // Host resized the grid to 20 rows: first ten lines kept, rest blank.
        let mut shrunk_cells = cells[..usize::from(columns) * 10].to_vec();
        shrunk_cells.extend((0..usize::from(columns) * 10).map(|_| cell(" ")));
        let shrunk = snapshot("s1", 2, columns, 20, shrunk_cells);
        assert!(painter.update_snapshot(&shrunk));
        assert_eq!(painter.columns(), columns);
        assert_eq!(painter.rows(), 20);
        let image = painter.image().expect("shrunk image");
        assert_eq!(
            image.size(0).width.0,
            i32::from(columns) * cell_width as i32
        );
        assert_eq!(image.size(0).height.0, 20 * cell_height as i32);
        assert_eq!(
            painter.logical_size(),
            Some((
                (i32::from(columns) * cell_width as i32) as f32 / painter.scale(),
                (20 * cell_height as i32) as f32 / painter.scale(),
            ))
        );
        // An unchanged snapshot is still deduplicated; growing back repaints.
        assert!(!painter.update_snapshot(&shrunk));
        let grown = snapshot("s1", 3, columns, rows, cells);
        assert!(painter.update_snapshot(&grown));
        assert_eq!(painter.rows(), 30);
        assert_eq!(
            painter.image().expect("grown image").size(0).height.0,
            30 * cell_height as i32
        );
    }

    #[test]
    fn palette_only_appearance_change_repaints_same_frame_and_keeps_metrics() {
        let mut painter = TerminalPainter::new();
        let mut snap = snapshot("s1", 7, 1, 1, vec![cell(" ")]);
        snap.appearance = Some(Box::new(appearance(16.0)));
        assert!(painter.update_snapshot(&snap));
        let first = painter.image().unwrap();
        assert_eq!(painter.background(), Some(rgba(0x05, 0x07, 0x0b)));
        let revision = painter.metrics_revision();

        // Same font size, same frame id, same cells: only the palette changed.
        let mut repainted = appearance(16.0);
        repainted.palette = WireTerminalPalette::from_palette(
            TerminalPalette::DEFAULT.with_background(TerminalColor::rgb(0x11, 0x22, 0x33)),
        );
        snap.appearance = Some(Box::new(repainted));
        assert!(
            painter.update_snapshot(&snap),
            "palette change must repaint"
        );
        let second = painter.image().unwrap();
        assert_ne!(Arc::as_ptr(&first), Arc::as_ptr(&second));
        assert_eq!(painter.background(), Some(rgba(0x11, 0x22, 0x33)));
        assert_eq!(&second.as_bytes(0).unwrap()[0..4], &bgra(0x11, 0x22, 0x33));
        // Palette-only changes do not alter cell metrics.
        assert_eq!(painter.metrics_revision(), revision);
        assert!(!painter.update_snapshot(&snap));
    }

    #[test]
    fn font_size_change_repaints_same_frame_and_advances_metrics_revision() {
        let mut painter = TerminalPainter::new();
        let mut snap = snapshot("s1", 9, 2, 1, vec![cell(" "), cell(" ")]);
        snap.appearance = Some(Box::new(appearance(16.0)));
        assert!(painter.update_snapshot(&snap));
        let small_cells = painter.cell_size();
        let revision = painter.metrics_revision();

        snap.appearance = Some(Box::new(appearance(32.0)));
        assert!(
            painter.update_snapshot(&snap),
            "font size change must repaint"
        );
        assert_ne!(
            painter.cell_size(),
            small_cells,
            "a larger font must change the physical cell metrics"
        );
        assert_eq!(painter.metrics_revision(), revision + 1);
        assert!(!painter.update_snapshot(&snap));
        // The new metrics feed the grid helper.
        assert_eq!(
            painter.terminal_size(800.0, 600.0),
            terminal_size_from_viewport(800.0, 600.0, painter.cell_size(), painter.scale())
        );
    }

    #[test]
    fn font_selection_change_repaints_even_when_font_size_is_unchanged() {
        let mut painter = TerminalPainter::new();
        let mut snap = snapshot("s1", 4, 1, 1, vec![cell(" ")]);
        snap.appearance = Some(Box::new(appearance(16.0)));
        assert!(painter.update_snapshot(&snap));
        let revision = painter.metrics_revision();

        // A missing custom face is rejected by the renderer and falls back to
        // the bundled faces (same degradation as the Slint Shell) — but the
        // appearance change must still trigger a re-render.
        let mut custom = appearance(16.0);
        custom.font = WireFontSelection {
            primary: WirePrimaryFont::File {
                path: PathBuf::from("Z:\\yshell-test-does-not-exist\\missing.ttf")
                    .display()
                    .to_string(),
            },
            fallback_files: vec!["Z:\\yshell-test-does-not-exist\\fallback.ttf".to_owned()],
        };
        snap.appearance = Some(Box::new(custom.clone()));
        assert!(
            painter.update_snapshot(&snap),
            "font selection change must repaint even with the same font size"
        );
        assert!(painter.metrics_revision() > revision);
        assert!(!painter.update_snapshot(&snap));

        // Switching back to the bundled selection is detected as well.
        snap.appearance = Some(Box::new(appearance(16.0)));
        assert!(painter.update_snapshot(&snap));
        assert!(!painter.update_snapshot(&snap));
    }

    #[test]
    fn session_switch_repaints_even_when_frame_id_is_identical() {
        let mut painter = TerminalPainter::new();
        let mut first = snapshot("session-a", 12, 1, 1, vec![cell(" ")]);
        first.default_background = Some([1, 2, 3]);
        assert!(painter.update_snapshot(&first));
        let image_a = painter.image().unwrap();
        assert_eq!(painter.background(), Some(rgba(1, 2, 3)));

        // Another tab/session whose Host frame counter happens to be at 12 too.
        let mut second = first.clone();
        second.session_key = "session-b".to_owned();
        second.default_background = Some([9, 8, 7]);
        assert!(
            painter.update_snapshot(&second),
            "a session switch must not be swallowed by an equal frame id"
        );
        let image_b = painter.image().unwrap();
        assert_ne!(Arc::as_ptr(&image_a), Arc::as_ptr(&image_b));
        assert_eq!(painter.background(), Some(rgba(9, 8, 7)));
        assert_eq!(&image_b.as_bytes(0).unwrap()[0..4], &bgra(9, 8, 7));
        assert!(!painter.update_snapshot(&second));
        // Switching back repaints again.
        assert!(painter.update_snapshot(&first));
        assert_eq!(painter.background(), Some(rgba(1, 2, 3)));
    }

    #[test]
    fn selection_change_repaints_same_frame_and_updates_has_selection() {
        let mut painter = TerminalPainter::new();
        let mut snap = snapshot("s1", 3, 2, 1, vec![cell(" "), cell(" ")]);
        snap.appearance = Some(Box::new(appearance(16.0)));
        snap.default_background = Some([0x10, 0x20, 0x30]);
        assert!(painter.update_snapshot(&snap));
        assert!(!painter.has_selection());
        let unselected = painter.image().unwrap();
        assert_eq!(
            &unselected.as_bytes(0).unwrap()[0..4],
            &bgra(0x10, 0x20, 0x30)
        );

        snap.selection = Some(WireSelection::new((0, 0), (0, 0)));
        assert!(
            painter.update_snapshot(&snap),
            "selection change must repaint even with the same frame id"
        );
        assert!(painter.has_selection());
        let selected = painter.image().unwrap();
        assert_ne!(Arc::as_ptr(&unselected), Arc::as_ptr(&selected));
        // Selection highlight is the default palette selection colour #264f78.
        assert_eq!(
            &selected.as_bytes(0).unwrap()[0..4],
            &bgra(0x26, 0x4f, 0x78)
        );
        let cell_bytes = painter.cell_size().0 as usize * 4;
        assert_eq!(
            &selected.as_bytes(0).unwrap()[cell_bytes..cell_bytes + 4],
            &bgra(0x10, 0x20, 0x30)
        );
        assert!(!painter.update_snapshot(&snap));

        // Clearing the selection repaints and drops has_selection.
        snap.selection = None;
        assert!(painter.update_snapshot(&snap));
        assert!(!painter.has_selection());
        assert_eq!(
            &painter.image().unwrap().as_bytes(0).unwrap()[0..4],
            &bgra(0x10, 0x20, 0x30)
        );
    }

    #[test]
    fn default_background_change_repaints_same_frame() {
        let mut painter = TerminalPainter::new();
        let mut snap = snapshot("s1", 5, 1, 1, vec![cell(" ")]);
        snap.appearance = Some(Box::new(appearance(16.0)));
        assert!(painter.update_snapshot(&snap));
        let before = painter.image().unwrap();

        snap.default_background = Some([0xaa, 0xbb, 0xcc]);
        assert!(
            painter.update_snapshot(&snap),
            "OSC 11 default background change must repaint with the same frame id"
        );
        let after = painter.image().unwrap();
        assert_ne!(Arc::as_ptr(&before), Arc::as_ptr(&after));
        assert_eq!(painter.background(), Some(rgba(0xaa, 0xbb, 0xcc)));
        assert_eq!(&after.as_bytes(0).unwrap()[0..4], &bgra(0xaa, 0xbb, 0xcc));
        assert!(!painter.update_snapshot(&snap));
    }

    #[test]
    fn empty_snapshot_clears_frame_and_recovery_is_not_eaten_by_frame_id_dedup() {
        let mut painter = TerminalPainter::new();
        let mut snap = snapshot("s1", 5, 1, 1, vec![cell(" ")]);
        snap.default_background = Some([1, 2, 3]);
        assert!(painter.update_snapshot(&snap));
        assert!(painter.image().is_some());
        assert!(painter.background().is_some());
        assert!(painter.logical_size().is_some());

        // Host has no focused terminal: columns = rows = 0, no cells.
        let empty = snapshot("s1", 6, 0, 0, Vec::new());
        assert!(
            painter.update_snapshot(&empty),
            "empty snapshot must clear the stale frame"
        );
        assert!(painter.image().is_none());
        assert!(painter.background().is_none());
        assert!(painter.logical_size().is_none());
        assert_eq!(painter.columns(), 0);
        assert_eq!(painter.rows(), 0);
        assert!(!painter.has_selection());
        // Repeated empty capture is deduped.
        assert!(!painter.update_snapshot(&empty));

        // Same session and the *same* frame id as the empty capture, but now
        // with a drawable grid: must repaint rather than be skipped.
        let mut recovered = snapshot("s1", 6, 1, 1, vec![cell(" ")]);
        recovered.default_background = Some([0x10, 0x20, 0x30]);
        assert!(painter.update_snapshot(&recovered));
        assert!(painter.image().is_some());
        assert_eq!((painter.columns(), painter.rows()), (1, 1));

        // columns == 0 or rows == 0 or no cells are all "empty", even if some
        // other field is non-zero (malformed payloads never index out of bounds).
        let mut zero_columns = snapshot("s1", 7, 0, 1, vec![cell(" ")]);
        assert!(painter.update_snapshot(&zero_columns));
        assert!(painter.image().is_none());
        zero_columns.frame_id = 8;
        zero_columns.cells.clear();
        assert!(painter.update_snapshot(&zero_columns));
        assert!(painter.image().is_none());
    }

    #[test]
    fn short_payload_pads_partial_rows_and_drops_missing_rows_like_slint() {
        let mut painter = TerminalPainter::new();
        // columns = 3, rows = 3, but only 4 cells arrive: row 0 complete,
        // row 1 has one cell, row 2 is missing entirely.
        let mut custom = cell(" ");
        custom.bg = CellColor::rgb(0xaa, 0xbb, 0xcc);
        let mut snap = snapshot("s1", 1, 3, 3, vec![cell(" "), cell(" "), cell(" "), custom]);
        snap.default_background = Some([0x22, 0x33, 0x44]);
        assert!(painter.update_snapshot(&snap));

        let (cell_width, cell_height) = painter.cell_size();
        let image = painter.image().unwrap();
        let width = 3 * cell_width as i32;
        let height = 2 * cell_height as i32;
        assert_eq!(image.size(0).width.0, width);
        assert_eq!(
            image.size(0).height.0,
            height,
            "trailing missing rows are not invented (Slint stops at the short row)"
        );
        // The snapshot's grid is still reported as the Host sent it.
        assert_eq!((painter.columns(), painter.rows()), (3, 3));

        let bytes = image.as_bytes(0).unwrap();
        let stride = width as usize * 4;
        // Row 1, column 0 kept the delivered cell's custom background.
        let col0 = cell_height as usize * stride;
        assert_eq!(&bytes[col0..col0 + 4], &bgra(0xaa, 0xbb, 0xcc));
        // Row 1, column 1 was padded with a blank default cell -> surface bg.
        let col1 = col0 + cell_width as usize * 4;
        assert_eq!(&bytes[col1..col1 + 4], &bgra(0x22, 0x33, 0x44));
    }

    #[test]
    fn scale_change_invalidates_frame_and_logical_size_tracks_dpi() {
        let mut painter = TerminalPainter::new();
        let snap = snapshot("s1", 2, 2, 1, vec![cell(" "), cell(" ")]);
        assert!(painter.update_snapshot(&snap));
        assert!(!painter.update_snapshot(&snap));
        let cell_1x = painter.cell_size();
        let revision = painter.metrics_revision();
        let image_1x = painter.image().unwrap();

        assert!(painter.set_scale(2.0));
        assert_eq!(painter.scale(), 2.0);
        assert!(
            painter.cell_size().0 > cell_1x.0 || painter.cell_size().1 > cell_1x.1,
            "DPI scale changes the physical cell metrics"
        );
        assert_eq!(painter.metrics_revision(), revision + 1);
        // Same Host frame id, but the renderer scale changed -> must repaint.
        assert!(painter.update_snapshot(&snap));
        let image_2x = painter.image().unwrap();
        assert_ne!(Arc::as_ptr(&image_1x), Arc::as_ptr(&image_2x));
        let (logical_width, logical_height) = painter.logical_size().unwrap();
        assert_eq!(
            logical_width,
            image_2x.size(0).width.0 as f32 / 2.0,
            "logical size is physical bitmap px / scale"
        );
        assert_eq!(logical_height, image_2x.size(0).height.0 as f32 / 2.0);
        assert!(!painter.update_snapshot(&snap));

        // Invalid factors sanitize to 1.0 like the Slint Shell.
        assert!(painter.set_scale(0.0));
        assert_eq!(painter.scale(), 1.0);
        assert!(!painter.set_scale(-3.0));
        assert!(!painter.set_scale(f32::NAN));
        assert_eq!(painter.scale(), 1.0);
        // The sanitized scale change forces exactly one repaint at the new metrics.
        assert!(painter.update_snapshot(&snap));
        assert!(!painter.update_snapshot(&snap));
        assert_eq!(
            painter.terminal_size(800.0, 600.0),
            terminal_size_from_viewport(800.0, 600.0, painter.cell_size(), painter.scale())
        );
    }

    #[test]
    fn repaint_rerenders_cached_snapshot_after_dpi_change_without_a_new_host_snapshot() {
        let mut painter = TerminalPainter::new();
        let snap = snapshot("s1", 1, 1, 1, vec![cell(" ")]);
        assert!(painter.update_snapshot(&snap));
        let before = painter.image().unwrap();
        assert!(!painter.update_snapshot(&snap));

        // DPI changes, but the Host is not dirty and sends no new snapshot.
        assert!(painter.set_scale(2.0));
        assert!(
            painter.repaint(),
            "repaint re-renders the cached snapshot at the new scale"
        );
        let after = painter.image().unwrap();
        assert_ne!(Arc::as_ptr(&before), Arc::as_ptr(&after));
        assert!(
            after.size(0).width.0 > before.size(0).width.0
                && after.size(0).height.0 > before.size(0).height.0,
            "the cached snapshot is re-rasterized with 2x physical metrics"
        );
        let (logical_width, logical_height) = painter.logical_size().unwrap();
        assert_eq!(logical_width, after.size(0).width.0 as f32 / 2.0);
        assert_eq!(logical_height, after.size(0).height.0 as f32 / 2.0);
        // The dedup key was restored: an identical update is skipped again.
        assert!(!painter.update_snapshot(&snap));
        // A forced repaint does not need a changed frame.
        assert!(painter.repaint());

        // Nothing cached after clear (or before any snapshot).
        assert!(painter.clear());
        assert!(!painter.repaint());
        assert!(!TerminalPainter::new().repaint());
    }

    #[test]
    fn clear_drops_image_background_grid_and_cached_snapshot_but_keeps_renderer_config() {
        let mut painter = TerminalPainter::new();
        let mut snap = snapshot("s1", 1, 2, 1, vec![cell(" "), cell(" ")]);
        snap.appearance = Some(Box::new(appearance(16.0)));
        snap.default_background = Some([0x10, 0x20, 0x30]);
        snap.selection = Some(WireSelection::new((0, 0), (0, 0)));
        assert!(painter.update_snapshot(&snap));
        let revision = painter.metrics_revision();

        assert!(painter.clear(), "there was a frame and a cached snapshot");
        assert!(!painter.clear(), "a second clear has nothing left to do");
        assert!(painter.image().is_none());
        assert!(painter.background().is_none());
        assert!(painter.logical_size().is_none());
        assert_eq!((painter.columns(), painter.rows()), (0, 0));
        assert!(!painter.has_selection());
        assert!(!painter.repaint(), "the cached snapshot was dropped");

        // Renderer configuration (scale, appearance, font, metrics revision)
        // survives: the same snapshot repaints without re-applying appearance.
        assert!(painter.update_snapshot(&snap));
        assert_eq!(painter.metrics_revision(), revision);
        assert!(painter.image().is_some());
        assert_eq!(painter.background(), Some(rgba(0x10, 0x20, 0x30)));
        assert!(painter.has_selection());
        assert!(!painter.update_snapshot(&snap));
        assert!(!TerminalPainter::new().clear());
    }

    #[test]
    fn input_state_reads_selection_and_viewport_rows_from_host_state() {
        let projection = ShellProjection::from_value(serde_json::json!({
            "terminal_selection_active": true,
            "terminal_has_selection": true
        }))
        .unwrap();
        let painter = TerminalPainter::new();
        let state = terminal_input_state(&projection, &painter, true);
        assert!(state.focused);
        assert!(state.has_selection);
        assert_eq!(state.viewport_rows, 0);
        assert!(!state.find_visible);
        assert!(!state.scrollback_shortcuts);
        assert!(!state.clipboard_shortcuts);

        // Snapshot selection also counts (snapshot is fetched after projection).
        let projection_no_selection = ShellProjection::from_value(serde_json::json!({})).unwrap();
        let mut painter = TerminalPainter::new();
        let mut snap = snapshot("s1", 1, 4, 2, (0..8).map(|_| cell(" ")).collect());
        snap.selection = Some(WireSelection::new((0, 0), (0, 0)));
        assert!(painter.update_snapshot(&snap));
        let state = terminal_input_state(&projection_no_selection, &painter, false);
        assert!(!state.focused);
        assert!(state.has_selection);
        assert_eq!(state.viewport_rows, 2);

        // No selection anywhere -> Ctrl+C sends ^C rather than copying.
        snap.selection = None;
        assert!(painter.update_snapshot(&snap));
        let state = terminal_input_state(&projection_no_selection, &painter, true);
        assert!(!state.has_selection);
        assert_eq!(state.viewport_rows, 2);
    }

    #[test]
    fn keymap_overrides_project_into_the_resolved_keymap() {
        let projection = ShellProjection::from_value(serde_json::json!({
            "keymap_overrides": {
                "find.open@app": "ctrl-alt-shift-f",
                "find.open@window": ""
            }
        }))
        .unwrap();
        let state = crate::view::shortcuts::KeyChord::parse("ctrl-alt-shift-f").unwrap();
        let cleared = crate::view::shortcuts::KeyChord::parse("ctrl-f").unwrap();
        let old = crate::view::shortcuts::KeyChord::parse("ctrl-shift-f").unwrap();
        let mapped = state_from_projection(&projection, &crate::view::ShellState::default());
        assert_eq!(
            mapped
                .keymap
                .lookup(crate::view::shortcuts::ShortcutScope::App, &state)
                .map(|binding| binding.spec.id),
            Some("find.open@app")
        );
        assert!(mapped
            .keymap
            .lookup(crate::view::shortcuts::ShortcutScope::App, &old)
            .is_none());
        assert!(mapped
            .keymap
            .lookup(crate::view::shortcuts::ShortcutScope::Window, &cleared)
            .is_none());
        let binding = mapped
            .keymap
            .binding_by_id("find.open@window")
            .expect("window slot remains listed");
        assert_eq!(binding.state, crate::view::shortcuts::BindingState::Cleared);
    }

    #[test]
    fn projection_maps_terminal_scroll_geometry_and_click_policies() {
        let projection = ShellProjection::from_value(serde_json::json!({
            "terminal_viewport_columns": 66,
            "terminal_viewport_rows": 37,
            "terminal_scroll_offset": 120,
            "terminal_scrollback_lines": 1912,
            "terminal_selection_characters": 123,
            "terminal_selection_lines": 4,
            "settings_terminal_middle_click_index": 1,
            "settings_terminal_right_click_index": 2
        }))
        .expect("terminal interaction projection decodes");
        let state = state_from_projection(&projection, &crate::view::ShellState::default());
        assert_eq!((state.status.cols, state.status.rows), (66, 37));
        assert_eq!(state.terminal_scroll_offset, 120);
        assert_eq!(state.terminal_scrollback_lines, 1912);
        assert_eq!(state.terminal_middle_click_index, 1);
        assert_eq!(state.terminal_right_click_index, 2);
        assert_eq!(state.status.terminal_selection_characters, 123);
        assert_eq!(state.status.terminal_selection_lines, 4);
        let summary = state
            .status
            .selection_summary_text()
            .expect("selection chip text");
        assert!(
            summary.contains("123") && summary.contains('4'),
            "{summary}"
        );

        // No scrollback (or a terminal-less projection): the scrollbar stays
        // hidden and the historical click defaults (paste / context menu) win.
        let empty = ShellProjection::from_value(serde_json::json!({})).expect("minimal");
        let state = state_from_projection(&empty, &crate::view::ShellState::default());
        assert_eq!(state.terminal_scroll_offset, 0);
        assert_eq!(state.terminal_scrollback_lines, 0);
        assert_eq!(state.terminal_middle_click_index, 0);
        assert_eq!(state.terminal_right_click_index, 0);
        assert_eq!(state.status.terminal_selection_characters, 0);
        assert_eq!(state.status.terminal_selection_lines, 0);
        assert!(state.status.selection_summary_text().is_none());
        // Geometry: no scrollbar when total lines <= viewport rows.
        assert!(crate::terminal_scrollbar::scrollbar_geometry(
            (800.0, 500.0),
            i32::from(state.status.rows),
            state.terminal_scrollback_lines,
            state.terminal_scroll_offset
        )
        .is_none());
    }

    #[test]
    fn projection_maps_mcp_control_lock_and_pending_consent() {
        let projection = ShellProjection::from_value(serde_json::json!({
            "mcp_controlling": true,
            "mcp_consent_visible": false,
            "mcp_controlling_agent_name": "Claude",
            "mcp_controlling_agent_icon": "claude",
            "mcp_control_grant_minutes": 15,
            "mcp_consent_timeout_secs": 30,
            "mcp_consent_timeout_allow": false
        }))
        .expect("mcp control projection decodes");
        let state = state_from_projection(&projection, &crate::view::ShellState::default());
        assert!(state.mcp_controlling);
        assert!(!state.mcp_consent_visible);
        assert_eq!(state.mcp_controlling_agent_name, "Claude");
        assert_eq!(state.mcp_controlling_agent_icon, "claude");
        assert_eq!(state.mcp_control_grant_minutes, 15);
        assert_eq!(state.mcp_consent_timeout_secs, 30);
        assert!(!state.mcp_consent_timeout_allow);
        assert!(state.mcp_consent_agent_name.is_empty());
        assert!(state.mcp_consent_kind.is_empty());

        let asking = ShellProjection::from_value(serde_json::json!({
            "mcp_controlling": false,
            "mcp_consent_visible": true,
            "mcp_consent_agent_name": "Codex",
            "mcp_consent_agent_icon": "codex",
            "mcp_consent_target_title": "web-01",
            "mcp_consent_target_detail": "root@example.com:22",
            "mcp_consent_kind": "control",
            "mcp_consent_timeout_allow": true
        }))
        .expect("mcp consent projection decodes");
        let state = state_from_projection(&asking, &crate::view::ShellState::default());
        assert!(!state.mcp_controlling);
        assert!(state.mcp_consent_visible);
        assert_eq!(state.mcp_consent_agent_name, "Codex");
        assert_eq!(state.mcp_consent_agent_icon, "codex");
        assert_eq!(state.mcp_consent_target_title, "web-01");
        assert_eq!(state.mcp_consent_target_detail, "root@example.com:22");
        assert_eq!(state.mcp_consent_kind, "control");
        assert!(state.mcp_consent_timeout_allow);
        assert!(state.mcp_controlling_agent_name.is_empty());
        assert!(state.mcp_controlling_agent_icon.is_empty());

        // Missing in an older payload -> both default to false (no dialog,
        // no control indicators); the wire struct owns those defaults.
        let legacy = ShellProjection::from_value(serde_json::json!({})).expect("legacy decodes");
        let state = state_from_projection(&legacy, &crate::view::ShellState::default());
        assert!(!state.mcp_controlling);
        assert!(!state.mcp_consent_visible);
        assert!(state.mcp_controlling_agent_name.is_empty());
        assert!(state.mcp_controlling_agent_icon.is_empty());
        assert!(state.mcp_consent_agent_name.is_empty());
        assert!(state.mcp_consent_agent_icon.is_empty());
        assert!(state.mcp_consent_target_title.is_empty());
        assert!(state.mcp_consent_target_detail.is_empty());
        assert!(state.mcp_consent_kind.is_empty());
        assert_eq!(state.mcp_control_grant_minutes, 0);
        assert_eq!(state.mcp_consent_timeout_secs, 0);
        assert!(!state.mcp_consent_timeout_allow);
    }

    // --- projection -> view state -------------------------------------------

    #[test]
    fn projection_maps_close_tabs_confirm_and_preserves_checkbox_only_while_visible() {
        use crate::view::ShellAction;

        let single = ShellProjection::from_value(serde_json::json!({
            "tabs": [{
                "id": "t1",
                "title": "web-01",
                "mode_text": "terminal",
                "connected": true,
                "active": true,
                "icon_name": "session-server"
            }],
            "active_tab_id": "t1",
            "close_tabs_confirm_visible": true,
            "close_tabs_confirm_single": true,
            "close_tabs_confirm_name_text": "web-01",
            "close_tabs_confirm_count": 1,
            "close_tabs_confirm_active_count": 1,
            "close_tabs_confirm_details": [
                "Disconnect 1 active SSH session(s) on the closing tab(s).",
                "Unsaved terminal buffer content is not preserved."
            ],
            "close_tabs_confirm_note_text":
                "Port forwards tied to those sessions stop with them (see Tunnels panel)."
        }))
        .expect("single close-tabs confirm decodes");
        let previous = crate::view::ShellState::default();
        let state = state_from_projection(&single, &previous);
        let confirm = &state.close_tabs_confirm;
        assert!(confirm.visible);
        assert!(confirm.single);
        assert_eq!(confirm.name_text, "web-01");
        assert_eq!((confirm.count, confirm.active_count), (1, 1));
        assert_eq!(confirm.details.len(), 2);
        assert_eq!(
            confirm.details[0],
            "Disconnect 1 active SSH session(s) on the closing tab(s)."
        );
        assert_eq!(
            confirm.note_text,
            "Port forwards tied to those sessions stop with them (see Tunnels panel)."
        );
        // A newly shown confirm starts with the local checkbox unchecked.
        assert!(!confirm.dont_ask_again);
        // Copy is composed from the Host fields exactly like Slint TextFormats.
        assert_eq!(confirm.title(), "Close Session");
        assert_eq!(
            confirm.message(),
            "Close `web-01`? Its active connection will be disconnected."
        );
        assert_eq!(confirm.confirm_label(), "Close");
        assert_eq!(confirm.cancel_label(), "Cancel");
        // The dialog is an overlay state: the workspace stays a terminal.
        assert_eq!(state.tabs.len(), 1);
        assert_eq!(state.active_tab.as_deref(), Some("t1"));

        // Ticking "Don't ask again" is view-local; a Host projection refresh
        // for the same visible confirm keeps it.
        let mut state = state;
        assert!(state.apply_local(&ShellAction::SetCloseTabsDontAskAgain { value: true }));
        assert!(state.close_tabs_confirm.dont_ask_again);
        let state = state_from_projection(&single, &state);
        assert!(state.close_tabs_confirm.dont_ask_again);

        // Batch confirm replaces the Host fields; the checkbox persists while
        // the same dialog stays visible.
        let batch = ShellProjection::from_value(serde_json::json!({
            "close_tabs_confirm_visible": true,
            "close_tabs_confirm_single": false,
            "close_tabs_confirm_name_text": "",
            "close_tabs_confirm_count": 3,
            "close_tabs_confirm_active_count": 2,
            "close_tabs_confirm_details": [
                "Disconnect 2 active SSH session(s) on the closing tab(s).",
                "Stop the SFTP panel on 1 closing tab(s).",
                "Unsaved terminal buffer content is not preserved."
            ],
            "close_tabs_confirm_note_text": ""
        }))
        .expect("batch close-tabs confirm decodes");
        let state = state_from_projection(&batch, &state);
        let confirm = &state.close_tabs_confirm;
        assert!(confirm.visible && !confirm.single);
        assert_eq!(confirm.name_text, "");
        assert_eq!((confirm.count, confirm.active_count), (3, 2));
        assert_eq!(confirm.details.len(), 3);
        assert_eq!(confirm.note_text, "");
        assert!(confirm.dont_ask_again);
        assert_eq!(confirm.title(), "Close Tabs");
        assert_eq!(
            confirm.message(),
            "Close 3 tabs  2 of them have active connections and will be disconnected."
        );

        // Host hides the confirm (after confirm/cancel) -> state clears and the
        // local checkbox resets; the next confirm starts unchecked again.
        let hidden = ShellProjection::from_value(serde_json::json!({
            "close_tabs_confirm_visible": false
        }))
        .unwrap();
        let state = state_from_projection(&hidden, &state);
        assert!(!state.close_tabs_confirm.visible);
        assert!(!state.close_tabs_confirm.dont_ask_again);
        assert!(state.close_tabs_confirm.details.is_empty());
        let state = state_from_projection(&single, &state);
        assert!(state.close_tabs_confirm.visible);
        assert!(!state.close_tabs_confirm.dont_ask_again);

        // Singular/plural wording for a one-tab batch (Host `count == 1`,
        // `single == false`) mirrors Slint's TextFormats plural rules.
        let one = ShellProjection::from_value(serde_json::json!({
            "close_tabs_confirm_visible": true,
            "close_tabs_confirm_single": false,
            "close_tabs_confirm_count": 1,
            "close_tabs_confirm_active_count": 1
        }))
        .unwrap();
        let state = state_from_projection(&one, &state);
        assert_eq!(
            state.close_tabs_confirm.message(),
            "Close 1 tab  1 of them has an active connection and will be disconnected."
        );
    }

    #[test]
    fn projection_grid_drives_status_dims_without_faking_them() {
        let projection = ShellProjection::from_value(serde_json::json!({
            "terminal_viewport_columns": 132,
            "terminal_viewport_rows": 43,
            "status_text": "Ready",
            "status_connection_state_text": "Connected",
            "status_connection_target_text": "alice@edge-01",
            "tabs": [{
                "id": "t1",
                "title": "web-01",
                "mode_text": "terminal",
                "connected": true,
                "active": true
            }],
            "active_tab_id": "t1"
        }))
        .expect("projection decodes");
        let mut previous = crate::view::ShellState::default();
        previous.status.cols = 80;
        previous.status.rows = 24;

        let state = state_from_projection(&projection, &previous);
        assert_eq!((state.status.cols, state.status.rows), (132, 43));
        assert_eq!(state.status.status_text, "Ready");
        assert_eq!(state.status.connection_text, "Connected");
        assert_eq!(state.status.connection_target, "alice@edge-01");
        assert_eq!(state.active_tab.as_deref(), Some("t1"));
        assert_eq!(state.tabs.len(), 1);
        assert_eq!(state.tabs[0].title, "web-01");
        // The projection omitted `icon_name`; the view mirrors that empty value
        // verbatim (the renderer falls back to its terminal glyph), rather than
        // inventing a saved-session server icon.
        assert_eq!(state.tabs[0].icon_name, "");

        // No focused terminal: the Host sends 0; do not keep previous 80x24.
        let projection = ShellProjection::from_value(serde_json::json!({
            "tabs": [],
            "status_text": ""
        }))
        .unwrap();
        let state = state_from_projection(&projection, &previous);
        assert_eq!((state.status.cols, state.status.rows), (0, 0));

        // Out-of-range Host values clamp/saturate instead of wrapping.
        let projection = ShellProjection::from_value(serde_json::json!({
            "terminal_viewport_columns": -1,
            "terminal_viewport_rows": 70_000
        }))
        .unwrap();
        let state = state_from_projection(&projection, &previous);
        assert_eq!((state.status.cols, state.status.rows), (0, u16::MAX));
    }

    #[test]
    fn projection_maps_terminal_dataflow_flags_to_status_with_idle_defaults() {
        // Both directions flowing in the Host projection (e.g. typing visible
        // in an echo-enabled shell): both arrows light.
        let both = ShellProjection::from_value(serde_json::json!({
            "terminal_input_activity": true,
            "terminal_output_activity": true
        }))
        .expect("projection decodes");
        let state = state_from_projection(&both, &crate::view::ShellState::default());
        assert!(state.status.terminal_input_activity);
        assert!(state.status.terminal_output_activity);

        // Each direction maps independently.
        let input_only = ShellProjection::from_value(serde_json::json!({
            "terminal_input_activity": true,
            "terminal_output_activity": false
        }))
        .expect("input-only projection decodes");
        let state = state_from_projection(&input_only, &crate::view::ShellState::default());
        assert!(state.status.terminal_input_activity);
        assert!(!state.status.terminal_output_activity);

        let output_only = ShellProjection::from_value(serde_json::json!({
            "terminal_input_activity": false,
            "terminal_output_activity": true
        }))
        .expect("output-only projection decodes");
        let state = state_from_projection(&output_only, &crate::view::ShellState::default());
        assert!(!state.status.terminal_input_activity);
        assert!(state.status.terminal_output_activity);

        // Older Host payloads / non-terminal active tabs: both idle, never a
        // stale value carried over from the previous projection.
        let mut previous = crate::view::ShellState::default();
        previous.status.terminal_input_activity = true;
        previous.status.terminal_output_activity = true;
        let idle = ShellProjection::from_json("{}").expect("empty projection decodes");
        let state = state_from_projection(&idle, &previous);
        assert!(!state.status.terminal_input_activity);
        assert!(!state.status.terminal_output_activity);
    }

    #[test]
    fn status_kind_and_params_are_projected_for_localized_primary_status() {
        use crate::view::i18n;
        use crate::view::language::Language;
        let projection = ShellProjection::from_value(serde_json::json!({
            "status_text": "Connected to alice@edge-01.",
            "status_kind": "session-connected",
            "status_param_1": "alice@edge-01",
            "status_param_2": "",
            "tabs": []
        }))
        .expect("projection decodes");
        let state = state_from_projection(&projection, &crate::view::ShellState::default());
        // The wire carries the stable kind + parameters alongside the raw Host
        // sentence; the state keeps the raw text untouched for detectors.
        assert_eq!(state.status.status_kind, "session-connected");
        assert_eq!(state.status.status_param_1, "alice@edge-01");
        assert_eq!(state.status.status_param_2, "");
        assert_eq!(state.status.status_text, "Connected to alice@edge-01.");

        // zh-CN primary: catalog sentence with the Host parameter.
        i18n::set_active_language(Language::ZhCn);
        assert_eq!(
            state.status.display_status_text(),
            "已连接到 alice@edge-01。"
        );
        // en-US: the English msgid template with the same parameter.
        i18n::set_active_language(Language::EnUs);
        assert_eq!(
            state.status.display_status_text(),
            "Connected to alice@edge-01."
        );

        // Unknown kinds / raw error details keep the Host English text verbatim
        // in both catalog languages (documented boundary).
        let unknown = ShellProjection::from_value(serde_json::json!({
            "status_text": "A future Host detail not present in the GPUI catalog.",
            "status_kind": "future-kind-not-covered",
            "status_param_1": "ignored",
            "tabs": []
        }))
        .expect("projection decodes");
        let unknown_state = state_from_projection(&unknown, &crate::view::ShellState::default());
        assert_eq!(
            unknown_state.status.display_status_text(),
            "A future Host detail not present in the GPUI catalog."
        );
        i18n::set_active_language(Language::ZhCn);
        assert_eq!(
            unknown_state.status.display_status_text(),
            "A future Host detail not present in the GPUI catalog."
        );
        // Raw status without a kind also stays verbatim.
        let raw = ShellProjection::from_value(serde_json::json!({
            "status_text": "Ready",
            "tabs": []
        }))
        .expect("projection decodes");
        let raw_state = state_from_projection(&raw, &crate::view::ShellState::default());
        assert_eq!(raw_state.status.display_status_text(), "Ready");
    }

    #[test]
    fn projection_maps_session_tree_verbatim_and_never_derives_it_from_tabs() {
        let projection = ShellProjection::from_value(serde_json::json!({
            "tabs": [{
                "id": "tab-1",
                "title": "web-01",
                "mode_text": "terminal",
                "active": true
            }],
            "session_tree_rows": [
                {
                    "kind": "folder",
                    "depth": 0,
                    "label": "Production",
                    "detail": "2",
                    "id": "folder-prod",
                    "expanded": true,
                    "selected": false,
                    "icon_name": ""
                },
                {
                    "kind": "session",
                    "depth": 1,
                    "label": "edge-01",
                    "detail": "alice@edge-01",
                    "id": "saved-edge-01",
                    "expanded": false,
                    "selected": true,
                    "icon_name": "",
                    "session_type": "telnet"
                }
            ]
        }))
        .expect("projection decodes");
        let mut previous = crate::view::ShellState::default();
        previous.session_tree = vec![crate::view::SessionTreeRow {
            label: "stale row".to_owned(),
            ..Default::default()
        }];

        let state = state_from_projection(&projection, &previous);
        assert_eq!(
            state.session_tree.len(),
            2,
            "order and count pass straight through"
        );
        let folder = &state.session_tree[0];
        assert_eq!(folder.kind, "folder");
        assert_eq!(folder.depth, 0);
        assert_eq!(folder.label, "Production");
        assert_eq!(folder.detail, "2");
        assert_eq!(folder.id, "folder-prod");
        assert!(folder.expanded);
        assert!(!folder.selected);
        assert_eq!(folder.icon_name, "");
        let session = &state.session_tree[1];
        assert_eq!(session.kind, "session");
        assert_eq!(session.depth, 1);
        assert_eq!(session.label, "edge-01");
        assert_eq!(session.detail, "alice@edge-01");
        assert_eq!(session.id, "saved-edge-01");
        assert!(!session.expanded);
        assert!(session.selected);
        assert_eq!(session.icon_name, "");
        assert_eq!(session.session_type, "telnet");
        assert_eq!(
            crate::view::icons::session_row_icon_name(&session.icon_name, &session.session_type),
            "globe"
        );

        // Tabs alone never fabricate saved-session rows, and an empty Host
        // list clears the previous rows instead of keeping stale ones.
        let projection = ShellProjection::from_value(serde_json::json!({
            "tabs": [{
                "id": "tab-1",
                "title": "web-01",
                "mode_text": "terminal",
                "active": true
            }]
        }))
        .unwrap();
        let state = state_from_projection(&projection, &state);
        assert!(state.session_tree.is_empty());
    }

    #[test]
    fn quick_connect_input_follows_host_including_clear_and_shorter_values() {
        let mut previous = crate::view::ShellState::default();
        previous.quick_connect.input = "stale local text".to_owned();
        previous.quick_connect.visible = true;

        // Host says the field is now empty (user deleted everything): the view
        // must follow, not keep the stale local text.
        let projection = ShellProjection::from_value(serde_json::json!({
            "quick_connect_visible": true,
            "quick_connect_input_text": ""
        }))
        .unwrap();
        let state = state_from_projection(&projection, &previous);
        assert_eq!(state.quick_connect.input, "");
        assert!(state.quick_connect.visible);

        // Host echo of a shorter string replaces longer local text as well.
        let mut previous = state;
        previous.quick_connect.input = "alice@edge-01".to_owned();
        let projection = ShellProjection::from_value(serde_json::json!({
            "quick_connect_visible": true,
            "quick_connect_input_text": "alice@"
        }))
        .unwrap();
        let state = state_from_projection(&projection, &previous);
        assert_eq!(state.quick_connect.input, "alice@");

        // Non-empty Host text wins over a different local value too.
        let projection = ShellProjection::from_value(serde_json::json!({
            "quick_connect_visible": true,
            "quick_connect_input_text": "bob@db-01"
        }))
        .unwrap();
        let state = state_from_projection(&projection, &state);
        assert_eq!(state.quick_connect.input, "bob@db-01");
    }

    fn quick_connect_projection(input: &str, visible: bool) -> ShellProjection {
        ShellProjection::from_value(serde_json::json!({
            "quick_connect_visible": visible,
            "quick_connect_input_text": input,
        }))
        .unwrap()
    }

    #[test]
    fn quick_connect_pending_ignores_stale_echoes_then_accepts_matching_and_host_clears() {
        let mut state = crate::view::ShellState::default();
        state.quick_connect.visible = true;
        for text in ["h", "he", "hel"] {
            assert!(
                state.apply_local(&crate::view::ShellAction::QuickConnectInput {
                    text: text.to_owned(),
                })
            );
        }
        assert_eq!(state.quick_connect.pending_input.as_deref(), Some("hel"));

        // Old prefix echoes must not roll the optimistic text back.
        for echo in ["h", "he"] {
            let next = state_from_projection(&quick_connect_projection(echo, true), &state);
            assert_eq!(next.quick_connect.input, "hel", "stale echo {echo:?}");
            assert_eq!(next.quick_connect.pending_input.as_deref(), Some("hel"));
            state = next;
        }

        // The matching echo confirms the edit and clears the pending guard.
        let next = state_from_projection(&quick_connect_projection("hel", true), &state);
        assert_eq!(next.quick_connect.input, "hel");
        assert!(next.quick_connect.pending_input.is_none());
        state = next;

        // With no pending edit the Host remains authoritative: clear and
        // shorter values are accepted.
        let next = state_from_projection(&quick_connect_projection("", true), &state);
        assert_eq!(next.quick_connect.input, "");
        assert!(next.quick_connect.pending_input.is_none());
    }

    #[test]
    fn quick_connect_fast_typing_does_not_lose_characters() {
        let mut state = crate::view::ShellState::default();
        state.quick_connect.visible = true;
        let mut sent: Vec<String> = Vec::new();
        for ch in "abcdefghij".chars() {
            let text = format!("{}{}", state.quick_connect.input, ch);
            assert!(state
                .apply_local(&crate::view::ShellAction::QuickConnectInput { text: text.clone() }));
            // Deliver an echo from two keystrokes ago while typing continues.
            if sent.len() >= 2 {
                let echo = sent[sent.len() - 2].clone();
                let next = state_from_projection(&quick_connect_projection(&echo, true), &state);
                assert_eq!(next.quick_connect.input, text, "stale echo {echo:?}");
                assert_eq!(
                    next.quick_connect.pending_input.as_deref(),
                    Some(text.as_str())
                );
                state = next;
            }
            sent.push(text);
        }
        // Host echoes arrive in order; only the final full value confirms.
        for (index, echo) in sent.iter().enumerate() {
            let next = state_from_projection(&quick_connect_projection(echo, true), &state);
            assert_eq!(next.quick_connect.input, "abcdefghij");
            if index + 1 == sent.len() {
                assert!(next.quick_connect.pending_input.is_none());
            } else {
                assert_eq!(
                    next.quick_connect.pending_input.as_deref(),
                    Some("abcdefghij")
                );
            }
            state = next;
        }
        assert_eq!(state.quick_connect.input, "abcdefghij");
    }

    #[test]
    fn quick_connect_pending_is_cleared_on_close_submit_and_tab_change() {
        use crate::view::{ShellAction, TabItem, TabMode};

        let mut state = crate::view::ShellState::default();
        state.quick_connect.visible = true;
        assert!(state.apply_local(&ShellAction::QuickConnectInput {
            text: "abc".to_owned(),
        }));
        assert_eq!(state.quick_connect.pending_input.as_deref(), Some("abc"));
        assert!(state.apply_local(&ShellAction::CloseQuickConnect));
        assert!(state.quick_connect.pending_input.is_none());

        // Submit keeps the text for the handler's target capture but drops the
        // optimistic guard, so the Host's outcome (error/hide) is authoritative.
        assert!(state.apply_local(&ShellAction::OpenQuickConnect));
        assert!(state.apply_local(&ShellAction::QuickConnectInput {
            text: "abc".to_owned(),
        }));
        assert!(!state.apply_local(&ShellAction::QuickConnectSubmit));
        assert_eq!(state.quick_connect.input, "abc");
        assert!(state.quick_connect.pending_input.is_none());

        // A tab change makes the Host authoritative even with a pending edit.
        assert!(state.apply_local(&ShellAction::QuickConnectInput {
            text: "xyz".to_owned(),
        }));
        assert_eq!(state.quick_connect.pending_input.as_deref(), Some("xyz"));
        state.tabs = vec![
            TabItem::new("t1", "one", TabMode::Terminal),
            TabItem::new("t2", "New Tab", TabMode::New),
        ];
        state.active_tab = None;
        let projection = ShellProjection::from_value(serde_json::json!({
            "tabs": [
                { "id": "t1", "title": "one", "mode_text": "terminal" },
                { "id": "t2", "title": "New Tab", "mode_text": "new" }
            ],
            "active_tab_id": "t2",
            "quick_connect_visible": true,
            "quick_connect_input_text": ""
        }))
        .unwrap();
        let next = state_from_projection(&projection, &state);
        assert_eq!(next.quick_connect.input, "");
        assert!(next.quick_connect.pending_input.is_none());

        // Hiding the overlay also clears a pending edit.
        let mut state = crate::view::ShellState::default();
        state.quick_connect.visible = true;
        assert!(state.apply_local(&ShellAction::QuickConnectInput {
            text: "pending".to_owned(),
        }));
        let next = state_from_projection(&quick_connect_projection("", false), &state);
        assert_eq!(next.quick_connect.input, "");
        assert!(next.quick_connect.pending_input.is_none());
    }

    // --- DPI / metrics / malformed / wide-cell boundaries --------------------

    #[test]
    fn dpi_scaled_cell_metrics_keep_the_same_grid_for_the_same_logical_viewport() {
        // The viewport is logical pixels and cells are physical pixels; the
        // renderer's cells grow with the scale, so the same logical viewport
        // must describe the same terminal grid at 100%, 125%, 150% and 200%.
        let base = terminal_size_from_viewport(800.0, 600.0, (10, 20), 1.0);
        assert_eq!(base, (80, 30));
        // 2x: renderer measures 20x40 physical cells; 800*2/20 = 80, 600*2/40 = 30.
        assert_eq!(
            terminal_size_from_viewport(800.0, 600.0, (20, 40), 2.0),
            base
        );
        // 1.5x: 15x30 physical cells; 1200/15 = 80, 900/30 = 30.
        assert_eq!(
            terminal_size_from_viewport(800.0, 600.0, (15, 30), 1.5),
            base
        );
        // 1.25x: 12x25 physical cells; 1000/12 = 83.33 -> 83, 750/25 = 30.
        assert_eq!(
            terminal_size_from_viewport(800.0, 600.0, (12, 25), 1.25),
            (83, 30)
        );
        // Fractional DPI never rounds up into a partially visible cell.
        assert_eq!(
            terminal_size_from_viewport(800.0, 600.0, (13, 27), 1.25),
            (76, 27)
        );
        // Sub-100% scale (e.g. 0.75): logical 800x600 * 0.75 = 600x450
        // physical px; 600/8 = 75 columns, 450/15 = 30 rows.
        assert_eq!(
            terminal_size_from_viewport(800.0, 600.0, (8, 15), 0.75),
            (75, 30)
        );
        // The viewport is floor-rounded: one logical pixel short of a cell
        // drops exactly one column, never a half cell.
        assert_eq!(
            terminal_size_from_viewport(799.9, 600.0, (10, 20), 1.0),
            (79, 30)
        );
    }

    #[test]
    fn dpi_and_appearance_changes_keep_metrics_logical_size_and_grid_consistent() {
        let mut painter = TerminalPainter::new();
        let mut snap = snapshot("s1", 21, 3, 1, vec![cell(" "), cell(" "), cell(" ")]);
        snap.appearance = Some(Box::new(appearance(16.0)));
        assert!(painter.update_snapshot(&snap));
        let cells_1x = painter.cell_size();
        let image_1x = painter.image().unwrap();
        assert_eq!(image_1x.size(0).width.0, 3 * cells_1x.0 as i32);
        assert_eq!(image_1x.size(0).height.0, cells_1x.1 as i32);
        let revision = painter.metrics_revision();

        // 1) DPI change alone (same Host frame id, no new Host snapshot yet):
        //    the cached snapshot is re-rendered at the new physical metrics.
        assert!(painter.set_scale(2.0));
        assert_eq!(painter.metrics_revision(), revision + 1);
        assert!(
            painter.repaint(),
            "a DPI change re-renders the cached snapshot"
        );
        let image_2x = painter.image().unwrap();
        let cells_2x = painter.cell_size();
        assert_eq!(image_2x.size(0).width.0, 3 * cells_2x.0 as i32);
        assert_eq!(image_2x.size(0).height.0, cells_2x.1 as i32);
        assert!(
            cells_2x.0 > cells_1x.0 || cells_2x.1 > cells_1x.1,
            "2x DPI must increase the physical cell metrics"
        );
        // logical_size = physical bitmap / current scale, so 1 image px = 1
        // device px on a 2x window (also after the forced repaint).
        assert_eq!(
            painter.logical_size(),
            Some((
                image_2x.size(0).width.0 as f32 / 2.0,
                image_2x.size(0).height.0 as f32 / 2.0
            ))
        );
        assert_eq!(
            painter.terminal_size(800.0, 600.0),
            terminal_size_from_viewport(800.0, 600.0, cells_2x, 2.0)
        );

        // 2) Appearance change (font 16 -> 32) at the same DPI and frame id:
        //    cell metrics change, the frame repaints and logical_size follows
        //    the new bitmap; metrics_revision advances once more.
        snap.appearance = Some(Box::new(appearance(32.0)));
        assert!(
            painter.update_snapshot(&snap),
            "font size change must repaint even with the same frame id"
        );
        let cells_big = painter.cell_size();
        assert!(
            cells_big.0 > cells_2x.0 || cells_big.1 > cells_2x.1,
            "a larger logical font must change the physical cell metrics"
        );
        assert_eq!(painter.metrics_revision(), revision + 2);
        let image_big = painter.image().unwrap();
        assert_eq!(image_big.size(0).width.0, 3 * cells_big.0 as i32);
        assert_eq!(image_big.size(0).height.0, cells_big.1 as i32);
        assert_eq!(
            painter.logical_size(),
            Some((
                image_big.size(0).width.0 as f32 / 2.0,
                image_big.size(0).height.0 as f32 / 2.0
            ))
        );
        assert_eq!(
            painter.terminal_size(800.0, 600.0),
            terminal_size_from_viewport(800.0, 600.0, cells_big, 2.0)
        );
        // A forced repaint at unchanged metrics keeps the revision stable.
        let revision_after_font = painter.metrics_revision();
        assert!(painter.repaint());
        assert_eq!(painter.metrics_revision(), revision_after_font);
        assert_eq!(painter.cell_size(), cells_big);

        // 3) Scale back to 1x without a new Host snapshot: the cached
        //    snapshot (with the new font appearance) is re-rendered again.
        assert!(painter.set_scale(1.0));
        assert_eq!(painter.metrics_revision(), revision_after_font + 1);
        assert!(painter.repaint());
        let image_back = painter.image().unwrap();
        let cells_back = painter.cell_size();
        assert!(
            cells_back.0 < cells_big.0 || cells_back.1 < cells_big.1,
            "leaving 2x DPI must shrink the physical cell metrics"
        );
        assert_eq!(image_back.size(0).width.0, 3 * cells_back.0 as i32);
        let (logical_w, logical_h) = painter.logical_size().unwrap();
        assert_eq!(logical_w, image_back.size(0).width.0 as f32);
        assert_eq!(logical_h, image_back.size(0).height.0 as f32);
        // The cached snapshot survived both transitions: an identical Host
        // update is still deduped and no repaint is requested.
        assert!(!painter.update_snapshot(&snap));
    }

    #[test]
    fn malformed_empty_snapshot_reports_zero_grid_and_drops_stray_selection() {
        let mut painter = TerminalPainter::new();
        // Start with a real, selected frame so stale state exists to leak.
        let mut real = snapshot(
            "s1",
            1,
            2,
            2,
            vec![cell(" "), cell(" "), cell(" "), cell(" ")],
        );
        real.selection = Some(WireSelection::new((0, 0), (1, 1)));
        assert!(painter.update_snapshot(&real));
        assert_eq!((painter.columns(), painter.rows()), (2, 2));
        assert!(painter.has_selection());

        // columns/rows > 0 but no cells: treated as empty (no drawable grid),
        // and the reported grid/selection must not keep half the payload.
        let mut no_cells = snapshot("s1", 2, 80, 24, Vec::new());
        no_cells.selection = Some(WireSelection::new((0, 0), (0, 0)));
        assert!(painter.update_snapshot(&no_cells));
        assert!(painter.image().is_none());
        assert!(painter.background().is_none());
        assert!(painter.logical_size().is_none());
        assert_eq!(
            (painter.columns(), painter.rows()),
            (0, 0),
            "a payload without cells must not leak the declared grid"
        );
        assert!(
            !painter.has_selection(),
            "a stray selection on an empty grid must not enable Ctrl+C copy"
        );
        assert!(
            !painter.update_snapshot(&no_cells),
            "repeated empty capture is deduped"
        );

        // rows == 0 with cells present, and columns == 0 with rows > 0: both
        // empty, and columns()/rows() report 0x0 rather than a partial grid.
        let zero_rows = snapshot("s1", 3, 4, 0, vec![cell(" ")]);
        assert!(painter.update_snapshot(&zero_rows));
        assert_eq!((painter.columns(), painter.rows()), (0, 0));
        assert!(painter.image().is_none());
        let zero_columns = snapshot("s1", 4, 0, 2, vec![cell(" ")]);
        assert!(painter.update_snapshot(&zero_columns));
        assert_eq!((painter.columns(), painter.rows()), (0, 0));
        assert!(painter.image().is_none());

        // terminal_input_state follows the zeroed grid/selection for an empty
        // snapshot instead of keeping the previous 2x2 / selection.
        let projection = ShellProjection::from_value(serde_json::json!({
            "terminal_selection_active": false,
            "terminal_has_selection": false
        }))
        .unwrap();
        let state = terminal_input_state(&projection, &painter, true);
        assert_eq!(state.viewport_rows, 0);
        assert!(!state.has_selection);

        // A real frame recovers afterwards even with the same frame id as the
        // last empty capture.
        let mut recovered = snapshot(
            "s1",
            4,
            2,
            2,
            vec![cell(" "), cell(" "), cell(" "), cell(" ")],
        );
        recovered.selection = Some(WireSelection::new((0, 0), (0, 0)));
        assert!(painter.update_snapshot(&recovered));
        assert_eq!((painter.columns(), painter.rows()), (2, 2));
        assert!(painter.has_selection());
        assert!(painter.image().is_some());
    }

    #[test]
    fn wide_chinese_cells_keep_grid_geometry_and_are_painted() {
        let mut painter = TerminalPainter::new();
        let mut cont = cell("");
        cont.wide_continuation = true;
        let mut snap = snapshot(
            "s1",
            31,
            4,
            1,
            vec![cell("中"), cont.clone(), cell("文"), cont],
        );
        snap.appearance = Some(Box::new(appearance(16.0)));
        snap.default_background = Some([0x10, 0x20, 0x30]);
        assert!(painter.update_snapshot(&snap));
        let (cw, ch) = painter.cell_size();
        let image = painter.image().unwrap();
        // A wide glyph still occupies exactly two cells: the bitmap is the
        // full declared grid, never widened or truncated by the CJK cells.
        assert_eq!(image.size(0).width.0, 4 * cw as i32);
        assert_eq!(image.size(0).height.0, ch as i32);
        assert_eq!((painter.columns(), painter.rows()), (4, 1));
        assert_eq!(painter.background(), Some(rgba(0x10, 0x20, 0x30)));

        // A blank 4x1 frame with the same appearance/background differs: the
        // graphemes and wide_continuation flags reached the renderer and the
        // CJK glyphs were actually rasterized.
        let mut blank = TerminalPainter::new();
        let mut blank_snap = snapshot(
            "s1",
            31,
            4,
            1,
            vec![cell(" "), cell(" "), cell(" "), cell(" ")],
        );
        blank_snap.appearance = Some(Box::new(appearance(16.0)));
        blank_snap.default_background = Some([0x10, 0x20, 0x30]);
        assert!(blank.update_snapshot(&blank_snap));
        let blank_image = blank.image().unwrap();
        let bytes = image.as_bytes(0).unwrap();
        let blank_bytes = blank_image.as_bytes(0).unwrap();
        assert_eq!(bytes.len(), blank_bytes.len());
        assert!(
            bytes
                .chunks_exact(4)
                .zip(blank_bytes.chunks_exact(4))
                .any(|(painted, blank)| painted != blank),
            "the wide CJK glyphs must paint pixels"
        );
        assert!(
            !painter.update_snapshot(&snap),
            "unchanged wide snapshot is deduped"
        );
    }

    #[test]
    fn short_wide_row_is_padded_and_missing_trailing_row_is_not_invented() {
        // columns = 4, rows = 2, but only two wide-lead cells arrive: row 0 is
        // blank-padded to 4 cells (no continuation flags), row 1 is missing.
        let mut painter = TerminalPainter::new();
        let short = snapshot("s1", 1, 4, 2, vec![cell("中"), cell("文")]);
        assert!(painter.update_snapshot(&short));
        let (cw, ch) = painter.cell_size();
        let image = painter.image().unwrap();
        assert_eq!(image.size(0).width.0, 4 * cw as i32);
        assert_eq!(
            image.size(0).height.0,
            ch as i32,
            "a missing trailing row is not invented"
        );
        // The declared grid is still reported as the Host sent it.
        assert_eq!((painter.columns(), painter.rows()), (4, 2));
        assert!(painter.logical_size().is_some());
        assert!(!painter.update_snapshot(&short));
    }

    #[test]
    fn cells_beyond_the_declared_grid_are_ignored_like_slint() {
        // columns = 2, rows = 1 but 4 cells arrive: only the first row's two
        // cells are rendered (Slint's render_wire_snapshot loops rows and
        // truncates each row to `cols`). The extra red cells must not appear.
        let mut painter = TerminalPainter::new();
        let mut extra = cell("X");
        extra.bg = CellColor::rgb(0xff, 0x00, 0x00);
        let snap = snapshot(
            "s1",
            2,
            2,
            1,
            vec![cell(" "), cell(" "), extra.clone(), extra],
        );
        assert!(painter.update_snapshot(&snap));
        let (cw, ch) = painter.cell_size();
        let image = painter.image().unwrap();
        assert_eq!(image.size(0).width.0, 2 * cw as i32);
        assert_eq!(image.size(0).height.0, ch as i32);
        let bytes = image.as_bytes(0).unwrap();
        assert!(
            bytes
                .chunks_exact(4)
                .all(|pixel| pixel != &bgra(0xff, 0x00, 0x00)),
            "cells beyond columns*rows must not be painted"
        );
        assert_eq!((painter.columns(), painter.rows()), (2, 1));
    }

    #[test]
    fn projection_maps_host_stripe_buttons_into_six_slot_panel_layout() {
        use crate::view::{DockPanel, DockSlot};

        // Real Host shape: `layout.stripe_buttons[]` carries every dockable
        // panel's Host-assigned slot and active flag. Here Sessions was moved
        // to RightTop (active there, replacing Tunnels) and Quick Commands
        // stays active at RightBottom. `local` is not a main-shell panel.
        let projection = ShellProjection::from_value(serde_json::json!({
            "sessions_visible": true,
            "commands_visible": true,
            "layout": {
                "stripe_buttons": [
                    {"panel_id": "sessions", "slot": "right_top", "icon": "sessions", "label": "Sessions", "active": true},
                    {"panel_id": "sftp", "slot": "bottom_left", "icon": "sftp", "label": "SFTP", "active": false},
                    {"panel_id": "transfers", "slot": "bottom_right", "icon": "transfers", "label": "Transfers", "active": false},
                    {"panel_id": "tunnels", "slot": "right_top", "icon": "tunnels", "label": "Tunnels", "active": false},
                    {"panel_id": "quick_commands", "slot": "right_bottom", "icon": "commands", "label": "Quick Commands", "active": true},
                    {"panel_id": "local", "slot": "left_top", "icon": "sftp", "label": "Local", "active": false}
                ]
            }
        }))
        .expect("projection with stripe buttons decodes");
        let state = state_from_projection(&projection, &crate::view::ShellState::default());
        assert_eq!(
            state.panel_slots.len(),
            5,
            "local is not a main-shell panel"
        );
        assert_eq!(state.panel_slot(DockPanel::Sessions), DockSlot::RightTop);
        assert_eq!(state.panel_slot(DockPanel::Tunnels), DockSlot::RightTop);
        assert_eq!(
            state.panel_slot(DockPanel::QuickCommands),
            DockSlot::RightBottom
        );
        assert_eq!(state.panel_slot(DockPanel::Sftp), DockSlot::BottomLeft);
        assert_eq!(
            state.panel_slot(DockPanel::Transfers),
            DockSlot::BottomRight
        );
        assert!(state.panel_active(DockPanel::Sessions));
        assert!(!state.panel_active(DockPanel::Tunnels));
        assert!(state.panel_active(DockPanel::QuickCommands));
        assert!(!state.panel_active(DockPanel::Sftp));
        // The resolved layout follows the Host slots: Sessions renders in the
        // right column (not left), Tunnels is inactive in the shared slot.
        let layout = state.layout();
        assert_eq!(layout.left_top, None);
        assert_eq!(layout.left_bottom, None);
        assert_eq!(layout.right_top, Some(DockPanel::Sessions));
        assert_eq!(layout.right_bottom, Some(DockPanel::QuickCommands));
        assert_eq!(
            layout.right_panels(),
            vec![DockPanel::Sessions, DockPanel::QuickCommands]
        );
        assert_eq!(layout.left_panels(), Vec::<DockPanel>::new());
        assert_eq!(layout.bottom_panels(), Vec::<DockPanel>::new());
        assert!(layout.right_open() && !layout.left_open() && !layout.bottom_open());
        assert!(state.panel_visible(DockPanel::Sessions));
        assert!(!state.panel_visible(DockPanel::Tunnels));

        // A projection with no stripe buttons (legacy/empty) leaves
        // `panel_slots` empty so the fixed-slot fallback stays in charge, even
        // if the previous state came from a Host six-slot projection.
        let legacy = ShellProjection::from_value(serde_json::json!({
            "sessions_visible": true,
            "tunnels_visible": true,
            "commands_visible": true
        }))
        .expect("legacy projection decodes");
        let state = state_from_projection(&legacy, &state);
        assert!(state.panel_slots.is_empty());
        let layout = state.layout();
        assert_eq!(layout.left_top, Some(DockPanel::Sessions));
        assert_eq!(layout.right_top, Some(DockPanel::Tunnels));
        assert_eq!(layout.right_bottom, Some(DockPanel::QuickCommands));

        // Unknown slot spellings / panel ids are skipped, never guessed.
        let unknown = ShellProjection::from_value(serde_json::json!({
            "layout": {
                "stripe_buttons": [
                    {"panel_id": "sessions", "slot": "middle_nowhere", "active": true},
                    {"panel_id": "mystery", "slot": "left_top", "active": true},
                    {"panel_id": "tunnels", "slot": "left-top", "active": true}
                ]
            }
        }))
        .expect("unknown entries still decode");
        let state = state_from_projection(&unknown, &crate::view::ShellState::default());
        assert_eq!(
            state.panel_slots.len(),
            1,
            "hyphenated slot spelling is accepted"
        );
        assert_eq!(state.panel_slot(DockPanel::Tunnels), DockSlot::LeftTop);
    }

    /// `state_from_projection` must feed the D40 SFTP / Transfers dock panels
    /// (and their sub-dialog material) from the real wire fields; a default
    /// projection yields empty, unavailable view models rather than fake rows.
    #[test]
    fn projection_maps_sftp_local_transfers_and_subdialogs_into_shell_state() {
        let projection: ShellProjection = serde_json::from_str(r#"{
            "sftp_visible": true,
            "transfers_visible": true,
            "sftp_available": true,
            "sftp_path_text": "/srv/app",
            "sftp_listing_kind_text": "rows",
            "sftp_session_status_kind_text": "ready",
            "sftp_session_status_session_key_text": "sess-1",
            "sftp_rows": [
                {"name": "..", "path_text": "/srv", "is_dir": true, "is_parent": true},
                {"name": "readme.md", "path_text": "/srv/app/readme.md", "size_text": "1.2 KB", "selected": true}
            ],
            "sftp_crumbs": [{"label": "/", "path": "/"}, {"label": "app", "path": "/srv/app"}],
            "sftp_selected_index": 1,
            "sftp_selected_count": 1,
            "sftp_selected_name_text": "readme.md",
            "sftp_item_count": 1,
            "sftp_sort_column_text": "name",
            "sftp_sort_ascending": true,
            "local_path_text": "C:\\work",
            "local_rows": [
                {"name": "..", "path_text": "C:\\", "is_dir": true, "is_parent": true},
                {"name": "notes.txt", "path_text": "C:\\work\\notes.txt", "selected": true}
            ],
            "local_item_count": 1,
            "local_selected_count": 1,
            "local_selected_name_text": "notes.txt",
            "local_sort_column_text": "name",
            "local_sort_ascending": true,
            "sftp_conflict_visible": true,
            "sftp_conflict_source_text": "C:\\work",
            "sftp_conflict_destination_text": "/srv/app",
            "sftp_conflict_count": 1,
            "sftp_conflict_paths_text": "/srv/app/notes.txt",
            "sftp_properties_visible": true,
            "sftp_properties_name_text": "readme.md",
            "sftp_chmod_visible": false,
            "transfer_total_count": 2,
            "transfer_active_count": 1,
            "transfer_completed_count": 1,
            "transfer_queue_empty": false,
            "transfer_rows": [
                {"id": "t-1", "direction_id": "upload", "file_name_text": "notes.txt", "status_id": "running", "progress_text": "40%", "progress_percent": 40, "can_pause": true, "can_cancel": true, "can_remove": true, "is_active": true},
                {"id": "t-2", "direction_id": "download", "file_name_text": "readme.md", "status_id": "completed", "progress_text": "100%", "progress_percent": 100, "can_remove": true, "is_completed": true}
            ]
        }"#)
        .expect("sftp/transfers projection decodes");

        let state = state_from_projection(&projection, &crate::view::ShellState::default());
        // Dock visibility comes from the Host `*_visible` flags.
        assert!(state.docks.sftp);
        assert!(state.docks.transfers);
        let layout = state.layout();
        assert_eq!(layout.bottom_left, Some(DockPanel::Sftp));
        assert_eq!(layout.bottom_right, Some(DockPanel::Transfers));
        assert_eq!(
            layout.bottom_panels(),
            vec![DockPanel::Sftp, DockPanel::Transfers]
        );

        // SFTP workspace + local pane.
        assert!(state.sftp.available);
        assert_eq!(state.sftp.path_text, "/srv/app");
        assert_eq!(state.sftp.rows.len(), 2);
        assert_eq!(state.sftp.rows[1].name, "readme.md");
        assert!(state.sftp.rows[1].selected);
        assert_eq!(state.sftp.crumbs[1].path, "/srv/app");
        assert_eq!(state.sftp.selected_index, 1);
        assert_eq!(state.sftp.selected_count, 1);
        assert_eq!(state.sftp.selected_name_text, "readme.md");
        assert_eq!(state.sftp.item_count, 1);
        assert_eq!(state.sftp.local.path_text, "C:\\work");
        assert_eq!(state.sftp.local.rows[1].name, "notes.txt");
        assert_eq!(state.sftp.local.selected_count, 1);
        assert_eq!(state.sftp.local.selected_name_text, "notes.txt");
        assert_eq!(state.sftp.session_status_kind_text, "ready");
        assert_eq!(state.sftp.session_status_session_key_text, "sess-1");
        // Sub-dialog projection.
        assert!(state.sftp.conflict.visible);
        assert_eq!(state.sftp.conflict.count, 1);
        assert_eq!(state.sftp.conflict.paths, vec!["/srv/app/notes.txt"]);
        assert!(state.sftp.properties.visible);
        assert_eq!(state.sftp.properties.name_text, "readme.md");
        assert!(!state.sftp.chmod.visible);
        assert!(state.sftp.subdialog_visible());

        // Transfers queue.
        assert_eq!(state.transfers.rows.len(), 2);
        assert_eq!(state.transfers.rows[0].id, "t-1");
        assert_eq!(state.transfers.rows[0].progress_percent, 40);
        assert!(state.transfers.rows[0].can_pause);
        assert_eq!(state.transfers.total_count, 2);
        assert_eq!(state.transfers.active_count, 1);
        assert_eq!(state.transfers.completed_count, 1);
        assert!(!state.transfers.is_empty());
        assert_ne!(state.transfers.summary_text(), "暂无传输任务");

        // A projection without any SFTP/transfer slice resets the view models
        // to empty/unavailable: never stale rows from the previous snapshot.
        let empty = ShellProjection::from_value(serde_json::json!({"sftp_visible": false}))
            .expect("empty projection decodes");
        let state = state_from_projection(&empty, &state);
        assert!(!state.sftp.available);
        assert!(state.sftp.rows.is_empty());
        assert!(state.sftp.local.rows.is_empty());
        assert!(!state.sftp.subdialog_visible());
        assert!(state.transfers.rows.is_empty());
        assert_eq!(state.transfers.total_count, 0);
        assert!(!state.panel_visible(DockPanel::Sftp));
        assert!(!state.panel_visible(DockPanel::Transfers));
    }

    /// Phase 12: `state_from_projection` maps every Host `folder_editor_*`
    /// field into `ShellState::folder_editor`. The Host projects the row
    /// slices even while the modal is hidden, so they are mirrored regardless
    /// of `folder_editor_visible` (the view gates every render / key / input
    /// path on that flag) and cleared by a projection that omits them.
    #[test]
    fn folder_editor_projection_maps_rows_and_keeps_hidden_rows_in_the_mirror() {
        let hidden = ShellProjection::from_value(serde_json::json!({
            "folder_editor_visible": false,
            "folder_editor_name_text": "Prod",
            "folder_editor_path_text": "Root / Prod",
            "folder_editor_status_text": "Editing defaults for `Prod`.",
            "folder_editor_status_kind_text": "folder-defaults-editing",
            "folder_editor_status_param_1_text": "Prod",
            "folder_editor_status_param_2_text": "",
            "folder_editor_appearance_fields": [{
                "key": "appearance.color_scheme",
                "label": "Color scheme",
                "hint": "Named theme (built-in or user)",
                "kind": "choice",
                "state": "inherit",
                "value": "gTerm Default",
                "source_kind": "builtin",
                "source_param": "",
                "options": ["gTerm Default"],
                "selected": 0,
                "swatches": [[1, 2, 3]]
            }]
        }))
        .expect("hidden folder editor projection decodes");
        let state = state_from_projection(&hidden, &crate::view::ShellState::default());
        assert!(!state.folder_editor.visible, "visibility is Host-owned");
        assert_eq!(state.folder_editor.name_text, "Prod");
        assert_eq!(state.folder_editor.path_text, "Root / Prod");
        assert_eq!(
            state.folder_editor.appearance_fields.len(),
            1,
            "Host rows are mirrored even while the modal is hidden"
        );
        assert_eq!(
            state.folder_editor.appearance_fields[0].key,
            "appearance.color_scheme"
        );
        assert_eq!(state.folder_editor.appearance_fields[0].selected, 0);
        assert_eq!(
            state.folder_editor.appearance_fields[0].swatches,
            [[1, 2, 3]]
        );
        assert!(state.folder_editor.terminal_fields.is_empty());
        assert!(state.folder_editor.logging_fields.is_empty());
        assert_eq!(
            state.folder_editor.status_kind_text,
            "folder-defaults-editing"
        );
        assert_eq!(state.folder_editor.status_param_1_text, "Prod");

        let projection = ShellProjection::from_value(serde_json::json!({
            "folder_editor_visible": true,
            "folder_editor_name_text": "Ops",
            "folder_editor_path_text": "Root / Ops",
            "folder_editor_status_text": "",
            "folder_editor_status_kind_text": "folder-defaults-reset",
            "folder_editor_status_param_1_text": "",
            "folder_editor_status_param_2_text": "",
            "folder_editor_appearance_fields": [
                {"key": "appearance.font_size", "kind": "number", "state": "explicit", "value": "15"}
            ],
            "folder_editor_terminal_fields": [
                {"key": "terminal.scrollback_lines", "kind": "number", "state": "inherit", "value": "1000", "source_kind": "global"}
            ],
            "folder_editor_logging_fields": [
                {"key": "logging.enabled", "kind": "toggle", "state": "inherit", "value": "on"},
                {"key": "logging.format", "kind": "choice", "state": "inherit", "value": "raw", "options": ["raw", "sanitized"], "selected": 0},
                {"key": "logging.directory", "kind": "text", "state": "explicit", "value": "D:\\logs"}
            ]
        }))
        .expect("visible folder editor projection decodes");
        let state = state_from_projection(&projection, &state);
        assert!(state.folder_editor.visible);
        assert_eq!(state.folder_editor.name_text, "Ops");
        assert_eq!(state.folder_editor.path_text, "Root / Ops");
        assert_eq!(state.folder_editor.appearance_fields.len(), 1);
        assert_eq!(state.folder_editor.terminal_fields.len(), 1);
        assert_eq!(state.folder_editor.logging_fields.len(), 3);
        assert_eq!(
            state.folder_editor.appearance_fields[0].key,
            "appearance.font_size"
        );
        assert_eq!(state.folder_editor.appearance_fields[0].value, "15");
        assert_eq!(state.folder_editor.terminal_fields[0].value, "1000");
        assert_eq!(state.folder_editor.terminal_fields[0].source_kind, "global");
        assert_eq!(state.folder_editor.logging_fields[1].options.len(), 2);
        assert_eq!(state.folder_editor.logging_fields[1].selected, 0);
        assert_eq!(state.folder_editor.logging_fields[2].value, "D:\\logs");
        assert_eq!(
            state.folder_editor.status_kind_text,
            "folder-defaults-reset"
        );

        // A later projection without any folder_editor_* fields clears the
        // mirror; stale rows never survive.
        let gone = ShellProjection::from_value(serde_json::json!({})).unwrap();
        let state = state_from_projection(&gone, &state);
        assert!(!state.folder_editor.visible);
        assert!(state.folder_editor.appearance_fields.is_empty());
        assert!(state.folder_editor.terminal_fields.is_empty());
        assert!(state.folder_editor.logging_fields.is_empty());
        assert!(state.folder_editor.name_text.is_empty());
        assert!(state.folder_editor.status_kind_text.is_empty());
    }

    /// New-folder mode flag: `folder_editor_is_new` maps 1:1 from the Host
    /// projection and is cleared together with the rest of the mirror.
    #[test]
    fn folder_editor_new_mode_flag_maps_from_projection() {
        let projection = ShellProjection::from_value(serde_json::json!({
            "folder_editor_visible": true,
            "folder_editor_is_new": true,
            "folder_editor_path_text": "Root / Ops"
        }))
        .expect("new folder editor projection decodes");
        let state = state_from_projection(&projection, &crate::view::ShellState::default());
        assert!(state.folder_editor.visible);
        assert!(state.folder_editor.is_new);
        assert_eq!(state.folder_editor.path_text, "Root / Ops");
        let gone = ShellProjection::from_value(serde_json::json!({})).unwrap();
        let state = state_from_projection(&gone, &state);
        assert!(!state.folder_editor.visible);
        assert!(!state.folder_editor.is_new);
    }

    /// Phase 13: `state_from_projection` maps every Host `host_keys_*` /
    /// `hosts_*` field into `ShellState::known_hosts`. Groups/entries and the
    /// sub-dialog drafts are mirrored even while the modal is hidden (the view
    /// gates every render/key/input path on `visible`), and a projection that
    /// omits those fields resets the mirror — stale rows never survive.
    #[test]
    fn known_hosts_projection_maps_groups_entries_subdialogs_and_hidden_rows() {
        let hidden = ShellProjection::from_value(serde_json::json!({
            "host_keys_modal_visible": false,
            "host_keys_groups": [
                {"host": "alpha.example", "port": 22, "entries": [
                    {"algorithm": "ssh-ed25519", "fingerprint": "SHA256:aaa111", "key_line": ""},
                    {"algorithm": "ssh-rsa", "fingerprint": "SHA256:bbb222", "key_line": ""}
                ]},
                {"host": "beta.example", "port": 2222, "entries": [
                    {"algorithm": "ssh-ed25519", "fingerprint": "SHA256:ccc333", "key_line": ""}
                ]}
            ],
            "host_keys_selected_group": 1,
            "host_keys_selected_entry": 0,
            "host_keys_key_count": 3,
            "host_keys_details_text": "Host: beta.example",
            "host_keys_detail_host_text": "beta.example",
            "host_keys_detail_port_text": "2222",
            "host_keys_detail_algorithm_text": "ssh-ed25519",
            "host_keys_detail_fingerprint_text": "SHA256:ccc333",
            "host_keys_detail_path_text": "C:/cfg/known_hosts.toml",
            "host_keys_path_text": "C:/cfg/known_hosts.toml",
            "host_keys_status_text": "Selected host key beta.example:2222 (ssh-ed25519).",
            "host_keys_status_kind_text": "host-key-selected",
            "host_keys_status_param_1_text": "beta.example:2222",
            "host_keys_status_param_2_text": "ssh-ed25519",
            "host_keys_import_visible": true,
            "host_keys_import_text": "legacy",
            "hosts_add_visible": true,
            "hosts_add_text": "delta.example:22 ssh-ed25519 AAAA",
            "hosts_add_error_text": "Paste a host key entry first.",
            "hosts_add_edit_mode": true,
            "hosts_import_path_text": "C:/tmp/known_hosts",
            "hosts_import_error_text": "Import failed: bad",
            "hosts_export_visible": true,
            "hosts_export_path_text": "C:/tmp/export.txt",
            "hosts_export_error_text": "Export failed: denied"
        }))
        .expect("hidden known hosts projection decodes");
        let state = state_from_projection(&hidden, &crate::view::ShellState::default());
        assert!(!state.known_hosts.visible, "visibility is Host-owned");
        assert_eq!(state.known_hosts.groups.len(), 2);
        assert_eq!(state.known_hosts.groups[0].entries.len(), 2);
        assert_eq!(state.known_hosts.groups[0].entries[1].algorithm, "ssh-rsa");
        assert_eq!(state.known_hosts.groups[1].label(), "beta.example:2222");
        assert_eq!(
            state.known_hosts.groups[1].entries[0].fingerprint,
            "SHA256:ccc333"
        );
        assert_eq!(state.known_hosts.selected_group, 1);
        assert_eq!(state.known_hosts.selected_entry, 0);
        assert_eq!(state.known_hosts.key_count, 3);
        assert_eq!(state.known_hosts.detail_host_text, "beta.example");
        assert_eq!(state.known_hosts.detail_port_text, "2222");
        assert_eq!(state.known_hosts.detail_fingerprint_text, "SHA256:ccc333");
        assert_eq!(
            state.known_hosts.detail_path_text,
            "C:/cfg/known_hosts.toml"
        );
        assert_eq!(state.known_hosts.path_text, "C:/cfg/known_hosts.toml");
        assert_eq!(state.known_hosts.status_kind_text, "host-key-selected");
        assert_eq!(state.known_hosts.status_param_1_text, "beta.example:2222");
        assert_eq!(state.known_hosts.status_param_2_text, "ssh-ed25519");
        assert!(state.known_hosts.add_visible);
        assert!(state.known_hosts.add_edit_mode);
        assert_eq!(
            state.known_hosts.add_text,
            "delta.example:22 ssh-ed25519 AAAA"
        );
        assert_eq!(
            state.known_hosts.add_error_text,
            "Paste a host key entry first."
        );
        assert!(state.known_hosts.import_visible);
        assert_eq!(state.known_hosts.import_text, "legacy");
        assert_eq!(state.known_hosts.import_path_text, "C:/tmp/known_hosts");
        assert_eq!(state.known_hosts.import_error_text, "Import failed: bad");
        assert!(state.known_hosts.export_visible);
        assert_eq!(state.known_hosts.export_path_text, "C:/tmp/export.txt");
        assert_eq!(state.known_hosts.export_error_text, "Export failed: denied");

        let visible = ShellProjection::from_value(serde_json::json!({
            "host_keys_modal_visible": true,
            "host_keys_groups": [{
                "host": "gamma.example",
                "port": 2200,
                "entries": [{"algorithm": "ssh-ed25519", "fingerprint": "SHA256:ddd444", "key_line": ""}]
            }],
            "host_keys_selected_group": 0,
            "host_keys_selected_entry": 0,
            "host_keys_key_count": 1
        }))
        .expect("visible known hosts projection decodes");
        let state = state_from_projection(&visible, &state);
        assert!(state.known_hosts.visible);
        assert_eq!(state.known_hosts.groups.len(), 1);
        assert_eq!(state.known_hosts.groups[0].host, "gamma.example");
        assert_eq!(state.known_hosts.selected_index(), Some((0, 0)));
        assert_eq!(state.known_hosts.key_count, 1);
        // Sub-dialog flags / drafts / errors absent from this projection reset.
        assert!(!state.known_hosts.add_visible);
        assert_eq!(state.known_hosts.add_text, "");
        assert_eq!(state.known_hosts.add_error_text, "");
        assert!(!state.known_hosts.add_edit_mode);
        assert!(!state.known_hosts.import_visible);
        assert_eq!(state.known_hosts.import_path_text, "");
        assert_eq!(state.known_hosts.import_error_text, "");
        assert!(!state.known_hosts.export_visible);
        assert_eq!(state.known_hosts.export_path_text, "");
        assert_eq!(state.known_hosts.export_error_text, "");

        let gone = ShellProjection::from_value(serde_json::json!({})).unwrap();
        let state = state_from_projection(&gone, &state);
        assert!(!state.known_hosts.visible);
        assert!(state.known_hosts.groups.is_empty());
        assert_eq!(state.known_hosts.key_count, 0);
        assert!(state.known_hosts.selected_index().is_none());
        assert_eq!(state.known_hosts.status_kind_text, "");
    }

    /// Phase 14: `state_from_projection` maps every Host `proxies_*` field into
    /// `ShellState::proxies` (rows + editor draft + remove flags + status/test)
    /// even while hidden; the view gates every render/key/input path on
    /// `proxies.visible` and a later projection without them resets the mirror.
    #[test]
    fn proxies_projection_maps_rows_editor_remove_flags_and_hidden_resets() {
        let hidden = ShellProjection::from_value(serde_json::json!({
            "proxies_modal_visible": false,
            "proxies_editor_visible": true,
            "proxies_editor_error_text": "",
            "proxies_editor_session_seq": 4,
            "proxies_rows": [{
                "id": "p1",
                "name": "Corp",
                "protocol": "SOCKS5",
                "address": "proxy.corp:1080",
                "username": "alice",
                "password_stored": true,
                "dns_by_proxy": true,
                "used_by": "Prod",
                "selected": true
            }],
            "proxies_selected_index": 0,
            "proxies_summary_text": "1 profile(s) · 1 referenced by saved sessions",
            "proxies_status_text": "Editing proxy profile `Corp`.",
            "proxies_status_kind_text": "proxies-editing",
            "proxies_status_param_1_text": "Corp",
            "proxies_status_param_2_text": "",
            "proxies_test_result_text": "Test failed: connection refused",
            "proxies_remove_confirm_visible": false,
            "proxies_remove_blocked": false,
            "proxies_referencing_text": "",
            "proxies_editor_is_new": false,
            "proxies_editor_id_text": "p1",
            "proxies_editor_name_text": "Corp",
            "proxies_editor_protocol_index": 2,
            "proxies_editor_host_text": "proxy.corp",
            "proxies_editor_port_text": "1080",
            "proxies_editor_username_text": "alice",
            "proxies_editor_password_text": "",
            "proxies_editor_dns_by_proxy": true,
            "proxies_editor_password_stored": true,
            "proxies_editor_save_enabled": true,
            "proxies_test_in_flight": true
        }))
        .expect("hidden proxies projection decodes");
        let state = state_from_projection(&hidden, &crate::view::ShellState::default());
        assert!(!state.proxies.visible, "visibility is Host-owned");
        assert!(state.proxies.editor_visible);
        assert_eq!(state.proxies.rows.len(), 1);
        assert_eq!(state.proxies.rows[0].name, "Corp");
        assert_eq!(state.proxies.rows[0].address, "proxy.corp:1080");
        assert_eq!(state.proxies.rows[0].used_by, "Prod");
        assert!(state.proxies.rows[0].selected);
        assert_eq!(state.proxies.selected_index, 0);
        assert_eq!(state.proxies.selected_row_index(), Some(0));
        assert_eq!(state.proxies.status_kind_text, "proxies-editing");
        assert_eq!(
            state.proxies.test_result_text,
            "Test failed: connection refused"
        );
        assert_eq!(state.proxies.editor_session_seq, 4);
        assert_eq!(state.proxies.editor_name_text, "Corp");
        assert_eq!(state.proxies.editor_host_text, "proxy.corp");
        assert_eq!(state.proxies.editor_port_text, "1080");
        assert_eq!(state.proxies.editor_username_text, "alice");
        assert!(state.proxies.editor_dns_by_proxy);
        assert!(state.proxies.editor_password_stored);
        assert!(state.proxies.editor_save_enabled);
        assert!(state.proxies.test_in_flight);
        assert!(!state.proxies.remove_confirm_visible);
        assert!(!state.proxies.remove_blocked);
        assert_eq!(
            state.proxies.active_layer(),
            crate::view::proxies_dialog::ProxiesLayer::Hidden
        );

        let visible = ShellProjection::from_value(serde_json::json!({
            "proxies_modal_visible": true,
            "proxies_rows": [{
                "id": "p2",
                "name": "Dev",
                "protocol": "HTTP CONNECT",
                "address": "dev.example:8080",
                "username": "",
                "password_stored": false,
                "dns_by_proxy": false,
                "used_by": "",
                "selected": true
            }],
            "proxies_selected_index": 0,
            "proxies_remove_blocked": true,
            "proxies_referencing_text": "Prod, Staging"
        }))
        .expect("visible blocked proxies projection decodes");
        let state = state_from_projection(&visible, &state);
        assert!(state.proxies.visible);
        assert_eq!(state.proxies.rows.len(), 1);
        assert_eq!(state.proxies.rows[0].name, "Dev");
        assert!(state.proxies.remove_blocked);
        assert_eq!(state.proxies.referencing_text, "Prod, Staging");
        // Sub-layer flags absent from this projection reset.
        assert!(!state.proxies.editor_visible);
        assert!(!state.proxies.remove_confirm_visible);
        assert!(!state.proxies.test_in_flight);
        assert_eq!(state.proxies.editor_session_seq, 0);
        assert_eq!(state.proxies.editor_name_text, "");
        assert_eq!(state.proxies.test_result_text, "");
        assert_eq!(
            state.proxies.active_layer(),
            crate::view::proxies_dialog::ProxiesLayer::RemoveBlocked
        );

        let gone = ShellProjection::from_value(serde_json::json!({})).unwrap();
        let state = state_from_projection(&gone, &state);
        assert_eq!(state.proxies, crate::view::ProxiesView::default());
        assert!(!state.proxies.visible);
        assert!(state.proxies.rows.is_empty());
        assert_eq!(
            state.proxies.active_layer(),
            crate::view::proxies_dialog::ProxiesLayer::Hidden
        );
    }

    /// Phase 14: `state_from_projection` maps every Host `theme_manager_*` /
    /// `theme_editor_*` field into `ShellState::theme_manager` even while
    /// hidden; the view gates every render/key/input path on
    /// `theme_manager.visible` and a later projection without them resets it.
    #[test]
    fn theme_manager_projection_maps_rows_preview_editor_and_hidden_resets() {
        let hidden = ShellProjection::from_value(serde_json::json!({
            "theme_manager_visible": false,
            "theme_manager_rows": [{
                "id": "default",
                "name": "Default Dark",
                "swatches": [[1, 2, 3], [4, 5, 6], [7, 8, 9], [10, 11, 12], [13, 14, 15]],
                "builtin": true,
                "selected": false,
                "current": true
            }, {
                "id": "user-1",
                "name": "My Theme",
                "swatches": [[21, 22, 23]],
                "builtin": false,
                "selected": true,
                "current": false
            }],
            "theme_manager_selected_index": 1,
            "theme_manager_default_name_text": "Default Dark",
            "theme_manager_selected_is_default": false,
            "theme_manager_builtin_count": 1,
            "theme_manager_user_count": 1,
            "theme_manager_preview": {
                "width": 2,
                "height": 1,
                "cell_width": 8,
                "cell_height": 16,
                "rgba": [1, 2, 3, 255, 4, 5, 6, 255],
                "surface_background": {"red": 9, "green": 8, "blue": 7}
            },
            "theme_manager_preview_background": [16, 32, 48],
            "theme_manager_remove_confirm_visible": true,
            "theme_manager_remove_name_text": "My Theme",
            "theme_manager_remove_reference_count": 2,
            "theme_editor_open": true,
            "theme_editor_builtin": false,
            "theme_editor_id": "user-1",
            "theme_editor_name": "My Theme Draft",
            "theme_editor_foreground": "#aabbcc",
            "theme_editor_background": "#101010",
            "theme_editor_cursor": "#ffffff",
            "theme_editor_selection": "#334455",
            "theme_editor_ansi": ["#000000", "#010000"]
        }))
        .expect("hidden theme manager projection decodes");
        let state = state_from_projection(&hidden, &crate::view::ShellState::default());
        assert!(!state.theme_manager.visible, "visibility is Host-owned");
        assert_eq!(state.theme_manager.rows.len(), 2);
        assert_eq!(state.theme_manager.rows[0].id, "default");
        assert!(state.theme_manager.rows[0].builtin);
        assert!(state.theme_manager.rows[0].current);
        assert_eq!(state.theme_manager.rows[0].swatches.len(), 5);
        assert_eq!(state.theme_manager.rows[1].name, "My Theme");
        assert!(state.theme_manager.rows[1].selected);
        assert_eq!(state.theme_manager.selected_index, 1);
        assert_eq!(
            state
                .theme_manager
                .selected_row_ref()
                .map(|row| row.id.as_str()),
            Some("user-1")
        );
        assert_eq!(state.theme_manager.default_name_text, "Default Dark");
        assert!(!state.theme_manager.selected_is_default);
        assert_eq!(state.theme_manager.builtin_count, 1);
        assert_eq!(state.theme_manager.user_count, 1);
        let preview = state.theme_manager.preview.as_ref().expect("preview frame");
        assert_eq!(
            (
                preview.width,
                preview.height,
                preview.cell_width,
                preview.cell_height
            ),
            (2, 1, 8, 16)
        );
        assert_eq!(preview.rgba, vec![1, 2, 3, 255, 4, 5, 6, 255]);
        assert_eq!(state.theme_manager.preview_background, [16, 32, 48]);
        assert!(state.theme_manager.remove_confirm_visible);
        assert_eq!(state.theme_manager.remove_name_text, "My Theme");
        assert_eq!(state.theme_manager.remove_reference_count, 2);
        assert!(state.theme_manager.editor_open);
        assert!(!state.theme_manager.editor_builtin);
        assert_eq!(state.theme_manager.editor_id, "user-1");
        assert_eq!(state.theme_manager.editor_name, "My Theme Draft");
        assert_eq!(state.theme_manager.editor_foreground, "#aabbcc");
        assert_eq!(state.theme_manager.editor_background, "#101010");
        assert_eq!(state.theme_manager.editor_cursor, "#ffffff");
        assert_eq!(state.theme_manager.editor_selection, "#334455");
        assert_eq!(state.theme_manager.editor_ansi, vec!["#000000", "#010000"]);
        assert_eq!(
            crate::view::theme_manager_dialog::theme_manager_active_layer(&state.theme_manager),
            crate::view::theme_manager_dialog::ThemeManagerLayer::DeleteConfirm
        );

        let visible = ShellProjection::from_value(serde_json::json!({
            "theme_manager_visible": true,
            "theme_manager_rows": [{
                "id": "user-2",
                "name": "Second",
                "swatches": [],
                "builtin": false,
                "selected": true,
                "current": false
            }],
            "theme_manager_selected_index": 0,
            "theme_editor_open": true,
            "theme_editor_id": "user-2",
            "theme_editor_builtin": true
        }))
        .expect("visible theme editor projection decodes");
        let state = state_from_projection(&visible, &state);
        assert!(state.theme_manager.visible);
        assert_eq!(state.theme_manager.rows.len(), 1);
        assert_eq!(state.theme_manager.rows[0].id, "user-2");
        assert!(state.theme_manager.rows[0].swatches.is_empty());
        assert!(state.theme_manager.editor_open);
        assert!(state.theme_manager.editor_builtin);
        assert_eq!(state.theme_manager.editor_id, "user-2");
        // Sub-layer fields absent from this projection reset.
        assert!(state.theme_manager.preview.is_none());
        assert!(!state.theme_manager.remove_confirm_visible);
        assert_eq!(state.theme_manager.remove_name_text, "");
        assert_eq!(state.theme_manager.remove_reference_count, 0);
        assert_eq!(state.theme_manager.default_name_text, "");
        assert_eq!(state.theme_manager.editor_name, "");
        assert!(state.theme_manager.editor_ansi.is_empty());
        assert_eq!(
            crate::view::theme_manager_dialog::theme_manager_active_layer(&state.theme_manager),
            crate::view::theme_manager_dialog::ThemeManagerLayer::Editor
        );

        let gone = ShellProjection::from_value(serde_json::json!({})).unwrap();
        let state = state_from_projection(&gone, &state);
        assert_eq!(
            state.theme_manager,
            crate::view::ThemeManagerView::default()
        );
        assert!(!state.theme_manager.visible);
        assert!(state.theme_manager.rows.is_empty());
        assert!(state.theme_manager.preview.is_none());
        assert!(!state.theme_manager.editor_open);
    }

    /// Phase 15: `state_from_projection` maps all 48 Private Keys fields +
    /// `PrivateKeyRowData` rows into `ShellState::private_keys` even while the
    /// manager is hidden, and a later projection without them resets the
    /// view (hidden resets; visibility stays Host-owned).
    #[test]
    fn private_keys_projection_maps_manager_dialogs_and_hidden_resets() {
        let projection = ShellProjection::from_json(r#"{
            "private_keys_modal_visible": true,
            "private_keys_rows": [
                {"id":"k1","label":"Work","algorithm":"ssh-ed25519","fingerprint":"SHA256:a","passphrase_stored":true,"material_present":true,"used_by":"alpha","selected":true},
                {"id":"k2","label":"Home","algorithm":"ssh-rsa","fingerprint":"SHA256:b","passphrase_stored":false,"material_present":false,"used_by":"no saved session","selected":false}
            ],
            "private_keys_selected_index": 0,
            "private_keys_summary_text": "2 key(s) · 1 passphrase saved · 1 referenced by saved sessions",
            "private_keys_details_text": "Work key details",
            "private_keys_public_key_text": "ssh-ed25519 AAAAC3Nza work",
            "private_keys_test_result_text": "Parsed ssh-ed25519 key",
            "private_keys_status_text": "Selected managed key `Work`.",
            "private_keys_status_kind_text": "private-key-selected",
            "private_keys_status_param_1_text": "Work",
            "private_keys_status_param_2_text": "",
            "private_keys_remove_confirm_visible": true,
            "private_keys_deploy_confirm_visible": true,
            "private_keys_deploy_command_text": "append-authorized-key",
            "private_keys_deploy_summary_text": "Ready to deploy to alice@alpha:22.",
            "private_keys_remove_warning_text": "Confirm removal of `Work`.",
            "private_keys_import_label_text": "Import label",
            "private_keys_import_path_text": "C:/keys/id_ed25519",
            "private_keys_import_passphrase_text": "",
            "private_keys_remember_import_passphrase": true,
            "private_keys_import_enabled": true,
            "private_keys_passphrase_text": "",
            "private_keys_passphrase_stored": true,
            "private_keys_passphrase_manage_enabled": true,
            "keys_generate_visible": true,
            "keys_generate_result_visible": true,
            "keys_generate_algorithm_index": 1,
            "keys_generate_algorithm_options": ["ED25519", "RSA"],
            "keys_generate_label_text": "generated",
            "keys_generate_comment_text": "generated comment",
            "keys_generate_passphrase_text": "",
            "keys_generate_confirm_text": "",
            "keys_generate_error_text": "gen error",
            "keys_generate_public_key_text": "ssh-ed25519 AAAAgenerated",
            "keys_generate_fingerprint_text": "SHA256:generated",
            "keys_generate_result_label_text": "generated",
            "keys_import_visible": true,
            "keys_import_tab": 1,
            "keys_import_paste_text": "",
            "keys_import_error_text": "import error",
            "keys_export_visible": true,
            "keys_export_path_text": "C:/out.pub",
            "keys_export_public_key_text": "ssh-ed25519 AAAAC3Nza work",
            "keys_export_error_text": "export error",
            "keys_deploy_target_options": ["alice@alpha:22", "bob@beta:2222"],
            "keys_deploy_target_index": 1,
            "keys_deploy_key_label_text": "Work",
            "keys_deploy_error_text": "deploy error"
        }"#)
        .unwrap();
        let state = state_from_projection(&projection, &crate::view::ShellState::default());
        let view = &state.private_keys;
        assert!(view.private_keys_modal_visible);
        assert_eq!(view.private_keys_rows.len(), 2);
        assert_eq!(view.private_keys_rows[0].id, "k1");
        assert_eq!(view.private_keys_rows[0].label, "Work");
        assert_eq!(view.private_keys_rows[0].algorithm, "ssh-ed25519");
        assert_eq!(view.private_keys_rows[0].fingerprint, "SHA256:a");
        assert!(view.private_keys_rows[0].passphrase_stored);
        assert!(view.private_keys_rows[0].material_present);
        assert_eq!(view.private_keys_rows[0].used_by, "alpha");
        assert!(view.private_keys_rows[0].selected);
        assert_eq!(view.private_keys_rows[1].id, "k2");
        assert_eq!(view.private_keys_rows[1].used_by, "no saved session");
        assert!(!view.private_keys_rows[1].passphrase_stored);
        assert!(!view.private_keys_rows[1].material_present);
        assert_eq!(view.private_keys_selected_index, 0);
        assert_eq!(
            view.private_keys_summary_text,
            "2 key(s) · 1 passphrase saved · 1 referenced by saved sessions"
        );
        assert_eq!(view.private_keys_details_text, "Work key details");
        assert_eq!(
            view.private_keys_public_key_text,
            "ssh-ed25519 AAAAC3Nza work"
        );
        assert_eq!(view.private_keys_test_result_text, "Parsed ssh-ed25519 key");
        assert_eq!(
            view.private_keys_status_text,
            "Selected managed key `Work`."
        );
        assert_eq!(view.private_keys_status_kind_text, "private-key-selected");
        assert_eq!(view.private_keys_status_param_1_text, "Work");
        assert!(view.private_keys_remove_confirm_visible);
        assert!(view.private_keys_deploy_confirm_visible);
        assert_eq!(
            view.private_keys_deploy_command_text,
            "append-authorized-key"
        );
        assert_eq!(
            view.private_keys_deploy_summary_text,
            "Ready to deploy to alice@alpha:22."
        );
        assert_eq!(
            view.private_keys_remove_warning_text,
            "Confirm removal of `Work`."
        );
        assert_eq!(view.private_keys_import_label_text, "Import label");
        assert_eq!(view.private_keys_import_path_text, "C:/keys/id_ed25519");
        assert_eq!(view.private_keys_import_passphrase_text, "");
        assert!(view.private_keys_remember_import_passphrase);
        assert!(view.private_keys_import_enabled);
        assert_eq!(view.private_keys_passphrase_text, "");
        assert!(view.private_keys_passphrase_stored);
        assert!(view.private_keys_passphrase_manage_enabled);
        assert!(view.keys_generate_visible);
        assert!(view.keys_generate_result_visible);
        assert_eq!(view.keys_generate_algorithm_index, 1);
        assert_eq!(view.keys_generate_algorithm_options, vec!["ED25519", "RSA"]);
        assert_eq!(view.keys_generate_label_text, "generated");
        assert_eq!(view.keys_generate_comment_text, "generated comment");
        assert_eq!(view.keys_generate_passphrase_text, "");
        assert_eq!(view.keys_generate_confirm_text, "");
        assert_eq!(view.keys_generate_error_text, "gen error");
        assert_eq!(
            view.keys_generate_public_key_text,
            "ssh-ed25519 AAAAgenerated"
        );
        assert_eq!(view.keys_generate_fingerprint_text, "SHA256:generated");
        assert_eq!(view.keys_generate_result_label_text, "generated");
        assert!(view.keys_import_visible);
        assert_eq!(view.keys_import_tab, 1);
        assert_eq!(view.keys_import_paste_text, "");
        assert_eq!(view.keys_import_error_text, "import error");
        assert!(view.keys_export_visible);
        assert_eq!(view.keys_export_path_text, "C:/out.pub");
        assert_eq!(
            view.keys_export_public_key_text,
            "ssh-ed25519 AAAAC3Nza work"
        );
        assert_eq!(view.keys_export_error_text, "export error");
        assert_eq!(
            view.keys_deploy_target_options,
            vec!["alice@alpha:22", "bob@beta:2222"]
        );
        assert_eq!(view.keys_deploy_target_index, 1);
        assert_eq!(view.keys_deploy_key_label_text, "Work");
        assert_eq!(view.keys_deploy_error_text, "deploy error");
        // All flags set above: defensive precedence = RemoveConfirm.
        assert_eq!(
            view.active_layer(),
            crate::view::private_keys_dialog::PrivateKeysLayer::RemoveConfirm
        );

        // A later projection with only the manager flag maps the manager and
        // resets every absent dialog / flag field (no stale carry-over).
        let minimal = ShellProjection::from_value(serde_json::json!({
            "private_keys_modal_visible": true,
            "private_keys_rows": [
                {"id":"k9","label":"Only","algorithm":"ssh-ed25519","fingerprint":"SHA256:z","passphrase_stored":false,"material_present":true,"used_by":"no saved session","selected":true}
            ],
            "private_keys_selected_index": 0
        }))
        .unwrap();
        let state = state_from_projection(&minimal, &state);
        let view = &state.private_keys;
        assert!(view.private_keys_modal_visible);
        assert_eq!(view.private_keys_rows.len(), 1);
        assert_eq!(view.private_keys_rows[0].id, "k9");
        assert!(!view.private_keys_remove_confirm_visible);
        assert!(!view.private_keys_deploy_confirm_visible);
        assert_eq!(view.private_keys_deploy_command_text, "");
        assert_eq!(view.private_keys_remove_warning_text, "");
        assert_eq!(view.private_keys_import_label_text, "");
        assert_eq!(view.private_keys_public_key_text, "");
        assert_eq!(view.private_keys_test_result_text, "");
        assert!(!view.private_keys_passphrase_stored);
        assert!(!view.private_keys_passphrase_manage_enabled);
        assert!(!view.keys_generate_visible);
        assert!(!view.keys_generate_result_visible);
        assert_eq!(view.keys_generate_algorithm_index, 0);
        assert_eq!(view.keys_generate_public_key_text, "");
        assert!(view.keys_generate_algorithm_options.is_empty());
        assert!(!view.keys_import_visible);
        assert_eq!(view.keys_import_tab, 0);
        assert_eq!(view.keys_import_error_text, "");
        assert!(!view.keys_export_visible);
        assert_eq!(view.keys_export_path_text, "");
        assert_eq!(view.keys_export_public_key_text, "");
        assert!(!view.private_keys_remember_import_passphrase);
        assert!(!view.private_keys_import_enabled);
        assert!(view.keys_deploy_target_options.is_empty());
        assert_eq!(view.keys_deploy_target_index, 0);
        assert_eq!(view.keys_deploy_key_label_text, "");
        assert_eq!(view.keys_deploy_error_text, "");
        assert_eq!(
            view.active_layer(),
            crate::view::private_keys_dialog::PrivateKeysLayer::Manager
        );

        // Hidden projection ("{}") resets the view to default; the manager is
        // not visible and the layer is Hidden.
        let gone = ShellProjection::from_value(serde_json::json!({})).unwrap();
        let state = state_from_projection(&gone, &state);
        assert_eq!(state.private_keys, crate::view::PrivateKeysView::default());
        assert!(!state.private_keys.private_keys_modal_visible);
        assert!(state.private_keys.private_keys_rows.is_empty());
        assert_eq!(
            state.private_keys.active_layer(),
            crate::view::private_keys_dialog::PrivateKeysLayer::Hidden
        );
    }

    #[test]
    fn projection_maps_sync_input_group_notice_gates_tab_badge_and_leaf_rows() {
        use crate::view::{SyncInputView, SyncLeafRow};

        let projection = ShellProjection::from_value(serde_json::json!({
            "tabs": [
                {
                    "id": "tab-a",
                    "title": "edge-01",
                    "mode_text": "terminal",
                    "connected": true,
                    "active": true,
                    "sync_role_text": "sync"
                },
                {
                    "id": "tab-b",
                    "title": "edge-02",
                    "mode_text": "terminal",
                    "connected": true,
                    "active": false,
                    "sync_role_text": ""
                }
            ],
            "active_tab_id": "tab-a",
            "workspace_split": {
                "active": false,
                "leaves": [
                    {
                        "tab_id": "tab-a",
                        "mode_text": "terminal",
                        "sync_member": true,
                        "sync_eligible": true
                    },
                    {
                        "tab_id": "tab-b",
                        "mode_text": "terminal",
                        "sync_member": false,
                        "sync_eligible": true
                    }
                ]
            },
            "input_sync_active": true,
            "input_sync_mode_text": "group",
            "input_sync_target_count": 1,
            "input_sync_source_name_text": "",
            "input_sync_notice_kind_text": "control-broadcast",
            "input_sync_notice_param_text": "Ctrl+C",
            "terminal_sync_all_enabled": true,
            "terminal_sync_visible_enabled": true,
            "terminal_sync_stop_enabled": true
        }))
        .expect("sync projection decodes");
        let state = state_from_projection(&projection, &crate::view::ShellState::default());
        assert_eq!(
            state.sync_input,
            SyncInputView {
                active: true,
                mode_text: "group".to_owned(),
                target_count: 1,
                source_name_text: String::new(),
                notice_kind_text: "control-broadcast".to_owned(),
                notice_param_text: "Ctrl+C".to_owned(),
                terminal_all_enabled: true,
                terminal_visible_enabled: true,
                terminal_stop_enabled: true,
                leaves: vec![
                    SyncLeafRow {
                        tab_id: "tab-a".to_owned(),
                        sync_member: true,
                        sync_eligible: true,
                    },
                    SyncLeafRow {
                        tab_id: "tab-b".to_owned(),
                        sync_member: false,
                        sync_eligible: true,
                    },
                ],
            }
        );
        assert_eq!(state.tabs[0].sync_role_text, "sync");
        assert_eq!(state.tabs[1].sync_role_text, "");
        assert_eq!(state.sync_input.leaf("tab-a").unwrap().sync_member, true);
        assert_eq!(state.sync_input.leaf("tab-b").unwrap().sync_eligible, true);
        // The status chip / banner copy is built from the mapped projection:
        // a single other target in group mode, with the control-broadcast
        // notice and a member-focused banner.
        assert_eq!(
            crate::view::sync_input::status_chip_text(&state.sync_input),
            "同步 → 1 个目标"
        );
        assert_eq!(
            crate::view::sync_input::notice_text(&state.sync_input),
            "已向 1 个目标发送 Ctrl+C。"
        );
        assert!(crate::view::sync_input::banner_visible(&state.sync_input));
        assert_eq!(
            crate::view::sync_input::banner_warn_text(&state.sync_input),
            "Ctrl / Alt 提示"
        );

        // Host flips to paused: mode, member flag and pause/resume gates follow,
        // and the focus moving to a non-member hides the banner.
        let paused = ShellProjection::from_value(serde_json::json!({
            "tabs": [
                {
                    "id": "tab-a",
                    "title": "edge-01",
                    "mode_text": "terminal",
                    "connected": true,
                    "sync_role_text": "sync"
                },
                {
                    "id": "tab-b",
                    "title": "edge-02",
                    "mode_text": "terminal",
                    "connected": true,
                    "active": true,
                    "sync_role_text": ""
                }
            ],
            "active_tab_id": "tab-b",
            "input_sync_active": true,
            "input_sync_mode_text": "paused",
            "input_sync_target_count": 1,
            "terminal_sync_all_enabled": true,
            "terminal_sync_visible_enabled": false,
            "terminal_sync_stop_enabled": true
        }))
        .expect("paused sync projection decodes");
        let state = state_from_projection(&paused, &state);
        assert!(state.sync_input.is_paused());
        assert!(!state.sync_input.can_pause());
        assert!(state.sync_input.can_resume());
        assert_eq!(
            crate::view::sync_input::status_chip_text(&state.sync_input),
            "同步已暂停 → 1 个目标"
        );
        assert!(!crate::view::sync_input::banner_visible(&state.sync_input));
        assert_eq!(state.tabs[0].sync_role_text, "sync");
        assert_eq!(state.tabs[1].sync_role_text, "");

        // Empty projection resets the view to default; no stale chip/banner.
        let gone = ShellProjection::from_value(serde_json::json!({})).unwrap();
        let state = state_from_projection(&gone, &state);
        assert_eq!(state.sync_input, SyncInputView::default());
        assert!(state.tabs.is_empty());
        assert!(!crate::view::sync_input::chip_visible(&state.sync_input));
    }

    /// B1 split panes: `state_from_projection` maps the Host `workspace_split`
    /// projection into `ShellState::split` — leaves + per-leaf tabs + splitters
    /// + focus flags — and resets it to empty when the Host reports no split.
    #[test]
    fn projection_maps_real_split_leaves_tabs_splitters_focus_and_resets() {
        let projection = ShellProjection::from_value(serde_json::json!({
            "tabs": [
                {"id": "tab-a", "title": "alpha", "mode_text": "terminal", "connected": true, "active": true},
                {"id": "tab-b", "title": "beta", "mode_text": "terminal", "connected": true, "active": false},
                {"id": "tab-c", "title": "gamma", "mode_text": "terminal", "connected": false, "active": false}
            ],
            "active_tab_id": "tab-a",
            "workspace_split": {
                "active": true,
                "orientation_text": "horizontal",
                "ratio": 0.45,
                "focused_pane": 0,
                "pane_count": 2,
                "can_split": true,
                "can_close_pane": true,
                "leaves": [
                    {"pane_id": 0, "x": 0.0, "y": 0.0, "w": 0.45, "h": 1.0, "focused": true,
                     "tab_id": "tab-a", "title_text": "alpha", "mode_text": "terminal",
                     "sync_member": true, "sync_eligible": true,
                     "tabs": [
                         {"id": "tab-a", "title": "alpha", "mode_text": "terminal", "connected": true, "active": true, "sync_role_text": "sync"},
                         {"id": "tab-c", "title": "gamma", "mode_text": "terminal", "connected": false, "active": false}
                     ]},
                    {"pane_id": 1, "x": 0.45, "y": 0.0, "w": 0.55, "h": 1.0, "focused": false,
                     "tab_id": "tab-b", "title_text": "beta", "mode_text": "terminal",
                     "tabs": [
                         {"id": "tab-b", "title": "beta", "mode_text": "terminal", "connected": true, "active": true}
                     ]}
                ],
                "splitters": [
                    {"split_id": 9, "vertical": true, "x": 0.45, "y": 0.0, "w": 0.006, "h": 1.0,
                     "parent_x": 0.0, "parent_y": 0.0, "parent_w": 1.0, "parent_h": 1.0, "ratio": 0.45}
                ]
            }
        }))
        .expect("split projection decodes");
        let state = state_from_projection(&projection, &crate::view::ShellState::default());
        assert!(state.split.is_split());
        assert_eq!(state.split.pane_count, 2);
        assert_eq!(state.split.focused_pane, 0);
        assert_eq!(state.split.leaves.len(), 2);
        let focused = state.split.focused_leaf().expect("focused leaf");
        assert_eq!(focused.pane_id, 0);
        assert!(focused.focused);
        assert!(focused.sync_member && focused.sync_eligible);
        assert_eq!(focused.tab_rows().len(), 2);
        assert_eq!(focused.tab_rows()[0].sync_role_text, "sync");
        assert!(focused.tab_rows()[0].active);
        assert!(!focused.tab_rows()[1].active);
        let secondary = state.split.secondary_leaf().expect("secondary leaf");
        assert_eq!(secondary.pane_id, 1);
        assert_eq!(secondary.tab_rows()[0].id, "tab-b");
        assert_eq!(state.split.splitters.len(), 1);
        assert_eq!(state.split.splitters[0].split_id, 9);
        assert!(state.split.splitters[0].vertical);
        assert!((state.split.splitters[0].ratio - 0.45).abs() < 1e-6);
        // Move targets / close target derive from the mapped leaves.
        assert_eq!(
            state
                .split
                .move_to_pane_targets("tab-a")
                .iter()
                .map(|target| (target.ordinal, target.pane_id))
                .collect::<Vec<_>>(),
            vec![(1, 1)]
        );
        assert_eq!(state.split.close_pane_for_tab("tab-b"), Some(1));
        assert!(state.split.can_split_for_menu(true));
        assert!(state.split.can_close_pane_for_menu(true));
        assert!(!state.split.can_split_for_menu(false));
        assert!(!state.split.can_close_pane_for_menu(false));

        // A later projection without a split clears the split state (it is not
        // carried over from `previous`), so the single-pane layout returns.
        let gone = ShellProjection::from_value(serde_json::json!({
            "tabs": [{"id": "tab-a", "title": "alpha", "mode_text": "terminal", "active": true}],
            "active_tab_id": "tab-a"
        }))
        .expect("unsplit projection decodes");
        let cleared = state_from_projection(&gone, &state);
        assert!(!cleared.split.is_split());
        assert!(cleared.split.leaves.is_empty());
        assert!(cleared.split.splitters.is_empty());
        assert!(cleared.split.move_to_pane_targets("tab-a").is_empty());
        // The window-wide tabs still come from the projection.
        assert_eq!(cleared.tabs.len(), 1);

        // Host reports a split with only one laid-out leaf: not rendered as a
        // split, and the split tab-context entries use the leaf count.
        let partial = ShellProjection::from_value(serde_json::json!({
            "workspace_split": {
                "active": true, "pane_count": 2, "focused_pane": 0,
                "can_split": true, "can_close_pane": true,
                "leaves": [{"pane_id": 0, "focused": true, "tab_id": "tab-a",
                            "title_text": "alpha", "mode_text": "terminal"}]
            }
        }))
        .expect("partial split decodes");
        let partial_state = state_from_projection(&partial, &crate::view::ShellState::default());
        assert_eq!(partial_state.split.leaves.len(), 1);
        assert!(!partial_state.split.is_split());
        assert!(!partial_state.split.can_close_pane_for_menu(true));
    }

    #[test]
    fn projection_maps_connection_toolbar_and_tab_local_shell_fallback() {
        let projection = ShellProjection::from_value(serde_json::json!({
            "connection_toolbar_disconnect_enabled": true,
            "connection_toolbar_reconnect_enabled": false,
            "connection_toolbar_save_session_enabled": true,
            "connection_toolbar_encoding_enabled": true,
            "connection_toolbar_encoding_id": "gbk",
            "tabs": [
                {
                    "id": "t-fb",
                    "title": "edge-01",
                    "mode_text": "terminal",
                    "connected": false,
                    "connection_badge": "disconnected",
                    "local_shell_fallback": true,
                    "active": true
                },
                {
                    "id": "t-new",
                    "title": "New Tab",
                    "mode_text": "new",
                    "connected": false,
                    "connection_badge": "",
                    "local_shell_fallback": false,
                    "active": false
                }
            ],
            "active_tab_id": "t-fb"
        }))
        .expect("toolbar projection decodes");
        let state = state_from_projection(&projection, &crate::view::ShellState::default());
        assert!(state.connection_toolbar.disconnect_enabled);
        assert!(!state.connection_toolbar.reconnect_enabled);
        assert!(state.connection_toolbar.save_session_enabled);
        assert!(state.connection_toolbar.encoding_enabled);
        assert_eq!(state.connection_toolbar.encoding_id, "gbk");

        let fallback = &state.tabs[0];
        assert!(fallback.local_shell_fallback);
        assert_eq!(fallback.connection_badge, "disconnected");
        assert!(!fallback.connected);
        assert_eq!(fallback.title, "edge-01");
        let new_tab = &state.tabs[1];
        assert!(!new_tab.local_shell_fallback);
        assert_eq!(new_tab.mode, crate::view::TabMode::New);

        // A missing/empty encoding id falls back to the default contract id.
        let empty = ShellProjection::from_value(serde_json::json!({
            "connection_toolbar_encoding_id": ""
        }))
        .unwrap();
        let empty_state = state_from_projection(&empty, &crate::view::ShellState::default());
        assert_eq!(empty_state.connection_toolbar.encoding_id, "utf-8");
    }

    #[test]
    fn projection_maps_serial_advanced_fields_and_hides_non_serial() {
        let projection = ShellProjection::from_value(serde_json::json!({
            "serial_advanced_visible": true,
            "serial_dtr": true,
            "serial_rts": false,
            "serial_hex_display": true,
            "serial_hex_text": "TX 48 69\nRX 4F 4B",
            "serial_hex_send_newline_id": "crlf",
            "serial_advanced_error_text": "Odd hex digit count"
        }))
        .expect("serial projection decodes");
        let state = state_from_projection(&projection, &crate::view::ShellState::default());
        assert!(state.serial_advanced.visible);
        assert!(state.serial_advanced.dtr);
        assert!(!state.serial_advanced.rts);
        assert!(state.serial_advanced.hex_display);
        assert_eq!(state.serial_advanced.hex_text, "TX 48 69\nRX 4F 4B");
        assert_eq!(state.serial_advanced.hex_send_newline_id, "crlf");
        assert_eq!(state.serial_advanced.error_text, "Odd hex digit count");

        // Missing serial fields (older Host / non-serial protocol / local
        // fallback / SFTP) keep the strip hidden with honest empty defaults.
        let hidden =
            ShellProjection::from_value(serde_json::json!({})).expect("minimal projection decodes");
        let hidden_state = state_from_projection(&hidden, &crate::view::ShellState::default());
        assert_eq!(
            hidden_state.serial_advanced,
            crate::view::SerialAdvancedState::default()
        );
        assert!(!hidden_state.serial_advanced.visible);
        assert!(!hidden_state.serial_advanced.dtr);
        assert!(!hidden_state.serial_advanced.rts);
        assert!(!hidden_state.serial_advanced.hex_display);
        assert!(hidden_state.serial_advanced.hex_text.is_empty());
        assert_eq!(hidden_state.serial_advanced.hex_send_newline_id, "cr");
        assert!(hidden_state.serial_advanced.error_text.is_empty());

        // Empty newline id falls back to the default id; the strip can still
        // be visible while the HEX block is switched off.
        let serial_without_hex = ShellProjection::from_value(serde_json::json!({
            "serial_advanced_visible": true,
            "serial_hex_display": false,
            "serial_hex_send_newline_id": ""
        }))
        .expect("serial projection without hex block decodes");
        let no_hex_state =
            state_from_projection(&serial_without_hex, &crate::view::ShellState::default());
        assert!(no_hex_state.serial_advanced.visible);
        assert!(!no_hex_state.serial_advanced.hex_display);
        assert_eq!(no_hex_state.serial_advanced.hex_send_newline_id, "cr");
    }

    #[test]
    fn projection_maps_quick_connect_protocol_fields_and_text_echo_guard() {
        let projection = ShellProjection::from_value(serde_json::json!({
            "quick_connect_visible": true,
            "quick_connect_protocol": "serial",
            "quick_connect_fields": [
                {
                    "id": "port",
                    "label": "Port",
                    "value": "COM3",
                    "kind": "text",
                    "placeholder": "COM1",
                    "options": []
                },
                {
                    "id": "local_echo",
                    "label": "Local echo",
                    "value": "yes",
                    "kind": "choice",
                    "placeholder": "",
                    "options": [
                        {"id": "yes", "label": "Yes"},
                        {"id": "no", "label": "No"}
                    ]
                }
            ]
        }))
        .expect("quick connect form projection decodes");
        let state = state_from_projection(&projection, &crate::view::ShellState::default());
        assert_eq!(state.quick_connect.protocol_id(), "serial");
        assert_eq!(state.quick_connect.fields.len(), 2);
        assert_eq!(state.quick_connect.fields[0].id, "port");
        assert_eq!(state.quick_connect.fields[0].placeholder, "COM1");
        assert_eq!(state.quick_connect.fields[1].id, "local_echo");
        assert!(state.quick_connect.fields[1].is_choice());
        assert_eq!(state.quick_connect.fields[1].options.len(), 2);
        assert_eq!(state.quick_connect.fields[1].options[1].id, "no");
        assert_eq!(
            state.quick_connect.focus,
            Some(crate::view::QuickConnectFocus::Field("port".to_owned()))
        );

        // Local typing sets a pending echo; a stale Host projection keeps the
        // local text, and the matching echo confirms + clears the guard.
        let mut previous = state;
        assert!(
            previous.apply_local(&crate::view::ShellAction::QuickConnectField {
                field_id: "port".to_owned(),
                value: "COM4".to_owned(),
            })
        );
        assert_eq!(
            previous
                .quick_connect
                .pending_fields
                .get("port")
                .map(|pending| pending.value.as_str()),
            Some("COM4")
        );
        let stale = ShellProjection::from_value(serde_json::json!({
            "quick_connect_visible": true,
            "quick_connect_protocol": "serial",
            "quick_connect_fields": [
                {"id": "port", "label": "Port", "value": "COM3", "kind": "text", "placeholder": "COM1", "options": []},
                {"id": "local_echo", "label": "Local echo", "value": "yes", "kind": "choice", "placeholder": "", "options": [{"id": "yes", "label": "Yes"}, {"id": "no", "label": "No"}]}
            ]
        }))
        .unwrap();
        let next = state_from_projection(&stale, &previous);
        assert_eq!(next.quick_connect.fields[0].value, "COM4");
        assert_eq!(
            next.quick_connect
                .pending_fields
                .get("port")
                .map(|pending| pending.value.as_str()),
            Some("COM4")
        );
        let confirmed = ShellProjection::from_value(serde_json::json!({
            "quick_connect_visible": true,
            "quick_connect_protocol": "serial",
            "quick_connect_fields": [
                {"id": "port", "label": "Port", "value": "COM4", "kind": "text", "placeholder": "COM1", "options": []},
                {"id": "local_echo", "label": "Local echo", "value": "yes", "kind": "choice", "placeholder": "", "options": [{"id": "yes", "label": "Yes"}, {"id": "no", "label": "No"}]}
            ]
        }))
        .unwrap();
        let confirmed_state = state_from_projection(&confirmed, &next);
        assert_eq!(confirmed_state.quick_connect.fields[0].value, "COM4");
        assert!(!confirmed_state.quick_connect.has_pending_fields());

        // Protocol switch is Host-authoritative: fields are replaced and focus
        // falls back to the first text field of the new protocol.
        let switched = ShellProjection::from_value(serde_json::json!({
            "quick_connect_visible": true,
            "quick_connect_protocol": "ssh",
            "quick_connect_fields": [
                {"id": "host", "label": "Host", "value": "", "kind": "text", "placeholder": "example.com", "options": []},
                {"id": "encoding", "label": "Encoding", "value": "utf-8", "kind": "choice", "placeholder": "", "options": [{"id": "utf-8", "label": "UTF-8"}, {"id": "gbk", "label": "GBK"}]}
            ]
        }))
        .unwrap();
        let switched_state = state_from_projection(&switched, &confirmed_state);
        assert_eq!(switched_state.quick_connect.protocol_id(), "ssh");
        assert_eq!(switched_state.quick_connect.fields.len(), 2);
        assert_eq!(switched_state.quick_connect.fields[0].id, "host");
        assert_eq!(
            switched_state.quick_connect.focus,
            Some(crate::view::QuickConnectFocus::Field("host".to_owned()))
        );
    }

    #[test]
    fn quick_connect_host_error_projection_forces_host_and_drops_pending_echo() {
        let base = ShellProjection::from_value(serde_json::json!({
            "quick_connect_visible": true,
            "quick_connect_protocol": "serial",
            "quick_connect_fields": [
                {"id": "port", "label": "Port", "value": "COM3", "kind": "text", "placeholder": "COM1", "options": []}
            ]
        }))
        .unwrap();
        let mut previous = state_from_projection(&base, &crate::view::ShellState::default());
        assert!(
            previous.apply_local(&crate::view::ShellAction::QuickConnectField {
                field_id: "port".to_owned(),
                value: "COM4".to_owned(),
            })
        );
        assert!(previous.quick_connect.has_pending_fields());
        let rejected = ShellProjection::from_value(serde_json::json!({
            "quick_connect_visible": true,
            "quick_connect_protocol": "serial",
            "quick_connect_error_text": "Invalid serial settings: serial port must not be empty",
            "quick_connect_fields": [
                {"id": "port", "label": "Port", "value": "COM3", "kind": "text", "placeholder": "COM1", "options": []}
            ]
        }))
        .unwrap();
        let next = state_from_projection(&rejected, &previous);
        assert_eq!(next.quick_connect.field("port").unwrap().value, "COM3");
        assert!(!next.quick_connect.has_pending_fields());
        assert_eq!(
            next.quick_connect.error.as_deref(),
            Some("Invalid serial settings: serial port must not be empty")
        );
    }

    #[test]
    fn shared_snapshot_updates_share_the_arc_and_cache_links_until_cleared() {
        let mut painter = TerminalPainter::new();
        let text = "http://x";
        let cells = text.chars().map(|ch| cell(&ch.to_string())).collect();
        let mut snap = snapshot("s1", 7, u16::try_from(text.len()).unwrap(), 1, cells);
        snap.cursor = Some((2, 0));
        let shared = Arc::new(snap);

        assert!(painter.update_shared_snapshot(&shared));
        let cached = painter
            .cached_snapshot
            .as_ref()
            .expect("the repaint cached the snapshot");
        assert!(Arc::ptr_eq(cached, &shared));
        assert!(painter
            .shared_snapshot()
            .is_some_and(|cached| Arc::ptr_eq(&cached, &shared)));
        let links = painter.links();
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].url, text);
        assert_eq!(
            (links[0].row, links[0].start_col, links[0].end_col),
            (0, 0, 7)
        );
        assert_eq!(painter.cursor(), Some((2, 0)));

        // A deduped snapshot neither repaints nor replaces the shared cache/links.
        let duplicate = Arc::new((*shared).clone());
        assert!(!painter.update_shared_snapshot(&duplicate));
        assert!(Arc::ptr_eq(
            painter.cached_snapshot.as_ref().expect("still cached"),
            &shared
        ));
        assert_eq!(painter.links().len(), 1);

        // Repainting after a DPI change keeps the same Arc and the cached links.
        assert!(painter.set_scale(1.5));
        assert!(painter.repaint());
        assert!(Arc::ptr_eq(
            painter.cached_snapshot.as_ref().expect("repainted cache"),
            &shared
        ));
        assert_eq!(painter.links().len(), 1);

        // `clear()` drops the shared snapshot, the cached links and the cursor.
        assert!(painter.clear());
        assert!(painter.shared_snapshot().is_none());
        assert!(painter.links().is_empty());
        assert_eq!(painter.cursor(), None);

        // The compatibility `update_snapshot(&T)` path still detects links and a
        // snapshot with no URL clears the previous link cache.
        let mut plain = snapshot(
            "s2",
            8,
            u16::try_from(text.len()).unwrap(),
            1,
            text.chars().map(|ch| cell(&ch.to_string())).collect(),
        );
        plain.cursor = Some((0, 0));
        assert!(painter.update_snapshot(&plain));
        assert_eq!(painter.links().len(), 1);
        let mut no_url_cells = vec![cell("a"); usize::from(plain.columns)];
        no_url_cells[0] = cell(" ");
        let no_url = snapshot("s2", 9, plain.columns, 1, no_url_cells);
        assert!(painter.update_snapshot(&no_url));
        assert!(painter.links().is_empty());

        // An empty snapshot empties the cached links as well.
        assert!(painter.update_snapshot(&snapshot("s2", 10, 0, 0, Vec::new())));
        assert!(painter.links().is_empty());
        assert_eq!(painter.cursor(), None);
    }

    #[test]
    fn state_from_projection_keeps_only_view_local_fields_from_previous() {
        let projection = ShellProjection::default();
        let mut previous = crate::view::ShellState::default();
        previous.sidebar_visible = false;
        previous.right_dock_visible = false;
        previous.focus_mode = true;
        previous.left_dock_width = 321.0;
        previous.right_dock_width = 222.0;
        previous.bottom_dock_height = 111.0;
        previous.status.encoding = "gbk".to_owned();
        previous.status.backend = "native SSH".to_owned();
        previous.terminal_scroll_offset = 42;
        previous.quick_connect.focus =
            Some(crate::view::QuickConnectFocus::Protocol("ssh".to_owned()));

        let state = state_from_projection(&projection, &previous);
        assert!(!state.sidebar_visible);
        assert!(!state.right_dock_visible);
        assert!(state.focus_mode);
        assert_eq!(state.left_dock_width, 321.0);
        assert_eq!(state.right_dock_width, 222.0);
        assert_eq!(state.bottom_dock_height, 111.0);
        assert_eq!(state.status.encoding, "gbk");
        assert_eq!(state.status.backend, "native SSH");
        // Host-owned fields come from the projection, never from the previous
        // cloned state.
        assert_eq!(state.terminal_scroll_offset, 0);
        // The Quick Connect overlay is hidden in the empty projection: the
        // carried local focus is cleared by the Host merge.
        assert!(state.quick_connect.focus.is_none());

        // Positive Host layout widths/heights override the local values.
        let layout = ShellProjection::from_value(serde_json::json!({
            "layout": {
                "left_width_px": 200,
                "right_width_px": 180,
                "bottom_height_px": 90
            }
        }))
        .expect("layout projection decodes");
        let state = state_from_projection(&layout, &previous);
        assert_eq!(state.left_dock_width, 200.0);
        assert_eq!(state.right_dock_width, 180.0);
        assert_eq!(state.bottom_dock_height, 90.0);
    }
}

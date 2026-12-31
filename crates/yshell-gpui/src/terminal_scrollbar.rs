//! Pure terminal scrollbar geometry and drag/track state for the GPUI shell.
//!
//! The Host owns the scroll state. `AppProjection` reports the viewport
//! geometry (`terminal_viewport_rows`), the total addressable line count
//! (`terminal_scrollback_lines` = scrollback + viewport) and the current offset
//! from the live bottom (`terminal_scroll_offset`, `0` = live view). This module
//! turns those numbers plus the workspace rectangle into an overlay scrollbar
//! on the right edge, and maps pointer positions to the absolute line that
//! should become the viewport top (`scroll_active_terminal_to_line_fast`).
//!
//! Conventions (identical to Host `runtime/keys.rs` /
//! `SessionRuntime::scroll_terminal_to_line`):
//!
//! * `max_top_line = total_lines - viewport_rows` (the scrollback length);
//! * `top_line = max_top_line - scroll_offset` (`0` = oldest scrollback line,
//!   `max_top_line` = live bottom);
//! * a larger `top_line` scrolls forward (towards the live bottom), a smaller
//!   one scrolls back into scrollback.
//!
//! Nothing here talks to the Host or GPUI; `ShellView` renders the overlay from
//! [`ScrollbarGeometry`] and forwards the returned lines through the pointer
//! handler. Every branch is unit-tested without a window.

/// Drawn width of the scrollbar track in logical pixels.
pub const TRACK_WIDTH: f32 = 8.0;
/// Gap between the track and the workspace right edge.
pub const TRACK_RIGHT_INSET: f32 = 4.0;
/// Vertical gap between the track and the workspace top/bottom edges.
pub const TRACK_VERTICAL_INSET: f32 = 4.0;
/// Extra horizontal hit slop around the drawn track so an 8 px overlay is
/// comfortable to grab without stealing clicks from terminal text further left.
pub const TRACK_HIT_SLOP: f32 = 4.0;
/// Smallest thumb height so a huge scrollback stays grabbable.
pub const MIN_THUMB_HEIGHT: f32 = 24.0;

/// Geometry of the overlay scrollbar inside the workspace (window logical px,
/// relative to the workspace top-left — the same origin the pointer mapping
/// subtracts from window coordinates).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollbarGeometry {
    /// Left edge of the drawn track.
    pub track_x: f32,
    /// Top edge of the drawn track.
    pub track_y: f32,
    /// Drawn track width (`TRACK_WIDTH`).
    pub track_width: f32,
    /// Drawn track height (workspace height minus the vertical insets).
    pub track_height: f32,
    /// Offset of the thumb from the workspace top (includes `track_y`).
    pub thumb_top: f32,
    /// Height of the thumb in logical px (`>= MIN_THUMB_HEIGHT`, `<= track_height`).
    pub thumb_height: f32,
    /// First visible absolute line (`0` = oldest scrollback line).
    pub top_line: u32,
    /// Largest addressable `top_line` (`total_lines - viewport_rows`).
    pub max_top_line: u32,
}

impl ScrollbarGeometry {
    /// Vertical travel room of the thumb inside the track.
    #[must_use]
    pub fn thumb_travel(&self) -> f32 {
        (self.track_height - self.thumb_height).max(0.0)
    }

    /// Whether `(x, y)` (workspace-local logical px) hits the scrollbar track.
    /// The horizontal hit area is the drawn track widened by
    /// [`TRACK_HIT_SLOP`] on both sides; the vertical hit area is the track.
    #[must_use]
    pub fn hit(&self, x: f32, y: f32) -> bool {
        if !x.is_finite() || !y.is_finite() {
            return false;
        }
        x >= self.track_x - TRACK_HIT_SLOP
            && x < self.track_x + self.track_width + TRACK_HIT_SLOP
            && y >= self.track_y
            && y < self.track_y + self.track_height
    }

    /// Whether a track hit at `y` lands on the thumb (as opposed to the bare
    /// track above/below it). The drawn thumb rect is used (no slop).
    #[must_use]
    pub fn on_thumb(&self, y: f32) -> bool {
        y >= self.thumb_top && y < self.thumb_top + self.thumb_height
    }

    /// The absolute top line a pointer at workspace-local `y` should scroll to
    /// when the thumb was grabbed at offset `grab_offset` from its top
    /// (`pointer_y - thumb_top` at press time).
    ///
    /// The thumb top maps linearly from `top_line = 0` at `track_y` to
    /// `top_line = max_top_line` at `track_y + thumb_travel`; the result is
    /// rounded to the nearest line and clamped to `0..=max_top_line`.
    #[must_use]
    pub fn line_for_pointer(&self, y: f32, grab_offset: f32) -> u32 {
        if self.max_top_line == 0 {
            return 0;
        }
        let travel = self.thumb_travel();
        if travel <= 0.0 {
            return 0;
        }
        let raw = ((y - grab_offset - self.track_y) / travel).clamp(0.0, 1.0);
        let line = (raw * self.max_top_line as f32).round();
        if !line.is_finite() || line <= 0.0 {
            0
        } else if line >= self.max_top_line as f32 {
            self.max_top_line
        } else {
            line as u32
        }
    }

    /// Grab offset for a press at `y`: keep the pointer's place inside the
    /// thumb when it lands on the thumb; otherwise centre the thumb on the
    /// pointer (track click / page jump).
    #[must_use]
    pub fn grab_offset(&self, y: f32) -> f32 {
        if self.on_thumb(y) {
            (y - self.thumb_top).clamp(0.0, self.thumb_height)
        } else {
            self.thumb_height * 0.5
        }
    }
}

/// Build the scrollbar geometry for the current Host viewport + scroll state.
///
/// Returns `None` when there is nothing to scroll or no usable geometry:
/// zero/non-finite workspace size, non-positive viewport rows, or
/// `total_lines <= viewport_rows` (no scrollback: no scrollbar is shown, the
/// live view fills the viewport). The Host's offset is clamped defensively to
/// `0..=max_top_line`; an unknown/zero total with scrollback-less data never
/// produces a thumb.
#[must_use]
pub fn scrollbar_geometry(
    viewport: (f32, f32),
    viewport_rows: i32,
    total_lines: i32,
    scroll_offset: u64,
) -> Option<ScrollbarGeometry> {
    let (width, height) = viewport;
    if !width.is_finite() || !height.is_finite() || width <= 0.0 || height <= 0.0 {
        return None;
    }
    if viewport_rows <= 0 || total_lines <= viewport_rows {
        return None;
    }
    let track_height_full = height - 2.0 * TRACK_VERTICAL_INSET;
    if track_height_full <= 0.0 {
        return None;
    }
    let max_top_line = u32::try_from(total_lines - viewport_rows).unwrap_or(u32::MAX);
    if max_top_line == 0 {
        return None;
    }
    let offset = u64::from(max_top_line).min(scroll_offset);
    let top_line = max_top_line - u32::try_from(offset).unwrap_or(max_top_line);
    let total = total_lines as f32;
    let rows = viewport_rows as f32;
    let thumb_height = (track_height_full * rows / total)
        .clamp(MIN_THUMB_HEIGHT.min(track_height_full), track_height_full);
    let travel = (track_height_full - thumb_height).max(0.0);
    let ratio = top_line as f32 / max_top_line as f32;
    let track_x = (width - TRACK_RIGHT_INSET - TRACK_WIDTH).max(0.0);
    let track_y = TRACK_VERTICAL_INSET;
    Some(ScrollbarGeometry {
        track_x,
        track_y,
        track_width: TRACK_WIDTH,
        track_height: track_height_full,
        thumb_top: track_y + ratio * travel,
        thumb_height,
        top_line,
        max_top_line,
    })
}

/// An active scrollbar drag: the geometry captured at press time plus the
/// pointer's grab offset inside the thumb. Capturing the press geometry avoids
/// feedback jitter while the Host projection catches up with the drag.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ScrollbarDrag {
    geometry: ScrollbarGeometry,
    grab_offset: f32,
}

/// Pointer state of the scrollbar overlay.
///
/// | gesture | result |
/// |---|---|
/// | left press on the track (thumb or bare track) | starts a drag/click; returns the target top line |
/// | move while held (even outside the track) | returns the clamped target top line |
/// | left release | ends the drag; returns `true` when a drag was active |
///
/// Pointer events are only routed here while a shown terminal frame exists
/// (`ShellView` checks its terminal viewport metrics first), so the scrollbar
/// never reacts over Quick Connect, an empty workspace or a modal overlay.
#[derive(Debug, Default)]
pub struct TerminalScrollbar {
    drag: Option<ScrollbarDrag>,
}

impl TerminalScrollbar {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether a scrollbar press is being tracked (the view then routes window
    /// mouse moves/releases to the scrollbar before selection).
    #[must_use]
    pub fn is_pressed(&self) -> bool {
        self.drag.is_some()
    }

    /// Left press at workspace-local `(x, y)` (logical px).
    ///
    /// Returns `Some(line)` when the press hits the track: the drag is armed and
    /// `line` is the absolute top line to scroll to right away (a thumb press
    /// keeps the pointer's offset; a bare-track click centres the thumb on the
    /// pointer). Returns `None` without arming anything when the press misses
    /// the scrollbar, so the caller can fall through to text selection.
    pub fn mouse_down(&mut self, geometry: &ScrollbarGeometry, x: f32, y: f32) -> Option<u32> {
        if !geometry.hit(x, y) {
            return None;
        }
        let grab_offset = geometry.grab_offset(y);
        self.drag = Some(ScrollbarDrag {
            geometry: *geometry,
            grab_offset,
        });
        Some(geometry.line_for_pointer(y, grab_offset))
    }

    /// Pointer moved at workspace-local `y` while a scrollbar press is tracked.
    /// Moves outside the track are allowed (the button is grabbed); the target
    /// line clamps to `0..=max_top_line`. Returns `None` when no drag is active.
    pub fn mouse_move(&mut self, y: f32) -> Option<u32> {
        let drag = self.drag?;
        Some(drag.geometry.line_for_pointer(y, drag.grab_offset))
    }

    /// Pointer moved using freshly projected geometry (keeps the press-time
    /// grab offset). Used when the caller only has the latest projection;
    /// equivalent to [`Self::mouse_move`] because the press geometry is pinned.
    pub fn mouse_move_with(&mut self, geometry: &ScrollbarGeometry, y: f32) -> Option<u32> {
        let drag = self.drag?;
        let _ = geometry;
        Some(drag.geometry.line_for_pointer(y, drag.grab_offset))
    }

    /// Left release. Returns `true` when a scrollbar drag was active (the caller
    /// consumes the release); repeated releases return `false`.
    pub fn mouse_up(&mut self) -> bool {
        self.drag.take().is_some()
    }

    /// Drop an active drag without emitting a scroll (e.g. terminal hidden or a
    /// modal overlay opened mid-drag).
    pub fn cancel(&mut self) {
        self.drag = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEWPORT: (f32, f32) = (800.0, 500.0);

    fn geometry(rows: i32, total: i32, offset: u64) -> ScrollbarGeometry {
        scrollbar_geometry(VIEWPORT, rows, total, offset).expect("visible scrollbar")
    }

    #[test]
    fn no_scrollbar_without_scrollback_or_usable_viewport() {
        // total == viewport rows: the live view fills the viewport, no scrollback.
        assert!(scrollbar_geometry(VIEWPORT, 24, 24, 0).is_none());
        assert!(scrollbar_geometry(VIEWPORT, 24, 20, 0).is_none());
        assert!(scrollbar_geometry(VIEWPORT, 0, 100, 0).is_none());
        assert!(scrollbar_geometry(VIEWPORT, -3, 100, 0).is_none());
        // Degenerate workspace (minimised window / zero-width dock column).
        assert!(scrollbar_geometry((0.0, 500.0), 24, 200, 0).is_none());
        assert!(scrollbar_geometry((800.0, 0.0), 24, 200, 0).is_none());
        assert!(scrollbar_geometry((f32::NAN, 500.0), 24, 200, 0).is_none());
        assert!(scrollbar_geometry((800.0, 6.0), 24, 200, 0).is_none());
    }

    #[test]
    fn geometry_positions_the_track_on_the_right_edge_and_sizes_the_thumb() {
        let g = geometry(10, 50, 0);
        assert_eq!(g.track_width, TRACK_WIDTH);
        assert_eq!(g.track_x, 800.0 - TRACK_RIGHT_INSET - TRACK_WIDTH);
        assert_eq!(g.track_y, TRACK_VERTICAL_INSET);
        assert_eq!(g.track_height, 500.0 - 2.0 * TRACK_VERTICAL_INSET);
        // Thumb proportional to viewport rows / total lines.
        assert!((g.thumb_height - g.track_height * 10.0 / 50.0).abs() < 1e-4);
        assert_eq!(g.max_top_line, 40);
        // offset 0 = live bottom -> thumb at the bottom of the travel.
        assert_eq!(g.top_line, 40);
        let travel = g.thumb_travel();
        assert!((g.thumb_top - (g.track_y + travel)).abs() < 1e-4);
        assert!(g.hit(g.track_x + 1.0, 250.0));
        // Horizontal hit slop around the drawn track.
        assert!(g.hit(g.track_x - TRACK_HIT_SLOP + 0.1, 250.0));
        assert!(!g.hit(g.track_x - TRACK_HIT_SLOP - 0.1, 250.0));
        assert!(!g.hit(g.track_x + TRACK_WIDTH + TRACK_HIT_SLOP + 0.1, 250.0));
        // Above/below the track never hits.
        assert!(!g.hit(g.track_x + 2.0, g.track_y - 0.1));
        assert!(!g.hit(g.track_x + 2.0, g.track_y + g.track_height));
    }

    #[test]
    fn thumb_tracks_the_host_scroll_offset_and_clamps_unknown_values() {
        let g0 = geometry(10, 50, 0); // live bottom
        let g20 = geometry(10, 50, 20); // middle
        let g40 = geometry(10, 50, 40); // top
        assert_eq!(g0.top_line, 40);
        assert_eq!(g20.top_line, 20);
        assert_eq!(g40.top_line, 0);
        assert_eq!(g40.thumb_top, g40.track_y);
        assert!((g20.thumb_top - g20.track_y - g20.thumb_travel() / 2.0).abs() < 1e-3);
        // A stale/oversized offset is clamped to the top; never a negative thumb.
        let g_over = geometry(10, 50, 4_000);
        assert_eq!(g_over.top_line, 0);
        assert_eq!(g_over.thumb_top, g_over.track_y);
    }

    #[test]
    fn tiny_thumb_is_clamped_to_minimum_height_and_still_bounded() {
        let g = geometry(10, 100_000, 0);
        assert_eq!(g.thumb_height, MIN_THUMB_HEIGHT);
        assert!(g.thumb_top + g.thumb_height <= g.track_y + g.track_height + 1e-4);
        assert!(g.thumb_top >= g.track_y);
        // A track shorter than MIN_THUMB_HEIGHT clamps the thumb to the whole
        // track (zero travel); the smallest window height is 6 logical px, so
        // a 20 px workspace leaves a 12 px track.
        let tall = scrollbar_geometry((800.0, 20.0), 24, 24_000, 0).expect("visible");
        assert_eq!(tall.track_height, 12.0);
        assert_eq!(tall.thumb_height, tall.track_height);
        assert_eq!(tall.thumb_travel(), 0.0);
        // Degenerate travel maps every pointer position to line 0 (no NaN).
        assert_eq!(tall.line_for_pointer(100.0, 5.0), 0);
    }

    #[test]
    fn line_for_pointer_maps_top_to_zero_and_bottom_to_max_top_line() {
        let g = geometry(10, 50, 0);
        let travel = g.thumb_travel();
        // Dragging with the pointer at the thumb top (grab offset 0): top edge
        // = oldest line, bottom edge = live bottom.
        assert_eq!(g.line_for_pointer(g.track_y, 0.0), 0);
        assert_eq!(g.line_for_pointer(g.track_y + travel, 0.0), g.max_top_line);
        let half = g.line_for_pointer(g.track_y + travel / 2.0, 0.0);
        assert!((half as i64 - 20).abs() <= 1);
        // Off-track positions clamp instead of underflowing / wrapping.
        assert_eq!(g.line_for_pointer(-500.0, 0.0), 0);
        assert_eq!(g.line_for_pointer(5_000.0, 0.0), g.max_top_line);
        assert_eq!(g.line_for_pointer(f32::NAN, 0.0), 0);
    }

    #[test]
    fn press_on_thumb_keeps_grab_offset_and_bare_track_click_centres_thumb() {
        let g = geometry(10, 50, 20); // middle
        assert!(g.on_thumb(g.thumb_top + 3.0));
        assert_eq!(g.grab_offset(g.thumb_top + 3.0), 3.0);
        // Click left of the thumb? only y is relevant; bare track above thumb:
        let above = g.track_y + 1.0;
        assert!(!g.on_thumb(above));
        assert_eq!(g.grab_offset(above), g.thumb_height * 0.5);
        // A bare-track click centres the target thumb on the pointer: pressing
        // at the track top grabs at half thumb -> maps to line 0.
        let top_click = geometry(10, 50, 0);
        assert_eq!(
            top_click.grab_offset(top_click.track_y + 1.0),
            top_click.thumb_height * 0.5
        );
    }

    #[test]
    fn drag_updates_follow_the_pinned_press_geometry_and_clamp() {
        let g = geometry(10, 50, 20);
        let mut bar = TerminalScrollbar::new();
        assert!(!bar.is_pressed());
        // Press on the thumb (middle): grab offset 5.
        let y0 = g.thumb_top + 5.0;
        let first = bar.mouse_down(&g, g.track_x + 2.0, y0).expect("hit");
        assert!(bar.is_pressed());
        assert_eq!(first, g.line_for_pointer(y0, 5.0));
        assert!((first as i64 - 20).abs() <= 1);

        // Drag up to the top: target line 0.
        let top_y = g.track_y + 5.0;
        assert_eq!(bar.mouse_move(top_y), Some(0));
        // Drag far below the track: clamps to the live bottom line.
        assert_eq!(bar.mouse_move(10_000.0), Some(g.max_top_line));
        // A press captured at the live bottom keeps the same target even if a
        // newer projection arrives (press geometry pinned).
        let bottom = geometry(10, 50, 0);
        let g2 = geometry(10, 50, 0);
        assert_eq!(bar.mouse_move_with(&g2, g.track_y + 5.0), Some(0));
        let _ = bottom;
        // Release consumes the drag exactly once.
        assert!(bar.mouse_up());
        assert!(!bar.is_pressed());
        assert!(!bar.mouse_up());
        assert_eq!(bar.mouse_move(100.0), None);
    }

    #[test]
    fn miss_does_not_arm_and_track_click_jumps_to_the_pointer_line() {
        let g = geometry(10, 50, 0);
        let mut bar = TerminalScrollbar::new();
        // Press left of the hit slop (terminal text): not a scrollbar press.
        assert_eq!(
            bar.mouse_down(&g, g.track_x - TRACK_HIT_SLOP - 5.0, 200.0),
            None
        );
        assert!(!bar.is_pressed());
        // Press on the bare track above the thumb: thumb centres on the pointer.
        let y = g.track_y + 40.0;
        let target = bar.mouse_down(&g, g.track_x + 3.0, y).expect("track click");
        assert!(bar.is_pressed());
        assert_eq!(target, g.line_for_pointer(y, g.thumb_height * 0.5));
        assert!(target < g.top_line, "clicking above the thumb scrolls back");
        assert!(bar.mouse_up());
        // Cancel drops a drag without reporting a release.
        assert!(bar.mouse_down(&g, g.track_x + 3.0, y).is_some());
        bar.cancel();
        assert!(!bar.is_pressed());
        assert!(!bar.mouse_up());
    }
}

//! Docked-panel edge resizing: left / right dock width and bottom dock height.
//!
//! The GPUI shell renders the three docks from the Host layout projection
//! (`layout.left_width_px` / `right_width_px` / `bottom_height_px`, consumed in
//! `terminal_frame::state_from_projection`). The Host already owns the resize
//! calls the old Slint dock handles used:
//!
//! * `panel_width_preview([side, size])` — in-memory preview while dragging
//!   (`left` / `right` / `bottom`, logical pixels, clamped by the Host to the
//!   same ranges as the Slint handles);
//! * `panel_width_commit()` — persist the final size.
//!
//! This module only holds the pure gesture math: which pointer axis drives the
//! drag, the direction (left dock grows rightwards, right/bottom docks grow
//! leftwards/upwards) and the same clamp ranges the Slint handles used
//! (left 200..420, right 240..480, bottom 140..520). The Host remains the
//! authority for the resulting layout.

/// Which dock edge is being dragged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockResizeSide {
    Left,
    Right,
    Bottom,
}

impl DockResizeSide {
    /// Stable Host id for `panel_width_preview`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Bottom => "bottom",
        }
    }

    /// Minimum logical size (mirrors the Host `*_WIDTH_MIN` / `*_HEIGHT_MIN`).
    #[must_use]
    pub fn min_size(self) -> f32 {
        match self {
            Self::Left => 200.0,
            Self::Right => 240.0,
            Self::Bottom => 140.0,
        }
    }

    /// Maximum logical size (mirrors the Host `*_WIDTH_MAX` / `*_HEIGHT_MAX`).
    #[must_use]
    pub fn max_size(self) -> f32 {
        match self {
            Self::Left => 420.0,
            Self::Right => 480.0,
            Self::Bottom => 520.0,
        }
    }

    /// The pointer axis that drives this drag: x for the left/right docks, y
    /// for the bottom dock.
    #[must_use]
    pub fn axis(self) -> DockResizeAxis {
        match self {
            Self::Left | Self::Right => DockResizeAxis::X,
            Self::Bottom => DockResizeAxis::Y,
        }
    }
}

/// Pointer axis of a dock resize drag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockResizeAxis {
    X,
    Y,
}

/// Local state of an in-flight dock-edge resize gesture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DockResizeDrag {
    pub side: DockResizeSide,
    /// Pointer coordinate (logical px, window space) on the drag axis at
    /// mouse-down.
    pub start_pointer: f32,
    /// Dock size at mouse-down (logical px).
    pub start_size: f32,
    /// Last size sent to the Host preview (rounded logical px); avoids
    /// flooding identical previews.
    pub last_sent: Option<i32>,
}

impl DockResizeDrag {
    /// Start a drag for `side` at `pointer` (window-space logical px, any axis;
    /// the side selects the axis) from the current `start_size`.
    #[must_use]
    pub fn new(side: DockResizeSide, pointer: (f32, f32), start_size: f32) -> Self {
        let start_pointer = match side.axis() {
            DockResizeAxis::X => pointer.0,
            DockResizeAxis::Y => pointer.1,
        };
        Self {
            side,
            start_pointer,
            start_size,
            last_sent: None,
        }
    }

    /// New dock size for the pointer position `pointer` (window-space logical
    /// px), clamped to the side's range.
    ///
    /// * left dock: dragging its right edge rightwards widens it;
    /// * right dock: dragging its left edge leftwards widens it;
    /// * bottom dock: dragging its top edge upwards makes it taller.
    #[must_use]
    pub fn size_at(&self, pointer: (f32, f32)) -> f32 {
        let current = match self.side.axis() {
            DockResizeAxis::X => pointer.0,
            DockResizeAxis::Y => pointer.1,
        };
        let delta = current - self.start_pointer;
        let raw = match self.side {
            DockResizeSide::Left => self.start_size + delta,
            DockResizeSide::Right | DockResizeSide::Bottom => self.start_size - delta,
        };
        raw.clamp(self.side.min_size(), self.side.max_size())
    }

    /// Rounded logical size to send to `panel_width_preview`, or `None` when
    /// the same integer size was already sent (dedupes preview calls).
    pub fn preview_size(&mut self, pointer: (f32, f32)) -> Option<i32> {
        let size = self.size_at(pointer);
        if !size.is_finite() {
            return None;
        }
        let rounded = size.round() as i32;
        if self.last_sent == Some(rounded) {
            return None;
        }
        self.last_sent = Some(rounded);
        Some(rounded)
    }
}

// ---- Dock-internal paired split dividers (LeftTop/LeftBottom, RightTop/
// RightBottom, BottomLeft/BottomRight) + shared handle fade state -------------

/// Thickness of the three GPUI dock-edge resize strips (`dock_resize_handle`).
pub(crate) const DOCK_HANDLE_THICKNESS: f32 = 5.0;
/// Thickness and full hit area of the three dock-internal split dividers.
///
/// The hit band is deliberately wider than the visible divider: at 100 % DPI a
/// 5 px band was easy to miss by a pixel, which made the divider feel
/// undraggable. Only the thin centred line is painted; the rest stays
/// transparent while remaining hoverable/draggable.
pub(crate) const SPLIT_HANDLE_THICKNESS: f32 = 11.0;
/// Painted thickness of every dock resize line (outer dock strips and the
/// internal split dividers). The hit band stays larger; the line itself is a
/// subtle 2 px cue instead of a thick accent bar.
pub(crate) const RESIZE_HANDLE_LINE_THICKNESS: f32 = 2.0;
/// Pure-opacity fade duration for the resize strips / split dividers when they
/// appear (hover / drag start) or hide (hover leave / drag end).
pub(crate) const HANDLE_FADE_MS: u64 = 120;
/// Ratio clamp shared with the Host (`SPLIT_RATIO_MIN` / `SPLIT_RATIO_MAX`).
pub(crate) const SPLIT_RATIO_MIN: f32 = 0.20;
pub(crate) const SPLIT_RATIO_MAX: f32 = 0.80;
/// Host `PANEL_HANDLE_HEIGHT`: the Host's paired-split handle thickness.
const HOST_PANEL_HANDLE: f32 = 4.0;
/// Host `DEFAULT_PANEL_AREA`: the GPUI shell does not report a panel-area size
/// (it uses its own measured body geometry for local hit-testing), so the Host
/// keeps this default content-area coordinate space for `panel_split_preview`.
/// The pointer we send is expressed in this space, so the Host computes exactly
/// the ratio the user dragged to, independent of the GPUI window size.
const HOST_PANEL_AREA_WIDTH: f32 = 1440.0;
const HOST_PANEL_AREA_HEIGHT: f32 = 794.0;
/// Host `STRIPE_WIDTH`.
const STRIPE_WIDTH: f32 = 36.0;
/// Host side width at which its 4 px side handle is reserved.
const HOST_SIDE_HANDLE_MIN_WIDTH: f32 = 160.0;

/// Clamp a split ratio to the Host range, falling back to the side default
/// for non-finite values and for `0.0` (the derived wire `Default` used when
/// an older payload omits the field entirely; the Host range never includes 0).
#[must_use]
pub(crate) fn clamp_split_ratio(ratio: f32, default: f32) -> f32 {
    if ratio.is_finite() && ratio > 0.0 {
        ratio.clamp(SPLIT_RATIO_MIN, SPLIT_RATIO_MAX)
    } else {
        default
    }
}

/// Which dock-internal split divider is being dragged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SplitResizeSide {
    /// Left column: between LeftTop (top) and LeftBottom (bottom).
    Left,
    /// Right column: between RightTop (top) and RightBottom (bottom).
    Right,
    /// Bottom row: between BottomLeft (left) and BottomRight (right).
    Bottom,
}

impl SplitResizeSide {
    /// Stable Host `panel_split_preview` side id.
    #[must_use]
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Bottom => "bottom",
        }
    }

    /// Host default ratio for this side (`LeftTop` / `RightTop` share, or
    /// `BottomLeft` share for the bottom row).
    #[must_use]
    pub(crate) fn default_ratio(self) -> f32 {
        match self {
            Self::Left | Self::Right => 0.5,
            Self::Bottom => 0.62,
        }
    }

    /// Horizontal (left/right column) or vertical (bottom row) divider?
    #[must_use]
    pub(crate) fn is_horizontal(self) -> bool {
        !matches!(self, Self::Bottom)
    }
}

/// Local geometry the split drag math needs, captured once at mouse-down.
/// The body size and local side widths describe the GPUI layout (used to turn
/// the window pointer into a ratio); the Host effective widths describe the
/// Host's default content area (used to express that ratio as the Host pointer).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SplitResizeGeometry {
    /// Local measured body logical size (GPUI layout, not Host coordinates).
    pub body_width: f32,
    pub body_height: f32,
    /// Local rendered side-column widths (already min-clamped: left >= 160,
    /// right >= 180).
    pub left_width: f32,
    pub right_width: f32,
    pub left_visible: bool,
    pub right_visible: bool,
    /// Host-projected effective side widths (`layout.left_effective_width_px`
    /// / `right_effective_width_px`), used only to map the bottom split's
    /// pointer into the Host's `panel_split_preview` content-area x.
    pub host_left_effective_width: f32,
    pub host_right_effective_width: f32,
}

impl SplitResizeGeometry {
    /// Local x range of the center column / bottom dock row: `(x, width)`.
    fn local_center(self) -> (f32, f32) {
        let left_block = if self.left_visible {
            self.left_width + DOCK_HANDLE_THICKNESS
        } else {
            0.0
        };
        let right_block = if self.right_visible {
            self.right_width + DOCK_HANDLE_THICKNESS
        } else {
            0.0
        };
        let x = STRIPE_WIDTH + left_block;
        let width = (self.body_width - 2.0 * STRIPE_WIDTH - left_block - right_block).max(1.0);
        (x, width)
    }

    /// Host `preview_panel_split_pixels` Bottom geometry: `(center_x, center_w)`
    /// in the Host's default content area using the Host-projected effective
    /// side widths and 4 px handles. The extra `HOST_PANEL_HANDLE` is the bottom
    /// row's own handle, which the Host subtracts from `center_w` before
    /// dividing.
    fn host_bottom(self) -> (f32, f32) {
        let left = if self.host_left_effective_width.is_finite() {
            self.host_left_effective_width.max(0.0)
        } else {
            0.0
        };
        let right = if self.host_right_effective_width.is_finite() {
            self.host_right_effective_width.max(0.0)
        } else {
            0.0
        };
        let left_handle = if left >= HOST_SIDE_HANDLE_MIN_WIDTH {
            HOST_PANEL_HANDLE
        } else {
            0.0
        };
        let right_handle = if right >= HOST_SIDE_HANDLE_MIN_WIDTH {
            HOST_PANEL_HANDLE
        } else {
            0.0
        };
        let x = STRIPE_WIDTH + left + left_handle;
        let width = (HOST_PANEL_AREA_WIDTH
            - 2.0 * STRIPE_WIDTH
            - left
            - left_handle
            - right
            - right_handle
            - HOST_PANEL_HANDLE)
            .max(1.0);
        (x, width)
    }
}

/// Local state of an in-flight dock-internal split drag. The Host owns the
/// layout: every move sends `panel_split_preview([side, 0, pointer])` and the
/// Host's projection updates the ratio live; release commits
/// `panel_split_commit`; Esc previews the start ratio back and commits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SplitResizeDrag {
    pub side: SplitResizeSide,
    /// Ratio when the drag started (for Esc restore).
    pub start_ratio: f32,
    pub geometry: SplitResizeGeometry,
    /// Last integer pointer pos sent to the Host (dedupe).
    pub last_sent: Option<i32>,
}

impl SplitResizeDrag {
    /// Arm a drag at `start_ratio` with the measured content-area geometry.
    #[must_use]
    pub(crate) fn new(
        side: SplitResizeSide,
        start_ratio: f32,
        geometry: SplitResizeGeometry,
    ) -> Self {
        Self {
            side,
            start_ratio: clamp_split_ratio(start_ratio, side.default_ratio()),
            geometry,
            last_sent: None,
        }
    }

    /// Desired ratio for a body-relative pointer position. Left/Right divide
    /// the column height; Bottom divides the bottom row width. Both exclude
    /// the 5 px GPUI split handle.
    pub(crate) fn ratio_at(&self, rel_x: f32, rel_y: f32) -> Option<f32> {
        let g = self.geometry;
        if !(g.body_width.is_finite()
            && g.body_height.is_finite()
            && g.body_width > 0.0
            && g.body_height > 0.0
            && rel_x.is_finite()
            && rel_y.is_finite())
        {
            return None;
        }
        let raw = match self.side {
            SplitResizeSide::Left | SplitResizeSide::Right => {
                let total = (g.body_height - SPLIT_HANDLE_THICKNESS).max(1.0);
                rel_y / total
            }
            SplitResizeSide::Bottom => {
                let (center_x, center_w) = g.local_center();
                let total = (center_w - SPLIT_HANDLE_THICKNESS).max(1.0);
                (rel_x - center_x) / total
            }
        };
        // Pointer math is not a Host projection default: dragging beyond the
        // top/left edge yields a negative or zero raw ratio and must clamp to
        // SPLIT_RATIO_MIN (the Host projection helper still treats a missing
        // `0.0` ratio as its default).
        Some(if raw.is_finite() {
            raw.clamp(SPLIT_RATIO_MIN, SPLIT_RATIO_MAX)
        } else {
            self.side.default_ratio()
        })
    }

    /// Host `panel_split_preview` pointer coordinate that produces `ratio`
    /// inside the Host's default content area: y for Left/Right; x for Bottom.
    pub(crate) fn host_pointer(&self, ratio: f32) -> f32 {
        let ratio = clamp_split_ratio(ratio, self.side.default_ratio());
        match self.side {
            SplitResizeSide::Left | SplitResizeSide::Right => {
                ratio * (HOST_PANEL_AREA_HEIGHT - HOST_PANEL_HANDLE).max(1.0)
            }
            SplitResizeSide::Bottom => {
                let (center_x, center_w) = self.geometry.host_bottom();
                center_x + ratio * center_w
            }
        }
    }

    /// Next integer pointer to send for a body-relative move, or `None` when
    /// the Host would receive the same coordinate as the previous move.
    pub(crate) fn preview_pointer(&mut self, rel_x: f32, rel_y: f32) -> Option<i32> {
        let ratio = self.ratio_at(rel_x, rel_y)?;
        let pointer = self.host_pointer(ratio).round() as i32;
        if self.last_sent == Some(pointer) {
            return None;
        }
        self.last_sent = Some(pointer);
        Some(pointer)
    }

    /// Host pointer that restores the drag-start ratio (Esc).
    pub(crate) fn restore_pointer(&self) -> i32 {
        self.host_pointer(self.start_ratio).round() as i32
    }
}

// ---- Hover/drag opacity fade state for the six resize handles --------------

/// Stable identity of one resize handle for the fade state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResizeHandleKey {
    DockLeft,
    DockRight,
    DockBottom,
    SplitLeft,
    SplitRight,
    SplitBottom,
}

impl ResizeHandleKey {
    /// `[DockLeft, DockRight, DockBottom, SplitLeft, SplitRight, SplitBottom]`.
    pub(crate) const ALL: [Self; 6] = [
        Self::DockLeft,
        Self::DockRight,
        Self::DockBottom,
        Self::SplitLeft,
        Self::SplitRight,
        Self::SplitBottom,
    ];

    #[must_use]
    pub(crate) const fn index(self) -> usize {
        match self {
            Self::DockLeft => 0,
            Self::DockRight => 1,
            Self::DockBottom => 2,
            Self::SplitLeft => 3,
            Self::SplitRight => 4,
            Self::SplitBottom => 5,
        }
    }

    /// Stable short label used in the GPUI animation element id.
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::DockLeft => "dock-left",
            Self::DockRight => "dock-right",
            Self::DockBottom => "dock-bottom",
            Self::SplitLeft => "split-left",
            Self::SplitRight => "split-right",
            Self::SplitBottom => "split-bottom",
        }
    }
}

impl From<DockResizeSide> for ResizeHandleKey {
    fn from(side: DockResizeSide) -> Self {
        match side {
            DockResizeSide::Left => Self::DockLeft,
            DockResizeSide::Right => Self::DockRight,
            DockResizeSide::Bottom => Self::DockBottom,
        }
    }
}

impl From<SplitResizeSide> for ResizeHandleKey {
    fn from(side: SplitResizeSide) -> Self {
        match side {
            SplitResizeSide::Left => Self::SplitLeft,
            SplitResizeSide::Right => Self::SplitRight,
            SplitResizeSide::Bottom => Self::SplitBottom,
        }
    }
}

/// Opacity phase of one handle. `Hidden` paints nothing (hitbox still live);
/// `FadingIn` / `FadingOut` carry the animation cycle serial (a fresh serial
/// restarts the one-shot GPUI animation from its start).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum HandleFadePhase {
    #[default]
    Hidden,
    FadingIn(u64),
    Visible,
    FadingOut(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct HandleFadeSlot {
    hovered: bool,
    pressed: bool,
    phase: HandleFadePhase,
}

/// Render-side plan for one handle: either a static opacity (no animation) or
/// a one-shot opacity animation keyed by `(serial, fade_in)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct HandleFadePlan {
    pub opacity: f32,
    pub animation: Option<(u64, bool)>,
}

/// Per-view hover/press fade state for the six resize handles. Pure state
/// machine so it can be unit-tested without GPUI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct HandleFadeState {
    slots: [HandleFadeSlot; 6],
    serial: u64,
}

impl HandleFadeState {
    /// Feed the hover enter/leave callback. Returns `true` when something
    /// changed (the caller should notify GPUI to repaint).
    pub(crate) fn hovered(&mut self, key: ResizeHandleKey, hovered: bool) -> bool {
        let slot = &mut self.slots[key.index()];
        if slot.hovered == hovered {
            return false;
        }
        slot.hovered = hovered;
        let visible = slot.pressed || hovered;
        if visible {
            if !matches!(
                slot.phase,
                HandleFadePhase::Visible | HandleFadePhase::FadingIn(_)
            ) {
                self.serial = self.serial.wrapping_add(1);
                slot.phase = HandleFadePhase::FadingIn(self.serial);
            }
        } else if !matches!(
            slot.phase,
            HandleFadePhase::Hidden | HandleFadePhase::FadingOut(_)
        ) {
            self.serial = self.serial.wrapping_add(1);
            slot.phase = HandleFadePhase::FadingOut(self.serial);
        }
        true
    }

    /// Feed mouse-down on the handle: it stays fully visible for the whole
    /// drag even after the pointer leaves the 5 px strip.
    pub(crate) fn press(&mut self, key: ResizeHandleKey) -> bool {
        let slot = &mut self.slots[key.index()];
        if slot.pressed {
            return false;
        }
        slot.pressed = true;
        slot.phase = HandleFadePhase::Visible;
        true
    }

    /// Feed drag end / Esc cancel. If the pointer is still over the handle it
    /// stays visible; otherwise it fades out.
    pub(crate) fn release(&mut self, key: ResizeHandleKey) -> bool {
        let slot = &mut self.slots[key.index()];
        if !slot.pressed {
            return false;
        }
        slot.pressed = false;
        if slot.hovered {
            slot.phase = HandleFadePhase::Visible;
        } else {
            self.serial = self.serial.wrapping_add(1);
            slot.phase = HandleFadePhase::FadingOut(self.serial);
        }
        true
    }

    #[cfg(test)]
    fn phase(&self, key: ResizeHandleKey) -> HandleFadePhase {
        self.slots[key.index()].phase
    }

    /// Drop stale hover/visibility state for handles that are not currently
    /// mounted (their pane / dock was hidden while the pointer sat on the
    /// line, so no hover-leave callback can arrive). A pressed handle keeps
    /// its state until the drag ends. Called once per render with the six
    /// mounted flags in [`ResizeHandleKey::ALL`] order.
    pub(crate) fn prune_unmounted(&mut self, mounted: [bool; 6]) {
        for key in ResizeHandleKey::ALL {
            let slot = &mut self.slots[key.index()];
            if !mounted[key.index()] && !slot.pressed {
                slot.hovered = false;
                slot.phase = HandleFadePhase::Hidden;
            }
        }
    }

    /// How the renderer should paint `key` right now.
    #[must_use]
    pub(crate) fn plan(&self, key: ResizeHandleKey, reduce_motion: bool) -> HandleFadePlan {
        let slot = &self.slots[key.index()];
        if reduce_motion {
            return HandleFadePlan {
                opacity: if slot.hovered || slot.pressed {
                    1.0
                } else {
                    0.0
                },
                animation: None,
            };
        }
        match slot.phase {
            HandleFadePhase::Hidden => HandleFadePlan {
                opacity: 0.0,
                animation: None,
            },
            HandleFadePhase::Visible => HandleFadePlan {
                opacity: 1.0,
                animation: None,
            },
            HandleFadePhase::FadingIn(serial) => HandleFadePlan {
                opacity: 0.0,
                animation: Some((serial, true)),
            },
            HandleFadePhase::FadingOut(serial) => HandleFadePlan {
                opacity: 0.0,
                animation: Some((serial, false)),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn left_dock_grows_rightwards_and_clamps() {
        let drag = DockResizeDrag::new(DockResizeSide::Left, (300.0, 10.0), 260.0);
        assert_eq!(drag.size_at((300.0, 10.0)), 260.0);
        assert_eq!(drag.size_at((340.0, 999.0)), 300.0);
        assert_eq!(drag.size_at((100.0, 10.0)), 200.0);
        assert_eq!(drag.size_at((2000.0, 10.0)), 420.0);
        assert_eq!(drag.side.as_str(), "left");
    }

    #[test]
    fn right_dock_grows_leftwards_and_bottom_dock_grows_upwards() {
        let right = DockResizeDrag::new(DockResizeSide::Right, (1000.0, 10.0), 280.0);
        assert_eq!(right.size_at((1000.0, 10.0)), 280.0);
        assert_eq!(right.size_at((960.0, 10.0)), 320.0);
        assert_eq!(right.size_at((1400.0, 10.0)), 240.0);
        assert_eq!(right.size_at((-500.0, 10.0)), 480.0);

        let bottom = DockResizeDrag::new(DockResizeSide::Bottom, (500.0, 600.0), 260.0);
        assert_eq!(bottom.size_at((0.0, 600.0)), 260.0);
        assert_eq!(bottom.size_at((0.0, 550.0)), 310.0);
        assert_eq!(bottom.size_at((0.0, 800.0)), 140.0);
        assert_eq!(bottom.size_at((0.0, -200.0)), 520.0);
        assert_eq!(bottom.side.as_str(), "bottom");
    }

    #[test]
    fn preview_dedupes_identical_rounded_sizes() {
        let mut drag = DockResizeDrag::new(DockResizeSide::Left, (300.0, 10.0), 260.0);
        assert_eq!(drag.preview_size((301.2, 10.0)), Some(261));
        assert_eq!(drag.preview_size((301.4, 10.0)), None);
        assert_eq!(drag.preview_size((310.0, 10.0)), Some(270));
        assert_eq!(drag.preview_size((310.2, 10.0)), None);
        // Non-finite pointer values never send a preview.
        assert_eq!(drag.preview_size((f32::NAN, 10.0)), None);
    }

    fn split_geometry(left_visible: bool, right_visible: bool) -> SplitResizeGeometry {
        SplitResizeGeometry {
            body_width: 1280.0,
            body_height: 746.0,
            left_width: 240.0,
            right_width: 260.0,
            left_visible,
            right_visible,
            host_left_effective_width: 240.0,
            host_right_effective_width: 260.0,
        }
    }

    #[test]
    fn split_ratio_clamp_and_handle_fade_timing_are_bounded() {
        assert_eq!(clamp_split_ratio(0.05, 0.5), SPLIT_RATIO_MIN);
        assert_eq!(clamp_split_ratio(0.95, 0.5), SPLIT_RATIO_MAX);
        assert_eq!(clamp_split_ratio(0.42, 0.5), 0.42);
        assert_eq!(clamp_split_ratio(f32::NAN, 0.62), 0.62);
        assert_eq!(clamp_split_ratio(0.0, 0.5), 0.5);
        assert_eq!(clamp_split_ratio(0.0, 0.62), 0.62);
        // Short pure-opacity fade, no travel.
        assert!((100..=140).contains(&HANDLE_FADE_MS));
        // Bind through locals so clippy does not treat these as constant
        // assertions; the values still pin the geometry contract.
        let split = SPLIT_HANDLE_THICKNESS;
        let dock = DOCK_HANDLE_THICKNESS;
        let line = RESIZE_HANDLE_LINE_THICKNESS;
        assert_eq!(split, 11.0);
        assert_eq!(dock, 5.0);
        assert_eq!(line, 2.0);
        assert!(split > dock);
        assert!(line < dock);
    }

    #[test]
    fn left_split_drag_maps_body_y_to_the_host_pointer_and_dedupes() {
        let geom = split_geometry(true, true);
        // Left column: 746 - 11 px hit band = 735 logical px of pane share.
        let mut drag = SplitResizeDrag::new(SplitResizeSide::Left, 0.5, geom);
        assert_eq!(drag.side.as_str(), "left");
        // Host default content height 794, Host handle 4: 0.5 * 790 = 395.
        assert_eq!(drag.restore_pointer(), 395);
        // Midpoint of the remaining 735 px -> ratio slightly above 0.5.
        let midpoint = (geom.body_height - SPLIT_HANDLE_THICKNESS) * 0.5;
        let ratio = drag.ratio_at(0.0, midpoint).expect("finite ratio");
        assert_eq!(ratio, 0.5);
        let pointer = drag.preview_pointer(0.0, midpoint).expect("first preview");
        assert_eq!(pointer, 395, "ratio 0.5 -> Host y=395 in the 794 px area");
        assert_eq!(
            drag.preview_pointer(0.0, midpoint),
            None,
            "dedupe identical px"
        );
        assert_eq!(
            drag.preview_pointer(0.0, midpoint + 0.3),
            None,
            "same rounded px"
        );
        // Clamp to the Host range at both extremes.
        assert_eq!(drag.ratio_at(0.0, 5000.0), Some(SPLIT_RATIO_MAX));
        assert_eq!(drag.ratio_at(0.0, -50.0), Some(SPLIT_RATIO_MIN));
        assert_eq!(drag.ratio_at(f32::NAN, 10.0), None);
        assert_eq!(drag.ratio_at(10.0, f32::INFINITY), None);
        // Host pointer uses the Host's default 794 px area and 4 px handle:
        // 0.8 * (794 - 4) = 632.
        assert!((drag.host_pointer(0.8) - 632.0).abs() < 0.01);
        // Right side shares the same vertical mapping, with its own side id.
        let right = SplitResizeDrag::new(SplitResizeSide::Right, 0.5, geom);
        assert_eq!(right.side.as_str(), "right");
        assert_eq!(right.ratio_at(0.0, midpoint), Some(0.5));
    }

    #[test]
    fn bottom_split_drag_maps_center_x_into_the_hosts_bottom_geometry() {
        // Both side docks open: the bottom row spans the center column only.
        let geom = split_geometry(true, true);
        let mut drag = SplitResizeDrag::new(SplitResizeSide::Bottom, 0.62, geom);
        assert_eq!(drag.side.as_str(), "bottom");
        // Local center x=281, center w - 11 = 698 - 11; 281 + (687 / 2) = 624.5.
        assert_eq!(drag.ratio_at(624.5, 100.0), Some(0.5),);
        assert_eq!(
            drag.preview_pointer(624.5, 100.0),
            Some(708),
            "Host area 1440: center x=280, center w=856: 280 + 0.5*856"
        );
        assert_eq!(drag.preview_pointer(624.5, 100.0), None);
        // Esc restore: 280 + 0.62 * 856 = 810.72 -> 811.
        assert_eq!(drag.restore_pointer(), 811);
        // Clamped extremes still use the Host's bottom geometry.
        assert_eq!(drag.ratio_at(0.0, 100.0), Some(SPLIT_RATIO_MIN));
        assert_eq!(drag.ratio_at(1279.0, 100.0), Some(SPLIT_RATIO_MAX));
        assert_eq!(drag.host_pointer(0.2).round() as i32, 451);
        // No side docks open: the bottom row spans the full center width.
        let bare = split_geometry(false, false);
        let bottom = SplitResizeDrag::new(SplitResizeSide::Bottom, 0.5, bare);
        // Local center x=36, w=1208; midpoint after the 11 px hit band.
        assert_eq!(bottom.ratio_at(36.0 + 598.5, 10.0), Some(0.5));
        // Host: left/right effective 240/260 are still reported (Host sees the
        // docks open), so the host pointer uses the same center as `drag`.
        assert!((bottom.host_pointer(0.5) - 708.0).abs() < 0.01);
        // Non-positive body size never produces a ratio.
        let empty = SplitResizeGeometry {
            body_width: 0.0,
            ..geom
        };
        let drag = SplitResizeDrag::new(SplitResizeSide::Bottom, 0.5, empty);
        assert_eq!(drag.ratio_at(100.0, 100.0), None);
    }

    #[test]
    fn handle_fade_follows_hover_and_drag_press_without_new_animation_while_visible() {
        let mut fade = HandleFadeState::default();
        let key = ResizeHandleKey::SplitLeft;
        assert_eq!(key.label(), "split-left");
        // At rest: transparent, no animation, hitbox stays mounted.
        let plan = fade.plan(key, false);
        assert_eq!(plan.opacity, 0.0);
        assert_eq!(plan.animation, None);
        // Hover enters: one-shot fade-in (serial 1).
        assert!(fade.hovered(key, true));
        assert_eq!(fade.phase(key), HandleFadePhase::FadingIn(1));
        assert_eq!(fade.plan(key, false).animation, Some((1, true)));
        assert!(
            !fade.hovered(key, true),
            "duplicate hover callback is a no-op"
        );
        // Press during the fade: fully visible for the whole drag.
        assert!(fade.press(key));
        assert_eq!(fade.phase(key), HandleFadePhase::Visible);
        assert_eq!(fade.plan(key, false).opacity, 1.0);
        assert_eq!(fade.plan(key, false).animation, None);
        // Leaving the hit band while pressed must not hide the line.
        assert!(fade.hovered(key, false));
        assert_eq!(fade.phase(key), HandleFadePhase::Visible);
        assert_eq!(fade.plan(key, false).opacity, 1.0);
        // Release outside: fade-out (serial 2).
        assert!(fade.release(key));
        assert_eq!(fade.phase(key), HandleFadePhase::FadingOut(2));
        assert_eq!(fade.plan(key, false).animation, Some((2, false)));
        // Re-hover while fading out starts a fresh fade-in from transparent.
        assert!(fade.hovered(key, true));
        assert_eq!(fade.phase(key), HandleFadePhase::FadingIn(3));
        // Leave normally: fade-out, then rest silent.
        assert!(fade.hovered(key, false));
        assert_eq!(fade.phase(key), HandleFadePhase::FadingOut(4));
        assert!(!fade.release(key), "not pressed -> no extra transition");
        // Reduce motion: direct opacity, no animation attached.
        let mut reduced = HandleFadeState::default();
        assert_eq!(reduced.plan(key, true).opacity, 0.0);
        reduced.hovered(key, true);
        let plan = reduced.plan(key, true);
        assert_eq!(plan.opacity, 1.0);
        assert_eq!(plan.animation, None);
        // All six keys are distinct and map the two side enums correctly.
        let mut indices: Vec<usize> = ResizeHandleKey::ALL.iter().map(|k| k.index()).collect();
        indices.sort_unstable();
        indices.dedup();
        assert_eq!(indices, vec![0, 1, 2, 3, 4, 5]);
        assert_eq!(
            ResizeHandleKey::from(DockResizeSide::Bottom),
            ResizeHandleKey::DockBottom
        );
        assert_eq!(
            ResizeHandleKey::from(SplitResizeSide::Right),
            ResizeHandleKey::SplitRight
        );
    }

    #[test]
    fn prune_unmounted_drops_stale_hover_but_keeps_a_pressed_drag() {
        let mut fade = HandleFadeState::default();
        fade.hovered(ResizeHandleKey::DockLeft, true);
        fade.hovered(ResizeHandleKey::SplitBottom, true);
        fade.hovered(ResizeHandleKey::SplitRight, true);
        fade.press(ResizeHandleKey::SplitRight);
        // Only DockRight and SplitLeft stay mounted; SplitRight is pressed
        // (an in-flight drag) so its Visible phase survives the prune.
        fade.prune_unmounted([false, true, false, true, false, false]);
        assert_eq!(
            fade.phase(ResizeHandleKey::DockLeft),
            HandleFadePhase::Hidden
        );
        assert_eq!(
            fade.phase(ResizeHandleKey::SplitBottom),
            HandleFadePhase::Hidden
        );
        assert_eq!(
            fade.phase(ResizeHandleKey::SplitRight),
            HandleFadePhase::Visible
        );
        // Remounting and hovering starts a fresh fade-in from transparent.
        assert!(fade.hovered(ResizeHandleKey::DockLeft, true));
        assert!(matches!(
            fade.phase(ResizeHandleKey::DockLeft),
            HandleFadePhase::FadingIn(_)
        ));
        // Pointer moved off the pressed split: still Visible while held.
        assert!(fade.hovered(ResizeHandleKey::SplitRight, false));
        assert_eq!(
            fade.phase(ResizeHandleKey::SplitRight),
            HandleFadePhase::Visible
        );
        assert!(fade.release(ResizeHandleKey::SplitRight));
        assert!(matches!(
            fade.phase(ResizeHandleKey::SplitRight),
            HandleFadePhase::FadingOut(_)
        ));
    }
}

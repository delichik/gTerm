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
}

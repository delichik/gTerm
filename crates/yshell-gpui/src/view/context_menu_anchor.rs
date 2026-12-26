//! Window-space anchor math shared by the local row / blank context menus.
//!
//! GPUI's `MouseDownEvent::position` is in window coordinates. A card painted
//! with `.absolute().left(x).top(y)` inside a padded / centered overlay root
//! is offset by that root's own origin (the native tool windows add a `pt(8)`
//! inset on `shell-root`, and the opening dialog animates its top margin), so
//! the local context menus paint through
//! `deferred(anchored().position(point(x, y)))` instead: `anchored` defaults
//! to window coordinates and `deferred` paints above every ancestor's clip
//! mask. This module only decides where that card goes.

/// Gap kept between a clamped context menu and the window edge, in pixels.
pub const CONTEXT_MENU_MARGIN: f32 = 8.0;

/// Window-space top-left of a context-menu card anchored at the pointer.
///
/// `anchor` is the pointer position (`MouseDownEvent::position`), `menu_size`
/// the estimated `(width, height)` of the card and `viewport` the window size
/// `(width, height)` captured when the menu opened. The pointer anchor is kept
/// whenever the whole card fits; otherwise the origin is clamped into
/// `[8, viewport - menu_size - 8]` on each axis. A viewport too small for the
/// card still clamps to the 8 px margin instead of going negative. Non-finite
/// inputs fall back to that margin / zero so a bad value can never produce a
/// `NaN` position.
#[must_use]
pub fn context_menu_origin(
    anchor: (f32, f32),
    menu_size: (f32, f32),
    viewport: (f32, f32),
) -> (f32, f32) {
    let finite = |value: f32| if value.is_finite() { value } else { 0.0 };
    let max_x =
        (finite(viewport.0) - finite(menu_size.0) - CONTEXT_MENU_MARGIN).max(CONTEXT_MENU_MARGIN);
    let max_y =
        (finite(viewport.1) - finite(menu_size.1) - CONTEXT_MENU_MARGIN).max(CONTEXT_MENU_MARGIN);
    (
        finite(anchor.0).clamp(CONTEXT_MENU_MARGIN, max_x),
        finite(anchor.1).clamp(CONTEXT_MENU_MARGIN, max_y),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_pointer_anchor_when_the_card_fits() {
        assert_eq!(
            context_menu_origin((120.0, 80.0), (200.0, 150.0), (1000.0, 700.0)),
            (120.0, 80.0)
        );
        // Exactly at the last fitting position: still untouched.
        assert_eq!(
            context_menu_origin((792.0, 542.0), (200.0, 150.0), (1000.0, 700.0)),
            (792.0, 542.0)
        );
    }

    #[test]
    fn clamps_to_the_right_and_bottom_margins() {
        assert_eq!(
            context_menu_origin((990.0, 690.0), (200.0, 150.0), (1000.0, 700.0)),
            (792.0, 542.0)
        );
        // Far past the edge (e.g. a stale viewport after a resize) still lands
        // on the last fitting origin.
        assert_eq!(
            context_menu_origin((5000.0, 5000.0), (200.0, 150.0), (1000.0, 700.0)),
            (792.0, 542.0)
        );
    }

    #[test]
    fn clamps_to_the_top_and_left_margins() {
        assert_eq!(
            context_menu_origin((-40.0, -3.0), (200.0, 150.0), (1000.0, 700.0)),
            (8.0, 8.0)
        );
        assert_eq!(
            context_menu_origin((0.0, 0.0), (200.0, 150.0), (1000.0, 700.0)),
            (8.0, 8.0)
        );
    }

    #[test]
    fn a_tiny_viewport_never_goes_negative_or_nan() {
        assert_eq!(
            context_menu_origin((50.0, 50.0), (200.0, 150.0), (100.0, 60.0)),
            (8.0, 8.0)
        );
        assert_eq!(
            context_menu_origin((50.0, 50.0), (200.0, 150.0), (0.0, 0.0)),
            (8.0, 8.0)
        );
        assert_eq!(
            context_menu_origin((f32::NAN, f32::INFINITY), (200.0, 150.0), (1000.0, 700.0)),
            (8.0, 8.0)
        );
        assert_eq!(
            context_menu_origin((300.0, 200.0), (f32::NAN, 150.0), (1000.0, 700.0)),
            (300.0, 200.0)
        );
        assert_eq!(
            context_menu_origin((300.0, 200.0), (200.0, 150.0), (f32::NAN, f32::NAN)),
            (8.0, 8.0)
        );
    }
}

//! Shared geometry for the saved-session tree in the Sessions dock and the
//! Sessions Manager.
//!
//! The Host sends a flat pre-order list with a `depth`, so hierarchy is carried
//! visually: a compact 8 px step and one hairline rail per ancestor. Both views
//! call these helpers so their trees stay identical in density and rhythm.

use gpui::{div, prelude::*, px, Div, Pixels, Rgba, Stateful};

use super::theme::Theme;

/// Horizontal inset of the first tree row (before adding depth steps).
pub const BASE_INDENT: f32 = 4.0;
/// Extra horizontal inset per nesting level.
pub const INDENT_STEP: f32 = 8.0;
/// Alpha of the neutral guide rail; uses the existing `text_muted` token.
const GUIDE_OPACITY: f32 = 0.32;
/// Offset of each guide from the start of its ancestor's indent lane (aligned
/// under the parent chevron instead of sitting on the row edge).
const GUIDE_OFFSET: f32 = 5.0;

/// Content start for a row at `depth` (logical pixels).
pub fn indent(depth: usize) -> Pixels {
    px(BASE_INDENT + INDENT_STEP * depth as f32)
}

/// Neutral rail color shared by every ancestor level.
pub fn guide_color(theme: &Theme) -> Rgba {
    theme.text_muted.opacity(GUIDE_OPACITY)
}

/// Internal builder shared by the `Div` and `Stateful<Div>` implementations.
/// Keeping the concrete row type lets callers pipe guided rows into
/// `accessibility::with_tooltip`, which requires an identified `Stateful<Div>`.
pub trait WithGuideRails: Sized {
    fn with_guide_rails(self, depth: usize, theme: &Theme) -> Self;
}

impl WithGuideRails for Div {
    fn with_guide_rails(mut self, depth: usize, theme: &Theme) -> Self {
        self = self.relative();
        let color = guide_color(theme);
        for level in 0..depth {
            self = self.child(
                div()
                    .absolute()
                    .left(px(BASE_INDENT + GUIDE_OFFSET + INDENT_STEP * level as f32))
                    .top(px(0.0))
                    .bottom(px(0.0))
                    .w(px(1.0))
                    .bg(color),
            );
        }
        self
    }
}

impl WithGuideRails for Stateful<Div> {
    fn with_guide_rails(mut self, depth: usize, theme: &Theme) -> Self {
        self = self.relative();
        let color = guide_color(theme);
        for level in 0..depth {
            self = self.child(
                div()
                    .absolute()
                    .left(px(BASE_INDENT + GUIDE_OFFSET + INDENT_STEP * level as f32))
                    .top(px(0.0))
                    .bottom(px(0.0))
                    .w(px(1.0))
                    .bg(color),
            );
        }
        self
    }
}

/// Draw one 1px full-height guide per ancestor level on `row`, preserving the
/// row's concrete type (`Div` stays `Div`, `Stateful<Div>` stays stateful).
///
/// The caller lays rows out without a vertical gap so consecutive guides meet
/// into continuous rails. The root row (`depth == 0`) draws nothing.
pub fn with_guides<T: WithGuideRails>(row: T, depth: usize, theme: &Theme) -> T {
    row.with_guide_rails(depth, theme)
}

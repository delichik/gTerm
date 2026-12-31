//! Shared Ink & Paper visual vocabulary for dialogs and modal overlays.
//!
//! Forms use `settings_style`; dialogs use this module for the shared card,
//! title hierarchy and action row. The boxed badge is reserved for prompts
//! whose identity or consequence matters (auth, MCP consent, Quick Connect,
//! destructive confirmations); routine prompts use `header_text` alone.
//! Host actions and keyboard behavior stay in each caller.

use gpui::{div, prelude::*, px, Div, FontWeight, SharedString};

use super::icons;
use super::theme::Theme;

/// Radius of a floating in-window dialog card.
pub(crate) const DIALOG_RADIUS: f32 = 12.0;
/// Standard inner padding of floating dialog cards.
pub(crate) const DIALOG_PAD: f32 = 24.0;

/// Semantic tint of the 34px dialog header badge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DialogBadgeTone {
    Accent,
    Critical,
    Neutral,
}

/// Floating modal card surface: elevated paper, stronger hairline and a soft
/// shadow. Callers add `id`, role, width and event handlers.
pub(crate) fn modal_card(theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .rounded(px(DIALOG_RADIUS))
        .border_1()
        .border_color(theme.menu_border)
        .bg(theme.overlay_bg)
        .shadow_lg()
}

/// 34px rounded icon badge for emphasised dialog headers. Do not add it to
/// routine prompts: the title block alone carries those.
pub(crate) fn header_badge(icon_name: &'static str, tone: DialogBadgeTone, theme: &Theme) -> Div {
    let (bg, fg, border) = match tone {
        DialogBadgeTone::Accent => (theme.accent_soft, theme.accent, theme.accent.opacity(0.28)),
        DialogBadgeTone::Critical => (
            theme.critical.opacity(0.12),
            theme.critical,
            theme.critical.opacity(0.35),
        ),
        DialogBadgeTone::Neutral => (theme.control_bg, theme.text_secondary, theme.border),
    };
    div()
        .flex_none()
        .size(px(34.0))
        .rounded(px(9.0))
        .border_1()
        .border_color(border)
        .bg(bg)
        .flex()
        .items_center()
        .justify_center()
        .child(icons::icon(icon_name, 16.0, fg))
}

/// Title block for a floating dialog: 19px semibold title with an optional
/// single-line 12.5px muted description.
pub(crate) fn header_text(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    theme: &Theme,
) -> Div {
    let description: SharedString = description.into();
    let mut col = div().flex().flex_col().gap_1().flex_1().min_w_0().child(
        div()
            .text_size(px(19.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme.text_primary)
            .child(title.into()),
    );
    if !description.is_empty() {
        col = col.child(
            div()
                .text_size(px(12.5))
                .text_color(theme.text_secondary)
                .child(description),
        );
    }
    col
}

/// Complete left-aligned emphasised header (badge + title block) for auth,
/// MCP consent, Quick Connect and destructive confirmations. Routine prompts
/// use `header_text` instead so the boxed badge stays meaningful.
pub(crate) fn dialog_header(
    icon_name: &'static str,
    tone: DialogBadgeTone,
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    theme: &Theme,
) -> Div {
    div()
        .flex()
        .flex_row()
        .items_start()
        .gap_3()
        .w_full()
        .min_w_0()
        .child(header_badge(icon_name, tone, theme))
        .child(header_text(title, description, theme))
}

/// Right-aligned action row for floating dialogs (cards already own padding).
pub(crate) fn modal_actions() -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_end()
        .gap_2()
        .w_full()
        .flex_none()
}

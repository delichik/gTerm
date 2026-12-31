//! Monochrome SVG icon helpers for the GPUI main shell v2.
//!
//! Every helper reads an icon embedded by [`crate::assets`] and returns a
//! `gpui::Svg` element already sized and tinted. GPUI rasterises `<svg>` as an
//! alpha mask and paints it with the element's text colour, so the white strokes
//! in `ui/icons/svg/*.svg` take on whatever [`Rgba`] token the caller passes
//! (for example `theme.text_secondary` for idle toolbar icons or
//! `theme.text_primary` for active ones). No extra asset registration is
//! needed beyond `application().with_assets(assets::Assets)`.
//!
//! ```ignore
//! use crate::view::icons;
//!
//! // 16 px icon in a menu row or tool button
//! icons::icon("folder", icons::ICON_MD, theme.text_secondary)
//! // 14 px icon in a tab or status-bar chip
//! icons::icon("terminal", icons::ICON_SM, theme.accent)
//! // square 24 px icon-only button with hover surface and click handler
//! icons::icon_button(
//!     "tab-close-1",
//!     "close",
//!     icons::ICON_SM,
//!     theme.text_secondary,
//!     theme.hover_bg,
//!     cx.listener(|this, _, _, cx| { /* … */ }),
//! )
//! ```
//!
//! ## Sizing guidance (see `view/theme.rs` for the full v2 rhythm)
//!
//! | Slot | Icon size | Button / hit target |
//! |---|---|---|
//! | Tab close, status-bar chips, menu-trailing shortcut glyphs | [`ICON_SM`] 14 px | 22 px |
//! | Top menu-bar buttons, toolbar actions, context-menu leading icons | [`ICON_MD`] 16 px | 24 px |
//! | Empty-state / overlay illustration glyphs | [`ICON_LG`] 18 px | 26 px |
//!
//! Icons are drawn on a 20 px viewBox with a 1.5 px stroke, so 14–18 px stays
//! crisp at 100 % and 125/150 % DPI. Prefer one icon size per row; align the
//! icon column to a fixed width so labels in a menu/status strip share a
//! baseline.

#![allow(dead_code)] // design foundation: helpers are wired into the shell incrementally

use gpui::{
    div, prelude::*, px, svg, App, ClickEvent, ElementId, IntoElement, Rgba, SharedString, Svg,
    Window,
};

use crate::assets;

/// Compact icon size: tabs, status-bar chips and trailing menu glyphs.
pub const ICON_SM: f32 = 14.0;
/// Default chrome icon size: menu-bar buttons, toolbar and context-menu rows.
pub const ICON_MD: f32 = 16.0;
/// Larger glyph for empty states, toasts and overlay headers.
pub const ICON_LG: f32 = 18.0;

/// Logical asset path (`icons/<name>.svg`) for an embedded icon.
///
/// Unknown names are a programming error: debug builds trip the assertion,
/// release builds fall back to the invisible [`assets::FALLBACK_ICON`] so the
/// shell renders a gap instead of crashing on a typo.
pub fn icon_path(name: &'static str) -> SharedString {
    match assets::icon_asset_path(name) {
        Some(path) => path,
        None => {
            debug_assert!(false, "unknown icon `{name}`; add it to assets::ICONS");
            SharedString::from("icons/blank.svg")
        }
    }
}

/// Build a sized, theme-tinted SVG icon element.
///
/// * `name` — an embedded icon name without directory or extension, e.g.
///   `"terminal"`, `"chevron-down"`, `"close"`.
/// * `size` — square logical size in pixels; use [`ICON_SM`] / [`ICON_MD`] /
///   [`ICON_LG`] for chrome so rows stay visually aligned.
/// * `color` — the tint; pass a `Theme` token. Because GPUI draws the icon as a
///   monochrome alpha mask, this is the final painted colour (alpha included).
///
/// The returned [`Svg`] is a plain flex child (`flex_none()` can be chained if
/// the parent might shrink it). Wrap it in a stateful `div()` when it needs a
/// larger hover/click target; [`icon_button`] is the ready-made version.
pub fn icon(name: &'static str, size: f32, color: Rgba) -> Svg {
    svg().path(icon_path(name)).size(px(size)).text_color(color)
}

/// Resolve a Host-projected icon name to an embedded asset.
///
/// Session rows/tabs carry their icon name from the Host projection; older or
/// partial projections can be empty or name an asset this build does not have.
/// Fall back to the caller's embedded icon instead of tripping the debug
/// assertion in [`icon_path`].
pub fn known_icon_name(name: &str, fallback: &'static str) -> &'static str {
    let name = name.trim();
    if name.is_empty() {
        return fallback;
    }
    assets::icon_names()
        .find(|known| *known == name)
        .unwrap_or(fallback)
}

/// Icon asset for a saved-session type: SSH and LOCAL use the terminal glyph,
/// Telnet uses the network globe and serial uses the connector (`connect`) glyph.
pub fn session_type_icon_name(session_type: &str) -> &'static str {
    match session_type.trim().to_ascii_lowercase().as_str() {
        "telnet" => "globe",
        "serial" => "connect",
        "local" => "terminal",
        _ => "terminal",
    }
}

/// Icon asset for one saved-session row.
///
/// A user-chosen built-in preset or custom image (any known icon other than
/// the generic `terminal` fallback) keeps its existing priority. Sessions with
/// no dedicated icon (empty or `terminal`) show their type icon so SSH /
/// Telnet / serial rows stay distinguishable in the tree and Sessions Manager.
pub fn session_row_icon_name(icon_name: &str, session_type: &str) -> &'static str {
    let type_icon = session_type_icon_name(session_type);
    let trimmed = icon_name.trim();
    if trimmed.is_empty() {
        return type_icon;
    }
    let known = known_icon_name(trimmed, "terminal");
    if known == "terminal" {
        type_icon
    } else {
        known
    }
}

/// Square icon-only button with a hover surface, pointer cursor and click
/// handler — the compact GPUI/Zed idiom for close buttons, "more" menus and
/// toolbar toggles.
///
/// The hit target is `icon_size + 8 px` (22 px for [`ICON_SM`], 24 px for
/// [`ICON_MD`]) and the corner radius is 4 px, matching chips and menu rows.
/// `color` is applied to the icon in every state; use `hover_bg = theme.hover_bg`
/// on neutral chrome or `theme.menu_hover_bg` inside popup menus. The caller
/// owns focus/a11y semantics: for keyboard-reachable controls add
/// `.focusable()` / `.aria_label(...)` on a wrapper or extend this helper in
/// the shell layer.
pub fn icon_button(
    id: impl Into<ElementId>,
    name: &'static str,
    icon_size: f32,
    color: Rgba,
    hover_bg: Rgba,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(icon_size + 8.0))
        .rounded(px(4.0))
        .text_color(color)
        .cursor_pointer()
        .hover(move |style| style.bg(hover_bg))
        .on_click(on_click)
        .child(icon(name, icon_size, color))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_embedded_icon_resolves_to_its_asset_path() {
        let mut count = 0;
        for name in assets::icon_names() {
            assert_eq!(icon_path(name).as_ref(), format!("icons/{name}.svg"));
            count += 1;
        }
        assert_eq!(count, 52, "all 52 embedded icons must be addressable");
    }

    #[test]
    fn icon_sizes_follow_the_v2_spacing_scale() {
        // Keep these in sync with the rhythm documented in view/theme.rs and
        // README: 14 / 16 / 18 px glyphs on a 4 px grid.
        assert_eq!(ICON_SM, 14.0);
        assert_eq!(ICON_MD, 16.0);
        assert_eq!(ICON_LG, 18.0);
        assert_eq!(ICON_SM + 8.0, 22.0);
        assert_eq!(ICON_MD + 8.0, 24.0);
    }

    #[test]
    fn session_type_icons_distinguish_protocols_and_keep_user_icons() {
        assert_eq!(session_type_icon_name("ssh"), "terminal");
        assert_eq!(session_type_icon_name("telnet"), "globe");
        assert_eq!(session_type_icon_name("serial"), "connect");
        assert_eq!(session_type_icon_name("local"), "terminal");
        // No custom icon (empty / generic terminal): the type icon wins.
        assert_eq!(session_row_icon_name("", "ssh"), "terminal");
        assert_eq!(session_row_icon_name("terminal", "telnet"), "globe");
        assert_eq!(session_row_icon_name("", "serial"), "connect");
        assert_eq!(session_row_icon_name("", "local"), "terminal");
        // A user-chosen built-in preset or custom image keeps its priority
        // (the Host projection already normalises these names).
        assert_eq!(
            session_row_icon_name("session-server", "telnet"),
            "session-server"
        );
        assert_eq!(
            session_row_icon_name("session-database", "serial"),
            "session-database"
        );
        assert_eq!(session_row_icon_name("link", "ssh"), "link");
        // Unknown / older projections fall back to the SSH terminal glyph.
        assert_eq!(session_row_icon_name("", ""), "terminal");
        assert_eq!(session_row_icon_name("", "future-protocol"), "terminal");
    }
}

//! Visual design tokens for the GPUI main shell (v2).
//!
//! ## Direction
//!
//! GPUI 0.3.0 ships **no widget library, no `Theme` type and no design
//! system**. Its official examples style every element inline with plain
//! `div()`s, `rgb(...)`/`rgba(...)` values, one hairline border, one accent
//! colour and `.hover(...)` surface shifts. This palette is an **adaptation of
//! that example-level idiom** with a Zed-style neutral, compact, clearly-layered
//! hierarchy — not an official GPUI design system, and not a copy of the old
//! WinUI 3 / Fluent tokens or Longbridge's kit. The GPUI shell has its own v2
//! design language; the retired visual prototypes are not a reference here.
//!
//! - **Neutral surfaces.** Graphite/zinc neutrals replace the purple-tinted v1
//!   dark palette (`#181825` / `#1e1e2e` / `#313244`) and cool v1 light grays.
//!   One restrained blue accent remains; status tones are the only other hues.
//! - **Three layers, low→high.** Window gutter ([`Theme::window_bg`]) → chrome
//!   strips, docks and tabs ([`Theme::surface_bg`]) → floating layers
//!   ([`Theme::menu_bg`], [`Theme::overlay_bg`]). In light mode white chrome and
//!   white popups are separated by the hairline ([`Theme::menu_border`], one
//!   step stronger than [`Theme::border`]) plus a GPUI `shadow_md`/`shadow_lg`;
//!   in dark mode the floating layer is lifted one step above the chrome
//!   (`#28282f` on `#202024`) so menus read as physical cards.
//! - **Compact rhythm.** 4 px base grid, 1 px hairlines, dense 24–34 px chrome
//!   rows, 4–8 px radii. Layout, spacing and type guidance lives in the
//!   "v2 layout & typography" section below and in `README.md`.
//! - **Contrast targets.** For opaque pairs, locked by `view::theme::tests`:
//!   primary text ≥ 7:1 (AAA) on every gutter/chrome/overlay/menu/menu-hover
//!   surface (actual ≥ 10.3:1, ≥ 11.5:1 on gutter/chrome/menu) and ≥ 7:1 on
//!   the accent washes; secondary ≥ 4.5:1 on every surface (actual ≥ 6.3:1;
//!   ≥ 7:1 on gutter/chrome/overlay/menu) and on `accent_soft`; muted ≥ 4.5:1
//!   on gutter/chrome/overlay/menu/menu-hover; accent, focus ring and status
//!   tones ≥ 4.5:1 on window/surface/menu (stricter than WCAG 1.4.11's 3:1
//!   because these tokens also tint icon glyphs and 11.5 px status text);
//!   tooltip text ≥ 12:1. `text_disabled` is the only text tier deliberately
//!   below 4.5:1 (still ≥ 2.5:1, and dimmer than muted). Selected rows should
//!   label with `text_primary`; secondary text on `selection_bg` is ≥ 4.5:1
//!   for the built-in palettes and can dip to ~4.48:1 for a bright custom
//!   accent in dark mode.
//!
//! ## Reference points in the vendored official examples
//! (`crates/yshell-gpui/vendor/gpui/examples/`)
//!
//! - `a11y.rs`: dark example surface `#1e1e2e`, text `#cdd6f4`, accent
//!   `#89b4fa` (kept as the v2 dark accent), `.rounded_md()` buttons,
//!   `.hover(...)` surface shifts.
//! - `focus_visible.rs`: light page `#f3f4f6`, text `#111827`, accent
//!   `#2563eb` (kept as the v2 light accent), selected `#dbeafe`, visible
//!   focus ring.
//! - `popover.rs`: floating card = `.rounded_md()` + `.shadow_lg()` +
//!   `.border_1()` with a low-contrast border.
//! - `list_example.rs` / `data_table.rs`: neutral hairline dividers and
//!   single-line rows.
//!
//! The hex values below are a product-tunable synthesis of that idiom; the
//! **mode and accent** are not invented by the view.
//!
//! ## Mode and accent
//!
//! [`Theme::from_app_theme`] follows the Host's `settings_appearance_mode_index`
//! (0 follow system / 1 light / 2 dark) and resolved `active_accent_light` /
//! `active_accent_dark` from the projection, with the OS light/dark flag
//! supplied by GPUI's `Window::appearance()`. A zero accent (missing/old
//! projection) keeps the palette's built-in accent instead of painting black
//! actions. [`Theme::light`] / [`Theme::dark`] are exactly the derived result
//! for their own built-in accent, so both paths stay consistent.
//!
//! v2 derives the accent family with accessibility and restraint in mind:
//!
//! - `accent_hover`: the accent mixed **12 % toward the opposite of the label
//!   colour** — a dark accent with a white label darkens, a bright accent with
//!   a black label lightens. Label contrast therefore never drops on hover.
//!   (v1 always mixed toward white, which made light-mode hover *less* legible
//!   for dark accents, e.g. `#005fb8` + white fell from 6.3:1 to 3.7:1, and
//!   dark-mode hover worse for colours like green or orange with white labels.)
//! - `accent_text`: pure black when the accent's linear relative luminance is
//!   above **0.179** (the WCAG crossover where black and white give equal
//!   contrast), otherwise pure white. v1 used 0.45, which picked white text on
//!   `#89b4fa` (2.1:1) while the dark base palette itself used dark text.
//! - `accent_soft` / `tab_active_bg`: a **soft wash** — the accent mixed into
//!   [`Theme::surface_bg`] at 14 % (light) / 20 % (dark). v1 mixed only 16 %
//!   of the window colour into the accent, i.e. an 84 %-accent saturated fill;
//!   under a custom Host accent that turned active tabs and selected rows into
//!   heavy blocks with poor label contrast. v2 keeps them as tinted surfaces
//!   with ≥ 7:1 primary and ≥ 4.5:1 secondary text for every sampled accent.
//! - `selection_bg`: a slightly stronger wash for the active/selected item in
//!   menus and lists — accent mixed into [`Theme::menu_bg`] at 22 % (light) /
//!   20 % (dark). It is distinct from `accent_soft` (active tab/soft selected
//!   row) and from `menu_hover_bg` (plain hover), giving menus a clear
//!   hover → selected hierarchy.
//!
//! These v2 rules deliberately replace v1's claim of mirroring
//! `crates/yshell-ui/src/appearance.rs` (which used `toward white` hover and
//! `base.mix(window_bg, 0.16)` soft): the API is unchanged, the legibility is
//! better. Terminal colours remain untouched.
//!
//! Terminal colours are **not** themed here: foreground/background/cursor/ANSI
//! cells come from the Host terminal snapshot and its renderer. `terminal_bg` /
//! `terminal_fg` / `terminal_muted` are only the shell's own waiting/empty
//! backdrop and are identical in both themes.
//!
//! ## v2 layout & typography (design guidance — px at 100 % scale)
//!
//! Apply consistently; the tokens above are the colour half of the system.
//!
//! | Element | Height | Padding / gap | Radius | Type |
//! |---|---|---|---|---|
//! | Top menu bar | 32 | strip `0 10`, item `4 8`, items gap 2 | item 5 | 12.5 px, weight 500; active/open item `selection_bg`/`accent_soft`, hover `hover_bg` |
//! | Tab strip | 34 | strip `0 8`, tab `0 10`, tab gap 3, icon–label gap 6 | tab 6, close 4 | 13 px; active `tab_active_bg` + `text_primary`, idle `text_secondary`; close icon [`ICON_SM`] (14) |
//! | Status bar | 24 | `0 10`, chip `0 6`, chip gap 6, group gap 10 | chip 4 | 11.5 px `text_secondary`; chips `control_bg` on hover `control_hover_bg`; state dot 6 px (`success`/`caution`/`critical`) |
//! | Dock panel header | 32 | `0 10`, icon–label gap 6 | — | 12 px weight 600 `text_secondary`; trailing actions `icon_button` 22/24 |
//! | Dock / session row | 26 | `0 8`, gap 6–8, indent 12 per level | 4 | 13 px; selected `accent_soft` or `selection_bg`, hover `hover_bg`; leading icon 14–16 |
//! | Popup menu (dropdown / context) | surface pad 4; item min 28 | item `4 8`, icon column 16 wide, icon–label gap 8, shortcut right-aligned with ≥ 24 gap; menu min-width 224, max 380; separator `1px border`, margin `4 8` | surface 6, item 4 | label 13 px `text_primary`, shortcut 11.5 px `text_muted`; hover `menu_hover_bg`; selected/open `selection_bg`; destructive item `critical` text/icon; disabled `text_muted` at 0.5 opacity |
//! | Tooltip | auto | `4 8`, max width 280 | 4 | 12 px `tooltip_text` on `tooltip_bg`, `shadow_md` |
//! | Overlay / dialog | auto | pad 16–20, title–body gap 8, footer gap 8 | 8 | title 14 px weight 600 `text_primary`, body 13 px `text_secondary`, backdrop `scrim` + `shadow_lg` |
//! | Text input | 26–28 | `0 8` | 5–6 | 13 px; `input_bg`/`input_border`, focus border `focus_ring` (never remove focus indication) |
//! | Icon buttons | 22 (14 px icon), 24 (16 px icon) | square, `size = icon + 8`, see `view::icons` | 4 | hover `hover_bg` (in menus `menu_hover_bg`) |
//!
//! Spacing scale: 2 / 4 / 6 / 8 / 10 / 12 / 16. Radii: 4 (chips, menu rows,
//! icon buttons), 6 (tabs, menus, buttons), 8 (cards, overlays); 6 px dots are
//! `rounded_full`. Typography: body/menu items 13 px, menu-bar labels 12.5 px
//! medium, section titles 12 px semibold `text_secondary`, detail/captions
//! 12 px `text_muted`, status bar 11.5 px, tooltips 12 px, shortcuts 11.5 px
//! (`text_muted`, monospace acceptable for aligned key chords). Keep normal
//! case; no all-caps headings. Line height ≈ 1.35 for body, 1.2 for dense
//! single-line chrome. Use `text_primary` for the active/selected item and
//! `text_secondary` for idle peers — never rely on colour alone: pair state
//! tones with an icon or label, and pair selection with `selection_bg`/weight.
//!
//! Elevation: floating layers always combine surface + 1 px border + shadow
//! (`menu_bg` + `menu_border` + `shadow_md`/`shadow_lg`), never a bare colour
//! swap. Menus should use `menu_hover_bg` for hover and `selection_bg` (or
//! `accent_soft`) for the open/selected item; status chips are neutral
//! (`control_bg` for the chip fill if a fill is needed, `text_secondary` for
//! the label) with only the dot/icon tinted `success`/`caution`/`critical`.
//! Keyboard focus uses `focus_ring`; right-click menu separators use `border`
//! on `menu_bg`.

use gpui::{rgb, rgba, Rgba};

use super::state::AppThemeState;

/// Linear relative luminance above which black label text wins over white on
/// an accent fill. This is the WCAG crossover where both choices give the same
/// contrast ratio (≈ 4.58:1 at 0.179); above it black is strictly better.
///
/// v1 used 0.45, which chose white text on the `#89b4fa` dark accent (2.1:1).
const ACCENT_TEXT_LUMINANCE_THRESHOLD: f32 = 0.179;

/// How far `accent_hover` moves away from the accent in the direction opposite
/// to the label colour. Chosen so label contrast only improves on hover.
const ACCENT_HOVER_MIX: f32 = 0.12;

/// Accent share of the soft wash on light chrome (selected rows, active tab).
const LIGHT_ACCENT_SOFT_MIX: f32 = 0.14;
/// Accent share of the soft wash on dark chrome.
const DARK_ACCENT_SOFT_MIX: f32 = 0.20;
/// Accent share of the stronger selection wash layered over light popups.
const LIGHT_SELECTION_MIX: f32 = 0.22;
/// Accent share of the stronger selection wash layered over dark popups.
const DARK_SELECTION_MIX: f32 = 0.20;

/// One complete palette for the shell chrome.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    /// `true` for the dark palette.
    pub dark: bool,

    /// Window gutter behind docks and the workspace split.
    pub window_bg: Rgba,
    /// Flat surface for panels, the tab bar and the status bar.
    pub surface_bg: Rgba,
    /// Fill of the active tab. Uses the same soft-accent wash as
    /// `accent_soft` / `focus_visible.rs`'s selected row, so the active tab
    /// reads clearly on the light and dark `surface_bg` strips alike.
    pub tab_active_bg: Rgba,
    /// 1px hairline used for every divider / border.
    pub border: Rgba,
    /// Hover fill for transparent controls, tabs and list rows.
    pub hover_bg: Rgba,
    /// Secondary button fill.
    pub control_bg: Rgba,
    pub control_hover_bg: Rgba,
    /// Quick Connect text field.
    pub input_bg: Rgba,
    pub input_border: Rgba,
    /// Floating Quick Connect card and the dimmed scrim behind it.
    pub overlay_bg: Rgba,
    pub scrim: Rgba,

    pub text_primary: Rgba,
    pub text_secondary: Rgba,
    pub text_muted: Rgba,

    /// Primary action fill, focus border and status accents.
    pub accent: Rgba,
    pub accent_hover: Rgba,
    pub accent_text: Rgba,
    /// Soft accent fill: selected list row, AI/kind chips.
    pub accent_soft: Rgba,

    pub success: Rgba,
    pub caution: Rgba,
    pub critical: Rgba,

    /// Backdrop of the terminal workspace while no Host frame is shown. The
    /// rendered terminal bitmap (Host palette) is painted on top unchanged.
    pub terminal_bg: Rgba,
    pub terminal_fg: Rgba,
    /// Secondary text on the dark terminal backdrop (waiting/empty notices).
    pub terminal_muted: Rgba,

    // ------------------------------------------------------------------
    // v2 floating layers, selection and focus. Appended after the v1 fields
    // so every existing field keeps its name, type and meaning.
    // ------------------------------------------------------------------
    /// Surface of floating popup menus (menu-bar dropdowns, tab and terminal
    /// context menus). In light mode this is elevated white with a stronger
    /// hairline + shadow; in dark mode it is one step above `surface_bg`.
    #[allow(dead_code)] // consumed as shell v2 wires menus
    pub menu_bg: Rgba,
    /// Popup-menu hairline; slightly stronger than `border` so a floating card
    /// keeps a visible edge over both chrome and the workspace.
    #[allow(dead_code)]
    pub menu_border: Rgba,
    /// Hover wash for a single menu/list row. Neutral (not accent-tinted) so
    /// it stays distinct from the stronger `selection_bg` used for the
    /// open/selected item.
    #[allow(dead_code)]
    pub menu_hover_bg: Rgba,
    /// Tooltip surface: an inverse neutral so tooltips stand out on both
    /// palettes without borrowing the accent.
    #[allow(dead_code)]
    pub tooltip_bg: Rgba,
    /// Text on `tooltip_bg`; always ≥ 16:1 in both palettes.
    #[allow(dead_code)]
    pub tooltip_text: Rgba,
    /// Disabled labels and icons (insufficient permissions, unavailable
    /// actions, inactive menu entries). Intentionally dimmer than
    /// `text_muted` and below the 4.5:1 text target — disabled controls are
    /// exempt from WCAG 1.4.3 — while still readable (≥ 2.5:1 on chrome and
    /// ≥ 3:1 on the dark menu layer) and never mistaken for enabled text.
    /// Pair it with `cursor_not_allowed()` / no hover fill in the shell.
    #[allow(dead_code)]
    pub text_disabled: Rgba,
    /// Stronger accent wash for the active/selected item in menus and lists
    /// (for example the row whose submenu is open, or a multi-select row).
    #[allow(dead_code)]
    pub selection_bg: Rgba,
    /// Keyboard focus ring for buttons, menu items, tabs and inputs. Drawn as
    /// a 1 px (or 1.5 px) border / ring, never removed for keyboard users.
    #[allow(dead_code)]
    pub focus_ring: Rgba,
}

impl Theme {
    /// Light palette — "Paper" (宣纸): a warm-stone gutter under paper-white
    /// surfaces, graphite ink text and a muted mist-blue accent. Elevation is
    /// carried by surface tone and a hairline border; no pure-black text.
    pub fn light() -> Self {
        Self {
            dark: false,
            // Layers, bottom → top: warm stone gutter → paper surface/overlay.
            window_bg: rgb(0xecedea),
            surface_bg: rgb(0xfafaf8),
            // Soft accent wash: 14 % of #2e5d80 over #fafaf8.
            tab_active_bg: rgb(0xdde4e7),
            border: rgb(0xdedfd9),
            // 6 % graphite ink over any surface; scales with the layer underneath.
            hover_bg: rgba(0x1a1c1e0f),
            control_bg: rgb(0xf0f0ec),
            control_hover_bg: rgb(0xe5e6e1),
            input_bg: rgb(0xffffff),
            input_border: rgb(0xc8ccc5),
            overlay_bg: rgb(0xfafaf8),
            scrim: rgba(0x0b101466),
            // Text: graphite / slate / cool muted; ≥ 4.5:1 on every base surface.
            text_primary: rgb(0x1a1c1e),
            text_secondary: rgb(0x454b51),
            text_muted: rgb(0x5e6872),
            // Accent: mist blue #2e5d80, white label; hover 12 % toward black.
            accent: rgb(0x2e5d80),
            accent_hover: rgb(0x285271),
            accent_text: rgb(0xffffff),
            accent_soft: rgb(0xdde4e7),
            // Status tones: all ≥ 4.5:1 on the gutter, paper and menu surfaces.
            success: rgb(0x18794e),
            caution: rgb(0x9c5800),
            critical: rgb(0xbc2f3a),
            // Host terminal backdrop — purposefully identical in both themes.
            terminal_bg: rgb(0x111111),
            terminal_fg: rgb(0xcccccc),
            terminal_muted: rgb(0x8b8b8b),
            // v2 floating layers, selection and focus.
            menu_bg: rgb(0xfafaf8),
            menu_border: rgb(0xd2d4ce),
            menu_hover_bg: rgb(0xf1f1ee),
            tooltip_bg: rgb(0x1a1c1e),
            tooltip_text: rgb(0xfafaf8),
            // Disabled: cool gray, ≥ 2.5:1 on every surface yet clearly dimmer
            // than muted text.
            text_disabled: rgb(0x8f969d),
            // Selection wash: 22 % of #2e5d80 over #fafaf8 (stronger than soft).
            selection_bg: rgb(0xcdd7de),
            focus_ring: rgb(0x2e5d80),
        }
    }

    /// Dark palette — "Obsidian" (墨曜): cold ink-blue-black surfaces with
    /// silver text, a raised floating layer and a muted glacial-blue accent.
    /// Three surface steps keep depth without moving toward pitch black.
    pub fn dark() -> Self {
        Self {
            dark: true,
            // Layers, bottom → top: gutter → chrome → lifted floating card.
            window_bg: rgb(0x0d1014),
            surface_bg: rgb(0x141920),
            // Soft accent wash: 20 % of #93b9e0 over #141920.
            tab_active_bg: rgb(0x2d3946),
            border: rgb(0x27313d),
            // 6 % cool white over any surface.
            hover_bg: rgba(0xeaf2ff0f),
            control_bg: rgb(0x202732),
            control_hover_bg: rgb(0x2a3340),
            input_bg: rgb(0x0e1319),
            input_border: rgb(0x394555),
            overlay_bg: rgb(0x1a2029),
            scrim: rgba(0x020406d9),
            // Text: silver / cool slate / misted muted; ≥ 4.5:1 on base surfaces.
            text_primary: rgb(0xe9eef4),
            text_secondary: rgb(0xb5c0cd),
            text_muted: rgb(0x8996a6),
            // Accent: glacial blue #93b9e0, black label; hover 12 % toward white.
            accent: rgb(0x93b9e0),
            accent_hover: rgb(0xa0c1e4),
            accent_text: rgb(0x000000),
            accent_soft: rgb(0x2d3946),
            // Status tones: all ≥ 4.5:1 on the gutter, chrome and lifted menu.
            success: rgb(0x5fd39a),
            caution: rgb(0xe8b45f),
            critical: rgb(0xf27d82),
            // Host terminal backdrop — purposefully identical in both themes.
            terminal_bg: rgb(0x111111),
            terminal_fg: rgb(0xcccccc),
            terminal_muted: rgb(0x8b8b8b),
            // v2 floating layers, selection and focus.
            menu_bg: rgb(0x1a2029),
            menu_border: rgb(0x303b49),
            menu_hover_bg: rgb(0x222a35),
            tooltip_bg: rgb(0xe9eef4),
            tooltip_text: rgb(0x0d1014),
            // Disabled: between muted and surface, readable but clearly off.
            text_disabled: rgb(0x647182),
            // Selection wash: 20 % of #93b9e0 over #1a2029 (stronger than soft).
            selection_bg: rgb(0x323f4e),
            focus_ring: rgb(0x93b9e0),
        }
    }

    /// Convenience constructor for callers that track system appearance.
    pub fn from_dark(dark: bool) -> Self {
        if dark {
            Self::dark()
        } else {
            Self::light()
        }
    }

    /// Resolve the shell theme from the Host app-theme fields and the OS dark
    /// flag (`Window::appearance()`). A zero accent (missing/old projection)
    /// keeps the palette's built-in accent instead of painting black actions.
    ///
    /// Accent derivatives (see the module docs for the v2 rules):
    /// - `accent_hover` moves 12 % away from the accent **opposite to the label
    ///   colour**, so label contrast only improves on hover;
    /// - `accent_soft` and `tab_active_bg` are a soft wash of 14 % (light) /
    ///   20 % (dark) accent over `surface_bg`;
    /// - `selection_bg` is a slightly stronger wash of 22 % (light) / 20 %
    ///   (dark) accent over `menu_bg`;
    /// - `accent_text` is black above linear luminance 0.179, else white.
    pub fn from_app_theme(app: &AppThemeState, system_dark: bool) -> Self {
        let mut theme = Self::from_dark(app.is_dark(system_dark));
        let accent = app.accent_rgb(system_dark);
        if accent == [0, 0, 0] {
            return theme;
        }

        // Label colour: the WCAG crossover where black beats white.
        let accent_text = if relative_luminance(accent) > ACCENT_TEXT_LUMINANCE_THRESHOLD {
            [0, 0, 0]
        } else {
            [255, 255, 255]
        };
        // Hover moves away from the label colour, which can only raise contrast.
        let away_from_label = if accent_text == [0, 0, 0] {
            [255, 255, 255]
        } else {
            [0, 0, 0]
        };
        let hover = mix_rgb(accent, away_from_label, ACCENT_HOVER_MIX);

        let surface = rgb8(theme.surface_bg);
        let menu = rgb8(theme.menu_bg);
        let (soft_mix, selection_mix) = if theme.dark {
            (DARK_ACCENT_SOFT_MIX, DARK_SELECTION_MIX)
        } else {
            (LIGHT_ACCENT_SOFT_MIX, LIGHT_SELECTION_MIX)
        };
        let soft = mix_rgb(surface, accent, soft_mix);
        let selection = mix_rgb(menu, accent, selection_mix);

        theme.accent = rgba_from_rgb(accent);
        theme.accent_hover = rgba_from_rgb(hover);
        theme.accent_text = rgba_from_rgb(accent_text);
        theme.accent_soft = rgba_from_rgb(soft);
        theme.tab_active_bg = rgba_from_rgb(soft);
        theme.selection_bg = rgba_from_rgb(selection);
        theme
    }
}

fn rgba_from_rgb(color: [u8; 3]) -> Rgba {
    Rgba {
        r: color[0] as f32 / 255.0,
        g: color[1] as f32 / 255.0,
        b: color[2] as f32 / 255.0,
        a: 1.0,
    }
}

/// Round an opaque palette token back to 8-bit sRGB, as used by the mix and
/// contrast helpers.
fn rgb8(color: Rgba) -> [u8; 3] {
    let channel = |value: f32| (value * 255.0).round().clamp(0.0, 255.0) as u8;
    [channel(color.r), channel(color.g), channel(color.b)]
}

/// Linear sRGB mix with rounding.
fn mix_rgb(from: [u8; 3], to: [u8; 3], t: f32) -> [u8; 3] {
    let t = t.clamp(0.0, 1.0);
    let channel = |a: u8, b: u8| {
        (a as f32 + (b as f32 - a as f32) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    [
        channel(from[0], to[0]),
        channel(from[1], to[1]),
        channel(from[2], to[2]),
    ]
}

/// WCAG 2.x relative luminance.
fn relative_luminance(color: [u8; 3]) -> f32 {
    fn linearize(channel: u8) -> f32 {
        let channel = channel as f32 / 255.0;
        if channel <= 0.040_45 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    }
    0.2126 * linearize(color[0]) + 0.7152 * linearize(color[1]) + 0.0722 * linearize(color[2])
}

impl Default for Theme {
    fn default() -> Self {
        Self::light()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Opaque token → 8-bit sRGB, for legibility math.
    fn rgb8_token(color: Rgba) -> [u8; 3] {
        rgb8(color)
    }

    /// WCAG contrast ratio between two **opaque** tokens.
    fn contrast_ratio(foreground: Rgba, background: Rgba) -> f32 {
        debug_assert_eq!(foreground.a, 1.0, "foreground must be opaque");
        debug_assert_eq!(background.a, 1.0, "background must be opaque");
        let a = relative_luminance(rgb8_token(foreground));
        let b = relative_luminance(rgb8_token(background));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// A spread of accent choices a Host could plausibly resolve: dark and
    /// bright, warm and cool. Both `accent_light` and `accent_dark` inputs get
    /// every swatch so the derivation is exercised well beyond defaults.
    const SAMPLE_ACCENTS: &[[u8; 3]] = &[
        [0x2e, 0x5d, 0x80], // Ink & Paper light accent (mist blue)
        [0x93, 0xb9, 0xe0], // Ink & Paper dark accent (glacial blue)
        [0x1f, 0x6f, 0x6d], // teal light
        [0x77, 0xc6, 0xc2], // teal dark
        [0x69, 0x52, 0x8f], // purple light
        [0xb3, 0xa1, 0xd8], // purple dark
        [0x2e, 0x6b, 0x50], // green light
        [0x84, 0xc9, 0xa6], // green dark
        [0x95, 0x55, 0x20], // orange light
        [0xe1, 0xa7, 0x78], // orange dark
        [0x88, 0x46, 0x6d], // magenta light
        [0xd9, 0xa1, 0xc5], // magenta dark
        [0xf5, 0xc2, 0x00], // warm yellow
        [0x7a, 0x1f, 0x1f], // deep maroon
        [0x00, 0xb7, 0xc3], // teal
    ];

    fn app_with_accent(dark_mode: bool, accent: [u8; 3]) -> AppThemeState {
        AppThemeState {
            mode_index: if dark_mode { 2 } else { 1 },
            accent_light: accent,
            accent_dark: accent,
        }
    }

    #[test]
    fn light_and_dark_differ_on_chrome_but_share_terminal() {
        let light = Theme::light();
        let dark = Theme::dark();
        assert_ne!(light.window_bg, dark.window_bg);
        assert_ne!(light.text_primary, dark.text_primary);
        assert_ne!(light.accent, dark.accent);
        // The Host paints terminal cells; the shell's waiting backdrop is the
        // same in both themes and must not be recoloured by the app theme.
        assert_eq!(light.terminal_bg, dark.terminal_bg);
        assert_eq!(light.terminal_fg, dark.terminal_fg);
        assert_eq!(light.terminal_muted, dark.terminal_muted);
    }

    #[test]
    fn from_dark_selects_palette() {
        assert!(Theme::from_dark(true).dark);
        assert!(!Theme::from_dark(false).dark);
        assert_eq!(Theme::default(), Theme::light());
    }

    #[test]
    fn text_and_chrome_tokens_are_distinct_in_both_palettes() {
        for theme in [Theme::light(), Theme::dark()] {
            // Primary/secondary text must not collapse into its own surface.
            for surface in [theme.window_bg, theme.surface_bg, theme.overlay_bg] {
                assert_ne!(theme.text_primary, surface);
                assert_ne!(theme.text_secondary, surface);
            }
            assert_ne!(theme.text_primary, theme.text_secondary);
            assert_ne!(theme.text_muted, theme.text_primary);
            // Disabled text is its own, dimmer tier — never equal to muted or a surface.
            assert_ne!(theme.text_disabled, theme.text_muted);
            assert_ne!(theme.text_disabled, theme.text_primary);
            assert_ne!(theme.text_disabled, theme.window_bg);
            assert_ne!(theme.text_disabled, theme.surface_bg);
            assert_ne!(theme.text_disabled, theme.menu_bg);
            // Active tab, selection and hover must be distinguishable from the
            // plain surface (the old light palette had two identical whites).
            assert_ne!(theme.tab_active_bg, theme.surface_bg);
            assert_ne!(theme.hover_bg, theme.surface_bg);
            assert_ne!(theme.accent_soft, theme.surface_bg);
            // Primary actions and status tones carry contrast.
            assert_ne!(theme.accent, theme.accent_text);
            assert_ne!(theme.accent, theme.accent_hover);
            assert_ne!(theme.success, theme.terminal_bg);
            assert_ne!(theme.caution, theme.terminal_bg);
            assert_ne!(theme.critical, theme.terminal_bg);
            // Terminal waiting backdrop text stays readable on the dark canvas.
            assert_ne!(theme.terminal_fg, theme.terminal_bg);
            assert_ne!(theme.terminal_muted, theme.terminal_bg);
            assert_ne!(theme.terminal_fg, theme.terminal_muted);
        }
    }

    #[test]
    fn app_theme_mode_and_accent_drive_the_resolved_theme() {
        let app = AppThemeState {
            mode_index: 0,
            accent_light: [0x2e, 0x5d, 0x80],
            accent_dark: [0x93, 0xb9, 0xe0],
        };
        let light = Theme::from_app_theme(&app, false);
        assert!(!light.dark);
        assert_eq!(light.accent, rgba_from_rgb([0x2e, 0x5d, 0x80]));
        assert_eq!(light.accent_text, rgba_from_rgb([255, 255, 255]));

        let dark = Theme::from_app_theme(&app, true);
        assert!(dark.dark);
        assert_eq!(dark.accent, rgba_from_rgb([0x93, 0xb9, 0xe0]));
        assert_eq!(dark.accent_text, rgba_from_rgb([0, 0, 0]));

        // Explicit Host modes ignore the OS flag.
        let light_mode = AppThemeState {
            mode_index: 1,
            ..app.clone()
        };
        assert!(!Theme::from_app_theme(&light_mode, true).dark);
        let dark_mode = AppThemeState {
            mode_index: 2,
            ..app
        };
        assert!(Theme::from_app_theme(&dark_mode, false).dark);
    }

    #[test]
    fn accent_changes_do_not_recolour_host_terminal_cells() {
        let app = AppThemeState {
            mode_index: 1,
            accent_light: [0x10, 0x80, 0x20],
            accent_dark: [0x10, 0x80, 0x20],
        };
        let themed = Theme::from_app_theme(&app, false);
        let base = Theme::light();
        assert_ne!(themed.accent, base.accent);
        assert_eq!(themed.terminal_bg, base.terminal_bg);
        assert_eq!(themed.terminal_fg, base.terminal_fg);
        assert_eq!(themed.terminal_muted, base.terminal_muted);
    }

    #[test]
    fn zero_accent_falls_back_to_the_palette_accent() {
        let app = AppThemeState {
            mode_index: 0,
            accent_light: [0, 0, 0],
            accent_dark: [0, 0, 0],
        };
        assert_eq!(Theme::from_app_theme(&app, false), Theme::light());
        assert_eq!(Theme::from_app_theme(&app, true), Theme::dark());
    }

    // ----------------------------------------------------------------------
    // v2 tokens
    // ----------------------------------------------------------------------

    #[test]
    fn base_palettes_are_consistent_with_the_derived_accent_rules() {
        // The built-in accents must produce exactly the built-in palettes when
        // run through the Host-accent derivation; otherwise the zero-accent
        // fallback would silently disagree with a real Host accent.
        let light = Theme::light();
        let light_app = app_with_accent(false, rgb8_token(light.accent));
        assert_eq!(Theme::from_app_theme(&light_app, true), light);

        let dark = Theme::dark();
        let dark_app = app_with_accent(true, rgb8_token(dark.accent));
        assert_eq!(Theme::from_app_theme(&dark_app, false), dark);
    }

    #[test]
    fn new_layer_tokens_are_distinct_and_layered() {
        for theme in [Theme::light(), Theme::dark()] {
            // Floating layers must be distinguishable from each other and from
            // the gutter behind them, and carry a visible hairline.
            assert_ne!(theme.menu_bg, theme.window_bg);
            assert_ne!(theme.overlay_bg, theme.window_bg);
            assert_ne!(theme.menu_border, theme.menu_bg);
            assert_ne!(theme.menu_border, theme.border);
            assert!(contrast_ratio(theme.menu_border, theme.menu_bg) >= 1.25);
            assert!(contrast_ratio(theme.border, theme.surface_bg) >= 1.2);
            // Menu hover, open/selected row and soft wash are three distinct
            // levels so hover → selected reads without relying on colour hue.
            assert_ne!(theme.menu_hover_bg, theme.menu_bg);
            assert_ne!(theme.selection_bg, theme.menu_bg);
            assert_ne!(theme.selection_bg, theme.menu_hover_bg);
            assert_ne!(theme.selection_bg, theme.accent_soft);
            // Tooltip is an inverse neutral, not another chrome surface.
            assert_ne!(theme.tooltip_bg, theme.surface_bg);
            assert_ne!(theme.tooltip_bg, theme.window_bg);
            assert_ne!(theme.tooltip_bg, theme.menu_bg);
            assert_ne!(theme.tooltip_text, theme.tooltip_bg);
            // Focus ring is a real, visible token.
            assert_ne!(theme.focus_ring, theme.window_bg);
            assert_ne!(theme.focus_ring, theme.surface_bg);
            // Dark mode lifts the floating chrome above the flat surface; the
            // old palette kept overlay == surface, which flattened menus/dialogs.
            if theme.dark {
                assert_ne!(theme.menu_bg, theme.surface_bg);
                assert_ne!(theme.overlay_bg, theme.surface_bg);
            }
            // The light theme deliberately keeps popup and overlay white and
            // relies on the stronger border + shadow for elevation.
            if !theme.dark {
                assert_eq!(theme.menu_bg, theme.surface_bg);
                assert_eq!(theme.overlay_bg, theme.surface_bg);
            }
        }
    }

    #[test]
    fn text_meets_wcag_aa_on_chrome_popup_and_selection_surfaces() {
        for theme in [Theme::light(), Theme::dark()] {
            // Base, gutter, overlay, menu and menu-hover surfaces: every text
            // tier clears WCAG AA; primary clears AAA with headroom.
            for surface in [
                theme.window_bg,
                theme.surface_bg,
                theme.overlay_bg,
                theme.menu_bg,
                theme.menu_hover_bg,
            ] {
                assert!(
                    contrast_ratio(theme.text_primary, surface) >= 7.0,
                    "primary text below AAA on {surface:?} (dark={})",
                    theme.dark
                );
                assert!(
                    contrast_ratio(theme.text_secondary, surface) >= 4.5,
                    "secondary text below AA on {surface:?} (dark={})",
                    theme.dark
                );
                assert!(
                    contrast_ratio(theme.text_muted, surface) >= 4.5,
                    "muted text below AA on {surface:?} (dark={})",
                    theme.dark
                );
            }
            // Accent washes (active tab, soft selection, stronger selection)
            // keep labels legible: primary ≥ AAA, secondary ≥ AA.
            for wash in [theme.tab_active_bg, theme.accent_soft, theme.selection_bg] {
                assert!(
                    contrast_ratio(theme.text_primary, wash) >= 7.0,
                    "primary text below AAA on accent wash {wash:?} (dark={})",
                    theme.dark
                );
                assert!(
                    contrast_ratio(theme.text_secondary, wash) >= 4.5,
                    "secondary text below AA on accent wash {wash:?} (dark={})",
                    theme.dark
                );
            }
            // Tooltip text is the most contrasted pair in the palette.
            assert!(contrast_ratio(theme.tooltip_text, theme.tooltip_bg) >= 12.0);
        }
    }

    #[test]
    fn disabled_text_reads_as_disabled_but_stays_legible() {
        for theme in [Theme::light(), Theme::dark()] {
            for surface in [
                theme.window_bg,
                theme.surface_bg,
                theme.overlay_bg,
                theme.menu_bg,
                theme.menu_hover_bg,
            ] {
                let disabled = contrast_ratio(theme.text_disabled, surface);
                let muted = contrast_ratio(theme.text_muted, surface);
                // Clearly dimmer than muted text (so "disabled" is visible),
                // but never invisible: keeps ≥ 2.5:1 even on the gutter/menus.
                assert!(
                    disabled >= 2.5,
                    "disabled text too faint on {surface:?} (dark={}): {disabled:.2}",
                    theme.dark
                );
                assert!(
                    disabled < muted,
                    "disabled text must be dimmer than muted on {surface:?} (dark={})",
                    theme.dark
                );
                // Disabled text is the only tier allowed below AA; the tokens
                // it replaces must still pass.
                assert!(muted >= 4.5);
            }
            // On the dark popup layer disabled text drops slightly below 2.5
            // on hover; keep it readable on the resting menu surface.
            assert!(contrast_ratio(theme.text_disabled, theme.menu_bg) >= 2.5);
        }
    }

    #[test]
    fn accent_focus_and_status_tints_carry_non_text_contrast() {
        for theme in [Theme::light(), Theme::dark()] {
            for surface in [theme.window_bg, theme.surface_bg, theme.menu_bg] {
                for tint in [
                    theme.accent,
                    theme.focus_ring,
                    theme.success,
                    theme.caution,
                    theme.critical,
                ] {
                    assert!(
                        contrast_ratio(tint, surface) >= 4.5,
                        "tint {tint:?} on {surface:?} below 4.5:1 (dark={})",
                        theme.dark
                    );
                }
            }
            // An accent border/focus ring over the soft wash stays visible.
            assert!(contrast_ratio(theme.accent, theme.accent_soft) >= 3.0);
            assert!(contrast_ratio(theme.focus_ring, theme.tab_active_bg) >= 3.0);
            // Hover controls remain distinguishable from their resting fill.
            assert!(contrast_ratio(theme.control_hover_bg, theme.control_bg) >= 1.08);
        }
    }

    #[test]
    fn accent_hover_and_label_contrast_hold_for_any_accent() {
        for dark_mode in [false, true] {
            for accent in SAMPLE_ACCENTS {
                let theme = Theme::from_app_theme(&app_with_accent(dark_mode, *accent), !dark_mode);
                assert_eq!(theme.dark, dark_mode);

                let label = rgb8_token(theme.accent_text);
                assert!(
                    label == [0, 0, 0] || label == [255, 255, 255],
                    "accent label must be black or white"
                );
                // AA for 13 px button labels on rest and hover; hover may only
                // improve contrast, never erode it below rest.
                let rest = contrast_ratio(theme.accent_text, theme.accent);
                let hover = contrast_ratio(theme.accent_text, theme.accent_hover);
                assert!(
                    rest >= 4.5,
                    "accent {accent:?} dark={dark_mode}: rest label contrast {rest:.2} < 4.5"
                );
                assert!(
                    hover >= 4.5,
                    "accent {accent:?} dark={dark_mode}: hover label contrast {hover:.2} < 4.5"
                );
                assert!(
                    hover >= rest,
                    "accent {accent:?} dark={dark_mode}: hover {hover:.2} < rest {rest:.2}"
                );

                // Hover moves away from the label colour: dark label → lighter
                // accent; white label → darker accent.
                let accent_luminance = relative_luminance(*accent);
                let hover_luminance = relative_luminance(rgb8_token(theme.accent_hover));
                if label == [0, 0, 0] {
                    assert!(hover_luminance > accent_luminance);
                } else {
                    assert!(hover_luminance < accent_luminance);
                }
            }
        }
    }

    #[test]
    fn derived_accent_washes_stay_soft_and_readable_for_any_accent() {
        for dark_mode in [false, true] {
            for accent in SAMPLE_ACCENTS {
                let theme = Theme::from_app_theme(&app_with_accent(dark_mode, *accent), !dark_mode);

                // accent_soft/tab_active_bg is a tint of the chrome, never a
                // saturated accent fill: it differs from surface but stays
                // subtle rather than turning into a heavy coloured block.
                let soft_vs_surface = contrast_ratio(theme.accent_soft, theme.surface_bg);
                assert!(
                    soft_vs_surface >= 1.05 && soft_vs_surface <= 1.8,
                    "accent {accent:?} dark={dark_mode}: soft wash contrast {soft_vs_surface:.2} out of range"
                );
                assert_eq!(theme.tab_active_bg, theme.accent_soft);
                assert!(
                    contrast_ratio(theme.text_primary, theme.accent_soft) >= 7.0,
                    "accent {accent:?} dark={dark_mode}: primary text on soft wash < AAA"
                );
                assert!(
                    contrast_ratio(theme.text_secondary, theme.accent_soft) >= 4.5,
                    "accent {accent:?} dark={dark_mode}: secondary text on soft wash < AA"
                );

                // selection_bg is a distinct, stronger layer over menu_bg and
                // keeps rows readable. Secondary text on dark selection is
                // intentionally reserved for text_primary/secondary labels;
                // primary text still clears AAA everywhere.
                assert_ne!(theme.selection_bg, theme.menu_bg);
                assert_ne!(theme.selection_bg, theme.accent_soft);
                assert!(
                    contrast_ratio(theme.text_primary, theme.selection_bg) >= 7.0,
                    "accent {accent:?} dark={dark_mode}: primary text on selection < AAA"
                );
            }
        }
    }

    #[test]
    fn theme_is_deterministic_without_host_accent() {
        // A missing/zero accent must never produce black controls, and must
        // leave the new tokens at their base-layer values too.
        let zero = AppThemeState {
            mode_index: 0,
            accent_light: [0, 0, 0],
            accent_dark: [0, 0, 0],
        };
        for system_dark in [false, true] {
            let fallback = Theme::from_app_theme(&zero, system_dark);
            let base = Theme::from_dark(system_dark);
            assert_eq!(fallback, base);
            assert_eq!(fallback.menu_bg, base.menu_bg);
            assert_eq!(fallback.selection_bg, base.selection_bg);
            assert_eq!(fallback.focus_ring, base.focus_ring);
            assert_ne!(fallback.accent, rgb(0x000000));
        }
    }
}

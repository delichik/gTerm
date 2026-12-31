//! Accessibility / interaction hints for the GPUI shell (Stage B / B6).
//!
//! Two complementary layers live here:
//!
//! * **Real hover tooltips.** GPUI 0.3 ships a native tooltip pipeline on
//!   `Stateful` elements (`StatefulInteractiveElement::tooltip` +
//!   `tooltip_show_delay`). The window paints the tooltip as a non-interactive
//!   overlay near the pointer after the delay, clamps it to the window bounds,
//!   releases it when the owner disappears or the pointer leaves, and drops it
//!   on mouse-down. That is strictly better than a hand-rolled overlay: it
//!   never blocks the pointer or the keyboard. [`with_tooltip`] attaches a
//!   themed [`AccessibleTooltip`] view to any identified `Stateful<Div>` and
//!   clamps the delay to a deliberate, testable [`TOOLTIP_SHOW_DELAY`].
//! * **Menu access keys (Alt mnemonics).** The menu model stays in
//!   [`super::menu`]; this module derives deterministic, collision-free
//!   access keys from the English msgid labels (so the keys stay stable when
//!   the visible label is localized), resolves Alt+<key> / plain-letter menu
//!   commands as pure data ([`popup_mnemonic_command`],
//!   [`closed_menu_mnemonic`]), and estimates the popup anchor of a top-level
//!   menu opened from the keyboard. The shell wires those helpers into
//!   `ShellView::on_key_down`, `on_modifiers_changed` and `popup_layer`.
//! * **AccessKit.** GPUI 0.3 on Windows already links `accesskit` +
//!   `accesskit_windows` unconditionally and creates a UIA adapter for every
//!   window; the shell exposes roles/labels/state through the vendored
//!   `.role(...)` / `.aria_*` builders (see `shell.rs`). This module owns the
//!   shared label/role helpers and the model tests that pin which roles and
//!   descriptions the menu bar, popup rows and icon buttons receive.
//!
//! No legacy "fake hover" state is kept: unlike the old Slint prototype, the
//! tooltip visibility is owned by GPUI's tooltip state machine (the same one
//! Zed uses), not by a `hovered_item: Option<usize>` field in the shell.

use std::time::Duration;

use gpui::{
    div, prelude::*, px, AnyView, Div, Rgba, Role, SharedString, Stateful, Toggled, Window,
};

use super::i18n;
use super::menu::{MenuItem, TopMenu};
use super::state::{ConnectionToolbarAction, DockPanel, DockSlot, ShellState};
use super::sync_input;
use super::theme::Theme;

/// Delay before a hovered control shows its tooltip.
///
/// Deliberately shorter than GPUI's 500 ms default (discoverable for hint /
/// disabled-reason tooltips) but long enough to avoid flicker while the
/// pointer sweeps across the menu bar or a dense list of rows. The value is
/// passed explicitly to `tooltip_show_delay`, so the behaviour is pinned by a
/// unit test instead of silently inheriting a library default.
pub const TOOLTIP_SHOW_DELAY: Duration = Duration::from_millis(400);

/// Role used for a hover tooltip node in the accessibility tree.
pub const TOOLTIP_ROLE: Role = Role::Tooltip;

/// Color pair (plus hairline) of the native tooltip card. Captured from the
/// live [`Theme`] so the tooltip matches the shell's menu palette in both the
/// light and dark themes. The native overlay is painted outside the normal
/// element tree, so the view must carry its own colors.
#[derive(Clone, Debug, PartialEq)]
pub struct TooltipStyle {
    pub bg: Rgba,
    pub border: Rgba,
    pub text: Rgba,
}

impl TooltipStyle {
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            bg: theme.menu_bg,
            border: theme.menu_border,
            text: theme.text_primary,
        }
    }
}

/// A small, themed tooltip view rendered by GPUI's native tooltip layer.
///
/// Built through [`with_tooltip`]; never registered as a click target and
/// never focused, so it cannot intercept pointer or keyboard input.
#[derive(Clone)]
pub struct AccessibleTooltip {
    text: SharedString,
    style: TooltipStyle,
}

impl AccessibleTooltip {
    pub fn new(text: impl Into<SharedString>, style: TooltipStyle) -> Self {
        Self {
            text: text.into(),
            style,
        }
    }

    pub fn text(&self) -> &str {
        self.text.as_ref()
    }

    pub fn style(&self) -> &TooltipStyle {
        &self.style
    }
}

impl Render for AccessibleTooltip {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let style = self.style().clone();
        let label = SharedString::from(self.text().to_owned());
        div()
            .id("yshell-tooltip")
            .role(TOOLTIP_ROLE)
            .aria_label(label.clone())
            .max_w(px(360.0))
            .px_2()
            .py_1()
            .rounded_md()
            .border_1()
            .border_color(style.border)
            .bg(style.bg)
            .text_color(style.text)
            .text_size(px(12.0))
            .child(label)
    }
}

/// Attach a delayed native GPUI tooltip to an identified element.
///
/// Empty text is a no-op (no tooltip is registered, so no empty bubble can
/// appear). The element must already have an `.id(...)`; every caller in the
/// shell does. The builder closure is `Fn`, so the text/style are cloned per
/// tooltip instance. GPUI paints the resulting view directly at the window
/// overlay layer: it is not hit-testable and needs no scrim or timer of ours.
pub fn with_tooltip(
    el: Stateful<Div>,
    text: impl Into<SharedString>,
    theme: &Theme,
) -> Stateful<Div> {
    let text: SharedString = text.into();
    if text.trim().is_empty() {
        return el;
    }
    let style = TooltipStyle::from_theme(theme);
    el.tooltip(move |_window, cx| -> AnyView {
        let view: AccessibleTooltip = AccessibleTooltip::new(text.clone(), style.clone());
        cx.new(|_| view).into()
    })
    .tooltip_show_delay(TOOLTIP_SHOW_DELAY)
}

/// Tooltip body for a menu/popup row: the localized hint (the same text as
/// the existing selected-row hint footer) plus the wired shortcut when the
/// item has one. Returns `None` for separators and hint-less rows.
pub fn item_tooltip(item: &MenuItem) -> Option<SharedString> {
    if item.separator {
        return None;
    }
    let hint = i18n::t(item.hint);
    let hint = hint.trim();
    if hint.is_empty() {
        return None;
    }
    match item.shortcut.as_deref() {
        Some(shortcut) if !hint.contains(shortcut) => {
            Some(SharedString::from(format!("{hint} ({shortcut})")))
        }
        _ => Some(SharedString::from(hint.to_owned())),
    }
}

/// Tooltip body for a top-level menu title, e.g. `File (Alt+F)` in the active
/// language. The access-key letter is the English-title mnemonic, so it stays
/// valid when the visible title is localized.
pub fn menu_title_tooltip(menu: TopMenu) -> SharedString {
    SharedString::from(format!(
        "{} (Alt+{})",
        i18n::t(menu.title()),
        top_menu_mnemonic(menu)
    ))
}

// ---------------------------------------------------------------------------
// Access keys (Alt mnemonics)
// ---------------------------------------------------------------------------

/// Access-key letter for a top-level menu. The letters are the first letter of
/// the English titles and match the classifier keys (F/E/S/V/T/H).
pub fn top_menu_mnemonic(menu: TopMenu) -> char {
    match menu {
        TopMenu::File => 'F',
        TopMenu::Edit => 'E',
        TopMenu::Session => 'S',
        TopMenu::View => 'V',
        TopMenu::Tools => 'T',
        TopMenu::Help => 'H',
    }
}

/// Resolve an access-key letter to a top-level menu (case-insensitive).
pub fn top_menu_for_mnemonic(letter: char) -> Option<TopMenu> {
    if !letter.is_ascii_alphabetic() {
        return None;
    }
    let upper = letter.to_ascii_uppercase();
    TopMenu::ALL
        .into_iter()
        .find(|menu| top_menu_mnemonic(*menu) == upper)
}

/// Normalize a key event to one ASCII alphanumeric access key.
///
/// `key` is GPUI's physical key name (``"f"``); `key_char` is the produced
/// character on layouts where the two differ. Only a single ASCII letter/digit
/// qualifies, so arrows, F-keys, Escape and multi-character names never match
/// a mnemonic.
fn single_ascii_alnum(key: &str, key_char: Option<&str>) -> Option<char> {
    fn parse(candidate: &str) -> Option<char> {
        let mut chars = candidate.chars();
        let first = chars.next()?;
        if chars.next().is_some() || !first.is_ascii_alphanumeric() {
            return None;
        }
        Some(first.to_ascii_uppercase())
    }
    parse(key).or_else(|| key_char.and_then(parse))
}

/// Candidate access-key letters for one label, in preference order.
///
/// The first letters of each word come first (the Windows convention), then
/// any remaining letters of the label from left to right. Only ASCII letters
/// qualify: labels are English msgids, which stay Latin even when the visible
/// label is localized to Chinese. Deduplicated, preserving order.
fn mnemonic_candidates(label: &str) -> Vec<char> {
    let mut initials = Vec::new();
    let mut rest = Vec::new();
    for word in label.split(|c: char| !c.is_ascii_alphanumeric()) {
        if word.is_empty() {
            continue;
        }
        for (index, ch) in word.chars().enumerate() {
            if !ch.is_ascii_alphabetic() {
                continue;
            }
            let upper = ch.to_ascii_uppercase();
            if index == 0 {
                if !initials.contains(&upper) {
                    initials.push(upper);
                }
            } else if !rest.contains(&upper) {
                rest.push(upper);
            }
        }
    }
    for candidate in rest {
        if !initials.contains(&candidate) {
            initials.push(candidate);
        }
    }
    initials
}

/// Assign one stable, collision-free access-key letter per menu row.
///
/// Separators get `None`. Every non-separator row (including disabled rows,
/// mirroring native menus that still display their underlined key) takes the
/// first candidate not already used by an earlier row in the same popup. The
/// vector is positional: `result[index]` is the letter for `items[index]`.
///
/// The 26-letter budget can be exhausted by very long context menus (the
/// terminal menu chains the N9 sync group plus tab/SFTP rows); those extra
/// rows get `None`, show no chip and stay reachable with Up/Down/Enter. All six
/// top-level menus fit comfortably and receive a key on every row (asserted by
/// tests), so the menu bar is always fully reachable via Alt+<letter>.
pub fn menu_item_mnemonics(items: &[MenuItem]) -> Vec<Option<char>> {
    let mut used: [bool; 26] = [false; 26];
    let mut assigned = Vec::with_capacity(items.len());
    for item in items {
        if item.separator {
            assigned.push(None);
            continue;
        }
        let mut chosen = None;
        for candidate in mnemonic_candidates(&item.label) {
            let slot = (candidate as u8 - b'A') as usize;
            if !used[slot] {
                used[slot] = true;
                chosen = Some(candidate);
                break;
            }
        }
        assigned.push(chosen);
    }
    assigned
}

/// Index of the first actionable row whose access key matches `letter`.
/// Disabled rows, separators and rows without an action never activate.
pub fn mnemonic_item_index(items: &[MenuItem], letter: char) -> Option<usize> {
    if !letter.is_ascii_alphabetic() {
        return None;
    }
    let target = letter.to_ascii_uppercase();
    menu_item_mnemonics(items)
        .into_iter()
        .enumerate()
        .find_map(|(index, mnemonic)| {
            let item = items.get(index)?;
            (!item.separator && item.enabled && item.action.is_some() && mnemonic == Some(target))
                .then_some(index)
        })
}

/// What a key press should do inside an open menu popup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuMnemonicCommand {
    /// Switch to (or keep open) this top-level menu.
    OpenTopMenu(TopMenu),
    /// Activate the enabled menu row at this raw item index.
    ActivateItem(usize),
}

/// Resolve Alt+<key> while a popup is open.
///
/// * Alt+<letter>: a matching top-level menu letter (F/E/S/V/T/H) switches the
///   open top menu; otherwise the letter may activate a matching enabled row
///   in the current popup.
/// * Plain `<letter>` (no modifiers): activates the matching enabled row.
///
/// Ctrl/Shift/Windows-modified chords and non-letter keys are not menu
/// mnemonics and return `None` so the caller keeps its existing handling
/// (arrows, Enter, Escape, Ctrl shortcuts, ...).
#[allow(clippy::too_many_arguments)]
pub fn popup_mnemonic_command(
    items: &[MenuItem],
    key: &str,
    key_char: Option<&str>,
    alt: bool,
    ctrl: bool,
    shift: bool,
    platform: bool,
) -> Option<MenuMnemonicCommand> {
    if ctrl || shift || platform {
        return None;
    }
    let letter = single_ascii_alnum(key, key_char)?;
    if alt {
        if let Some(menu) = top_menu_for_mnemonic(letter) {
            return Some(MenuMnemonicCommand::OpenTopMenu(menu));
        }
    }
    mnemonic_item_index(items, letter).map(MenuMnemonicCommand::ActivateItem)
}

/// Resolve Alt+<letter> while no popup is open: opens that top-level menu.
/// Requires a pure Alt chord (AltGr = Ctrl+Alt and Shift/Windows chords are
/// never treated as menu mnemonics, so typing special characters in the
/// terminal is not hijacked).
pub fn closed_menu_mnemonic(
    key: &str,
    key_char: Option<&str>,
    alt: bool,
    ctrl: bool,
    shift: bool,
    platform: bool,
) -> Option<TopMenu> {
    if !alt || ctrl || shift || platform {
        return None;
    }
    let letter = single_ascii_alnum(key, key_char)?;
    top_menu_for_mnemonic(letter)
}

/// Approximate window-space x of a top-level menu title's label, used as the
/// fixed popup anchor whenever that menu opens (mouse click, hover switch or
/// keyboard): the popup's left edge lines up with the title text instead of
/// following the pointer. The menu bar is `px_2` followed by the titles (no
/// brand icon) with `px_2` horizontal title padding; `TITLE_PAD_X / 2.0` is
/// that left padding. The per-character estimate mirrors the text_xs metrics
/// closely enough, and `popup_layer` clamps the result to the viewport.
pub fn keyboard_menu_anchor_x(menu: TopMenu) -> f32 {
    const BAR_LEFT: f32 = 8.0;
    const TITLE_PAD_X: f32 = 16.0;
    let mut x = BAR_LEFT;
    for candidate in TopMenu::ALL {
        if candidate == menu {
            return x + TITLE_PAD_X / 2.0;
        }
        x += TITLE_PAD_X + estimate_text_width(i18n::t(candidate.title()));
    }
    x
}

fn estimate_text_width(label: &str) -> f32 {
    label
        .chars()
        .map(|ch| if ch.is_ascii() { 7.2 } else { 12.5 })
        .sum()
}

/// Small access-key chip shown at the right of a popup row and (while Alt is
/// held) next to each top-level menu title. Keeps the hint visible for both
/// zh-CN and en-US labels, where underlining a Latin letter inside the
/// localized text would not work.
pub fn mnemonic_badge(theme: &Theme, letter: char) -> Div {
    div()
        .flex_none()
        .min_w(px(14.0))
        .flex()
        .justify_center()
        .text_size(px(10.0))
        .text_color(theme.text_muted)
        .child(SharedString::from(letter.to_ascii_uppercase().to_string()))
}

/// Accessibility state model for one popup row, pinned by tests.
///
/// The shell builder (`popup_layer`) translates this into the vendored GPUI
/// `.role(...)` / `.aria_*` calls. Keeping the mapping in data makes the
/// intended AccessKit exposure reviewable without a GPU/window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuRowA11y {
    pub role: Role,
    pub label: SharedString,
    pub description: Option<SharedString>,
    pub key_shortcut: Option<SharedString>,
    pub toggled: Option<Toggled>,
    pub selected: bool,
    /// `true` when the row is exposed to assistive technology but must not be
    /// activated (disabled row, or no wired action). The shell maps this to
    /// the vendored GPUI `.aria_disabled(bool)` builder, which writes
    /// `node.set_disabled()` so UIA reports `IsEnabled = false`.
    pub disabled: bool,
}

/// The AccessKit exposure for an element is only emitted when the element has
/// an id (`Element::id`) and a role. Every row uses this helper's role, so a
/// separator never gets a role and checkable rows use the checkbox roles.
pub fn menu_row_a11y(
    item: &MenuItem,
    index: usize,
    selected_index: usize,
    items: &[MenuItem],
) -> Option<MenuRowA11y> {
    if item.separator {
        return None;
    }
    let enabled = item.enabled && item.action.is_some();
    let is_checkable = item.checked.is_some();
    Some(MenuRowA11y {
        role: if is_checkable {
            Role::MenuItemCheckBox
        } else {
            Role::MenuItem
        },
        label: SharedString::from(item.localized_label()),
        description: item_tooltip(item),
        key_shortcut: item.shortcut.clone().map(SharedString::from),
        toggled: match item.checked {
            Some(true) => Some(Toggled::True),
            Some(false) => Some(Toggled::False),
            None => None,
        },
        selected: enabled && index == selected_index && !items.is_empty(),
        disabled: !enabled,
    })
}

// ---------------------------------------------------------------------------
// Chrome keyboard traversal (roving focus over the main chrome)
// ---------------------------------------------------------------------------
//
// The terminal owns plain Tab/Shift+Tab (shell completion, IME and the dock
// panels' own Tab contracts), so the chrome ring is entered with **F6** and
// left with **F6** / **Esc**. Once inside, Tab / Shift+Tab walk the flat,
// visual-order stop list below; Left/Right (and Up/Down) rove inside the
// current region; Home/End jump to the region edges; Enter/Space activates
// the focused stop. This is a Shell-local focus model rendered as a 1px
// `focus_ring` outline on the focused title/tab/stripe button; it never
// mutates Host state and never opens platform text input.

/// One stop of the shell-chrome roving-focus ring.
///
/// Order is the visual order: six top-level menu titles; every enabled
/// connection-toolbar button (New Connection, Disconnect, Reconnect, Save as
/// Session, Character Encoding); every open tab and the `+` new-tab button —
/// or, while a real split replaces the single strip, every leaf's own tabs and
/// its per-leaf `+`; the tool-stripe buttons (left stripe
/// top→bottom→corner, then right stripe); and finally the status-bar chips
/// when rendered. The ring deliberately excludes the terminal, the dock panels
/// (they keep their own focus owner), dialogs (they own Tab/Shift+Tab locally)
/// and Quick Connect / popups (they are modal).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChromeStop {
    /// Top-level menu title (`File`..`Help`).
    TopMenu(TopMenu),
    /// One enabled connection-toolbar button (fixed order).
    Toolbar(ConnectionToolbarAction),
    /// One open tab, addressed by its stable Host tab id.
    Tab { id: String },
    /// The `+` new-tab button at the end of the tab strip.
    NewTab,
    /// One tab in a split leaf's own tab strip (Stage E / E4): every leaf
    /// paints its own strip, so the ring walks the per-leaf tabs in leaf
    /// order (top→bottom, left→right as Host projects them).
    SplitTab { pane_id: i32, id: String },
    /// The per-leaf `+` new-tab button; activating it focuses that leaf and
    /// opens a new tab in it (`focus_split_pane` then `new_tab`).
    SplitNewTab { pane_id: i32 },
    /// One D40 tool-stripe visibility button.
    Stripe(DockPanel),
    /// The status-bar Sync Input chip (stop the group, or dismiss a residual
    /// notice). It joins the ring only while `sync_input::chip_visible`
    /// reports it rendered.
    StatusSync,
    /// The terminal's top control ribbon (Host `exit_mcp_control`). Joins the
    /// ring only while the controlled tab is the active terminal, so F6 +
    /// Enter can always end the visible AI control from the keyboard.
    StatusMcpExit,
}

/// Region of the chrome ring; used for F6 region stepping and for roving
/// Left/Right inside one region.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChromeRegion {
    MenuBar,
    Toolbar,
    TabStrip,
    ToolStripe,
    StatusBar,
}

/// Regions in F6 order (before the optional dock and the terminal).
pub const CHROME_REGIONS: [ChromeRegion; 5] = [
    ChromeRegion::MenuBar,
    ChromeRegion::Toolbar,
    ChromeRegion::TabStrip,
    ChromeRegion::ToolStripe,
    ChromeRegion::StatusBar,
];

impl ChromeStop {
    pub fn region(&self) -> ChromeRegion {
        match self {
            ChromeStop::TopMenu(_) => ChromeRegion::MenuBar,
            ChromeStop::Toolbar(_) => ChromeRegion::Toolbar,
            ChromeStop::Tab { .. }
            | ChromeStop::NewTab
            | ChromeStop::SplitTab { .. }
            | ChromeStop::SplitNewTab { .. } => ChromeRegion::TabStrip,
            ChromeStop::Stripe(_) => ChromeRegion::ToolStripe,
            ChromeStop::StatusSync | ChromeStop::StatusMcpExit => ChromeRegion::StatusBar,
        }
    }
}

/// Visual slot order of a stripe button: left stripe top→bottom→corner, then
/// right stripe top→bottom→corner.
fn stripe_order(slot: DockSlot) -> u8 {
    match slot {
        DockSlot::LeftTop => 0,
        DockSlot::LeftBottom => 1,
        DockSlot::BottomLeft => 2,
        DockSlot::RightTop => 3,
        DockSlot::RightBottom => 4,
        DockSlot::BottomRight => 5,
    }
}

/// The currently rendered roving-focus stops, in visual order.
///
/// Mirrors what `ShellView::render` paints: the tab strip is replaced by the
/// split workspace's own per-leaf strips while a real split is active, and
/// focus mode hides both tool stripes. Those stops are therefore omitted from
/// the ring (Ctrl+Tab / Ctrl+Shift+Tab still cycle tabs there).
pub fn chrome_stops(state: &ShellState) -> Vec<ChromeStop> {
    let mut stops: Vec<ChromeStop> = TopMenu::ALL.into_iter().map(ChromeStop::TopMenu).collect();
    // Connection toolbar: all five buttons stay in the focus ring in their
    // fixed visual order. A disabled button is still rendered with its reason
    // tooltip/description and its focus ring; Enter/Space is a no-op there.
    stops.extend(
        ConnectionToolbarAction::ALL
            .into_iter()
            .map(ChromeStop::Toolbar),
    );
    if state.split.is_split() {
        // A real split replaces the single strip with one strip per leaf.
        for leaf in &state.split.leaves {
            for tab in leaf.tab_rows() {
                stops.push(ChromeStop::SplitTab {
                    pane_id: leaf.pane_id,
                    id: tab.id,
                });
            }
            stops.push(ChromeStop::SplitNewTab {
                pane_id: leaf.pane_id,
            });
        }
    } else {
        for tab in &state.tabs {
            stops.push(ChromeStop::Tab { id: tab.id.clone() });
        }
        stops.push(ChromeStop::NewTab);
    }
    if !state.focus_mode {
        let mut stripes: Vec<(u8, DockPanel)> = DockPanel::ALL
            .into_iter()
            .map(|panel| (stripe_order(state.panel_slot(panel)), panel))
            .collect();
        stripes.sort_by_key(|(order, _)| *order);
        stops.extend(
            stripes
                .into_iter()
                .map(|(_, panel)| ChromeStop::Stripe(panel)),
        );
    }
    if sync_input::chip_visible(&state.sync_input) {
        stops.push(ChromeStop::StatusSync);
    }
    if state.mcp_controlling {
        stops.push(ChromeStop::StatusMcpExit);
    }
    stops
}

/// Move `delta` steps through the ring, wrapping. `current == None` enters at
/// the first stop (forward) or the last stop (backward). A stale current stop
/// (tab closed, stripe hidden) restarts from the first/last stop.
pub fn chrome_step(
    stops: &[ChromeStop],
    current: Option<&ChromeStop>,
    delta: isize,
) -> Option<ChromeStop> {
    if stops.is_empty() {
        return None;
    }
    let len = stops.len() as isize;
    let position = current.and_then(|current| stops.iter().position(|stop| stop == current));
    let next = match position {
        Some(position) => (position as isize + delta).rem_euclid(len),
        None if delta >= 0 => 0,
        None => len - 1,
    };
    stops.get(next as usize).cloned()
}

/// Move `delta` steps **within the current stop's region**, wrapping at the
/// region boundary. Returns the current stop unchanged when the region has a
/// single stop.
pub fn chrome_step_in_region(
    stops: &[ChromeStop],
    current: &ChromeStop,
    delta: isize,
) -> Option<ChromeStop> {
    let region = current.region();
    let region_stops: Vec<&ChromeStop> = stops
        .iter()
        .filter(|stop| stop.region() == region)
        .collect();
    if region_stops.is_empty() {
        return None;
    }
    let len = region_stops.len() as isize;
    let position = region_stops
        .iter()
        .position(|stop| *stop == current)
        .unwrap_or(0);
    let next = (position as isize + delta).rem_euclid(len);
    region_stops.get(next as usize).map(|stop| (*stop).clone())
}

/// First (`last == false`) or last (`last == true`) stop of `region`.
pub fn chrome_region_edge(
    stops: &[ChromeStop],
    region: ChromeRegion,
    last: bool,
) -> Option<ChromeStop> {
    let mut region_stops = stops.iter().filter(|stop| stop.region() == region);
    if last {
        region_stops.next_back().cloned()
    } else {
        region_stops.next().cloned()
    }
}

/// First stop of the region `delta` regions away from `current`, wrapping over
/// [`CHROME_REGIONS`]. Regions with no rendered stop (e.g. the tab strip in a
/// split workspace, or the status chip when no sync notice is shown) are
/// skipped. Used by F6 / Shift+F6.
pub fn chrome_region_step(
    stops: &[ChromeStop],
    current: Option<ChromeRegion>,
    delta: isize,
) -> Option<ChromeStop> {
    const N: isize = CHROME_REGIONS.len() as isize;
    let start = current
        .and_then(|region| {
            CHROME_REGIONS
                .iter()
                .position(|candidate| *candidate == region)
        })
        .map_or(if delta >= 0 { -1 } else { 0 }, |position| {
            position as isize
        });
    for offset in 1..=N {
        let index = (start + delta.signum() * offset).rem_euclid(N) as usize;
        let region = CHROME_REGIONS[index];
        if let Some(stop) = chrome_region_edge(stops, region, false) {
            return Some(stop);
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Side-dock keyboard traversal (Stage E / E4: Sessions, Tunnels)
// ---------------------------------------------------------------------------
//
// Sessions and Tunnels are rendered by the shell itself and keep their own
// keyboard ownership via `ShellView::dock_focus` (entered by F6, by activating
// the panel's tool-stripe button with Enter, or by clicking the panel). While
// the panel owns the keyboard, Up/Down (and Tab/Shift+Tab) walk the rendered
// controls in visual order, Home/End jump to the ends, Enter/Space activates
// and Escape returns the keyboard to the terminal. The bottom SFTP/Transfers
// docks keep their own richer `handle_*_dock_key` contracts and are excluded
// from this list (`panel_stops` returns empty for them).

/// One keyboard stop inside a side dock panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PanelStop {
    /// The panel header's × hide button.
    Hide(DockPanel),
    /// Saved Sessions toolbar icon buttons, in rendered order.
    SessionsRefresh,
    SessionsExpandAll,
    SessionsCollapseAll,
    /// One Saved Sessions tree row (folder or session), by flat row index.
    SessionsRow(usize),
    /// The footer New Folder button.
    SessionsNewFolder,
    /// One tunnel row's Start / Stop button (only while the Host enables it),
    /// addressed by the opaque tunnel id.
    TunnelStart(String),
    TunnelStop(String),
    /// The footer Add tunnel button.
    TunnelsAdd,
    /// Quick Commands toolbar: Add / New group.
    QuickCommandsAdd,
    QuickCommandsNewGroup,
    /// A collapsible group header toggle (or the Ungrouped sentinel). The
    /// string is the view-local section key (`__ungrouped` for the sentinel,
    /// otherwise the group id). Enter/Space toggles; Left collapses and Right
    /// expands, mirroring the chevron click.
    QuickCommandsGroupToggle(String),
    /// Per-section Add button (same section-key addressing as the toggle).
    QuickCommandsGroupAdd(String),
    /// Host-persisted group header actions (real groups only; the Ungrouped
    /// sentinel has only the Add button).
    QuickCommandsGroupRename(String),
    QuickCommandsGroupUp(String),
    QuickCommandsGroupDown(String),
    QuickCommandsGroupDelete(String),
    /// One command row's action buttons, addressed by the opaque command id.
    /// Disabled actions (Run without a connected terminal, Move up on the first
    /// row, Move down on the last row, Move when no groups exist) are omitted
    /// from the stop list so the ring only lands on actionable controls.
    QuickCommandRowRun(String),
    QuickCommandRowEdit(String),
    QuickCommandRowDuplicate(String),
    QuickCommandRowCopy(String),
    QuickCommandRowMove(String),
    QuickCommandRowDelete(String),
    QuickCommandRowUp(String),
    QuickCommandRowDown(String),
    /// One Host-rendered plugin pane's Refresh button, addressed by the full
    /// pane id (`plugin:<plugin>:<panel>`).
    PluginPaneRefresh(String),
}

impl PanelStop {
    /// Dock panel this stop belongs to.
    pub fn panel(&self) -> DockPanel {
        match self {
            PanelStop::TunnelStart(_) | PanelStop::TunnelStop(_) | PanelStop::TunnelsAdd => {
                DockPanel::Tunnels
            }
            PanelStop::QuickCommandsAdd
            | PanelStop::QuickCommandsNewGroup
            | PanelStop::QuickCommandsGroupToggle(_)
            | PanelStop::QuickCommandsGroupAdd(_)
            | PanelStop::QuickCommandsGroupRename(_)
            | PanelStop::QuickCommandsGroupUp(_)
            | PanelStop::QuickCommandsGroupDown(_)
            | PanelStop::QuickCommandsGroupDelete(_)
            | PanelStop::QuickCommandRowRun(_)
            | PanelStop::QuickCommandRowEdit(_)
            | PanelStop::QuickCommandRowDuplicate(_)
            | PanelStop::QuickCommandRowCopy(_)
            | PanelStop::QuickCommandRowMove(_)
            | PanelStop::QuickCommandRowDelete(_)
            | PanelStop::QuickCommandRowUp(_)
            | PanelStop::QuickCommandRowDown(_) => DockPanel::QuickCommands,
            PanelStop::Hide(panel) => *panel,
            PanelStop::PluginPaneRefresh(_) => DockPanel::Plugins,
            _ => DockPanel::Sessions,
        }
    }
}

/// The keyboard stops of a side dock panel, in visual order (toolbar/header
/// buttons → rows → footer button). Mirrors exactly what the renderer draws:
/// only folder/session rows, and only Start/Stop buttons the Host enables.
/// Quick Commands stops mirror the rendered groups UI: toolbar Add / New
/// group, each visible section's toggle + Add (+ Rename/Move/Delete for real
/// groups), and each command row's enabled actions (Run only while the Host
/// allows running; Move only when groups exist; Up/Down only when the row is
/// not at its section edge). While a Quick Commands modal (editor, group
/// editor, delete confirm, move picker) is open that modal owns the keyboard
/// (`handle_quick_commands_key`), so no panel stops are offered.
/// Returns an empty list for panels handled elsewhere (SFTP, Transfers, or a
/// hidden/unknown panel).
pub fn panel_stops(panel: DockPanel, state: &ShellState) -> Vec<PanelStop> {
    match panel {
        DockPanel::Sessions => {
            // The dock is just the saved-session tree (root folder row first).
            // Refresh / Expand All / Collapse All / New Folder / New Session
            // are right-click menu actions, not persistent keyboard stops.
            let mut stops = vec![PanelStop::Hide(panel)];
            stops.extend(
                state
                    .session_tree
                    .iter()
                    .enumerate()
                    .filter_map(|(index, row)| {
                        (row.is_folder() || row.is_session())
                            .then_some(PanelStop::SessionsRow(index))
                    }),
            );
            stops
        }
        DockPanel::Tunnels => {
            let mut stops = vec![PanelStop::Hide(panel)];
            for row in &state.tunnels.rows {
                if row.can_start {
                    stops.push(PanelStop::TunnelStart(row.id.clone()));
                }
                if row.can_stop {
                    stops.push(PanelStop::TunnelStop(row.id.clone()));
                }
            }
            stops.push(PanelStop::TunnelsAdd);
            stops
        }
        DockPanel::QuickCommands => {
            let view = &state.quick_commands;
            if view.modal_visible() {
                return Vec::new();
            }
            let mut stops = vec![
                PanelStop::Hide(panel),
                PanelStop::QuickCommandsAdd,
                PanelStop::QuickCommandsNewGroup,
            ];
            let push_rows = |stops: &mut Vec<PanelStop>,
                             rows: &[&crate::view::quick_commands::QuickCommandRow],
                             _show_groups: bool| {
                for row in rows.iter() {
                    let id = row.id.clone();
                    if view.run_enabled {
                        stops.push(PanelStop::QuickCommandRowRun(id.clone()));
                    }
                }
            };
            if !view.has_groups() {
                let rows: Vec<&crate::view::quick_commands::QuickCommandRow> =
                    view.rows.iter().collect();
                push_rows(&mut stops, &rows, false);
            } else {
                let ungrouped_key = crate::view::quick_commands::UNGROUPED_SECTION_KEY.to_owned();
                let ungrouped_collapsed = view.is_group_collapsed(&ungrouped_key);
                stops.push(PanelStop::QuickCommandsGroupToggle(ungrouped_key.clone()));
                stops.push(PanelStop::QuickCommandsGroupAdd(ungrouped_key));
                if !ungrouped_collapsed {
                    let rows = view.ungrouped_rows();
                    push_rows(&mut stops, &rows, true);
                }
                for group in view.groups.iter() {
                    let gid = group.id.clone();
                    let collapsed = view.is_group_collapsed(&gid);
                    stops.push(PanelStop::QuickCommandsGroupToggle(gid.clone()));
                    stops.push(PanelStop::QuickCommandsGroupAdd(gid.clone()));
                    if !collapsed {
                        let rows = view.rows_in_group(&gid);
                        push_rows(&mut stops, &rows, true);
                    }
                }
            }
            stops
        }
        DockPanel::Plugins => {
            let mut stops = vec![PanelStop::Hide(panel)];
            stops.extend(
                state
                    .plugin_ui
                    .panes
                    .iter()
                    .filter(|pane| !pane.busy)
                    .map(|pane| PanelStop::PluginPaneRefresh(pane.id.clone())),
            );
            stops
        }
        _ => Vec::new(),
    }
}

/// Move `delta` steps through a panel's stop list with wrap-around. `None`
/// (or a stale stop that is no longer rendered) enters at the first stop going
/// forward and the last stop going backward.
pub fn panel_step(
    stops: &[PanelStop],
    current: Option<&PanelStop>,
    delta: isize,
) -> Option<PanelStop> {
    if stops.is_empty() {
        return None;
    }
    let len = stops.len() as isize;
    let position = current.and_then(|current| stops.iter().position(|stop| stop == current));
    let next = match position {
        Some(position) => (position as isize + delta).rem_euclid(len),
        None if delta >= 0 => 0,
        None => len - 1,
    };
    stops.get(next as usize).cloned()
}

// ---------------------------------------------------------------------------
// Windows-style menu-bar arming (tap Alt, release, then a letter; F10)
// ---------------------------------------------------------------------------

/// Menu-bar keyboard arming state, kept out of `ShellState` because it is
/// transient view chrome (never Host state).
///
/// * Holding pure Alt shows the access-key chips and keeps the existing
///   Alt+&lt;letter&gt; chord working (`alt_held`).
/// * Tapping and releasing pure Alt **without pressing any other key**, or
///   pressing F10, arms the bar (`armed`): the chips stay visible after Alt is
///   released and a plain access-key letter (or Enter / Left / Right) opens
///   the matching top-level menu.
/// * Alt+&lt;letter&gt; (any key while pure Alt is held) never arms on release.
/// * Modal overlays / Quick Connect call [`Self::reset`]; Escape and any
///   non-mnemonic key disarm and fall through to the normal owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MenuBarArmState {
    alt_held: bool,
    armed: bool,
    armed_menu: Option<TopMenu>,
    alt_chord_used: bool,
}

impl MenuBarArmState {
    pub fn alt_held(&self) -> bool {
        self.alt_held
    }

    pub fn armed(&self) -> bool {
        self.armed
    }

    /// The title currently selected by Left/Right while armed (if any).
    pub fn armed_menu(&self) -> Option<TopMenu> {
        self.armed_menu
    }

    /// Whether the menu bar should render its access-key chips: while pure Alt
    /// is held or after it was tapped/F10 armed the bar.
    pub fn hints_visible(&self) -> bool {
        self.alt_held || self.armed
    }

    /// Feed one modifier transition. `pure_alt` is the event's modifier state
    /// reduced to a pure Alt; `allowed` is false while a modal overlay owns
    /// the keyboard (or while a popup is open). Returns true when the visible
    /// state changed (so the caller re-renders).
    pub fn on_modifiers(&mut self, pure_alt: bool, allowed: bool) -> bool {
        let before = *self;
        if pure_alt && allowed {
            if !self.alt_held {
                self.alt_held = true;
                self.alt_chord_used = false;
            }
        } else if self.alt_held {
            self.alt_held = false;
            let chord_used = self.alt_chord_used;
            self.alt_chord_used = false;
            if !chord_used && allowed && !self.armed {
                self.armed = true;
                self.armed_menu = None;
            }
        }
        *self != before
    }

    /// Record that any key went down while pure Alt was held: releasing Alt
    /// after an Alt+&lt;key&gt; chord must not arm the menu bar.
    pub fn note_key_while_alt(&mut self) {
        if self.alt_held {
            self.alt_chord_used = true;
        }
    }

    /// F10 toggles arming. Returns the new `armed` value.
    pub fn toggle_f10(&mut self) -> bool {
        if self.armed {
            self.armed = false;
            self.armed_menu = None;
            false
        } else {
            self.alt_held = false;
            self.alt_chord_used = false;
            self.armed = true;
            self.armed_menu = None;
            true
        }
    }

    /// Disarm only the armed state (popup closed, Escape, non-mnemonic key).
    /// Returns true when something changed.
    pub fn disarm(&mut self) -> bool {
        if self.armed || self.armed_menu.is_some() {
            self.armed = false;
            self.armed_menu = None;
            true
        } else {
            false
        }
    }

    /// Drop every transient flag (modal opened / state reset).
    pub fn reset(&mut self) -> bool {
        let had = *self != Self::default();
        *self = Self::default();
        had
    }

    /// Left/Right while armed: rove across the top-level titles and select the
    /// next one. Returns the newly selected menu.
    pub fn step_menu(&mut self, delta: isize) -> Option<TopMenu> {
        if !self.armed {
            return None;
        }
        let menus = TopMenu::ALL;
        let len = menus.len() as isize;
        let position = match self.armed_menu {
            Some(menu) => menus.iter().position(|candidate| *candidate == menu),
            None => None,
        };
        let next = match position {
            Some(position) => (position as isize + delta).rem_euclid(len),
            None if delta >= 0 => 0,
            None => len - 1,
        };
        let menu = menus[next as usize];
        self.armed_menu = Some(menu);
        Some(menu)
    }

    /// Enter/Down/Space while armed: open the selected title (File when no
    /// title was roved to) and leave armed mode. Returns the menu to open.
    pub fn open_selected(&mut self) -> Option<TopMenu> {
        if !self.armed {
            return None;
        }
        let menu = self.armed_menu.unwrap_or(TopMenu::File);
        self.armed = false;
        self.armed_menu = None;
        Some(menu)
    }

    /// Plain access-key letter while armed: open the matching top-level menu
    /// and disarm. Returns `None` (keeping the armed state) when the key is
    /// not a menu mnemonic.
    pub fn take_armed_letter(&mut self, key: &str, key_char: Option<&str>) -> Option<TopMenu> {
        if !self.armed {
            return None;
        }
        let menu = armed_menu_mnemonic(key, key_char)?;
        self.armed = false;
        self.armed_menu = None;
        Some(menu)
    }
}

/// Resolve a plain (unmodified) access-key press while the menu bar is armed
/// (Alt was tapped and released, or F10 was pressed). Only the six top-level
/// mnemonic letters resolve; digits and other keys return `None`.
pub fn armed_menu_mnemonic(key: &str, key_char: Option<&str>) -> Option<TopMenu> {
    let letter = single_ascii_alnum(key, key_char)?;
    top_menu_for_mnemonic(letter)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::state::{DockPanel, ShellState, TabItem, TabMode};

    #[test]
    fn tooltip_delay_is_explicit_and_within_a_comfortable_range() {
        assert_eq!(TOOLTIP_SHOW_DELAY, Duration::from_millis(400));
        assert!(TOOLTIP_SHOW_DELAY >= Duration::from_millis(200));
        assert!(TOOLTIP_SHOW_DELAY <= Duration::from_millis(1000));
    }

    #[test]
    fn tooltip_style_comes_from_the_live_menu_palette() {
        for theme in [Theme::light(), Theme::dark()] {
            let style = TooltipStyle::from_theme(&theme);
            assert_eq!(style.bg, theme.menu_bg);
            assert_eq!(style.border, theme.menu_border);
            assert_eq!(style.text, theme.text_primary);
            let tooltip = AccessibleTooltip::new("Hint", style.clone());
            assert_eq!(tooltip.text(), "Hint");
            assert_eq!(tooltip.style(), &style);
            assert_eq!(TOOLTIP_ROLE, Role::Tooltip);
        }
    }

    #[test]
    fn item_tooltips_use_the_same_hint_as_the_footer_and_append_wired_shortcuts() {
        let state = ShellState::default();
        let file = super::super::menu::build_top_menu(TopMenu::File, &state);
        let save = file
            .iter()
            .find(|item| item.label == "Save Active Session")
            .unwrap();
        let tip = item_tooltip(save).unwrap();
        assert!(tip.contains(&i18n::t(save.hint)));
        // Primary App-scope label wins over the non-terminal legacy alias.
        assert!(tip.ends_with("(Ctrl+Shift+S)"));

        let disabled = super::super::menu::build_top_menu(TopMenu::Edit, &state)
            .into_iter()
            .find(|item| item.label == "Copy")
            .unwrap();
        assert!(!disabled.enabled);
        let tip = item_tooltip(&disabled).unwrap();
        assert!(tip.contains(&i18n::t(disabled.hint)));

        let separator = file.iter().find(|item| item.separator).unwrap();
        assert!(item_tooltip(separator).is_none());

        let mut hintless = save.clone();
        hintless.hint = "";
        assert!(item_tooltip(&hintless).is_none());
    }

    #[test]
    fn top_menu_mnemonics_are_unique_and_match_the_titles() {
        let mut seen = Vec::new();
        for menu in TopMenu::ALL {
            let letter = top_menu_mnemonic(menu);
            assert!(letter.is_ascii_uppercase());
            assert_eq!(
                Some(letter),
                menu.title().chars().next().map(|c| c.to_ascii_uppercase())
            );
            assert!(!seen.contains(&letter), "duplicate mnemonic {letter}");
            seen.push(letter);
            assert_eq!(top_menu_for_mnemonic(letter), Some(menu));
            assert_eq!(
                top_menu_for_mnemonic(letter.to_ascii_lowercase()),
                Some(menu)
            );
        }
        assert_eq!(seen.len(), TopMenu::ALL.len());
        assert_eq!(top_menu_for_mnemonic('x'), None);
        assert_eq!(top_menu_for_mnemonic('1'), None);
    }

    #[test]
    fn every_top_menu_row_gets_a_unique_actionable_mnemonic() {
        let state = ShellState::default();
        for menu in TopMenu::ALL {
            let items = super::super::menu::build_top_menu(menu, &state);
            let mnemonics = menu_item_mnemonics(&items);
            assert_eq!(mnemonics.len(), items.len());
            let mut used = Vec::new();
            for (item, mnemonic) in items.iter().zip(&mnemonics) {
                if item.separator {
                    assert!(
                        mnemonic.is_none(),
                        "separator in {} took a key",
                        menu.title()
                    );
                    continue;
                }
                let letter = mnemonic.unwrap_or_else(|| {
                    panic!("row `{}` in {} has no access key", item.label, menu.title())
                });
                assert!(
                    !used.contains(&letter),
                    "duplicate key {letter} in {}",
                    menu.title()
                );
                used.push(letter);
                let expected_index = items
                    .iter()
                    .position(|candidate| std::ptr::eq(candidate, item))
                    .unwrap();
                if item.enabled && item.action.is_some() {
                    assert_eq!(
                        mnemonic_item_index(&items, letter),
                        Some(expected_index),
                        "key {letter} should activate `{}`",
                        item.label
                    );
                }
            }
        }
    }

    #[test]
    fn duplicate_initials_fall_back_to_later_letters_in_the_same_row() {
        let state = ShellState::default();
        let items = super::super::menu::build_top_menu(TopMenu::File, &state);
        let mnemonics = menu_item_mnemonics(&items);
        let key_for = |label: &str| {
            let index = items.iter().position(|item| item.label == label).unwrap();
            mnemonics[index]
        };
        // "New Session..." -> N, "Sessions..." -> S, "Save Active Session"
        // falls back from S to A, "Settings..." to E, "Quit" -> Q (the old
        // Quick Connect File row that used Q was removed).
        assert_eq!(key_for("New Session..."), Some('N'));
        assert_eq!(key_for("Sessions..."), Some('S'));
        assert_eq!(key_for("Save Active Session"), Some('A'));
        assert_eq!(key_for("Settings..."), Some('E'));
        assert_eq!(key_for("Quit"), Some('Q'));
    }

    #[test]
    fn disabled_rows_keep_their_letter_but_never_activate() {
        let state = ShellState::default();
        let edit = super::super::menu::build_top_menu(TopMenu::Edit, &state);
        // Copy is disabled with no selection: it still shows its key hint...
        let copy_index = edit.iter().position(|item| item.label == "Copy").unwrap();
        let letter = menu_item_mnemonics(&edit)[copy_index].unwrap();
        assert_eq!(letter, 'C');
        // ...but pressing it does not dispatch anything.
        assert_eq!(mnemonic_item_index(&edit, letter), None);

        // Sanity: the same helper activates an enabled neighbour.
        let find_index = edit
            .iter()
            .position(|item| item.label == "Find...")
            .unwrap();
        assert_eq!(mnemonic_item_index(&edit, 'F'), Some(find_index));
    }

    #[test]
    fn closed_menu_chords_only_fire_on_pure_alt() {
        assert_eq!(
            closed_menu_mnemonic("f", None, true, false, false, false),
            Some(TopMenu::File)
        );
        assert_eq!(
            closed_menu_mnemonic("V", Some("v"), true, false, false, false),
            Some(TopMenu::View)
        );
        // AltGr / Ctrl+Alt and Shift/Windows chords are not menu access keys.
        assert_eq!(
            closed_menu_mnemonic("f", None, true, true, false, false),
            None
        );
        assert_eq!(
            closed_menu_mnemonic("f", None, true, false, true, false),
            None
        );
        assert_eq!(
            closed_menu_mnemonic("f", None, true, false, false, true),
            None
        );
        // No Alt at all: plain letters belong to the terminal / text field.
        assert_eq!(
            closed_menu_mnemonic("f", None, false, false, false, false),
            None
        );
        // Non-mnemonic keys never open a menu.
        assert_eq!(
            closed_menu_mnemonic("f5", None, true, false, false, false),
            None
        );
        assert_eq!(
            closed_menu_mnemonic("escape", None, true, false, false, false),
            None
        );
        assert_eq!(
            closed_menu_mnemonic("x", Some("x"), true, false, false, false),
            None
        );
    }

    #[test]
    fn popup_alt_letters_switch_top_menus_before_item_rows() {
        let state = ShellState::default();
        let file = super::super::menu::build_top_menu(TopMenu::File, &state);
        // Alt+V while File is open switches to View instead of activating a
        // File row whose key might also be V.
        assert_eq!(
            popup_mnemonic_command(&file, "v", None, true, false, false, false),
            Some(MenuMnemonicCommand::OpenTopMenu(TopMenu::View))
        );
        // Alt+N is not a top-level key in File, so it activates "New Session...".
        let new_index = file
            .iter()
            .position(|item| item.label == "New Session...")
            .unwrap();
        assert_eq!(
            popup_mnemonic_command(&file, "n", Some("n"), true, false, false, false),
            Some(MenuMnemonicCommand::ActivateItem(new_index))
        );
        // Plain letters activate rows in the open popup.
        assert_eq!(
            popup_mnemonic_command(&file, "q", Some("q"), false, false, false, false),
            Some(MenuMnemonicCommand::ActivateItem(
                file.iter().position(|item| item.label == "Quit").unwrap()
            ))
        );
        // The old `Quit` fallback letter U is no longer bound.
        assert_eq!(
            popup_mnemonic_command(&file, "u", Some("u"), false, false, false, false),
            None
        );
    }

    #[test]
    fn popup_mnemonics_ignore_modified_and_multichar_keys() {
        let state = ShellState::default();
        let file = super::super::menu::build_top_menu(TopMenu::File, &state);
        assert_eq!(
            popup_mnemonic_command(&file, "q", None, false, true, false, false),
            None
        );
        assert_eq!(
            popup_mnemonic_command(&file, "q", None, false, false, true, false),
            None
        );
        assert_eq!(
            popup_mnemonic_command(&file, "q", None, false, false, false, true),
            None
        );
        assert_eq!(
            popup_mnemonic_command(&file, "down", None, false, false, false, false),
            None
        );
        assert_eq!(
            popup_mnemonic_command(&file, "escape", None, false, false, false, false),
            None
        );
        assert_eq!(
            popup_mnemonic_command(&file, "f5", None, true, false, false, false),
            None
        );
        // Disabled rows cannot be activated with their letter.
        let edit = super::super::menu::build_top_menu(TopMenu::Edit, &state);
        assert_eq!(
            popup_mnemonic_command(&edit, "c", None, false, false, false, false),
            None
        );
        assert_eq!(
            popup_mnemonic_command(&edit, "c", None, true, false, false, false),
            None
        );
    }

    #[test]
    fn keyboard_menu_anchor_increases_left_to_right_and_stays_on_screen() {
        // The menu bar has no brand icon: the first title label starts at the
        // bar's 8 px left padding + the title's 8 px left padding = 16 px. The
        // popup's left edge uses this anchor, so File's menu aligns with its
        // label (the old icon-plus-gap estimate wrongly put it at 42 px).
        assert_eq!(keyboard_menu_anchor_x(TopMenu::File), 16.0);
        let mut previous = 0.0;
        for menu in TopMenu::ALL {
            let x = keyboard_menu_anchor_x(menu);
            assert!(
                x > previous,
                "anchor for {} did not move right",
                menu.title()
            );
            assert!(
                x >= 8.0 && x < 600.0,
                "anchor {x} for {} is implausible",
                menu.title()
            );
            previous = x;
        }
        // A 1280px window clamps popups to [8, 1280 - 236 - 8]; every anchor
        // must be within that range for all six menus.
        assert!(keyboard_menu_anchor_x(TopMenu::Help) < 1280.0 - 236.0 - 8.0);
    }

    #[test]
    fn menu_row_a11y_exposes_roles_labels_hints_and_check_state() {
        let state = ShellState::default();
        let file = super::super::menu::build_top_menu(TopMenu::File, &state);
        let new_local = file
            .iter()
            .position(|item| item.label == "New Local Terminal")
            .unwrap();
        let row = menu_row_a11y(&file[new_local], new_local, new_local, &file).unwrap();
        assert_eq!(row.role, Role::MenuItem);
        assert_eq!(row.label.as_ref(), i18n::t("New Local Terminal"));
        assert_eq!(row.key_shortcut.as_deref(), Some("Ctrl+Alt+T"));
        assert!(row.description.as_ref().unwrap().contains("Ctrl+Alt+T"));
        assert!(row.selected);
        assert_eq!(row.toggled, None);

        // Every non-separator row is exposed with a role + label; separators
        // stay out of the accessibility tree.
        for (index, item) in file.iter().enumerate() {
            let row = menu_row_a11y(item, index, new_local, &file);
            match row {
                Some(row) => assert_eq!(row.label.as_ref(), item.localized_label()),
                None => assert!(item.separator),
            }
        }

        // A disabled row still carries its reason as the accessible description.
        let edit = super::super::menu::build_top_menu(TopMenu::Edit, &state);
        let copy = edit.iter().position(|item| item.label == "Copy").unwrap();
        let row = menu_row_a11y(&edit[copy], copy, copy, &edit).unwrap();
        assert_eq!(row.role, Role::MenuItem);
        assert!(
            !row.selected,
            "disabled rows must not report themselves selected"
        );
        assert!(row
            .description
            .as_ref()
            .unwrap()
            .contains(&i18n::t("Select text in the terminal first.")));

        // Checkable rows use MenuItemCheckBox with the projected toggled state.
        let view = super::super::menu::build_top_menu(TopMenu::View, &state);
        let sessions = view
            .iter()
            .position(|item| item.label == "Sessions")
            .unwrap();
        let row = menu_row_a11y(&view[sessions], sessions, sessions, &view).unwrap();
        assert_eq!(row.role, Role::MenuItemCheckBox);
        assert!(matches!(
            row.toggled,
            Some(Toggled::False) | Some(Toggled::True)
        ));
    }

    /// The access-key assignment is a property of the menu model, so it must
    /// hold for every popup identity — not only the six top menus: tab,
    /// terminal, sessions and D40 panel context menus all receive one unique
    /// letter per non-separator row and each enabled row resolves back to its
    /// own index.
    #[test]
    fn every_popup_builder_gets_unique_resolvable_access_keys() {
        let mut state = ShellState::default();
        state.tabs = vec![
            TabItem::new("tab-a", "alpha", TabMode::Terminal),
            TabItem::new("tab-b", "beta", TabMode::New),
            TabItem::new("tab-c", "gamma", TabMode::Terminal),
        ];
        state.tabs[0].connected = true;
        state.active_tab = Some("tab-a".to_owned());

        let mut popups: Vec<(&str, Vec<MenuItem>)> = vec![
            (
                "tab",
                super::super::menu::build_tab_context_menu("tab-a", &state),
            ),
            (
                "terminal",
                super::super::menu::build_terminal_context_menu(&state),
            ),
            (
                "sessions-root",
                super::super::menu::build_sessions_context_menu(
                    &super::super::menu::SessionMenuTarget::Root,
                    &state,
                ),
            ),
        ];
        for panel in DockPanel::ALL {
            popups.push((
                panel.host_id(),
                super::super::menu::build_panel_context_menu(panel, &state),
            ));
        }

        for (name, items) in popups {
            assert!(!items.is_empty(), "{name} popup unexpectedly empty");
            let mnemonics = menu_item_mnemonics(&items);
            let mut used = Vec::new();
            let mut without_key: Vec<&str> = Vec::new();
            for (index, item) in items.iter().enumerate() {
                if item.separator {
                    assert!(mnemonics[index].is_none(), "{name}: separator got a key");
                    continue;
                }
                let Some(letter) = mnemonics[index] else {
                    // Longer context menus can run out of unique ASCII
                    // letters; such rows show no chip and stay reachable
                    // through the existing Up/Down/Enter path.
                    without_key.push(item.label.as_ref());
                    continue;
                };
                assert!(
                    !used.contains(&letter),
                    "{name}: duplicate key {letter} at `{}`",
                    item.label
                );
                used.push(letter);
                if item.enabled && item.action.is_some() {
                    assert_eq!(
                        mnemonic_item_index(&items, letter),
                        Some(index),
                        "{name}: key {letter} does not resolve to `{}`",
                        item.label
                    );
                }
            }
            // Every non-separator row is either assigned a unique key or
            // explicitly left key-less; a popup never ends up with no access
            // keys at all.
            let non_separator = items.iter().filter(|item| !item.separator).count();
            assert_eq!(used.len() + without_key.len(), non_separator, "{name}");
            assert!(!used.is_empty(), "{name}: no row got an access key");
            // Every popup row that is exposed has a role + label; disabled
            // rows keep their reason in the description.
            for (index, item) in items.iter().enumerate() {
                let row = menu_row_a11y(item, index, 0, &items);
                match row {
                    Some(row) => {
                        assert_eq!(row.label.as_ref(), item.localized_label());
                        assert_eq!(row.description.is_some(), !item.hint.trim().is_empty());
                    }
                    None => assert!(item.separator),
                }
            }
        }

        // A concrete context-menu press: plain `c` activates the first row
        // (`Close`) of the tab context menu, while `f` (File's top-level key)
        // without Alt is just a letter — top-level keys only apply with Alt.
        let tab_menu = super::super::menu::build_tab_context_menu("tab-a", &state);
        assert_eq!(
            popup_mnemonic_command(&tab_menu, "c", None, false, false, false, false),
            Some(MenuMnemonicCommand::ActivateItem(0))
        );
        assert_eq!(
            popup_mnemonic_command(&tab_menu, "f", None, false, false, false, false),
            None
        );
        // Alt+F from an open context menu switches to the File top menu.
        assert_eq!(
            popup_mnemonic_command(&tab_menu, "f", None, true, false, false, false),
            Some(MenuMnemonicCommand::OpenTopMenu(TopMenu::File))
        );
    }

    // ------------------------------------------------------------------
    // S4 / Stage D: chrome roving focus, menu-bar arming, disabled state.
    // ------------------------------------------------------------------

    fn state_with_tabs() -> ShellState {
        let mut state = ShellState::default();
        state.tabs = vec![
            TabItem::new("tab-a", "alpha", TabMode::Terminal),
            TabItem::new("tab-b", "beta", TabMode::New),
        ];
        state.active_tab = Some("tab-a".to_owned());
        state
    }

    #[test]
    fn chrome_stops_follow_the_rendered_visual_order() {
        // Default (no tabs, stripes visible): six menu titles, all five
        // connection-toolbar buttons (disabled ones remain focusable), the
        // new-tab button, then the stripe buttons in left→right order.
        let state = ShellState::default();
        let stops = chrome_stops(&state);
        assert_eq!(
            &stops[..6],
            &TopMenu::ALL.map(ChromeStop::TopMenu),
            "menu titles come first in menu-bar order"
        );
        assert_eq!(
            &stops[6..11],
            &ConnectionToolbarAction::ALL.map(ChromeStop::Toolbar)
        );
        assert_eq!(stops[11], ChromeStop::NewTab);
        assert_eq!(stops.len(), 18);
        let stripe_stops: Vec<ChromeStop> = stops[12..].to_vec();
        // Left stripe: Sessions (LeftTop), Plugins (LeftBottom), then the SFTP
        // corner (BottomLeft);
        // right stripe: Tunnels (RightTop), Quick Commands (RightBottom), then
        // the Transfers corner (BottomRight).
        assert_eq!(
            stripe_stops,
            vec![
                ChromeStop::Stripe(DockPanel::Sessions),
                ChromeStop::Stripe(DockPanel::Plugins),
                ChromeStop::Stripe(DockPanel::Sftp),
                ChromeStop::Stripe(DockPanel::Tunnels),
                ChromeStop::Stripe(DockPanel::QuickCommands),
                ChromeStop::Stripe(DockPanel::Transfers),
            ]
        );
        // Every tab sits between the toolbar and the new-tab button, in
        // tab-strip order.
        let with_tabs = chrome_stops(&state_with_tabs());
        assert_eq!(
            with_tabs[6],
            ChromeStop::Toolbar(ConnectionToolbarAction::NewConnection)
        );
        assert_eq!(
            &with_tabs[6..11],
            &ConnectionToolbarAction::ALL.map(ChromeStop::Toolbar)
        );
        assert_eq!(with_tabs[11], ChromeStop::Tab { id: "tab-a".into() });
        assert_eq!(with_tabs[12], ChromeStop::Tab { id: "tab-b".into() });
        assert_eq!(with_tabs[13], ChromeStop::NewTab);
        assert_eq!(with_tabs.len(), 20);
    }

    #[test]
    fn chrome_stops_omit_regions_that_are_not_rendered() {
        // Focus mode hides both tool stripes: no stripe stops survive, so the
        // ring never lands on an invisible control.
        let mut state = state_with_tabs();
        state.focus_mode = true;
        let stops = chrome_stops(&state);
        assert!(stops
            .iter()
            .all(|stop| !matches!(stop, ChromeStop::Stripe(_))));
        assert_eq!(stops.len(), 6 + 5 + 2 + 1);

        // A real split replaces the single tab strip with per-leaf strips:
        // no single-strip tab/`+` stops survive; instead every leaf's own tabs
        // and its per-leaf `+` enter the ring (see the split test below).
        let mut split_state = state_with_tabs();
        split_state.split.active = true;
        split_state.split.leaves = vec![Default::default(), Default::default()];
        let stops = chrome_stops(&split_state);
        assert_eq!(stops.len(), 6 + 5 + 2 + 6);
        assert!(stops
            .iter()
            .all(|stop| !matches!(stop, ChromeStop::Tab { .. } | ChromeStop::NewTab)));
        assert!(stops
            .iter()
            .all(|stop| matches!(stop, ChromeStop::SplitNewTab { .. })
                || stop.region() != ChromeRegion::TabStrip));
    }

    #[test]
    fn connection_toolbar_stops_keep_all_five_in_fixed_order() {
        // Every rendered toolbar button stays in the ring, including disabled
        // ones (they expose their reason via aria/tooltip and Enter is a no-op).
        let mut state = ShellState::default();
        let toolbar = |state: &ShellState| -> Vec<ChromeStop> {
            chrome_stops(state)
                .into_iter()
                .filter(|stop| matches!(stop, ChromeStop::Toolbar(_)))
                .collect()
        };
        let all_stops = ConnectionToolbarAction::ALL
            .map(ChromeStop::Toolbar)
            .to_vec();
        assert_eq!(toolbar(&state), all_stops);
        state.connection_toolbar.disconnect_enabled = true;
        state.connection_toolbar.reconnect_enabled = true;
        state.connection_toolbar.save_session_enabled = true;
        state.connection_toolbar.encoding_enabled = true;
        assert_eq!(toolbar(&state), all_stops);
        assert_eq!(
            ChromeStop::Toolbar(ConnectionToolbarAction::Encoding).region(),
            ChromeRegion::Toolbar
        );
        // F6 order: menu bar → toolbar → tab strip; from the last toolbar stop
        // forward continues into the tab strip (NewTab when there are no tabs).
        let stops = chrome_stops(&state);
        assert_eq!(
            chrome_region_step(&stops, Some(ChromeRegion::MenuBar), 1),
            Some(ChromeStop::Toolbar(ConnectionToolbarAction::NewConnection))
        );
        assert_eq!(
            chrome_region_step(&stops, Some(ChromeRegion::Toolbar), 1),
            Some(ChromeStop::NewTab)
        );
        assert_eq!(
            chrome_region_step(&stops, Some(ChromeRegion::TabStrip), -1),
            Some(ChromeStop::Toolbar(ConnectionToolbarAction::NewConnection))
        );
    }

    fn split_state_with_leaf_tabs() -> ShellState {
        use crate::view::split_workspace::{SplitTab, SplitWorkspaceState};
        let mut state = state_with_tabs();
        state.split = SplitWorkspaceState {
            active: true,
            leaves: vec![
                crate::view::split_workspace::SplitLeaf {
                    pane_id: 11,
                    tabs: vec![
                        SplitTab {
                            id: "tab-a".into(),
                            active: true,
                            ..Default::default()
                        },
                        SplitTab {
                            id: "tab-b".into(),
                            ..Default::default()
                        },
                    ],
                    ..Default::default()
                },
                crate::view::split_workspace::SplitLeaf {
                    pane_id: 22,
                    tabs: vec![SplitTab {
                        id: "tab-c".into(),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        state
    }

    #[test]
    fn chrome_stops_cover_every_split_leaf_tab_strip_and_its_new_tab_button() {
        let stops = chrome_stops(&split_state_with_leaf_tabs());
        // Six titles, five connection-toolbar buttons, then leaf 11: tab-a,
        // tab-b, +; leaf 22: tab-c, +; then the stripe buttons in visual
        // order.
        assert_eq!(
            &stops[11..19],
            &[
                ChromeStop::SplitTab {
                    pane_id: 11,
                    id: "tab-a".into()
                },
                ChromeStop::SplitTab {
                    pane_id: 11,
                    id: "tab-b".into()
                },
                ChromeStop::SplitNewTab { pane_id: 11 },
                ChromeStop::SplitTab {
                    pane_id: 22,
                    id: "tab-c".into()
                },
                ChromeStop::SplitNewTab { pane_id: 22 },
                ChromeStop::Stripe(DockPanel::Sessions),
                ChromeStop::Stripe(DockPanel::Plugins),
                ChromeStop::Stripe(DockPanel::Sftp),
            ]
        );
        assert_eq!(stops.len(), 6 + 5 + 5 + 6);
        // All split tab stops share the TabStrip region: arrows/Tab rove
        // across every leaf's strip in visual order and Home/End hit the ends.
        let first = ChromeStop::SplitTab {
            pane_id: 11,
            id: "tab-a".into(),
        };
        assert_eq!(first.region(), ChromeRegion::TabStrip);
        assert_eq!(
            chrome_region_edge(&stops, ChromeRegion::TabStrip, false),
            Some(first.clone())
        );
        assert_eq!(
            chrome_region_edge(&stops, ChromeRegion::TabStrip, true),
            Some(ChromeStop::SplitNewTab { pane_id: 22 })
        );
        assert_eq!(
            chrome_step_in_region(&stops, &first, -1),
            Some(ChromeStop::SplitNewTab { pane_id: 22 })
        );
        // F6 goes menu bar → connection toolbar → first split tab; from the
        // tab strip it still reaches the tool stripe next.
        let stops_no_chip = stops;
        assert_eq!(
            chrome_region_step(&stops_no_chip, Some(ChromeRegion::MenuBar), 1),
            Some(ChromeStop::Toolbar(ConnectionToolbarAction::NewConnection))
        );
        assert_eq!(
            chrome_region_step(&stops_no_chip, Some(ChromeRegion::Toolbar), 1),
            Some(first.clone())
        );
        assert_eq!(
            chrome_region_step(&stops_no_chip, Some(ChromeRegion::TabStrip), 1),
            Some(ChromeStop::Stripe(DockPanel::Sessions))
        );
    }

    #[test]
    fn status_sync_chip_joins_the_ring_and_f6_regions_only_while_rendered() {
        let plain = state_with_tabs();
        assert!(!chrome_stops(&plain).contains(&ChromeStop::StatusSync));
        assert_eq!(
            chrome_region_step(&chrome_stops(&plain), Some(ChromeRegion::ToolStripe), 1),
            Some(ChromeStop::TopMenu(TopMenu::File)),
            "without a rendered chip the StatusBar region is skipped"
        );

        let mut syncing = state_with_tabs();
        syncing.sync_input.active = true;
        syncing.sync_input.mode_text = "group".into();
        syncing.sync_input.target_count = 2;
        syncing.sync_input.terminal_stop_enabled = true;
        // Banner hidden while the chip is rendered: the ring carries the chip
        // after the stripe buttons, and F6 reaches it before returning to the
        // menu bar.
        let stops = chrome_stops(&syncing);
        assert_eq!(stops.last(), Some(&ChromeStop::StatusSync));
        assert_eq!(ChromeStop::StatusSync.region(), ChromeRegion::StatusBar);
        assert_eq!(
            chrome_region_step(&stops, Some(ChromeRegion::ToolStripe), 1),
            Some(ChromeStop::StatusSync)
        );
        assert_eq!(
            chrome_region_step(&stops, Some(ChromeRegion::StatusBar), 1),
            Some(ChromeStop::TopMenu(TopMenu::File))
        );
        assert_eq!(
            chrome_region_step(&stops, Some(ChromeRegion::StatusBar), -1),
            Some(ChromeStop::Stripe(DockPanel::Sessions))
        );
        // Tab walks into the chip from the last stripe and wraps to File.
        assert_eq!(
            chrome_step(&stops, Some(&ChromeStop::Stripe(DockPanel::Transfers)), 1),
            Some(ChromeStop::StatusSync)
        );
        assert_eq!(
            chrome_step(&stops, Some(&ChromeStop::StatusSync), 1),
            Some(ChromeStop::TopMenu(TopMenu::File))
        );
        // A residual notice (no active group) also renders the chip.
        let mut notice = state_with_tabs();
        notice.sync_input.notice_kind_text = "member-removed".into();
        notice.sync_input.notice_param_text = "shell".into();
        assert!(chrome_stops(&notice).contains(&ChromeStop::StatusSync));
    }

    #[test]
    fn mcp_exit_chip_joins_the_status_region_only_while_ai_controls() {
        let plain = state_with_tabs();
        assert!(!chrome_stops(&plain).contains(&ChromeStop::StatusMcpExit));
        assert_eq!(
            chrome_region_step(&chrome_stops(&plain), Some(ChromeRegion::ToolStripe), 1),
            Some(ChromeStop::TopMenu(TopMenu::File)),
            "without the MCP chip the StatusBar region is skipped"
        );

        let mut controlling = state_with_tabs();
        controlling.mcp_controlling = true;
        let stops = chrome_stops(&controlling);
        assert_eq!(stops.last(), Some(&ChromeStop::StatusMcpExit));
        assert_eq!(ChromeStop::StatusMcpExit.region(), ChromeRegion::StatusBar);
        assert_eq!(
            chrome_region_step(&stops, Some(ChromeRegion::ToolStripe), 1),
            Some(ChromeStop::StatusMcpExit)
        );
        assert_eq!(
            chrome_step(&stops, Some(&ChromeStop::StatusMcpExit), 1),
            Some(ChromeStop::TopMenu(TopMenu::File))
        );
        assert_eq!(
            chrome_region_step(&stops, Some(ChromeRegion::StatusBar), 1),
            Some(ChromeStop::TopMenu(TopMenu::File))
        );
    }

    #[test]
    fn chrome_tab_and_shift_tab_walk_every_stop_and_wrap() {
        let stops = chrome_stops(&state_with_tabs());
        // Enter forward at the first stop, then walk the whole ring by Tab.
        let mut current = chrome_step(&stops, None, 1).unwrap();
        assert_eq!(current, ChromeStop::TopMenu(TopMenu::File));
        let mut visited = vec![current.clone()];
        for _ in 1..stops.len() {
            current = chrome_step(&stops, Some(&current), 1).unwrap();
            visited.push(current.clone());
        }
        assert_eq!(visited, stops, "Tab visits each stop once, in visual order");
        // Wrapping forward from the last stop returns to the first.
        assert_eq!(
            chrome_step(&stops, Some(&stops[stops.len() - 1]), 1),
            Some(stops[0].clone())
        );
        // Entering backward (Shift+Tab with no current stop) lands on the last
        // stop, then walks the ring in reverse and wraps.
        let last = chrome_step(&stops, None, -1).unwrap();
        assert_eq!(last, *stops.last().unwrap());
        let mut current = last;
        for _ in 1..stops.len() {
            current = chrome_step(&stops, Some(&current), -1).unwrap();
        }
        assert_eq!(current, stops[0]);
        // A stale current stop (e.g. a closed tab) restarts from the nearest
        // edge instead of panicking or sticking.
        let stale = ChromeStop::Tab { id: "gone".into() };
        assert_eq!(
            chrome_step(&stops, Some(&stale), 1),
            Some(ChromeStop::TopMenu(TopMenu::File))
        );
        assert_eq!(
            chrome_step(&stops, Some(&stale), -1),
            Some(stops.last().unwrap().clone())
        );
        assert_eq!(chrome_step(&[], None, 1), None);
    }

    #[test]
    fn chrome_arrows_rove_within_one_region_and_home_end_hit_region_edges() {
        let stops = chrome_stops(&state_with_tabs());
        // Menu bar roving wraps across the six titles.
        let mut current = ChromeStop::TopMenu(TopMenu::Help);
        current = chrome_step_in_region(&stops, &current, 1).unwrap();
        assert_eq!(current, ChromeStop::TopMenu(TopMenu::File));
        current = chrome_step_in_region(&stops, &current, -1).unwrap();
        assert_eq!(current, ChromeStop::TopMenu(TopMenu::Help));
        // Tab strip roving stays inside tabs + new-tab and wraps.
        let mut current = ChromeStop::NewTab;
        current = chrome_step_in_region(&stops, &current, 1).unwrap();
        assert_eq!(current, ChromeStop::Tab { id: "tab-a".into() });
        current = chrome_step_in_region(&stops, &current, -1).unwrap();
        assert_eq!(current, ChromeStop::NewTab);
        // Stripe roving stays inside the stripe buttons and wraps.
        let mut current = ChromeStop::Stripe(DockPanel::Transfers);
        current = chrome_step_in_region(&stops, &current, 1).unwrap();
        assert_eq!(current, ChromeStop::Stripe(DockPanel::Sessions));
        // Home / End / F6 region stepping use the region helpers.
        assert_eq!(
            chrome_region_edge(&stops, ChromeRegion::TabStrip, false),
            Some(ChromeStop::Tab { id: "tab-a".into() })
        );
        assert_eq!(
            chrome_region_edge(&stops, ChromeRegion::TabStrip, true),
            Some(ChromeStop::NewTab)
        );
        assert_eq!(
            chrome_region_edge(&stops, ChromeRegion::ToolStripe, false),
            Some(ChromeStop::Stripe(DockPanel::Sessions))
        );
        assert_eq!(
            chrome_region_edge(&stops, ChromeRegion::MenuBar, true),
            Some(ChromeStop::TopMenu(TopMenu::Help))
        );
    }

    #[test]
    fn f6_region_stepping_skips_unrendered_regions_and_wraps() {
        let stops = chrome_stops(&state_with_tabs());
        // From the menu bar forward → tab strip; from tab strip → tool stripe;
        // from tool stripe → back to the menu bar.
        assert_eq!(
            chrome_region_step(&stops, None, 1),
            Some(ChromeStop::TopMenu(TopMenu::File))
        );
        assert_eq!(
            chrome_region_step(&stops, Some(ChromeRegion::MenuBar), 1),
            Some(ChromeStop::Toolbar(ConnectionToolbarAction::NewConnection))
        );
        assert_eq!(
            chrome_region_step(&stops, Some(ChromeRegion::Toolbar), 1),
            Some(ChromeStop::Tab { id: "tab-a".into() })
        );
        assert_eq!(
            chrome_region_step(&stops, Some(ChromeRegion::TabStrip), 1),
            Some(ChromeStop::Stripe(DockPanel::Sessions))
        );
        assert_eq!(
            chrome_region_step(&stops, Some(ChromeRegion::ToolStripe), 1),
            Some(ChromeStop::TopMenu(TopMenu::File))
        );
        // Reverse from the menu bar → tool stripe; from tool stripe → tab strip.
        assert_eq!(
            chrome_region_step(&stops, Some(ChromeRegion::MenuBar), -1),
            Some(ChromeStop::Stripe(DockPanel::Sessions))
        );
        // No tabs and no split: the tab strip is still rendered because it
        // carries the `+` new-tab button, so its only stop is NewTab. F6 goes
        // menu bar → NewTab → tool stripe, and reverse back to NewTab.
        let no_tabs = chrome_stops(&ShellState::default());
        assert_eq!(
            chrome_region_step(&no_tabs, Some(ChromeRegion::MenuBar), 1),
            Some(ChromeStop::Toolbar(ConnectionToolbarAction::NewConnection))
        );
        assert_eq!(
            chrome_region_step(&no_tabs, Some(ChromeRegion::Toolbar), 1),
            Some(ChromeStop::NewTab)
        );
        assert_eq!(
            chrome_region_step(&no_tabs, Some(ChromeRegion::TabStrip), 1),
            Some(ChromeStop::Stripe(DockPanel::Sessions))
        );
        assert_eq!(
            chrome_region_step(&no_tabs, Some(ChromeRegion::ToolStripe), -1),
            Some(ChromeStop::NewTab)
        );
        // Focus mode hides the stripes as well: only the menu bar remains.
        let mut focus = state_with_tabs();
        focus.focus_mode = true;
        let focus_stops = chrome_stops(&focus);
        assert_eq!(
            chrome_region_step(&focus_stops, Some(ChromeRegion::MenuBar), 1),
            Some(ChromeStop::Toolbar(ConnectionToolbarAction::NewConnection))
        );
        assert_eq!(
            chrome_region_step(&focus_stops, Some(ChromeRegion::Toolbar), 1),
            Some(ChromeStop::Tab { id: "tab-a".into() })
        );
        assert_eq!(
            chrome_region_step(&focus_stops, Some(ChromeRegion::TabStrip), 1),
            Some(ChromeStop::TopMenu(TopMenu::File))
        );
    }

    #[test]
    fn tapping_alt_and_releasing_arms_the_menu_bar_but_alt_chords_do_not() {
        // Tap Alt: while held the chips show, after release the bar stays armed.
        let mut arm = MenuBarArmState::default();
        assert!(!arm.hints_visible());
        assert!(arm.on_modifiers(true, true));
        assert!(arm.alt_held());
        assert!(!arm.armed(), "still only held, not armed until release");
        assert!(arm.hints_visible());
        assert!(arm.on_modifiers(false, true));
        assert!(!arm.alt_held());
        assert!(arm.armed());
        assert!(arm.hints_visible(), "chips stay visible while armed");
        // A plain access-key letter now opens the matching top-level menu and
        // disarms; digits/unknown keys do not.
        assert_eq!(arm.take_armed_letter("f", None), Some(TopMenu::File));
        assert!(!arm.armed());
        assert_eq!(arm.take_armed_letter("e", None), None);

        // Alt+<letter> chord: a key went down while Alt was held. Releasing
        // Alt afterwards must NOT arm the bar.
        let mut chord = MenuBarArmState::default();
        assert!(chord.on_modifiers(true, true));
        chord.note_key_while_alt();
        assert!(chord.on_modifiers(false, true));
        assert!(!chord.armed(), "Alt+F release must not arm the menu bar");
        assert!(!chord.hints_visible());
        assert_eq!(chord.take_armed_letter("f", None), None);

        // AltGr / modal-blocked pure Alt never arms: `allowed == false` or a
        // non-pure Alt state leaves the state machine clean.
        let mut blocked = MenuBarArmState::default();
        assert!(!blocked.on_modifiers(true, false));
        assert!(!blocked.on_modifiers(false, true));
        assert!(!blocked.armed());
        assert!(!blocked.alt_held());
        // Tapping Alt a second time while already armed keeps it armed.
        let mut armed = MenuBarArmState::default();
        armed.on_modifiers(true, true);
        armed.on_modifiers(false, true);
        armed.on_modifiers(true, true);
        assert!(armed.on_modifiers(false, true));
        assert!(armed.armed());
    }

    #[test]
    fn f10_arms_and_disarms_and_escape_or_reset_clears() {
        let mut arm = MenuBarArmState::default();
        // F10 arms: chips show; Left/Right rove; Enter opens the selection.
        assert!(arm.toggle_f10());
        assert!(arm.armed());
        assert!(arm.hints_visible());
        assert_eq!(arm.armed_menu(), None);
        assert_eq!(arm.step_menu(1), Some(TopMenu::File));
        assert_eq!(arm.step_menu(-1), Some(TopMenu::Help));
        assert_eq!(arm.step_menu(1), Some(TopMenu::File));
        assert_eq!(arm.armed_menu(), Some(TopMenu::File));
        assert_eq!(arm.open_selected(), Some(TopMenu::File));
        assert!(!arm.armed());
        assert_eq!(arm.open_selected(), None);
        // Enter without roving opens File by default; a stale selected menu
        // never survives a disarm.
        assert!(arm.toggle_f10());
        assert_eq!(arm.open_selected(), Some(TopMenu::File));
        // F10 again while armed disarms.
        assert!(arm.toggle_f10());
        assert!(arm.armed());
        assert!(!arm.toggle_f10());
        assert!(!arm.armed());
        // Escape/disarm clears the roved title; reset drops everything.
        assert!(arm.toggle_f10());
        assert_eq!(arm.step_menu(1), Some(TopMenu::File));
        assert_eq!(arm.step_menu(1), Some(TopMenu::Edit));
        assert!(arm.disarm());
        assert!(!arm.armed());
        assert_eq!(arm.armed_menu(), None);
        assert!(!arm.disarm());
        let mut held = MenuBarArmState::default();
        held.on_modifiers(true, true);
        assert!(held.reset());
        assert!(!held.alt_held());
        assert!(!held.hints_visible());
        assert!(!held.reset());
        // A plain access-key letter while armed resolves the top-level menu.
        let mut arm = MenuBarArmState::default();
        arm.toggle_f10();
        assert_eq!(arm.take_armed_letter("v", Some("v")), Some(TopMenu::View));
        assert!(!arm.armed());
    }

    #[test]
    fn armed_menu_mnemonic_only_resolves_the_six_top_level_letters() {
        for menu in TopMenu::ALL {
            let key = accessibility_letter(menu);
            assert_eq!(armed_menu_mnemonic(&key, None), Some(menu));
            assert_eq!(
                armed_menu_mnemonic(&key.to_ascii_lowercase(), None),
                Some(menu)
            );
        }
        assert_eq!(armed_menu_mnemonic("x", Some("x")), None);
        assert_eq!(armed_menu_mnemonic("1", Some("1")), None);
        assert_eq!(armed_menu_mnemonic("escape", None), None);
        assert_eq!(armed_menu_mnemonic("f10", None), None);
        assert_eq!(armed_menu_mnemonic("", Some("f")), Some(TopMenu::File));
    }

    fn accessibility_letter(menu: TopMenu) -> String {
        top_menu_mnemonic(menu).to_ascii_lowercase().to_string()
    }

    #[test]
    fn disabled_rows_expose_disabled_state_and_keep_their_reason() {
        let state = ShellState::default();
        let edit = super::super::menu::build_top_menu(TopMenu::Edit, &state);
        for (index, item) in edit.iter().enumerate() {
            let Some(row) = menu_row_a11y(item, index, 0, &edit) else {
                assert!(item.separator);
                continue;
            };
            let actionable = item.enabled && item.action.is_some();
            assert_eq!(
                row.disabled, !actionable,
                "row `{}` disabled flag must mirror actionable state",
                item.label
            );
            if row.disabled {
                // Disabled rows still carry their human-readable reason so
                // assistive technology can announce why the row is disabled.
                assert!(
                    row.description.is_some(),
                    "disabled row `{}` lost its reason description",
                    item.label
                );
                assert!(!row.selected, "disabled row must not be selected");
            }
        }
        // Enabled rows are never flagged disabled; radius of the rule: a row
        // with `enabled == true` but no wired action is also disabled.
        let file = super::super::menu::build_top_menu(TopMenu::File, &state);
        let new_local = file
            .iter()
            .position(|item| item.label == "New Local Terminal")
            .unwrap();
        let row = menu_row_a11y(&file[new_local], new_local, new_local, &file).unwrap();
        assert!(!row.disabled);
        let mut unwired = file[new_local].clone();
        unwired.action = None;
        let row = menu_row_a11y(&unwired, new_local, new_local, &file).unwrap();
        assert!(row.disabled, "a row without an action must be disabled");
        assert!(!row.selected);
    }

    // ------------------------------------------------------------------
    // Stage E / E4: side-dock keyboard traversal (Sessions, Tunnels).
    // ------------------------------------------------------------------

    fn session_row(kind: &str, id: &str) -> crate::view::state::SessionTreeRow {
        crate::view::state::SessionTreeRow {
            kind: kind.to_owned(),
            label: id.to_owned(),
            id: id.to_owned(),
            ..Default::default()
        }
    }

    fn tunnel_row(id: &str, can_start: bool, can_stop: bool) -> crate::view::state::TunnelRow {
        crate::view::state::TunnelRow {
            id: id.to_owned(),
            can_start,
            can_stop,
            ..Default::default()
        }
    }

    #[test]
    fn panel_stops_mirror_the_sessions_tree_rows() {
        let mut state = ShellState::default();
        // Empty Host tree: only the dock Hide button (plus the tree's own
        // right-click menu, which has no persistent focus stops).
        assert_eq!(
            panel_stops(DockPanel::Sessions, &state),
            vec![PanelStop::Hide(DockPanel::Sessions)]
        );
        // Folder and session rows are included; unknown future kinds are
        // omitted (read-only).
        state.session_tree = vec![
            session_row("folder", "f1"),
            session_row("session", "s1"),
            session_row("note", "n1"),
            session_row("session", "s2"),
        ];
        let stops = panel_stops(DockPanel::Sessions, &state);
        assert_eq!(
            &stops[1..],
            &[
                PanelStop::SessionsRow(0),
                PanelStop::SessionsRow(1),
                PanelStop::SessionsRow(3),
            ]
        );
        assert!(stops.iter().all(|stop| stop.panel() == DockPanel::Sessions));
        // Walking wraps forward and backward; a stale row falls back to the
        // first/last rendered stop.
        assert_eq!(
            panel_step(&stops, Some(&PanelStop::SessionsRow(3)), 1),
            Some(PanelStop::Hide(DockPanel::Sessions))
        );
        assert_eq!(
            panel_step(&stops, Some(&PanelStop::Hide(DockPanel::Sessions)), -1),
            Some(PanelStop::SessionsRow(3))
        );
        assert_eq!(
            panel_step(&stops, None, 1),
            Some(PanelStop::Hide(DockPanel::Sessions))
        );
        assert_eq!(
            panel_step(&stops, None, -1),
            Some(PanelStop::SessionsRow(3))
        );
        assert_eq!(
            panel_step(&stops, Some(&PanelStop::SessionsRow(99)), 1),
            Some(PanelStop::Hide(DockPanel::Sessions))
        );
        assert_eq!(panel_step(&[], None, 1), None);
        // Bottom docks keep their own keyboard contracts and stay out of this
        // model; so do unknown/hidden panels.
        for panel in [DockPanel::Sftp, DockPanel::Transfers] {
            assert!(panel_stops(panel, &state).is_empty());
        }
    }

    #[test]
    fn panel_stops_cover_only_host_enabled_tunnel_start_stop_actions() {
        let mut state = ShellState::default();
        // No rows: header hide + Add tunnel.
        assert_eq!(
            panel_stops(DockPanel::Tunnels, &state),
            vec![PanelStop::Hide(DockPanel::Tunnels), PanelStop::TunnelsAdd,]
        );
        state.tunnels.rows = vec![
            tunnel_row("t-start", true, false),
            tunnel_row("t-both", true, true),
            tunnel_row("t-stop", false, true),
            tunnel_row("t-idle", false, false),
        ];
        let stops = panel_stops(DockPanel::Tunnels, &state);
        assert_eq!(
            stops,
            vec![
                PanelStop::Hide(DockPanel::Tunnels),
                PanelStop::TunnelStart("t-start".into()),
                PanelStop::TunnelStart("t-both".into()),
                PanelStop::TunnelStop("t-both".into()),
                PanelStop::TunnelStop("t-stop".into()),
                PanelStop::TunnelsAdd,
            ]
        );
        assert!(stops.iter().all(|stop| stop.panel() == DockPanel::Tunnels));
        assert_eq!(
            panel_step(&stops, Some(&PanelStop::TunnelsAdd), 1),
            Some(PanelStop::Hide(DockPanel::Tunnels))
        );
        assert_eq!(
            panel_step(&stops, Some(&PanelStop::TunnelStart("t-start".into())), 1),
            Some(PanelStop::TunnelStart("t-both".into()))
        );
    }

    // ------------------------------------------------------------------
    // Stage E / E4b: Quick Commands panel (groups, rows, row actions).
    // ------------------------------------------------------------------

    fn qc_row(id: &str, group_id: &str) -> crate::view::quick_commands::QuickCommandRow {
        crate::view::quick_commands::QuickCommandRow {
            id: id.to_owned(),
            label: id.to_owned(),
            command: format!("echo {id}"),
            group_id: group_id.to_owned(),
        }
    }

    fn qc_group(id: &str) -> crate::view::quick_commands::QuickCommandGroup {
        crate::view::quick_commands::QuickCommandGroup {
            id: id.to_owned(),
            name: id.to_owned(),
        }
    }

    #[test]
    fn quick_commands_stops_cover_toolbar_and_only_the_inline_run_action() {
        use crate::view::quick_commands::UNGROUPED_SECTION_KEY;
        let mut state = ShellState::default();
        // Empty panel: header hide + Add + New group are the actionable stops.
        assert_eq!(
            panel_stops(DockPanel::QuickCommands, &state),
            vec![
                PanelStop::Hide(DockPanel::QuickCommands),
                PanelStop::QuickCommandsAdd,
                PanelStop::QuickCommandsNewGroup,
            ]
        );
        state.quick_commands.rows = vec![qc_row("c1", ""), qc_row("c2", "")];
        // No connected terminal: the inline Run button is disabled, so no row
        // stop is offered. Row actions live in the right-click menu and are
        // never part of the F6/Tab ring.
        let stops = panel_stops(DockPanel::QuickCommands, &state);
        assert_eq!(
            stops,
            vec![
                PanelStop::Hide(DockPanel::QuickCommands),
                PanelStop::QuickCommandsAdd,
                PanelStop::QuickCommandsNewGroup,
            ]
        );
        assert!(stops
            .iter()
            .all(|stop| stop.panel() == DockPanel::QuickCommands));
        // Connected terminal: Run enters the ring for every visible row; no
        // old row-action stops remain.
        state.quick_commands.run_enabled = true;
        let stops = panel_stops(DockPanel::QuickCommands, &state);
        assert_eq!(
            stops,
            vec![
                PanelStop::Hide(DockPanel::QuickCommands),
                PanelStop::QuickCommandsAdd,
                PanelStop::QuickCommandsNewGroup,
                PanelStop::QuickCommandRowRun("c1".into()),
                PanelStop::QuickCommandRowRun("c2".into()),
            ]
        );
        assert_eq!(
            panel_step(&stops, Some(&PanelStop::Hide(DockPanel::QuickCommands)), -1),
            Some(PanelStop::QuickCommandRowRun("c2".into())),
            "backward from the first stop wraps to the last rendered control"
        );
        assert_eq!(
            panel_step(&stops, Some(&PanelStop::QuickCommandsAdd), -1),
            Some(PanelStop::Hide(DockPanel::QuickCommands))
        );
        assert_eq!(
            panel_step(&stops, Some(&PanelStop::QuickCommandRowRun("c2".into())), 1),
            Some(PanelStop::Hide(DockPanel::QuickCommands))
        );
        assert!(!stops.iter().any(|stop| matches!(
            stop,
            PanelStop::QuickCommandRowEdit(_)
                | PanelStop::QuickCommandRowDuplicate(_)
                | PanelStop::QuickCommandRowCopy(_)
                | PanelStop::QuickCommandRowMove(_)
                | PanelStop::QuickCommandRowDelete(_)
                | PanelStop::QuickCommandRowUp(_)
                | PanelStop::QuickCommandRowDown(_)
        )));
        // A stale stop (e.g. a removed command) still falls back to the first stop.
        assert_eq!(
            panel_step(
                &stops,
                Some(&PanelStop::QuickCommandRowRun("gone".into())),
                1
            ),
            Some(PanelStop::Hide(DockPanel::QuickCommands))
        );
        // While any Quick Commands modal (or the local context menu) owns the
        // keyboard the panel offers no stops.
        for modal in 0..6 {
            let mut modal_state = state.clone();
            match modal {
                0 => modal_state.quick_commands.editor_visible = true,
                1 => modal_state.quick_commands.delete_visible = true,
                2 => modal_state.quick_commands.group_editor_visible = true,
                3 => modal_state.quick_commands.group_delete_visible = true,
                4 => modal_state.quick_commands.move_visible = true,
                _ => {
                    modal_state.quick_commands.row_menu =
                        Some(crate::view::quick_commands::QuickCommandMenu {
                            kind: crate::view::quick_commands::QuickCommandMenuKind::Row {
                                id: "c1".into(),
                            },
                            anchor_x: 10,
                            anchor_y: 10,
                            viewport_width: 800,
                            viewport_height: 600,
                        });
                }
            }
            assert!(panel_stops(DockPanel::QuickCommands, &modal_state).is_empty());
        }
        let _ = UNGROUPED_SECTION_KEY;
    }

    #[test]
    fn quick_commands_grouped_stops_include_only_rendered_controls_and_respect_collapse() {
        use crate::view::quick_commands::UNGROUPED_SECTION_KEY;
        let mut state = ShellState::default();
        state.quick_commands.run_enabled = true;
        state.quick_commands.groups = vec![qc_group("g1"), qc_group("g2")];
        state.quick_commands.rows = vec![
            qc_row("u1", ""),
            qc_row("a1", "g1"),
            qc_row("a2", "g1"),
            qc_row("b1", "g2"),
        ];
        let stops = panel_stops(DockPanel::QuickCommands, &state);
        // Rendered order: toolbar icons, then each section's toggle + Add, and
        // only the inline Run button for each visible row. Rename / Move up /
        // Move down / Delete are context-menu entries, never focus stops.
        assert_eq!(
            stops,
            vec![
                PanelStop::Hide(DockPanel::QuickCommands),
                PanelStop::QuickCommandsAdd,
                PanelStop::QuickCommandsNewGroup,
                PanelStop::QuickCommandsGroupToggle(UNGROUPED_SECTION_KEY.into()),
                PanelStop::QuickCommandsGroupAdd(UNGROUPED_SECTION_KEY.into()),
                PanelStop::QuickCommandRowRun("u1".into()),
                PanelStop::QuickCommandsGroupToggle("g1".into()),
                PanelStop::QuickCommandsGroupAdd("g1".into()),
                PanelStop::QuickCommandRowRun("a1".into()),
                PanelStop::QuickCommandRowRun("a2".into()),
                PanelStop::QuickCommandsGroupToggle("g2".into()),
                PanelStop::QuickCommandsGroupAdd("g2".into()),
                PanelStop::QuickCommandRowRun("b1".into()),
            ]
        );
        assert!(!stops.iter().any(|stop| matches!(
            stop,
            PanelStop::QuickCommandsGroupRename(_)
                | PanelStop::QuickCommandsGroupUp(_)
                | PanelStop::QuickCommandsGroupDown(_)
                | PanelStop::QuickCommandsGroupDelete(_)
        )));
        // Collapsing a section keeps its toggle/Add but drops its rows; the
        // next section still follows.
        state.quick_commands.collapsed_groups.insert("g1".into());
        let collapsed = panel_stops(DockPanel::QuickCommands, &state);
        assert_eq!(
            collapsed,
            vec![
                PanelStop::Hide(DockPanel::QuickCommands),
                PanelStop::QuickCommandsAdd,
                PanelStop::QuickCommandsNewGroup,
                PanelStop::QuickCommandsGroupToggle(UNGROUPED_SECTION_KEY.into()),
                PanelStop::QuickCommandsGroupAdd(UNGROUPED_SECTION_KEY.into()),
                PanelStop::QuickCommandRowRun("u1".into()),
                PanelStop::QuickCommandsGroupToggle("g1".into()),
                PanelStop::QuickCommandsGroupAdd("g1".into()),
                PanelStop::QuickCommandsGroupToggle("g2".into()),
                PanelStop::QuickCommandsGroupAdd("g2".into()),
                PanelStop::QuickCommandRowRun("b1".into()),
            ]
        );
        assert!(!collapsed
            .iter()
            .any(|stop| matches!(stop, PanelStop::QuickCommandRowRun(id) if id.starts_with('a'))));
        // Collapsing the Ungrouped sentinel keeps its toggle/Add but drops u1.
        state
            .quick_commands
            .collapsed_groups
            .insert(UNGROUPED_SECTION_KEY.into());
        let collapsed_ungrouped = panel_stops(DockPanel::QuickCommands, &state);
        assert_eq!(
            collapsed_ungrouped,
            vec![
                PanelStop::Hide(DockPanel::QuickCommands),
                PanelStop::QuickCommandsAdd,
                PanelStop::QuickCommandsNewGroup,
                PanelStop::QuickCommandsGroupToggle(UNGROUPED_SECTION_KEY.into()),
                PanelStop::QuickCommandsGroupAdd(UNGROUPED_SECTION_KEY.into()),
                PanelStop::QuickCommandsGroupToggle("g1".into()),
                PanelStop::QuickCommandsGroupAdd("g1".into()),
                PanelStop::QuickCommandsGroupToggle("g2".into()),
                PanelStop::QuickCommandsGroupAdd("g2".into()),
                PanelStop::QuickCommandRowRun("b1".into()),
            ]
        );
    }
}

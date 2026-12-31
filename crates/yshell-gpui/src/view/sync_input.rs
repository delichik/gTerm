//! N9 Sync Input (group model) — GPUI view model, pure text/action/gate
//! helpers, and the three chrome surfaces (status-bar chip, workspace banner,
//! tab-strip membership badge).
//!
//! The Host is authoritative for the whole feature:
//!
//! * `input_sync_active` / `input_sync_mode_text` (`""` / `group` / `paused`) /
//!   `input_sync_target_count` / `input_sync_source_name_text` (compat field,
//!   currently always empty) / `input_sync_notice_kind_text` +
//!   `input_sync_notice_param_text`;
//! * `terminal_sync_all_enabled` (focused terminal connected) /
//!   `terminal_sync_visible_enabled` (focused terminal is a group member) /
//!   `terminal_sync_stop_enabled` (group non-empty);
//! * `tabs[].sync_role_text` (`"sync"` = member badge) and
//!   `workspace_split.leaves[].sync_member` / `sync_eligible` (split pane
//!   model, mapped verbatim for completeness — the GPUI shell still renders a
//!   single pane);
//! * one-shot notices: `control-broadcast` / `member-removed` /
//!   `ai-input-opt-out`.
//!
//! Every interaction emits a real Host `UiCall` — nothing here mutates the
//! projection optimistically:
//!
//! * `start_input_sync_mode([mode_id])` with `toggle` / `enable` / `disable` /
//!   `pause` / `resume`;
//! * `stop_input_sync_command([])`;
//! * `toggle_tab_receives_key_input([tab_id])`.
//!
//! Sync Input is non-modal chrome: it owns no text field, adds no keyboard
//! shortcut and therefore never takes platform text input (IME / paste) away
//! from the terminal. Modal scrims paint above the banner/chip/status bar, so
//! their clicks are gated by the existing overlay stack; the banner sits above
//! the terminal workspace so wheel events over it are outside the terminal
//! scroll region.

use gpui::{
    div, prelude::*, px, rgba, Context, Div, MouseButton, Role, SharedString, Stateful, Toggled,
};
use yshell_gpui_wire::projection::ShellProjection;

use super::accessibility;
use super::i18n;
use super::icons;
use super::shell::ShellView;
use super::state::{HostArg, ShellAction};
use super::theme::Theme;

/// Height of the workspace Sync Input banner (below the tab strip, above the
/// terminal workspace). Kept small and fixed like the Slint `SyncInputBanner`.
pub const SYNC_BANNER_H: f32 = 40.0;

/// One split-workspace leaf's sync membership as projected
/// (`workspace_split.leaves[]`). The GPUI shell renders a single pane today;
/// the rows are still mapped verbatim so split UI can consume them and so the
/// Host's per-leaf `sync_member` / `sync_eligible` truth is never dropped.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SyncLeafRow {
    pub tab_id: String,
    pub sync_member: bool,
    pub sync_eligible: bool,
}

/// Host-projected Sync Input state (N9 group model). All fields are copied
/// 1:1 from `ShellProjection`; nothing is derived or cached locally.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SyncInputView {
    pub active: bool,
    /// `""` (no group) / `group` / `paused`.
    pub mode_text: String,
    /// Other group members relative to the focused session (`SYNC → n`).
    pub target_count: i32,
    /// Compatibility field; the group model has no source session (Host `""`).
    pub source_name_text: String,
    /// One-shot status-bar notice kind; `""` = none.
    pub notice_kind_text: String,
    /// Parameter for the notice kind (e.g. `Ctrl+C`, session title).
    pub notice_param_text: String,
    /// Terminal context menu `Sync Input for This Session` enablement
    /// (focused terminal connected).
    pub terminal_all_enabled: bool,
    /// Focused terminal is already a sync-group member (checked / `(On)`).
    pub terminal_visible_enabled: bool,
    /// Terminal context menu pause/resume/stop enablement (group non-empty).
    pub terminal_stop_enabled: bool,
    /// `workspace_split.leaves[]` membership rows (verbatim).
    pub leaves: Vec<SyncLeafRow>,
}

impl SyncInputView {
    /// Copy the Sync Input slice out of the decoded Host projection.
    pub fn from_projection(projection: &ShellProjection) -> Self {
        Self {
            active: projection.input_sync_active,
            mode_text: projection.input_sync_mode_text.clone(),
            target_count: projection.input_sync_target_count,
            source_name_text: projection.input_sync_source_name_text.clone(),
            notice_kind_text: projection.input_sync_notice_kind_text.clone(),
            notice_param_text: projection.input_sync_notice_param_text.clone(),
            terminal_all_enabled: projection.terminal_sync_all_enabled,
            terminal_visible_enabled: projection.terminal_sync_visible_enabled,
            terminal_stop_enabled: projection.terminal_sync_stop_enabled,
            leaves: projection
                .workspace_split
                .leaves
                .iter()
                .map(|leaf| SyncLeafRow {
                    tab_id: leaf.tab_id.clone(),
                    sync_member: leaf.sync_member,
                    sync_eligible: leaf.sync_eligible,
                })
                .collect(),
        }
    }

    /// Host `input_sync_mode_text == "paused"` (members kept, broadcast off).
    pub fn is_paused(&self) -> bool {
        self.active && self.mode_text == "paused"
    }

    /// Unpaused non-empty group (`input_sync_mode_text == "group"`).
    pub fn is_group(&self) -> bool {
        self.active && !self.is_paused()
    }

    /// Pause is a real Host action (`start_input_sync_mode(["pause"])`) while
    /// the group is unpaused; `terminal_sync_stop_enabled` is the Host's
    /// "group non-empty" gate.
    pub fn can_pause(&self) -> bool {
        self.is_group() && self.terminal_stop_enabled
    }

    /// Resume is a real Host action (`start_input_sync_mode(["resume"])`) only
    /// while the group is paused.
    pub fn can_resume(&self) -> bool {
        self.is_paused()
    }

    /// Group member count relative to the focused session, mirroring Slint
    /// `input-sync-member-count`: `targets + 1` when the focused terminal is a
    /// member, else `targets` (e.g. focus on a New Tab while a group exists).
    pub fn member_count(&self) -> i32 {
        let targets = self.target_count.max(0);
        if self.terminal_visible_enabled {
            targets.saturating_add(1)
        } else {
            targets
        }
    }

    /// Per-leaf membership row for `tab_id` (verbatim projection).
    pub fn leaf(&self, tab_id: &str) -> Option<&SyncLeafRow> {
        self.leaves.iter().find(|leaf| leaf.tab_id == tab_id)
    }
}

fn fill(template: &'static str, args: &[&str]) -> String {
    let mut text = i18n::t(template).to_owned();
    for (index, value) in args.iter().enumerate() {
        text = text.replace(&format!("{{{index}}}"), value);
    }
    text
}

/// Status-bar chip copy: `SYNC → n target(s)`, a paused variant, and the
/// optional compatibility source name when the Host supplies one. Empty when
/// there is no active group (the chip may still render a one-shot notice).
pub fn status_chip_text(view: &SyncInputView) -> String {
    if !view.active {
        return String::new();
    }
    let targets = view.target_count.max(0);
    let count = targets.to_string();
    let template = match (view.is_paused(), targets == 1) {
        (true, true) => "SYNC paused → {0} target",
        (true, false) => "SYNC paused → {0} targets",
        (false, true) => "SYNC → {0} target",
        (false, false) => "SYNC → {0} targets",
    };
    let mut text = fill(template, &[count.as_str()]);
    if !view.source_name_text.is_empty() {
        text.push_str(&fill(" · source {0}", &[view.source_name_text.as_str()]));
    }
    text
}

/// One-shot notice copy rendered inside the status-bar chip. Unknown kinds
/// render nothing (no invented or stale notices); the chip then falls back to
/// the active group text or disappears when the group is also empty.
pub fn notice_text(view: &SyncInputView) -> String {
    let kind = view.notice_kind_text.as_str();
    let param = view.notice_param_text.as_str();
    if kind.is_empty() {
        return String::new();
    }
    match kind {
        "control-broadcast" => {
            let targets = view.target_count.max(0);
            let count = targets.to_string();
            let template = if targets == 1 {
                "{0} sent to {1} target."
            } else {
                "{0} sent to {1} targets."
            };
            fill(template, &[param, count.as_str()])
        }
        "member-removed" => fill("`{0}` left input sync (disconnected).", &[param]),
        "ai-input-opt-out" => fill("AI input turned off input sync for `{0}`.", &[param]),
        _ => String::new(),
    }
}

/// Whether the status-bar chip shows: an active group OR a rendered notice
/// (mirrors Slint `sync-active || sync-notice-text != ""`).
pub fn chip_visible(view: &SyncInputView) -> bool {
    view.active || !notice_text(view).is_empty()
}

/// Whether the workspace banner shows: the group is active AND the focused
/// terminal is a member (Slint `input_sync_active && terminal_sync_visible_enabled`).
pub fn banner_visible(view: &SyncInputView) -> bool {
    view.active && view.terminal_visible_enabled
}

/// Banner title: group size + broadcast target count (or the paused/idle
/// copy), plus the compatibility source name when the Host supplies one.
pub fn banner_title(view: &SyncInputView) -> String {
    let targets = view.target_count.max(0);
    let members = view.member_count();
    let member_count = members.to_string();
    let target_count = targets.to_string();
    let mut text = if view.active && members > 0 {
        if view.is_paused() {
            fill(
                "Paused · {0} sessions · {1} targets",
                &[member_count.as_str(), target_count.as_str()],
            )
        } else {
            fill(
                "{0} sessions · broadcasting to {1} targets",
                &[member_count.as_str(), target_count.as_str()],
            )
        }
    } else if view.terminal_visible_enabled {
        i18n::t("This session is alone in the sync group.").to_owned()
    } else {
        i18n::t("Turn on to join the sync group for this session.").to_owned()
    };
    if view.active && !view.source_name_text.is_empty() {
        text.push_str(&fill(" · source {0}", &[view.source_name_text.as_str()]));
    }
    text
}

/// Control-key broadcast warning chip shown on the banner. Only the Host's
/// `control-broadcast` notice raises it.
pub fn banner_warn_text(view: &SyncInputView) -> &'static str {
    if view.notice_kind_text == "control-broadcast" {
        i18n::t("Ctrl / Alt warn")
    } else {
        ""
    }
}

/// Tooltip / accessible label of the tab-strip membership badge.
pub fn tab_badge_tooltip() -> &'static str {
    i18n::t("Input sync is on for this tab")
}

/// Short label for the tab-strip membership badge (icon + localized `SYNC`).
pub fn tab_badge_label() -> &'static str {
    i18n::t("SYNC")
}

/// Hint key for the tab context menu `Sync Input for This Tab` row: the
/// Host's `tab_menu_receive_key_input_reason_text` id decides the disabled
/// reason. Returns the English catalog key; the popup renders it through
/// `i18n::t` (same convention as every other `MenuItem.hint`).
pub fn tab_sync_hint(enabled: bool, reason_text: &str) -> &'static str {
    if enabled {
        return "Any member's input is copied to the other sessions in the sync group.";
    }
    match reason_text {
        "not-connected" => "Connect this tab before it can join input sync.",
        "local-terminal" => "Local terminals do not take part in input sync.",
        "no-session" => "This tab has no terminal session.",
        _ => "This tab cannot join input sync.",
    }
}

/// Hint key for the terminal/session `Sync Input for This Session` row
/// (localized at popup render time via `i18n::t`).
pub fn focused_member_hint(enabled: bool) -> &'static str {
    if enabled {
        "Any member's input is copied to the other sessions in the sync group."
    } else {
        "Connect an SSH terminal session first."
    }
}

// ---------------------------------------------------------------------------
// Host actions (real `runtime_dispatch` methods; no optimistic state)
// ---------------------------------------------------------------------------

/// Toggle the focused terminal's group membership. Host `start_input_sync_mode`
/// reads `active_tab_id` and adds/removes the focused session.
pub fn toggle_focused_member_action() -> ShellAction {
    start_mode_action("toggle")
}

/// `start_input_sync_mode([mode_id])` with one of the Host's real mode ids
/// (`toggle` / `enable` / `disable` / `pause` / `resume`).
pub fn start_mode_action(mode_id: &'static str) -> ShellAction {
    ShellAction::HostUiCall {
        method: "start_input_sync_mode",
        args: vec![HostArg::Str(mode_id.to_owned())],
    }
}

/// `stop_input_sync_command([])` — stop the group (or dismiss a residual
/// notice when no group is active; Host decides).
pub fn stop_action() -> ShellAction {
    ShellAction::HostUiCall {
        method: "stop_input_sync_command",
        args: Vec::new(),
    }
}

/// `toggle_tab_receives_key_input([tab_id])` — add/remove one tab's session
/// from the sync group (tab context menu `Sync Input for This Tab`).
pub fn toggle_tab_action(tab_id: &str) -> ShellAction {
    ShellAction::HostUiCall {
        method: "toggle_tab_receives_key_input",
        args: vec![HostArg::Str(tab_id.to_owned())],
    }
}

// ---------------------------------------------------------------------------
// Render helpers (GPUI chrome)
// ---------------------------------------------------------------------------

/// Compact status-bar Sync Input chip: `SYNC → n targets` (or paused copy),
/// optional one-shot notice, and a trailing close glyph. Clicking the chip is
/// the Host `stop_input_sync_command` action (stop the group, or dismiss a
/// residual notice when inactive). Returns `None` when nothing should show.
pub fn status_bar_chip(
    theme: &Theme,
    view: &SyncInputView,
    focused: bool,
    cx: &mut Context<ShellView>,
) -> Option<Stateful<Div>> {
    if !chip_visible(view) {
        return None;
    }
    let active = view.active;
    let paused = view.is_paused();
    let label = status_chip_text(view);
    let notice = notice_text(view);
    let fg = if paused {
        theme.text_secondary
    } else {
        theme.caution
    };
    let aria = if active {
        i18n::t("Stop input sync")
    } else {
        i18n::t("Dismiss input sync notice")
    };
    let mut chip = div()
        .id("status-sync-chip")
        .role(Role::Button)
        .aria_label(aria)
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .px_2()
        .py(px(1.0))
        .rounded_sm()
        .border_1()
        // E4: the chip is a stop of the chrome roving-focus ring; the focused
        // stop draws the same 1px focus ring as titles/tabs/stripes.
        .border_color(if focused {
            theme.focus_ring
        } else if active {
            fg
        } else {
            rgba(0x00000000)
        })
        .bg(if paused {
            theme.selection_bg
        } else {
            theme.accent_soft
        })
        .text_size(px(11.5))
        .cursor_pointer()
        .hover(|style| style.bg(theme.control_hover_bg))
        .on_click(cx.listener(|this, _ev, window, cx| {
            cx.stop_propagation();
            this.dispatch(stop_action(), window, cx);
        }));
    if active {
        chip = chip.child(icons::icon("sync", 12.0, fg)).child(
            div()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(fg)
                .child(SharedString::from(label)),
        );
    }
    if !notice.is_empty() {
        chip = chip.child(div().text_color(fg).child(SharedString::from(notice)));
    }
    if active {
        chip = chip.child(icons::icon("close", 12.0, fg));
    }
    // E4: delayed hover tooltip mirrors the accessible label (stop / dismiss).
    Some(accessibility::with_tooltip(
        chip,
        SharedString::from(aria.to_owned()),
        theme,
    ))
}

/// Workspace Sync Input banner: shown below the tab strip and above the
/// terminal only while the group is active and the focused terminal is a
/// member. It mirrors Slint `SyncInputBanner`: sync icon + `Input Sync` +
/// optional `Ctrl / Alt warn` chip + group/target title + pause/resume button
/// (Host `start_input_sync_mode`) + `End all sync` (Host
/// `stop_input_sync_command`) + `On`/`Off` member toggle (Host
/// `start_input_sync_mode(["toggle"])`).
pub fn banner(
    theme: &Theme,
    view: &SyncInputView,
    cx: &mut Context<ShellView>,
) -> Option<Stateful<Div>> {
    if !banner_visible(view) {
        return None;
    }
    let paused = view.is_paused();
    let title = banner_title(view);
    let warn = banner_warn_text(view);
    let fg = if paused {
        theme.text_secondary
    } else {
        theme.caution
    };
    let mut banner = div()
        .id("sync-input-banner")
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .h(px(SYNC_BANNER_H))
        .flex_none()
        .w_full()
        .min_w_0()
        .px_3()
        .bg(theme.accent_soft)
        .border_b_1()
        .border_color(theme.caution)
        .text_size(px(12.0))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|_this, _ev, _window, cx| {
                // The banner owns its clicks: never let them fall through to
                // the terminal selection/context-menu paths.
                cx.stop_propagation();
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|_this, _ev, _window, cx| {
                cx.stop_propagation();
            }),
        )
        .child(icons::icon("sync", 14.0, fg))
        .child(
            div()
                .flex_none()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(if paused {
                    theme.text_secondary
                } else {
                    theme.text_primary
                })
                .child(i18n::t("Input Sync")),
        );
    if !warn.is_empty() {
        banner = banner.child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .px_1()
                .py(px(1.0))
                .rounded_sm()
                .border_1()
                .border_color(theme.caution)
                .bg(theme.control_bg)
                .text_size(px(11.0))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(theme.caution)
                .child(SharedString::from(warn)),
        );
    }
    banner = banner.child(
        div()
            .min_w_0()
            .flex_1()
            .truncate()
            .text_color(fg)
            .child(SharedString::from(title)),
    );

    // Pause / Resume mirror real Host `start_input_sync_mode` pause/resume.
    let (pause_label, pause_gate, pause_mode) = if paused {
        ("Resume Sync Input", view.can_resume(), "resume")
    } else {
        ("Pause Sync Input", view.can_pause(), "pause")
    };
    let mut pause_button = div()
        .id("sync-banner-pause")
        .role(Role::Button)
        .aria_label(i18n::t(pause_label))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .h(px(24.0))
        .px_2()
        .rounded_sm()
        .bg(theme.control_bg)
        .text_size(px(11.5))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(theme.text_primary)
        .child(i18n::t(pause_label));
    if pause_gate {
        pause_button = pause_button
            .cursor_pointer()
            .hover(|style| style.bg(theme.control_hover_bg))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
            )
            .on_click(cx.listener(move |this, _ev, window, cx| {
                cx.stop_propagation();
                this.dispatch(start_mode_action(pause_mode), window, cx);
            }));
    } else {
        pause_button = pause_button.opacity(0.5);
        if !pause_gate {
            pause_button = pause_button.aria_disabled(true).aria_description(i18n::t(
                "No pause/resume control is available in this state.",
            ));
        }
    }
    banner = banner.child(accessibility::with_tooltip(
        pause_button,
        SharedString::from(i18n::t(pause_label)),
        theme,
    ));

    // `End all sync` -> Host stop_input_sync_command.
    let stop_button = div()
        .id("sync-banner-stop")
        .role(Role::Button)
        .aria_label(i18n::t("Stop input sync"))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .h(px(24.0))
        .px_2()
        .rounded_sm()
        .bg(theme.control_bg)
        .text_size(px(11.5))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(theme.text_primary)
        .cursor_pointer()
        .hover(|style| style.bg(theme.control_hover_bg))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
        )
        .on_click(cx.listener(|this, _ev, window, cx| {
            cx.stop_propagation();
            this.dispatch(stop_action(), window, cx);
        }))
        .child(i18n::t("End all sync"));
    banner = banner.child(accessibility::with_tooltip(
        stop_button,
        SharedString::from(i18n::t("Stop input sync")),
        theme,
    ));

    // On/Off member switch -> Host start_input_sync_mode(["toggle"]).
    let member_on = view.terminal_visible_enabled;
    let toggle_gate = view.terminal_all_enabled && member_on;
    let toggle_text = if member_on {
        i18n::t("On")
    } else {
        i18n::t("Off")
    };
    let mut toggle = div()
        .id("sync-banner-toggle")
        .role(Role::Switch)
        .aria_label(i18n::t("Input Sync"))
        .aria_toggled(if member_on {
            Toggled::True
        } else {
            Toggled::False
        })
        .flex_none()
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .h(px(24.0))
        .px_2()
        .rounded_sm()
        .bg(if member_on {
            theme.accent_soft
        } else {
            theme.control_bg
        })
        .text_size(px(11.5))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(if member_on {
            theme.accent
        } else {
            theme.text_secondary
        })
        .child(SharedString::from(toggle_text));
    if toggle_gate {
        toggle = toggle
            .cursor_pointer()
            .hover(|style| style.bg(theme.control_hover_bg))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
            )
            .on_click(cx.listener(|this, _ev, window, cx| {
                cx.stop_propagation();
                this.dispatch(toggle_focused_member_action(), window, cx);
            }));
    } else {
        toggle = toggle.opacity(0.5);
        toggle = toggle
            .aria_disabled(true)
            .aria_description(i18n::t("Input sync is not available in this state."));
    }
    banner = banner.child(accessibility::with_tooltip(
        toggle,
        SharedString::from(i18n::t("Input Sync")),
        theme,
    ));
    Some(banner)
}

/// Height of the compact per-leaf Sync Input role strip drawn inside a split
/// leaf (below its tab strip, above its terminal content).
pub const LEAF_SYNC_BANNER_H: f32 = 26.0;

/// Height of the Sync Input strip reserved at the top of one split leaf's
/// content (Stage F per-leaf banner).
///
/// * focused leaf that owns the full banner (group active and the focused
///   terminal is a member) → [`SYNC_BANNER_H`] (the existing banner with
///   Pause / End all / On-Off controls);
/// * any other terminal leaf that is a member or eligible to join while a
///   group is active → [`LEAF_SYNC_BANNER_H`] (compact role/status strip);
/// * otherwise `0.0` (nothing drawn).
///
/// The split paint probe and the splitter/scrollbar geometry use the same
/// helper so the terminal viewport and the drawn strip agree exactly.
#[must_use]
pub fn leaf_banner_height(
    view: &SyncInputView,
    member: bool,
    eligible: bool,
    focused: bool,
) -> f32 {
    if focused && banner_visible(view) {
        SYNC_BANNER_H
    } else if view.active && (member || eligible) {
        LEAF_SYNC_BANNER_H
    } else {
        0.0
    }
}

/// Localized status text for a split leaf's compact Sync Input strip: member
/// leaves show `Paused` / `In the sync group`, eligible non-members show
/// `Not in the sync group`. Pure so it is unit-tested in both languages.
#[must_use]
pub fn leaf_banner_status(view: &SyncInputView, member: bool) -> &'static str {
    if member {
        if view.is_paused() {
            i18n::t("Paused")
        } else {
            i18n::t("In the sync group")
        }
    } else {
        i18n::t("Not in the sync group")
    }
}

/// Compact per-leaf Sync Input role/status strip for a split leaf: sync icon +
/// `Input Sync` + this leaf's real role from the Host projection:
///
/// * member (leaf is in the sync group): `Paused` or `In the sync group`, plus
///   the Host `Ctrl / Alt warn` chip when the one-shot notice is active;
/// * eligible non-member while a group is active: `Not in the sync group`.
///
/// Nothing is invented: membership comes from `workspace_split.leaves[].sync_member`
/// / `sync_eligible` (focused leaf: the focused-terminal sync flags) and the
/// paused state from `input_sync_mode_text`. No buttons here — the focused
/// leaf's full banner keeps the Pause / End all / On-Off controls.
pub fn leaf_banner(
    theme: &Theme,
    view: &SyncInputView,
    member: bool,
    eligible: bool,
    pane_id: i32,
    cx: &mut Context<ShellView>,
) -> Option<Stateful<Div>> {
    if !(member || eligible) || !view.active {
        return None;
    }
    let paused = view.is_paused();
    let fg = if paused {
        theme.text_secondary
    } else {
        theme.caution
    };
    let status = leaf_banner_status(view, member);
    let mut strip = div()
        .id(SharedString::from(format!("sync-leaf-banner-{pane_id}")))
        .role(Role::Status)
        .aria_label(SharedString::from(format!(
            "{} · {}",
            i18n::t("Input Sync"),
            status
        )))
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .h(px(LEAF_SYNC_BANNER_H))
        .flex_none()
        .w_full()
        .min_w_0()
        .px_3()
        .bg(if member {
            theme.accent_soft
        } else {
            theme.control_bg
        })
        .border_b_1()
        .border_color(if member { theme.caution } else { theme.border })
        .text_size(px(11.5))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|_this, _ev, _window, cx| {
                // The strip owns its clicks: never let them fall through to
                // the terminal selection / context-menu paths.
                cx.stop_propagation();
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|_this, _ev, _window, cx| {
                cx.stop_propagation();
            }),
        )
        .child(icons::icon("sync", 12.0, fg))
        .child(
            div()
                .flex_none()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(if paused {
                    theme.text_secondary
                } else {
                    theme.text_primary
                })
                .child(i18n::t("Input Sync")),
        )
        .child(
            div()
                .min_w_0()
                .flex_1()
                .truncate()
                .text_color(fg)
                .child(SharedString::from(status)),
        );
    let warn = banner_warn_text(view);
    if !warn.is_empty() {
        strip = strip.child(
            div()
                .flex_none()
                .px_1()
                .rounded_sm()
                .border_1()
                .border_color(theme.caution)
                .text_size(px(10.5))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(theme.caution)
                .child(SharedString::from(warn)),
        );
    }
    Some(strip)
}

/// Tab-strip membership badge: an 18 px accent-soft circle with the `sync`
/// glyph, mirroring Slint's workspace tab badge. Rendered only when the Host
/// projects a non-empty `tabs[].sync_role_text`; the tooltip/aria label
/// explains membership.
pub fn tab_badge(theme: &Theme, id: SharedString) -> Stateful<Div> {
    div()
        .id(id)
        .aria_label(tab_badge_tooltip())
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .size(px(18.0))
        .rounded_full()
        .border_1()
        .border_color(theme.accent)
        .bg(theme.accent_soft)
        .child(icons::icon("sync", 12.0, theme.accent))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn view_from(value: serde_json::Value) -> SyncInputView {
        let projection = ShellProjection::from_value(value).expect("projection decodes");
        SyncInputView::from_projection(&projection)
    }

    #[test]
    fn view_maps_every_host_projection_field_verbatim() {
        let view = view_from(json!({
            "input_sync_active": true,
            "input_sync_mode_text": "group",
            "input_sync_target_count": 2,
            "input_sync_source_name_text": "edge-01",
            "input_sync_notice_kind_text": "control-broadcast",
            "input_sync_notice_param_text": "Ctrl+C",
            "terminal_sync_all_enabled": true,
            "terminal_sync_visible_enabled": true,
            "terminal_sync_stop_enabled": true,
            "workspace_split": {
                "leaves": [
                    {"tab_id": "t1", "sync_member": true, "sync_eligible": true},
                    {"tab_id": "t2", "sync_member": false, "sync_eligible": false}
                ]
            }
        }));
        assert!(view.active);
        assert_eq!(view.mode_text, "group");
        assert_eq!(view.target_count, 2);
        assert_eq!(view.source_name_text, "edge-01");
        assert_eq!(view.notice_kind_text, "control-broadcast");
        assert_eq!(view.notice_param_text, "Ctrl+C");
        assert!(view.terminal_all_enabled);
        assert!(view.terminal_visible_enabled);
        assert!(view.terminal_stop_enabled);
        assert!(view.is_group() && !view.is_paused());
        assert!(view.can_pause());
        assert!(!view.can_resume());
        assert_eq!(view.member_count(), 3);
        assert_eq!(
            view.leaves,
            vec![
                SyncLeafRow {
                    tab_id: "t1".to_owned(),
                    sync_member: true,
                    sync_eligible: true,
                },
                SyncLeafRow {
                    tab_id: "t2".to_owned(),
                    sync_member: false,
                    sync_eligible: false,
                },
            ]
        );
        assert_eq!(view.leaf("t1").map(|leaf| leaf.sync_member), Some(true));
        assert_eq!(view.leaf("t2").map(|leaf| leaf.sync_eligible), Some(false));
        assert!(view.leaf("missing").is_none());

        // Absent fields default to the empty/idle view; nothing fabricated.
        assert_eq!(view_from(json!({})), SyncInputView::default());
    }

    #[test]
    fn status_chip_text_covers_group_paused_targets_and_source() {
        let mut view = SyncInputView::default();
        assert_eq!(status_chip_text(&view), "");
        assert!(!chip_visible(&view));

        view.active = true;
        view.mode_text = "group".to_owned();
        view.target_count = 0;
        assert_eq!(status_chip_text(&view), "同步 → 0 个目标");
        view.target_count = 1;
        assert_eq!(status_chip_text(&view), "同步 → 1 个目标");
        view.target_count = 3;
        assert_eq!(status_chip_text(&view), "同步 → 3 个目标");
        assert!(chip_visible(&view));

        view.mode_text = "paused".to_owned();
        assert!(view.is_paused() && !view.is_group());
        assert_eq!(status_chip_text(&view), "同步已暂停 → 3 个目标");
        assert_eq!(
            status_chip_text(&SyncInputView {
                target_count: 1,
                ..view.clone()
            }),
            "同步已暂停 → 1 个目标"
        );

        // Compatibility source name is rendered only when the Host supplies it.
        view.source_name_text = "edge-01".to_owned();
        assert_eq!(
            status_chip_text(&view),
            "同步已暂停 → 3 个目标 · 来源 edge-01"
        );
        view.active = false;
        assert_eq!(status_chip_text(&view), "");
    }

    #[test]
    fn notice_text_covers_every_host_kind_and_hides_unknown_kinds() {
        let base = SyncInputView {
            active: true,
            mode_text: "group".to_owned(),
            target_count: 2,
            ..SyncInputView::default()
        };
        assert_eq!(notice_text(&base), "");

        let mut control = base.clone();
        control.notice_kind_text = "control-broadcast".to_owned();
        control.notice_param_text = "Ctrl+C".to_owned();
        assert_eq!(notice_text(&control), "已向 2 个目标发送 Ctrl+C。");
        let mut one = control.clone();
        one.target_count = 1;
        assert_eq!(notice_text(&one), "已向 1 个目标发送 Ctrl+C。");

        let mut removed = base.clone();
        removed.notice_kind_text = "member-removed".to_owned();
        removed.notice_param_text = "Session 2".to_owned();
        assert_eq!(
            notice_text(&removed),
            "`Session 2` 已退出输入同步（连接断开）。"
        );

        let mut opt_out = base.clone();
        opt_out.notice_kind_text = "ai-input-opt-out".to_owned();
        opt_out.notice_param_text = "Session 1".to_owned();
        assert_eq!(
            notice_text(&opt_out),
            "AI 输入已关闭 `Session 1` 的输入同步。"
        );

        // Unknown kinds never show invented copy ...
        let mut unknown = base.clone();
        unknown.notice_kind_text = "future-kind".to_owned();
        unknown.notice_param_text = "x".to_owned();
        assert_eq!(notice_text(&unknown), "");
        assert!(chip_visible(&unknown), "the active group still shows");

        // ... but a notice-only chip is visible when a known kind remains
        // after the group emptied (e.g. member-removed on the last member).
        let mut notice_only = SyncInputView::default();
        notice_only.notice_kind_text = "member-removed".to_owned();
        notice_only.notice_param_text = "Session 2".to_owned();
        assert!(!notice_only.active);
        assert!(chip_visible(&notice_only));
        assert_eq!(status_chip_text(&notice_only), "");
        assert_eq!(
            notice_text(&notice_only),
            "`Session 2` 已退出输入同步（连接断开）。"
        );

        let mut unknown_only = notice_only.clone();
        unknown_only.notice_kind_text = "future-kind".to_owned();
        assert!(!chip_visible(&unknown_only));
    }

    #[test]
    fn banner_title_and_visibility_follow_membership_pause_and_source() {
        let mut view = SyncInputView::default();
        assert!(!banner_visible(&view));
        assert_eq!(banner_title(&view), "打开开关以将本会话加入同步组。");
        view.terminal_visible_enabled = true;
        assert!(!banner_visible(&view), "no group -> no banner");
        assert_eq!(banner_title(&view), "同步组里目前只有本会话。");

        view.active = true;
        view.mode_text = "group".to_owned();
        view.target_count = 1;
        view.terminal_all_enabled = true;
        view.terminal_stop_enabled = true;
        assert!(banner_visible(&view));
        assert_eq!(banner_title(&view), "2 个会话 · 正在广播到 1 个目标");
        assert_eq!(banner_warn_text(&view), "");

        // Focus outside the group: banner hidden, member count = targets only.
        view.terminal_visible_enabled = false;
        assert!(!banner_visible(&view));
        assert_eq!(view.member_count(), 1);
        assert_eq!(banner_title(&view), "1 个会话 · 正在广播到 1 个目标");

        view.terminal_visible_enabled = true;
        view.mode_text = "paused".to_owned();
        assert!(banner_visible(&view));
        assert_eq!(banner_title(&view), "已暂停 · 2 个会话 · 1 个目标");
        assert!(view.can_resume() && !view.can_pause());

        view.notice_kind_text = "control-broadcast".to_owned();
        assert_eq!(banner_warn_text(&view), "Ctrl / Alt 提示");
        view.notice_kind_text = "member-removed".to_owned();
        assert_eq!(banner_warn_text(&view), "");

        view.source_name_text = "edge-01".to_owned();
        assert_eq!(
            banner_title(&view),
            "已暂停 · 2 个会话 · 1 个目标 · 来源 edge-01"
        );

        // Empty mode/no group: idle copy, never a fabricated group size.
        view.active = false;
        view.mode_text.clear();
        view.target_count = 0;
        assert!(!banner_visible(&view));
        assert_eq!(banner_title(&view), "同步组里目前只有本会话。");
    }

    #[test]
    fn pause_and_resume_gates_follow_host_mode_and_flags() {
        let mut view = SyncInputView::default();
        assert!(!view.can_pause() && !view.can_resume());
        view.active = true;
        view.mode_text = "group".to_owned();
        assert!(!view.can_pause(), "group non-empty flag gates pause");
        view.terminal_stop_enabled = true;
        assert!(view.can_pause() && !view.can_resume());
        view.mode_text = "paused".to_owned();
        assert!(!view.can_pause() && view.can_resume());
        // Paused and stopped cannot coexist in the real Host; if the group is
        // inactive the pause/resume gates stay closed.
        view.active = false;
        assert!(!view.can_pause() && !view.can_resume());
    }

    #[test]
    fn actions_target_real_host_methods_with_exact_argument_shapes() {
        let call = |action: &ShellAction| match action {
            ShellAction::HostUiCall { method, args } => (*method, args.clone()),
            other => panic!("expected HostUiCall, got {other:?}"),
        };
        assert_eq!(
            call(&toggle_focused_member_action()),
            (
                "start_input_sync_mode",
                vec![HostArg::Str("toggle".to_owned())]
            )
        );
        for mode in ["toggle", "enable", "disable", "pause", "resume"] {
            assert_eq!(
                call(&start_mode_action(mode)),
                ("start_input_sync_mode", vec![HostArg::Str(mode.to_owned())])
            );
        }
        assert_eq!(call(&stop_action()), ("stop_input_sync_command", vec![]));
        assert_eq!(
            call(&toggle_tab_action("tab-7")),
            (
                "toggle_tab_receives_key_input",
                vec![HostArg::Str("tab-7".to_owned())]
            )
        );
        // HostUiCall actions have no string-only `suggested_host_call`; the
        // binary forwards them through the generic HostUiCall branch.
        assert!(toggle_focused_member_action()
            .suggested_host_call()
            .is_none());
        assert!(stop_action().suggested_host_call().is_none());
        assert!(toggle_tab_action("tab-7").suggested_host_call().is_none());
    }

    #[test]
    fn tab_sync_hints_localize_every_host_reason_id() {
        assert_eq!(
            i18n::t(tab_sync_hint(true, "")),
            "任一成员的输入都会复制到同步组中的其它会话。"
        );
        assert_eq!(
            i18n::t(tab_sync_hint(false, "not-connected")),
            "请先连接此标签，才能加入输入同步。"
        );
        assert_eq!(
            i18n::t(tab_sync_hint(false, "local-terminal")),
            "本地终端不参与输入同步。"
        );
        assert_eq!(
            i18n::t(tab_sync_hint(false, "no-session")),
            "该标签没有终端会话。"
        );
        assert_eq!(
            i18n::t(tab_sync_hint(false, "something-new")),
            "此标签无法加入输入同步。"
        );
        assert_eq!(
            i18n::t(focused_member_hint(true)),
            "任一成员的输入都会复制到同步组中的其它会话。"
        );
        assert_eq!(
            i18n::t(focused_member_hint(false)),
            "请先连接一个 SSH 终端会话。"
        );
    }

    #[test]
    fn tab_badge_and_chip_copy_are_localized() {
        assert_eq!(tab_badge_tooltip(), "此标签已开启输入同步");
        assert_eq!(tab_badge_label(), "同步");
    }

    #[test]
    fn per_leaf_banner_roles_heights_and_copy_follow_real_membership() {
        use crate::view::i18n::set_active_language;
        use crate::view::language::Language;
        set_active_language(Language::ZhCn);
        let mut group = SyncInputView {
            active: true,
            mode_text: "group".to_owned(),
            target_count: 1,
            terminal_all_enabled: true,
            terminal_visible_enabled: true,
            terminal_stop_enabled: true,
            ..SyncInputView::default()
        };
        // Focused member leaf: full banner (with controls) is reserved.
        assert_eq!(leaf_banner_height(&group, true, true, true), SYNC_BANNER_H);
        // Other member leaves: compact role strip.
        assert_eq!(
            leaf_banner_height(&group, true, true, false),
            LEAF_SYNC_BANNER_H
        );
        // Eligible non-member leaf while a group is active: compact strip
        // ("Not in the sync group"); ineligible non-member: nothing.
        assert_eq!(
            leaf_banner_height(&group, false, true, false),
            LEAF_SYNC_BANNER_H
        );
        assert_eq!(leaf_banner_height(&group, false, false, false), 0.0);
        // Focused leaf that is not a member shows the compact strip, not the
        // full banner (the full banner needs the focused terminal in the group).
        group.terminal_visible_enabled = false;
        assert_eq!(
            leaf_banner_height(&group, false, true, true),
            LEAF_SYNC_BANNER_H
        );
        assert_eq!(
            leaf_banner_status(&group, false),
            "未加入同步组",
            "zh non-member role"
        );
        // No active group: nothing is drawn or reserved anywhere.
        let mut inactive = group.clone();
        inactive.active = false;
        inactive.mode_text = String::new();
        assert_eq!(leaf_banner_height(&inactive, true, true, true), 0.0);
        assert_eq!(leaf_banner_height(&inactive, true, true, false), 0.0);

        // Member role: "In the sync group", or "Paused" when the Host reports
        // the paused mode (members kept, broadcast off).
        let mut member = SyncInputView {
            active: true,
            mode_text: "group".to_owned(),
            terminal_visible_enabled: true,
            ..SyncInputView::default()
        };
        assert_eq!(leaf_banner_status(&member, true), "已在同步组");
        member.mode_text = "paused".to_owned();
        assert_eq!(leaf_banner_status(&member, true), "已暂停");
        assert_eq!(leaf_banner_status(&member, false), "未加入同步组");

        // en-US: msgids verbatim.
        set_active_language(Language::EnUs);
        assert_eq!(leaf_banner_status(&member, true), "Paused");
        assert_eq!(leaf_banner_status(&group, false), "Not in the sync group");
        let mut running = member.clone();
        running.mode_text = "group".to_owned();
        assert_eq!(leaf_banner_status(&running, true), "In the sync group");
        set_active_language(Language::ZhCn);
    }
}

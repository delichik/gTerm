//! MCP consent dialog + AI-control indicators for the GPUI shell.
//!
//! The Host owns the MCP control lock ([`crate::view::ShellState::mcp_controlling`]
//! and [`crate::view::ShellState::mcp_consent_visible`] are pure projections;
//! nothing here optimistically closes the dialog). This module contributes:
//!
//! * the modal consent overlay (`mcp_consent_visible`): safe default focus on
//!   **Reject**, Esc rejects, Enter/Space only activate the focused control
//!   (so Enter never grants by default), Tab/Shift+Tab walk Checkbox / Reject /
//!   Allow and the mouse works too. Granting sends the real Host
//!   `resolve_mcp_consent([accept, dont_ask_again])` call; the dialog stays
//!   until the Host projection drops `mcp_consent_visible`.
//! * the status-bar "AI controlling — Exit" chip (`mcp_controlling`): a real
//!   button (also a chrome-ring stop so F6 + Enter exits without a mouse) that
//!   sends the Host `exit_mcp_control` call.
//! * the terminal-workspace control border + corner badge: a purely visual,
//!   pointer-transparent overlay (single pane and split workspace). It pulses
//!   between low and high opacity; `[ui] reduce_motion` mounts the static
//!   opacity and attaches no animation.

use std::time::{Duration, Instant};

use gpui::{
    div, linear_color_stop, linear_gradient, prelude::*, px, Animation, AnimationExt, AnyElement,
    Context, Div, ElementId, FontWeight, IntoElement, MouseButton, Role, SharedString, Stateful,
    Toggled,
};

use super::accessibility;
use super::i18n;
use super::icons;
use super::shell::ShellView;
use super::state::{HostArg, ShellAction};
use super::theme::Theme;

/// While a consent decision is in flight, repeated clicks/keys are ignored for
/// this long. The Host projection normally hides the dialog far sooner; the
/// timeout only exists so a failed Host UI call can never strand the dialog
/// with a permanently disabled button.
pub const CONSENT_RETRY_WINDOW: Duration = Duration::from_secs(2);

/// Visual/keyboard focus of the consent dialog. The default is the safe
/// choice: **Reject**.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum McpConsentFocus {
    #[default]
    Reject,
    Allow,
    Checkbox,
}

impl McpConsentFocus {
    /// Next control in Tab order: Reject → Allow → Checkbox → Reject.
    #[must_use]
    pub fn next(self) -> Self {
        match self {
            McpConsentFocus::Reject => McpConsentFocus::Allow,
            McpConsentFocus::Allow => McpConsentFocus::Checkbox,
            McpConsentFocus::Checkbox => McpConsentFocus::Reject,
        }
    }

    /// Previous control in Tab order (Shift+Tab).
    #[must_use]
    pub fn previous(self) -> Self {
        match self {
            McpConsentFocus::Reject => McpConsentFocus::Checkbox,
            McpConsentFocus::Allow => McpConsentFocus::Reject,
            McpConsentFocus::Checkbox => McpConsentFocus::Allow,
        }
    }
}

/// View-local state of the Host-driven consent dialog (checkbox + focus +
/// duplicate-submit guard). Reset whenever the Host reports the dialog closed,
/// so the next request always starts on Reject with an unchecked box.
#[derive(Debug, Clone, Default)]
pub struct McpConsentUi {
    pub dont_ask_again: bool,
    pub focus: McpConsentFocus,
    submitted_at: Option<Instant>,
}

impl McpConsentUi {
    /// Fresh dialog state (safe default: unchecked + Reject focused).
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Record that a decision was sent to the Host. Repeated activations inside
    /// [`CONSENT_RETRY_WINDOW`] are ignored.
    pub fn note_submitted(&mut self) {
        self.submitted_at = Some(Instant::now());
    }

    /// Whether a decision is currently in flight (duplicate-submit guard).
    #[must_use]
    pub fn submitting(&self, now: Instant) -> bool {
        self.submitted_at
            .is_some_and(|at| now.saturating_duration_since(at) < CONSENT_RETRY_WINDOW)
    }
}

/// What one keydown on the consent dialog means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpConsentKeyAction {
    /// Not a consent-dialog key (still swallowed while the dialog is visible).
    None,
    /// Esc, or Enter/Space on the focused Reject button.
    Reject,
    /// Enter/Space on the focused Allow button.
    Accept,
    /// Enter/Space on the focused "Don't ask again" checkbox.
    ToggleDontAsk,
    /// Tab / Shift+Tab moved the focus ring.
    Focus(McpConsentFocus),
}

/// Pure key mapping for the consent dialog. Only unmodified keys (Shift is
/// allowed for Shift+Tab) are interpreted; everything else is swallowed by the
/// caller and never reaches the terminal/Quick Connect/menus behind it.
#[must_use]
pub fn consent_key_action(
    key: &str,
    control: bool,
    alt: bool,
    shift: bool,
    platform: bool,
    focus: McpConsentFocus,
) -> McpConsentKeyAction {
    if control || alt || platform {
        return McpConsentKeyAction::None;
    }
    match key {
        "escape" | "esc" => McpConsentKeyAction::Reject,
        "tab" => McpConsentKeyAction::Focus(if shift {
            focus.previous()
        } else {
            focus.next()
        }),
        "enter" | "return" | "space" => match focus {
            McpConsentFocus::Reject => McpConsentKeyAction::Reject,
            McpConsentFocus::Allow => McpConsentKeyAction::Accept,
            McpConsentFocus::Checkbox => McpConsentKeyAction::ToggleDontAsk,
        },
        _ => McpConsentKeyAction::None,
    }
}

/// Modal Host-driven MCP consent dialog, painted last in the main window so it
/// covers every other overlay. Left-click on the scrim takes the same safe
/// path as Esc (Reject); right/middle clicks and wheel input are swallowed.
/// The caller gates on `state.mcp_consent_visible`.
pub fn consent_overlay(
    theme: &Theme,
    ui: &McpConsentUi,
    submitting: bool,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let title = i18n::t("Allow AI control of terminals");
    let message = i18n::t(
        "Allow an AI agent to control gTerm sessions? It can run commands, read the screen and open or close tabs, but cannot fill passwords or accept host keys.",
    );
    let dont_ask = ui.dont_ask_again;
    let focus = ui.focus;

    let card = div()
        .id("mcp-consent-card")
        .role(Role::Dialog)
        .aria_label(title)
        .occlude()
        .flex()
        .flex_col()
        .gap_3()
        .w(px(480.0))
        .max_w_full()
        .p_4()
        .rounded_lg()
        .bg(theme.overlay_bg)
        .border_1()
        .border_color(theme.border)
        .shadow_lg()
        // Clicks inside the card never count as a scrim click (which rejects).
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
        )
        .on_mouse_down(
            MouseButton::Middle,
            cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
        )
        .child(
            div()
                .text_size(px(15.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .child(title),
        )
        .child(
            div()
                .text_sm()
                .text_color(theme.text_secondary)
                .child(message),
        );

    // "Don't ask again" checkbox: same presentation as the close-tabs confirm.
    let checkbox = div()
        .id("mcp-consent-dont-ask")
        .role(Role::CheckBox)
        .aria_label(i18n::t("Don't ask again"))
        .aria_toggled(if dont_ask {
            Toggled::True
        } else {
            Toggled::False
        })
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .flex_none()
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _ev, window, cx| {
                cx.stop_propagation();
                this.mcp_consent_toggle_dont_ask(window, cx);
            }),
        )
        .child(
            div()
                .flex_none()
                .size(px(14.0))
                .rounded_sm()
                .border_1()
                .border_color(if dont_ask {
                    theme.accent
                } else {
                    theme.text_muted
                })
                .bg(if dont_ask {
                    theme.accent
                } else {
                    gpui::rgba(0x00000000)
                })
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(10.0))
                .text_color(theme.accent_text)
                .child(if dont_ask { "✓" } else { "" }),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.text_secondary)
                .child(i18n::t("Don't ask again")),
        );

    // "Reject" is a quiet secondary button; "Allow" is the accent action. Both
    // stop propagation so the card's listener does not also see the press.
    let reject_button = div()
        .id("mcp-consent-reject")
        .role(Role::Button)
        .aria_label(i18n::t("Reject"))
        .h(px(28.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .px_3()
        .rounded_md()
        .cursor_pointer()
        .bg(theme.control_bg)
        .text_xs()
        .text_color(theme.text_secondary)
        .hover(|style| {
            style
                .bg(theme.control_hover_bg)
                .text_color(theme.text_primary)
        })
        .when(submitting, |el| el.opacity(0.6))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _ev, window, cx| {
                cx.stop_propagation();
                this.mcp_consent_submit(false, window, cx);
            }),
        )
        .child(i18n::t("Reject"));

    let allow_button = div()
        .id("mcp-consent-allow")
        .role(Role::Button)
        .aria_label(i18n::t("Allow"))
        .h(px(28.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .px_3()
        .rounded_md()
        .cursor_pointer()
        .bg(theme.accent)
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.accent_text)
        .hover(|style| style.bg(theme.accent_hover))
        .when(submitting, |el| el.opacity(0.6))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _ev, window, cx| {
                cx.stop_propagation();
                this.mcp_consent_submit(true, window, cx);
            }),
        )
        .child(i18n::t("Allow"));

    let footer = div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .w_full()
        .child(ShellView::focus_ring_wrap(
            checkbox,
            focus == McpConsentFocus::Checkbox,
            theme,
        ))
        .child(div().flex_1())
        .child(ShellView::focus_ring_wrap(
            reject_button,
            focus == McpConsentFocus::Reject,
            theme,
        ))
        .child(ShellView::focus_ring_wrap(
            allow_button,
            focus == McpConsentFocus::Allow,
            theme,
        ));

    let card = card.child(footer);

    div()
        .id("mcp-consent-scrim")
        .occlude()
        .absolute()
        .inset_0()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .p_4()
        .bg(theme.scrim)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _ev, window, cx| {
                cx.stop_propagation();
                this.mcp_consent_submit(false, window, cx);
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
        )
        .on_mouse_down(
            MouseButton::Middle,
            cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
        )
        .on_scroll(cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()))
        .child(card)
}

/// Status-bar chip while AI holds MCP control. The whole chip is a button that
/// sends the real Host `exit_mcp_control` call; it is also a chrome-ring stop
/// (`ChromeStop::StatusMcpExit`), so F6 + Enter exits via keyboard.
pub fn status_bar_chip(theme: &Theme, focused: bool, cx: &mut Context<ShellView>) -> Stateful<Div> {
    let label = i18n::t("AI controlling — Exit");
    let aria = SharedString::from(i18n::t("Exit AI control"));
    let chip = div()
        .id("status-mcp-controlling")
        .role(Role::Button)
        .aria_label(aria.clone())
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .flex_none()
        .h(px(20.0))
        .px_2()
        .rounded_sm()
        .border_1()
        .border_color(if focused {
            theme.focus_ring
        } else {
            theme.accent
        })
        .bg(theme.accent_soft)
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.text_primary)
        .cursor_pointer()
        .hover(|style| style.bg(theme.selection_bg))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _ev, window, cx| {
                cx.stop_propagation();
                this.dispatch(
                    ShellAction::HostUiCall {
                        method: "exit_mcp_control",
                        args: Vec::new(),
                    },
                    window,
                    cx,
                );
            }),
        )
        .child(label)
        .child(icons::icon("close", 11.0, theme.accent));
    accessibility::with_tooltip(chip, aria, theme)
}

/// Terminal-workspace "AI is controlling" border + corner badge.
///
/// The outer element is a paint-only absolute overlay with no listeners, no
/// hover style and no occluder: pointer, wheel, IME and keyboard routing stay
/// exactly as they were. It sits inside the workspace (single pane) or the
/// split-workspace root, so both layouts get the same effect. The border is
/// layered above the terminal bitmap; the badge is top-right. `reduce_motion`
/// mounts a static opacity and attaches no animation.
pub fn controlling_glow(theme: &Theme, reduce_motion: bool, split: bool) -> AnyElement {
    let id = if split {
        "mcp-control-glow-split"
    } else {
        "mcp-control-glow-single"
    };
    let top = linear_gradient(
        90.0,
        linear_color_stop(theme.accent, 0.0),
        linear_color_stop(theme.caution, 1.0),
    );
    let bottom = linear_gradient(
        90.0,
        linear_color_stop(theme.caution, 0.0),
        linear_color_stop(theme.accent, 1.0),
    );
    let left = linear_gradient(
        180.0,
        linear_color_stop(theme.accent, 0.0),
        linear_color_stop(theme.caution, 1.0),
    );
    let right = linear_gradient(
        180.0,
        linear_color_stop(theme.caution, 0.0),
        linear_color_stop(theme.accent, 1.0),
    );

    let frame = div()
        .id(id)
        .absolute()
        .inset_0()
        .size_full()
        .child(
            div()
                .absolute()
                .top(px(0.0))
                .left(px(0.0))
                .right(px(0.0))
                .h(px(3.0))
                .bg(top),
        )
        .child(
            div()
                .absolute()
                .bottom(px(0.0))
                .left(px(0.0))
                .right(px(0.0))
                .h(px(3.0))
                .bg(bottom),
        )
        .child(
            div()
                .absolute()
                .top(px(0.0))
                .left(px(0.0))
                .bottom(px(0.0))
                .w(px(3.0))
                .bg(left),
        )
        .child(
            div()
                .absolute()
                .top(px(0.0))
                .right(px(0.0))
                .bottom(px(0.0))
                .w(px(3.0))
                .bg(right),
        )
        .child(
            div()
                .absolute()
                .inset_0()
                .border_1()
                .border_color(theme.accent)
                .opacity(0.35),
        );

    let frame = if reduce_motion {
        // No animation frames; the old Slint reduce-motion opacity (0.55).
        frame.opacity(0.55).into_any_element()
    } else {
        let animation = Animation::new(std::time::Duration::from_millis(1800)).repeat();
        frame
            .with_animation(
                ElementId::Name(SharedString::from(id)),
                animation,
                |el, delta| {
                    // 0.85 at the loop start, 0.32 half-way, back to 0.85.
                    let opacity = 0.585 + 0.265 * (delta * std::f32::consts::TAU).cos();
                    el.opacity(opacity.clamp(0.32, 0.85))
                },
            )
            .into_any_element()
    };

    let badge = div()
        .id("mcp-control-badge")
        .role(Role::Status)
        .aria_label(i18n::t("AI is controlling a terminal"))
        .absolute()
        .top(px(8.0))
        .right(px(8.0))
        .flex()
        .flex_row()
        .items_center()
        .px_2()
        .py(px(2.0))
        .rounded_sm()
        .bg(theme.overlay_bg)
        .border_1()
        .border_color(theme.accent)
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.accent)
        .child(i18n::t("AI is controlling"));

    div()
        .absolute()
        .inset_0()
        .size_full()
        .child(frame)
        .child(badge)
        .into_any_element()
}

/// The Host `resolve_mcp_consent` `HostArg`s for one decision. Accept carries
/// the "Don't ask again" checkbox; Reject never persists the preference.
#[must_use]
pub fn consent_host_args(accept: bool, dont_ask_again: bool) -> Vec<HostArg> {
    vec![
        HostArg::Bool(accept),
        HostArg::Bool(accept && dont_ask_again),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_cycles_reject_allow_checkbox_and_back() {
        assert_eq!(McpConsentFocus::default(), McpConsentFocus::Reject);
        let mut f = McpConsentFocus::Reject;
        f = f.next();
        assert_eq!(f, McpConsentFocus::Allow);
        f = f.next();
        assert_eq!(f, McpConsentFocus::Checkbox);
        f = f.next();
        assert_eq!(f, McpConsentFocus::Reject);
        assert_eq!(
            McpConsentFocus::Reject.previous(),
            McpConsentFocus::Checkbox
        );
        assert_eq!(McpConsentFocus::Allow.previous(), McpConsentFocus::Reject);
    }

    #[test]
    fn escape_rejects_and_enter_only_activates_the_focused_control() {
        use McpConsentKeyAction as K;
        let key = |key: &str, shift: bool, focus: McpConsentFocus| {
            consent_key_action(key, false, false, shift, false, focus)
        };
        // Default focus: Enter/Space rejects, never grants.
        assert_eq!(key("enter", false, McpConsentFocus::Reject), K::Reject);
        assert_eq!(key("space", false, McpConsentFocus::Reject), K::Reject);
        assert_eq!(key("escape", false, McpConsentFocus::Allow), K::Reject);
        // Allow only grants after the user moved focus to it.
        assert_eq!(key("enter", false, McpConsentFocus::Allow), K::Accept);
        assert_eq!(
            key("space", false, McpConsentFocus::Checkbox),
            K::ToggleDontAsk
        );
        assert_eq!(
            key("tab", false, McpConsentFocus::Reject),
            K::Focus(McpConsentFocus::Allow)
        );
        assert_eq!(
            key("tab", true, McpConsentFocus::Reject),
            K::Focus(McpConsentFocus::Checkbox)
        );
        // Modified chords and printable typing never trigger an action.
        assert_eq!(key("s", false, McpConsentFocus::Allow), K::None);
        assert_eq!(
            consent_key_action("enter", true, false, false, false, McpConsentFocus::Allow),
            K::None
        );
        assert_eq!(
            consent_key_action("enter", false, true, false, false, McpConsentFocus::Allow),
            K::None
        );
    }

    #[test]
    fn host_args_carry_checkbox_only_for_accept() {
        assert_eq!(
            consent_host_args(true, true),
            vec![HostArg::Bool(true), HostArg::Bool(true)]
        );
        assert_eq!(
            consent_host_args(true, false),
            vec![HostArg::Bool(true), HostArg::Bool(false)]
        );
        assert_eq!(
            consent_host_args(false, true),
            vec![HostArg::Bool(false), HostArg::Bool(false)]
        );
    }

    #[test]
    fn duplicate_submit_guard_expires_so_a_failed_call_can_retry() {
        let mut ui = McpConsentUi::default();
        assert!(!ui.submitting(Instant::now()));
        ui.note_submitted();
        assert!(ui.submitting(Instant::now()));
        assert!(ui.submitting(Instant::now() + CONSENT_RETRY_WINDOW / 2));
        assert!(!ui.submitting(Instant::now() + CONSENT_RETRY_WINDOW));
        ui.reset();
        assert!(!ui.submitting(Instant::now()));
        assert!(!ui.dont_ask_again);
        assert_eq!(ui.focus, McpConsentFocus::Reject);
    }
}

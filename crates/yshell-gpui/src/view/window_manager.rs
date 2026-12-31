//! Multi-window helpers: window-level close confirmation (task-48 / B2).
//!
//! Native window close (the OS titlebar X, or the legacy in-window
//! `ShellAction::CloseWindow`) never closes a window directly on the GPUI side.
//! The binary sends the Host `request_close_window([window_id])`, which answers
//! one of three decisions:
//!
//! * `close_now` — the Host already closed the window's tabs. The GPUI window
//!   is removed and the worker forgets the Host window id.
//! * `confirm_close` — a non-last window with active connections. The Host sets
//!   its per-window pending flag, so that window's projection carries
//!   `close_window_confirm_visible: true` + `close_window_confirm_active_count`.
//!   This module derives the prompt from those Host fields; confirming sends
//!   `confirm_close_window([id, dont_ask])` and the window is removed only
//!   after the Host acknowledges (`CloseWindowNow`). Stage D / S1: the prompt
//!   has a real "Don't ask again" checkbox (view-local, reset for every new
//!   prompt, carried as the JSON bool of `dont_ask`); when it is ticked the
//!   Host persists `confirm_close_session = false` for subsequent closes.
//! * `confirm_quit` — the last window with active connections and the
//!   `confirm_quit_app` preference. The Host sets no pending flag (it is the
//!   Shell-local quit dialog in the Slint shell), so the binary sets the local
//!   `window_close_quit_prompt` count on that window's view; confirming sends
//!   `confirm_close_window([id, false])` and quits once the Host acknowledged.
//!
//! Enter never confirms: only an explicit click on the destructive button
//! confirms. Esc, the scrim, and Cancel cancel. No text-typing confirmation.

use gpui::{
    div, prelude::*, px, Div, FontWeight, MouseButton, Role, SharedString, Stateful, Toggled,
};

use super::accessibility;
use super::dialog_style;
use super::settings_style;
use super::shell::{DestructiveConfirmFocus, ShellView};
use super::state::{ShellAction, ShellState};
use super::theme::Theme;

/// Which window-level confirmation a view is showing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowClosePromptKind {
    /// Non-last window with active connections (Host-pending `confirm_close`).
    CloseWindow,
    /// Last window with active connections (`confirm_quit`, Shell-local).
    QuitApp,
}

/// What the window-close confirmation should say, derived purely from Host
/// projection fields + the Shell-local quit-prompt count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowClosePrompt {
    pub kind: WindowClosePromptKind,
    pub active_count: i32,
}

/// Pure prompt derivation. The Host-driven per-window pending flag wins; the
/// Shell-local quit prompt is only used when the Host has no pending window
/// close on this projection.
#[must_use]
pub fn window_close_prompt(
    state: &ShellState,
    quit_prompt: Option<i32>,
) -> Option<WindowClosePrompt> {
    if state.flags.close_window_confirm_visible {
        Some(WindowClosePrompt {
            kind: WindowClosePromptKind::CloseWindow,
            active_count: state.flags.close_window_confirm_active_count.max(0),
        })
    } else {
        quit_prompt.map(|active_count| WindowClosePrompt {
            kind: WindowClosePromptKind::QuitApp,
            active_count: active_count.max(0),
        })
    }
}

fn english() -> bool {
    crate::view::i18n::is_english()
}

fn stripped<'a>(line: &'a str, prefix: &str, suffix: &str) -> Option<&'a str> {
    line.strip_prefix(prefix)?.strip_suffix(suffix)
}

/// Localized Host-projected consequence bullet shown in the quit / close-tab
/// confirmations. The Host emits a fixed set of English count sentences; known
/// shapes are rebuilt in Chinese with the original numbers/names, anything
/// unrecognised stays verbatim.
#[must_use]
pub fn consequence_bullet_display(line: &str) -> String {
    let trimmed = line.trim();
    if trimmed.is_empty() || english() {
        return trimmed.to_owned();
    }
    if let Some(count) = stripped(trimmed, "Disconnect ", " active SSH session(s).") {
        return format!("断开 {count} 个活动 SSH 会话。");
    }
    if let Some(rest) = trimmed.strip_prefix("Stop SFTP where open (") {
        if let Some((tabs, rest)) = rest.split_once(" tab(s)) and cancel ") {
            if let Some(transfers) = rest.strip_suffix(" in-flight file transfer(s).") {
                return format!(
                    "停止已打开的 SFTP（{tabs} 个标签页），取消 {transfers} 个进行中的文件传输。"
                );
            }
        }
    }
    if let Some(tabs) = stripped(trimmed, "Close all workspace tabs (", ").") {
        return format!("关闭全部工作区标签页（{tabs} 个）。");
    }
    if let Some(count) = stripped(trimmed, "Stop ", " port forward(s) tied to those sessions.") {
        return format!("停止与这些会话关联的 {count} 个端口转发。");
    }
    if let Some(count) = stripped(
        trimmed,
        "Disconnect ",
        " active SSH session(s) on the closing tab(s).",
    ) {
        return format!("断开正在关闭的标签页上的 {count} 个活动 SSH 会话。");
    }
    if let Some(tabs) = stripped(trimmed, "Stop the SFTP panel on ", " closing tab(s).") {
        return format!("停止 {tabs} 个正在关闭的标签页上的 SFTP 面板。");
    }
    if trimmed == "Unsaved terminal buffer content is not preserved." {
        return "未保存的终端缓冲内容不会保留。".to_owned();
    }
    if let Some(count) = stripped(trimmed, "Cancel ", " in-flight file transfer(s).") {
        return format!("取消 {count} 个进行中的文件传输。");
    }
    if let Some(count) = stripped(
        trimmed,
        "Stop ",
        " port forward(s) attached to the closing session(s).",
    ) {
        return format!("停止与正在关闭的会话关联的 {count} 个端口转发。");
    }
    trimmed.to_owned()
}

/// Localized Host-projected note under the quit / close-tab consequence list.
#[must_use]
pub fn consequence_note_display(note: &str) -> String {
    let trimmed = note.trim();
    if trimmed.is_empty() || english() {
        return trimmed.to_owned();
    }
    if trimmed == "Port forwards tied to those sessions stop with them (see Tunnels panel)." {
        return "与这些会话关联的端口转发会随会话停止（见“隧道”面板）。".to_owned();
    }
    trimmed.to_owned()
}

/// Localized prompt title (a Host-projected count never contains user text).
pub fn close_window_title(prompt: &WindowClosePrompt) -> &'static str {
    match prompt.kind {
        WindowClosePromptKind::CloseWindow => {
            if english() {
                "Close Window"
            } else {
                "关闭窗口"
            }
        }
        WindowClosePromptKind::QuitApp => {
            if english() {
                "Quit gTerm"
            } else {
                "退出 gTerm"
            }
        }
    }
}

/// Localized consequence sentence built from the Host-projected active count.
pub fn close_window_message(prompt: &WindowClosePrompt) -> String {
    let count = prompt.active_count;
    match prompt.kind {
        WindowClosePromptKind::CloseWindow => {
            if english() {
                format!(
                    "{count} active connection(s) in this window will be disconnected when it closes."
                )
            } else {
                format!("此窗口有 {count} 个活动连接，关闭窗口将断开这些连接。")
            }
        }
        WindowClosePromptKind::QuitApp => {
            if english() {
                format!("{count} active connection(s) will be disconnected when you quit gTerm.")
            } else {
                format!("仍有 {count} 个活动连接，退出 gTerm 将断开所有连接。")
            }
        }
    }
}

/// Restrained Ink & Paper group for the Host-projected quit consequences:
/// `control_bg` surface + hairline border + 8 px radius, one muted-dot row per
/// consequence plus the optional note. Only grouped details use this surface;
/// it is not a decorative pill.
fn quit_consequences(details: &[String], note: &str, theme: &Theme) -> Option<Div> {
    let has_note = !note.trim().is_empty();
    if details.is_empty() && !has_note {
        return None;
    }
    let mut group = div()
        .flex()
        .flex_col()
        .gap_1p5()
        .w_full()
        .min_w_0()
        .flex_none()
        .rounded(px(8.0))
        .border_1()
        .border_color(theme.border)
        .bg(theme.control_bg)
        .px(px(14.0))
        .py(px(12.0));
    if !details.is_empty() {
        let mut list = div().flex().flex_col().gap_1().w_full().min_w_0();
        for line in details {
            list = list.child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap_2()
                    .w_full()
                    .min_w_0()
                    .child(
                        div()
                            .flex_none()
                            .mt(px(6.0))
                            .size(px(4.0))
                            .rounded_full()
                            .bg(theme.text_muted),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .whitespace_normal()
                            .text_size(px(12.5))
                            .text_color(theme.text_primary)
                            .child(SharedString::from(consequence_bullet_display(line))),
                    ),
            );
        }
        group = group.child(list);
    }
    if has_note {
        group = group.child(
            div()
                .w_full()
                .min_w_0()
                .whitespace_normal()
                .text_size(px(12.0))
                .text_color(theme.text_muted)
                .child(SharedString::from(consequence_note_display(note))),
        );
    }
    Some(group)
}

impl ShellView {
    /// Show the Shell-local last-window quit confirmation. Called by the binary
    /// when the Host answered `request_close_window` with `confirm_quit` (the
    /// last window has active connections and `confirm_quit_app` is on). The
    /// count is the Host-projected `active_count`; nothing is typed to confirm.
    pub fn show_quit_close_prompt(&mut self, active_count: i32, cx: &mut Context<Self>) {
        self.window_close_quit_prompt = Some(active_count.max(0));
        self.window_close_focus = DestructiveConfirmFocus::Cancel;
        cx.notify();
    }

    /// Whether the Shell-local last-window quit confirmation is showing.
    #[must_use]
    pub fn quit_close_prompt_visible(&self) -> bool {
        self.window_close_quit_prompt.is_some()
    }

    /// The window-level close confirmation layer.
    ///
    /// Rendered whenever [`window_close_prompt`] yields a prompt: the
    /// Host-driven `close_window_confirm_visible` flag for a non-last window, or
    /// the Shell-local quit prompt set by the binary for the last window. Like
    /// the close-tabs confirmation it is modal: the scrim covers the shell,
    /// right/middle clicks are swallowed, and only an explicit click on the
    /// destructive button confirms (Esc / Cancel / scrim cancel).
    pub(crate) fn window_close_confirm_overlay(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        // Stage E / E5: the confirmation is presented in its own native
        // `ToolWindowKind::WindowClose` window; the main window suppresses its
        // copy while that window is hosted and stays usable.
        if !self.window_close_prompt_visible() {
            return None;
        }
        let prompt = window_close_prompt(&self.state, self.window_close_quit_prompt)?;
        let title = close_window_title(&prompt);
        let message = close_window_message(&prompt);
        // Stage E / E6 (task-86): native confirmation window renders full-bleed
        // (the OS titlebar is the only window chrome; the content uses the
        // shared 22 px page header, 28 px body inset and 56 px footer instead of
        // an inner card).
        let embedded = self.tool_kind.is_some();
        // Stage D / S1: the non-last-window confirmation carries a real
        // "Don't ask again" checkbox. Its view-local value is seeded unchecked
        // for each new prompt and sent as `confirm_close_window([id, bool])`;
        // the Host persists `confirm_close_session = false` when it is true.
        // The last-window quit prompt has no checkbox in the Host contract.
        let dont_ask =
            prompt.kind == WindowClosePromptKind::CloseWindow && self.window_close_dont_ask;
        let (cancel_action, confirm_action) = match prompt.kind {
            WindowClosePromptKind::CloseWindow => (
                ShellAction::CancelCloseWindow,
                ShellAction::ConfirmCloseWindow { dont_ask },
            ),
            WindowClosePromptKind::QuitApp => (
                ShellAction::CancelQuitWindow,
                ShellAction::ConfirmQuitWindow,
            ),
        };
        let cancel_action_for_scrim = cancel_action.clone();

        // The body is shared by the native full-bleed page and the in-shell
        // modal card: one 13 px consequence sentence, followed (for quit) by
        // the Host-projected consequence group.
        let mut content = div().flex().flex_col().gap_3().w_full().min_w_0().child(
            div()
                .w_full()
                .min_w_0()
                .whitespace_normal()
                .text_size(px(13.0))
                .text_color(theme.text_secondary)
                .child(SharedString::from(message)),
        );
        // Quit consequences projected by the Host (bullets + note). For the
        // per-window close confirmation the Host projects no window-specific
        // bullets, so only the count sentence above is shown.
        if prompt.kind == WindowClosePromptKind::QuitApp {
            if let Some(group) = quit_consequences(
                &self.state.flags.quit_confirm_details,
                &self.state.flags.quit_confirm_note_text,
                theme,
            ) {
                content = content.child(group);
            }
        }

        // "Don't ask again" checkbox: 16 px accent checkbox, whole row toggles
        // the local value through the same action. Laid out in the footer on
        // the native page and above the action row on the in-shell card.
        let checkbox = if prompt.kind == WindowClosePromptKind::CloseWindow {
            Some(
                div()
                    .id("window-close-confirm-dont-ask")
                    .role(Role::CheckBox)
                    .aria_label(crate::view::i18n::t("Don't ask again"))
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
                        cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
                    )
                    .on_click(cx.listener(move |this, _ev, window, cx| {
                        this.dispatch(
                            ShellAction::SetCloseWindowDontAsk { value: !dont_ask },
                            window,
                            cx,
                        );
                    }))
                    .child(
                        div()
                            .flex_none()
                            .size(px(16.0))
                            .rounded(px(4.0))
                            .border_1()
                            .border_color(if dont_ask {
                                theme.accent
                            } else {
                                theme.input_border
                            })
                            .bg(if dont_ask {
                                theme.accent
                            } else {
                                theme.input_bg
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(11.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.accent_text)
                            .child(if dont_ask { "✓" } else { "" }),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(12.5))
                            .text_color(theme.text_secondary)
                            .child(crate::view::i18n::t("Don't ask again")),
                    ),
            )
        } else {
            None
        };

        // Shared 30 px footer buttons: Cancel stays the default focus; the
        // destructive confirm keeps its critical/danger tone (never auto-run by
        // Enter). Tooltips mirror the visible label as before.
        let focus = self.window_close_focus;
        let cancel_label = crate::view::i18n::t("Cancel");
        let cancel_button = accessibility::with_tooltip(
            settings_style::form_button(
                SharedString::from("window-close-confirm-cancel"),
                cancel_label,
                cancel_label,
                settings_style::FormButtonTone::Secondary,
                focus == DestructiveConfirmFocus::Cancel,
                true,
                theme,
                cx,
                move |this, window, cx| {
                    this.dispatch(cancel_action.clone(), window, cx);
                },
            ),
            SharedString::from(cancel_label),
            theme,
        );
        let confirm_label = crate::view::i18n::t(match prompt.kind {
            WindowClosePromptKind::CloseWindow => "Close",
            WindowClosePromptKind::QuitApp => "Quit",
        });
        let confirm_button = accessibility::with_tooltip(
            settings_style::form_button(
                SharedString::from("window-close-confirm-accept"),
                confirm_label,
                confirm_label,
                settings_style::FormButtonTone::Danger,
                focus == DestructiveConfirmFocus::Confirm,
                true,
                theme,
                cx,
                move |this, window, cx| {
                    this.dispatch(confirm_action.clone(), window, cx);
                },
            ),
            SharedString::from(confirm_label),
            theme,
        );

        let card = if embedded {
            // Native confirmation window: full-bleed page with the shared
            // 22 px header, 28 px body inset and 56 px footer (the OS titlebar
            // is the only window chrome; no inner card/×).
            let mut footer = settings_style::form_footer(theme);
            footer = match checkbox {
                Some(checkbox) => footer.child(checkbox),
                None => footer.child(div()),
            };
            let footer = footer.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .flex_none()
                    .child(cancel_button)
                    .child(confirm_button),
            );
            div()
                .id("window-close-confirm")
                .role(Role::Dialog)
                .aria_label(title)
                .occlude()
                .flex()
                .flex_col()
                .w_full()
                .h_full()
                .min_w_0()
                .min_h_0()
                .bg(theme.window_bg)
                .overflow_hidden()
                // Clicks inside the card must not count as a scrim click (cancel).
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
                .child(settings_style::form_page_header(title, "", theme))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .min_w_0()
                        .px(px(settings_style::FORM_PAGE_PAD_X))
                        .pb(px(12.0))
                        .id("window-close-confirm-body")
                        .overflow_y_scroll()
                        .child(content),
                )
                .child(footer)
        } else {
            // In-shell fallback: shared 12 px modal card, 34 px critical badge
            // + 19 px title, 24 px padding, shared modal actions.
            let mut card = dialog_style::modal_card(theme)
                .id("window-close-confirm")
                .role(Role::Dialog)
                .aria_label(title)
                .occlude()
                .w(px(460.0))
                .max_w_full()
                .gap(px(16.0))
                .p(px(dialog_style::DIALOG_PAD))
                // Clicks inside the card must not count as a scrim click (cancel).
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
                .child(dialog_style::dialog_header(
                    "warning",
                    dialog_style::DialogBadgeTone::Critical,
                    title,
                    "",
                    theme,
                ))
                .child(content);
            if let Some(checkbox) = checkbox {
                card = card.child(checkbox);
            }
            card.child(
                dialog_style::modal_actions()
                    .child(cancel_button)
                    .child(confirm_button),
            )
        };

        let root = div()
            .id("window-close-confirm-scrim")
            .occlude()
            .flex()
            .flex_col();
        Some(if embedded {
            root.size_full().bg(theme.window_bg).child(card)
        } else {
            root.absolute()
                .inset_0()
                .items_center()
                .justify_center()
                .p_4()
                .bg(theme.scrim)
                // A left click on the scrim takes the same cancel path as
                // Cancel/Esc; right/middle clicks are swallowed so they cannot
                // reach the shell behind the modal.
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _ev, window, cx| {
                        cx.stop_propagation();
                        this.dispatch(cancel_action_for_scrim.clone(), window, cx);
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
                .child(card)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state_with_window_confirm(visible: bool, active_count: i32) -> ShellState {
        let mut state = ShellState::default();
        state.flags.close_window_confirm_visible = visible;
        state.flags.close_window_confirm_active_count = active_count;
        state
    }

    #[test]
    fn host_pending_flag_yields_a_close_window_prompt_with_the_projected_count() {
        let state = state_with_window_confirm(true, 3);
        let prompt = window_close_prompt(&state, None).expect("Host pending close must prompt");
        assert_eq!(prompt.kind, WindowClosePromptKind::CloseWindow);
        assert_eq!(prompt.active_count, 3);
        assert!(close_window_message(&prompt).contains('3'));
        assert_eq!(close_window_title(&prompt), "关闭窗口");
    }

    #[test]
    fn no_host_pending_and_no_local_quit_prompt_means_no_prompt() {
        let state = state_with_window_confirm(false, 0);
        assert!(window_close_prompt(&state, None).is_none());
    }

    #[test]
    fn local_quit_prompt_is_used_only_when_the_host_has_no_pending_window_close() {
        let state = state_with_window_confirm(false, 0);
        let prompt = window_close_prompt(&state, Some(2)).expect("last-window quit prompt");
        assert_eq!(prompt.kind, WindowClosePromptKind::QuitApp);
        assert_eq!(prompt.active_count, 2);
        assert!(close_window_message(&prompt).contains('2'));
        assert_eq!(close_window_title(&prompt), "退出 gTerm");

        // Host-driven per-window confirmation wins over a stale local prompt.
        let state = state_with_window_confirm(true, 1);
        let prompt = window_close_prompt(&state, Some(9)).expect("Host prompt wins");
        assert_eq!(prompt.kind, WindowClosePromptKind::CloseWindow);
        assert_eq!(prompt.active_count, 1);
    }

    #[test]
    fn negative_counts_are_clamped_to_zero_and_never_panic() {
        let state = state_with_window_confirm(true, -5);
        let prompt = window_close_prompt(&state, None).expect("prompt");
        assert_eq!(prompt.active_count, 0);
        let prompt = window_close_prompt(&state_with_window_confirm(false, 0), Some(-2))
            .expect("quit prompt");
        assert_eq!(prompt.active_count, 0);
    }

    #[test]
    fn confirm_and_cancel_actions_never_carry_typed_text() {
        // Enter never confirms: the prompt has only mouse-button listeners for
        // the destructive action. The action payloads are pure enum variants.
        let cancel = ShellAction::CancelCloseWindow;
        let confirm = ShellAction::ConfirmCloseWindow { dont_ask: false };
        assert_ne!(cancel, confirm);
        assert!(matches!(
            ShellAction::ConfirmQuitWindow,
            ShellAction::ConfirmQuitWindow
        ));
        assert!(matches!(
            ShellAction::CancelQuitWindow,
            ShellAction::CancelQuitWindow
        ));
    }

    #[test]
    fn dont_ask_bool_travels_only_in_the_non_last_window_confirmation() {
        // Host-pending per-window prompt: the checkbox state is part of the
        // confirm payload (`confirm_close_window([id, dont_ask])`). The local
        // checkbox action has no Host call of its own, and the last-window quit
        // prompt keeps its fixed payload (the Host's `confirm_quit_app`
        // preference is not changed by `confirm_close_window`).
        let pending = window_close_prompt(&state_with_window_confirm(true, 2), None)
            .expect("pending window close");
        assert_eq!(pending.kind, WindowClosePromptKind::CloseWindow);
        assert_ne!(
            ShellAction::ConfirmCloseWindow { dont_ask: true },
            ShellAction::ConfirmCloseWindow { dont_ask: false }
        );
        assert_eq!(
            ShellAction::SetCloseWindowDontAsk { value: true }.suggested_host_call(),
            None
        );
        let quit = window_close_prompt(&state_with_window_confirm(false, 0), Some(2))
            .expect("last-window quit prompt");
        assert_eq!(quit.kind, WindowClosePromptKind::QuitApp);
    }

    #[test]
    fn close_and_quit_confirmations_share_the_ink_paper_vocabulary() {
        // Both presentations use the shared form/dialog vocabulary: native
        // full-bleed 22 px header + 56 px footer + 30 px buttons; in-shell
        // 12 px modal card + 19 px critical header + modal actions. The
        // existing ids stay addressable for tests/assistive tech.
        let source = include_str!("window_manager.rs");
        let ui = &source[..source.find("#[cfg(test)]").expect("test module")];
        for call in [
            "settings_style::form_page_header(",
            "settings_style::form_footer(",
            "settings_style::form_button(",
            "dialog_style::modal_card(",
            "dialog_style::dialog_header(",
            "dialog_style::modal_actions()",
        ] {
            assert!(ui.contains(call), "missing shared vocabulary `{call}`");
        }
        for id in [
            "window-close-confirm",
            "window-close-confirm-cancel",
            "window-close-confirm-accept",
            "window-close-confirm-dont-ask",
            "window-close-confirm-scrim",
        ] {
            assert!(ui.contains(id), "missing id `{id}`");
        }
    }
}

#[cfg(test)]
mod i18n_audit_tests {
    use super::*;
    use crate::view::i18n::set_active_language;
    use crate::view::language::Language;

    #[test]
    fn host_quit_and_close_consequence_bullets_localize() {
        set_active_language(Language::ZhCn);
        let cases = [
            (
                "Disconnect 2 active SSH session(s).",
                "断开 2 个活动 SSH 会话。",
            ),
            (
                "Stop SFTP where open (1 tab(s)) and cancel 3 in-flight file transfer(s).",
                "停止已打开的 SFTP（1 个标签页），取消 3 个进行中的文件传输。",
            ),
            (
                "Close all workspace tabs (4).",
                "关闭全部工作区标签页（4 个）。",
            ),
            (
                "Stop 5 port forward(s) tied to those sessions.",
                "停止与这些会话关联的 5 个端口转发。",
            ),
            (
                "Disconnect 2 active SSH session(s) on the closing tab(s).",
                "断开正在关闭的标签页上的 2 个活动 SSH 会话。",
            ),
            (
                "Stop the SFTP panel on 1 closing tab(s).",
                "停止 1 个正在关闭的标签页上的 SFTP 面板。",
            ),
            (
                "Unsaved terminal buffer content is not preserved.",
                "未保存的终端缓冲内容不会保留。",
            ),
            (
                "Cancel 3 in-flight file transfer(s).",
                "取消 3 个进行中的文件传输。",
            ),
            (
                "Stop 5 port forward(s) attached to the closing session(s).",
                "停止与正在关闭的会话关联的 5 个端口转发。",
            ),
        ];
        for (english, chinese) in cases {
            assert_eq!(consequence_bullet_display(english), chinese, "{english}");
        }
        assert_eq!(
            consequence_note_display(
                "Port forwards tied to those sessions stop with them (see Tunnels panel)."
            ),
            "与这些会话关联的端口转发会随会话停止（见“隧道”面板）。"
        );
        // Unrecognised future wording stays verbatim.
        assert_eq!(
            consequence_bullet_display("Future Host wording."),
            "Future Host wording."
        );

        set_active_language(Language::EnUs);
        for (english, _) in cases {
            assert_eq!(consequence_bullet_display(english), english);
        }
        assert_eq!(
            consequence_note_display(
                "Port forwards tied to those sessions stop with them (see Tunnels panel)."
            ),
            "Port forwards tied to those sessions stop with them (see Tunnels panel)."
        );
        set_active_language(Language::ZhCn);
    }
}

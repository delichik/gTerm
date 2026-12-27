//! Authentication dialogs for the GPUI main shell (Phase 4 + Phase 6).
//!
//! Host-owned prompt state is projected from the real Host fields:
//!   * password prompt (`password_prompt_visible`, `password_prompt_host_text`)
//!   * host-key verification (`host_key_prompt_*`, first-trust / changed)
//!   * master-password unlock (`settings_master_password_unlock_*`)
//!   * master-password sub-dialog (`settings_master_password_dialog_*`, kinds
//!     `set` / `change` / `remove` / `reset` — opened by Settings → Security
//!     or by the unlock modal's `Forgot password?` action)
//!   * multi-method auth prompt (`auth_prompt_*`): password-only,
//!     multi-method (password / public key / keyboard interactive), key-only
//!     (managed key list + ssh-agent + passphrase) and keyboard-interactive
//!     challenges (multiple questions, multiple rounds, echo vs masked).
//!
//! This module owns only the local input buffers and rendering. Every
//! submission/cancel goes through `ShellAction::HostUiCall` -> the existing
//! Host `ui_call`; nothing is faked. The Host projection decides visibility.
//!
//! ## Interaction contract
//!
//! * All three prompts render a full-window scrim + centered card (v2 Theme
//!   tokens, same shape as the close-tabs confirmation / About overlays) and
//!   are painted last by `ShellView::render`.
//! * While any prompt is projected visible the modal owns the keyboard: every
//!   keydown returns `true` so the root handler stops propagation and nothing
//!   reaches the terminal, Quick Connect, a popup or a menu. Mouse clicks stop
//!   at the scrim/card (`occlude()` + `stop_propagation`).
//! * Password and master-password fields are local, masked buffers. The
//!   plaintext is never rendered, never put in the accessibility value and
//!   never logged (`AuthDialogsState`'s `Debug` output redacts it). The full
//!   input is sent to the Host only when submitting (or, for the master
//!   password, on every change via `update_master_password_unlock_password`,
//!   because that is how the Host owns the unlock field).
//! * `AuthDialogsState::sync` clears a buffer as soon as the Host projection
//!   says its prompt closed; no password survives a closed prompt.
//! * Esc / scrim click / header close button map to the Host cancel call of
//!   the active modal: password -> `cancel_password_prompt`, host key ->
//!   `cancel_host_key_prompt`, master unlock -> `dismiss_master_password_unlock`,
//!   master reset confirmation -> `close_master_password_dialog`.
//! * Host key: trusting is always an explicit button click. Enter never trusts
//!   a key in either mode (in particular `changed` must never be trusted by a
//!   stray Enter). The changed mode shows the expected key, the presented key
//!   and the MITM warning; like the Slint dialog it offers only `Cancel
//!   Connection`, `Copy Details` and the destructive `Replace and Trust` (no
//!   `Trust Once` on a changed key). First-trust offers `Trust Once` and
//!   `Trust and Save`. `Copy Details` writes the verification facts to the
//!   clipboard.
//! * Master unlock: `Quit` -> local `ShellAction::Quit`, `Unlock`/Enter -> sync
//!   the full local buffer to the Host and then
//!   `submit_master_password_unlock`. `Forgot password?` -> the Host
//!   `forgot_master_password` call; nothing is shown optimistically — the reset
//!   confirmation appears only when the Host projects the master-password
//!   sub-dialog as visible with kind `reset`.
//!
//! ## Master-password sub-dialog (`settings_master_password_dialog_*`)
//!
//! All four Host kinds are consumed here, driven only by the Host projection
//! (`visible`, `kind_text`, `error_text`); nothing is shown optimistically.
//! `set` is only allowed by the Host when no master password is set, and
//! `change` / `remove` / `reset` only when one is set (`runtime/security.rs`).
//! The sub-dialog is the highest-priority auth modal: it outranks master
//! unlock, host key, password prompt and the multi-method prompt, is painted
//! above every other shell overlay (including Settings, which opens it through
//! `open_master_password_dialog([kind])`), and consumes every key and mouse
//! click while active.
//!
//! * `reset`: **no input fields** and renders no secret. Title `重置主密码？`,
//!   an explicit critical warning that resetting clears stored secrets and
//!   removes the master password while session/key entries and settings
//!   remain, and that it cannot be undone; footer `取消` (secondary) + red
//!   `重置` (critical). Opened by the unlock modal's `忘记密码？` (Host
//!   `forgot_master_password`) and by Settings → Security.
//! * `set`: masked New + Confirm fields, non-destructive primary `设置`,
//!   helper `至少需要 8 个字符。` and the no-recovery warning.
//! * `change`: masked Current + New + Confirm fields, non-destructive primary
//!   `更改`.
//! * `remove`: masked Current field plus a red, explicit `移除` button and a
//!   critical warning that saved sessions/keys stay but are re-encrypted under
//!   a locally generated fallback key, no longer protected by the master
//!   password.
//!
//! The visible field set follows the Host kind (`current_visible` /
//! `new_visible` mirror the same `needs_current` / `needs_new` rules; reset
//! always ignores them and renders no fields). Buffers are local, masked, and
//! owned by this module; projected text is never loaded. They are cleared when
//! the Host projection closes the dialog, when the kind changes, and on
//! success. Every edit sends the complete buffer through
//! `update_master_password_field([field, value])` (`current` / `new` /
//! `confirm`) so the Host draft always matches the masked field.
//!
//! **Local validation** mirrors `MasterPasswordDraft::validate` exactly and
//! emits no Host call on failure: for `change`/`remove` an empty Current ->
//! `current-required`; for `set`/`change` fewer than 8 characters (counted as
//! Unicode scalar values, never trimmed) -> `too-short`, then New != Confirm
//! -> `mismatch`. Only the Host can decide `wrong-current` / `not-set`; its
//! projected error id is mapped to the Slint sentence (`incorrect password`
//! for `wrong-current`, etc.) and any unknown text is passed through. Error
//! precedence: Host error id > local validation error > timeout / worker
//! failure. Editing any field clears the local error (the Host clears its own
//! projected error on the matching `update_master_password_field` call).
//!
//! **Submission**: before `submit_master_password_dialog([])` the local code
//! re-syncs every visible field's full buffer in field order (Current, New,
//! Confirm as applicable) through `update_master_password_field`, so the Host
//! validates exactly the masked text the user sees. `reset` syncs nothing and
//! only emits the single submit call; `remove` syncs Current and submits.
//!
//! **Enter semantics**: `enter` / `return` submits `set` and `change` (the
//! non-destructive kinds) through the same validation + sync + submit path as
//! their primary button. **Enter never confirms `remove` or `reset`**; those
//! destructive actions are only ever the explicit red button click. Space,
//! Tab, arrows, text, Ctrl+V and every other key are inert for `remove` /
//! `reset` (aside from focus movement for `remove`'s single field).
//!
//! **Cancel**: Cancel / `×` / Esc / scrim click -> `close_master_password_dialog`,
//! which closes only this sub-dialog; whatever the Host still projects
//! underneath (the unlock modal for Forgot→Reset, or Settings) returns.
//!
//! **Pending guard**: confirming records a local pending marker before
//! dispatching the submit call, so a double click / repeated Enter can never
//! send a second `submit_master_password_dialog`. While pending every key,
//! button, `×` and backdrop is inert (same idiom as the logging /
//! session-editor dialogs) so no edit or close can race the Host call. The
//! pending marker resolves only from (a) the Host projection closing the
//! dialog on success, (b) a non-empty `settings_master_password_dialog_error_text`
//! (known ids mapped, unknown text passed through), (c) a worker error status
//! `submit_master_password_dialog: <detail>`, or (d) a 6 s timeout with a
//! kind-specific inline failure; nothing is assumed saved/removed/reset.
//!
//! ## Multi-method auth prompt (`auth_prompt_*`)
//!
//! Mirrors the Slint `AuthPromptDialog` on top of the same modal shell:
//!
//! * Header `Sign in to {host_text}` (or `Authentication required` when the
//!   Host sends no target). `auth_prompt_problem_text` is shown verbatim in an
//!   error banner. `has_usable_method == false` shows the no-method problem
//!   and **no** submit path (the primary button is disabled and Enter does
//!   nothing).
//! * The Password / Public key / Keyboard interactive segmented chooser is
//!   shown only when the Host offers more than one usable method
//!   (`*_visible` flags), and only then. With one method the fields render
//!   directly. A selected index that is hidden/unknown renders no fields and
//!   disables the primary action (safe fallback; the Host normally keeps the
//!   selection valid).
//! * Password: masked local buffer (`prompt_password`). Every edit sends the
//!   complete buffer via `update_auth_prompt_password([value])`; Enter /
//!   Connect first re-sync the full buffer and then call `submit_auth_prompt`.
//!   The Host projects `auth_prompt_password_text` as empty and its
//!   `submit_enabled` flag lags typing by an IPC round trip, so the primary
//!   action is enabled by the non-empty local buffer (never by a stale flag;
//!   an empty local buffer can never submit).
//! * "Remember password" is an **interactive** checkbox. Click it, or move
//!   focus to it with Tab / Shift+Tab from the password field and press
//!   Enter or Space, to toggle it. Every toggle sends
//!   `toggle_auth_prompt_remember_password([checked])` with the exact new
//!   boolean; the checked visual is the Host-projected flag. Typing or
//!   clicking the password field returns focus to that field. The Host
//!   writes the password into the session's profile secret store when
//!   `submit_auth_prompt` succeeds with the flag set.
//! * Public key: clickable managed-key list (`auth_prompt_key_options`;
//!   `select_auth_prompt_key([index])`), the Host's `selected_key_label`
//!   ("No key selected" when empty), a masked local passphrase buffer
//!   (`update_auth_prompt_passphrase([value])`) and the ssh-agent switch
//!   (`toggle_auth_prompt_use_agent([!current])`). While ssh-agent is on the
//!   key list and passphrase field are disabled (dimmed, clicks ignored), as
//!   in Slint. Primary enabled uses `auth_prompt_publickey_submit_enabled`;
//!   Enter / Connect sync the passphrase (unless agent) and call
//!   `submit_auth_prompt`.
//! * Keyboard interactive: `Round N of M` (and `· Final round` on the last
//!   round when the Host reports more than one round), challenge name /
//!   instruction, then one field per prompt. `echo == false` is masked with
//!   one bullet per character and exposed to accessibility only as bullets;
//!   `echo == true` is plain text. Local answers live in `prompt_answers`;
//!   typing edits the focused answer (click a field, or Tab / Shift+Tab /
//!   Up / Down to move focus) and sends
//!   `update_auth_prompt_keyboard_answer([index, value])`. The Host echoes
//!   answers in every projection, so local answers are authoritative for the
//!   current round and are only (re)initialized when the round identity
//!   changes — a stale echo can never roll back newer typing. Primary enabled
//!   uses `auth_prompt_keyboard_submit_enabled`; the label is `Continue` on a
//!   non-final round and `Connect` on the final round, and **both** submit
//!   through `submit_auth_prompt_keyboard_round` (Slint's `submit-primary`
//!   always calls `submit-keyboard-round` for keyboard; Host
//!   `submit_auth_prompt` rejects keyboard-interactive). Before submitting,
//!   every answer is re-synced with its full local value.
//! * Esc / scrim click / header `×` / Cancel all call `cancel_auth_prompt`.
//!   `AuthDialogsState::sync` clears every prompt buffer (password,
//!   passphrase, answers, focus, round identity) as soon as the Host says the
//!   prompt is hidden, and also when a different target replaces the prompt
//!   without an intervening hidden projection.
//!
//! When more than one Host flag is set at once the modal priority is
//! deterministic: master-password sub-dialog (any kind) > master unlock
//! (app-wide lock gate) > host key (security decision) > password prompt >
//! auth prompt.
//! Render and key routing share the same [`active_auth_modal`] helper.

use std::time::{Duration, Instant};

use gpui::{
    div, prelude::*, px, ClipboardItem, Context, Div, KeyDownEvent, MouseButton, Rgba, Role,
    SharedString, Stateful, Toggled, Window,
};
use yshell_gpui_wire::{AuthKeyOption, AuthPromptQuestion, ShellProjection};

use super::accessibility;
use super::i18n;
use super::icons;
use super::shell::ShellView;
use super::state::{HostArg, ShellAction};
use super::text_edit::{self, Caret, Motion};
use super::theme::Theme;
use crate::terminal_input::quick_connect_prefer_text;

/// Localized Chinese for the GPUI-only auth-dialog strings that the shared
/// `i18n` catalog / EXTRA table does not cover. Catalog strings fall through
/// to `i18n::t` (and unknown strings fall back to English).
fn auth_tr(en: &'static str) -> &'static str {
    if crate::view::i18n::is_english() {
        return en;
    }
    match en {
        "First-time host key" => "首次主机密钥",
        "First-time host key." => "首次主机密钥。",
        "Host key changed" => "主机密钥已更改",
        "Host key changed." => "主机密钥已更改。",
        "Incorrect master password. Try again." => "主密码不正确，请重试。",
        "Incorrect password." => "密码不正确。",
        "No master password is set." => "未设置主密码。",
        "Use at least 8 characters." => "请至少使用 8 个字符。",
        "The passwords do not match." => "两次输入的密码不一致。",
        "Enter the current master password." => "请输入当前主密码。",
        "Forgot password?" => "忘记密码？",
        // Phase 13: generic master-password sub-dialog (all four Host kinds).
        "Set Master Password" => "设置主密码",
        "Change Master Password" => "更改主密码",
        "Remove Master Password" => "移除主密码",
        "Set" => "设置",
        "Change" => "更改",
        "Remove" => "移除",
        "Setting…" => "正在设置…",
        "Changing…" => "正在更改…",
        "Removing…" => "正在移除…",
        "Set master password" => "设置主密码",
        "Change master password" => "更改主密码",
        "Remove master password and stop using it to protect saved secrets" => {
            "移除主密码并不再使用它保护已保存的机密"
        }
        "Cancel and return to Settings" => "取消并返回设置",
        "Current" => "当前密码",
        "New" => "新密码",
        "Confirm" => "确认新密码",
        "Current master password" => "当前主密码",
        "New master password" => "新主密码",
        "Confirm new master password" => "确认新主密码",
        "The master password encrypts saved sessions and keys." => {
            "主密码用于加密已保存的会话和密钥。"
        }
        "Enter your current master password, then choose a new one." => {
            "请输入当前主密码，然后设置新的主密码。"
        }
        "Enter your current master password to remove the master password." => {
            "请输入当前主密码以移除主密码。"
        }
        "At least 8 characters." => "至少需要 8 个字符。",
        "If you forget the master password it cannot be recovered." => "忘记主密码后将无法恢复。",
        "Removing the master password keeps saved sessions and keys, but they will no longer be protected by your master password; they are re-encrypted with a locally generated fallback key instead. This cannot be undone." => {
            "移除主密码后，已保存的会话和密钥仍会保留，但不再受你的主密码保护，而是改由本机自动生成的备用密钥加密。此操作无法撤销。"
        }
        "Setting did not complete. Try again." => "设置未完成，请重试。",
        "Changing did not complete. Try again." => "更改未完成，请重试。",
        "Removing did not complete. Try again." => "移除未完成，请重试。",
        "Setting failed: {0}" => "设置失败：{0}",
        "Changing failed: {0}" => "更改失败：{0}",
        "Removing failed: {0}" => "移除失败：{0}",
        "Reset master password" => "重置主密码",
        "Reset master password?" => "重置主密码？",
        "Reset" => "重置",
        "Cancel reset and return to unlock" => "取消重置并返回解锁",
        "Reset master password and clear all stored secrets" => "重置主密码并清除所有已保存的机密",
        "Resetting clears all stored secrets (such as passwords and passphrases) and removes the master password; session/key entries and settings remain. This cannot be undone." => {
            "重置将清除所有已保存的机密（如密码和口令），并移除主密码；会话、密钥条目和设置仍保留。此操作无法撤销。"
        }
        "Resetting…" => "正在重置…",
        "Reset did not complete. Try again." => "重置未完成，请重试。",
        "Reset failed: {0}" => "重置失败：{0}",
        "Remember password" => "记住密码",
        "Remember password (checkbox)" => "记住密码（复选框）",
        "Saved when you connect." => "连接时保存。",
        "No managed private key is configured. Enable ssh-agent, or add a key to the Host." => {
            "未配置托管私钥。请启用 ssh-agent，或在 Host 中添加密钥。"
        }
        "The server does not offer any authentication method yshell supports." => {
            "服务器未提供 yshell 支持的任何认证方式。"
        }
        " · Final round" => " · 最后一轮",
        "Answer" => "回答",
        "Answer {0} of {1}: {2}" => "第 {0} 个回答（共 {1} 个）：{2}",
        "Use {0} authentication" => "使用 {0} 认证",
        "Use key {0}" => "使用密钥 {0}",
        "Close dialog" => "关闭对话框",
        "Target" => "目标",
        _ => i18n::t(en),
    }
}

/// `auth_tr` for the catalog-style `{0}` / `{1}` templates used by dynamic
/// auth sentences (round caption, host-key lead, field aria labels).
fn auth_fmt(en: &'static str, args: &[&str]) -> String {
    let mut text = auth_tr(en).to_owned();
    for (index, value) in args.iter().enumerate() {
        text = text.replace(&format!("{{{index}}}"), value);
    }
    text
}

/// How long `submit_master_password_dialog` may stay in flight before the
/// pending marker is dropped and an inline failure is shown (same idiom as the
/// logging / session-editor dialogs: the card stays open and nothing is
/// assumed saved / removed / reset). Shared by every master-password
/// sub-dialog kind.
pub const RESET_SUBMIT_TIMEOUT: Duration = Duration::from_secs(6);

/// Inline failure shown when the reset submit did not resolve within
/// [`RESET_SUBMIT_TIMEOUT`]. Localized through `auth_tr`.
pub const RESET_TIMEOUT_MESSAGE: &str = "Reset did not complete. Try again.";

/// Prefix of the reset confirmation's inline failure built from a worker error
/// status (`"submit_master_password_dialog: <detail>"`). Other kinds use
/// [`MasterDialogKind::failed_prefix`].
const RESET_FAILED_PREFIX: &str = "Reset failed: ";

/// The Host UI-call method every master-password sub-dialog submit uses.
const RESET_SUBMIT_METHOD: &str = "submit_master_password_dialog";

/// Destructive warning on the reset confirmation. Spell out every irreversible
/// consequence; there is no typing-confirmation token (AGENTS.md).
const MASTER_RESET_WARNING: &str = "Resetting clears all stored secrets (such as passwords and passphrases) and removes the master password; session/key entries and settings remain. This cannot be undone.";

/// Critical warning on the `remove` dialog. Removal keeps the saved data but
/// re-encrypts it under a locally generated fallback key, so the master
/// password no longer protects it.
const MASTER_REMOVE_WARNING: &str = "Removing the master password keeps saved sessions and keys, but they will no longer be protected by your master password; they are re-encrypted with a locally generated fallback key instead. This cannot be undone.";

/// Inline failures shown when a `set` / `change` / `remove` submit does not
/// resolve within [`RESET_SUBMIT_TIMEOUT`] (the timeout is shared by every
/// master-password sub-dialog kind).
pub const MASTER_SET_TIMEOUT_MESSAGE: &str = "Setting did not complete. Try again.";
pub const MASTER_CHANGE_TIMEOUT_MESSAGE: &str = "Changing did not complete. Try again.";
pub const MASTER_REMOVE_TIMEOUT_MESSAGE: &str = "Removing did not complete. Try again.";

/// Which master-password sub-dialog the Host projects. The ids mirror
/// `runtime/security.rs::MasterPasswordDialogKind::id` and the field rules
/// mirror `needs_current` / `needs_new`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MasterDialogKind {
    /// New + Confirm -> Set.
    Set,
    /// Current + New + Confirm -> Change.
    Change,
    /// Current -> Remove (destructive).
    Remove,
    /// No fields -> Reset (destructive).
    Reset,
}

impl MasterDialogKind {
    /// Parse `settings_master_password_dialog_kind_text`. Surrounding
    /// whitespace and ASCII case are tolerated; empty / unknown / malformed
    /// kinds return `None` so they never become an active modal.
    fn from_text(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "set" => Some(Self::Set),
            "change" => Some(Self::Change),
            "remove" => Some(Self::Remove),
            "reset" => Some(Self::Reset),
            _ => None,
        }
    }

    /// Host kind id (`open_master_password_dialog` argument). Kept for the
    /// round-trip tests; the Settings dialog maps its own action enum to the
    /// same id strings.
    #[cfg(test)]
    fn id(self) -> &'static str {
        match self {
            Self::Set => "set",
            Self::Change => "change",
            Self::Remove => "remove",
            Self::Reset => "reset",
        }
    }

    /// `true` when the Current-password field is rendered (`change` / `remove`).
    fn needs_current(self) -> bool {
        matches!(self, Self::Change | Self::Remove)
    }

    /// `true` when the New / Confirm fields are rendered (`set` / `change`).
    fn needs_new(self) -> bool {
        matches!(self, Self::Set | Self::Change)
    }

    /// `true` for the two destructive flows whose primary button is red and
    /// which Enter / Return must never confirm.
    fn is_destructive(self) -> bool {
        matches!(self, Self::Remove | Self::Reset)
    }

    /// Dialog title (localized through `auth_tr`).
    fn title(self) -> &'static str {
        match self {
            Self::Set => "Set Master Password",
            Self::Change => "Change Master Password",
            Self::Remove => "Remove Master Password",
            Self::Reset => "Reset master password?",
        }
    }

    /// Visible primary-button label in its idle state.
    fn primary_label(self) -> &'static str {
        match self {
            Self::Set => "Set",
            Self::Change => "Change",
            Self::Remove => "Remove",
            Self::Reset => "Reset",
        }
    }

    /// Accessible label spelling out the action / consequence.
    fn primary_aria(self) -> &'static str {
        match self {
            Self::Set => "Set master password",
            Self::Change => "Change master password",
            Self::Remove => "Remove master password and stop using it to protect saved secrets",
            Self::Reset => "Reset master password and clear all stored secrets",
        }
    }

    /// Primary-button label while the submit is in flight.
    fn pending_label(self) -> &'static str {
        match self {
            Self::Set => "Setting…",
            Self::Change => "Changing…",
            Self::Remove => "Removing…",
            Self::Reset => "Resetting…",
        }
    }

    /// Inline failure stored when this kind's submit times out (or returns a
    /// worker failure without detail).
    fn timeout_message(self) -> &'static str {
        match self {
            Self::Set => MASTER_SET_TIMEOUT_MESSAGE,
            Self::Change => MASTER_CHANGE_TIMEOUT_MESSAGE,
            Self::Remove => MASTER_REMOVE_TIMEOUT_MESSAGE,
            Self::Reset => RESET_TIMEOUT_MESSAGE,
        }
    }

    /// Prefix of the stored worker-failure inline error.
    fn failed_prefix(self) -> &'static str {
        match self {
            Self::Set => "Setting failed: ",
            Self::Change => "Changing failed: ",
            Self::Remove => "Removing failed: ",
            Self::Reset => RESET_FAILED_PREFIX,
        }
    }

    /// Localized template for the worker-failure inline error.
    fn failed_template(self) -> &'static str {
        match self {
            Self::Set => "Setting failed: {0}",
            Self::Change => "Changing failed: {0}",
            Self::Remove => "Removing failed: {0}",
            Self::Reset => "Reset failed: {0}",
        }
    }
}

/// One masked field of the master-password sub-dialog, in Tab order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MasterDialogField {
    #[default]
    Current,
    New,
    Confirm,
}

impl MasterDialogField {
    /// Host `update_master_password_field` field id.
    fn host_id(self) -> &'static str {
        match self {
            Self::Current => "current",
            Self::New => "new",
            Self::Confirm => "confirm",
        }
    }

    /// Visible label / placeholder (localized through `auth_tr`).
    fn label(self) -> &'static str {
        match self {
            Self::Current => "Current",
            Self::New => "New",
            Self::Confirm => "Confirm",
        }
    }

    /// Accessible label (localized through `auth_tr`).
    fn aria_label(self) -> &'static str {
        match self {
            Self::Current => "Current master password",
            Self::New => "New master password",
            Self::Confirm => "Confirm new master password",
        }
    }
}

const MASTER_SET_FIELDS: &[MasterDialogField] =
    &[MasterDialogField::New, MasterDialogField::Confirm];
const MASTER_CHANGE_FIELDS: &[MasterDialogField] = &[
    MasterDialogField::Current,
    MasterDialogField::New,
    MasterDialogField::Confirm,
];
const MASTER_REMOVE_FIELDS: &[MasterDialogField] = &[MasterDialogField::Current];
const MASTER_RESET_FIELDS: &[MasterDialogField] = &[];

/// Fields rendered for a kind (the same rules the Host projects through
/// `current_visible` / `new_visible`; `reset` has none).
fn master_dialog_fields(kind: MasterDialogKind) -> &'static [MasterDialogField] {
    match kind {
        MasterDialogKind::Set => MASTER_SET_FIELDS,
        MasterDialogKind::Change => MASTER_CHANGE_FIELDS,
        MasterDialogKind::Remove => MASTER_REMOVE_FIELDS,
        MasterDialogKind::Reset => MASTER_RESET_FIELDS,
    }
}

/// Stable element id of a masked master-dialog field (and its focus target).
fn master_dialog_field_id(field: MasterDialogField) -> &'static str {
    match field {
        MasterDialogField::Current => "auth-master-dialog-current",
        MasterDialogField::New => "auth-master-dialog-new",
        MasterDialogField::Confirm => "auth-master-dialog-confirm",
    }
}

/// Stable card / scrim / primary-button ids per kind (distinct overlays for
/// E2E selectors and accessibility inspection).
fn master_dialog_card_id(kind: MasterDialogKind) -> &'static str {
    match kind {
        MasterDialogKind::Set => "auth-master-set-card",
        MasterDialogKind::Change => "auth-master-change-card",
        MasterDialogKind::Remove => "auth-master-remove-card",
        MasterDialogKind::Reset => "auth-master-reset-card",
    }
}

fn master_dialog_scrim_id(kind: MasterDialogKind) -> &'static str {
    match kind {
        MasterDialogKind::Set => "auth-master-set-scrim",
        MasterDialogKind::Change => "auth-master-change-scrim",
        MasterDialogKind::Remove => "auth-master-remove-scrim",
        MasterDialogKind::Reset => "auth-master-reset-scrim",
    }
}

fn master_dialog_primary_button_id(kind: MasterDialogKind) -> &'static str {
    match kind {
        MasterDialogKind::Set => "auth-master-set-confirm",
        MasterDialogKind::Change => "auth-master-change-confirm",
        MasterDialogKind::Remove => "auth-master-remove-confirm",
        MasterDialogKind::Reset => "auth-master-reset-confirm",
    }
}

/// First focusable field of a kind (Reset has none: the neutral default is
/// `Current`, which is never rendered or editable for that kind).
fn first_master_dialog_field(kind: MasterDialogKind) -> MasterDialogField {
    master_dialog_fields(kind)
        .first()
        .copied()
        .unwrap_or(MasterDialogField::Current)
}

/// Focus after moving `delta` steps through the kind's fields (wrapping).
/// A stale focus that is not in the kind's field list snaps to the first
/// field; empty field lists (Reset) stay on [`MasterDialogField::Current`].
fn moved_master_dialog_focus(
    kind: MasterDialogKind,
    current: MasterDialogField,
    delta: isize,
) -> MasterDialogField {
    let fields = master_dialog_fields(kind);
    if fields.is_empty() {
        return MasterDialogField::Current;
    }
    let index = fields
        .iter()
        .position(|field| *field == current)
        .unwrap_or(0);
    let len = fields.len() as isize;
    let next = (index as isize + delta).rem_euclid(len) as usize;
    fields[next]
}

/// Host-projected authentication prompt state (mirrors real Host fields).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuthView {
    pub password_prompt_visible: bool,
    pub password_prompt_host_text: String,
    pub host_key_prompt_visible: bool,
    pub host_key_prompt_text: String,
    pub host_key_prompt_target_text: String,
    pub host_key_prompt_known_hosts_path_text: String,
    pub host_key_prompt_algorithm_text: String,
    pub host_key_prompt_fingerprint_text: String,
    pub host_key_prompt_expected_algorithm_text: String,
    pub host_key_prompt_expected_fingerprint_text: String,
    pub host_key_prompt_mode_text: String,
    pub master_unlock_visible: bool,
    pub master_unlock_error_text: String,
    // --- Phase 12/13: master-password sub-dialog (`settings_master_password_dialog_*`) ---
    /// `settings_master_password_dialog_visible`: a master-password sub-dialog
    /// is open. All four kinds (`set` / `change` / `remove` / `reset`) are
    /// consumed by the auth module.
    pub master_dialog_visible: bool,
    /// `settings_master_password_dialog_kind_text`: `set` / `change` / `remove`
    /// / `reset` (empty when closed).
    pub master_dialog_kind_text: String,
    /// `settings_master_password_dialog_error_text`: stable validation error id.
    pub master_dialog_error_text: String,
    /// `settings_master_password_dialog_current_visible`: Current-password
    /// field flag projected by the Host (change / remove). The visible field
    /// set is derived from the kind, which mirrors this flag; the reset
    /// confirmation has no fields and ignores it.
    pub master_dialog_current_visible: bool,
    /// `settings_master_password_dialog_new_visible`: New / Confirm fields
    /// flag projected by the Host (set / change). The visible field set is
    /// derived from the kind, which mirrors this flag; the reset confirmation
    /// has no fields and ignores it.
    pub master_dialog_new_visible: bool,
    // --- Phase 6: multi-method auth prompt (`auth_prompt_*`) ---
    pub auth_prompt_visible: bool,
    pub auth_prompt_host_text: String,
    pub auth_prompt_problem_text: String,
    pub auth_prompt_has_usable_method: bool,
    pub auth_prompt_selected_method: i32,
    pub auth_prompt_password_visible: bool,
    pub auth_prompt_publickey_visible: bool,
    pub auth_prompt_keyboard_visible: bool,
    pub auth_prompt_submit_enabled: bool,
    pub auth_prompt_password_text: String,
    pub auth_prompt_remember_password: bool,
    pub auth_prompt_key_options: Vec<AuthKeyOption>,
    pub auth_prompt_selected_key_index: i32,
    pub auth_prompt_selected_key_label: String,
    pub auth_prompt_passphrase_text: String,
    pub auth_prompt_use_agent: bool,
    pub auth_prompt_publickey_submit_enabled: bool,
    pub auth_prompt_challenge_name: String,
    pub auth_prompt_challenge_instruction: String,
    pub auth_prompt_challenge_prompts: Vec<AuthPromptQuestion>,
    pub auth_prompt_challenge_round: i32,
    pub auth_prompt_challenge_round_total: i32,
    pub auth_prompt_keyboard_final_round: bool,
    pub auth_prompt_keyboard_submit_enabled: bool,
}

impl AuthView {
    pub fn from_projection(projection: &ShellProjection) -> Self {
        Self {
            password_prompt_visible: projection.password_prompt_visible,
            password_prompt_host_text: projection.password_prompt_host_text.clone(),
            host_key_prompt_visible: projection.host_key_prompt_visible,
            host_key_prompt_text: projection.host_key_prompt_text.clone(),
            host_key_prompt_target_text: projection.host_key_prompt_target_text.clone(),
            host_key_prompt_known_hosts_path_text: projection
                .host_key_prompt_known_hosts_path_text
                .clone(),
            host_key_prompt_algorithm_text: projection.host_key_prompt_algorithm_text.clone(),
            host_key_prompt_fingerprint_text: projection.host_key_prompt_fingerprint_text.clone(),
            host_key_prompt_expected_algorithm_text: projection
                .host_key_prompt_expected_algorithm_text
                .clone(),
            host_key_prompt_expected_fingerprint_text: projection
                .host_key_prompt_expected_fingerprint_text
                .clone(),
            host_key_prompt_mode_text: projection.host_key_prompt_mode_text.clone(),
            master_unlock_visible: projection.settings_master_password_unlock_visible,
            master_unlock_error_text: projection
                .settings_master_password_unlock_error_text
                .clone(),
            master_dialog_visible: projection.settings_master_password_dialog_visible,
            master_dialog_kind_text: projection.settings_master_password_dialog_kind_text.clone(),
            master_dialog_error_text: projection
                .settings_master_password_dialog_error_text
                .clone(),
            master_dialog_current_visible: projection
                .settings_master_password_dialog_current_visible,
            master_dialog_new_visible: projection.settings_master_password_dialog_new_visible,
            auth_prompt_visible: projection.auth_prompt_visible,
            auth_prompt_host_text: projection.auth_prompt_host_text.clone(),
            auth_prompt_problem_text: projection.auth_prompt_problem_text.clone(),
            auth_prompt_has_usable_method: projection.auth_prompt_has_usable_method,
            auth_prompt_selected_method: projection.auth_prompt_selected_method,
            auth_prompt_password_visible: projection.auth_prompt_password_visible,
            auth_prompt_publickey_visible: projection.auth_prompt_publickey_visible,
            auth_prompt_keyboard_visible: projection.auth_prompt_keyboard_visible,
            auth_prompt_submit_enabled: projection.auth_prompt_submit_enabled,
            auth_prompt_password_text: projection.auth_prompt_password_text.clone(),
            auth_prompt_remember_password: projection.auth_prompt_remember_password,
            auth_prompt_key_options: projection.auth_prompt_key_options.clone(),
            auth_prompt_selected_key_index: projection.auth_prompt_selected_key_index,
            auth_prompt_selected_key_label: projection.auth_prompt_selected_key_label.clone(),
            auth_prompt_passphrase_text: projection.auth_prompt_passphrase_text.clone(),
            auth_prompt_use_agent: projection.auth_prompt_use_agent,
            auth_prompt_publickey_submit_enabled: projection.auth_prompt_publickey_submit_enabled,
            auth_prompt_challenge_name: projection.auth_prompt_challenge_name.clone(),
            auth_prompt_challenge_instruction: projection.auth_prompt_challenge_instruction.clone(),
            auth_prompt_challenge_prompts: projection.auth_prompt_challenge_prompts.clone(),
            auth_prompt_challenge_round: projection.auth_prompt_challenge_round,
            auth_prompt_challenge_round_total: projection.auth_prompt_challenge_round_total,
            auth_prompt_keyboard_final_round: projection.auth_prompt_keyboard_final_round,
            auth_prompt_keyboard_submit_enabled: projection.auth_prompt_keyboard_submit_enabled,
        }
    }

    pub fn any_visible(&self) -> bool {
        self.password_prompt_visible
            || self.host_key_prompt_visible
            || self.master_unlock_visible
            || self.auth_prompt_visible
            || master_dialog_kind(self).is_some()
    }
}

/// The Host-projected master-password sub-dialog: `visible == true` AND a
/// recognized kind (`set` / `change` / `remove` / `reset`). Empty / unknown /
/// malformed kinds or a hidden dialog return `None` and are ignored: they
/// never become the active auth modal, never consume keys and never emit a
/// submit call here.
fn master_dialog_kind(view: &AuthView) -> Option<MasterDialogKind> {
    if !view.master_dialog_visible {
        return None;
    }
    MasterDialogKind::from_text(&view.master_dialog_kind_text)
}

/// `true` only for the Host-projected destructive reset confirmation
/// (`visible` AND kind `reset`). Used by the reset-specific helpers below;
/// the generic master-dialog routes accept every recognized kind.
fn reset_dialog_visible(view: &AuthView) -> bool {
    master_dialog_kind(view) == Some(MasterDialogKind::Reset)
}

/// Local input state for the authentication dialogs.
///
/// `Debug` is implemented manually below so the secret buffers can never be
/// printed verbatim by a log line or a `{:?}` in a test failure.
#[derive(Clone, Default)]
pub struct AuthDialogsState {
    pub password_input: String,
    /// Caret + selection of the password-prompt buffer (char indices).
    pub password_input_caret: Caret,
    /// Keyboard focus stop of the simple password prompt (Tab / Shift+Tab).
    pub password_focus: PasswordPromptFocus,
    /// Keyboard focus stop of the host-key prompt. Defaults to the safe
    /// Cancel Connection action, so a stray Enter never trusts a key.
    pub host_key_focus: HostKeyFocus,
    /// Keyboard focus stop of the master-password unlock card.
    pub master_unlock_focus: MasterUnlockFocus,
    pub master_input: String,
    /// Caret + selection of the master-unlock buffer (char indices).
    pub master_input_caret: Caret,
    /// Local password buffer for the multi-method prompt. The Host projects
    /// `auth_prompt_password_text` as empty, so this is the only copy of what
    /// the user typed until each edit is synced to the Host.
    pub prompt_password: String,
    /// Caret + selection of the multi-method prompt password buffer.
    pub prompt_password_caret: Caret,
    /// Local key-passphrase buffer (same ownership as `prompt_password`).
    pub prompt_passphrase: String,
    /// Caret + selection of the multi-method prompt passphrase buffer.
    pub prompt_passphrase_caret: Caret,
    /// Local keyboard-interactive answers for the active round, indexed like
    /// `auth_prompt_challenge_prompts`.
    pub prompt_answers: Vec<String>,
    /// Caret + selection of each keyboard-interactive answer (char indices;
    /// masked answers use one bullet per buffer scalar).
    pub prompt_answer_carets: Vec<Caret>,
    /// Focused keyboard-interactive answer (clamped to the answer count).
    pub prompt_focus: usize,
    /// Keyboard focus stop of the multi-method prompt. `Field` / `Remember` /
    /// `Answer` keep the legacy per-body focus flags in sync; the other stops
    /// are the method chooser, key rows, Browse, ssh-agent and the footer.
    pub prompt_stop: AuthPromptStop,
    /// True while the Password method's "Remember password" row owns the
    /// keyboard focus (Tab from the password field, or a click on the row).
    /// Enter / Space then toggle the checkbox instead of submitting or typing
    /// a space; any text input / password-field click returns focus to the
    /// password field. Reset whenever Password is not the selected method.
    pub prompt_remember_focus: bool,
    /// Identity of the keyboard round `prompt_answers` belongs to; a changed
    /// key means a new round and the answers are re-initialized from the Host.
    prompt_round: Option<PromptRoundKey>,
    /// True while the native "Choose a private key file" picker is open on the
    /// GPUI background executor. Guards against opening a second dialog; never
    /// cleared by `clear_auth_prompt` so a dialog outliving the modal still
    /// releases the guard when it returns. Not a secret; no Debug redaction.
    pub prompt_key_pick_in_flight: bool,
    /// `auth_prompt_host_text` of the prompt the buffers belong to. A changed
    /// identity clears the secret buffers even if the prompt never hid.
    prompt_identity: Option<String>,
    // --- Phase 12/13: master-password sub-dialog submit state (never holds a secret) ---
    /// `submit_master_password_dialog` is in flight. While set, the confirm
    /// button, Cancel, `×`, Esc, the backdrop and every edit key are inert
    /// (pending guard against double-submit and close races); the 6 s timeout
    /// or a Host error / worker failure resolves it. Shared by every
    /// master-password sub-dialog kind.
    pub reset_pending: bool,
    /// When the in-flight master-dialog submit was dispatched (timeout anchor).
    pub reset_started: Option<Instant>,
    /// Inline failure for the last master-dialog attempt (6 s timeout or worker
    /// error). Cleared when a new attempt starts, when the dialog closes,
    /// or when the Host projects its own error id (which takes precedence).
    /// The wording is per-kind (`Reset failed: …` / `Removing failed: …`).
    pub reset_inline_error: Option<String>,
    /// `status.status_text` snapshot taken when the attempt began, so a stale
    /// worker error from a previous attempt is not mistaken for the new one.
    reset_status_anchor: Option<String>,
    /// Kind of the in-flight submit: selects the per-kind timeout / failure
    /// wording. Defaults to `Reset` when unset (only the support tests call
    /// `begin_reset_submit` without a kind).
    pending_master_kind: Option<MasterDialogKind>,
    // --- Phase 13: local masked field buffers for the master-password sub-dialog ---
    /// Current-password buffer (`change` / `remove` only). Never populated
    /// from the projection; masked on screen and redacted in `Debug`.
    pub master_dialog_current: String,
    /// New-password buffer (`set` / `change` only). Same secret handling.
    pub master_dialog_new: String,
    /// Confirm-password buffer (`set` / `change` only). Same secret handling.
    pub master_dialog_confirm: String,
    /// Caret + selection of each master-dialog field (char indices).
    pub master_dialog_current_caret: Caret,
    pub master_dialog_new_caret: Caret,
    pub master_dialog_confirm_caret: Caret,
    /// Focused field of the active kind (Tab / Shift+Tab / Up / Down / click).
    pub master_dialog_focus: MasterDialogField,
    /// When `Some`, a footer button of the master-password sub-dialog owns the
    /// visible focus ring instead of the field (`master_dialog_focus`).
    pub master_dialog_button: Option<MasterDialogButton>,
    /// Local validation error sentence (one of the Host's English sentences,
    /// localized on display). Cleared on any edit or on a new submit attempt.
    pub master_dialog_local_error: Option<String>,
    /// Kind the local buffers belong to. A changed kind (or a hidden dialog)
    /// clears every buffer and transient flag so no secret survives a close,
    /// a kind switch or a successful submit.
    master_dialog_identity: Option<MasterDialogKind>,
}

impl std::fmt::Debug for AuthDialogsState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let password = format!("[redacted; {} chars]", self.password_input.chars().count());
        let master = format!("[redacted; {} chars]", self.master_input.chars().count());
        let prompt_password = format!("[redacted; {} chars]", self.prompt_password.chars().count());
        let prompt_passphrase = format!(
            "[redacted; {} chars]",
            self.prompt_passphrase.chars().count()
        );
        let prompt_answers = format!("[redacted; {} answers]", self.prompt_answers.len());
        let master_dialog_current = format!(
            "[redacted; {} chars]",
            self.master_dialog_current.chars().count()
        );
        let master_dialog_new = format!(
            "[redacted; {} chars]",
            self.master_dialog_new.chars().count()
        );
        let master_dialog_confirm = format!(
            "[redacted; {} chars]",
            self.master_dialog_confirm.chars().count()
        );
        f.debug_struct("AuthDialogsState")
            .field("password_input", &password)
            .field("master_input", &master)
            .field("prompt_password", &prompt_password)
            .field("prompt_passphrase", &prompt_passphrase)
            .field("prompt_answers", &prompt_answers)
            .field("prompt_focus", &self.prompt_focus)
            .field("prompt_stop", &self.prompt_stop)
            .field("prompt_remember_focus", &self.prompt_remember_focus)
            .field("password_focus", &self.password_focus)
            .field("host_key_focus", &self.host_key_focus)
            .field("master_unlock_focus", &self.master_unlock_focus)
            .field("prompt_key_pick_in_flight", &self.prompt_key_pick_in_flight)
            .field("reset_pending", &self.reset_pending)
            .field("reset_started", &self.reset_started)
            .field("reset_inline_error", &self.reset_inline_error)
            .field("master_dialog_current", &master_dialog_current)
            .field("master_dialog_new", &master_dialog_new)
            .field("master_dialog_confirm", &master_dialog_confirm)
            .field("master_dialog_focus", &self.master_dialog_focus)
            .field("master_dialog_button", &self.master_dialog_button)
            .field("master_dialog_local_error", &self.master_dialog_local_error)
            .finish()
    }
}

impl AuthDialogsState {
    /// Clear local inputs when the corresponding Host prompt closes.
    ///
    /// The auth prompt buffers are cleared whenever `auth_prompt_visible` is
    /// false. While it stays visible the password / passphrase / answers
    /// survive retries (the Host keeps the prompt mounted and preserves the
    /// draft), and answers are re-initialized only for a new round. A prompt
    /// whose `host_text` identity changed without hiding first (another
    /// target replaced it) also starts from clean buffers.
    pub fn sync(&mut self, view: &AuthView) {
        self.sync_at(view, Instant::now());
    }

    /// [`Self::sync`] with an explicit clock (unit tests).
    pub fn sync_at(&mut self, view: &AuthView, now: Instant) {
        if !view.password_prompt_visible {
            self.password_input.clear();
            self.password_input_caret = Caret::default();
            self.password_focus = PasswordPromptFocus::Password;
        }
        if !view.host_key_prompt_visible {
            self.host_key_focus = HostKeyFocus::Cancel;
        }
        if !view.master_unlock_visible {
            self.master_input.clear();
            self.master_input_caret = Caret::default();
            self.master_unlock_focus = MasterUnlockFocus::Field;
        }
        self.sync_master_dialog(view, now);
        if !view.auth_prompt_visible {
            self.clear_auth_prompt();
            return;
        }
        if self.prompt_identity.as_deref() != Some(view.auth_prompt_host_text.as_str()) {
            self.prompt_password.clear();
            self.prompt_password_caret = Caret::default();
            self.prompt_passphrase.clear();
            self.prompt_passphrase_caret = Caret::default();
            self.prompt_answers.clear();
            self.prompt_answer_carets.clear();
            self.prompt_focus = 0;
            self.prompt_stop = AuthPromptStop::Field;
            self.prompt_remember_focus = false;
            self.prompt_round = None;
            self.prompt_identity = Some(view.auth_prompt_host_text.clone());
        }
        // The Remember row only exists on the Password body; switching to
        // another method (or hiding the method) drops its local focus flag.
        if selected_prompt_method(view) != Some(PromptMethod::Password) {
            self.prompt_remember_focus = false;
            if self.prompt_stop == AuthPromptStop::Remember {
                self.prompt_stop = AuthPromptStop::Field;
            }
        }
        // A real Host projects both secret fields as empty strings (it owns
        // them as plain values, not echoed drafts). Seed an empty local
        // buffer when a projection does carry a draft so it is never lost;
        // once the user has typed, the local buffer stays authoritative.
        if self.prompt_password.is_empty() && !view.auth_prompt_password_text.is_empty() {
            self.prompt_password = view.auth_prompt_password_text.clone();
            self.prompt_password_caret = Caret::end_of(&self.prompt_password);
        }
        if self.prompt_passphrase.is_empty() && !view.auth_prompt_passphrase_text.is_empty() {
            self.prompt_passphrase = view.auth_prompt_passphrase_text.clone();
            self.prompt_passphrase_caret = Caret::end_of(&self.prompt_passphrase);
        }
        match prompt_round_key(view) {
            Some(key) if self.prompt_round.as_ref() != Some(&key) => {
                self.prompt_answers = view
                    .auth_prompt_challenge_prompts
                    .iter()
                    .map(|question| question.answer.clone())
                    .collect();
                self.prompt_answer_carets = self
                    .prompt_answers
                    .iter()
                    .map(|answer| Caret::end_of(answer))
                    .collect();
                self.prompt_focus = 0;
                if matches!(self.prompt_stop, AuthPromptStop::Answer(_)) {
                    self.prompt_stop = AuthPromptStop::Answer(0);
                }
                self.prompt_round = Some(key);
            }
            Some(_) => {
                // Same round: keep the local answers. The Host echoes
                // `challenge_prompts[].answer` on every projection; an older
                // echo arriving after a fast keystroke must not roll the
                // local buffer back (same race as Quick Connect).
            }
            None => {
                self.prompt_answers.clear();
                self.prompt_answer_carets.clear();
                self.prompt_round = None;
                self.prompt_focus = 0;
                if matches!(self.prompt_stop, AuthPromptStop::Answer(_)) {
                    self.prompt_stop = AuthPromptStop::Field;
                }
            }
        }
    }

    /// Resolve the master-password sub-dialog's local buffers and transient
    /// state from the Host projection.
    ///
    /// * Hidden dialog or unrecognized kind — clear the field buffers, focus,
    ///   local validation error and every pending/timeout flag (cancel or
    ///   success). The unlock modal's local buffer is governed separately by
    ///   `master_unlock_visible`, so closing a reset leaves it intact for the
    ///   still-visible unlock card while a successful reset (unlock hidden)
    ///   clears it.
    /// * A different recognized kind — the fields belong to the old dialog:
    ///   clear the buffers and transient flags and focus the new kind's first
    ///   field. Nothing typed for a previous `set`/`change`/`remove` survives.
    /// * Still-visible same kind with a non-empty Host error id — that error
    ///   answers the in-flight submit (clears pending) and is shown instead of
    ///   the local failure; the typed buffers are kept so the user can fix them.
    /// * Otherwise — observe the 6 s timeout.
    fn sync_master_dialog(&mut self, view: &AuthView, now: Instant) {
        let Some(kind) = master_dialog_kind(view) else {
            self.clear_master_dialog_all();
            return;
        };
        if self.master_dialog_identity != Some(kind) {
            self.clear_master_dialog_fields();
            self.clear_reset_transient();
            self.master_dialog_identity = Some(kind);
            self.master_dialog_focus = first_master_dialog_field(kind);
            // A fieldless dialog (reset) starts on the safe Cancel button;
            // every dialog with fields starts on its first field.
            self.master_dialog_button = if master_dialog_fields(kind).is_empty() {
                Some(MasterDialogButton::Cancel)
            } else {
                None
            };
        }
        if !view.master_dialog_error_text.trim().is_empty() {
            self.reset_pending = false;
            self.reset_started = None;
            self.reset_inline_error = None;
            self.reset_status_anchor = None;
            self.pending_master_kind = None;
            return;
        }
        self.observe_reset_timeout(now);
    }

    /// Drop the local field buffers, focus, validation error and kind identity
    /// of the master-password sub-dialog (never touches the unlock buffer).
    fn clear_master_dialog_fields(&mut self) {
        self.master_dialog_current.clear();
        self.master_dialog_new.clear();
        self.master_dialog_confirm.clear();
        self.master_dialog_current_caret = Caret::default();
        self.master_dialog_new_caret = Caret::default();
        self.master_dialog_confirm_caret = Caret::default();
        self.master_dialog_focus = MasterDialogField::Current;
        self.master_dialog_button = None;
        self.master_dialog_local_error = None;
        self.master_dialog_identity = None;
    }

    /// Drop both the local field buffers and the submit state.
    fn clear_master_dialog_all(&mut self) {
        self.clear_master_dialog_fields();
        self.clear_reset_transient();
    }

    /// Drop every master-dialog submit transient flag (pending, timeout anchor,
    /// inline failure, kind and status baseline).
    fn clear_reset_transient(&mut self) {
        self.reset_pending = false;
        self.reset_started = None;
        self.reset_inline_error = None;
        self.reset_status_anchor = None;
        self.pending_master_kind = None;
    }

    /// Record that `submit_master_password_dialog` is now in flight for
    /// `kind`. Does nothing when an earlier submit is still pending, so a
    /// double click / repeated dispatch can never queue a second call.
    fn begin_master_submit(&mut self, kind: MasterDialogKind, now: Instant, status_text: &str) {
        if self.reset_pending {
            return;
        }
        self.reset_pending = true;
        self.reset_started = Some(now);
        self.reset_inline_error = None;
        self.reset_status_anchor = Some(status_text.trim().to_owned());
        self.pending_master_kind = Some(kind);
        self.master_dialog_local_error = None;
    }

    /// Record that a `submit_master_password_dialog` is in flight. Kept for
    /// the existing reset helpers/tests; it defaults the pending kind to
    /// [`MasterDialogKind::Reset`].
    pub fn begin_reset_submit(&mut self, now: Instant, status_text: &str) {
        self.begin_master_submit(MasterDialogKind::Reset, now, status_text);
    }

    /// Kind of the in-flight submit (Reset when a test set `reset_pending`
    /// directly without recording one).
    fn pending_master_kind(&self) -> MasterDialogKind {
        self.pending_master_kind.unwrap_or(MasterDialogKind::Reset)
    }

    /// Drop an in-flight master-dialog submit that did not resolve within
    /// [`RESET_SUBMIT_TIMEOUT`] and show the kind-specific inline failure. The
    /// card stays open; nothing is assumed saved/removed/reset and the user may
    /// retry or cancel.
    pub fn observe_reset_timeout(&mut self, now: Instant) {
        if !self.reset_pending {
            return;
        }
        let expired = self
            .reset_started
            .is_some_and(|started| now.saturating_duration_since(started) >= RESET_SUBMIT_TIMEOUT);
        if expired {
            let kind = self.pending_master_kind();
            self.reset_pending = false;
            self.reset_started = None;
            self.reset_inline_error = Some(kind.timeout_message().to_owned());
            self.reset_status_anchor = None;
            self.pending_master_kind = None;
        }
    }

    /// Resolve an in-flight master-dialog submit from the worker's failure
    /// status (`"submit_master_password_dialog: <detail>"`). A status equal to
    /// the snapshot captured when this attempt began is stale (e.g. the previous
    /// attempt's identical error) and is ignored; any other status with the
    /// same method prefix clears pending and shows an inline failure worded for
    /// the pending kind. Success closes the dialog through the Host projection
    /// instead.
    pub fn observe_reset_status(&mut self, status_text: &str) {
        if !self.reset_pending {
            return;
        }
        let trimmed = status_text.trim();
        if self.reset_status_anchor.as_deref() == Some(trimmed) {
            return;
        }
        let Some(rest) = trimmed.strip_prefix(RESET_SUBMIT_METHOD) else {
            return;
        };
        let Some(detail) = rest.strip_prefix(':') else {
            return;
        };
        let detail = detail.trim();
        let kind = self.pending_master_kind();
        self.reset_pending = false;
        self.reset_started = None;
        self.reset_status_anchor = None;
        self.pending_master_kind = None;
        self.reset_inline_error = Some(if detail.is_empty() {
            kind.timeout_message().to_owned()
        } else {
            format!("{}{detail}", kind.failed_prefix())
        });
    }

    // --- Phase 13: master-password sub-dialog local field editing -----------

    /// Raw text of a master-dialog field. Callers must mask it before
    /// rendering; only the full-buffer Host sync and local validation read it.
    pub fn master_dialog_text(&self, field: MasterDialogField) -> &str {
        match field {
            MasterDialogField::Current => &self.master_dialog_current,
            MasterDialogField::New => &self.master_dialog_new,
            MasterDialogField::Confirm => &self.master_dialog_confirm,
        }
    }

    /// Focused field snapped to the kind's visible field list (a stale focus
    /// never edits a hidden field). `Reset` has no fields and reports the
    /// neutral default, which the caller must not edit.
    fn focused_master_field(&self, kind: MasterDialogKind) -> MasterDialogField {
        let fields = master_dialog_fields(kind);
        if fields.contains(&self.master_dialog_focus) {
            self.master_dialog_focus
        } else {
            first_master_dialog_field(kind)
        }
    }

    /// Caret + selection of one master-dialog field (char indices; masked
    /// fields use one bullet per buffer scalar).
    #[must_use]
    pub fn master_dialog_caret(&self, field: MasterDialogField) -> Caret {
        match field {
            MasterDialogField::Current => self.master_dialog_current_caret,
            MasterDialogField::New => self.master_dialog_new_caret,
            MasterDialogField::Confirm => self.master_dialog_confirm_caret,
        }
    }

    fn master_dialog_parts_mut(&mut self, field: MasterDialogField) -> (&mut String, &mut Caret) {
        match field {
            MasterDialogField::Current => (
                &mut self.master_dialog_current,
                &mut self.master_dialog_current_caret,
            ),
            MasterDialogField::New => (
                &mut self.master_dialog_new,
                &mut self.master_dialog_new_caret,
            ),
            MasterDialogField::Confirm => (
                &mut self.master_dialog_confirm,
                &mut self.master_dialog_confirm_caret,
            ),
        }
    }

    /// Editing cleared the local validation error and any stale timeout /
    /// worker inline failure.
    fn note_master_dialog_edit(&mut self) {
        self.master_dialog_local_error = None;
        self.reset_inline_error = None;
    }

    /// Append filtered single-line text at the focused field's caret of
    /// `kind`. Returns the edited field and its new full value when the buffer
    /// changed, so the caller can dispatch `update_master_password_field`.
    /// No-op for `reset` (no fields) and while a submit is in flight.
    fn append_master_dialog_text(
        &mut self,
        kind: MasterDialogKind,
        text: &str,
    ) -> Option<(MasterDialogField, String)> {
        if self.reset_pending || master_dialog_fields(kind).is_empty() {
            return None;
        }
        let filtered = filter_single_line_input(text);
        if filtered.is_empty() {
            return None;
        }
        let field = self.focused_master_field(kind);
        self.master_dialog_focus = field;
        let (buffer, caret) = self.master_dialog_parts_mut(field);
        if !text_edit::insert(buffer, caret, &filtered) {
            return None;
        }
        let value = buffer.clone();
        self.note_master_dialog_edit();
        Some((field, value))
    }

    /// Backspace in the focused field of `kind`: remove the selection, or the
    /// character before the caret. Same return contract as
    /// [`Self::append_master_dialog_text`].
    fn backspace_master_dialog_text(
        &mut self,
        kind: MasterDialogKind,
    ) -> Option<(MasterDialogField, String)> {
        if self.reset_pending || master_dialog_fields(kind).is_empty() {
            return None;
        }
        let field = self.focused_master_field(kind);
        self.master_dialog_focus = field;
        let (buffer, caret) = self.master_dialog_parts_mut(field);
        if !text_edit::backspace(buffer, caret) {
            return None;
        }
        let value = buffer.clone();
        self.note_master_dialog_edit();
        Some((field, value))
    }

    /// Delete forward in the focused field of `kind`. Same return contract as
    /// [`Self::append_master_dialog_text`].
    fn delete_master_dialog_text(
        &mut self,
        kind: MasterDialogKind,
    ) -> Option<(MasterDialogField, String)> {
        if self.reset_pending || master_dialog_fields(kind).is_empty() {
            return None;
        }
        let field = self.focused_master_field(kind);
        self.master_dialog_focus = field;
        let (buffer, caret) = self.master_dialog_parts_mut(field);
        if !text_edit::delete(buffer, caret) {
            return None;
        }
        let value = buffer.clone();
        self.note_master_dialog_edit();
        Some((field, value))
    }

    /// Move the focused field's caret (local only; no Host call).
    fn move_master_dialog_caret(
        &mut self,
        kind: MasterDialogKind,
        motion: Motion,
        extend: bool,
    ) -> bool {
        if self.reset_pending || master_dialog_fields(kind).is_empty() {
            return false;
        }
        let field = self.focused_master_field(kind);
        self.master_dialog_focus = field;
        let (buffer, caret) = self.master_dialog_parts_mut(field);
        text_edit::move_caret(buffer, caret, motion, extend)
    }

    /// Select all text in the focused field of `kind` (Ctrl+A, local only).
    fn select_all_master_dialog(&mut self, kind: MasterDialogKind) -> bool {
        if self.reset_pending || master_dialog_fields(kind).is_empty() {
            return false;
        }
        let field = self.focused_master_field(kind);
        let (buffer, caret) = self.master_dialog_parts_mut(field);
        text_edit::select_all(buffer, caret)
    }

    /// Drop every multi-method prompt buffer and its bookkeeping.
    fn clear_auth_prompt(&mut self) {
        self.prompt_password.clear();
        self.prompt_password_caret = Caret::default();
        self.prompt_passphrase.clear();
        self.prompt_passphrase_caret = Caret::default();
        self.prompt_answers.clear();
        self.prompt_answer_carets.clear();
        self.prompt_focus = 0;
        self.prompt_stop = AuthPromptStop::Field;
        self.prompt_remember_focus = false;
        self.prompt_round = None;
        self.prompt_identity = None;
    }

    /// Caret of keyboard-interactive answer `index` for painting. Missing
    /// entries (Host-seeded drafts / tests that set answers directly) fall back
    /// to the end of the answer; the caret is clamped to `answer` by the paint
    /// helper, so a stale caret can never panic.
    #[must_use]
    pub fn prompt_answer_caret(&self, index: usize, answer: &str) -> Caret {
        self.prompt_answer_carets
            .get(index)
            .copied()
            .unwrap_or_else(|| Caret::end_of(answer))
    }
}

// ---------------------------------------------------------------------------
// Pure logic (unit-tested below; no GPUI types involved)
// ---------------------------------------------------------------------------

/// Which authentication modal currently owns the keyboard and the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AuthModal {
    Password,
    HostKey,
    MasterUnlock,
    /// Phase 6 multi-method prompt (`auth_prompt_*`).
    AuthPrompt,
    /// Phase 12/13 master-password sub-dialog (`settings_master_password_dialog_*`)
    /// for every recognized Host kind (`set` / `change` / `remove` / `reset`).
    MasterDialog,
}

/// The single active modal for a Host projection. Render and key routing both
/// use this, so they can never disagree about which prompt the user is typing
/// into. Priority: master-password sub-dialog (any recognized kind) > master
/// unlock > host key > password prompt > auth prompt. A hidden dialog or an
/// unrecognized kind is ignored and never becomes active here.
fn active_auth_modal(view: &AuthView) -> Option<AuthModal> {
    if master_dialog_kind(view).is_some() {
        Some(AuthModal::MasterDialog)
    } else if view.master_unlock_visible {
        Some(AuthModal::MasterUnlock)
    } else if view.host_key_prompt_visible {
        Some(AuthModal::HostKey)
    } else if view.password_prompt_visible {
        Some(AuthModal::Password)
    } else if view.auth_prompt_visible {
        Some(AuthModal::AuthPrompt)
    } else {
        None
    }
}

/// Host key prompt mode derived from `host_key_prompt_mode_text`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HostKeyKind {
    FirstTrust,
    Changed,
    /// Empty or unrecognized mode text: fall back to a neutral, safe prompt.
    Unknown,
}

impl HostKeyKind {
    fn from_mode_text(mode: &str) -> Self {
        match mode.trim().to_ascii_lowercase().as_str() {
            "first-trust" => Self::FirstTrust,
            "changed" => Self::Changed,
            _ => Self::Unknown,
        }
    }

    fn is_changed(self) -> bool {
        self == Self::Changed
    }

    /// Card title, driven by the Host mode text.
    fn title(self) -> &'static str {
        match self {
            Self::FirstTrust => "First-time host key",
            Self::Changed => "Host key changed",
            Self::Unknown => "Host Key Confirmation",
        }
    }

    /// One-line lead under the title; mirrors the Slint HostKeyDialog wording.
    /// The English-only form is kept for the unit tests; the view renders the
    /// localized [`host_key_lead_label`] sentence.
    #[cfg_attr(not(test), allow(dead_code))]
    fn lead(self, target: &str) -> String {
        let target = target.trim();
        match self {
            Self::FirstTrust if !target.is_empty() => {
                format!("First-time host key for {target}.")
            }
            Self::FirstTrust => "First-time host key.".to_owned(),
            Self::Changed if !target.is_empty() => format!("Host key changed for {target}."),
            Self::Changed => "Host key changed.".to_owned(),
            Self::Unknown => "Verify the host key before continuing.".to_owned(),
        }
    }
}

/// Text for the "changed" MITM warning banner (Slint `WinInfoBar` wording).
const HOST_KEY_CHANGED_WARNING: &str = "Key mismatch: possible man-in-the-middle attack. Only Replace and Trust if you verified the new key elsewhere; it overwrites the stored key.";

/// Localized one-line lead under the host-key title. Mirrors
/// [`HostKeyKind::lead`] but renders the user-facing Chinese sentence via the
/// catalog templates (`{0}` is the Host-projected target text, kept verbatim).
fn host_key_lead_label(kind: HostKeyKind, target: &str) -> String {
    let target = target.trim();
    match kind {
        HostKeyKind::FirstTrust if !target.is_empty() => {
            auth_fmt("First-time host key for {0}.", &[target])
        }
        HostKeyKind::FirstTrust => auth_tr("First-time host key.").to_owned(),
        HostKeyKind::Changed if !target.is_empty() => {
            auth_fmt("Host key changed for {0}.", &[target])
        }
        HostKeyKind::Changed => auth_tr("Host key changed.").to_owned(),
        HostKeyKind::Unknown => auth_tr("Verify the host key before continuing.").to_owned(),
    }
}

/// Localized body of the Host-composed host-key prompt. The Host sentence is
/// built from the same projected fields as the verification rows; in zh-CN
/// rebuild it from those rows so no English sentence leaks into the dialog or
/// the Copy Details payload. Missing structured fields keep the Host text.
fn host_key_prompt_display(view: &AuthView) -> String {
    let raw = view.host_key_prompt_text.trim();
    if i18n::is_english() || raw.is_empty() {
        return raw.to_owned();
    }
    let rows = host_key_details_rows(view);
    if rows.is_empty() {
        return raw.to_owned();
    }
    let kind = HostKeyKind::from_mode_text(&view.host_key_prompt_mode_text);
    let mut lines = vec![host_key_lead_label(kind, &view.host_key_prompt_target_text)];
    for (label, value) in rows {
        // The target is already in the lead sentence above.
        if label == "Target" {
            continue;
        }
        lines.push(format!("{}：{}", auth_tr(label), value));
    }
    let choice = if kind.is_changed() {
        "Choose Trust Once or Replace and Trust."
    } else {
        "Choose Trust Once or Trust and Save."
    };
    lines.push(i18n::t(choice).to_owned());
    lines.join("\n")
}

/// Map the Host's stable master-password unlock error id to the sentence shown
/// inline. `wrong-current` / `not-set` are the ids the unlock flow emits; the
/// other known master-password ids are mapped for completeness; any other
/// non-empty text is shown as-is so a Host-provided message is never dropped.
fn master_unlock_error_text(error_id: &str) -> Option<&str> {
    let id = error_id.trim();
    if id.is_empty() {
        return None;
    }
    Some(match id {
        "wrong-current" => "Incorrect master password. Try again.",
        "not-set" => "No master password is set.",
        "too-short" => "Use at least 8 characters.",
        "mismatch" => "The passwords do not match.",
        "current-required" => "Enter the current master password.",
        other => other,
    })
}

/// Map the Host's master-password sub-dialog error id
/// (`settings_master_password_dialog_error_text`) to the sentence shown inline
/// on the active master-password sub-dialog. Mirrors the Slint
/// `TextFormats.master-password-error(kind)` mapping; any other non-empty
/// value is passed through unchanged so a Host message is never dropped.
fn master_dialog_error_text(error_id: &str) -> Option<&str> {
    let id = error_id.trim();
    if id.is_empty() {
        return None;
    }
    Some(match id {
        "wrong-current" => "Incorrect password.",
        "not-set" => "No master password is set.",
        "too-short" => "Use at least 8 characters.",
        "mismatch" => "The passwords do not match.",
        "current-required" => "Enter the current master password.",
        other => other,
    })
}

/// Localized display text for the known master-password error sentences.
/// Unknown Host-provided text is returned unchanged (never dropped).
fn master_unlock_error_display(text: &str) -> String {
    match text {
        "Incorrect master password. Try again." => {
            auth_tr("Incorrect master password. Try again.").to_owned()
        }
        "Incorrect password." => auth_tr("Incorrect password.").to_owned(),
        "No master password is set." => auth_tr("No master password is set.").to_owned(),
        "Use at least 8 characters." => auth_tr("Use at least 8 characters.").to_owned(),
        "The passwords do not match." => auth_tr("The passwords do not match.").to_owned(),
        "Enter the current master password." => {
            auth_tr("Enter the current master password.").to_owned()
        }
        other => other.to_owned(),
    }
}

/// Localized display text for a master-dialog local inline failure (6 s
/// timeout or worker error) of `kind`. Unknown detail is kept verbatim.
fn master_inline_error_display(kind: MasterDialogKind, error: &str) -> String {
    if error == kind.timeout_message() {
        auth_tr(kind.timeout_message()).to_owned()
    } else if let Some(detail) = error.strip_prefix(kind.failed_prefix()) {
        auth_fmt(kind.failed_template(), &[detail])
    } else {
        error.to_owned()
    }
}

/// Localized display text for the reset confirmation's local inline failure
/// (6 s timeout or worker error). Unknown Host detail is kept verbatim.
#[cfg(test)]
fn reset_inline_error_display(error: &str) -> String {
    master_inline_error_display(MasterDialogKind::Reset, error)
}

/// Inline error shown on the active master-password sub-dialog. A Host-projected
/// error id wins (mapped through [`master_dialog_error_text`] and localized);
/// then the local validation sentence; otherwise the local timeout / worker
/// failure. `None` when clean or when no recognized kind is projected.
fn master_dialog_error_display(view: &AuthView, state: &AuthDialogsState) -> Option<String> {
    let kind = master_dialog_kind(view)?;
    if let Some(host) = master_dialog_error_text(&view.master_dialog_error_text) {
        return Some(master_unlock_error_display(host));
    }
    if let Some(local) = state.master_dialog_local_error.as_deref() {
        return Some(master_unlock_error_display(local));
    }
    state
        .reset_inline_error
        .as_deref()
        .map(|error| master_inline_error_display(kind, error))
}

/// Reset-specific alias kept for the existing reset tests/helpers.
#[cfg(test)]
fn reset_error_display(view: &AuthView, state: &AuthDialogsState) -> Option<String> {
    if !reset_dialog_visible(view) {
        return None;
    }
    master_dialog_error_display(view, state)
}

/// Render a secret as one bullet per character — never the plaintext.
fn masked_password(input: &str) -> String {
    input.chars().map(|_| '•').collect()
}

/// Filter text for a single-line secret field: keep printable characters
/// (including spaces and non-ASCII), drop control characters such as the
/// `\r` / `\n` / `\t` a pasted block may carry.
fn filter_single_line_input(text: &str) -> String {
    text.chars().filter(|ch| !ch.is_control()).collect()
}

fn host_ui_call(method: &'static str, args: Vec<HostArg>) -> ShellAction {
    ShellAction::HostUiCall { method, args }
}

/// Esc / scrim / header close for each modal. All three hide the prompt only
/// through the Host (which owns the prompt state and publishes the next
/// projection); nothing is hidden optimistically.
fn cancel_auth_action(modal: AuthModal) -> ShellAction {
    match modal {
        AuthModal::Password => host_ui_call("cancel_password_prompt", vec![]),
        AuthModal::HostKey => host_ui_call("cancel_host_key_prompt", vec![]),
        AuthModal::MasterUnlock => host_ui_call("dismiss_master_password_unlock", vec![]),
        AuthModal::AuthPrompt => host_ui_call("cancel_auth_prompt", vec![]),
        AuthModal::MasterDialog => close_master_reset_action(),
    }
}

/// `submit_password([text])` — the Host rejects an empty password, and the
/// Connect button / Enter are disabled for an empty buffer, so no call is
/// made then. The input is sent verbatim (the Host test
/// `submit_password_keeps_surrounding_whitespace` shows whitespace is part of
/// a password; the view must not trim it).
fn submit_password_action(input: &str) -> Option<ShellAction> {
    if input.is_empty() {
        None
    } else {
        Some(host_ui_call(
            "submit_password",
            vec![HostArg::Str(input.to_owned())],
        ))
    }
}

/// `update_master_password_unlock_password([text])` — the full current buffer
/// is sent on every change; the Host stores it as its unlock field value and
/// clears the inline error. Sending the whole value (not per-key deltas) keeps
/// the Host's copy exact even when projections lag behind fast typing.
fn update_master_password_action(input: &str) -> ShellAction {
    host_ui_call(
        "update_master_password_unlock_password",
        vec![HostArg::Str(input.to_owned())],
    )
}

fn submit_master_unlock_action() -> ShellAction {
    host_ui_call("submit_master_password_unlock", vec![])
}

/// `forgot_master_password([])` — opens the Host reset sub-dialog. The reset
/// confirmation appears only once the Host projects it (`dialog_visible` +
/// `kind_text == "reset"`); nothing is shown optimistically.
fn forgot_master_password_action() -> ShellAction {
    host_ui_call("forgot_master_password", vec![])
}

/// `submit_master_password_dialog([])` — confirms the open master-password
/// sub-dialog. Emitted at most once per pending attempt. For the destructive
/// `remove` / `reset` kinds it is only ever emitted from their explicit red
/// button click (never from Enter).
fn submit_master_reset_action() -> ShellAction {
    host_ui_call("submit_master_password_dialog", vec![])
}

/// `close_master_password_dialog([])` — cancels the open master-password
/// sub-dialog only, leaving whatever the Host still projects underneath (the
/// unlock modal for Forgot→Reset, or Settings).
fn close_master_reset_action() -> ShellAction {
    host_ui_call("close_master_password_dialog", vec![])
}

/// `update_master_password_field([field, value])` with the field id (`current`
/// / `new` / `confirm`) and the complete local buffer. Sent on every accepted
/// edit and re-sent for every visible field before a submit so the Host draft
/// matches the masked text exactly.
fn update_master_dialog_field_action(field: MasterDialogField, value: &str) -> ShellAction {
    host_ui_call(
        "update_master_password_field",
        vec![
            HostArg::Str(field.host_id().to_owned()),
            HostArg::Str(value.to_owned()),
        ],
    )
}

/// Local validation mirroring `MasterPasswordDraft::validate` for the checks
/// the Shell can know without the stored verifier:
///
/// * `change` / `remove` with an empty Current -> `current-required`;
/// * `set` / `change` New shorter than 8 Unicode scalar values (counted, never
///   trimmed: the Host's `is_acceptable_new_password` rule) -> `too-short`;
/// * `set` / `change` New != Confirm (exact, never trimmed) -> `mismatch`.
///
/// `wrong-current` and `not-set` need the Host verifier and are only ever
/// projected by the Host in `settings_master_password_dialog_error_text`.
/// `reset` has no fields and always passes.
fn master_dialog_validation_error(
    kind: MasterDialogKind,
    current: &str,
    new: &str,
    confirm: &str,
) -> Option<&'static str> {
    if kind.needs_current() && current.is_empty() {
        return Some("Enter the current master password.");
    }
    if kind.needs_new() {
        if new.chars().count() < 8 {
            return Some("Use at least 8 characters.");
        }
        if new != confirm {
            return Some("The passwords do not match.");
        }
    }
    None
}

/// Complete Host call sequence for confirming the open non-reset
/// master-password sub-dialog. Empty unless the Host projects exactly `kind`
/// and no submit is in flight.
///
/// * A local validation failure stores its sentence in
///   `master_dialog_local_error` (clears any stale inline failure) and emits
///   **no** Host call.
/// * Otherwise every visible field is re-synced with its full local buffer in
///   field order (`update_master_password_field`), the pending marker is
///   recorded, and the single `submit_master_password_dialog` call is returned
///   last. `reset` delegates to [`reset_confirm_actions`] (no fields, no sync).
fn master_dialog_submit_actions(
    kind: MasterDialogKind,
    view: &AuthView,
    state: &mut AuthDialogsState,
    now: Instant,
    status_text: &str,
) -> Vec<ShellAction> {
    if master_dialog_kind(view) != Some(kind) || state.reset_pending {
        return Vec::new();
    }
    if kind == MasterDialogKind::Reset {
        return reset_confirm_actions(view, state, now, status_text);
    }
    let current = state.master_dialog_current.as_str();
    let new = state.master_dialog_new.as_str();
    let confirm = state.master_dialog_confirm.as_str();
    if let Some(error) = master_dialog_validation_error(kind, current, new, confirm) {
        state.master_dialog_local_error = Some(error.to_owned());
        state.reset_inline_error = None;
        return Vec::new();
    }
    let mut actions: Vec<ShellAction> = master_dialog_fields(kind)
        .iter()
        .map(|field| update_master_dialog_field_action(*field, state.master_dialog_text(*field)))
        .collect();
    state.begin_master_submit(kind, now, status_text);
    actions.push(submit_master_reset_action());
    actions
}

/// Enter / Return on the master-password sub-dialog.
///
/// * `set` / `change` are non-destructive: Enter runs the same local
///   validation + full field sync + single submit as the primary button.
/// * **`remove` / `reset` are destructive: Enter never confirms them** — empty,
///   no pending marker, no Host call. Only their explicit red button can
///   submit.
/// * A hidden / unrecognized kind or an in-flight submit yields nothing.
fn master_dialog_enter_actions(
    view: &AuthView,
    state: &mut AuthDialogsState,
    now: Instant,
    status_text: &str,
) -> Vec<ShellAction> {
    let Some(kind) = master_dialog_kind(view) else {
        return Vec::new();
    };
    if kind.is_destructive() {
        return Vec::new();
    }
    master_dialog_submit_actions(kind, view, state, now, status_text)
}

fn trust_host_key_once_action() -> ShellAction {
    host_ui_call("trust_host_key_once", vec![])
}

fn trust_host_key_and_save_action() -> ShellAction {
    host_ui_call("trust_host_key_and_save", vec![])
}

/// Which host-key actions a mode offers. Mirrors the Slint `HostKeyDialog`
/// footer:
///
/// * `first-trust`: `Cancel Connection` + `Trust Once` + `Trust and Save`
///   (primary/accent);
/// * `changed`: `Cancel Connection` + `Copy Details` + `Replace and Trust`
///   (critical) — **no `Trust Once`**: a changed key is a security event and
///   the only trust path is the deliberate, destructive replace.
///
/// An empty/unrecognized mode falls back to the non-destructive first-trust
/// actions so a projection gap can never expose the destructive button alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct HostKeyActions {
    trust_once: bool,
    copy_details: bool,
    save_label: &'static str,
    save_is_critical: bool,
}

fn host_key_actions(kind: HostKeyKind) -> HostKeyActions {
    if kind.is_changed() {
        HostKeyActions {
            trust_once: false,
            copy_details: true,
            save_label: "Replace and Trust",
            save_is_critical: true,
        }
    } else {
        HostKeyActions {
            trust_once: true,
            copy_details: false,
            save_label: "Trust and Save",
            save_is_critical: false,
        }
    }
}

// ---------------------------------------------------------------------------
// Keyboard focus chains (Stage F / task-10)
//
// Every simple auth card keeps a small focus enum whose order is the visual
// Tab order. Buttons are real Tab stops with a visible focus ring; Enter /
// Space only activate the stop that currently owns the ring. The safe action
// is always the default (a field, or Cancel Connection / Cancel), never a
// trust or destructive button.
// ---------------------------------------------------------------------------

/// Tab stops of the simple password prompt: the masked field is the default,
/// then Cancel and Connect in visual order. Connect is skipped while the
/// buffer is empty (the button is disabled).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PasswordPromptFocus {
    #[default]
    Password,
    Cancel,
    Connect,
}

pub const PASSWORD_PROMPT_FOCUS_ORDER: [PasswordPromptFocus; 3] = [
    PasswordPromptFocus::Password,
    PasswordPromptFocus::Cancel,
    PasswordPromptFocus::Connect,
];

pub fn password_prompt_focus_step(
    current: PasswordPromptFocus,
    forward: bool,
    can_connect: bool,
) -> PasswordPromptFocus {
    let len = PASSWORD_PROMPT_FOCUS_ORDER.len();
    let mut index = PASSWORD_PROMPT_FOCUS_ORDER
        .iter()
        .position(|stop| *stop == current)
        .unwrap_or(0);
    for _ in 0..len {
        index = if forward {
            (index + 1) % len
        } else {
            (index + len - 1) % len
        };
        let candidate = PASSWORD_PROMPT_FOCUS_ORDER[index];
        if can_connect || candidate != PasswordPromptFocus::Connect {
            return candidate;
        }
    }
    PasswordPromptFocus::Password
}

/// What Enter / Space does on the focused password-prompt stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasswordPromptActivation {
    None,
    Submit,
    Cancel,
}

pub fn password_prompt_activation(
    focus: PasswordPromptFocus,
    can_connect: bool,
) -> PasswordPromptActivation {
    match focus {
        PasswordPromptFocus::Password => {
            if can_connect {
                PasswordPromptActivation::Submit
            } else {
                PasswordPromptActivation::None
            }
        }
        PasswordPromptFocus::Cancel => PasswordPromptActivation::Cancel,
        PasswordPromptFocus::Connect => {
            if can_connect {
                PasswordPromptActivation::Submit
            } else {
                PasswordPromptActivation::None
            }
        }
    }
}

/// Tab stops of the host-key verification prompt. The safe Cancel Connection
/// action is the default; the trust actions are only reachable after an
/// explicit Tab. `changed` offers Copy Details + Replace and Trust, first
/// trust offers Trust Once + Trust and Save.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HostKeyFocus {
    #[default]
    Cancel,
    TrustOnce,
    CopyDetails,
    TrustSave,
}

fn host_key_focus_order(actions: &HostKeyActions) -> Vec<HostKeyFocus> {
    let mut stops = vec![HostKeyFocus::Cancel];
    if actions.trust_once {
        stops.push(HostKeyFocus::TrustOnce);
    }
    if actions.copy_details {
        stops.push(HostKeyFocus::CopyDetails);
    }
    stops.push(HostKeyFocus::TrustSave);
    stops
}

fn host_key_focus_step(
    current: HostKeyFocus,
    forward: bool,
    actions: &HostKeyActions,
) -> HostKeyFocus {
    let stops = host_key_focus_order(actions);
    let index = stops.iter().position(|stop| *stop == current).unwrap_or(0);
    let len = stops.len();
    if len == 0 {
        return HostKeyFocus::Cancel;
    }
    stops[if forward {
        (index + 1) % len
    } else {
        (index + len - 1) % len
    }]
}

/// What Enter / Space does on the focused host-key stop. Trust actions are
/// only produced by the stop that offers them; a stale focus on an action the
/// current mode no longer shows is inert.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostKeyActivation {
    None,
    Cancel,
    TrustOnce,
    CopyDetails,
    TrustSave,
}

fn host_key_activation(focus: HostKeyFocus, actions: &HostKeyActions) -> HostKeyActivation {
    match focus {
        HostKeyFocus::Cancel => HostKeyActivation::Cancel,
        HostKeyFocus::TrustOnce if actions.trust_once => HostKeyActivation::TrustOnce,
        HostKeyFocus::CopyDetails if actions.copy_details => HostKeyActivation::CopyDetails,
        HostKeyFocus::TrustSave => HostKeyActivation::TrustSave,
        _ => HostKeyActivation::None,
    }
}

/// Tab stops of the master-password unlock card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MasterUnlockFocus {
    #[default]
    Field,
    Forgot,
    Quit,
    Unlock,
}

pub const MASTER_UNLOCK_FOCUS_ORDER: [MasterUnlockFocus; 4] = [
    MasterUnlockFocus::Field,
    MasterUnlockFocus::Forgot,
    MasterUnlockFocus::Quit,
    MasterUnlockFocus::Unlock,
];

pub fn master_unlock_focus_step(current: MasterUnlockFocus, forward: bool) -> MasterUnlockFocus {
    let len = MASTER_UNLOCK_FOCUS_ORDER.len();
    let index = MASTER_UNLOCK_FOCUS_ORDER
        .iter()
        .position(|stop| *stop == current)
        .unwrap_or(0);
    MASTER_UNLOCK_FOCUS_ORDER[if forward {
        (index + 1) % len
    } else {
        (index + len - 1) % len
    }]
}

/// What Enter / Space does on the focused master-unlock stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MasterUnlockActivation {
    Submit,
    Forgot,
    Quit,
}

pub fn master_unlock_activation(focus: MasterUnlockFocus) -> MasterUnlockActivation {
    match focus {
        MasterUnlockFocus::Field | MasterUnlockFocus::Unlock => MasterUnlockActivation::Submit,
        MasterUnlockFocus::Forgot => MasterUnlockActivation::Forgot,
        MasterUnlockFocus::Quit => MasterUnlockActivation::Quit,
    }
}

/// The two footer buttons of the master-password sub-dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MasterDialogButton {
    #[default]
    Cancel,
    Primary,
}

/// One Tab stop of the master-password sub-dialog: its masked fields (named
/// by the active kind) and then Cancel / Primary in visual order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MasterDialogStop {
    Field(MasterDialogField),
    Cancel,
    Primary,
}

pub fn master_dialog_tab_stops(kind: MasterDialogKind) -> Vec<MasterDialogStop> {
    let mut stops: Vec<MasterDialogStop> = master_dialog_fields(kind)
        .iter()
        .copied()
        .map(MasterDialogStop::Field)
        .collect();
    stops.push(MasterDialogStop::Cancel);
    stops.push(MasterDialogStop::Primary);
    stops
}

pub fn master_dialog_tab_step(
    kind: MasterDialogKind,
    field: MasterDialogField,
    button: Option<MasterDialogButton>,
    forward: bool,
) -> MasterDialogStop {
    let stops = master_dialog_tab_stops(kind);
    let current = match button {
        Some(MasterDialogButton::Cancel) => MasterDialogStop::Cancel,
        Some(MasterDialogButton::Primary) => MasterDialogStop::Primary,
        None => MasterDialogStop::Field(field),
    };
    let len = stops.len();
    let index = stops.iter().position(|stop| *stop == current).unwrap_or(0);
    stops[if forward {
        (index + 1) % len
    } else {
        (index + len - 1) % len
    }]
}

/// One Tab stop of the multi-method auth prompt. Body stops (`Field`,
/// `Remember`, `Answer`) keep the legacy per-field focus; the others are the
/// method chooser, managed-key rows, Browse, ssh-agent and the footer buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AuthPromptStop {
    #[default]
    Field,
    Remember,
    Answer(usize),
    Method(i32),
    Key(usize),
    Browse,
    Agent,
    Cancel,
    Primary,
}

impl AuthPromptStop {
    pub fn is_body(self) -> bool {
        matches!(
            self,
            AuthPromptStop::Field | AuthPromptStop::Remember | AuthPromptStop::Answer(_)
        )
    }
}

/// Everything the multi-method prompt's Tab chain needs from the projection.
struct AuthPromptTabScope {
    methods: Vec<i32>,
    method: Option<PromptMethod>,
    answer_count: usize,
    key_count: usize,
    use_agent: bool,
    browse_enabled: bool,
    primary_enabled: bool,
}

fn auth_prompt_tab_scope(view: &AuthView, state: &AuthDialogsState) -> AuthPromptTabScope {
    let methods = if prompt_method_chooser_visible(view) {
        visible_prompt_methods(view)
            .iter()
            .map(|method| method.index())
            .collect()
    } else {
        Vec::new()
    };
    let method = selected_prompt_method(view);
    let use_agent = view.auth_prompt_use_agent;
    let browse_enabled = auth_prompt_key_browse_enabled(
        state.prompt_key_pick_in_flight,
        method == Some(PromptMethod::PublicKey),
        use_agent,
    );
    let primary = prompt_primary(view, state);
    AuthPromptTabScope {
        methods,
        method,
        answer_count: view.auth_prompt_challenge_prompts.len(),
        key_count: if method == Some(PromptMethod::PublicKey) && !use_agent {
            view.auth_prompt_key_options.len()
        } else {
            0
        },
        use_agent,
        browse_enabled,
        primary_enabled: primary.enabled,
    }
}

fn auth_prompt_tab_stops(scope: &AuthPromptTabScope) -> Vec<AuthPromptStop> {
    let mut stops: Vec<AuthPromptStop> = scope
        .methods
        .iter()
        .copied()
        .map(AuthPromptStop::Method)
        .collect();
    match scope.method {
        Some(PromptMethod::Password) => {
            stops.push(AuthPromptStop::Field);
            stops.push(AuthPromptStop::Remember);
        }
        Some(PromptMethod::PublicKey) => {
            for index in 0..scope.key_count {
                stops.push(AuthPromptStop::Key(index));
            }
            if scope.browse_enabled {
                stops.push(AuthPromptStop::Browse);
            }
            if !scope.use_agent {
                stops.push(AuthPromptStop::Field);
            }
            stops.push(AuthPromptStop::Agent);
        }
        Some(PromptMethod::KeyboardInteractive) => {
            for index in 0..scope.answer_count {
                stops.push(AuthPromptStop::Answer(index));
            }
        }
        None => {}
    }
    stops.push(AuthPromptStop::Cancel);
    if scope.primary_enabled {
        stops.push(AuthPromptStop::Primary);
    }
    stops
}

/// Default body stop for the selected method, if it has an editable field.
fn auth_prompt_body_stop(view: &AuthView, state: &AuthDialogsState) -> Option<AuthPromptStop> {
    match selected_prompt_method(view) {
        Some(PromptMethod::Password) => Some(AuthPromptStop::Field),
        Some(PromptMethod::PublicKey) if !view.auth_prompt_use_agent => Some(AuthPromptStop::Field),
        Some(PromptMethod::KeyboardInteractive) => {
            let len = view.auth_prompt_challenge_prompts.len();
            if len == 0 {
                None
            } else {
                Some(AuthPromptStop::Answer(state.prompt_focus.min(len - 1)))
            }
        }
        _ => None,
    }
}

/// The stop that currently owns the ring: the stored stop while it is still
/// offered, otherwise the method's default body stop / the first stop.
fn auth_prompt_effective_stop(view: &AuthView, state: &AuthDialogsState) -> AuthPromptStop {
    let scope = auth_prompt_tab_scope(view, state);
    let stops = auth_prompt_tab_stops(&scope);
    if stops.contains(&state.prompt_stop) {
        return state.prompt_stop;
    }
    if let Some(body) = auth_prompt_body_stop(view, state) {
        if stops.contains(&body) {
            return body;
        }
    }
    stops.first().copied().unwrap_or(AuthPromptStop::Cancel)
}

/// Step one multi-method prompt focus stop with wrap-around. Disabled buttons
/// (primary with no usable method / empty buffer, Browse while ssh-agent is
/// on) are not in the stop list, so Tab never lands on an inert control.
fn auth_prompt_focus_step(
    view: &AuthView,
    state: &AuthDialogsState,
    forward: bool,
) -> AuthPromptStop {
    let scope = auth_prompt_tab_scope(view, state);
    let stops = auth_prompt_tab_stops(&scope);
    if stops.is_empty() {
        return AuthPromptStop::Cancel;
    }
    let current = auth_prompt_effective_stop(view, state);
    let index = stops.iter().position(|stop| *stop == current).unwrap_or(0);
    stops[if forward {
        (index + 1) % stops.len()
    } else {
        (index + stops.len() - 1) % stops.len()
    }]
}

/// What Enter / Space does on the focused multi-method prompt stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthPromptActivation {
    None,
    Submit,
    Cancel,
    ToggleRemember,
    SelectMethod(i32),
    SelectKey(i32),
    Browse,
    ToggleAgent,
}

fn auth_prompt_activation(
    view: &AuthView,
    state: &AuthDialogsState,
    stop: AuthPromptStop,
) -> AuthPromptActivation {
    let scope = auth_prompt_tab_scope(view, state);
    match stop {
        AuthPromptStop::Field | AuthPromptStop::Answer(_) => AuthPromptActivation::Submit,
        AuthPromptStop::Remember => AuthPromptActivation::ToggleRemember,
        AuthPromptStop::Method(index) if scope.methods.contains(&index) => {
            AuthPromptActivation::SelectMethod(index)
        }
        AuthPromptStop::Key(index) if index < scope.key_count => {
            AuthPromptActivation::SelectKey(index as i32)
        }
        AuthPromptStop::Browse if scope.browse_enabled => AuthPromptActivation::Browse,
        AuthPromptStop::Agent => AuthPromptActivation::ToggleAgent,
        AuthPromptStop::Cancel => AuthPromptActivation::Cancel,
        AuthPromptStop::Primary if scope.primary_enabled => AuthPromptActivation::Submit,
        _ => AuthPromptActivation::None,
    }
}

/// What Enter does in each modal.
///
/// * Password: submit the full local buffer when non-empty (Connect disabled
///   while empty).
/// * Master unlock: sync the full buffer first, then submit (the Host
///   validates its stored unlock password, so the sync guarantees it matches
///   the local field even if an earlier update is still in flight).
/// * Host key: **nothing**, in both modes. Trusting a key is always an
///   explicit button click; in particular a `changed` prompt must never be
///   trusted by a stray Enter.
fn enter_actions(modal: AuthModal, password_input: &str, master_input: &str) -> Vec<ShellAction> {
    match modal {
        AuthModal::Password => submit_password_action(password_input).into_iter().collect(),
        AuthModal::MasterUnlock => vec![
            update_master_password_action(master_input),
            submit_master_unlock_action(),
        ],
        AuthModal::HostKey => Vec::new(),
        // The multi-method prompt has several fields and its own Enter path
        // (`handle_auth_prompt_key` -> `submit_auth_prompt_primary`); this
        // legacy helper must never submit it.
        AuthModal::AuthPrompt => Vec::new(),
        // The master-password sub-dialog has editable fields and its own Enter
        // path (`handle_master_dialog_key` -> `master_dialog_enter_actions`):
        // set/change submit there, while the destructive remove/reset are only
        // ever confirmed by their explicit red button. This legacy helper
        // never submits any master-dialog kind.
        AuthModal::MasterDialog => Vec::new(),
    }
}

/// What a single key does on the reset confirmation. Only Escape cancels;
/// **Enter / Return never confirms** the destructive reset, and every other key
/// (printable text, Space, Tab, arrows, Ctrl+V, IME/dead keys, command chords)
/// has no action. The caller consumes every key regardless, so nothing leaks
/// to the unlock field, Quick Connect or the terminal.
#[cfg(test)]
fn reset_key_action(key: &str) -> Option<ShellAction> {
    match key {
        "escape" | "esc" => Some(close_master_reset_action()),
        _ => None,
    }
}

/// Ordered actions for a key on the reset confirmation: empty unless the reset
/// dialog is actually projected and no submit is in flight. In particular
/// Enter / Return always produce an empty list.
#[cfg(test)]
fn reset_key_actions(view: &AuthView, state: &AuthDialogsState, key: &str) -> Vec<ShellAction> {
    if !reset_dialog_visible(view) || state.reset_pending {
        return Vec::new();
    }
    reset_key_action(key).into_iter().collect()
}

/// Cancel action permitted for `modal`. For the master-password sub-dialog
/// (any recognized kind) it is `close_master_password_dialog` only while the
/// dialog is projected and no submit is in flight (Esc / `×` / Cancel /
/// backdrop can never close or race the Host call while pending). Every other
/// modal keeps its own unconditional Host cancel call.
fn cancel_auth_modal_action(
    view: &AuthView,
    state: &AuthDialogsState,
    modal: AuthModal,
) -> Option<ShellAction> {
    if modal == AuthModal::MasterDialog
        && (master_dialog_kind(view).is_none() || state.reset_pending)
    {
        return None;
    }
    Some(cancel_auth_action(modal))
}

/// Complete Host call sequence for confirming the reset. Empty unless the Host
/// projects the `reset` kind and no submit is already in flight; on acceptance
/// it records the pending marker before returning the single
/// `submit_master_password_dialog` call, so double clicks / repeated dispatch
/// can never emit a second destructive call. Reset needs no fields: unlike
/// unlock Enter it never syncs `master_input` or any password.
fn reset_confirm_actions(
    view: &AuthView,
    state: &mut AuthDialogsState,
    now: Instant,
    status_text: &str,
) -> Vec<ShellAction> {
    if !reset_dialog_visible(view) || state.reset_pending {
        return Vec::new();
    }
    state.begin_reset_submit(now, status_text);
    vec![submit_master_reset_action()]
}

fn join_algorithm_fingerprint(algorithm: &str, fingerprint: &str) -> String {
    let algorithm = algorithm.trim();
    let fingerprint = fingerprint.trim();
    match (algorithm.is_empty(), fingerprint.is_empty()) {
        (true, true) => String::new(),
        (true, false) => fingerprint.to_owned(),
        (false, true) => algorithm.to_owned(),
        (false, false) => format!("{algorithm} {fingerprint}"),
    }
}

/// Structured verification rows for the host-key card (and Copy Details).
///
/// `changed` mode adds the previously saved (`Expected`) key and labels the
/// presented key `Presented`; first-trust labels it `Fingerprint`. Empty Host
/// fields are skipped so no blank rows are invented.
fn host_key_details_rows(view: &AuthView) -> Vec<(&'static str, String)> {
    let changed = HostKeyKind::from_mode_text(&view.host_key_prompt_mode_text).is_changed();
    let mut rows = Vec::new();
    let target = view.host_key_prompt_target_text.trim();
    if !target.is_empty() {
        rows.push(("Target", target.to_owned()));
    }
    let known_hosts = view.host_key_prompt_known_hosts_path_text.trim();
    if !known_hosts.is_empty() {
        rows.push(("Known hosts", known_hosts.to_owned()));
    }
    let expected = join_algorithm_fingerprint(
        &view.host_key_prompt_expected_algorithm_text,
        &view.host_key_prompt_expected_fingerprint_text,
    );
    if changed && !expected.is_empty() {
        rows.push(("Expected", expected));
    }
    let presented = join_algorithm_fingerprint(
        &view.host_key_prompt_algorithm_text,
        &view.host_key_prompt_fingerprint_text,
    );
    if !presented.is_empty() {
        rows.push((if changed { "Presented" } else { "Fingerprint" }, presented));
    }
    rows
}

/// English-only form of the host-key `Copy Details` payload (the mode lead,
/// every verification row, then the Host-composed prompt body), kept for the
/// unit tests. The button writes [`host_key_copy_details_text_tr`] instead.
#[cfg_attr(not(test), allow(dead_code))]
fn host_key_copy_details_text(view: &AuthView) -> String {
    let kind = HostKeyKind::from_mode_text(&view.host_key_prompt_mode_text);
    let mut lines = vec![kind.lead(&view.host_key_prompt_target_text)];
    for (label, value) in host_key_details_rows(view) {
        lines.push(format!("{label}: {value}"));
    }
    let prompt = view.host_key_prompt_text.trim();
    if !prompt.is_empty() {
        lines.push(String::new());
        lines.push(prompt.to_owned());
    }
    lines.join("\n")
}

/// Localized clipboard payload for the host-key `Copy Details` button: the
/// localized mode lead, localized verification-row labels and the raw Host
/// values / Host-composed prompt body (kept verbatim).
fn host_key_copy_details_text_tr(view: &AuthView) -> String {
    let kind = HostKeyKind::from_mode_text(&view.host_key_prompt_mode_text);
    let mut lines = vec![host_key_lead_label(kind, &view.host_key_prompt_target_text)];
    for (label, value) in host_key_details_rows(view) {
        lines.push(auth_fmt("{0}: {1}", &[auth_tr(label), &value]));
    }
    let prompt = host_key_prompt_display(view);
    if !prompt.is_empty() {
        lines.push(String::new());
        lines.push(prompt);
    }
    lines.join("\n")
}

// ---------------------------------------------------------------------------
// Multi-method auth prompt (`auth_prompt_*`) — pure logic
// ---------------------------------------------------------------------------

/// The three methods a server can offer. Indices match the Host
/// (`AuthPromptMethod::index`: 0 password / 1 public key / 2 keyboard
/// interactive) and the Slint `AuthPromptDialog.selected-method`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PromptMethod {
    Password,
    PublicKey,
    KeyboardInteractive,
}

impl PromptMethod {
    const ALL: [Self; 3] = [Self::Password, Self::PublicKey, Self::KeyboardInteractive];

    fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::Password),
            1 => Some(Self::PublicKey),
            2 => Some(Self::KeyboardInteractive),
            _ => None,
        }
    }

    fn index(self) -> i32 {
        match self {
            Self::Password => 0,
            Self::PublicKey => 1,
            Self::KeyboardInteractive => 2,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Password => "Password",
            Self::PublicKey => "Public key",
            Self::KeyboardInteractive => "Keyboard interactive",
        }
    }

    fn visible_in(self, view: &AuthView) -> bool {
        match self {
            Self::Password => view.auth_prompt_password_visible,
            Self::PublicKey => view.auth_prompt_publickey_visible,
            Self::KeyboardInteractive => view.auth_prompt_keyboard_visible,
        }
    }
}

/// Methods the Host projects as offered, in stable index order.
fn visible_prompt_methods(view: &AuthView) -> Vec<PromptMethod> {
    PromptMethod::ALL
        .into_iter()
        .filter(|method| method.visible_in(view))
        .collect()
}

/// The selected method, only when the Host says it is both selected and
/// offered and at least one method is usable. A projection whose
/// `selected_method` points at a hidden / unknown method renders no method
/// body and no enabled primary action (safe fallback; the Host normally keeps
/// the selection valid).
fn selected_prompt_method(view: &AuthView) -> Option<PromptMethod> {
    if !view.auth_prompt_has_usable_method {
        return None;
    }
    PromptMethod::from_index(view.auth_prompt_selected_method)
        .filter(|method| method.visible_in(view))
}

/// The Password / Public key / Keyboard interactive chooser is shown only
/// when the server offers more than one usable method (Slint
/// `method-chooser-visible`). With a single method the fields render directly;
/// with no usable method nothing is selectable.
fn prompt_method_chooser_visible(view: &AuthView) -> bool {
    view.auth_prompt_has_usable_method && visible_prompt_methods(view).len() > 1
}

/// Display text for one keyboard-interactive answer field and whether the
/// field is a secret. `echo == false` is masked with one bullet per char and
/// never exposes the answer; `echo == true` is shown exactly as typed.
fn prompt_question_display(question: &AuthPromptQuestion, answer: &str) -> (String, bool) {
    if question.echo {
        (answer.to_owned(), false)
    } else {
        (masked_password(answer), true)
    }
}

/// English-only `Round 2 of 3` caption, shown only when the Host reports more
/// than one round (`challenge_round_total > 1`), matching the Slint dialog.
/// The final round adds a `· Final round` marker (from
/// `keyboard_final_round`). Kept for the unit tests; the view renders
/// [`prompt_round_label_tr`].
#[cfg_attr(not(test), allow(dead_code))]
fn prompt_round_label(view: &AuthView) -> Option<String> {
    if view.auth_prompt_challenge_round_total > 1 {
        let mut label = format!(
            "Round {} of {}",
            view.auth_prompt_challenge_round, view.auth_prompt_challenge_round_total
        );
        if view.auth_prompt_keyboard_final_round {
            label.push_str(" · Final round");
        }
        Some(label)
    } else {
        None
    }
}

/// Localized display version of [`prompt_round_label`]: the catalog
/// `Round {0} of {1}` template plus the GPUI-only final-round marker.
fn prompt_round_label_tr(view: &AuthView) -> Option<String> {
    if view.auth_prompt_challenge_round_total > 1 {
        let round = view.auth_prompt_challenge_round.to_string();
        let total = view.auth_prompt_challenge_round_total.to_string();
        let mut label = auth_fmt("Round {0} of {1}", &[&round, &total]);
        if view.auth_prompt_keyboard_final_round {
            label.push_str(auth_tr(" · Final round"));
        }
        Some(label)
    } else {
        None
    }
}

/// Accessibility label for one keyboard-interactive answer field:
/// `第 N 个回答（共 M 个）：<Host question text>` (question text verbatim).
fn prompt_answer_aria_tr(index: usize, total: usize, question: &str) -> String {
    let position = (index + 1).to_string();
    let total = total.to_string();
    auth_fmt("Answer {0} of {1}: {2}", &[&position, &total, question])
}

/// What the primary button says. Only the non-final keyboard-interactive
/// round says `Continue`; the final round and every other method say
/// `Connect` (Slint `primary-label`).
fn prompt_primary_label(view: &AuthView) -> &'static str {
    match selected_prompt_method(view) {
        Some(PromptMethod::KeyboardInteractive) if !view.auth_prompt_keyboard_final_round => {
            "Continue"
        }
        _ => "Connect",
    }
}

/// Primary button state (label + enabled).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PromptPrimary {
    enabled: bool,
    label: &'static str,
}

/// Primary button state for the current projection + local buffers.
///
/// * `has_usable_method == false` always disables it.
/// * Password: enabled by the non-empty **local** buffer. The Host projects
///   `auth_prompt_password_text` as empty and its `submit_enabled` flag lags
///   one IPC round trip behind typing; the local buffer is the field the user
///   actually sees, and every submit syncs it to the Host first. A cleared
///   local buffer can never submit (not even with a stale `submit_enabled`).
/// * Public key / keyboard-interactive: enabled by the Host flag, which
///   encodes key selection / ssh-agent / active-round state the view cannot
///   know locally. A local passphrase / local answers never enable a submit.
fn prompt_primary(view: &AuthView, state: &AuthDialogsState) -> PromptPrimary {
    let label = prompt_primary_label(view);
    let enabled = view.auth_prompt_has_usable_method
        && match selected_prompt_method(view) {
            Some(PromptMethod::Password) => !state.prompt_password.is_empty(),
            Some(PromptMethod::PublicKey) => view.auth_prompt_publickey_submit_enabled,
            Some(PromptMethod::KeyboardInteractive) => view.auth_prompt_keyboard_submit_enabled,
            None => false,
        };
    PromptPrimary { enabled, label }
}

fn select_auth_prompt_method_action(index: i32) -> ShellAction {
    host_ui_call(
        "select_auth_prompt_method",
        vec![HostArg::Int(i64::from(index))],
    )
}

fn select_auth_prompt_key_action(index: i32) -> ShellAction {
    host_ui_call(
        "select_auth_prompt_key",
        vec![HostArg::Int(i64::from(index))],
    )
}

fn update_auth_prompt_password_action(value: &str) -> ShellAction {
    host_ui_call(
        "update_auth_prompt_password",
        vec![HostArg::Str(value.to_owned())],
    )
}

fn update_auth_prompt_passphrase_action(value: &str) -> ShellAction {
    host_ui_call(
        "update_auth_prompt_passphrase",
        vec![HostArg::Str(value.to_owned())],
    )
}

fn toggle_auth_prompt_use_agent_action(use_agent: bool) -> ShellAction {
    host_ui_call(
        "toggle_auth_prompt_use_agent",
        vec![HostArg::Bool(use_agent)],
    )
}

/// Exact-boolean "Remember password" toggle
/// (`toggle_auth_prompt_remember_password([checked])`), emitted on every
/// click / Enter / Space on the Remember row. The Host is authoritative: the
/// checked visual only changes once the next projection carries the flag.
fn toggle_auth_prompt_remember_password_action(checked: bool) -> ShellAction {
    host_ui_call(
        "toggle_auth_prompt_remember_password",
        vec![HostArg::Bool(checked)],
    )
}

fn update_auth_prompt_keyboard_answer_action(index: usize, value: &str) -> ShellAction {
    host_ui_call(
        "update_auth_prompt_keyboard_answer",
        vec![
            HostArg::Int(i64::try_from(index).unwrap_or(i64::MAX)),
            HostArg::Str(value.to_owned()),
        ],
    )
}

fn submit_auth_prompt_action() -> ShellAction {
    host_ui_call("submit_auth_prompt", vec![])
}

fn submit_auth_prompt_keyboard_round_action() -> ShellAction {
    host_ui_call("submit_auth_prompt_keyboard_round", vec![])
}

/// Exact chosen private-key path from the native picker
/// (`set_auth_prompt_key_path([path])`). The Host owns the draft: it stores the
/// browsed path and clears any managed-key selection so submit / key-only uses
/// this file. Cancel never sends this (the path stays untouched).
fn set_auth_prompt_key_path_action(path: &str) -> ShellAction {
    host_ui_call(
        "set_auth_prompt_key_path",
        vec![HostArg::Str(path.to_owned())],
    )
}

/// Whether the AuthPrompt public-key "Browse…" button opens a real picker:
/// native picker available on this target, Public key selected, ssh-agent off
/// (key path is ignored while the agent supplies the key), no pick in flight.
fn auth_prompt_key_browse_enabled(
    in_flight: bool,
    selected_publickey: bool,
    use_agent: bool,
) -> bool {
    key_picker::AVAILABLE && !in_flight && selected_publickey && !use_agent
}

/// Which local field an edit touched, so the view can send the complete new
/// value to the Host for exactly that field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PromptEdit {
    Password,
    Passphrase,
    Answer(usize),
}

/// The focused keyboard answer index clamped to the current answer list.
fn focused_prompt_answer(focus: usize, answer_count: usize) -> Option<usize> {
    if answer_count == 0 {
        None
    } else {
        Some(focus.min(answer_count - 1))
    }
}

/// Keep `prompt_answer_carets` aligned with `prompt_answers`: missing entries
/// start at the end of the answer (tests / Host-seeded drafts may populate
/// answers without touching the caret vector); excess entries are dropped.
fn ensure_prompt_answer_carets(state: &mut AuthDialogsState) {
    if state.prompt_answer_carets.len() > state.prompt_answers.len() {
        state
            .prompt_answer_carets
            .truncate(state.prompt_answers.len());
    }
    while state.prompt_answer_carets.len() < state.prompt_answers.len() {
        let index = state.prompt_answer_carets.len();
        let caret = Caret::end_of(&state.prompt_answers[index]);
        state.prompt_answer_carets.push(caret);
    }
}

/// Append typed / pasted text at the active prompt field's caret (replacing any
/// selection). Returns the edited field when the buffer changed. Disabled
/// fields (passphrase while ssh-agent is on, no keyboard prompt, no selected
/// method) ignore the text. Control characters are dropped (single-line
/// inputs), same as the other auth prompts.
fn prompt_append_text(
    state: &mut AuthDialogsState,
    method: Option<PromptMethod>,
    focus: usize,
    use_agent: bool,
    text: &str,
) -> Option<PromptEdit> {
    let filtered = filter_single_line_input(text);
    if filtered.is_empty() {
        return None;
    }
    match method? {
        PromptMethod::Password => text_edit::insert(
            &mut state.prompt_password,
            &mut state.prompt_password_caret,
            &filtered,
        )
        .then_some(PromptEdit::Password),
        PromptMethod::PublicKey if !use_agent => text_edit::insert(
            &mut state.prompt_passphrase,
            &mut state.prompt_passphrase_caret,
            &filtered,
        )
        .then_some(PromptEdit::Passphrase),
        PromptMethod::PublicKey => None,
        PromptMethod::KeyboardInteractive => {
            let index = focused_prompt_answer(focus, state.prompt_answers.len())?;
            ensure_prompt_answer_carets(state);
            text_edit::insert(
                &mut state.prompt_answers[index],
                &mut state.prompt_answer_carets[index],
                &filtered,
            )
            .then_some(PromptEdit::Answer(index))
        }
    }
}

/// Backspace in the active prompt field: remove the selection, or the character
/// before the caret. Returns the edited field when something was removed. The
/// passphrase field is disabled while ssh-agent is on, exactly like typing.
fn prompt_backspace_text(
    state: &mut AuthDialogsState,
    method: Option<PromptMethod>,
    focus: usize,
    use_agent: bool,
) -> Option<PromptEdit> {
    match method? {
        PromptMethod::Password => {
            text_edit::backspace(&mut state.prompt_password, &mut state.prompt_password_caret)
                .then_some(PromptEdit::Password)
        }
        PromptMethod::PublicKey if !use_agent => text_edit::backspace(
            &mut state.prompt_passphrase,
            &mut state.prompt_passphrase_caret,
        )
        .then_some(PromptEdit::Passphrase),
        PromptMethod::PublicKey => None,
        PromptMethod::KeyboardInteractive => {
            let index = focused_prompt_answer(focus, state.prompt_answers.len())?;
            ensure_prompt_answer_carets(state);
            text_edit::backspace(
                &mut state.prompt_answers[index],
                &mut state.prompt_answer_carets[index],
            )
            .then_some(PromptEdit::Answer(index))
        }
    }
}

/// Delete forward in the active prompt field: remove the selection, or the
/// character at the caret. Same gating as typing.
fn prompt_delete_text(
    state: &mut AuthDialogsState,
    method: Option<PromptMethod>,
    focus: usize,
    use_agent: bool,
) -> Option<PromptEdit> {
    match method? {
        PromptMethod::Password => {
            text_edit::delete(&mut state.prompt_password, &mut state.prompt_password_caret)
                .then_some(PromptEdit::Password)
        }
        PromptMethod::PublicKey if !use_agent => text_edit::delete(
            &mut state.prompt_passphrase,
            &mut state.prompt_passphrase_caret,
        )
        .then_some(PromptEdit::Passphrase),
        PromptMethod::PublicKey => None,
        PromptMethod::KeyboardInteractive => {
            let index = focused_prompt_answer(focus, state.prompt_answers.len())?;
            ensure_prompt_answer_carets(state);
            text_edit::delete(
                &mut state.prompt_answers[index],
                &mut state.prompt_answer_carets[index],
            )
            .then_some(PromptEdit::Answer(index))
        }
    }
}

/// Move the active prompt field's caret (Left/Right/Home/End/word jumps); with
/// `extend` (Shift held) the selection anchor is kept. Local only.
fn prompt_move_caret(
    state: &mut AuthDialogsState,
    method: Option<PromptMethod>,
    focus: usize,
    use_agent: bool,
    motion: Motion,
    extend: bool,
) -> bool {
    let Some(method) = method else {
        return false;
    };
    match method {
        PromptMethod::Password => text_edit::move_caret(
            &state.prompt_password,
            &mut state.prompt_password_caret,
            motion,
            extend,
        ),
        PromptMethod::PublicKey if !use_agent => text_edit::move_caret(
            &state.prompt_passphrase,
            &mut state.prompt_passphrase_caret,
            motion,
            extend,
        ),
        PromptMethod::PublicKey => false,
        PromptMethod::KeyboardInteractive => {
            let Some(index) = focused_prompt_answer(focus, state.prompt_answers.len()) else {
                return false;
            };
            ensure_prompt_answer_carets(state);
            text_edit::move_caret(
                &state.prompt_answers[index],
                &mut state.prompt_answer_carets[index],
                motion,
                extend,
            )
        }
    }
}

/// Select all text in the active prompt field (Ctrl+A, local only).
fn prompt_select_all(
    state: &mut AuthDialogsState,
    method: Option<PromptMethod>,
    focus: usize,
    use_agent: bool,
) -> bool {
    let Some(method) = method else {
        return false;
    };
    match method {
        PromptMethod::Password => {
            text_edit::select_all(&state.prompt_password, &mut state.prompt_password_caret)
        }
        PromptMethod::PublicKey if !use_agent => {
            text_edit::select_all(&state.prompt_passphrase, &mut state.prompt_passphrase_caret)
        }
        PromptMethod::PublicKey => false,
        PromptMethod::KeyboardInteractive => {
            let Some(index) = focused_prompt_answer(focus, state.prompt_answers.len()) else {
                return false;
            };
            ensure_prompt_answer_carets(state);
            text_edit::select_all(
                &state.prompt_answers[index],
                &mut state.prompt_answer_carets[index],
            )
        }
    }
}

/// Selected text of the active prompt field for Ctrl+C, if copying is allowed.
/// Masked fields (password, key passphrase, `echo == false` answers) never
/// return their text: masked copy is a no-op so the clipboard can never leak a
/// secret. Only a plaintext keyboard-interactive answer (`answer_echo == true`)
/// can be copied.
fn prompt_copy_selection(
    state: &AuthDialogsState,
    method: Option<PromptMethod>,
    focus: usize,
    answer_echo: bool,
) -> Option<String> {
    match method? {
        PromptMethod::Password | PromptMethod::PublicKey => None,
        PromptMethod::KeyboardInteractive => {
            if !answer_echo {
                return None;
            }
            let index = focused_prompt_answer(focus, state.prompt_answers.len())?;
            let answer = &state.prompt_answers[index];
            let caret = state
                .prompt_answer_carets
                .get(index)
                .copied()
                .unwrap_or_else(|| Caret::end_of(answer));
            caret.selection(answer).map(str::to_owned)
        }
    }
}

/// Cut the active prompt field's selection for Ctrl+X: returns the edited field
/// and the removed text for the clipboard. Masked fields are a strict no-op
/// (only plaintext `echo == true` keyboard answers can be cut).
fn prompt_cut_selection(
    state: &mut AuthDialogsState,
    method: Option<PromptMethod>,
    focus: usize,
    answer_echo: bool,
) -> Option<(PromptEdit, String)> {
    match method? {
        PromptMethod::Password | PromptMethod::PublicKey => None,
        PromptMethod::KeyboardInteractive => {
            if !answer_echo {
                return None;
            }
            let index = focused_prompt_answer(focus, state.prompt_answers.len())?;
            ensure_prompt_answer_carets(state);
            let cut = text_edit::cut(
                &mut state.prompt_answers[index],
                &mut state.prompt_answer_carets[index],
            )?;
            Some((PromptEdit::Answer(index), cut))
        }
    }
}

/// The complete current value of the edited field -> the exact Host sync
/// call (full value, never a per-key delta).
fn prompt_edit_action(state: &AuthDialogsState, edit: PromptEdit) -> ShellAction {
    match edit {
        PromptEdit::Password => update_auth_prompt_password_action(&state.prompt_password),
        PromptEdit::Passphrase => update_auth_prompt_passphrase_action(&state.prompt_passphrase),
        PromptEdit::Answer(index) => update_auth_prompt_keyboard_answer_action(
            index,
            state
                .prompt_answers
                .get(index)
                .map(String::as_str)
                .unwrap_or(""),
        ),
    }
}

/// Move keyboard-answer focus with wrap-around. An empty list stays at 0 and
/// an out-of-range focus clamps to the last answer before moving.
fn move_prompt_focus(current: usize, len: usize, delta: isize) -> usize {
    if len == 0 {
        return 0;
    }
    let current = current.min(len - 1) as isize;
    (current + delta).rem_euclid(len as isize) as usize
}

/// Complete ordered Host call sequence for the primary action (Enter or
/// button click).
///
/// Empty when the primary action is disabled or there is no usable selected
/// method — a disabled button / Enter can never submit.
///
/// Every sequence starts by syncing the complete local field value(s), so a
/// lagging per-keystroke update can never leave the Host with a shorter value
/// when it submits:
///
/// * password: `update_auth_prompt_password([full])` then
///   `submit_auth_prompt([])`;
/// * public key: `update_auth_prompt_passphrase([full])` (unless ssh-agent
///   is on) then `submit_auth_prompt([])`;
/// * keyboard-interactive: `update_auth_prompt_keyboard_answer([i, full])`
///   for every prompt, then `submit_auth_prompt_keyboard_round([])`.
///
/// The keyboard round call is used for **both** the non-final ("Continue")
/// and final ("Connect") round: that is what the Slint dialog does
/// (`submit-primary` -> `submit-keyboard-round`), and Host
/// `submit_auth_prompt` rejects keyboard-interactive with "Submit the
/// keyboard-interactive round first.".
///
/// No "remember" call is emitted here: toggling the interactive "Remember
/// password" checkbox is its own `toggle_auth_prompt_remember_password([checked])`
/// Host call (see `auth_prompt_toggle_remember`). Submitting only re-syncs the
/// password and asks the Host to authenticate with whatever remember flag the
/// Host already holds.
fn prompt_submit_actions(view: &AuthView, state: &AuthDialogsState) -> Vec<ShellAction> {
    if !prompt_primary(view, state).enabled {
        return Vec::new();
    }
    match selected_prompt_method(view) {
        Some(PromptMethod::Password) => vec![
            update_auth_prompt_password_action(&state.prompt_password),
            submit_auth_prompt_action(),
        ],
        Some(PromptMethod::PublicKey) => {
            let mut actions = Vec::new();
            if !view.auth_prompt_use_agent {
                actions.push(update_auth_prompt_passphrase_action(
                    &state.prompt_passphrase,
                ));
            }
            actions.push(submit_auth_prompt_action());
            actions
        }
        Some(PromptMethod::KeyboardInteractive) => {
            let mut actions = Vec::new();
            for (index, question) in view.auth_prompt_challenge_prompts.iter().enumerate() {
                let value = state
                    .prompt_answers
                    .get(index)
                    .map(String::as_str)
                    .unwrap_or(question.answer.as_str());
                actions.push(update_auth_prompt_keyboard_answer_action(index, value));
            }
            actions.push(submit_auth_prompt_keyboard_round_action());
            actions
        }
        None => Vec::new(),
    }
}

/// Identity of the keyboard-interactive round the local answers belong to.
/// The Host echoes `challenge_prompts[].answer` on every projection; without
/// this key a lagging echo would overwrite newer local text. Local answers
/// are (re)initialized from the Host only when the round identity changes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct PromptRoundKey {
    round: i32,
    total: i32,
    prompts: Vec<(String, bool)>,
}

fn prompt_round_key(view: &AuthView) -> Option<PromptRoundKey> {
    if view.auth_prompt_challenge_prompts.is_empty() {
        return None;
    }
    Some(PromptRoundKey {
        round: view.auth_prompt_challenge_round,
        total: view.auth_prompt_challenge_round_total,
        prompts: view
            .auth_prompt_challenge_prompts
            .iter()
            .map(|question| (question.text.clone(), question.echo))
            .collect(),
    })
}

// ---------------------------------------------------------------------------
// Visual helpers (v2 Theme; same idiom as close_tabs_confirm_overlay /
// about_overlay in shell.rs — the helpers there are module-private, so the
// same look is reproduced locally rather than changing shell.rs).
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AuthButtonKind {
    Primary,
    Secondary,
    Critical,
}

/// One dialog button in the shell's v2 button idiom: 28 px tall, 4 px radius,
/// accent fill for the primary action, neutral `control_bg` for secondary,
/// and `critical` fill for destructive actions. Disabled buttons have no
/// hover, no click handler, no pointer cursor and a dimmed fill
/// (`.opacity(0.5)`).
fn auth_button(
    id: &'static str,
    label: &'static str,
    kind: AuthButtonKind,
    enabled: bool,
    focused: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let label = auth_tr(label);
    auth_button_labeled(
        id, label, label, kind, enabled, focused, theme, cx, on_click,
    )
}

/// The same v2 button with an explicit (already localized) visible label and
/// accessibility label. Used where the destructive consequence should be
/// spelled out to assistive technology even though the visible label is short
/// (the red `重置` button), or where the visible action is a link-like entry to
/// a destructive flow (`忘记密码？`).
#[allow(clippy::too_many_arguments)]
fn auth_button_labeled(
    id: &'static str,
    label: &'static str,
    aria_label: &'static str,
    kind: AuthButtonKind,
    enabled: bool,
    focused: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let mut button = div()
        .id(id)
        .role(Role::Button)
        .aria_label(aria_label)
        // E4: real AccessKit disabled state while the Host-reported gate
        // (pending submit / missing required fields) disables this action.
        .aria_disabled(!enabled)
        .h(px(28.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .px_3()
        .rounded_md()
        .text_xs();
    if focused {
        button = button.border_1().border_color(theme.focus_ring);
    }
    button = match kind {
        AuthButtonKind::Primary => button
            .bg(theme.accent)
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(theme.accent_text),
        AuthButtonKind::Secondary => button.bg(theme.control_bg).text_color(theme.text_secondary),
        AuthButtonKind::Critical => button
            .bg(theme.critical)
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(theme.accent_text),
    };
    if enabled {
        button = button
            .cursor_pointer()
            .hover(move |style| match kind {
                AuthButtonKind::Primary => style.bg(theme.accent_hover),
                AuthButtonKind::Secondary => style
                    .bg(theme.control_hover_bg)
                    .text_color(theme.text_primary),
                AuthButtonKind::Critical => style.opacity(0.9),
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, window, cx| {
                    cx.stop_propagation();
                    on_click(this, window, cx);
                }),
            );
    } else {
        button = button.opacity(0.5).cursor_not_allowed();
    }
    // E4: delayed hover hint mirrors the localized accessible label.
    accessibility::with_tooltip(button.child(label), SharedString::from(label), theme)
}

/// Header for the master-password sub-dialog: title in `critical` for the
/// destructive `remove` / `reset` kinds and `text_primary` for `set` /
/// `change`, plus a `×` close button that takes the same guarded cancel path as
/// Esc / backdrop only while no submit is in flight (dimmed + inert while
/// pending, like the logging dialog header).
fn master_dialog_header(
    kind: MasterDialogKind,
    title: &'static str,
    pending: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    embedded: bool,
) -> Div {
    // Native Auth window: title + close live only in the OS titlebar.
    if embedded {
        let _ = (kind, title, pending, theme, cx);
        return div();
    }
    let title_color = if kind.is_destructive() {
        theme.critical
    } else {
        theme.text_primary
    };
    let mut close = div()
        .id("auth-master-dialog-close")
        .role(Role::Button)
        .aria_label(auth_tr("Close dialog"))
        .size(px(24.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_sm()
        .text_color(theme.text_muted)
        .child("×");
    if pending {
        close = close.opacity(0.4).cursor_not_allowed().on_mouse_down(
            MouseButton::Left,
            cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
        );
    } else {
        close = close
            .cursor_pointer()
            .hover(|style| style.bg(theme.hover_bg).text_color(theme.text_primary))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, window, cx| {
                    cx.stop_propagation();
                    this.cancel_auth_modal(AuthModal::MasterDialog, window, cx);
                }),
            );
    }
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .w_full()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(15.0))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(title_color)
                .child(title),
        )
        .child(close)
}

/// Critical warning banner for the destructive `remove` / `reset`
/// confirmations: critical wash + warning icon (same v2 idiom as the host-key
/// MITM / auth-problem banners). The text spells out the irreversible
/// consequence of the specific kind (`MASTER_REMOVE_WARNING` /
/// `MASTER_RESET_WARNING`).
fn master_dialog_warning_banner(text: &'static str, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_row()
        .items_start()
        .gap_2()
        .w_full()
        .p_3()
        .rounded_md()
        .bg(theme.critical.opacity(0.10))
        .border_1()
        .border_color(theme.critical.opacity(0.45))
        .child(
            div()
                .flex_none()
                .child(icons::icon("warning", 16.0, theme.critical)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(13.0))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(theme.critical)
                .child(auth_tr(text)),
        )
}

/// Floating card shared by the three prompts: centered `overlay_bg` surface,
/// 1 px `menu_border`, `shadow_lg`, 8 px radius, 16 px padding. Clicks inside
/// the card never count as a scrim click (the scrim click cancels).
fn auth_card(
    id: &'static str,
    aria_label: &'static str,
    width: f32,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    embedded: bool,
) -> Stateful<Div> {
    let card = div()
        .id(id)
        .role(Role::Dialog)
        .aria_label(aria_label)
        .occlude()
        .flex()
        .flex_col()
        .gap_3()
        // Button listeners run first in the bubble phase; this handler then
        // stops the event before it reaches the scrim's cancel listener.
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
        );
    // Stage E / E6 (task-86): an independent native Auth window renders the
    // prompt full-bleed: the OS titlebar is the only titlebar, so there is no
    // floating card, no scrim, no border/shadow around the whole content, and
    // the content fills the fixed-size client area with normal padding. Tall
    // prompts scroll inside the window instead of clipping at high DPI. The
    // in-window main-shell fallback keeps the historical centred card.
    if embedded {
        card.w_full()
            .h_full()
            .min_w_0()
            .min_h_0()
            .p_6()
            .bg(theme.window_bg)
            .overflow_y_scroll()
    } else {
        card.gap_3()
            .w(px(width))
            .max_w_full()
            .p_4()
            .rounded_lg()
            .bg(theme.overlay_bg)
            .border_1()
            .border_color(theme.menu_border)
            .shadow_lg()
    }
}

/// Card header: 15 px semibold title + `×` close button that takes the same
/// cancel path as Esc and the scrim.
fn auth_header(
    title: impl Into<SharedString>,
    title_color: Rgba,
    close_id: &'static str,
    modal: AuthModal,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    embedded: bool,
) -> Div {
    // Native Auth window: the prompt title lives in the OS titlebar and the
    // close affordance is the native OS X; never duplicate them in content.
    if embedded {
        let _ = (title, title_color, close_id, modal, theme, cx);
        return div();
    }
    let title: SharedString = title.into();
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .w_full()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_size(px(15.0))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(title_color)
                .child(title),
        )
        .child(
            div()
                .id(close_id)
                .role(Role::Button)
                .aria_label(auth_tr("Close dialog"))
                .size(px(24.0))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .cursor_pointer()
                .text_color(theme.text_muted)
                .hover(|style| style.bg(theme.hover_bg).text_color(theme.text_primary))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _ev, window, cx| {
                        cx.stop_propagation();
                        this.cancel_auth_modal(modal, window, cx);
                    }),
                )
                .child("×"),
        )
}

/// Full-window scrim: `theme.scrim`, centered card, `occlude()` so nothing
/// behind the modal can be hovered or clicked. Left click cancels the active
/// prompt through the Host; right/middle clicks are only swallowed.
fn auth_scrim(
    id: &'static str,
    modal: AuthModal,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    card: Stateful<Div>,
    embedded: bool,
) -> Stateful<Div> {
    // Native Auth window: full-bleed content, no full-window scrim and no
    // click-on-background cancel (the OS X / Esc are the close paths).
    if embedded {
        let _ = (modal, theme.scrim);
        return div()
            .id(id)
            .occlude()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme.window_bg)
            .child(card);
    }
    div()
        .id(id)
        .occlude()
        .absolute()
        .inset_0()
        .flex()
        .items_center()
        .justify_center()
        .p_4()
        .bg(theme.scrim)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _ev, window, cx| {
                cx.stop_propagation();
                this.cancel_auth_modal(modal, window, cx);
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
}

/// Masked secret field. Keyboard input is routed here by the modal's key
/// handler, so the field always shows the focused accent/focus-ring border.
/// The accessibility value is the masked string only — never the plaintext.
fn secret_field(
    id: &'static str,
    masked: &str,
    caret: Caret,
    placeholder: &'static str,
    aria_label: &'static str,
    theme: &Theme,
) -> Stateful<Div> {
    secret_field_with_focus(id, masked, caret, placeholder, aria_label, true, theme)
}

/// [`secret_field`] with explicit focus styling for cards that render more
/// than one masked field. A focused field uses the accent focus-ring border
/// and caret; an unfocused field keeps the neutral input border with no caret.
/// The accessibility value is the masked string only — never the plaintext.
fn secret_field_with_focus(
    id: &'static str,
    masked: &str,
    caret: Caret,
    placeholder: &'static str,
    aria_label: &'static str,
    focused: bool,
    theme: &Theme,
) -> Stateful<Div> {
    let placeholder = auth_tr(placeholder);
    let aria_label = auth_tr(aria_label);
    let mut field = div()
        .id(id)
        .role(Role::PasswordInput)
        .aria_label(aria_label)
        .aria_placeholder(placeholder);
    if !masked.is_empty() {
        field = field.aria_value(SharedString::from(masked.to_owned()));
    }
    let mut field = field
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .w_full()
        .min_h(px(32.0))
        .px_3()
        .py_1()
        .rounded_md()
        .bg(theme.input_bg)
        .border_1()
        .border_color(if focused {
            theme.focus_ring
        } else {
            theme.input_border
        });
    // Stage F / task-4: while an IME composition is being painted in this tool
    // window, the focused field keeps the caret row even when its buffer is
    // still empty, so the inline preedit is visible (the placeholder and its
    // bare trailing caret are hidden meanwhile). Only the masked bullets or the
    // composing text are ever painted; the raw secret never reaches this row.
    let painting_preedit = super::ime_preedit::is_painting();
    if masked.is_empty() && !(focused && painting_preedit) {
        field = field.child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_sm()
                .text_color(theme.text_muted)
                .child(placeholder),
        );
    } else if focused {
        // Focused masked field: shared text_edit paint row over the bullets
        // (one bullet per buffer scalar, so caret indices map 1:1) with the
        // selection wash and a 1px caret at the real caret position. The raw
        // secret never reaches this helper or the accessibility value.
        field = field.child(super::ime_preedit::field_row(
            masked,
            caret,
            14.0,
            theme.text_primary,
            theme.accent,
            theme.accent.opacity(0.32),
        ));
    } else {
        field = field.child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_sm()
                .text_color(theme.text_primary)
                .child(SharedString::from(masked.to_owned())),
        );
    }
    if focused && masked.is_empty() && !painting_preedit {
        field = field.child(div().flex_none().w(px(1.0)).h(px(16.0)).bg(theme.accent));
    }
    field
}

/// MITM warning banner for the `changed` host-key mode (Slint `WinInfoBar`
/// severity error, expressed with v2 tokens: critical wash + critical text).
fn host_key_warning_banner(theme: &Theme) -> Div {
    div()
        .flex()
        .flex_row()
        .items_start()
        .gap_2()
        .w_full()
        .p_2()
        .rounded_md()
        .bg(theme.critical.opacity(0.10))
        .border_1()
        .border_color(theme.critical.opacity(0.45))
        .child(
            div()
                .flex_none()
                .child(icons::icon("warning", 14.0, theme.critical)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .text_color(theme.critical)
                .child(auth_tr(HOST_KEY_CHANGED_WARNING)),
        )
}

/// Label/value row inside the host-key verification block.
fn host_key_detail_row(label: &'static str, value: &str, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_row()
        .items_start()
        .gap_3()
        .w_full()
        .child(
            div()
                .w(px(92.0))
                .flex_none()
                .text_xs()
                .text_color(theme.text_muted)
                .child(label),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .text_color(theme.text_primary)
                .child(SharedString::from(value.to_owned())),
        )
}

/// Identity and accessibility text for one [`auth_prompt_field`].
struct PromptFieldMeta {
    id: SharedString,
    aria_label: SharedString,
    placeholder: &'static str,
}

impl PromptFieldMeta {
    fn new(
        id: impl Into<SharedString>,
        aria_label: impl Into<SharedString>,
        placeholder: &'static str,
    ) -> Self {
        Self {
            id: id.into(),
            aria_label: aria_label.into(),
            placeholder,
        }
    }
}

/// Text field for the multi-method prompt: masked (`Role::PasswordInput`) or
/// plain (`Role::TextInput`), focused accent ring or idle border, and a
/// disabled state (dimmed, no caret) for fields the current option does not
/// use — e.g. the passphrase while ssh-agent is on. The accessibility value is
/// the displayed text only; for masked fields that is the bullet string,
/// never the plaintext. `display` is what is painted (plaintext or one bullet
/// per buffer scalar) and `caret` is in those char coordinates.
fn auth_prompt_field(
    meta: PromptFieldMeta,
    display: &str,
    caret: Caret,
    masked: bool,
    focused: bool,
    enabled: bool,
    theme: &Theme,
) -> Stateful<Div> {
    let PromptFieldMeta {
        id,
        aria_label,
        placeholder,
    } = meta;
    let role = if masked {
        Role::PasswordInput
    } else {
        Role::TextInput
    };
    let mut field = div()
        .id(id)
        .role(role)
        .aria_label(aria_label)
        .aria_placeholder(placeholder);
    if !display.is_empty() {
        field = field.aria_value(SharedString::from(display.to_owned()));
    }
    let mut field = field
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .w_full()
        .min_h(px(32.0))
        .px_3()
        .py_1()
        .rounded_md()
        .bg(theme.input_bg)
        .border_1()
        .border_color(if enabled && focused {
            theme.focus_ring
        } else {
            theme.input_border
        });
    if !enabled {
        field = field.opacity(0.5);
    }
    // Stage F / task-4: the focused, enabled field shows the inline IME
    // preedit even while its buffer is still empty (placeholder + bare caret
    // hidden meanwhile).
    let painting_preedit = super::ime_preedit::is_painting();
    if display.is_empty() && !(enabled && focused && painting_preedit) {
        field = field.child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_sm()
                .text_color(theme.text_muted)
                .child(placeholder),
        );
        if enabled {
            field = field.child(div().flex_none().w(px(1.0)).h(px(16.0)).bg(if focused {
                theme.accent
            } else {
                theme.text_muted
            }));
        }
    } else if enabled && focused {
        // Focused editable field: shared text_edit paint row with selection
        // wash and a 1px caret at the real char-indexed caret position.
        field = field.child(super::ime_preedit::field_row(
            display,
            caret,
            14.0,
            theme.text_primary,
            theme.accent,
            theme.accent.opacity(0.32),
        ));
    } else {
        field = field.child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_sm()
                .text_color(theme.text_primary)
                .child(SharedString::from(display.to_owned())),
        );
        if enabled {
            field = field.child(
                div()
                    .flex_none()
                    .w(px(1.0))
                    .h(px(16.0))
                    .bg(theme.text_muted),
            );
        }
    }
    field
}

/// Error banner for the multi-method prompt: Host problem text and the
/// "no usable method" message use the same critical wash + warning icon as
/// the master-unlock error and the host-key MITM warning.
fn auth_problem_banner(text: &str, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_row()
        .items_start()
        .gap_2()
        .w_full()
        .p_2()
        .rounded_md()
        .bg(theme.critical.opacity(0.10))
        .border_1()
        .border_color(theme.critical.opacity(0.45))
        .child(
            div()
                .flex_none()
                .child(icons::icon("warning", 14.0, theme.critical)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .text_color(theme.critical)
                .child(SharedString::from(text.to_owned())),
        )
}

/// Small v2 switch used by the ssh-agent row (32 × 18 pill, accent when on).
fn prompt_switch(theme: &Theme, on: bool) -> Div {
    div()
        .flex_none()
        .w(px(32.0))
        .h(px(18.0))
        .p(px(2.0))
        .rounded_full()
        .bg(if on { theme.accent } else { theme.control_bg })
        .border_1()
        .border_color(if on { theme.accent } else { theme.border })
        .flex()
        .flex_row()
        .items_center()
        .when(on, |el| el.justify_end())
        .when(!on, |el| el.justify_start())
        .child(div().size(px(12.0)).rounded_full().bg(if on {
            theme.accent_text
        } else {
            theme.text_muted
        }))
}

/// "Remember password" checkbox: the whole row is the hit target
/// (`Role::CheckBox` + `aria_toggled`). Clicking sends
/// `toggle_auth_prompt_remember_password([!remember])`; Tab moves focus onto
/// the row and Enter / Space toggle it too. The checked visual is the
/// Host-projected flag verbatim (never an optimistic local copy).
fn auth_prompt_remember_row(
    remember: bool,
    focused: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let checkbox = div()
        .flex_none()
        .size(px(14.0))
        .flex()
        .items_center()
        .justify_center()
        .rounded_sm()
        .border_1()
        .border_color(if remember { theme.accent } else { theme.border })
        .bg(if remember {
            theme.accent
        } else {
            theme.input_bg
        })
        .text_size(px(10.0))
        .text_color(theme.accent_text)
        .when(remember, |el| el.child("✓"));
    let mut row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .w_full()
        .py_1();
    if focused {
        row = row.bg(theme.hover_bg);
    }
    row.id("auth-prompt-remember-row")
        .role(Role::CheckBox)
        .aria_label(auth_tr("Remember password (checkbox)"))
        .aria_toggled(if remember {
            Toggled::True
        } else {
            Toggled::False
        })
        .cursor_pointer()
        .hover(|style| style.bg(theme.hover_bg))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _ev, window, cx| {
                cx.stop_propagation();
                this.auth_prompt_toggle_remember(window, cx);
            }),
        )
        .child(checkbox)
        .child(
            div()
                .flex_1()
                .text_xs()
                .text_color(theme.text_secondary)
                .child(auth_tr("Remember password")),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.text_muted)
                .child(auth_tr("Saved when you connect.")),
        )
}

/// Password / Public key / Keyboard interactive segmented chooser. Only
/// rendered when more than one usable method is offered; each segment sends
/// its Host method index via `select_auth_prompt_method([index])`.
fn auth_prompt_method_chooser(
    view: &AuthView,
    methods: &[PromptMethod],
    focused: Option<i32>,
    theme: &Theme,
    cx: &mut Context<ShellView>,
) -> Div {
    let mut seg = div()
        .flex()
        .flex_row()
        .items_center()
        .gap_0p5()
        .w_full()
        .p_0p5()
        .rounded_md()
        .bg(theme.control_bg)
        .border_1()
        .border_color(theme.border);
    for method in methods {
        let index = method.index();
        let label = auth_tr(method.label());
        let selected = index == view.auth_prompt_selected_method;
        let focused = focused == Some(index);
        let item = div()
            .id(SharedString::from(format!("auth-prompt-method-{index}")))
            .role(Role::ListItem)
            .aria_label(SharedString::from(auth_fmt(
                "Use {0} authentication",
                &[label],
            )))
            .aria_selected(selected)
            .flex_1()
            .h(px(26.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded_sm()
            .text_xs()
            .cursor_pointer()
            .when(selected, |el| {
                el.bg(theme.accent_soft)
                    .text_color(theme.accent)
                    .font_weight(gpui::FontWeight::SEMIBOLD)
            })
            .when(!selected, |el| {
                el.text_color(theme.text_secondary)
                    .hover(|style| style.bg(theme.hover_bg).text_color(theme.text_primary))
            })
            .when(focused, |el| el.border_1().border_color(theme.focus_ring))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, window, cx| {
                    cx.stop_propagation();
                    this.dispatch(select_auth_prompt_method_action(index), window, cx);
                }),
            )
            .child(label);
        seg = seg.child(item);
    }
    seg
}

/// Managed-key list for the public-key method. Rows are clickable only while
/// ssh-agent is off (Slint disables the list when agent is on); a click sends
/// `select_auth_prompt_key([index])` and the Host projection moves the
/// selection. Empty state explains the two real options left in the GPUI
/// shell: ssh-agent, or a key managed by the Host.
fn auth_prompt_key_list(
    view: &AuthView,
    focused_key: Option<usize>,
    theme: &Theme,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let use_agent = view.auth_prompt_use_agent;
    let mut list = div()
        .id("auth-prompt-key-list")
        .flex()
        .flex_col()
        .gap_0p5()
        .w_full()
        .max_h(px(240.0))
        .p_1()
        .rounded_md()
        .bg(theme.input_bg)
        .border_1()
        .border_color(theme.border)
        .overflow_y_scroll();
    if view.auth_prompt_key_options.is_empty() {
        return list.child(
            div()
                .w_full()
                .px_2()
                .py_2()
                .text_xs()
                .text_color(theme.text_muted)
                .child(auth_tr(
                    "No managed private key is configured. Enable ssh-agent, or add a key to the Host.",
                )),
        );
    }
    for (index, option) in view.auth_prompt_key_options.iter().enumerate() {
        let selected = view.auth_prompt_selected_key_index == index as i32;
        let focused = focused_key == Some(index);
        let mut row = div()
            .id(SharedString::from(format!("auth-prompt-key-{index}")))
            .role(Role::ListItem)
            .aria_label(SharedString::from(auth_fmt(
                "Use key {0}",
                &[&option.label],
            )))
            .aria_selected(selected)
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .w_full()
            .px_2()
            .py_1p5()
            .rounded_sm()
            .when(selected, |el| el.bg(theme.accent_soft))
            .when(focused, |el| el.border_1().border_color(theme.focus_ring))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_primary)
                            .when(selected, |el| el.font_weight(gpui::FontWeight::SEMIBOLD))
                            .child(SharedString::from(option.label.clone())),
                    )
                    .child(accessibility::with_tooltip(
                        div()
                            .id(SharedString::from(format!(
                                "auth-prompt-key-detail-{index}"
                            )))
                            .text_xs()
                            .text_color(theme.text_muted)
                            .font_family("Consolas")
                            .truncate()
                            .child(SharedString::from(option.detail.clone())),
                        SharedString::from(option.detail.clone()),
                        theme,
                    )),
            );
        if use_agent {
            row = row.opacity(0.4);
        } else {
            row = row
                .cursor_pointer()
                .hover(|style| style.bg(theme.hover_bg))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _ev, window, cx| {
                        cx.stop_propagation();
                        this.auth_dialogs.prompt_stop = AuthPromptStop::Key(index);
                        this.auth_dialogs.prompt_remember_focus = false;
                        this.dispatch(select_auth_prompt_key_action(index as i32), window, cx);
                    }),
                );
        }
        list = list.child(row);
    }
    list
}

/// ssh-agent row: whole row is the hit target (`Role::Switch` +
/// `aria_toggled`); toggling sends `toggle_auth_prompt_use_agent([!current])`.
fn auth_prompt_agent_row(
    use_agent: bool,
    focused: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    div()
        .id("auth-prompt-agent-row")
        .role(Role::Switch)
        .aria_label(auth_tr("Use ssh-agent"))
        .aria_toggled(if use_agent {
            Toggled::True
        } else {
            Toggled::False
        })
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .w_full()
        .py_1()
        .rounded_sm()
        .when(focused, |el| el.border_1().border_color(theme.focus_ring))
        .cursor_pointer()
        .hover(|style| style.bg(theme.hover_bg))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _ev, window, cx| {
                cx.stop_propagation();
                this.auth_dialogs.prompt_stop = AuthPromptStop::Agent;
                this.auth_dialogs.prompt_remember_focus = false;
                this.dispatch(toggle_auth_prompt_use_agent_action(!use_agent), window, cx);
            }),
        )
        .child(
            div()
                .flex_1()
                .text_xs()
                .text_color(theme.text_secondary)
                .child(auth_tr("ssh-agent")),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.text_muted)
                .child(if use_agent {
                    auth_tr("Use")
                } else {
                    auth_tr("Don't use")
                }),
        )
        .child(prompt_switch(theme, use_agent))
}

/// Password method body: masked local field + interactive Remember checkbox.
/// Clicking the password field returns keyboard focus from the Remember row
/// to the password buffer.
fn auth_prompt_password_section(
    view: &AuthView,
    state: &AuthDialogsState,
    theme: &Theme,
    cx: &mut Context<ShellView>,
) -> Div {
    let masked = masked_password(&state.prompt_password);
    let stop = auth_prompt_effective_stop(view, state);
    let remember_focused = stop == AuthPromptStop::Remember;
    let field_focused = stop.is_body() && !remember_focused;
    div()
        .flex()
        .flex_col()
        .gap_2()
        .w_full()
        .child(
            div()
                .text_xs()
                .text_color(theme.text_secondary)
                .child(auth_tr("Password")),
        )
        .child(
            auth_prompt_field(
                PromptFieldMeta::new(
                    "auth-prompt-password",
                    auth_tr("Password"),
                    auth_tr("Password"),
                ),
                &masked,
                state.prompt_password_caret,
                true,
                field_focused,
                true,
                theme,
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, _window, cx| {
                    cx.stop_propagation();
                    if this.auth_dialogs.prompt_remember_focus
                        || this.auth_dialogs.prompt_stop != AuthPromptStop::Field
                    {
                        this.auth_dialogs.prompt_remember_focus = false;
                        this.auth_dialogs.prompt_stop = AuthPromptStop::Field;
                        cx.notify();
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, ev: &gpui::MouseDownEvent, _window, cx| {
                    cx.stop_propagation();
                    // Right-click edits the password field: return focus from
                    // the Remember row first so the menu acts on the buffer.
                    this.auth_dialogs.prompt_remember_focus = false;
                    this.open_text_context_menu(
                        crate::view::text_context_menu::TextMenuTarget::AuthField,
                        ev.position.x.as_f32(),
                        ev.position.y.as_f32(),
                        cx,
                    );
                }),
            ),
        )
        .child(auth_prompt_remember_row(
            view.auth_prompt_remember_password,
            remember_focused,
            theme,
            cx,
        ))
}

// ---- Native private-key file picker (Windows) ------------------------------
//
// AuthPrompt public-key "Browse…" runs the real Win32 open-file dialog. Like
// the session-editor icon picker, `GetOpenFileNameW` runs its own modal message
// loop, so it is invoked on GPUI's background executor (`cx.spawn_in` +
// `background_executor().spawn`) and its result is applied on the foreground;
// calling it inside a click listener would re-enter GPUI while a mutable App
// borrow is held. The picked path goes to the Host via
// `set_auth_prompt_key_path` (Host owns the draft and clears any managed-key
// selection); cancel sends nothing.
#[cfg(windows)]
mod key_picker {
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST,
        OPENFILENAMEW,
    };

    /// True when Browse can open a real native picker on this target.
    pub(super) const AVAILABLE: bool = true;

    /// `lpstrFilter`: (label, globs) pairs as NUL-separated UTF-16, terminated
    /// by a double NUL. OpenSSH private keys often have no extension
    /// (`id_ed25519`), so `All files` is always offered.
    fn filter_wide() -> Vec<u16> {
        let mut wide: Vec<u16> = Vec::new();
        let key_files = super::auth_tr(
            "Private key files (*.pem;*.key;*.ppk;*.id_rsa;*.id_ed25519;*.id_ecdsa)",
        );
        let all_files = super::auth_tr("All files (*.*)");
        for part in [
            key_files,
            "*.pem;*.key;*.ppk;*.id_rsa;*.id_ed25519;*.id_ecdsa",
            all_files,
            "*.*",
        ] {
            wide.extend(part.encode_utf16());
            wide.push(0);
        }
        wide.push(0);
        wide
    }

    /// Show the native open-file dialog, pre-filled with `current` when it is
    /// non-empty. Returns the chosen absolute path, or `None` when the user
    /// cancels / closes the dialog.
    #[allow(unsafe_code)] // SAFETY contract documented on the Win32 calls below
    pub(super) fn pick(current: &str) -> Option<String> {
        let mut file_buffer = vec![0u16; 32768];
        let existing: Vec<u16> = current.trim().encode_utf16().collect();
        let existing_len = existing.len().min(file_buffer.len() - 1);
        file_buffer[..existing_len].copy_from_slice(&existing[..existing_len]);
        file_buffer[existing_len] = 0;

        let filter = filter_wide();
        let title: Vec<u16> = super::auth_tr("Choose a private key file")
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();

        // SAFETY: `ofn` is a zeroed OPENFILENAMEW whose pointer fields point at
        // live buffers that outlive the call; `lStructSize` and `nMaxFile`
        // describe them. The dialog writes only into `file_buffer` up to its
        // length. `hwndOwner` is null: the dialog is a top-level window created
        // by this background-executor thread (not the GPUI UI thread, holds no
        // GPUI borrow); it becomes foreground on its own and runs a private
        // modal message loop until it closes. `prompt_key_pick_in_flight`
        // guarantees only one such dialog at a time.
        let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
        ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
        ofn.lpstrFilter = filter.as_ptr();
        ofn.nFilterIndex = 1;
        ofn.lpstrFile = file_buffer.as_mut_ptr();
        ofn.nMaxFile = file_buffer.len() as u32;
        ofn.lpstrTitle = title.as_ptr();
        ofn.Flags = OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
        let picked = unsafe { GetOpenFileNameW(&mut ofn) };
        if picked == 0 {
            return None;
        }
        let end = file_buffer
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(file_buffer.len());
        if end == 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&file_buffer[..end]))
    }
}

#[cfg(not(windows))]
mod key_picker {
    /// No native picker is wired for this target; Browse stays disabled.
    pub(super) const AVAILABLE: bool = false;

    pub(super) fn pick(_current: &str) -> Option<String> {
        None
    }
}

/// Public-key method body: managed-key list + current selection label,
/// native-picker "Browse…" for a key file, masked passphrase field and
/// ssh-agent switch. The list, Browse and passphrase are disabled while
/// ssh-agent is on.
fn auth_prompt_publickey_section(
    view: &AuthView,
    state: &AuthDialogsState,
    theme: &Theme,
    cx: &mut Context<ShellView>,
) -> Div {
    let use_agent = view.auth_prompt_use_agent;
    let masked = masked_password(&state.prompt_passphrase);
    let stop = auth_prompt_effective_stop(view, state);
    let body_focused = stop.is_body();
    let focused_key = match stop {
        AuthPromptStop::Key(index) => Some(index),
        _ => None,
    };
    let selected_label = view.auth_prompt_selected_key_label.trim().to_owned();
    let browse_enabled = auth_prompt_key_browse_enabled(
        state.prompt_key_pick_in_flight,
        selected_prompt_method(view) == Some(PromptMethod::PublicKey),
        use_agent,
    );
    let label_text = if selected_label.is_empty() {
        auth_tr("No key selected").to_owned()
    } else {
        selected_label
    };
    div()
        .flex()
        .flex_col()
        .gap_3()
        .w_full()
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .w_full()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.text_secondary)
                        .child(auth_tr("Private key")),
                )
                .child(auth_prompt_key_list(view, focused_key, theme, cx))
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child(SharedString::from(label_text)),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .w_full()
                        .child(auth_button(
                            "auth-prompt-browse-key",
                            "Browse…",
                            AuthButtonKind::Secondary,
                            browse_enabled,
                            stop == AuthPromptStop::Browse,
                            theme,
                            cx,
                            |this, window, cx| {
                                this.auth_dialogs.prompt_stop = AuthPromptStop::Browse;
                                this.auth_dialogs.prompt_remember_focus = false;
                                this.auth_prompt_browse_key(window, cx);
                                cx.notify();
                            },
                        )),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .w_full()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.text_secondary)
                        .child(auth_tr("Key passphrase")),
                )
                .child(
                    auth_prompt_field(
                        PromptFieldMeta::new(
                            "auth-prompt-passphrase",
                            auth_tr("Key passphrase"),
                            auth_tr("Optional"),
                        ),
                        &masked,
                        state.prompt_passphrase_caret,
                        true,
                        !use_agent && body_focused,
                        !use_agent,
                        theme,
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _ev, _window, cx| {
                            cx.stop_propagation();
                            if !this.state().auth.auth_prompt_use_agent
                                && this.auth_dialogs.prompt_stop != AuthPromptStop::Field
                            {
                                this.auth_dialogs.prompt_stop = AuthPromptStop::Field;
                                this.auth_dialogs.prompt_remember_focus = false;
                                cx.notify();
                            }
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|this, ev: &gpui::MouseDownEvent, _window, cx| {
                            cx.stop_propagation();
                            this.open_text_context_menu(
                                crate::view::text_context_menu::TextMenuTarget::AuthField,
                                ev.position.x.as_f32(),
                                ev.position.y.as_f32(),
                                cx,
                            );
                        }),
                    ),
                ),
        )
        .child(auth_prompt_agent_row(
            use_agent,
            stop == AuthPromptStop::Agent,
            theme,
            cx,
        ))
}

/// Keyboard-interactive body: optional round caption (with final-round
/// marker), challenge name / instruction, then one labelled field per prompt.
/// `echo == false` fields are masked; `echo == true` fields are plain text.
/// The focused field carries the accent ring/caret; clicking a field or
/// Tab / Shift+Tab / Up / Down moves focus.
fn auth_prompt_keyboard_section(
    view: &AuthView,
    state: &AuthDialogsState,
    theme: &Theme,
    cx: &mut Context<ShellView>,
) -> Div {
    let prompts = &view.auth_prompt_challenge_prompts;
    let focus = if prompts.is_empty() {
        0
    } else {
        state.prompt_focus.min(prompts.len() - 1)
    };
    let stop = auth_prompt_effective_stop(view, state);
    let body_focused = stop.is_body();
    let mut section = div().flex().flex_col().gap_3().w_full();
    if let Some(round) = prompt_round_label_tr(view) {
        section = section.child(
            div()
                .w_full()
                .text_xs()
                .text_color(theme.text_muted)
                .child(SharedString::from(round)),
        );
    }
    let name = view.auth_prompt_challenge_name.trim();
    if !name.is_empty() {
        section = section.child(
            div()
                .w_full()
                .text_sm()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .child(SharedString::from(name.to_owned())),
        );
    }
    let instruction = view.auth_prompt_challenge_instruction.trim();
    if !instruction.is_empty() {
        section = section.child(
            div()
                .w_full()
                .text_xs()
                .text_color(theme.text_secondary)
                .child(SharedString::from(instruction.to_owned())),
        );
    }
    if prompts.is_empty() {
        return section.child(
            div()
                .w_full()
                .text_xs()
                .text_color(theme.text_muted)
                .child(auth_tr("Waiting for the server challenge…")),
        );
    }
    for (index, question) in prompts.iter().enumerate() {
        let answer = state
            .prompt_answers
            .get(index)
            .cloned()
            .unwrap_or_else(|| question.answer.clone());
        let (display, masked) = prompt_question_display(question, &answer);
        let caret = state.prompt_answer_caret(index, &answer);
        let field = auth_prompt_field(
            PromptFieldMeta::new(
                format!("auth-prompt-answer-{index}"),
                prompt_answer_aria_tr(index, prompts.len(), &question.text),
                auth_tr("Answer"),
            ),
            &display,
            caret,
            masked,
            body_focused && index == focus,
            true,
            theme,
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _ev, _window, cx| {
                cx.stop_propagation();
                if this.auth_dialogs.prompt_focus != index
                    || this.auth_dialogs.prompt_stop != AuthPromptStop::Answer(index)
                {
                    this.auth_dialogs.prompt_focus = index;
                    this.auth_dialogs.prompt_stop = AuthPromptStop::Answer(index);
                    this.auth_dialogs.prompt_remember_focus = false;
                    cx.notify();
                }
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, ev: &gpui::MouseDownEvent, _window, cx| {
                cx.stop_propagation();
                // Right-clicking an answer focuses it so the shared menu and
                // its synthetic Ctrl+A/C/X/V act on the clicked field.
                this.auth_dialogs.prompt_focus = index;
                this.auth_dialogs.prompt_stop = AuthPromptStop::Answer(index);
                this.auth_dialogs.prompt_remember_focus = false;
                this.open_text_context_menu(
                    crate::view::text_context_menu::TextMenuTarget::AuthField,
                    ev.position.x.as_f32(),
                    ev.position.y.as_f32(),
                    cx,
                );
            }),
        );
        section = section.child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .w_full()
                .child(
                    div()
                        .w_full()
                        .text_xs()
                        .text_color(theme.text_secondary)
                        .child(SharedString::from(question.text.clone())),
                )
                .child(field),
        );
    }
    section
}

// ---------------------------------------------------------------------------
// ShellView integration
// ---------------------------------------------------------------------------

impl ShellView {
    pub(crate) fn auth_dialogs_visible(&self) -> bool {
        self.state().auth.any_visible()
    }

    /// Context-menu capability snapshot for the focused Auth single-line field
    /// (Stage E / task-87). Every Auth secret buffer is masked: `masked = true`
    /// makes the shared menu disable Cut / Copy so no password, passphrase,
    /// master password or non-echo challenge answer can ever reach the
    /// clipboard. Only a plaintext (`echo == true`) keyboard-interactive answer
    /// is non-masked and may be copied / cut. `editable` is false for the host
    /// key prompt, the fieldless reset confirmation, a disabled passphrase
    /// (ssh-agent on) and when no prompt method is usable.
    pub(crate) fn auth_text_menu_caps(&self) -> crate::view::text_context_menu::TextMenuCaps {
        use crate::view::text_context_menu::TextMenuCaps;
        let view = &self.state().auth;
        let caps =
            |has_selection: bool, has_text: bool, editable: bool, masked: bool| -> TextMenuCaps {
                TextMenuCaps {
                    has_selection,
                    has_text,
                    editable,
                    masked,
                    paste_available: false,
                }
            };
        match active_auth_modal(view) {
            None | Some(AuthModal::HostKey) => TextMenuCaps::default(),
            Some(AuthModal::Password) => caps(
                self.auth_dialogs.password_input_caret.has_selection(),
                !self.auth_dialogs.password_input.is_empty(),
                true,
                true,
            ),
            Some(AuthModal::MasterUnlock) => caps(
                self.auth_dialogs.master_input_caret.has_selection(),
                !self.auth_dialogs.master_input.is_empty(),
                true,
                true,
            ),
            Some(AuthModal::MasterDialog) => {
                let Some(kind) = master_dialog_kind(view) else {
                    return TextMenuCaps::default();
                };
                if self.auth_dialogs.reset_pending || master_dialog_fields(kind).is_empty() {
                    return TextMenuCaps::default();
                }
                let field = self.auth_dialogs.focused_master_field(kind);
                caps(
                    self.auth_dialogs.master_dialog_caret(field).has_selection(),
                    !self.auth_dialogs.master_dialog_text(field).is_empty(),
                    true,
                    true,
                )
            }
            Some(AuthModal::AuthPrompt) => match selected_prompt_method(view) {
                Some(PromptMethod::Password) => caps(
                    self.auth_dialogs.prompt_password_caret.has_selection(),
                    !self.auth_dialogs.prompt_password.is_empty(),
                    true,
                    true,
                ),
                Some(PromptMethod::PublicKey) => {
                    let editable = !view.auth_prompt_use_agent;
                    caps(
                        editable && self.auth_dialogs.prompt_passphrase_caret.has_selection(),
                        editable && !self.auth_dialogs.prompt_passphrase.is_empty(),
                        editable,
                        true,
                    )
                }
                Some(PromptMethod::KeyboardInteractive) => {
                    let Some(index) = focused_prompt_answer(
                        self.auth_dialogs.prompt_focus,
                        self.auth_dialogs.prompt_answers.len(),
                    ) else {
                        return TextMenuCaps::default();
                    };
                    let answer = &self.auth_dialogs.prompt_answers[index];
                    let echo = view
                        .auth_prompt_challenge_prompts
                        .get(index)
                        .is_some_and(|question| question.echo);
                    caps(
                        self.auth_dialogs
                            .prompt_answer_caret(index, answer)
                            .has_selection(),
                        !answer.is_empty(),
                        true,
                        !echo,
                    )
                }
                None => TextMenuCaps::default(),
            },
        }
    }

    pub(crate) fn auth_dialog_overlay(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let modal = active_auth_modal(&self.state().auth)?;
        // Stage E / E6 (task-86): the independent native Auth window renders
        // the prompt full-bleed (OS titlebar is the only titlebar).
        let embedded = self.tool_kind.is_some();
        if modal == AuthModal::MasterDialog {
            // Defensive sync + pending resolution before painting (same idiom
            // as the logging / session-editor overlays): a Host error id, the
            // worker's failure status or the 6 s timeout resolves an in-flight
            // submit even if no new projection arrived. `set_state` also syncs.
            let view = self.state().auth.clone();
            self.auth_dialogs.sync_at(&view, Instant::now());
            let status_text = self.state().status.status_text.clone();
            self.auth_dialogs.observe_reset_status(&status_text);
            self.auth_dialogs.observe_reset_timeout(Instant::now());
        }
        Some(match modal {
            AuthModal::MasterDialog => self.master_dialog_overlay(theme, cx, embedded),
            AuthModal::Password => self.password_prompt_overlay(theme, cx, embedded),
            AuthModal::HostKey => self.host_key_prompt_overlay(theme, cx, embedded),
            AuthModal::MasterUnlock => self.master_unlock_overlay(theme, cx, embedded),
            AuthModal::AuthPrompt => self.auth_prompt_overlay(theme, cx, embedded),
        })
    }

    /// Keyboard routing while an authentication prompt is visible.
    ///
    /// The root handler calls this before every other modal, the popup layer,
    /// Quick Connect and the terminal; returning `true` makes it stop
    /// propagation (which also prevents Windows `TranslateMessage` from
    /// turning the key into a `WM_CHAR` for the terminal's input handler). So
    /// every key — including unknown named keys and command chords — is
    /// consumed here and none can leak behind the prompt.
    pub(crate) fn handle_auth_dialog_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(modal) = active_auth_modal(&self.state().auth) else {
            // Defensive: the root handler only calls this while a prompt is
            // projected. If the flag flipped in between, still consume the key
            // rather than letting it fall through to the terminal.
            return true;
        };
        if modal == AuthModal::MasterDialog {
            // The master-password sub-dialog (all four kinds) owns every key,
            // including while the unlock modal or Settings is still projected
            // underneath; see `handle_master_dialog_key`.
            return self.handle_master_dialog_key(ev, window, cx);
        }
        if modal == AuthModal::AuthPrompt {
            // The multi-method prompt has several editable fields (password /
            // passphrase / one per keyboard-interactive question) and its own
            // focus handling, so it routes the whole key event itself and
            // still consumes every key.
            return self.handle_auth_prompt_key(ev, window, cx);
        }
        let keystroke = &ev.keystroke;
        let modifiers = keystroke.modifiers;

        // Which stop owns the ring. Only the focused field accepts edits;
        // when a button owns the ring Enter / Space activate that button.
        let field_focused = match modal {
            AuthModal::Password => {
                self.auth_dialogs.password_focus == PasswordPromptFocus::Password
            }
            AuthModal::MasterUnlock => {
                self.auth_dialogs.master_unlock_focus == MasterUnlockFocus::Field
            }
            _ => false,
        };

        // Dead keys / compose starts follow the same policy as Quick Connect
        // and the terminal (`prefer_character_input`): only AltGr appends its
        // produced character; every other prefer-character key is swallowed
        // without typing the dead accent.
        if let Some(text) = quick_connect_prefer_text(
            ev.prefer_character_input,
            modifiers.control,
            modifiers.alt,
            keystroke.key_char.as_deref(),
        ) {
            if let Some(text) = text.filter(|_| field_focused) {
                self.auth_append_text(modal, text, window, cx);
            }
            return true;
        }

        if modifiers.control || modifiers.alt || modifiers.platform {
            let plain_ctrl = modifiers.control && !modifiers.alt && !modifiers.platform;
            let letter = |target: char| {
                let target = target.to_string();
                keystroke.key.eq_ignore_ascii_case(&target)
                    || keystroke
                        .key_char
                        .as_deref()
                        .is_some_and(|ch| ch.eq_ignore_ascii_case(&target))
            };
            if plain_ctrl && field_focused {
                if letter('v') {
                    // Ctrl+V: paste into the secret buffer as single-line text
                    // (control characters / newlines are dropped, never sent).
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        self.auth_append_text(modal, &text, window, cx);
                    }
                } else if letter('a') {
                    // Ctrl+A: select the whole masked buffer (local only).
                    self.auth_select_all(modal, cx);
                } else if letter('c') || letter('x') {
                    // Masked secret fields: Ctrl+C / Ctrl+X are strict no-ops so
                    // the clipboard can never receive the password.
                } else {
                    // Ctrl+arrows / Ctrl+Home / Ctrl+End: word / edge jumps.
                    let motion = match keystroke.key.as_str() {
                        "left" | "arrowleft" | "arrow_left" => Some(Motion::WordLeft),
                        "right" | "arrowright" | "arrow_right" => Some(Motion::WordRight),
                        "home" => Some(Motion::Home),
                        "end" => Some(Motion::End),
                        _ => None,
                    };
                    if let Some(motion) = motion {
                        self.auth_move_caret(modal, motion, modifiers.shift, cx);
                    }
                }
            }
            // Every other chord is swallowed so no terminal shortcut, menu or
            // Quick Connect action can fire behind the modal.
            return true;
        }

        match keystroke.key.as_str() {
            "escape" | "esc" => self.cancel_auth_modal(modal, window, cx),
            "enter" | "return" => {
                if field_focused {
                    for action in enter_actions(
                        modal,
                        &self.auth_dialogs.password_input,
                        &self.auth_dialogs.master_input,
                    ) {
                        self.dispatch(action, window, cx);
                    }
                } else {
                    self.activate_auth_button(modal, false, window, cx);
                }
            }
            "tab" => {
                self.auth_focus_step(modal, !modifiers.shift, cx);
            }
            "backspace" | "bs" => {
                if field_focused {
                    self.auth_backspace(modal, window, cx);
                }
            }
            "delete" | "del" => {
                if field_focused {
                    self.auth_delete(modal, window, cx);
                }
            }
            "left" | "arrowleft" | "arrow_left" | "right" | "arrowright" | "arrow_right"
            | "home" | "end" => {
                if field_focused {
                    let motion = match keystroke.key.as_str() {
                        "left" | "arrowleft" | "arrow_left" => Motion::Left,
                        "right" | "arrowright" | "arrow_right" => Motion::Right,
                        "home" => Motion::Home,
                        _ => Motion::End,
                    };
                    self.auth_move_caret(modal, motion, modifiers.shift, cx);
                }
            }
            "space" => {
                if field_focused {
                    self.auth_append_text(modal, " ", window, cx);
                } else {
                    // Enter and Space both activate the focused button only;
                    // the host-key card has no text field, so its buttons are
                    // the only stops.
                    self.activate_auth_button(modal, true, window, cx);
                }
            }
            _ => {
                if field_focused {
                    if let Some(text) = keystroke
                        .key_char
                        .as_deref()
                        .filter(|text| !text.is_empty())
                    {
                        self.auth_append_text(modal, text, window, cx);
                    } else if keystroke.key.chars().count() == 1 {
                        let text = keystroke.key.clone();
                        self.auth_append_text(modal, &text, window, cx);
                    }
                }
                // Named navigation/media keys are consumed, never typed as
                // their key names.
            }
        }
        true
    }

    /// Move the focus ring of a simple auth card (`Password`, `HostKey`,
    /// `MasterUnlock`) one Tab stop forward/backward with wrap-around.
    fn auth_focus_step(&mut self, modal: AuthModal, forward: bool, cx: &mut Context<Self>) {
        match modal {
            AuthModal::Password => {
                let can_connect = !self.auth_dialogs.password_input.is_empty();
                self.auth_dialogs.password_focus = password_prompt_focus_step(
                    self.auth_dialogs.password_focus,
                    forward,
                    can_connect,
                );
            }
            AuthModal::HostKey => {
                let kind =
                    HostKeyKind::from_mode_text(&self.state().auth.host_key_prompt_mode_text);
                self.auth_dialogs.host_key_focus = host_key_focus_step(
                    self.auth_dialogs.host_key_focus,
                    forward,
                    &host_key_actions(kind),
                );
            }
            AuthModal::MasterUnlock => {
                self.auth_dialogs.master_unlock_focus =
                    master_unlock_focus_step(self.auth_dialogs.master_unlock_focus, forward);
            }
            AuthModal::AuthPrompt | AuthModal::MasterDialog => return,
        }
        cx.notify();
    }

    /// Activate the button that currently owns the ring on a simple auth card.
    /// `space` is accepted for symmetry with Enter; both only ever act on the
    /// focused stop (the host-key default is Cancel Connection, never Trust).
    fn activate_auth_button(
        &mut self,
        modal: AuthModal,
        space: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _ = space;
        match modal {
            AuthModal::Password => match password_prompt_activation(
                self.auth_dialogs.password_focus,
                !self.auth_dialogs.password_input.is_empty(),
            ) {
                PasswordPromptActivation::Submit => self.submit_password_input(window, cx),
                PasswordPromptActivation::Cancel => {
                    self.cancel_auth_modal(AuthModal::Password, window, cx)
                }
                PasswordPromptActivation::None => {}
            },
            AuthModal::HostKey => {
                let kind =
                    HostKeyKind::from_mode_text(&self.state().auth.host_key_prompt_mode_text);
                let actions = host_key_actions(kind);
                match host_key_activation(self.auth_dialogs.host_key_focus, &actions) {
                    HostKeyActivation::Cancel => {
                        self.cancel_auth_modal(AuthModal::HostKey, window, cx)
                    }
                    HostKeyActivation::TrustOnce => {
                        self.dispatch(trust_host_key_once_action(), window, cx)
                    }
                    HostKeyActivation::CopyDetails => {
                        let text = host_key_copy_details_text_tr(&self.state().auth);
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                    HostKeyActivation::TrustSave => {
                        self.dispatch(trust_host_key_and_save_action(), window, cx)
                    }
                    HostKeyActivation::None => {}
                }
            }
            AuthModal::MasterUnlock => {
                match master_unlock_activation(self.auth_dialogs.master_unlock_focus) {
                    MasterUnlockActivation::Submit => self.submit_master_unlock_input(window, cx),
                    MasterUnlockActivation::Forgot => {
                        self.dispatch(forgot_master_password_action(), window, cx)
                    }
                    MasterUnlockActivation::Quit => self.dispatch(ShellAction::Quit, window, cx),
                }
            }
            AuthModal::AuthPrompt | AuthModal::MasterDialog => {}
        }
    }

    /// Append text at the active secret buffer's caret and re-render. For the
    /// master unlock modal every change also sends the full buffer to the Host
    /// (`update_master_password_unlock_password`), which is the field owner.
    fn auth_append_text(
        &mut self,
        modal: AuthModal,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let filtered = filter_single_line_input(text);
        if filtered.is_empty() {
            return;
        }
        let changed = match modal {
            AuthModal::Password => text_edit::insert(
                &mut self.auth_dialogs.password_input,
                &mut self.auth_dialogs.password_input_caret,
                &filtered,
            ),
            AuthModal::MasterUnlock => text_edit::insert(
                &mut self.auth_dialogs.master_input,
                &mut self.auth_dialogs.master_input_caret,
                &filtered,
            ),
            AuthModal::HostKey | AuthModal::AuthPrompt | AuthModal::MasterDialog => false,
        };
        if !changed {
            return;
        }
        if modal == AuthModal::MasterUnlock {
            let action = update_master_password_action(&self.auth_dialogs.master_input);
            self.dispatch(action, window, cx);
        }
        cx.notify();
    }

    /// Backspace in the active secret buffer; sends the updated (possibly
    /// empty) full value to the Host for the master unlock modal.
    fn auth_backspace(&mut self, modal: AuthModal, window: &mut Window, cx: &mut Context<Self>) {
        let changed = match modal {
            AuthModal::Password => text_edit::backspace(
                &mut self.auth_dialogs.password_input,
                &mut self.auth_dialogs.password_input_caret,
            ),
            AuthModal::MasterUnlock => text_edit::backspace(
                &mut self.auth_dialogs.master_input,
                &mut self.auth_dialogs.master_input_caret,
            ),
            AuthModal::HostKey | AuthModal::AuthPrompt | AuthModal::MasterDialog => false,
        };
        self.auth_sync_secret(modal, changed, window, cx);
    }

    /// Delete forward in the active secret buffer; syncs the master unlock
    /// buffer to the Host.
    fn auth_delete(&mut self, modal: AuthModal, window: &mut Window, cx: &mut Context<Self>) {
        let changed = match modal {
            AuthModal::Password => text_edit::delete(
                &mut self.auth_dialogs.password_input,
                &mut self.auth_dialogs.password_input_caret,
            ),
            AuthModal::MasterUnlock => text_edit::delete(
                &mut self.auth_dialogs.master_input,
                &mut self.auth_dialogs.master_input_caret,
            ),
            AuthModal::HostKey | AuthModal::AuthPrompt | AuthModal::MasterDialog => false,
        };
        self.auth_sync_secret(modal, changed, window, cx);
    }

    /// Shared post-edit sync for the password prompt / master unlock buffers:
    /// only the master unlock buffer has a Host owner (`update_master_password`).
    fn auth_sync_secret(
        &mut self,
        modal: AuthModal,
        changed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !changed {
            return;
        }
        if modal == AuthModal::MasterUnlock {
            let action = update_master_password_action(&self.auth_dialogs.master_input);
            self.dispatch(action, window, cx);
        }
        cx.notify();
    }

    /// Caret movement / selection in the active masked buffer (local only; no
    /// Host call — the buffer text does not change).
    fn auth_move_caret(
        &mut self,
        modal: AuthModal,
        motion: Motion,
        extend: bool,
        cx: &mut Context<Self>,
    ) {
        let moved = match modal {
            AuthModal::Password => text_edit::move_caret(
                &self.auth_dialogs.password_input,
                &mut self.auth_dialogs.password_input_caret,
                motion,
                extend,
            ),
            AuthModal::MasterUnlock => text_edit::move_caret(
                &self.auth_dialogs.master_input,
                &mut self.auth_dialogs.master_input_caret,
                motion,
                extend,
            ),
            AuthModal::HostKey | AuthModal::AuthPrompt | AuthModal::MasterDialog => false,
        };
        if moved {
            cx.notify();
        }
    }

    /// Ctrl+A in the active masked buffer (local only).
    fn auth_select_all(&mut self, modal: AuthModal, cx: &mut Context<Self>) {
        let selected = match modal {
            AuthModal::Password => text_edit::select_all(
                &self.auth_dialogs.password_input,
                &mut self.auth_dialogs.password_input_caret,
            ),
            AuthModal::MasterUnlock => text_edit::select_all(
                &self.auth_dialogs.master_input,
                &mut self.auth_dialogs.master_input_caret,
            ),
            AuthModal::HostKey | AuthModal::AuthPrompt | AuthModal::MasterDialog => false,
        };
        if selected {
            cx.notify();
        }
    }

    /// Esc / scrim / header close: dispatch the Host cancel call for the active
    /// modal. The prompt (and the local buffer via `sync`) disappears only when
    /// the Host projection says so. The reset confirmation is guarded: its
    /// cancel is refused while a submit is in flight or when the reset kind is
    /// not actually projected.
    fn cancel_auth_modal(&mut self, modal: AuthModal, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.state().auth.clone();
        if let Some(action) = cancel_auth_modal_action(&view, &self.auth_dialogs, modal) {
            self.dispatch(action, window, cx);
        }
    }

    /// Connect button / Enter in the password prompt: send the complete local
    /// password as the single string argument of `submit_password`.
    fn submit_password_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(action) = submit_password_action(&self.auth_dialogs.password_input) {
            self.dispatch(action, window, cx);
        }
    }

    /// Unlock button / Enter in the master unlock modal: sync the complete
    /// local buffer to the Host first, then submit. Both calls go through the
    /// same worker channel in order, so the Host validates exactly the text
    /// the user sees in the masked field.
    fn submit_master_unlock_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let actions = enter_actions(AuthModal::MasterUnlock, "", &self.auth_dialogs.master_input);
        for action in actions {
            self.dispatch(action, window, cx);
        }
    }

    /// Red `重置` button on the reset confirmation: the pure helper enforces
    /// the reset-kind gate and pending guard, records the pending marker, and
    /// returns the single `submit_master_password_dialog` call. Reset needs no
    /// fields, so no buffers (the unlock field behind it included) are ever
    /// sent.
    fn submit_master_reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.state().auth.clone();
        let now = Instant::now();
        let status_text = self.state().status.status_text.clone();
        let actions = reset_confirm_actions(&view, &mut self.auth_dialogs, now, &status_text);
        if actions.is_empty() {
            return;
        }
        cx.notify();
        for action in actions {
            self.dispatch(action, window, cx);
        }
    }

    /// Primary button on the `set` / `change` / `remove` master-dialog kinds
    /// (the red explicit `移除` button for `remove`). The pure helper enforces
    /// the projected-kind gate, the pending guard and local validation, re-syncs
    /// every visible field with its full masked buffer
    /// (`update_master_password_field`) and records the pending marker before
    /// the single `submit_master_password_dialog` call. A local validation
    /// failure emits no Host call and is shown inline after `cx.notify()`.
    fn submit_master_dialog(
        &mut self,
        kind: MasterDialogKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.state().auth.clone();
        let now = Instant::now();
        let status_text = self.state().status.status_text.clone();
        let actions =
            master_dialog_submit_actions(kind, &view, &mut self.auth_dialogs, now, &status_text);
        cx.notify();
        for action in actions {
            self.dispatch(action, window, cx);
        }
    }

    /// Append single-line text to the focused masked field of the active
    /// master-password sub-dialog and sync the complete buffer to the Host
    /// (`update_master_password_field`). No-op for `reset` (no fields) and
    /// while a submit is in flight.
    fn master_dialog_append_text(
        &mut self,
        kind: MasterDialogKind,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((field, value)) = self.auth_dialogs.append_master_dialog_text(kind, text) else {
            return;
        };
        self.dispatch(update_master_dialog_field_action(field, &value), window, cx);
        cx.notify();
    }

    /// Backspace in the focused masked field of the active master-password
    /// sub-dialog; syncs the updated (possibly empty) full buffer to the Host.
    fn master_dialog_backspace(
        &mut self,
        kind: MasterDialogKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((field, value)) = self.auth_dialogs.backspace_master_dialog_text(kind) else {
            return;
        };
        self.dispatch(update_master_dialog_field_action(field, &value), window, cx);
        cx.notify();
    }

    /// Delete forward in the focused masked field of the active master-password
    /// sub-dialog; syncs the updated full buffer to the Host.
    fn master_dialog_delete(
        &mut self,
        kind: MasterDialogKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((field, value)) = self.auth_dialogs.delete_master_dialog_text(kind) else {
            return;
        };
        self.dispatch(update_master_dialog_field_action(field, &value), window, cx);
        cx.notify();
    }

    /// Caret movement / selection in the focused masked field (local only; no
    /// Host call — the buffer text does not change).
    fn master_dialog_move_caret(
        &mut self,
        kind: MasterDialogKind,
        motion: Motion,
        extend: bool,
        cx: &mut Context<Self>,
    ) {
        if self
            .auth_dialogs
            .move_master_dialog_caret(kind, motion, extend)
        {
            cx.notify();
        }
    }

    /// Ctrl+A in the focused masked field (local only).
    fn master_dialog_select_all(&mut self, kind: MasterDialogKind, cx: &mut Context<Self>) {
        if self.auth_dialogs.select_all_master_dialog(kind) {
            cx.notify();
        }
    }

    /// Move keyboard focus through the active kind's visible fields (wrapping).
    fn move_master_dialog_focus(
        &mut self,
        kind: MasterDialogKind,
        delta: isize,
        cx: &mut Context<Self>,
    ) {
        let next = moved_master_dialog_focus(kind, self.auth_dialogs.master_dialog_focus, delta);
        if next != self.auth_dialogs.master_dialog_focus
            || self.auth_dialogs.master_dialog_button.is_some()
        {
            self.auth_dialogs.master_dialog_focus = next;
            self.auth_dialogs.master_dialog_button = None;
            cx.notify();
        }
    }

    /// Keyboard routing for the master-password sub-dialog. Every key is
    /// consumed (`true`), so nothing reaches the Settings dialog, the unlock
    /// field, Quick Connect, a popup or the terminal behind it.
    ///
    /// * While `submit_master_password_dialog` is in flight every key (Esc
    ///   included) is inert, same as the logging / session-editor pending
    ///   dialogs, so no edit or close can race the Host call. The Host error id,
    ///   the worker failure status or the 6 s timeout resolves the pending state.
    /// * `set` / `change`: printable text, Space, Backspace, Delete, Left /
    ///   Right / Home / End (Ctrl+arrows = word jumps; Shift = selection),
    ///   Ctrl+A and Ctrl+V edit the focused masked field (each text change
    ///   sends the full buffer through `update_master_password_field`); Tab /
    ///   Shift+Tab and Up / Down move focus through the visible fields;
    ///   Enter / Return runs local validation and, when valid, syncs every
    ///   field then calls `submit_master_password_dialog`. Masked Ctrl+C /
    ///   Ctrl+X are no-ops so the clipboard never receives a secret.
    /// * `remove`: the same editing / focus rules for its single Current field,
    ///   but **Enter never confirms** the destructive removal — only the
    ///   explicit red button does.
    /// * `reset`: no fields; **Enter never confirms** and text / Ctrl+V / IME /
    ///   command chords are swallowed without touching any buffer (the unlock
    ///   field behind it included). Only Esc cancels.
    /// * Esc (when nothing is pending) routes through
    ///   `close_master_password_dialog`; `×`, Cancel and backdrop use the same
    ///   guarded path.
    fn handle_master_dialog_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let view = self.state().auth.clone();
        let Some(kind) = master_dialog_kind(&view) else {
            // Defensive: consume without acting if the projection flipped.
            return true;
        };
        // Resolve an in-flight submit from the latest Host state before
        // interpreting the key (same idiom as the logging dialog).
        self.auth_dialogs.sync_at(&view, Instant::now());
        let was_pending = self.auth_dialogs.reset_pending;
        let status_text = self.state().status.status_text.clone();
        self.auth_dialogs.observe_reset_status(&status_text);
        self.auth_dialogs.observe_reset_timeout(Instant::now());
        if was_pending && !self.auth_dialogs.reset_pending {
            cx.notify();
        }
        // Pending guard: no edit, submit or close can race the in-flight Host
        // call. The Host error / worker failure / timeout above resolves it.
        if self.auth_dialogs.reset_pending {
            return true;
        }

        let keystroke = &ev.keystroke;
        let modifiers = keystroke.modifiers;
        // A footer button owning the ring takes Enter / Space; editing keys
        // only apply while a masked field is focused.
        let field_focused = self.auth_dialogs.master_dialog_button.is_none();

        // Dead keys / compose starts follow the same policy as the other auth
        // prompts: only AltGr appends its produced character; every other
        // prefer-character key is swallowed without typing the dead accent.
        if let Some(text) = quick_connect_prefer_text(
            ev.prefer_character_input,
            modifiers.control,
            modifiers.alt,
            keystroke.key_char.as_deref(),
        ) {
            if let Some(text) = text.filter(|_| field_focused) {
                self.master_dialog_append_text(kind, text, window, cx);
            }
            return true;
        }

        if modifiers.control || modifiers.alt || modifiers.platform {
            let plain_ctrl = modifiers.control && !modifiers.alt && !modifiers.platform;
            let letter = |target: char| {
                let target = target.to_string();
                keystroke.key.eq_ignore_ascii_case(&target)
                    || keystroke
                        .key_char
                        .as_deref()
                        .is_some_and(|ch| ch.eq_ignore_ascii_case(&target))
            };
            if plain_ctrl && field_focused {
                if letter('v') {
                    // Ctrl+V pastes single-line text into the focused masked
                    // field (control characters / newlines are dropped).
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        self.master_dialog_append_text(kind, &text, window, cx);
                    }
                } else if letter('a') {
                    self.master_dialog_select_all(kind, cx);
                } else if letter('c') || letter('x') {
                    // Masked fields: Ctrl+C / Ctrl+X are strict no-ops.
                } else {
                    let motion = match keystroke.key.as_str() {
                        "left" | "arrowleft" | "arrow_left" => Some(Motion::WordLeft),
                        "right" | "arrowright" | "arrow_right" => Some(Motion::WordRight),
                        "home" => Some(Motion::Home),
                        "end" => Some(Motion::End),
                        _ => None,
                    };
                    if let Some(motion) = motion {
                        self.master_dialog_move_caret(kind, motion, modifiers.shift, cx);
                    }
                }
            }
            // Every other chord is swallowed so no Settings shortcut, menu or
            // terminal shortcut can fire behind the dialog.
            return true;
        }

        match keystroke.key.as_str() {
            "escape" | "esc" => {
                self.cancel_auth_modal(AuthModal::MasterDialog, window, cx);
            }
            "enter" | "return" | "numpad_enter" => {
                if field_focused {
                    // Enter on a field only submits the non-destructive kinds.
                    // `remove` and `reset` never confirm from a field (their
                    // explicit red button is the only path, after Tab moved the
                    // ring onto it).
                    let actions = master_dialog_enter_actions(
                        &view,
                        &mut self.auth_dialogs,
                        Instant::now(),
                        &status_text,
                    );
                    if !actions.is_empty() || self.auth_dialogs.master_dialog_local_error.is_some()
                    {
                        cx.notify();
                    }
                    for action in actions {
                        self.dispatch(action, window, cx);
                    }
                } else {
                    self.master_dialog_activate_button(kind, window, cx);
                }
            }
            "tab" => {
                let next = master_dialog_tab_step(
                    kind,
                    self.auth_dialogs.master_dialog_focus,
                    self.auth_dialogs.master_dialog_button,
                    !modifiers.shift,
                );
                match next {
                    MasterDialogStop::Field(field) => {
                        self.auth_dialogs.master_dialog_focus = field;
                        self.auth_dialogs.master_dialog_button = None;
                    }
                    MasterDialogStop::Cancel => {
                        self.auth_dialogs.master_dialog_button = Some(MasterDialogButton::Cancel);
                    }
                    MasterDialogStop::Primary => {
                        self.auth_dialogs.master_dialog_button = Some(MasterDialogButton::Primary);
                    }
                }
                cx.notify();
            }
            "down" | "arrowdown" | "arrow_down" => self.move_master_dialog_focus(kind, 1, cx),
            "up" | "arrowup" | "arrow_up" => self.move_master_dialog_focus(kind, -1, cx),
            "left" | "arrowleft" | "arrow_left" | "right" | "arrowright" | "arrow_right"
            | "home" | "end" => {
                // Caret motion inside the focused field; arrows never move
                // focus here (Tab / Up / Down do).
                let motion = match keystroke.key.as_str() {
                    "left" | "arrowleft" | "arrow_left" => Motion::Left,
                    "right" | "arrowright" | "arrow_right" => Motion::Right,
                    "home" => Motion::Home,
                    _ => Motion::End,
                };
                self.master_dialog_move_caret(kind, motion, modifiers.shift, cx);
            }
            "backspace" | "bs" => self.master_dialog_backspace(kind, window, cx),
            "delete" | "del" => self.master_dialog_delete(kind, window, cx),
            "space" => {
                if field_focused {
                    self.master_dialog_append_text(kind, " ", window, cx);
                } else {
                    self.master_dialog_activate_button(kind, window, cx);
                }
            }
            _ => {
                if let Some(text) = keystroke
                    .key_char
                    .as_deref()
                    .filter(|text| !text.is_empty())
                    .filter(|_| field_focused)
                {
                    self.master_dialog_append_text(kind, text, window, cx);
                } else if field_focused && keystroke.key.chars().count() == 1 {
                    let text = keystroke.key.clone();
                    self.master_dialog_append_text(kind, &text, window, cx);
                }
                // Named navigation/media keys are consumed, never typed as
                // their key names.
            }
        }
        // Always consume: no key may reach anything behind the dialog.
        true
    }

    /// Enter / Space on the master-password sub-dialog's focused footer
    /// button. Cancel closes through the same guarded path as Esc; Primary
    /// submits (`remove` / `reset` are destructive, so they only run after
    /// Tab explicitly moved the ring onto that button).
    fn master_dialog_activate_button(
        &mut self,
        kind: MasterDialogKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.auth_dialogs.master_dialog_button {
            Some(MasterDialogButton::Cancel) => {
                self.cancel_auth_modal(AuthModal::MasterDialog, window, cx);
            }
            Some(MasterDialogButton::Primary) => match kind {
                MasterDialogKind::Reset => self.submit_master_reset(window, cx),
                MasterDialogKind::Set | MasterDialogKind::Change | MasterDialogKind::Remove => {
                    self.submit_master_dialog(kind, window, cx)
                }
            },
            None => {}
        }
    }

    /// Password prompt: full-window scrim + centered card showing the
    /// Host-provided target text, a masked password field, the "not saved"
    /// note and Cancel / Connect (Connect disabled while the buffer is empty).
    fn password_prompt_overlay(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
        embedded: bool,
    ) -> Stateful<Div> {
        let view = self.state().auth.clone();
        let host_text = view.password_prompt_host_text.trim().to_owned();
        let masked = masked_password(&self.auth_dialogs.password_input);
        let can_connect = !self.auth_dialogs.password_input.is_empty();
        let focus = self.auth_dialogs.password_focus;

        let mut card = auth_card(
            "auth-password-card",
            auth_tr("Password required"),
            460.0,
            theme,
            cx,
            embedded,
        )
        .child(auth_header(
            auth_tr("Password required"),
            theme.text_primary,
            "auth-password-close",
            AuthModal::Password,
            theme,
            cx,
            embedded,
        ));
        if !host_text.is_empty() {
            card = card.child(
                div()
                    .w_full()
                    .text_size(px(14.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child(SharedString::from(host_text)),
            );
        }
        card = card
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .w_full()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_secondary)
                            .child(auth_tr("Password")),
                    )
                    .child(
                        secret_field_with_focus(
                            "auth-password-input",
                            &masked,
                            self.auth_dialogs.password_input_caret,
                            "Password",
                            "Password",
                            focus == PasswordPromptFocus::Password,
                            theme,
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _ev, _window, cx| {
                                cx.stop_propagation();
                                if this.auth_dialogs.password_focus != PasswordPromptFocus::Password
                                {
                                    this.auth_dialogs.password_focus =
                                        PasswordPromptFocus::Password;
                                    cx.notify();
                                }
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(|this, ev: &gpui::MouseDownEvent, _window, cx| {
                                cx.stop_propagation();
                                this.open_text_context_menu(
                                    crate::view::text_context_menu::TextMenuTarget::AuthField,
                                    ev.position.x.as_f32(),
                                    ev.position.y.as_f32(),
                                    cx,
                                );
                            }),
                        ),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(auth_tr("Used for this connection only.")),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .w_full()
                    .child(auth_button(
                        "auth-password-cancel",
                        "Cancel",
                        AuthButtonKind::Secondary,
                        true,
                        focus == PasswordPromptFocus::Cancel,
                        theme,
                        cx,
                        |this, window, cx| {
                            this.cancel_auth_modal(AuthModal::Password, window, cx);
                        },
                    ))
                    .child(auth_button(
                        "auth-password-connect",
                        "Connect",
                        AuthButtonKind::Primary,
                        can_connect,
                        focus == PasswordPromptFocus::Connect,
                        theme,
                        cx,
                        |this, window, cx| this.submit_password_input(window, cx),
                    )),
            );

        auth_scrim(
            "auth-password-scrim",
            AuthModal::Password,
            theme,
            cx,
            card,
            embedded,
        )
    }

    /// Host-key verification: first-trust and changed modes share one card;
    /// the Host mode text picks the title, whether the expected key + MITM
    /// warning are shown and whether the save action is the destructive
    /// "Replace and Trust" or the normal "Trust and Save". Esc / scrim / ×
    /// cancel the connection; Enter never trusts a key.
    fn host_key_prompt_overlay(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
        embedded: bool,
    ) -> Stateful<Div> {
        let view = self.state().auth.clone();
        let kind = HostKeyKind::from_mode_text(&view.host_key_prompt_mode_text);
        let changed = kind.is_changed();
        let title = auth_tr(kind.title());
        let lead = host_key_lead_label(kind, &view.host_key_prompt_target_text);
        let focus = self.auth_dialogs.host_key_focus;

        let mut card = auth_card("auth-host-key-card", title, 560.0, theme, cx, embedded)
            .child(auth_header(
                title,
                if changed {
                    theme.critical
                } else {
                    theme.text_primary
                },
                "auth-host-key-close",
                AuthModal::HostKey,
                theme,
                cx,
                embedded,
            ))
            .child(
                div()
                    .w_full()
                    .text_size(px(13.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(if changed {
                        theme.critical
                    } else {
                        theme.text_primary
                    })
                    .child(SharedString::from(lead)),
            );

        if changed {
            card = card.child(host_key_warning_banner(theme));
        }

        // The Host-composed body is rebuilt from the projected fields in
        // zh-CN (English keeps the Host sentence verbatim); the structured
        // rows below make the facts scannable.
        let prompt_text = host_key_prompt_display(&view);
        if !prompt_text.is_empty() {
            card = card.child(
                div()
                    .w_full()
                    .text_xs()
                    .text_color(theme.text_secondary)
                    .child(SharedString::from(prompt_text)),
            );
        }

        let rows = host_key_details_rows(&view);
        if !rows.is_empty() {
            let mut details = div()
                .flex()
                .flex_col()
                .gap_1()
                .w_full()
                .p_3()
                .rounded_md()
                .bg(theme.input_bg)
                .border_1()
                .border_color(theme.border);
            for (label, value) in rows {
                details = details.child(host_key_detail_row(auth_tr(label), &value, theme));
            }
            card = card.child(details);
        }

        // Footer: safe action first (Cancel Connection), then the explicit
        // trust actions. `changed` uses the destructive critical fill for
        // Replace and Trust and, like Slint, does NOT offer Trust Once; it
        // offers Copy Details instead. First-trust offers Trust Once and the
        // accent Trust and Save.
        let actions = host_key_actions(kind);
        let cancel = auth_button(
            "auth-host-key-cancel",
            "Cancel Connection",
            AuthButtonKind::Secondary,
            true,
            focus == HostKeyFocus::Cancel,
            theme,
            cx,
            |this, window, cx| {
                this.cancel_auth_modal(AuthModal::HostKey, window, cx);
            },
        );
        let save_kind = if actions.save_is_critical {
            AuthButtonKind::Critical
        } else {
            AuthButtonKind::Primary
        };
        let save = auth_button(
            "auth-host-key-trust-save",
            actions.save_label,
            save_kind,
            true,
            focus == HostKeyFocus::TrustSave,
            theme,
            cx,
            |this, window, cx| {
                this.dispatch(trust_host_key_and_save_action(), window, cx);
            },
        );
        let mut footer = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .gap_2()
            .w_full()
            .child(cancel);
        if actions.trust_once {
            footer = footer.child(auth_button(
                "auth-host-key-trust-once",
                "Trust Once",
                AuthButtonKind::Secondary,
                true,
                focus == HostKeyFocus::TrustOnce,
                theme,
                cx,
                |this, window, cx| {
                    this.dispatch(trust_host_key_once_action(), window, cx);
                },
            ));
        }
        if actions.copy_details {
            footer = footer.child(auth_button(
                "auth-host-key-copy",
                "Copy Details",
                AuthButtonKind::Secondary,
                true,
                focus == HostKeyFocus::CopyDetails,
                theme,
                cx,
                |this, _window, cx| {
                    let text = host_key_copy_details_text_tr(&this.state().auth);
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                },
            ));
        }
        card = card.child(footer.child(save));

        auth_scrim(
            "auth-host-key-scrim",
            AuthModal::HostKey,
            theme,
            cx,
            card,
            embedded,
        )
    }

    /// Master-password unlock: title + body per the Slint window, inline error
    /// mapped from the Host error id, masked local field synced to the Host on
    /// every change, `忘记密码？` + Quit / Unlock footer. Esc / scrim / × dismiss
    /// through `dismiss_master_password_unlock`.
    ///
    /// `忘记密码？` dispatches the real Host `forgot_master_password` call and
    /// waits for the projection: the destructive reset confirmation (kind
    /// `reset`) is rendered only once the Host opens it, and because it
    /// outranks master unlock in [`active_auth_modal`] it replaces this card
    /// while projected. Cancelling the reset (`close_master_password_dialog`)
    /// leaves this unlock card visible again underneath, with the local unlock
    /// buffer intact.
    fn master_unlock_overlay(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
        embedded: bool,
    ) -> Stateful<Div> {
        let view = self.state().auth.clone();
        let masked = masked_password(&self.auth_dialogs.master_input);
        let focus = self.auth_dialogs.master_unlock_focus;
        let error_text = master_unlock_error_text(&view.master_unlock_error_text)
            .map(master_unlock_error_display);

        let mut card = auth_card(
            "auth-master-unlock-card",
            auth_tr("Master Password Required"),
            460.0,
            theme,
            cx,
            embedded,
        )
        .child(auth_header(
            auth_tr("Master Password Required"),
            theme.text_primary,
            "auth-master-unlock-close",
            AuthModal::MasterUnlock,
            theme,
            cx,
            embedded,
        ))
        .child(
            div()
                .text_sm()
                .text_color(theme.text_primary)
                .child(auth_tr("Enter your master password.")),
        );

        if let Some(error) = error_text {
            card = card.child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap_2()
                    .w_full()
                    .p_2()
                    .rounded_md()
                    .bg(theme.critical.opacity(0.10))
                    .border_1()
                    .border_color(theme.critical.opacity(0.45))
                    .child(
                        div()
                            .flex_none()
                            .child(icons::icon("warning", 14.0, theme.critical)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(theme.critical)
                            .child(SharedString::from(error)),
                    ),
            );
        }

        card = card.child(
            secret_field_with_focus(
                "auth-master-unlock-input",
                &masked,
                self.auth_dialogs.master_input_caret,
                "Master password",
                "Master password",
                focus == MasterUnlockFocus::Field,
                theme,
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, _window, cx| {
                    cx.stop_propagation();
                    if this.auth_dialogs.master_unlock_focus != MasterUnlockFocus::Field {
                        this.auth_dialogs.master_unlock_focus = MasterUnlockFocus::Field;
                        cx.notify();
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, ev: &gpui::MouseDownEvent, _window, cx| {
                    cx.stop_propagation();
                    this.open_text_context_menu(
                        crate::view::text_context_menu::TextMenuTarget::AuthField,
                        ev.position.x.as_f32(),
                        ev.position.y.as_f32(),
                        cx,
                    );
                }),
            ),
        );

        let footer = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_2()
            .w_full()
            .child(auth_button_labeled(
                "auth-master-unlock-forgot",
                auth_tr("Forgot password?"),
                auth_tr("Reset master password"),
                AuthButtonKind::Secondary,
                true,
                focus == MasterUnlockFocus::Forgot,
                theme,
                cx,
                |this, window, cx| {
                    this.dispatch(forgot_master_password_action(), window, cx);
                },
            ))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(auth_button(
                        "auth-master-unlock-quit",
                        "Quit",
                        AuthButtonKind::Secondary,
                        true,
                        focus == MasterUnlockFocus::Quit,
                        theme,
                        cx,
                        |this, window, cx| {
                            this.dispatch(ShellAction::Quit, window, cx);
                        },
                    ))
                    .child(auth_button(
                        "auth-master-unlock-submit",
                        "Unlock",
                        AuthButtonKind::Primary,
                        true,
                        focus == MasterUnlockFocus::Unlock,
                        theme,
                        cx,
                        |this, window, cx| this.submit_master_unlock_input(window, cx),
                    )),
            );
        card = card.child(footer);

        auth_scrim(
            "auth-master-unlock-scrim",
            AuthModal::MasterUnlock,
            theme,
            cx,
            card,
            embedded,
        )
    }

    /// Master-password sub-dialog for every Host kind (`set` / `change` /
    /// `remove` / `reset`). Highest-priority auth overlay: while the Host
    /// projects `settings_master_password_dialog_visible` with a recognized
    /// kind, this card replaces every other auth card and paints above Settings
    /// (which opens it via `open_master_password_dialog([kind])`). The unlock
    /// modal / Settings stay projected underneath and return when the
    /// sub-dialog closes.
    ///
    /// * `reset`: **no input fields** and no secret. Title `重置主密码？`,
    ///   `MASTER_RESET_WARNING`, then `取消` + explicit red `重置`.
    /// * `set`: lead, masked New + Confirm fields, the 8-character helper and
    ///   the no-recovery warning, then `取消` + primary `设置`.
    /// * `change`: lead, masked Current + New + Confirm fields and the
    ///   8-character helper, then `取消` + primary `更改`.
    /// * `remove`: lead, masked Current field, `MASTER_REMOVE_WARNING`, then
    ///   `取消` + explicit red `移除`.
    ///
    /// Every field renders one bullet per character and exposes only bullets to
    /// accessibility; the raw buffers never reach the render layer. The focused
    /// field shows the accent border/caret and is clickable. Inline errors come
    /// from the Host error id (mapped, unknown text passed through), the local
    /// validation sentence, or the local timeout / worker failure. Enter never
    /// confirms `remove` / `reset`; only the explicit red button does. While a
    /// submit is in flight every button, close path and key is inert (pending
    /// guard) until the Host error / worker failure / 6 s timeout resolves it.
    fn master_dialog_overlay(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
        embedded: bool,
    ) -> Stateful<Div> {
        let view = self.state().auth.clone();
        let Some(kind) = master_dialog_kind(&view) else {
            // Defensive: never paint a master card for a hidden / unknown kind.
            return div().id("auth-master-dialog-empty");
        };
        let pending = self.auth_dialogs.reset_pending;
        let button_focus = self.auth_dialogs.master_dialog_button;
        let error_text = master_dialog_error_display(&view, &self.auth_dialogs);
        let title = auth_tr(kind.title());
        let confirm_label = if pending {
            auth_tr(kind.pending_label())
        } else {
            auth_tr(kind.primary_label())
        };
        let confirm_aria = if pending {
            auth_tr(kind.pending_label())
        } else {
            auth_tr(kind.primary_aria())
        };
        let cancel_aria = if kind == MasterDialogKind::Reset {
            auth_tr("Cancel reset and return to unlock")
        } else {
            auth_tr("Cancel and return to Settings")
        };

        let mut card = auth_card(
            master_dialog_card_id(kind),
            title,
            460.0,
            theme,
            cx,
            embedded,
        )
        .child(master_dialog_header(
            kind, title, pending, theme, cx, embedded,
        ));

        if kind == MasterDialogKind::Reset {
            // The confirmation keeps its existing order: warning, then error.
            card = card.child(master_dialog_warning_banner(MASTER_RESET_WARNING, theme));
            if let Some(error) = error_text {
                card = card.child(auth_problem_banner(&error, theme));
            }
        } else {
            let lead = match kind {
                MasterDialogKind::Set => {
                    Some("The master password encrypts saved sessions and keys.")
                }
                MasterDialogKind::Change => {
                    Some("Enter your current master password, then choose a new one.")
                }
                MasterDialogKind::Remove => {
                    Some("Enter your current master password to remove the master password.")
                }
                MasterDialogKind::Reset => None,
            };
            if let Some(lead) = lead {
                card = card.child(
                    div()
                        .text_sm()
                        .text_color(theme.text_primary)
                        .child(auth_tr(lead)),
                );
            }
            if let Some(error) = error_text {
                card = card.child(auth_problem_banner(&error, theme));
            }

            // Masked fields for this kind (Current, New, Confirm as applicable).
            // Only the masked bullets are ever passed to the render layer; the
            // raw local buffer is used exclusively for the full-value Host sync.
            let fields = master_dialog_fields(kind);
            if !fields.is_empty() {
                let focus = self.auth_dialogs.focused_master_field(kind);
                let mut group = div().flex().flex_col().gap_2().w_full();
                for field in fields {
                    let masked = masked_password(self.auth_dialogs.master_dialog_text(*field));
                    let focused = button_focus.is_none() && focus == *field;
                    let el = secret_field_with_focus(
                        master_dialog_field_id(*field),
                        &masked,
                        self.auth_dialogs.master_dialog_caret(*field),
                        field.label(),
                        field.aria_label(),
                        focused,
                        theme,
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _ev, _window, cx| {
                            cx.stop_propagation();
                            if this.auth_dialogs.master_dialog_focus != *field
                                || this.auth_dialogs.master_dialog_button.is_some()
                            {
                                this.auth_dialogs.master_dialog_focus = *field;
                                this.auth_dialogs.master_dialog_button = None;
                                cx.notify();
                            }
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &gpui::MouseDownEvent, _window, cx| {
                            cx.stop_propagation();
                            // Right-clicking a field focuses it first so the
                            // shared menu and its synthetic Ctrl+A/C/X/V act
                            // on the field under the pointer.
                            this.auth_dialogs.master_dialog_focus = *field;
                            this.auth_dialogs.master_dialog_button = None;
                            this.open_text_context_menu(
                                crate::view::text_context_menu::TextMenuTarget::AuthField,
                                ev.position.x.as_f32(),
                                ev.position.y.as_f32(),
                                cx,
                            );
                        }),
                    );
                    group = group.child(el);
                }
                card = card.child(group);
            }

            if kind.needs_new() {
                card = card.child(
                    div()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child(auth_tr("At least 8 characters.")),
                );
            }
            if kind == MasterDialogKind::Set {
                card = card.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap_2()
                        .w_full()
                        .child(div().flex_none().child(icons::icon(
                            "warning",
                            14.0,
                            theme.critical,
                        )))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .text_color(theme.critical)
                                .child(auth_tr(
                                    "If you forget the master password it cannot be recovered.",
                                )),
                        ),
                );
            }
            if kind == MasterDialogKind::Remove {
                card = card.child(master_dialog_warning_banner(MASTER_REMOVE_WARNING, theme));
            }
        }

        let footer = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .gap_2()
            .w_full()
            .child(auth_button_labeled(
                "auth-master-dialog-cancel",
                auth_tr("Cancel"),
                cancel_aria,
                AuthButtonKind::Secondary,
                !pending,
                button_focus == Some(MasterDialogButton::Cancel),
                theme,
                cx,
                |this, window, cx| {
                    this.cancel_auth_modal(AuthModal::MasterDialog, window, cx);
                },
            ))
            .child(auth_button_labeled(
                master_dialog_primary_button_id(kind),
                confirm_label,
                confirm_aria,
                if kind.is_destructive() {
                    AuthButtonKind::Critical
                } else {
                    AuthButtonKind::Primary
                },
                !pending,
                button_focus == Some(MasterDialogButton::Primary),
                theme,
                cx,
                move |this, window, cx| match kind {
                    MasterDialogKind::Reset => this.submit_master_reset(window, cx),
                    MasterDialogKind::Set | MasterDialogKind::Change | MasterDialogKind::Remove => {
                        this.submit_master_dialog(kind, window, cx)
                    }
                },
            ));
        card = card.child(footer);

        auth_scrim(
            master_dialog_scrim_id(kind),
            AuthModal::MasterDialog,
            theme,
            cx,
            card,
            embedded,
        )
    }

    // -----------------------------------------------------------------------
    // Multi-method auth prompt (`auth_prompt_*`)
    // -----------------------------------------------------------------------

    /// Keyboard routing for the multi-method prompt. Every key is consumed.
    /// Printable text / Ctrl+V / Backspace / Delete / Left / Right / Home / End
    /// (Ctrl+arrows = word jumps, Shift = selection) / Ctrl+A edit the active
    /// single-line field at its caret; Ctrl+C / Ctrl+X only work on plaintext
    /// (`echo == true`) keyboard answers and are strict no-ops on masked fields;
    /// Tab / Up / Down / Enter / Esc keep their focus / submit / cancel roles.
    fn handle_auth_prompt_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let keystroke = &ev.keystroke;
        let modifiers = keystroke.modifiers;
        let view = self.state().auth.clone();
        let stop = auth_prompt_effective_stop(&view, &self.auth_dialogs);

        // Dead keys / compose starts follow the same policy as the other
        // auth prompts and Quick Connect: only AltGr appends its produced
        // character; every other prefer-character key is swallowed without
        // typing the dead accent.
        if let Some(text) = quick_connect_prefer_text(
            ev.prefer_character_input,
            modifiers.control,
            modifiers.alt,
            keystroke.key_char.as_deref(),
        ) {
            if let Some(text) = text {
                if self.auth_prompt_refocus_body(&view, cx) {
                    self.auth_prompt_append_text(text, window, cx);
                }
            }
            return true;
        }

        if modifiers.control || modifiers.alt || modifiers.platform {
            let plain_ctrl = modifiers.control && !modifiers.alt && !modifiers.platform;
            let letter = |target: char| {
                let target = target.to_string();
                keystroke.key.eq_ignore_ascii_case(&target)
                    || keystroke
                        .key_char
                        .as_deref()
                        .is_some_and(|ch| ch.eq_ignore_ascii_case(&target))
            };
            if plain_ctrl {
                if letter('v') || letter('a') || letter('c') || letter('x') {
                    // Editing / selection shortcuts touch the body field; a
                    // focused button must never swallow the edit silently.
                    if !self.auth_prompt_refocus_body(&view, cx) {
                        return true;
                    }
                }
                if letter('v') {
                    // Ctrl+V: paste into the active field as single-line text
                    // (control characters / newlines are dropped, never sent).
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        self.auth_prompt_append_text(&text, window, cx);
                    }
                } else if letter('a') {
                    self.auth_prompt_select_all(cx);
                } else if letter('c') {
                    self.auth_prompt_copy(cx);
                } else if letter('x') {
                    self.auth_prompt_cut(window, cx);
                } else {
                    let motion = match keystroke.key.as_str() {
                        "left" | "arrowleft" | "arrow_left" => Some(Motion::WordLeft),
                        "right" | "arrowright" | "arrow_right" => Some(Motion::WordRight),
                        "home" => Some(Motion::Home),
                        "end" => Some(Motion::End),
                        _ => None,
                    };
                    if let Some(motion) = motion {
                        self.auth_prompt_move_caret(motion, modifiers.shift, cx);
                    }
                }
            }
            // Every other chord is swallowed so no terminal shortcut, menu or
            // Quick Connect action can fire behind the modal.
            return true;
        }

        match keystroke.key.as_str() {
            "escape" | "esc" => self.cancel_auth_modal(AuthModal::AuthPrompt, window, cx),
            "enter" | "return" => {
                self.auth_prompt_activate_stop(&view, stop, window, cx);
            }
            "backspace" | "bs" => {
                if self.auth_prompt_refocus_body(&view, cx) {
                    self.auth_prompt_backspace(window, cx);
                }
            }
            "delete" | "del" => {
                if self.auth_prompt_refocus_body(&view, cx) {
                    self.auth_prompt_delete(window, cx);
                }
            }
            "left" | "arrowleft" | "arrow_left" | "right" | "arrowright" | "arrow_right"
            | "home" | "end" => {
                // Caret motion inside the active single-line field; focus moves
                // with Tab / Up / Down, never with Left / Right.
                if self.auth_prompt_refocus_body(&view, cx) {
                    let motion = match keystroke.key.as_str() {
                        "left" | "arrowleft" | "arrow_left" => Motion::Left,
                        "right" | "arrowright" | "arrow_right" => Motion::Right,
                        "home" => Motion::Home,
                        _ => Motion::End,
                    };
                    self.auth_prompt_move_caret(motion, modifiers.shift, cx);
                }
            }
            "space" => {
                if stop.is_body() {
                    if stop == AuthPromptStop::Remember {
                        self.auth_prompt_toggle_remember(window, cx);
                    } else if self.auth_prompt_refocus_body(&view, cx) {
                        self.auth_prompt_append_text(" ", window, cx);
                    }
                } else {
                    self.auth_prompt_activate_stop(&view, stop, window, cx);
                }
            }
            "tab" => {
                self.auth_prompt_tab_focus(modifiers.shift, cx);
            }
            "up" | "arrowup" | "arrow_up" => self.auth_prompt_move_focus(-1, cx),
            "down" | "arrowdown" | "arrow_down" => self.auth_prompt_move_focus(1, cx),
            _ => {
                if let Some(text) = keystroke
                    .key_char
                    .as_deref()
                    .filter(|text| !text.is_empty())
                {
                    let text = text.to_owned();
                    if self.auth_prompt_refocus_body(&view, cx) {
                        self.auth_prompt_append_text(&text, window, cx);
                    }
                } else if keystroke.key.chars().count() == 1 {
                    let text = keystroke.key.clone();
                    if self.auth_prompt_refocus_body(&view, cx) {
                        self.auth_prompt_append_text(&text, window, cx);
                    }
                }
                // Named navigation/media keys are consumed, never typed as
                // their key names.
            }
        }
        true
    }

    /// Give the ring to one multi-method prompt stop and keep the legacy
    /// answer / Remember flags in sync for the body stops.
    fn auth_prompt_focus_stop(&mut self, stop: AuthPromptStop, cx: &mut Context<Self>) {
        self.auth_dialogs.prompt_stop = stop;
        self.auth_dialogs.prompt_remember_focus = stop == AuthPromptStop::Remember;
        if let AuthPromptStop::Answer(index) = stop {
            self.auth_dialogs.prompt_focus = index;
        }
        cx.notify();
    }

    /// Move the ring back onto the active method's editable field (typing,
    /// excluding Space, after Tab left the field). Returns `false` when the
    /// selected method has no editable field right now (ssh-agent on, or no
    /// challenge question yet), in which case the key is swallowed.
    fn auth_prompt_refocus_body(&mut self, view: &AuthView, cx: &mut Context<Self>) -> bool {
        let Some(body) = auth_prompt_body_stop(view, &self.auth_dialogs) else {
            return false;
        };
        if self.auth_dialogs.prompt_stop != body || self.auth_dialogs.prompt_remember_focus {
            self.auth_prompt_focus_stop(body, cx);
        }
        true
    }

    /// Enter / Space on the focused multi-method prompt stop: only that stop
    /// is activated (field → submit, Remember → toggle, method / key row →
    /// select, Browse → picker, Agent → toggle, Cancel / Primary → footer).
    fn auth_prompt_activate_stop(
        &mut self,
        view: &AuthView,
        stop: AuthPromptStop,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match auth_prompt_activation(view, &self.auth_dialogs, stop) {
            AuthPromptActivation::Submit => self.submit_auth_prompt_primary(window, cx),
            AuthPromptActivation::Cancel => {
                self.cancel_auth_modal(AuthModal::AuthPrompt, window, cx)
            }
            AuthPromptActivation::ToggleRemember => self.auth_prompt_toggle_remember(window, cx),
            AuthPromptActivation::SelectMethod(index) => {
                self.dispatch(select_auth_prompt_method_action(index), window, cx)
            }
            AuthPromptActivation::SelectKey(index) => {
                self.dispatch(select_auth_prompt_key_action(index), window, cx)
            }
            AuthPromptActivation::Browse => self.auth_prompt_browse_key(window, cx),
            AuthPromptActivation::ToggleAgent => self.dispatch(
                toggle_auth_prompt_use_agent_action(!view.auth_prompt_use_agent),
                window,
                cx,
            ),
            AuthPromptActivation::None => {}
        }
    }

    /// Append text to the active prompt field, then send the complete new
    /// value to the Host for exactly that field.
    fn auth_prompt_append_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.state().auth.clone();
        let method = selected_prompt_method(&view);
        let focus = self.auth_dialogs.prompt_focus;
        let use_agent = view.auth_prompt_use_agent;
        // Typing always edits the password field: give it focus back when the
        // Remember row currently owns the keyboard.
        let returned_to_password =
            self.auth_dialogs.prompt_remember_focus && method == Some(PromptMethod::Password);
        if returned_to_password {
            self.auth_dialogs.prompt_remember_focus = false;
            self.auth_dialogs.prompt_stop = AuthPromptStop::Field;
        }
        if let Some(edit) =
            prompt_append_text(&mut self.auth_dialogs, method, focus, use_agent, text)
        {
            let action = prompt_edit_action(&self.auth_dialogs, edit);
            self.dispatch(action, window, cx);
            cx.notify();
        } else if returned_to_password {
            cx.notify();
        }
    }

    /// Backspace in the active prompt field; sends the full (possibly empty)
    /// new value to the Host.
    fn auth_prompt_backspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.state().auth.clone();
        let method = selected_prompt_method(&view);
        let focus = self.auth_dialogs.prompt_focus;
        let use_agent = view.auth_prompt_use_agent;
        let returned_to_password =
            self.auth_dialogs.prompt_remember_focus && method == Some(PromptMethod::Password);
        if returned_to_password {
            self.auth_dialogs.prompt_remember_focus = false;
            self.auth_dialogs.prompt_stop = AuthPromptStop::Field;
        }
        if let Some(edit) = prompt_backspace_text(&mut self.auth_dialogs, method, focus, use_agent)
        {
            let action = prompt_edit_action(&self.auth_dialogs, edit);
            self.dispatch(action, window, cx);
            cx.notify();
        } else if returned_to_password {
            cx.notify();
        }
    }

    /// Delete forward in the active prompt field; sends the full new value.
    fn auth_prompt_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.state().auth.clone();
        let method = selected_prompt_method(&view);
        let focus = self.auth_dialogs.prompt_focus;
        let use_agent = view.auth_prompt_use_agent;
        let returned_to_password =
            self.auth_dialogs.prompt_remember_focus && method == Some(PromptMethod::Password);
        if returned_to_password {
            self.auth_dialogs.prompt_remember_focus = false;
            self.auth_dialogs.prompt_stop = AuthPromptStop::Field;
        }
        if let Some(edit) = prompt_delete_text(&mut self.auth_dialogs, method, focus, use_agent) {
            let action = prompt_edit_action(&self.auth_dialogs, edit);
            self.dispatch(action, window, cx);
            cx.notify();
        } else if returned_to_password {
            cx.notify();
        }
    }

    /// Caret movement / selection in the active prompt field (local only; no
    /// Host call — the buffer text does not change).
    fn auth_prompt_move_caret(&mut self, motion: Motion, extend: bool, cx: &mut Context<Self>) {
        let view = self.state().auth.clone();
        let method = selected_prompt_method(&view);
        let focus = self.auth_dialogs.prompt_focus;
        let use_agent = view.auth_prompt_use_agent;
        if prompt_move_caret(
            &mut self.auth_dialogs,
            method,
            focus,
            use_agent,
            motion,
            extend,
        ) {
            cx.notify();
        }
    }

    /// Ctrl+A in the active prompt field (local only).
    fn auth_prompt_select_all(&mut self, cx: &mut Context<Self>) {
        let view = self.state().auth.clone();
        let method = selected_prompt_method(&view);
        let focus = self.auth_dialogs.prompt_focus;
        let use_agent = view.auth_prompt_use_agent;
        if prompt_select_all(&mut self.auth_dialogs, method, focus, use_agent) {
            cx.notify();
        }
    }

    /// Ctrl+C in the active prompt field. Only a plaintext (`echo == true`)
    /// keyboard answer is copied; masked fields are strict no-ops so the
    /// clipboard can never receive a password / passphrase / OTP answer.
    fn auth_prompt_copy(&mut self, cx: &mut Context<Self>) {
        let view = self.state().auth.clone();
        let method = selected_prompt_method(&view);
        let focus = self.auth_dialogs.prompt_focus;
        let answer_echo = view
            .auth_prompt_challenge_prompts
            .get(focus)
            .is_some_and(|question| question.echo);
        if let Some(text) = prompt_copy_selection(&self.auth_dialogs, method, focus, answer_echo) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    /// Ctrl+X in the active prompt field. Only a plaintext (`echo == true`)
    /// keyboard answer can be cut; masked fields are strict no-ops.
    fn auth_prompt_cut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.state().auth.clone();
        let method = selected_prompt_method(&view);
        let focus = self.auth_dialogs.prompt_focus;
        let answer_echo = view
            .auth_prompt_challenge_prompts
            .get(focus)
            .is_some_and(|question| question.echo);
        if let Some((edit, text)) =
            prompt_cut_selection(&mut self.auth_dialogs, method, focus, answer_echo)
        {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            let action = prompt_edit_action(&self.auth_dialogs, edit);
            self.dispatch(action, window, cx);
            cx.notify();
        }
    }

    /// Tab / Shift+Tab: step through every interactive stop the prompt is
    /// currently rendering (method chooser, managed-key rows, Browse, fields,
    /// Remember / answers, ssh-agent, Cancel, Connect), skipping disabled
    /// controls, with wrap-around.
    fn auth_prompt_tab_focus(&mut self, backward: bool, cx: &mut Context<Self>) {
        let view = self.state().auth.clone();
        let next = auth_prompt_focus_step(&view, &self.auth_dialogs, !backward);
        self.auth_prompt_focus_stop(next, cx);
    }

    /// Toggle "Remember password": make the row the focused control and send
    /// the exact new boolean to the Host
    /// (`toggle_auth_prompt_remember_password([checked])`). No-op unless the
    /// Password method is selected. The checked visual follows the next Host
    /// projection; nothing is patched locally.
    fn auth_prompt_toggle_remember(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.state().auth.clone();
        if selected_prompt_method(&view) != Some(PromptMethod::Password) {
            return;
        }
        self.auth_dialogs.prompt_remember_focus = true;
        self.auth_dialogs.prompt_stop = AuthPromptStop::Remember;
        let checked = !view.auth_prompt_remember_password;
        self.dispatch(
            toggle_auth_prompt_remember_password_action(checked),
            window,
            cx,
        );
        cx.notify();
    }

    /// Move keyboard-interactive answer focus with wrap-around. No-op for
    /// password / public key (the Password body uses Tab for its Remember
    /// row; Up/Down stay inert there).
    fn auth_prompt_move_focus(&mut self, delta: isize, cx: &mut Context<Self>) {
        let view = self.state().auth.clone();
        if selected_prompt_method(&view) != Some(PromptMethod::KeyboardInteractive) {
            return;
        }
        if !auth_prompt_effective_stop(&view, &self.auth_dialogs).is_body() {
            return;
        }
        let next = move_prompt_focus(
            self.auth_dialogs.prompt_focus,
            view.auth_prompt_challenge_prompts.len(),
            delta,
        );
        if next != self.auth_dialogs.prompt_focus {
            self.auth_dialogs.prompt_focus = next;
            self.auth_dialogs.prompt_stop = AuthPromptStop::Answer(next);
            cx.notify();
        }
    }

    /// Enter / primary button: run the complete ordered Host call sequence
    /// from `prompt_submit_actions` (full-value sync first, then submit).
    /// Disabled primary actions produce an empty sequence, so neither Enter
    /// nor a click can submit when `has_usable_method == false`, when the
    /// selected method is hidden, or when the method's Host flag is off.
    fn submit_auth_prompt_primary(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.state().auth.clone();
        let actions = prompt_submit_actions(&view, &self.auth_dialogs);
        for action in actions {
            self.dispatch(action, window, cx);
        }
    }

    /// AuthPrompt public-key **Browse…**: open the real native private-key
    /// picker on the background executor and apply the result on the
    /// foreground (`auth_prompt_key_pick_finished`). Never called synchronously
    /// from the click listener — the Win32 dialog's nested modal loop would
    /// re-enter GPUI while a mutable App borrow is held (panic observed and
    /// fixed for the icon picker). Ignored while a pick is in flight, when
    /// ssh-agent is on, or when Public key is not the selected method.
    fn auth_prompt_browse_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.state().auth.clone();
        if !auth_prompt_key_browse_enabled(
            self.auth_dialogs.prompt_key_pick_in_flight,
            selected_prompt_method(&view) == Some(PromptMethod::PublicKey),
            view.auth_prompt_use_agent,
        ) {
            return;
        }
        self.auth_dialogs.prompt_key_pick_in_flight = true;
        cx.notify();
        // Pre-fill only when the current label looks like a path (a managed key
        // label must not become the suggested filename).
        let label = view.auth_prompt_selected_key_label.trim().to_owned();
        let current = if label.contains(['\\', '/', ':']) {
            label
        } else {
            String::new()
        };
        cx.spawn_in(window, async move |this, cx| {
            let picked = cx
                .background_executor()
                .spawn(async move { key_picker::pick(&current) })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.auth_prompt_key_pick_finished(picked, window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Foreground completion of the native key picker: always clear the
    /// in-flight guard. A non-empty chosen path while the prompt is still
    /// visible on the Public key method (ssh-agent off) is sent verbatim to the
    /// Host (`set_auth_prompt_key_path`), which owns the draft and clears any
    /// managed-key selection; the label shown is the next Host projection's
    /// `selected_key_label` (the browsed path). Cancel / empty / a closed or
    /// retargeted prompt changes nothing.
    fn auth_prompt_key_pick_finished(
        &mut self,
        picked: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.auth_dialogs.prompt_key_pick_in_flight = false;
        let view = self.state().auth.clone();
        let picked = picked
            .map(|path| path.trim().to_owned())
            .filter(|path| !path.is_empty());
        if view.auth_prompt_visible
            && selected_prompt_method(&view) == Some(PromptMethod::PublicKey)
            && !view.auth_prompt_use_agent
        {
            if let Some(path) = picked {
                self.dispatch(set_auth_prompt_key_path_action(&path), window, cx);
            }
        }
        cx.notify();
    }

    /// Multi-method auth prompt: full-window scrim + centered card, v2 Theme
    /// and the same chrome as the other auth modals. Body scrolls when the
    /// key list / challenge questions are tall; header and footer stay
    /// visible. Esc / scrim / `×` / Cancel -> `cancel_auth_prompt`.
    fn auth_prompt_overlay(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
        embedded: bool,
    ) -> Stateful<Div> {
        let view = self.state().auth.clone();
        let host_text = view.auth_prompt_host_text.trim().to_owned();
        let title = if host_text.is_empty() {
            SharedString::from(auth_tr("Authentication required"))
        } else {
            SharedString::from(auth_fmt("Sign in to {0}", &[&host_text]))
        };
        let methods = visible_prompt_methods(&view);
        let method = selected_prompt_method(&view);
        let primary = prompt_primary(&view, &self.auth_dialogs);
        let chooser_visible = prompt_method_chooser_visible(&view);
        let problem = view.auth_prompt_problem_text.trim().to_owned();
        let stop = auth_prompt_effective_stop(&view, &self.auth_dialogs);

        let mut body = div()
            .id("auth-prompt-body")
            .flex()
            .flex_col()
            .gap_3()
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();

        if chooser_visible {
            body = body.child(
                div()
                    .w_full()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(auth_tr(
                        "Pick a method the server accepts. Switching and retrying keeps what you typed.",
                    )),
            );
        }
        if !problem.is_empty() {
            body = body.child(auth_problem_banner(&problem, theme));
        }
        if !view.auth_prompt_has_usable_method {
            body = body.child(auth_problem_banner(
                auth_tr("The server does not offer any authentication method yshell supports."),
                theme,
            ));
        }
        if chooser_visible {
            let focused_method = match stop {
                AuthPromptStop::Method(index) => Some(index),
                _ => None,
            };
            body = body.child(auth_prompt_method_chooser(
                &view,
                &methods,
                focused_method,
                theme,
                cx,
            ));
        }
        match method {
            Some(PromptMethod::Password) => {
                body = body.child(auth_prompt_password_section(
                    &view,
                    &self.auth_dialogs,
                    theme,
                    cx,
                ));
            }
            Some(PromptMethod::PublicKey) => {
                body = body.child(auth_prompt_publickey_section(
                    &view,
                    &self.auth_dialogs,
                    theme,
                    cx,
                ));
            }
            Some(PromptMethod::KeyboardInteractive) => {
                body = body.child(auth_prompt_keyboard_section(
                    &view,
                    &self.auth_dialogs,
                    theme,
                    cx,
                ));
            }
            // No usable / visible selected method: the problem banner(s) above
            // are the whole body; the primary button is disabled.
            None => {}
        }

        let footer = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .gap_2()
            .w_full()
            .flex_none()
            .child(auth_button(
                "auth-prompt-cancel",
                "Cancel",
                AuthButtonKind::Secondary,
                true,
                stop == AuthPromptStop::Cancel,
                theme,
                cx,
                |this, window, cx| this.cancel_auth_modal(AuthModal::AuthPrompt, window, cx),
            ))
            .child(auth_button(
                "auth-prompt-primary",
                primary.label,
                AuthButtonKind::Primary,
                primary.enabled,
                stop == AuthPromptStop::Primary,
                theme,
                cx,
                |this, window, cx| this.submit_auth_prompt_primary(window, cx),
            ));

        let card = auth_card(
            "auth-prompt-card",
            auth_tr("Authentication required"),
            540.0,
            theme,
            cx,
            embedded,
        )
        .max_h_full()
        // Keep the header fixed while the body scrolls.
        .child(div().flex_none().w_full().child(auth_header(
            title,
            theme.text_primary,
            "auth-prompt-close",
            AuthModal::AuthPrompt,
            theme,
            cx,
            embedded,
        )))
        .child(body)
        .child(footer);

        auth_scrim(
            "auth-prompt-scrim",
            AuthModal::AuthPrompt,
            theme,
            cx,
            card,
            embedded,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn host_view(mode: &str) -> AuthView {
        AuthView {
            host_key_prompt_visible: true,
            host_key_prompt_text: "Host key prompt body".to_owned(),
            host_key_prompt_target_text: "alice@example.com:22".to_owned(),
            host_key_prompt_known_hosts_path_text: "C:\\Users\\me\\.yshell\\known_hosts.toml"
                .to_owned(),
            host_key_prompt_algorithm_text: "ecdsa-sha2-nistp256".to_owned(),
            host_key_prompt_fingerprint_text: "aaaa bbbb cccc".to_owned(),
            host_key_prompt_expected_algorithm_text: "ssh-ed25519".to_owned(),
            host_key_prompt_expected_fingerprint_text: "1111 2222 3333".to_owned(),
            host_key_prompt_mode_text: mode.to_owned(),
            ..AuthView::default()
        }
    }

    /// A usable multi-method prompt with all three methods offered and the
    /// given selected method index. Tests adjust flags per scenario.
    fn prompt_view(selected_method: i32) -> AuthView {
        AuthView {
            auth_prompt_visible: true,
            auth_prompt_host_text: "alice@example.com:22".to_owned(),
            auth_prompt_has_usable_method: true,
            auth_prompt_selected_method: selected_method,
            auth_prompt_password_visible: true,
            auth_prompt_publickey_visible: true,
            auth_prompt_keyboard_visible: true,
            ..AuthView::default()
        }
    }

    #[test]
    fn from_projection_maps_every_auth_field() {
        let mut projection = ShellProjection::default();
        assert_eq!(AuthView::from_projection(&projection), AuthView::default());
        assert!(!AuthView::from_projection(&projection).any_visible());

        projection.password_prompt_visible = true;
        projection.password_prompt_host_text = "alice@example.com:22".to_owned();
        projection.host_key_prompt_visible = true;
        projection.host_key_prompt_text = "prompt body".to_owned();
        projection.host_key_prompt_target_text = "alice@example.com:22".to_owned();
        projection.host_key_prompt_known_hosts_path_text = "known_hosts.toml".to_owned();
        projection.host_key_prompt_algorithm_text = "ssh-ed25519".to_owned();
        projection.host_key_prompt_fingerprint_text = "aaaa bbbb".to_owned();
        projection.host_key_prompt_expected_algorithm_text = "ssh-rsa".to_owned();
        projection.host_key_prompt_expected_fingerprint_text = "cccc dddd".to_owned();
        projection.host_key_prompt_mode_text = "changed".to_owned();
        projection.settings_master_password_unlock_visible = true;
        projection.settings_master_password_unlock_error_text = "wrong-current".to_owned();

        let view = AuthView::from_projection(&projection);
        assert_eq!(
            view,
            AuthView {
                password_prompt_visible: true,
                password_prompt_host_text: "alice@example.com:22".to_owned(),
                host_key_prompt_visible: true,
                host_key_prompt_text: "prompt body".to_owned(),
                host_key_prompt_target_text: "alice@example.com:22".to_owned(),
                host_key_prompt_known_hosts_path_text: "known_hosts.toml".to_owned(),
                host_key_prompt_algorithm_text: "ssh-ed25519".to_owned(),
                host_key_prompt_fingerprint_text: "aaaa bbbb".to_owned(),
                host_key_prompt_expected_algorithm_text: "ssh-rsa".to_owned(),
                host_key_prompt_expected_fingerprint_text: "cccc dddd".to_owned(),
                host_key_prompt_mode_text: "changed".to_owned(),
                master_unlock_visible: true,
                master_unlock_error_text: "wrong-current".to_owned(),
                ..AuthView::default()
            }
        );
        assert!(view.any_visible());
    }

    #[test]
    fn from_projection_maps_every_auth_prompt_field() {
        let mut projection = ShellProjection::default();
        assert_eq!(AuthView::from_projection(&projection), AuthView::default());
        projection.auth_prompt_visible = true;
        projection.auth_prompt_host_text = "alice@example.com:2222".to_owned();
        projection.auth_prompt_problem_text = "The server rejected these credentials.".to_owned();
        projection.auth_prompt_has_usable_method = true;
        projection.auth_prompt_selected_method = 2;
        projection.auth_prompt_password_visible = true;
        projection.auth_prompt_publickey_visible = true;
        projection.auth_prompt_keyboard_visible = true;
        projection.auth_prompt_submit_enabled = true;
        projection.auth_prompt_password_text = "draft-password".to_owned();
        projection.auth_prompt_remember_password = true;
        projection.auth_prompt_key_options = vec![
            AuthKeyOption {
                id: "key-1".to_owned(),
                label: "Work key".to_owned(),
                detail: "ssh-ed25519 SHA256:abc".to_owned(),
            },
            AuthKeyOption {
                id: "key-2".to_owned(),
                label: "Lab key".to_owned(),
                detail: "ssh-rsa SHA256:def".to_owned(),
            },
        ];
        projection.auth_prompt_selected_key_index = 1;
        projection.auth_prompt_selected_key_label = "Lab key ssh-rsa".to_owned();
        projection.auth_prompt_passphrase_text = "draft-passphrase".to_owned();
        projection.auth_prompt_use_agent = true;
        projection.auth_prompt_publickey_submit_enabled = true;
        projection.auth_prompt_challenge_name = "One-time code".to_owned();
        projection.auth_prompt_challenge_instruction =
            "Enter the code from your device.".to_owned();
        projection.auth_prompt_challenge_prompts = vec![
            AuthPromptQuestion {
                text: "Password:".to_owned(),
                echo: false,
                answer: "secret-answer".to_owned(),
            },
            AuthPromptQuestion {
                text: "Verification code:".to_owned(),
                echo: true,
                answer: "123456".to_owned(),
            },
        ];
        projection.auth_prompt_challenge_round = 2;
        projection.auth_prompt_challenge_round_total = 3;
        projection.auth_prompt_keyboard_final_round = true;
        projection.auth_prompt_keyboard_submit_enabled = true;

        let view = AuthView::from_projection(&projection);
        let expected = AuthView {
            auth_prompt_visible: true,
            auth_prompt_host_text: "alice@example.com:2222".to_owned(),
            auth_prompt_problem_text: "The server rejected these credentials.".to_owned(),
            auth_prompt_has_usable_method: true,
            auth_prompt_selected_method: 2,
            auth_prompt_password_visible: true,
            auth_prompt_publickey_visible: true,
            auth_prompt_keyboard_visible: true,
            auth_prompt_submit_enabled: true,
            auth_prompt_password_text: "draft-password".to_owned(),
            auth_prompt_remember_password: true,
            auth_prompt_key_options: vec![
                AuthKeyOption {
                    id: "key-1".to_owned(),
                    label: "Work key".to_owned(),
                    detail: "ssh-ed25519 SHA256:abc".to_owned(),
                },
                AuthKeyOption {
                    id: "key-2".to_owned(),
                    label: "Lab key".to_owned(),
                    detail: "ssh-rsa SHA256:def".to_owned(),
                },
            ],
            auth_prompt_selected_key_index: 1,
            auth_prompt_selected_key_label: "Lab key ssh-rsa".to_owned(),
            auth_prompt_passphrase_text: "draft-passphrase".to_owned(),
            auth_prompt_use_agent: true,
            auth_prompt_publickey_submit_enabled: true,
            auth_prompt_challenge_name: "One-time code".to_owned(),
            auth_prompt_challenge_instruction: "Enter the code from your device.".to_owned(),
            auth_prompt_challenge_prompts: vec![
                AuthPromptQuestion {
                    text: "Password:".to_owned(),
                    echo: false,
                    answer: "secret-answer".to_owned(),
                },
                AuthPromptQuestion {
                    text: "Verification code:".to_owned(),
                    echo: true,
                    answer: "123456".to_owned(),
                },
            ],
            auth_prompt_challenge_round: 2,
            auth_prompt_challenge_round_total: 3,
            auth_prompt_keyboard_final_round: true,
            auth_prompt_keyboard_submit_enabled: true,
            ..AuthView::default()
        };
        assert_eq!(view, expected);
        assert!(view.any_visible());
    }

    #[test]
    fn auth_prompt_visible_alone_counts_as_a_visible_auth_modal() {
        let mut view = AuthView::default();
        assert!(!view.any_visible());
        view.auth_prompt_visible = true;
        assert!(view.any_visible());
        assert_eq!(active_auth_modal(&view), Some(AuthModal::AuthPrompt));
    }

    #[test]
    fn active_modal_priority_is_master_then_host_key_then_password() {
        let mut view = AuthView::default();
        assert_eq!(active_auth_modal(&view), None);

        view.password_prompt_visible = true;
        assert_eq!(active_auth_modal(&view), Some(AuthModal::Password));

        view.host_key_prompt_visible = true;
        assert_eq!(active_auth_modal(&view), Some(AuthModal::HostKey));

        view.master_unlock_visible = true;
        assert_eq!(active_auth_modal(&view), Some(AuthModal::MasterUnlock));

        view.master_unlock_visible = false;
        assert_eq!(active_auth_modal(&view), Some(AuthModal::HostKey));
        view.host_key_prompt_visible = false;
        assert_eq!(active_auth_modal(&view), Some(AuthModal::Password));
        view.password_prompt_visible = false;
        assert_eq!(active_auth_modal(&view), None);
    }

    #[test]
    fn active_modal_priority_puts_the_auth_prompt_below_password_and_above_nothing() {
        let mut view = prompt_view(0);
        assert_eq!(active_auth_modal(&view), Some(AuthModal::AuthPrompt));

        view.password_prompt_visible = true;
        assert_eq!(active_auth_modal(&view), Some(AuthModal::Password));
        view.host_key_prompt_visible = true;
        assert_eq!(active_auth_modal(&view), Some(AuthModal::HostKey));
        view.master_unlock_visible = true;
        assert_eq!(active_auth_modal(&view), Some(AuthModal::MasterUnlock));

        view.master_unlock_visible = false;
        assert_eq!(active_auth_modal(&view), Some(AuthModal::HostKey));
        view.host_key_prompt_visible = false;
        assert_eq!(active_auth_modal(&view), Some(AuthModal::Password));
        view.password_prompt_visible = false;
        assert_eq!(active_auth_modal(&view), Some(AuthModal::AuthPrompt));
        view.auth_prompt_visible = false;
        assert_eq!(active_auth_modal(&view), None);
    }

    #[test]
    fn master_unlock_error_text_maps_host_ids() {
        assert_eq!(master_unlock_error_text(""), None);
        assert_eq!(master_unlock_error_text("   "), None);
        assert_eq!(
            master_unlock_error_text("wrong-current"),
            Some("Incorrect master password. Try again.")
        );
        assert_eq!(
            master_unlock_error_text("not-set"),
            Some("No master password is set.")
        );
        assert_eq!(
            master_unlock_error_text("too-short"),
            Some("Use at least 8 characters.")
        );
        assert_eq!(
            master_unlock_error_text("mismatch"),
            Some("The passwords do not match.")
        );
        assert_eq!(
            master_unlock_error_text("current-required"),
            Some("Enter the current master password.")
        );
        // Unknown non-empty text is shown as-is rather than silently dropped.
        assert_eq!(master_unlock_error_text("disk-full"), Some("disk-full"));
    }

    #[test]
    fn masked_password_is_one_bullet_per_character_and_never_the_secret() {
        assert_eq!(masked_password(""), "");
        assert_eq!(masked_password("hunter2"), "•••••••");
        // One bullet per `char`, not per UTF-8 byte.
        assert_eq!(masked_password("密码ok"), "••••");
        let masked = masked_password("correct horse battery staple");
        assert_eq!(masked.chars().count(), 28);
        assert!(!masked.contains("horse"));
        assert!(masked.chars().all(|ch| ch == '•'));
    }

    #[test]
    fn single_line_filter_keeps_printable_text_and_drops_control_chars() {
        assert_eq!(filter_single_line_input("pass word"), "pass word");
        assert_eq!(
            filter_single_line_input("line1\r\nline2\tend"),
            "line1line2end"
        );
        assert_eq!(filter_single_line_input("\0\u{7f}abc"), "abc");
        assert_eq!(filter_single_line_input("密码 €"), "密码 €");
        assert_eq!(filter_single_line_input("\r\n\t"), "");
    }

    #[test]
    fn password_submit_action_sends_the_full_input_as_a_string_arg() {
        assert_eq!(submit_password_action(""), None);
        assert_eq!(
            submit_password_action("hunter2"),
            Some(ShellAction::HostUiCall {
                method: "submit_password",
                args: vec![HostArg::Str("hunter2".to_owned())],
            })
        );
        // The Host test `submit_password_keeps_surrounding_whitespace` shows
        // whitespace is part of a password: the view must not trim it.
        assert_eq!(
            submit_password_action("  hunter2  "),
            Some(ShellAction::HostUiCall {
                method: "submit_password",
                args: vec![HostArg::Str("  hunter2  ".to_owned())],
            })
        );
    }

    #[test]
    fn master_input_changes_send_the_full_value_every_time() {
        assert_eq!(
            update_master_password_action("abc"),
            ShellAction::HostUiCall {
                method: "update_master_password_unlock_password",
                args: vec![HostArg::Str("abc".to_owned())],
            }
        );
        // Backspacing to empty must still tell the Host (it clears its copy).
        assert_eq!(
            update_master_password_action(""),
            ShellAction::HostUiCall {
                method: "update_master_password_unlock_password",
                args: vec![HostArg::Str(String::new())],
            }
        );
    }

    #[test]
    fn enter_submits_password_only_when_non_empty() {
        assert_eq!(
            enter_actions(AuthModal::Password, "", "ignored"),
            Vec::<ShellAction>::new()
        );
        assert_eq!(
            enter_actions(AuthModal::Password, "s3cret", "ignored"),
            vec![ShellAction::HostUiCall {
                method: "submit_password",
                args: vec![HostArg::Str("s3cret".to_owned())],
            }]
        );
    }

    #[test]
    fn enter_syncs_then_submits_master_password() {
        assert_eq!(
            enter_actions(AuthModal::MasterUnlock, "ignored", "open-sesame"),
            vec![
                ShellAction::HostUiCall {
                    method: "update_master_password_unlock_password",
                    args: vec![HostArg::Str("open-sesame".to_owned())],
                },
                ShellAction::HostUiCall {
                    method: "submit_master_password_unlock",
                    args: vec![],
                },
            ]
        );
    }

    #[test]
    fn enter_never_trusts_a_host_key_in_either_mode() {
        assert!(enter_actions(AuthModal::HostKey, "pw", "master").is_empty());
        let mut first = host_view("first-trust");
        first.host_key_prompt_visible = true;
        let mut changed = host_view("changed");
        changed.host_key_prompt_visible = true;
        // The Enter mapping is modal-based, not mode-based: it stays empty.
        assert!(enter_actions(AuthModal::HostKey, "", "").is_empty());
    }

    #[test]
    fn cancel_actions_target_the_active_modal() {
        assert_eq!(
            cancel_auth_action(AuthModal::Password),
            ShellAction::HostUiCall {
                method: "cancel_password_prompt",
                args: vec![],
            }
        );
        assert_eq!(
            cancel_auth_action(AuthModal::HostKey),
            ShellAction::HostUiCall {
                method: "cancel_host_key_prompt",
                args: vec![],
            }
        );
        assert_eq!(
            cancel_auth_action(AuthModal::MasterUnlock),
            ShellAction::HostUiCall {
                method: "dismiss_master_password_unlock",
                args: vec![],
            }
        );
        assert_eq!(
            cancel_auth_action(AuthModal::AuthPrompt),
            ShellAction::HostUiCall {
                method: "cancel_auth_prompt",
                args: vec![],
            }
        );
    }

    #[test]
    fn host_key_and_master_button_actions_use_the_real_host_methods() {
        assert_eq!(
            trust_host_key_once_action(),
            ShellAction::HostUiCall {
                method: "trust_host_key_once",
                args: vec![],
            }
        );
        assert_eq!(
            trust_host_key_and_save_action(),
            ShellAction::HostUiCall {
                method: "trust_host_key_and_save",
                args: vec![],
            }
        );
        assert_eq!(
            submit_master_unlock_action(),
            ShellAction::HostUiCall {
                method: "submit_master_password_unlock",
                args: vec![],
            }
        );
    }

    #[test]
    fn host_key_changed_mode_hides_trust_once_and_offers_only_replace() {
        // first-trust: Trust Once + Trust and Save (accent, non-destructive).
        let first = host_key_actions(HostKeyKind::FirstTrust);
        assert!(first.trust_once);
        assert!(!first.copy_details);
        assert_eq!(first.save_label, "Trust and Save");
        assert!(!first.save_is_critical);

        // changed: no Trust Once; only Copy Details + destructive Replace and
        // Trust (Slint parity).
        let changed = host_key_actions(HostKeyKind::Changed);
        assert!(!changed.trust_once);
        assert!(changed.copy_details);
        assert_eq!(changed.save_label, "Replace and Trust");
        assert!(changed.save_is_critical);

        // Empty / unknown mode falls back to the non-destructive actions.
        let unknown = host_key_actions(HostKeyKind::Unknown);
        assert!(unknown.trust_once);
        assert!(!unknown.copy_details);
        assert_eq!(unknown.save_label, "Trust and Save");
        assert!(!unknown.save_is_critical);
    }

    #[test]
    fn host_key_mode_text_selects_title_and_lead() {
        assert_eq!(
            HostKeyKind::from_mode_text("first-trust"),
            HostKeyKind::FirstTrust
        );
        assert_eq!(HostKeyKind::from_mode_text("changed"), HostKeyKind::Changed);
        assert_eq!(HostKeyKind::from_mode_text(""), HostKeyKind::Unknown);
        assert_eq!(HostKeyKind::from_mode_text("other"), HostKeyKind::Unknown);
        assert_eq!(
            HostKeyKind::from_mode_text(" changed "),
            HostKeyKind::Changed
        );

        assert_eq!(HostKeyKind::FirstTrust.title(), "First-time host key");
        assert_eq!(HostKeyKind::Changed.title(), "Host key changed");
        assert_eq!(HostKeyKind::Unknown.title(), "Host Key Confirmation");

        assert_eq!(
            HostKeyKind::FirstTrust.lead("alice@example.com:22"),
            "First-time host key for alice@example.com:22."
        );
        assert_eq!(
            HostKeyKind::Changed.lead("alice@example.com:22"),
            "Host key changed for alice@example.com:22."
        );
        assert_eq!(HostKeyKind::Changed.lead(""), "Host key changed.");
        assert_eq!(
            HostKeyKind::Unknown.lead("ignored"),
            "Verify the host key before continuing."
        );
        assert!(!HostKeyKind::FirstTrust.is_changed());
        assert!(!HostKeyKind::Unknown.is_changed());
        assert!(HostKeyKind::Changed.is_changed());
    }

    #[test]
    fn host_key_rows_show_expected_only_for_changed_mode() {
        let first = host_key_details_rows(&host_view("first-trust"));
        assert_eq!(
            first,
            vec![
                ("Target", "alice@example.com:22".to_owned()),
                (
                    "Known hosts",
                    "C:\\Users\\me\\.yshell\\known_hosts.toml".to_owned()
                ),
                (
                    "Fingerprint",
                    "ecdsa-sha2-nistp256 aaaa bbbb cccc".to_owned()
                ),
            ]
        );

        let changed = host_key_details_rows(&host_view("changed"));
        assert_eq!(
            changed,
            vec![
                ("Target", "alice@example.com:22".to_owned()),
                (
                    "Known hosts",
                    "C:\\Users\\me\\.yshell\\known_hosts.toml".to_owned()
                ),
                ("Expected", "ssh-ed25519 1111 2222 3333".to_owned()),
                ("Presented", "ecdsa-sha2-nistp256 aaaa bbbb cccc".to_owned()),
            ]
        );
    }

    #[test]
    fn host_key_rows_skip_empty_fields_and_join_partial_key_facts() {
        let mut view = host_view("");
        view.host_key_prompt_target_text.clear();
        view.host_key_prompt_known_hosts_path_text = "  ".to_owned();
        view.host_key_prompt_expected_algorithm_text.clear();
        view.host_key_prompt_expected_fingerprint_text.clear();
        view.host_key_prompt_algorithm_text.clear();
        view.host_key_prompt_fingerprint_text = "dead beef".to_owned();
        assert_eq!(
            host_key_details_rows(&view),
            vec![("Fingerprint", "dead beef".to_owned())]
        );

        view.host_key_prompt_algorithm_text = "ssh-rsa".to_owned();
        assert_eq!(
            host_key_details_rows(&view),
            vec![("Fingerprint", "ssh-rsa dead beef".to_owned())]
        );
    }

    #[test]
    fn host_key_copy_details_include_target_fingerprints_and_prompt_body() {
        let changed = host_key_copy_details_text(&host_view("changed"));
        assert!(changed.contains("Host key changed for alice@example.com:22."));
        assert!(changed.contains("Target: alice@example.com:22"));
        assert!(changed.contains("Known hosts: C:\\Users\\me\\.yshell\\known_hosts.toml"));
        assert!(changed.contains("Expected: ssh-ed25519 1111 2222 3333"));
        assert!(changed.contains("Presented: ecdsa-sha2-nistp256 aaaa bbbb cccc"));
        assert!(changed.contains("Host key prompt body"));

        let first = host_key_copy_details_text(&host_view("first-trust"));
        assert!(first.contains("Fingerprint: ecdsa-sha2-nistp256 aaaa bbbb cccc"));
        assert!(!first.contains("Expected:"));
        assert!(!first.contains("Presented:"));
    }

    #[test]
    fn sync_clears_inputs_only_when_the_host_prompt_is_hidden() {
        let mut state = AuthDialogsState {
            password_input: "hunter2".to_owned(),
            master_input: "open-sesame".to_owned(),
            ..AuthDialogsState::default()
        };
        let mut view = AuthView {
            password_prompt_visible: true,
            host_key_prompt_visible: true,
            master_unlock_visible: true,
            auth_prompt_visible: true,
            auth_prompt_host_text: "alice@example.com:22".to_owned(),
            ..AuthView::default()
        };
        // Establish the prompt identity, then seed the prompt buffers (as if
        // the user had typed into the already-visible prompt).
        state.sync(&view);
        state.prompt_password = "prompt-pw".to_owned();
        state.prompt_passphrase = "prompt-kp".to_owned();
        state.sync(&view);
        assert_eq!(state.password_input, "hunter2");
        assert_eq!(state.master_input, "open-sesame");
        assert_eq!(state.prompt_password, "prompt-pw");
        assert_eq!(state.prompt_passphrase, "prompt-kp");

        view.password_prompt_visible = false;
        state.sync(&view);
        assert_eq!(state.password_input, "");
        assert_eq!(state.master_input, "open-sesame");
        assert_eq!(state.prompt_password, "prompt-pw");
        assert_eq!(state.prompt_passphrase, "prompt-kp");

        view.master_unlock_visible = false;
        state.sync(&view);
        assert_eq!(state.master_input, "");
        assert_eq!(state.prompt_password, "prompt-pw");

        // The auth prompt keeps its own buffers until its own flag is off.
        view.auth_prompt_visible = false;
        state.sync(&view);
        assert_eq!(state.prompt_password, "");
        assert_eq!(state.prompt_passphrase, "");
    }

    #[test]
    fn auth_dialogs_state_debug_never_prints_secrets() {
        let state = AuthDialogsState {
            password_input: "hunter2".to_owned(),
            master_input: "open-sesame".to_owned(),
            prompt_password: "prompt-secret-pw".to_owned(),
            prompt_passphrase: "key-secret-passphrase".to_owned(),
            prompt_answers: vec!["otp-secret".to_owned(), "echo-secret".to_owned()],
            ..AuthDialogsState::default()
        };
        let debug = format!("{state:?}");
        assert!(!debug.contains("hunter2"));
        assert!(!debug.contains("open-sesame"));
        assert!(!debug.contains("prompt-secret-pw"));
        assert!(!debug.contains("key-secret-passphrase"));
        assert!(!debug.contains("otp-secret"));
        assert!(!debug.contains("echo-secret"));
        assert!(debug.contains("redacted"));
        assert!(debug.contains("2 answers"));
    }

    // -----------------------------------------------------------------------
    // Phase 6: multi-method auth prompt (`auth_prompt_*`)
    // -----------------------------------------------------------------------

    fn host_call(method: &'static str, args: Vec<HostArg>) -> ShellAction {
        ShellAction::HostUiCall { method, args }
    }

    #[test]
    fn prompt_method_indices_labels_and_visibility_are_stable() {
        assert_eq!(PromptMethod::from_index(0), Some(PromptMethod::Password));
        assert_eq!(PromptMethod::from_index(1), Some(PromptMethod::PublicKey));
        assert_eq!(
            PromptMethod::from_index(2),
            Some(PromptMethod::KeyboardInteractive)
        );
        assert_eq!(PromptMethod::from_index(-1), None);
        assert_eq!(PromptMethod::from_index(3), None);
        assert_eq!(PromptMethod::Password.index(), 0);
        assert_eq!(PromptMethod::PublicKey.index(), 1);
        assert_eq!(PromptMethod::KeyboardInteractive.index(), 2);
        assert_eq!(PromptMethod::Password.label(), "Password");
        assert_eq!(PromptMethod::PublicKey.label(), "Public key");
        assert_eq!(
            PromptMethod::KeyboardInteractive.label(),
            "Keyboard interactive"
        );

        let mut view = AuthView {
            auth_prompt_password_visible: true,
            ..AuthView::default()
        };
        assert_eq!(visible_prompt_methods(&view), vec![PromptMethod::Password]);
        view.auth_prompt_keyboard_visible = true;
        assert_eq!(
            visible_prompt_methods(&view),
            vec![PromptMethod::Password, PromptMethod::KeyboardInteractive]
        );
        view.auth_prompt_publickey_visible = true;
        assert_eq!(
            visible_prompt_methods(&view),
            vec![
                PromptMethod::Password,
                PromptMethod::PublicKey,
                PromptMethod::KeyboardInteractive
            ]
        );
        assert!(visible_prompt_methods(&AuthView::default()).is_empty());
    }

    #[test]
    fn method_chooser_appears_only_when_more_than_one_usable_method_is_offered() {
        let mut view = prompt_view(0);
        assert!(prompt_method_chooser_visible(&view));

        // password-only: fields render directly, no chooser.
        view.auth_prompt_publickey_visible = false;
        view.auth_prompt_keyboard_visible = false;
        assert!(!prompt_method_chooser_visible(&view));

        // password + keyboard: chooser visible.
        view.auth_prompt_keyboard_visible = true;
        assert!(prompt_method_chooser_visible(&view));

        // Nothing usable: never selectable, even with several visible flags.
        view.auth_prompt_has_usable_method = false;
        assert!(!prompt_method_chooser_visible(&view));

        // key-only: single method -> no chooser.
        let key_only = AuthView {
            auth_prompt_has_usable_method: true,
            auth_prompt_selected_method: 1,
            auth_prompt_publickey_visible: true,
            ..AuthView::default()
        };
        assert_eq!(
            visible_prompt_methods(&key_only),
            vec![PromptMethod::PublicKey]
        );
        assert!(!prompt_method_chooser_visible(&key_only));
    }

    #[test]
    fn selected_prompt_method_requires_a_usable_visible_selection() {
        let mut view = prompt_view(0);
        assert_eq!(selected_prompt_method(&view), Some(PromptMethod::Password));
        view.auth_prompt_selected_method = 1;
        assert_eq!(selected_prompt_method(&view), Some(PromptMethod::PublicKey));
        view.auth_prompt_selected_method = 2;
        assert_eq!(
            selected_prompt_method(&view),
            Some(PromptMethod::KeyboardInteractive)
        );

        // Selected method hidden -> no body, no enabled primary (safe fallback).
        view.auth_prompt_keyboard_visible = false;
        assert_eq!(selected_prompt_method(&view), None);
        view.auth_prompt_selected_method = 1;
        view.auth_prompt_publickey_visible = false;
        assert_eq!(selected_prompt_method(&view), None);
        // Unknown index -> None.
        view.auth_prompt_selected_method = 7;
        view.auth_prompt_publickey_visible = true;
        assert_eq!(selected_prompt_method(&view), None);
        // No usable method -> None even when the selected method is visible.
        view.auth_prompt_selected_method = 0;
        view.auth_prompt_has_usable_method = false;
        assert_eq!(selected_prompt_method(&view), None);
    }

    #[test]
    fn primary_label_is_continue_only_on_a_non_final_keyboard_round() {
        let mut view = prompt_view(0);
        assert_eq!(prompt_primary_label(&view), "Connect");
        view.auth_prompt_selected_method = 1;
        assert_eq!(prompt_primary_label(&view), "Connect");
        view.auth_prompt_selected_method = 2;
        view.auth_prompt_keyboard_final_round = false;
        assert_eq!(prompt_primary_label(&view), "Continue");
        view.auth_prompt_keyboard_final_round = true;
        assert_eq!(prompt_primary_label(&view), "Connect");
        // No usable method: safe "Connect" label (the button is disabled).
        view.auth_prompt_has_usable_method = false;
        view.auth_prompt_keyboard_final_round = false;
        assert_eq!(prompt_primary_label(&view), "Connect");
    }

    #[test]
    fn password_primary_is_enabled_by_the_local_buffer_not_a_stale_host_flag() {
        let mut view = prompt_view(0);
        view.auth_prompt_password_visible = true;
        view.auth_prompt_publickey_visible = false;
        view.auth_prompt_keyboard_visible = false;
        let mut state = AuthDialogsState::default();

        // Empty local buffer: disabled even if the Host flag is (stale) true.
        // A cleared field must never submit an older Host-side secret.
        view.auth_prompt_submit_enabled = true;
        assert!(!prompt_primary(&view, &state).enabled);
        assert_eq!(prompt_primary(&view, &state).label, "Connect");

        // Non-empty local buffer: enabled even while the Host flag lags false;
        // the submit sequence syncs the full buffer before submit_auth_prompt.
        view.auth_prompt_submit_enabled = false;
        state.prompt_password = "hunter2".to_owned();
        assert!(prompt_primary(&view, &state).enabled);

        // has_usable_method=false always disables.
        view.auth_prompt_has_usable_method = false;
        assert!(!prompt_primary(&view, &state).enabled);
    }

    #[test]
    fn publickey_and_keyboard_primary_follow_their_host_enabled_flags() {
        let mut state = AuthDialogsState {
            prompt_passphrase: "typed-passphrase".to_owned(),
            prompt_answers: vec!["typed-answer".to_owned()],
            ..AuthDialogsState::default()
        };
        state.prompt_focus = 0;

        let mut view = prompt_view(1);
        assert!(!prompt_primary(&view, &state).enabled); // Host flag false
        view.auth_prompt_publickey_submit_enabled = true;
        assert!(prompt_primary(&view, &state).enabled);
        view.auth_prompt_use_agent = true;
        assert!(prompt_primary(&view, &state).enabled); // agent is a valid option
        view.auth_prompt_publickey_submit_enabled = false;
        assert!(!prompt_primary(&view, &state).enabled); // local passphrase never enables

        let mut view = prompt_view(2);
        view.auth_prompt_challenge_prompts = vec![AuthPromptQuestion {
            text: "OTP".to_owned(),
            echo: true,
            answer: String::new(),
        }];
        assert!(!prompt_primary(&view, &state).enabled);
        view.auth_prompt_keyboard_submit_enabled = true;
        assert!(prompt_primary(&view, &state).enabled);
        view.auth_prompt_keyboard_final_round = true;
        assert!(prompt_primary(&view, &state).enabled);
        view.auth_prompt_keyboard_final_round = false;
        assert_eq!(prompt_primary(&view, &state).label, "Continue");
        view.auth_prompt_has_usable_method = false;
        assert!(!prompt_primary(&view, &state).enabled);
    }

    #[test]
    fn password_submit_syncs_the_complete_buffer_then_submits() {
        let mut view = prompt_view(0);
        view.auth_prompt_publickey_visible = false;
        view.auth_prompt_keyboard_visible = false;
        let mut state = AuthDialogsState::default();
        assert!(prompt_submit_actions(&view, &state).is_empty());

        state.prompt_password = "  hunter2  ".to_owned();
        let actions = prompt_submit_actions(&view, &state);
        assert_eq!(
            actions,
            vec![
                host_call(
                    "update_auth_prompt_password",
                    vec![HostArg::Str("  hunter2  ".to_owned())]
                ),
                host_call("submit_auth_prompt", vec![]),
            ]
        );
        // Whitespace is part of a password: never trim before syncing.
        assert!(actions
            .iter()
            .all(|action| !matches!(action, ShellAction::HostUiCall { method, .. } if method.contains("remember"))));

        // has_usable_method=false: never submits, even with a full buffer.
        view.auth_prompt_has_usable_method = false;
        assert!(prompt_submit_actions(&view, &state).is_empty());
    }

    #[test]
    fn publickey_submit_syncs_the_passphrase_unless_ssh_agent_is_on() {
        let mut view = prompt_view(1);
        view.auth_prompt_publickey_submit_enabled = true;
        let state = AuthDialogsState {
            prompt_passphrase: "key-passphrase".to_owned(),
            ..AuthDialogsState::default()
        };
        assert_eq!(
            prompt_submit_actions(&view, &state),
            vec![
                host_call(
                    "update_auth_prompt_passphrase",
                    vec![HostArg::Str("key-passphrase".to_owned())]
                ),
                host_call("submit_auth_prompt", vec![]),
            ]
        );

        // ssh-agent on: the passphrase field is disabled; only submit is sent.
        view.auth_prompt_use_agent = true;
        assert_eq!(
            prompt_submit_actions(&view, &state),
            vec![host_call("submit_auth_prompt", vec![])]
        );

        // Host flag off: no submit even with a typed passphrase.
        view.auth_prompt_publickey_submit_enabled = false;
        assert!(prompt_submit_actions(&view, &state).is_empty());
    }

    #[test]
    fn keyboard_round_submit_syncs_every_answer_then_submits_the_round_including_the_final_round() {
        let mut view = prompt_view(2);
        view.auth_prompt_challenge_prompts = vec![
            AuthPromptQuestion {
                text: "Password:".to_owned(),
                echo: false,
                answer: String::new(),
            },
            AuthPromptQuestion {
                text: "Verification code:".to_owned(),
                echo: true,
                answer: String::new(),
            },
        ];
        view.auth_prompt_keyboard_submit_enabled = true;
        view.auth_prompt_keyboard_final_round = false;
        let state = AuthDialogsState {
            prompt_answers: vec!["s3cret".to_owned(), "123456".to_owned()],
            ..AuthDialogsState::default()
        };

        let expected = vec![
            host_call(
                "update_auth_prompt_keyboard_answer",
                vec![HostArg::Int(0), HostArg::Str("s3cret".to_owned())],
            ),
            host_call(
                "update_auth_prompt_keyboard_answer",
                vec![HostArg::Int(1), HostArg::Str("123456".to_owned())],
            ),
            host_call("submit_auth_prompt_keyboard_round", vec![]),
        ];
        let non_final = prompt_submit_actions(&view, &state);
        assert_eq!(non_final, expected);
        assert_eq!(prompt_primary(&view, &state).label, "Continue");
        assert!(non_final.iter().all(
            |action| !matches!(action, ShellAction::HostUiCall { method, .. } if *method == "submit_auth_prompt")
        ));

        // Final round ("Connect"): STILL the round call. Host submit_auth_prompt
        // rejects keyboard-interactive ("Submit the keyboard-interactive round
        // first."), and Slint's submit-primary always calls submit-keyboard-round.
        view.auth_prompt_keyboard_final_round = true;
        assert_eq!(prompt_primary(&view, &state).label, "Connect");
        let final_actions = prompt_submit_actions(&view, &state);
        assert_eq!(final_actions, expected);
        assert!(final_actions.iter().all(
            |action| !matches!(action, ShellAction::HostUiCall { method, .. } if *method == "submit_auth_prompt")
        ));

        // Host flag off / no usable method: nothing is sent.
        view.auth_prompt_keyboard_submit_enabled = false;
        assert!(prompt_submit_actions(&view, &state).is_empty());
        view.auth_prompt_keyboard_submit_enabled = true;
        view.auth_prompt_has_usable_method = false;
        assert!(prompt_submit_actions(&view, &state).is_empty());
    }

    #[test]
    fn keyboard_round_submit_uses_host_answers_for_missing_local_entries() {
        let mut view = prompt_view(2);
        view.auth_prompt_keyboard_submit_enabled = true;
        view.auth_prompt_challenge_prompts = vec![
            AuthPromptQuestion {
                text: "One".to_owned(),
                echo: true,
                answer: "host-draft-1".to_owned(),
            },
            AuthPromptQuestion {
                text: "Two".to_owned(),
                echo: false,
                answer: "host-draft-2".to_owned(),
            },
        ];
        let state = AuthDialogsState {
            prompt_answers: vec!["local-1".to_owned()],
            ..AuthDialogsState::default()
        };
        assert_eq!(
            prompt_submit_actions(&view, &state),
            vec![
                host_call(
                    "update_auth_prompt_keyboard_answer",
                    vec![HostArg::Int(0), HostArg::Str("local-1".to_owned())]
                ),
                host_call(
                    "update_auth_prompt_keyboard_answer",
                    vec![HostArg::Int(1), HostArg::Str("host-draft-2".to_owned())]
                ),
                host_call("submit_auth_prompt_keyboard_round", vec![]),
            ]
        );
    }

    #[test]
    fn prompt_edit_routes_password_and_passphrase_to_the_local_buffer_and_full_value_action() {
        let mut state = AuthDialogsState::default();

        // Password: append / backspace edit the masked local buffer.
        assert_eq!(
            prompt_append_text(&mut state, Some(PromptMethod::Password), 0, false, "hun"),
            Some(PromptEdit::Password)
        );
        assert_eq!(
            prompt_append_text(&mut state, Some(PromptMethod::Password), 0, false, "ter2"),
            Some(PromptEdit::Password)
        );
        assert_eq!(state.prompt_password, "hunter2");
        assert_eq!(
            prompt_edit_action(&state, PromptEdit::Password),
            host_call(
                "update_auth_prompt_password",
                vec![HostArg::Str("hunter2".to_owned())]
            )
        );
        // Control-only paste/typing changes nothing and sends nothing.
        assert_eq!(
            prompt_append_text(&mut state, Some(PromptMethod::Password), 0, false, "\r\n\t"),
            None
        );
        assert_eq!(state.prompt_password, "hunter2");
        assert_eq!(
            prompt_backspace_text(&mut state, Some(PromptMethod::Password), 0, false),
            Some(PromptEdit::Password)
        );
        assert_eq!(state.prompt_password, "hunter");
        assert_eq!(
            prompt_edit_action(&state, PromptEdit::Password),
            host_call(
                "update_auth_prompt_password",
                vec![HostArg::Str("hunter".to_owned())]
            )
        );
        // Backspace on an empty buffer changes nothing.
        state.prompt_password.clear();
        assert_eq!(
            prompt_backspace_text(&mut state, Some(PromptMethod::Password), 0, false),
            None
        );

        // Public key: passphrase is editable only while ssh-agent is off.
        assert_eq!(
            prompt_append_text(&mut state, Some(PromptMethod::PublicKey), 0, false, "kp"),
            Some(PromptEdit::Passphrase)
        );
        assert_eq!(state.prompt_passphrase, "kp");
        assert_eq!(
            prompt_edit_action(&state, PromptEdit::Passphrase),
            host_call(
                "update_auth_prompt_passphrase",
                vec![HostArg::Str("kp".to_owned())]
            )
        );
        assert_eq!(
            prompt_append_text(
                &mut state,
                Some(PromptMethod::PublicKey),
                0,
                true,
                "ignored"
            ),
            None
        );
        assert_eq!(
            prompt_backspace_text(&mut state, Some(PromptMethod::PublicKey), 0, true),
            None
        );
        assert_eq!(state.prompt_passphrase, "kp");

        // No selected method: ignored.
        assert_eq!(prompt_append_text(&mut state, None, 0, false, "x"), None);
        assert_eq!(prompt_backspace_text(&mut state, None, 0, false), None);
    }

    #[test]
    fn keyboard_answer_edits_target_the_focused_prompt_and_send_index_plus_full_value() {
        // No active answers yet (no challenge): typing is ignored.
        let mut empty = AuthDialogsState::default();
        assert_eq!(
            prompt_append_text(
                &mut empty,
                Some(PromptMethod::KeyboardInteractive),
                0,
                false,
                "x"
            ),
            None
        );
        assert_eq!(
            prompt_backspace_text(
                &mut empty,
                Some(PromptMethod::KeyboardInteractive),
                0,
                false
            ),
            None
        );

        let mut state = AuthDialogsState {
            prompt_answers: vec![String::new(), String::new()],
            ..AuthDialogsState::default()
        };
        // Focus 0 edits answer 0.
        assert_eq!(
            prompt_append_text(
                &mut state,
                Some(PromptMethod::KeyboardInteractive),
                0,
                false,
                "first"
            ),
            Some(PromptEdit::Answer(0))
        );
        assert_eq!(
            prompt_edit_action(&state, PromptEdit::Answer(0)),
            host_call(
                "update_auth_prompt_keyboard_answer",
                vec![HostArg::Int(0), HostArg::Str("first".to_owned())]
            )
        );

        // Focus 1 edits answer 1; echo=false vs echo=true does not change editing.
        assert_eq!(
            prompt_append_text(
                &mut state,
                Some(PromptMethod::KeyboardInteractive),
                1,
                false,
                "123456"
            ),
            Some(PromptEdit::Answer(1))
        );
        assert_eq!(
            state.prompt_answers,
            vec!["first".to_owned(), "123456".to_owned()]
        );
        assert_eq!(
            prompt_edit_action(&state, PromptEdit::Answer(1)),
            host_call(
                "update_auth_prompt_keyboard_answer",
                vec![HostArg::Int(1), HostArg::Str("123456".to_owned())]
            )
        );

        // Out-of-range focus clamps to the last answer.
        assert_eq!(
            prompt_append_text(
                &mut state,
                Some(PromptMethod::KeyboardInteractive),
                99,
                false,
                "!"
            ),
            Some(PromptEdit::Answer(1))
        );
        assert_eq!(state.prompt_answers[1], "123456!");
        assert_eq!(
            prompt_backspace_text(
                &mut state,
                Some(PromptMethod::KeyboardInteractive),
                99,
                false
            ),
            Some(PromptEdit::Answer(1))
        );
        assert_eq!(
            prompt_edit_action(&state, PromptEdit::Answer(1)),
            host_call(
                "update_auth_prompt_keyboard_answer",
                vec![HostArg::Int(1), HostArg::Str("123456".to_owned())]
            )
        );

        // Control-only text changes nothing.
        assert_eq!(
            prompt_append_text(
                &mut state,
                Some(PromptMethod::KeyboardInteractive),
                0,
                false,
                "\r\n"
            ),
            None
        );
        // The public-key ssh-agent flag is irrelevant to keyboard editing.
        assert_eq!(
            prompt_append_text(
                &mut state,
                Some(PromptMethod::KeyboardInteractive),
                0,
                true,
                "a"
            ),
            Some(PromptEdit::Answer(0))
        );
        assert_eq!(state.prompt_answers[0], "firsta");
    }

    #[test]
    fn keyboard_question_display_masks_non_echo_and_shows_echo_plaintext() {
        let secret = AuthPromptQuestion {
            text: "Password:".to_owned(),
            echo: false,
            answer: String::new(),
        };
        let (display, masked) = prompt_question_display(&secret, "hunter2");
        assert_eq!(display, "•••••••");
        assert!(masked);
        assert!(!display.contains("hunter2"));

        let echoed = AuthPromptQuestion {
            text: "OTP:".to_owned(),
            echo: true,
            answer: String::new(),
        };
        let (display, masked) = prompt_question_display(&echoed, "123456");
        assert_eq!(display, "123456");
        assert!(!masked);

        // Unicode: one bullet per char, never per byte.
        let (display, _) = prompt_question_display(&secret, "密码ok");
        assert_eq!(display, "••••");
        let (display, _) = prompt_question_display(&secret, "");
        assert_eq!(display, "");
    }

    #[test]
    fn round_label_appears_only_for_multi_round_challenges_and_marks_the_final_round() {
        let mut view = prompt_view(2);
        view.auth_prompt_challenge_round = 1;
        view.auth_prompt_challenge_round_total = 1;
        view.auth_prompt_keyboard_final_round = true;
        assert_eq!(prompt_round_label(&view), None);

        view.auth_prompt_challenge_round_total = 0;
        view.auth_prompt_challenge_round = 0;
        view.auth_prompt_keyboard_final_round = false;
        assert_eq!(prompt_round_label(&view), None);

        view.auth_prompt_challenge_round = 2;
        view.auth_prompt_challenge_round_total = 3;
        view.auth_prompt_keyboard_final_round = false;
        assert_eq!(prompt_round_label(&view), Some("Round 2 of 3".to_owned()));

        view.auth_prompt_challenge_round = 3;
        view.auth_prompt_keyboard_final_round = true;
        assert_eq!(
            prompt_round_label(&view),
            Some("Round 3 of 3 · Final round".to_owned())
        );
    }

    #[test]
    fn prompt_focus_moves_with_wrap_around_and_clamps() {
        assert_eq!(move_prompt_focus(0, 0, 1), 0);
        assert_eq!(move_prompt_focus(5, 0, -1), 0);
        assert_eq!(move_prompt_focus(0, 3, 1), 1);
        assert_eq!(move_prompt_focus(1, 3, 1), 2);
        assert_eq!(move_prompt_focus(2, 3, 1), 0);
        assert_eq!(move_prompt_focus(0, 3, -1), 2);
        assert_eq!(move_prompt_focus(9, 3, 1), 0);
        assert_eq!(move_prompt_focus(9, 3, -1), 1);
        assert_eq!(move_prompt_focus(1, 1, 1), 0);
        assert_eq!(focused_prompt_answer(0, 0), None);
        assert_eq!(focused_prompt_answer(7, 2), Some(1));
    }

    #[test]
    fn prompt_host_actions_use_the_real_method_names_and_argument_types() {
        assert_eq!(
            select_auth_prompt_method_action(2),
            host_call("select_auth_prompt_method", vec![HostArg::Int(2)])
        );
        assert_eq!(
            select_auth_prompt_key_action(1),
            host_call("select_auth_prompt_key", vec![HostArg::Int(1)])
        );
        assert_eq!(
            update_auth_prompt_password_action("pw"),
            host_call(
                "update_auth_prompt_password",
                vec![HostArg::Str("pw".to_owned())]
            )
        );
        assert_eq!(
            update_auth_prompt_passphrase_action("kp"),
            host_call(
                "update_auth_prompt_passphrase",
                vec![HostArg::Str("kp".to_owned())]
            )
        );
        assert_eq!(
            toggle_auth_prompt_use_agent_action(true),
            host_call("toggle_auth_prompt_use_agent", vec![HostArg::Bool(true)])
        );
        assert_eq!(
            toggle_auth_prompt_use_agent_action(false),
            host_call("toggle_auth_prompt_use_agent", vec![HostArg::Bool(false)])
        );
        assert_eq!(
            update_auth_prompt_keyboard_answer_action(3, "otp"),
            host_call(
                "update_auth_prompt_keyboard_answer",
                vec![HostArg::Int(3), HostArg::Str("otp".to_owned())]
            )
        );
        assert_eq!(
            submit_auth_prompt_action(),
            host_call("submit_auth_prompt", vec![])
        );
        assert_eq!(
            submit_auth_prompt_keyboard_round_action(),
            host_call("submit_auth_prompt_keyboard_round", vec![])
        );
    }

    #[test]
    fn sync_seeds_prompt_buffers_from_host_drafts_and_keeps_local_values_while_visible() {
        let mut view = prompt_view(2);
        view.auth_prompt_password_text = "host-password".to_owned();
        view.auth_prompt_passphrase_text = "host-passphrase".to_owned();
        view.auth_prompt_challenge_prompts = vec![
            AuthPromptQuestion {
                text: "Password:".to_owned(),
                echo: false,
                answer: "host-answer".to_owned(),
            },
            AuthPromptQuestion {
                text: "OTP:".to_owned(),
                echo: true,
                answer: String::new(),
            },
        ];
        view.auth_prompt_challenge_round = 1;
        view.auth_prompt_challenge_round_total = 2;

        let mut state = AuthDialogsState::default();
        state.sync(&view);
        assert_eq!(state.prompt_password, "host-password");
        assert_eq!(state.prompt_passphrase, "host-passphrase");
        assert_eq!(
            state.prompt_answers,
            vec!["host-answer".to_owned(), String::new()]
        );
        assert_eq!(state.prompt_focus, 0);

        // Local edits survive later projections; a changed Host draft does not
        // overwrite non-empty local buffers.
        state.prompt_password = "local-password".to_owned();
        state.prompt_passphrase = "local-passphrase".to_owned();
        state.prompt_answers[0] = "local-answer".to_owned();
        state.prompt_focus = 1;
        view.auth_prompt_password_text = "stale-host-password".to_owned();
        view.auth_prompt_passphrase_text = "stale-host-passphrase".to_owned();
        view.auth_prompt_challenge_prompts[0].answer = "stale-host-answer".to_owned();
        state.sync(&view);
        assert_eq!(state.prompt_password, "local-password");
        assert_eq!(state.prompt_passphrase, "local-passphrase");
        assert_eq!(
            state.prompt_answers,
            vec!["local-answer".to_owned(), String::new()]
        );
        assert_eq!(state.prompt_focus, 1);
    }

    #[test]
    fn sync_keeps_newer_local_answers_on_a_stale_echo_and_resets_them_for_a_new_round() {
        let mut view = prompt_view(2);
        view.auth_prompt_challenge_prompts = vec![AuthPromptQuestion {
            text: "OTP:".to_owned(),
            echo: true,
            answer: String::new(),
        }];
        view.auth_prompt_challenge_round = 1;
        view.auth_prompt_challenge_round_total = 2;
        let mut state = AuthDialogsState::default();
        state.sync(&view);
        assert_eq!(state.prompt_answers, vec![String::new()]);
        assert_eq!(state.prompt_focus, 0);

        // User types fast: the local buffer moves ahead of the Host echo.
        assert_eq!(
            prompt_append_text(
                &mut state,
                Some(PromptMethod::KeyboardInteractive),
                0,
                false,
                "123456"
            ),
            Some(PromptEdit::Answer(0))
        );
        // A stale projection still carries the empty answer for the same round.
        state.sync(&view);
        assert_eq!(state.prompt_answers, vec!["123456".to_owned()]);
        // A projection with a partial older echo also must not roll back.
        view.auth_prompt_challenge_prompts[0].answer = "12".to_owned();
        state.sync(&view);
        assert_eq!(state.prompt_answers, vec!["123456".to_owned()]);

        // New round: round index + prompts change -> answers re-init from Host,
        // focus resets.
        state.prompt_focus = 2;
        view.auth_prompt_challenge_round = 2;
        view.auth_prompt_challenge_round_total = 2;
        view.auth_prompt_keyboard_final_round = true;
        view.auth_prompt_challenge_prompts = vec![
            AuthPromptQuestion {
                text: "Password:".to_owned(),
                echo: false,
                answer: String::new(),
            },
            AuthPromptQuestion {
                text: "Token:".to_owned(),
                echo: true,
                answer: "host-token".to_owned(),
            },
        ];
        state.sync(&view);
        assert_eq!(
            state.prompt_answers,
            vec![String::new(), "host-token".to_owned()]
        );
        assert_eq!(state.prompt_focus, 0);

        // No active round (prompts empty): answers cleared, focus reset.
        state.prompt_answers[0] = "typed".to_owned();
        state.prompt_focus = 1;
        view.auth_prompt_challenge_prompts.clear();
        state.sync(&view);
        assert!(state.prompt_answers.is_empty());
        assert_eq!(state.prompt_focus, 0);
    }

    #[test]
    fn sync_resets_secret_buffers_when_a_different_prompt_replaces_the_visible_one() {
        let mut view = prompt_view(0);
        view.auth_prompt_host_text = "alice@example.com:22".to_owned();
        let mut state = AuthDialogsState::default();
        state.sync(&view);
        state.prompt_password = "alice-password".to_owned();
        state.prompt_passphrase = "alice-passphrase".to_owned();
        state.prompt_answers = vec!["alice-answer".to_owned()];
        state.prompt_focus = 3;

        // Same identity: buffers survive.
        state.sync(&view);
        assert_eq!(state.prompt_password, "alice-password");
        assert_eq!(state.prompt_passphrase, "alice-passphrase");

        // Different target without an intervening hidden projection.
        view.auth_prompt_host_text = "bob@example.com:22".to_owned();
        state.sync(&view);
        assert_eq!(state.prompt_password, "");
        assert_eq!(state.prompt_passphrase, "");
        assert!(state.prompt_answers.is_empty());
        assert_eq!(state.prompt_focus, 0);
        assert_eq!(state.prompt_identity.as_deref(), Some("bob@example.com:22"));

        // A later hidden projection clears the identity as well.
        view.auth_prompt_visible = false;
        state.sync(&view);
        assert_eq!(state.prompt_identity, None);
        assert_eq!(state.prompt_round, None);
    }

    #[test]
    fn four_auth_prompt_scenarios_render_the_right_method_and_submit_mapping() {
        // 1) password-only: no chooser, password body, sync + submit_auth_prompt.
        let password_only = AuthView {
            auth_prompt_visible: true,
            auth_prompt_host_text: "alice@example.com:22".to_owned(),
            auth_prompt_has_usable_method: true,
            auth_prompt_selected_method: 0,
            auth_prompt_password_visible: true,
            ..AuthView::default()
        };
        assert_eq!(
            visible_prompt_methods(&password_only),
            vec![PromptMethod::Password]
        );
        assert!(!prompt_method_chooser_visible(&password_only));
        assert_eq!(
            selected_prompt_method(&password_only),
            Some(PromptMethod::Password)
        );
        let state = AuthDialogsState {
            prompt_password: "pw".to_owned(),
            ..AuthDialogsState::default()
        };
        assert_eq!(
            prompt_submit_actions(&password_only, &state).last(),
            Some(&host_call("submit_auth_prompt", vec![]))
        );

        // 2) multi-method: chooser visible, switching maps to Host method index.
        let multi = prompt_view(0);
        assert_eq!(
            visible_prompt_methods(&multi),
            vec![
                PromptMethod::Password,
                PromptMethod::PublicKey,
                PromptMethod::KeyboardInteractive
            ]
        );
        assert!(prompt_method_chooser_visible(&multi));
        assert_eq!(
            select_auth_prompt_method_action(1),
            host_call("select_auth_prompt_method", vec![HostArg::Int(1)])
        );

        // 3) key-only: no chooser, publickey selected, agent toggle + passphrase sync.
        let key_only = AuthView {
            auth_prompt_visible: true,
            auth_prompt_host_text: "alice@example.com:22".to_owned(),
            auth_prompt_has_usable_method: true,
            auth_prompt_selected_method: 1,
            auth_prompt_publickey_visible: true,
            auth_prompt_key_options: vec![AuthKeyOption {
                id: "key-1".to_owned(),
                label: "Work key".to_owned(),
                detail: "ssh-ed25519 SHA256:abc".to_owned(),
            }],
            auth_prompt_selected_key_index: 0,
            auth_prompt_selected_key_label: "Work key ssh-ed25519".to_owned(),
            auth_prompt_publickey_submit_enabled: true,
            ..AuthView::default()
        };
        assert_eq!(
            visible_prompt_methods(&key_only),
            vec![PromptMethod::PublicKey]
        );
        assert!(!prompt_method_chooser_visible(&key_only));
        assert_eq!(
            selected_prompt_method(&key_only),
            Some(PromptMethod::PublicKey)
        );
        let key_state = AuthDialogsState {
            prompt_passphrase: "kp".to_owned(),
            ..AuthDialogsState::default()
        };
        assert_eq!(
            prompt_submit_actions(&key_only, &key_state),
            vec![
                host_call(
                    "update_auth_prompt_passphrase",
                    vec![HostArg::Str("kp".to_owned())]
                ),
                host_call("submit_auth_prompt", vec![]),
            ]
        );
        assert_eq!(
            toggle_auth_prompt_use_agent_action(true),
            host_call("toggle_auth_prompt_use_agent", vec![HostArg::Bool(true)])
        );
        assert_eq!(
            select_auth_prompt_key_action(0),
            host_call("select_auth_prompt_key", vec![HostArg::Int(0)])
        );

        // 4) challenge-only: keyboard selected, round submit with all answers.
        let challenge_only = AuthView {
            auth_prompt_visible: true,
            auth_prompt_host_text: "alice@example.com:22".to_owned(),
            auth_prompt_has_usable_method: true,
            auth_prompt_selected_method: 2,
            auth_prompt_keyboard_visible: true,
            auth_prompt_challenge_name: "One-time code".to_owned(),
            auth_prompt_challenge_instruction: "Enter the code.".to_owned(),
            auth_prompt_challenge_prompts: vec![
                AuthPromptQuestion {
                    text: "Password:".to_owned(),
                    echo: false,
                    answer: String::new(),
                },
                AuthPromptQuestion {
                    text: "Code:".to_owned(),
                    echo: true,
                    answer: String::new(),
                },
            ],
            auth_prompt_challenge_round: 1,
            auth_prompt_challenge_round_total: 1,
            auth_prompt_keyboard_final_round: true,
            auth_prompt_keyboard_submit_enabled: true,
            ..AuthView::default()
        };
        assert_eq!(
            visible_prompt_methods(&challenge_only),
            vec![PromptMethod::KeyboardInteractive]
        );
        assert!(!prompt_method_chooser_visible(&challenge_only));
        assert_eq!(
            selected_prompt_method(&challenge_only),
            Some(PromptMethod::KeyboardInteractive)
        );
        let challenge_state = AuthDialogsState {
            prompt_answers: vec!["pw".to_owned(), "123456".to_owned()],
            ..AuthDialogsState::default()
        };
        let actions = prompt_submit_actions(&challenge_only, &challenge_state);
        assert_eq!(actions.len(), 3);
        assert_eq!(
            actions.last(),
            Some(&host_call("submit_auth_prompt_keyboard_round", vec![]))
        );
        assert_eq!(
            prompt_primary(&challenge_only, &challenge_state).label,
            "Connect"
        );
    }

    #[test]
    fn no_usable_method_disables_every_submit_path() {
        let mut view = prompt_view(0);
        view.auth_prompt_has_usable_method = false;
        view.auth_prompt_submit_enabled = true;
        view.auth_prompt_publickey_submit_enabled = true;
        view.auth_prompt_keyboard_submit_enabled = true;
        view.auth_prompt_challenge_prompts = vec![AuthPromptQuestion {
            text: "OTP".to_owned(),
            echo: true,
            answer: String::new(),
        }];
        let state = AuthDialogsState {
            prompt_password: "pw".to_owned(),
            prompt_passphrase: "kp".to_owned(),
            prompt_answers: vec!["a".to_owned()],
            ..AuthDialogsState::default()
        };
        assert!(!prompt_method_chooser_visible(&view));
        for selected in [0, 1, 2] {
            view.auth_prompt_selected_method = selected;
            assert_eq!(selected_prompt_method(&view), None);
            let primary = prompt_primary(&view, &state);
            assert!(!primary.enabled);
            assert_eq!(primary.label, "Connect");
            assert!(prompt_submit_actions(&view, &state).is_empty());
        }
    }

    #[test]
    fn remember_password_toggle_is_a_real_host_call_and_never_part_of_submit() {
        // `runtime_dispatch` exposes `toggle_auth_prompt_remember_password`;
        // the interactive Remember row sends the exact new boolean on its own
        // dedicated call. Submitting never emits a remember call: it only
        // re-syncs the password and asks the Host to authenticate with the
        // flag the Host already holds.
        let mut view = prompt_view(0);
        view.auth_prompt_password_visible = true;
        view.auth_prompt_publickey_visible = false;
        view.auth_prompt_keyboard_visible = false;
        let state = AuthDialogsState {
            prompt_password: "pw".to_owned(),
            ..AuthDialogsState::default()
        };
        for action in prompt_submit_actions(&view, &state) {
            if let ShellAction::HostUiCall { method, .. } = action {
                assert!(!method.contains("remember"));
            }
        }
        assert_eq!(
            toggle_auth_prompt_remember_password_action(true),
            host_call(
                "toggle_auth_prompt_remember_password",
                vec![HostArg::Bool(true)]
            )
        );
        assert_eq!(
            toggle_auth_prompt_remember_password_action(false),
            host_call(
                "toggle_auth_prompt_remember_password",
                vec![HostArg::Bool(false)]
            )
        );
        // The checkbox visual is exactly the Host-projected flag.
        assert!(!view.auth_prompt_remember_password);
        view.auth_prompt_remember_password = true;
        assert!(view.auth_prompt_remember_password);
        view.auth_prompt_remember_password = false;
        assert!(!view.auth_prompt_remember_password);
    }

    #[test]
    fn remember_focus_defaults_off_and_is_dropped_when_password_is_not_selected() {
        let mut state = AuthDialogsState::default();
        assert!(!state.prompt_remember_focus);
        let mut view = prompt_view(0);
        // First sync establishes the prompt identity, which clears stale
        // buffers/focus from any previous prompt. Focus is set after that.
        state.sync(&view);
        state.prompt_remember_focus = true;
        state.sync(&view);
        assert!(
            state.prompt_remember_focus,
            "Password keeps the local focus flag"
        );
        view.auth_prompt_selected_method = 1;
        state.sync(&view);
        assert!(
            !state.prompt_remember_focus,
            "switching to public key drops the Remember focus"
        );
        state.prompt_remember_focus = true;
        view.auth_prompt_selected_method = 2;
        state.sync(&view);
        assert!(
            !state.prompt_remember_focus,
            "switching to keyboard-interactive drops the Remember focus"
        );
        state.prompt_remember_focus = true;
        view.auth_prompt_selected_method = 0;
        view.auth_prompt_visible = false;
        state.sync(&view);
        assert!(
            !state.prompt_remember_focus,
            "hiding the prompt drops the Remember focus"
        );
    }

    // -----------------------------------------------------------------------
    // Phase 12: Forgot master password -> destructive Reset confirmation
    // -----------------------------------------------------------------------

    /// A Host projection of the reset confirmation: unlock still visible
    /// underneath, reset sub-dialog open with kind `reset`, no fields, no error.
    fn reset_view() -> AuthView {
        AuthView {
            master_unlock_visible: true,
            master_dialog_visible: true,
            master_dialog_kind_text: "reset".to_owned(),
            master_dialog_error_text: String::new(),
            master_dialog_current_visible: false,
            master_dialog_new_visible: false,
            ..AuthView::default()
        }
    }

    /// A Host projection of one master-password sub-dialog kind (only the
    /// sub-dialog itself is visible; Settings / unlock underneath are omitted
    /// unless a test adds them). Field flags mirror the Host's `needs_current`
    /// / `needs_new`.
    fn master_view(kind: &str) -> AuthView {
        let (current_visible, new_visible) = match kind {
            "change" => (true, true),
            "remove" => (true, false),
            "set" => (false, true),
            _ => (false, false),
        };
        AuthView {
            master_dialog_visible: true,
            master_dialog_kind_text: kind.to_owned(),
            master_dialog_current_visible: current_visible,
            master_dialog_new_visible: new_visible,
            ..AuthView::default()
        }
    }

    #[test]
    fn from_projection_maps_master_password_dialog_fields() {
        let mut projection = ShellProjection::default();
        let view = AuthView::from_projection(&projection);
        assert!(!view.master_dialog_visible);
        assert_eq!(view.master_dialog_kind_text, "");
        assert_eq!(view.master_dialog_error_text, "");
        assert!(!view.master_dialog_current_visible);
        assert!(!view.master_dialog_new_visible);
        assert!(!view.any_visible());

        projection.settings_master_password_dialog_visible = true;
        projection.settings_master_password_dialog_kind_text = "reset".to_owned();
        projection.settings_master_password_dialog_error_text = "not-set".to_owned();
        projection.settings_master_password_dialog_current_visible = true;
        projection.settings_master_password_dialog_new_visible = true;
        let view = AuthView::from_projection(&projection);
        assert_eq!(
            view,
            AuthView {
                master_dialog_visible: true,
                master_dialog_kind_text: "reset".to_owned(),
                master_dialog_error_text: "not-set".to_owned(),
                master_dialog_current_visible: true,
                master_dialog_new_visible: true,
                ..AuthView::default()
            }
        );
        // The reset confirmation is active from its own fields, even before /
        // without `master_unlock_visible`, and it outranks unlock underneath.
        assert!(view.any_visible());
        assert!(reset_dialog_visible(&view));
        assert_eq!(active_auth_modal(&view), Some(AuthModal::MasterDialog));
    }

    #[test]
    fn master_dialog_is_gated_on_visible_and_recognized_kinds() {
        let mut view = reset_view();
        assert!(reset_dialog_visible(&view));
        // Tolerant of surrounding whitespace and ASCII case; Host emits `reset`.
        for kind in ["reset", " reset ", "RESET", "Reset"] {
            view.master_dialog_kind_text = kind.to_owned();
            assert!(reset_dialog_visible(&view), "kind {kind:?}");
            assert_eq!(active_auth_modal(&view), Some(AuthModal::MasterDialog));
        }

        // Phase 13: the non-destructive and destructive Settings kinds are all
        // consumed here. They are active from their own projection, outrank
        // unlock underneath, and are never treated as reset-only.
        for (kind, expected) in [
            ("set", MasterDialogKind::Set),
            (" change ", MasterDialogKind::Change),
            ("REMOVE", MasterDialogKind::Remove),
        ] {
            view.master_dialog_kind_text = kind.to_owned();
            view.master_dialog_current_visible = true;
            view.master_dialog_new_visible = true;
            assert!(!reset_dialog_visible(&view), "kind {kind:?}");
            assert_eq!(master_dialog_kind(&view), Some(expected), "kind {kind:?}");
            assert_eq!(active_auth_modal(&view), Some(AuthModal::MasterDialog));
            let mut state = AuthDialogsState::default();
            assert!(
                reset_confirm_actions(&view, &mut state, Instant::now(), "").is_empty(),
                "the reset-only helper must never emit for kind {kind:?}"
            );
            assert!(!state.reset_pending);
            assert!(reset_key_actions(&view, &state, "escape").is_empty());
            assert_eq!(
                cancel_auth_modal_action(&view, &state, AuthModal::MasterDialog),
                Some(host_call("close_master_password_dialog", vec![])),
                "kind {kind:?} must be cancelable"
            );
        }

        // Unknown / empty / malformed kinds are ignored: never active, never
        // renderable through the generic helpers, never submit/cancel.
        for kind in ["", "rotate", "reset2", "re-set", "current", "setter"] {
            view.master_dialog_kind_text = kind.to_owned();
            view.master_dialog_current_visible = true;
            view.master_dialog_new_visible = true;
            assert!(!reset_dialog_visible(&view), "kind {kind:?}");
            assert_eq!(master_dialog_kind(&view), None, "kind {kind:?}");
            // Unlock is visible underneath in `reset_view`, so it wins.
            assert_eq!(active_auth_modal(&view), Some(AuthModal::MasterUnlock));
            let mut state = AuthDialogsState::default();
            assert!(
                reset_confirm_actions(&view, &mut state, Instant::now(), "").is_empty(),
                "kind {kind:?} must never emit submit_master_password_dialog"
            );
            assert!(master_dialog_submit_actions(
                MasterDialogKind::Change,
                &view,
                &mut state,
                Instant::now(),
                ""
            )
            .is_empty());
            assert!(!state.reset_pending);
            assert!(reset_key_actions(&view, &state, "escape").is_empty());
            assert!(cancel_auth_modal_action(&view, &state, AuthModal::MasterDialog).is_none());
        }

        // Hidden dialog: even kind `reset` + fields flags is ignored.
        let mut hidden = AuthView {
            master_unlock_visible: false,
            master_dialog_visible: false,
            master_dialog_kind_text: "reset".to_owned(),
            master_dialog_current_visible: true,
            master_dialog_new_visible: true,
            ..AuthView::default()
        };
        assert!(!reset_dialog_visible(&hidden));
        assert!(!hidden.any_visible());
        assert_eq!(active_auth_modal(&hidden), None);
        let mut state = AuthDialogsState::default();
        assert!(reset_confirm_actions(&hidden, &mut state, Instant::now(), "").is_empty());
        assert!(!state.reset_pending);

        // Visible reset kind with no unlock flag still renders and confirms;
        // current/new flags are ignored — Reset needs and renders no fields.
        hidden.master_dialog_visible = true;
        assert!(reset_dialog_visible(&hidden));
        assert!(hidden.any_visible());
        assert_eq!(active_auth_modal(&hidden), Some(AuthModal::MasterDialog));
        assert_eq!(
            reset_confirm_actions(&hidden, &mut state, Instant::now(), ""),
            vec![host_call("submit_master_password_dialog", vec![])]
        );
    }

    #[test]
    fn master_dialog_outranks_every_other_auth_modal_for_every_kind() {
        let mut view = AuthView {
            password_prompt_visible: true,
            host_key_prompt_visible: true,
            master_unlock_visible: true,
            auth_prompt_visible: true,
            master_dialog_visible: true,
            master_dialog_kind_text: "reset".to_owned(),
            ..AuthView::default()
        };
        assert_eq!(active_auth_modal(&view), Some(AuthModal::MasterDialog));
        view.master_dialog_visible = false;
        assert_eq!(active_auth_modal(&view), Some(AuthModal::MasterUnlock));
        view.master_unlock_visible = false;
        assert_eq!(active_auth_modal(&view), Some(AuthModal::HostKey));
        view.host_key_prompt_visible = false;
        assert_eq!(active_auth_modal(&view), Some(AuthModal::Password));
        view.password_prompt_visible = false;
        assert_eq!(active_auth_modal(&view), Some(AuthModal::AuthPrompt));
        view.auth_prompt_visible = false;
        assert_eq!(active_auth_modal(&view), None);

        // Every recognized kind (set / change / remove / reset) is the
        // highest-priority auth modal on its own and above unlock / host key /
        // password / multi-method prompts projected underneath.
        for kind in ["set", "change", "remove", "reset"] {
            let mut underlying = AuthView {
                password_prompt_visible: true,
                host_key_prompt_visible: true,
                master_unlock_visible: true,
                auth_prompt_visible: true,
                ..master_view(kind)
            };
            assert!(underlying.any_visible(), "kind {kind:?}");
            assert_eq!(
                active_auth_modal(&underlying),
                Some(AuthModal::MasterDialog),
                "kind {kind:?} must outrank every other auth modal"
            );
            underlying.master_dialog_visible = false;
            assert_eq!(
                active_auth_modal(&underlying),
                Some(AuthModal::MasterUnlock)
            );

            // Alone (no unlock / Settings flags), the sub-dialog is still a
            // visible auth modal and therefore owns the keyboard.
            let alone = master_view(kind);
            assert!(alone.any_visible(), "kind {kind:?}");
            assert_eq!(
                active_auth_modal(&alone),
                Some(AuthModal::MasterDialog),
                "kind {kind:?}"
            );
        }

        // An unknown kind alone never becomes an auth modal or gating flag.
        let unknown = master_view("rotate");
        assert!(!unknown.any_visible());
        assert_eq!(active_auth_modal(&unknown), None);
        let with_unlock = AuthView {
            master_unlock_visible: true,
            ..unknown
        };
        assert_eq!(
            active_auth_modal(&with_unlock),
            Some(AuthModal::MasterUnlock)
        );
    }

    #[test]
    fn forgot_password_action_uses_the_real_host_call_and_waits_for_projection() {
        assert_eq!(
            forgot_master_password_action(),
            host_call("forgot_master_password", vec![])
        );
        // Before the Host projects the reset dialog, only the unlock modal is
        // active: no optimistic reset card and no submit call can exist.
        let view = AuthView {
            master_unlock_visible: true,
            ..AuthView::default()
        };
        assert!(!reset_dialog_visible(&view));
        assert_eq!(active_auth_modal(&view), Some(AuthModal::MasterUnlock));
        let mut state = AuthDialogsState::default();
        assert!(reset_confirm_actions(&view, &mut state, Instant::now(), "").is_empty());
        assert!(!state.reset_pending);
        // Forgot is distinct from every destructive / unlock / cancel call.
        assert_ne!(
            forgot_master_password_action(),
            submit_master_reset_action()
        );
        assert_ne!(forgot_master_password_action(), close_master_reset_action());
        assert_ne!(
            forgot_master_password_action(),
            submit_master_reset_action()
        );
    }

    #[test]
    fn reset_confirmation_submits_once_and_pending_blocks_double_submit() {
        let view = reset_view();
        let now = Instant::now();
        let mut state = AuthDialogsState::default();
        let actions = reset_confirm_actions(&view, &mut state, now, "Ready");
        assert_eq!(
            actions,
            vec![host_call("submit_master_password_dialog", vec![])]
        );
        assert!(state.reset_pending);
        assert_eq!(state.reset_started, Some(now));
        assert_eq!(state.reset_inline_error, None);

        // Second click / repeated dispatch while pending: nothing is emitted
        // and the original timeout anchor is kept.
        let again =
            reset_confirm_actions(&view, &mut state, now + Duration::from_millis(50), "Ready");
        assert!(again.is_empty());
        assert_eq!(state.reset_started, Some(now));

        // Only the reset kind can emit this call; fields flags never matter.
        for kind in ["set", "change", "remove"] {
            let mut other = reset_view();
            other.master_dialog_kind_text = kind.to_owned();
            other.master_dialog_current_visible = true;
            other.master_dialog_new_visible = true;
            let mut fresh = AuthDialogsState::default();
            assert!(reset_confirm_actions(&other, &mut fresh, now, "").is_empty());
            assert!(!fresh.reset_pending);
        }
        let mut hidden = reset_view();
        hidden.master_dialog_visible = false;
        let mut fresh = AuthDialogsState::default();
        assert!(reset_confirm_actions(&hidden, &mut fresh, now, "").is_empty());
        assert!(!fresh.reset_pending);

        // Confirm emits exactly the one destructive call: no unlock sync,
        // unlock submit, close or set/change/remove call rides along.
        assert_eq!(actions.len(), 1);
        assert!(actions.iter().all(|action| matches!(
            action,
            ShellAction::HostUiCall { method, args }
                if *method == "submit_master_password_dialog" && args.is_empty()
        )));
    }

    #[test]
    fn reset_confirmation_has_no_fields_and_never_touches_the_unlock_buffer_or_leaks_it() {
        let mut view = reset_view();
        view.master_dialog_current_visible = true;
        view.master_dialog_new_visible = true;
        let mut state = AuthDialogsState {
            master_input: "typed-master".to_owned(),
            ..AuthDialogsState::default()
        };
        // The unlock buffer survives behind the reset confirmation...
        state.sync(&view);
        assert_eq!(state.master_input, "typed-master");
        let actions = reset_confirm_actions(&view, &mut state, Instant::now(), "");
        // ...but Reset needs no field: only the single submit call, no
        // update_master_password_unlock_password / submit_master_password_unlock,
        // and the local buffer is neither sent nor cleared by confirming.
        assert_eq!(
            actions,
            vec![host_call("submit_master_password_dialog", vec![])]
        );
        assert_eq!(state.master_input, "typed-master");
        assert!(!actions.iter().any(|action| matches!(
            action,
            ShellAction::HostUiCall { method, .. }
                if *method == "update_master_password_unlock_password"
                    || *method == "submit_master_password_unlock"
                    || *method == "close_master_password_dialog"
        )));
        // Debug output stays redacted even with reset state present.
        let debug = format!("{state:?}");
        assert!(!debug.contains("typed-master"));
        assert!(debug.contains("redacted"));
        assert!(debug.contains("reset_pending"));
    }

    #[test]
    fn enter_never_confirms_the_destructive_reset() {
        // The shared Enter mapping returns nothing for the reset modal, even
        // when every local buffer is full.
        assert!(enter_actions(AuthModal::MasterDialog, "pw", "typed-master").is_empty());

        let mut view = reset_view();
        view.master_dialog_current_visible = true;
        view.master_dialog_new_visible = true;
        view.password_prompt_visible = true;
        view.auth_prompt_visible = true;
        view.auth_prompt_password_visible = true;
        let state = AuthDialogsState {
            password_input: "pw".to_owned(),
            master_input: "typed-master".to_owned(),
            prompt_password: "prompt-secret".to_owned(),
            ..AuthDialogsState::default()
        };
        for key in [
            "enter",
            "return",
            "numpad_enter",
            "space",
            "tab",
            "backspace",
            "a",
            "v",
            "down",
            "f1",
        ] {
            assert!(
                reset_key_actions(&view, &state, key).is_empty(),
                "key {key:?} must have no action on the reset confirmation"
            );
        }
        // None of those keys may ever be the destructive submit call.
        for key in ["enter", "return", "space", "a", "v"] {
            assert!(!reset_key_actions(&view, &state, key)
                .iter()
                .any(|action| matches!(
                    action,
                    ShellAction::HostUiCall { method, .. }
                        if *method == "submit_master_password_dialog"
                )));
        }
    }

    #[test]
    fn escape_cancels_only_the_reset_confirmation_and_backdrop_uses_the_same_guarded_path() {
        let view = reset_view();
        let state = AuthDialogsState::default();
        for key in ["escape", "esc"] {
            assert_eq!(
                reset_key_actions(&view, &state, key),
                vec![host_call("close_master_password_dialog", vec![])]
            );
        }
        assert_eq!(
            cancel_auth_action(AuthModal::MasterDialog),
            host_call("close_master_password_dialog", vec![])
        );
        // `×` / Cancel / scrim click all route through this guarded helper.
        assert_eq!(
            cancel_auth_modal_action(&view, &state, AuthModal::MasterDialog),
            Some(host_call("close_master_password_dialog", vec![]))
        );
        // Esc / backdrop never send any other modal's cancel (in particular it
        // never dismisses the unlock gate underneath) and never submit.
        let cancel = cancel_auth_action(AuthModal::MasterDialog);
        assert_ne!(cancel, cancel_auth_action(AuthModal::MasterUnlock));
        assert_ne!(cancel, cancel_auth_action(AuthModal::Password));
        assert_ne!(cancel, submit_master_reset_action());
        assert_eq!(
            cancel_auth_modal_action(&view, &state, AuthModal::MasterUnlock),
            Some(host_call("dismiss_master_password_unlock", vec![]))
        );

        // A hidden dialog or an unknown kind cannot be cancelled through this
        // path (the reset-only key helper also stays empty for other kinds).
        let mut hidden = reset_view();
        hidden.master_dialog_visible = false;
        assert!(reset_key_actions(&hidden, &state, "escape").is_empty());
        assert_eq!(
            cancel_auth_modal_action(&hidden, &state, AuthModal::MasterDialog),
            None
        );
        let mut other = reset_view();
        other.master_dialog_kind_text = "change".to_owned();
        assert!(reset_key_actions(&other, &state, "escape").is_empty());
        assert_eq!(
            cancel_auth_modal_action(&other, &state, AuthModal::MasterDialog),
            Some(host_call("close_master_password_dialog", vec![])),
            "Phase 13: a recognized non-reset kind is cancelable"
        );
        other.master_dialog_kind_text = "rotate".to_owned();
        assert_eq!(
            cancel_auth_modal_action(&other, &state, AuthModal::MasterDialog),
            None
        );
    }

    #[test]
    fn pending_reset_blocks_cancel_keys_and_backdrop_until_timeout_or_error_resolves() {
        let view = reset_view();
        let now = Instant::now();
        let mut state = AuthDialogsState::default();
        assert_eq!(
            reset_confirm_actions(&view, &mut state, now, "Ready").len(),
            1
        );
        assert!(state.reset_pending);

        // While submit is in flight every key (Esc included) is inert, and
        // `×` / Cancel / backdrop refuse to close the dialog.
        for key in ["escape", "esc", "enter", "return", "a", "v", "space"] {
            assert!(
                reset_key_actions(&view, &state, key).is_empty(),
                "key {key:?} must be swallowed while pending"
            );
        }
        assert_eq!(
            cancel_auth_modal_action(&view, &state, AuthModal::MasterDialog),
            None
        );

        // The 6 s timeout drops pending and shows the inline failure; only then
        // does Esc / backdrop cancel again.
        state.observe_reset_timeout(now + RESET_SUBMIT_TIMEOUT);
        assert!(!state.reset_pending);
        assert_eq!(
            state.reset_inline_error.as_deref(),
            Some(RESET_TIMEOUT_MESSAGE)
        );
        assert_eq!(
            reset_key_actions(&view, &state, "escape"),
            vec![host_call("close_master_password_dialog", vec![])]
        );
        assert_eq!(
            cancel_auth_modal_action(&view, &state, AuthModal::MasterDialog),
            Some(host_call("close_master_password_dialog", vec![]))
        );
    }

    #[test]
    fn reset_labels_and_warning_are_chinese_and_spell_out_irreversible_data_loss() {
        assert_eq!(auth_tr("Forgot password?"), "忘记密码？");
        assert_eq!(auth_tr("Reset master password"), "重置主密码");
        assert_eq!(auth_tr("Reset master password?"), "重置主密码？");
        assert_eq!(auth_tr("Reset"), "重置");
        assert_eq!(auth_tr("Cancel"), "取消");
        assert_eq!(auth_tr("Resetting…"), "正在重置…");
        assert_eq!(
            auth_tr("Cancel reset and return to unlock"),
            "取消重置并返回解锁"
        );
        assert_eq!(
            auth_tr("Reset master password and clear all stored secrets"),
            "重置主密码并清除所有已保存的机密"
        );
        assert_eq!(
            MASTER_RESET_WARNING,
            "Resetting clears all stored secrets (such as passwords and passphrases) and removes the master password; session/key entries and settings remain. This cannot be undone."
        );
        let warning = auth_tr(MASTER_RESET_WARNING);
        assert!(warning.contains("机密"), "secrets: {warning}");
        assert!(warning.contains("主密码"), "master password: {warning}");
        assert!(warning.contains("会话"), "sessions: {warning}");
        assert!(warning.contains("密钥"), "keys: {warning}");
        assert!(warning.contains("设置"), "settings: {warning}");
        assert!(warning.contains("仍保留"), "retained: {warning}");
        assert!(warning.contains("无法撤销"), "cannot be undone: {warning}");
        assert_eq!(auth_tr(RESET_TIMEOUT_MESSAGE), "重置未完成，请重试。");
        assert_eq!(
            auth_fmt("Reset failed: {0}", &["denied"]),
            "重置失败：denied"
        );
        assert_eq!(auth_tr("Close dialog"), "关闭对话框");
    }

    #[test]
    fn reset_error_ids_map_like_slint_and_unknown_host_text_passes_through() {
        assert_eq!(master_dialog_error_text(""), None);
        assert_eq!(master_dialog_error_text("   "), None);
        assert_eq!(
            master_dialog_error_text("wrong-current"),
            Some("Incorrect password.")
        );
        assert_eq!(
            master_dialog_error_text("not-set"),
            Some("No master password is set.")
        );
        assert_eq!(
            master_dialog_error_text("too-short"),
            Some("Use at least 8 characters.")
        );
        assert_eq!(
            master_dialog_error_text("mismatch"),
            Some("The passwords do not match.")
        );
        assert_eq!(
            master_dialog_error_text("current-required"),
            Some("Enter the current master password.")
        );
        // Unknown non-empty text is never dropped.
        assert_eq!(
            master_dialog_error_text("future-host-error: detail"),
            Some("future-host-error: detail")
        );

        let state = AuthDialogsState::default();
        assert_eq!(reset_error_display(&reset_view(), &state), None);
        for (id, en) in [
            ("wrong-current", "Incorrect password."),
            ("not-set", "No master password is set."),
            ("too-short", "Use at least 8 characters."),
            ("mismatch", "The passwords do not match."),
            ("current-required", "Enter the current master password."),
        ] {
            let mut view = reset_view();
            view.master_dialog_error_text = id.to_owned();
            let display = reset_error_display(&view, &state).expect("known id displays");
            assert_eq!(display, auth_tr(en), "id {id}");
            assert!(!display.is_ascii(), "expected Chinese display for {id}");
        }
        let mut view = reset_view();
        view.master_dialog_error_text = "future-host-error: detail".to_owned();
        assert_eq!(
            reset_error_display(&view, &state).as_deref(),
            Some("future-host-error: detail")
        );

        // The Host error id wins over a stale local timeout / worker failure.
        let mut view = reset_view();
        view.master_dialog_error_text = "not-set".to_owned();
        let state = AuthDialogsState {
            reset_inline_error: Some(RESET_TIMEOUT_MESSAGE.to_owned()),
            ..AuthDialogsState::default()
        };
        assert_eq!(
            reset_error_display(&view, &state),
            Some(auth_tr("No master password is set.").to_owned())
        );

        // A non-reset / hidden dialog never shows the reset error.
        view.master_dialog_visible = false;
        assert_eq!(reset_error_display(&view, &state), None);
    }

    #[test]
    fn reset_pending_resolves_on_host_error_or_six_second_timeout_without_faking_success() {
        let now = Instant::now();
        let mut view = reset_view();
        let mut state = AuthDialogsState::default();
        state.sync_at(&view, now);
        assert_eq!(
            reset_confirm_actions(&view, &mut state, now, "Ready"),
            vec![host_call("submit_master_password_dialog", vec![])]
        );
        assert!(state.reset_pending);

        // A projection that still shows the clean reset dialog (e.g. a Host
        // tick before the submit is processed) keeps the pending marker.
        state.sync_at(&view, now + Duration::from_secs(2));
        assert!(state.reset_pending);
        assert_eq!(state.reset_inline_error, None);
        assert_eq!(reset_error_display(&view, &state), None);

        // A Host error projection answers the in-flight submit; the Host error
        // is shown (not the local failure), and a retry is allowed.
        view.master_dialog_error_text = "not-set".to_owned();
        state.sync_at(&view, now + Duration::from_millis(2500));
        assert!(!state.reset_pending);
        assert_eq!(state.reset_started, None);
        assert_eq!(state.reset_inline_error, None);
        assert_eq!(
            reset_error_display(&view, &state),
            Some(auth_tr("No master password is set.").to_owned())
        );

        view.master_dialog_error_text.clear();
        assert_eq!(
            reset_confirm_actions(&view, &mut state, now + Duration::from_secs(3), "Ready").len(),
            1
        );
        assert!(state.reset_pending);
        assert_eq!(state.reset_inline_error, None);

        // No Host error and no success projection: just before 6 s still
        // pending; at 6 s the pending marker drops and an inline failure is
        // shown. The dialog stays open — nothing is assumed reset.
        let retry_started = now + Duration::from_secs(3);
        state
            .observe_reset_timeout(retry_started + RESET_SUBMIT_TIMEOUT - Duration::from_millis(1));
        assert!(state.reset_pending);
        assert_eq!(state.reset_inline_error, None);
        state.sync_at(&view, retry_started + RESET_SUBMIT_TIMEOUT);
        assert!(!state.reset_pending);
        assert_eq!(state.reset_started, None);
        assert_eq!(
            state.reset_inline_error.as_deref(),
            Some(RESET_TIMEOUT_MESSAGE)
        );
        assert_eq!(
            reset_error_display(&view, &state),
            Some(auth_tr(RESET_TIMEOUT_MESSAGE).to_owned())
        );
        assert!(view.any_visible());
        assert_eq!(active_auth_modal(&view), Some(AuthModal::MasterDialog));
        // The failure is visible (not pending), so Esc can cancel again.
        assert_eq!(
            reset_key_actions(&view, &state, "escape"),
            vec![host_call("close_master_password_dialog", vec![])]
        );

        // Retry clears the inline failure and marks pending again.
        assert_eq!(
            reset_confirm_actions(
                &view,
                &mut state,
                retry_started + Duration::from_secs(7),
                "Ready"
            )
            .len(),
            1
        );
        assert!(state.reset_pending);
        assert_eq!(state.reset_inline_error, None);

        // With nothing pending the timeout is a no-op.
        let mut idle = AuthDialogsState::default();
        idle.observe_reset_timeout(now + RESET_SUBMIT_TIMEOUT * 2);
        assert!(!idle.reset_pending);
        assert_eq!(idle.reset_inline_error, None);
    }

    #[test]
    fn reset_worker_error_status_resolves_pending_and_stale_status_is_ignored() {
        let now = Instant::now();
        let view = reset_view();
        let mut state = AuthDialogsState::default();
        state.begin_reset_submit(now, "Saved the master password setting.");
        // Unrelated statuses, the bare method name and other methods are not
        // this submit's worker failure.
        state.observe_reset_status("Saved the master password setting.");
        assert!(state.reset_pending);
        state.observe_reset_status("submit_master_password_dialog");
        assert!(state.reset_pending);
        state.observe_reset_status("close_master_password_dialog: denied");
        assert!(state.reset_pending);

        // The worker failure `"submit_master_password_dialog: <detail>"` clears
        // pending and shows the localized inline failure with Host detail kept.
        let mut state = AuthDialogsState::default();
        state.begin_reset_submit(now, "Ready");
        state.observe_reset_status("submit_master_password_dialog: denied");
        assert!(!state.reset_pending);
        assert_eq!(state.reset_started, None);
        assert_eq!(
            state.reset_inline_error.as_deref(),
            Some("Reset failed: denied")
        );
        assert_eq!(
            reset_error_display(&view, &state),
            Some(auth_fmt("Reset failed: {0}", &["denied"]))
        );
        assert_eq!(
            reset_error_display(&view, &state).as_deref(),
            Some("重置失败：denied")
        );
        assert!(reset_key_actions(&view, &state, "escape").len() == 1);

        // Retry: the previous attempt's identical status string is stale (it
        // is the anchor captured at begin) and cannot resolve the new attempt;
        // a different worker failure can.
        state.begin_reset_submit(
            now + Duration::from_secs(1),
            "submit_master_password_dialog: denied",
        );
        assert!(state.reset_pending);
        assert_eq!(state.reset_inline_error, None);
        state.observe_reset_status("submit_master_password_dialog: denied");
        assert!(state.reset_pending);
        state.observe_reset_status("submit_master_password_dialog: disk full");
        assert!(!state.reset_pending);
        assert_eq!(
            state.reset_inline_error.as_deref(),
            Some("Reset failed: disk full")
        );

        // A worker failure with no detail falls back to the timeout sentence.
        state.begin_reset_submit(now + Duration::from_secs(2), "Ready");
        state.observe_reset_status("submit_master_password_dialog: ");
        assert!(!state.reset_pending);
        assert_eq!(
            state.reset_inline_error.as_deref(),
            Some(RESET_TIMEOUT_MESSAGE)
        );

        // Nothing pending: statuses never create an error.
        state.observe_reset_status("submit_master_password_dialog: late failure");
        assert!(!state.reset_pending);
        assert_eq!(
            state.reset_inline_error.as_deref(),
            Some(RESET_TIMEOUT_MESSAGE)
        );
    }

    #[test]
    fn cancel_leaves_unlock_visible_with_its_buffer_and_success_closes_and_clears_everything() {
        let now = Instant::now();
        let mut view = reset_view();
        let mut state = AuthDialogsState {
            master_input: "typed-master".to_owned(),
            ..AuthDialogsState::default()
        };
        state.sync_at(&view, now);
        assert_eq!(state.master_input, "typed-master");
        assert_eq!(
            reset_confirm_actions(&view, &mut state, now, "Ready").len(),
            1
        );
        assert!(state.reset_pending);

        // Cancel: the Host closes only the reset dialog; unlock stays visible
        // underneath, so the local unlock buffer survives and the active modal
        // falls back to master unlock.
        view.master_dialog_visible = false;
        view.master_dialog_kind_text.clear();
        state.sync_at(&view, now + Duration::from_millis(200));
        assert!(!state.reset_pending);
        assert_eq!(state.reset_started, None);
        assert_eq!(state.reset_inline_error, None);
        assert_eq!(state.master_input, "typed-master");
        assert_eq!(active_auth_modal(&view), Some(AuthModal::MasterUnlock));
        assert!(view.any_visible());
        assert_eq!(
            enter_actions(AuthModal::MasterUnlock, "", &state.master_input),
            vec![
                host_call(
                    "update_master_password_unlock_password",
                    vec![HostArg::Str("typed-master".to_owned())]
                ),
                host_call("submit_master_password_unlock", vec![]),
            ]
        );

        // A second attempt, then success: the Host closes the reset dialog and
        // the unlock gate. Pending drops and the local unlock password is
        // cleared; no modal remains.
        view.master_dialog_visible = true;
        view.master_dialog_kind_text = "reset".to_owned();
        assert_eq!(
            reset_confirm_actions(&view, &mut state, now + Duration::from_millis(300), "Ready")
                .len(),
            1
        );
        assert!(state.reset_pending);
        view.master_dialog_visible = false;
        view.master_dialog_kind_text.clear();
        view.master_unlock_visible = false;
        state.sync_at(&view, now + Duration::from_millis(400));
        assert!(!state.reset_pending);
        assert_eq!(state.reset_started, None);
        assert_eq!(state.reset_inline_error, None);
        assert_eq!(state.master_input, "");
        assert!(!view.any_visible());
        assert_eq!(active_auth_modal(&view), None);
        assert!(reset_confirm_actions(&view, &mut state, now, "Ready").is_empty());

        // Phase 13: a non-reset dialog (set/change/remove) shares the same
        // transient clearing on projection / kind change and is consumed here:
        // it becomes the active master dialog, shows its Host error id, and
        // clears every stale reset transient and local buffer.
        let mut state = AuthDialogsState {
            master_dialog_current: "old-current".to_owned(),
            master_dialog_new: "old-new-password".to_owned(),
            master_dialog_confirm: "old-confirm".to_owned(),
            master_dialog_focus: MasterDialogField::Confirm,
            reset_pending: true,
            reset_started: Some(now),
            reset_inline_error: Some(RESET_TIMEOUT_MESSAGE.to_owned()),
            ..AuthDialogsState::default()
        };
        let future = AuthView {
            master_dialog_visible: true,
            master_dialog_kind_text: "change".to_owned(),
            master_dialog_error_text: "wrong-current".to_owned(),
            master_dialog_current_visible: true,
            master_dialog_new_visible: true,
            ..AuthView::default()
        };
        state.sync_at(&future, now);
        assert!(!state.reset_pending);
        assert_eq!(state.reset_started, None);
        assert_eq!(state.reset_inline_error, None);
        assert_eq!(state.master_dialog_current, "");
        assert_eq!(state.master_dialog_new, "");
        assert_eq!(state.master_dialog_confirm, "");
        assert_eq!(state.master_dialog_focus, MasterDialogField::Current);
        assert!(future.any_visible());
        assert_eq!(active_auth_modal(&future), Some(AuthModal::MasterDialog));
        // The reset-only alias stays reset-only; the generic display maps the
        // Host's `wrong-current` id to the Chinese sentence.
        assert_eq!(reset_error_display(&future, &state), None);
        assert_eq!(
            master_dialog_error_display(&future, &state),
            Some(auth_tr("Incorrect password.").to_owned())
        );
    }

    // -----------------------------------------------------------------------
    // Phase 13: generic master-password sub-dialog (Set / Change / Remove / Reset)
    // -----------------------------------------------------------------------

    #[test]
    fn master_dialog_kinds_parse_ids_and_field_visibility() {
        use MasterDialogField::{Confirm, Current, New};
        for (text, kind, id) in [
            ("set", MasterDialogKind::Set, "set"),
            (" change ", MasterDialogKind::Change, "change"),
            ("REMOVE", MasterDialogKind::Remove, "remove"),
            ("Reset", MasterDialogKind::Reset, "reset"),
        ] {
            assert_eq!(MasterDialogKind::from_text(text), Some(kind));
            assert_eq!(kind.id(), id);
            assert_eq!(kind.id(), text.trim().to_ascii_lowercase());
        }
        for text in [
            "", "  ", "rotate", "reset2", "re-set", "setter", "current", "unknown",
        ] {
            assert_eq!(MasterDialogKind::from_text(text), None, "{text:?}");
        }

        for (kind, needs_current, needs_new, destructive) in [
            (MasterDialogKind::Set, false, true, false),
            (MasterDialogKind::Change, true, true, false),
            (MasterDialogKind::Remove, true, false, true),
            (MasterDialogKind::Reset, false, false, true),
        ] {
            assert_eq!(kind.needs_current(), needs_current, "{kind:?}");
            assert_eq!(kind.needs_new(), needs_new, "{kind:?}");
            assert_eq!(kind.is_destructive(), destructive, "{kind:?}");
        }

        // Field sets mirror `current_visible` / `new_visible`; reset has none.
        assert_eq!(
            master_dialog_fields(MasterDialogKind::Set).to_vec(),
            vec![New, Confirm]
        );
        assert_eq!(
            master_dialog_fields(MasterDialogKind::Change).to_vec(),
            vec![Current, New, Confirm]
        );
        assert_eq!(
            master_dialog_fields(MasterDialogKind::Remove).to_vec(),
            vec![Current]
        );
        assert!(master_dialog_fields(MasterDialogKind::Reset).is_empty());
        assert_eq!(first_master_dialog_field(MasterDialogKind::Set), New);
        assert_eq!(first_master_dialog_field(MasterDialogKind::Change), Current);
        assert_eq!(first_master_dialog_field(MasterDialogKind::Remove), Current);
        // Reset has no focusable field: the neutral default is never rendered.
        assert_eq!(first_master_dialog_field(MasterDialogKind::Reset), Current);

        // Tab / Shift+Tab / Up / Down movement wraps through the visible fields.
        for (kind, from, delta, to) in [
            (MasterDialogKind::Change, Current, 1, New),
            (MasterDialogKind::Change, New, 1, Confirm),
            (MasterDialogKind::Change, Confirm, 1, Current),
            (MasterDialogKind::Change, Current, -1, Confirm),
            (MasterDialogKind::Change, Confirm, -1, New),
            (MasterDialogKind::Set, New, 1, Confirm),
            (MasterDialogKind::Set, Confirm, 1, New),
            (MasterDialogKind::Set, New, -1, Confirm),
            (MasterDialogKind::Set, Confirm, -1, New),
            (MasterDialogKind::Remove, Current, 1, Current),
            (MasterDialogKind::Remove, Current, -1, Current),
            (MasterDialogKind::Remove, New, 1, Current),
            (MasterDialogKind::Reset, New, 1, Current),
            (MasterDialogKind::Reset, Current, -1, Current),
        ] {
            assert_eq!(
                moved_master_dialog_focus(kind, from, delta),
                to,
                "{kind:?} {from:?} {delta:+}"
            );
        }

        // A stale focus outside the kind's field list snaps to the first field
        // instead of editing a hidden buffer.
        let state = AuthDialogsState {
            master_dialog_focus: Confirm,
            ..AuthDialogsState::default()
        };
        assert_eq!(
            state.focused_master_field(MasterDialogKind::Remove),
            Current
        );
        assert_eq!(state.focused_master_field(MasterDialogKind::Reset), Current);
        assert_eq!(state.focused_master_field(MasterDialogKind::Set), Confirm);
        assert_eq!(
            state.focused_master_field(MasterDialogKind::Change),
            Confirm
        );

        // Stable element ids (one per field / kind) for selectors + aria.
        assert_eq!(
            master_dialog_field_id(Current),
            "auth-master-dialog-current"
        );
        assert_eq!(master_dialog_field_id(New), "auth-master-dialog-new");
        assert_eq!(
            master_dialog_field_id(Confirm),
            "auth-master-dialog-confirm"
        );
        assert_eq!(
            master_dialog_card_id(MasterDialogKind::Set),
            "auth-master-set-card"
        );
        assert_eq!(
            master_dialog_primary_button_id(MasterDialogKind::Remove),
            "auth-master-remove-confirm"
        );
    }

    #[test]
    fn set_dialog_validates_locally_and_syncs_new_then_confirm_before_submit() {
        let view = master_view("set");
        let now = Instant::now();
        let mut state = AuthDialogsState::default();
        state.sync_at(&view, now);
        assert_eq!(state.master_dialog_focus, MasterDialogField::New);
        assert_eq!(state.master_dialog_current, "");
        assert_eq!(state.master_dialog_new, "");
        assert_eq!(state.master_dialog_confirm, "");

        // Enter with empty fields: local too-short; no Host call, not pending.
        assert!(master_dialog_enter_actions(&view, &mut state, now, "Ready").is_empty());
        assert!(!state.reset_pending);
        assert_eq!(
            state.master_dialog_local_error.as_deref(),
            Some("Use at least 8 characters.")
        );
        assert_eq!(
            master_dialog_error_display(&view, &state),
            Some(auth_tr("Use at least 8 characters.").to_owned())
        );
        assert_eq!(
            auth_tr("Use at least 8 characters."),
            "请至少使用 8 个字符。"
        );

        // Seven characters (counted as Unicode scalar values) is too short.
        state.master_dialog_new = "1234567".to_owned();
        state.master_dialog_confirm = "1234567".to_owned();
        assert!(master_dialog_submit_actions(
            MasterDialogKind::Set,
            &view,
            &mut state,
            now,
            "Ready"
        )
        .is_empty());
        assert_eq!(
            state.master_dialog_local_error.as_deref(),
            Some("Use at least 8 characters.")
        );
        assert!(!state.reset_pending);

        // Eight characters pass the length policy; the exact string must match
        // (no trimming). Non-ASCII passwords are counted per character.
        state.master_dialog_new = "一二三四五六七八".to_owned();
        state.master_dialog_confirm = "一二三四五六七九".to_owned();
        assert!(master_dialog_enter_actions(&view, &mut state, now, "Ready").is_empty());
        assert_eq!(
            state.master_dialog_local_error.as_deref(),
            Some("The passwords do not match.")
        );
        assert_eq!(
            master_dialog_error_display(&view, &state),
            Some(auth_tr("The passwords do not match.").to_owned())
        );
        assert_eq!(
            auth_tr("The passwords do not match."),
            "两次输入的密码不一致。"
        );
        assert!(!state.reset_pending);

        // Valid: Enter syncs New then Confirm with the full local buffers, then
        // submits exactly once and records the pending marker.
        state.master_dialog_new = "correct horse".to_owned();
        state.master_dialog_confirm = "correct horse".to_owned();
        state.master_dialog_local_error = Some("stale error".to_owned());
        let actions = master_dialog_enter_actions(&view, &mut state, now, "Ready");
        assert_eq!(
            actions,
            vec![
                host_call(
                    "update_master_password_field",
                    vec![
                        HostArg::Str("new".to_owned()),
                        HostArg::Str("correct horse".to_owned())
                    ]
                ),
                host_call(
                    "update_master_password_field",
                    vec![
                        HostArg::Str("confirm".to_owned()),
                        HostArg::Str("correct horse".to_owned())
                    ]
                ),
                host_call("submit_master_password_dialog", vec![]),
            ]
        );
        assert!(state.reset_pending);
        assert_eq!(state.reset_started, Some(now));
        assert_eq!(state.master_dialog_local_error, None);
        assert_eq!(state.reset_inline_error, None);

        // A second Enter / button press while pending emits nothing and keeps
        // the original timeout anchor.
        assert!(master_dialog_enter_actions(&view, &mut state, now, "Ready").is_empty());
        assert!(master_dialog_submit_actions(
            MasterDialogKind::Set,
            &view,
            &mut state,
            now + Duration::from_millis(50),
            "Ready"
        )
        .is_empty());
        assert_eq!(state.reset_started, Some(now));

        // Set emits only the two field syncs + submit: never unlock sync /
        // unlock submit / close.
        assert!(actions.iter().all(|action| matches!(
            action,
            ShellAction::HostUiCall { method, .. }
                if *method == "update_master_password_field"
                    || *method == "submit_master_password_dialog"
        )));
        assert!(!actions.iter().any(|action| matches!(
            action,
            ShellAction::HostUiCall { method, args }
                if *method == "update_master_password_field"
                    && args.first() == Some(&HostArg::Str("current".to_owned()))
        )));

        // Spaces are real password characters (never trimmed): 8 spaces pass
        // the Host's length policy and reach the Host verbatim.
        let mut spaces = AuthDialogsState::default();
        spaces.sync_at(&view, now);
        spaces.master_dialog_new = "        ".to_owned();
        spaces.master_dialog_confirm = "        ".to_owned();
        let actions =
            master_dialog_submit_actions(MasterDialogKind::Set, &view, &mut spaces, now, "Ready");
        assert_eq!(actions.len(), 3);
        assert_eq!(
            actions[0],
            host_call(
                "update_master_password_field",
                vec![
                    HostArg::Str("new".to_owned()),
                    HostArg::Str("        ".to_owned())
                ]
            )
        );
        assert!(spaces.reset_pending);
    }

    #[test]
    fn change_dialog_validates_current_then_new_and_syncs_all_three_fields() {
        let view = master_view("change");
        let now = Instant::now();
        let mut state = AuthDialogsState::default();
        state.sync_at(&view, now);
        assert_eq!(state.master_dialog_focus, MasterDialogField::Current);

        // Empty Current fails first (Host `current-required`) even when New is
        // otherwise valid, and emits no Host call.
        state.master_dialog_new = "new-password".to_owned();
        state.master_dialog_confirm = "new-password".to_owned();
        assert!(master_dialog_enter_actions(&view, &mut state, now, "Ready").is_empty());
        assert!(!state.reset_pending);
        assert_eq!(
            state.master_dialog_local_error.as_deref(),
            Some("Enter the current master password.")
        );
        assert_eq!(
            master_dialog_error_display(&view, &state),
            Some(auth_tr("Enter the current master password.").to_owned())
        );
        assert_eq!(
            auth_tr("Enter the current master password."),
            "请输入当前主密码。"
        );

        // Non-empty Current, too-short New -> too-short (Current verification
        // itself is Host-only and reported as `wrong-current`).
        state.master_dialog_current = "old-password".to_owned();
        state.master_dialog_new = "short".to_owned();
        state.master_dialog_confirm = "short".to_owned();
        assert!(master_dialog_submit_actions(
            MasterDialogKind::Change,
            &view,
            &mut state,
            now,
            "Ready"
        )
        .is_empty());
        assert_eq!(
            state.master_dialog_local_error.as_deref(),
            Some("Use at least 8 characters.")
        );
        assert!(!state.reset_pending);

        // New != Confirm -> mismatch, no Host call.
        state.master_dialog_new = "new-password".to_owned();
        state.master_dialog_confirm = "new-password!".to_owned();
        assert!(master_dialog_enter_actions(&view, &mut state, now, "Ready").is_empty());
        assert_eq!(
            state.master_dialog_local_error.as_deref(),
            Some("The passwords do not match.")
        );
        assert!(!state.reset_pending);

        // Valid: Current, New, Confirm full-buffer syncs in field order, then
        // the single submit call.
        state.master_dialog_confirm = "new-password".to_owned();
        let actions = master_dialog_enter_actions(&view, &mut state, now, "Ready");
        assert_eq!(
            actions,
            vec![
                host_call(
                    "update_master_password_field",
                    vec![
                        HostArg::Str("current".to_owned()),
                        HostArg::Str("old-password".to_owned())
                    ]
                ),
                host_call(
                    "update_master_password_field",
                    vec![
                        HostArg::Str("new".to_owned()),
                        HostArg::Str("new-password".to_owned())
                    ]
                ),
                host_call(
                    "update_master_password_field",
                    vec![
                        HostArg::Str("confirm".to_owned()),
                        HostArg::Str("new-password".to_owned())
                    ]
                ),
                host_call("submit_master_password_dialog", vec![]),
            ]
        );
        assert!(state.reset_pending);
        assert_eq!(state.master_dialog_local_error, None);
        assert_eq!(state.reset_inline_error, None);

        // The Host is the only authority on `wrong-current`: its projected id
        // resolves pending, keeps the typed buffers for correction, and maps
        // to the Chinese "incorrect password" sentence.
        let mut wrong = view.clone();
        wrong.master_dialog_error_text = "wrong-current".to_owned();
        state.sync_at(&wrong, now + Duration::from_millis(100));
        assert!(!state.reset_pending);
        assert_eq!(state.reset_started, None);
        assert_eq!(state.master_dialog_current, "old-password");
        assert_eq!(state.master_dialog_new, "new-password");
        assert_eq!(state.master_dialog_confirm, "new-password");
        assert_eq!(
            master_dialog_error_display(&wrong, &state),
            Some(auth_tr("Incorrect password.").to_owned())
        );
        assert_eq!(auth_tr("Incorrect password."), "密码不正确。");

        // A retry is allowed once the Host error is answered (the Host clears
        // its own error on the next field update) and re-syncs all 3 fields.
        wrong.master_dialog_error_text.clear();
        let retry = master_dialog_enter_actions(
            &wrong,
            &mut state,
            now + Duration::from_millis(200),
            "Ready",
        );
        assert_eq!(retry.len(), 4);
        assert_eq!(retry[0], actions[0]);
        assert_eq!(retry[3], host_call("submit_master_password_dialog", vec![]));
        assert!(state.reset_pending);
    }

    #[test]
    fn remove_dialog_requires_current_and_never_confirms_on_enter() {
        let view = master_view("remove");
        let now = Instant::now();
        let mut state = AuthDialogsState::default();
        state.sync_at(&view, now);
        assert_eq!(
            master_dialog_fields(MasterDialogKind::Remove).to_vec(),
            vec![MasterDialogField::Current]
        );
        assert_eq!(state.master_dialog_focus, MasterDialogField::Current);

        // Enter never confirms the destructive removal, even with a filled
        // Current field and junk in the hidden New / Confirm buffers: no
        // actions, no pending marker, no local error, buffers untouched.
        state.master_dialog_current = "current-secret".to_owned();
        state.master_dialog_new = "stray-new".to_owned();
        state.master_dialog_confirm = "stray-confirm".to_owned();
        assert!(master_dialog_enter_actions(&view, &mut state, now, "Ready").is_empty());
        assert!(!state.reset_pending);
        assert_eq!(state.master_dialog_local_error, None);
        assert_eq!(state.master_dialog_current, "current-secret");
        assert_eq!(state.master_dialog_new, "stray-new");

        // Empty Current via Enter: still inert (never validates / submits).
        state.master_dialog_current.clear();
        assert!(master_dialog_enter_actions(&view, &mut state, now, "Ready").is_empty());
        assert_eq!(state.master_dialog_local_error, None);
        assert!(!state.reset_pending);

        // The explicit red button path validates Current locally:
        // `current-required`, no Host call, not pending.
        assert!(master_dialog_submit_actions(
            MasterDialogKind::Remove,
            &view,
            &mut state,
            now,
            "Ready"
        )
        .is_empty());
        assert!(!state.reset_pending);
        assert_eq!(
            state.master_dialog_local_error.as_deref(),
            Some("Enter the current master password.")
        );
        assert_eq!(
            master_dialog_error_display(&view, &state),
            Some(auth_tr("Enter the current master password.").to_owned())
        );

        // Filled Current: only `current` is synced, then the single submit.
        // Hidden New / Confirm buffers are never sent, and nothing touches the
        // unlock field or unlock submit.
        state.master_dialog_current = "current-secret".to_owned();
        let actions =
            master_dialog_submit_actions(MasterDialogKind::Remove, &view, &mut state, now, "Ready");
        assert_eq!(
            actions,
            vec![
                host_call(
                    "update_master_password_field",
                    vec![
                        HostArg::Str("current".to_owned()),
                        HostArg::Str("current-secret".to_owned())
                    ]
                ),
                host_call("submit_master_password_dialog", vec![]),
            ]
        );
        assert!(state.reset_pending);
        assert_eq!(state.master_dialog_local_error, None);
        assert!(!actions.iter().any(|action| matches!(
            action,
            ShellAction::HostUiCall { method, args }
                if *method == "update_master_password_field"
                    && args.first() != Some(&HostArg::Str("current".to_owned()))
                    || *method == "update_master_password_unlock_password"
                    || *method == "submit_master_password_unlock"
        )));

        // Second click / Enter while pending emits nothing and keeps the anchor.
        assert!(master_dialog_submit_actions(
            MasterDialogKind::Remove,
            &view,
            &mut state,
            now + Duration::from_millis(20),
            "Ready"
        )
        .is_empty());
        assert!(master_dialog_enter_actions(
            &view,
            &mut state,
            now + Duration::from_millis(20),
            "Ready"
        )
        .is_empty());
        assert_eq!(state.reset_started, Some(now));
    }

    #[test]
    fn reset_dialog_generic_submit_needs_no_fields_and_stays_enter_inert() {
        let view = reset_view();
        let now = Instant::now();
        let mut state = AuthDialogsState {
            master_input: "typed-master".to_owned(),
            ..AuthDialogsState::default()
        };
        state.sync_at(&view, now);
        // Buffers from a previous set/change/remove dialog are gone; the
        // separate unlock buffer behind reset survives.
        state.master_dialog_current = "stray-current".to_owned();
        state.master_dialog_new = "stray-new".to_owned();
        state.master_dialog_confirm = "stray-confirm".to_owned();
        assert_eq!(state.master_input, "typed-master");
        assert!(master_dialog_fields(MasterDialogKind::Reset).is_empty());

        // Enter / Space / typing never confirm reset: the generic Enter helper
        // yields nothing and does not validate or mark pending.
        assert!(master_dialog_enter_actions(&view, &mut state, now, "Ready").is_empty());
        assert!(!state.reset_pending);
        assert_eq!(state.master_dialog_local_error, None);
        assert_eq!(state.reset_inline_error, None);
        assert_eq!(state.master_dialog_current, "stray-current");
        assert_eq!(state.master_input, "typed-master");

        // Generic submit (explicit red button) for reset is the reset-only
        // helper: a single submit call, no field syncs, unlock untouched.
        let actions =
            master_dialog_submit_actions(MasterDialogKind::Reset, &view, &mut state, now, "Ready");
        assert_eq!(
            actions,
            vec![host_call("submit_master_password_dialog", vec![])]
        );
        assert!(state.reset_pending);
        assert_eq!(state.master_input, "typed-master");
        assert_eq!(state.master_dialog_current, "stray-current");
        assert!(!actions.iter().any(|action| matches!(
            action,
            ShellAction::HostUiCall { method, .. }
                if *method == "update_master_password_field"
                    || *method == "update_master_password_unlock_password"
                    || *method == "submit_master_password_unlock"
        )));

        // Closing the reset dialog clears the stray local buffers and pending
        // state while leaving the still-visible unlock buffer intact.
        let mut closed = view.clone();
        closed.master_dialog_visible = false;
        closed.master_dialog_kind_text.clear();
        state.sync_at(&closed, now + Duration::from_millis(100));
        assert!(!state.reset_pending);
        assert_eq!(state.master_dialog_current, "");
        assert_eq!(state.master_dialog_new, "");
        assert_eq!(state.master_dialog_confirm, "");
        assert_eq!(state.master_input, "typed-master");
        assert_eq!(active_auth_modal(&closed), Some(AuthModal::MasterUnlock));
    }

    #[test]
    fn master_dialog_edits_sync_full_buffers_and_clear_local_errors() {
        let now = Instant::now();
        let view = master_view("set");
        let mut state = AuthDialogsState::default();
        state.sync_at(&view, now);

        // Single-line filtering (newlines / tabs dropped), append at the end,
        // full local buffer returned for the Host sync.
        assert_eq!(
            state.append_master_dialog_text(MasterDialogKind::Set, "abc\ndef\t"),
            Some((MasterDialogField::New, "abcdef".to_owned()))
        );
        assert_eq!(
            state.append_master_dialog_text(MasterDialogKind::Set, "gh"),
            Some((MasterDialogField::New, "abcdefgh".to_owned()))
        );
        assert_eq!(state.master_dialog_focus, MasterDialogField::New);
        assert_eq!(state.master_dialog_local_error, None);

        state.master_dialog_local_error = Some("The passwords do not match.".to_owned());
        state.reset_inline_error = Some(MASTER_SET_TIMEOUT_MESSAGE.to_owned());
        assert_eq!(
            state.backspace_master_dialog_text(MasterDialogKind::Set),
            Some((MasterDialogField::New, "abcdefg".to_owned()))
        );
        assert_eq!(state.master_dialog_local_error, None);
        assert_eq!(state.reset_inline_error, None);

        // Focus moves to Confirm: edits only touch that buffer, New is intact.
        state.master_dialog_focus =
            moved_master_dialog_focus(MasterDialogKind::Set, state.master_dialog_focus, 1);
        assert_eq!(state.master_dialog_focus, MasterDialogField::Confirm);
        assert_eq!(
            state.append_master_dialog_text(MasterDialogKind::Set, "xyz"),
            Some((MasterDialogField::Confirm, "xyz".to_owned()))
        );
        assert_eq!(state.master_dialog_new, "abcdefg");
        assert_eq!(state.master_dialog_confirm, "xyz");

        // `update_master_password_field` payloads: exact field id + full value
        // (never a delta, never a trimmed value), in HostArg::Str pairs.
        assert_eq!(
            update_master_dialog_field_action(
                MasterDialogField::New,
                state.master_dialog_text(MasterDialogField::New)
            ),
            host_call(
                "update_master_password_field",
                vec![
                    HostArg::Str("new".to_owned()),
                    HostArg::Str("abcdefg".to_owned())
                ]
            )
        );
        assert_eq!(
            update_master_dialog_field_action(
                MasterDialogField::Confirm,
                state.master_dialog_text(MasterDialogField::Confirm)
            ),
            host_call(
                "update_master_password_field",
                vec![
                    HostArg::Str("confirm".to_owned()),
                    HostArg::Str("xyz".to_owned())
                ]
            )
        );
        assert_eq!(
            update_master_dialog_field_action(MasterDialogField::Current, "cur"),
            host_call(
                "update_master_password_field",
                vec![
                    HostArg::Str("current".to_owned()),
                    HostArg::Str("cur".to_owned())
                ]
            )
        );
        assert_eq!(
            state.master_dialog_text(MasterDialogField::Current),
            "",
            "set never edits Current"
        );

        // No-op cases: control-only insertion, empty backspace, reset fields.
        assert_eq!(
            state.append_master_dialog_text(MasterDialogKind::Set, "\r\n\t"),
            None
        );
        assert_eq!(
            state.backspace_master_dialog_text(MasterDialogKind::Set),
            Some((MasterDialogField::Confirm, "xy".to_owned()))
        );
        let mut reset_state = AuthDialogsState::default();
        assert_eq!(
            reset_state.append_master_dialog_text(MasterDialogKind::Reset, "x"),
            None
        );
        assert_eq!(
            reset_state.backspace_master_dialog_text(MasterDialogKind::Reset),
            None
        );

        // While a submit is in flight edits are frozen (the pending guard):
        // nothing can change the masked buffers after the Host call is sent.
        state.begin_master_submit(MasterDialogKind::Set, now, "Ready");
        assert!(state.reset_pending);
        assert_eq!(
            state.append_master_dialog_text(MasterDialogKind::Set, "more"),
            None
        );
        assert_eq!(
            state.backspace_master_dialog_text(MasterDialogKind::Set),
            None
        );
        assert_eq!(state.master_dialog_new, "abcdefg");
        assert_eq!(state.master_dialog_confirm, "xy");
    }

    #[test]
    fn master_dialog_kind_change_close_and_success_clear_every_secret_buffer() {
        let now = Instant::now();
        let hidden = AuthView::default();
        let hidden_with_unlock = AuthView {
            master_unlock_visible: true,
            ..AuthView::default()
        };

        // First projection of the `set` kind clears any pre-existing buffers
        // and focuses New.
        let mut state = AuthDialogsState {
            master_dialog_current: "pre-existing-current".to_owned(),
            master_dialog_new: "pre-existing-new".to_owned(),
            master_dialog_confirm: "pre-existing-confirm".to_owned(),
            master_dialog_focus: MasterDialogField::Confirm,
            ..AuthDialogsState::default()
        };
        let set = master_view("set");
        state.sync_at(&set, now);
        assert_eq!(state.master_dialog_current, "");
        assert_eq!(state.master_dialog_new, "");
        assert_eq!(state.master_dialog_confirm, "");
        assert_eq!(state.master_dialog_focus, MasterDialogField::New);

        state.append_master_dialog_text(MasterDialogKind::Set, "typed-new-password");
        state.master_dialog_focus = MasterDialogField::Confirm;
        state.append_master_dialog_text(MasterDialogKind::Set, "typed-confirm-password");
        assert_eq!(state.master_dialog_new, "typed-new-password");
        assert_eq!(state.master_dialog_confirm, "typed-confirm-password");

        // Same-kind projection refresh (e.g. a Host error after submit) keeps
        // the typed buffers for correction.
        let mut same = set.clone();
        same.master_dialog_error_text = "mismatch".to_owned();
        state.sync_at(&same, now + Duration::from_millis(1));
        assert_eq!(state.master_dialog_new, "typed-new-password");
        assert_eq!(state.master_dialog_confirm, "typed-confirm-password");
        assert_eq!(state.master_dialog_focus, MasterDialogField::Confirm);

        // Kind change set -> change (even without an intervening hidden
        // projection) clears every buffer and refocuses Current.
        let change = master_view("change");
        state.sync_at(&change, now + Duration::from_millis(2));
        assert_eq!(state.master_dialog_current, "");
        assert_eq!(state.master_dialog_new, "");
        assert_eq!(state.master_dialog_confirm, "");
        assert_eq!(state.master_dialog_focus, MasterDialogField::Current);

        state.append_master_dialog_text(MasterDialogKind::Change, "cur");
        state.master_dialog_focus = MasterDialogField::New;
        state.append_master_dialog_text(MasterDialogKind::Change, "newer-password");
        assert_eq!(state.master_dialog_current, "cur");
        assert_eq!(state.master_dialog_new, "newer-password");

        // Direct switch change -> remove clears Current / New / Confirm too.
        let remove = master_view("remove");
        state.sync_at(&remove, now + Duration::from_millis(3));
        assert_eq!(state.master_dialog_current, "");
        assert_eq!(state.master_dialog_new, "");
        assert_eq!(state.master_dialog_confirm, "");
        assert_eq!(state.master_dialog_focus, MasterDialogField::Current);

        state.append_master_dialog_text(MasterDialogKind::Remove, "remove-current");
        state.reset_pending = true;
        state.master_dialog_local_error = Some("mismatch".to_owned());
        state.reset_inline_error = Some("Removing failed: disk full".to_owned());

        // Hidden dialog (cancel): every buffer, focus, local error and pending
        // marker is cleared.
        state.sync_at(&hidden, now + Duration::from_millis(4));
        assert_eq!(state.master_dialog_current, "");
        assert_eq!(state.master_dialog_new, "");
        assert_eq!(state.master_dialog_confirm, "");
        assert_eq!(state.master_dialog_focus, MasterDialogField::Current);
        assert_eq!(state.master_dialog_local_error, None);
        assert!(!state.reset_pending);
        assert_eq!(state.reset_started, None);
        assert_eq!(state.reset_inline_error, None);

        // Success path: pending, then the Host hides the dialog -> buffers and
        // pending state are cleared; nothing is assumed before that.
        state.sync_at(&remove, now + Duration::from_millis(5));
        state.append_master_dialog_text(MasterDialogKind::Remove, "final-current");
        state.begin_master_submit(MasterDialogKind::Remove, now, "Ready");
        assert!(state.reset_pending);
        assert_eq!(state.master_dialog_current, "final-current");
        state.sync_at(&hidden, now + Duration::from_millis(6));
        assert!(!state.reset_pending);
        assert_eq!(state.master_dialog_current, "");
        assert_eq!(state.reset_inline_error, None);

        // The unlock modal's own `master_input` is governed separately: closing
        // the reset sub-dialog while unlock stays projected keeps it, and a
        // successful reset (unlock hidden too) clears it.
        let mut state = AuthDialogsState {
            master_input: "unlock-draft".to_owned(),
            ..AuthDialogsState::default()
        };
        state.sync_at(&reset_view(), now);
        state.sync_at(&hidden_with_unlock, now + Duration::from_millis(1));
        assert_eq!(state.master_input, "unlock-draft");
        state.sync_at(&hidden, now + Duration::from_millis(2));
        assert_eq!(state.master_input, "");
    }

    #[test]
    fn master_dialog_debug_and_render_expose_only_masked_secret_lengths() {
        let secrets = ["cur-s3cret!", "new-s3cret!", "conf-s3cret!"];
        let state = AuthDialogsState {
            master_dialog_current: secrets[0].to_owned(),
            master_dialog_new: secrets[1].to_owned(),
            master_dialog_confirm: secrets[2].to_owned(),
            master_dialog_focus: MasterDialogField::Confirm,
            master_dialog_local_error: Some("The passwords do not match.".to_owned()),
            reset_inline_error: Some("Removing failed: disk full".to_owned()),
            ..AuthDialogsState::default()
        };

        // `Debug` (used by State dumps / panic messages) redacts all three
        // buffers to `[redacted; N chars]` and never prints a raw secret.
        let debug = format!("{state:?}");
        for secret in secrets {
            assert!(!debug.contains(secret), "Debug leaked {secret:?}: {debug}");
        }
        assert!(debug.contains("[redacted; 11 chars]"), "{debug}");
        assert!(debug.contains("[redacted; 12 chars]"), "{debug}");
        assert!(debug.contains("master_dialog_focus"), "{debug}");
        assert!(debug.contains("master_dialog_local_error"), "{debug}");
        // Even the full crate `State`-style clone/format chain must stay redacted.
        let cloned = state.clone();
        let cloned_debug = format!("{cloned:?}");
        for secret in secrets {
            assert!(!cloned_debug.contains(secret));
        }

        // Render-facing masking: one bullet per character, never the raw text.
        for secret in secrets {
            let masked = masked_password(secret);
            assert_eq!(masked.chars().count(), secret.chars().count());
            assert!(masked.chars().all(|ch| ch == '•'));
            assert!(!masked.contains(secret));
            assert_ne!(masked, secret);
        }

        // Field labels / aria are Chinese and never echo a buffer.
        for field in [
            MasterDialogField::Current,
            MasterDialogField::New,
            MasterDialogField::Confirm,
        ] {
            let label = auth_tr(field.label());
            let aria = auth_tr(field.aria_label());
            assert!(!label.is_ascii(), "label {label:?}");
            assert!(!aria.is_ascii(), "aria {aria:?}");
            for secret in secrets {
                assert!(!label.contains(secret));
                assert!(!aria.contains(secret));
                assert!(!label.contains(&masked_password(secret)));
            }
        }
        assert_eq!(auth_tr("Current"), "当前密码");
        assert_eq!(auth_tr("New"), "新密码");
        assert_eq!(auth_tr("Confirm"), "确认新密码");
        assert_eq!(auth_tr("Current master password"), "当前主密码");
        assert_eq!(auth_tr("New master password"), "新主密码");
        assert_eq!(auth_tr("Confirm new master password"), "确认新主密码");
    }

    #[test]
    fn master_dialog_host_error_precedence_and_kind_specific_timeouts_and_worker_failures() {
        let now = Instant::now();

        // Error precedence: Host error id > local validation > inline failure.
        let mut view = master_view("change");
        view.master_dialog_error_text = "wrong-current".to_owned();
        let state = AuthDialogsState {
            master_dialog_local_error: Some("The passwords do not match.".to_owned()),
            reset_inline_error: Some("Changing failed: disk full".to_owned()),
            ..AuthDialogsState::default()
        };
        assert_eq!(
            master_dialog_error_display(&view, &state),
            Some(auth_tr("Incorrect password.").to_owned())
        );
        // Local validation wins over a stale inline failure while Host is clean.
        view.master_dialog_error_text.clear();
        assert_eq!(
            master_dialog_error_display(&view, &state),
            Some(auth_tr("The passwords do not match.").to_owned())
        );
        let inline_only = AuthDialogsState {
            reset_inline_error: state.reset_inline_error.clone(),
            ..AuthDialogsState::default()
        };
        assert_eq!(
            master_dialog_error_display(&view, &inline_only),
            Some("更改失败：disk full".to_owned())
        );
        // Unknown Host error text passes through; hidden / unknown kinds show nothing.
        view.master_dialog_error_text = "future-host-error: detail".to_owned();
        assert_eq!(
            master_dialog_error_display(&view, &inline_only),
            Some("future-host-error: detail".to_owned())
        );
        view.master_dialog_visible = false;
        assert_eq!(master_dialog_error_display(&view, &inline_only), None);
        let unknown = master_view("rotate");
        assert_eq!(master_dialog_error_display(&unknown, &inline_only), None);

        // Per-kind 6 s timeout wording (same timeout constant for all kinds).
        for (kind, en, zh) in [
            (
                MasterDialogKind::Set,
                MASTER_SET_TIMEOUT_MESSAGE,
                "设置未完成，请重试。",
            ),
            (
                MasterDialogKind::Change,
                MASTER_CHANGE_TIMEOUT_MESSAGE,
                "更改未完成，请重试。",
            ),
            (
                MasterDialogKind::Remove,
                MASTER_REMOVE_TIMEOUT_MESSAGE,
                "移除未完成，请重试。",
            ),
            (
                MasterDialogKind::Reset,
                RESET_TIMEOUT_MESSAGE,
                "重置未完成，请重试。",
            ),
        ] {
            assert_eq!(auth_tr(en), zh, "kind {kind:?}");
            let view = master_view(kind.id());
            let mut state = AuthDialogsState::default();
            state.sync_at(&view, now);
            if kind.needs_current() {
                state.master_dialog_current = "current-pw".to_owned();
            }
            if kind.needs_new() {
                state.master_dialog_new = "new-password".to_owned();
                state.master_dialog_confirm = "new-password".to_owned();
            }
            let actions = master_dialog_submit_actions(kind, &view, &mut state, now, "Ready");
            assert!(!actions.is_empty(), "kind {kind:?}");
            assert!(state.reset_pending);
            assert_eq!(master_dialog_error_display(&view, &state), None);
            // While pending, Esc / backdrop / Cancel are refused.
            assert!(cancel_auth_modal_action(&view, &state, AuthModal::MasterDialog).is_none());

            // Just before 6 s still pending; at 6 s pending drops with the
            // kind-specific inline failure, dialog stays open (no fake success).
            state.observe_reset_timeout(now + RESET_SUBMIT_TIMEOUT - Duration::from_millis(1));
            assert!(state.reset_pending, "just before 6 s: kind {kind:?}");
            state.observe_reset_timeout(now + RESET_SUBMIT_TIMEOUT);
            assert!(!state.reset_pending);
            assert_eq!(state.reset_inline_error.as_deref(), Some(en));
            assert_eq!(
                master_dialog_error_display(&view, &state),
                Some(zh.to_owned()),
                "kind {kind:?}"
            );
            // After the timeout, Cancel works again and a retry clears the
            // inline failure and records a fresh timeout anchor.
            assert_eq!(
                cancel_auth_modal_action(&view, &state, AuthModal::MasterDialog),
                Some(host_call("close_master_password_dialog", vec![]))
            );
            let retry_started = now + Duration::from_secs(7);
            let retry =
                master_dialog_submit_actions(kind, &view, &mut state, retry_started, "Ready");
            assert!(!retry.is_empty(), "retry kind {kind:?}");
            assert!(state.reset_pending);
            assert_eq!(state.reset_inline_error, None);
            assert_eq!(state.reset_started, Some(retry_started));
        }
        // The reset-only alias keeps its own wording.
        assert_eq!(
            reset_inline_error_display(RESET_TIMEOUT_MESSAGE),
            "重置未完成，请重试。"
        );
        assert_eq!(
            reset_inline_error_display("Reset failed: denied"),
            "重置失败：denied"
        );

        // Worker failure statuses use the pending kind's prefix + detail, and
        // resolve pending without claiming success.
        for (kind, en, zh) in [
            (
                MasterDialogKind::Set,
                "Setting failed: disk full",
                "设置失败：disk full",
            ),
            (
                MasterDialogKind::Change,
                "Changing failed: disk full",
                "更改失败：disk full",
            ),
            (
                MasterDialogKind::Remove,
                "Removing failed: disk full",
                "移除失败：disk full",
            ),
            (
                MasterDialogKind::Reset,
                "Reset failed: disk full",
                "重置失败：disk full",
            ),
        ] {
            let view = master_view(kind.id());
            let mut state = AuthDialogsState::default();
            state.begin_master_submit(kind, now, "Saved the master password setting.");
            state.observe_reset_status("submit_master_password_dialog: disk full");
            assert!(!state.reset_pending, "kind {kind:?}");
            assert_eq!(
                state.reset_inline_error.as_deref(),
                Some(en),
                "kind {kind:?}"
            );
            assert_eq!(
                master_dialog_error_display(&view, &state),
                Some(zh.to_owned()),
                "kind {kind:?}"
            );
        }

        // Empty worker detail falls back to the kind timeout sentence; an
        // identical stale baseline status from the previous attempt is ignored;
        // unrelated methods are ignored.
        let mut state = AuthDialogsState::default();
        state.begin_master_submit(
            MasterDialogKind::Change,
            now,
            "submit_master_password_dialog: denied",
        );
        state.observe_reset_status("submit_master_password_dialog: denied");
        assert!(state.reset_pending, "stale baseline status must be ignored");
        state.observe_reset_status("close_master_password_dialog: denied");
        assert!(state.reset_pending);
        state.observe_reset_status("submit_master_password_dialog: ");
        assert!(!state.reset_pending);
        assert_eq!(
            state.reset_inline_error.as_deref(),
            Some(MASTER_CHANGE_TIMEOUT_MESSAGE)
        );
        // Nothing pending: a late worker failure never creates an error.
        state.observe_reset_status("submit_master_password_dialog: late failure");
        assert_eq!(
            state.reset_inline_error.as_deref(),
            Some(MASTER_CHANGE_TIMEOUT_MESSAGE)
        );
    }

    #[test]
    fn master_dialog_pending_blocks_edits_submit_and_cancel_for_every_kind() {
        let now = Instant::now();
        for kind in [
            MasterDialogKind::Set,
            MasterDialogKind::Change,
            MasterDialogKind::Remove,
            MasterDialogKind::Reset,
        ] {
            let view = master_view(kind.id());
            let mut state = AuthDialogsState::default();
            state.sync_at(&view, now);
            if kind.needs_current() {
                state.master_dialog_current = "current-pw".to_owned();
            }
            if kind.needs_new() {
                state.master_dialog_new = "new-password".to_owned();
                state.master_dialog_confirm = "new-password".to_owned();
            }
            let actions = master_dialog_submit_actions(kind, &view, &mut state, now, "Ready");
            assert!(!actions.is_empty(), "kind {kind:?}");
            assert!(state.reset_pending);
            let anchor = state.reset_started;

            // Edits are frozen while pending; buffers stay exactly as submitted.
            let snapshot_current = state.master_dialog_current.clone();
            let snapshot_new = state.master_dialog_new.clone();
            let snapshot_confirm = state.master_dialog_confirm.clone();
            assert_eq!(
                state.append_master_dialog_text(kind, "blocked"),
                None,
                "kind {kind:?}"
            );
            assert_eq!(
                state.backspace_master_dialog_text(kind),
                None,
                "kind {kind:?}"
            );
            assert_eq!(state.master_dialog_current, snapshot_current);
            assert_eq!(state.master_dialog_new, snapshot_new);
            assert_eq!(state.master_dialog_confirm, snapshot_confirm);

            // No second submit, no Enter confirm, no Esc / × / backdrop cancel.
            assert!(master_dialog_submit_actions(
                kind,
                &view,
                &mut state,
                now + Duration::from_millis(10),
                "Ready"
            )
            .is_empty());
            assert!(master_dialog_enter_actions(
                &view,
                &mut state,
                now + Duration::from_millis(10),
                "Ready"
            )
            .is_empty());
            assert!(cancel_auth_modal_action(&view, &state, AuthModal::MasterDialog).is_none());
            assert_eq!(state.reset_started, anchor, "kind {kind:?}");
            assert!(state.reset_pending);

            // A Host error id resolves pending, keeps the typed buffers for
            // correction, and re-enables Cancel / editing.
            let mut error_view = view.clone();
            error_view.master_dialog_error_text = "too-short".to_owned();
            state.sync_at(&error_view, now + Duration::from_millis(20));
            assert!(!state.reset_pending, "kind {kind:?}");
            assert_eq!(state.master_dialog_current, snapshot_current);
            assert_eq!(state.master_dialog_new, snapshot_new);
            assert_eq!(state.master_dialog_confirm, snapshot_confirm);
            assert_eq!(
                master_dialog_error_display(&error_view, &state),
                Some(auth_tr("Use at least 8 characters.").to_owned()),
                "kind {kind:?}"
            );
            assert_eq!(
                cancel_auth_modal_action(&error_view, &state, AuthModal::MasterDialog),
                Some(host_call("close_master_password_dialog", vec![]))
            );
        }
    }

    #[test]
    fn master_dialog_submit_gate_requires_the_matching_projected_kind() {
        let now = Instant::now();
        let view = master_view("change");
        let mut state = AuthDialogsState {
            master_dialog_current: "cur".to_owned(),
            master_dialog_new: "new-password".to_owned(),
            master_dialog_confirm: "new-password".to_owned(),
            ..AuthDialogsState::default()
        };
        // A submit helper for a different kind never emits anything nor pends.
        for wrong in [
            MasterDialogKind::Set,
            MasterDialogKind::Remove,
            MasterDialogKind::Reset,
        ] {
            assert!(
                master_dialog_submit_actions(wrong, &view, &mut state, now, "Ready").is_empty()
            );
        }
        assert!(!state.reset_pending);

        // Hidden / unknown projections never emit.
        let mut hidden = view.clone();
        hidden.master_dialog_visible = false;
        assert!(master_dialog_submit_actions(
            MasterDialogKind::Change,
            &hidden,
            &mut state,
            now,
            "Ready"
        )
        .is_empty());
        assert!(master_dialog_enter_actions(&hidden, &mut state, now, "Ready").is_empty());
        assert!(!state.reset_pending);
        let unknown = master_view("rotate");
        assert!(master_dialog_submit_actions(
            MasterDialogKind::Change,
            &unknown,
            &mut state,
            now,
            "Ready"
        )
        .is_empty());
        assert!(!state.reset_pending);

        // The matching kind works and emits only the three field syncs + the
        // single submit call, in that order.
        let actions =
            master_dialog_submit_actions(MasterDialogKind::Change, &view, &mut state, now, "Ready");
        assert_eq!(actions.len(), 4);
        assert!(actions[..3].iter().all(|action| matches!(
            action,
            ShellAction::HostUiCall { method, .. } if *method == "update_master_password_field"
        )));
        assert_eq!(
            actions.last(),
            Some(&host_call("submit_master_password_dialog", vec![]))
        );
        assert!(state.reset_pending);
    }

    #[test]
    fn master_dialog_backdrop_and_esc_cancel_every_kind_through_guarded_action() {
        let state = AuthDialogsState::default();
        let close = host_call("close_master_password_dialog", vec![]);
        let mut cards = Vec::new();
        let mut scrims = Vec::new();
        let mut primary_buttons = Vec::new();
        for kind in [
            MasterDialogKind::Set,
            MasterDialogKind::Change,
            MasterDialogKind::Remove,
            MasterDialogKind::Reset,
        ] {
            let view = master_view(kind.id());
            assert_eq!(active_auth_modal(&view), Some(AuthModal::MasterDialog));
            // Esc / × / Cancel / backdrop all route through the guarded helper
            // to `close_master_password_dialog` — never the unlock dismiss,
            // never a submit.
            assert_eq!(cancel_auth_action(AuthModal::MasterDialog), close);
            assert_eq!(
                cancel_auth_modal_action(&view, &state, AuthModal::MasterDialog),
                Some(close.clone()),
                "kind {kind:?}"
            );
            assert_ne!(
                cancel_auth_action(AuthModal::MasterDialog),
                submit_master_reset_action()
            );
            assert_ne!(
                cancel_auth_action(AuthModal::MasterDialog),
                cancel_auth_action(AuthModal::MasterUnlock)
            );
            assert_ne!(
                cancel_auth_action(AuthModal::MasterDialog),
                cancel_auth_action(AuthModal::AuthPrompt)
            );
            // A hidden dialog can never be cancelled through this path.
            let mut hidden = view.clone();
            hidden.master_dialog_visible = false;
            assert_eq!(
                cancel_auth_modal_action(&hidden, &state, AuthModal::MasterDialog),
                None
            );
            assert_eq!(master_dialog_kind(&hidden), None);
            // Preserve a separate element id per kind for selectors / aria.
            cards.push(master_dialog_card_id(kind));
            scrims.push(master_dialog_scrim_id(kind));
            primary_buttons.push(master_dialog_primary_button_id(kind));
            assert!(master_dialog_card_id(kind).starts_with("auth-master-"));
            assert!(master_dialog_scrim_id(kind).ends_with("-scrim"));
            assert!(master_dialog_primary_button_id(kind).ends_with("-confirm"));
        }
        cards.sort_unstable();
        cards.dedup();
        assert_eq!(cards.len(), 4, "one card id per kind: {cards:?}");
        scrims.sort_unstable();
        scrims.dedup();
        assert_eq!(scrims.len(), 4, "one scrim id per kind: {scrims:?}");
        primary_buttons.sort_unstable();
        primary_buttons.dedup();
        assert_eq!(
            primary_buttons.len(),
            4,
            "one primary button id per kind: {primary_buttons:?}"
        );
    }

    #[test]
    fn master_dialog_labels_aria_and_warnings_are_chinese_and_accurate() {
        use MasterDialogKind::{Change, Remove, Reset, Set};
        // Titles (localized from the Slint master-password dialog titles).
        assert_eq!(auth_tr(Set.title()), "设置主密码");
        assert_eq!(auth_tr(Change.title()), "更改主密码");
        assert_eq!(auth_tr(Remove.title()), "移除主密码");
        assert_eq!(auth_tr(Reset.title()), "重置主密码？");
        // Primary labels: Set / Change are accent; Remove / Reset are destructive
        // (red) and Enter never confirms them.
        assert_eq!(auth_tr(Set.primary_label()), "设置");
        assert_eq!(auth_tr(Change.primary_label()), "更改");
        assert_eq!(auth_tr(Remove.primary_label()), "移除");
        assert_eq!(auth_tr(Reset.primary_label()), "重置");
        assert_eq!(auth_tr(Set.pending_label()), "正在设置…");
        assert_eq!(auth_tr(Change.pending_label()), "正在更改…");
        assert_eq!(auth_tr(Remove.pending_label()), "正在移除…");
        assert_eq!(auth_tr(Reset.pending_label()), "正在重置…");
        // Accessible primary labels spell out the consequence.
        assert_eq!(auth_tr(Set.primary_aria()), "设置主密码");
        assert_eq!(auth_tr(Change.primary_aria()), "更改主密码");
        assert_eq!(
            auth_tr(Remove.primary_aria()),
            "移除主密码并不再使用它保护已保存的机密"
        );
        assert_eq!(
            auth_tr(Reset.primary_aria()),
            "重置主密码并清除所有已保存的机密"
        );
        // Leads / helper / cancel aria.
        assert_eq!(
            auth_tr("The master password encrypts saved sessions and keys."),
            "主密码用于加密已保存的会话和密钥。"
        );
        assert_eq!(
            auth_tr("Enter your current master password, then choose a new one."),
            "请输入当前主密码，然后设置新的主密码。"
        );
        assert_eq!(
            auth_tr("Enter your current master password to remove the master password."),
            "请输入当前主密码以移除主密码。"
        );
        assert_eq!(auth_tr("At least 8 characters."), "至少需要 8 个字符。");
        assert_eq!(
            auth_tr("If you forget the master password it cannot be recovered."),
            "忘记主密码后将无法恢复。"
        );
        assert_eq!(auth_tr("Cancel and return to Settings"), "取消并返回设置");
        assert_eq!(
            auth_tr("Cancel reset and return to unlock"),
            "取消重置并返回解锁"
        );

        // Remove warning: accurate about what the Host does (data kept,
        // re-encrypted under a locally generated fallback key, no longer
        // protected by the master password, irreversible). It must not claim
        // saved data is deleted (that is Reset).
        assert!(MASTER_REMOVE_WARNING.contains("locally generated fallback key"));
        let remove_warning = auth_tr(MASTER_REMOVE_WARNING);
        assert!(remove_warning.contains("仍会保留"), "{remove_warning}");
        assert!(
            remove_warning.contains("不再受你的主密码保护"),
            "{remove_warning}"
        );
        assert!(remove_warning.contains("备用密钥"), "{remove_warning}");
        assert!(remove_warning.contains("无法撤销"), "{remove_warning}");
        assert!(!remove_warning.contains("删除已保存"), "{remove_warning}");
        // Reset warning is unchanged and still accurate.
        assert_eq!(
            auth_tr(MASTER_RESET_WARNING),
            "重置将清除所有已保存的机密（如密码和口令），并移除主密码；会话、密钥条目和设置仍保留。此操作无法撤销。"
        );
        // Remove and Reset are distinct, clearly worded warnings: Remove keeps
        // the saved data, Reset deletes protected data.
        assert_ne!(
            auth_tr(MASTER_REMOVE_WARNING),
            auth_tr(MASTER_RESET_WARNING)
        );
        assert!(!remove_warning.contains("删除"), "{remove_warning}");
    }

    #[test]
    fn key_path_browse_action_and_enabled_gate() {
        assert_eq!(
            set_auth_prompt_key_path_action(r"C:\keys\gpui_e2e_access"),
            host_call(
                "set_auth_prompt_key_path",
                vec![HostArg::Str(r"C:\keys\gpui_e2e_access".to_owned())]
            )
        );
        // Real native picker required: on Windows Browse is enabled only for the
        // selected Public key method, ssh-agent off, and no pick already running.
        assert_eq!(key_picker::AVAILABLE, cfg!(windows));
        assert_eq!(
            auth_prompt_key_browse_enabled(false, true, false),
            cfg!(windows)
        );
        assert!(!auth_prompt_key_browse_enabled(true, true, false));
        assert!(!auth_prompt_key_browse_enabled(false, false, false));
        assert!(!auth_prompt_key_browse_enabled(false, true, true));
    }

    #[test]
    fn browsed_key_path_is_shown_from_the_host_projection_and_does_not_enable_submit_locally() {
        let mut view = prompt_view(1);
        view.auth_prompt_selected_key_label = r"C:\keys\gpui_e2e_access".to_owned();
        assert_eq!(selected_prompt_method(&view), Some(PromptMethod::PublicKey));
        // The label is the Host's `selected_key_label` (projection fallback to
        // `browsed_key_path`); the local view never invents a path. Submit stays
        // Host-authoritative: a browsed label alone does not enable it.
        assert!(!prompt_primary(&view, &AuthDialogsState::default()).enabled);
        view.auth_prompt_publickey_submit_enabled = true;
        let state = AuthDialogsState {
            prompt_passphrase: "key-pass".to_owned(),
            ..AuthDialogsState::default()
        };
        assert_eq!(
            prompt_submit_actions(&view, &state),
            vec![
                host_call(
                    "update_auth_prompt_passphrase",
                    vec![HostArg::Str("key-pass".to_owned())]
                ),
                host_call("submit_auth_prompt", vec![]),
            ]
        );
    }

    // -----------------------------------------------------------------------
    // Stage F / task-10: Tab / Shift+Tab focus chains + focus-only activation
    // -----------------------------------------------------------------------

    #[test]
    fn password_prompt_tab_chain_skips_disabled_connect_and_defaults_to_the_field() {
        use PasswordPromptFocus::*;
        let state = AuthDialogsState::default();
        assert_eq!(state.password_focus, Password);
        // Forward: Password → Cancel → Connect (skipped while empty) → Password.
        assert_eq!(password_prompt_focus_step(Password, true, false), Cancel);
        assert_eq!(password_prompt_focus_step(Cancel, true, false), Password);
        assert_eq!(password_prompt_focus_step(Password, false, false), Cancel);
        assert_eq!(password_prompt_focus_step(Password, true, true), Cancel);
        assert_eq!(password_prompt_focus_step(Cancel, true, true), Connect);
        assert_eq!(password_prompt_focus_step(Connect, true, true), Password);
        assert_eq!(password_prompt_focus_step(Password, false, true), Connect);
        assert_eq!(password_prompt_focus_step(Connect, false, true), Cancel);
        // Enter / Space only activate the focused stop.
        assert_eq!(
            password_prompt_activation(Password, false),
            PasswordPromptActivation::None
        );
        assert_eq!(
            password_prompt_activation(Password, true),
            PasswordPromptActivation::Submit
        );
        assert_eq!(
            password_prompt_activation(Cancel, false),
            PasswordPromptActivation::Cancel
        );
        assert_eq!(
            password_prompt_activation(Connect, false),
            PasswordPromptActivation::None
        );
        assert_eq!(
            password_prompt_activation(Connect, true),
            PasswordPromptActivation::Submit
        );
        // Hiding the prompt drops a stale button focus back to the field.
        let mut state = AuthDialogsState {
            password_focus: Cancel,
            ..AuthDialogsState::default()
        };
        state.sync(&AuthView::default());
        assert_eq!(state.password_focus, Password);
    }

    #[test]
    fn host_key_tab_chain_defaults_to_cancel_and_only_activates_the_focused_stop() {
        use HostKeyFocus::*;
        let first = host_key_actions(HostKeyKind::FirstTrust);
        let changed = host_key_actions(HostKeyKind::Changed);
        assert_eq!(
            host_key_focus_order(&first),
            vec![Cancel, TrustOnce, TrustSave]
        );
        assert_eq!(
            host_key_focus_order(&changed),
            vec![Cancel, CopyDetails, TrustSave]
        );
        assert_eq!(HostKeyFocus::default(), Cancel);
        // Default focus is the safe action: Enter / Space cancel, never trust.
        assert_eq!(
            host_key_activation(HostKeyFocus::default(), &first),
            HostKeyActivation::Cancel
        );
        assert_eq!(host_key_focus_step(Cancel, true, &first), TrustOnce);
        assert_eq!(host_key_focus_step(TrustOnce, true, &first), TrustSave);
        assert_eq!(host_key_focus_step(TrustSave, true, &first), Cancel);
        assert_eq!(host_key_focus_step(Cancel, false, &first), TrustSave);
        assert_eq!(host_key_focus_step(Cancel, true, &changed), CopyDetails);
        assert_eq!(host_key_focus_step(CopyDetails, true, &changed), TrustSave);
        assert_eq!(host_key_focus_step(TrustSave, true, &changed), Cancel);
        // Only the stop that owns the ring activates; `changed` has no Trust Once.
        assert_eq!(
            host_key_activation(Cancel, &first),
            HostKeyActivation::Cancel
        );
        assert_eq!(
            host_key_activation(TrustOnce, &first),
            HostKeyActivation::TrustOnce
        );
        assert_eq!(
            host_key_activation(TrustSave, &first),
            HostKeyActivation::TrustSave
        );
        assert_eq!(
            host_key_activation(TrustOnce, &changed),
            HostKeyActivation::None
        );
        assert_eq!(
            host_key_activation(CopyDetails, &changed),
            HostKeyActivation::CopyDetails
        );
        assert_eq!(
            host_key_activation(TrustSave, &changed),
            HostKeyActivation::TrustSave
        );
        let mut state = AuthDialogsState {
            host_key_focus: TrustSave,
            ..AuthDialogsState::default()
        };
        state.sync(&AuthView::default());
        assert_eq!(state.host_key_focus, Cancel);
    }

    #[test]
    fn master_unlock_tab_chain_reaches_every_button_and_defaults_to_the_field() {
        use MasterUnlockFocus::*;
        assert_eq!(MasterUnlockFocus::default(), Field);
        let mut focus = Field;
        let mut seen = vec![focus];
        for _ in 0..3 {
            focus = master_unlock_focus_step(focus, true);
            seen.push(focus);
        }
        assert_eq!(seen, vec![Field, Forgot, Quit, Unlock]);
        assert_eq!(master_unlock_focus_step(Unlock, true), Field);
        assert_eq!(master_unlock_focus_step(Field, false), Unlock);
        assert_eq!(
            master_unlock_activation(Field),
            MasterUnlockActivation::Submit
        );
        assert_eq!(
            master_unlock_activation(Forgot),
            MasterUnlockActivation::Forgot
        );
        assert_eq!(master_unlock_activation(Quit), MasterUnlockActivation::Quit);
        assert_eq!(
            master_unlock_activation(Unlock),
            MasterUnlockActivation::Submit
        );
        let mut state = AuthDialogsState {
            master_unlock_focus: Unlock,
            ..AuthDialogsState::default()
        };
        state.sync(&AuthView::default());
        assert_eq!(state.master_unlock_focus, Field);
    }

    #[test]
    fn master_dialog_tab_chain_reaches_both_buttons_and_reset_starts_on_cancel() {
        use MasterDialogStop::{Cancel, Field as StopField, Primary};
        for (kind, fields) in [
            (
                MasterDialogKind::Set,
                vec![MasterDialogField::New, MasterDialogField::Confirm],
            ),
            (
                MasterDialogKind::Change,
                vec![
                    MasterDialogField::Current,
                    MasterDialogField::New,
                    MasterDialogField::Confirm,
                ],
            ),
            (MasterDialogKind::Remove, vec![MasterDialogField::Current]),
            (MasterDialogKind::Reset, vec![]),
        ] {
            let mut expected: Vec<MasterDialogStop> =
                fields.iter().copied().map(StopField).collect::<Vec<_>>();
            expected.push(Cancel);
            expected.push(Primary);
            assert_eq!(master_dialog_tab_stops(kind), expected);
            // Walking forward once per stop covers the whole chain and wraps.
            let first = match fields.first() {
                Some(field) => StopField(*field),
                None => Cancel,
            };
            let mut current = first;
            for _ in 0..expected.len() {
                let (field, button) = match current {
                    StopField(field) => (field, None),
                    Cancel => (MasterDialogField::Current, Some(MasterDialogButton::Cancel)),
                    Primary => (
                        MasterDialogField::Current,
                        Some(MasterDialogButton::Primary),
                    ),
                };
                current = master_dialog_tab_step(kind, field, button, true);
            }
            assert_eq!(current, first, "the chain wraps back to its first stop");
        }
        // Remove: field → Cancel → red Remove button, and Shift+Tab comes back.
        assert_eq!(
            master_dialog_tab_step(
                MasterDialogKind::Remove,
                MasterDialogField::Current,
                None,
                true
            ),
            Cancel
        );
        assert_eq!(
            master_dialog_tab_step(
                MasterDialogKind::Remove,
                MasterDialogField::Current,
                Some(MasterDialogButton::Cancel),
                true
            ),
            Primary
        );
        assert_eq!(
            master_dialog_tab_step(
                MasterDialogKind::Remove,
                MasterDialogField::Current,
                Some(MasterDialogButton::Primary),
                false
            ),
            Cancel
        );
        // Reset has no fields: opening it puts the ring on the safe Cancel
        // button; only an explicit Tab reaches the destructive Primary.
        let mut state = AuthDialogsState::default();
        state.sync(&reset_view());
        assert_eq!(state.master_dialog_button, Some(MasterDialogButton::Cancel));
        assert_eq!(
            master_dialog_tab_step(
                MasterDialogKind::Reset,
                MasterDialogField::Current,
                state.master_dialog_button,
                true
            ),
            Primary
        );
        assert_eq!(
            master_dialog_tab_step(
                MasterDialogKind::Reset,
                MasterDialogField::Current,
                Some(MasterDialogButton::Primary),
                true
            ),
            Cancel
        );
        // A kind with fields starts on its first field, not on a button.
        state.sync(&master_view("remove"));
        assert_eq!(state.master_dialog_button, None);
        assert_eq!(state.master_dialog_focus, MasterDialogField::Current);
    }

    #[test]
    fn auth_prompt_tab_chain_covers_methods_body_footer_and_skips_disabled_primary() {
        use AuthPromptStop::*;
        let mut view = prompt_view(0);
        view.auth_prompt_publickey_visible = false;
        view.auth_prompt_keyboard_visible = false;
        let mut state = AuthDialogsState::default();
        state.sync(&view);
        // Single method, empty password: no chooser, primary disabled.
        let scope = auth_prompt_tab_scope(&view, &state);
        assert!(scope.methods.is_empty());
        assert_eq!(auth_prompt_tab_stops(&scope), vec![Field, Remember, Cancel]);
        assert_eq!(auth_prompt_effective_stop(&view, &state), Field);
        assert_eq!(auth_prompt_focus_step(&view, &state, true), Remember);
        state.prompt_stop = Remember;
        assert_eq!(auth_prompt_focus_step(&view, &state, true), Cancel);
        state.prompt_stop = Cancel;
        assert_eq!(auth_prompt_focus_step(&view, &state, true), Field);
        assert_eq!(auth_prompt_focus_step(&view, &state, false), Remember);
        // Typing enables Connect: it joins the chain right after Cancel.
        state.prompt_password = "pw".to_owned();
        let scope = auth_prompt_tab_scope(&view, &state);
        assert_eq!(
            auth_prompt_tab_stops(&scope),
            vec![Field, Remember, Cancel, Primary]
        );
        state.prompt_stop = Cancel;
        assert_eq!(auth_prompt_focus_step(&view, &state, true), Primary);
        state.prompt_stop = Primary;
        assert_eq!(auth_prompt_focus_step(&view, &state, true), Field);
        // Enter / Space only activate the focused stop.
        assert_eq!(
            auth_prompt_activation(&view, &state, Field),
            AuthPromptActivation::Submit
        );
        assert_eq!(
            auth_prompt_activation(&view, &state, Remember),
            AuthPromptActivation::ToggleRemember
        );
        assert_eq!(
            auth_prompt_activation(&view, &state, Cancel),
            AuthPromptActivation::Cancel
        );
        assert_eq!(
            auth_prompt_activation(&view, &state, Primary),
            AuthPromptActivation::Submit
        );
        state.prompt_password.clear();
        assert_eq!(
            auth_prompt_activation(&view, &state, Primary),
            AuthPromptActivation::None
        );
        // A stale Remember stop after the Host switches to Public key falls
        // back to that method's field (sync still clears the legacy flag).
        state.prompt_stop = Remember;
        state.prompt_remember_focus = true;
        view.auth_prompt_password_visible = false;
        view.auth_prompt_publickey_visible = true;
        view.auth_prompt_selected_method = 1;
        state.sync(&view);
        assert!(!state.prompt_remember_focus);
        assert_eq!(auth_prompt_effective_stop(&view, &state), Field);
        // Public key: key rows → Browse → passphrase → ssh-agent → Cancel.
        view.auth_prompt_key_options = vec![
            AuthKeyOption {
                id: "key-a".to_owned(),
                label: "key-a".to_owned(),
                detail: "ed25519".to_owned(),
            },
            AuthKeyOption {
                id: "key-b".to_owned(),
                label: "key-b".to_owned(),
                detail: "rsa".to_owned(),
            },
        ];
        state.prompt_stop = Field;
        let scope = auth_prompt_tab_scope(&view, &state);
        let stops = auth_prompt_tab_stops(&scope);
        assert_eq!(stops.first(), Some(&Key(0)));
        assert_eq!(
            stops.last().copied(),
            Some(if scope.primary_enabled {
                Primary
            } else {
                Cancel
            })
        );
        assert_eq!(
            auth_prompt_activation(&view, &state, Key(1)),
            AuthPromptActivation::SelectKey(1)
        );
        assert_eq!(
            auth_prompt_activation(&view, &state, Agent),
            AuthPromptActivation::ToggleAgent
        );
        // ssh-agent on: key rows / Browse / passphrase are disabled and skipped.
        view.auth_prompt_use_agent = true;
        state.prompt_stop = Field;
        let scope = auth_prompt_tab_scope(&view, &state);
        let stops = auth_prompt_tab_stops(&scope);
        assert!(!stops
            .iter()
            .any(|stop| matches!(stop, Key(_) | Browse | Field)));
        assert!(stops.contains(&Agent));
    }

    #[test]
    fn auth_prompt_tab_chain_reaches_method_chooser_and_keyboard_answers() {
        use AuthPromptStop::*;
        // All three methods visible → the chooser segments are Tab stops first.
        let mut view = prompt_view(2);
        view.auth_prompt_challenge_prompts = vec![
            AuthPromptQuestion {
                text: "OTP:".to_owned(),
                echo: true,
                answer: String::new(),
            },
            AuthPromptQuestion {
                text: "PIN:".to_owned(),
                echo: false,
                answer: String::new(),
            },
        ];
        view.auth_prompt_keyboard_submit_enabled = true;
        let state = AuthDialogsState::default();
        let scope = auth_prompt_tab_scope(&view, &state);
        assert_eq!(
            auth_prompt_tab_stops(&scope),
            vec![
                Method(0),
                Method(1),
                Method(2),
                Answer(0),
                Answer(1),
                Cancel,
                Primary
            ]
        );
        // Default body stop is the first focused answer; Tab walks answers,
        // then the footer, then wraps through the chooser.
        assert_eq!(auth_prompt_effective_stop(&view, &state), Answer(0));
        assert_eq!(auth_prompt_focus_step(&view, &state, true), Answer(1));
        let mut state = state;
        state.prompt_stop = Answer(1);
        assert_eq!(auth_prompt_focus_step(&view, &state, true), Cancel);
        state.prompt_stop = Cancel;
        assert_eq!(auth_prompt_focus_step(&view, &state, true), Primary);
        state.prompt_stop = Primary;
        assert_eq!(auth_prompt_focus_step(&view, &state, true), Method(0));
        state.prompt_stop = Method(0);
        assert_eq!(auth_prompt_focus_step(&view, &state, false), Primary);
        // The chooser segments and answers each activate only themselves.
        assert_eq!(
            auth_prompt_activation(&view, &state, Method(1)),
            AuthPromptActivation::SelectMethod(1)
        );
        assert_eq!(
            auth_prompt_activation(&view, &state, Answer(1)),
            AuthPromptActivation::Submit
        );
        assert_eq!(
            auth_prompt_activation(&view, &state, Primary),
            AuthPromptActivation::Submit
        );
    }
}

/// Stage E / E10d: shared single-line [`text_edit`] caret / selection model in
/// the Auth dialogs (password prompt, master unlock, master-password dialog
/// current / new / confirm, multi-method prompt password / passphrase / keyboard
/// answers). Masked fields keep bullets + masked aria and never copy / cut
/// their clear text to the clipboard; only plaintext (`echo == true`) keyboard
/// answers may be copied / cut. The key path is Host-projected read-only (not
/// an editable field).
#[cfg(test)]
mod text_edit_model_tests {
    use super::*;

    #[test]
    fn auth_prompt_fields_use_shared_caret_and_mask_copy_cut() {
        // --- Password method: masked, caret editing in the middle -------------
        let mut state = AuthDialogsState::default();
        let method = Some(PromptMethod::Password);
        assert_eq!(
            prompt_append_text(&mut state, method, 0, false, "hunter2"),
            Some(PromptEdit::Password)
        );
        assert_eq!(state.prompt_password, "hunter2");
        assert_eq!(state.prompt_password_caret, Caret::at(7));
        assert!(prompt_move_caret(
            &mut state,
            method,
            0,
            false,
            Motion::Home,
            false
        ));
        assert_eq!(
            prompt_append_text(&mut state, method, 0, false, "my "),
            Some(PromptEdit::Password)
        );
        assert_eq!(state.prompt_password, "my hunter2");
        assert_eq!(state.prompt_password_caret, Caret::at(3));
        // Shift+End selects "hunter2" from the caret; masked copy / cut are
        // strict no-ops and never expose the clear text.
        assert!(prompt_move_caret(
            &mut state,
            method,
            0,
            false,
            Motion::End,
            true
        ));
        assert_eq!(
            prompt_copy_selection(&state, method, 0, false),
            None,
            "masked password copy must be disabled"
        );
        assert_eq!(
            prompt_cut_selection(&mut state, method, 0, false),
            None,
            "masked password cut must be disabled"
        );
        assert_eq!(state.prompt_password, "my hunter2");
        // Typing replaces the selection at the caret.
        assert_eq!(
            prompt_append_text(&mut state, method, 0, false, "密码"),
            Some(PromptEdit::Password)
        );
        assert_eq!(state.prompt_password, "my 密码");
        assert_eq!(state.prompt_password_caret, Caret::at(5));
        // Control characters are still filtered at the caret.
        assert_eq!(
            prompt_append_text(&mut state, method, 0, false, "\r\n\t"),
            None
        );
        assert_eq!(state.prompt_password, "my 密码");
        // Ctrl+A then Backspace clears the whole buffer in one edit.
        assert!(prompt_select_all(&mut state, method, 0, false));
        assert_eq!(
            prompt_backspace_text(&mut state, method, 0, false),
            Some(PromptEdit::Password)
        );
        assert_eq!(state.prompt_password, "");
        assert_eq!(state.prompt_password_caret, Caret::at(0));
        assert_eq!(prompt_backspace_text(&mut state, method, 0, false), None);
        // Word jump + Delete forward + insert at the caret.
        assert_eq!(
            prompt_append_text(&mut state, method, 0, false, "alpha beta"),
            Some(PromptEdit::Password)
        );
        assert!(prompt_move_caret(
            &mut state,
            method,
            0,
            false,
            Motion::WordLeft,
            false
        ));
        assert_eq!(state.prompt_password_caret, Caret::at(6));
        assert_eq!(
            prompt_delete_text(&mut state, method, 0, false),
            Some(PromptEdit::Password)
        );
        assert_eq!(state.prompt_password, "alpha eta");
        assert_eq!(state.prompt_password_caret, Caret::at(6));
        assert_eq!(
            prompt_append_text(&mut state, method, 0, false, "b"),
            Some(PromptEdit::Password)
        );
        assert_eq!(state.prompt_password, "alpha beta");
        // Home then Delete removes the first character.
        assert!(prompt_move_caret(
            &mut state,
            method,
            0,
            false,
            Motion::Home,
            false
        ));
        assert_eq!(
            prompt_delete_text(&mut state, method, 0, false),
            Some(PromptEdit::Password)
        );
        assert_eq!(state.prompt_password, "lpha beta");
        assert_eq!(state.prompt_password_caret, Caret::at(0));

        // --- Public key passphrase: masked; disabled while ssh-agent is on ---
        let key_method = Some(PromptMethod::PublicKey);
        assert_eq!(
            prompt_append_text(&mut state, key_method, 0, false, "pp"),
            Some(PromptEdit::Passphrase)
        );
        assert_eq!(state.prompt_passphrase, "pp");
        assert_eq!(state.prompt_passphrase_caret, Caret::at(2));
        assert_eq!(prompt_copy_selection(&state, key_method, 0, false), None);
        assert_eq!(prompt_cut_selection(&mut state, key_method, 0, false), None);
        let snapshot = state.prompt_passphrase.clone();
        assert_eq!(
            prompt_append_text(&mut state, key_method, 0, true, "x"),
            None
        );
        assert_eq!(prompt_backspace_text(&mut state, key_method, 0, true), None);
        assert_eq!(prompt_delete_text(&mut state, key_method, 0, true), None);
        assert!(!prompt_move_caret(
            &mut state,
            key_method,
            0,
            true,
            Motion::Left,
            false
        ));
        assert!(!prompt_select_all(&mut state, key_method, 0, true));
        assert_eq!(state.prompt_passphrase, snapshot);
        assert_eq!(state.prompt_passphrase_caret, Caret::at(2));

        // --- Keyboard-interactive: masked answers never copy / cut; plaintext
        // (`echo == true`) answers do -----------------------------------------
        let mut answers = AuthDialogsState::default();
        answers.prompt_answers = vec!["otp".to_owned(), "code".to_owned()];
        let keyboard = Some(PromptMethod::KeyboardInteractive);
        assert_eq!(
            prompt_append_text(&mut answers, keyboard, 0, false, "!"),
            Some(PromptEdit::Answer(0))
        );
        assert_eq!(answers.prompt_answers[0], "otp!");
        assert_eq!(answers.prompt_answer_caret(0, "otp!"), Caret::at(4));
        // The untouched second answer's caret is lazily seeded at its end.
        assert_eq!(answers.prompt_answer_caret(1, "code"), Caret::at(4));
        // echo == false (answer 0): copy / cut are strict no-ops.
        assert_eq!(prompt_copy_selection(&answers, keyboard, 0, false), None);
        assert_eq!(prompt_cut_selection(&mut answers, keyboard, 0, false), None);
        assert_eq!(answers.prompt_answers[0], "otp!");
        // echo == true (answer 1): selection copy / cut return the plaintext.
        assert!(prompt_move_caret(
            &mut answers,
            keyboard,
            1,
            false,
            Motion::Home,
            false
        ));
        assert!(prompt_move_caret(
            &mut answers,
            keyboard,
            1,
            false,
            Motion::End,
            true
        ));
        assert_eq!(
            prompt_copy_selection(&answers, keyboard, 1, true).as_deref(),
            Some("code")
        );
        let (edit, cut) =
            prompt_cut_selection(&mut answers, keyboard, 1, true).expect("cut plaintext answer");
        assert_eq!(edit, PromptEdit::Answer(1));
        assert_eq!(cut, "code");
        assert_eq!(answers.prompt_answers[1], "");
        assert_eq!(answers.prompt_answer_caret(1, ""), Caret::at(0));
        // Focus clamps to the last answer: typing into the now-empty answer 1,
        // then Ctrl+A + typing replaces it; the masked answer 0 is untouched.
        assert_eq!(
            prompt_append_text(&mut answers, keyboard, 99, false, "new"),
            Some(PromptEdit::Answer(1))
        );
        assert_eq!(answers.prompt_answers[1], "new");
        assert_eq!(answers.prompt_answer_caret(1, "new"), Caret::at(3));
        assert!(prompt_select_all(&mut answers, keyboard, 99, false));
        assert_eq!(
            prompt_append_text(&mut answers, keyboard, 99, false, "z"),
            Some(PromptEdit::Answer(1))
        );
        assert_eq!(answers.prompt_answers[1], "z");
        assert_eq!(answers.prompt_answers[0], "otp!");
    }

    #[test]
    fn auth_master_dialog_fields_caret_is_per_field_masked_and_pending_guarded() {
        let mut state = AuthDialogsState::default();
        let kind = MasterDialogKind::Change;
        assert_eq!(
            state.append_master_dialog_text(kind, "old"),
            Some((MasterDialogField::Current, "old".to_owned()))
        );
        assert_eq!(
            state.master_dialog_caret(MasterDialogField::Current),
            Caret::at(3)
        );
        state.master_dialog_focus = MasterDialogField::New;
        assert_eq!(
            state.append_master_dialog_text(kind, "new1"),
            Some((MasterDialogField::New, "new1".to_owned()))
        );
        state.master_dialog_focus = MasterDialogField::Confirm;
        assert_eq!(
            state.append_master_dialog_text(kind, "new1"),
            Some((MasterDialogField::Confirm, "new1".to_owned()))
        );
        // Each field keeps its own caret: edit Current at Home without touching
        // New / Confirm.
        state.master_dialog_focus = MasterDialogField::Current;
        assert!(state.move_master_dialog_caret(kind, Motion::Home, false));
        assert_eq!(
            state.append_master_dialog_text(kind, "X"),
            Some((MasterDialogField::Current, "Xold".to_owned()))
        );
        assert_eq!(
            state.master_dialog_caret(MasterDialogField::Current),
            Caret::at(1)
        );
        assert_eq!(state.master_dialog_text(MasterDialogField::New), "new1");
        assert_eq!(
            state.master_dialog_caret(MasterDialogField::New),
            Caret::at(4)
        );
        assert_eq!(state.master_dialog_text(MasterDialogField::Confirm), "new1");
        assert_eq!(
            state.master_dialog_caret(MasterDialogField::Confirm),
            Caret::at(4)
        );
        // Delete forward / Backspace / select-all on the focused masked field.
        // Caret sits after the inserted "X" (before the "o"): Delete removes
        // the "o" at the caret, not a trailing character.
        assert_eq!(
            state.delete_master_dialog_text(kind),
            Some((MasterDialogField::Current, "Xld".to_owned()))
        );
        assert_eq!(
            state.master_dialog_caret(MasterDialogField::Current),
            Caret::at(1)
        );
        assert!(state.move_master_dialog_caret(kind, Motion::End, false));
        assert_eq!(
            state.master_dialog_caret(MasterDialogField::Current),
            Caret::at(3)
        );
        assert!(state.move_master_dialog_caret(kind, Motion::Home, false));
        assert!(state.select_all_master_dialog(kind));
        assert_eq!(
            state.backspace_master_dialog_text(kind),
            Some((MasterDialogField::Current, String::new()))
        );
        assert_eq!(
            state.master_dialog_caret(MasterDialogField::Current),
            Caret::at(0)
        );
        assert_eq!(state.backspace_master_dialog_text(kind), None);
        assert_eq!(state.delete_master_dialog_text(kind), None);
        // Control characters are filtered at the caret.
        assert_eq!(state.append_master_dialog_text(kind, "\r\n"), None);
        assert_eq!(
            state.append_master_dialog_text(kind, "ab"),
            Some((MasterDialogField::Current, "ab".to_owned()))
        );
        // Word jumps: "ab cd" -> WordLeft lands at "cd".
        state.master_dialog_focus = MasterDialogField::New;
        assert!(state.select_all_master_dialog(kind));
        assert_eq!(
            state.append_master_dialog_text(kind, "ab cd"),
            Some((MasterDialogField::New, "ab cd".to_owned()))
        );
        assert!(state.move_master_dialog_caret(kind, Motion::WordLeft, false));
        assert_eq!(
            state.master_dialog_caret(MasterDialogField::New),
            Caret::at(3)
        );
        assert_eq!(
            state.append_master_dialog_text(kind, "X"),
            Some((MasterDialogField::New, "ab Xcd".to_owned()))
        );
        // Pending guard: every edit / motion / selection is inert.
        state.reset_pending = true;
        state.master_dialog_focus = MasterDialogField::Current;
        assert_eq!(state.append_master_dialog_text(kind, "z"), None);
        assert_eq!(state.backspace_master_dialog_text(kind), None);
        assert_eq!(state.delete_master_dialog_text(kind), None);
        assert!(!state.move_master_dialog_caret(kind, Motion::Left, false));
        assert!(!state.select_all_master_dialog(kind));
        assert_eq!(state.master_dialog_text(MasterDialogField::Current), "ab");
        state.reset_pending = false;
        // Reset has no editable fields; every operation is a no-op.
        let reset = MasterDialogKind::Reset;
        assert_eq!(state.append_master_dialog_text(reset, "z"), None);
        assert_eq!(state.backspace_master_dialog_text(reset), None);
        assert_eq!(state.delete_master_dialog_text(reset), None);
        assert!(!state.move_master_dialog_caret(reset, Motion::Left, false));
        assert!(!state.select_all_master_dialog(reset));
        // Debug never prints any master-password buffer.
        let debug = format!("{state:?}");
        assert!(!debug.contains("old"));
        assert!(!debug.contains("new1"));
        assert!(!debug.contains("ab"));
        // Clearing the dialog fields drops every buffer and caret.
        state.clear_master_dialog_fields();
        assert_eq!(state.master_dialog_text(MasterDialogField::New), "");
        assert_eq!(
            state.master_dialog_caret(MasterDialogField::New),
            Caret::default()
        );
        assert_eq!(
            state.master_dialog_caret(MasterDialogField::Confirm),
            Caret::default()
        );
        assert_eq!(
            state.master_dialog_caret(MasterDialogField::Current),
            Caret::default()
        );
    }

    #[test]
    fn auth_sync_clears_and_seeds_carets_and_respects_stale_prompt_echo() {
        // --- Password prompt / master unlock: hidden clears buffer + caret ----
        let mut state = AuthDialogsState::default();
        state.password_input = "typed".to_owned();
        state.password_input_caret = Caret::at(2);
        state.master_input = "master".to_owned();
        state.master_input_caret = Caret::at(1);
        let visible = AuthView {
            password_prompt_visible: true,
            master_unlock_visible: true,
            ..AuthView::default()
        };
        state.sync(&visible);
        assert_eq!(state.password_input, "typed");
        assert_eq!(state.password_input_caret, Caret::at(2));
        assert_eq!(state.master_input, "master");
        assert_eq!(state.master_input_caret, Caret::at(1));
        state.sync(&AuthView::default());
        assert_eq!(state.password_input, "");
        assert_eq!(state.password_input_caret, Caret::default());
        assert_eq!(state.master_input, "");
        assert_eq!(state.master_input_caret, Caret::default());

        // --- Auth prompt: Host-seeded drafts get caret-at-end -----------------
        let prompt = AuthView {
            auth_prompt_visible: true,
            auth_prompt_host_text: "alice@example.com:22".to_owned(),
            auth_prompt_selected_method: 2,
            auth_prompt_password_visible: true,
            auth_prompt_publickey_visible: true,
            auth_prompt_keyboard_visible: true,
            auth_prompt_password_text: "seed-pw".to_owned(),
            auth_prompt_passphrase_text: "key-pp".to_owned(),
            auth_prompt_challenge_round: 1,
            auth_prompt_challenge_round_total: 2,
            auth_prompt_keyboard_final_round: false,
            auth_prompt_challenge_prompts: vec![
                AuthPromptQuestion {
                    text: "OTP:".to_owned(),
                    echo: false,
                    answer: "123".to_owned(),
                },
                AuthPromptQuestion {
                    text: "Code:".to_owned(),
                    echo: true,
                    answer: "abc".to_owned(),
                },
            ],
            ..AuthView::default()
        };
        state.sync(&prompt);
        assert_eq!(state.prompt_password, "seed-pw");
        assert_eq!(state.prompt_password_caret, Caret::at(7));
        assert_eq!(state.prompt_passphrase, "key-pp");
        assert_eq!(state.prompt_passphrase_caret, Caret::at(6));
        assert_eq!(
            state.prompt_answers,
            vec!["123".to_owned(), "abc".to_owned()]
        );
        assert_eq!(state.prompt_answer_carets, vec![Caret::at(3), Caret::at(3)]);
        // Local edit at the caret; then a stale Host echo of the old answers
        // with the same round identity keeps the local answers and carets.
        assert_eq!(
            prompt_append_text(
                &mut state,
                Some(PromptMethod::KeyboardInteractive),
                0,
                false,
                "4"
            ),
            Some(PromptEdit::Answer(0))
        );
        assert_eq!(state.prompt_answers[0], "1234");
        assert_eq!(state.prompt_answer_caret(0, "1234"), Caret::at(4));
        state.sync(&prompt);
        assert_eq!(state.prompt_answers[0], "1234");
        assert_eq!(state.prompt_answer_carets[0], Caret::at(4));
        // Same visible prompt: password / passphrase buffers and carets stay.
        assert_eq!(state.prompt_password_caret, Caret::at(7));
        assert_eq!(state.prompt_passphrase_caret, Caret::at(6));
        // A new round re-seeds answers and their carets at the end.
        let next_round = AuthView {
            auth_prompt_challenge_round: 2,
            auth_prompt_keyboard_final_round: true,
            auth_prompt_challenge_prompts: vec![
                AuthPromptQuestion {
                    text: "OTP:".to_owned(),
                    echo: false,
                    answer: "9999".to_owned(),
                },
                AuthPromptQuestion {
                    text: "Code:".to_owned(),
                    echo: true,
                    answer: "zz".to_owned(),
                },
            ],
            ..prompt.clone()
        };
        state.sync(&next_round);
        assert_eq!(
            state.prompt_answers,
            vec!["9999".to_owned(), "zz".to_owned()]
        );
        assert_eq!(state.prompt_answer_carets, vec![Caret::at(4), Caret::at(2)]);
        // A different prompt identity clears every prompt buffer and caret.
        assert_eq!(
            prompt_append_text(&mut state, Some(PromptMethod::Password), 0, false, "x"),
            Some(PromptEdit::Password)
        );
        let other_target = AuthView {
            auth_prompt_host_text: "bob@example.com:22".to_owned(),
            auth_prompt_password_text: String::new(),
            auth_prompt_passphrase_text: String::new(),
            ..next_round.clone()
        };
        state.sync(&other_target);
        assert_eq!(state.prompt_password, "");
        assert_eq!(state.prompt_password_caret, Caret::default());
        assert_eq!(state.prompt_passphrase, "");
        assert_eq!(state.prompt_passphrase_caret, Caret::default());
        // Hidden prompt clears everything, including the keyboard carets.
        state.sync(&AuthView::default());
        assert_eq!(state.prompt_answers, Vec::<String>::new());
        assert_eq!(state.prompt_answer_carets, Vec::<Caret>::new());
        assert_eq!(state.prompt_password_caret, Caret::default());

        // --- Master dialog: kind switch / hide clears caret state -------------
        let change = AuthView {
            master_dialog_visible: true,
            master_dialog_kind_text: "change".to_owned(),
            master_dialog_current_visible: true,
            master_dialog_new_visible: true,
            ..AuthView::default()
        };
        state.sync(&change);
        assert_eq!(state.master_dialog_focus, MasterDialogField::Current);
        assert_eq!(
            state.append_master_dialog_text(MasterDialogKind::Change, "old"),
            Some((MasterDialogField::Current, "old".to_owned()))
        );
        assert_eq!(
            state.master_dialog_caret(MasterDialogField::Current),
            Caret::at(3)
        );
        // Same kind: typed buffer + caret are kept across projections.
        state.sync(&change);
        assert_eq!(state.master_dialog_text(MasterDialogField::Current), "old");
        assert_eq!(
            state.master_dialog_caret(MasterDialogField::Current),
            Caret::at(3)
        );
        // Switching kind clears the old buffers and carets and focuses the new
        // kind's first field.
        let remove = AuthView {
            master_dialog_visible: true,
            master_dialog_kind_text: "remove".to_owned(),
            master_dialog_current_visible: true,
            ..AuthView::default()
        };
        state.sync(&remove);
        assert_eq!(state.master_dialog_text(MasterDialogField::Current), "");
        assert_eq!(
            state.master_dialog_caret(MasterDialogField::Current),
            Caret::default()
        );
        assert_eq!(
            state.master_dialog_caret(MasterDialogField::New),
            Caret::default()
        );
        assert_eq!(state.master_dialog_focus, MasterDialogField::Current);
        let kind = MasterDialogKind::Remove;
        assert_eq!(
            state.append_master_dialog_text(kind, "cur"),
            Some((MasterDialogField::Current, "cur".to_owned()))
        );
        assert_eq!(
            state.master_dialog_caret(MasterDialogField::Current),
            Caret::at(3)
        );
        // Hiding the dialog clears everything.
        state.sync(&AuthView::default());
        assert_eq!(state.master_dialog_text(MasterDialogField::Current), "");
        assert_eq!(
            state.master_dialog_caret(MasterDialogField::Current),
            Caret::default()
        );
    }
}

#[cfg(test)]
mod i18n_audit_tests {
    use super::*;
    use crate::view::i18n::set_active_language;
    use crate::view::language::Language;

    fn prompt_view(changed: bool) -> AuthView {
        let mut view = AuthView::default();
        view.host_key_prompt_mode_text = if changed { "changed" } else { "first-trust" }.to_owned();
        view.host_key_prompt_target_text = "alice@example.com:22".to_owned();
        view.host_key_prompt_known_hosts_path_text =
            "C:\\Users\\me\\.yshell\\known_hosts.toml".to_owned();
        view.host_key_prompt_algorithm_text = "ssh-ed25519".to_owned();
        view.host_key_prompt_fingerprint_text = "SHA256:presented".to_owned();
        view.host_key_prompt_expected_algorithm_text = "ssh-ed25519".to_owned();
        view.host_key_prompt_expected_fingerprint_text = "SHA256:expected".to_owned();
        view.host_key_prompt_text = if changed {
            "Host key changed for alice@example.com:22. ...".to_owned()
        } else {
            "First-time host key for alice@example.com:22. ...".to_owned()
        };
        view
    }

    #[test]
    fn host_key_prompt_body_localizes_in_zh_and_stays_host_text_in_en() {
        set_active_language(Language::ZhCn);
        assert_eq!(
            host_key_prompt_display(&prompt_view(false)),
            "alice@example.com:22 的首次主机密钥。\n已知主机：C:\\Users\\me\\.yshell\\known_hosts.toml\n指纹：ssh-ed25519 SHA256:presented\n请选择“仅信任一次”或“信任并保存”。"
        );
        assert_eq!(
            host_key_prompt_display(&prompt_view(true)),
            "alice@example.com:22 的主机密钥已更改。\n已知主机：C:\\Users\\me\\.yshell\\known_hosts.toml\n预期：ssh-ed25519 SHA256:expected\n实际呈现：ssh-ed25519 SHA256:presented\n请选择“仅信任一次”或“替换并信任”。"
        );
        assert!(host_key_copy_details_text_tr(&prompt_view(false))
            .contains("请选择“仅信任一次”或“信任并保存”。"));

        set_active_language(Language::EnUs);
        let view = prompt_view(false);
        assert_eq!(
            host_key_prompt_display(&view),
            "First-time host key for alice@example.com:22. ..."
        );
        assert!(host_key_copy_details_text_tr(&view)
            .contains("First-time host key for alice@example.com:22. ..."));
        set_active_language(Language::ZhCn);
    }
}

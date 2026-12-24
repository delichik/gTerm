//! Host-driven **Proxies** manager modal (Phase 14 / NET-1).
//!
//! A GPUI-native v2 in-shell card replacing the former Slint
//! `proxies_window` + `proxy_editor_window` tool windows. Everything shown is
//! a 1:1 mirror of the wire projection's `proxies_*` fields and the Host
//! [`yshell_gpui_wire::projection::ProxyRowData`] rows.
//!
//! ## Host ownership
//!
//! * Visibility is Host-owned: `proxies_modal_visible` gates rendering, the
//!   root key handler and the terminal IME / paste / scroll gates. The Host
//!   projects rows/editor drafts even while hidden.
//! * The view never patches rows, selection, status or editor drafts
//!   optimistically. Every control dispatches one `ui_call` from the Host
//!   dispatch table (`crates/yshell-app/src/host/runtime_dispatch.rs` /
//!   `dialog_dispatch.rs`):
//!   `open_proxies_manager`, `close_proxies_manager`, `select_proxy([index])`
//!   (JSON integer), `start_new_proxy`, `begin_edit_proxy`,
//!   `update_proxy_editor_name/host/port/username/password([text])`,
//!   `select_proxy_editor_protocol([index])` (JSON integer),
//!   `toggle_proxy_editor_dns`, `save_proxy_editor`, `cancel_proxy_editor`,
//!   `test_selected_proxy`, `request_proxy_remove`-equivalent (see below),
//!   `set_referencing_sessions_to_no_proxy`, `confirm_proxy_remove`,
//!   `cancel_proxy_remove`, `dismiss_proxy_remove_warning`.
//! * **Duplicate / Remove transport note:** the Host dispatch tables do not
//!   expose `duplicate_selected_proxy` / `request_proxy_remove` directly. The
//!   available Host methods are the row-menu pair: `prepare_proxy_context_menu`
//!   (selects the row and records the sticky menu target, argument = selected
//!   row index as JSON integer) followed by `duplicate_proxy_from_menu` or
//!   `remove_proxy_from_menu`, which invoke those same runtime methods for the
//!   prepared target. The view therefore emits **exactly two calls in order**
//!   (`prepare_proxy_context_menu([selected_index])` → `duplicate_proxy_from_menu`
//!   or `remove_proxy_from_menu`) under one pending guard. No Host change is
//!   needed; the selection index is asserted against the real Host rows before
//!   dispatch. If direct dispatch entries are added later, swap the pair in
//!   [`duplicate_proxy_context_actions`] / [`request_proxy_remove_context_actions`].
//! * **Remove confirmation is Host-projected** (`proxies_remove_confirm_visible`
//!   / `proxies_remove_blocked` / `proxies_referencing_text`), not a local
//!   confirmation. `request_proxy_remove` on an unreferenced profile sets
//!   `remove_confirm_visible`; on a referenced profile the Host sets
//!   `remove_blocked` and leaves `remove_confirm_visible` false. The overlay
//!   therefore renders the blocked card (referencing sessions +
//!   `将引用会话改为不使用代理` → `set_referencing_sessions_to_no_proxy`, Cancel /
//!   × / Esc / backdrop → `dismiss_proxy_remove_warning`) when blocked, and the
//!   red-button confirmation card (red `移除` → `confirm_proxy_remove`, Cancel /
//!   × / Esc / backdrop → `cancel_proxy_remove`) only when the Host projects
//!   `remove_confirm_visible`. **Enter / Space never confirm**; only a mouse
//!   click on the red button reaches `confirm_proxy_remove`. The card stays
//!   open until the Host clears the projected flags; nothing is removed
//!   optimistically. After the Host clears the block (migration action succeeded)
//!   the warning closes and Remove… can be clicked again, at which point the
//!   Host projects `remove_confirm_visible` because no session references the
//!   profile anymore.
//! * **Editor is Host-projected** (`proxies_editor_visible` +
//!   `proxies_editor_session_seq`). The Host owns every draft field; the view
//!   keeps local single-line buffers only while the matching Host echo is
//!   outstanding (the password is the exception: the Host always projects
//!   `""`, so the local write-only password buffer is authoritative for the
//!   editor session and is cleared on close / session change). Every edit
//!   dispatches the full new value; the password is only rendered as bullets
//!   and is redacted from `Debug`.
//! * Pending Host calls (`save_proxy_editor`, duplicate, the two-call remove
//!   request, `confirm_proxy_remove`, `set_referencing_sessions_to_no_proxy`)
//!   carry a [`PROXIES_TIMEOUT`] budget (6 s) and swallow every key / close
//!   path while in flight. They resolve only from the Host projection, a
//!   worker error status (`"<method>: <detail>"`) or the timeout (inline
//!   Chinese failure). The toolbar button handler plans the pending state and
//!   the exact Host actions together in [`proxies_button_actions`], then emits
//!   that plan unconditionally through [`proxies_emit_sequence`] — the pending
//!   guard is asserted before planning and never vetoes the planned calls.
//!
//! ## Keyboard / modal priority
//!
//! Root key handler + paint order: **auth dialogs > Known Hosts > Proxies
//! (remove blocked/confirm > editor > manager) > Folder Editor > Session
//! Editor > Find > Logging > SFTP sub-dialogs > close-tabs confirm > Settings
//! > local prompts > About > popup > Quick Connect > docks > terminal**. While
//! the manager or any layer is visible every keydown is consumed and the
//! terminal IME / platform paste / wheel-scroll paths are off.
//!
//! Keyboard map (pure router [`proxies_key_intent`]):
//!
//! * Manager: Tab / Shift+Tab cycle focus across the list and six toolbar
//!   buttons; Up / Down move the Host selection through `select_proxy([i])`;
//!   Enter / Space activate the focused button; Esc closes the manager.
//! * Editor: Tab / Shift+Tab move through Name → Protocol → Host → Port →
//!   Username → Password → DNS → Save → Cancel. Typing / Space / Backspace /
//!   Ctrl+V edit the focused single-line field (port digits only, records
//!   filtered); Left / Right cycle the protocol; Enter / Space toggle DNS or
//!   activate the focused button. Enter in a text field submits (`save_proxy_editor`)
//!   only when the Host projects `proxies_editor_save_enabled`. Esc cancels the
//!   editor only.
//! * Blocked / confirm: Esc cancels/dismisses (Host `cancel_proxy_remove` or
//!   `dismiss_proxy_remove_warning`); Enter / Space / Tab / printable keys do
//!   nothing. The red `移除` button is mouse-only.

use std::fmt;
use std::time::{Duration, Instant};

use gpui::{
    div, prelude::*, px, ClipboardItem, Context, Div, FontWeight, KeyDownEvent, MouseButton, Role,
    SharedString, Stateful, Window,
};
use yshell_gpui_wire::projection::ProxyRowData as WireProxyRowData;
use yshell_gpui_wire::ShellProjection;

use super::accessibility;
use super::i18n;
use super::icons;
use super::shell::ShellView;
use super::state::{HostArg, ShellAction};
use super::text_edit::{self, Caret, Motion};
use super::theme::Theme;
use crate::terminal_input::quick_connect_prefer_text;

/// How long a Proxies Host call may stay in flight before the pending state
/// is dropped and an inline failure is shown. Same budget as the other GPUI
/// modals.
pub const PROXIES_TIMEOUT: Duration = Duration::from_secs(6);

/// Protocol choices in Host `proxies_editor_protocol_index` order
/// (`runtime/proxies.rs::proxy_protocol_at`: 0 SOCKS4, 1 SOCKS4a, 2 SOCKS5,
/// 3 HTTP CONNECT; out-of-range falls back to SOCKS5).
pub const PROXIES_PROTOCOLS: [&str; 4] = ["SOCKS4", "SOCKS4a", "SOCKS5", "HTTP CONNECT"];

// ---------------------------------------------------------------------------
// Localization helpers
// ---------------------------------------------------------------------------

fn proxies_tr(en: &'static str) -> &'static str {
    if crate::view::i18n::is_english() {
        return en;
    }
    match en {
        // Titles / aria labels.
        "Proxies" => "代理",
        "Proxies manager" => "代理管理器",
        "Close Proxies" => "关闭代理",
        "New Proxy" => "新建代理",
        "Edit Proxy" => "编辑代理",
        "Remove Proxy" => "移除代理",
        "Cannot Remove Proxy" => "无法移除代理",
        "Close proxy editor" => "关闭代理编辑器",
        "Close remove confirmation" => "关闭移除确认",
        // Toolbar / buttons.
        "New..." => "新建…",
        "Edit..." => "编辑…",
        "Duplicate" => "复制",
        "Test" => "测试",
        "Testing..." => "测试中…",
        "Remove..." => "移除…",
        "Close" => "关闭",
        "Cancel" => "取消",
        "Save" => "保存",
        "Remove" => "移除",
        "Set Sessions to No Proxy" => "将引用会话改为不使用代理",
        "Dismiss" => "取消",
        // Manager table / details.
        "Name" => "名称",
        "Protocol" => "协议",
        "Host" => "主机",
        "Port" => "端口",
        "Username" => "用户名",
        "Password" => "密码",
        "Address" => "地址",
        "DNS via proxy" => "DNS 经代理",
        "Used by" => "被引用会话",
        "Not referenced" => "未引用",
        "None" => "无",
        "Saved" => "已保存",
        "Stored" => "已保存",
        "On" => "开",
        "Off" => "关",
        "No managed proxies yet. Create one to use it in a session." => {
            "还没有托管代理。新建一个即可在会话中使用。"
        }
        // Editor hints / placeholders.
        "e.g. Corp SOCKS" => "例如：公司 SOCKS",
        "Optional" => "可选",
        "Leave empty to keep saved password" => "留空则保留已保存密码",
        "A saved password exists for this profile. Leave the field empty to keep it." => {
            "此配置已保存密码。留空将保持不变。"
        }
        "DNS resolution through the proxy. Applies to SOCKS5 only." => {
            "通过代理解析 DNS；仅对 SOCKS5 生效。"
        }
        "New proxy profile draft." => "新建代理配置草稿。",
        // Remove confirmation / blocked warning.
        "Remove this proxy profile? This cannot be undone." => "移除此代理配置？此操作无法撤销。",
        "Cannot delete this proxy: it is used by saved sessions." => {
            "无法移除该代理：它正被已保存会话引用。"
        }
        "Referencing saved sessions" => "引用此配置的已保存会话",
        // Inline status templates (kind -> Chinese; Host English text is the
        // fallback for kinds not listed).
        "proxies-opened" => "已打开代理管理器，共 {0} 个托管代理配置。",
        "proxies-closed" => "已关闭代理管理器。",
        "proxies-selected" => "已选择代理配置 `{0}`。",
        "proxies-new-draft" => "新建代理配置草稿。",
        "proxies-editing" => "正在编辑代理配置 `{0}`。",
        "proxies-edit-requires-selection" => "请先选择要编辑的代理配置。",
        "proxies-duplicate-requires-selection" => "请先选择要复制的代理配置。",
        "proxies-duplicate-password-missing" => "已复制配置，但未复制密码：{0}",
        "proxies-duplicated" => "已复制为 `{0}`。",
        "proxies-duplicate-failed" => "复制失败：{0}",
        "proxies-saved-new" => "已保存新代理配置。",
        "proxies-saved-changes" => "已保存代理配置更改；所有引用会话都会使用新配置。",
        "proxies-save-failed" => "无法保存代理配置：{0}",
        "proxies-remove-requires-selection" => "请先选择要移除的代理配置。",
        "proxies-remove-confirm" => "确认移除代理配置 `{0}`。",
        "proxies-remove-blocked" => {
            "无法移除 `{0}`：它正被已保存会话引用：{1}。请先将这些会话改为不使用代理。"
        }
        "proxies-deleted" => "已移除代理配置 `{0}`。",
        "proxies-delete-failed" => "移除失败：{0}",
        "proxies-no-references" => "已没有已保存会话引用 `{0}`。",
        "proxies-cleared-from-sessions" => {
            "已清除 {1} 个已保存会话对代理 `{0}` 的引用；它们现在使用“不使用代理”。"
        }
        "proxies-clear-from-sessions-failed" => "无法更新已保存会话：{0}",
        "proxies-test-in-progress" => "代理测试已在进行中。",
        "proxies-test-requires-selection" => "请先选择要测试的代理配置。",
        "proxies-test-config-failed" => "连接前测试失败：{0}",
        "proxies-test-worker-unavailable" => "测试不可用：{0}",
        "proxies-test-spawn-failed" => "无法启动测试：{0}",
        "proxies-testing" => "正在测试 {0}（{1}）…",
        "proxies-test-passed" => "测试通过：{0}，{1}",
        "proxies-test-failed" => "测试失败：{0}",
        // Local pending / timeout / error text.
        "Saving did not complete. Try again." => "保存未完成，请重试。",
        "Could not save the proxy profile: {0}" => "保存代理配置失败：{0}",
        "Duplicate did not complete. Try again." => "复制未完成，请重试。",
        "Could not duplicate the proxy profile: {0}" => "复制代理配置失败：{0}",
        "Remove did not complete. Try again." => "移除未完成，请重试。",
        "Could not remove the proxy profile: {0}" => "移除代理配置失败：{0}",
        "Updating saved sessions did not complete. Try again." => "更新已保存会话未完成，请重试。",
        "Could not update the saved sessions: {0}" => "更新已保存会话失败：{0}",
        "Requesting removal did not complete. Try again." => "打开移除确认未完成，请重试。",
        "Could not request proxy removal: {0}" => "无法请求移除代理配置：{0}",
        // Stage D: dynamic editor / manager / aria copy (English msgids).
        "Testing the selected proxy…" => "正在测试所选代理…",
        "Test result: {0}" => "测试结果：{0}",
        "Proxy profiles: {0}" => "共 {0} 个代理",
        "Remove proxy profile `{0}`? This cannot be undone." => {
            "移除代理配置 `{0}`？此操作无法撤销。"
        }
        "Proxy protocol: {0}" => "协议：{0}",
        "DNS via proxy: {0}" => "DNS 经代理：{0}",
        _ => i18n::t(en),
    }
}

/// Translate a local template and fill `{0}` / `{1}` placeholders.
fn proxies_fmt(en: &'static str, args: &[&str]) -> String {
    let mut text = proxies_tr(en).to_owned();
    for (index, value) in args.iter().enumerate() {
        text = text.replace(&format!("{{{index}}}"), value);
    }
    text
}

/// Localize the Host Proxies inline status (`proxies_status_kind_text` +
/// params); unknown kinds fall back to the Host English `status_text`.
#[must_use]
pub fn proxies_status_display(view: &ProxiesView) -> String {
    let kind = view.status_kind_text.trim();
    let p1 = view.status_param_1_text.trim();
    let p2 = view.status_param_2_text.trim();
    // en-US: the Host's English `status_text` is already the sentence for every
    // kind; the local kind templates below are zh-CN copy keyed by kind ids.
    if i18n::is_english() {
        let raw = view.status_text.trim();
        if !raw.is_empty() {
            return raw.to_owned();
        }
        // No Host fallback sentence: compose the English template instead of
        // falling through to the zh-CN templates below.
        return crate::view::language::localize_status(kind, p1, p2, "");
    }
    if !kind.is_empty() {
        let localized = match kind {
            "proxies-opened" => Some(proxies_fmt("proxies-opened", &[p1])),
            "proxies-closed" => Some(proxies_tr("proxies-closed").to_owned()),
            "proxies-selected" => Some(proxies_fmt("proxies-selected", &[p1])),
            "proxies-new-draft" => Some(proxies_tr("proxies-new-draft").to_owned()),
            "proxies-editing" => Some(proxies_fmt("proxies-editing", &[p1])),
            "proxies-edit-requires-selection" => {
                Some(proxies_tr("proxies-edit-requires-selection").to_owned())
            }
            "proxies-duplicate-requires-selection" => {
                Some(proxies_tr("proxies-duplicate-requires-selection").to_owned())
            }
            "proxies-duplicate-password-missing" => {
                Some(proxies_fmt("proxies-duplicate-password-missing", &[p1]))
            }
            "proxies-duplicated" => Some(proxies_fmt("proxies-duplicated", &[p1])),
            "proxies-duplicate-failed" => Some(proxies_fmt("proxies-duplicate-failed", &[p1])),
            "proxies-saved-new" => Some(proxies_tr("proxies-saved-new").to_owned()),
            "proxies-saved-changes" => Some(proxies_tr("proxies-saved-changes").to_owned()),
            "proxies-save-failed" => Some(proxies_fmt("proxies-save-failed", &[p1])),
            "proxies-remove-requires-selection" => {
                Some(proxies_tr("proxies-remove-requires-selection").to_owned())
            }
            "proxies-remove-confirm" => Some(proxies_fmt("proxies-remove-confirm", &[p1])),
            "proxies-remove-blocked" => Some(proxies_fmt("proxies-remove-blocked", &[p1, p2])),
            "proxies-deleted" => Some(proxies_fmt("proxies-deleted", &[p1])),
            "proxies-delete-failed" => Some(proxies_fmt("proxies-delete-failed", &[p1])),
            "proxies-no-references" => Some(proxies_fmt("proxies-no-references", &[p1])),
            "proxies-cleared-from-sessions" => {
                Some(proxies_fmt("proxies-cleared-from-sessions", &[p1, p2]))
            }
            "proxies-clear-from-sessions-failed" => {
                Some(proxies_fmt("proxies-clear-from-sessions-failed", &[p1]))
            }
            "proxies-test-in-progress" => Some(proxies_tr("proxies-test-in-progress").to_owned()),
            "proxies-test-requires-selection" => {
                Some(proxies_tr("proxies-test-requires-selection").to_owned())
            }
            "proxies-test-config-failed" => Some(proxies_fmt("proxies-test-config-failed", &[p1])),
            "proxies-test-worker-unavailable" => {
                Some(proxies_fmt("proxies-test-worker-unavailable", &[p1]))
            }
            "proxies-test-spawn-failed" => Some(proxies_fmt("proxies-test-spawn-failed", &[p1])),
            "proxies-testing" => Some(proxies_fmt("proxies-testing", &[p1, p2])),
            "proxies-test-passed" => Some(proxies_fmt("proxies-test-passed", &[p1, p2])),
            "proxies-test-failed" => Some(proxies_fmt("proxies-test-failed", &[p1])),
            _ => None,
        };
        if let Some(text) = localized {
            return text;
        }
    }
    view.status_text.trim().to_owned()
}

/// Localize the Host proxy test result text (`proxies_test_result_text`);
/// unknown sentences pass through verbatim.
#[must_use]
pub fn proxies_test_result_display(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if i18n::is_english() {
        // The Host text is already the English sentence for known prefixes;
        // unknown details stay verbatim as documented.
        return trimmed.to_owned();
    }
    for (prefix, zh) in [
        ("Test failed before connecting: ", "连接前测试失败："),
        ("Test failed: ", "测试失败："),
        ("Test passed: ", "测试通过："),
        ("Testing ", "正在测试 "),
        ("Test is unavailable: ", "测试不可用："),
        (
            "Test could not start its worker thread: ",
            "无法启动测试线程：",
        ),
    ] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            return format!("{zh}{rest}");
        }
    }
    trimmed.to_owned()
}

/// Localize the fixed Host proxy error sentences (`proxies_editor_error_text`,
/// `proxies_status_*` failure params); unknown detail passes through.
#[must_use]
pub fn proxies_host_error_display(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if i18n::is_english() {
        // The Host's fixed English validation sentences stay verbatim.
        return trimmed.to_owned();
    }
    let mut out = trimmed.to_owned();
    for (en, zh) in [
        ("Cannot save proxy profile: ", "无法保存代理配置："),
        ("a proxy name must not be empty", "代理名称不能为空"),
        ("a proxy host must not be empty", "代理主机不能为空"),
        (
            "proxy port must be a valid integer between 1 and 65535",
            "代理端口必须是 1–65535 之间的整数",
        ),
        // Newer Host validation detail (BUG-14-B repro: clear port → type `0`).
        ("port must be greater than zero", "端口必须大于 0"),
    ] {
        out = out.replace(en, zh);
    }
    out
}

/// Localized summary count composed from the real Host rows: profile count +
/// count of profiles referenced by at least one saved session.
#[must_use]
pub fn proxies_summary_display(view: &ProxiesView) -> String {
    if i18n::is_english() {
        format!(
            "{} proxy profile(s) · {} referenced by saved sessions",
            view.rows.len(),
            view.referenced_count()
        )
    } else {
        format!(
            "{} 个代理 · {} 个被已保存会话引用",
            view.rows.len(),
            view.referenced_count()
        )
    }
}

/// Whether the Host test result is a failure (rendered in the critical tone).
#[must_use]
pub fn proxies_test_failed(view: &ProxiesView) -> bool {
    view.status_kind_text == "proxies-test-failed"
        || view.test_result_text.trim().starts_with("Test failed")
}

// ---------------------------------------------------------------------------
// View model (pure mirror of the wire projection)
// ---------------------------------------------------------------------------

/// Write-only sensitive text: `Debug` never prints the contents.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct RedactedText(pub String);

impl fmt::Debug for RedactedText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RedactedText(***)")
    }
}

impl RedactedText {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    #[must_use]
    pub fn len_chars(&self) -> usize {
        self.0.chars().count()
    }

    #[must_use]
    pub fn bullets(&self) -> String {
        "•".repeat(self.len_chars())
    }
}

impl From<String> for RedactedText {
    fn from(value: String) -> Self {
        Self(value)
    }
}

/// One managed proxy profile row (`ProxyRowData`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProxyRow {
    pub id: String,
    pub name: String,
    /// Host display protocol (`SOCKS4` / `SOCKS4a` / `SOCKS5` / `HTTP CONNECT`).
    pub protocol: String,
    /// Preformatted `host:port`.
    pub address: String,
    pub username: String,
    pub password_stored: bool,
    pub dns_by_proxy: bool,
    /// Comma-separated saved-session names referencing this profile.
    pub used_by: String,
    /// Host selection flag (the authoritative highlight).
    pub selected: bool,
}

impl ProxyRow {
    #[must_use]
    pub fn used(&self) -> bool {
        !self.used_by.trim().is_empty()
    }
}

fn proxy_row_from_wire(row: &WireProxyRowData) -> ProxyRow {
    ProxyRow {
        id: row.id.clone(),
        name: row.name.clone(),
        protocol: row.protocol.clone(),
        address: row.address.clone(),
        username: row.username.clone(),
        password_stored: row.password_stored,
        dns_by_proxy: row.dns_by_proxy,
        used_by: row.used_by.clone(),
        selected: row.selected,
    }
}

/// Which layer of the Host-projected Proxies modal stack is on top.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxiesLayer {
    Hidden,
    Manager,
    Editor,
    /// Host-projected remove confirmation (`proxies_remove_confirm_visible`).
    RemoveConfirm,
    /// Host-projected "cannot remove" warning (`proxies_remove_blocked`).
    RemoveBlocked,
}

/// Projection mirror of the Host Proxies manager (`proxies_*`). Every field
/// defaults tolerantly when the wire omits it; consumers gate on `visible`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProxiesView {
    /// `proxies_modal_visible`.
    pub visible: bool,
    /// `proxies_editor_visible`.
    pub editor_visible: bool,
    /// `proxies_editor_error_text`.
    pub editor_error_text: String,
    /// `proxies_editor_session_seq` (incremented by Host per editor open).
    pub editor_session_seq: i32,
    /// `proxies_rows` in Host order.
    pub rows: Vec<ProxyRow>,
    /// `proxies_selected_index`; `-1` when none.
    pub selected_index: i32,
    /// `proxies_summary_text` (Host English fallback; the card shows
    /// [`proxies_summary_display`] composed from the real rows).
    pub summary_text: String,
    /// `proxies_status_text`.
    pub status_text: String,
    /// `proxies_status_kind_text`.
    pub status_kind_text: String,
    /// `proxies_status_param_1_text`.
    pub status_param_1_text: String,
    /// `proxies_status_param_2_text`.
    pub status_param_2_text: String,
    /// `proxies_test_result_text`.
    pub test_result_text: String,
    /// `proxies_remove_confirm_visible`.
    pub remove_confirm_visible: bool,
    /// `proxies_remove_blocked`.
    pub remove_blocked: bool,
    /// `proxies_referencing_text`.
    pub referencing_text: String,
    /// `proxies_editor_is_new`.
    pub editor_is_new: bool,
    /// `proxies_editor_id_text` (empty for a new draft).
    pub editor_id_text: String,
    /// `proxies_editor_name_text`.
    pub editor_name_text: String,
    /// `proxies_editor_protocol_index` (0..=3).
    pub editor_protocol_index: i32,
    /// `proxies_editor_host_text`.
    pub editor_host_text: String,
    /// `proxies_editor_port_text`.
    pub editor_port_text: String,
    /// `proxies_editor_username_text`.
    pub editor_username_text: String,
    /// `proxies_editor_password_text`: the Host always projects `""`; wrapped
    /// redacted and never rendered.
    pub editor_password_text: RedactedText,
    /// `proxies_editor_dns_by_proxy`.
    pub editor_dns_by_proxy: bool,
    /// `proxies_editor_password_stored`.
    pub editor_password_stored: bool,
    /// `proxies_editor_save_enabled`.
    pub editor_save_enabled: bool,
    /// `proxies_test_in_flight`.
    pub test_in_flight: bool,
}

impl ProxiesView {
    /// Map the real Host projection fields into the Proxies view model.
    pub fn from_projection(projection: &ShellProjection) -> Self {
        Self {
            visible: projection.proxies_modal_visible,
            editor_visible: projection.proxies_editor_visible,
            editor_error_text: projection.proxies_editor_error_text.clone(),
            editor_session_seq: projection.proxies_editor_session_seq,
            rows: projection
                .proxies_rows
                .iter()
                .map(proxy_row_from_wire)
                .collect(),
            selected_index: projection.proxies_selected_index,
            summary_text: projection.proxies_summary_text.clone(),
            status_text: projection.proxies_status_text.clone(),
            status_kind_text: projection.proxies_status_kind_text.clone(),
            status_param_1_text: projection.proxies_status_param_1_text.clone(),
            status_param_2_text: projection.proxies_status_param_2_text.clone(),
            test_result_text: projection.proxies_test_result_text.clone(),
            remove_confirm_visible: projection.proxies_remove_confirm_visible,
            remove_blocked: projection.proxies_remove_blocked,
            referencing_text: projection.proxies_referencing_text.clone(),
            editor_is_new: projection.proxies_editor_is_new,
            editor_id_text: projection.proxies_editor_id_text.clone(),
            editor_name_text: projection.proxies_editor_name_text.clone(),
            editor_protocol_index: projection.proxies_editor_protocol_index,
            editor_host_text: projection.proxies_editor_host_text.clone(),
            editor_port_text: projection.proxies_editor_port_text.clone(),
            editor_username_text: projection.proxies_editor_username_text.clone(),
            editor_password_text: RedactedText::from(
                projection.proxies_editor_password_text.clone(),
            ),
            editor_dns_by_proxy: projection.proxies_editor_dns_by_proxy,
            editor_password_stored: projection.proxies_editor_password_stored,
            editor_save_enabled: projection.proxies_editor_save_enabled,
            test_in_flight: projection.proxies_test_in_flight,
        }
    }

    /// Position of the Host-selected row (prefers the row's `selected` flag,
    /// falls back to `proxies_selected_index` when it addresses a real row).
    #[must_use]
    pub fn selected_position(&self) -> Option<usize> {
        if let Some(position) = self.rows.iter().position(|row| row.selected) {
            return Some(position);
        }
        let index = usize::try_from(self.selected_index).ok()?;
        (index < self.rows.len()).then_some(index)
    }

    /// The Host-selected row index as an `i32` suitable for Host calls
    /// (`select_proxy`, `prepare_proxy_context_menu`).
    #[must_use]
    pub fn selected_row_index(&self) -> Option<i32> {
        self.selected_position()
            .map(|position| i32::try_from(position).unwrap_or(i32::MAX))
    }

    #[must_use]
    pub fn selected_row(&self) -> Option<&ProxyRow> {
        self.selected_position()
            .and_then(|position| self.rows.get(position))
    }

    #[must_use]
    pub fn has_selection(&self) -> bool {
        self.selected_row_index().is_some()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Number of profiles referenced by at least one saved session.
    #[must_use]
    pub fn referenced_count(&self) -> usize {
        self.rows.iter().filter(|row| row.used()).count()
    }

    /// Normalized protocol index for keyboard cycling (out-of-range projects
    /// as SOCKS5 = 2, matching Host `proxy_protocol_at`).
    #[must_use]
    pub fn normalized_protocol_index(&self) -> i32 {
        if (0..PROXIES_PROTOCOLS.len() as i32).contains(&self.editor_protocol_index) {
            self.editor_protocol_index
        } else {
            2
        }
    }

    /// Topmost visible layer. Visibility is Host-owned; a blocked warning is
    /// part of the remove flow and sits above the editor / manager.
    #[must_use]
    pub fn active_layer(&self) -> ProxiesLayer {
        if !self.visible {
            ProxiesLayer::Hidden
        } else if self.remove_blocked {
            ProxiesLayer::RemoveBlocked
        } else if self.remove_confirm_visible {
            ProxiesLayer::RemoveConfirm
        } else if self.editor_visible {
            ProxiesLayer::Editor
        } else {
            ProxiesLayer::Manager
        }
    }
}

// ---------------------------------------------------------------------------
// View actions (exact Host UI calls + argument types)
// ---------------------------------------------------------------------------

fn proxies_call(method: &'static str, args: Vec<HostArg>) -> ShellAction {
    ShellAction::HostUiCall { method, args }
}

/// `open_proxies_manager` (Tools → 代理…).
pub fn open_proxies_manager_action() -> ShellAction {
    proxies_call("open_proxies_manager", Vec::new())
}

/// `close_proxies_manager`.
pub fn close_proxies_manager_action() -> ShellAction {
    proxies_call("close_proxies_manager", Vec::new())
}

/// `select_proxy([index])` — the argument is a JSON integer (`i32`).
pub fn select_proxy_action(index: i32) -> ShellAction {
    proxies_call("select_proxy", vec![HostArg::Int(i64::from(index))])
}

/// `start_new_proxy`.
pub fn start_new_proxy_action() -> ShellAction {
    proxies_call("start_new_proxy", Vec::new())
}

/// `begin_edit_proxy` (requires a Host selection; the Host validates too).
pub fn begin_edit_proxy_action() -> ShellAction {
    proxies_call("begin_edit_proxy", Vec::new())
}

/// `prepare_proxy_context_menu([index])` — selects the row and records the
/// sticky Host menu target. Emitted first in the two-call duplicate / remove
/// sequence.
pub fn prepare_proxy_context_menu_action(index: i32) -> ShellAction {
    proxies_call(
        "prepare_proxy_context_menu",
        vec![HostArg::Int(i64::from(index))],
    )
}

/// `duplicate_proxy_from_menu` — duplicates the prepared row.
pub fn duplicate_proxy_from_menu_action() -> ShellAction {
    proxies_call("duplicate_proxy_from_menu", Vec::new())
}

/// `remove_proxy_from_menu` — runs `request_proxy_remove` for the prepared row.
pub fn remove_proxy_from_menu_action() -> ShellAction {
    proxies_call("remove_proxy_from_menu", Vec::new())
}

/// The exact two Host calls that duplicate the selected profile: the Host
/// dispatch table has no `duplicate_selected_proxy` entry, so the real
/// row-menu pair is used (`prepare_proxy_context_menu([index])` →
/// `duplicate_proxy_from_menu`).
#[must_use]
pub fn duplicate_proxy_context_actions(index: i32) -> [ShellAction; 2] {
    [
        prepare_proxy_context_menu_action(index),
        duplicate_proxy_from_menu_action(),
    ]
}

/// The exact two Host calls that request removal of the selected profile
/// (`prepare_proxy_context_menu([index])` → `remove_proxy_from_menu`, which
/// invokes `request_proxy_remove` for the prepared target).
#[must_use]
pub fn request_proxy_remove_context_actions(index: i32) -> [ShellAction; 2] {
    [
        prepare_proxy_context_menu_action(index),
        remove_proxy_from_menu_action(),
    ]
}

/// `update_proxy_editor_name([text])`.
pub fn update_proxy_editor_name_action(text: &str) -> ShellAction {
    proxies_call(
        "update_proxy_editor_name",
        vec![HostArg::Str(text.to_owned())],
    )
}

/// `update_proxy_editor_host([text])`.
pub fn update_proxy_editor_host_action(text: &str) -> ShellAction {
    proxies_call(
        "update_proxy_editor_host",
        vec![HostArg::Str(text.to_owned())],
    )
}

/// `update_proxy_editor_port([text])`.
pub fn update_proxy_editor_port_action(text: &str) -> ShellAction {
    proxies_call(
        "update_proxy_editor_port",
        vec![HostArg::Str(text.to_owned())],
    )
}

/// `update_proxy_editor_username([text])`.
pub fn update_proxy_editor_username_action(text: &str) -> ShellAction {
    proxies_call(
        "update_proxy_editor_username",
        vec![HostArg::Str(text.to_owned())],
    )
}

/// `update_proxy_editor_password([value])` — full write-only value.
pub fn update_proxy_editor_password_action(value: &str) -> ShellAction {
    proxies_call(
        "update_proxy_editor_password",
        vec![HostArg::Str(value.to_owned())],
    )
}

/// Map a single-line editor field to its exact Host update call with the full
/// local value.
#[must_use]
pub fn update_proxy_editor_field_action(field: ProxiesTextField, value: &str) -> ShellAction {
    match field {
        ProxiesTextField::Name => update_proxy_editor_name_action(value),
        ProxiesTextField::Host => update_proxy_editor_host_action(value),
        ProxiesTextField::Port => update_proxy_editor_port_action(value),
        ProxiesTextField::Username => update_proxy_editor_username_action(value),
        ProxiesTextField::Password => update_proxy_editor_password_action(value),
    }
}

/// `select_proxy_editor_protocol([index])` — JSON integer 0..=3.
pub fn select_proxy_editor_protocol_action(index: i32) -> ShellAction {
    proxies_call(
        "select_proxy_editor_protocol",
        vec![HostArg::Int(i64::from(index))],
    )
}

/// `toggle_proxy_editor_dns`.
pub fn toggle_proxy_editor_dns_action() -> ShellAction {
    proxies_call("toggle_proxy_editor_dns", Vec::new())
}

/// `save_proxy_editor`.
pub fn save_proxy_editor_action() -> ShellAction {
    proxies_call("save_proxy_editor", Vec::new())
}

/// `cancel_proxy_editor`.
pub fn cancel_proxy_editor_action() -> ShellAction {
    proxies_call("cancel_proxy_editor", Vec::new())
}

/// `test_selected_proxy`.
pub fn test_selected_proxy_action() -> ShellAction {
    proxies_call("test_selected_proxy", Vec::new())
}

/// `confirm_proxy_remove` — destructive; dispatched only from a mouse click on
/// the red `移除` button.
pub fn confirm_proxy_remove_action() -> ShellAction {
    proxies_call("confirm_proxy_remove", Vec::new())
}

/// `cancel_proxy_remove`.
pub fn cancel_proxy_remove_action() -> ShellAction {
    proxies_call("cancel_proxy_remove", Vec::new())
}

/// `dismiss_proxy_remove_warning`.
pub fn dismiss_proxy_remove_warning_action() -> ShellAction {
    proxies_call("dismiss_proxy_remove_warning", Vec::new())
}

/// `set_referencing_sessions_to_no_proxy` — explicit D8 migration action from
/// the blocked-removal card.
pub fn set_referencing_sessions_to_no_proxy_action() -> ShellAction {
    proxies_call("set_referencing_sessions_to_no_proxy", Vec::new())
}

/// Cancel / × / Esc / backdrop for the remove layer: the Host blocked warning
/// is dismissed with `dismiss_proxy_remove_warning`; a real confirmation is
/// cancelled with `cancel_proxy_remove`.
#[must_use]
pub fn cancel_remove_layer_action(view: &ProxiesView) -> ShellAction {
    if view.remove_blocked {
        dismiss_proxy_remove_warning_action()
    } else {
        cancel_proxy_remove_action()
    }
}

// ---------------------------------------------------------------------------
// Toolbar / focus / pending / field enums
// ---------------------------------------------------------------------------

/// Manager toolbar buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxiesToolbarButton {
    New,
    Edit,
    Duplicate,
    Test,
    Remove,
    Close,
}

/// Keyboard focus inside the manager card (list + six buttons).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxiesManagerFocus {
    List,
    New,
    Edit,
    Duplicate,
    Test,
    Remove,
    Close,
}

/// Tab order over the list and the six toolbar buttons.
pub const PROXIES_FOCUS_ORDER: [ProxiesManagerFocus; 7] = [
    ProxiesManagerFocus::List,
    ProxiesManagerFocus::New,
    ProxiesManagerFocus::Edit,
    ProxiesManagerFocus::Duplicate,
    ProxiesManagerFocus::Test,
    ProxiesManagerFocus::Remove,
    ProxiesManagerFocus::Close,
];

impl ProxiesManagerFocus {
    #[must_use]
    pub fn toolbar_button(self) -> Option<ProxiesToolbarButton> {
        match self {
            ProxiesManagerFocus::List => None,
            ProxiesManagerFocus::New => Some(ProxiesToolbarButton::New),
            ProxiesManagerFocus::Edit => Some(ProxiesToolbarButton::Edit),
            ProxiesManagerFocus::Duplicate => Some(ProxiesToolbarButton::Duplicate),
            ProxiesManagerFocus::Test => Some(ProxiesToolbarButton::Test),
            ProxiesManagerFocus::Remove => Some(ProxiesToolbarButton::Remove),
            ProxiesManagerFocus::Close => Some(ProxiesToolbarButton::Close),
        }
    }

    #[must_use]
    pub fn from_button(button: ProxiesToolbarButton) -> Self {
        match button {
            ProxiesToolbarButton::New => ProxiesManagerFocus::New,
            ProxiesToolbarButton::Edit => ProxiesManagerFocus::Edit,
            ProxiesToolbarButton::Duplicate => ProxiesManagerFocus::Duplicate,
            ProxiesToolbarButton::Test => ProxiesManagerFocus::Test,
            ProxiesToolbarButton::Remove => ProxiesManagerFocus::Remove,
            ProxiesToolbarButton::Close => ProxiesManagerFocus::Close,
        }
    }
}

/// Enablement of one manager toolbar button from the Host rows / selection /
/// test-in-flight flags and the local pending guard. A pending Host call
/// disables every button; buttons are never active while a higher layer
/// (editor / remove confirm / blocked warning) is projected.
#[must_use]
pub fn proxies_toolbar_enabled(
    view: &ProxiesView,
    pending: bool,
    button: ProxiesToolbarButton,
) -> bool {
    if pending || view.active_layer() != ProxiesLayer::Manager {
        return false;
    }
    match button {
        ProxiesToolbarButton::New | ProxiesToolbarButton::Close => true,
        ProxiesToolbarButton::Edit
        | ProxiesToolbarButton::Duplicate
        | ProxiesToolbarButton::Remove => view.has_selection(),
        ProxiesToolbarButton::Test => view.has_selection() && !view.test_in_flight,
    }
}

/// Keyboard focus targets inside the editor card (in Tab order).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxiesEditorFocus {
    Name,
    Protocol,
    Host,
    Port,
    Username,
    Password,
    Dns,
    Save,
    Cancel,
}

/// Tab order through editor fields and buttons.
pub const PROXIES_EDITOR_FOCUS_ORDER: [ProxiesEditorFocus; 9] = [
    ProxiesEditorFocus::Name,
    ProxiesEditorFocus::Protocol,
    ProxiesEditorFocus::Host,
    ProxiesEditorFocus::Port,
    ProxiesEditorFocus::Username,
    ProxiesEditorFocus::Password,
    ProxiesEditorFocus::Dns,
    ProxiesEditorFocus::Save,
    ProxiesEditorFocus::Cancel,
];

/// Editable single-line editor fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxiesTextField {
    Name,
    Host,
    Port,
    Username,
    Password,
}

impl ProxiesTextField {
    #[must_use]
    pub fn from_focus(focus: ProxiesEditorFocus) -> Option<Self> {
        match focus {
            ProxiesEditorFocus::Name => Some(ProxiesTextField::Name),
            ProxiesEditorFocus::Host => Some(ProxiesTextField::Host),
            ProxiesEditorFocus::Port => Some(ProxiesTextField::Port),
            ProxiesEditorFocus::Username => Some(ProxiesTextField::Username),
            ProxiesEditorFocus::Password => Some(ProxiesTextField::Password),
            ProxiesEditorFocus::Protocol
            | ProxiesEditorFocus::Dns
            | ProxiesEditorFocus::Save
            | ProxiesEditorFocus::Cancel => None,
        }
    }

    #[must_use]
    pub fn is_password(self) -> bool {
        matches!(self, ProxiesTextField::Password)
    }
}

impl ProxiesEditorFocus {
    #[must_use]
    pub fn field(self) -> Option<ProxiesTextField> {
        ProxiesTextField::from_focus(self)
    }

    #[must_use]
    pub fn is_text(self) -> bool {
        self.field().is_some()
    }
}

/// Host calls that can be in flight from the Proxies modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxiesPending {
    /// `save_proxy_editor`.
    SaveEditor,
    /// `prepare_proxy_context_menu` → `duplicate_proxy_from_menu`.
    Duplicate,
    /// `prepare_proxy_context_menu` → `remove_proxy_from_menu` (opens the
    /// Host-projected remove confirmation / blocked warning).
    RemoveRequest,
    /// `confirm_proxy_remove`.
    RemoveConfirm,
    /// `set_referencing_sessions_to_no_proxy`.
    ClearReferences,
}

impl ProxiesPending {
    /// Primary Host UI-call method whose worker error status resolves this
    /// pending call (`"<method>: <detail>"`).
    #[must_use]
    pub fn host_method(self) -> &'static str {
        match self {
            ProxiesPending::SaveEditor => "save_proxy_editor",
            ProxiesPending::Duplicate => "duplicate_proxy_from_menu",
            ProxiesPending::RemoveRequest => "remove_proxy_from_menu",
            ProxiesPending::RemoveConfirm => "confirm_proxy_remove",
            ProxiesPending::ClearReferences => "set_referencing_sessions_to_no_proxy",
        }
    }

    /// Inline failure shown when the call did not resolve within
    /// [`PROXIES_TIMEOUT`].
    #[must_use]
    pub fn timeout_message(self) -> &'static str {
        match self {
            ProxiesPending::SaveEditor => "Saving did not complete. Try again.",
            ProxiesPending::Duplicate => "Duplicate did not complete. Try again.",
            ProxiesPending::RemoveRequest => "Requesting removal did not complete. Try again.",
            ProxiesPending::RemoveConfirm => "Remove did not complete. Try again.",
            ProxiesPending::ClearReferences => {
                "Updating saved sessions did not complete. Try again."
            }
        }
    }

    /// Inline failure with a worker-error detail appended (localized).
    #[must_use]
    pub fn error_message(self, detail: &str) -> String {
        if detail.trim().is_empty() {
            return proxies_tr(self.timeout_message()).to_owned();
        }
        let (en, zh) = match self {
            ProxiesPending::SaveEditor => (
                "Could not save the proxy profile: {0}",
                "保存代理配置失败：{0}",
            ),
            ProxiesPending::Duplicate => (
                "Could not duplicate the proxy profile: {0}",
                "复制代理配置失败：{0}",
            ),
            ProxiesPending::RemoveRequest => (
                "Could not request proxy removal: {0}",
                "无法请求移除代理配置：{0}",
            ),
            ProxiesPending::RemoveConfirm => (
                "Could not remove the proxy profile: {0}",
                "移除代理配置失败：{0}",
            ),
            ProxiesPending::ClearReferences => (
                "Could not update the saved sessions: {0}",
                "更新已保存会话失败：{0}",
            ),
        };
        let template = if i18n::is_english() { en } else { zh };
        template.replace("{0}", detail.trim())
    }

    /// Extract the error detail from a worker status text `"<method>: <detail>"`.
    fn status_detail(self, status_text: &str) -> Option<&str> {
        let trimmed = status_text.trim();
        let prefixes: &[&str] = match self {
            ProxiesPending::Duplicate => &[
                "duplicate_proxy_from_menu: ",
                "prepare_proxy_context_menu: ",
                "duplicate_selected_proxy: ",
            ],
            ProxiesPending::RemoveRequest => &[
                "remove_proxy_from_menu: ",
                "prepare_proxy_context_menu: ",
                "request_proxy_remove: ",
            ],
            other => {
                let method = other.host_method();
                return trimmed
                    .strip_prefix(method)
                    .and_then(|rest| rest.strip_prefix(':'))
                    .map(str::trim);
            }
        };
        prefixes
            .iter()
            .find_map(|prefix| trimmed.strip_prefix(prefix).map(str::trim))
    }
}

// ---------------------------------------------------------------------------
// Local state: focus, pending guard, echo-guarded editor buffers
// ---------------------------------------------------------------------------

/// Local state for the Proxies modal: focus, pending Host call guard, inline
/// errors and the echo-guarded editor drafts. The write-only password buffer
/// is a [`RedactedText`] so `Debug` never prints it.
#[derive(Debug, Clone)]
pub struct ProxiesState {
    /// Whether the previous `sync` saw the manager open.
    pub rendered_open: bool,
    /// Focus inside the manager card.
    pub focus: ProxiesManagerFocus,
    /// Focus inside the editor card.
    pub editor_focus: ProxiesEditorFocus,
    /// Host call currently in flight, if any.
    pub pending: Option<ProxiesPending>,
    /// When the in-flight call was dispatched (timeout anchor).
    pub pending_started: Option<Instant>,
    /// Inline failure (worker error / timeout / resolved Host error).
    pub inline_error: Option<String>,
    /// Row count when the pending Duplicate started.
    pub pending_baseline_rows: usize,
    /// Selected row index when the pending Duplicate started.
    pub pending_baseline_selected: i32,
    /// Host `proxies_status_kind_text` when the pending call started (stale
    /// failure kinds from an earlier attempt must not resolve a new attempt).
    pub pending_status_baseline: String,
    /// Host `proxies_editor_error_text` when the pending Save started.
    pub pending_error_baseline: String,
    /// Whether the previous sync saw the editor open.
    pub rendered_editor_open: bool,
    /// Host `proxies_editor_session_seq` last seeded.
    pub rendered_editor_seq: i32,
    /// Local editor drafts. `password` is write-only and redacted in `Debug`.
    pub name: String,
    /// Caret + selection of each editor draft (char indices).
    pub name_caret: Caret,
    pub host: String,
    pub host_caret: Caret,
    pub port: String,
    pub port_caret: Caret,
    pub username: String,
    pub username_caret: Caret,
    pub password: RedactedText,
    pub password_caret: Caret,
    // Echo guards: last value sent whose matching Host echo is awaited. The
    // password has no echo guard because the Host always projects `""`.
    pub pending_name_echo: Option<String>,
    pub pending_host_echo: Option<String>,
    pub pending_port_echo: Option<String>,
    pub pending_username_echo: Option<String>,
}

impl Default for ProxiesState {
    fn default() -> Self {
        Self {
            rendered_open: false,
            focus: ProxiesManagerFocus::List,
            editor_focus: ProxiesEditorFocus::Name,
            pending: None,
            pending_started: None,
            inline_error: None,
            pending_baseline_rows: 0,
            pending_baseline_selected: -1,
            pending_status_baseline: String::new(),
            pending_error_baseline: String::new(),
            rendered_editor_open: false,
            rendered_editor_seq: 0,
            name: String::new(),
            name_caret: Caret::default(),
            host: String::new(),
            host_caret: Caret::default(),
            port: String::new(),
            port_caret: Caret::default(),
            username: String::new(),
            username_caret: Caret::default(),
            password: RedactedText::default(),
            password_caret: Caret::default(),
            pending_name_echo: None,
            pending_host_echo: None,
            pending_port_echo: None,
            pending_username_echo: None,
        }
    }
}

impl ProxiesState {
    /// Synchronize local state with the Host projection.
    pub fn sync(&mut self, view: &ProxiesView) {
        self.sync_at(view, Instant::now());
    }

    /// [`Self::sync`] with an explicit clock (unit tests).
    pub fn sync_at(&mut self, view: &ProxiesView, now: Instant) {
        if !view.visible {
            self.clear();
            return;
        }
        if !self.rendered_open {
            // Fresh open: drop every transient flag from a previous session.
            self.rendered_open = true;
            self.focus = ProxiesManagerFocus::List;
            self.pending = None;
            self.pending_started = None;
            self.inline_error = None;
            self.pending_baseline_rows = 0;
            self.pending_baseline_selected = -1;
            self.pending_status_baseline.clear();
            self.pending_error_baseline.clear();
            self.rendered_editor_open = false;
            self.rendered_editor_seq = 0;
            self.clear_editor_drafts();
        } else {
            self.resolve_pending_from_view(view);
        }
        self.sync_editor_buffers(view);
        self.observe_timeout(now);
    }

    /// Resolve the in-flight call from the Host projection only.
    fn resolve_pending_from_view(&mut self, view: &ProxiesView) {
        let Some(pending) = self.pending else {
            return;
        };
        let mut resolved = false;
        let mut error: Option<String> = None;
        let new_status_kind = view.status_kind_text != self.pending_status_baseline;
        match pending {
            ProxiesPending::SaveEditor => {
                if !view.editor_visible {
                    resolved = true;
                } else if !view.editor_error_text.trim().is_empty()
                    && view.editor_error_text != self.pending_error_baseline
                {
                    resolved = true;
                    error = Some(proxies_host_error_display(&view.editor_error_text));
                }
            }
            ProxiesPending::Duplicate => {
                if view.rows.len() > self.pending_baseline_rows
                    || view.selected_index != self.pending_baseline_selected
                {
                    resolved = true;
                } else if new_status_kind && view.status_kind_text == "proxies-duplicate-failed" {
                    resolved = true;
                    error = Some(proxies_host_error_display(&proxies_status_display(view)));
                }
            }
            ProxiesPending::RemoveRequest => {
                // The Host processed the row-menu pair: either the blocked
                // warning or the red confirmation is now projected.
                if view.remove_confirm_visible || view.remove_blocked {
                    resolved = true;
                } else if new_status_kind
                    && view.status_kind_text == "proxies-remove-requires-selection"
                {
                    // The Host refused to open the remove flow (selection
                    // vanished between dispatch and processing).
                    resolved = true;
                    error = Some(proxies_status_display(view));
                }
            }
            ProxiesPending::RemoveConfirm => {
                if !view.remove_confirm_visible && !view.remove_blocked {
                    resolved = true;
                    if new_status_kind && view.status_kind_text == "proxies-delete-failed" {
                        error = Some(proxies_host_error_display(&proxies_status_display(view)));
                    }
                }
            }
            ProxiesPending::ClearReferences => {
                if !view.remove_blocked {
                    resolved = true;
                    if new_status_kind
                        && view.status_kind_text == "proxies-clear-from-sessions-failed"
                    {
                        error = Some(proxies_host_error_display(&proxies_status_display(view)));
                    }
                } else if new_status_kind
                    && view.status_kind_text == "proxies-clear-from-sessions-failed"
                {
                    resolved = true;
                    error = Some(proxies_host_error_display(&proxies_status_display(view)));
                }
            }
        }
        if resolved {
            self.pending = None;
            self.pending_started = None;
            self.inline_error = error;
        }
    }

    /// Seed / echo-sync the editor buffers from the Host draft.
    fn sync_editor_buffers(&mut self, view: &ProxiesView) {
        if !view.editor_visible || view.remove_confirm_visible || view.remove_blocked {
            self.rendered_editor_open = false;
            self.clear_editor_drafts();
            return;
        }
        if !self.rendered_editor_open || self.rendered_editor_seq != view.editor_session_seq {
            self.rendered_editor_open = true;
            self.rendered_editor_seq = view.editor_session_seq;
            self.editor_focus = ProxiesEditorFocus::Name;
            self.name = view.editor_name_text.clone();
            self.name_caret = Caret::end_of(&self.name);
            self.host = view.editor_host_text.clone();
            self.host_caret = Caret::end_of(&self.host);
            self.port = view.editor_port_text.clone();
            self.port_caret = Caret::end_of(&self.port);
            self.username = view.editor_username_text.clone();
            self.username_caret = Caret::end_of(&self.username);
            // The Host never projects a password (`""`): each editor session
            // starts with an empty local write-only buffer.
            self.password = RedactedText::default();
            self.password_caret = Caret::default();
            self.pending_name_echo = None;
            self.pending_host_echo = None;
            self.pending_port_echo = None;
            self.pending_username_echo = None;
            return;
        }
        sync_echo(
            &mut self.name,
            &mut self.name_caret,
            &view.editor_name_text,
            &mut self.pending_name_echo,
        );
        sync_echo(
            &mut self.host,
            &mut self.host_caret,
            &view.editor_host_text,
            &mut self.pending_host_echo,
        );
        sync_echo(
            &mut self.port,
            &mut self.port_caret,
            &view.editor_port_text,
            &mut self.pending_port_echo,
        );
        sync_echo(
            &mut self.username,
            &mut self.username_caret,
            &view.editor_username_text,
            &mut self.pending_username_echo,
        );
    }

    fn clear_editor_drafts(&mut self) {
        self.name.clear();
        self.name_caret = Caret::default();
        self.host.clear();
        self.host_caret = Caret::default();
        self.port.clear();
        self.port_caret = Caret::default();
        self.username.clear();
        self.username_caret = Caret::default();
        self.password = RedactedText::default();
        self.password_caret = Caret::default();
        self.pending_name_echo = None;
        self.pending_host_echo = None;
        self.pending_port_echo = None;
        self.pending_username_echo = None;
    }

    /// Clear every buffer and transient flag (manager closed).
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Current draft text for an editable field. For the password this is the
    /// write-only clear value: callers must only pass it to the Host update
    /// action, never render or log it.
    #[must_use]
    pub fn draft(&self, field: ProxiesTextField) -> &str {
        match field {
            ProxiesTextField::Name => &self.name,
            ProxiesTextField::Host => &self.host,
            ProxiesTextField::Port => &self.port,
            ProxiesTextField::Username => &self.username,
            ProxiesTextField::Password => self.password.as_str(),
        }
    }

    /// Caret + selection of an editor draft (char indices, for painting and
    /// tests). The password caret is in masked-bullet coordinates (one bullet
    /// per buffer scalar).
    #[must_use]
    pub fn field_caret(&self, field: ProxiesTextField) -> Caret {
        match field {
            ProxiesTextField::Name => self.name_caret,
            ProxiesTextField::Host => self.host_caret,
            ProxiesTextField::Port => self.port_caret,
            ProxiesTextField::Username => self.username_caret,
            ProxiesTextField::Password => self.password_caret,
        }
    }

    /// Context-menu capability snapshot for the focused editor field (task-89).
    /// The write-only password reports `masked = true` so Cut / Copy stay
    /// disabled and the clipboard can never receive the secret; edits are
    /// disabled while a Host call is pending or the editor is not the active
    /// layer.
    #[must_use]
    pub fn text_menu_caps(
        &self,
        view: &ProxiesView,
    ) -> crate::view::text_context_menu::TextMenuCaps {
        use crate::view::text_context_menu::TextMenuCaps;
        if self.pending.is_some() || view.active_layer() != ProxiesLayer::Editor {
            return TextMenuCaps::default();
        }
        let Some(field) = self.editor_focus.field() else {
            return TextMenuCaps::default();
        };
        TextMenuCaps {
            has_selection: self.field_caret(field).has_selection(),
            has_text: !self.draft(field).is_empty(),
            editable: true,
            masked: field.is_password(),
            paste_available: false,
        }
    }

    fn field_parts_mut(&mut self, field: ProxiesTextField) -> (&mut String, &mut Caret) {
        match field {
            ProxiesTextField::Name => (&mut self.name, &mut self.name_caret),
            ProxiesTextField::Host => (&mut self.host, &mut self.host_caret),
            ProxiesTextField::Port => (&mut self.port, &mut self.port_caret),
            ProxiesTextField::Username => (&mut self.username, &mut self.username_caret),
            ProxiesTextField::Password => (&mut self.password.0, &mut self.password_caret),
        }
    }

    /// Record the awaited Host echo for an edited field and drop a stale inline
    /// failure. The write-only password is never echoed.
    fn note_edit(&mut self, field: ProxiesTextField) {
        self.inline_error = None;
        match field {
            ProxiesTextField::Name => self.pending_name_echo = Some(self.name.clone()),
            ProxiesTextField::Host => self.pending_host_echo = Some(self.host.clone()),
            ProxiesTextField::Port => self.pending_port_echo = Some(self.port.clone()),
            ProxiesTextField::Username => self.pending_username_echo = Some(self.username.clone()),
            ProxiesTextField::Password => {}
        }
    }

    /// Insert typed / pasted text at an editor field's caret (replacing any
    /// selection; filtered: single-line for text fields, ASCII digits for the
    /// port). Records the awaited Host echo for echoed fields. Returns `true`
    /// when the draft changed.
    pub fn append_text(&mut self, field: ProxiesTextField, text: &str) -> bool {
        let filtered = match field {
            ProxiesTextField::Port => text.chars().filter(char::is_ascii_digit).collect(),
            _ => filter_single_line_input(text),
        };
        if filtered.is_empty() {
            return false;
        }
        let (buffer, caret) = self.field_parts_mut(field);
        if !text_edit::insert(buffer, caret, &filtered) {
            return false;
        }
        self.note_edit(field);
        true
    }

    /// Backspace in an editor field: remove the selection, or the character
    /// before the caret. Returns `true` when the draft changed.
    pub fn backspace(&mut self, field: ProxiesTextField) -> bool {
        let (buffer, caret) = self.field_parts_mut(field);
        if !text_edit::backspace(buffer, caret) {
            return false;
        }
        self.note_edit(field);
        true
    }

    /// Delete forward in an editor field: remove the selection, or the
    /// character at the caret. Returns `true` when the draft changed.
    pub fn delete_text(&mut self, field: ProxiesTextField) -> bool {
        let (buffer, caret) = self.field_parts_mut(field);
        if !text_edit::delete(buffer, caret) {
            return false;
        }
        self.note_edit(field);
        true
    }

    /// Move an editor field's caret (Left/Right/Home/End/word jumps); with
    /// `extend` (Shift held) the selection anchor is kept. Local only.
    pub fn move_caret(&mut self, field: ProxiesTextField, motion: Motion, extend: bool) -> bool {
        let (buffer, caret) = self.field_parts_mut(field);
        text_edit::move_caret(buffer, caret, motion, extend)
    }

    /// Select all text in an editor field (Ctrl+A).
    pub fn select_all(&mut self, field: ProxiesTextField) -> bool {
        let (buffer, caret) = self.field_parts_mut(field);
        text_edit::select_all(buffer, caret)
    }

    /// Selected text of an editor field for Ctrl+C, if copying is allowed. The
    /// masked write-only password never returns its text: masked copy is a
    /// strict no-op so the clipboard can never receive a secret.
    #[must_use]
    pub fn copy_selection(&self, field: ProxiesTextField) -> Option<String> {
        if field.is_password() {
            return None;
        }
        self.field_caret(field)
            .selection(self.draft(field))
            .map(str::to_owned)
    }

    /// Cut an editor field's selection for Ctrl+X: returns the removed text and
    /// records the awaited echo. Masked fields are a strict no-op (the password
    /// is never cut to the clipboard).
    pub fn cut_selection(&mut self, field: ProxiesTextField) -> Option<String> {
        if field.is_password() {
            return None;
        }
        let (buffer, caret) = self.field_parts_mut(field);
        let cut = text_edit::cut(buffer, caret)?;
        self.note_edit(field);
        Some(cut)
    }

    /// Start a pending `save_proxy_editor` call. Requires the Host-projected
    /// editor to be open with `proxies_editor_save_enabled`, no higher layer
    /// and no call already in flight.
    pub fn begin_save(&mut self, view: &ProxiesView, now: Instant) -> bool {
        if self.pending.is_some()
            || view.active_layer() != ProxiesLayer::Editor
            || !view.editor_save_enabled
        {
            return false;
        }
        self.pending = Some(ProxiesPending::SaveEditor);
        self.pending_started = Some(now);
        self.pending_error_baseline = view.editor_error_text.clone();
        self.pending_status_baseline = view.status_kind_text.clone();
        self.inline_error = None;
        true
    }

    /// Start a pending duplicate (two-call Host sequence). Requires a real Host
    /// selection and the manager layer.
    pub fn begin_duplicate(&mut self, view: &ProxiesView, now: Instant) -> bool {
        if self.pending.is_some()
            || view.active_layer() != ProxiesLayer::Manager
            || !view.has_selection()
        {
            return false;
        }
        self.pending = Some(ProxiesPending::Duplicate);
        self.pending_started = Some(now);
        self.pending_baseline_rows = view.rows.len();
        self.pending_baseline_selected = view.selected_index;
        self.pending_status_baseline = view.status_kind_text.clone();
        self.inline_error = None;
        true
    }

    /// Start the pending two-call remove request
    /// (`prepare_proxy_context_menu([index])` → `remove_proxy_from_menu`).
    /// Requires a real Host selection and the manager layer; the resolved
    /// projection is the Host-projected remove confirmation (`remove_confirm_visible`)
    /// or blocked warning (`remove_blocked`).
    pub fn begin_remove_request(&mut self, view: &ProxiesView, now: Instant) -> bool {
        if self.pending.is_some()
            || view.active_layer() != ProxiesLayer::Manager
            || !view.has_selection()
        {
            return false;
        }
        self.pending = Some(ProxiesPending::RemoveRequest);
        self.pending_started = Some(now);
        self.pending_baseline_rows = view.rows.len();
        self.pending_baseline_selected = view.selected_index;
        self.pending_status_baseline = view.status_kind_text.clone();
        self.inline_error = None;
        true
    }

    /// Start a pending `confirm_proxy_remove`. Requires the Host-projected red
    /// confirmation (never the blocked warning) and a real selection.
    pub fn begin_remove_confirm(&mut self, view: &ProxiesView, now: Instant) -> bool {
        if self.pending.is_some()
            || view.active_layer() != ProxiesLayer::RemoveConfirm
            || !view.has_selection()
        {
            return false;
        }
        self.pending = Some(ProxiesPending::RemoveConfirm);
        self.pending_started = Some(now);
        self.pending_status_baseline = view.status_kind_text.clone();
        self.inline_error = None;
        true
    }

    /// Start a pending `set_referencing_sessions_to_no_proxy`. Requires the
    /// Host-projected blocked warning and a real selection.
    pub fn begin_clear_references(&mut self, view: &ProxiesView, now: Instant) -> bool {
        if self.pending.is_some()
            || view.active_layer() != ProxiesLayer::RemoveBlocked
            || !view.has_selection()
        {
            return false;
        }
        self.pending = Some(ProxiesPending::ClearReferences);
        self.pending_started = Some(now);
        self.pending_status_baseline = view.status_kind_text.clone();
        self.inline_error = None;
        true
    }

    /// Resolve an in-flight call from the worker's failure status text
    /// (`"<method>: <detail>"`). Other status sentences are ignored.
    pub fn observe_status(&mut self, status_text: &str) {
        let Some(pending) = self.pending else {
            return;
        };
        let Some(detail) = pending.status_detail(status_text) else {
            return;
        };
        self.pending = None;
        self.pending_started = None;
        self.inline_error = Some(pending.error_message(detail));
    }

    /// Drop an in-flight call that has not resolved within [`PROXIES_TIMEOUT`];
    /// the active layer stays open with an inline failure and nothing is
    /// assumed changed.
    pub fn observe_timeout(&mut self, now: Instant) {
        let Some(pending) = self.pending else {
            return;
        };
        let expired = self
            .pending_started
            .is_some_and(|started| now.saturating_duration_since(started) >= PROXIES_TIMEOUT);
        if expired {
            self.pending = None;
            self.pending_started = None;
            self.inline_error = Some(proxies_tr(pending.timeout_message()).to_owned());
        }
    }
}

fn sync_echo(
    draft: &mut String,
    caret: &mut Caret,
    projected: &str,
    pending_echo: &mut Option<String>,
) {
    match pending_echo {
        Some(expected) if projected == expected => {
            *pending_echo = None;
        }
        Some(_) => {}
        None => {
            if *draft != projected {
                *draft = projected.to_owned();
                // Host-initiated adoption of a changed value: caret at its end.
                *caret = Caret::end_of(draft);
            }
        }
    }
}

fn filter_single_line_input(text: &str) -> String {
    text.chars()
        .filter(|character| !character.is_control())
        .collect()
}

// ---------------------------------------------------------------------------
// Keyboard router (pure)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProxiesKeyMods {
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    pub platform: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProxiesKeyIntent {
    /// Swallow the key, do nothing.
    Ignore,
    /// Esc in the manager: `close_proxies_manager`.
    CloseManager,
    /// Esc / cancel in the remove layer: `cancel_proxy_remove` or
    /// `dismiss_proxy_remove_warning` (per Host flags).
    CancelRemove,
    /// Esc / cancel in the editor: `cancel_proxy_editor` (manager stays open).
    CancelEditor,
    /// Enter in an editor text field or on Save when the Host projects
    /// `proxies_editor_save_enabled`; `save_proxy_editor`.
    SubmitEditor,
    /// Enter / Space on the focused manager button or editor button / toggle /
    /// protocol.
    ActivateFocus,
    /// Append text to the focused editable field.
    AppendText(String),
    /// Backspace in the focused editable field.
    Backspace,
    /// Delete forward in the focused editable field.
    Delete,
    /// Ctrl+V into the focused editable field.
    Paste,
    /// Ctrl+A: select the whole focused editable field.
    SelectAll,
    /// Ctrl+C: copy the focused field's selection.
    Copy,
    /// Ctrl+X: cut the focused field's selection.
    Cut,
    /// Move the caret in the focused editable field (`extend` = Shift held).
    MoveCaret(Motion, bool),
    FocusNext,
    FocusPrev,
    /// Move the Host selection by `delta` rows (Up = -1, Down = +1).
    MoveSelection(isize),
    /// Cycle the editor protocol by `delta` (Left = -1, Right = +1).
    CycleProtocol(i32),
    /// Enter / Space on the DNS toggle.
    ToggleDns,
}

/// Pure key router: maps a keydown plus the current view / local state to one
/// intent. Every key in every Proxies layer yields an intent (never leaks);
/// pending calls and the remove layer deliberately produce only safe intents
/// (no confirm on Enter / Space).
#[must_use]
pub fn proxies_key_intent(
    view: &ProxiesView,
    state: &ProxiesState,
    key: &str,
    key_char: Option<&str>,
    prefer_character_input: bool,
    mods: ProxiesKeyMods,
) -> ProxiesKeyIntent {
    if state.pending.is_some() {
        return ProxiesKeyIntent::Ignore;
    }
    let layer = view.active_layer();
    let editable = layer == ProxiesLayer::Editor && state.editor_focus.field().is_some();
    // Dead keys / compose starts follow the other GPUI modals: only AltGr
    // (Ctrl+Alt) appends its produced character; compose starts are swallowed.
    if let Some(text) =
        quick_connect_prefer_text(prefer_character_input, mods.control, mods.alt, key_char)
    {
        return match (editable, text) {
            (true, Some(text)) => ProxiesKeyIntent::AppendText(text.to_owned()),
            _ => ProxiesKeyIntent::Ignore,
        };
    }
    if mods.control || mods.alt || mods.platform {
        let plain_ctrl = mods.control && !mods.alt && !mods.platform;
        let letter = |target: char| {
            let target = target.to_string();
            key.eq_ignore_ascii_case(&target)
                || key_char.is_some_and(|ch| ch.eq_ignore_ascii_case(&target))
        };
        if plain_ctrl && editable {
            if letter('v') {
                return ProxiesKeyIntent::Paste;
            }
            if letter('a') {
                return ProxiesKeyIntent::SelectAll;
            }
            if letter('c') {
                return ProxiesKeyIntent::Copy;
            }
            if letter('x') {
                return ProxiesKeyIntent::Cut;
            }
            // Ctrl+arrows / Ctrl+Home / Ctrl+End: word / edge jumps; with Shift
            // they extend the selection.
            let motion = match key {
                "left" | "arrowleft" | "arrow_left" => Some(Motion::WordLeft),
                "right" | "arrowright" | "arrow_right" => Some(Motion::WordRight),
                "home" => Some(Motion::Home),
                "end" => Some(Motion::End),
                _ => None,
            };
            if let Some(motion) = motion {
                return ProxiesKeyIntent::MoveCaret(motion, mods.shift);
            }
        }
        return ProxiesKeyIntent::Ignore;
    }
    match layer {
        ProxiesLayer::Hidden => ProxiesKeyIntent::Ignore,
        ProxiesLayer::RemoveBlocked | ProxiesLayer::RemoveConfirm => match key {
            // Enter / Space / Tab / printable keys do nothing here: only the
            // red `移除` mouse click reaches `confirm_proxy_remove`.
            "escape" | "esc" => ProxiesKeyIntent::CancelRemove,
            _ => ProxiesKeyIntent::Ignore,
        },
        ProxiesLayer::Editor => match key {
            "escape" | "esc" => ProxiesKeyIntent::CancelEditor,
            "tab" => {
                if mods.shift {
                    ProxiesKeyIntent::FocusPrev
                } else {
                    ProxiesKeyIntent::FocusNext
                }
            }
            "backspace" | "bs" if editable => ProxiesKeyIntent::Backspace,
            "delete" | "del" if editable => ProxiesKeyIntent::Delete,
            "left" | "arrowleft" | "arrow_left" if editable => {
                ProxiesKeyIntent::MoveCaret(Motion::Left, mods.shift)
            }
            "right" | "arrowright" | "arrow_right" if editable => {
                ProxiesKeyIntent::MoveCaret(Motion::Right, mods.shift)
            }
            "home" if editable => ProxiesKeyIntent::MoveCaret(Motion::Home, mods.shift),
            "end" if editable => ProxiesKeyIntent::MoveCaret(Motion::End, mods.shift),
            "space" if editable => ProxiesKeyIntent::AppendText(" ".to_owned()),
            "enter" | "return" if editable => {
                if view.editor_save_enabled {
                    ProxiesKeyIntent::SubmitEditor
                } else {
                    ProxiesKeyIntent::Ignore
                }
            }
            "enter" | "return" | "space" => match state.editor_focus {
                ProxiesEditorFocus::Protocol => ProxiesKeyIntent::CycleProtocol(1),
                ProxiesEditorFocus::Dns => ProxiesKeyIntent::ToggleDns,
                ProxiesEditorFocus::Save | ProxiesEditorFocus::Cancel => {
                    ProxiesKeyIntent::ActivateFocus
                }
                ProxiesEditorFocus::Name
                | ProxiesEditorFocus::Host
                | ProxiesEditorFocus::Port
                | ProxiesEditorFocus::Username
                | ProxiesEditorFocus::Password => ProxiesKeyIntent::Ignore,
            },
            "left" | "arrowleft" | "arrow_left" | "up" | "arrowup" | "arrow_up"
                if state.editor_focus == ProxiesEditorFocus::Protocol =>
            {
                ProxiesKeyIntent::CycleProtocol(-1)
            }
            "right" | "arrowright" | "arrow_right" | "down" | "arrowdown" | "arrow_down"
                if state.editor_focus == ProxiesEditorFocus::Protocol =>
            {
                ProxiesKeyIntent::CycleProtocol(1)
            }
            _ => {
                if editable {
                    if let Some(text) = key_char.filter(|text| !text.is_empty()) {
                        ProxiesKeyIntent::AppendText(text.to_owned())
                    } else if key.chars().count() == 1 {
                        ProxiesKeyIntent::AppendText(key.to_owned())
                    } else {
                        ProxiesKeyIntent::Ignore
                    }
                } else {
                    ProxiesKeyIntent::Ignore
                }
            }
        },
        ProxiesLayer::Manager => match key {
            "escape" | "esc" => ProxiesKeyIntent::CloseManager,
            "tab" => {
                if mods.shift {
                    ProxiesKeyIntent::FocusPrev
                } else {
                    ProxiesKeyIntent::FocusNext
                }
            }
            "down" | "arrowdown" | "arrow_down" => ProxiesKeyIntent::MoveSelection(1),
            "up" | "arrowup" | "arrow_up" => ProxiesKeyIntent::MoveSelection(-1),
            "enter" | "return" | "space" => ProxiesKeyIntent::ActivateFocus,
            _ => ProxiesKeyIntent::Ignore,
        },
    }
}

/// Next Host selection for a `delta` move over the projected rows (wrapping).
/// `None` when no rows exist.
#[must_use]
pub fn proxies_next_selection(view: &ProxiesView, delta: isize) -> Option<i32> {
    let len = view.rows.len();
    if len == 0 {
        return None;
    }
    let len = len as isize;
    let current = view.selected_position().map(|position| position as isize);
    let next = match current {
        Some(position) => (position + delta).rem_euclid(len) as usize,
        None if delta >= 0 => 0,
        None => (len - 1) as usize,
    };
    Some(i32::try_from(next).unwrap_or(i32::MAX))
}

/// Cycle keyboard focus across [`PROXIES_FOCUS_ORDER`].
#[must_use]
pub fn proxies_next_focus(current: ProxiesManagerFocus, forward: bool) -> ProxiesManagerFocus {
    let index = PROXIES_FOCUS_ORDER
        .iter()
        .position(|candidate| *candidate == current)
        .unwrap_or(0) as isize;
    let len = PROXIES_FOCUS_ORDER.len() as isize;
    let delta = if forward { 1 } else { -1 };
    PROXIES_FOCUS_ORDER[((index + delta).rem_euclid(len)) as usize]
}

/// Cycle editor focus across [`PROXIES_EDITOR_FOCUS_ORDER`].
#[must_use]
pub fn proxies_next_editor_focus(current: ProxiesEditorFocus, forward: bool) -> ProxiesEditorFocus {
    let index = PROXIES_EDITOR_FOCUS_ORDER
        .iter()
        .position(|candidate| *candidate == current)
        .unwrap_or(0) as isize;
    let len = PROXIES_EDITOR_FOCUS_ORDER.len() as isize;
    let delta = if forward { 1 } else { -1 };
    PROXIES_EDITOR_FOCUS_ORDER[((index + delta).rem_euclid(len)) as usize]
}

/// Cycle the protocol index by `delta` (0..=3; wraps).
#[must_use]
pub fn proxies_next_protocol(view: &ProxiesView, delta: i32) -> i32 {
    (view.normalized_protocol_index() + delta).rem_euclid(PROXIES_PROTOCOLS.len() as i32)
}

// ---------------------------------------------------------------------------
// Visual helpers (v2 Theme; same idiom as the other GPUI modal cards)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProxiesButtonKind {
    Primary,
    Secondary,
    Critical,
}

fn proxies_close_button(
    id: &'static str,
    aria_label: &'static str,
    enabled: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let mut el = div()
        .id(id)
        .role(Role::Button)
        .aria_label(aria_label)
        .size(px(24.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_sm()
        .text_color(theme.text_muted)
        .child("×");
    if enabled {
        el = el
            .cursor_pointer()
            .hover(move |style| style.bg(theme.hover_bg).text_color(theme.text_primary))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, window, cx| {
                    cx.stop_propagation();
                    on_click(this, window, cx);
                }),
            );
    } else {
        el = el.opacity(0.35).cursor_not_allowed();
    }
    el
}

#[allow(clippy::too_many_arguments)]
fn proxies_button(
    id: &'static str,
    label: SharedString,
    kind: ProxiesButtonKind,
    enabled: bool,
    focused: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let mut button = div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
        // E4: real AccessKit disabled state while the action is gated.
        .aria_disabled(!enabled)
        .h(px(28.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .px_3()
        .rounded_md()
        .border_1()
        .text_xs();
    button = match kind {
        ProxiesButtonKind::Primary => button
            .bg(theme.accent)
            .text_color(theme.accent_text)
            .font_weight(FontWeight::SEMIBOLD)
            .border_color(if focused {
                theme.focus_ring
            } else {
                theme.accent
            }),
        ProxiesButtonKind::Secondary => button
            .bg(if focused && enabled {
                theme.accent_soft
            } else {
                theme.control_bg
            })
            .text_color(if focused && enabled {
                theme.text_primary
            } else {
                theme.text_secondary
            })
            .border_color(if focused && enabled {
                theme.focus_ring
            } else {
                theme.border
            }),
        ProxiesButtonKind::Critical => button
            .bg(theme.critical)
            .text_color(theme.accent_text)
            .font_weight(FontWeight::SEMIBOLD)
            .border_color(if focused && enabled {
                theme.focus_ring
            } else {
                theme.critical
            }),
    };
    if enabled {
        button = button
            .cursor_pointer()
            .hover(move |style| match kind {
                ProxiesButtonKind::Primary => style.bg(theme.accent_hover),
                ProxiesButtonKind::Secondary => style
                    .bg(theme.control_hover_bg)
                    .text_color(theme.text_primary),
                ProxiesButtonKind::Critical => style.opacity(0.9),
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
    accessibility::with_tooltip(button.child(label.clone()), label, theme)
}

fn proxies_error_line(text: &str, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_row()
        .items_start()
        .gap_1p5()
        .w_full()
        .min_w_0()
        .flex_none()
        .child(
            div()
                .flex_none()
                .child(icons::icon("warning", 13.0, theme.critical)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .whitespace_normal()
                .text_xs()
                .text_color(theme.critical)
                .child(SharedString::from(text.trim().to_owned())),
        )
}

fn proxies_hint(text: impl Into<SharedString>, theme: &Theme) -> Div {
    div()
        .w_full()
        .min_w_0()
        .whitespace_normal()
        .flex_none()
        .text_xs()
        .text_color(theme.text_muted)
        .child(text.into())
}

fn proxies_scrim(
    id: &'static str,
    card: Stateful<Div>,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_backdrop: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .p_4()
        .bg(theme.scrim)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _ev, window, cx| {
                cx.stop_propagation();
                on_backdrop(this, window, cx);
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

fn toolbar_button_id(button: ProxiesToolbarButton) -> &'static str {
    match button {
        ProxiesToolbarButton::New => "proxies-btn-new",
        ProxiesToolbarButton::Edit => "proxies-btn-edit",
        ProxiesToolbarButton::Duplicate => "proxies-btn-duplicate",
        ProxiesToolbarButton::Test => "proxies-btn-test",
        ProxiesToolbarButton::Remove => "proxies-btn-remove",
        ProxiesToolbarButton::Close => "proxies-btn-close",
    }
}

const COL_NAME: f32 = 140.0;
const COL_PROTOCOL: f32 = 88.0;
const COL_ADDRESS: f32 = 144.0;
const COL_USERNAME: f32 = 96.0;
const COL_PASSWORD: f32 = 76.0;
const COL_DNS: f32 = 72.0;

fn proxies_header_cell(label: &'static str, width: f32, theme: &Theme) -> Div {
    div()
        .w(px(width))
        .flex_none()
        .text_size(px(11.0))
        .text_color(theme.text_muted)
        .child(label)
}

fn proxies_table_cell(
    text: impl Into<SharedString>,
    width: f32,
    muted: bool,
    mono: bool,
    theme: &Theme,
) -> Div {
    let mut cell = div()
        .w(px(width))
        .flex_none()
        .min_w_0()
        .truncate()
        .text_size(px(12.0))
        .text_color(if muted {
            theme.text_muted
        } else {
            theme.text_secondary
        });
    if mono {
        cell = cell.font_family("Consolas");
    }
    cell.child(text.into())
}

fn password_badge(stored: bool, theme: &Theme) -> Div {
    if stored {
        div()
            .flex_none()
            .px_1p5()
            .py_0p5()
            .rounded_sm()
            .bg(theme.accent_soft)
            .text_size(px(11.0))
            .text_color(theme.accent)
            .child(proxies_tr("Stored"))
    } else {
        div()
            .flex_none()
            .text_size(px(12.0))
            .text_color(theme.text_muted)
            .child("—")
    }
}

// ---------------------------------------------------------------------------
// Editor feedback slot (outside the scrolling form)
// ---------------------------------------------------------------------------

/// Text content of the editor's non-scrolling feedback slot: the inline / Host
/// save error and the test hint/result. Kept pure so tests can verify the
/// precedence and localization without a GPUI window.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProxiesEditorFeedbackContent {
    /// Localized save failure, if any (local pending error wins over the Host
    /// `proxies_editor_error_text`, matching the previous inline behavior).
    pub error: Option<String>,
    /// Test hint (“正在测试所选代理…”) or localized `测试结果：…` line.
    pub test: Option<String>,
}

/// Plan the editor feedback slot content. BUG-14-B: the rendered block is a
/// `flex_none` sibling **outside** `proxies-editor-body` / the scrolling form
/// and directly above the footer divider, so a Host save error (or test
/// result/hint) is always fully visible at the fixed 640×440 card height.
#[must_use]
pub fn proxies_editor_feedback_content(
    view: &ProxiesView,
    inline_error: Option<&str>,
) -> ProxiesEditorFeedbackContent {
    let local_error = inline_error
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned);
    let error = local_error.or_else(|| {
        if view.editor_error_text.trim().is_empty() {
            None
        } else {
            Some(proxies_host_error_display(&view.editor_error_text))
        }
    });
    let test = if view.test_in_flight && view.test_result_text.trim().is_empty() {
        Some(proxies_tr("Testing the selected proxy…").to_owned())
    } else {
        let mapped = proxies_test_result_display(&view.test_result_text);
        if mapped.is_empty() {
            None
        } else {
            Some(proxies_fmt("Test result: {0}", &[mapped.as_str()]))
        }
    };
    ProxiesEditorFeedbackContent { error, test }
}

/// Build the editor feedback block. Returns `None` when both the error and the
/// test hint/result are empty (nothing is reserved then). The block is
/// `flex_none`, so it reserves its full vertical space above the footer and is
/// rendered outside the `overflow_y_scroll` form/body.
fn proxies_editor_feedback(
    view: &ProxiesView,
    inline_error: Option<&str>,
    theme: &Theme,
) -> Option<Stateful<Div>> {
    let content = proxies_editor_feedback_content(view, inline_error);
    if content.error.is_none() && content.test.is_none() {
        return None;
    }
    let mut block = div()
        .id("proxies-editor-feedback")
        .flex()
        .flex_col()
        .gap_1()
        .w_full()
        .min_w_0()
        .flex_none()
        .px_5()
        .pb_2();
    if let Some(error) = content.error.as_deref() {
        block = block.child(proxies_error_line(error, theme));
    }
    if let Some(test) = content.test.as_deref() {
        let testing_hint = test == proxies_tr("Testing the selected proxy…");
        block = block.child(
            div()
                .id("proxies-editor-test-result")
                .w_full()
                .min_w_0()
                .whitespace_normal()
                .flex_none()
                .text_xs()
                .when(!testing_hint, |el| el.font_family("Consolas"))
                .text_color(if testing_hint {
                    theme.text_muted
                } else if proxies_test_failed(view) {
                    theme.critical
                } else {
                    theme.text_secondary
                })
                .child(SharedString::from(test.to_owned())),
        );
    }
    Some(block)
}

// ---------------------------------------------------------------------------
// ShellView integration: state + dispatch helpers
// ---------------------------------------------------------------------------

/// Emit a planned action sequence to `emit` in order. This is the exact loop
/// [`ShellView::proxies_activate_button`] uses; it never vetoes an action
/// because the caller already set the pending guard while planning
/// (`proxies_button_actions`). Returns the number of actions emitted.
fn proxies_emit_sequence(
    actions: impl IntoIterator<Item = ShellAction>,
    mut emit: impl FnMut(ShellAction),
) -> usize {
    let mut emitted = 0;
    for action in actions {
        emit(action);
        emitted += 1;
    }
    emitted
}

/// Plan one manager toolbar button activation: validate enablement against the
/// Host rows / selection / test flags and the local pending guard, enter the
/// pending state where the button starts an in-flight Host call, and return the
/// exact actions to dispatch *in order*.
///
/// [`ShellView::proxies_activate_button`] (mouse click AND keyboard Enter /
/// Space) delegates here, then emits the returned plan unconditionally through
/// [`proxies_emit_sequence`]. Keeping the
/// pending transition and the action list together is what makes Duplicate and
/// Remove emit their two-call pair after `begin_duplicate` /
/// `begin_remove_request` set the pending guard.
fn proxies_button_actions(
    state: &mut ProxiesState,
    view: &ProxiesView,
    button: ProxiesToolbarButton,
    now: Instant,
) -> Vec<ShellAction> {
    let pending = state.pending.is_some();
    if !proxies_toolbar_enabled(view, pending, button) {
        return Vec::new();
    }
    match button {
        ProxiesToolbarButton::New => vec![start_new_proxy_action()],
        ProxiesToolbarButton::Edit => {
            if view.has_selection() {
                vec![begin_edit_proxy_action()]
            } else {
                Vec::new()
            }
        }
        ProxiesToolbarButton::Duplicate => {
            let Some(index) = view.selected_row_index() else {
                return Vec::new();
            };
            if !state.begin_duplicate(view, now) {
                return Vec::new();
            }
            duplicate_proxy_context_actions(index).into_iter().collect()
        }
        ProxiesToolbarButton::Test => {
            if view.has_selection() && !view.test_in_flight {
                vec![test_selected_proxy_action()]
            } else {
                Vec::new()
            }
        }
        ProxiesToolbarButton::Remove => {
            let Some(index) = view.selected_row_index() else {
                return Vec::new();
            };
            if !state.begin_remove_request(view, now) {
                return Vec::new();
            }
            request_proxy_remove_context_actions(index)
                .into_iter()
                .collect()
        }
        ProxiesToolbarButton::Close => vec![close_proxies_manager_action()],
    }
}

impl ShellView {
    /// The Host owns `proxies_modal_visible`; rows and editor drafts are
    /// projected even while hidden, so every render / key / input gate checks
    /// this.
    pub(crate) fn proxies_visible(&self) -> bool {
        self.state().proxies.visible
    }

    /// Resolve a pending call / timeout from the latest worker status text.
    pub(crate) fn observe_proxies_status(&mut self) {
        let status_text = self.state().status.status_text.clone();
        let now = Instant::now();
        self.proxies.observe_status(&status_text);
        self.proxies.observe_timeout(now);
    }

    /// Dispatch one Host action from the Proxies modal while no call is in
    /// flight.
    fn proxies_emit(&mut self, action: ShellAction, window: &mut Window, cx: &mut Context<Self>) {
        if self.proxies.pending.is_some() {
            return;
        }
        self.proxies.inline_error = None;
        self.dispatch(action, window, cx);
        cx.notify();
    }

    /// Esc / × / backdrop / Close on the manager: Host `close_proxies_manager`.
    fn proxies_request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.proxies.pending.is_some() {
            return;
        }
        self.proxies_emit(close_proxies_manager_action(), window, cx);
    }

    /// Mouse click or keyboard activation of a manager toolbar button. Plans
    /// enablement + pending + exact actions in [`proxies_button_actions`], then
    /// emits the plan unconditionally (no pending veto after planning).
    fn proxies_activate_button(
        &mut self,
        button: ProxiesToolbarButton,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.state().proxies.clone();
        let actions = proxies_button_actions(&mut self.proxies, &view, button, Instant::now());
        if actions.is_empty() {
            return;
        }
        self.proxies.inline_error = None;
        // Dispatch the plan unconditionally: the pending guard was asserted
        // while planning (`Duplicate` / `Remove` set it before returning their
        // two-call pair). Never re-check `pending` here or the pair is lost.
        proxies_emit_sequence(actions, |action| self.dispatch(action, window, cx));
        cx.notify();
    }

    /// Cancel / dismiss the Host remove layer: `dismiss_proxy_remove_warning`
    /// for the blocked warning, `cancel_proxy_remove` for the confirmation.
    fn proxies_cancel_remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.proxies.pending.is_some() {
            return;
        }
        let view = self.state().proxies.clone();
        self.proxies_emit(cancel_remove_layer_action(&view), window, cx);
    }

    /// Red confirm button (mouse only): `confirm_proxy_remove` under a pending
    /// guard. Enter / Space never reach this method.
    fn proxies_commit_remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.proxies.pending.is_some() {
            return;
        }
        let view = self.state().proxies.clone();
        let now = Instant::now();
        if !self.proxies.begin_remove_confirm(&view, now) {
            return;
        }
        self.dispatch(confirm_proxy_remove_action(), window, cx);
        cx.notify();
    }

    /// Blocked warning explicit migration action:
    /// `set_referencing_sessions_to_no_proxy` under a pending guard.
    fn proxies_clear_references(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.proxies.pending.is_some() {
            return;
        }
        let view = self.state().proxies.clone();
        let now = Instant::now();
        if !self.proxies.begin_clear_references(&view, now) {
            return;
        }
        self.dispatch(set_referencing_sessions_to_no_proxy_action(), window, cx);
        cx.notify();
    }

    /// Esc / × / Cancel / backdrop of the editor: `cancel_proxy_editor`.
    fn proxies_cancel_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.proxies.pending.is_some() {
            return;
        }
        self.proxies_emit(cancel_proxy_editor_action(), window, cx);
    }

    /// Save / Enter in the editor: `save_proxy_editor` under a pending guard.
    fn proxies_submit_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.proxies.pending.is_some() {
            return;
        }
        let view = self.state().proxies.clone();
        let now = Instant::now();
        if !self.proxies.begin_save(&view, now) {
            return;
        }
        self.dispatch(save_proxy_editor_action(), window, cx);
        cx.notify();
    }

    /// Mouse / keyboard protocol choice: `select_proxy_editor_protocol([index])`
    /// with a JSON integer 0..=3.
    fn proxies_select_protocol(&mut self, index: i32, window: &mut Window, cx: &mut Context<Self>) {
        if self.proxies.pending.is_some() {
            return;
        }
        if self.proxies.editor_focus != ProxiesEditorFocus::Protocol {
            self.proxies.editor_focus = ProxiesEditorFocus::Protocol;
            cx.notify();
        }
        let view = self.state().proxies.clone();
        if view.active_layer() != ProxiesLayer::Editor
            || !(0..PROXIES_PROTOCOLS.len() as i32).contains(&index)
            || index == view.editor_protocol_index
        {
            return;
        }
        self.proxies_emit(select_proxy_editor_protocol_action(index), window, cx);
    }

    /// Cycle protocol from the keyboard.
    fn proxies_cycle_protocol(&mut self, delta: i32, window: &mut Window, cx: &mut Context<Self>) {
        if self.proxies.pending.is_some() {
            return;
        }
        let view = self.state().proxies.clone();
        if view.active_layer() != ProxiesLayer::Editor {
            return;
        }
        let next = proxies_next_protocol(&view, delta);
        self.proxies_select_protocol(next, window, cx);
    }

    /// DNS toggle: `toggle_proxy_editor_dns`.
    fn proxies_toggle_dns(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.proxies.pending.is_some() {
            return;
        }
        let view = self.state().proxies.clone();
        if view.active_layer() != ProxiesLayer::Editor {
            return;
        }
        if self.proxies.editor_focus != ProxiesEditorFocus::Dns {
            self.proxies.editor_focus = ProxiesEditorFocus::Dns;
        }
        self.proxies_emit(toggle_proxy_editor_dns_action(), window, cx);
    }

    /// Mouse click on an editor field: keyboard focus only, no Host call.
    fn proxies_focus_editor(&mut self, focus: ProxiesEditorFocus, cx: &mut Context<Self>) {
        if self.proxies.pending.is_some() {
            return;
        }
        if self.proxies.editor_focus != focus {
            self.proxies.editor_focus = focus;
            cx.notify();
        }
    }

    /// The focused editor text field, or `None` while a call is pending or the
    /// editor is not the active layer.
    fn proxies_active_field(&self) -> Option<ProxiesTextField> {
        if self.proxies.pending.is_some()
            || self.state().proxies.active_layer() != ProxiesLayer::Editor
        {
            return None;
        }
        self.proxies.editor_focus.field()
    }

    /// Push the focused field's full current value to the Host
    /// (`update_proxy_editor_*`) and re-render.
    fn proxies_sync_field(
        &mut self,
        field: ProxiesTextField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let value = self.proxies.draft(field).to_owned();
        let action = update_proxy_editor_field_action(field, &value);
        self.dispatch(action, window, cx);
        cx.notify();
    }

    /// Append typed / pasted text to the focused editable field and sync the
    /// full new value to the Host (`update_proxy_editor_*([text])`).
    fn proxies_append_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.proxies_active_field() else {
            return;
        };
        if self.proxies.append_text(field, text) {
            self.proxies_sync_field(field, window, cx);
        }
    }

    /// Backspace in the focused editable field, syncing the full new value.
    fn proxies_backspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.proxies_active_field() else {
            return;
        };
        if self.proxies.backspace(field) {
            self.proxies_sync_field(field, window, cx);
        }
    }

    /// Delete forward in the focused editable field, syncing the full value.
    fn proxies_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.proxies_active_field() else {
            return;
        };
        if self.proxies.delete_text(field) {
            self.proxies_sync_field(field, window, cx);
        }
    }

    /// Caret movement / selection in the focused field (local only; no Host
    /// call — the buffer text does not change).
    fn proxies_move_caret(&mut self, motion: Motion, extend: bool, cx: &mut Context<Self>) {
        let Some(field) = self.proxies_active_field() else {
            return;
        };
        if self.proxies.move_caret(field, motion, extend) {
            cx.notify();
        }
    }

    /// Ctrl+A in the focused editable field (local only).
    fn proxies_select_all(&mut self, cx: &mut Context<Self>) {
        let Some(field) = self.proxies_active_field() else {
            return;
        };
        if self.proxies.select_all(field) {
            cx.notify();
        }
    }

    /// Ctrl+C in the focused editable field: copy the selection.
    fn proxies_copy(&mut self, cx: &mut Context<Self>) {
        let Some(field) = self.proxies_active_field() else {
            return;
        };
        if let Some(text) = self.proxies.copy_selection(field) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    /// Ctrl+X in the focused editable field: cut the selection to the clipboard
    /// and sync the full new value to the Host.
    fn proxies_cut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.proxies_active_field() else {
            return;
        };
        if let Some(text) = self.proxies.cut_selection(field) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.proxies_sync_field(field, window, cx);
        }
    }

    fn proxies_cycle_focus(&mut self, forward: bool, cx: &mut Context<Self>) {
        let view = self.state().proxies.clone();
        match view.active_layer() {
            ProxiesLayer::Editor => {
                let next = proxies_next_editor_focus(self.proxies.editor_focus, forward);
                if next != self.proxies.editor_focus {
                    self.proxies.editor_focus = next;
                    cx.notify();
                }
            }
            ProxiesLayer::Manager => {
                let next = proxies_next_focus(self.proxies.focus, forward);
                if next != self.proxies.focus {
                    self.proxies.focus = next;
                    cx.notify();
                }
            }
            _ => {}
        }
    }

    /// Enter / Space on the focused control: manager toolbar button, or editor
    /// protocol / DNS / Save / Cancel. Never confirms a destructive removal.
    fn proxies_activate_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.proxies.pending.is_some() {
            return;
        }
        let view = self.state().proxies.clone();
        match view.active_layer() {
            ProxiesLayer::Manager => {
                if let Some(button) = self.proxies.focus.toolbar_button() {
                    self.proxies_activate_button(button, window, cx);
                }
            }
            ProxiesLayer::Editor => match self.proxies.editor_focus {
                ProxiesEditorFocus::Protocol => self.proxies_cycle_protocol(1, window, cx),
                ProxiesEditorFocus::Dns => self.proxies_toggle_dns(window, cx),
                ProxiesEditorFocus::Save => self.proxies_submit_editor(window, cx),
                ProxiesEditorFocus::Cancel => self.proxies_cancel_editor(window, cx),
                ProxiesEditorFocus::Name
                | ProxiesEditorFocus::Host
                | ProxiesEditorFocus::Port
                | ProxiesEditorFocus::Username
                | ProxiesEditorFocus::Password => {}
            },
            _ => {}
        }
    }

    fn proxies_move_selection(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.proxies.pending.is_some() {
            return;
        }
        let view = self.state().proxies.clone();
        if view.active_layer() != ProxiesLayer::Manager {
            return;
        }
        let Some(next) = proxies_next_selection(&view, delta) else {
            return;
        };
        if self.proxies.focus != ProxiesManagerFocus::List {
            self.proxies.focus = ProxiesManagerFocus::List;
            cx.notify();
        }
        if view.selected_row_index() != Some(next) {
            self.proxies_select_row(next, window, cx);
        }
    }

    /// Row click or keyboard selection: Host `select_proxy([index])`.
    fn proxies_select_row(&mut self, index: i32, window: &mut Window, cx: &mut Context<Self>) {
        if self.proxies.pending.is_some() {
            return;
        }
        let view = self.state().proxies.clone();
        if view.active_layer() != ProxiesLayer::Manager {
            return;
        }
        let Some(position) = usize::try_from(index).ok() else {
            return;
        };
        if position >= view.rows.len() {
            return;
        }
        if self.proxies.focus != ProxiesManagerFocus::List {
            self.proxies.focus = ProxiesManagerFocus::List;
        }
        self.proxies_emit(select_proxy_action(index), window, cx);
    }

    /// Execute one pure key intent (caller already consumed the key).
    fn proxies_apply_intent(
        &mut self,
        intent: ProxiesKeyIntent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match intent {
            ProxiesKeyIntent::Ignore => {}
            ProxiesKeyIntent::CloseManager => self.proxies_request_close(window, cx),
            ProxiesKeyIntent::CancelRemove => self.proxies_cancel_remove(window, cx),
            ProxiesKeyIntent::CancelEditor => self.proxies_cancel_editor(window, cx),
            ProxiesKeyIntent::SubmitEditor => self.proxies_submit_editor(window, cx),
            ProxiesKeyIntent::ActivateFocus => self.proxies_activate_focus(window, cx),
            ProxiesKeyIntent::AppendText(text) => self.proxies_append_text(&text, window, cx),
            ProxiesKeyIntent::Backspace => self.proxies_backspace(window, cx),
            ProxiesKeyIntent::Delete => self.proxies_delete(window, cx),
            ProxiesKeyIntent::Paste => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.proxies_append_text(&text, window, cx);
                }
            }
            ProxiesKeyIntent::SelectAll => self.proxies_select_all(cx),
            ProxiesKeyIntent::Copy => self.proxies_copy(cx),
            ProxiesKeyIntent::Cut => self.proxies_cut(window, cx),
            ProxiesKeyIntent::MoveCaret(motion, extend) => {
                self.proxies_move_caret(motion, extend, cx)
            }
            ProxiesKeyIntent::FocusNext => self.proxies_cycle_focus(true, cx),
            ProxiesKeyIntent::FocusPrev => self.proxies_cycle_focus(false, cx),
            ProxiesKeyIntent::MoveSelection(delta) => {
                self.proxies_move_selection(delta, window, cx)
            }
            ProxiesKeyIntent::CycleProtocol(delta) => {
                self.proxies_cycle_protocol(delta, window, cx)
            }
            ProxiesKeyIntent::ToggleDns => self.proxies_toggle_dns(window, cx),
        }
    }

    /// Root keyboard handler for the Proxies modal stack. Always returns `true`
    /// while visible (the caller stops propagation), so no key can leak to the
    /// terminal, Quick Connect, menus or shortcuts behind it.
    pub(crate) fn handle_proxies_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.state().proxies.visible {
            return false;
        }
        // Resolve a pending save / duplicate / remove / migration from the
        // latest projection, worker status text or timeout before routing.
        let status_text = self.state().status.status_text.clone();
        let view = self.state().proxies.clone();
        self.proxies.sync(&view);
        self.proxies.observe_status(&status_text);
        self.proxies.observe_timeout(Instant::now());
        let view = self.state().proxies.clone();
        if self.proxies.pending.is_some() {
            // Pending guard: every key (Esc included) is swallowed so no close
            // or double-submit can race the in-flight Host call.
            return true;
        }
        let keystroke = &ev.keystroke;
        let modifiers = keystroke.modifiers;
        let mods = ProxiesKeyMods {
            control: modifiers.control,
            alt: modifiers.alt,
            shift: modifiers.shift,
            platform: modifiers.platform,
        };
        let intent = proxies_key_intent(
            &view,
            &self.proxies,
            &keystroke.key,
            keystroke.key_char.as_deref(),
            ev.prefer_character_input,
            mods,
        );
        self.proxies_apply_intent(intent, window, cx);
        true
    }

    /// Context-menu capability snapshot for the focused Proxies editor field
    /// (task-89). The write-only password reports `masked = true` so Cut / Copy
    /// stay disabled and the clipboard can never receive the secret; edits are
    /// disabled while a Host call is pending or the editor is not the active
    /// layer; `paste_available` is filled by the shared menu.
    pub(crate) fn proxies_text_menu_caps(&self) -> crate::view::text_context_menu::TextMenuCaps {
        self.proxies.text_menu_caps(&self.state().proxies)
    }
}

// ---------------------------------------------------------------------------
// Overlay rendering
// ---------------------------------------------------------------------------

impl ShellView {
    /// Proxies overlay. Picks the topmost layer: Host-projected remove layer
    /// (blocked warning / red confirmation) > Host-projected editor > manager.
    /// Painted above Folder Editor / Settings / Known Hosts? — above Folder
    /// Editor and below Known Hosts (key priority Auth > Known Hosts > Proxies).
    pub(crate) fn proxies_overlay(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        if !self.state().proxies.visible {
            return None;
        }
        // Defensive sync: `set_state` already syncs, but a projection may land
        // between calls. Resolve pending/status before painting the layer.
        self.observe_proxies_status();
        let view = self.state().proxies.clone();
        self.proxies.sync(&view);
        let view = self.state().proxies.clone();

        match view.active_layer() {
            ProxiesLayer::Hidden => None,
            ProxiesLayer::RemoveBlocked => {
                let card = self.proxies_blocked_card(&view, theme, cx);
                Some(proxies_scrim(
                    "proxies-blocked-scrim",
                    card,
                    theme,
                    cx,
                    |this, window, cx| this.proxies_cancel_remove(window, cx),
                ))
            }
            ProxiesLayer::RemoveConfirm => {
                let card = self.proxies_confirm_card(&view, theme, cx);
                Some(proxies_scrim(
                    "proxies-confirm-scrim",
                    card,
                    theme,
                    cx,
                    |this, window, cx| this.proxies_cancel_remove(window, cx),
                ))
            }
            ProxiesLayer::Editor => {
                let card = self.proxies_editor_card(&view, theme, cx);
                Some(proxies_scrim(
                    "proxies-editor-scrim",
                    card,
                    theme,
                    cx,
                    |this, window, cx| this.proxies_cancel_editor(window, cx),
                ))
            }
            ProxiesLayer::Manager => {
                let card = self.proxies_manager_card(&view, theme, cx);
                // Task-86: native Proxies window shows the manager full-bleed; nested
                // editor / confirm / blocked sub-dialogs keep their modal layer.
                Some(
                    div()
                        .id("proxies-scrim")
                        .occlude()
                        .flex()
                        .flex_col()
                        .size_full()
                        .bg(theme.window_bg)
                        .child(card),
                )
            }
        }
    }

    fn proxies_manager_card(
        &self,
        view: &ProxiesView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let header = self.proxies_header(view, theme, cx);
        let toolbar = self.proxies_toolbar(view, theme, cx);
        let table = self.proxies_table(view, theme, cx);
        let footer = self.proxies_status_footer(view, theme);
        div()
            .id("proxies-card")
            .role(Role::Dialog)
            .aria_label(proxies_tr("Proxies manager").to_owned())
            .occlude()
            .flex()
            .flex_col()
            .max_w_full()
            .max_h_full()
            .overflow_hidden()
            // Task-86: full-page native window (OS titlebar only).
            .when(self.tool_kind.is_some(), |el| {
                el.size_full().bg(theme.window_bg)
            })
            .when(self.tool_kind.is_none(), |el| {
                el.w(px(960.0))
                    .h(px(640.0))
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.overlay_bg)
                    .shadow_lg()
            })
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
            .when(self.tool_kind.is_none(), |el| el.child(header))
            .child(toolbar)
            .child(table)
            .child(footer)
    }

    /// Manager header: `代理` title, localized summary, ×.
    fn proxies_header(&self, view: &ProxiesView, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let pending = self.proxies.pending.is_some();
        let close = proxies_close_button(
            "proxies-close",
            proxies_tr("Close Proxies"),
            !pending,
            theme,
            cx,
            |this, window, cx| this.proxies_request_close(window, cx),
        );
        div()
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .w_full()
            .px_5()
            .pt_4()
            .pb_3()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(16.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .child(proxies_tr("Proxies")),
                    )
                    .child(
                        div()
                            .id("proxies-summary")
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child(SharedString::from(proxies_summary_display(view))),
                    ),
            )
            .child(close)
    }

    /// Manager toolbar: 新建… / 编辑… / 复制 / 测试 / 移除… + count + 关闭.
    /// Enablement follows the Host rows/selection/test flags and the pending
    /// guard.
    fn proxies_toolbar(
        &self,
        view: &ProxiesView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let pending = self.proxies.pending.is_some();
        let focus = self.proxies.focus;
        let make =
            |kind: ProxiesButtonKind, button: ProxiesToolbarButton, display: SharedString| {
                let enabled = proxies_toolbar_enabled(view, pending, button);
                let focused = focus == ProxiesManagerFocus::from_button(button);
                (display, kind, button, enabled, focused)
            };
        let test_label: SharedString = if view.test_in_flight {
            SharedString::from(proxies_tr("Testing..."))
        } else {
            SharedString::from(proxies_tr("Test"))
        };
        let specs = [
            make(
                ProxiesButtonKind::Primary,
                ProxiesToolbarButton::New,
                SharedString::from(proxies_tr("New...")),
            ),
            make(
                ProxiesButtonKind::Secondary,
                ProxiesToolbarButton::Edit,
                SharedString::from(proxies_tr("Edit...")),
            ),
            make(
                ProxiesButtonKind::Secondary,
                ProxiesToolbarButton::Duplicate,
                SharedString::from(proxies_tr("Duplicate")),
            ),
            make(
                ProxiesButtonKind::Secondary,
                ProxiesToolbarButton::Test,
                test_label,
            ),
            make(
                ProxiesButtonKind::Secondary,
                ProxiesToolbarButton::Remove,
                SharedString::from(proxies_tr("Remove...")),
            ),
            make(
                ProxiesButtonKind::Secondary,
                ProxiesToolbarButton::Close,
                SharedString::from(proxies_tr("Close")),
            ),
        ];
        let mut row = div()
            .id("proxies-toolbar")
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .w_full()
            .flex_none()
            .px_5()
            .pb_3();
        for (label, kind, btn, enabled, focused) in specs {
            if btn == ProxiesToolbarButton::Close {
                row = row.child(div().flex_1());
                row = row.child(
                    div()
                        .id("proxies-count")
                        .flex_none()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child(SharedString::from(proxies_fmt(
                            "Proxy profiles: {0}",
                            &[view.rows.len().to_string().as_str()],
                        ))),
                );
            }
            row = row.child(proxies_button(
                toolbar_button_id(btn),
                label,
                kind,
                enabled,
                focused,
                theme,
                cx,
                move |this, window, cx| this.proxies_activate_button(btn, window, cx),
            ));
        }
        row
    }

    /// Manager body: real Host rows as a table (all projected fields per row),
    /// or the explicit empty state. Only the rows list scrolls.
    fn proxies_table(
        &self,
        view: &ProxiesView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let header = div()
            .id("proxies-table-header")
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .w_full()
            .flex_none()
            .h(px(30.0))
            .px_3()
            .border_b_1()
            .border_color(theme.border)
            .bg(theme.surface_bg)
            .child(proxies_header_cell(proxies_tr("Name"), COL_NAME, theme))
            .child(proxies_header_cell(
                proxies_tr("Protocol"),
                COL_PROTOCOL,
                theme,
            ))
            .child(proxies_header_cell(
                proxies_tr("Address"),
                COL_ADDRESS,
                theme,
            ))
            .child(proxies_header_cell(
                proxies_tr("Username"),
                COL_USERNAME,
                theme,
            ))
            .child(proxies_header_cell(
                proxies_tr("Password"),
                COL_PASSWORD,
                theme,
            ))
            .child(proxies_header_cell(
                proxies_tr("DNS via proxy"),
                COL_DNS,
                theme,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(11.0))
                    .text_color(theme.text_muted)
                    .child(proxies_tr("Used by")),
            );
        let mut body = div()
            .id("proxies-body")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(header);
        if view.rows.is_empty() {
            body = body.child(
                div()
                    .id("proxies-empty")
                    .flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .p_6()
                    .text_center()
                    .text_sm()
                    .text_color(theme.text_muted)
                    .child(proxies_tr(
                        "No managed proxies yet. Create one to use it in a session.",
                    )),
            );
        } else {
            let mut list = div()
                .id("proxies-list")
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scroll();
            for (index, row) in view.rows.iter().enumerate() {
                let row_index = i32::try_from(index).unwrap_or(i32::MAX);
                let selected = row.selected;
                let used_label = if row.used() {
                    row.used_by.clone()
                } else {
                    proxies_tr("Not referenced").to_owned()
                };
                let aria = format!(
                    "{} · {} · {} · {} · {} · {}",
                    row.name,
                    row.protocol,
                    row.address,
                    if row.username.is_empty() {
                        proxies_tr("None")
                    } else {
                        row.username.as_str()
                    },
                    if row.password_stored {
                        proxies_tr("Saved")
                    } else {
                        proxies_tr("None")
                    },
                    if row.dns_by_proxy {
                        proxies_tr("On")
                    } else {
                        proxies_tr("Off")
                    },
                );
                let entry = div()
                    .id(SharedString::from(format!("proxy-row-{index}")))
                    // E4c: selectable manager row -> ListItem (UIA SelectionItem).
                    .role(Role::ListItem)
                    .aria_label(SharedString::from(aria))
                    .aria_selected(selected)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .w_full()
                    .min_h(px(40.0))
                    .flex_none()
                    .px_3()
                    .py_1()
                    .cursor_pointer()
                    .when(selected, |el| el.bg(theme.accent_soft))
                    .hover(move |style| {
                        if selected {
                            style
                        } else {
                            style.bg(theme.hover_bg)
                        }
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _ev, window, cx| {
                            cx.stop_propagation();
                            this.proxies_select_row(row_index, window, cx);
                        }),
                    )
                    .child(
                        div()
                            .w(px(COL_NAME))
                            .flex_none()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.5))
                            .when(selected, |el| el.font_weight(FontWeight::SEMIBOLD))
                            .text_color(theme.text_primary)
                            .child(SharedString::from(row.name.clone())),
                    )
                    .child(proxies_table_cell(
                        row.protocol.clone(),
                        COL_PROTOCOL,
                        false,
                        false,
                        theme,
                    ))
                    .child(proxies_table_cell(
                        row.address.clone(),
                        COL_ADDRESS,
                        false,
                        true,
                        theme,
                    ))
                    .child(proxies_table_cell(
                        if row.username.is_empty() {
                            "—".to_owned()
                        } else {
                            row.username.clone()
                        },
                        COL_USERNAME,
                        row.username.is_empty(),
                        false,
                        theme,
                    ))
                    .child(
                        div()
                            .w(px(COL_PASSWORD))
                            .flex_none()
                            .flex()
                            .flex_row()
                            .items_center()
                            .child(password_badge(row.password_stored, theme)),
                    )
                    .child(proxies_table_cell(
                        if row.dns_by_proxy {
                            proxies_tr("On")
                        } else {
                            proxies_tr("Off")
                        },
                        COL_DNS,
                        !row.dns_by_proxy,
                        false,
                        theme,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.0))
                            .text_color(if row.used() {
                                theme.text_secondary
                            } else {
                                theme.text_muted
                            })
                            .child(SharedString::from(used_label)),
                    );
                list = list.child(entry);
            }
            body = body.child(list);
        }
        div()
            .id("proxies-table")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .px_5()
            .pb_3()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .rounded_md()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.surface_bg)
                    .overflow_hidden()
                    .child(body),
            )
    }

    /// Footer: inline failure, or the localized Host inline status, plus the
    /// Host test result text (real `proxies_test_result_text`).
    fn proxies_status_footer(&self, view: &ProxiesView, theme: &Theme) -> Stateful<Div> {
        let inline = self
            .proxies
            .inline_error
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty());
        let host_status = proxies_status_display(view);
        let test_result = proxies_test_result_display(&view.test_result_text);
        let mut footer = div()
            .id("proxies-status")
            .flex()
            .flex_col()
            .flex_none()
            .w_full()
            .px_5()
            .pb_4()
            .gap_1();
        if let Some(error) = inline {
            footer = footer.child(proxies_error_line(error, theme));
        } else if !host_status.is_empty() {
            footer = footer.child(
                div()
                    .id("proxies-host-status")
                    .w_full()
                    .min_w_0()
                    .whitespace_normal()
                    .text_xs()
                    .text_color(theme.text_secondary)
                    .child(SharedString::from(host_status)),
            );
        }
        if !test_result.is_empty() {
            footer = footer.child(
                div()
                    .id("proxies-test-result")
                    .w_full()
                    .min_w_0()
                    .whitespace_normal()
                    .text_xs()
                    .font_family("Consolas")
                    .text_color(if proxies_test_failed(view) {
                        theme.critical
                    } else {
                        theme.text_secondary
                    })
                    .child(SharedString::from(proxies_fmt(
                        "Test result: {0}",
                        &[test_result.as_str()],
                    ))),
            );
        }
        footer
    }

    /// Host-projected red remove confirmation (`proxies_remove_confirm_visible`
    /// with no block). Enter / Space never commit; only the red mouse click.
    fn proxies_confirm_card(
        &self,
        view: &ProxiesView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let pending = self.proxies.pending.is_some();
        let name = view
            .selected_row()
            .map(|row| row.name.clone())
            .unwrap_or_default();
        let message = if name.is_empty() {
            proxies_tr("Remove this proxy profile? This cannot be undone.").to_owned()
        } else {
            proxies_fmt(
                "Remove proxy profile `{0}`? This cannot be undone.",
                &[name.as_str()],
            )
        };
        let close = proxies_close_button(
            "proxies-confirm-close",
            proxies_tr("Close remove confirmation"),
            !pending,
            theme,
            cx,
            |this, window, cx| this.proxies_cancel_remove(window, cx),
        );
        let cancel = proxies_button(
            "proxies-confirm-cancel",
            SharedString::from(proxies_tr("Cancel")),
            ProxiesButtonKind::Secondary,
            !pending,
            true,
            theme,
            cx,
            |this, window, cx| this.proxies_cancel_remove(window, cx),
        );
        let destructive = proxies_button(
            "proxies-confirm-commit",
            SharedString::from(proxies_tr("Remove")),
            ProxiesButtonKind::Critical,
            !pending && view.remove_confirm_visible && !view.remove_blocked,
            false,
            theme,
            cx,
            |this, window, cx| this.proxies_commit_remove(window, cx),
        );
        let mut body = div()
            .flex()
            .flex_col()
            .gap_2()
            .w_full()
            .px_5()
            .pb_4()
            .child(proxies_error_line(&message, theme));
        if let Some(error) = self.proxies.inline_error.as_deref() {
            body = body.child(proxies_error_line(error, theme));
        }
        div()
            .id("proxies-confirm-card")
            .role(Role::AlertDialog)
            .aria_label(proxies_tr("Remove Proxy").to_owned())
            .occlude()
            .flex()
            .flex_col()
            .max_w_full()
            .max_h_full()
            .overflow_hidden()
            // Task-86: full-bleed native sub-dialog (OS titlebar only).
            .when(self.tool_kind.is_some(), |el| {
                el.size_full()
                    .bg(theme.window_bg)
                    .rounded(px(0.0))
                    .border_0()
                    .shadow_none()
            })
            .when(self.tool_kind.is_none(), |el| {
                el.w(px(500.0))
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.overlay_bg)
                    .shadow_lg()
            })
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
            .when(self.tool_kind.is_none(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .w_full()
                        .px_5()
                        .pt_4()
                        .pb_2()
                        .child(
                            div()
                                .text_size(px(15.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_primary)
                                .child(proxies_tr("Remove Proxy")),
                        )
                        .child(close),
                )
            })
            .child(body)
            .child(div().flex_none().w_full().h(px(1.0)).bg(theme.border))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .w_full()
                    .px_5()
                    .py_3()
                    .child(cancel)
                    .child(destructive),
            )
    }

    /// Host-projected blocked-removal warning (`proxies_remove_blocked` with
    /// `proxies_referencing_text`): names the referencing saved sessions and
    /// offers only the explicit migration action
    /// (`set_referencing_sessions_to_no_proxy`) or cancel/dismiss. No red
    /// removal button exists while the Host blocks the removal.
    fn proxies_blocked_card(
        &self,
        view: &ProxiesView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let pending = self.proxies.pending.is_some();
        let close = proxies_close_button(
            "proxies-blocked-close",
            proxies_tr("Close remove confirmation"),
            !pending,
            theme,
            cx,
            |this, window, cx| this.proxies_cancel_remove(window, cx),
        );
        let cancel = proxies_button(
            "proxies-blocked-cancel",
            SharedString::from(proxies_tr("Dismiss")),
            ProxiesButtonKind::Secondary,
            !pending,
            false,
            theme,
            cx,
            |this, window, cx| this.proxies_cancel_remove(window, cx),
        );
        let migrate = proxies_button(
            "proxies-clear-references",
            SharedString::from(proxies_tr("Set Sessions to No Proxy")),
            ProxiesButtonKind::Primary,
            !pending,
            false,
            theme,
            cx,
            |this, window, cx| this.proxies_clear_references(window, cx),
        );
        let referencing = if view.referencing_text.trim().is_empty() {
            proxies_tr("None").to_owned()
        } else {
            view.referencing_text.trim().to_owned()
        };
        let mut body = div()
            .flex()
            .flex_col()
            .gap_2()
            .w_full()
            .px_5()
            .pb_4()
            .child(proxies_error_line(
                proxies_tr("Cannot delete this proxy: it is used by saved sessions."),
                theme,
            ))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex_none()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(proxies_tr("Referencing saved sessions")),
            )
            .child(
                div()
                    .id("proxies-referencing")
                    .w_full()
                    .min_w_0()
                    .whitespace_normal()
                    .flex_none()
                    .rounded_md()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.surface_bg)
                    .px_3()
                    .py_2()
                    .font_family("Consolas")
                    .text_size(px(12.0))
                    .text_color(theme.text_primary)
                    .child(SharedString::from(referencing)),
            );
        if let Some(error) = self.proxies.inline_error.as_deref() {
            body = body.child(proxies_error_line(error, theme));
        }
        div()
            .id("proxies-blocked-card")
            .role(Role::AlertDialog)
            .aria_label(proxies_tr("Cannot Remove Proxy").to_owned())
            .occlude()
            .flex()
            .flex_col()
            .max_w_full()
            .max_h_full()
            .overflow_hidden()
            // Task-86: full-bleed native sub-dialog (OS titlebar only).
            .when(self.tool_kind.is_some(), |el| {
                el.size_full()
                    .bg(theme.window_bg)
                    .rounded(px(0.0))
                    .border_0()
                    .shadow_none()
            })
            .when(self.tool_kind.is_none(), |el| {
                el.w(px(540.0))
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.overlay_bg)
                    .shadow_lg()
            })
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
            .when(self.tool_kind.is_none(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .w_full()
                        .px_5()
                        .pt_4()
                        .pb_2()
                        .child(
                            div()
                                .text_size(px(15.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_primary)
                                .child(proxies_tr("Cannot Remove Proxy")),
                        )
                        .child(close),
                )
            })
            .child(body)
            .child(div().flex_none().w_full().h(px(1.0)).bg(theme.border))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .w_full()
                    .px_5()
                    .py_3()
                    .child(cancel)
                    .child(migrate),
            )
    }

    /// Host-projected editor card (`proxies_editor_visible`) layered over the
    /// manager. Fields, protocol, DNS toggle, errors and `save_enabled` all
    /// come from the Host projection / local echo-guarded drafts.
    fn proxies_editor_card(
        &self,
        view: &ProxiesView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let pending = self.proxies.pending.is_some();
        let title = if view.editor_is_new {
            proxies_tr("New Proxy")
        } else {
            proxies_tr("Edit Proxy")
        };
        let close = proxies_close_button(
            "proxies-editor-close",
            proxies_tr("Close proxy editor"),
            !pending,
            theme,
            cx,
            |this, window, cx| this.proxies_cancel_editor(window, cx),
        );
        let password_value = self.proxies.password.bullets();
        let password_placeholder = if view.editor_password_stored {
            proxies_tr("Leave empty to keep saved password")
        } else {
            proxies_tr("Optional")
        };
        let mut form = div()
            .id("proxies-editor-form")
            .flex()
            .flex_col()
            .gap_2()
            .w_full()
            .flex_none()
            .px_5()
            .pb_3()
            .child(self.proxies_form_field(
                "proxies-editor-name",
                proxies_tr("Name"),
                "e.g. Corp SOCKS",
                false,
                ProxiesEditorFocus::Name,
                theme,
                cx,
            ))
            .child(self.proxies_protocol_row(view, theme, cx))
            .child(self.proxies_form_field(
                "proxies-editor-host",
                proxies_tr("Host"),
                "127.0.0.1",
                false,
                ProxiesEditorFocus::Host,
                theme,
                cx,
            ))
            .child(self.proxies_form_field(
                "proxies-editor-port",
                proxies_tr("Port"),
                "1080",
                false,
                ProxiesEditorFocus::Port,
                theme,
                cx,
            ))
            .child(self.proxies_form_field(
                "proxies-editor-username",
                proxies_tr("Username"),
                "Optional",
                false,
                ProxiesEditorFocus::Username,
                theme,
                cx,
            ))
            .child(self.proxies_form_field_password(
                password_placeholder,
                &password_value,
                self.proxies.password_caret,
                theme,
                cx,
            ));
        if view.editor_password_stored {
            form = form.child(proxies_hint(
                proxies_tr(
                    "A saved password exists for this profile. Leave the field empty to keep it.",
                ),
                theme,
            ));
        }
        form = form.child(self.proxies_dns_row(view, theme, cx));
        let cancel = proxies_button(
            "proxies-editor-cancel",
            SharedString::from(proxies_tr("Cancel")),
            ProxiesButtonKind::Secondary,
            !pending,
            self.proxies.editor_focus == ProxiesEditorFocus::Cancel,
            theme,
            cx,
            |this, window, cx| this.proxies_cancel_editor(window, cx),
        );
        let save = proxies_button(
            "proxies-editor-save",
            SharedString::from(proxies_tr("Save")),
            ProxiesButtonKind::Primary,
            !pending && view.editor_save_enabled,
            self.proxies.editor_focus == ProxiesEditorFocus::Save,
            theme,
            cx,
            |this, window, cx| this.proxies_submit_editor(window, cx),
        );
        let mut card = div()
            .id("proxies-editor-card")
            .role(Role::Dialog)
            .aria_label(title.to_owned())
            .occlude()
            .flex()
            .flex_col()
            .max_w_full()
            .max_h_full()
            .overflow_hidden()
            // Task-86: full-bleed native sub-dialog (OS titlebar only).
            .when(self.tool_kind.is_some(), |el| {
                el.size_full().bg(theme.window_bg)
            })
            .when(self.tool_kind.is_none(), |el| {
                el.w(px(640.0))
                    .h(px(440.0))
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.overlay_bg)
                    .shadow_lg()
            })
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
            .when(self.tool_kind.is_none(), |el| {
                el.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .w_full()
                        .px_5()
                        .pt_4()
                        .pb_3()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(px(15.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(theme.text_primary)
                                        .child(title),
                                )
                                .child(div().text_xs().text_color(theme.text_muted).child(
                                    proxies_tr(if view.editor_is_new {
                                        "New proxy profile draft."
                                    } else {
                                        "Editing the managed proxy profile."
                                    }),
                                )),
                        )
                        .child(close),
                )
            })
            .child(
                div()
                    .id("proxies-editor-body")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(form),
            );
        // BUG-14-B: feedback (Host save error / test hint / test result) is a
        // flex_none sibling OUTSIDE the scrolling form/body, directly above
        // the footer divider. The body (flex_1 + min_h_0) shrinks and scrolls;
        // the error line always reserves its full height and stays visible at
        // the fixed 640×440 card size.
        if let Some(feedback) =
            proxies_editor_feedback(view, self.proxies.inline_error.as_deref(), theme)
        {
            card = card.child(feedback);
        }
        card.child(
            div()
                .id("proxies-editor-footer-divider")
                .flex_none()
                .w_full()
                .h(px(1.0))
                .bg(theme.border),
        )
        .child(
            div()
                .id("proxies-editor-footer")
                .flex()
                .flex_row()
                .items_center()
                .justify_end()
                .gap_2()
                .w_full()
                .px_5()
                .py_3()
                .child(cancel)
                .child(save),
        )
    }

    /// One labeled single-line editor field. Keyboard input is routed by the
    /// modal key handler to `self.proxies.editor_focus`; clicking sets focus.
    #[allow(clippy::too_many_arguments)]
    fn proxies_form_field(
        &self,
        id: &'static str,
        label: &'static str,
        placeholder: &'static str,
        masked: bool,
        focus_target: ProxiesEditorFocus,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let value = self
            .proxies
            .draft(focus_target.field().expect("text field focus"));
        let value = value.to_owned();
        let caret = self
            .proxies
            .field_caret(focus_target.field().expect("text field focus"));
        self.proxies_form_field_inner(
            id,
            label,
            &value,
            caret,
            placeholder,
            masked,
            focus_target,
            theme,
            cx,
        )
    }

    fn proxies_form_field_password(
        &self,
        placeholder: &'static str,
        bullets: &str,
        caret: Caret,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        self.proxies_form_field_inner(
            "proxies-editor-password",
            proxies_tr("Password"),
            bullets,
            caret,
            placeholder,
            true,
            ProxiesEditorFocus::Password,
            theme,
            cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn proxies_form_field_inner(
        &self,
        id: &'static str,
        label: &'static str,
        value: &str,
        caret: Caret,
        placeholder: &'static str,
        masked: bool,
        focus_target: ProxiesEditorFocus,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let focused = self.proxies.editor_focus == focus_target;
        let mut input = div()
            .id(id)
            .role(Role::TextInput)
            .aria_label(label)
            .aria_placeholder(placeholder);
        if !masked && !value.is_empty() {
            // The write-only password is never exposed in aria values; only
            // bullets are painted and no value is announced.
            input = input.aria_value(SharedString::from(value.to_owned()));
        }
        let mut input = input
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .flex_1()
            .min_w_0()
            .h(px(32.0))
            .px_3()
            .rounded_md()
            .bg(theme.input_bg)
            .border_1()
            .border_color(if focused {
                theme.focus_ring
            } else {
                theme.border
            })
            .cursor_text()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, _window, cx| {
                    cx.stop_propagation();
                    this.proxies_focus_editor(focus_target, cx);
                }),
            );
        // Right-click focuses the field first, then opens the shared text-field
        // menu for it (task-89). Caps report the masked password so the menu's
        // Cut / Copy stay disabled; synthetic Ctrl+A/C/X/V route to the same
        // shared text_edit model.
        input = input.on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, ev: &gpui::MouseDownEvent, _window, cx| {
                cx.stop_propagation();
                if this.proxies.pending.is_none() {
                    this.proxies.editor_focus = focus_target;
                }
                this.open_text_context_menu(
                    crate::view::text_context_menu::TextMenuTarget::ProxiesField,
                    ev.position.x.as_f32(),
                    ev.position.y.as_f32(),
                    cx,
                );
            }),
        );
        // Stage F / task-4: a focused empty field keeps its caret row while an
        // inline IME preedit is painted, so composing text is visible.
        let painting_preedit = super::ime_preedit::is_painting();
        if value.is_empty() && !(focused && painting_preedit) {
            input = input.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .text_color(theme.text_muted)
                    .child(placeholder),
            );
        } else if focused {
            // Focused non-empty field: shared text_edit paint row (masked
            // bullets for the password, plaintext otherwise) with the selection
            // wash and a 1px caret at the real char-indexed caret position.
            input = input.child(
                text_edit::line_with_caret(
                    value,
                    caret,
                    14.0,
                    theme.text_primary,
                    theme.accent,
                    theme.accent.opacity(0.32),
                )
                .font_family("Consolas"),
            );
        } else {
            input = input.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family("Consolas")
                    .text_sm()
                    .text_color(theme.text_primary)
                    .child(SharedString::from(value.to_owned())),
            );
        }
        if focused && value.is_empty() {
            input = input.child(div().flex_none().w(px(1.0)).h(px(16.0)).bg(theme.accent));
        }
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_3()
            .w_full()
            .flex_none()
            .child(
                div()
                    .w(px(92.0))
                    .flex_none()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(label),
            )
            .child(input)
    }

    /// Protocol chooser row: four Host protocol indices as chips. Left/Right
    /// (keyboard) or a chip click dispatches `select_proxy_editor_protocol([i])`.
    fn proxies_protocol_row(
        &self,
        view: &ProxiesView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let focused = self.proxies.editor_focus == ProxiesEditorFocus::Protocol;
        let active = view.editor_protocol_index;
        let mut chips = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .flex_1()
            .min_w_0();
        for (index, label) in PROXIES_PROTOCOLS.iter().enumerate() {
            let index_i32 = index as i32;
            let selected = active == index_i32;
            let chip = div()
                .id(SharedString::from(format!("proxy-protocol-{index}")))
                // E4c: selectable protocol chip -> ListItem (UIA SelectionItem).
                .role(Role::ListItem)
                .aria_label(SharedString::from(proxies_fmt(
                    "Proxy protocol: {0}",
                    &[label],
                )))
                .aria_selected(selected)
                .flex_none()
                .h(px(28.0))
                .px_2p5()
                .flex()
                .items_center()
                .rounded_md()
                .border_1()
                .text_size(px(11.5))
                .font_family("Consolas")
                .cursor_pointer()
                .when(selected, |el| {
                    el.bg(theme.accent)
                        .text_color(theme.accent_text)
                        .font_weight(FontWeight::SEMIBOLD)
                        .border_color(theme.accent)
                })
                .when(!selected, |el| {
                    el.bg(theme.control_bg)
                        .text_color(theme.text_secondary)
                        .border_color(theme.border)
                })
                .hover(move |style| {
                    if selected {
                        style
                    } else {
                        style
                            .bg(theme.control_hover_bg)
                            .text_color(theme.text_primary)
                    }
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _ev, window, cx| {
                        cx.stop_propagation();
                        this.proxies_select_protocol(index_i32, window, cx);
                    }),
                )
                .child(*label);
            chips = chips.child(chip);
        }
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_3()
            .w_full()
            .flex_none()
            .child(
                div()
                    .w(px(92.0))
                    .flex_none()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(proxies_tr("Protocol")),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .rounded_md()
                    .border_1()
                    .border_color(if focused {
                        theme.focus_ring
                    } else {
                        theme.overlay_bg
                    })
                    .p_0p5()
                    .child(chips),
            )
    }

    /// DNS-by-proxy toggle row (`toggle_proxy_editor_dns`).
    fn proxies_dns_row(&self, view: &ProxiesView, theme: &Theme, cx: &mut Context<Self>) -> Div {
        let focused = self.proxies.editor_focus == ProxiesEditorFocus::Dns;
        let on = view.editor_dns_by_proxy;
        let toggle = div()
            .id("proxies-editor-dns")
            // E4c: selectable On/Off toggle -> ListItem (UIA SelectionItem
            // Select / RemoveFromSelection dispatch the real click).
            .role(Role::ListItem)
            .aria_label(SharedString::from(proxies_fmt(
                "DNS via proxy: {0}",
                &[if on {
                    proxies_tr("On")
                } else {
                    proxies_tr("Off")
                }],
            )))
            .aria_selected(on)
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .h(px(28.0))
            .px_3()
            .rounded_md()
            .border_1()
            .border_color(if focused {
                theme.focus_ring
            } else {
                theme.border
            })
            .bg(if on {
                theme.accent_soft
            } else {
                theme.control_bg
            })
            .cursor_pointer()
            .hover(move |style| style.bg(theme.control_hover_bg))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, window, cx| {
                    cx.stop_propagation();
                    this.proxies_toggle_dns(window, cx);
                }),
            )
            .child(
                div()
                    .w(px(28.0))
                    .h(px(14.0))
                    .flex()
                    .items_center()
                    .rounded_full()
                    .bg(if on { theme.accent } else { theme.border })
                    .child(
                        div()
                            .size(px(10.0))
                            .rounded_full()
                            .bg(theme.overlay_bg)
                            .when(on, |el| el.ml(px(15.0))),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(if on {
                        theme.accent
                    } else {
                        theme.text_secondary
                    })
                    .child(proxies_tr(if on { "On" } else { "Off" })),
            );
        div()
            .flex()
            .flex_col()
            .gap_1()
            .w_full()
            .flex_none()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .w_full()
                    .child(
                        div()
                            .w(px(92.0))
                            .flex_none()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child(proxies_tr("DNS via proxy")),
                    )
                    .child(toggle),
            )
            .child(div().pl(px(104.0)).child(proxies_hint(
                proxies_tr("DNS resolution through the proxy. Applies to SOCKS5 only."),
                theme,
            )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use yshell_gpui_wire::ShellProjection;

    fn method_and_args(action: &ShellAction) -> (&'static str, Vec<HostArg>) {
        match action {
            ShellAction::HostUiCall { method, args } => (*method, args.clone()),
            other => panic!("expected HostUiCall, got {other:?}"),
        }
    }

    fn row(id: &str, name: &str, selected: bool) -> ProxyRow {
        ProxyRow {
            id: id.to_owned(),
            name: name.to_owned(),
            protocol: "SOCKS5".to_owned(),
            address: format!("{name}.example:1080"),
            username: "alice".to_owned(),
            password_stored: true,
            dns_by_proxy: true,
            used_by: if selected {
                "Prod".to_owned()
            } else {
                String::new()
            },
            selected,
        }
    }

    fn manager_view() -> ProxiesView {
        let mut view = ProxiesView::default();
        view.visible = true;
        view.rows = vec![row("p1", "Corp", true), row("p2", "Dev", false)];
        view.selected_index = 0;
        view.summary_text = "2 profile(s) · 1 referenced by saved sessions".to_owned();
        view.status_text = "Selected proxy profile `Corp`.".to_owned();
        view.status_kind_text = "proxies-selected".to_owned();
        view.status_param_1_text = "Corp".to_owned();
        view
    }

    fn editor_view() -> ProxiesView {
        let mut view = manager_view();
        view.editor_visible = true;
        view.editor_session_seq = 3;
        view.editor_is_new = false;
        view.editor_id_text = "p1".to_owned();
        view.editor_name_text = "Corp".to_owned();
        view.editor_protocol_index = 2;
        view.editor_host_text = "proxy.corp".to_owned();
        view.editor_port_text = "1080".to_owned();
        view.editor_username_text = "alice".to_owned();
        view.editor_password_stored = true;
        view.editor_save_enabled = true;
        view.editor_dns_by_proxy = true;
        view
    }

    fn confirm_view() -> ProxiesView {
        let mut view = manager_view();
        view.remove_confirm_visible = true;
        view
    }

    fn blocked_view() -> ProxiesView {
        let mut view = manager_view();
        view.remove_blocked = true;
        view.referencing_text = "Prod, Staging".to_owned();
        view
    }

    fn mods(shift: bool) -> ProxiesKeyMods {
        ProxiesKeyMods {
            control: false,
            alt: false,
            shift,
            platform: false,
        }
    }

    fn ctrl() -> ProxiesKeyMods {
        ProxiesKeyMods {
            control: true,
            alt: false,
            shift: false,
            platform: false,
        }
    }

    fn intent(
        view: &ProxiesView,
        state: &ProxiesState,
        key: &str,
        key_char: Option<&str>,
        shift: bool,
    ) -> ProxiesKeyIntent {
        proxies_key_intent(view, state, key, key_char, false, mods(shift))
    }

    // -----------------------------------------------------------------------
    // Projection mapping
    // -----------------------------------------------------------------------

    #[test]
    fn projection_defaults_to_hidden_and_empty() {
        let projection = ShellProjection::from_value(json!({})).expect("empty projection decodes");
        let view = ProxiesView::from_projection(&projection);
        assert_eq!(view, ProxiesView::default());
        assert!(!view.visible);
        assert!(view.rows.is_empty());
        assert!(!view.has_selection());
        assert_eq!(view.selected_row_index(), None);
        assert_eq!(view.active_layer(), ProxiesLayer::Hidden);
        assert!(!view.editor_visible);
        assert!(!view.remove_confirm_visible);
        assert!(!view.remove_blocked);
        assert!(!view.test_in_flight);
        assert_eq!(proxies_status_display(&view), "");
        assert_eq!(
            proxies_summary_display(&view),
            "0 个代理 · 0 个被已保存会话引用"
        );
    }

    #[test]
    fn projection_maps_rows_and_every_field() {
        let projection = ShellProjection::from_value(json!({
            "proxies_modal_visible": true,
            "proxies_editor_visible": true,
            "proxies_editor_error_text": "Cannot save proxy profile: a proxy name must not be empty",
            "proxies_editor_session_seq": 7,
            "proxies_rows": [
                {
                    "id": "p1",
                    "name": "Corp",
                    "protocol": "SOCKS5",
                    "address": "proxy.corp:1080",
                    "username": "alice",
                    "password_stored": true,
                    "dns_by_proxy": true,
                    "used_by": "Prod, Staging",
                    "selected": true
                },
                {
                    "id": "p2",
                    "name": "Dev",
                    "protocol": "HTTP CONNECT",
                    "address": "dev.example:8080",
                    "username": "",
                    "password_stored": false,
                    "dns_by_proxy": false,
                    "used_by": "",
                    "selected": false
                }
            ],
            "proxies_selected_index": 0,
            "proxies_summary_text": "2 profile(s) · 1 referenced by saved sessions",
            "proxies_status_text": "Editing proxy profile `Corp`.",
            "proxies_status_kind_text": "proxies-editing",
            "proxies_status_param_1_text": "Corp",
            "proxies_status_param_2_text": "second",
            "proxies_test_result_text": "Testing SOCKS5 at proxy.corp:1080…",
            "proxies_remove_confirm_visible": false,
            "proxies_remove_blocked": true,
            "proxies_referencing_text": "Prod",
            "proxies_editor_is_new": false,
            "proxies_editor_id_text": "p1",
            "proxies_editor_name_text": "Corp",
            "proxies_editor_protocol_index": 2,
            "proxies_editor_host_text": "proxy.corp",
            "proxies_editor_port_text": "1080",
            "proxies_editor_username_text": "alice",
            "proxies_editor_password_text": "",
            "proxies_editor_dns_by_proxy": true,
            "proxies_editor_password_stored": true,
            "proxies_editor_save_enabled": true,
            "proxies_test_in_flight": true
        }))
        .expect("populated proxies projection decodes");
        let view = ProxiesView::from_projection(&projection);
        assert!(view.visible);
        assert!(view.editor_visible);
        assert_eq!(
            view.editor_error_text,
            "Cannot save proxy profile: a proxy name must not be empty"
        );
        assert_eq!(view.editor_session_seq, 7);
        assert_eq!(view.rows.len(), 2);
        assert_eq!(view.rows[0].id, "p1");
        assert_eq!(view.rows[0].name, "Corp");
        assert_eq!(view.rows[0].protocol, "SOCKS5");
        assert_eq!(view.rows[0].address, "proxy.corp:1080");
        assert_eq!(view.rows[0].username, "alice");
        assert!(view.rows[0].password_stored);
        assert!(view.rows[0].dns_by_proxy);
        assert_eq!(view.rows[0].used_by, "Prod, Staging");
        assert!(view.rows[0].selected);
        assert!(view.rows[0].used());
        assert_eq!(view.rows[1].id, "p2");
        assert_eq!(view.rows[1].protocol, "HTTP CONNECT");
        assert_eq!(view.rows[1].address, "dev.example:8080");
        assert_eq!(view.rows[1].username, "");
        assert!(!view.rows[1].password_stored);
        assert!(!view.rows[1].dns_by_proxy);
        assert_eq!(view.rows[1].used_by, "");
        assert!(!view.rows[1].selected);
        assert!(!view.rows[1].used());
        assert_eq!(view.selected_index, 0);
        assert_eq!(view.selected_position(), Some(0));
        assert_eq!(view.selected_row_index(), Some(0));
        assert_eq!(view.selected_row().map(|r| r.name.as_str()), Some("Corp"));
        assert_eq!(view.referenced_count(), 1);
        assert_eq!(
            view.summary_text,
            "2 profile(s) · 1 referenced by saved sessions"
        );
        assert_eq!(view.status_text, "Editing proxy profile `Corp`.");
        assert_eq!(view.status_kind_text, "proxies-editing");
        assert_eq!(view.status_param_1_text, "Corp");
        assert_eq!(view.status_param_2_text, "second");
        assert_eq!(view.test_result_text, "Testing SOCKS5 at proxy.corp:1080…");
        assert!(!view.remove_confirm_visible);
        assert!(view.remove_blocked);
        assert_eq!(view.referencing_text, "Prod");
        assert!(!view.editor_is_new);
        assert_eq!(view.editor_id_text, "p1");
        assert_eq!(view.editor_name_text, "Corp");
        assert_eq!(view.editor_protocol_index, 2);
        assert_eq!(view.editor_host_text, "proxy.corp");
        assert_eq!(view.editor_port_text, "1080");
        assert_eq!(view.editor_username_text, "alice");
        assert_eq!(view.editor_password_text.as_str(), "");
        assert!(view.editor_dns_by_proxy);
        assert!(view.editor_password_stored);
        assert!(view.editor_save_enabled);
        assert!(view.test_in_flight);
        // Blocked warning sits above the Host-projected editor.
        assert_eq!(view.active_layer(), ProxiesLayer::RemoveBlocked);
    }

    #[test]
    fn layer_priority_follows_host_flags_only() {
        let mut view = ProxiesView::default();
        assert_eq!(view.active_layer(), ProxiesLayer::Hidden);
        view.visible = true;
        assert_eq!(view.active_layer(), ProxiesLayer::Manager);
        view.editor_visible = true;
        assert_eq!(view.active_layer(), ProxiesLayer::Editor);
        view.remove_confirm_visible = true;
        assert_eq!(view.active_layer(), ProxiesLayer::RemoveConfirm);
        view.remove_blocked = true;
        assert_eq!(view.active_layer(), ProxiesLayer::RemoveBlocked);
        // Hidden is Host-owned regardless of stale sub-layer flags.
        view.visible = false;
        assert_eq!(view.active_layer(), ProxiesLayer::Hidden);
        // The Host never projects both; blocked wins defensively.
        view.visible = true;
        view.editor_visible = false;
        view.remove_confirm_visible = true;
        view.remove_blocked = true;
        assert_eq!(view.active_layer(), ProxiesLayer::RemoveBlocked);
    }

    #[test]
    fn selection_prefers_host_row_flag_and_falls_back_to_index() {
        let mut view = manager_view();
        assert_eq!(view.selected_row_index(), Some(0));
        // Row flag is authoritative even if selected_index lags.
        view.rows[0].selected = false;
        view.rows[1].selected = true;
        view.selected_index = 0;
        assert_eq!(view.selected_position(), Some(1));
        assert_eq!(view.selected_row_index(), Some(1));
        assert_eq!(view.selected_row().map(|r| r.id.as_str()), Some("p2"));
        // No row flag: fall back to selected_index when it addresses a row.
        view.rows[1].selected = false;
        view.selected_index = 1;
        assert_eq!(view.selected_position(), Some(1));
        // Out-of-range / negative index: no selection, nothing fabricated.
        view.selected_index = -1;
        assert_eq!(view.selected_position(), None);
        assert!(!view.has_selection());
        assert_eq!(view.selected_row(), None);
        view.selected_index = 99;
        assert!(!view.has_selection());
        // Empty rows: never selected even if the Host index is stale.
        let mut empty = manager_view();
        empty.rows.clear();
        assert!(empty.is_empty());
        assert!(!empty.has_selection());
        assert_eq!(proxies_next_selection(&empty, 1), None);
    }

    #[test]
    fn status_test_result_error_and_summary_localize_with_host_fallback() {
        let mut view = manager_view();
        assert_eq!(proxies_status_display(&view), "已选择代理配置 `Corp`。");
        view.status_kind_text = "proxies-opened".to_owned();
        view.status_param_1_text = "2".to_owned();
        assert_eq!(
            proxies_status_display(&view),
            "已打开代理管理器，共 2 个托管代理配置。"
        );
        view.status_kind_text = "proxies-remove-blocked".to_owned();
        view.status_param_1_text = "Corp".to_owned();
        view.status_param_2_text = "Prod, Staging".to_owned();
        assert_eq!(
            proxies_status_display(&view),
            "无法移除 `Corp`：它正被已保存会话引用：Prod, Staging。请先将这些会话改为不使用代理。"
        );
        view.status_kind_text = "proxies-cleared-from-sessions".to_owned();
        view.status_param_1_text = "Corp".to_owned();
        view.status_param_2_text = "3".to_owned();
        assert_eq!(
            proxies_status_display(&view),
            "已清除 3 个已保存会话对代理 `Corp` 的引用；它们现在使用“不使用代理”。"
        );
        // Unknown kind: Host English text is the honest fallback.
        view.status_kind_text = "some-future-kind".to_owned();
        view.status_text = "Future Host status.".to_owned();
        assert_eq!(proxies_status_display(&view), "Future Host status.");
        // Empty kind: raw Host status.
        view.status_kind_text.clear();
        assert_eq!(proxies_status_display(&view), "Future Host status.");
        view.status_text.clear();
        assert_eq!(proxies_status_display(&view), "");

        view.test_result_text = "Testing SOCKS5 at proxy.corp:1080…".to_owned();
        assert_eq!(
            proxies_test_result_display(&view.test_result_text),
            "正在测试 SOCKS5 at proxy.corp:1080…"
        );
        assert_eq!(
            proxies_test_result_display("Test failed: connection refused"),
            "测试失败：connection refused"
        );
        assert_eq!(
            proxies_test_result_display("Test failed before connecting: secret missing"),
            "连接前测试失败：secret missing"
        );
        assert_eq!(
            proxies_test_result_display("Test passed: HTTP CONNECT at x answered"),
            "测试通过：HTTP CONNECT at x answered"
        );
        assert_eq!(
            proxies_test_result_display("odd provider text"),
            "odd provider text"
        );
        view.status_kind_text = "proxies-test-failed".to_owned();
        assert!(proxies_test_failed(&view));
        view.status_kind_text = "proxies-test-passed".to_owned();
        assert!(!proxies_test_failed(&view));

        assert_eq!(
            proxies_host_error_display("Cannot save proxy profile: a proxy host must not be empty"),
            "无法保存代理配置：代理主机不能为空"
        );
        assert_eq!(
            proxies_host_error_display(
                "Cannot save proxy profile: proxy port must be a valid integer between 1 and 65535"
            ),
            "无法保存代理配置：代理端口必须是 1–65535 之间的整数"
        );
        assert_eq!(
            proxies_host_error_display("Cannot save proxy profile: a proxy name must not be empty"),
            "无法保存代理配置：代理名称不能为空"
        );
        assert_eq!(
            proxies_host_error_display("Custom detail passed through"),
            "Custom detail passed through"
        );
        assert_eq!(proxies_host_error_display("  "), "");

        assert_eq!(
            proxies_summary_display(&manager_view()),
            "2 个代理 · 1 个被已保存会话引用"
        );
    }

    // -----------------------------------------------------------------------
    // Actions / toolbar
    // -----------------------------------------------------------------------

    #[test]
    fn action_builders_use_exact_host_methods_and_argument_types() {
        let empty: Vec<HostArg> = Vec::new();
        assert_eq!(
            method_and_args(&open_proxies_manager_action()),
            ("open_proxies_manager", empty.clone())
        );
        assert_eq!(
            method_and_args(&close_proxies_manager_action()),
            ("close_proxies_manager", empty.clone())
        );
        assert_eq!(
            method_and_args(&select_proxy_action(2)),
            ("select_proxy", vec![HostArg::Int(2)])
        );
        assert_eq!(
            method_and_args(&select_proxy_action(-1)),
            ("select_proxy", vec![HostArg::Int(-1)])
        );
        assert_eq!(
            method_and_args(&start_new_proxy_action()),
            ("start_new_proxy", empty.clone())
        );
        assert_eq!(
            method_and_args(&begin_edit_proxy_action()),
            ("begin_edit_proxy", empty.clone())
        );
        assert_eq!(
            method_and_args(&prepare_proxy_context_menu_action(1)),
            ("prepare_proxy_context_menu", vec![HostArg::Int(1)])
        );
        assert_eq!(
            method_and_args(&duplicate_proxy_from_menu_action()),
            ("duplicate_proxy_from_menu", empty.clone())
        );
        assert_eq!(
            method_and_args(&remove_proxy_from_menu_action()),
            ("remove_proxy_from_menu", empty.clone())
        );

        // Full new text values, never a diff or an empty placeholder.
        let name = "公司代理";
        let host = "proxy.example.internal";
        let port = "1080";
        let username = "用户 name";
        let password = "p@ss 空格";
        assert_eq!(
            method_and_args(&update_proxy_editor_name_action(name)),
            (
                "update_proxy_editor_name",
                vec![HostArg::Str(name.to_owned())]
            )
        );
        assert_eq!(
            method_and_args(&update_proxy_editor_host_action(host)),
            (
                "update_proxy_editor_host",
                vec![HostArg::Str(host.to_owned())]
            )
        );
        assert_eq!(
            method_and_args(&update_proxy_editor_port_action(port)),
            (
                "update_proxy_editor_port",
                vec![HostArg::Str(port.to_owned())]
            )
        );
        assert_eq!(
            method_and_args(&update_proxy_editor_username_action(username)),
            (
                "update_proxy_editor_username",
                vec![HostArg::Str(username.to_owned())]
            )
        );
        assert_eq!(
            method_and_args(&update_proxy_editor_password_action(password)),
            (
                "update_proxy_editor_password",
                vec![HostArg::Str(password.to_owned())]
            )
        );
        for (field, value) in [
            (ProxiesTextField::Name, name),
            (ProxiesTextField::Host, host),
            (ProxiesTextField::Port, port),
            (ProxiesTextField::Username, username),
            (ProxiesTextField::Password, password),
        ] {
            let (method, args) = method_and_args(&update_proxy_editor_field_action(field, value));
            assert_eq!(args, vec![HostArg::Str(value.to_owned())], "{method}");
            assert!(method.starts_with("update_proxy_editor_"));
        }
        assert_eq!(
            method_and_args(&select_proxy_editor_protocol_action(3)),
            ("select_proxy_editor_protocol", vec![HostArg::Int(3)])
        );
        assert_eq!(
            method_and_args(&toggle_proxy_editor_dns_action()),
            ("toggle_proxy_editor_dns", empty.clone())
        );
        assert_eq!(
            method_and_args(&save_proxy_editor_action()),
            ("save_proxy_editor", empty.clone())
        );
        assert_eq!(
            method_and_args(&cancel_proxy_editor_action()),
            ("cancel_proxy_editor", empty.clone())
        );
        assert_eq!(
            method_and_args(&test_selected_proxy_action()),
            ("test_selected_proxy", empty.clone())
        );
        assert_eq!(
            method_and_args(&confirm_proxy_remove_action()),
            ("confirm_proxy_remove", empty.clone())
        );
        assert_eq!(
            method_and_args(&cancel_proxy_remove_action()),
            ("cancel_proxy_remove", empty.clone())
        );
        assert_eq!(
            method_and_args(&dismiss_proxy_remove_warning_action()),
            ("dismiss_proxy_remove_warning", empty.clone())
        );
        assert_eq!(
            method_and_args(&set_referencing_sessions_to_no_proxy_action()),
            ("set_referencing_sessions_to_no_proxy", empty.clone())
        );
    }

    #[test]
    fn duplicate_and_remove_use_prepared_row_context_in_order() {
        let view = manager_view();
        assert_eq!(view.selected_row_index(), Some(0));
        let [prepare, duplicate] = duplicate_proxy_context_actions(0);
        assert_eq!(
            method_and_args(&prepare),
            ("prepare_proxy_context_menu", vec![HostArg::Int(0)])
        );
        assert_eq!(
            method_and_args(&duplicate),
            ("duplicate_proxy_from_menu", Vec::new())
        );
        let [prepare, remove] = request_proxy_remove_context_actions(0);
        assert_eq!(
            method_and_args(&prepare),
            ("prepare_proxy_context_menu", vec![HostArg::Int(0)])
        );
        assert_eq!(
            method_and_args(&remove),
            ("remove_proxy_from_menu", Vec::new())
        );
        // Row 2 selected: the prepare index follows the real Host selected row.
        let mut second = manager_view();
        second.rows[0].selected = false;
        second.rows[1].selected = true;
        let index = second.selected_row_index().expect("real selection");
        assert_eq!(index, 1);
        let [prepare, _] = duplicate_proxy_context_actions(index);
        assert_eq!(method_and_args(&prepare).1, vec![HostArg::Int(1)]);
    }

    #[test]
    fn cancel_remove_layer_picks_dismiss_or_cancel_per_host_flags() {
        assert_eq!(
            method_and_args(&cancel_remove_layer_action(&confirm_view())),
            ("cancel_proxy_remove", Vec::new())
        );
        assert_eq!(
            method_and_args(&cancel_remove_layer_action(&blocked_view())),
            ("dismiss_proxy_remove_warning", Vec::new())
        );
        // Blocked wins when both stale flags are set.
        let mut both = confirm_view();
        both.remove_blocked = true;
        assert_eq!(
            method_and_args(&cancel_remove_layer_action(&both)),
            ("dismiss_proxy_remove_warning", Vec::new())
        );
    }

    #[test]
    fn toolbar_enablement_follows_host_rows_selection_test_flag_and_pending() {
        let mut view = manager_view();
        assert!(proxies_toolbar_enabled(
            &view,
            false,
            ProxiesToolbarButton::New
        ));
        assert!(proxies_toolbar_enabled(
            &view,
            false,
            ProxiesToolbarButton::Edit
        ));
        assert!(proxies_toolbar_enabled(
            &view,
            false,
            ProxiesToolbarButton::Duplicate
        ));
        assert!(proxies_toolbar_enabled(
            &view,
            false,
            ProxiesToolbarButton::Test
        ));
        assert!(proxies_toolbar_enabled(
            &view,
            false,
            ProxiesToolbarButton::Remove
        ));
        assert!(proxies_toolbar_enabled(
            &view,
            false,
            ProxiesToolbarButton::Close
        ));
        // No rows: only New / Close are usable.
        view.rows.clear();
        view.selected_index = -1;
        assert!(proxies_toolbar_enabled(
            &view,
            false,
            ProxiesToolbarButton::New
        ));
        assert!(proxies_toolbar_enabled(
            &view,
            false,
            ProxiesToolbarButton::Close
        ));
        assert!(!proxies_toolbar_enabled(
            &view,
            false,
            ProxiesToolbarButton::Edit
        ));
        assert!(!proxies_toolbar_enabled(
            &view,
            false,
            ProxiesToolbarButton::Duplicate
        ));
        assert!(!proxies_toolbar_enabled(
            &view,
            false,
            ProxiesToolbarButton::Test
        ));
        assert!(!proxies_toolbar_enabled(
            &view,
            false,
            ProxiesToolbarButton::Remove
        ));
        // Rows without a Host selection: selection-requiring buttons disabled.
        let mut view = manager_view();
        view.rows[0].selected = false;
        view.selected_index = -1;
        assert!(!proxies_toolbar_enabled(
            &view,
            false,
            ProxiesToolbarButton::Edit
        ));
        assert!(!proxies_toolbar_enabled(
            &view,
            false,
            ProxiesToolbarButton::Duplicate
        ));
        assert!(!proxies_toolbar_enabled(
            &view,
            false,
            ProxiesToolbarButton::Test
        ));
        assert!(!proxies_toolbar_enabled(
            &view,
            false,
            ProxiesToolbarButton::Remove
        ));
        // Host test-in-flight disables only Test.
        view = editor_view();
        view.editor_visible = false;
        view.test_in_flight = true;
        assert!(!proxies_toolbar_enabled(
            &view,
            false,
            ProxiesToolbarButton::Test
        ));
        assert!(proxies_toolbar_enabled(
            &view,
            false,
            ProxiesToolbarButton::Edit
        ));
        assert!(proxies_toolbar_enabled(
            &view,
            false,
            ProxiesToolbarButton::Duplicate
        ));
        assert!(proxies_toolbar_enabled(
            &view,
            false,
            ProxiesToolbarButton::Remove
        ));
        // Local pending guard disables every button.
        view.test_in_flight = false;
        for button in [
            ProxiesToolbarButton::New,
            ProxiesToolbarButton::Edit,
            ProxiesToolbarButton::Duplicate,
            ProxiesToolbarButton::Test,
            ProxiesToolbarButton::Remove,
            ProxiesToolbarButton::Close,
        ] {
            assert!(!proxies_toolbar_enabled(&view, true, button), "{button:?}");
        }
        // Higher Host layers own the UI: manager buttons are inactive.
        for hidden in [editor_view(), confirm_view(), blocked_view()] {
            for button in [
                ProxiesToolbarButton::New,
                ProxiesToolbarButton::Edit,
                ProxiesToolbarButton::Duplicate,
                ProxiesToolbarButton::Test,
                ProxiesToolbarButton::Remove,
                ProxiesToolbarButton::Close,
            ] {
                assert!(
                    !proxies_toolbar_enabled(&hidden, false, button),
                    "{button:?}"
                );
            }
        }
        // Hidden modal: nothing.
        let mut hidden = manager_view();
        hidden.visible = false;
        for button in [
            ProxiesToolbarButton::New,
            ProxiesToolbarButton::Edit,
            ProxiesToolbarButton::Duplicate,
            ProxiesToolbarButton::Test,
            ProxiesToolbarButton::Remove,
            ProxiesToolbarButton::Close,
        ] {
            assert!(!proxies_toolbar_enabled(&hidden, false, button));
        }
    }

    #[test]
    fn focus_orders_map_buttons_and_cycle_with_wraparound() {
        assert_eq!(PROXIES_FOCUS_ORDER.len(), 7);
        for button in [
            ProxiesToolbarButton::New,
            ProxiesToolbarButton::Edit,
            ProxiesToolbarButton::Duplicate,
            ProxiesToolbarButton::Test,
            ProxiesToolbarButton::Remove,
            ProxiesToolbarButton::Close,
        ] {
            let focus = ProxiesManagerFocus::from_button(button);
            assert_eq!(focus.toolbar_button(), Some(button));
            assert!(PROXIES_FOCUS_ORDER.contains(&focus));
        }
        assert_eq!(ProxiesManagerFocus::List.toolbar_button(), None);
        assert_eq!(
            proxies_next_focus(ProxiesManagerFocus::List, false),
            ProxiesManagerFocus::Close
        );
        assert_eq!(
            proxies_next_focus(ProxiesManagerFocus::Close, true),
            ProxiesManagerFocus::List
        );
        assert_eq!(
            proxies_next_focus(ProxiesManagerFocus::List, true),
            ProxiesManagerFocus::New
        );
        assert_eq!(PROXIES_EDITOR_FOCUS_ORDER.len(), 9);
        assert_eq!(
            proxies_next_editor_focus(ProxiesEditorFocus::Name, false),
            ProxiesEditorFocus::Cancel
        );
        assert_eq!(
            proxies_next_editor_focus(ProxiesEditorFocus::Cancel, true),
            ProxiesEditorFocus::Name
        );
        assert_eq!(
            proxies_next_editor_focus(ProxiesEditorFocus::Name, true),
            ProxiesEditorFocus::Protocol
        );
        for focus in PROXIES_EDITOR_FOCUS_ORDER {
            assert_eq!(
                ProxiesTextField::from_focus(focus).is_some(),
                matches!(
                    focus,
                    ProxiesEditorFocus::Name
                        | ProxiesEditorFocus::Host
                        | ProxiesEditorFocus::Port
                        | ProxiesEditorFocus::Username
                        | ProxiesEditorFocus::Password
                ),
                "{focus:?}"
            );
        }
    }

    // -----------------------------------------------------------------------
    // Local state / echo guards / pending
    // -----------------------------------------------------------------------

    #[test]
    fn sync_seeds_editor_from_host_and_clears_all_when_closed() {
        let t0 = Instant::now();
        let mut state = ProxiesState::default();
        state.sync_at(&manager_view(), t0);
        assert!(state.rendered_open);
        assert_eq!(state.focus, ProxiesManagerFocus::List);
        assert!(!state.rendered_editor_open);
        assert!(state.name.is_empty());

        state.sync_at(&editor_view(), t0);
        assert!(state.rendered_editor_open);
        assert_eq!(state.rendered_editor_seq, 3);
        assert_eq!(state.editor_focus, ProxiesEditorFocus::Name);
        assert_eq!(state.name, "Corp");
        assert_eq!(state.host, "proxy.corp");
        assert_eq!(state.port, "1080");
        assert_eq!(state.username, "alice");
        assert!(
            state.password.is_empty(),
            "password never seeds from projection"
        );
        assert_eq!(state.draft(ProxiesTextField::Name), "Corp");

        // Typing then closing the editor drops every draft (password included).
        assert!(state.append_text(ProxiesTextField::Name, "!"));
        assert!(state.append_text(ProxiesTextField::Password, "s3cret"));
        let mut closed = editor_view();
        closed.editor_visible = false;
        state.sync_at(&closed, t0);
        assert!(!state.rendered_editor_open);
        assert!(state.name.is_empty());
        assert!(state.host.is_empty());
        assert!(state.port.is_empty());
        assert!(state.username.is_empty());
        assert!(state.password.is_empty());
        assert_eq!(state.pending_name_echo, None);
        assert!(!format!("{state:?}").contains("s3cret"));
    }

    #[test]
    fn new_editor_session_seq_reseeds_drafts_and_drops_password() {
        let t0 = Instant::now();
        let mut state = ProxiesState::default();
        state.sync_at(&editor_view(), t0);
        assert!(state.append_text(ProxiesTextField::Name, "-draft"));
        assert!(state.append_text(ProxiesTextField::Password, "old-secret"));
        let mut next = editor_view();
        next.editor_session_seq = 4;
        next.editor_is_new = true;
        next.editor_id_text.clear();
        next.editor_name_text.clear();
        next.editor_host_text.clear();
        next.editor_port_text = "1080".to_owned();
        next.editor_username_text.clear();
        next.editor_save_enabled = false;
        state.sync_at(&next, t0);
        assert_eq!(state.rendered_editor_seq, 4);
        assert_eq!(state.name, "");
        assert_eq!(state.host, "");
        assert_eq!(state.port, "1080");
        assert_eq!(state.username, "");
        assert!(state.password.is_empty());
        assert_eq!(state.editor_focus, ProxiesEditorFocus::Name);
        assert_eq!(state.pending_name_echo, None);
    }

    #[test]
    fn typing_keeps_local_buffer_until_matching_host_echo_arrives() {
        let t0 = Instant::now();
        let view = editor_view();
        let mut state = ProxiesState::default();
        state.sync_at(&view, t0);
        // Append: full local value, echo awaited.
        assert!(state.append_text(ProxiesTextField::Name, " 公司"));
        assert_eq!(state.name, "Corp 公司");
        assert_eq!(state.pending_name_echo.as_deref(), Some("Corp 公司"));
        // Stale pre-edit projection must not roll back fast typing.
        state.sync_at(&view, t0);
        assert_eq!(state.name, "Corp 公司");
        assert_eq!(state.pending_name_echo.as_deref(), Some("Corp 公司"));
        // Matching echo clears the guard.
        let mut echoed = view.clone();
        echoed.editor_name_text = "Corp 公司".to_owned();
        state.sync_at(&echoed, t0);
        assert_eq!(state.name, "Corp 公司");
        assert_eq!(state.pending_name_echo, None);
        // Without a guard the Host draft is adopted (external projection change).
        let mut newer = echoed.clone();
        newer.editor_name_text = "Corp 公司 2".to_owned();
        state.sync_at(&newer, t0);
        assert_eq!(state.name, "Corp 公司 2");
        // Backspace is echo-guarded as well.
        assert!(state.backspace(ProxiesTextField::Name));
        assert_eq!(state.name, "Corp 公司 ");
        assert_eq!(state.pending_name_echo.as_deref(), Some("Corp 公司 "));
        let mut back_echo = newer.clone();
        back_echo.editor_name_text = "Corp 公司 ".to_owned();
        state.sync_at(&back_echo, t0);
        assert_eq!(state.pending_name_echo, None);
        assert_eq!(state.name, "Corp 公司 ");
        // Backspace at empty is a no-op and sends nothing.
        state.clear();
        state.sync_at(&view, t0);
        for _ in 0.."proxy.corp".len() {
            assert!(state.backspace(ProxiesTextField::Host));
        }
        assert_eq!(state.host, "");
        assert!(!state.backspace(ProxiesTextField::Host));
        // Host + username follow the same echo guard.
        assert!(state.append_text(ProxiesTextField::Host, "proxy.corp"));
        assert!(state.append_text(ProxiesTextField::Host, ".example"));
        assert_eq!(state.host, "proxy.corp.example");
        let mut host_echo = view.clone();
        host_echo.editor_host_text = "proxy.corp.example".to_owned();
        state.sync_at(&host_echo, t0);
        assert_eq!(state.host, "proxy.corp.example");
        assert_eq!(state.pending_host_echo, None);
        assert!(state.append_text(ProxiesTextField::Username, "-2"));
        let mut user_echo = view.clone();
        user_echo.editor_username_text = "alice-2".to_owned();
        state.sync_at(&user_echo, t0);
        assert_eq!(state.username, "alice-2");
        assert_eq!(state.pending_username_echo, None);
    }

    #[test]
    fn input_filters_drop_control_chars_for_text_and_non_digits_for_port() {
        let t0 = Instant::now();
        let view = editor_view();
        let mut state = ProxiesState::default();
        state.sync_at(&view, t0);
        // Port: ASCII digits only, appended to the Host draft "1080".
        assert!(state.append_text(ProxiesTextField::Port, "1a2\nb3"));
        assert_eq!(state.port, "1080123");
        assert_eq!(state.pending_port_echo.as_deref(), Some("1080123"));
        assert!(!state.append_text(ProxiesTextField::Port, "abc-没"));
        assert_eq!(state.port, "1080123");
        assert!(state.backspace(ProxiesTextField::Port));
        assert_eq!(state.port, "108012");
        // Text fields: control characters dropped, Unicode and spaces preserved.
        assert!(state.append_text(ProxiesTextField::Name, "\t名称\u{7} \n换行"));
        assert_eq!(state.name, "Corp名称 换行");
        assert!(!state.append_text(ProxiesTextField::Name, "\u{0}\n\t"));
        // Empty / control-only paste is a no-op (no Host call is built).
        assert!(!state.append_text(ProxiesTextField::Username, "\u{0}\u{7}"));
        assert!(!state.append_text(ProxiesTextField::Password, "\n\r\t"));
        // Host address values (not a free-text field) are accepted as-is.
        assert!(state.append_text(ProxiesTextField::Host, "p@ss:word"));
        assert_eq!(state.host, "proxy.corpp@ss:word");
    }

    #[test]
    fn password_is_write_only_masked_and_redacted_from_debug() {
        let t0 = Instant::now();
        let mut view = editor_view();
        // Even if a future Host mistakenly projected cleartext, it is redacted.
        view.editor_password_text = RedactedText::from("host-projected-secret".to_owned());
        let mut state = ProxiesState::default();
        state.sync_at(&view, t0);
        assert!(
            state.password.is_empty(),
            "Host never seeds the write-only buffer"
        );
        assert!(state.append_text(ProxiesTextField::Password, "s3cret 空格"));
        assert_eq!(state.password.as_str(), "s3cret 空格");
        assert_eq!(state.password.len_chars(), 9);
        assert_eq!(state.password.bullets(), "•••••••••");
        assert_eq!(state.draft(ProxiesTextField::Password), "s3cret 空格");
        assert_eq!(
            method_and_args(&update_proxy_editor_field_action(
                ProxiesTextField::Password,
                state.draft(ProxiesTextField::Password)
            )),
            (
                "update_proxy_editor_password",
                vec![HostArg::Str("s3cret 空格".to_owned())]
            )
        );
        // A projection refresh (Host always projects "") must not clear it.
        state.sync_at(&view, t0);
        assert_eq!(state.password.as_str(), "s3cret 空格");
        // Debug output never contains the secret (state or view).
        let state_debug = format!("{state:?}");
        assert!(!state_debug.contains("s3cret"));
        assert!(state_debug.contains("RedactedText(***)"));
        let view_debug = format!("{view:?}");
        assert!(!view_debug.contains("host-projected-secret"));
        assert!(view_debug.contains("RedactedText(***)"));
        // Backspace trims one char and keeps the guard-free buffer local.
        assert!(state.backspace(ProxiesTextField::Password));
        assert_eq!(state.password.as_str(), "s3cret 空");
        // Closing the editor drops the write-only buffer for good.
        let mut closed = view.clone();
        closed.editor_visible = false;
        state.sync_at(&closed, t0);
        assert!(state.password.is_empty());
        assert!(!format!("{state:?}").contains("s3cret"));
    }

    #[test]
    fn save_pending_requires_host_save_enabled_and_resolves_from_projection() {
        let t0 = Instant::now();
        let view = editor_view();
        let mut state = ProxiesState::default();
        state.sync_at(&view, t0);
        assert!(
            !state.begin_save(&manager_view(), t0),
            "manager layer cannot save"
        );
        let mut disabled = view.clone();
        disabled.editor_save_enabled = false;
        assert!(
            !state.begin_save(&disabled, t0),
            "Host save_enabled gates Save"
        );
        assert!(state.begin_save(&view, t0));
        assert_eq!(state.pending, Some(ProxiesPending::SaveEditor));
        assert!(!state.begin_save(&view, t0), "double submit is rejected");

        // Pending swallows every key, including Esc / Enter / Space.
        for key in ["escape", "enter", "space", "tab", "a", "backspace"] {
            assert_eq!(
                intent(&view, &state, key, Some("a"), false),
                ProxiesKeyIntent::Ignore
            );
        }
        assert_eq!(state.pending, Some(ProxiesPending::SaveEditor));
        state.sync_at(&view, t0 + Duration::from_millis(500));
        assert_eq!(
            state.pending,
            Some(ProxiesPending::SaveEditor),
            "same projection is not an answer"
        );
        state.observe_status("unrelated_method: detail");
        assert_eq!(state.pending, Some(ProxiesPending::SaveEditor));

        // New Host error text resolves the pending save with a localized error.
        let mut failed = view.clone();
        failed.editor_error_text =
            "Cannot save proxy profile: a proxy host must not be empty".to_owned();
        state.sync_at(&failed, t0 + Duration::from_secs(1));
        assert_eq!(state.pending, None);
        assert_eq!(
            state.inline_error.as_deref(),
            Some("无法保存代理配置：代理主机不能为空")
        );
        // Retry that fails with the identical pre-existing error waits for the
        // timeout instead of treating the stale line as the new answer.
        assert!(state.begin_save(&failed, t0 + Duration::from_secs(2)));
        state.sync_at(&failed, t0 + Duration::from_secs(3));
        assert_eq!(state.pending, Some(ProxiesPending::SaveEditor));
        // Closing the editor resolves success only from the Host projection.
        let mut closed = failed.clone();
        closed.editor_visible = false;
        closed.editor_error_text.clear();
        state.sync_at(&closed, t0 + Duration::from_secs(4));
        assert_eq!(state.pending, None);
        assert_eq!(state.inline_error, None);
    }

    #[test]
    fn save_pending_worker_error_and_timeout_fail_closed() {
        let t0 = Instant::now();
        let view = editor_view();
        let mut state = ProxiesState::default();
        state.sync_at(&view, t0);
        assert!(state.begin_save(&view, t0));
        state.observe_status("save_proxy_editor: keychain offline");
        assert_eq!(state.pending, None);
        assert_eq!(
            state.inline_error.as_deref(),
            Some("保存代理配置失败：keychain offline")
        );
        // Timeout: loop at budget - 1 ms stays pending; at the budget it fails
        // closed with an inline Chinese failure and the editor stays open.
        assert!(state.begin_save(&view, t0));
        state.sync_at(&view, t0 + Duration::from_millis(5999));
        assert_eq!(state.pending, Some(ProxiesPending::SaveEditor));
        state.sync_at(&view, t0 + PROXIES_TIMEOUT);
        assert_eq!(state.pending, None);
        assert_eq!(state.inline_error.as_deref(), Some("保存未完成，请重试。"));
        // Editing clears the inline failure in local state.
        assert!(state.append_text(ProxiesTextField::Name, "x"));
        assert_eq!(state.inline_error, None);
    }

    #[test]
    fn duplicate_pending_resolves_on_new_row_status_or_timeout() {
        let t0 = Instant::now();
        let view = manager_view();
        let mut state = ProxiesState::default();
        state.sync_at(&view, t0);
        assert!(
            !state.begin_duplicate(&editor_view(), t0),
            "editor layer blocks duplicate"
        );
        let mut unselected = view.clone();
        unselected.rows[0].selected = false;
        unselected.selected_index = -1;
        assert!(
            !state.begin_duplicate(&unselected, t0),
            "selection is required"
        );
        assert!(state.begin_duplicate(&view, t0));
        assert_eq!(state.pending, Some(ProxiesPending::Duplicate));
        assert!(!state.begin_duplicate(&view, t0));
        for key in ["escape", "enter", "space", "down", "a"] {
            assert_eq!(
                intent(&view, &state, key, Some("a"), false),
                ProxiesKeyIntent::Ignore
            );
        }
        // Stale projection: same row count -> still pending.
        state.sync_at(&view, t0 + Duration::from_millis(200));
        assert_eq!(state.pending, Some(ProxiesPending::Duplicate));
        // Host added the duplicate row -> resolved, no error, guard cleared.
        let mut grown = view.clone();
        grown.rows.push(row("p3", "Corp copy", false));
        state.sync_at(&grown, t0 + Duration::from_secs(1));
        assert_eq!(state.pending, None);
        assert_eq!(state.inline_error, None);
        assert!(state.begin_duplicate(&view, t0));
        state.observe_status("duplicate_proxy_from_menu: disk full");
        assert_eq!(state.pending, None);
        assert_eq!(
            state.inline_error.as_deref(),
            Some("复制代理配置失败：disk full")
        );
        // A new failed status kind resolves; the same pre-existing failure
        // kind does not answer a retry (it times out).
        state.clear();
        state.sync_at(&view, t0);
        let mut failed = view.clone();
        failed.status_kind_text = "proxies-duplicate-failed".to_owned();
        failed.status_text = "Duplicate failed: disk".to_owned();
        failed.status_param_1_text = "disk".to_owned();
        assert!(state.begin_duplicate(&failed, t0));
        state.sync_at(&failed, t0 + Duration::from_secs(1));
        assert_eq!(state.pending, Some(ProxiesPending::Duplicate));
        let mut fresh_failure = failed.clone();
        fresh_failure.status_kind_text = "proxies-duplicated".to_owned();
        fresh_failure.rows.push(row("p4", "Corp copy 2", false));
        state.sync_at(&fresh_failure, t0 + Duration::from_secs(2));
        assert_eq!(state.pending, None);
        // Timeout path.
        state.clear();
        state.sync_at(&view, t0);
        assert!(state.begin_duplicate(&view, t0));
        state.sync_at(&view, t0 + PROXIES_TIMEOUT);
        assert_eq!(state.pending, None);
        assert_eq!(state.inline_error.as_deref(), Some("复制未完成，请重试。"));
    }

    #[test]
    fn remove_confirm_pending_requires_host_confirmation_and_resolves_from_flags() {
        let t0 = Instant::now();
        let view = confirm_view();
        let mut state = ProxiesState::default();
        state.sync_at(&view, t0);
        assert!(!state.begin_remove_confirm(&manager_view(), t0));
        assert!(
            !state.begin_remove_confirm(&blocked_view(), t0),
            "blocked warning is not a red confirm"
        );
        assert!(state.begin_remove_confirm(&view, t0));
        assert_eq!(state.pending, Some(ProxiesPending::RemoveConfirm));
        assert!(
            !state.begin_remove_confirm(&view, t0),
            "double click / Enter after pending is rejected"
        );
        for key in ["escape", "enter", "space", "tab", "a"] {
            assert_eq!(
                intent(&view, &state, key, Some("a"), false),
                ProxiesKeyIntent::Ignore
            );
        }
        state.sync_at(&view, t0 + Duration::from_millis(100));
        assert_eq!(state.pending, Some(ProxiesPending::RemoveConfirm));
        // Host processed the removal: confirm flag false and status deleted.
        let mut removed = view.clone();
        removed.remove_confirm_visible = false;
        removed.rows.remove(0);
        removed.rows[0].selected = true;
        removed.selected_index = 0;
        removed.status_kind_text = "proxies-deleted".to_owned();
        removed.status_param_1_text = "Corp".to_owned();
        state.sync_at(&removed, t0 + Duration::from_secs(1));
        assert_eq!(state.pending, None);
        assert_eq!(state.inline_error, None);
        // Failure: Host clears confirm_visible and projects delete-failed.
        state.clear();
        state.sync_at(&view, t0);
        assert!(state.begin_remove_confirm(&view, t0));
        let mut failed = view.clone();
        failed.remove_confirm_visible = false;
        failed.status_kind_text = "proxies-delete-failed".to_owned();
        failed.status_text = "Delete failed: disk".to_owned();
        failed.status_param_1_text = "disk".to_owned();
        state.sync_at(&failed, t0 + Duration::from_secs(2));
        assert_eq!(state.pending, None);
        assert_eq!(state.inline_error.as_deref(), Some("移除失败：disk"));
        // Timeout keeps the card open with an inline failure.
        state.clear();
        state.sync_at(&view, t0);
        assert!(state.begin_remove_confirm(&view, t0));
        state.sync_at(&view, t0 + PROXIES_TIMEOUT);
        assert_eq!(state.pending, None);
        assert_eq!(state.inline_error.as_deref(), Some("移除未完成，请重试。"));
    }

    #[test]
    fn blocked_reference_clear_requires_blocked_flag_and_resolves_when_unblocked() {
        let t0 = Instant::now();
        let view = blocked_view();
        let mut state = ProxiesState::default();
        state.sync_at(&view, t0);
        assert!(!state.begin_clear_references(&manager_view(), t0));
        assert!(!state.begin_clear_references(&confirm_view(), t0));
        assert!(state.begin_clear_references(&view, t0));
        assert_eq!(state.pending, Some(ProxiesPending::ClearReferences));
        assert!(!state.begin_clear_references(&view, t0));
        for key in ["escape", "enter", "space", "tab", "a"] {
            assert_eq!(
                intent(&view, &state, key, Some("a"), false),
                ProxiesKeyIntent::Ignore
            );
        }
        state.sync_at(&view, t0 + Duration::from_millis(100));
        assert_eq!(state.pending, Some(ProxiesPending::ClearReferences));
        // Success: Host clears remove_blocked (and referencing text). No red
        // confirm is fabricated; the warning closes back to the manager.
        let mut unblocked = manager_view();
        unblocked.status_kind_text = "proxies-cleared-from-sessions".to_owned();
        unblocked.status_param_1_text = "Corp".to_owned();
        unblocked.status_param_2_text = "2".to_owned();
        state.sync_at(&unblocked, t0 + Duration::from_secs(1));
        assert_eq!(state.pending, None);
        assert_eq!(state.inline_error, None);
        // Failure: Host keeps remove_blocked and projects the clear-failed kind.
        state.clear();
        state.sync_at(&view, t0);
        assert!(state.begin_clear_references(&view, t0));
        let mut failed = view.clone();
        failed.status_kind_text = "proxies-clear-from-sessions-failed".to_owned();
        failed.status_text = "Cannot update saved sessions: denied".to_owned();
        failed.status_param_1_text = "denied".to_owned();
        state.sync_at(&failed, t0 + Duration::from_secs(2));
        assert_eq!(state.pending, None);
        assert_eq!(
            state.inline_error.as_deref(),
            Some("无法更新已保存会话：denied")
        );
        // Worker error status also resolves.
        assert!(state.begin_clear_references(&failed, t0 + Duration::from_secs(3)));
        state.observe_status("set_referencing_sessions_to_no_proxy: busy");
        assert_eq!(state.pending, None);
        assert_eq!(
            state.inline_error.as_deref(),
            Some("更新已保存会话失败：busy")
        );
        // Timeout.
        state.clear();
        state.sync_at(&view, t0);
        assert!(state.begin_clear_references(&view, t0));
        state.sync_at(&view, t0 + PROXIES_TIMEOUT);
        assert_eq!(state.pending, None);
        assert_eq!(
            state.inline_error.as_deref(),
            Some("更新已保存会话未完成，请重试。")
        );
    }

    // -----------------------------------------------------------------------
    // Keyboard routing / layer cancel semantics
    // -----------------------------------------------------------------------

    #[test]
    fn destructive_layers_never_accept_enter_space_or_printable_keys() {
        let state = ProxiesState::default();
        for view in [confirm_view(), blocked_view()] {
            for key in ["enter", "return", "space", "tab", "down", "up", "r", "y"] {
                assert_eq!(
                    intent(&view, &state, key, Some("r"), false),
                    ProxiesKeyIntent::Ignore,
                    "{view:?} key {key}"
                );
            }
            // Ctrl+V / shortcuts are swallowed too.
            assert_eq!(
                proxies_key_intent(&view, &state, "v", Some("v"), false, ctrl()),
                ProxiesKeyIntent::Ignore
            );
            // Esc is the only key action: cancel / dismiss the remove layer.
            assert_eq!(
                intent(&view, &state, "escape", None, false),
                ProxiesKeyIntent::CancelRemove
            );
            assert_eq!(
                intent(&view, &state, "esc", None, false),
                ProxiesKeyIntent::CancelRemove
            );
        }
    }

    #[test]
    fn manager_keyboard_router_navigation_selection_focus_and_close() {
        let view = manager_view();
        let mut state = ProxiesState::default();
        state.sync(&view);
        assert_eq!(
            intent(&view, &state, "escape", None, false),
            ProxiesKeyIntent::CloseManager
        );
        assert_eq!(
            intent(&view, &state, "tab", None, false),
            ProxiesKeyIntent::FocusNext
        );
        assert_eq!(
            intent(&view, &state, "tab", None, true),
            ProxiesKeyIntent::FocusPrev
        );
        assert_eq!(
            intent(&view, &state, "down", None, false),
            ProxiesKeyIntent::MoveSelection(1)
        );
        assert_eq!(
            intent(&view, &state, "arrowup", None, false),
            ProxiesKeyIntent::MoveSelection(-1)
        );
        assert_eq!(
            intent(&view, &state, "enter", None, false),
            ProxiesKeyIntent::ActivateFocus
        );
        assert_eq!(
            intent(&view, &state, "space", None, false),
            ProxiesKeyIntent::ActivateFocus
        );
        // Printable text, Backspace and Ctrl+V do nothing in the manager layer.
        for key in ["a", "backspace", "left", "right"] {
            assert_eq!(
                intent(&view, &state, key, Some("a"), false),
                ProxiesKeyIntent::Ignore
            );
        }
        assert_eq!(
            proxies_key_intent(&view, &state, "v", Some("v"), false, ctrl()),
            ProxiesKeyIntent::Ignore
        );
        // Selection movement wraps and never invents rows.
        assert_eq!(proxies_next_selection(&view, 1), Some(1));
        assert_eq!(proxies_next_selection(&view, -1), Some(1));
        let mut second = view.clone();
        second.rows[0].selected = false;
        second.rows[1].selected = true;
        assert_eq!(proxies_next_selection(&second, 1), Some(0));
        assert_eq!(proxies_next_selection(&second, -1), Some(0));
        // No Host selection: Down picks the first row, Up the last row.
        let mut none = view.clone();
        none.rows[0].selected = false;
        none.selected_index = -1;
        assert_eq!(proxies_next_selection(&none, 1), Some(0));
        assert_eq!(proxies_next_selection(&none, -1), Some(1));
    }

    #[test]
    fn editor_keyboard_router_typing_submit_cancel_and_focus_controls() {
        let view = editor_view();
        let mut state = ProxiesState::default();
        state.sync(&view);
        assert_eq!(state.editor_focus, ProxiesEditorFocus::Name);
        // Text field: printable text / Space / Backspace / Ctrl+V.
        assert_eq!(
            intent(&view, &state, "a", Some("a"), false),
            ProxiesKeyIntent::AppendText("a".to_owned())
        );
        assert_eq!(
            intent(&view, &state, "space", None, false),
            ProxiesKeyIntent::AppendText(" ".to_owned())
        );
        assert_eq!(
            intent(&view, &state, "backspace", None, false),
            ProxiesKeyIntent::Backspace
        );
        assert_eq!(
            proxies_key_intent(&view, &state, "v", Some("v"), false, ctrl()),
            ProxiesKeyIntent::Paste
        );
        // Ctrl+C / Ctrl+A / Ctrl+X are routed to the shared line editor.
        assert_eq!(
            proxies_key_intent(&view, &state, "c", Some("c"), false, ctrl()),
            ProxiesKeyIntent::Copy
        );
        assert_eq!(
            proxies_key_intent(&view, &state, "a", Some("a"), false, ctrl()),
            ProxiesKeyIntent::SelectAll
        );
        assert_eq!(
            proxies_key_intent(&view, &state, "x", Some("x"), false, ctrl()),
            ProxiesKeyIntent::Cut
        );
        // Enter in a text field submits only when the Host allows saving.
        assert_eq!(
            intent(&view, &state, "enter", None, false),
            ProxiesKeyIntent::SubmitEditor
        );
        let mut disabled = view.clone();
        disabled.editor_save_enabled = false;
        assert_eq!(
            intent(&disabled, &state, "enter", None, false),
            ProxiesKeyIntent::Ignore
        );
        // Arrows in a text field move the caret (never cycle protocol).
        assert_eq!(
            intent(&view, &state, "left", None, false),
            ProxiesKeyIntent::MoveCaret(Motion::Left, false)
        );
        assert_eq!(
            intent(&view, &state, "right", None, false),
            ProxiesKeyIntent::MoveCaret(Motion::Right, false)
        );
        assert_eq!(
            intent(&view, &state, "home", None, true),
            ProxiesKeyIntent::MoveCaret(Motion::Home, true)
        );
        assert_eq!(
            intent(&view, &state, "delete", None, false),
            ProxiesKeyIntent::Delete
        );
        let ctrl_left = ProxiesKeyMods {
            control: true,
            shift: true,
            ..ctrl()
        };
        assert_eq!(
            proxies_key_intent(&view, &state, "left", Some("left"), false, ctrl_left),
            ProxiesKeyIntent::MoveCaret(Motion::WordLeft, true)
        );
        // Esc cancels the editor only; Tab / Shift+Tab move focus.
        assert_eq!(
            intent(&view, &state, "escape", None, false),
            ProxiesKeyIntent::CancelEditor
        );
        assert_eq!(
            intent(&view, &state, "tab", None, false),
            ProxiesKeyIntent::FocusNext
        );
        assert_eq!(
            intent(&view, &state, "tab", None, true),
            ProxiesKeyIntent::FocusPrev
        );

        // Protocol focus: Left/Right + Enter/Space cycle; text keys ignored.
        state.editor_focus = ProxiesEditorFocus::Protocol;
        assert_eq!(
            intent(&view, &state, "right", None, false),
            ProxiesKeyIntent::CycleProtocol(1)
        );
        assert_eq!(
            intent(&view, &state, "left", None, false),
            ProxiesKeyIntent::CycleProtocol(-1)
        );
        assert_eq!(
            intent(&view, &state, "space", None, false),
            ProxiesKeyIntent::CycleProtocol(1)
        );
        assert_eq!(
            intent(&view, &state, "enter", None, false),
            ProxiesKeyIntent::CycleProtocol(1)
        );
        assert_eq!(
            intent(&view, &state, "a", Some("a"), false),
            ProxiesKeyIntent::Ignore
        );
        assert_eq!(
            intent(&view, &state, "backspace", None, false),
            ProxiesKeyIntent::Ignore
        );
        // DNS focus: Enter / Space toggle; nothing else.
        state.editor_focus = ProxiesEditorFocus::Dns;
        assert_eq!(
            intent(&view, &state, "space", None, false),
            ProxiesKeyIntent::ToggleDns
        );
        assert_eq!(
            intent(&view, &state, "enter", None, false),
            ProxiesKeyIntent::ToggleDns
        );
        assert_eq!(
            intent(&view, &state, "a", Some("a"), false),
            ProxiesKeyIntent::Ignore
        );
        // Save / Cancel buttons: Enter / Space activate the focused button.
        for focus in [ProxiesEditorFocus::Save, ProxiesEditorFocus::Cancel] {
            state.editor_focus = focus;
            assert_eq!(
                intent(&view, &state, "enter", None, false),
                ProxiesKeyIntent::ActivateFocus
            );
            assert_eq!(
                intent(&view, &state, "space", None, false),
                ProxiesKeyIntent::ActivateFocus
            );
            assert_eq!(
                intent(&view, &state, "a", Some("a"), false),
                ProxiesKeyIntent::Ignore
            );
        }
        // The Host in-flight test flag is background-only: it must not block
        // editing the draft.
        let mut testing = view.clone();
        testing.test_in_flight = true;
        state.editor_focus = ProxiesEditorFocus::Name;
        assert_eq!(
            intent(&testing, &state, "a", Some("a"), false),
            ProxiesKeyIntent::AppendText("a".to_owned())
        );
        assert_eq!(
            intent(&testing, &state, "enter", None, false),
            ProxiesKeyIntent::SubmitEditor
        );
    }

    #[test]
    fn editor_keyboard_handles_dead_keys_and_altgr_character_input() {
        let view = editor_view();
        let mut state = ProxiesState::default();
        state.sync(&view);
        state.editor_focus = ProxiesEditorFocus::Name;
        // Dead-key / compose start: swallowed, never appended literally.
        assert_eq!(
            proxies_key_intent(&view, &state, "^", Some("^"), true, mods(false)),
            ProxiesKeyIntent::Ignore
        );
        assert_eq!(
            proxies_key_intent(&view, &state, "`", Some("`"), true, mods(false)),
            ProxiesKeyIntent::Ignore
        );
        // AltGr (Ctrl+Alt) produced character: append it (not treated as V).
        let altgr = ProxiesKeyMods {
            control: true,
            alt: true,
            shift: false,
            platform: false,
        };
        assert_eq!(
            proxies_key_intent(&view, &state, "e", Some("€"), true, altgr),
            ProxiesKeyIntent::AppendText("€".to_owned())
        );
        // Dead key on a button focus: still swallowed.
        state.editor_focus = ProxiesEditorFocus::Save;
        assert_eq!(
            proxies_key_intent(&view, &state, "^", Some("^"), true, mods(false)),
            ProxiesKeyIntent::Ignore
        );
        // Hidden / blocked layers swallow character input even with AltGr.
        let hidden = ProxiesView::default();
        assert_eq!(
            proxies_key_intent(&hidden, &state, "e", Some("€"), true, altgr),
            ProxiesKeyIntent::Ignore
        );
        assert_eq!(
            proxies_key_intent(&blocked_view(), &state, "e", Some("€"), true, altgr),
            ProxiesKeyIntent::Ignore
        );
    }

    #[test]
    fn pending_calls_swallow_every_key_in_every_layer() {
        let t0 = Instant::now();
        let cases: [(ProxiesView, ProxiesPending); 5] = [
            (editor_view(), ProxiesPending::SaveEditor),
            (manager_view(), ProxiesPending::Duplicate),
            (manager_view(), ProxiesPending::RemoveRequest),
            (confirm_view(), ProxiesPending::RemoveConfirm),
            (blocked_view(), ProxiesPending::ClearReferences),
        ];
        for (view, pending) in cases {
            let mut state = ProxiesState::default();
            state.sync_at(&view, t0);
            state.pending = Some(pending);
            state.pending_started = Some(t0);
            for key in [
                "escape",
                "esc",
                "enter",
                "return",
                "space",
                "tab",
                "backspace",
                "a",
                "down",
                "up",
                "left",
                "right",
            ] {
                assert_eq!(
                    intent(&view, &state, key, Some("a"), false),
                    ProxiesKeyIntent::Ignore,
                    "{pending:?} key {key}"
                );
            }
            assert_eq!(
                proxies_key_intent(&view, &state, "v", Some("v"), false, ctrl()),
                ProxiesKeyIntent::Ignore,
                "{pending:?} Ctrl+V"
            );
        }
    }

    #[test]
    fn hidden_view_and_close_clear_local_state_for_every_layer() {
        let t0 = Instant::now();
        let mut state = ProxiesState::default();
        state.sync_at(&editor_view(), t0);
        state.pending = Some(ProxiesPending::Duplicate);
        state.inline_error = Some("x".to_owned());
        assert!(state.append_text(ProxiesTextField::Name, "secret-name"));
        assert!(state.append_text(ProxiesTextField::Password, "topsecret"));
        // A hidden projection carrying stale fields (Host closes the modal)
        // clears local state and never reseeds drafts from hidden rows.
        let mut hidden = editor_view();
        hidden.visible = false;
        state.sync_at(&hidden, t0);
        assert_eq!(state.rendered_open, false);
        assert_eq!(state.pending, None);
        assert_eq!(state.inline_error, None);
        assert!(state.name.is_empty());
        assert!(state.password.is_empty());
        assert_eq!(state.focus, ProxiesManagerFocus::List);
        assert_eq!(state.editor_focus, ProxiesEditorFocus::Name);
        assert!(!format!("{state:?}").contains("topsecret"));
        // Reopening seeds fresh from the visible projection.
        let mut reopened = manager_view();
        reopened.editor_visible = false;
        state.sync_at(&reopened, t0);
        assert!(state.rendered_open);
        assert_eq!(state.focus, ProxiesManagerFocus::List);
        assert_eq!(state.pending, None);
        assert!(state.name.is_empty());
    }

    #[test]
    fn protocol_cycling_wraps_and_invalid_projection_falls_back_to_socks5() {
        let mut view = editor_view();
        assert_eq!(view.normalized_protocol_index(), 2);
        assert_eq!(proxies_next_protocol(&view, 1), 3);
        assert_eq!(proxies_next_protocol(&view, -1), 1);
        view.editor_protocol_index = 3;
        assert_eq!(proxies_next_protocol(&view, 1), 0);
        view.editor_protocol_index = 0;
        assert_eq!(proxies_next_protocol(&view, -1), 3);
        // Out-of-range Host index behaves like Host `proxy_protocol_at`: SOCKS5.
        view.editor_protocol_index = 9;
        assert_eq!(view.normalized_protocol_index(), 2);
        assert_eq!(proxies_next_protocol(&view, 1), 3);
        view.editor_protocol_index = -1;
        assert_eq!(view.normalized_protocol_index(), 2);
        assert_eq!(
            PROXIES_PROTOCOLS,
            ["SOCKS4", "SOCKS4a", "SOCKS5", "HTTP CONNECT"]
        );
    }

    // -----------------------------------------------------------------------
    // Regression: actual toolbar button plan + emit path (Phase 14 E2E bug)
    //
    // The real handler `ShellView::proxies_activate_button` is exactly:
    //   `proxies_button_actions(&mut self.proxies, &view, button, now)`
    //   -> (if non-empty) `proxies_emit_sequence(actions, |a| self.dispatch(...))`
    // These tests exercise those two functions together, proving that the
    // Duplicate / Remove pair is emitted *after* the pending guard is set
    // (the old code checked `pending` inside the pair emitter and dropped both
    // calls, leaving a 6 s timeout with no Host call).
    // -----------------------------------------------------------------------

    #[test]
    fn toolbar_duplicate_button_plans_pending_and_emits_both_host_calls() {
        let t0 = Instant::now();
        let view = manager_view();
        let mut state = ProxiesState::default();
        state.sync_at(&view, t0);

        // 1) The button handler plans: pending is set *and* two actions are returned.
        let actions =
            proxies_button_actions(&mut state, &view, ProxiesToolbarButton::Duplicate, t0);
        assert_eq!(
            state.pending,
            Some(ProxiesPending::Duplicate),
            "Duplicate must raise the pending guard before emitting"
        );
        assert_eq!(state.pending_started, Some(t0));
        assert_eq!(actions.len(), 2, "both Host calls are in the plan");
        assert_eq!(
            method_and_args(&actions[0]),
            ("prepare_proxy_context_menu", vec![HostArg::Int(0)])
        );
        assert_eq!(
            method_and_args(&actions[1]),
            ("duplicate_proxy_from_menu", Vec::new())
        );

        // 2) The button handler emits through `proxies_emit_sequence`: the
        // pending guard is already set, yet both actions reach the dispatcher
        // in order (this is the regression — emit must not veto on pending).
        let mut emitted = Vec::new();
        let emitted_count = proxies_emit_sequence(actions, |action| emitted.push(action));
        assert_eq!(
            emitted_count, 2,
            "both calls dispatched after pending is set"
        );
        assert_eq!(
            emitted
                .iter()
                .map(method_and_args)
                .collect::<Vec<(&'static str, Vec<HostArg>)>>(),
            vec![
                ("prepare_proxy_context_menu", vec![HostArg::Int(0)]),
                ("duplicate_proxy_from_menu", Vec::new()),
            ],
            "the real prepare -> duplicate sequence reaches the Host dispatcher in order"
        );
        assert_eq!(state.pending, Some(ProxiesPending::Duplicate));
        assert_eq!(state.inline_error, None);

        // 3) A second click / Enter while pending plans nothing and cannot
        // double-submit or displace the pending guard.
        for button in [
            ProxiesToolbarButton::Duplicate,
            ProxiesToolbarButton::Remove,
            ProxiesToolbarButton::New,
            ProxiesToolbarButton::Close,
        ] {
            assert!(
                proxies_button_actions(&mut state, &view, button, t0).is_empty(),
                "{button:?} must be inert while duplicate is pending"
            );
        }
        assert_eq!(state.pending, Some(ProxiesPending::Duplicate));
        for key in ["escape", "enter", "space", "a", "down"] {
            assert_eq!(
                intent(&view, &state, key, Some("a"), false),
                ProxiesKeyIntent::Ignore
            );
        }

        // 4) The dispatcher recorded exactly the two real Host calls (a fresh
        // recording sink proves nothing else was emitted by the plan).
        let mut sent = Vec::new();
        let again = proxies_button_actions(&mut state, &view, ProxiesToolbarButton::Duplicate, t0);
        assert!(again.is_empty());
        let count = proxies_emit_sequence(again, |action| sent.push(action));
        assert_eq!(count, 0);
        assert!(sent.is_empty());

        // 5) When the pending duplicate guard times out, the inline failure is
        // the Duplicate timeout (not a spurious success).
        state.sync_at(&view, t0 + PROXIES_TIMEOUT);
        assert_eq!(state.pending, None);
        assert_eq!(state.inline_error.as_deref(), Some("复制未完成，请重试。"));
    }

    #[test]
    fn toolbar_duplicate_button_uses_selected_host_row_index_in_emitted_pair() {
        let t0 = Instant::now();
        let mut view = manager_view();
        view.rows[0].selected = false;
        view.rows[1].selected = true;
        view.selected_index = 1;
        let mut state = ProxiesState::default();
        state.sync_at(&view, t0);

        let actions =
            proxies_button_actions(&mut state, &view, ProxiesToolbarButton::Duplicate, t0);
        let mut emitted = Vec::new();
        let count = proxies_emit_sequence(actions, |action| emitted.push(action));
        assert_eq!(count, 2);
        assert_eq!(state.pending, Some(ProxiesPending::Duplicate));
        assert_eq!(
            emitted
                .iter()
                .map(method_and_args)
                .collect::<Vec<(&'static str, Vec<HostArg>)>>(),
            vec![
                ("prepare_proxy_context_menu", vec![HostArg::Int(1)]),
                ("duplicate_proxy_from_menu", Vec::new()),
            ],
            "prepare targets the real Host-selected row index"
        );
    }

    #[test]
    fn toolbar_remove_button_plans_pending_and_emits_both_host_calls() {
        let t0 = Instant::now();
        let view = manager_view();
        let mut state = ProxiesState::default();
        state.sync_at(&view, t0);

        let actions = proxies_button_actions(&mut state, &view, ProxiesToolbarButton::Remove, t0);
        assert_eq!(
            state.pending,
            Some(ProxiesPending::RemoveRequest),
            "Remove must raise its own pending guard before emitting"
        );
        assert_eq!(state.pending_started, Some(t0));
        assert_eq!(actions.len(), 2);
        assert_eq!(
            method_and_args(&actions[0]),
            ("prepare_proxy_context_menu", vec![HostArg::Int(0)])
        );
        assert_eq!(
            method_and_args(&actions[1]),
            ("remove_proxy_from_menu", Vec::new())
        );

        // Emit exactly like the real button handler: both calls reach the
        // dispatcher after pending has been set.
        let mut emitted = Vec::new();
        let emitted_count = proxies_emit_sequence(actions, |action| emitted.push(action));
        assert_eq!(emitted_count, 2);
        assert_eq!(
            emitted
                .iter()
                .map(method_and_args)
                .collect::<Vec<(&'static str, Vec<HostArg>)>>(),
            vec![
                ("prepare_proxy_context_menu", vec![HostArg::Int(0)]),
                ("remove_proxy_from_menu", Vec::new()),
            ],
            "the real prepare -> remove sequence reaches the Host dispatcher in order"
        );
        assert_eq!(state.pending, Some(ProxiesPending::RemoveRequest));
        assert_eq!(state.inline_error, None);

        // Double click / keyboard activation / Esc while pending: inert.
        for button in [
            ProxiesToolbarButton::New,
            ProxiesToolbarButton::Edit,
            ProxiesToolbarButton::Duplicate,
            ProxiesToolbarButton::Test,
            ProxiesToolbarButton::Remove,
            ProxiesToolbarButton::Close,
        ] {
            assert!(
                proxies_button_actions(&mut state, &view, button, t0).is_empty(),
                "{button:?} must be inert while the remove request is pending"
            );
        }
        for key in ["escape", "enter", "space", "tab", "a"] {
            assert_eq!(
                intent(&view, &state, key, Some("a"), false),
                ProxiesKeyIntent::Ignore
            );
        }
        assert_eq!(state.pending, Some(ProxiesPending::RemoveRequest));

        // Stale same-layer projection is not an answer; timeout clears the
        // guard with the RemoveRequest-specific failure (not Duplicate's).
        state.sync_at(&view, t0 + Duration::from_millis(400));
        assert_eq!(state.pending, Some(ProxiesPending::RemoveRequest));
        state.sync_at(&view, t0 + PROXIES_TIMEOUT);
        assert_eq!(state.pending, None);
        assert_eq!(
            state.inline_error.as_deref(),
            Some("打开移除确认未完成，请重试。")
        );

        // After the timeout a fresh click re-plans and re-emits the pair.
        let retry_t = t0 + PROXIES_TIMEOUT + Duration::from_millis(1);
        let retry =
            proxies_button_actions(&mut state, &view, ProxiesToolbarButton::Remove, retry_t);
        assert_eq!(state.pending, Some(ProxiesPending::RemoveRequest));
        let mut retry_emitted = Vec::new();
        assert_eq!(
            proxies_emit_sequence(retry, |action| retry_emitted.push(action)),
            2
        );
        assert_eq!(retry_emitted.len(), 2);
    }

    #[test]
    fn toolbar_remove_button_uses_selected_host_row_index_in_emitted_pair() {
        let t0 = Instant::now();
        let mut view = manager_view();
        view.rows[0].selected = false;
        view.rows[1].selected = true;
        view.selected_index = 1;
        let mut state = ProxiesState::default();
        state.sync_at(&view, t0);

        let actions = proxies_button_actions(&mut state, &view, ProxiesToolbarButton::Remove, t0);
        let mut emitted = Vec::new();
        let count = proxies_emit_sequence(actions, |action| emitted.push(action));
        assert_eq!(count, 2);
        assert_eq!(state.pending, Some(ProxiesPending::RemoveRequest));
        assert_eq!(
            emitted
                .iter()
                .map(method_and_args)
                .collect::<Vec<(&'static str, Vec<HostArg>)>>(),
            vec![
                ("prepare_proxy_context_menu", vec![HostArg::Int(1)]),
                ("remove_proxy_from_menu", Vec::new()),
            ],
            "prepare targets the real Host-selected row index"
        );
    }

    #[test]
    fn remove_request_pending_resolves_from_confirm_blocked_refusal_worker_error_or_timeout() {
        let t0 = Instant::now();
        let view = manager_view();
        let plan_remove = |state: &mut ProxiesState, at: Instant| {
            proxies_button_actions(state, &view, ProxiesToolbarButton::Remove, at)
        };

        // Host processed the pair and projected the red confirmation.
        let mut state = ProxiesState::default();
        state.sync_at(&view, t0);
        assert_eq!(plan_remove(&mut state, t0).len(), 2);
        state.sync_at(&confirm_view(), t0 + Duration::from_secs(1));
        assert_eq!(
            state.pending, None,
            "remove_confirm_visible resolves the request"
        );
        assert_eq!(state.inline_error, None);

        // Host processed the pair and projected the blocked warning instead.
        state.clear();
        state.sync_at(&view, t0);
        assert_eq!(plan_remove(&mut state, t0).len(), 2);
        state.sync_at(&blocked_view(), t0 + Duration::from_secs(1));
        assert_eq!(state.pending, None, "remove_blocked resolves the request");
        assert_eq!(state.inline_error, None);

        // Host refused to open the remove flow (selection disappeared): a new
        // "proxies-remove-requires-selection" status kind resolves with the
        // localized Host status as the inline error.
        state.clear();
        state.sync_at(&view, t0);
        assert_eq!(plan_remove(&mut state, t0).len(), 2);
        let mut refused = view.clone();
        refused.status_kind_text = "proxies-remove-requires-selection".to_owned();
        refused.status_text = "Select a proxy profile to delete.".to_owned();
        state.sync_at(&refused, t0 + Duration::from_secs(1));
        assert_eq!(state.pending, None);
        assert_eq!(
            state.inline_error.as_deref(),
            Some("请先选择要移除的代理配置。")
        );

        // A pre-existing failure status kind (identical to the pending
        // baseline) must not resolve a fresh retry; the timeout does.
        state.clear();
        state.sync_at(&refused, t0);
        assert_eq!(
            proxies_button_actions(&mut state, &refused, ProxiesToolbarButton::Remove, t0).len(),
            2
        );
        state.sync_at(&refused, t0 + Duration::from_secs(1));
        assert_eq!(state.pending, Some(ProxiesPending::RemoveRequest));
        state.sync_at(&refused, t0 + PROXIES_TIMEOUT);
        assert_eq!(state.pending, None);
        assert_eq!(
            state.inline_error.as_deref(),
            Some("打开移除确认未完成，请重试。")
        );

        // Worker error status with the primary method prefix.
        state.clear();
        state.sync_at(&view, t0);
        assert_eq!(plan_remove(&mut state, t0).len(), 2);
        state.observe_status("remove_proxy_from_menu: busy");
        assert_eq!(state.pending, None);
        assert_eq!(
            state.inline_error.as_deref(),
            Some("无法请求移除代理配置：busy")
        );

        // Worker error status may also name the first call in the pair.
        state.clear();
        state.sync_at(&view, t0);
        assert_eq!(plan_remove(&mut state, t0).len(), 2);
        state.observe_status("prepare_proxy_context_menu: denied");
        assert_eq!(state.pending, None);
        assert_eq!(
            state.inline_error.as_deref(),
            Some("无法请求移除代理配置：denied")
        );

        // Unrelated worker statuses are ignored; the pending guard stays.
        state.clear();
        state.sync_at(&view, t0);
        assert_eq!(plan_remove(&mut state, t0).len(), 2);
        state.observe_status("save_proxy_editor: unrelated");
        state.observe_status("duplicate_proxy_from_menu: unrelated");
        assert_eq!(state.pending, Some(ProxiesPending::RemoveRequest));
        assert_eq!(state.inline_error, None);
    }

    #[test]
    fn button_plan_covers_new_edit_test_close_and_rejects_disabled_or_lower_layer_clicks() {
        let t0 = Instant::now();
        let view = manager_view();
        let mut state = ProxiesState::default();
        state.sync_at(&view, t0);

        // New / Edit / Test / Close plan their exact single Host action and do
        // not raise a pending guard.
        assert_eq!(
            proxies_button_actions(&mut state, &view, ProxiesToolbarButton::New, t0),
            vec![start_new_proxy_action()]
        );
        assert_eq!(state.pending, None);
        assert_eq!(
            proxies_button_actions(&mut state, &view, ProxiesToolbarButton::Edit, t0),
            vec![begin_edit_proxy_action()]
        );
        assert_eq!(state.pending, None);
        assert_eq!(
            proxies_button_actions(&mut state, &view, ProxiesToolbarButton::Test, t0),
            vec![test_selected_proxy_action()]
        );
        assert_eq!(state.pending, None);
        assert_eq!(
            proxies_button_actions(&mut state, &view, ProxiesToolbarButton::Close, t0),
            vec![close_proxies_manager_action()]
        );
        assert_eq!(state.pending, None);
        // Emit the New plan through the real emit helper: exactly one call.
        let mut emitted = Vec::new();
        let actions = proxies_button_actions(&mut state, &view, ProxiesToolbarButton::New, t0);
        assert_eq!(
            proxies_emit_sequence(actions, |action| emitted.push(action)),
            1
        );
        assert_eq!(
            method_and_args(&emitted[0]),
            ("start_new_proxy", Vec::new())
        );

        // Host test-in-flight: Test plans nothing, other selected-row buttons
        // still plan; no pending is invented.
        let mut testing = view.clone();
        testing.test_in_flight = true;
        state.clear();
        state.sync_at(&testing, t0);
        assert!(
            proxies_button_actions(&mut state, &testing, ProxiesToolbarButton::Test, t0).is_empty()
        );
        assert_eq!(state.pending, None);
        assert_eq!(
            proxies_button_actions(&mut state, &testing, ProxiesToolbarButton::Edit, t0),
            vec![begin_edit_proxy_action()]
        );

        // No selection: Edit / Duplicate / Test / Remove plan nothing and leave
        // no pending state behind; New / Close still work.
        let mut none = view.clone();
        for row in &mut none.rows {
            row.selected = false;
        }
        none.selected_index = -1;
        state.clear();
        state.sync_at(&none, t0);
        for button in [
            ProxiesToolbarButton::Edit,
            ProxiesToolbarButton::Duplicate,
            ProxiesToolbarButton::Test,
            ProxiesToolbarButton::Remove,
        ] {
            assert!(
                proxies_button_actions(&mut state, &none, button, t0).is_empty(),
                "{button:?} requires a real Host selection"
            );
            assert_eq!(state.pending, None);
        }
        assert_eq!(
            proxies_button_actions(&mut state, &none, ProxiesToolbarButton::New, t0),
            vec![start_new_proxy_action()]
        );
        assert_eq!(
            proxies_button_actions(&mut state, &none, ProxiesToolbarButton::Close, t0),
            vec![close_proxies_manager_action()]
        );

        // Every button is rejected while the Host projects the editor, the red
        // confirmation or the blocked warning; no pending is started.
        for layer in [editor_view(), confirm_view(), blocked_view()] {
            state.clear();
            state.sync_at(&layer, t0);
            for button in [
                ProxiesToolbarButton::New,
                ProxiesToolbarButton::Edit,
                ProxiesToolbarButton::Duplicate,
                ProxiesToolbarButton::Test,
                ProxiesToolbarButton::Remove,
                ProxiesToolbarButton::Close,
            ] {
                assert!(
                    proxies_button_actions(&mut state, &layer, button, t0).is_empty(),
                    "{button:?} must be inert on layer {:?}",
                    layer.active_layer()
                );
                assert_eq!(state.pending, None, "{button:?} must not set pending");
            }
        }

        // begin_remove_request itself enforces the manager layer + selection
        // and the pending guard (so the Remove pending can never be bypassed).
        state.clear();
        state.sync_at(&view, t0);
        assert!(!state.begin_remove_request(&editor_view(), t0));
        assert!(!state.begin_remove_request(&confirm_view(), t0));
        assert!(!state.begin_remove_request(&blocked_view(), t0));
        assert!(!state.begin_remove_request(&none, t0));
        assert_eq!(state.pending, None);
        assert!(state.begin_remove_request(&view, t0));
        assert_eq!(state.pending, Some(ProxiesPending::RemoveRequest));
        assert!(
            !state.begin_remove_request(&view, t0),
            "double begin is rejected"
        );
    }

    // -----------------------------------------------------------------------
    // BUG-14-B: editor save error / test feedback must render outside the
    // scrolling form, directly above the footer divider, so the fixed
    // 640×440 editor card can never clip it behind the footer.
    // -----------------------------------------------------------------------

    #[test]
    fn editor_save_error_and_test_feedback_are_localized_outside_the_scrolling_form() {
        let theme = Theme::light();
        let mut view = editor_view();
        // Verifier-10 repro: New proxy, clear port → type `0` → Save/Enter.
        view.editor_error_text =
            "Cannot save proxy profile: port must be greater than zero".to_owned();
        view.test_result_text.clear();
        view.test_in_flight = false;
        view.status_kind_text = "proxies-save-failed".to_owned();

        let content = proxies_editor_feedback_content(&view, None);
        assert_eq!(
            content.error.as_deref(),
            Some("无法保存代理配置：端口必须大于 0"),
            "localized prefix + localized fixed Host detail, never a doubled English prefix"
        );
        assert_eq!(content.test, None);
        assert!(
            proxies_editor_feedback(&view, None, &theme).is_some(),
            "a Host save error produces the non-scrolling feedback block"
        );

        // Local pending timeout / worker error wins over the Host error text
        // (same precedence as the previous inline rendering).
        let content = proxies_editor_feedback_content(&view, Some(" 保存未完成，请重试。 "));
        assert_eq!(content.error.as_deref(), Some("保存未完成，请重试。"));
        // A blank inline error falls back to the Host error.
        assert_eq!(
            proxies_editor_feedback_content(&view, Some("   "))
                .error
                .as_deref(),
            Some("无法保存代理配置：端口必须大于 0")
        );
        // The older Host port sentence remains localized too.
        view.editor_error_text =
            "Cannot save proxy profile: proxy port must be a valid integer between 1 and 65535"
                .to_owned();
        assert_eq!(
            proxies_editor_feedback_content(&view, None)
                .error
                .as_deref(),
            Some("无法保存代理配置：代理端口必须是 1–65535 之间的整数")
        );

        // Test failure text is part of the same outside-form block.
        view.editor_error_text.clear();
        view.test_result_text = "Test failed: connection refused".to_owned();
        view.status_kind_text = "proxies-test-failed".to_owned();
        let content = proxies_editor_feedback_content(&view, None);
        assert_eq!(content.error, None);
        assert_eq!(
            content.test.as_deref(),
            Some("测试结果：测试失败：connection refused")
        );
        assert!(proxies_test_failed(&view));
        assert!(proxies_editor_feedback(&view, None, &theme).is_some());

        // In-flight with no result text → hint inside the same slot.
        view.test_result_text.clear();
        view.test_in_flight = true;
        let content = proxies_editor_feedback_content(&view, None);
        assert_eq!(content.error, None);
        assert_eq!(content.test.as_deref(), Some("正在测试所选代理…"));
        assert!(proxies_editor_feedback(&view, None, &theme).is_some());

        // Error + test result together: both live in the one flex_none block;
        // a passing result keeps the non-critical tone.
        view.test_in_flight = false;
        view.status_kind_text = "proxies-test-passed".to_owned();
        view.test_result_text =
            "Test passed: SOCKS5 at proxy.corp:1080 answered in 5 ms.".to_owned();
        view.editor_error_text =
            "Cannot save proxy profile: port must be greater than zero".to_owned();
        let content = proxies_editor_feedback_content(&view, None);
        assert!(content.error.is_some());
        assert!(
            content
                .test
                .as_deref()
                .is_some_and(|text| text.starts_with("测试结果：测试通过：")),
            "got {:?}",
            content.test
        );
        assert!(proxies_editor_feedback(&view, None, &theme).is_some());
        assert!(!proxies_test_failed(&view));

        // Nothing to show → no feedback block at all (no empty reserved row).
        view.editor_error_text.clear();
        view.test_result_text.clear();
        view.test_in_flight = false;
        assert_eq!(
            proxies_editor_feedback_content(&view, None),
            ProxiesEditorFeedbackContent::default()
        );
        assert!(proxies_editor_feedback(&view, None, &theme).is_none());
        assert!(proxies_editor_feedback(&view, Some("   "), &theme).is_none());

        // Structural guard: the card places the feedback block AFTER the
        // scrolling `proxies-editor-body` and BEFORE the footer divider/footer;
        // neither the card nor the form builds an inline error/test line.
        let source = include_str!("proxies_dialog.rs");
        let card_start = source
            .find("fn proxies_editor_card(")
            .expect("editor card fn exists");
        let card_tail = &source[card_start..];
        let card_end = card_tail
            .find("fn proxies_form_field(")
            .expect("next fn after editor card")
            + card_start;
        let card = &source[card_start..card_end];
        let body_at = card
            .find(".id(\"proxies-editor-body\")")
            .expect("scrolling body id");
        let feedback_at = card
            .find(".child(feedback)")
            .expect("feedback slot is attached to the card");
        let divider_at = card
            .find(".id(\"proxies-editor-footer-divider\")")
            .expect("footer divider id");
        let footer_at = card
            .find(".id(\"proxies-editor-footer\")")
            .expect("footer id");
        assert!(
            body_at < feedback_at,
            "feedback must come after the scrolling body so it is outside the form"
        );
        assert!(
            feedback_at < divider_at,
            "feedback must sit directly above the footer divider"
        );
        assert!(divider_at < footer_at, "divider must be above the buttons");
        assert!(
            !card.contains("proxies_error_line("),
            "the editor card/form must not build its own inline error line"
        );
        assert!(
            !card.contains("proxies-editor-test-result"),
            "the editor card/form must not build its own test-result line"
        );
        let helper_start = source
            .find("fn proxies_editor_feedback(")
            .expect("feedback helper exists");
        let helper_tail = &source[helper_start..];
        let helper_end = helper_tail
            .find("\n}\n")
            .map(|offset| helper_start + offset)
            .unwrap_or(source.len());
        let helper = &source[helper_start..helper_end];
        assert!(helper.contains(".id(\"proxies-editor-feedback\")"));
        assert!(helper.contains(".flex_none()"));
        assert!(helper.contains("proxies_error_line(error, theme)"));
        assert!(helper.contains("proxies-editor-test-result"));
    }

    #[test]
    fn dynamic_proxies_copy_switches_language_and_keeps_zh_cn() {
        use crate::view::language::Language;

        i18n::set_active_language(Language::ZhCn);
        assert_eq!(
            proxies_test_result_display("Test failed: connection refused"),
            "测试失败：connection refused"
        );
        assert_eq!(
            proxies_host_error_display("a proxy name must not be empty"),
            "代理名称不能为空"
        );
        assert_eq!(
            proxies_summary_display(&ProxiesView::default()),
            "0 个代理 · 0 个被已保存会话引用"
        );
        assert_eq!(
            ProxiesPending::SaveEditor.error_message("denied"),
            "保存代理配置失败：denied"
        );
        assert_eq!(
            ProxiesPending::SaveEditor.timeout_message(),
            "Saving did not complete. Try again."
        );
        assert_eq!(
            proxies_fmt("Test result: {0}", &["测试失败：x"]),
            "测试结果：测试失败：x"
        );
        assert_eq!(
            proxies_fmt(
                "Remove proxy profile `{0}`? This cannot be undone.",
                &["Corp"]
            ),
            "移除代理配置 `Corp`？此操作无法撤销。"
        );
        assert_eq!(
            proxies_fmt("Proxy protocol: {0}", &["SOCKS5"]),
            "协议：SOCKS5"
        );
        assert_eq!(
            proxies_fmt("DNS via proxy: {0}", &[proxies_tr("On")]),
            "DNS 经代理：开"
        );
        assert_eq!(
            proxies_tr("Testing the selected proxy…"),
            "正在测试所选代理…"
        );
        assert_eq!(proxies_fmt("Proxy profiles: {0}", &["2"]), "共 2 个代理");

        i18n::set_active_language(Language::EnUs);
        assert_eq!(
            proxies_test_result_display("Test failed: connection refused"),
            "Test failed: connection refused"
        );
        assert_eq!(
            proxies_host_error_display("a proxy name must not be empty"),
            "a proxy name must not be empty"
        );
        assert_eq!(
            proxies_host_error_display("some raw OS detail"),
            "some raw OS detail"
        );
        assert_eq!(
            proxies_summary_display(&ProxiesView::default()),
            "0 proxy profile(s) · 0 referenced by saved sessions"
        );
        assert_eq!(
            ProxiesPending::SaveEditor.error_message("denied"),
            "Could not save the proxy profile: denied"
        );
        assert_eq!(
            ProxiesPending::SaveEditor.timeout_message(),
            "Saving did not complete. Try again."
        );
        assert_eq!(
            proxies_fmt("Test result: {0}", &["Test passed: ok"]),
            "Test result: Test passed: ok"
        );
        assert_eq!(
            proxies_fmt(
                "Remove proxy profile `{0}`? This cannot be undone.",
                &["Corp"]
            ),
            "Remove proxy profile `Corp`? This cannot be undone."
        );
        assert_eq!(
            proxies_fmt("Proxy protocol: {0}", &["SOCKS5"]),
            "Proxy protocol: SOCKS5"
        );
        assert_eq!(
            proxies_fmt("DNS via proxy: {0}", &[proxies_tr("On")]),
            "DNS via proxy: On"
        );
        assert_eq!(
            proxies_tr("Testing the selected proxy…"),
            "Testing the selected proxy…"
        );
        assert_eq!(
            proxies_fmt("Proxy profiles: {0}", &["2"]),
            "Proxy profiles: 2"
        );
        // en-US status display uses the Host's English sentence verbatim.
        let mut view = ProxiesView::default();
        view.status_kind_text = "proxies-opened".to_owned();
        view.status_param_1_text = "2".to_owned();
        view.status_text = "Opened the Proxies manager: 2 managed proxy profile(s).".to_owned();
        assert_eq!(proxies_status_display(&view), view.status_text);

        i18n::set_active_language(Language::ZhCn);
        assert_eq!(
            proxies_status_display(&view),
            "已打开代理管理器，共 2 个托管代理配置。"
        );
        assert_eq!(
            ProxiesPending::SaveEditor.error_message("denied"),
            "保存代理配置失败：denied"
        );
    }
}

/// Stage E / E10d: shared single-line [`text_edit`] caret / selection model in
/// the Proxies editor fields (name / host / port / username / masked password).
#[cfg(test)]
mod text_edit_model_tests {
    use super::*;

    fn open_editor() -> (ProxiesView, ProxiesState) {
        let view = ProxiesView {
            visible: true,
            editor_visible: true,
            editor_session_seq: 1,
            editor_name_text: "Corp SOCKS".to_owned(),
            editor_host_text: "proxy.corp".to_owned(),
            editor_port_text: "1080".to_owned(),
            editor_username_text: "alice".to_owned(),
            editor_save_enabled: true,
            ..ProxiesView::default()
        };
        let mut state = ProxiesState::default();
        state.sync(&view);
        (view, state)
    }

    fn ctrl(control: bool) -> ProxiesKeyMods {
        ProxiesKeyMods {
            control,
            alt: false,
            shift: false,
            platform: false,
        }
    }

    #[test]
    fn proxies_caret_edits_all_fields_and_port_filters_digits() {
        let (_view, mut state) = open_editor();
        assert_eq!(state.editor_focus, ProxiesEditorFocus::Name);
        assert_eq!(state.field_caret(ProxiesTextField::Name), Caret::at(10));
        assert_eq!(state.field_caret(ProxiesTextField::Host), Caret::at(10));
        assert_eq!(state.field_caret(ProxiesTextField::Port), Caret::at(4));
        assert_eq!(state.field_caret(ProxiesTextField::Username), Caret::at(5));

        // Name: insert at Home, Delete in the middle, re-insert at the caret.
        assert!(state.move_caret(ProxiesTextField::Name, Motion::Home, false));
        assert!(state.append_text(ProxiesTextField::Name, "New "));
        assert_eq!(state.name, "New Corp SOCKS");
        assert_eq!(state.field_caret(ProxiesTextField::Name), Caret::at(4));
        assert_eq!(state.pending_name_echo.as_deref(), Some("New Corp SOCKS"));
        for _ in 0..4 {
            assert!(state.move_caret(ProxiesTextField::Name, Motion::Right, false));
        }
        assert!(state.delete_text(ProxiesTextField::Name));
        assert_eq!(state.name, "New CorpSOCKS");
        assert!(state.append_text(ProxiesTextField::Name, " "));
        assert_eq!(state.name, "New Corp SOCKS");
        assert_eq!(state.field_caret(ProxiesTextField::Name), Caret::at(9));
        assert!(state.backspace(ProxiesTextField::Name));
        assert_eq!(state.name, "New CorpSOCKS");
        assert_eq!(state.field_caret(ProxiesTextField::Name), Caret::at(8));

        // Host: word motion + selection copy/cut/paste.
        assert!(state.move_caret(ProxiesTextField::Host, Motion::Home, false));
        assert!(state.append_text(ProxiesTextField::Host, "www."));
        assert_eq!(state.host, "www.proxy.corp");
        assert_eq!(state.field_caret(ProxiesTextField::Host), Caret::at(4));
        assert!(state.move_caret(ProxiesTextField::Host, Motion::WordLeft, false));
        assert_eq!(state.field_caret(ProxiesTextField::Host), Caret::at(0));
        for _ in 0..4 {
            assert!(state.move_caret(ProxiesTextField::Host, Motion::Right, true));
        }
        assert_eq!(
            state.copy_selection(ProxiesTextField::Host).as_deref(),
            Some("www.")
        );
        let cut = state
            .cut_selection(ProxiesTextField::Host)
            .expect("cut host");
        assert_eq!(cut, "www.");
        assert_eq!(state.host, "proxy.corp");
        assert_eq!(state.field_caret(ProxiesTextField::Host), Caret::at(0));
        assert_eq!(state.pending_host_echo.as_deref(), Some("proxy.corp"));
        assert!(state.append_text(ProxiesTextField::Host, &cut));
        assert_eq!(state.host, "www.proxy.corp");
        assert_eq!(state.field_caret(ProxiesTextField::Host), Caret::at(4));

        // Port: only ASCII digits are inserted, at the caret; deletion works there.
        assert!(state.move_caret(ProxiesTextField::Port, Motion::Home, false));
        assert!(state.append_text(ProxiesTextField::Port, "x9"));
        assert_eq!(state.port, "91080");
        assert_eq!(state.field_caret(ProxiesTextField::Port), Caret::at(1));
        assert!(!state.append_text(ProxiesTextField::Port, "a"));
        assert!(state.delete_text(ProxiesTextField::Port));
        assert_eq!(state.port, "9080");
        assert_eq!(state.field_caret(ProxiesTextField::Port), Caret::at(1));

        // Username: select/cut/replace through the selection.
        assert!(state.move_caret(ProxiesTextField::Username, Motion::Left, false));
        assert!(state.append_text(ProxiesTextField::Username, "X"));
        assert_eq!(state.username, "alicXe");
        assert!(state.backspace(ProxiesTextField::Username));
        assert_eq!(state.username, "alice");
        assert_eq!(state.field_caret(ProxiesTextField::Username), Caret::at(4));
        assert!(state.move_caret(ProxiesTextField::Username, Motion::Home, true));
        assert_eq!(
            state.copy_selection(ProxiesTextField::Username).as_deref(),
            Some("alic")
        );
        assert!(state.cut_selection(ProxiesTextField::Username).is_some());
        assert_eq!(state.username, "e");
        assert!(state.append_text(ProxiesTextField::Username, "bob"));
        assert_eq!(state.username, "bobe");
        assert_eq!(state.field_caret(ProxiesTextField::Username), Caret::at(3));
        assert!(state.select_all(ProxiesTextField::Username));
        assert_eq!(
            state.copy_selection(ProxiesTextField::Username).as_deref(),
            Some("bobe")
        );
        assert!(state.backspace(ProxiesTextField::Username));
        assert_eq!(state.username, "");
        assert!(!state.backspace(ProxiesTextField::Username));
        assert!(!state.delete_text(ProxiesTextField::Username));
    }

    #[test]
    fn proxies_password_caret_uses_masked_bullets_and_never_leaks() {
        let (_view, mut state) = open_editor();
        let password = ProxiesTextField::Password;
        assert!(state.password.is_empty());
        assert!(state.append_text(password, "s3cr"));
        assert_eq!(state.password.as_str(), "s3cr");
        assert_eq!(state.password.bullets(), "••••");
        assert_eq!(state.field_caret(password), Caret::at(4));
        // Move inside the masked buffer: caret index is in bullet coordinates.
        assert!(state.move_caret(password, Motion::Left, false));
        assert!(state.move_caret(password, Motion::Left, false));
        assert!(state.append_text(password, "X"));
        assert_eq!(state.password.as_str(), "s3Xcr");
        assert_eq!(state.password.bullets(), "•••••");
        assert_eq!(state.field_caret(password), Caret::at(3));
        // Selection over masked chars never reaches the clipboard: Ctrl+C and
        // Ctrl+X are strict no-ops on the masked password (the buffer and its
        // bullets stay untouched).
        assert!(state.move_caret(password, Motion::Home, false));
        assert!(state.move_caret(password, Motion::Right, true));
        assert!(state.move_caret(password, Motion::Right, true));
        assert_eq!(state.copy_selection(password), None);
        assert_eq!(state.cut_selection(password), None);
        assert_eq!(state.password.as_str(), "s3Xcr");
        assert_eq!(state.password.bullets(), "•••••");
        // The no-op copy / cut left the masked selection intact.
        assert_eq!(state.field_caret(password), Caret { pos: 2, anchor: 0 });
        // The selected masked chars are replaced by the next typed character.
        assert!(state.append_text(password, "Z"));
        assert_eq!(state.password.as_str(), "ZXcr");
        assert_eq!(state.password.bullets(), "••••");
        assert_eq!(state.field_caret(password), Caret::at(1));
        // Ctrl+A selects all; Backspace clears the selection in one edit.
        assert!(state.select_all(password));
        assert!(state.backspace(password));
        assert_eq!(state.password.as_str(), "");
        assert_eq!(state.field_caret(password), Caret::at(0));
        assert!(!state.backspace(password));
        // The password is write-only: no echo guard is recorded for it, and
        // `Debug` never prints the buffer.
        let debug = format!("{state:?}");
        assert!(!debug.contains("ZXcr"));
        assert!(!debug.contains("Xcr"));
        assert!(!debug.contains("s3cr"));
        // Every other field was untouched by password editing.
        assert_eq!(state.name, "Corp SOCKS");
        assert_eq!(state.field_caret(ProxiesTextField::Name), Caret::at(10));
        assert_eq!(state.pending_name_echo, None);
    }

    #[test]
    fn proxies_echo_keeps_caret_and_host_adoption_places_caret_at_end() {
        let (view, mut state) = open_editor();
        assert!(state.move_caret(ProxiesTextField::Name, Motion::Home, false));
        assert!(state.append_text(ProxiesTextField::Name, "N"));
        assert!(state.append_text(ProxiesTextField::Password, "secret"));
        // Matching echo of the exact value sent -> pending clears, caret stays.
        let echo = ProxiesView {
            editor_name_text: "NCorp SOCKS".to_owned(),
            ..view.clone()
        };
        state.sync(&echo);
        state.sync(&echo);
        assert_eq!(state.name, "NCorp SOCKS");
        assert_eq!(state.pending_name_echo, None);
        assert_eq!(state.field_caret(ProxiesTextField::Name), Caret::at(1));
        // The Host never projects a password: the local write-only buffer and
        // its caret survive ordinary projections.
        assert_eq!(state.password.as_str(), "secret");
        assert_eq!(state.field_caret(ProxiesTextField::Password), Caret::at(6));
        // Host-initiated change of a field with no pending echo is adopted with
        // the caret at the end of the new value.
        let host = ProxiesView {
            editor_host_text: "other.host.example".to_owned(),
            ..echo.clone()
        };
        state.sync(&host);
        assert_eq!(state.host, "other.host.example");
        assert_eq!(state.field_caret(ProxiesTextField::Host), Caret::at(18));
        // New editor session re-seeds every draft + caret and drops the password.
        let next_session = ProxiesView {
            editor_session_seq: 2,
            editor_name_text: "Fresh".to_owned(),
            editor_host_text: "fresh.host".to_owned(),
            editor_port_text: "8080".to_owned(),
            editor_username_text: "bob".to_owned(),
            ..host
        };
        state.sync(&next_session);
        assert_eq!(state.name, "Fresh");
        assert_eq!(state.field_caret(ProxiesTextField::Name), Caret::at(5));
        assert_eq!(state.host, "fresh.host");
        assert_eq!(state.field_caret(ProxiesTextField::Host), Caret::at(10));
        assert_eq!(state.port, "8080");
        assert_eq!(state.field_caret(ProxiesTextField::Port), Caret::at(4));
        assert_eq!(state.username, "bob");
        assert_eq!(state.field_caret(ProxiesTextField::Username), Caret::at(3));
        assert!(state.password.is_empty());
        assert_eq!(
            state.field_caret(ProxiesTextField::Password),
            Caret::default()
        );
        // Closing the editor clears drafts and carets.
        let closed = ProxiesView {
            editor_visible: false,
            ..next_session
        };
        state.sync(&closed);
        assert_eq!(state.name, "");
        assert_eq!(state.field_caret(ProxiesTextField::Name), Caret::default());
    }

    #[test]
    fn proxies_editor_key_intents_route_caret_clipboard_and_keep_guards() {
        let (view, state) = open_editor();
        let plain = ProxiesKeyMods {
            control: false,
            alt: false,
            shift: false,
            platform: false,
        };
        let intent = |key: &str, key_char: Option<&str>, mods: ProxiesKeyMods| {
            proxies_key_intent(&view, &state, key, key_char, false, mods)
        };
        // Ctrl+Left/Right are word jumps; Shift extends the selection.
        let ctrl_shift_left = ProxiesKeyMods {
            control: true,
            shift: true,
            ..ctrl(true)
        };
        assert_eq!(
            intent("left", Some("left"), ctrl_shift_left),
            ProxiesKeyIntent::MoveCaret(Motion::WordLeft, true)
        );
        assert_eq!(
            intent("left", None, plain),
            ProxiesKeyIntent::MoveCaret(Motion::Left, false)
        );
        assert_eq!(intent("delete", None, plain), ProxiesKeyIntent::Delete);
        assert_eq!(
            intent("a", Some("a"), ctrl(true)),
            ProxiesKeyIntent::SelectAll
        );
        assert_eq!(intent("c", Some("c"), ctrl(true)), ProxiesKeyIntent::Copy);
        assert_eq!(intent("x", Some("x"), ctrl(true)), ProxiesKeyIntent::Cut);
        // Alt / Win chords are still swallowed.
        let alt = ProxiesKeyMods {
            control: false,
            alt: true,
            shift: false,
            platform: false,
        };
        assert_eq!(intent("a", Some("a"), alt), ProxiesKeyIntent::Ignore);
        // Pending save swallows every editing / clipboard intent.
        let mut pending_state = state.clone();
        pending_state.pending = Some(ProxiesPending::SaveEditor);
        let pending_intent = |key: &str, key_char: Option<&str>, mods: ProxiesKeyMods| {
            proxies_key_intent(&view, &pending_state, key, key_char, false, mods)
        };
        for key in ["backspace", "delete", "left", "right", "home", "end"] {
            assert_eq!(
                pending_intent(key, None, plain),
                ProxiesKeyIntent::Ignore,
                "{key}"
            );
        }
        for key in ["a", "c", "x", "v"] {
            assert_eq!(
                pending_intent(key, Some(key), ctrl(true)),
                ProxiesKeyIntent::Ignore,
                "{key}"
            );
        }
    }
}

/// Task-89: shared text-field context-menu capability snapshot for Proxies.
#[cfg(test)]
mod text_menu_caps_tests {
    use super::*;

    fn editor() -> (ProxiesView, ProxiesState) {
        let view = ProxiesView {
            visible: true,
            editor_visible: true,
            editor_session_seq: 1,
            editor_name_text: "Corp SOCKS".to_owned(),
            editor_host_text: "proxy.corp".to_owned(),
            editor_port_text: "1080".to_owned(),
            editor_username_text: "alice".to_owned(),
            editor_save_enabled: true,
            ..ProxiesView::default()
        };
        let mut state = ProxiesState::default();
        state.sync(&view);
        (view, state)
    }

    #[test]
    fn proxies_text_menu_caps_mask_password_and_follow_focus_pending_and_layer() {
        use crate::view::text_context_menu::TextMenuCaps;
        let (view, mut state) = editor();
        // Name (default focus): non-secret editable text.
        assert_eq!(
            state.text_menu_caps(&view),
            TextMenuCaps {
                has_selection: false,
                has_text: true,
                editable: true,
                masked: false,
                paste_available: false,
            }
        );
        assert!(state.select_all(ProxiesTextField::Name));
        let caps = state.text_menu_caps(&view);
        assert!(caps.has_selection && caps.has_text && caps.editable && !caps.masked);
        // Port / username are non-secret editable fields.
        state.editor_focus = ProxiesEditorFocus::Port;
        let caps = state.text_menu_caps(&view);
        assert!(caps.editable && !caps.masked && caps.has_text);
        state.editor_focus = ProxiesEditorFocus::Username;
        assert!(!state.text_menu_caps(&view).masked);
        // Masked write-only password: editable for typing/paste, but masked=true
        // keeps Cut / Copy disabled even when a selection exists.
        state.editor_focus = ProxiesEditorFocus::Password;
        assert!(state.append_text(ProxiesTextField::Password, "s3cr"));
        assert!(state.select_all(ProxiesTextField::Password));
        assert_eq!(
            state.text_menu_caps(&view),
            TextMenuCaps {
                has_selection: true,
                has_text: true,
                editable: true,
                masked: true,
                paste_available: false,
            }
        );
        // Non-text focus (protocol chip / save button) reports default caps.
        state.editor_focus = ProxiesEditorFocus::Protocol;
        assert_eq!(state.text_menu_caps(&view), TextMenuCaps::default());
        state.editor_focus = ProxiesEditorFocus::Save;
        assert_eq!(state.text_menu_caps(&view), TextMenuCaps::default());
        // Pending save disables every row, including on a text field.
        state.editor_focus = ProxiesEditorFocus::Name;
        state.pending = Some(ProxiesPending::SaveEditor);
        assert_eq!(state.text_menu_caps(&view), TextMenuCaps::default());
        state.pending = None;
        // Outside the editor layer (manager / hidden) caps are disabled.
        let mut closed = view.clone();
        closed.editor_visible = false;
        assert_eq!(state.text_menu_caps(&closed), TextMenuCaps::default());
        assert_eq!(
            state.text_menu_caps(&ProxiesView::default()),
            TextMenuCaps::default()
        );
    }
}

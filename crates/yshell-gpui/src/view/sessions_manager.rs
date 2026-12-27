//! In-shell **Sessions Manager** modal (Stage A / task-39).
//!
//! A 960×680 card over a scrim listing the Host's saved-session tree with a
//! live search field, per-session connection status, row selection/activation
//! and a Host-authoritative **Connect All** action. It replaces the Slint
//! standalone `SessionManagerWindow` tool window with an in-shell modal built
//! from the v2 [`Theme`] tokens (same vocabulary as Find / Settings / Session
//! Editor).
//!
//! ## Data flow (Host authority)
//!
//! * The rows come verbatim from `ShellState.session_tree` (wire
//!   `session_tree_rows`, Host flat tree in display order). The view never
//!   invents, sorts or filters rows itself: typing in the search field sends
//!   `update_session_search([query])` and the Host answers with the filtered
//!   tree.
//! * Per-session status comes from `ShellState.sessions_manager` (wire
//!   `saved_session_status_rows`, Host `SavedSessionStatusRow`): `idle` /
//!   `connecting` / `connected` / `failed` / `needs-auth` / `disconnected`,
//!   derived by the Host from the real runtime state of open tabs (or an
//!   honest Connect All start failure). Nothing is fabricated in the view.
//! * `connect_all_summary_text` is the Host's live outcome line for the last
//!   Connect All batch, re-derived on every projection from the status rows
//!   (`connected` / `connecting` / `failed` / `needs authentication` /
//!   `disconnected` / `not connected` counts plus failing names/reasons); the
//!   manager prints it verbatim and also shows a local timeout notice if the
//!   Host never answers within [`CONNECT_ALL_TIMEOUT`].
//! * Visibility is Shell-local (`open`; the Host has no manager-visible flag,
//!   like Find). Every other modal (Host-driven editors/managers, Settings,
//!   auth, close-tab confirm, quick connect) closes the manager in
//!   `ShellView::set_state`.
//!
//! ## Host calls
//!
//! | UI action | Host `ui_call` |
//! |---|---|
//! | typing / Backspace / Ctrl+V / clear search | `update_session_search([query])` |
//! | Refresh | `refresh_saved_sessions([])` |
//! | Expand all / Collapse all | `expand_all_saved_folders([])` / `collapse_all_saved_folders([])` |
//! | New Session / New Folder | `start_new_saved_session_editor([])` / local prompt (manager closes) |
//! | click row | `select_saved_session_by_id([id])` / `toggle_saved_folder([id])` |
//! | double-click / Enter on a row | `activate_saved_session_tree_node([id])` |
//! | Connect / Connect All | `activate_saved_session_tree_node([id])` / `connect_all_saved_sessions([])` |
//! | Edit | `load_selected_saved_session_into_editor([])` (manager closes; Host projects the editor) |
//! | Duplicate | `duplicate_selected_saved_session([])` (manager stays; Host selects the copy) |
//! | Delete | local destructive confirm → `delete_selected_saved_session([])` (red button only) |
//! | Open SFTP | `open_selected_saved_session_sftp([])` (manager closes so the SFTP tab is visible) |
//! | Close / × / Esc / scrim | none: local `open = false` |
//!
//! ## Context menus
//!
//! Row-level actions live in local right-click menus (never a toolbar strip):
//! session rows offer Connect / Open in New Tab / Edit Session / Rename /
//! Duplicate / Open SFTP / Delete; folder rows offer New Session Here /
//! New Folder… / Rename… / Delete… / Edit Folder Defaults…; the blank list
//! area offers New Session / New Folder… / Expand All / Collapse All /
//! Refresh. Right-click selects the row first through the existing Host
//! select flow. Actions reuse the existing `ShellAction`s / Host calls and
//! the local pending guards; Delete opens the existing confirmation layer
//! (only the explicit red button dispatches the Host call). The menu is a pure
//! opacity fade (`fade_popup_in` 140 ms, no travel); closing keeps a
//! non-interactive ghost snapshot that fades out over `CLOSE_MS` (110 ms) and
//! is dropped by a stale-safe timer. Esc closes only the menu, a left/right
//! click on the transparent scrim closes it, and every key is swallowed while
//! it is open. The toolbar keeps search plus icon-only New Session / New
//! Folder buttons with tooltips.
//!
//! ## Keyboard (modal — every keydown is consumed)
//!
//! * Search focus is the default and typing always edits the search buffer
//!   (type-to-search also from the list). Printable text, Space, Backspace,
//!   Ctrl+V (single-line; control characters dropped). Every other chord is
//!   swallowed, so nothing reaches the terminal, Quick Connect, a menu or the
//!   dock behind the modal.
//! * Up / Down move the row cursor through the visible rows and tell the Host
//!   (`select_saved_session_by_id`) so selection and menu enablement follow.
//! * Enter activates the cursor row: a folder toggles via
//!   `activate_saved_session_tree_node` and the manager stays open; a session
//!   connects (Host selects + opens it in a tab) and the manager closes.
//! * Tab / Shift+Tab walk every rendered, enabled stop in visual order:
//!   search → clear × (when non-empty) → New Session → New Folder → row list
//!   → Connect → Connect All → Close (wrap; disabled/hidden stops are
//!   skipped). Space / Enter activate the focused button; in the
//!   delete-confirmation card Tab cycles Cancel ↔ Delete and Enter / Space
//!   activate the focused button (default Cancel never deletes).
//! * Esc closes the manager; a left click on the scrim closes it; clicks
//!   inside the card never do.

use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use gpui::{
    anchored, deferred, div, prelude::*, px, AnyElement, ClipboardItem, Context, Div, FontWeight,
    KeyDownEvent, MouseButton, MouseDownEvent, Rgba, Role, ScrollHandle, SharedString, Stateful,
    Window,
};
use yshell_gpui_wire::projection::SavedSessionStatusRow;
use yshell_gpui_wire::ShellProjection;

use super::accessibility;
use super::context_menu_anchor::context_menu_origin;
use super::i18n;
use super::icons;
use super::session_tree;
use super::shell::{
    move_saved_session_to_folder_action, SessionDragPayload, SessionDragPreview, ShellView,
};
use super::state::{HostArg, SessionTreeRow, ShellAction};
use super::text_edit::{self, Caret, Motion};
use super::theme::Theme;
use crate::terminal_input::quick_connect_prefer_text;

/// Dialog title / accessible name.
pub const SESSIONS_MANAGER_TITLE: &str = "Sessions Manager";
/// Card width in logical pixels. The native Sessions Manager window is exactly
/// this size: full-bleed content with the same 16 px padding. 880 px still
/// leaves the tree rows (name + host + status) plenty of room while staying
/// comfortably inside a 125–150 % DPI laptop's logical work area.
pub(crate) const MANAGER_CARD_WIDTH: f32 = 880.0;
/// Card height in logical pixels; clamps to the window. The native Sessions
/// Manager window is exactly this size (full-bleed).
pub(crate) const MANAGER_CARD_HEIGHT: f32 = 620.0;
/// How long a `connect_all_saved_sessions` Host call may stay in flight
/// before the local pending guard clears with an honest notice.
pub const CONNECT_ALL_TIMEOUT: Duration = Duration::from_secs(6);
/// Localized timeout notice (English source; `manager_tr` localizes it).
pub const CONNECT_ALL_TIMEOUT_MESSAGE: &str = "Connect All did not complete. Try again.";
/// How long a Duplicate / Delete Host call may stay in flight before the
/// local pending guard clears with an honest notice.
pub const SESSION_ACTION_TIMEOUT: Duration = Duration::from_secs(6);
/// Localized timeout notice for a session action (English source; `manager_tr`
/// localizes it).
pub const SESSION_ACTION_TIMEOUT_MESSAGE: &str = "The action did not complete. Try again.";

/// Local catalog for Sessions Manager copy that is not in the shared
/// `view::i18n` catalog. Unknown keys fall back to `i18n::t` (English).
fn manager_tr(en: &'static str) -> &'static str {
    if crate::view::i18n::is_english() {
        return en;
    }
    match en {
        "Sessions Manager" => "会话管理器",
        "Sessions Manager..." => "会话管理器…",
        "No saved sessions yet." => "还没有保存的会话。",
        "↑/↓ select · Enter connect · Esc close" => "↑/↓ 选择 · Enter 连接 · Esc 关闭",
        "Connect All did not complete. Try again." => "全部连接未完成，请重试。",
        "No sessions match the search." => "没有匹配搜索的已保存会话。",
        "Up/Down select · Enter connect · Tab search/list · Esc close" => {
            "↑/↓ 选择 · Enter 连接 · Tab 切换搜索/列表 · Esc 关闭"
        }
        "Select a saved session to edit, duplicate, delete or open SFTP." => {
            "请选择一个已保存会话以编辑、复制、删除或打开 SFTP。"
        }
        "Select a saved session to edit, rename, duplicate, delete or open SFTP." => {
            "请选择一个已保存会话以编辑、重命名、复制、删除或打开 SFTP。"
        }
        "Select a saved session or folder to rename." => "请选择要重命名的已保存会话或文件夹。",
        "A name is required." => "名称不能为空。",
        "Renaming…" => "正在重命名…",
        "Rename" => "重命名",
        "Rename this saved session or folder (F2)." => "重命名此已保存会话或文件夹（F2）。",
        "Up/Down select · F2 rename · Enter connect · Esc close" => {
            "↑/↓ 选择 · F2 重命名 · Enter 连接 · Esc 关闭"
        }
        "Selected:" => "已选：",
        "Delete saved session `{0}`? This cannot be undone." => {
            "删除已保存会话 `{0}`？此操作无法撤销。"
        }
        "Open tabs for `{0}` are closed too." => "`{0}` 的已打开标签页也将被关闭。",
        "Deleting…" => "正在删除…",
        "The selected session changed. Delete cancelled." => "所选会话已变更，删除已取消。",
        "The action did not complete. Try again." => "操作未完成，请重试。",
        "Working…" => "处理中…",
        "Clear" => "清除",
        "The folder no longer exists." => "文件夹已不存在。",
        "Delete folder `{0}` and everything inside it? This cannot be undone." => {
            "删除文件夹 `{0}` 及其中的所有内容？此操作无法撤销。"
        }
        _ => i18n::t(en),
    }
}

/// Folder-row session-count badge from the Host row `detail`. Localized
/// dynamically so neither language leaks the other's copy (`3 个会话` in
/// zh-CN, `3 sessions` in en-US).
fn sessions_count_badge(detail: &str) -> String {
    if i18n::is_english() {
        format!("{detail} sessions")
    } else {
        format!("{detail} 个会话")
    }
}

// ---------------------------------------------------------------------------
// Host-projected view model
// ---------------------------------------------------------------------------

/// Host-projected Sessions Manager data: saved-session count, live
/// per-saved-session status rows and the last Connect All outcome summary.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionsManagerView {
    /// `saved_session_count`: total saved sessions in the Host config tree.
    pub saved_session_count: i32,
    /// `saved_session_status_rows`: one row per saved profile, in saved
    /// profile order (live runtime status / honest Connect All failure).
    pub status_rows: Vec<SavedSessionStatusRow>,
    /// `connect_all_summary_text`: Host-composed outcome of the last Connect
    /// All batch; empty before any batch has run.
    pub connect_all_summary_text: String,
    /// `connect_all_sequence`: monotonic Host Connect All batch counter
    /// (`0` before any batch). The pending guard resolves when it advances,
    /// even if a repeated batch produces the identical summary text.
    pub connect_all_sequence: i32,
}

impl SessionsManagerView {
    /// Mirror the real Host fields from the wire projection.
    pub fn from_projection(projection: &ShellProjection) -> Self {
        Self {
            saved_session_count: projection.saved_session_count,
            status_rows: projection.saved_session_status_rows.clone(),
            connect_all_summary_text: projection.connect_all_summary_text.clone(),
            connect_all_sequence: projection.connect_all_sequence,
        }
    }

    /// Live status row for one saved-session profile id.
    pub fn status_for(&self, session_id: &str) -> Option<&SavedSessionStatusRow> {
        self.status_rows
            .iter()
            .find(|row| row.session_id == session_id)
    }
}

/// Localized label for a projected session state id. Unknown ids fall back to
/// `Idle` (the Host only emits the documented ids).
pub fn session_status_label(state_text: &str) -> &'static str {
    match state_text {
        "connected" => manager_tr("Connected"),
        "connecting" => manager_tr("Connecting"),
        "failed" => manager_tr("Failed"),
        "needs-auth" => manager_tr("Authentication required"),
        "disconnected" => manager_tr("Disconnected"),
        _ => manager_tr("Idle"),
    }
}

/// Localized fixed failure reasons from the Host's session status rows and
/// Connect All summary. Unknown error detail (OS / protocol text) stays
/// verbatim in both languages.
#[must_use]
pub fn session_error_display(reason: &str) -> String {
    let trimmed = reason.trim();
    if trimmed.is_empty() || i18n::is_english() {
        return trimmed.to_owned();
    }
    let key: Option<&'static str> = match trimmed {
        "requires interactive authentication" | "interactive authentication required" => {
            Some("requires interactive authentication")
        }
        "host key confirmation is required" => Some("host key confirmation is required"),
        "connection did not start" => Some("connection did not start"),
        "connection failed" => Some("connection failed"),
        _ => None,
    };
    key.map_or_else(|| trimmed.to_owned(), |key| i18n::t(key).to_owned())
}

/// Localize the Connect All scope label embedded in the Host summary.
fn connect_all_scope_display(scope: &str) -> String {
    let scope = scope.trim();
    if let Some(query) = scope
        .strip_prefix("saved sessions matching `")
        .and_then(|rest| rest.strip_suffix('`'))
    {
        return format!("匹配 `{query}` 的已保存会话");
    }
    if let Some(folder) = scope
        .strip_prefix("saved sessions in folder `")
        .and_then(|rest| rest.strip_suffix('`'))
    {
        return format!("文件夹 `{folder}` 中的已保存会话");
    }
    if scope == "all saved sessions" {
        return "全部已保存会话".to_owned();
    }
    scope.to_owned()
}

/// Extract the numeric prefix of one `"{n} <label>"` summary bucket.
fn connect_all_count<'a>(part: &'a str, suffix: &str) -> Option<&'a str> {
    part.strip_suffix(suffix)
        .map(str::trim)
        .filter(|value| !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()))
}

/// Localized presentation of the Host-composed Connect All live summary.
///
/// Host sentence:
/// `Connect All ({scope}): {connected} connected, {connecting} connecting,
/// {failed} failed, {needs_auth} needs authentication, {disconnected}
/// disconnected, {idle} not connected of {total} saved session(s). Failed:
/// {name} ({reason}); ...`
///
/// The structured counters and the fixed failure reasons are translated; names
/// and unknown raw error detail stay verbatim. Any unrecognised shape keeps the
/// Host text unchanged instead of guessing.
#[must_use]
pub fn connect_all_summary_display(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() || i18n::is_english() {
        return trimmed.to_owned();
    }
    let Some(rest) = trimmed.strip_prefix("Connect All (") else {
        return trimmed.to_owned();
    };
    let Some((scope, rest)) = rest.split_once("): ") else {
        return trimmed.to_owned();
    };
    let (counts_part, details_part) = match rest.split_once(" Failed: ") {
        Some((counts, details)) => (
            counts.trim().strip_suffix('.').unwrap_or(counts.trim()),
            Some(details.trim().strip_suffix('.').unwrap_or(details.trim())),
        ),
        None => (rest.trim().strip_suffix('.').unwrap_or(rest.trim()), None),
    };
    let parts: Vec<&str> = counts_part.split(", ").collect();
    if parts.len() != 6 {
        return trimmed.to_owned();
    }
    let Some(connected) = connect_all_count(parts[0], " connected") else {
        return trimmed.to_owned();
    };
    let Some(connecting) = connect_all_count(parts[1], " connecting") else {
        return trimmed.to_owned();
    };
    let Some(failed) = connect_all_count(parts[2], " failed") else {
        return trimmed.to_owned();
    };
    let Some(needs_auth) = connect_all_count(parts[3], " needs authentication") else {
        return trimmed.to_owned();
    };
    let Some(disconnected) = connect_all_count(parts[4], " disconnected") else {
        return trimmed.to_owned();
    };
    let Some(tail) = parts[5].strip_suffix(" saved session(s)") else {
        return trimmed.to_owned();
    };
    let Some((idle, total)) = tail.split_once(" not connected of ") else {
        return trimmed.to_owned();
    };
    let idle = idle.trim();
    let total = total.trim();
    if idle.is_empty()
        || !idle.bytes().all(|b| b.is_ascii_digit())
        || total.is_empty()
        || !total.bytes().all(|b| b.is_ascii_digit())
    {
        return trimmed.to_owned();
    }
    let scope = connect_all_scope_display(scope);
    let mut out = format!(
        "全部连接（{scope}）：{connected} 个已连接，{connecting} 个连接中，{failed} 个失败，{needs_auth} 个需要认证，{disconnected} 个已断开，{idle} 个未连接，共 {total} 个已保存会话。"
    );
    if let Some(details) = details_part {
        if !details.is_empty() {
            let details = details
                .split("; ")
                .map(|entry| {
                    let entry = entry.trim();
                    // Only rewrite the fixed Host reasons; names and raw
                    // error detail (which may itself contain parentheses) stay
                    // verbatim.
                    for (reason, key) in [
                        (
                            "requires interactive authentication",
                            "requires interactive authentication",
                        ),
                        ("connection failed", "connection failed"),
                        (
                            "host key confirmation is required",
                            "host key confirmation is required",
                        ),
                        ("connection did not start", "connection did not start"),
                        (
                            "interactive authentication required",
                            "requires interactive authentication",
                        ),
                    ] {
                        let suffix = format!(" ({reason})");
                        if let Some(name) = entry.strip_suffix(&suffix) {
                            return format!("{name}（{}）", i18n::t(key));
                        }
                    }
                    entry.to_owned()
                })
                .collect::<Vec<_>>()
                .join("；");
            out.push_str(&format!(" 失败：{details}。"));
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Pure helpers (unit tested without GPUI)
// ---------------------------------------------------------------------------

/// Append printable single-line text to the search buffer; drops control
/// characters (e.g. newlines / tabs from a paste). Returns `true` when changed.
pub fn sessions_manager_append_text(query: &mut String, text: &str) -> bool {
    let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
    if filtered.is_empty() {
        return false;
    }
    query.push_str(&filtered);
    true
}

/// Remove the last Unicode scalar from the search buffer.
pub fn sessions_manager_backspace(query: &mut String) -> bool {
    query.pop().is_some()
}

/// Insert typed / pasted / IME-committed text at the search caret (replacing
/// any selection) with the single-line filter; returns `true` when changed.
pub fn sessions_manager_insert_text(query: &mut String, caret: &mut Caret, text: &str) -> bool {
    let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
    if filtered.is_empty() {
        return false;
    }
    text_edit::insert(query, caret, &filtered)
}

/// Caret-aware Backspace for the search buffer: removes the selection or the
/// character before the caret.
pub fn sessions_manager_backspace_at(query: &mut String, caret: &mut Caret) -> bool {
    text_edit::backspace(query, caret)
}

/// Number of session rows in the visible tree (`kind == "session"`).
pub fn visible_session_count(tree: &[SessionTreeRow]) -> usize {
    tree.iter().filter(|row| row.is_session()).count()
}

/// Whether Connect All may dispatch: at least one visible session row and no
/// in-flight Connect All request.
pub fn can_connect_all(tree: &[SessionTreeRow], pending: bool) -> bool {
    !pending && visible_session_count(tree) > 0
}

/// The session the Connect / Enter action would target: the Host-selected
/// session row first, otherwise the row under the local keyboard cursor when
/// it is a session. `None` when only a folder (or nothing) is targeted.
pub fn target_session_id(tree: &[SessionTreeRow], cursor: Option<usize>) -> Option<String> {
    if let Some(row) = tree.iter().find(|row| row.is_session() && row.selected) {
        return Some(row.id.clone());
    }
    cursor
        .and_then(|index| tree.get(index))
        .filter(|row| row.is_session())
        .map(|row| row.id.clone())
}

/// The Host-selected saved-session row: the single target of Edit /
/// Duplicate / Delete / Open SFTP. Folder rows are never session-action
/// targets even when they are selected, and a session row merely under the
/// local cursor is not enough until the Host echoes `selected`.
pub fn selected_session_row(tree: &[SessionTreeRow]) -> Option<(usize, String, String)> {
    tree.iter().enumerate().find_map(|(index, row)| {
        (row.is_session() && row.selected).then(|| {
            (
                index,
                row.id.clone(),
                if row.label.trim().is_empty() {
                    row.id.clone()
                } else {
                    row.label.clone()
                },
            )
        })
    })
}

/// Row targeted by inline Rename (footer `Rename` / F2): the row under the
/// local cursor when it is a saved session or a non-root folder, else the
/// Host-selected row when it is one. Returns `(id, label)`. Mirrors the Slint
/// tree rule: sessions and folders can be renamed, the built-in root folder
/// (`saved-sessions`) cannot.
pub fn renameable_row(tree: &[SessionTreeRow], cursor: Option<usize>) -> Option<(String, String)> {
    let renameable =
        |row: &SessionTreeRow| row.is_session() || (row.is_folder() && row.id != "saved-sessions");
    let label_of = |row: &SessionTreeRow| {
        if row.label.trim().is_empty() {
            row.id.clone()
        } else {
            row.label.clone()
        }
    };
    let cursor_row = cursor
        .and_then(|index| tree.get(index))
        .filter(|row| renameable(row));
    cursor_row
        .or_else(|| tree.iter().find(|row| row.selected && renameable(row)))
        .map(|row| (row.id.clone(), label_of(row)))
}

/// Whether the session-action buttons (Edit / Duplicate / Delete / Open SFTP)
/// may dispatch: a Host-selected session row exists and no Host call is in
/// flight.
pub fn can_run_session_action(tree: &[SessionTreeRow], pending: bool) -> bool {
    !pending && selected_session_row(tree).is_some()
}

/// Stable signature of the visible tree used by the local Duplicate / Delete
/// pending guard to detect the Host projection that answers the call.
/// Includes the selection, expansion, label and detail of every row.
pub fn session_tree_signature(tree: &[SessionTreeRow]) -> String {
    let mut signature = String::new();
    for row in tree {
        signature.push_str(&row.kind);
        signature.push('\u{1f}');
        signature.push_str(&row.id);
        signature.push('\u{1f}');
        signature.push_str(&row.label);
        signature.push('\u{1f}');
        signature.push_str(&row.detail);
        signature.push('\u{1f}');
        signature.push(if row.selected { '1' } else { '0' });
        signature.push(if row.expanded { '1' } else { '0' });
        signature.push('\u{1e}');
    }
    signature
}

/// Initial keyboard cursor when the manager opens: the Host-selected row if
/// any, else the first session row, else the first row.
pub fn initial_cursor(tree: &[SessionTreeRow]) -> Option<usize> {
    if tree.is_empty() {
        return None;
    }
    tree.iter()
        .position(|row| row.selected)
        .or_else(|| tree.iter().position(|row| row.is_session()))
        .or(Some(0))
}

/// Every folder id in the visible tree (the `before` snapshot of the
/// Sessions-Manager New Folder return flow).
pub fn folder_ids_of(tree: &[SessionTreeRow]) -> BTreeSet<String> {
    tree.iter()
        .filter(|row| row.is_folder())
        .map(|row| row.id.clone())
        .collect()
}

/// Folder ids present in `tree` but not in `before`, in display order. Used
/// when the tree was unfiltered/expanded before the create (a normal New
/// Folder from the manager), where the sole new folder id is the created one.
pub fn new_folder_ids(before: &BTreeSet<String>, tree: &[SessionTreeRow]) -> Vec<String> {
    tree.iter()
        .filter(|row| row.is_folder() && !before.contains(&row.id))
        .map(|row| row.id.clone())
        .collect()
}

/// Map each folder row id to its parent folder id (`None` for a root folder).
/// The Host tree is a flat pre-order list with `depth` (`0` = root); the
/// parent is the nearest preceding folder at `depth - 1`.
pub fn folder_parent_map(tree: &[SessionTreeRow]) -> BTreeMap<String, Option<String>> {
    let mut stack: Vec<(i32, String)> = Vec::new();
    let mut parents = BTreeMap::new();
    for row in tree {
        if !row.is_folder() {
            continue;
        }
        while stack.last().is_some_and(|(depth, _)| *depth >= row.depth) {
            stack.pop();
        }
        let parent = stack.last().map(|(_, id)| id.clone());
        parents.insert(row.id.clone(), parent);
        stack.push((row.depth, row.id.clone()));
    }
    parents
}

/// Locate the folder created by `save_new_folder_editor` in an unfiltered,
/// expanded tree: a folder row under the expected parent (`parent_id` of the
/// manager's New Folder action; `None` = tree root) that was not in the
/// `before` tree. When `created_name` is known (the Host's validated folder
/// name), only a row with that label is accepted. Returns `None` when the
/// match is ambiguous or absent, so the caller never selects a pre-existing
/// or unrelated row.
pub fn locate_created_folder(
    tree: &[SessionTreeRow],
    created_name: &str,
    parent_id: Option<&str>,
    before_folder_ids: &BTreeSet<String>,
) -> Option<String> {
    let parents = folder_parent_map(tree);
    let mut fresh_matches: Vec<&str> = Vec::new();
    for row in tree {
        if !row.is_folder() {
            continue;
        }
        if parents.get(&row.id).and_then(|parent| parent.as_deref()) != parent_id {
            continue;
        }
        if !created_name.is_empty() && row.label != created_name {
            continue;
        }
        if !before_folder_ids.contains(&row.id) {
            fresh_matches.push(row.id.as_str());
        }
    }
    if fresh_matches.len() == 1 {
        return Some(fresh_matches[0].to_owned());
    }
    None
}

/// Row index of `row_id` in the visible tree.
pub fn row_index_of(tree: &[SessionTreeRow], row_id: &str) -> Option<usize> {
    tree.iter().position(|row| row.id == row_id)
}

/// Move the row cursor by `delta` over `len` rows (clamped at the ends).
pub fn move_row_cursor(current: Option<usize>, len: usize, delta: isize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let Some(current) = current.filter(|index| *index < len) else {
        return Some(if delta >= 0 { 0 } else { len - 1 });
    };
    let next = current as isize + delta;
    Some(next.clamp(0, len as isize - 1) as usize)
}

// ---------------------------------------------------------------------------
// Host action mapping
// ---------------------------------------------------------------------------

fn manager_ui_call(method: &'static str, args: Vec<HostArg>) -> ShellAction {
    ShellAction::HostUiCall { method, args }
}

/// Commit the search buffer: `update_session_search([query])` (untrimmed, like
/// Slint's search field; the Host trims for matching only).
pub fn sessions_manager_search_action(query: &str) -> ShellAction {
    manager_ui_call(
        "update_session_search",
        vec![HostArg::Str(query.to_owned())],
    )
}

/// Host-authoritative Connect All: `connect_all_saved_sessions([])`.
pub fn sessions_manager_connect_all_action() -> ShellAction {
    manager_ui_call("connect_all_saved_sessions", vec![])
}

/// Select a row (folder or session): `select_saved_session_by_id([id])`.
pub fn sessions_manager_select_action(id: &str) -> ShellAction {
    ShellAction::SelectSavedSession { id: id.to_owned() }
}

/// Activate a row: `activate_saved_session_tree_node([id])` (folder toggles;
/// session selects + opens in a tab).
pub fn sessions_manager_activate_action(id: &str) -> ShellAction {
    ShellAction::OpenSavedSession { id: id.to_owned() }
}

/// Toggle a folder: `toggle_saved_folder([id])`.
pub fn sessions_manager_toggle_action(id: &str) -> ShellAction {
    ShellAction::ToggleFolder { id: id.to_owned() }
}

/// Edit the Host-selected saved session:
/// `load_selected_saved_session_into_editor([])`.
pub fn sessions_manager_edit_action() -> ShellAction {
    manager_ui_call("load_selected_saved_session_into_editor", vec![])
}

/// Duplicate the Host-selected saved session:
/// `duplicate_selected_saved_session([])`.
pub fn sessions_manager_duplicate_action() -> ShellAction {
    manager_ui_call("duplicate_selected_saved_session", vec![])
}

/// Delete the Host-selected saved session:
/// `delete_selected_saved_session([])`. Only dispatched by the explicit red
/// confirmation button.
pub fn sessions_manager_delete_action() -> ShellAction {
    manager_ui_call("delete_selected_saved_session", vec![])
}

/// Delete one confirmed saved folder (and everything inside it):
/// `delete_saved_folder([id])` — the same Host call the shell's
/// `DeleteFolderPrompt` confirmation uses. Only dispatched after the explicit
/// red Delete button in the manager's local confirmation card.
pub fn sessions_manager_delete_folder_action(folder_id: &str) -> ShellAction {
    manager_ui_call(
        "delete_saved_folder",
        vec![HostArg::Str(folder_id.to_owned())],
    )
}

/// Open the Host-selected saved session as an SFTP tab:
/// `open_selected_saved_session_sftp([])`.
pub fn sessions_manager_open_sftp_action() -> ShellAction {
    manager_ui_call("open_selected_saved_session_sftp", vec![])
}

/// Commit an inline rename: `rename_saved_session([id, name])`. The Host
/// decides whether `id` is a session or a folder and persists the change; the
/// view never applies the new name optimistically. Only dispatched on Enter or
/// the footer Rename flow's commit.
pub fn sessions_manager_rename_action(id: &str, name: &str) -> ShellAction {
    manager_ui_call(
        "rename_saved_session",
        vec![HostArg::Str(id.to_owned()), HostArg::Str(name.to_owned())],
    )
}

/// Clear the saved-session selection Host-side (`clear_saved_selection([])`),
/// used when the blank area of the Sessions Manager list is clicked (A9
/// parity with the Slint tree).
pub fn sessions_manager_clear_selection_action() -> ShellAction {
    manager_ui_call("clear_saved_selection", vec![])
}

// ---------------------------------------------------------------------------
// Local modal state
// ---------------------------------------------------------------------------

/// Which zone of the manager owns the visible focus ring.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SessionsManagerFocus {
    /// The search field (default; typing always lands here).
    #[default]
    Search,
    /// The row list (Up/Down/Enter navigation).
    List,
    /// The inline clear-search `×` (only while the query is non-empty).
    ClearSearch,
    /// Toolbar icon buttons (New Session / New Folder).
    NewSession,
    NewFolder,
    /// Footer buttons.
    Connect,
    ConnectAll,
    Close,
}

impl SessionsManagerFocus {
    /// Whether this stop is the search field or the row list (the legacy
    /// keyboard zones: Up/Down move the row cursor, Enter activates a row).
    pub fn is_list_or_search(self) -> bool {
        matches!(
            self,
            SessionsManagerFocus::Search | SessionsManagerFocus::List
        )
    }
}

/// Which optional/disabled manager stops are part of the Tab chain right now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SessionsManagerTabScope {
    /// Clear-search `×` is rendered (query non-empty).
    pub clear_search: bool,
    /// The list has at least one row.
    pub list: bool,
    /// Connect is enabled (a cursor target exists, no pending call).
    pub connect: bool,
    /// Connect All is enabled.
    pub connect_all: bool,
}

/// Tab order of every manager stop before optional/disabled filtering.
pub const SESSIONS_MANAGER_TAB_ORDER: [SessionsManagerFocus; 8] = [
    SessionsManagerFocus::Search,
    SessionsManagerFocus::ClearSearch,
    SessionsManagerFocus::NewSession,
    SessionsManagerFocus::NewFolder,
    SessionsManagerFocus::List,
    SessionsManagerFocus::Connect,
    SessionsManagerFocus::ConnectAll,
    SessionsManagerFocus::Close,
];

/// The stops offered in the current projection, in visual order.
pub fn sessions_manager_tab_stops(scope: SessionsManagerTabScope) -> Vec<SessionsManagerFocus> {
    SESSIONS_MANAGER_TAB_ORDER
        .iter()
        .copied()
        .filter(|stop| match stop {
            SessionsManagerFocus::Search
            | SessionsManagerFocus::NewSession
            | SessionsManagerFocus::NewFolder
            | SessionsManagerFocus::Close => true,
            SessionsManagerFocus::ClearSearch => scope.clear_search,
            SessionsManagerFocus::List => scope.list,
            SessionsManagerFocus::Connect => scope.connect,
            SessionsManagerFocus::ConnectAll => scope.connect_all,
        })
        .collect()
}

/// Step one manager focus stop forward/backward with wrap-around, skipping
/// stops that are hidden or disabled. A stale focus keeps moving from its
/// position in the canonical order.
pub fn sessions_manager_tab_step(
    current: SessionsManagerFocus,
    forward: bool,
    scope: SessionsManagerTabScope,
) -> SessionsManagerFocus {
    let stops = sessions_manager_tab_stops(scope);
    if stops.is_empty() {
        return SessionsManagerFocus::Search;
    }
    let len = SESSIONS_MANAGER_TAB_ORDER.len();
    let mut index = SESSIONS_MANAGER_TAB_ORDER
        .iter()
        .position(|stop| *stop == current)
        .unwrap_or(0);
    for _ in 0..len {
        index = if forward {
            (index + 1) % len
        } else {
            (index + len - 1) % len
        };
        let candidate = SESSIONS_MANAGER_TAB_ORDER[index];
        if stops.contains(&candidate) {
            return candidate;
        }
    }
    stops[0]
}

/// Focus inside the local delete-confirmation card (only Cancel / Delete).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DeleteConfirmFocus {
    #[default]
    Cancel,
    Delete,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ConnectAllPending {
    before_sequence: i32,
    before_summary: String,
    before_status: String,
    sent_at: Instant,
}

/// Which in-flight session action the local pending guard is tracking.
/// Edit / Open SFTP close the manager immediately, so only the two actions
/// that keep the manager open need a pending marker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionActionKind {
    Duplicate,
    Delete,
    DeleteFolder,
    Rename,
}

/// The saved session awaiting the local destructive delete confirmation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmDeleteSession {
    pub session_id: String,
    pub label: String,
}

/// The saved folder awaiting the local destructive delete confirmation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfirmDeleteFolder {
    pub folder_id: String,
    pub label: String,
}

/// Which destructive confirmation card the manager currently shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeleteConfirmTarget {
    Session(ConfirmDeleteSession),
    Folder(ConfirmDeleteFolder),
}

/// Inline rename draft for one saved session / non-root folder row. Local
/// until the Host `rename_saved_session` call answers; the committed name is
/// never applied optimistically.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InlineRename {
    pub id: String,
    pub label: String,
    pub text: String,
    /// Caret + selection of the rename draft (char indices into `text`).
    pub caret: Caret,
}

/// Which row (or blank area) a Sessions Manager context menu targets. The
/// menu is view-local; it only remembers the row id so a fresh Host
/// projection can never make an action hit a different row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionsManagerRowMenuKind {
    Session { id: String, label: String },
    Folder { id: String, label: String },
    Blank,
}

/// Local right-click menu state: target + window-space anchor and the window
/// viewport (rounded pixels, captured when the menu opened so the card can be
/// clamped inside the window). The menu is a pure opacity fade (see
/// `motion::fade_popup_in` / `motion::fade_popup_out`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionsManagerRowMenu {
    pub kind: SessionsManagerRowMenuKind,
    pub anchor_x: i32,
    pub anchor_y: i32,
    pub viewport_width: i32,
    pub viewport_height: i32,
}

/// Width of the row-menu card in logical pixels.
const SESSIONS_MANAGER_ROW_MENU_WIDTH: f32 = 220.0;

/// Estimated height of the row-menu card for each target kind: 26 px items,
/// 1 px hairline separators (`my_1`), `gap_0p5` between children and `p_1`
/// padding. Used only to keep the card inside the viewport.
#[must_use]
fn sessions_manager_row_menu_height(kind: &SessionsManagerRowMenuKind) -> f32 {
    match kind {
        // Connect, Open in New Tab, ─, Edit Session, Rename, Duplicate,
        // Open SFTP, ─, Delete...
        SessionsManagerRowMenuKind::Session { .. } => 224.0,
        // New Session Here, New Folder..., ─, Rename..., Delete..., ─,
        // Edit Folder Defaults…
        SessionsManagerRowMenuKind::Folder { .. } => 168.0,
        // New Session, New Folder..., ─, Expand All, Collapse All, ─, Refresh
        SessionsManagerRowMenuKind::Blank => 168.0,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PendingSessionAction {
    kind: SessionActionKind,
    before_tree: String,
    before_status: String,
    sent_at: Instant,
}

/// Shell-local state of the Sessions Manager: visibility, search buffer with
/// echo guard, keyboard focus/cursor, Connect All / session-action pending
/// guards, the local delete confirmation and timeout notice. Rows / selection
/// / statuses / summary stay Host-projected.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionsManagerState {
    /// Dialog visibility (Host has no manager-visible flag; local like Find).
    pub open: bool,
    /// Local search buffer (plain text, never masked). Mirrors Host
    /// `session_search_text` once the echo settles.
    pub query: String,
    /// Caret + selection of the search buffer (char indices into `query`).
    pub query_caret: Caret,
    /// A query committed to the Host whose exact echo has not arrived yet.
    pending_query: Option<String>,
    /// Last Host-projected query observed, to detect Host-initiated changes.
    last_host_query: Option<String>,
    /// Keyboard focus zone (visual ring; typing always edits the search).
    pub focus: SessionsManagerFocus,
    /// Focus inside the local delete-confirmation card. Destructive Enter /
    /// Space only confirm after Tab has explicitly moved focus to Delete.
    pub delete_focus: DeleteConfirmFocus,
    /// Local row cursor over the visible `session_tree` rows.
    pub cursor: Option<usize>,
    /// In-flight Connect All request (double-dispatch guard + timeout anchor).
    connect_all_pending: Option<ConnectAllPending>,
    /// Local destructive confirmation for deleting the Host-selected saved
    /// session. `Some` while the confirmation card owns the manager.
    pub confirm_delete: Option<ConfirmDeleteSession>,
    /// Local destructive confirmation for deleting a non-root saved folder.
    pub confirm_delete_folder: Option<ConfirmDeleteFolder>,
    /// In-flight Duplicate / Delete Host call (double-dispatch guard + timeout).
    pending_action: Option<PendingSessionAction>,
    /// Inline rename draft (`Some` while a row name is being edited).
    pub rename: Option<InlineRename>,
    /// Local right-click context menu (session / folder / blank). Closed by
    /// Esc, an outside click or any action; never Host state.
    pub row_menu: Option<SessionsManagerRowMenu>,
    /// Snapshot of the row menu that just closed, kept only for the
    /// `CLOSE_MS` opacity fade-out. `row_menu` is already `None`; the ghost is
    /// non-interactive and never receives input.
    pub row_menu_closing: Option<SessionsManagerRowMenu>,
    /// Monotonic id for each row-menu fade-out (fresh animation key + stale
    /// timer guard).
    pub row_menu_close_serial: u64,
    /// Serial whose detached `CLOSE_MS` cleanup timer is already armed.
    pub row_menu_fade_armed: u64,
    /// Local transient notice (Connect All / session-action timeout, stale
    /// delete confirmation).
    pub notice: Option<String>,
    /// Row-list scroll handle + one-shot reveal of a Host-selected row. Kept
    /// beside the comparable fields because GPUI's `ScrollHandle` is shared
    /// with the rendered element tree.
    pub scroll: SessionsManagerScrollState,
}

/// Local scroll state for the Sessions Manager row list. `pending_reveal`
/// holds the row id that should be scrolled into view as soon as it is present
/// in the visible tree (a Host-selected row on open, including the folder just
/// created from the manager). The scroll is minimal: an already visible row
/// does not move the list.
#[derive(Clone, Debug, Default)]
pub struct SessionsManagerScrollState {
    handle: ScrollHandle,
    pending_reveal: Option<String>,
}

impl SessionsManagerScrollState {
    /// Handle passed to the row list's `.track_scroll(...)`.
    #[must_use]
    pub fn handle(&self) -> &ScrollHandle {
        &self.handle
    }

    /// Queue a one-shot reveal for `row_id` (clears any earlier reveal).
    pub fn queue_reveal(&mut self, row_id: Option<String>) {
        self.pending_reveal = row_id;
    }

    /// The row still waiting to be revealed, if any (tests / diagnostics).
    #[must_use]
    pub fn pending_reveal(&self) -> Option<&str> {
        self.pending_reveal.as_deref()
    }

    /// Drop the queued reveal (manager closed).
    pub fn clear_pending_reveal(&mut self) {
        self.pending_reveal = None;
    }

    /// Request the minimal scroll when the queued row is visible in `tree`.
    /// Returns `true` when a scroll was requested. A row not yet in the tree
    /// keeps waiting for a later projection; once scrolled the reveal is
    /// consumed so later tree updates never move the list again.
    pub fn reveal_pending(&mut self, tree: &[SessionTreeRow]) -> bool {
        let Some(row_id) = self.pending_reveal.clone() else {
            return false;
        };
        let Some(index) = row_index_of(tree, &row_id) else {
            return false;
        };
        self.handle.scroll_to_item(index);
        self.pending_reveal = None;
        true
    }
}

impl PartialEq for SessionsManagerScrollState {
    fn eq(&self, other: &Self) -> bool {
        self.pending_reveal == other.pending_reveal
    }
}

impl Eq for SessionsManagerScrollState {}

impl Default for SessionsManagerState {
    fn default() -> Self {
        Self {
            open: false,
            query: String::new(),
            query_caret: Caret::default(),
            pending_query: None,
            last_host_query: None,
            focus: SessionsManagerFocus::Search,
            delete_focus: DeleteConfirmFocus::Cancel,
            cursor: None,
            connect_all_pending: None,
            confirm_delete: None,
            confirm_delete_folder: None,
            pending_action: None,
            rename: None,
            row_menu: None,
            row_menu_closing: None,
            row_menu_close_serial: 0,
            row_menu_fade_armed: 0,
            notice: None,
            scroll: SessionsManagerScrollState::default(),
        }
    }
}

impl SessionsManagerState {
    /// Close the row menu logically while keeping its last geometry as the
    /// non-interactive fade-out ghost for `CLOSE_MS`. Closing an already closed
    /// menu does not restart the fade.
    pub fn close_row_menu(&mut self) {
        if let Some(menu) = self.row_menu.take() {
            self.row_menu_close_serial = self.row_menu_close_serial.wrapping_add(1);
            self.row_menu_closing = Some(menu);
        }
    }

    /// Open the row menu for one row / blank area, replacing (and snapshotting
    /// for its fade-out ghost) any menu that is already open.
    pub fn open_row_menu(&mut self, menu: SessionsManagerRowMenu) {
        self.close_row_menu();
        self.row_menu = Some(menu);
    }

    /// Serial of the fade-out ghost whose `CLOSE_MS` deadline should be
    /// armed, if any.
    #[must_use]
    pub fn row_menu_closing_serial(&self) -> Option<u64> {
        self.row_menu_closing
            .is_some()
            .then_some(self.row_menu_close_serial)
    }

    /// Drop the fade-out ghost (deadline reached, reduce_motion or fresh open).
    pub fn clear_row_menu_closing(&mut self) {
        self.row_menu_closing = None;
    }

    /// Open the manager seeded from the Host's current search query and tree.
    /// A fresh open clears stale pending markers and the timeout notice.
    pub fn open_seeded(&mut self, host_query: &str, tree: &[SessionTreeRow]) {
        self.open = true;
        self.query = host_query.to_owned();
        self.query_caret = Caret::end_of(&self.query);
        self.pending_query = None;
        self.last_host_query = Some(host_query.to_owned());
        self.focus = SessionsManagerFocus::Search;
        self.cursor = initial_cursor(tree);
        // Host-selected row (session, or the folder just created from the
        // manager and selected by the return flow) is the initial cursor:
        // reveal it once the list has laid out, without touching focus/search.
        self.scroll.queue_reveal(
            self.cursor
                .and_then(|index| tree.get(index))
                .filter(|row| row.selected)
                .map(|row| row.id.clone()),
        );
        self.connect_all_pending = None;
        self.confirm_delete = None;
        self.confirm_delete_folder = None;
        self.pending_action = None;
        self.rename = None;
        self.row_menu = None;
        self.row_menu_closing = None;
        self.notice = None;
    }

    /// Close the manager locally (no Host call; search state stays Host-side).
    pub fn close(&mut self) {
        self.open = false;
        self.pending_query = None;
        self.notice = None;
        self.connect_all_pending = None;
        self.confirm_delete = None;
        self.confirm_delete_folder = None;
        self.pending_action = None;
        self.rename = None;
        self.row_menu = None;
        self.row_menu_closing = None;
        self.scroll.clear_pending_reveal();
    }

    /// Record that `query` is being committed to the Host.
    pub fn begin_submit(&mut self, query: &str) {
        self.pending_query = Some(query.to_owned());
    }

    /// A query commit is awaiting its Host echo.
    #[allow(dead_code)]
    pub fn is_query_pending(&self) -> bool {
        self.pending_query.is_some()
    }

    /// The query awaiting its Host echo, if any.
    #[allow(dead_code)]
    pub fn pending_query(&self) -> Option<&str> {
        self.pending_query.as_deref()
    }

    /// Record a Connect All dispatch: the pending guard resolves when the
    /// Host's summary/status changes or after [`CONNECT_ALL_TIMEOUT`].
    pub fn begin_connect_all(
        &mut self,
        before_sequence: i32,
        before_summary: &str,
        before_status: &str,
        now: Instant,
    ) {
        self.connect_all_pending = Some(ConnectAllPending {
            before_sequence,
            before_summary: before_summary.to_owned(),
            before_status: before_status.to_owned(),
            sent_at: now,
        });
        self.notice = None;
    }

    /// A Connect All request is in flight.
    pub fn connect_all_pending(&self) -> bool {
        self.connect_all_pending.is_some()
    }

    /// A Duplicate / Delete Host call is in flight.
    pub fn action_pending(&self) -> bool {
        self.pending_action.is_some()
    }

    /// The in-flight action kind, if any (for tests / notices).
    #[allow(dead_code)]
    pub fn pending_action_kind(&self) -> Option<SessionActionKind> {
        self.pending_action.as_ref().map(|pending| pending.kind)
    }

    /// A destructive delete is currently in flight (the confirmation card
    /// stays up in its "Deleting…" state until the Host answers).
    pub fn delete_in_flight(&self) -> bool {
        self.confirm_delete.is_some()
            && self.pending_action.as_ref().map(|pending| pending.kind)
                == Some(SessionActionKind::Delete)
    }

    /// Open the local delete confirmation for one selected saved session. A
    /// session action already in flight ignores the request.
    pub fn request_delete(&mut self, session_id: &str, label: &str) {
        if self.pending_action.is_some() {
            return;
        }
        self.notice = None;
        self.focus = SessionsManagerFocus::List;
        self.close_row_menu();
        // Destructive Enter / Space never confirm until Tab explicitly moves
        // the ring from Cancel to Delete.
        self.delete_focus = DeleteConfirmFocus::Cancel;
        self.confirm_delete = Some(ConfirmDeleteSession {
            session_id: session_id.to_owned(),
            label: label.to_owned(),
        });
    }

    /// Cancel the delete confirmation (Esc / Cancel / backdrop). No Host call.
    /// An in-flight delete cannot be recalled; only the confirmation card's
    /// own pending state remains visible until the Host answers.
    pub fn cancel_delete(&mut self) {
        if !self.delete_in_flight() {
            self.confirm_delete = None;
        }
    }

    /// A folder delete is currently in flight (the confirmation card stays up
    /// in its "Deleting…" state until the Host answers).
    pub fn folder_delete_in_flight(&self) -> bool {
        self.confirm_delete_folder.is_some()
            && self.pending_action.as_ref().map(|pending| pending.kind)
                == Some(SessionActionKind::DeleteFolder)
    }

    /// Open the local destructive confirmation for one non-root saved folder.
    /// A Host call already in flight ignores the request.
    pub fn request_delete_folder(&mut self, folder_id: &str, label: &str) {
        if self.pending_action.is_some() {
            return;
        }
        self.notice = None;
        self.focus = SessionsManagerFocus::List;
        self.close_row_menu();
        self.delete_focus = DeleteConfirmFocus::Cancel;
        self.confirm_delete_folder = Some(ConfirmDeleteFolder {
            folder_id: folder_id.to_owned(),
            label: label.to_owned(),
        });
    }

    /// Cancel the folder delete confirmation. No Host call; an in-flight delete
    /// cannot be recalled.
    pub fn cancel_delete_folder(&mut self) {
        if !self.folder_delete_in_flight() {
            self.confirm_delete_folder = None;
        }
    }

    /// Record a Duplicate / Delete dispatch: the pending guard resolves when
    /// the Host projection answers (tree signature / status changed) or after
    /// [`SESSION_ACTION_TIMEOUT`]. For Delete the confirmation card stays up
    /// so the user sees the in-flight state.
    pub fn begin_action(
        &mut self,
        kind: SessionActionKind,
        tree: &[SessionTreeRow],
        before_status: &str,
        now: Instant,
    ) {
        self.pending_action = Some(PendingSessionAction {
            kind,
            before_tree: session_tree_signature(tree),
            before_status: before_status.to_owned(),
            sent_at: now,
        });
        self.close_row_menu();
        self.notice = None;
    }

    /// Reconcile local state with a freshly projected Host view / tree.
    ///
    /// * Closed: only remember the Host query (next open re-seeds).
    /// * Open with a pending commit: an exact Host echo settles the commit; a
    ///   different value is a stale echo and never rolls back typed text.
    /// * Open without a pending commit: a changed Host query (e.g. cleared by
    ///   another Sessions surface) is adopted into the buffer.
    /// * The row cursor is clamped whenever the visible tree shrinks, and
    ///   reset to the initial cursor when the Host query actually changed.
    /// * Connect All pending resolves on a changed summary/status or timeout
    ///   (the timeout leaves an honest localized notice).
    pub fn sync(
        &mut self,
        view: &SessionsManagerView,
        host_query: &str,
        status_text: &str,
        tree: &[SessionTreeRow],
        now: Instant,
    ) {
        if let Some(pending) = self.pending_action.clone() {
            let elapsed = now.saturating_duration_since(pending.sent_at);
            let answered = session_tree_signature(tree) != pending.before_tree
                || status_text != pending.before_status;
            if answered {
                self.pending_action = None;
                self.confirm_delete = None;
                self.confirm_delete_folder = None;
                self.rename = None;
            } else if elapsed >= SESSION_ACTION_TIMEOUT {
                self.pending_action = None;
                self.confirm_delete = None;
                self.confirm_delete_folder = None;
                self.rename = None;
                self.notice = Some(manager_tr(SESSION_ACTION_TIMEOUT_MESSAGE).to_owned());
            }
        }
        if let Some(pending) = self.connect_all_pending.clone() {
            let elapsed = now.saturating_duration_since(pending.sent_at);
            if view.connect_all_sequence != pending.before_sequence
                || view.connect_all_summary_text != pending.before_summary
                || status_text != pending.before_status
            {
                self.connect_all_pending = None;
            } else if elapsed >= CONNECT_ALL_TIMEOUT {
                self.connect_all_pending = None;
                self.notice = Some(manager_tr(CONNECT_ALL_TIMEOUT_MESSAGE).to_owned());
            }
        }
        // A context menu only survives while its target row still exists and
        // no Host dialog took over the manager.
        let menu_stale = match self.row_menu.as_ref().map(|menu| &menu.kind) {
            Some(SessionsManagerRowMenuKind::Session { id, .. })
            | Some(SessionsManagerRowMenuKind::Folder { id, .. }) => {
                !tree.iter().any(|row| &row.id == id)
            }
            Some(SessionsManagerRowMenuKind::Blank) | None => false,
        };
        if menu_stale
            || self.confirm_delete.is_some()
            || self.confirm_delete_folder.is_some()
            || self.rename.is_some()
        {
            self.close_row_menu();
        }
        if !self.open {
            self.pending_query = None;
            self.last_host_query = Some(host_query.to_owned());
            return;
        }
        let query_changed = self.last_host_query.as_deref() != Some(host_query);
        if let Some(pending) = self.pending_query.as_ref() {
            if host_query == pending {
                self.pending_query = None;
                self.last_host_query = Some(host_query.to_owned());
                self.cursor = initial_cursor(tree);
            } else {
                // Older echo for an earlier prefix: never roll back typing.
                self.clamp_cursor(tree.len());
                return;
            }
        } else if query_changed {
            self.query = host_query.to_owned();
            self.query_caret = Caret::end_of(&self.query);
            self.last_host_query = Some(host_query.to_owned());
            self.cursor = initial_cursor(tree);
        } else {
            self.last_host_query = Some(host_query.to_owned());
        }
        self.clamp_cursor(tree.len());
        // The queued reveal may have been waiting for this projection (the
        // created folder was not in the first seeded tree). Once the row is
        // visible, ask for the minimal scroll and drop the one-shot request.
        self.scroll.reveal_pending(tree);
    }

    fn clamp_cursor(&mut self, len: usize) {
        match self.cursor {
            Some(index) if index < len => {}
            Some(_) => {
                self.cursor = if len == 0 { None } else { Some(len - 1) };
            }
            None => {}
        }
    }
}

impl SessionsManagerState {
    /// Right-click context-menu capability snapshot for the search field.
    #[must_use]
    pub(crate) fn text_menu_caps_search(&self) -> crate::view::text_context_menu::TextMenuCaps {
        let focused =
            self.open && self.rename.is_none() && self.focus == SessionsManagerFocus::Search;
        crate::view::text_context_menu::TextMenuCaps {
            has_selection: focused && self.query_caret.has_selection(),
            has_text: !self.query.is_empty(),
            editable: focused,
            masked: false,
            paste_available: false,
        }
    }

    /// Right-click context-menu capability snapshot for the inline rename
    /// draft (only while a row name is being edited).
    #[must_use]
    pub(crate) fn text_menu_caps_rename(&self) -> crate::view::text_context_menu::TextMenuCaps {
        let Some(rename) = self.rename.as_ref() else {
            return crate::view::text_context_menu::TextMenuCaps::default();
        };
        crate::view::text_context_menu::TextMenuCaps {
            has_selection: rename.caret.has_selection(),
            has_text: !rename.text.is_empty(),
            editable: !self.action_pending() && self.confirm_delete.is_none(),
            masked: false,
            paste_available: false,
        }
    }
}

// ---------------------------------------------------------------------------
// ShellView integration
// ---------------------------------------------------------------------------

impl ShellView {
    /// Whether the local Sessions Manager is open (render / key / gate).
    pub(crate) fn sessions_manager_visible(&self) -> bool {
        self.sessions_manager.open
    }

    /// Open the Sessions Manager modal seeded from the Host-projected search
    /// query and tree. Local only: no Host call.
    pub(crate) fn open_sessions_manager(&mut self, cx: &mut Context<Self>) {
        let host_query = self.state.flags.session_search_text.clone();
        self.sessions_manager
            .open_seeded(&host_query, &self.state.session_tree);
        self.ime.set_accepts_text(false);
        cx.notify();
    }

    /// Put the local row cursor on the Host-selected row and queue its
    /// one-shot reveal. Used when the Sessions Manager window is already open
    /// while the created-folder return completes; the normal reopen path seeds
    /// cursor and reveal through `open_seeded`.
    pub(crate) fn sessions_manager_focus_selected_row(&mut self, cx: &mut Context<Self>) {
        if !self.sessions_manager.open {
            return;
        }
        let Some(index) = self.state.session_tree.iter().position(|row| row.selected) else {
            return;
        };
        let row_id = self.state.session_tree[index].id.clone();
        self.sessions_manager.cursor = Some(index);
        self.sessions_manager.scroll.queue_reveal(Some(row_id));
        cx.notify();
    }

    /// Close the manager locally and re-render (no Host call).
    fn close_sessions_manager(&mut self, cx: &mut Context<Self>) {
        self.sessions_manager.close();
        cx.notify();
    }

    /// Commit the local search buffer to the Host: `update_session_search`.
    fn sessions_manager_submit_query(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = self.sessions_manager.query.clone();
        self.sessions_manager.begin_submit(&query);
        self.sessions_manager.notice = None;
        self.dispatch(sessions_manager_search_action(&query), window, cx);
        cx.notify();
    }

    /// Insert text at the search caret (typing / Ctrl+V / IME commit), replacing
    /// any selection, and commit the new query.
    fn sessions_manager_append_query(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if sessions_manager_insert_text(
            &mut self.sessions_manager.query,
            &mut self.sessions_manager.query_caret,
            text,
        ) {
            self.sessions_manager.focus = SessionsManagerFocus::Search;
            self.sessions_manager_submit_query(window, cx);
        }
    }

    /// Backspace at the search caret (selection first), then commit the query.
    fn sessions_manager_backspace_query(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if sessions_manager_backspace_at(
            &mut self.sessions_manager.query,
            &mut self.sessions_manager.query_caret,
        ) {
            self.sessions_manager.focus = SessionsManagerFocus::Search;
            self.sessions_manager_submit_query(window, cx);
        }
    }

    /// Delete forward at the search caret, then commit the shortened query.
    fn sessions_manager_delete_query(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if text_edit::delete(
            &mut self.sessions_manager.query,
            &mut self.sessions_manager.query_caret,
        ) {
            self.sessions_manager.focus = SessionsManagerFocus::Search;
            self.sessions_manager_submit_query(window, cx);
        }
    }

    /// Cut the selected search text to the clipboard and commit the new query.
    fn sessions_manager_cut_query(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let cut = text_edit::cut(
            &mut self.sessions_manager.query,
            &mut self.sessions_manager.query_caret,
        )?;
        self.sessions_manager.focus = SessionsManagerFocus::Search;
        self.sessions_manager_submit_query(window, cx);
        Some(cut)
    }

    /// Local caret movement / selection in the search buffer (no Host call —
    /// the search text does not change).
    fn sessions_manager_move_query_caret(
        &mut self,
        motion: Motion,
        extend: bool,
        cx: &mut Context<Self>,
    ) {
        if text_edit::move_caret(
            &self.sessions_manager.query,
            &mut self.sessions_manager.query_caret,
            motion,
            extend,
        ) {
            cx.notify();
        }
    }

    /// Clear the search buffer and commit the empty query.
    fn sessions_manager_clear_query(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.sessions_manager.query.is_empty() {
            self.sessions_manager.query.clear();
            self.sessions_manager.query_caret = Caret::default();
            self.sessions_manager.focus = SessionsManagerFocus::Search;
            self.sessions_manager_submit_query(window, cx);
        }
    }

    /// Select one visible row: move the local cursor and tell the Host
    /// (`select_saved_session_by_id`; folders set the folder selection).
    fn sessions_manager_select_row(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.state.session_tree.get(index).cloned() else {
            return;
        };
        self.sessions_manager.cursor = Some(index);
        self.sessions_manager.focus = SessionsManagerFocus::List;
        self.dispatch(sessions_manager_select_action(&row.id), window, cx);
        cx.notify();
    }

    /// Open the local right-click menu for a row (selecting that row first via
    /// the existing Host select flow) or for the blank area (`row_index: None`).
    fn sessions_manager_open_row_menu(
        &mut self,
        kind: SessionsManagerRowMenuKind,
        row_index: Option<usize>,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sessions_manager.confirm_delete.is_some() || self.sessions_manager.rename.is_some()
        {
            return;
        }
        if let Some(index) = row_index {
            self.sessions_manager_select_row(index, window, cx);
        }
        let viewport = window.viewport_size();
        self.sessions_manager.open_row_menu(SessionsManagerRowMenu {
            kind,
            anchor_x: ev.position.x.as_f32().round() as i32,
            anchor_y: ev.position.y.as_f32().round() as i32,
            viewport_width: viewport.width.as_f32().round() as i32,
            viewport_height: viewport.height.as_f32().round() as i32,
        });
        cx.notify();
    }

    /// Mouse click on a row: folder = toggle (or activate on double click);
    /// session = select, or activate (connect) on double click.
    fn sessions_manager_click_row(
        &mut self,
        index: usize,
        double_click: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.state.session_tree.get(index).cloned() else {
            return;
        };
        if row.is_folder() {
            self.sessions_manager.cursor = Some(index);
            self.sessions_manager.focus = SessionsManagerFocus::List;
            let action = if double_click {
                sessions_manager_activate_action(&row.id)
            } else {
                sessions_manager_toggle_action(&row.id)
            };
            self.dispatch(action, window, cx);
            cx.notify();
            return;
        }
        if double_click {
            self.sessions_manager_activate_row(index, window, cx);
        } else {
            self.sessions_manager_select_row(index, window, cx);
        }
    }

    /// Activate one visible row: folders toggle and the manager stays open;
    /// sessions connect (Host selects + opens them in a tab) and the manager
    /// closes so the new tab is visible.
    fn sessions_manager_activate_row(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.state.session_tree.get(index).cloned() else {
            return;
        };
        if row.is_folder() {
            self.sessions_manager.cursor = Some(index);
            self.sessions_manager.focus = SessionsManagerFocus::List;
            self.dispatch(sessions_manager_activate_action(&row.id), window, cx);
            cx.notify();
            return;
        }
        if row.is_session() {
            self.dispatch(sessions_manager_activate_action(&row.id), window, cx);
            self.close_sessions_manager(cx);
        }
    }

    /// Up/Down: move the row cursor and sync Host selection.
    fn sessions_manager_move_cursor(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let len = self.state.session_tree.len();
        let next = move_row_cursor(self.sessions_manager.cursor, len, delta);
        let Some(index) = next else {
            return;
        };
        self.sessions_manager.cursor = Some(index);
        self.sessions_manager.focus = SessionsManagerFocus::List;
        if let Some(row) = self.state.session_tree.get(index).cloned() {
            self.dispatch(sessions_manager_select_action(&row.id), window, cx);
        }
        cx.notify();
    }

    /// Enter / Connect: activate the row under the cursor (or the Host
    /// selection when no cursor is valid).
    /// Activate the focused toolbar / action-row / footer stop. Search and the
    /// row list keep their existing Enter-to-activate-cursor behaviour.
    fn sessions_manager_activate_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.sessions_manager.focus {
            SessionsManagerFocus::Search | SessionsManagerFocus::List => {
                self.sessions_manager_activate_cursor(window, cx);
            }
            SessionsManagerFocus::ClearSearch => self.sessions_manager_clear_query(window, cx),
            SessionsManagerFocus::NewSession => self.sessions_manager_new_session(window, cx),
            SessionsManagerFocus::NewFolder => self.sessions_manager_new_folder(window, cx),
            SessionsManagerFocus::Connect => self.sessions_manager_connect_target(window, cx),
            SessionsManagerFocus::ConnectAll => self.sessions_manager_connect_all(window, cx),
            SessionsManagerFocus::Close => self.close_sessions_manager(cx),
        }
    }

    fn sessions_manager_activate_cursor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tree = &self.state.session_tree;
        let index = self
            .sessions_manager
            .cursor
            .filter(|index| *index < tree.len())
            .or_else(|| tree.iter().position(|row| row.selected));
        if let Some(index) = index {
            self.sessions_manager_activate_row(index, window, cx);
        }
    }

    /// Connect the currently targeted session (Connect button / explicit id).
    fn sessions_manager_connect_target(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = target_session_id(&self.state.session_tree, self.sessions_manager.cursor)
        else {
            return;
        };
        self.dispatch(sessions_manager_activate_action(&id), window, cx);
        self.close_sessions_manager(cx);
    }

    /// Connect All: dispatch the Host-authoritative batch. The pending guard
    /// lives in `ShellView::dispatch` so menu and modal share the same gate.
    fn sessions_manager_connect_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !can_connect_all(
            &self.state.session_tree,
            self.sessions_manager.connect_all_pending(),
        ) {
            return;
        }
        self.dispatch(sessions_manager_connect_all_action(), window, cx);
        cx.notify();
    }

    /// Close the manager and ask the Host for the New Folder editor
    /// (`open_new_folder_editor`, Folder Editor in new-folder mode).
    fn sessions_manager_new_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sessions_manager.close();
        self.dispatch(ShellAction::NewFolder, window, cx);
    }

    /// Close the manager and ask the Host for the New Session editor.
    fn sessions_manager_new_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sessions_manager.close();
        self.dispatch(ShellAction::NewSession, window, cx);
    }

    /// Close the local row context menu (Esc / outside click / action).
    fn sessions_manager_close_row_menu(&mut self, cx: &mut Context<Self>) {
        self.sessions_manager.close_row_menu();
        cx.notify();
    }

    /// Arm the `CLOSE_MS` deadline for the row-menu fade-out ghost. The menu is
    /// already logically closed (`row_menu` is `None`); this only drops the
    /// non-interactive snapshot at the deadline. A new close gets a fresh
    /// serial; `reduce_motion` drops the snapshot immediately.
    fn sync_sessions_manager_menu_fade(&mut self, cx: &mut Context<Self>) {
        let reduce_motion = self.state().settings.reduce_motion;
        if reduce_motion {
            self.sessions_manager.clear_row_menu_closing();
            self.sessions_manager.row_menu_fade_armed = 0;
            return;
        }
        let Some(serial) = self.sessions_manager.row_menu_closing_serial() else {
            return;
        };
        if self.sessions_manager.row_menu_fade_armed == serial {
            return;
        }
        self.sessions_manager.row_menu_fade_armed = serial;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(crate::view::motion::close_duration())
                .await;
            this.update(cx, |this, cx| {
                if this.sessions_manager.row_menu_closing_serial() == Some(serial) {
                    this.sessions_manager.clear_row_menu_closing();
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Close the local row menu and dispatch one of its non-row actions
    /// (Refresh / Expand All / Collapse All / Edit Folder Defaults).
    fn sessions_manager_menu_dispatch(
        &mut self,
        action: ShellAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sessions_manager.close_row_menu();
        self.dispatch(action, window, cx);
        cx.notify();
    }

    /// Whether a session row is still the one a context menu targets.
    fn sessions_manager_menu_targets_session(&self, id: &str) -> bool {
        self.state
            .session_tree
            .iter()
            .any(|row| row.id == id && row.is_session())
    }

    /// Row-menu Connect: activate the right-clicked row and close the manager.
    fn sessions_manager_menu_connect(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sessions_manager.connect_all_pending()
            || self.sessions_manager.action_pending()
            || !self.sessions_manager_menu_targets_session(id)
        {
            return;
        }
        self.sessions_manager.close_row_menu();
        self.dispatch(sessions_manager_activate_action(id), window, cx);
        self.close_sessions_manager(cx);
    }

    /// Row-menu Open in New Tab: select the right-clicked row, then use the
    /// existing Host `open_selected_saved_session_in_new_tab` action.
    fn sessions_manager_menu_open_in_new_tab(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sessions_manager.connect_all_pending()
            || self.sessions_manager.action_pending()
            || !self.sessions_manager_menu_targets_session(id)
        {
            return;
        }
        self.sessions_manager.close_row_menu();
        self.dispatch(
            ShellAction::OpenSavedInNewTab { id: id.to_owned() },
            window,
            cx,
        );
        self.close_sessions_manager(cx);
    }

    /// Row-menu Edit: select the right-clicked row and load it into the Host
    /// Session Editor (the manager closes so the editor is visible).
    fn sessions_manager_menu_edit(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sessions_manager.connect_all_pending()
            || self.sessions_manager.action_pending()
            || !self.sessions_manager_menu_targets_session(id)
        {
            return;
        }
        self.sessions_manager.close_row_menu();
        self.dispatch(
            ShellAction::EditSavedSession { id: id.to_owned() },
            window,
            cx,
        );
        self.close_sessions_manager(cx);
    }

    /// Row-menu Rename: target the right-clicked row and start the existing
    /// local inline-rename draft (committed only by Enter, never optimistically).
    fn sessions_manager_menu_rename(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.sessions_manager.action_pending() || self.sessions_manager.connect_all_pending() {
            return;
        }
        self.sessions_manager.close_row_menu();
        if let Some(index) = self.state.session_tree.iter().position(|row| row.id == id) {
            self.sessions_manager.cursor = Some(index);
            self.sessions_manager_start_rename(cx);
        }
    }

    /// Row-menu Duplicate: select the right-clicked row, keep the existing
    /// local pending guard, then send `duplicate_selected_saved_session`.
    fn sessions_manager_menu_duplicate(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sessions_manager.connect_all_pending()
            || self.sessions_manager.action_pending()
            || !self.sessions_manager_menu_targets_session(id)
        {
            return;
        }
        self.sessions_manager.close_row_menu();
        self.dispatch(
            ShellAction::SelectSavedSession { id: id.to_owned() },
            window,
            cx,
        );
        self.sessions_manager.begin_action(
            SessionActionKind::Duplicate,
            &self.state.session_tree,
            &self.state.status.status_text,
            Instant::now(),
        );
        self.dispatch(sessions_manager_duplicate_action(), window, cx);
        cx.notify();
    }

    /// Row-menu Delete: select the right-clicked row, then open the existing
    /// local destructive confirmation for that row. No Host delete is sent
    /// until the explicit red Delete button is clicked.
    fn sessions_manager_menu_delete(
        &mut self,
        id: &str,
        label: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sessions_manager.connect_all_pending()
            || self.sessions_manager.action_pending()
            || !self.sessions_manager_menu_targets_session(id)
        {
            return;
        }
        self.sessions_manager.close_row_menu();
        self.dispatch(
            ShellAction::SelectSavedSession { id: id.to_owned() },
            window,
            cx,
        );
        self.sessions_manager.request_delete(id, label);
        cx.notify();
    }

    /// Row-menu Open SFTP: select the right-clicked row, then send the existing
    /// `open_selected_saved_session_sftp` call and close the manager.
    fn sessions_manager_menu_open_sftp(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sessions_manager.connect_all_pending()
            || self.sessions_manager.action_pending()
            || !self.sessions_manager_menu_targets_session(id)
        {
            return;
        }
        self.sessions_manager.close_row_menu();
        self.dispatch(
            ShellAction::SelectSavedSession { id: id.to_owned() },
            window,
            cx,
        );
        self.dispatch(sessions_manager_open_sftp_action(), window, cx);
        self.close_sessions_manager(cx);
    }

    /// Folder-menu New Session Here: close the manager and ask the Host for the
    /// Session Editor seeded with this folder.
    fn sessions_manager_menu_new_session_here(
        &mut self,
        folder_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sessions_manager.close();
        self.dispatch(
            ShellAction::NewSessionHere {
                folder_id: folder_id.to_owned(),
            },
            window,
            cx,
        );
    }

    /// Folder-menu New Folder…: close the manager and ask the Host for the New
    /// Folder editor under this folder (`open_new_folder_editor([folder_id])`).
    fn sessions_manager_menu_new_folder_here(
        &mut self,
        folder_id: &str,
        folder_name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sessions_manager.close();
        self.dispatch(
            ShellAction::NewFolderIn {
                parent_id: folder_id.to_owned(),
                parent_name: folder_name.to_owned(),
            },
            window,
            cx,
        );
    }

    /// Folder-menu Edit Folder Defaults…: Host `open_folder_editor([id])`. The
    /// manager stays open; the Host projects the Folder Editor.
    fn sessions_manager_menu_edit_folder_defaults(
        &mut self,
        folder_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sessions_manager.close_row_menu();
        self.dispatch(
            ShellAction::EditFolderDefaults {
                folder_id: folder_id.to_owned(),
            },
            window,
            cx,
        );
        cx.notify();
    }

    /// Folder-menu Delete…: open the manager's local destructive confirmation
    /// for this folder. Only its explicit red Delete button sends
    /// `delete_saved_folder([id])`; the manager stays open in both in-shell and
    /// native-window modes.
    fn sessions_manager_menu_delete_folder(
        &mut self,
        folder_id: &str,
        folder_name: &str,
        cx: &mut Context<Self>,
    ) {
        if self.sessions_manager.connect_all_pending() || self.sessions_manager.action_pending() {
            return;
        }
        if folder_id == "saved-sessions" {
            return;
        }
        self.sessions_manager.close_row_menu();
        self.sessions_manager
            .request_delete_folder(folder_id, folder_name);
        cx.notify();
    }

    /// Esc / Cancel on the folder delete confirmation: keep the folder and
    /// return to the manager.
    fn sessions_manager_cancel_delete_folder(&mut self, cx: &mut Context<Self>) {
        self.sessions_manager.cancel_delete_folder();
        cx.notify();
    }

    /// Explicit red Delete button on the folder confirmation: dispatch the
    /// existing Host `delete_saved_folder([id])` call under the local pending
    /// guard. The folder is only removed by the next Host projection.
    fn sessions_manager_confirm_delete_folder(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pending) = self.sessions_manager.confirm_delete_folder.clone() else {
            return;
        };
        if self.sessions_manager.folder_delete_in_flight() {
            return;
        }
        let still_present = self
            .state
            .session_tree
            .iter()
            .any(|row| row.id == pending.folder_id && row.is_folder());
        if !still_present {
            self.sessions_manager.cancel_delete_folder();
            self.sessions_manager.notice =
                Some(manager_tr("The folder no longer exists.").to_owned());
            cx.notify();
            return;
        }
        self.sessions_manager.begin_action(
            SessionActionKind::DeleteFolder,
            &self.state.session_tree,
            &self.state.status.status_text,
            Instant::now(),
        );
        self.dispatch(
            sessions_manager_delete_folder_action(&pending.folder_id),
            window,
            cx,
        );
        cx.notify();
    }

    /// Esc / Cancel / backdrop on the delete confirmation: keep the session
    /// and return to the manager.
    fn sessions_manager_cancel_delete(&mut self, cx: &mut Context<Self>) {
        self.sessions_manager.cancel_delete();
        cx.notify();
    }

    /// Explicit red Delete button: dispatch `delete_selected_saved_session`
    /// for the confirmed session only while it is still the Host-selected
    /// row. A selection change cancels honestly with a notice instead of
    /// deleting a different session.
    fn sessions_manager_confirm_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pending) = self.sessions_manager.confirm_delete.clone() else {
            return;
        };
        if self.sessions_manager.delete_in_flight() {
            return;
        }
        let still_selected = selected_session_row(&self.state.session_tree)
            .is_some_and(|(_, id, _)| id == pending.session_id);
        if !still_selected {
            self.sessions_manager.cancel_delete();
            self.sessions_manager.notice =
                Some(manager_tr("The selected session changed. Delete cancelled.").to_owned());
            cx.notify();
            return;
        }
        self.sessions_manager.begin_action(
            SessionActionKind::Delete,
            &self.state.session_tree,
            &self.state.status.status_text,
            Instant::now(),
        );
        self.dispatch(sessions_manager_delete_action(), window, cx);
        cx.notify();
    }

    /// Start inline rename for the cursor / selected saved session or non-root
    /// folder (footer `Rename` or F2). Local only: the draft is seeded from the
    /// Host-projected label and nothing is changed until Enter commits.
    fn sessions_manager_start_rename(&mut self, cx: &mut Context<Self>) {
        if self.sessions_manager.action_pending() || self.sessions_manager.connect_all_pending() {
            return;
        }
        match renameable_row(&self.state.session_tree, self.sessions_manager.cursor) {
            Some((id, label)) => {
                self.sessions_manager.notice = None;
                self.sessions_manager.focus = SessionsManagerFocus::List;
                let caret = Caret::end_of(&label);
                self.sessions_manager.rename = Some(InlineRename {
                    id,
                    label: label.clone(),
                    text: label,
                    caret,
                });
            }
            None => {
                self.sessions_manager.notice =
                    Some(manager_tr("Select a saved session or folder to rename.").to_owned());
            }
        }
        cx.notify();
    }

    /// Append single-line text to the inline rename draft (control characters
    /// and line breaks are dropped; the Host trims on commit).
    fn sessions_manager_rename_append(&mut self, text: &str, cx: &mut Context<Self>) {
        if let Some(rename) = self.sessions_manager.rename.as_mut() {
            let cleaned: String = text.chars().filter(|ch| !ch.is_control()).collect();
            if cleaned.is_empty() {
                return;
            }
            if text_edit::insert(&mut rename.text, &mut rename.caret, &cleaned) {
                cx.notify();
            }
        }
    }

    fn sessions_manager_rename_backspace(&mut self, cx: &mut Context<Self>) {
        if let Some(rename) = self.sessions_manager.rename.as_mut() {
            if text_edit::backspace(&mut rename.text, &mut rename.caret) {
                cx.notify();
            }
        }
    }

    fn sessions_manager_rename_delete(&mut self, cx: &mut Context<Self>) {
        if let Some(rename) = self.sessions_manager.rename.as_mut() {
            if text_edit::delete(&mut rename.text, &mut rename.caret) {
                cx.notify();
            }
        }
    }

    fn sessions_manager_rename_move(
        &mut self,
        motion: Motion,
        extend: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(rename) = self.sessions_manager.rename.as_mut() {
            if text_edit::move_caret(&rename.text, &mut rename.caret, motion, extend) {
                cx.notify();
            }
        }
    }

    fn sessions_manager_rename_select_all(&mut self, cx: &mut Context<Self>) {
        if let Some(rename) = self.sessions_manager.rename.as_mut() {
            if text_edit::select_all(&rename.text, &mut rename.caret) {
                cx.notify();
            }
        }
    }

    fn sessions_manager_rename_cut(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let rename = self.sessions_manager.rename.as_mut()?;
        let cut = text_edit::cut(&mut rename.text, &mut rename.caret)?;
        cx.notify();
        Some(cut)
    }

    fn sessions_manager_cancel_rename(&mut self, cx: &mut Context<Self>) {
        self.sessions_manager.rename = None;
        cx.notify();
    }

    /// Commit the inline rename on Enter: `rename_saved_session([id, name])`.
    /// An empty name keeps the editor open with a local notice (no Host call);
    /// an unchanged name just closes the editor. Otherwise the Host call runs
    /// under the existing pending-action guard (answer = tree/status change or
    /// [`SESSION_ACTION_TIMEOUT`] with an honest notice); the new name is never
    /// applied locally and only appears through the next Host projection.
    fn sessions_manager_commit_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rename) = self.sessions_manager.rename.clone() else {
            return;
        };
        let trimmed = rename.text.trim().to_owned();
        if trimmed.is_empty() {
            self.sessions_manager.notice = Some(manager_tr("A name is required.").to_owned());
            cx.notify();
            return;
        }
        if trimmed == rename.label.trim() {
            self.sessions_manager.rename = None;
            cx.notify();
            return;
        }
        self.sessions_manager.begin_action(
            SessionActionKind::Rename,
            &self.state.session_tree,
            &self.state.status.status_text,
            Instant::now(),
        );
        self.dispatch(
            sessions_manager_rename_action(&rename.id, &trimmed),
            window,
            cx,
        );
        cx.notify();
    }

    /// Modal keyboard contract while the Sessions Manager is open: **every**
    /// keydown is consumed (returns `true`) so nothing leaks to the terminal,
    /// Quick Connect, menus or docks behind the modal. Returns `false` only
    /// when the manager is closed.
    pub(crate) fn handle_sessions_manager_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.sessions_manager.open {
            return false;
        }
        let keystroke = &ev.keystroke;
        let modifiers = keystroke.modifiers;

        // Local row context menu owns the keyboard while open: Esc closes only
        // the menu (the manager and the Host selection stay), every other key
        // is swallowed so it never reaches search, a row or the terminal.
        if self.sessions_manager.row_menu.is_some() {
            let plain_escape = !modifiers.control
                && !modifiers.alt
                && !modifiers.platform
                && matches!(keystroke.key.as_str(), "escape" | "esc");
            if plain_escape {
                self.sessions_manager_close_row_menu(cx);
            }
            return true;
        }

        // Destructive delete confirmation: Tab explicitly moves Cancel ↔
        // Delete; Enter / Space activate the focused button, so the default
        // Cancel never deletes and Delete only confirms after Tab moved the
        // ring onto it. Esc cancels back to the manager. While the Delete Host
        // call is in flight every key is swallowed; a pending Duplicate /
        // Rename keeps owning the keyboard too.
        let session_confirm = self.sessions_manager.confirm_delete.is_some();
        let folder_confirm = self.sessions_manager.confirm_delete_folder.is_some();
        if session_confirm || folder_confirm || self.sessions_manager.action_pending() {
            // Delete-confirmation card (session or folder): Tab cycles Cancel
            // ↔ Delete. Enter / Space on the default Cancel keeps the item; the
            // destructive action only runs after Tab explicitly moved the ring
            // to Delete. In-flight deletes cannot be cancelled.
            let confirm_editable = if session_confirm {
                !self.sessions_manager.delete_in_flight()
            } else if folder_confirm {
                !self.sessions_manager.folder_delete_in_flight()
            } else {
                false
            };
            if confirm_editable {
                let plain = !modifiers.control && !modifiers.alt && !modifiers.platform;
                if plain {
                    match keystroke.key.as_str() {
                        "escape" | "esc" => {
                            if session_confirm {
                                self.sessions_manager_cancel_delete(cx);
                            } else {
                                self.sessions_manager_cancel_delete_folder(cx);
                            }
                        }
                        "tab" => {
                            self.sessions_manager.delete_focus =
                                match self.sessions_manager.delete_focus {
                                    DeleteConfirmFocus::Cancel => DeleteConfirmFocus::Delete,
                                    DeleteConfirmFocus::Delete => DeleteConfirmFocus::Cancel,
                                };
                            cx.notify();
                        }
                        "enter" | "return" | "space" => match self.sessions_manager.delete_focus {
                            DeleteConfirmFocus::Cancel => {
                                if session_confirm {
                                    self.sessions_manager_cancel_delete(cx);
                                } else {
                                    self.sessions_manager_cancel_delete_folder(cx);
                                }
                            }
                            DeleteConfirmFocus::Delete => {
                                if session_confirm {
                                    self.sessions_manager_confirm_delete(window, cx);
                                } else {
                                    self.sessions_manager_confirm_delete_folder(window, cx);
                                }
                            }
                        },
                        _ => {}
                    }
                }
                return true;
            }
            let is_escape = !modifiers.control
                && !modifiers.alt
                && !modifiers.platform
                && matches!(keystroke.key.as_str(), "escape" | "esc");
            if is_escape {
                if session_confirm {
                    // No-op while the delete is in flight; cancels otherwise.
                    self.sessions_manager_cancel_delete(cx);
                } else if folder_confirm {
                    self.sessions_manager_cancel_delete_folder(cx);
                } else {
                    self.close_sessions_manager(cx);
                }
            }
            return true;
        }

        // Inline rename owns the keyboard while active: typing edits the local
        // name draft, Enter commits to the Host (`rename_saved_session`), Esc
        // cancels, Ctrl+V pastes single-line text; every other chord/key is
        // swallowed so search/terminal shortcuts never fire behind the editor.
        if self.sessions_manager.rename.is_some() {
            if let Some(text) = quick_connect_prefer_text(
                ev.prefer_character_input,
                modifiers.control,
                modifiers.alt,
                keystroke.key_char.as_deref(),
            ) {
                if let Some(text) = text {
                    self.sessions_manager_rename_append(text, cx);
                }
                return true;
            }
            if modifiers.control || modifiers.alt || modifiers.platform {
                if modifiers.control && !modifiers.alt && !modifiers.platform {
                    let letter = |target: char| {
                        let target = target.to_string();
                        keystroke.key.eq_ignore_ascii_case(&target)
                            || keystroke
                                .key_char
                                .as_deref()
                                .is_some_and(|ch| ch.eq_ignore_ascii_case(&target))
                    };
                    let motion = match keystroke.key.as_str() {
                        "left" | "arrowleft" | "arrow_left" => Some(Motion::WordLeft),
                        "right" | "arrowright" | "arrow_right" => Some(Motion::WordRight),
                        "home" => Some(Motion::Home),
                        "end" => Some(Motion::End),
                        _ => None,
                    };
                    if let Some(motion) = motion {
                        self.sessions_manager_rename_move(motion, modifiers.shift, cx);
                        return true;
                    }
                    if letter('v') {
                        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                            self.sessions_manager_rename_append(&text, cx);
                        }
                        return true;
                    }
                    if letter('a') {
                        self.sessions_manager_rename_select_all(cx);
                        return true;
                    }
                    if letter('c') {
                        if let Some(text) = self
                            .sessions_manager
                            .rename
                            .as_ref()
                            .and_then(|rename| rename.caret.selection(&rename.text))
                            .map(str::to_owned)
                        {
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                        }
                        return true;
                    }
                    if letter('x') {
                        if let Some(text) = self.sessions_manager_rename_cut(cx) {
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                        }
                        return true;
                    }
                }
                return true;
            }
            match keystroke.key.as_str() {
                "escape" | "esc" => self.sessions_manager_cancel_rename(cx),
                "enter" | "return" => self.sessions_manager_commit_rename(window, cx),
                "backspace" | "bs" => self.sessions_manager_rename_backspace(cx),
                "delete" | "del" => self.sessions_manager_rename_delete(cx),
                "left" | "arrowleft" | "arrow_left" | "right" | "arrowright" | "arrow_right"
                | "home" | "end" => {
                    let motion = match keystroke.key.as_str() {
                        "left" | "arrowleft" | "arrow_left" => Motion::Left,
                        "right" | "arrowright" | "arrow_right" => Motion::Right,
                        "home" => Motion::Home,
                        _ => Motion::End,
                    };
                    self.sessions_manager_rename_move(motion, modifiers.shift, cx);
                }
                "space" => self.sessions_manager_rename_append(" ", cx),
                "tab" | "up" | "arrowup" | "arrow_up" | "down" | "arrowdown" | "arrow_down" => {}
                _ => {
                    if let Some(text) = keystroke
                        .key_char
                        .as_deref()
                        .filter(|text| !text.is_empty())
                    {
                        self.sessions_manager_rename_append(text, cx);
                    } else if keystroke.key.chars().count() == 1 {
                        let text = keystroke.key.clone();
                        self.sessions_manager_rename_append(&text, cx);
                    }
                }
            }
            return true;
        }

        // Same dead-key / AltGr policy as Quick Connect, the terminal, the
        // auth prompts and Find: only AltGr appends its produced character.
        if let Some(text) = quick_connect_prefer_text(
            ev.prefer_character_input,
            modifiers.control,
            modifiers.alt,
            keystroke.key_char.as_deref(),
        ) {
            if let Some(text) = text {
                self.sessions_manager_append_query(text, window, cx);
            }
            return true;
        }

        if modifiers.control || modifiers.alt || modifiers.platform {
            if modifiers.control && !modifiers.alt && !modifiers.platform {
                let letter = |target: char| {
                    let target = target.to_string();
                    keystroke.key.eq_ignore_ascii_case(&target)
                        || keystroke
                            .key_char
                            .as_deref()
                            .is_some_and(|ch| ch.eq_ignore_ascii_case(&target))
                };
                let motion = match keystroke.key.as_str() {
                    "left" | "arrowleft" | "arrow_left" => Some(Motion::WordLeft),
                    "right" | "arrowright" | "arrow_right" => Some(Motion::WordRight),
                    "home" => Some(Motion::Home),
                    "end" => Some(Motion::End),
                    _ => None,
                };
                if let Some(motion) = motion {
                    if self.sessions_manager.focus == SessionsManagerFocus::Search {
                        self.sessions_manager_move_query_caret(motion, modifiers.shift, cx);
                    }
                    return true;
                }
                if letter('v') {
                    // Ctrl+V: paste as single-line search text at the caret
                    // (control characters such as newlines are dropped).
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        self.sessions_manager_append_query(&text, window, cx);
                    }
                    return true;
                }
                if letter('a') {
                    text_edit::select_all(
                        &self.sessions_manager.query,
                        &mut self.sessions_manager.query_caret,
                    );
                    self.sessions_manager.focus = SessionsManagerFocus::Search;
                    cx.notify();
                    return true;
                }
                if letter('c') {
                    if let Some(text) = self
                        .sessions_manager
                        .query_caret
                        .selection(&self.sessions_manager.query)
                    {
                        cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
                    }
                    return true;
                }
                if letter('x') {
                    if let Some(text) = self.sessions_manager_cut_query(window, cx) {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                    return true;
                }
            }
            // Every other chord is swallowed so no terminal shortcut, menu,
            // Quick Connect action or window command can fire behind the modal.
            return true;
        }

        // Which optional/disabled manager stops Tab may land on right now.
        let tree = self.state().session_tree.clone();
        let pending = self.sessions_manager.connect_all_pending();
        let scope = SessionsManagerTabScope {
            clear_search: !self.sessions_manager.query.is_empty(),
            list: !tree.is_empty(),
            connect: target_session_id(&tree, self.sessions_manager.cursor).is_some() && !pending,
            connect_all: can_connect_all(&tree, pending),
        };

        match keystroke.key.as_str() {
            "escape" | "esc" => self.close_sessions_manager(cx),
            "f2" => self.sessions_manager_start_rename(cx),
            "tab" => {
                let next =
                    sessions_manager_tab_step(self.sessions_manager.focus, !modifiers.shift, scope);
                self.sessions_manager.focus = next;
                if next == SessionsManagerFocus::List && self.sessions_manager.cursor.is_none() {
                    self.sessions_manager.cursor = initial_cursor(&tree);
                }
                cx.notify();
            }
            "up" | "arrowup" | "arrow_up" => {
                if self.sessions_manager.focus.is_list_or_search() {
                    self.sessions_manager_move_cursor(-1, window, cx);
                } else {
                    let next = sessions_manager_tab_step(self.sessions_manager.focus, false, scope);
                    self.sessions_manager.focus = next;
                    if next == SessionsManagerFocus::List && self.sessions_manager.cursor.is_none()
                    {
                        self.sessions_manager.cursor = initial_cursor(&tree);
                    }
                    cx.notify();
                }
            }
            "down" | "arrowdown" | "arrow_down" => {
                if self.sessions_manager.focus.is_list_or_search() {
                    self.sessions_manager_move_cursor(1, window, cx);
                } else {
                    let next = sessions_manager_tab_step(self.sessions_manager.focus, true, scope);
                    self.sessions_manager.focus = next;
                    if next == SessionsManagerFocus::List && self.sessions_manager.cursor.is_none()
                    {
                        self.sessions_manager.cursor = initial_cursor(&tree);
                    }
                    cx.notify();
                }
            }
            "enter" | "return" => {
                if self.sessions_manager.focus.is_list_or_search() {
                    self.sessions_manager_activate_cursor(window, cx);
                } else {
                    self.sessions_manager_activate_focus(window, cx);
                }
            }
            "backspace" | "bs" => self.sessions_manager_backspace_query(window, cx),
            "delete" | "del" => {
                if self.sessions_manager.focus == SessionsManagerFocus::Search {
                    self.sessions_manager_delete_query(window, cx);
                }
            }
            "left" | "arrowleft" | "arrow_left" | "right" | "arrowright" | "arrow_right"
            | "home" | "end" => {
                if self.sessions_manager.focus == SessionsManagerFocus::Search {
                    let motion = match keystroke.key.as_str() {
                        "left" | "arrowleft" | "arrow_left" => Motion::Left,
                        "right" | "arrowright" | "arrow_right" => Motion::Right,
                        "home" => Motion::Home,
                        _ => Motion::End,
                    };
                    self.sessions_manager_move_query_caret(motion, modifiers.shift, cx);
                }
            }
            "space" => {
                if self.sessions_manager.focus.is_list_or_search() {
                    self.sessions_manager_append_query(" ", window, cx);
                } else {
                    self.sessions_manager_activate_focus(window, cx);
                }
            }
            _ => {
                if let Some(text) = keystroke
                    .key_char
                    .as_deref()
                    .filter(|text| !text.is_empty())
                {
                    self.sessions_manager_append_query(text, window, cx);
                } else if keystroke.key.chars().count() == 1 {
                    let text = keystroke.key.clone();
                    self.sessions_manager_append_query(&text, window, cx);
                }
                // Named navigation/media keys are consumed, never typed.
            }
        }
        true
    }

    /// Destructive delete confirmation card for the Sessions Manager (saved
    /// session or saved folder). Shown **instead of** the manager card while
    /// `confirm_delete` / `confirm_delete_folder` is set, so no row/toolbar
    /// control can be clicked behind it. Only the explicit red Delete button
    /// dispatches the Host call (`delete_selected_saved_session([])` /
    /// `delete_saved_folder([id])`); Cancel / Esc / backdrop return to the
    /// manager without a Host call. While the call is in flight both buttons
    /// are disabled and the card says "Deleting…" until the Host projection
    /// answers (or the timeout clears it with an honest notice on the manager).
    fn sessions_manager_delete_overlay(
        &mut self,
        theme: &Theme,
        confirm: DeleteConfirmTarget,
        pending: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        // Native Sessions Manager window: the destructive confirmation is a
        // full-bleed page too (native titlebar only; no scrim/card around it).
        let embedded = self.tool_kind.is_some();
        let delete_focus = self.sessions_manager.delete_focus;
        let is_session = matches!(&confirm, DeleteConfirmTarget::Session(_));
        let (title, warning, note) = match &confirm {
            DeleteConfirmTarget::Session(confirm) => {
                let label = confirm.label.as_str();
                (
                    manager_tr("Delete Saved Session"),
                    manager_tr("Delete saved session `{0}`? This cannot be undone.")
                        .replace("{0}", label),
                    manager_tr("Open tabs for `{0}` are closed too.").replace("{0}", label),
                )
            }
            DeleteConfirmTarget::Folder(confirm) => {
                let label = confirm.label.as_str();
                (
                    manager_tr("Delete Folder"),
                    manager_tr(
                        "Delete folder `{0}` and everything inside it? This cannot be undone.",
                    )
                    .replace("{0}", label),
                    String::new(),
                )
            }
        };
        let mut card = div()
            .id("sessions-manager-delete-card")
            .role(Role::Dialog)
            .aria_label(SharedString::from(title.to_owned()))
            .occlude()
            .flex()
            .flex_col()
            .gap_3()
            .min_h_0()
            .p_4()
            .when(embedded, |el| {
                el.size_full()
                    .min_w_0()
                    .bg(theme.window_bg)
                    .overflow_y_scroll()
            })
            .when(!embedded, |el| {
                el.w(px(480.0))
                    .max_w_full()
                    .rounded_lg()
                    .bg(theme.overlay_bg)
                    .border_1()
                    .border_color(theme.critical)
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
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .w_full()
                    .flex_none()
                    .child(icons::icon("warning", icons::ICON_MD, theme.critical))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .child(SharedString::from(title.to_owned())),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .whitespace_normal()
                    .text_sm()
                    .text_color(theme.text_primary)
                    .child(SharedString::from(warning)),
            )
            .when(!note.is_empty(), |el| {
                el.child(
                    div()
                        .w_full()
                        .whitespace_normal()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child(SharedString::from(note)),
                )
            })
            .child(
                div()
                    .w_full()
                    .text_xs()
                    .text_color(theme.critical)
                    .child(manager_tr("This cannot be undone.")),
            );
        if pending {
            card = card.child(
                div()
                    .id("sessions-manager-delete-pending")
                    .w_full()
                    .flex_none()
                    .text_xs()
                    .text_color(theme.accent)
                    .child(manager_tr("Deleting…")),
            );
        }
        card = card.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_end()
                .gap_2()
                .w_full()
                .flex_none()
                .child(manager_button(
                    "sessions-manager-delete-cancel",
                    "Cancel",
                    false,
                    !pending,
                    !pending && delete_focus == DeleteConfirmFocus::Cancel,
                    theme,
                    cx,
                    move |this, _window, cx| {
                        if is_session {
                            this.sessions_manager_cancel_delete(cx);
                        } else {
                            this.sessions_manager_cancel_delete_folder(cx);
                        }
                    },
                ))
                .child(manager_danger_button(
                    "sessions-manager-confirm-delete",
                    "Delete",
                    !pending,
                    !pending && delete_focus == DeleteConfirmFocus::Delete,
                    theme,
                    cx,
                    move |this, window, cx| {
                        if is_session {
                            this.sessions_manager_confirm_delete(window, cx);
                        } else {
                            this.sessions_manager_confirm_delete_folder(window, cx);
                        }
                    },
                )),
        );

        if embedded {
            return div()
                .id("sessions-manager-delete-fullbleed")
                .occlude()
                .flex()
                .flex_col()
                .size_full()
                .bg(theme.window_bg)
                .child(card);
        }

        div()
            .id("sessions-manager-delete-scrim")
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
                cx.listener(move |this, _ev, _window, cx| {
                    cx.stop_propagation();
                    if is_session {
                        this.sessions_manager_cancel_delete(cx);
                    } else {
                        this.sessions_manager_cancel_delete_folder(cx);
                    }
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

    /// Full-window scrim + centered Sessions Manager card. `None` while
    /// closed. Painted last-ish by `ShellView::render`; the scrim/card occlude
    /// the shell and stop mouse propagation.
    pub(crate) fn sessions_manager_overlay(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        if !self.sessions_manager.open {
            return None;
        }
        // Arm (or clear) the fade-out ghost's deadline before snapshotting the
        // state for this frame.
        self.sync_sessions_manager_menu_fade(cx);
        // Native Sessions Manager window: full-bleed content, native titlebar is
        // the only titlebar (no inner title/×, no scrim, no rounded card/shadow/
        // black surround). The in-shell fallback keeps the centered card.
        let embedded = self.tool_kind.is_some();
        let tree = self.state.session_tree.clone();
        // One-shot reveal (Host-selected row on open, including the folder
        // just created from the manager): request the minimal scroll before
        // this frame's list is laid out. A row hidden by a search/collapse
        // keeps waiting until the projection makes it visible.
        self.sessions_manager.scroll.reveal_pending(&tree);
        let list_scroll = self.sessions_manager.scroll.handle().clone();
        let view = self.state.sessions_manager.clone();
        let query = self.sessions_manager.query.clone();
        let cursor = self.sessions_manager.cursor;
        let focus = self.sessions_manager.focus;
        let pending = self.sessions_manager.connect_all_pending();
        let notice = self.sessions_manager.notice.clone();
        let target_id = target_session_id(&tree, cursor);
        let connect_all_enabled = can_connect_all(&tree, pending);
        let connect_enabled = target_id.is_some() && !pending;
        // Destructive delete confirmation owns the overlay: render only its
        // card until Cancel/Esc or the Host answer clears it.
        if let Some(confirm) = self.sessions_manager.confirm_delete.clone() {
            return Some(self.sessions_manager_delete_overlay(
                theme,
                DeleteConfirmTarget::Session(confirm),
                self.sessions_manager.delete_in_flight(),
                cx,
            ));
        }
        if let Some(confirm) = self.sessions_manager.confirm_delete_folder.clone() {
            return Some(self.sessions_manager_delete_overlay(
                theme,
                DeleteConfirmTarget::Folder(confirm),
                self.sessions_manager.folder_delete_in_flight(),
                cx,
            ));
        }
        let action_pending = self.sessions_manager.action_pending();
        let rename = self.sessions_manager.rename.clone();
        let query_caret = self.sessions_manager.query_caret;
        let row_menu = self.sessions_manager.row_menu.clone();
        let row_menu_closing = self.sessions_manager.row_menu_closing.clone();
        let row_menu_close_serial = self.sessions_manager.row_menu_close_serial;
        let reduce_motion = self.state.settings.reduce_motion;

        // --- Header ----------------------------------------------------------
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_2()
            .w_full()
            .flex_none()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .flex_1()
                    .min_w_0()
                    .child(icons::icon("folder", icons::ICON_MD, theme.accent))
                    .child(
                        div()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .child(manager_tr(SESSIONS_MANAGER_TITLE)),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child(SharedString::from(format!(
                                "{} {}",
                                manager_tr("Saved Sessions"),
                                view.saved_session_count.max(0)
                            ))),
                    ),
            )
            .child(
                div()
                    .id("sessions-manager-close-x")
                    .role(Role::Button)
                    .aria_label(manager_tr("Close"))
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
                        cx.listener(|this, _ev, _window, cx| {
                            cx.stop_propagation();
                            this.close_sessions_manager(cx);
                        }),
                    )
                    .child("×"),
            );

        // --- Toolbar: search + refresh / expand / collapse / new ------------
        let placeholder = manager_tr("Search sessions");
        let mut field = div()
            .id("sessions-manager-search")
            .role(Role::TextInput)
            .aria_label(placeholder)
            .aria_placeholder(placeholder);
        if !query.is_empty() {
            field = field.aria_value(SharedString::from(query.clone()));
        }
        let field = field
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .flex_1()
            .min_w_0()
            .min_h(px(32.0))
            .px_3()
            .py_1()
            .rounded_md()
            .bg(theme.input_bg)
            .border_1()
            .border_color(if focus == SessionsManagerFocus::Search {
                theme.focus_ring
            } else {
                theme.input_border
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, _window, cx| {
                    cx.stop_propagation();
                    this.sessions_manager.focus = SessionsManagerFocus::Search;
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, ev: &gpui::MouseDownEvent, _window, cx| {
                    cx.stop_propagation();
                    this.sessions_manager.focus = SessionsManagerFocus::Search;
                    this.open_text_context_menu(
                        crate::view::text_context_menu::TextMenuTarget::SessionsSearch,
                        ev.position.x.as_f32(),
                        ev.position.y.as_f32(),
                        cx,
                    );
                }),
            )
            .child(icons::icon("search", icons::ICON_SM, theme.text_muted))
            // Stage F / task-4: a focused empty search field keeps its caret row
            // while an inline IME preedit is painted, so composing text shows.
            .child(
                if query.is_empty()
                    && !(focus == SessionsManagerFocus::Search && super::ime_preedit::is_painting())
                {
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .text_color(theme.text_muted)
                                .child(placeholder),
                        )
                        .when(focus == SessionsManagerFocus::Search, |el| {
                            el.child(div().flex_none().w(px(1.0)).h(px(16.0)).bg(theme.accent))
                        })
                } else if focus == SessionsManagerFocus::Search {
                    text_edit::line_with_caret(
                        &query,
                        query_caret,
                        14.0,
                        theme.text_primary,
                        theme.accent,
                        Rgba {
                            a: 0.32,
                            ..theme.accent
                        },
                    )
                } else {
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .text_color(theme.text_primary)
                        .child(SharedString::from(query.clone()))
                },
            )
            .when(!query.is_empty(), |el| {
                el.child(
                    div()
                        .id("sessions-manager-clear-search")
                        .role(Role::Button)
                        .aria_label(manager_tr("Clear"))
                        .flex_none()
                        .size(px(18.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_sm()
                        .cursor_pointer()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .when(focus == SessionsManagerFocus::ClearSearch, |el| {
                            el.bg(theme.selection_bg)
                                .border_1()
                                .border_color(theme.focus_ring)
                        })
                        .hover(|style| style.bg(theme.hover_bg).text_color(theme.text_primary))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _ev, window, cx| {
                                cx.stop_propagation();
                                this.sessions_manager_clear_query(window, cx);
                            }),
                        )
                        .child("×"),
                )
            });

        // Toolbar: search + global create actions only (icon + tooltip). Row
        // actions live in each row's right-click menu; Refresh / Expand /
        // Collapse live in the blank-area right-click menu.
        let toolbar = div()
            .id("sessions-manager-toolbar")
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .w_full()
            .flex_none()
            .child(field)
            .child(manager_icon_button(
                "sessions-manager-new-session",
                "plus",
                "New Session",
                focus == SessionsManagerFocus::NewSession,
                theme,
                cx,
                |this, window, cx| this.sessions_manager_new_session(window, cx),
            ))
            .child(manager_icon_button(
                "sessions-manager-new-folder",
                "folder",
                "New Folder",
                focus == SessionsManagerFocus::NewFolder,
                theme,
                cx,
                |this, window, cx| this.sessions_manager_new_folder(window, cx),
            ));

        // --- Rows ------------------------------------------------------------
        let mut list = div()
            .id("sessions-manager-list")
            .flex()
            .flex_col()
            .gap_0()
            .w_full()
            .flex_1()
            .min_h_0()
            .p_1()
            .rounded_md()
            .border_1()
            .border_color(if focus == SessionsManagerFocus::List {
                theme.focus_ring
            } else {
                theme.border
            })
            .bg(theme.surface_bg)
            .overflow_y_scroll()
            .track_scroll(&list_scroll)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, window, cx| {
                    cx.stop_propagation();
                    if this.sessions_manager.action_pending() {
                        return;
                    }
                    // Blank-area click (row handlers stop propagation): clear the
                    // Host selection and drop any inline rename draft, mirroring
                    // the Slint tree's A9 blank-clicked behaviour.
                    this.sessions_manager.rename = None;
                    this.dispatch(sessions_manager_clear_selection_action(), window, cx);
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.sessions_manager_open_row_menu(
                        SessionsManagerRowMenuKind::Blank,
                        None,
                        ev,
                        window,
                        cx,
                    );
                }),
            );

        if tree.is_empty() {
            let title = if !query.trim().is_empty() {
                "No sessions match the search."
            } else {
                "No saved sessions yet."
            };
            list = list.child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .items_center()
                    .justify_center()
                    .p_4()
                    .text_center()
                    .child(
                        div()
                            .whitespace_normal()
                            .text_color(theme.text_secondary)
                            .child(manager_tr(title)),
                    ),
            );
        } else {
            for (index, row) in tree.iter().enumerate() {
                let depth = row.indent_depth();
                let indent = session_tree::indent(depth);
                let session_icon = icons::known_icon_name(&row.icon_name, "terminal");
                let label = if row.label.is_empty() {
                    row.id.clone()
                } else {
                    row.label.clone()
                };
                let detail = row.detail.clone();
                let selected = row.selected;
                let cursor_here = cursor == Some(index);
                let row_id = row.id.clone();
                let row_index = index;

                if row.is_folder() {
                    let expanded = row.expanded;
                    let a11y_expand_id = row_id.clone();
                    let a11y_collapse_id = row_id.clone();
                    let menu_id = row_id.clone();
                    let menu_label = label.clone();
                    // Dragged session rows can be dropped on any folder row
                    // (including the Saved Sessions root and collapsed folders).
                    let drop_folder_id = row_id.clone();
                    let row_el =
                        div()
                            .id(SharedString::from(format!("sessions-manager-row-{index}")))
                            // E4c: selectable folder row -> ListItem: UIA
                            // SelectionItem (Select) + ExpandCollapse both map.
                            .role(Role::ListItem)
                            .aria_label(SharedString::from(label.clone()))
                            .aria_expanded(expanded)
                            .aria_selected(selected)
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .w_full()
                            .flex_none()
                            .pl(indent)
                            .pr_2()
                            .py_1p5()
                            .rounded_md()
                            .cursor_pointer()
                            .text_color(theme.text_secondary)
                            .when(selected, |el| el.bg(theme.accent_soft))
                            .when(cursor_here, |el| {
                                el.border_1().border_color(theme.focus_ring)
                            })
                            .hover(|style| style.bg(theme.hover_bg).text_color(theme.text_primary))
                            .drag_over::<SessionDragPayload>({
                                let theme = theme.clone();
                                move |style, _, _, _| style.bg(theme.accent_soft)
                            })
                            .on_drop(cx.listener(
                                move |this, payload: &SessionDragPayload, window, cx| {
                                    let action = move_saved_session_to_folder_action(
                                        &payload.session_id,
                                        &drop_folder_id,
                                    );
                                    this.dispatch(action, window, cx);
                                },
                            ))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                    cx.stop_propagation();
                                    this.sessions_manager_click_row(
                                        row_index,
                                        ev.click_count >= 2,
                                        window,
                                        cx,
                                    );
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                    cx.stop_propagation();
                                    this.sessions_manager_open_row_menu(
                                        SessionsManagerRowMenuKind::Folder {
                                            id: menu_id.clone(),
                                            label: menu_label.clone(),
                                        },
                                        Some(row_index),
                                        ev,
                                        window,
                                        cx,
                                    );
                                }),
                            )
                            // UIA ExpandCollapsePattern.Expand()/Collapse() on a
                            // folder row must really expand/collapse it (the row
                            // advertises ExpandCollapse). Dispatch the same Host
                            // toggle only when the projected state differs.
                            .on_a11y_action(gpui::AccessibleAction::Expand, {
                                let entity = cx.entity();
                                move |_data, window, app| {
                                    entity.update(app, |this, cx| {
                                        let already =
                                            this.state.session_tree.iter().any(|row| {
                                                row.id == a11y_expand_id && row.expanded
                                            });
                                        if !already {
                                            this.dispatch(
                                                ShellAction::ToggleFolder {
                                                    id: a11y_expand_id.clone(),
                                                },
                                                window,
                                                cx,
                                            );
                                        }
                                    });
                                }
                            })
                            .on_a11y_action(gpui::AccessibleAction::Collapse, {
                                let entity = cx.entity();
                                move |_data, window, app| {
                                    entity.update(app, |this, cx| {
                                        let expanded =
                                            this.state.session_tree.iter().any(|row| {
                                                row.id == a11y_collapse_id && row.expanded
                                            });
                                        if expanded {
                                            this.dispatch(
                                                ShellAction::ToggleFolder {
                                                    id: a11y_collapse_id.clone(),
                                                },
                                                window,
                                                cx,
                                            );
                                        }
                                    });
                                }
                            })
                            .child(icons::icon(
                                if expanded {
                                    "chevron-down"
                                } else {
                                    "chevron-right"
                                },
                                12.0,
                                theme.text_secondary,
                            ))
                            .child(icons::icon("folder", icons::ICON_SM, theme.text_secondary))
                            .child(if rename.as_ref().is_some_and(|draft| draft.id == row_id) {
                                inline_rename_field(
                                    &rename
                                        .as_ref()
                                        .map(|draft| draft.text.clone())
                                        .unwrap_or_default(),
                                    rename.as_ref().map(|draft| draft.caret).unwrap_or_default(),
                                    theme,
                                    cx,
                                )
                            } else {
                                div()
                                    .id(SharedString::from(format!(
                                        "sessions-manager-folder-label-{row_id}"
                                    )))
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(SharedString::from(label))
                            })
                            .when(!detail.is_empty(), |el| {
                                el.child(
                                    div()
                                        .flex_none()
                                        .text_xs()
                                        .text_color(theme.text_muted)
                                        .child(SharedString::from(sessions_count_badge(&detail))),
                                )
                            });
                    list = list.child(session_tree::with_guides(row_el, depth, theme));
                    continue;
                }

                if !row.is_session() {
                    // Unknown future row kind: read-only label, no guess.
                    let row_el = div()
                        .flex_none()
                        .pl(indent)
                        .pr_2()
                        .py_1p5()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child(SharedString::from(label));
                    list = list.child(session_tree::with_guides(row_el, depth, theme));
                    continue;
                }

                let status_state = view
                    .status_for(&row_id)
                    .map(|row| row.state_text.as_str())
                    .unwrap_or("idle");
                let status_error = view
                    .status_for(&row_id)
                    .map(|row| row.error_text.clone())
                    .unwrap_or_default();
                let status_label = session_status_label(status_state);
                let status_color = match status_state {
                    "connected" => theme.success,
                    "connecting" => theme.accent,
                    "failed" | "needs-auth" => theme.critical,
                    "disconnected" => theme.caution,
                    _ => theme.text_muted,
                };
                let icon_tint = if selected || cursor_here {
                    theme.accent
                } else {
                    theme.text_secondary
                };
                let menu_id = row_id.clone();
                let menu_label = label.clone();
                let item = div()
                    .id(SharedString::from(format!("sessions-manager-row-{index}")))
                    // E4c: selectable session row -> ListItem (UIA SelectionItem).
                    .role(Role::ListItem)
                    .aria_label(SharedString::from(label.clone()))
                    .aria_selected(selected)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    .w_full()
                    .flex_none()
                    .pl(indent)
                    .pr_2()
                    .py_1p5()
                    .rounded_md()
                    .cursor_pointer()
                    .text_color(theme.text_primary)
                    .when(selected, |el| el.bg(theme.accent_soft))
                    .when(cursor_here, |el| {
                        el.border_1().border_color(theme.focus_ring)
                    })
                    .hover(|style| style.bg(theme.hover_bg))
                    // Session rows drag as `SessionDragPayload`; folder rows
                    // above accept the drop and ask the Host to move it.
                    .on_drag(
                        SessionDragPayload {
                            session_id: row_id.clone(),
                            label: label.clone(),
                            icon_name: session_icon,
                        },
                        {
                            let theme = theme.clone();
                            move |payload: &SessionDragPayload, position, _window, cx| {
                                cx.new(|_| SessionDragPreview {
                                    label: payload.label.clone(),
                                    icon_name: payload.icon_name,
                                    offset: position,
                                    theme: theme.clone(),
                                })
                            }
                        },
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.sessions_manager_click_row(
                                row_index,
                                ev.click_count >= 2,
                                window,
                                cx,
                            );
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.sessions_manager_open_row_menu(
                                SessionsManagerRowMenuKind::Session {
                                    id: menu_id.clone(),
                                    label: menu_label.clone(),
                                },
                                Some(row_index),
                                ev,
                                window,
                                cx,
                            );
                        }),
                    )
                    .child(icons::icon(session_icon, icons::ICON_SM, icon_tint))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .min_w_0()
                                    .child(
                                        if rename.as_ref().is_some_and(|draft| draft.id == row_id) {
                                            inline_rename_field(
                                                &rename
                                                    .as_ref()
                                                    .map(|draft| draft.text.clone())
                                                    .unwrap_or_default(),
                                                rename
                                                    .as_ref()
                                                    .map(|draft| draft.caret)
                                                    .unwrap_or_default(),
                                                theme,
                                                cx,
                                            )
                                        } else {
                                            div()
                                                .id(SharedString::from(format!(
                                                    "sessions-manager-row-label-{row_id}"
                                                )))
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .child(SharedString::from(label))
                                        },
                                    ),
                            )
                            .when(!status_error.trim().is_empty(), |el| {
                                el.child(
                                    div()
                                        .w_full()
                                        .truncate()
                                        .text_xs()
                                        .text_color(theme.critical)
                                        .child(SharedString::from(session_error_display(
                                            &status_error,
                                        ))),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex_none()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .text_xs()
                            .text_color(status_color)
                            .child(div().size(px(6.0)).rounded_full().bg(status_color))
                            .child(status_label),
                    );
                list = list.child(session_tree::with_guides(item, depth, theme));
            }
        }

        // --- Summary / notice -------------------------------------------------
        let summary = connect_all_summary_display(&view.connect_all_summary_text);
        let mut summary_row = div()
            .id("sessions-manager-summary")
            .flex()
            .flex_col()
            .gap_1()
            .w_full()
            .flex_none();
        if !notice.as_deref().unwrap_or_default().trim().is_empty() {
            summary_row = summary_row.child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap_2()
                    .w_full()
                    .child(div().flex_none().mt(px(1.0)).child(icons::icon(
                        "warning",
                        icons::ICON_SM,
                        theme.critical,
                    )))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(theme.critical)
                            .child(SharedString::from(notice.clone().unwrap_or_default())),
                    ),
            );
        }
        if pending {
            summary_row = summary_row.child(
                div()
                    .text_xs()
                    .text_color(theme.accent)
                    .child(manager_tr("Connecting…")),
            );
        } else if !summary.is_empty() {
            summary_row = summary_row.child(
                div()
                    .w_full()
                    .whitespace_normal()
                    .text_xs()
                    .text_color(theme.text_secondary)
                    .child(SharedString::from(summary)),
            );
        }
        let hint = div()
            .w_full()
            .flex_none()
            .text_xs()
            .text_color(theme.text_muted)
            .child(manager_tr("↑/↓ select · Enter connect · Esc close"));

        // --- Footer -----------------------------------------------------------
        let footer = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_2()
            .w_full()
            .flex_none()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .flex_none()
                    .child(manager_button(
                        "sessions-manager-connect",
                        "Connect",
                        false,
                        connect_enabled,
                        connect_enabled && focus == SessionsManagerFocus::Connect,
                        theme,
                        cx,
                        |this, window, cx| this.sessions_manager_connect_target(window, cx),
                    ))
                    .child(manager_button(
                        "sessions-manager-connect-all",
                        "Connect All",
                        true,
                        connect_all_enabled,
                        connect_all_enabled && focus == SessionsManagerFocus::ConnectAll,
                        theme,
                        cx,
                        |this, window, cx| this.sessions_manager_connect_all(window, cx),
                    )),
            )
            .child(manager_button(
                "sessions-manager-close",
                "Close",
                false,
                true,
                focus == SessionsManagerFocus::Close,
                theme,
                cx,
                |this, _window, cx| this.close_sessions_manager(cx),
            ));

        // --- Card + scrim -----------------------------------------------------
        let card = div()
            .id("sessions-manager-card")
            .role(Role::Dialog)
            .aria_label(manager_tr(SESSIONS_MANAGER_TITLE))
            .occlude()
            .flex()
            .flex_col()
            .gap_3()
            .min_h_0()
            .p_4()
            .when(embedded, |el| {
                el.size_full()
                    .min_w_0()
                    .bg(theme.window_bg)
                    .overflow_hidden()
            })
            .when(!embedded, |el| {
                el.w(px(MANAGER_CARD_WIDTH))
                    .h(px(MANAGER_CARD_HEIGHT))
                    .max_w_full()
                    .max_h_full()
                    .rounded_lg()
                    .bg(theme.overlay_bg)
                    .border_1()
                    .border_color(theme.menu_border)
                    .shadow_lg()
                    .overflow_hidden()
            })
            // Button/row listeners run first in the bubble phase; this handler
            // then stops the event before it reaches the scrim's close click.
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
            // Native window: the title lives in the OS titlebar and the close
            // affordance is the native OS ×; never duplicate them in content.
            .when(!embedded, |el| el.child(header))
            .child(toolbar)
            .child(list)
            .child(summary_row)
            .child(hint)
            .child(footer);

        if embedded {
            let mut root = div()
                .id("sessions-manager-fullbleed")
                .occlude()
                .flex()
                .flex_col()
                .size_full()
                .bg(theme.window_bg)
                .child(card);
            // Fade-out ghost of the row menu that just closed: card only (no
            // scrim / listeners / occluder / a11y), pure opacity 1 → 0 over
            // CLOSE_MS, painted below any newly opened menu.
            if let Some(closing) = row_menu_closing.as_ref() {
                if !reduce_motion {
                    root = root.child(self.sessions_manager_row_menu(
                        closing,
                        pending,
                        action_pending,
                        theme,
                        reduce_motion,
                        Some(row_menu_close_serial),
                        cx,
                    ));
                }
            }
            if let Some(menu) = row_menu.as_ref() {
                let menu_scrim = manager_menu_scrim(menu, cx);
                let menu_card = self.sessions_manager_row_menu(
                    menu,
                    pending,
                    action_pending,
                    theme,
                    reduce_motion,
                    None,
                    cx,
                );
                root = root.child(menu_scrim).child(menu_card);
            }
            return Some(root);
        }

        let scrim = div()
            .id("sessions-manager-scrim")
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
                cx.listener(|this, _ev, _window, cx| {
                    cx.stop_propagation();
                    this.close_sessions_manager(cx);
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
            .child(card);

        let mut root = scrim;
        if let Some(closing) = row_menu_closing.as_ref() {
            if !reduce_motion {
                root = root.child(self.sessions_manager_row_menu(
                    closing,
                    pending,
                    action_pending,
                    theme,
                    reduce_motion,
                    Some(row_menu_close_serial),
                    cx,
                ));
            }
        }
        if let Some(menu) = row_menu.as_ref() {
            let menu_scrim = manager_menu_scrim(menu, cx);
            let menu_card = self.sessions_manager_row_menu(
                menu,
                pending,
                action_pending,
                theme,
                reduce_motion,
                None,
                cx,
            );
            root = root.child(menu_scrim).child(menu_card);
        }

        Some(root)
    }

    /// Floating row/folder/blank context menu.
    ///
    /// `closing_serial == None` builds the live menu: occluder, row listeners
    /// and a 140 ms pure-opacity fade-in. `Some(serial)` builds the
    /// non-interactive fade-out ghost of a logically closed menu: same
    /// visuals, no occluder / listeners / accessibility nodes, fading opacity
    /// 1 → 0 over `CLOSE_MS` with a fresh animation key per close.
    #[allow(clippy::too_many_arguments)]
    fn sessions_manager_row_menu(
        &self,
        menu: &SessionsManagerRowMenu,
        pending: bool,
        action_pending: bool,
        theme: &Theme,
        reduce_motion: bool,
        closing_serial: Option<u64>,
        cx: &mut Context<ShellView>,
    ) -> gpui::AnyElement {
        let interactive = closing_serial.is_none();
        let mut card = div()
            .id(if interactive {
                "sessions-manager-row-menu"
            } else {
                "sessions-manager-row-menu-closing"
            })
            .when(interactive, |el| {
                el.occlude()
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
            })
            .w(px(220.0))
            .flex()
            .flex_col()
            .gap_0p5()
            .p_1()
            .rounded_md()
            .border_1()
            .border_color(theme.menu_border)
            .bg(theme.menu_bg)
            .shadow_lg();
        match &menu.kind {
            SessionsManagerRowMenuKind::Session { id, label } => {
                let ready = !pending && !action_pending;
                let (c_id, o_id, e_id, r_id, d_id, s_id, x_id) = (
                    id.clone(),
                    id.clone(),
                    id.clone(),
                    id.clone(),
                    id.clone(),
                    id.clone(),
                    id.clone(),
                );
                let d_label = label.clone();
                card = card
                    .child(manager_menu_item(
                        "sessions-manager-menu-connect",
                        "Connect",
                        ready,
                        false,
                        interactive,
                        theme,
                        cx,
                        move |this, window, cx| {
                            this.sessions_manager_menu_connect(&c_id, window, cx)
                        },
                    ))
                    .child(manager_menu_item(
                        "sessions-manager-menu-open-new-tab",
                        "Open in New Tab",
                        ready,
                        false,
                        interactive,
                        theme,
                        cx,
                        move |this, window, cx| {
                            this.sessions_manager_menu_open_in_new_tab(&o_id, window, cx)
                        },
                    ))
                    .child(manager_menu_separator(theme))
                    .child(manager_menu_item(
                        "sessions-manager-menu-edit",
                        "Edit Session",
                        ready,
                        false,
                        interactive,
                        theme,
                        cx,
                        move |this, window, cx| this.sessions_manager_menu_edit(&e_id, window, cx),
                    ))
                    .child(manager_menu_item(
                        "sessions-manager-menu-rename",
                        "Rename",
                        ready,
                        false,
                        interactive,
                        theme,
                        cx,
                        move |this, _window, cx| this.sessions_manager_menu_rename(&r_id, cx),
                    ))
                    .child(manager_menu_item(
                        "sessions-manager-menu-duplicate",
                        "Duplicate",
                        ready,
                        false,
                        interactive,
                        theme,
                        cx,
                        move |this, window, cx| {
                            this.sessions_manager_menu_duplicate(&d_id, window, cx)
                        },
                    ))
                    .child(manager_menu_item(
                        "sessions-manager-menu-open-sftp",
                        "Open SFTP",
                        ready,
                        false,
                        interactive,
                        theme,
                        cx,
                        move |this, window, cx| {
                            this.sessions_manager_menu_open_sftp(&s_id, window, cx)
                        },
                    ))
                    .child(manager_menu_separator(theme))
                    .child(manager_menu_item(
                        "sessions-manager-menu-delete",
                        "Delete...",
                        ready,
                        true,
                        interactive,
                        theme,
                        cx,
                        move |this, window, cx| {
                            this.sessions_manager_menu_delete(&x_id, &d_label, window, cx)
                        },
                    ));
            }
            SessionsManagerRowMenuKind::Folder { id, label } => {
                let is_root = id == "saved-sessions";
                let ready = !pending && !action_pending;
                let (ns_id, nf_id, rn_id, del_id, def_id) =
                    (id.clone(), id.clone(), id.clone(), id.clone(), id.clone());
                let (nf_label, del_label) = (label.clone(), label.clone());
                card = card
                    .child(manager_menu_item(
                        "sessions-manager-menu-new-session-here",
                        "New Session Here",
                        true,
                        false,
                        interactive,
                        theme,
                        cx,
                        move |this, window, cx| {
                            this.sessions_manager_menu_new_session_here(&ns_id, window, cx)
                        },
                    ))
                    .child(manager_menu_item(
                        "sessions-manager-menu-new-folder-here",
                        "New Folder...",
                        true,
                        false,
                        interactive,
                        theme,
                        cx,
                        move |this, window, cx| {
                            this.sessions_manager_menu_new_folder_here(
                                &nf_id, &nf_label, window, cx,
                            )
                        },
                    ))
                    .child(manager_menu_separator(theme))
                    .child(manager_menu_item(
                        "sessions-manager-menu-rename",
                        "Rename...",
                        ready && !is_root,
                        false,
                        interactive,
                        theme,
                        cx,
                        move |this, _window, cx| this.sessions_manager_menu_rename(&rn_id, cx),
                    ))
                    .child(manager_menu_item(
                        "sessions-manager-menu-delete-folder",
                        "Delete...",
                        ready && !is_root,
                        true,
                        interactive,
                        theme,
                        cx,
                        move |this, _window, cx| {
                            this.sessions_manager_menu_delete_folder(&del_id, &del_label, cx)
                        },
                    ))
                    .child(manager_menu_separator(theme))
                    .child(manager_menu_item(
                        "sessions-manager-menu-edit-folder-defaults",
                        "Edit Folder Defaults…",
                        !is_root,
                        false,
                        interactive,
                        theme,
                        cx,
                        move |this, window, cx| {
                            this.sessions_manager_menu_edit_folder_defaults(&def_id, window, cx)
                        },
                    ));
            }
            SessionsManagerRowMenuKind::Blank => {
                card = card
                    .child(manager_menu_item(
                        "sessions-manager-menu-new-session",
                        "New Session",
                        true,
                        false,
                        interactive,
                        theme,
                        cx,
                        |this, window, cx| {
                            this.sessions_manager.close_row_menu();
                            this.sessions_manager_new_session(window, cx);
                        },
                    ))
                    .child(manager_menu_item(
                        "sessions-manager-menu-new-folder",
                        "New Folder...",
                        true,
                        false,
                        interactive,
                        theme,
                        cx,
                        |this, window, cx| {
                            this.sessions_manager.close_row_menu();
                            this.sessions_manager_new_folder(window, cx);
                        },
                    ))
                    .child(manager_menu_separator(theme))
                    .child(manager_menu_item(
                        "sessions-manager-menu-expand-all",
                        "Expand All",
                        true,
                        false,
                        interactive,
                        theme,
                        cx,
                        |this, window, cx| {
                            this.sessions_manager_menu_dispatch(
                                ShellAction::ExpandAllSavedFolders,
                                window,
                                cx,
                            )
                        },
                    ))
                    .child(manager_menu_item(
                        "sessions-manager-menu-collapse-all",
                        "Collapse All",
                        true,
                        false,
                        interactive,
                        theme,
                        cx,
                        |this, window, cx| {
                            this.sessions_manager_menu_dispatch(
                                ShellAction::CollapseAllSavedFolders,
                                window,
                                cx,
                            )
                        },
                    ))
                    .child(manager_menu_separator(theme))
                    .child(manager_menu_item(
                        "sessions-manager-menu-refresh",
                        "Refresh",
                        true,
                        false,
                        interactive,
                        theme,
                        cx,
                        |this, window, cx| {
                            this.sessions_manager_menu_dispatch(
                                ShellAction::RefreshSavedSessions,
                                window,
                                cx,
                            )
                        },
                    ));
            }
        }
        let faded: gpui::AnyElement = match closing_serial {
            // Menus only fade in (opacity, 140 ms), never slide / rise / scale.
            // The key carries the close serial, so replacing an open menu
            // replays the fade-in instead of reusing the old animation state.
            None => crate::view::motion::fade_popup_in(
                card,
                format!(
                    "sessions-manager-row-menu-fade-{}",
                    self.sessions_manager.row_menu_close_serial
                ),
                reduce_motion,
            ),
            Some(serial) => crate::view::motion::fade_popup_out(
                card,
                crate::view::motion::enter_id(format!(
                    "sessions-manager-row-menu-fade-out-{serial}"
                )),
                reduce_motion,
            ),
        };
        // Window-space top-left clamped into the viewport. `deferred` +
        // `anchored` keeps the card above every ancestor's clip / padding
        // (the native tool window's `pt(8)` root inset must not shift it).
        let (x, y) = context_menu_origin(
            (menu.anchor_x as f32, menu.anchor_y as f32),
            (
                SESSIONS_MANAGER_ROW_MENU_WIDTH,
                sessions_manager_row_menu_height(&menu.kind),
            ),
            (menu.viewport_width as f32, menu.viewport_height as f32),
        );
        deferred(anchored().position(gpui::point(px(x), px(y))).child(faded))
            .with_priority(11)
            .into_any_element()
    }
}

// ---------------------------------------------------------------------------
// Local visual helpers (v2 neutral tokens, same vocabulary as Find / Settings)
// ---------------------------------------------------------------------------

fn manager_menu_separator(theme: &Theme) -> Div {
    div().h(px(1.0)).w_full().my_1().bg(theme.border)
}

/// Transparent full-window scrim behind the local row menu: a left or right
/// click outside the menu closes only the menu. Painted through `deferred` +
/// `anchored` (window coordinates, viewport-sized) so the tool window's root
/// inset / clip mask cannot shift or clip it.
fn manager_menu_scrim(menu: &SessionsManagerRowMenu, cx: &mut Context<ShellView>) -> AnyElement {
    let scrim = div()
        .id("sessions-manager-row-menu-scrim")
        .occlude()
        .w(px(menu.viewport_width.max(1) as f32))
        .h(px(menu.viewport_height.max(1) as f32))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _ev, _window, cx| {
                cx.stop_propagation();
                this.sessions_manager_close_row_menu(cx);
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, _ev, _window, cx| {
                cx.stop_propagation();
                this.sessions_manager_close_row_menu(cx);
            }),
        )
        .on_mouse_down(
            MouseButton::Middle,
            cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
        );
    deferred(
        anchored()
            .position(gpui::point(px(0.0), px(0.0)))
            .child(scrim),
    )
    .with_priority(10)
    .into_any_element()
}

/// One row of the local Sessions Manager context menu. Disabled entries are
/// dimmed with `aria_disabled` and carry no click handler. `interactive ==
/// false` builds the non-interactive fade-out ghost: same visuals, no
/// occluder / listeners / accessibility nodes / hover cursor.
#[allow(clippy::too_many_arguments)]
fn manager_menu_item(
    id: &'static str,
    label: &'static str,
    enabled: bool,
    danger: bool,
    interactive: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let element_id: SharedString = if interactive {
        SharedString::from(id)
    } else {
        SharedString::from(format!("sessions-manager-menu-closing-{id}"))
    };
    let base = div()
        .id(element_id)
        .when(interactive, |el| {
            el.role(Role::Button)
                .aria_label(manager_tr(label))
                .aria_disabled(!enabled)
        })
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .h(px(26.0))
        .flex_none()
        .px_3()
        .rounded_sm()
        .text_xs()
        .child(manager_tr(label));
    if !enabled {
        let base = base.opacity(0.5).text_color(theme.text_disabled);
        if interactive {
            return base.cursor_not_allowed();
        }
        return base;
    }
    let base = base.text_color(if danger {
        theme.critical
    } else {
        theme.text_primary
    });
    if !interactive {
        return base;
    }
    base.cursor_pointer()
        .hover(|style| style.bg(theme.hover_bg))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _ev, window, cx| {
                cx.stop_propagation();
                on_click(this, window, cx);
            }),
        )
}

/// Inline rename field rendered in place of a row's label while the local
/// rename draft targets that row (`rename.id == row.id`). Typing, Backspace,
/// Ctrl+V, Enter (commit) and Esc (cancel) are routed by
/// [`ShellView::handle_sessions_manager_key`]; clicking the text is a no-op.
fn inline_rename_field(
    text: &str,
    caret: Caret,
    theme: &Theme,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    div()
        .id("sessions-manager-rename-input")
        .role(Role::TextInput)
        .aria_label(manager_tr("Rename"))
        .aria_value(SharedString::from(text.to_owned()))
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .flex_1()
        .min_w_0()
        .h(px(22.0))
        .px_2()
        .rounded(px(4.0))
        .bg(theme.input_bg)
        .border_1()
        .border_color(theme.focus_ring)
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, ev: &gpui::MouseDownEvent, _window, cx| {
                cx.stop_propagation();
                this.open_text_context_menu(
                    crate::view::text_context_menu::TextMenuTarget::SessionsRename,
                    ev.position.x.as_f32(),
                    ev.position.y.as_f32(),
                    cx,
                );
            }),
        )
        .child(text_edit::line_with_caret(
            text,
            caret,
            14.0,
            theme.text_primary,
            theme.accent,
            Rgba {
                a: 0.32,
                ..theme.accent
            },
        ))
}

/// Square icon-only toolbar button with an accessible name and tooltip.
fn manager_icon_button(
    id: &'static str,
    icon_name: &'static str,
    aria: &'static str,
    focused: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let button = div()
        .id(id)
        .role(Role::Button)
        .aria_label(manager_tr(aria))
        .size(px(28.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .when(focused, |el| {
            el.bg(theme.selection_bg)
                .border_1()
                .border_color(theme.focus_ring)
        })
        .cursor_pointer()
        .text_color(theme.text_secondary)
        .hover(|style| style.bg(theme.hover_bg).text_color(theme.text_primary))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _ev, window, cx| {
                cx.stop_propagation();
                on_click(this, window, cx);
            }),
        )
        .child(icons::icon(icon_name, icons::ICON_MD, theme.text_secondary));
    accessibility::with_tooltip(button, SharedString::from(manager_tr(aria)), theme)
}

/// Modal button. Primary = accent fill (Connect All); secondary = neutral
/// control. Disabled buttons are dimmed, show a not-allowed cursor and have no
/// click handler (so no Host call can fire).
fn manager_button(
    id: &'static str,
    label: &'static str,
    primary: bool,
    enabled: bool,
    focused: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let base = div()
        .id(id)
        .role(Role::Button)
        .aria_label(manager_tr(label))
        // Real UIA disabled state for gated actions (no selection, pending
        // call, or in-flight delete); enabled buttons expose Invoke.
        .aria_disabled(!enabled)
        .h(px(28.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .px_3()
        .rounded_md()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .child(manager_tr(label));
    let base = if focused {
        base.border_1().border_color(theme.focus_ring)
    } else {
        base
    };
    if !enabled {
        return base
            .opacity(0.5)
            .text_color(theme.text_disabled)
            .cursor_not_allowed();
    }
    let button = if primary {
        base.bg(theme.accent)
            .text_color(theme.accent_text)
            .hover(|style| style.bg(theme.accent_hover))
    } else {
        base.bg(theme.control_bg)
            .text_color(theme.text_secondary)
            .hover(|style| {
                style
                    .bg(theme.control_hover_bg)
                    .text_color(theme.text_primary)
            })
    };
    button.cursor_pointer().on_mouse_down(
        MouseButton::Left,
        cx.listener(move |this, _ev, window, cx| {
            cx.stop_propagation();
            on_click(this, window, cx);
        }),
    )
}

/// Destructive modal button (critical fill): the Delete request and the
/// explicit red confirm button. Disabled buttons have no click handler, so no
/// Host call can fire while the confirmation is pending.
fn manager_danger_button(
    id: &'static str,
    label: &'static str,
    enabled: bool,
    focused: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let base = div()
        .id(id)
        .role(Role::Button)
        .aria_label(manager_tr(label))
        .aria_disabled(!enabled)
        .h(px(28.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .px_3()
        .rounded_md()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .child(manager_tr(label));
    let base = if focused {
        base.border_1().border_color(theme.focus_ring)
    } else {
        base
    };
    if !enabled {
        return base
            .opacity(0.5)
            .text_color(theme.text_disabled)
            .cursor_not_allowed();
    }
    base.bg(theme.critical)
        .text_color(theme.accent_text)
        .hover(|style| style.opacity(0.9))
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _ev, window, cx| {
                cx.stop_propagation();
                on_click(this, window, cx);
            }),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree_row(kind: &str, depth: i32, label: &str, id: &str, selected: bool) -> SessionTreeRow {
        SessionTreeRow {
            kind: kind.to_owned(),
            depth,
            label: label.to_owned(),
            detail: String::new(),
            id: id.to_owned(),
            expanded: kind == "folder",
            selected,
            icon_name: String::new(),
        }
    }

    pub(super) fn sample_tree() -> Vec<SessionTreeRow> {
        vec![
            tree_row("folder", 0, "Saved Sessions", "saved-sessions", false),
            tree_row("session", 1, "One", "saved-one", false),
            tree_row("folder", 1, "Prod", "folder-prod", false),
            tree_row("session", 2, "Prod DB", "saved-prod-db", true),
            tree_row("session", 2, "Cache", "saved-prod-cache", false),
        ]
    }

    fn projection_with_manager() -> ShellProjection {
        ShellProjection {
            saved_session_count: 3,
            saved_session_status_rows: vec![
                SavedSessionStatusRow {
                    session_id: "saved-one".to_owned(),
                    state_text: "idle".to_owned(),
                    error_text: String::new(),
                },
                SavedSessionStatusRow {
                    session_id: "saved-prod-db".to_owned(),
                    state_text: "connected".to_owned(),
                    error_text: String::new(),
                },
                SavedSessionStatusRow {
                    session_id: "saved-prod-cache".to_owned(),
                    state_text: "failed".to_owned(),
                    error_text: "requires interactive authentication".to_owned(),
                },
            ],
            connect_all_summary_text: "Connect All (all saved sessions): 1 connected, 0 connecting, 1 failed, 0 needs authentication, 0 disconnected, 1 not connected of 3 saved session(s). Failed: Cache (requires interactive authentication).".to_owned(),
            connect_all_sequence: 1,
            ..ShellProjection::default()
        }
    }

    fn view_with_status() -> SessionsManagerView {
        SessionsManagerView {
            saved_session_count: 3,
            status_rows: vec![
                SavedSessionStatusRow {
                    session_id: "saved-one".to_owned(),
                    state_text: "idle".to_owned(),
                    error_text: String::new(),
                },
                SavedSessionStatusRow {
                    session_id: "saved-prod-db".to_owned(),
                    state_text: "connected".to_owned(),
                    error_text: String::new(),
                },
            ],
            connect_all_summary_text: "before".to_owned(),
            connect_all_sequence: 7,
        }
    }

    // ---- projection mapping ------------------------------------------------

    #[test]
    fn from_projection_maps_sessions_manager_fields() {
        let view = SessionsManagerView::from_projection(&projection_with_manager());
        assert_eq!(view.saved_session_count, 3);
        assert_eq!(view.connect_all_sequence, 1);
        assert_eq!(view.status_rows.len(), 3);
        assert_eq!(
            view.status_for("saved-prod-db")
                .map(|row| row.state_text.as_str()),
            Some("connected")
        );
        assert_eq!(
            view.status_for("saved-prod-cache")
                .map(|row| row.error_text.as_str()),
            Some("requires interactive authentication")
        );
        assert_eq!(view.status_for("missing"), None);
        assert!(view
            .connect_all_summary_text
            .contains("1 connected, 0 connecting, 1 failed, 0 needs authentication, 0 disconnected, 1 not connected of 3 saved session(s)"));
    }

    #[test]
    fn from_projection_default_is_empty() {
        let view = SessionsManagerView::from_projection(&ShellProjection::default());
        assert_eq!(view, SessionsManagerView::default());
        assert_eq!(view.saved_session_count, 0);
        assert_eq!(view.connect_all_sequence, 0);
        assert!(view.status_rows.is_empty());
        assert!(view.connect_all_summary_text.is_empty());
    }

    // ---- localized status labels ------------------------------------------

    #[test]
    fn status_labels_cover_every_host_state() {
        assert_eq!(session_status_label("connected"), "已连接");
        assert_eq!(session_status_label("connecting"), "连接中");
        assert_eq!(session_status_label("failed"), "失败");
        assert_eq!(session_status_label("needs-auth"), "需要认证");
        assert_eq!(session_status_label("disconnected"), "已断开");
        assert_eq!(session_status_label("idle"), "空闲");
        // Unknown state ids fall back to Idle, never to a fake Connected.
        assert_eq!(session_status_label("something-new"), "空闲");
        assert_eq!(session_status_label(""), "空闲");
    }

    // ---- pure helpers -------------------------------------------------------

    #[test]
    fn target_session_prefers_host_selection_then_cursor() {
        let tree = sample_tree();
        // Host selected `saved-prod-db` wins over the cursor.
        assert_eq!(
            target_session_id(&tree, Some(1)).as_deref(),
            Some("saved-prod-db")
        );
        // A folder selection with a session cursor targets the cursor session.
        let mut folder_selected = tree.clone();
        for row in &mut folder_selected {
            row.selected = row.id == "folder-prod";
        }
        assert_eq!(
            target_session_id(&folder_selected, Some(4)).as_deref(),
            Some("saved-prod-cache")
        );
        // Folder cursor + folder selection = no session target.
        assert_eq!(target_session_id(&folder_selected, Some(2)), None);
        // Empty tree / out-of-range cursor = no target.
        assert_eq!(target_session_id(&[], Some(0)), None);
        assert_eq!(target_session_id(&folder_selected, Some(99)), None);
    }

    #[test]
    fn connect_all_requires_visible_sessions_and_no_pending_call() {
        let tree = sample_tree();
        assert!(can_connect_all(&tree, false));
        assert!(!can_connect_all(&tree, true));
        // Only folders visible (e.g. unmatched search) => nothing to connect.
        let folders_only = vec![
            tree_row("folder", 0, "Saved Sessions", "saved-sessions", false),
            tree_row("folder", 1, "Prod", "folder-prod", false),
        ];
        assert!(!can_connect_all(&folders_only, false));
        assert!(!can_connect_all(&[], false));
        assert_eq!(visible_session_count(&tree), 3);
    }

    #[test]
    fn initial_cursor_prefers_host_selection_then_first_session() {
        let tree = sample_tree();
        assert_eq!(initial_cursor(&tree), Some(3));
        let mut unselected = tree.clone();
        for row in &mut unselected {
            row.selected = false;
        }
        assert_eq!(initial_cursor(&unselected), Some(1));
        // Folders only: first row.
        let folders = vec![tree_row(
            "folder",
            0,
            "Saved Sessions",
            "saved-sessions",
            false,
        )];
        assert_eq!(initial_cursor(&folders), Some(0));
        assert_eq!(initial_cursor(&[]), None);
    }

    #[test]
    fn move_row_cursor_clamps_and_wraps_the_start() {
        assert_eq!(move_row_cursor(None, 5, 1), Some(0));
        assert_eq!(move_row_cursor(None, 5, -1), Some(4));
        assert_eq!(move_row_cursor(Some(0), 5, 1), Some(1));
        assert_eq!(move_row_cursor(Some(4), 5, 1), Some(4));
        assert_eq!(move_row_cursor(Some(0), 5, -1), Some(0));
        assert_eq!(move_row_cursor(Some(9), 5, 1), Some(0));
        assert_eq!(move_row_cursor(Some(2), 0, 1), None);
    }

    // ---- local search buffer -------------------------------------------------

    #[test]
    fn append_text_drops_control_characters_and_keeps_unicode() {
        let mut query = String::new();
        assert!(sessions_manager_append_text(&mut query, "prod\t\n 数据库"));
        assert_eq!(query, "prod 数据库");
        assert!(!sessions_manager_append_text(&mut query, "\r\n\u{7}"));
        assert_eq!(query, "prod 数据库");
        assert!(sessions_manager_backspace(&mut query));
        assert_eq!(query, "prod 数据");
        assert!(sessions_manager_backspace(&mut query));
        assert!(sessions_manager_backspace(&mut query));
        assert!(sessions_manager_backspace(&mut query));
        assert_eq!(query, "prod");
        assert!(sessions_manager_backspace(&mut query));
        assert_eq!(query, "pro");
    }

    // ---- action mapping -------------------------------------------------------

    #[test]
    fn actions_map_to_exact_host_methods_and_arguments() {
        assert_eq!(
            sessions_manager_search_action("prod db"),
            ShellAction::HostUiCall {
                method: "update_session_search",
                args: vec![HostArg::Str("prod db".to_owned())],
            }
        );
        assert_eq!(
            sessions_manager_search_action(""),
            ShellAction::HostUiCall {
                method: "update_session_search",
                args: vec![HostArg::Str(String::new())],
            }
        );
        assert_eq!(
            sessions_manager_connect_all_action(),
            ShellAction::HostUiCall {
                method: "connect_all_saved_sessions",
                args: vec![],
            }
        );
        // Existing Host methods; no new protocol surface for row actions.
        assert_eq!(
            sessions_manager_select_action("saved-one"),
            ShellAction::SelectSavedSession {
                id: "saved-one".to_owned()
            }
        );
        assert_eq!(
            sessions_manager_activate_action("saved-one"),
            ShellAction::OpenSavedSession {
                id: "saved-one".to_owned()
            }
        );
        assert_eq!(
            sessions_manager_toggle_action("folder-prod"),
            ShellAction::ToggleFolder {
                id: "folder-prod".to_owned()
            }
        );
        // The row actions reuse the existing action→Host-call mapping (the
        // search / Connect All `HostUiCall`s are built directly above).
        let calls: Vec<(&'static str, Vec<String>)> = [
            sessions_manager_select_action("saved-one"),
            sessions_manager_activate_action("saved-one"),
            sessions_manager_toggle_action("folder-prod"),
        ]
        .iter()
        .map(|action| {
            let call = action.suggested_host_call().expect("host call");
            (call.method, call.args)
        })
        .collect();
        assert_eq!(
            calls,
            vec![
                ("select_saved_session_by_id", vec!["saved-one".to_owned()]),
                (
                    "activate_saved_session_tree_node",
                    vec!["saved-one".to_owned()]
                ),
                ("toggle_saved_folder", vec!["folder-prod".to_owned()]),
            ]
        );
    }

    // ---- local state: open / close / echo guard -------------------------------

    #[test]
    fn open_seeded_closes_and_resets_pending_state() {
        let tree = sample_tree();
        let mut state = SessionsManagerState::default();
        assert!(!state.open);
        state.open_seeded("prod", &tree);
        assert!(state.open);
        assert_eq!(state.query, "prod");
        assert_eq!(state.cursor, Some(3));
        assert_eq!(state.focus, SessionsManagerFocus::Search);
        assert!(!state.is_query_pending());
        assert!(!state.connect_all_pending());

        state.focus = SessionsManagerFocus::List;
        state.begin_submit("prod x");
        state.begin_connect_all(1, "old", "old status", Instant::now());
        state.notice = Some("stale".to_owned());
        state.close();
        assert!(!state.open);
        assert!(!state.is_query_pending());
        assert!(!state.connect_all_pending());
        assert_eq!(state.notice, None);

        // A fresh open re-seeds from the Host query again.
        state.open_seeded("", &tree);
        assert_eq!(state.query, "");
        assert!(state.open);
    }

    #[test]
    fn query_echo_guard_never_rolls_back_typed_text() {
        let tree = sample_tree();
        let view = SessionsManagerView::default();
        let now = Instant::now();
        let mut state = SessionsManagerState::default();
        state.open_seeded("", &tree);

        // Type "p": local buffer updates immediately, commit recorded.
        assert!(sessions_manager_append_text(&mut state.query, "p"));
        state.begin_submit("p");
        assert!(state.is_query_pending());
        assert_eq!(state.pending_query(), Some("p"));

        // A stale echo for the previous empty query must not roll back "p".
        state.sync(&view, "", "status", &tree, now);
        assert_eq!(state.query, "p");
        assert!(state.is_query_pending());

        // Type "r" before the echo arrives: pending is now "pr".
        assert!(sessions_manager_append_text(&mut state.query, "r"));
        state.begin_submit("pr");
        state.sync(&view, "p", "status", &tree, now);
        assert_eq!(state.query, "pr");
        assert!(state.is_query_pending());

        // The exact echo settles the commit; the Host's filtered tree wins.
        let filtered = vec![tree_row("session", 1, "Prod", "saved-one", true)];
        state.sync(&view, "pr", "status", &filtered, now);
        assert!(!state.is_query_pending());
        assert_eq!(state.query, "pr");
        assert_eq!(state.cursor, Some(0));
    }

    #[test]
    fn host_initiated_query_change_is_adopted_when_no_commit_is_pending() {
        let tree = sample_tree();
        let view = SessionsManagerView::default();
        let now = Instant::now();
        let mut state = SessionsManagerState::default();
        state.open_seeded("prod", &tree);

        // No pending commit: a Host query change (e.g. cleared elsewhere) is adopted.
        state.sync(&view, "", "status", &tree, now);
        assert_eq!(state.query, "");
        assert_eq!(state.cursor, Some(3));
        // Host echo of the same value leaves the local buffer alone.
        state.query = "typed".to_owned();
        state.sync(&view, "", "status", &tree, now);
        assert_eq!(state.query, "typed");
    }

    #[test]
    fn cursor_clamps_when_the_visible_tree_shrinks() {
        let tree = sample_tree();
        let view = SessionsManagerView::default();
        let now = Instant::now();
        let mut state = SessionsManagerState::default();
        state.open_seeded("", &tree);
        state.cursor = Some(4);
        state.sync(&view, "", "status", &tree[..2], now);
        assert_eq!(state.cursor, Some(1));
        state.sync(&view, "", "status", &[], now);
        assert_eq!(state.cursor, None);
    }

    // ---- connect-all pending guard -------------------------------------------

    #[test]
    fn connect_all_pending_resolves_on_a_new_host_summary_or_status() {
        let tree = sample_tree();
        let now = Instant::now();
        let mut state = SessionsManagerState::default();
        state.open_seeded("", &tree);
        state.begin_connect_all(7, "before", "old status", now);
        assert!(state.connect_all_pending());

        // Intermediate projection that didn't process the call yet: still pending.
        let view = view_with_status();
        state.sync(
            &view,
            "",
            "old status",
            &tree,
            now + Duration::from_millis(500),
        );
        assert!(state.connect_all_pending());
        assert_eq!(state.notice, None);

        // Host summary changed: the batch was processed, clear pending.
        state.sync(
            &view,
            "",
            "Connect All (all saved sessions): 1 connected, 1 connecting, 0 failed, 0 needs authentication, 0 disconnected, 1 not connected of 2 saved session(s).",
            &tree,
            now + Duration::from_millis(800),
        );
        assert!(!state.connect_all_pending());
        assert_eq!(state.notice, None);
    }

    #[test]
    fn connect_all_pending_times_out_with_an_honest_notice() {
        let tree = sample_tree();
        let now = Instant::now();
        let mut state = SessionsManagerState::default();
        state.open_seeded("", &tree);
        state.begin_connect_all(7, "before", "old status", now);
        let view = view_with_status();

        // Still pending just before the timeout.
        state.sync(
            &view,
            "",
            "old status",
            &tree,
            now + CONNECT_ALL_TIMEOUT - Duration::from_millis(1),
        );
        assert!(state.connect_all_pending());
        assert_eq!(state.notice, None);

        // At the timeout the pending guard clears and a localized notice shows.
        state.sync(&view, "", "old status", &tree, now + CONNECT_ALL_TIMEOUT);
        assert!(!state.connect_all_pending());
        assert_eq!(
            state.notice.as_deref(),
            Some("全部连接未完成，请重试。"),
            "timeout notice must be the localized honest message"
        );

        // A successful dispatch clears the stale timeout notice.
        state.begin_connect_all(7, "before", "old status", now + CONNECT_ALL_TIMEOUT);
        assert_eq!(state.notice, None);
    }

    #[test]
    fn connect_all_pending_resolves_when_only_the_host_sequence_advances() {
        // A repeated batch can yield the exact same summary + status text
        // (e.g. all sessions already open and connected). The Host's monotonic batch counter
        // still advances, so the guard resolves without a false timeout notice.
        let repeated = "Connect All (all saved sessions): 3 connected, 0 connecting, 0 failed, 0 needs authentication, 0 disconnected, 0 not connected of 3 saved session(s).";
        let tree = sample_tree();
        let now = Instant::now();
        let mut state = SessionsManagerState::default();
        state.open_seeded("", &tree);
        let mut view = view_with_status();
        view.connect_all_summary_text = repeated.to_owned();
        view.connect_all_sequence = 7;
        state.begin_connect_all(7, repeated, repeated, now);

        // Same sequence/text projection (the batch has not been processed yet).
        state.sync(&view, "", repeated, &tree, now + Duration::from_millis(300));
        assert!(state.connect_all_pending());

        // Sequence advanced even though text is identical: resolved, no notice.
        view.connect_all_sequence = 8;
        state.sync(&view, "", repeated, &tree, now + Duration::from_millis(600));
        assert!(!state.connect_all_pending());
        assert_eq!(state.notice, None);
    }

    // ---- Stage D / S6: session parity actions ------------------------------

    #[test]
    fn session_parity_actions_map_to_exact_existing_host_methods() {
        // Edit / Duplicate / Delete / Open SFTP reuse the existing Host
        // `*_selected_saved_session*` methods with no arguments (same calls the
        // Slint Sessions Manager made); no protocol surface is invented.
        for (action, method) in [
            (
                sessions_manager_edit_action(),
                "load_selected_saved_session_into_editor",
            ),
            (
                sessions_manager_duplicate_action(),
                "duplicate_selected_saved_session",
            ),
            (
                sessions_manager_delete_action(),
                "delete_selected_saved_session",
            ),
            (
                sessions_manager_open_sftp_action(),
                "open_selected_saved_session_sftp",
            ),
        ] {
            assert_eq!(
                action,
                ShellAction::HostUiCall {
                    method,
                    args: vec![],
                }
            );
            // `HostUiCall` carries its explicit method + JSON args directly
            // (the binary's `host_call_for_action` sends them verbatim); it is
            // intentionally not double-mapped through `suggested_host_call`.
            assert_eq!(action.suggested_host_call(), None);
        }
    }

    #[test]
    fn session_action_targets_only_the_host_selected_session_row() {
        let tree = sample_tree();
        assert_eq!(
            selected_session_row(&tree),
            Some((3, "saved-prod-db".to_owned(), "Prod DB".to_owned()))
        );
        assert!(can_run_session_action(&tree, false));
        // An in-flight action disables the whole action row.
        assert!(!can_run_session_action(&tree, true));

        // A selected folder is never a session-action target, even when the
        // local cursor sits on a session row.
        let mut folder_selected = tree.clone();
        for row in &mut folder_selected {
            row.selected = row.id == "folder-prod";
        }
        assert_eq!(selected_session_row(&folder_selected), None);
        assert!(!can_run_session_action(&folder_selected, false));

        // A session row under the cursor but not echoed as selected by the
        // Host is not a target either (the Host calls act on its selection).
        let mut unselected = tree.clone();
        for row in &mut unselected {
            row.selected = false;
        }
        assert_eq!(selected_session_row(&unselected), None);
        assert!(!can_run_session_action(&unselected, false));

        // Empty label falls back to the profile id for the confirmation copy.
        let mut unlabeled = tree.clone();
        for row in &mut unlabeled {
            if row.id == "saved-prod-db" {
                row.label.clear();
            }
        }
        assert_eq!(
            selected_session_row(&unlabeled),
            Some((3, "saved-prod-db".to_owned(), "saved-prod-db".to_owned()))
        );
        assert_eq!(selected_session_row(&[]), None);
    }

    #[test]
    fn session_tree_signature_detects_rows_selection_and_order_changes() {
        let tree = sample_tree();
        let base = session_tree_signature(&tree);
        assert_eq!(session_tree_signature(&tree.clone()), base);

        // Duplicate: a new copy row appears and the selection moves to it.
        let mut duplicated = tree.clone();
        for row in &mut duplicated {
            row.selected = false;
        }
        let mut copy = tree_row("session", 2, "Prod DB Copy", "saved-prod-db-copy", true);
        copy.detail = "db.example.test".to_owned();
        duplicated.insert(4, copy);
        assert_ne!(session_tree_signature(&duplicated), base);

        // Delete: the selected row disappears and the Host moves selection.
        let mut deleted = tree.clone();
        deleted.retain(|row| row.id != "saved-prod-db");
        for row in &mut deleted {
            row.selected = row.id == "saved-one";
        }
        assert_ne!(session_tree_signature(&deleted), base);

        // Selection-only change (e.g. a Host refresh) also changes the signature.
        let mut reselected = tree.clone();
        for row in &mut reselected {
            row.selected = row.id == "saved-one";
        }
        assert_ne!(session_tree_signature(&reselected), base);
    }

    #[test]
    fn delete_confirmation_is_local_and_pending_resolves_on_host_answer() {
        let tree = sample_tree();
        let now = Instant::now();
        let mut state = SessionsManagerState::default();
        state.open_seeded("", &tree);

        // Requesting delete opens a local confirmation only: nothing is
        // in flight, so no Host call can be dispatched yet.
        state.request_delete("saved-prod-db", "Prod DB");
        assert_eq!(
            state.confirm_delete,
            Some(ConfirmDeleteSession {
                session_id: "saved-prod-db".to_owned(),
                label: "Prod DB".to_owned(),
            })
        );
        assert!(!state.action_pending());
        assert!(!state.delete_in_flight());

        // Cancel returns to the manager without any pending state.
        state.cancel_delete();
        assert_eq!(state.confirm_delete, None);
        assert!(!state.action_pending());

        // Explicit red-button path: pending Delete keeps the card up as
        // "Deleting…" and Esc cannot recall it while in flight.
        state.request_delete("saved-prod-db", "Prod DB");
        state.begin_action(SessionActionKind::Delete, &tree, "old status", now);
        assert!(state.action_pending());
        assert_eq!(state.pending_action_kind(), Some(SessionActionKind::Delete));
        assert!(state.delete_in_flight());
        state.cancel_delete();
        assert!(state.confirm_delete.is_some(), "in-flight delete stays up");

        // A projection that has not processed the call yet keeps it pending.
        let view = SessionsManagerView::default();
        state.sync(
            &view,
            "",
            "old status",
            &tree,
            now + Duration::from_millis(500),
        );
        assert!(state.action_pending());
        assert!(state.delete_in_flight());
        assert_eq!(state.notice, None);

        // The Host answer (tree shrinks, selection moves, status changes)
        // clears both the pending guard and the confirmation card.
        let mut deleted = tree.clone();
        deleted.retain(|row| row.id != "saved-prod-db");
        for row in &mut deleted {
            row.selected = row.id == "saved-one";
        }
        state.sync(
            &view,
            "",
            "Deleted saved session `saved-prod-db` from the sessions/ directory.",
            &deleted,
            now + Duration::from_millis(800),
        );
        assert!(!state.action_pending());
        assert_eq!(state.confirm_delete, None);
        assert_eq!(state.notice, None);
    }

    #[test]
    fn delete_pending_times_out_with_an_honest_notice() {
        let tree = sample_tree();
        let now = Instant::now();
        let view = SessionsManagerView::default();
        let mut state = SessionsManagerState::default();
        state.open_seeded("", &tree);
        state.request_delete("saved-prod-db", "Prod DB");
        state.begin_action(SessionActionKind::Delete, &tree, "old status", now);

        state.sync(
            &view,
            "",
            "old status",
            &tree,
            now + SESSION_ACTION_TIMEOUT - Duration::from_millis(1),
        );
        assert!(state.action_pending());
        assert!(state.delete_in_flight());

        state.sync(&view, "", "old status", &tree, now + SESSION_ACTION_TIMEOUT);
        assert!(!state.action_pending());
        assert_eq!(state.confirm_delete, None);
        assert_eq!(
            state.notice.as_deref(),
            Some("操作未完成，请重试。"),
            "timeout notice must be the localized honest message"
        );
    }

    #[test]
    fn duplicate_pending_resolves_on_the_new_copy_or_status_change() {
        let tree = sample_tree();
        let now = Instant::now();
        let view = SessionsManagerView::default();
        let mut state = SessionsManagerState::default();
        state.open_seeded("", &tree);

        state.begin_action(SessionActionKind::Duplicate, &tree, "before", now);
        assert!(state.action_pending());
        assert_eq!(
            state.pending_action_kind(),
            Some(SessionActionKind::Duplicate)
        );
        assert!(!state.delete_in_flight());
        assert_eq!(state.confirm_delete, None);

        // Unchanged projection: still waiting.
        state.sync(&view, "", "before", &tree, now + Duration::from_millis(200));
        assert!(state.action_pending());

        // The Host selected the newly created copy (new tree row): resolve.
        let mut duplicated = tree.clone();
        for row in &mut duplicated {
            row.selected = false;
        }
        duplicated.insert(
            4,
            tree_row("session", 2, "Prod DB Copy", "saved-prod-db-copy", true),
        );
        state.sync(
            &view,
            "",
            "before",
            &duplicated,
            now + Duration::from_millis(400),
        );
        assert!(!state.action_pending());
        assert_eq!(state.notice, None);

        // A Host status-only answer (e.g. an honest duplicate failure) also
        // resolves the pending guard instead of timing out.
        state.begin_action(SessionActionKind::Duplicate, &tree, "before", now);
        state.sync(
            &view,
            "",
            "Failed to duplicate: disk full",
            &tree,
            now + Duration::from_millis(600),
        );
        assert!(!state.action_pending());
        assert_eq!(state.notice, None);
    }

    #[test]
    fn stale_delete_confirmation_is_cancelled_and_reported_honestly() {
        let tree = sample_tree();
        let mut state = SessionsManagerState::default();
        state.open_seeded("", &tree);
        state.request_delete("saved-prod-db", "Prod DB");
        // The selection moved elsewhere while the confirmation was up.
        let mut moved = tree.clone();
        for row in &mut moved {
            row.selected = row.id == "saved-one";
        }
        assert_ne!(
            selected_session_row(&moved).map(|(_, id, _)| id),
            state.confirm_delete.as_ref().map(|c| c.session_id.clone())
        );
        // The mismatch branch is what `sessions_manager_confirm_delete` checks;
        // its local effects are the same as cancel + this notice.
        state.cancel_delete();
        state.notice =
            Some(manager_tr("The selected session changed. Delete cancelled.").to_owned());
        assert_eq!(state.confirm_delete, None);
        assert_eq!(
            state.notice.as_deref(),
            Some("所选会话已变更，删除已取消。")
        );
    }

    #[test]
    fn new_parity_copy_is_localized_in_chinese() {
        assert_eq!(
            manager_tr("Select a saved session to edit, duplicate, delete or open SFTP."),
            "请选择一个已保存会话以编辑、复制、删除或打开 SFTP。"
        );
        assert_eq!(manager_tr("Selected:"), "已选：");
        assert_eq!(manager_tr("Deleting…"), "正在删除…");
        assert_eq!(manager_tr("Working…"), "处理中…");
        assert_eq!(
            manager_tr("Delete saved session `{0}`? This cannot be undone.")
                .replace("{0}", "Prod DB"),
            "删除已保存会话 `Prod DB`？此操作无法撤销。"
        );
        assert_eq!(
            manager_tr("The selected session changed. Delete cancelled."),
            "所选会话已变更，删除已取消。"
        );
        // Folder-row count badge: dynamic copy is localized per catalog
        // language (the row `detail` comes from the Host), never hardcoded in
        // en-US.
        assert_eq!(sessions_count_badge("3"), "3 个会话");
        crate::view::i18n::set_active_language(crate::view::language::Language::EnUs);
        assert_eq!(sessions_count_badge("3"), "3 sessions");
        assert_eq!(manager_tr("Deleting…"), "Deleting…");
        assert_eq!(
            manager_tr("Select a saved session to edit, duplicate, delete or open SFTP."),
            "Select a saved session to edit, duplicate, delete or open SFTP."
        );
        crate::view::i18n::set_active_language(crate::view::language::Language::ZhCn);
        assert_eq!(sessions_count_badge("3"), "3 个会话");
    }

    // ---- Stage E / E6: inline rename + blank-click selection parity --------

    #[test]
    fn rename_targets_cursor_or_selected_session_and_non_root_folder() {
        let tree = sample_tree();
        // No cursor: the Host-selected session row.
        assert_eq!(
            renameable_row(&tree, None),
            Some(("saved-prod-db".to_owned(), "Prod DB".to_owned()))
        );
        // Cursor on a session row wins over the Host selection.
        assert_eq!(
            renameable_row(&tree, Some(1)),
            Some(("saved-one".to_owned(), "One".to_owned()))
        );
        // A non-root folder can be renamed (Slint tree rename rule).
        assert_eq!(
            renameable_row(&tree, Some(2)),
            Some(("folder-prod".to_owned(), "Prod".to_owned()))
        );
        // The built-in root folder cannot: falls back to the selected session.
        assert_eq!(
            renameable_row(&tree, Some(0)),
            Some(("saved-prod-db".to_owned(), "Prod DB".to_owned()))
        );
        // No selection and only the root folder: no rename target.
        let root_only = vec![tree_row(
            "folder",
            0,
            "Saved Sessions",
            "saved-sessions",
            false,
        )];
        assert_eq!(renameable_row(&root_only, Some(0)), None);
        assert_eq!(renameable_row(&[], None), None);
        // Empty label falls back to the opaque id (never an empty draft).
        let blank = vec![tree_row("session", 0, "  ", "saved-blank", true)];
        assert_eq!(
            renameable_row(&blank, None),
            Some(("saved-blank".to_owned(), "saved-blank".to_owned()))
        );
    }

    #[test]
    fn inline_rename_state_is_local_and_resolved_by_host_answer_or_timeout() {
        let tree = sample_tree();
        let view = view_with_status();
        let mut state = SessionsManagerState::default();
        state.open_seeded("", &tree);
        assert!(state.rename.is_none());
        state.rename = Some(InlineRename {
            id: "saved-prod-db".to_owned(),
            label: "Prod DB".to_owned(),
            text: "Prod DB 2".to_owned(),
            caret: Caret::at(9),
        });

        // Host answer (tree label changes) clears both the pending guard and
        // the local draft; the new name only comes from the Host projection.
        let now = Instant::now();
        state.begin_action(SessionActionKind::Rename, &tree, "before", now);
        assert_eq!(state.pending_action_kind(), Some(SessionActionKind::Rename));
        let mut answered_tree = tree.clone();
        answered_tree[3].label = "Prod DB 2".to_owned();
        state.sync(&view, "", "after", &answered_tree, now);
        assert!(!state.action_pending());
        assert!(state.rename.is_none());
        assert!(state.notice.is_none());

        // Timeout: the draft is dropped with an honest notice, never applied.
        state.open_seeded("", &tree);
        state.rename = Some(InlineRename {
            id: "saved-one".to_owned(),
            label: "One".to_owned(),
            text: "Renamed".to_owned(),
            caret: Caret::at(7),
        });
        let sent = Instant::now();
        state.begin_action(SessionActionKind::Rename, &tree, "before", sent);
        state.sync(
            &view,
            "",
            "before",
            &tree,
            sent + SESSION_ACTION_TIMEOUT + Duration::from_millis(1),
        );
        assert!(!state.action_pending());
        assert!(state.rename.is_none());
        assert_eq!(
            state.notice.as_deref(),
            Some(manager_tr(SESSION_ACTION_TIMEOUT_MESSAGE))
        );
    }

    #[test]
    fn rename_and_clear_selection_map_to_exact_existing_host_methods() {
        let call =
            |method: &'static str, args: Vec<HostArg>| ShellAction::HostUiCall { method, args };
        assert_eq!(
            sessions_manager_rename_action("saved-prod-db", "Prod DB 2"),
            call(
                "rename_saved_session",
                vec![
                    HostArg::Str("saved-prod-db".to_owned()),
                    HostArg::Str("Prod DB 2".to_owned()),
                ]
            )
        );
        assert_eq!(
            sessions_manager_clear_selection_action(),
            call("clear_saved_selection", vec![])
        );
        // The view never invents a different rename protocol: the only rename
        // method it emits is `rename_saved_session` (sessions and folders are
        // resolved by the Host).
        match sessions_manager_rename_action("folder-prod", "Production") {
            ShellAction::HostUiCall { method, .. } => assert_eq!(method, "rename_saved_session"),
            other => panic!("unexpected rename action: {other:?}"),
        }
    }

    #[test]
    fn rename_copy_is_localized_in_chinese_and_english() {
        crate::view::i18n::set_active_language(crate::view::language::Language::ZhCn);
        for en in [
            "Select a saved session or folder to rename.",
            "A name is required.",
            "Renaming…",
            "Rename",
            "Rename this saved session or folder (F2).",
            "Select a saved session to edit, rename, duplicate, delete or open SFTP.",
        ] {
            assert_ne!(manager_tr(en), en, "missing zh-CN translation for `{en}`");
        }
        crate::view::i18n::set_active_language(crate::view::language::Language::EnUs);
        assert_eq!(manager_tr("Rename"), "Rename");
        assert_eq!(manager_tr("A name is required."), "A name is required.");
        crate::view::i18n::set_active_language(crate::view::language::Language::ZhCn);
    }
}

/// Stage E / E10b: shared single-line [`text_edit`] caret / selection model in
/// the Sessions Manager search buffer and inline-rename draft.
#[cfg(test)]
mod text_edit_model_tests {
    use super::tests::sample_tree;
    use super::*;

    fn empty_manager_view() -> SessionsManagerView {
        SessionsManagerView {
            saved_session_count: 0,
            status_rows: Vec::new(),
            connect_all_summary_text: String::new(),
            connect_all_sequence: 0,
        }
    }

    #[test]
    fn search_caret_inserts_at_caret_replaces_selection_and_cuts_to_clipboard() {
        let mut state = SessionsManagerState::default();
        state.open_seeded("ops", &[]);
        assert_eq!(state.query_caret, Caret::at(3), "seeded caret at the end");
        assert!(text_edit::move_caret(
            &state.query,
            &mut state.query_caret,
            Motion::Home,
            false
        ));
        assert!(sessions_manager_insert_text(
            &mut state.query,
            &mut state.query_caret,
            "prod "
        ));
        assert_eq!(state.query, "prod ops");
        assert_eq!(state.query_caret, Caret::at(5));
        // Shift+End selects "ops"; Ctrl+X cuts it out; paste re-inserts at caret.
        assert!(text_edit::move_caret(
            &state.query,
            &mut state.query_caret,
            Motion::End,
            true
        ));
        assert_eq!(state.query_caret.selection(&state.query), Some("ops"));
        let cut = text_edit::cut(&mut state.query, &mut state.query_caret).expect("cut");
        assert_eq!(cut, "ops");
        assert_eq!(state.query, "prod ");
        assert_eq!(state.query_caret, Caret::at(5));
        assert!(sessions_manager_insert_text(
            &mut state.query,
            &mut state.query_caret,
            &cut
        ));
        assert_eq!(state.query, "prod ops");
        assert_eq!(state.query_caret, Caret::at(8));
        // Ctrl+A then Backspace clears the selection in one edit.
        assert!(text_edit::select_all(&state.query, &mut state.query_caret));
        assert!(sessions_manager_backspace_at(
            &mut state.query,
            &mut state.query_caret
        ));
        assert_eq!(state.query, "");
        assert!(!sessions_manager_insert_text(
            &mut state.query,
            &mut state.query_caret,
            "\r\n\t"
        ));
        assert_eq!(state.query, "");
    }

    #[test]
    fn search_and_rename_have_independent_carets_and_host_adoption_ends_the_caret() {
        let view = empty_manager_view();
        let now = Instant::now();
        let mut state = SessionsManagerState::default();
        state.open_seeded("old", &[]);
        state.rename = Some(InlineRename {
            id: "saved-one".to_owned(),
            label: "One".to_owned(),
            text: "One".to_owned(),
            caret: Caret::at(3),
        });
        // Inline rename uses the same model: Home, insert "Two " at the head,
        // Delete + Shift selection + cut.
        {
            let rename = state.rename.as_mut().unwrap();
            assert!(text_edit::move_caret(
                &rename.text,
                &mut rename.caret,
                Motion::Home,
                false
            ));
            assert!(text_edit::insert(
                &mut rename.text,
                &mut rename.caret,
                "Two "
            ));
            assert_eq!(rename.text, "Two One");
            assert_eq!(rename.caret, Caret::at(4));
            assert!(text_edit::move_caret(
                &rename.text,
                &mut rename.caret,
                Motion::WordLeft,
                true
            ));
            assert_eq!(rename.caret.selection(&rename.text), Some("Two "));
            assert!(text_edit::delete(&mut rename.text, &mut rename.caret));
            assert_eq!(rename.text, "One");
            assert_eq!(rename.caret, Caret::at(0));
        }
        // The search buffer is untouched, and a Host-initiated query change is
        // adopted with the caret at the end of the new value.
        assert_eq!(state.query, "old");
        state.sync(&view, "new-search", "", &[], now);
        assert_eq!(state.query, "new-search");
        assert_eq!(state.query_caret, Caret::at(10));
        assert!(state.rename.is_some(), "search sync keeps the local draft");
    }

    fn all_stops_scope() -> SessionsManagerTabScope {
        SessionsManagerTabScope {
            clear_search: true,
            list: true,
            connect: true,
            connect_all: true,
        }
    }

    #[test]
    fn tab_order_covers_every_visual_stop_and_wraps() {
        let scope = all_stops_scope();
        assert_eq!(
            sessions_manager_tab_stops(scope),
            SESSIONS_MANAGER_TAB_ORDER.to_vec()
        );
        let mut focus = SessionsManagerFocus::Search;
        for expected in &SESSIONS_MANAGER_TAB_ORDER[1..] {
            focus = sessions_manager_tab_step(focus, true, scope);
            assert_eq!(focus, *expected);
        }
        assert_eq!(
            sessions_manager_tab_step(focus, true, scope),
            SessionsManagerFocus::Search
        );
        assert_eq!(
            sessions_manager_tab_step(SessionsManagerFocus::Search, false, scope),
            SessionsManagerFocus::ConnectAll
        );
    }

    #[test]
    fn tab_order_skips_disabled_and_hidden_stops() {
        // No query, empty list: search + the two create icon buttons + Close.
        let scope = SessionsManagerTabScope::default();
        assert_eq!(
            sessions_manager_tab_stops(scope),
            vec![
                SessionsManagerFocus::Search,
                SessionsManagerFocus::NewSession,
                SessionsManagerFocus::NewFolder,
                SessionsManagerFocus::Close,
            ]
        );
        // From New Folder, forward skips disabled List / Connect / Connect All
        // and lands on Close; backward from Search wraps to Close.
        assert_eq!(
            sessions_manager_tab_step(SessionsManagerFocus::NewFolder, true, scope),
            SessionsManagerFocus::Close
        );
        assert_eq!(
            sessions_manager_tab_step(SessionsManagerFocus::Search, false, scope),
            SessionsManagerFocus::Close
        );
        // With a non-empty list + a cursor target, List and Connect appear in
        // visual order; Connect All stays skipped while disabled.
        let partial = SessionsManagerTabScope {
            clear_search: true,
            list: true,
            connect: true,
            connect_all: false,
        };
        assert_eq!(
            sessions_manager_tab_stops(partial),
            vec![
                SessionsManagerFocus::Search,
                SessionsManagerFocus::ClearSearch,
                SessionsManagerFocus::NewSession,
                SessionsManagerFocus::NewFolder,
                SessionsManagerFocus::List,
                SessionsManagerFocus::Connect,
                SessionsManagerFocus::Close,
            ]
        );
        assert_eq!(
            sessions_manager_tab_step(SessionsManagerFocus::NewFolder, true, partial),
            SessionsManagerFocus::List
        );
        assert_eq!(
            sessions_manager_tab_step(SessionsManagerFocus::Connect, true, partial),
            SessionsManagerFocus::Close
        );
        assert_eq!(
            sessions_manager_tab_step(SessionsManagerFocus::ClearSearch, false, partial),
            SessionsManagerFocus::Search
        );
    }

    #[test]
    fn row_menu_state_is_local_and_cleared_by_actions_close_and_stale_projection() {
        let tree = sample_tree();
        let view = SessionsManagerView::default();
        let now = Instant::now();
        let mut state = SessionsManagerState::default();
        assert!(state.row_menu.is_none());
        state.open_seeded("", &tree);
        assert!(state.row_menu.is_none());

        let session_menu = SessionsManagerRowMenu {
            kind: SessionsManagerRowMenuKind::Session {
                id: "saved-prod-db".to_owned(),
                label: "Prod DB".to_owned(),
            },
            anchor_x: 120,
            anchor_y: 240,
            viewport_width: 1000,
            viewport_height: 700,
        };
        state.row_menu = Some(session_menu.clone());
        // A projection that still contains the target keeps the menu open.
        state.sync(&view, "", "status", &tree, now);
        assert_eq!(state.row_menu.as_ref(), Some(&session_menu));

        // The target row disappears (Host refresh / delete answer): drop it.
        let mut shrunk = tree.clone();
        shrunk.retain(|row| row.id != "saved-prod-db");
        state.sync(&view, "", "status", &shrunk, now);
        assert!(state.row_menu.is_none());

        // Folder and blank menus are local state only; opening a Host
        // confirmation or starting a pending action closes the menu.
        state.row_menu = Some(SessionsManagerRowMenu {
            kind: SessionsManagerRowMenuKind::Folder {
                id: "folder-prod".to_owned(),
                label: "Prod".to_owned(),
            },
            anchor_x: 10,
            anchor_y: 20,
            viewport_width: 1000,
            viewport_height: 700,
        });
        state.request_delete("saved-prod-db", "Prod DB");
        assert!(state.row_menu.is_none());
        state.cancel_delete();

        state.row_menu = Some(SessionsManagerRowMenu {
            kind: SessionsManagerRowMenuKind::Blank,
            anchor_x: 0,
            anchor_y: 0,
            viewport_width: 1000,
            viewport_height: 700,
        });
        state.begin_action(SessionActionKind::Duplicate, &tree, "status", now);
        assert!(state.row_menu.is_none());
        state.pending_action = None;

        state.row_menu = Some(SessionsManagerRowMenu {
            kind: SessionsManagerRowMenuKind::Blank,
            anchor_x: 0,
            anchor_y: 0,
            viewport_width: 1000,
            viewport_height: 700,
        });
        state.close();
        assert!(state.row_menu.is_none());

        state.open_seeded("", &tree);
        state.row_menu = Some(session_menu);
        state.open_seeded("", &tree);
        assert!(state.row_menu.is_none(), "a fresh open clears the menu");
    }

    #[test]
    fn row_menu_close_keeps_a_ghost_snapshot_for_the_opacity_fade_out() {
        let mut state = SessionsManagerState::default();
        state.open_seeded("", &sample_tree());
        assert_eq!(state.row_menu_closing_serial(), None);

        let menu = SessionsManagerRowMenu {
            kind: SessionsManagerRowMenuKind::Blank,
            anchor_x: 12,
            anchor_y: 34,
            viewport_width: 1000,
            viewport_height: 700,
        };
        state.open_row_menu(menu.clone());
        assert_eq!(state.row_menu.as_ref(), Some(&menu));
        assert!(state.row_menu_closing.is_none());

        state.close_row_menu();
        assert!(state.row_menu.is_none(), "the logical menu is closed");
        assert_eq!(state.row_menu_closing.as_ref(), Some(&menu));
        let serial = state.row_menu_closing_serial().expect("close serial");
        // Closing an already closed menu does not restart the fade.
        state.close_row_menu();
        assert_eq!(state.row_menu_closing_serial(), Some(serial));

        // Replacing an open menu keeps the old one as the fade-out ghost and
        // gets a fresh serial for the new fade.
        state.open_row_menu(menu.clone());
        let other = SessionsManagerRowMenu {
            kind: SessionsManagerRowMenuKind::Blank,
            anchor_x: 90,
            anchor_y: 90,
            viewport_width: 1000,
            viewport_height: 700,
        };
        state.open_row_menu(other.clone());
        assert_eq!(state.row_menu.as_ref(), Some(&other));
        assert_eq!(state.row_menu_closing.as_ref(), Some(&menu));
        assert!(state.row_menu_closing_serial().expect("new serial") > serial);

        // Deadline reached / reduce_motion / fresh open drops the ghost.
        state.clear_row_menu_closing();
        assert!(state.row_menu_closing.is_none());
        assert_eq!(state.row_menu_closing_serial(), None);
        state.close_row_menu();
        assert!(state.row_menu_closing.is_some());
        state.open_seeded("", &sample_tree());
        assert!(state.row_menu_closing.is_none());
    }

    #[test]
    fn short_empty_state_hint_and_menu_copy_are_localized() {
        crate::view::i18n::set_active_language(crate::view::language::Language::ZhCn);
        for en in [
            "No saved sessions yet.",
            "↑/↓ select · Enter connect · Esc close",
            "Connect",
            "Open in New Tab",
            "Edit Session",
            "Rename",
            "Rename...",
            "Duplicate",
            "Open SFTP",
            "Delete...",
            "New Session Here",
            "New Folder...",
            "Edit Folder Defaults…",
            "New Session",
            "New Folder",
            "Expand All",
            "Collapse All",
            "Refresh",
        ] {
            assert_ne!(manager_tr(en), en, "missing zh-CN copy for `{en}`");
        }
        assert_eq!(manager_tr("No saved sessions yet."), "还没有保存的会话。");
        assert_eq!(
            manager_tr("↑/↓ select · Enter connect · Esc close"),
            "↑/↓ 选择 · Enter 连接 · Esc 关闭"
        );
        crate::view::i18n::set_active_language(crate::view::language::Language::EnUs);
        assert_eq!(
            manager_tr("No saved sessions yet."),
            "No saved sessions yet."
        );
        assert_eq!(manager_tr("Connect"), "Connect");
        crate::view::i18n::set_active_language(crate::view::language::Language::ZhCn);
    }

    #[test]
    fn folder_delete_confirmation_is_local_and_pending_resolves_on_host_answer() {
        let tree = sample_tree();
        let now = Instant::now();
        let mut state = SessionsManagerState::default();
        state.open_seeded("", &tree);

        // Requesting folder delete opens a local confirmation only: nothing is
        // in flight, so no Host call can be dispatched yet.
        state.request_delete_folder("folder-prod", "Prod");
        assert_eq!(
            state.confirm_delete_folder,
            Some(ConfirmDeleteFolder {
                folder_id: "folder-prod".to_owned(),
                label: "Prod".to_owned(),
            })
        );
        assert!(!state.action_pending());
        assert!(!state.folder_delete_in_flight());
        assert_eq!(state.delete_focus, DeleteConfirmFocus::Cancel);

        // Cancel keeps the folder without any pending state.
        state.cancel_delete_folder();
        assert_eq!(state.confirm_delete_folder, None);

        // Explicit red-button path: an in-flight folder delete keeps the card
        // up and Esc / Cancel cannot recall it.
        state.request_delete_folder("folder-prod", "Prod");
        state.begin_action(SessionActionKind::DeleteFolder, &tree, "old status", now);
        assert!(state.action_pending());
        assert_eq!(
            state.pending_action_kind(),
            Some(SessionActionKind::DeleteFolder)
        );
        assert!(state.folder_delete_in_flight());
        state.cancel_delete_folder();
        assert!(state.confirm_delete_folder.is_some());

        // Unchanged projection: still waiting.
        let view = SessionsManagerView::default();
        state.sync(
            &view,
            "",
            "old status",
            &tree,
            now + Duration::from_millis(200),
        );
        assert!(state.folder_delete_in_flight());

        // Host answer (the folder and its rows disappear) clears both the
        // pending guard and the confirmation card; nothing was patched locally.
        let mut deleted = tree.clone();
        deleted.retain(|row| row.id != "folder-prod");
        state.sync(
            &view,
            "",
            "old status",
            &deleted,
            now + Duration::from_millis(300),
        );
        assert!(!state.action_pending());
        assert_eq!(state.confirm_delete_folder, None);
        assert_eq!(state.notice, None);

        // Timeout clears the card with the same honest localized notice.
        state.request_delete_folder("folder-prod", "Prod");
        state.begin_action(SessionActionKind::DeleteFolder, &tree, "old status", now);
        state.sync(&view, "", "old status", &tree, now + SESSION_ACTION_TIMEOUT);
        assert!(!state.action_pending());
        assert_eq!(state.confirm_delete_folder, None);
        assert_eq!(
            state.notice.as_deref(),
            Some(manager_tr(SESSION_ACTION_TIMEOUT_MESSAGE))
        );

        // The folder delete uses the existing Host call / argument shape.
        assert_eq!(
            sessions_manager_delete_folder_action("folder-prod"),
            ShellAction::HostUiCall {
                method: "delete_saved_folder",
                args: vec![HostArg::Str("folder-prod".to_owned())],
            }
        );
        assert_eq!(
            manager_tr("Delete folder `{0}` and everything inside it? This cannot be undone.")
                .replace("{0}", "Prod"),
            "删除文件夹 `Prod` 及其中的所有内容？此操作无法撤销。"
        );
        assert_eq!(
            manager_tr("The folder no longer exists."),
            "文件夹已不存在。"
        );
    }

    #[test]
    fn delete_confirmation_focus_defaults_to_cancel() {
        let mut state = SessionsManagerState::default();
        state.request_delete("saved-one", "One");
        assert_eq!(state.delete_focus, DeleteConfirmFocus::Cancel);
        state.delete_focus = DeleteConfirmFocus::Delete;
        state.request_delete("saved-two", "Two");
        assert_eq!(state.delete_focus, DeleteConfirmFocus::Cancel);
    }

    #[test]
    fn row_menu_is_window_anchored_deferred_and_clamped_into_the_viewport() {
        let viewport = (1000.0, 700.0);
        let session = SessionsManagerRowMenuKind::Session {
            id: "saved-one".to_owned(),
            label: "One".to_owned(),
        };
        let folder = SessionsManagerRowMenuKind::Folder {
            id: "folder-one".to_owned(),
            label: "One".to_owned(),
        };
        // Session: 7 items + 2 separators. Folder / blank: 5 items + 2
        // separators. Overestimating is harmless; these match the card.
        assert_eq!(sessions_manager_row_menu_height(&session), 224.0);
        assert_eq!(sessions_manager_row_menu_height(&folder), 168.0);
        assert_eq!(
            sessions_manager_row_menu_height(&SessionsManagerRowMenuKind::Blank),
            168.0
        );
        for kind in [session, folder, SessionsManagerRowMenuKind::Blank] {
            let height = sessions_manager_row_menu_height(&kind);
            let anchor = (24.0, 48.0);
            assert_eq!(
                context_menu_origin(anchor, (SESSIONS_MANAGER_ROW_MENU_WIDTH, height), viewport),
                anchor,
                "a pointer with room for the card keeps the exact click position"
            );
            assert_eq!(
                context_menu_origin(
                    (995.0, 695.0),
                    (SESSIONS_MANAGER_ROW_MENU_WIDTH, height),
                    viewport
                ),
                (1000.0 - 220.0 - 8.0, 700.0 - height - 8.0),
                "a click near the bottom-right edge is clamped inside the viewport"
            );
        }

        let source = include_str!("sessions_manager.rs");
        let menu_start = source
            .find("fn sessions_manager_row_menu(")
            .expect("row menu fn");
        let menu_end = source[menu_start..]
            .find("fn manager_menu_separator(")
            .expect("next fn after row menu")
            + menu_start;
        let menu = &source[menu_start..menu_end];
        // Window-space anchoring: deferred + anchored, no overlay-relative
        // absolute left/top (which the tool window's pt(8) root would shift).
        assert!(menu.contains("deferred(anchored().position("));
        assert!(menu.contains("context_menu_origin("));
        assert!(!menu.contains(".left(px(menu.anchor_x as f32))"));
        assert!(menu.contains("fn manager_menu_scrim("));
        assert!(source.contains("manager_menu_scrim(menu, cx)"));
    }

    // ---- New Folder return: folder identity + one-shot reveal ---------------

    fn folder_row(depth: i32, label: &str, id: &str, selected: bool) -> SessionTreeRow {
        SessionTreeRow {
            kind: "folder".to_owned(),
            depth,
            label: label.to_owned(),
            detail: String::new(),
            id: id.to_owned(),
            expanded: true,
            selected,
            icon_name: String::new(),
        }
    }

    fn session_row(depth: i32, label: &str, id: &str, selected: bool) -> SessionTreeRow {
        SessionTreeRow {
            kind: "session".to_owned(),
            depth,
            label: label.to_owned(),
            detail: String::new(),
            id: id.to_owned(),
            expanded: false,
            selected,
            icon_name: String::new(),
        }
    }

    #[test]
    fn folder_parent_map_tracks_nested_folders_across_sessions() {
        let tree = vec![
            folder_row(0, "Root", "f-root", false),
            folder_row(1, "A", "f-a", false),
            session_row(2, "S", "s-1", false),
            folder_row(2, "A1", "f-a1", false),
            folder_row(1, "B", "f-b", false),
            folder_row(0, "Other", "f-other", false),
        ];
        let parents = folder_parent_map(&tree);
        assert_eq!(parents.get("f-root"), Some(&None));
        assert_eq!(parents.get("f-a"), Some(&Some("f-root".to_owned())));
        assert_eq!(parents.get("f-a1"), Some(&Some("f-a".to_owned())));
        assert_eq!(parents.get("f-b"), Some(&Some("f-root".to_owned())));
        assert_eq!(parents.get("f-other"), Some(&None));
        // Session rows are not folders and never appear in the map.
        assert!(!parents.contains_key("s-1"));
    }

    #[test]
    fn new_folder_ids_is_the_before_difference_in_display_order() {
        let before = folder_ids_of(&sample_tree());
        assert_eq!(
            before,
            BTreeSet::from(["saved-sessions".to_owned(), "folder-prod".to_owned()])
        );
        let mut after = sample_tree();
        after.push(folder_row(1, "New", "folder-new", false));
        after.push(folder_row(2, "For prod", "folder-newer", false));
        assert_eq!(
            new_folder_ids(&before, &after),
            vec!["folder-new".to_owned(), "folder-newer".to_owned()]
        );
    }

    #[test]
    fn locate_created_folder_finds_the_new_root_and_nested_folder_by_name() {
        let before = folder_ids_of(&sample_tree());
        // A root-level folder created from the manager's New Folder button.
        let mut root_after = sample_tree();
        root_after.push(folder_row(0, "Fresh", "folder-fresh", false));
        assert_eq!(
            locate_created_folder(&root_after, "Fresh", None, &before),
            Some("folder-fresh".to_owned())
        );
        assert_eq!(
            locate_created_folder(&root_after, "Fresh", Some("saved-sessions"), &before),
            None
        );
        // A nested folder created with New Folder Here under Prod; its row sits
        // after the existing sessions of the parent.
        let mut nested_after = sample_tree();
        nested_after.push(folder_row(2, "Nested", "folder-nested", false));
        assert_eq!(
            locate_created_folder(&nested_after, "Nested", Some("folder-prod"), &before),
            Some("folder-nested".to_owned())
        );
        // The parent filter keeps a same-labelled folder under another parent
        // from being selected.
        assert_eq!(
            locate_created_folder(&nested_after, "Nested", Some("saved-sessions"), &before),
            None
        );
    }

    #[test]
    fn locate_created_folder_never_picks_an_existing_or_ambiguous_folder() {
        let tree = sample_tree();
        let before = folder_ids_of(&tree);
        // Cancelled create: no new folder id under the expected parent.
        assert_eq!(
            locate_created_folder(&tree, "Prod", Some("saved-sessions"), &before),
            None
        );
        assert_eq!(
            locate_created_folder(&tree, "Saved Sessions", None, &before),
            None
        );
        // Two new folders under the same parent with an unknown name: ambiguous.
        let before_empty = BTreeSet::new();
        let ambiguous = vec![
            folder_row(0, "One", "folder-one", false),
            folder_row(0, "Two", "folder-two", false),
        ];
        assert_eq!(
            locate_created_folder(&ambiguous, "", None, &before_empty),
            None
        );
        // With the Host-reported validated name only the matching one is picked.
        assert_eq!(
            locate_created_folder(&ambiguous, "Two", None, &before_empty),
            Some("folder-two".to_owned())
        );
        // A row already present in the `before` snapshot is pre-existing and
        // must never be mistaken for the created folder, even when its name
        // and parent match.
        let hidden_existing = vec![folder_row(0, "Existing", "folder-existing", false)];
        assert_eq!(
            locate_created_folder(&hidden_existing, "Existing", None, &BTreeSet::new()),
            Some("folder-existing".to_owned())
        );
        let before_had_existing = BTreeSet::from(["folder-existing".to_owned()]);
        assert_eq!(
            locate_created_folder(&hidden_existing, "Existing", None, &before_had_existing),
            None
        );
    }

    #[test]
    fn open_seeded_queues_the_host_selected_row_and_reveal_is_one_shot() {
        let tree = sample_tree();
        let mut state = SessionsManagerState::default();
        state.open_seeded("", &tree);
        // sample_tree's Host-selected row is `saved-prod-db` (index 3).
        assert_eq!(state.cursor, Some(3));
        assert_eq!(state.scroll.pending_reveal(), Some("saved-prod-db"));
        assert!(state.scroll.reveal_pending(&tree));
        assert_eq!(state.scroll.pending_reveal(), None);
        // Once consumed, a later reveal request is a no-op.
        assert!(!state.scroll.reveal_pending(&tree));
    }

    #[test]
    fn reveal_waits_until_the_created_folder_row_is_in_the_visible_tree() {
        let mut state = SessionsManagerState::default();
        state.scroll.queue_reveal(Some("folder-new".to_owned()));
        // The first seeded projection may not carry the new row yet.
        assert!(!state.scroll.reveal_pending(&sample_tree()));
        assert_eq!(state.scroll.pending_reveal(), Some("folder-new"));
        // Once a projection carries it, the row is revealed and the request
        // is consumed exactly once.
        let mut with_new = sample_tree();
        with_new.push(folder_row(1, "New", "folder-new", true));
        assert!(state.scroll.reveal_pending(&with_new));
        assert_eq!(state.scroll.pending_reveal(), None);
        assert!(!state.scroll.reveal_pending(&with_new));
    }

    #[test]
    fn open_seeded_without_a_host_selection_queues_no_reveal() {
        let unselected = vec![
            folder_row(0, "Root", "f-root", false),
            session_row(1, "One", "s-1", false),
        ];
        let mut state = SessionsManagerState::default();
        state.open_seeded("", &unselected);
        assert_eq!(state.cursor, Some(1));
        assert_eq!(state.scroll.pending_reveal(), None);
    }

    #[test]
    fn close_clears_a_still_pending_reveal() {
        let tree = sample_tree();
        let mut state = SessionsManagerState::default();
        state.open_seeded("", &tree);
        assert!(state.scroll.pending_reveal().is_some());
        state.close();
        assert_eq!(state.scroll.pending_reveal(), None);
    }
}

#[cfg(test)]
mod i18n_audit_tests {
    use super::*;
    use crate::view::i18n::set_active_language;
    use crate::view::language::Language;

    #[test]
    fn host_connect_all_summary_localizes_counts_scope_and_fixed_reasons() {
        set_active_language(Language::ZhCn);
        let all = "Connect All (all saved sessions): 1 connected, 0 connecting, 1 failed, 1 needs authentication, 0 disconnected, 1 not connected of 4 saved session(s). Failed: Cache (requires interactive authentication); Prod (host key confirmation is required).";
        assert_eq!(
            connect_all_summary_display(all),
            "全部连接（全部已保存会话）：1 个已连接，0 个连接中，1 个失败，1 个需要认证，0 个已断开，1 个未连接，共 4 个已保存会话。 失败：Cache（需要交互式认证）；Prod（需要确认主机密钥）。"
        );
        assert_eq!(
            connect_all_summary_display(
                "Connect All (saved sessions matching `prod`): 2 connected, 0 connecting, 0 failed, 0 needs authentication, 0 disconnected, 0 not connected of 2 saved session(s)."
            ),
            "全部连接（匹配 `prod` 的已保存会话）：2 个已连接，0 个连接中，0 个失败，0 个需要认证，0 个已断开，0 个未连接，共 2 个已保存会话。"
        );
        assert_eq!(
            connect_all_summary_display(
                "Connect All (saved sessions in folder `Prod`): 1 connected, 0 connecting, 1 failed, 0 needs authentication, 0 disconnected, 0 not connected of 2 saved session(s). Failed: Cache (connection did not start)."
            ),
            "全部连接（文件夹 `Prod` 中的已保存会话）：1 个已连接，0 个连接中，1 个失败，0 个需要认证，0 个已断开，0 个未连接，共 2 个已保存会话。 失败：Cache（连接未启动）。"
        );
        // Unknown shapes and raw details stay verbatim.
        assert_eq!(
            connect_all_summary_display("future Host wording"),
            "future Host wording"
        );
        // Raw error detail containing parentheses is never mis-split.
        let raw_detail = "Connect All (all saved sessions): 0 connected, 0 connecting, 1 failed, 0 needs authentication, 0 disconnected, 0 not connected of 1 saved session(s). Failed: Cache (Connection refused (os error 10061)).";
        assert!(connect_all_summary_display(raw_detail)
            .contains("失败：Cache (Connection refused (os error 10061))。"));
        assert_eq!(session_error_display("TCP refused"), "TCP refused");
        assert_eq!(
            session_error_display("interactive authentication required"),
            "需要交互式认证"
        );

        set_active_language(Language::EnUs);
        assert_eq!(connect_all_summary_display(all), all);
        assert_eq!(
            session_error_display("connection failed"),
            "connection failed"
        );
        set_active_language(Language::ZhCn);
    }
}

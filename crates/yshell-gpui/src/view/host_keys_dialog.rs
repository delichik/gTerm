//! Host-driven **Known Hosts** manager modal (Phase 13).
//!
//! A GPUI-native v2 in-shell card that replaces the former Slint
//! `known_hosts_window` + `known_host_add/import/export_window` tool windows.
//! Everything shown is a 1:1 mirror of the wire projection's `host_keys_*`
//! fields and the Host-projected Add / Import / Export sub-dialogs
//! (`hosts_add_*`, `hosts_import_*`, `hosts_export_*`). See
//! [`yshell_gpui_wire::projection::HostKeyGroupData`] /
//! [`HostKeyEntryData`](yshell_gpui_wire::projection::HostKeyEntryData).
//!
//! ## Host ownership
//!
//! * Visibility is Host-owned: `host_keys_modal_visible` gates rendering, the
//!   root key handler and the terminal IME / paste / scroll gates. The Host
//!   projects the groups and sub-dialog drafts even while hidden.
//! * The view never patches groups, selection, status or sub-dialog drafts
//!   optimistically. Every control dispatches one `ui_call` from
//!   `crates/yshell-app/src/host/dialog_dispatch.rs` (Known Hosts block):
//!   `select_host_key([group, entry])` (both JSON integers),
//!   `open_host_keys_add_dialog`, `open_host_keys_edit_dialog([group, entry])`,
//!   `open_host_keys_import_dialog`, `open_host_keys_export_dialog`,
//!   `update_host_keys_add_text([text])`, `submit_host_keys_add_dialog`,
//!   `cancel_host_keys_add_dialog`, `update_host_keys_import_path([text])`,
//!   `import_host_keys_from_dialog`, `close_host_keys_import_dialog`,
//!   `update_host_keys_export_path([text])`, `export_host_keys_to_path`,
//!   `close_host_keys_export_dialog`, `remove_selected_host_key`,
//!   `clear_all_host_keys`, `close_host_keys_manager`.
//! * Add / Import / Export are Host-projected sub-dialogs
//!   (`hosts_add_visible`, `host_keys_import_visible`, `hosts_export_visible`).
//!   They paint over the manager and own the keyboard; only the Host
//!   projection closes them. A submit failure keeps the sub-dialog open with
//!   the Host's error text (`hosts_add_error_text`, derived
//!   `hosts_import_error_text` / `hosts_export_error_text`).
//! * Remove / Clear All use a **local** destructive confirmation (Slint used
//!   the Host ConfirmDialog windows; the GPUI shell keeps this transient
//!   confirmation in the view). Enter / Space **never** confirm; only an
//!   explicit click on the red button dispatches `remove_selected_host_key`
//!   or `clear_all_host_keys`. Esc / Cancel / × / backdrop cancel with no
//!   Host call. Remove deletes the whole selected `host:port` group (Host
//!   `persistent_known_hosts.remove_host(host, port)`, all saved algorithms),
//!   matching the Host warning.
//!
//! ## Text inputs / pending
//!
//! The Add (paste), Import (path) and Export (path) inputs are focused
//! single-line in-window fields: printable text / Space appends, Backspace
//! deletes, Ctrl+V pastes (control characters and newlines filtered; Unicode
//! preserved), dead keys / compose starts are swallowed via
//! `quick_connect_prefer_text`. Every edit dispatches the full new value
//! (`update_host_keys_*`); a pending-echo guard keeps the local buffer while
//! the matching Host echo is outstanding so a late projection cannot roll
//! back typing. The Add dialog is a single-line field in GPUI (the Slint Add
//! window allowed multi-line paste); pasted newlines are dropped.
//!
//! Each submit / remove / clear starts a pending state with a
//! [`KNOWN_HOSTS_TIMEOUT`] budget (6 s). A pending call ignores every key and
//! close path (double-submit guard). It resolves only from the Host
//! projection (sub-dialog closed / Host error text / group or key-count
//! change), a worker error status (`"<method>: <detail>"`) observed in
//! [`KnownHostsState::observe_status`], or the timeout, which fails closed
//! with an inline Chinese error. Nothing is ever assumed removed or saved.
//!
//! ## Keyboard / modal priority
//!
//! Modal stack (root key handler + paint order): **auth dialogs > Known
//! Hosts (sub-dialog > destructive confirm > manager) > Folder Editor >
//! Session Editor > Find > Logging > SFTP sub-dialogs > close-tabs confirm >
//! Settings > local prompts > About > popup > Quick Connect > docks >
//! terminal**. While the manager or any sub-dialog/confirm is visible the
//! handler returns `true` for every key (including unknown named keys and
//! command chords) and the caller stops propagation; the terminal's IME /
//! platform text gate and wheel-scroll path are off.
//!
//! Keyboard map (pure router: [`known_hosts_key_intent`]):
//!
//! * Manager: Tab / Shift+Tab cycle focus across the list, the four icon
//!   toolbar buttons and the footer Close; Up / Down move the Host-owned
//!   selection across every entry (wrapping) via `select_host_key`; Enter /
//!   Space activate the focused control (a disabled button does nothing;
//!   Clear All only opens the local confirmation); Esc closes the manager.
//! * Row context menu (right-click on a group header / key entry): the Host
//!   selects that entry first; Edit / Remove act on it (Remove still opens the
//!   local red confirmation). Esc dismisses only the menu.
//! * Confirm: Esc cancels; Tab / Enter / Space / printable keys do nothing.
//! * Add / Import / Export: typing / Space / Backspace / Ctrl+V edit the
//!   single field; Enter submits when the field is non-empty; Esc cancels
//!   the sub-dialog only (never the manager).
//!
//! ## Localization
//!
//! Labels and the Known Hosts inline status templates are localized by
//! [`host_keys_tr`] / [`host_keys_fmt`] with the Host's English
//! `host_keys_status_text` as fallback for unknown kinds. Host validation /
//! error strings are shown through [`host_keys_host_error_display`], which maps
//! the fixed Known Hosts messages to Chinese and passes unknown detail text
//! through verbatim.

use std::time::{Duration, Instant};

use gpui::{
    anchored, deferred, div, prelude::*, px, AnyElement, ClipboardItem, Context, Div, FontWeight,
    KeyDownEvent, MouseButton, Role, SharedString, Stateful, Window,
};
use yshell_gpui_wire::projection::{HostKeyEntryData, HostKeyGroupData};
use yshell_gpui_wire::ShellProjection;

use super::accessibility;
use super::context_menu_anchor::context_menu_origin;
use super::i18n;
use super::icons;
use super::settings_style;
use super::shell::ShellView;
use super::state::{HostArg, ShellAction};
use super::text_edit::{self, Caret, Motion};
use super::theme::Theme;
use crate::terminal_input::quick_connect_prefer_text;

/// How long a Known Hosts Host call may stay in flight before the pending
/// state is dropped and an inline failure is shown. Same budget as the other
/// GPUI modals.
pub const KNOWN_HOSTS_TIMEOUT: Duration = Duration::from_secs(6);

// ---------------------------------------------------------------------------
// Localization helpers
// ---------------------------------------------------------------------------

/// Localized Chinese for Known Hosts strings (catalog-backed strings fall
/// through to `i18n::t`, unknown keys fall back to English).
fn host_keys_tr(en: &'static str) -> &'static str {
    if crate::view::i18n::is_english() {
        return en;
    }
    match en {
        // Titles / aria labels.
        "Known Hosts" => "已知主机",
        "Known Hosts manager" => "已知主机管理器",
        "Close Known Hosts" => "关闭已知主机",
        "Add Known Host" => "添加已知主机",
        "Edit Known Host" => "编辑已知主机",
        "Import Known Hosts" => "导入已知主机",
        "Export Known Hosts" => "导出已知主机",
        "Remove saved host key" => "移除已保存的主机密钥",
        "Clear all known hosts" => "清除全部已知主机",
        // Icon-only toolbar tooltips.
        "Add known host" => "添加已知主机",
        "Import known hosts" => "导入已知主机",
        "Export known hosts" => "导出已知主机",
        "Clear all host keys" => "清空所有主机密钥",
        // Toolbar / buttons.
        "Add..." => "添加…",
        "Edit..." => "编辑…",
        "Remove..." => "移除…",
        "Clear All..." => "清除全部…",
        "Import..." => "导入…",
        "Export..." => "导出…",
        "Close" => "关闭",
        "Cancel" => "取消",
        "Remove" => "移除",
        "Clear All" => "清除全部",
        "Add" => "添加",
        "Save" => "保存",
        "Import" => "导入",
        "Export" => "导出",
        // Empty states / hints.
        "No host keys saved yet" => "还没有保存的主机密钥",
        "Select a key to view details" => "选择一项查看详情",
        "No host keys have been saved yet. They are recorded when you trust a host." => {
            "尚未保存任何主机密钥。当你信任一台主机时，密钥会记录在这里。"
        }
        "Import or add a known host first." => "请先导入或添加一台已知主机。",
        "Select a host to see its key details." => "选择一台主机以查看其密钥详情。",
        "Saved host keys" => "已保存的主机密钥",
        "Paste a `host:port` entry with an OpenSSH public key or a SHA256 fingerprint." => {
            "粘贴 `host:port` 条目及 OpenSSH 公钥或 `SHA256:` 指纹。"
        }
        "Path to known_hosts file" => "known_hosts 文件路径",
        "Destination file" => "目标文件路径",
        "Imports `host:port <public key or SHA256 fingerprint>` lines from the chosen file." => {
            "从所选文件导入 `host:port <公钥行或 SHA256 指纹>` 行。"
        }
        "Writes one `host:port algorithm fingerprint` line per saved host key." => {
            "每条已保存的主机密钥写入一行 `host:port algorithm fingerprint`。"
        }
        "This removes the whole selected `host:port` group from disk. This cannot be undone." => {
            "这会从磁盘移除所选 `host:port` 的整个密钥组，且无法撤销。"
        }
        "This removes every saved host key from disk. This cannot be undone." => {
            "这会从磁盘移除全部已保存的主机密钥，且无法撤销。"
        }
        // Detail labels.
        "Host" => "主机",
        "Port" => "端口",
        "Algorithm" => "算法",
        "Fingerprint" => "指纹",
        "Known hosts file" => "密钥文件",
        "Saved keys" => "已保存密钥",
        "Key details" => "密钥详情",
        "Unknown" => "未知",
        // Inline status templates (kind -> Chinese; English Host text is the
        // fallback for kinds not listed).
        "host-keys-opened" => "已打开主机密钥管理器：{0} 个已保存的主机密钥组。",
        "host-keys-closed" => "已关闭主机密钥管理器。",
        "host-key-selected" => "已选择主机密钥 {0}（{1}）。",
        "host-keys-add-opened" => "粘贴 `host:port` 条目及 OpenSSH 公钥或 `SHA256:` 指纹。",
        "host-keys-edit-opened" => "正在编辑 {0} 的已保存主机密钥。",
        "host-keys-add-empty" => "请先粘贴主机密钥条目。",
        "host-keys-add-failed" => "添加失败：{0}",
        "host-keys-add-persist-failed" => "无法保存主机密钥：{0}",
        "host-keys-added" => "已为 {0} 添加主机密钥。",
        "host-keys-edited" => "已更新 {0} 的已保存主机密钥。",
        "host-keys-import-opened" => "请选择要导入的 `known_hosts` 文件。",
        "host-keys-import-path-empty" => "请选择要导入的 `known_hosts` 文件。",
        "host-keys-import-read-failed" => "导入失败，无法读取 `{0}`：{1}",
        "host-keys-import-persist-failed" => "导入失败，无法保存：{0}",
        "host-keys-import-failed" => "导入失败：{0}",
        "host-keys-imported" => "已导入 {0} 个主机密钥。",
        "host-keys-imported-with-skips" => "已导入 {0} 个主机密钥；部分行被跳过：{1}",
        "host-keys-export-path-empty" => "请先选择目标文件。",
        "host-keys-exported" => "已将主机密钥导出到 `{0}`。",
        "host-keys-export-failed" => "导出失败：{0}",
        "host-key-removed" => "已移除 {0} 的已保存主机密钥。",
        "host-keys-cleared" => "已清除全部已保存主机密钥。",
        // Local pending / timeout / error text.
        "Could not save the host key: {0}" => "无法保存主机密钥：{0}",
        "Import did not complete. Check the path and try again." => {
            "导入未完成。请检查路径后重试。"
        }
        "Could not import host keys: {0}" => "导入主机密钥失败：{0}",
        "Export did not complete. Check the path and try again." => {
            "导出未完成。请检查路径后重试。"
        }
        "Could not export host keys: {0}" => "导出主机密钥失败：{0}",
        "Remove did not complete. Try again." => "移除未完成，请重试。",
        "Could not remove the host key: {0}" => "移除主机密钥失败：{0}",
        "Clear did not complete. Try again." => "清除未完成，请重试。",
        "Could not clear the host keys: {0}" => "清除主机密钥失败：{0}",
        "Add did not complete. Try again." => "添加未完成，请重试。",
        "Could not add the host key: {0}" => "添加主机密钥失败：{0}",
        // Fixed Host error sentences.
        "Paste a host key entry first." => "请先粘贴主机密钥条目。",
        "Choose a `known_hosts` file to import." => "请选择要导入的 `known_hosts` 文件。",
        "Choose a destination file first." => "请先选择目标文件。",
        "the entry could not be parsed" => "无法解析该条目",
        "the file contains no host key entries" => "文件中没有任何主机密钥条目",
        _ => i18n::t(en),
    }
}

/// Translate a local template and fill `{0}` / `{1}` placeholders.
fn host_keys_fmt(en: &'static str, args: &[&str]) -> String {
    let mut text = host_keys_tr(en).to_owned();
    for (index, value) in args.iter().enumerate() {
        text = text.replace(&format!("{{{index}}}"), value);
    }
    text
}

/// Localize the Host Known Hosts inline status: known `host_keys_status_kind`
/// templates become Chinese with the projected params; every other kind falls
/// back to the Host's English `status_text` verbatim. Empty status -> empty.
#[must_use]
pub fn host_keys_status_display(view: &KnownHostsView) -> String {
    let kind = view.status_kind_text.trim();
    let param_1 = view.status_param_1_text.trim();
    let param_2 = view.status_param_2_text.trim();
    // en-US: the Host's English `status_text` is already the sentence for every
    // kind; the local kind templates below are zh-CN copy keyed by kind ids.
    if i18n::is_english() {
        let raw = view.status_text.trim();
        if !raw.is_empty() {
            return raw.to_owned();
        }
        // No Host fallback sentence: compose the English template instead of
        // falling through to the zh-CN templates below.
        return crate::view::language::localize_status(kind, param_1, param_2, "");
    }
    if !kind.is_empty() {
        let localized = match kind {
            "host-keys-opened" => Some(host_keys_fmt("host-keys-opened", &[param_1])),
            "host-keys-closed" => Some(host_keys_tr("host-keys-closed").to_owned()),
            "host-key-selected" => Some(host_keys_fmt("host-key-selected", &[param_1, param_2])),
            "host-keys-add-opened" => Some(host_keys_tr("host-keys-add-opened").to_owned()),
            "host-keys-edit-opened" => Some(host_keys_fmt("host-keys-edit-opened", &[param_1])),
            "host-keys-add-empty" => Some(host_keys_tr("host-keys-add-empty").to_owned()),
            "host-keys-add-failed" => Some(host_keys_fmt("host-keys-add-failed", &[param_1])),
            "host-keys-add-persist-failed" => {
                Some(host_keys_fmt("host-keys-add-persist-failed", &[param_1]))
            }
            "host-keys-added" => Some(host_keys_fmt("host-keys-added", &[param_1])),
            "host-keys-edited" => Some(host_keys_fmt("host-keys-edited", &[param_1])),
            "host-keys-import-opened" | "host-keys-import-path-empty" => {
                Some(host_keys_tr("host-keys-import-opened").to_owned())
            }
            "host-keys-import-read-failed" => Some(host_keys_fmt(
                "host-keys-import-read-failed",
                &[param_1, param_2],
            )),
            "host-keys-import-persist-failed" => {
                Some(host_keys_fmt("host-keys-import-persist-failed", &[param_1]))
            }
            "host-keys-import-failed" => Some(host_keys_fmt("host-keys-import-failed", &[param_1])),
            "host-keys-imported" => Some(host_keys_fmt("host-keys-imported", &[param_1])),
            "host-keys-imported-with-skips" => Some(host_keys_fmt(
                "host-keys-imported-with-skips",
                &[param_1, param_2],
            )),
            "host-keys-export-path-empty" => {
                Some(host_keys_tr("host-keys-export-path-empty").to_owned())
            }
            "host-keys-exported" => Some(host_keys_fmt("host-keys-exported", &[param_1])),
            "host-keys-export-failed" => Some(host_keys_fmt("host-keys-export-failed", &[param_1])),
            "host-key-removed" => Some(host_keys_fmt("host-key-removed", &[param_1])),
            "host-keys-cleared" => Some(host_keys_tr("host-keys-cleared").to_owned()),
            _ => None,
        };
        if let Some(text) = localized {
            return text;
        }
    }
    view.status_text.trim().to_owned()
}

/// Localize the fixed Known Hosts error sentences the Host puts into
/// `hosts_add_error_text` / `hosts_import_error_text` / `hosts_export_error_text`;
/// unknown detail text (parser reasons, OS error messages, paths) passes
/// through verbatim.
#[must_use]
pub fn host_keys_host_error_display(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let english = i18n::is_english();
    for (en, zh) in [
        ("Paste a host key entry first.", "请先粘贴主机密钥条目。"),
        (
            "Choose a `known_hosts` file to import.",
            "请选择要导入的 `known_hosts` 文件。",
        ),
        ("Choose a destination file first.", "请先选择目标文件。"),
        ("the entry could not be parsed", "无法解析该条目"),
        (
            "the file contains no host key entries",
            "文件中没有任何主机密钥条目",
        ),
    ] {
        if trimmed == en {
            return if english {
                en.to_owned()
            } else {
                zh.to_owned()
            };
        }
    }
    for (prefix, zh) in [
        ("Could not save the host key: ", "无法保存主机密钥："),
        ("Import failed to read ", "导入失败，无法读取 "),
        ("Import failed to persist: ", "导入失败，无法保存："),
        ("Import failed: ", "导入失败："),
        ("Export failed: ", "导出失败："),
        ("missing key data: ", "缺少密钥数据："),
        ("missing host:port: ", "缺少 host:port："),
        ("invalid port: ", "端口无效："),
    ] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            return if english {
                format!("{prefix}{rest}")
            } else {
                format!("{zh}{rest}")
            };
        }
    }
    trimmed.to_owned()
}

// ---------------------------------------------------------------------------
// View model (pure mirror of the wire projection)
// ---------------------------------------------------------------------------

/// One saved known-host entry (`HostKeyEntryData`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KnownHostEntry {
    pub algorithm: String,
    pub fingerprint: String,
    /// Always empty on the current Host data model (`HostKeyEntryData::key_line`).
    pub key_line: String,
}

/// One `host:port` group of saved host keys (`HostKeyGroupData`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KnownHostGroup {
    pub host: String,
    pub port: u16,
    pub entries: Vec<KnownHostEntry>,
}

impl KnownHostGroup {
    /// `host:port` label shown in the list and toasts.
    pub fn label(&self) -> String {
        format!("{}:{}", self.host, self.port)
    }
}

fn known_host_group_from_wire(group: &HostKeyGroupData) -> KnownHostGroup {
    KnownHostGroup {
        host: group.host.clone(),
        port: group.port,
        entries: group
            .entries
            .iter()
            .map(|entry: &HostKeyEntryData| KnownHostEntry {
                algorithm: entry.algorithm.clone(),
                fingerprint: entry.fingerprint.clone(),
                key_line: entry.key_line.clone(),
            })
            .collect(),
    }
}

/// Projection mirror of the Host Known Hosts manager (`host_keys_*`) and its
/// Add / Import / Export sub-dialogs (`hosts_add_*`, `hosts_import_*`,
/// `hosts_export_*`). Every field defaults tolerantly when the wire omits it;
/// consumers gate on `visible`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KnownHostsView {
    /// `host_keys_modal_visible`.
    pub visible: bool,
    /// `host_keys_groups` in Host order (`host:port` sorted, algorithms sorted).
    pub groups: Vec<KnownHostGroup>,
    /// `host_keys_selected_group`; `-1` when none.
    pub selected_group: i32,
    /// `host_keys_selected_entry`; `-1` when none.
    pub selected_entry: i32,
    /// `host_keys_key_count` (all entries across groups).
    pub key_count: i32,
    /// `host_keys_details_text` (Host-composed fallback block).
    pub details_text: String,
    /// `host_keys_detail_host_text`.
    pub detail_host_text: String,
    /// `host_keys_detail_port_text`.
    pub detail_port_text: String,
    /// `host_keys_detail_algorithm_text`.
    pub detail_algorithm_text: String,
    /// `host_keys_detail_fingerprint_text` (already grouped by the Host).
    pub detail_fingerprint_text: String,
    /// `host_keys_detail_path_text`.
    pub detail_path_text: String,
    /// `host_keys_path_text`.
    pub path_text: String,
    /// `host_keys_status_text`.
    pub status_text: String,
    /// `host_keys_status_kind_text`.
    pub status_kind_text: String,
    /// `host_keys_status_param_1_text`.
    pub status_param_1_text: String,
    /// `host_keys_status_param_2_text`.
    pub status_param_2_text: String,
    /// `host_keys_import_visible`: the Host Import sub-dialog is open.
    pub import_visible: bool,
    /// `host_keys_import_text` (legacy pasted-text import draft; not edited by
    /// the GPUI path-file sub-dialog, which uses `import_path_text`).
    pub import_text: String,
    /// `hosts_add_visible`: the Host Add/Edit sub-dialog is open.
    pub add_visible: bool,
    /// `hosts_add_text`.
    pub add_text: String,
    /// `hosts_add_error_text`.
    pub add_error_text: String,
    /// `hosts_add_edit_mode`.
    pub add_edit_mode: bool,
    /// `hosts_import_path_text`.
    pub import_path_text: String,
    /// `hosts_import_error_text` (Host-derived from the import status kind).
    pub import_error_text: String,
    /// `hosts_export_visible`: the Host Export sub-dialog is open.
    pub export_visible: bool,
    /// `hosts_export_path_text`.
    pub export_path_text: String,
    /// `hosts_export_error_text` (Host-derived from the export status kind).
    pub export_error_text: String,
}

impl KnownHostsView {
    /// Map the real Host projection fields into the Known Hosts view model.
    pub fn from_projection(projection: &ShellProjection) -> Self {
        Self {
            visible: projection.host_keys_modal_visible,
            groups: projection
                .host_keys_groups
                .iter()
                .map(known_host_group_from_wire)
                .collect(),
            selected_group: projection.host_keys_selected_group,
            selected_entry: projection.host_keys_selected_entry,
            key_count: projection.host_keys_key_count,
            details_text: projection.host_keys_details_text.clone(),
            detail_host_text: projection.host_keys_detail_host_text.clone(),
            detail_port_text: projection.host_keys_detail_port_text.clone(),
            detail_algorithm_text: projection.host_keys_detail_algorithm_text.clone(),
            detail_fingerprint_text: projection.host_keys_detail_fingerprint_text.clone(),
            detail_path_text: projection.host_keys_detail_path_text.clone(),
            path_text: projection.host_keys_path_text.clone(),
            status_text: projection.host_keys_status_text.clone(),
            status_kind_text: projection.host_keys_status_kind_text.clone(),
            status_param_1_text: projection.host_keys_status_param_1_text.clone(),
            status_param_2_text: projection.host_keys_status_param_2_text.clone(),
            import_visible: projection.host_keys_import_visible,
            import_text: projection.host_keys_import_text.clone(),
            add_visible: projection.hosts_add_visible,
            add_text: projection.hosts_add_text.clone(),
            add_error_text: projection.hosts_add_error_text.clone(),
            add_edit_mode: projection.hosts_add_edit_mode,
            import_path_text: projection.hosts_import_path_text.clone(),
            import_error_text: projection.hosts_import_error_text.clone(),
            export_visible: projection.hosts_export_visible,
            export_path_text: projection.hosts_export_path_text.clone(),
            export_error_text: projection.hosts_export_error_text.clone(),
        }
    }

    /// Selected group index resolved against the projected groups.
    pub fn selected_group_ref(&self) -> Option<&KnownHostGroup> {
        usize::try_from(self.selected_group)
            .ok()
            .and_then(|index| self.groups.get(index))
    }

    /// Selected entry resolved against the projected groups.
    pub fn selected_entry_ref(&self) -> Option<&KnownHostEntry> {
        let group = self.selected_group_ref()?;
        usize::try_from(self.selected_entry)
            .ok()
            .and_then(|index| group.entries.get(index))
    }

    /// `(group, entry)` indices when the Host selection points at a real row.
    pub fn selected_index(&self) -> Option<(i32, i32)> {
        self.selected_entry_ref()
            .map(|_| (self.selected_group, self.selected_entry))
    }

    /// Whether `(group, entry)` addresses a projected entry.
    pub fn has_entry_at(&self, group: i32, entry: i32) -> bool {
        let Some(group_index) = usize::try_from(group).ok() else {
            return false;
        };
        let Some(entry_index) = usize::try_from(entry).ok() else {
            return false;
        };
        self.groups
            .get(group_index)
            .is_some_and(|candidate| entry_index < candidate.entries.len())
    }

    /// Whether the Host reports at least one saved key.
    pub fn has_keys(&self) -> bool {
        !self.groups.is_empty() || self.key_count > 0
    }

    /// Total entries across the projected groups (falls back when the Host
    /// `key_count` is unset but groups are present).
    pub fn total_entry_count(&self) -> usize {
        self.groups.iter().map(|group| group.entries.len()).sum()
    }

    /// Displayed key count: Host `key_count` when positive, otherwise the
    /// group entry sum (never fabricated).
    pub fn displayed_key_count(&self) -> usize {
        if self.key_count > 0 {
            self.key_count as usize
        } else {
            self.total_entry_count()
        }
    }

    /// Whether the split detail fields (`detail_host/algorithm/fingerprint`)
    /// are populated. The path is always available and never used as the
    /// selection sentinel.
    pub fn detail_split_visible(&self) -> bool {
        !self.detail_host_text.trim().is_empty()
            || !self.detail_algorithm_text.trim().is_empty()
            || !self.detail_fingerprint_text.trim().is_empty()
    }

    /// Effective known-hosts file path shown in the header / details: the
    /// Host `path_text` falling back to `detail_path_text`.
    pub fn display_path(&self) -> &str {
        let path = self.path_text.trim();
        if path.is_empty() {
            self.detail_path_text.trim()
        } else {
            path
        }
    }

    /// Flattened `(group, entry)` order for keyboard navigation.
    pub fn flattened_entries(&self) -> Vec<(i32, i32)> {
        let mut entries = Vec::new();
        for (group_index, group) in self.groups.iter().enumerate() {
            for entry_index in 0..group.entries.len() {
                entries.push((group_index as i32, entry_index as i32));
            }
        }
        entries
    }
}

// ---------------------------------------------------------------------------
// View actions / toolbar enablement
// ---------------------------------------------------------------------------

fn host_keys_call(method: &'static str, args: Vec<HostArg>) -> ShellAction {
    ShellAction::HostUiCall { method, args }
}

/// `select_host_key([group, entry])` — both arguments are JSON integers.
pub fn select_host_key_action(group: i32, entry: i32) -> ShellAction {
    host_keys_call(
        "select_host_key",
        vec![HostArg::Int(group as i64), HostArg::Int(entry as i64)],
    )
}
pub fn open_known_hosts_manager_action() -> ShellAction {
    host_keys_call("open_host_keys_manager", Vec::new())
}
pub fn close_known_hosts_manager_action() -> ShellAction {
    host_keys_call("close_host_keys_manager", Vec::new())
}
pub fn open_host_keys_add_dialog_action() -> ShellAction {
    host_keys_call("open_host_keys_add_dialog", Vec::new())
}
pub fn open_host_keys_edit_dialog_action(group: i32, entry: i32) -> ShellAction {
    host_keys_call(
        "open_host_keys_edit_dialog",
        vec![HostArg::Int(group as i64), HostArg::Int(entry as i64)],
    )
}
pub fn open_host_keys_import_dialog_action() -> ShellAction {
    host_keys_call("open_host_keys_import_dialog", Vec::new())
}
pub fn open_host_keys_export_dialog_action() -> ShellAction {
    host_keys_call("open_host_keys_export_dialog", Vec::new())
}
pub fn cancel_host_keys_add_dialog_action() -> ShellAction {
    host_keys_call("cancel_host_keys_add_dialog", Vec::new())
}
pub fn submit_host_keys_add_dialog_action() -> ShellAction {
    host_keys_call("submit_host_keys_add_dialog", Vec::new())
}
pub fn update_host_keys_add_text_action(text: &str) -> ShellAction {
    host_keys_call(
        "update_host_keys_add_text",
        vec![HostArg::Str(text.to_owned())],
    )
}
pub fn close_host_keys_import_dialog_action() -> ShellAction {
    host_keys_call("close_host_keys_import_dialog", Vec::new())
}
pub fn update_host_keys_import_path_action(path: &str) -> ShellAction {
    host_keys_call(
        "update_host_keys_import_path",
        vec![HostArg::Str(path.to_owned())],
    )
}
pub fn import_host_keys_from_dialog_action() -> ShellAction {
    host_keys_call("import_host_keys_from_dialog", Vec::new())
}
pub fn close_host_keys_export_dialog_action() -> ShellAction {
    host_keys_call("close_host_keys_export_dialog", Vec::new())
}
pub fn update_host_keys_export_path_action(path: &str) -> ShellAction {
    host_keys_call(
        "update_host_keys_export_path",
        vec![HostArg::Str(path.to_owned())],
    )
}
pub fn export_host_keys_to_path_action() -> ShellAction {
    host_keys_call("export_host_keys_to_path", Vec::new())
}
pub fn remove_selected_host_key_action() -> ShellAction {
    host_keys_call("remove_selected_host_key", Vec::new())
}
pub fn clear_all_host_keys_action() -> ShellAction {
    host_keys_call("clear_all_host_keys", Vec::new())
}

/// Toolbar buttons of the Known Hosts manager card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnownHostsToolbarButton {
    Add,
    Edit,
    Remove,
    ClearAll,
    Import,
    Export,
    Close,
}

/// Keyboard focus target inside the manager card (list + icon toolbar / footer
/// controls; Edit / Remove are row-context-menu actions).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnownHostsFocus {
    List,
    Add,
    Edit,
    Remove,
    ClearAll,
    Import,
    Export,
    Close,
}

/// Tab order over the list, the visible toolbar buttons and the footer Close.
/// Edit / Remove are row-context-menu actions (not toolbar buttons), so they
/// are not part of the keyboard tab cycle.
pub const KNOWN_HOSTS_FOCUS_ORDER: [KnownHostsFocus; 6] = [
    KnownHostsFocus::List,
    KnownHostsFocus::Add,
    KnownHostsFocus::Import,
    KnownHostsFocus::Export,
    KnownHostsFocus::ClearAll,
    KnownHostsFocus::Close,
];

impl KnownHostsFocus {
    /// Toolbar button corresponding to a focus target (`None` for the list).
    pub fn toolbar_button(self) -> Option<KnownHostsToolbarButton> {
        match self {
            KnownHostsFocus::List => None,
            KnownHostsFocus::Add => Some(KnownHostsToolbarButton::Add),
            KnownHostsFocus::Edit => Some(KnownHostsToolbarButton::Edit),
            KnownHostsFocus::Remove => Some(KnownHostsToolbarButton::Remove),
            KnownHostsFocus::ClearAll => Some(KnownHostsToolbarButton::ClearAll),
            KnownHostsFocus::Import => Some(KnownHostsToolbarButton::Import),
            KnownHostsFocus::Export => Some(KnownHostsToolbarButton::Export),
            KnownHostsFocus::Close => Some(KnownHostsToolbarButton::Close),
        }
    }

    pub fn from_button(button: KnownHostsToolbarButton) -> Self {
        match button {
            KnownHostsToolbarButton::Add => KnownHostsFocus::Add,
            KnownHostsToolbarButton::Edit => KnownHostsFocus::Edit,
            KnownHostsToolbarButton::Remove => KnownHostsFocus::Remove,
            KnownHostsToolbarButton::ClearAll => KnownHostsFocus::ClearAll,
            KnownHostsToolbarButton::Import => KnownHostsFocus::Import,
            KnownHostsToolbarButton::Export => KnownHostsFocus::Export,
            KnownHostsToolbarButton::Close => KnownHostsFocus::Close,
        }
    }
}

/// Enablement of one manager toolbar button, from Host selection/count state
/// and the local pending guard. A pending Host call disables every button.
#[must_use]
pub fn known_hosts_toolbar_enabled(
    view: &KnownHostsView,
    pending: bool,
    button: KnownHostsToolbarButton,
) -> bool {
    if pending || !view.visible {
        return false;
    }
    match button {
        KnownHostsToolbarButton::Add | KnownHostsToolbarButton::Import => true,
        KnownHostsToolbarButton::Edit | KnownHostsToolbarButton::Remove => {
            view.selected_index().is_some()
        }
        KnownHostsToolbarButton::ClearAll | KnownHostsToolbarButton::Export => view.has_keys(),
        KnownHostsToolbarButton::Close => true,
    }
}

// ---------------------------------------------------------------------------
// Local state: confirmation, pending calls, text buffers
// ---------------------------------------------------------------------------

/// Local destructive confirmation variants. Never sent to the Host directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnownHostsConfirm {
    /// `remove_selected_host_key`: host warning says it removes the whole
    /// selected `host:port` group.
    Remove,
    /// `clear_all_host_keys`.
    ClearAll,
}

/// Host-projected sub-dialogs layered over the manager.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnownHostsSubdialog {
    Add,
    Import,
    Export,
}

/// First visible Host-projected sub-dialog (Add > Import > Export; the Host
/// normally opens at most one).
#[must_use]
pub fn known_hosts_active_subdialog(view: &KnownHostsView) -> Option<KnownHostsSubdialog> {
    if view.add_visible {
        Some(KnownHostsSubdialog::Add)
    } else if view.import_visible {
        Some(KnownHostsSubdialog::Import)
    } else if view.export_visible {
        Some(KnownHostsSubdialog::Export)
    } else {
        None
    }
}

/// Host calls that can be in flight from the Known Hosts modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnownHostsPending {
    SubmitAdd,
    SubmitImport,
    SubmitExport,
    Remove,
    ClearAll,
}

impl KnownHostsPending {
    /// Exact Host UI-call method whose worker error status resolves this
    /// pending call (`"<method>: <detail>"`).
    pub fn host_method(self) -> &'static str {
        match self {
            KnownHostsPending::SubmitAdd => "submit_host_keys_add_dialog",
            KnownHostsPending::SubmitImport => "import_host_keys_from_dialog",
            KnownHostsPending::SubmitExport => "export_host_keys_to_path",
            KnownHostsPending::Remove => "remove_selected_host_key",
            KnownHostsPending::ClearAll => "clear_all_host_keys",
        }
    }

    /// Inline failure shown when the call did not resolve within
    /// [`KNOWN_HOSTS_TIMEOUT`].
    pub fn timeout_message(self) -> &'static str {
        match self {
            KnownHostsPending::SubmitAdd => "Add did not complete. Try again.",
            KnownHostsPending::SubmitImport => {
                "Import did not complete. Check the path and try again."
            }
            KnownHostsPending::SubmitExport => {
                "Export did not complete. Check the path and try again."
            }
            KnownHostsPending::Remove => "Remove did not complete. Try again.",
            KnownHostsPending::ClearAll => "Clear did not complete. Try again.",
        }
    }

    /// Inline failure with a worker-error detail appended.
    pub fn error_message(self, detail: &str) -> String {
        if detail.trim().is_empty() {
            return host_keys_tr(self.timeout_message()).to_owned();
        }
        let (en, zh) = match self {
            KnownHostsPending::SubmitAdd => {
                ("Could not add the host key: {0}", "添加主机密钥失败：{0}")
            }
            KnownHostsPending::SubmitImport => {
                ("Could not import host keys: {0}", "导入主机密钥失败：{0}")
            }
            KnownHostsPending::SubmitExport => {
                ("Could not export host keys: {0}", "导出主机密钥失败：{0}")
            }
            KnownHostsPending::Remove => (
                "Could not remove the host key: {0}",
                "移除主机密钥失败：{0}",
            ),
            KnownHostsPending::ClearAll => (
                "Could not clear the host keys: {0}",
                "清除主机密钥失败：{0}",
            ),
        };
        let template = if i18n::is_english() { en } else { zh };
        template.replace("{0}", detail.trim())
    }
}

/// Local row context-menu state (right-click on a key entry): the target key,
/// the window-space anchor point and the window viewport captured when the
/// menu opened (used to clamp the card inside the window).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct KnownHostsRowMenu {
    pub group: i32,
    pub entry: i32,
    pub anchor_x: f32,
    pub anchor_y: f32,
    pub viewport_width: f32,
    pub viewport_height: f32,
}

/// Estimated size `(width, height)` of the row-menu card: 200 px wide, two
/// 28 px items, one hairline separator (`my_1`), `gap_1` between the three
/// children and `p_1` padding. Used only to keep the card inside the viewport.
const KNOWN_HOSTS_ROW_MENU_SIZE: (f32, f32) = (200.0, 81.0);

/// Actions offered by the per-entry right-click menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnownHostsRowMenuAction {
    Edit,
    Remove,
}

/// Local state for the Known Hosts manager modal: local confirmation, focus,
/// pending Host call guard, inline errors and the three sub-dialog buffers.
#[derive(Debug, Clone)]
pub struct KnownHostsState {
    /// Whether the previous `sync` saw the manager open (local state seeded).
    pub rendered_open: bool,
    /// Local destructive confirmation (`Remove` / `ClearAll`), if pending.
    pub confirm: Option<KnownHostsConfirm>,
    /// Right-click context menu for one key entry (Edit / Remove), if open.
    pub row_menu: Option<KnownHostsRowMenu>,
    /// Snapshot of the row menu that just closed, kept only for the
    /// `CLOSE_MS` opacity fade-out. `row_menu` is already `None`; the ghost is
    /// non-interactive and never receives input.
    pub row_menu_closing: Option<KnownHostsRowMenu>,
    /// Monotonic id for each row-menu fade-out (fresh animation key and
    /// stale-timer guard).
    pub row_menu_close_serial: u64,
    /// Keyboard focus inside the manager (list / toolbar button).
    pub focus: KnownHostsFocus,
    /// Host call currently in flight, if any.
    pub pending: Option<KnownHostsPending>,
    /// When the in-flight call was dispatched (timeout anchor).
    pub pending_started: Option<Instant>,
    /// Inline failure (worker error / timeout), shown in the active layer.
    pub inline_error: Option<String>,
    /// Group count when the pending Remove / Clear call started.
    pub pending_baseline_groups: usize,
    /// Key count when the pending Remove / Clear call started.
    pub pending_baseline_keys: i32,
    /// Host error text already shown when a pending submit started. A retry
    /// that fails with the *same* text produces no observable projection
    /// change, so it is resolved by the timeout instead of immediately
    /// treating the stale error line as the answer to the new call.
    pub pending_error_baseline: String,
    /// Local Add-dialog text (authoritative while an echo is outstanding).
    pub add_text: String,
    /// Caret + selection of the Add buffer (char indices).
    pub add_text_caret: Caret,
    /// Local Import path buffer.
    pub import_path: String,
    /// Caret + selection of the Import path buffer (char indices).
    pub import_path_caret: Caret,
    /// Local Export path buffer.
    pub export_path: String,
    /// Caret + selection of the Export path buffer (char indices).
    pub export_path_caret: Caret,
    /// Whether the previous sync saw each Host sub-dialog open.
    pub rendered_add_open: bool,
    pub rendered_import_open: bool,
    pub rendered_export_open: bool,
    /// Last value sent to `update_host_keys_add_text` whose echo we await.
    pub pending_add_echo: Option<String>,
    /// Last value sent to `update_host_keys_import_path` whose echo we await.
    pub pending_import_echo: Option<String>,
    /// Last value sent to `update_host_keys_export_path` whose echo we await.
    pub pending_export_echo: Option<String>,
}

impl Default for KnownHostsState {
    fn default() -> Self {
        Self {
            rendered_open: false,
            confirm: None,
            row_menu: None,
            row_menu_closing: None,
            row_menu_close_serial: 0,
            focus: KnownHostsFocus::List,
            pending: None,
            pending_started: None,
            inline_error: None,
            pending_baseline_groups: 0,
            pending_baseline_keys: 0,
            pending_error_baseline: String::new(),
            add_text: String::new(),
            add_text_caret: Caret::default(),
            import_path: String::new(),
            import_path_caret: Caret::default(),
            export_path: String::new(),
            export_path_caret: Caret::default(),
            rendered_add_open: false,
            rendered_import_open: false,
            rendered_export_open: false,
            pending_add_echo: None,
            pending_import_echo: None,
            pending_export_echo: None,
        }
    }
}

impl KnownHostsState {
    /// Synchronize local state with the Host projection.
    pub fn sync(&mut self, view: &KnownHostsView) {
        self.sync_at(view, Instant::now());
    }

    /// [`Self::sync`] with an explicit clock (unit tests).
    pub fn sync_at(&mut self, view: &KnownHostsView, now: Instant) {
        if !view.visible {
            self.clear();
            return;
        }
        if !self.rendered_open {
            // Fresh open: drop every transient flag from a previous session.
            self.rendered_open = true;
            self.confirm = None;
            self.row_menu = None;
            self.row_menu_closing = None;
            self.focus = KnownHostsFocus::List;
            self.pending = None;
            self.pending_started = None;
            self.inline_error = None;
            self.pending_baseline_groups = 0;
            self.pending_baseline_keys = 0;
            self.pending_error_baseline.clear();
            self.rendered_add_open = false;
            self.rendered_import_open = false;
            self.rendered_export_open = false;
            self.add_text.clear();
            self.add_text_caret = Caret::default();
            self.import_path.clear();
            self.import_path_caret = Caret::default();
            self.export_path.clear();
            self.export_path_caret = Caret::default();
            self.pending_add_echo = None;
            self.pending_import_echo = None;
            self.pending_export_echo = None;
        } else {
            self.resolve_pending_from_view(view);
        }
        self.sync_add_buffer(view);
        self.sync_import_buffer(view);
        self.sync_export_buffer(view);
        self.observe_timeout(now);
    }

    /// Resolve the in-flight call from the Host projection only.
    fn resolve_pending_from_view(&mut self, view: &KnownHostsView) {
        let Some(pending) = self.pending else {
            return;
        };
        let resolved = match pending {
            KnownHostsPending::SubmitAdd => {
                !view.add_visible
                    || (!view.add_error_text.trim().is_empty()
                        && view.add_error_text != self.pending_error_baseline)
            }
            KnownHostsPending::SubmitImport => {
                !view.import_visible
                    || (!view.import_error_text.trim().is_empty()
                        && view.import_error_text != self.pending_error_baseline)
            }
            KnownHostsPending::SubmitExport => {
                !view.export_visible
                    || (!view.export_error_text.trim().is_empty()
                        && view.export_error_text != self.pending_error_baseline)
            }
            KnownHostsPending::Remove => {
                view.groups.len() != self.pending_baseline_groups
                    || view.key_count != self.pending_baseline_keys
            }
            KnownHostsPending::ClearAll => {
                view.groups.is_empty() && view.key_count <= 0
                    || view.key_count < self.pending_baseline_keys
                    || view.groups.len() < self.pending_baseline_groups
            }
        };
        if resolved {
            self.pending = None;
            self.pending_started = None;
            self.inline_error = None;
            if matches!(
                pending,
                KnownHostsPending::Remove | KnownHostsPending::ClearAll
            ) {
                self.confirm = None;
            }
        }
    }

    fn sync_add_buffer(&mut self, view: &KnownHostsView) {
        if !view.add_visible {
            self.rendered_add_open = false;
            self.add_text.clear();
            self.add_text_caret = Caret::default();
            self.pending_add_echo = None;
            return;
        }
        if !self.rendered_add_open {
            self.rendered_add_open = true;
            self.add_text = view.add_text.clone();
            self.add_text_caret = Caret::end_of(&self.add_text);
            self.pending_add_echo = None;
            return;
        }
        match &self.pending_add_echo {
            Some(expected) if view.add_text == *expected => {
                self.pending_add_echo = None;
            }
            Some(_) => {}
            None => {
                if self.add_text != view.add_text {
                    self.add_text = view.add_text.clone();
                    self.add_text_caret = Caret::end_of(&self.add_text);
                }
            }
        }
    }

    fn sync_import_buffer(&mut self, view: &KnownHostsView) {
        if !view.import_visible {
            self.rendered_import_open = false;
            self.import_path.clear();
            self.import_path_caret = Caret::default();
            self.pending_import_echo = None;
            return;
        }
        if !self.rendered_import_open {
            self.rendered_import_open = true;
            self.import_path = view.import_path_text.clone();
            self.import_path_caret = Caret::end_of(&self.import_path);
            self.pending_import_echo = None;
            return;
        }
        match &self.pending_import_echo {
            Some(expected) if view.import_path_text == *expected => {
                self.pending_import_echo = None;
            }
            Some(_) => {}
            None => {
                if self.import_path != view.import_path_text {
                    self.import_path = view.import_path_text.clone();
                    self.import_path_caret = Caret::end_of(&self.import_path);
                }
            }
        }
    }

    fn sync_export_buffer(&mut self, view: &KnownHostsView) {
        if !view.export_visible {
            self.rendered_export_open = false;
            self.export_path.clear();
            self.export_path_caret = Caret::default();
            self.pending_export_echo = None;
            return;
        }
        if !self.rendered_export_open {
            self.rendered_export_open = true;
            self.export_path = view.export_path_text.clone();
            self.export_path_caret = Caret::end_of(&self.export_path);
            self.pending_export_echo = None;
            return;
        }
        match &self.pending_export_echo {
            Some(expected) if view.export_path_text == *expected => {
                self.pending_export_echo = None;
            }
            Some(_) => {}
            None => {
                if self.export_path != view.export_path_text {
                    self.export_path = view.export_path_text.clone();
                    self.export_path_caret = Caret::end_of(&self.export_path);
                }
            }
        }
    }

    /// Close the row menu logically while keeping its last geometry as the
    /// non-interactive fade-out ghost for `CLOSE_MS`. Closing an already
    /// closed menu does not restart the fade.
    pub fn close_row_menu(&mut self) {
        if let Some(menu) = self.row_menu.take() {
            self.row_menu_close_serial = self.row_menu_close_serial.wrapping_add(1);
            self.row_menu_closing = Some(menu);
        }
    }

    /// Open the row menu for one entry, replacing (and snapshotting for its
    /// fade-out ghost) any menu that is already open.
    pub fn open_row_menu(&mut self, menu: KnownHostsRowMenu) {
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

    /// Drop the fade-out ghost (deadline reached, reduce_motion or close).
    pub fn clear_row_menu_closing(&mut self) {
        self.row_menu_closing = None;
    }

    /// Clear every buffer and transient flag (manager closed).
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Current text of one sub-dialog field.
    #[must_use]
    pub fn field_text(&self, kind: KnownHostsSubdialog) -> &str {
        match kind {
            KnownHostsSubdialog::Add => &self.add_text,
            KnownHostsSubdialog::Import => &self.import_path,
            KnownHostsSubdialog::Export => &self.export_path,
        }
    }

    /// Caret + selection of one sub-dialog field (char indices, for painting and
    /// tests).
    #[must_use]
    pub fn field_caret(&self, kind: KnownHostsSubdialog) -> Caret {
        match kind {
            KnownHostsSubdialog::Add => self.add_text_caret,
            KnownHostsSubdialog::Import => self.import_path_caret,
            KnownHostsSubdialog::Export => self.export_path_caret,
        }
    }

    /// Context-menu capability snapshot for the active sub-dialog field
    /// (task-89). Known Hosts buffers are non-secret (target entry, import /
    /// export paths): Cut / Copy are allowed whenever a selection exists; edits
    /// are disabled while a Host call is pending or no sub-dialog is open.
    #[must_use]
    pub fn text_menu_caps(
        &self,
        view: &KnownHostsView,
    ) -> crate::view::text_context_menu::TextMenuCaps {
        use crate::view::text_context_menu::TextMenuCaps;
        if self.pending.is_some() {
            return TextMenuCaps::default();
        }
        let Some(kind) = known_hosts_active_subdialog(view) else {
            return TextMenuCaps::default();
        };
        TextMenuCaps {
            has_selection: self.field_caret(kind).has_selection(),
            has_text: !self.field_text(kind).is_empty(),
            editable: true,
            masked: false,
            paste_available: false,
        }
    }

    fn field_parts_mut(&mut self, kind: KnownHostsSubdialog) -> (&mut String, &mut Caret) {
        match kind {
            KnownHostsSubdialog::Add => (&mut self.add_text, &mut self.add_text_caret),
            KnownHostsSubdialog::Import => (&mut self.import_path, &mut self.import_path_caret),
            KnownHostsSubdialog::Export => (&mut self.export_path, &mut self.export_path_caret),
        }
    }

    /// Record that the field now differs from the Host projection: await the
    /// echo of the new full value and drop a stale inline failure.
    fn note_field_edit(&mut self, kind: KnownHostsSubdialog) {
        self.inline_error = None;
        match kind {
            KnownHostsSubdialog::Add => self.pending_add_echo = Some(self.add_text.clone()),
            KnownHostsSubdialog::Import => {
                self.pending_import_echo = Some(self.import_path.clone())
            }
            KnownHostsSubdialog::Export => {
                self.pending_export_echo = Some(self.export_path.clone())
            }
        }
    }

    /// Insert typed / pasted single-line text at the field's caret (replacing
    /// any selection); records the expected Host echo. Returns `true` when the
    /// buffer changed.
    pub fn append_text(&mut self, kind: KnownHostsSubdialog, text: &str) -> bool {
        let filtered = filter_single_line_input(text);
        if filtered.is_empty() {
            return false;
        }
        let (buffer, caret) = self.field_parts_mut(kind);
        if !text_edit::insert(buffer, caret, &filtered) {
            return false;
        }
        self.note_field_edit(kind);
        true
    }

    /// Backspace in a field: remove the selection, or the character before the
    /// caret. Returns `true` when something was removed.
    pub fn backspace(&mut self, kind: KnownHostsSubdialog) -> bool {
        let (buffer, caret) = self.field_parts_mut(kind);
        if !text_edit::backspace(buffer, caret) {
            return false;
        }
        self.note_field_edit(kind);
        true
    }

    /// Delete forward in a field: remove the selection, or the character at the
    /// caret. Returns `true` when something was removed.
    pub fn delete_text(&mut self, kind: KnownHostsSubdialog) -> bool {
        let (buffer, caret) = self.field_parts_mut(kind);
        if !text_edit::delete(buffer, caret) {
            return false;
        }
        self.note_field_edit(kind);
        true
    }

    /// Move the field's caret (Left/Right/Home/End/word jumps); with `extend`
    /// (Shift held) the selection anchor is kept. Local only.
    pub fn move_caret(&mut self, kind: KnownHostsSubdialog, motion: Motion, extend: bool) -> bool {
        let (buffer, caret) = self.field_parts_mut(kind);
        text_edit::move_caret(buffer, caret, motion, extend)
    }

    /// Select all text in a field (Ctrl+A).
    pub fn select_all(&mut self, kind: KnownHostsSubdialog) -> bool {
        let (buffer, caret) = self.field_parts_mut(kind);
        text_edit::select_all(buffer, caret)
    }

    /// Selected text of a field (Ctrl+C), if any.
    #[must_use]
    pub fn copy_selection(&self, kind: KnownHostsSubdialog) -> Option<String> {
        self.field_caret(kind)
            .selection(self.field_text(kind))
            .map(str::to_owned)
    }

    /// Cut the field's selection (Ctrl+X): returns the removed text.
    pub fn cut_selection(&mut self, kind: KnownHostsSubdialog) -> Option<String> {
        let (buffer, caret) = self.field_parts_mut(kind);
        let cut = text_edit::cut(buffer, caret)?;
        self.note_field_edit(kind);
        Some(cut)
    }

    /// Append typed / pasted single-line text to the Add buffer (at its caret,
    /// replacing any selection). Returns `true` when the buffer changed.
    pub fn append_add_text(&mut self, text: &str) -> bool {
        self.append_text(KnownHostsSubdialog::Add, text)
    }

    pub fn backspace_add_text(&mut self) -> bool {
        self.backspace(KnownHostsSubdialog::Add)
    }

    pub fn append_import_path(&mut self, text: &str) -> bool {
        self.append_text(KnownHostsSubdialog::Import, text)
    }

    pub fn backspace_import_path(&mut self) -> bool {
        self.backspace(KnownHostsSubdialog::Import)
    }

    pub fn append_export_path(&mut self, text: &str) -> bool {
        self.append_text(KnownHostsSubdialog::Export, text)
    }

    pub fn backspace_export_path(&mut self) -> bool {
        self.backspace(KnownHostsSubdialog::Export)
    }

    /// Can the active sub-dialog be submitted? Mirrors the Slint button
    /// enablement (`text != ""`); the Host still validates every entry.
    pub fn subdialog_can_submit(&self, view: &KnownHostsView) -> bool {
        if self.pending.is_some() {
            return false;
        }
        match known_hosts_active_subdialog(view) {
            Some(KnownHostsSubdialog::Add) => !self.add_text.trim().is_empty(),
            Some(KnownHostsSubdialog::Import) => !self.import_path.trim().is_empty(),
            Some(KnownHostsSubdialog::Export) => !self.export_path.trim().is_empty(),
            None => false,
        }
    }

    /// Start a pending submit for the active sub-dialog. `false` when nothing
    /// is open, the field is empty or a call is already in flight.
    pub fn begin_submit(&mut self, view: &KnownHostsView, now: Instant) -> bool {
        if !self.subdialog_can_submit(view) {
            return false;
        }
        let pending = match known_hosts_active_subdialog(view) {
            Some(KnownHostsSubdialog::Add) => KnownHostsPending::SubmitAdd,
            Some(KnownHostsSubdialog::Import) => KnownHostsPending::SubmitImport,
            Some(KnownHostsSubdialog::Export) => KnownHostsPending::SubmitExport,
            None => return false,
        };
        self.pending_error_baseline = match pending {
            KnownHostsPending::SubmitAdd => view.add_error_text.clone(),
            KnownHostsPending::SubmitImport => view.import_error_text.clone(),
            KnownHostsPending::SubmitExport => view.export_error_text.clone(),
            KnownHostsPending::Remove | KnownHostsPending::ClearAll => String::new(),
        };
        self.pending = Some(pending);
        self.pending_started = Some(now);
        self.inline_error = None;
        true
    }

    /// Start a pending Remove call after the local confirmation was accepted.
    /// Requires a valid Host selection and no call in flight.
    pub fn begin_remove(&mut self, view: &KnownHostsView, now: Instant) -> bool {
        if self.pending.is_some() || view.selected_index().is_none() {
            return false;
        }
        self.pending = Some(KnownHostsPending::Remove);
        self.pending_started = Some(now);
        self.pending_baseline_groups = view.groups.len();
        self.pending_baseline_keys = view.key_count;
        self.inline_error = None;
        self.confirm = None;
        true
    }

    /// Start a pending Clear All call after the local confirmation was
    /// accepted. Requires at least one saved key and no call in flight.
    pub fn begin_clear_all(&mut self, view: &KnownHostsView, now: Instant) -> bool {
        if self.pending.is_some() || !view.has_keys() {
            return false;
        }
        self.pending = Some(KnownHostsPending::ClearAll);
        self.pending_started = Some(now);
        self.pending_baseline_groups = view.groups.len();
        self.pending_baseline_keys = view.key_count;
        self.inline_error = None;
        self.confirm = None;
        true
    }

    /// Resolve an in-flight call from the worker's failure status text
    /// (`"<method>: <detail>"`). Other status sentences are ignored.
    pub fn observe_status(&mut self, status_text: &str) {
        let Some(pending) = self.pending else {
            return;
        };
        let trimmed = status_text.trim();
        let Some(rest) = trimmed.strip_prefix(pending.host_method()) else {
            return;
        };
        let Some(detail) = rest.strip_prefix(':') else {
            return;
        };
        self.pending = None;
        self.pending_started = None;
        self.inline_error = Some(pending.error_message(detail.trim()));
        if matches!(
            pending,
            KnownHostsPending::Remove | KnownHostsPending::ClearAll
        ) {
            self.confirm = None;
        }
    }

    /// Drop an in-flight call that has not resolved within
    /// [`KNOWN_HOSTS_TIMEOUT`]; the active layer stays open with an inline
    /// failure and nothing is assumed changed.
    pub fn observe_timeout(&mut self, now: Instant) {
        let Some(pending) = self.pending else {
            return;
        };
        let expired = self
            .pending_started
            .is_some_and(|started| now.saturating_duration_since(started) >= KNOWN_HOSTS_TIMEOUT);
        if expired {
            self.pending = None;
            self.pending_started = None;
            self.inline_error = Some(host_keys_tr(pending.timeout_message()).to_owned());
        }
    }
}

/// Keep only printable single-line characters (drops newlines, tabs, NUL and
/// every other control character; Unicode is preserved).
fn filter_single_line_input(text: &str) -> String {
    text.chars()
        .filter(|character| !character.is_control())
        .collect()
}

// ---------------------------------------------------------------------------
// Keyboard router (pure)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KnownHostsKeyMods {
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    pub platform: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KnownHostsKeyIntent {
    /// Swallow the key, do nothing.
    Ignore,
    /// Esc while the row context menu is open: close only the menu.
    DismissRowMenu,
    /// Esc in the manager: `close_host_keys_manager`.
    CloseManager,
    /// Esc / cancel in the local destructive confirmation: no Host call.
    CancelConfirm,
    /// Esc / cancel in the active Host sub-dialog (calls its close/cancel
    /// method; the manager stays open).
    CancelSubdialog,
    /// Enter / Save in the active sub-dialog.
    SubmitSubdialog,
    AppendText(String),
    Backspace,
    /// Delete forward in the active sub-dialog field.
    Delete,
    /// Ctrl+V into the active sub-dialog field.
    Paste,
    /// Ctrl+A: select the whole active sub-dialog field.
    SelectAll,
    /// Ctrl+C: copy the active field's selection to the clipboard.
    Copy,
    /// Ctrl+X: cut the active field's selection to the clipboard.
    Cut,
    /// Move the caret in the active sub-dialog field (`extend` = Shift held).
    MoveCaret(Motion, bool),
    FocusNext,
    FocusPrev,
    /// Move the Host selection by `delta` entries (Up = -1, Down = +1).
    MoveSelection(isize),
    /// Enter / Space on the focused manager toolbar button.
    ActivateFocus,
}

/// Pure key router: maps a keydown plus the current view / local state to one
/// intent. Every key in every Known Hosts layer yields an intent (never leaks);
/// pending calls and the destructive confirmation deliberately produce only
/// safe intents (no submit / confirm on Enter).
#[must_use]
pub fn known_hosts_key_intent(
    view: &KnownHostsView,
    state: &KnownHostsState,
    key: &str,
    key_char: Option<&str>,
    prefer_character_input: bool,
    mods: KnownHostsKeyMods,
) -> KnownHostsKeyIntent {
    if state.pending.is_some() {
        return KnownHostsKeyIntent::Ignore;
    }
    // Row context menu: only Esc dismisses it; it owns the keyboard while open
    // so no key leaks to the manager behind it.
    if state.row_menu.is_some() {
        return match key {
            "escape" | "esc" => KnownHostsKeyIntent::DismissRowMenu,
            _ => KnownHostsKeyIntent::Ignore,
        };
    }
    let confirmation = state.confirm.is_some();
    let subdialog = known_hosts_active_subdialog(view).is_some();
    let editable = !confirmation && subdialog;

    // Dead keys / compose starts follow the other GPUI modals: only AltGr
    // (Ctrl+Alt) appends its produced character; compose starts are swallowed.
    if let Some(text) =
        quick_connect_prefer_text(prefer_character_input, mods.control, mods.alt, key_char)
    {
        return match (editable, text) {
            (true, Some(text)) => KnownHostsKeyIntent::AppendText(text.to_owned()),
            _ => KnownHostsKeyIntent::Ignore,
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
                return KnownHostsKeyIntent::Paste;
            }
            if letter('a') {
                return KnownHostsKeyIntent::SelectAll;
            }
            if letter('c') {
                return KnownHostsKeyIntent::Copy;
            }
            if letter('x') {
                return KnownHostsKeyIntent::Cut;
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
                return KnownHostsKeyIntent::MoveCaret(motion, mods.shift);
            }
        }
        return KnownHostsKeyIntent::Ignore;
    }

    if confirmation {
        // Destructive confirmation: Esc cancels locally. Enter / Space / Tab /
        // printable keys do nothing — only the red button (mouse click) can
        // commit the Host call.
        return match key {
            "escape" | "esc" => KnownHostsKeyIntent::CancelConfirm,
            _ => KnownHostsKeyIntent::Ignore,
        };
    }

    if subdialog {
        return match key {
            "escape" | "esc" => KnownHostsKeyIntent::CancelSubdialog,
            "enter" | "return" => KnownHostsKeyIntent::SubmitSubdialog,
            "backspace" | "bs" => KnownHostsKeyIntent::Backspace,
            "delete" | "del" => KnownHostsKeyIntent::Delete,
            "left" | "arrowleft" | "arrow_left" => {
                KnownHostsKeyIntent::MoveCaret(Motion::Left, mods.shift)
            }
            "right" | "arrowright" | "arrow_right" => {
                KnownHostsKeyIntent::MoveCaret(Motion::Right, mods.shift)
            }
            "home" => KnownHostsKeyIntent::MoveCaret(Motion::Home, mods.shift),
            "end" => KnownHostsKeyIntent::MoveCaret(Motion::End, mods.shift),
            "space" => KnownHostsKeyIntent::AppendText(" ".to_owned()),
            _ => {
                if let Some(text) = key_char.filter(|text| !text.is_empty()) {
                    KnownHostsKeyIntent::AppendText(text.to_owned())
                } else if key.chars().count() == 1 {
                    KnownHostsKeyIntent::AppendText(key.to_owned())
                } else {
                    KnownHostsKeyIntent::Ignore
                }
            }
        };
    }

    // Manager card (list + toolbar).
    match key {
        "escape" | "esc" => KnownHostsKeyIntent::CloseManager,
        "tab" => {
            if mods.shift {
                KnownHostsKeyIntent::FocusPrev
            } else {
                KnownHostsKeyIntent::FocusNext
            }
        }
        "down" | "arrowdown" | "arrow_down" => KnownHostsKeyIntent::MoveSelection(1),
        "up" | "arrowup" | "arrow_up" => KnownHostsKeyIntent::MoveSelection(-1),
        "enter" | "return" | "space" => KnownHostsKeyIntent::ActivateFocus,
        _ => KnownHostsKeyIntent::Ignore,
    }
}

/// Next Host selection for a `delta` move over the flattened entries
/// (wrapping). `None` when no entry exists.
#[must_use]
pub fn known_hosts_next_selection(view: &KnownHostsView, delta: isize) -> Option<(i32, i32)> {
    let entries = view.flattened_entries();
    if entries.is_empty() {
        return None;
    }
    let len = entries.len() as isize;
    let current = entries
        .iter()
        .position(|&(group, entry)| group == view.selected_group && entry == view.selected_entry);
    let next = match current {
        Some(position) => ((position as isize + delta).rem_euclid(len)) as usize,
        None if delta >= 0 => 0,
        None => (len - 1) as usize,
    };
    Some(entries[next])
}

/// Cycle keyboard focus across [`KNOWN_HOSTS_FOCUS_ORDER`].
#[must_use]
pub fn known_hosts_next_focus(current: KnownHostsFocus, forward: bool) -> KnownHostsFocus {
    let index = KNOWN_HOSTS_FOCUS_ORDER
        .iter()
        .position(|candidate| *candidate == current)
        .unwrap_or(0) as isize;
    let len = KNOWN_HOSTS_FOCUS_ORDER.len() as isize;
    let delta = if forward { 1 } else { -1 };
    KNOWN_HOSTS_FOCUS_ORDER[((index + delta).rem_euclid(len)) as usize]
}

// ---------------------------------------------------------------------------
// Confirmation copy
// ---------------------------------------------------------------------------

/// Title of the local destructive confirmation.
#[must_use]
pub fn known_hosts_confirm_title(confirm: KnownHostsConfirm) -> &'static str {
    match confirm {
        KnownHostsConfirm::Remove => host_keys_tr("Remove saved host key"),
        KnownHostsConfirm::ClearAll => host_keys_tr("Clear all known hosts"),
    }
}

/// Red button label of the local destructive confirmation.
#[must_use]
pub fn known_hosts_confirm_button_label(confirm: KnownHostsConfirm) -> &'static str {
    match confirm {
        KnownHostsConfirm::Remove => host_keys_tr("Remove"),
        KnownHostsConfirm::ClearAll => host_keys_tr("Clear All"),
    }
}

/// Message of the local destructive confirmation. Remove mirrors the Host
/// warning: it deletes the whole selected `host:port` group, not just the
/// selected algorithm entry.
#[must_use]
pub fn known_hosts_confirm_message(confirm: KnownHostsConfirm, view: &KnownHostsView) -> String {
    let english = i18n::is_english();
    match confirm {
        KnownHostsConfirm::Remove => match view.selected_group_ref() {
            Some(group) => {
                if english {
                    format!(
                        "Remove all saved keys for {}? This deletes the whole group ({} keys), not just the selected key, and cannot be undone.",
                        group.label(),
                        group.entries.len()
                    )
                } else {
                    format!(
                        "移除 {} 的全部已保存密钥？这会删除整个组（{} 个密钥），而不仅是选中的密钥，且无法撤销。",
                        group.label(),
                        group.entries.len()
                    )
                }
            }
            None => if english {
                "Remove all saved keys for the selected host? This cannot be undone."
            } else {
                "移除所选主机的全部已保存密钥？此操作无法撤销。"
            }
            .to_owned(),
        },
        KnownHostsConfirm::ClearAll => {
            if english {
                format!(
                    "Remove all {} saved host keys from disk? This cannot be undone.",
                    view.displayed_key_count()
                )
            } else {
                format!(
                    "从磁盘移除全部 {} 个已保存的主机密钥？此操作无法撤销。",
                    view.displayed_key_count()
                )
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Visual helpers (v2 Theme; same idiom as the other GPUI modal cards)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HostKeysButtonKind {
    Primary,
    Secondary,
    Critical,
}

fn host_keys_close_button(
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
                cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
            )
            .on_click(cx.listener(move |this, _ev, window, cx| {
                cx.stop_propagation();
                on_click(this, window, cx);
            }));
    } else {
        el = el.opacity(0.35).cursor_not_allowed();
    }
    el
}

#[allow(clippy::too_many_arguments)]
fn host_keys_button(
    id: &'static str,
    label: &'static str,
    kind: HostKeysButtonKind,
    enabled: bool,
    focused: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let mut button = div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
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
        HostKeysButtonKind::Primary => button
            .bg(theme.accent)
            .text_color(theme.accent_text)
            .font_weight(FontWeight::SEMIBOLD)
            .border_color(if focused {
                theme.focus_ring
            } else {
                theme.accent
            }),
        HostKeysButtonKind::Secondary => button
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
        HostKeysButtonKind::Critical => button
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
                HostKeysButtonKind::Primary => style.bg(theme.accent_hover),
                HostKeysButtonKind::Secondary => style
                    .bg(theme.control_hover_bg)
                    .text_color(theme.text_primary),
                HostKeysButtonKind::Critical => style.opacity(0.9),
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
            )
            .on_click(cx.listener(move |this, _ev, window, cx| {
                cx.stop_propagation();
                on_click(this, window, cx);
            }));
    } else {
        button = button.opacity(0.5).cursor_not_allowed();
    }
    // E4: delayed hover hint mirrors the localized accessible label.
    accessibility::with_tooltip(button.child(label), SharedString::from(label), theme)
}

/// Shared 30px Ink & Paper form button for the Known Hosts add / edit
/// sub-dialog. Keyboard focus stays on the sub-dialog field (Enter submits,
/// Esc cancels), so the button itself never carries a focus ring state.
fn known_hosts_form_button(
    id: &'static str,
    label: &'static str,
    tone: settings_style::FormButtonTone,
    enabled: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let text = SharedString::from(label);
    let button = settings_style::form_button(
        SharedString::from(id),
        text.clone(),
        text.clone(),
        tone,
        false,
        enabled,
        theme,
        cx,
        on_click,
    );
    accessibility::with_tooltip(button, text, theme)
}

/// Square 28 px icon-only toolbar button with the same v2 styling, disabled
/// semantics and delayed tooltip as [`host_keys_button`].
#[allow(clippy::too_many_arguments)]
fn host_keys_icon_button(
    id: &'static str,
    icon_name: &'static str,
    label: &'static str,
    kind: HostKeysButtonKind,
    enabled: bool,
    focused: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let (bg, fg, border) = match kind {
        HostKeysButtonKind::Primary => (
            theme.accent,
            theme.accent_text,
            if focused {
                theme.focus_ring
            } else {
                theme.accent
            },
        ),
        HostKeysButtonKind::Secondary => (
            if focused && enabled {
                theme.accent_soft
            } else {
                theme.control_bg
            },
            if focused && enabled {
                theme.text_primary
            } else {
                theme.text_secondary
            },
            if focused && enabled {
                theme.focus_ring
            } else {
                theme.border
            },
        ),
        HostKeysButtonKind::Critical => (
            theme.critical,
            theme.accent_text,
            if focused && enabled {
                theme.focus_ring
            } else {
                theme.critical
            },
        ),
    };
    let mut button = div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .aria_disabled(!enabled)
        .w(px(28.0))
        .h(px(28.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_md()
        .border_1()
        .bg(bg)
        .border_color(border)
        .child(icons::icon(icon_name, 16.0, fg));
    if enabled {
        button = button
            .cursor_pointer()
            .hover(move |style| match kind {
                HostKeysButtonKind::Primary => style.bg(theme.accent_hover),
                HostKeysButtonKind::Secondary => style.bg(theme.control_hover_bg),
                HostKeysButtonKind::Critical => style.opacity(0.9),
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
            )
            .on_click(cx.listener(move |this, _ev, window, cx| {
                cx.stop_propagation();
                on_click(this, window, cx);
            }));
    } else {
        button = button.opacity(0.5).cursor_not_allowed();
    }
    // Delayed hover hint mirrors the localized accessible label.
    accessibility::with_tooltip(button, SharedString::from(label), theme)
}

/// Visual body of one row-menu entry. It carries no role / a11y node, no
/// hover style, no cursor and no listeners, so it can be reused by the
/// non-interactive fade-out ghost without becoming hit-testable.
fn host_keys_menu_item_visual(
    id: &'static str,
    label: &'static str,
    danger: bool,
    theme: &Theme,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .h(px(28.0))
        .px_3()
        .rounded_sm()
        .text_xs()
        .text_color(if danger {
            theme.critical
        } else {
            theme.text_primary
        })
        .child(label)
}

fn host_keys_menu_item(
    id: &'static str,
    label: &'static str,
    danger: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    host_keys_menu_item_visual(id, label, danger, theme)
        .role(Role::MenuItem)
        .aria_label(label)
        .cursor_pointer()
        .hover(move |style| style.bg(theme.hover_bg))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _ev, window, cx| {
                cx.stop_propagation();
                on_click(this, window, cx);
            }),
        )
}

fn host_keys_detail_row(label: &'static str, value: &str, mono: bool, theme: &Theme) -> Div {
    let value = div()
        .flex_1()
        .min_w_0()
        .whitespace_normal()
        .text_size(px(12.0))
        .text_color(theme.text_primary)
        .when(mono, |el| el.font_family("Consolas"))
        .child(SharedString::from(value.to_owned()));
    div()
        .flex()
        .flex_row()
        .items_start()
        .gap_3()
        .w_full()
        .min_w_0()
        .flex_none()
        .child(
            div()
                .w(px(84.0))
                .flex_none()
                .text_xs()
                .text_color(theme.text_muted)
                .child(host_keys_tr(label)),
        )
        .child(value)
}

fn host_keys_error_line(text: &str, theme: &Theme) -> Div {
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

fn host_keys_hint(text: impl Into<SharedString>, theme: &Theme) -> Div {
    div()
        .w_full()
        .min_w_0()
        .whitespace_normal()
        .flex_none()
        .text_xs()
        .text_color(theme.text_muted)
        .child(text.into())
}

/// Read-only display for one of the sub-dialog single-line fields. Keyboard
/// input is routed by the modal key handler, so the field is always the
/// focused target and shows the accent focus border + caret.
fn host_keys_input_field(
    id: &'static str,
    value: &str,
    caret: Caret,
    placeholder: &'static str,
    aria_label: &'static str,
    tall: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let mut el = div()
        .id(id)
        .role(Role::TextInput)
        .aria_label(aria_label)
        .aria_placeholder(placeholder);
    if !value.is_empty() {
        el = el.aria_value(SharedString::from(value.to_owned()));
    }
    let mut el = el
        .flex()
        .flex_row()
        .items_start()
        .gap_1()
        .w_full()
        .min_h(px(if tall { 118.0 } else { 32.0 }))
        .when(tall, |el| {
            el.px(px(10.0))
                .py(px(10.0))
                .rounded(px(settings_style::FORM_RADIUS))
        })
        .when(!tall, |el| el.px_3().py_2().rounded_md())
        .bg(theme.input_bg)
        .border_1()
        .border_color(theme.focus_ring)
        .cursor_text();
    // Stage F / task-4: while an inline IME preedit is painted, keep the caret
    // row instead of the placeholder so composing text is visible.
    let painting_preedit = super::ime_preedit::is_painting();
    if value.is_empty() && !painting_preedit {
        el = el.child(div().flex_none().w(px(1.0)).h(px(16.0)).bg(theme.accent));
        el = el.child(
            div()
                .flex_1()
                .min_w_0()
                .when(!tall, |el| el.truncate())
                .whitespace_normal()
                .when(tall, |el| el.text_size(px(13.0)))
                .when(!tall, |el| el.text_sm())
                .text_color(theme.text_muted)
                .child(placeholder),
        );
    } else if tall {
        // The Add box is a tall paste target, but its buffer is single-line
        // (controls filtered): paint the shared caret/selection row so typing
        // and paste edit at the caret inside the same tall container.
        el = el.child(
            text_edit::line_with_caret(
                value,
                caret,
                13.0,
                theme.text_primary,
                theme.accent,
                theme.accent.opacity(0.32),
            )
            .font_family("Consolas"),
        );
    } else {
        el = el.child(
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
    }
    // Right-click opens the shared text-field menu for the active sub-dialog
    // field (task-89). The menu's synthetic Ctrl+A/C/X/V keys route through the
    // modal key handler to the same shared text_edit model.
    el = el.on_mouse_down(
        MouseButton::Right,
        cx.listener(|this, ev: &gpui::MouseDownEvent, _window, cx| {
            cx.stop_propagation();
            this.open_text_context_menu(
                crate::view::text_context_menu::TextMenuTarget::KnownHostsField,
                ev.position.x.as_f32(),
                ev.position.y.as_f32(),
                cx,
            );
        }),
    );
    el
}

fn host_keys_scrim(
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

// ---------------------------------------------------------------------------
// ShellView integration: state + dispatch helpers
// ---------------------------------------------------------------------------

impl ShellView {
    /// The Host owns `host_keys_modal_visible`; the projection carries rows
    /// even while hidden, so every render / key / input gate checks this.
    pub(crate) fn known_hosts_visible(&self) -> bool {
        self.state().known_hosts.visible
    }

    /// Resolve a pending call / timeout from the latest worker status text.
    pub(crate) fn observe_known_hosts_status(&mut self) {
        let status_text = self.state().status.status_text.clone();
        let now = Instant::now();
        self.known_hosts.observe_status(&status_text);
        self.known_hosts.observe_timeout(now);
    }

    /// Dispatch one Host action from the manager while no call is in flight.
    fn known_hosts_emit(
        &mut self,
        action: ShellAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.known_hosts.pending.is_some() {
            return;
        }
        self.known_hosts.inline_error = None;
        self.dispatch(action, window, cx);
        cx.notify();
    }

    /// Esc / × / backdrop / Close on the manager: Host `close_host_keys_manager`.
    fn known_hosts_request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.known_hosts.pending.is_some() {
            return;
        }
        self.known_hosts.confirm = None;
        self.known_hosts.close_row_menu();
        self.known_hosts_emit(close_known_hosts_manager_action(), window, cx);
    }

    /// Open the per-entry context menu (right-click) and select that key
    /// through the Host so follow-up Edit / Remove target the same entry.
    fn known_hosts_open_row_menu(
        &mut self,
        group: i32,
        entry: i32,
        anchor_x: f32,
        anchor_y: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.state().known_hosts.clone();
        if self.known_hosts.pending.is_some()
            || self.known_hosts.confirm.is_some()
            || known_hosts_active_subdialog(&view).is_some()
            || !view.has_entry_at(group, entry)
        {
            return;
        }
        self.known_hosts.focus = KnownHostsFocus::List;
        let viewport = window.viewport_size();
        self.known_hosts.open_row_menu(KnownHostsRowMenu {
            group,
            entry,
            anchor_x,
            anchor_y,
            viewport_width: viewport.width.as_f32(),
            viewport_height: viewport.height.as_f32(),
        });
        self.known_hosts_select(group, entry, window, cx);
        cx.notify();
    }

    /// Execute one row context-menu action on the right-clicked key.
    fn known_hosts_row_menu_action(
        &mut self,
        action: KnownHostsRowMenuAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = self.known_hosts.row_menu else {
            return;
        };
        self.known_hosts.close_row_menu();
        cx.notify();
        let view = self.state().known_hosts.clone();
        if self.known_hosts.pending.is_some()
            || self.known_hosts.confirm.is_some()
            || known_hosts_active_subdialog(&view).is_some()
            || !view.has_entry_at(menu.group, menu.entry)
        {
            return;
        }
        match action {
            KnownHostsRowMenuAction::Edit => self.known_hosts_emit(
                open_host_keys_edit_dialog_action(menu.group, menu.entry),
                window,
                cx,
            ),
            KnownHostsRowMenuAction::Remove => {
                // The Host selection follows the right-click; the red
                // confirmation still gates the actual remove call.
                self.known_hosts_select(menu.group, menu.entry, window, cx);
                self.known_hosts.inline_error = None;
                self.known_hosts.confirm = Some(KnownHostsConfirm::Remove);
                cx.notify();
            }
        }
    }

    /// Mouse click or keyboard activation of a manager toolbar button.
    fn known_hosts_activate_button(
        &mut self,
        button: KnownHostsToolbarButton,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.state().known_hosts.clone();
        let pending = self.known_hosts.pending.is_some();
        if self.known_hosts.confirm.is_some()
            || known_hosts_active_subdialog(&view).is_some()
            || !known_hosts_toolbar_enabled(&view, pending, button)
        {
            return;
        }
        match button {
            KnownHostsToolbarButton::Add => {
                self.known_hosts_emit(open_host_keys_add_dialog_action(), window, cx)
            }
            KnownHostsToolbarButton::Edit => {
                if let Some((group, entry)) = view.selected_index() {
                    self.known_hosts_emit(
                        open_host_keys_edit_dialog_action(group, entry),
                        window,
                        cx,
                    );
                }
            }
            KnownHostsToolbarButton::Remove => {
                // Local confirmation only; no Host call yet.
                self.known_hosts.inline_error = None;
                self.known_hosts.confirm = Some(KnownHostsConfirm::Remove);
                cx.notify();
            }
            KnownHostsToolbarButton::ClearAll => {
                self.known_hosts.inline_error = None;
                self.known_hosts.confirm = Some(KnownHostsConfirm::ClearAll);
                cx.notify();
            }
            KnownHostsToolbarButton::Import => {
                self.known_hosts_emit(open_host_keys_import_dialog_action(), window, cx)
            }
            KnownHostsToolbarButton::Export => {
                self.known_hosts_emit(open_host_keys_export_dialog_action(), window, cx)
            }
            KnownHostsToolbarButton::Close => self.known_hosts_request_close(window, cx),
        }
    }

    /// Cancel the local destructive confirmation (Esc / Cancel / × / backdrop):
    /// no Host call is sent.
    fn known_hosts_cancel_confirm(&mut self, cx: &mut Context<Self>) {
        if self.known_hosts.confirm.take().is_some() {
            cx.notify();
        }
    }

    /// Red confirm button: dispatch `remove_selected_host_key` /
    /// `clear_all_host_keys` and enter the pending guard. Only a mouse click on
    /// the red button reaches this; Enter / Space never do.
    fn known_hosts_commit_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.known_hosts.pending.is_some() {
            return;
        }
        let Some(confirm) = self.known_hosts.confirm.take() else {
            return;
        };
        let view = self.state().known_hosts.clone();
        let now = Instant::now();
        let started = match confirm {
            KnownHostsConfirm::Remove => self.known_hosts.begin_remove(&view, now),
            KnownHostsConfirm::ClearAll => self.known_hosts.begin_clear_all(&view, now),
        };
        if !started {
            cx.notify();
            return;
        }
        let action = match confirm {
            KnownHostsConfirm::Remove => remove_selected_host_key_action(),
            KnownHostsConfirm::ClearAll => clear_all_host_keys_action(),
        };
        self.dispatch(action, window, cx);
        cx.notify();
    }

    /// Cancel / × / backdrop of the active Host sub-dialog: its own close or
    /// cancel method (the manager stays open; only the Host projection closes
    /// the sub-dialog).
    fn known_hosts_cancel_subdialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.known_hosts.pending.is_some() {
            return;
        }
        let view = self.state().known_hosts.clone();
        let Some(kind) = known_hosts_active_subdialog(&view) else {
            return;
        };
        let action = match kind {
            KnownHostsSubdialog::Add => cancel_host_keys_add_dialog_action(),
            KnownHostsSubdialog::Import => close_host_keys_import_dialog_action(),
            KnownHostsSubdialog::Export => close_host_keys_export_dialog_action(),
        };
        self.known_hosts_emit(action, window, cx);
    }

    /// Save / Enter in the active sub-dialog: mark pending, then dispatch the
    /// matching submit call. The Host projection decides success/failure.
    fn known_hosts_submit_subdialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.known_hosts.pending.is_some() {
            return;
        }
        let view = self.state().known_hosts.clone();
        let now = Instant::now();
        if !self.known_hosts.begin_submit(&view, now) {
            return;
        }
        let action = match known_hosts_active_subdialog(&view) {
            Some(KnownHostsSubdialog::Add) => submit_host_keys_add_dialog_action(),
            Some(KnownHostsSubdialog::Import) => import_host_keys_from_dialog_action(),
            Some(KnownHostsSubdialog::Export) => export_host_keys_to_path_action(),
            None => {
                self.known_hosts.pending = None;
                self.known_hosts.pending_started = None;
                return;
            }
        };
        self.dispatch(action, window, cx);
        cx.notify();
    }

    /// The active Host sub-dialog field, or `None` when a pending call is in
    /// flight or no sub-dialog is open.
    fn known_hosts_active_field(&self) -> Option<KnownHostsSubdialog> {
        if self.known_hosts.pending.is_some() {
            return None;
        }
        let view = self.state().known_hosts.clone();
        known_hosts_active_subdialog(&view)
    }

    /// Push the active field's full current value to the Host
    /// (`update_host_keys_*`) and re-render.
    fn known_hosts_sync_field(
        &mut self,
        kind: KnownHostsSubdialog,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let action = match kind {
            KnownHostsSubdialog::Add => {
                update_host_keys_add_text_action(&self.known_hosts.add_text)
            }
            KnownHostsSubdialog::Import => {
                update_host_keys_import_path_action(&self.known_hosts.import_path)
            }
            KnownHostsSubdialog::Export => {
                update_host_keys_export_path_action(&self.known_hosts.export_path)
            }
        };
        self.dispatch(action, window, cx);
        cx.notify();
    }

    /// Append typed / pasted text to the active sub-dialog field (at its caret,
    /// replacing any selection) and sync the full value to the Host.
    fn known_hosts_append_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(kind) = self.known_hosts_active_field() else {
            return;
        };
        if self.known_hosts.append_text(kind, text) {
            self.known_hosts_sync_field(kind, window, cx);
        }
    }

    /// Backspace in the active sub-dialog field, syncing the full new value.
    fn known_hosts_backspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(kind) = self.known_hosts_active_field() else {
            return;
        };
        if self.known_hosts.backspace(kind) {
            self.known_hosts_sync_field(kind, window, cx);
        }
    }

    /// Delete forward in the active sub-dialog field, syncing the full value.
    fn known_hosts_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(kind) = self.known_hosts_active_field() else {
            return;
        };
        if self.known_hosts.delete_text(kind) {
            self.known_hosts_sync_field(kind, window, cx);
        }
    }

    /// Caret movement / selection in the active field (local only; no Host
    /// call — the buffer text does not change).
    fn known_hosts_move_caret(&mut self, motion: Motion, extend: bool, cx: &mut Context<Self>) {
        let Some(kind) = self.known_hosts_active_field() else {
            return;
        };
        if self.known_hosts.move_caret(kind, motion, extend) {
            cx.notify();
        }
    }

    /// Ctrl+A in the active sub-dialog field (local only).
    fn known_hosts_select_all(&mut self, cx: &mut Context<Self>) {
        let Some(kind) = self.known_hosts_active_field() else {
            return;
        };
        if self.known_hosts.select_all(kind) {
            cx.notify();
        }
    }

    /// Ctrl+C in the active sub-dialog field: copy the selection.
    fn known_hosts_copy(&mut self, cx: &mut Context<Self>) {
        let Some(kind) = self.known_hosts_active_field() else {
            return;
        };
        if let Some(text) = self.known_hosts.copy_selection(kind) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    /// Ctrl+X in the active sub-dialog field: cut the selection to the
    /// clipboard and sync the new full value to the Host.
    fn known_hosts_cut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(kind) = self.known_hosts_active_field() else {
            return;
        };
        if let Some(text) = self.known_hosts.cut_selection(kind) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.known_hosts_sync_field(kind, window, cx);
        }
    }

    fn known_hosts_cycle_focus(&mut self, forward: bool, cx: &mut Context<Self>) {
        let next = known_hosts_next_focus(self.known_hosts.focus, forward);
        if next != self.known_hosts.focus {
            self.known_hosts.focus = next;
            cx.notify();
        }
    }

    fn known_hosts_activate_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.known_hosts.pending.is_some() || self.known_hosts.confirm.is_some() {
            return;
        }
        if let Some(button) = self.known_hosts.focus.toolbar_button() {
            self.known_hosts_activate_button(button, window, cx);
        }
    }

    fn known_hosts_move_selection(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.state().known_hosts.clone();
        let Some((group, entry)) = known_hosts_next_selection(&view, delta) else {
            return;
        };
        if self.known_hosts.focus != KnownHostsFocus::List {
            self.known_hosts.focus = KnownHostsFocus::List;
            cx.notify();
        }
        if (group, entry) != (view.selected_group, view.selected_entry) {
            self.known_hosts_select(group, entry, window, cx);
        }
    }

    /// Row / group click or keyboard selection: Host `select_host_key([g, e])`.
    fn known_hosts_select(
        &mut self,
        group: i32,
        entry: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.known_hosts.pending.is_some() || self.known_hosts.confirm.is_some() {
            return;
        }
        let view = self.state().known_hosts.clone();
        if known_hosts_active_subdialog(&view).is_some() || !view.has_entry_at(group, entry) {
            return;
        }
        self.known_hosts.focus = KnownHostsFocus::List;
        self.known_hosts_emit(select_host_key_action(group, entry), window, cx);
    }

    /// Group header click: select the group's first entry through the Host
    /// (`select_host_key([group, 0])`).
    fn known_hosts_select_group(
        &mut self,
        group: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.state().known_hosts.clone();
        if !view.has_entry_at(group, 0) {
            return;
        }
        self.known_hosts_select(group, 0, window, cx);
    }

    /// Execute one pure key intent (caller already consumed the key).
    fn known_hosts_apply_intent(
        &mut self,
        intent: KnownHostsKeyIntent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match intent {
            KnownHostsKeyIntent::Ignore => {}
            KnownHostsKeyIntent::DismissRowMenu => {
                if self.known_hosts.row_menu.is_some() {
                    self.known_hosts.close_row_menu();
                    cx.notify();
                }
            }
            KnownHostsKeyIntent::CloseManager => self.known_hosts_request_close(window, cx),
            KnownHostsKeyIntent::CancelConfirm => self.known_hosts_cancel_confirm(cx),
            KnownHostsKeyIntent::CancelSubdialog => self.known_hosts_cancel_subdialog(window, cx),
            KnownHostsKeyIntent::SubmitSubdialog => self.known_hosts_submit_subdialog(window, cx),
            KnownHostsKeyIntent::AppendText(text) => {
                self.known_hosts_append_text(&text, window, cx)
            }
            KnownHostsKeyIntent::Backspace => self.known_hosts_backspace(window, cx),
            KnownHostsKeyIntent::Delete => self.known_hosts_delete(window, cx),
            KnownHostsKeyIntent::Paste => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.known_hosts_append_text(&text, window, cx);
                }
            }
            KnownHostsKeyIntent::SelectAll => self.known_hosts_select_all(cx),
            KnownHostsKeyIntent::Copy => self.known_hosts_copy(cx),
            KnownHostsKeyIntent::Cut => self.known_hosts_cut(window, cx),
            KnownHostsKeyIntent::MoveCaret(motion, extend) => {
                self.known_hosts_move_caret(motion, extend, cx)
            }
            KnownHostsKeyIntent::FocusNext => self.known_hosts_cycle_focus(true, cx),
            KnownHostsKeyIntent::FocusPrev => self.known_hosts_cycle_focus(false, cx),
            KnownHostsKeyIntent::MoveSelection(delta) => {
                self.known_hosts_move_selection(delta, window, cx)
            }
            KnownHostsKeyIntent::ActivateFocus => self.known_hosts_activate_focus(window, cx),
        }
    }

    /// Root keyboard handler for the Known Hosts modal stack. Always returns
    /// `true` while visible (the caller stops propagation), so no key can leak
    /// to the terminal, Quick Connect, menus or shortcuts behind it.
    pub(crate) fn handle_known_hosts_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.state().known_hosts.visible {
            return false;
        }
        // Resolve a pending submit / remove / clear from the latest projection,
        // worker status text or timeout before routing.
        let status_text = self.state().status.status_text.clone();
        let view = self.state().known_hosts.clone();
        self.known_hosts.sync(&view);
        self.known_hosts.observe_status(&status_text);
        self.known_hosts.observe_timeout(Instant::now());
        let view = self.state().known_hosts.clone();
        if self.known_hosts.pending.is_some() {
            // Pending guard: every key (Esc included) is swallowed so no close
            // or double-submit can race the in-flight Host call.
            return true;
        }
        let keystroke = &ev.keystroke;
        let modifiers = keystroke.modifiers;
        let mods = KnownHostsKeyMods {
            control: modifiers.control,
            alt: modifiers.alt,
            shift: modifiers.shift,
            platform: modifiers.platform,
        };
        let intent = known_hosts_key_intent(
            &view,
            &self.known_hosts,
            &keystroke.key,
            keystroke.key_char.as_deref(),
            ev.prefer_character_input,
            mods,
        );
        self.known_hosts_apply_intent(intent, window, cx);
        true
    }

    /// Context-menu capability snapshot for the active Known Hosts sub-dialog
    /// single-line field (task-89). Known Hosts buffers are non-secret (target
    /// entry, import / export paths): Cut / Copy are allowed whenever a
    /// selection exists, edits are disabled while a Host call is pending or no
    /// sub-dialog is open, and `paste_available` is filled by the shared menu.
    pub(crate) fn known_hosts_text_menu_caps(
        &self,
    ) -> crate::view::text_context_menu::TextMenuCaps {
        self.known_hosts.text_menu_caps(&self.state().known_hosts)
    }
}

// ---------------------------------------------------------------------------
// Overlay rendering
// ---------------------------------------------------------------------------

impl ShellView {
    /// Known Hosts overlay. Picks the topmost layer: Host-projected sub-dialog
    /// (Add / Import / Export) > local destructive confirmation > manager card.
    /// Painted above Folder Editor / Settings and below the auth dialogs.
    pub(crate) fn known_hosts_overlay(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        if !self.state().known_hosts.visible {
            return None;
        }
        // Defensive sync: `set_state` already syncs, but a projection may land
        // between calls. Resolve pending/status before painting the layer.
        self.observe_known_hosts_status();
        let view = self.state().known_hosts.clone();
        self.known_hosts.sync(&view);
        let view = self.state().known_hosts.clone();
        // Arm / drop the CLOSE_MS deadline for the row menu's fade-out ghost
        // (no-op when nothing is fading; reduce_motion drops it immediately).
        self.sync_known_hosts_menu_fade(cx);

        if let Some(kind) = known_hosts_active_subdialog(&view) {
            let card = self.known_hosts_subdialog_card(kind, &view, theme, cx);
            // Native tool window: the sub-page card is already full-bleed
            // (opaque window_bg, compact title inside); a scrim wrapper would
            // leave a black moat around it and ignore the root top inset.
            if self.tool_kind.is_some() {
                return Some(card);
            }
            return Some(host_keys_scrim(
                "known-hosts-subdialog-scrim",
                card,
                theme,
                cx,
                |this, window, cx| this.known_hosts_cancel_subdialog(window, cx),
            ));
        }
        if let Some(confirm) = self.known_hosts.confirm {
            let card = self.known_hosts_confirm_card(confirm, &view, theme, cx);
            if self.tool_kind.is_some() {
                return Some(card);
            }
            return Some(host_keys_scrim(
                "known-hosts-confirm-scrim",
                card,
                theme,
                cx,
                |this, _window, cx| this.known_hosts_cancel_confirm(cx),
            ));
        }
        let card = self.known_hosts_manager_card(&view, theme, cx);
        // Task-86: the native Known Hosts window shows the manager full-bleed
        // (native titlebar only). Nested add/edit/import/export/confirm sub-dialogs
        // keep their centred modal layer inside this window for now.
        let mut root = div()
            .id("known-hosts-scrim")
            .occlude()
            .flex()
            .flex_col()
            .size_full()
            .bg(theme.window_bg)
            .child(card);
        let reduce_motion = self.state().settings.reduce_motion;
        // Fade-out ghost of the row menu that just closed: card only (no
        // scrim / listeners / occluder / a11y), pure opacity 1 → 0 over
        // CLOSE_MS, painted below any newly opened menu.
        if let Some(closing) = self.known_hosts.row_menu_closing {
            if !reduce_motion {
                root = root.child(self.known_hosts_row_menu(
                    closing,
                    theme,
                    Some(self.known_hosts.row_menu_close_serial),
                    cx,
                ));
            }
        }
        if let Some(menu) = self.known_hosts.row_menu {
            // Clicking anywhere outside the menu dismisses it without
            // touching the manager behind (the scrim only lives while open).
            root = root
                .child(known_hosts_row_menu_scrim(&menu, cx))
                .child(self.known_hosts_row_menu(menu, theme, None, cx));
        }
        Some(root)
    }

    /// Floating Edit / Remove menu for the right-clicked key entry.
    ///
    /// `closing_serial == None` builds the live menu: occluder, row listeners
    /// and a 140 ms pure-opacity fade-in. `Some(serial)` builds the
    /// non-interactive fade-out ghost of a logically closed menu: same
    /// visuals, no occluder / listeners / accessibility nodes, fading opacity
    /// 1 → 0 over `CLOSE_MS` with a fresh animation key per close.
    fn known_hosts_row_menu(
        &self,
        menu: KnownHostsRowMenu,
        theme: &Theme,
        closing_serial: Option<u64>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let interactive = closing_serial.is_none();
        let card = div()
            .id(if interactive {
                "known-hosts-row-menu"
            } else {
                "known-hosts-row-menu-closing"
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
            })
            .w(px(200.0))
            .flex()
            .flex_col()
            .gap_1()
            .p_1()
            .rounded_md()
            .border_1()
            .border_color(theme.menu_border)
            .bg(theme.menu_bg)
            .shadow_lg();
        let edit = if interactive {
            host_keys_menu_item(
                "known-hosts-menu-edit",
                host_keys_tr("Edit..."),
                false,
                theme,
                cx,
                |this, window, cx| {
                    this.known_hosts_row_menu_action(KnownHostsRowMenuAction::Edit, window, cx)
                },
            )
        } else {
            host_keys_menu_item_visual(
                "known-hosts-menu-edit",
                host_keys_tr("Edit..."),
                false,
                theme,
            )
        };
        let remove = if interactive {
            host_keys_menu_item(
                "known-hosts-menu-remove",
                host_keys_tr("Remove..."),
                true,
                theme,
                cx,
                |this, window, cx| {
                    this.known_hosts_row_menu_action(KnownHostsRowMenuAction::Remove, window, cx)
                },
            )
        } else {
            host_keys_menu_item_visual(
                "known-hosts-menu-remove",
                host_keys_tr("Remove..."),
                true,
                theme,
            )
        };
        let card = card
            .child(edit)
            .child(div().h(px(1.0)).w_full().my_1().bg(theme.border))
            .child(remove);
        let reduce_motion = self.state().settings.reduce_motion;
        let faded: AnyElement = match closing_serial {
            // Menus only fade in (opacity, 140 ms), never slide / rise / scale.
            // The key carries the close serial, so replacing an open menu
            // replays the fade-in instead of reusing the old animation state.
            None => {
                let fade_id = format!(
                    "known-hosts-row-menu-fade-{}",
                    self.known_hosts.row_menu_close_serial
                );
                crate::view::motion::fade_popup_in(card, fade_id, reduce_motion)
            }
            Some(serial) => crate::view::motion::fade_popup_out(
                card,
                crate::view::motion::enter_id(format!("known-hosts-row-menu-fade-out-{serial}")),
                reduce_motion,
            ),
        };
        // Window-space top-left clamped into the viewport. `deferred` +
        // `anchored` keeps the card above every ancestor's clip / padding
        // (the native tool window's `pt(8)` root inset must not shift it).
        let (x, y) = context_menu_origin(
            (menu.anchor_x, menu.anchor_y),
            KNOWN_HOSTS_ROW_MENU_SIZE,
            (menu.viewport_width, menu.viewport_height),
        );
        deferred(anchored().position(gpui::point(px(x), px(y))).child(faded))
            .with_priority(11)
            .into_any_element()
    }

    fn known_hosts_manager_card(
        &self,
        view: &KnownHostsView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let header = self.known_hosts_header(view, theme, cx);
        let toolbar = self.known_hosts_toolbar(view, theme, cx);
        let body = self.known_hosts_body(view, theme, cx);
        let footer = self.known_hosts_status_footer(view, theme, cx);
        div()
            .id("known-hosts-card")
            .role(Role::Dialog)
            .aria_label(host_keys_tr("Known Hosts").to_owned())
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
                el.w(px(880.0))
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
            .child(body)
            .child(footer)
    }

    /// Manager header: `已知主机` title, shield glyph + host-keys file path, ×.
    fn known_hosts_header(
        &self,
        view: &KnownHostsView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let pending = self.known_hosts.pending.is_some();
        let path = view.display_path();
        let mut meta = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .min_w_0()
            .w_full()
            .child(
                div()
                    .flex_none()
                    .child(icons::icon("shield", 13.0, theme.text_muted)),
            );
        if !path.is_empty() {
            meta = meta.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family("Consolas")
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(SharedString::from(path.to_owned())),
            );
        } else {
            meta = meta.child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(host_keys_tr("Unknown")),
            );
        }
        let close = host_keys_close_button(
            "known-hosts-close",
            host_keys_tr("Close Known Hosts"),
            !pending,
            theme,
            cx,
            |this, window, cx| this.known_hosts_request_close(window, cx),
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
                            .child(host_keys_tr("Known Hosts")),
                    )
                    .child(meta),
            )
            .child(close)
    }

    /// Manager toolbar: icon-only Add / Import / Export / Clear All buttons +
    /// group/key count. Edit / Remove live in the per-entry context menu and
    /// Close sits in the footer; enablement follows the Host selection/count
    /// and the pending guard.
    fn known_hosts_toolbar(
        &self,
        view: &KnownHostsView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let pending = self.known_hosts.pending.is_some();
        let focus = self.known_hosts.focus;
        let specs = [
            (
                "plus",
                "Add known host",
                HostKeysButtonKind::Primary,
                KnownHostsToolbarButton::Add,
            ),
            (
                "upload",
                "Import known hosts",
                HostKeysButtonKind::Secondary,
                KnownHostsToolbarButton::Import,
            ),
            (
                "download",
                "Export known hosts",
                HostKeysButtonKind::Secondary,
                KnownHostsToolbarButton::Export,
            ),
            (
                "trash",
                "Clear all host keys",
                HostKeysButtonKind::Critical,
                KnownHostsToolbarButton::ClearAll,
            ),
        ];
        let mut row = div()
            .id("known-hosts-toolbar")
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .w_full()
            .flex_none()
            .px_5()
            .pt_1()
            .pb_3();
        for (icon_name, label, kind, btn) in specs {
            let enabled = known_hosts_toolbar_enabled(view, pending, btn);
            let focused = focus == KnownHostsFocus::from_button(btn);
            row = row.child(host_keys_icon_button(
                toolbar_button_id(btn),
                icon_name,
                host_keys_tr(label),
                kind,
                enabled,
                focused,
                theme,
                cx,
                move |this, window, cx| this.known_hosts_activate_button(btn, window, cx),
            ));
        }
        let count_label = if i18n::is_english() {
            format!(
                "{} host(s) · {} key(s)",
                view.groups.len(),
                view.displayed_key_count()
            )
        } else {
            format!(
                "{} 个主机 · {} 个密钥",
                view.groups.len(),
                view.displayed_key_count()
            )
        };
        row.child(div().flex_1()).child(
            div()
                .id("known-hosts-count")
                .flex_none()
                .text_xs()
                .text_color(theme.text_muted)
                .child(SharedString::from(count_label)),
        )
    }

    /// Manager body: left groups/entries list + right details panel.
    fn known_hosts_body(
        &self,
        view: &KnownHostsView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id("known-hosts-body")
            .flex()
            .flex_row()
            .flex_1()
            .min_h_0()
            .w_full()
            .gap_4()
            .px_5()
            .pb_3()
            .child(self.known_hosts_list(view, theme, cx))
            .child(self.known_hosts_details(view, theme))
    }

    /// Left list: one clickable group header (`host:port` + key count) with
    /// one clickable entry per algorithm/fingerprint; selected highlight from
    /// the Host indexes. Scrolls independently.
    fn known_hosts_list(
        &self,
        view: &KnownHostsView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let list = div()
            .id("known-hosts-list")
            .flex()
            .flex_col()
            .flex_none()
            .w(px(368.0))
            .h_full()
            .min_h_0()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .bg(theme.surface_bg)
            .overflow_y_scroll()
            .p_2();
        if view.groups.is_empty() {
            return list.child(
                div()
                    .id("known-hosts-empty")
                    .flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .p_4()
                    .text_center()
                    .text_sm()
                    .text_color(theme.text_muted)
                    .child(host_keys_tr("No host keys saved yet")),
            );
        }
        let mut rows = div()
            .id("known-hosts-rows")
            .flex()
            .flex_col()
            .gap_1()
            .w_full();
        for (group_index, group) in view.groups.iter().enumerate() {
            let group_i32 = group_index as i32;
            let host_port = group.label();
            let group_selected = view.selected_group == group_i32;
            let count_label = if i18n::is_english() {
                format!("{} key(s)", group.entries.len())
            } else {
                format!("{} 个密钥", group.entries.len())
            };
            let header = div()
                .id(SharedString::from(format!(
                    "known-host-group-{group_index}"
                )))
                // E4c: selectable group header -> ListItem so UIA SelectionItem
                // (Select) dispatches the same click as the mouse row.
                .role(Role::ListItem)
                .aria_label(SharedString::from(format!("{host_port} · {count_label}")))
                .aria_selected(group_selected)
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .w_full()
                .min_h(px(32.0))
                .px_3()
                .py_1()
                .rounded_sm()
                .cursor_pointer()
                .hover(move |style| style.bg(theme.hover_bg))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
                )
                .on_click(cx.listener(move |this, _ev, window, cx| {
                    cx.stop_propagation();
                    this.known_hosts_select_group(group_i32, window, cx);
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.known_hosts_open_row_menu(
                            group_i32,
                            0,
                            ev.position.x.as_f32(),
                            ev.position.y.as_f32(),
                            window,
                            cx,
                        );
                    }),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .min_w_0()
                        .child(div().flex_none().child(icons::icon(
                            "shield",
                            12.0,
                            if group_selected {
                                theme.accent
                            } else {
                                theme.text_muted
                            },
                        )))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_family("Consolas")
                                .text_size(px(12.5))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(if group_selected {
                                    theme.text_primary
                                } else {
                                    theme.text_secondary
                                })
                                .child(SharedString::from(host_port.clone())),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child(SharedString::from(count_label)),
                );
            rows = rows.child(header);
            for (entry_index, entry) in group.entries.iter().enumerate() {
                let entry_i32 = entry_index as i32;
                let selected = group_selected && view.selected_entry == entry_i32;
                let row = div()
                    .id(SharedString::from(format!(
                        "known-host-entry-{group_index}-{entry_index}"
                    )))
                    // E4c: selectable key entry -> ListItem (UIA SelectionItem).
                    .role(Role::ListItem)
                    .aria_label(SharedString::from(format!(
                        "{host_port} · {} · {}",
                        entry.algorithm, entry.fingerprint
                    )))
                    .aria_selected(selected)
                    .flex()
                    .flex_col()
                    .gap_1()
                    .w_full()
                    .min_h(px(42.0))
                    .px_3()
                    .py_2()
                    .rounded_sm()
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
                        cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
                    )
                    .on_click(cx.listener(move |this, _ev, window, cx| {
                        cx.stop_propagation();
                        this.known_hosts_select(group_i32, entry_i32, window, cx);
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.known_hosts_open_row_menu(
                                group_i32,
                                entry_i32,
                                ev.position.x.as_f32(),
                                ev.position.y.as_f32(),
                                window,
                                cx,
                            );
                        }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .min_w_0()
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_sm()
                                    .when(selected, |el| el.font_weight(FontWeight::SEMIBOLD))
                                    .text_color(theme.text_primary)
                                    .child(SharedString::from(entry.algorithm.clone())),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w_0()
                            .truncate()
                            .font_family("Consolas")
                            .text_size(px(11.0))
                            .text_color(theme.text_secondary)
                            .child(SharedString::from(entry.fingerprint.clone())),
                    );
                rows = rows.child(row);
            }
        }
        list.child(rows)
    }

    /// Right details panel: structured Host/Port/Algorithm/Fingerprint rows
    /// when a Host selection is active; otherwise one short centered hint
    /// (empty store vs. nothing selected). The path / count live in the header
    /// and toolbar, so they are not repeated here.
    fn known_hosts_details(&self, view: &KnownHostsView, theme: &Theme) -> Stateful<Div> {
        let mut panel = div()
            .id("known-hosts-details")
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .min_h_0()
            .gap_3()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .bg(theme.surface_bg)
            .overflow_y_scroll()
            .p_4();
        if view.detail_split_visible() {
            panel = panel
                .child(
                    div()
                        .w_full()
                        .flex_none()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child(host_keys_tr("Key details")),
                )
                .child(host_keys_detail_row(
                    "Host",
                    view.detail_host_text.trim(),
                    false,
                    theme,
                ))
                .child(host_keys_detail_row(
                    "Port",
                    view.detail_port_text.trim(),
                    false,
                    theme,
                ))
                .child(host_keys_detail_row(
                    "Algorithm",
                    view.detail_algorithm_text.trim(),
                    true,
                    theme,
                ))
                .child(host_keys_detail_row(
                    "Fingerprint",
                    view.detail_fingerprint_text.trim(),
                    true,
                    theme,
                ));
        } else {
            let hint = if view.groups.is_empty() {
                host_keys_tr("No host keys saved yet")
            } else {
                host_keys_tr("Select a key to view details")
            };
            panel = panel.items_center().justify_center().child(
                div()
                    .id("known-hosts-details-fallback")
                    .w_full()
                    .min_w_0()
                    .whitespace_normal()
                    .text_center()
                    .flex_none()
                    .text_sm()
                    .text_color(if view.groups.is_empty() {
                        theme.text_muted
                    } else {
                        theme.text_secondary
                    })
                    .child(hint),
            );
        }
        panel
    }

    /// Footer: inline error (worker error / timeout) or the localized Host
    /// inline status line when present, then a divider and the right-aligned
    /// Close button.
    fn known_hosts_status_footer(
        &self,
        view: &KnownHostsView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let inline = self
            .known_hosts
            .inline_error
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty());
        let host_status = host_keys_status_display(view);
        let mut footer = div()
            .id("known-hosts-status")
            .flex()
            .flex_col()
            .flex_none()
            .w_full()
            .px_5()
            .pb_4()
            .gap_1();
        if let Some(error) = inline {
            footer = footer.child(host_keys_error_line(error, theme));
        } else if !host_status.is_empty() {
            footer = footer.child(
                div()
                    .id("known-hosts-host-status")
                    .w_full()
                    .min_w_0()
                    .whitespace_normal()
                    .text_xs()
                    .text_color(theme.text_secondary)
                    .child(SharedString::from(host_status)),
            );
        }
        let pending = self.known_hosts.pending.is_some();
        let close_enabled =
            known_hosts_toolbar_enabled(view, pending, KnownHostsToolbarButton::Close);
        let close_focused = self.known_hosts.focus == KnownHostsFocus::Close;
        footer
            .child(div().w_full().h(px(1.0)).flex_none().bg(theme.border))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_end()
                    .w_full()
                    .child(host_keys_button(
                        toolbar_button_id(KnownHostsToolbarButton::Close),
                        host_keys_tr("Close"),
                        HostKeysButtonKind::Secondary,
                        close_enabled,
                        close_focused,
                        theme,
                        cx,
                        |this, window, cx| {
                            this.known_hosts_activate_button(
                                KnownHostsToolbarButton::Close,
                                window,
                                cx,
                            )
                        },
                    )),
            )
    }

    /// Local destructive confirmation card (Remove / Clear All). The red
    /// button is the ONLY control that commits; Enter / Space never do.
    fn known_hosts_confirm_card(
        &self,
        confirm: KnownHostsConfirm,
        view: &KnownHostsView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let title = known_hosts_confirm_title(confirm);
        let message = known_hosts_confirm_message(confirm, view);
        let label = known_hosts_confirm_button_label(confirm);
        let close = host_keys_close_button(
            "known-hosts-confirm-close",
            host_keys_tr("Cancel"),
            true,
            theme,
            cx,
            |this, _window, cx| this.known_hosts_cancel_confirm(cx),
        );
        let cancel = host_keys_button(
            "known-hosts-confirm-cancel",
            host_keys_tr("Cancel"),
            HostKeysButtonKind::Secondary,
            true,
            true,
            theme,
            cx,
            |this, _window, cx| this.known_hosts_cancel_confirm(cx),
        );
        let destructive = host_keys_button(
            "known-hosts-confirm-commit",
            label,
            HostKeysButtonKind::Critical,
            true,
            false,
            theme,
            cx,
            |this, window, cx| this.known_hosts_commit_confirm(window, cx),
        );
        div()
            .id("known-hosts-confirm-card")
            .role(Role::AlertDialog)
            .aria_label(title.to_owned())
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
                el.w(px(480.0))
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
            // Native sub-page: keep the compact title (the OS titlebar still
            // carries only "gTerm - Known Hosts"), but the footer Cancel /
            // native titlebar close replace the in-card ×.
            .child(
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
                            .child(title),
                    )
                    .when(self.tool_kind.is_none(), |el| el.child(close)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .w_full()
                    .px_5()
                    .pb_4()
                    .child(host_keys_error_line(&message, theme)),
            )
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

    /// Host-projected Add / Edit / Import / Export sub-dialog card (compact
    /// 560-wide, 400-tall for Add, auto-height for Import/Export), layered over
    /// the manager. Only the Host projection closes it.
    fn known_hosts_subdialog_card(
        &self,
        kind: KnownHostsSubdialog,
        view: &KnownHostsView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let pending = self.known_hosts.pending.is_some();
        let is_edit_form = matches!(kind, KnownHostsSubdialog::Add);
        let (title, subtitle, id, body, cancel_id, submit_id, submit_label, submit_enabled) =
            match kind {
                KnownHostsSubdialog::Add => {
                    let title = host_keys_tr(if view.add_edit_mode {
                        "Edit Known Host"
                    } else {
                        "Add Known Host"
                    });
                    let subtitle = host_keys_tr(
                        "Paste a `host:port` entry with an OpenSSH public key or a SHA256 fingerprint.",
                    );
                    let host_error = host_keys_host_error_display(&view.add_error_text);
                    let inline_error = self
                        .known_hosts
                        .inline_error
                        .as_deref()
                        .map(str::trim)
                        .filter(|text| !text.is_empty());
                    let error = if let Some(inline) = inline_error {
                        Some(inline.to_owned())
                    } else if !host_error.is_empty() {
                        Some(host_error)
                    } else {
                        None
                    };
                    let mut field = div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .w_full()
                        .min_w_0()
                        .px(px(16.0))
                        .py(px(12.0))
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.text_primary)
                                .child(host_keys_tr("Host key entry")),
                        )
                        .child(host_keys_input_field(
                            "known-hosts-add-input",
                            &self.known_hosts.add_text,
                            self.known_hosts.add_text_caret,
                            host_keys_tr("host:port <public key or SHA256 fingerprint>"),
                            host_keys_tr("Host key entry"),
                            true,
                            theme,
                            cx,
                        ));
                    if let Some(error) = error {
                        field = field.child(host_keys_error_line(&error, theme));
                    }
                    let body = div()
                        .id("known-hosts-add-body")
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .px(px(settings_style::FORM_PAGE_PAD_X))
                        .pb(px(16.0))
                        .child(settings_style::group(theme).child(field));
                    (
                        title,
                        subtitle,
                        "known-hosts-add-card",
                        body,
                        "known-hosts-add-cancel",
                        "known-hosts-add-save",
                        if view.add_edit_mode {
                            host_keys_tr("Save")
                        } else {
                            host_keys_tr("Add")
                        },
                        !pending && !self.known_hosts.add_text.trim().is_empty(),
                    )
                }
                KnownHostsSubdialog::Import => {
                    let host_error = host_keys_host_error_display(&view.import_error_text);
                    let inline_error = self
                        .known_hosts
                        .inline_error
                        .as_deref()
                        .map(str::trim)
                        .filter(|text| !text.is_empty());
                    let error = if let Some(inline) = inline_error {
                        Some(inline.to_owned())
                    } else if !host_error.is_empty() {
                        Some(host_error)
                    } else {
                        None
                    };
                    let mut body = div()
                        .id("known-hosts-import-body")
                        .flex()
                        .flex_col()
                        .gap_3()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .px_5()
                        .pb_3();
                    body = body
                    .child(host_keys_input_field(
                        "known-hosts-import-input",
                        &self.known_hosts.import_path,
                        self.known_hosts.import_path_caret,
                        host_keys_tr("Path to known_hosts file"),
                        host_keys_tr("Import Known Hosts"),
                        false,
                        theme,
                        cx,
                    ))
                    .child(host_keys_hint(
                        host_keys_tr(
                            "Imports `host:port <public key or SHA256 fingerprint>` lines from the chosen file.",
                        ),
                        theme,
                    ));
                    if let Some(error) = error {
                        body = body.child(host_keys_error_line(&error, theme));
                    }
                    (
                        host_keys_tr("Import Known Hosts"),
                        "",
                        "known-hosts-import-card",
                        body,
                        "known-hosts-import-cancel",
                        "known-hosts-import-submit",
                        host_keys_tr("Import"),
                        !pending && !self.known_hosts.import_path.trim().is_empty(),
                    )
                }
                KnownHostsSubdialog::Export => {
                    let host_error = host_keys_host_error_display(&view.export_error_text);
                    let inline_error = self
                        .known_hosts
                        .inline_error
                        .as_deref()
                        .map(str::trim)
                        .filter(|text| !text.is_empty());
                    let error = if let Some(inline) = inline_error {
                        Some(inline.to_owned())
                    } else if !host_error.is_empty() {
                        Some(host_error)
                    } else {
                        None
                    };
                    let mut body = div()
                        .id("known-hosts-export-body")
                        .flex()
                        .flex_col()
                        .gap_3()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .px_5()
                        .pb_3();
                    body = body
                    .child(host_keys_input_field(
                        "known-hosts-export-input",
                        &self.known_hosts.export_path,
                        self.known_hosts.export_path_caret,
                        host_keys_tr("Destination file"),
                        host_keys_tr("Export Known Hosts"),
                        false,
                        theme,
                        cx,
                    ))
                    .child(host_keys_hint(
                        host_keys_tr(
                            "Writes one `host:port algorithm fingerprint` line per saved host key.",
                        ),
                        theme,
                    ));
                    if let Some(error) = error {
                        body = body.child(host_keys_error_line(&error, theme));
                    }
                    (
                        host_keys_tr("Export Known Hosts"),
                        "",
                        "known-hosts-export-card",
                        body,
                        "known-hosts-export-cancel",
                        "known-hosts-export-submit",
                        host_keys_tr("Export"),
                        !pending && !self.known_hosts.export_path.trim().is_empty(),
                    )
                }
            };
        let close = host_keys_close_button(
            "known-hosts-subdialog-close",
            host_keys_tr("Cancel"),
            !pending,
            theme,
            cx,
            |this, window, cx| this.known_hosts_cancel_subdialog(window, cx),
        );
        let cancel = if is_edit_form {
            known_hosts_form_button(
                cancel_id,
                host_keys_tr("Cancel"),
                settings_style::FormButtonTone::Secondary,
                !pending,
                theme,
                cx,
                |this, window, cx| this.known_hosts_cancel_subdialog(window, cx),
            )
        } else {
            host_keys_button(
                cancel_id,
                host_keys_tr("Cancel"),
                HostKeysButtonKind::Secondary,
                !pending,
                false,
                theme,
                cx,
                |this, window, cx| this.known_hosts_cancel_subdialog(window, cx),
            )
        };
        let submit = if is_edit_form {
            known_hosts_form_button(
                submit_id,
                submit_label,
                settings_style::FormButtonTone::Primary,
                submit_enabled,
                theme,
                cx,
                |this, window, cx| this.known_hosts_submit_subdialog(window, cx),
            )
        } else {
            host_keys_button(
                submit_id,
                submit_label,
                HostKeysButtonKind::Primary,
                submit_enabled,
                false,
                theme,
                cx,
                |this, window, cx| this.known_hosts_submit_subdialog(window, cx),
            )
        };
        let header = if is_edit_form {
            div()
                .flex()
                .flex_row()
                .items_start()
                .w_full()
                .flex_none()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(settings_style::form_page_header(title, subtitle, theme)),
                )
                .when(self.tool_kind.is_none(), |el| {
                    el.child(div().flex_none().pt(px(24.0)).pr(px(20.0)).child(close))
                })
        } else {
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
                        .text_size(px(16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child(title),
                )
                .when(self.tool_kind.is_none(), |el| el.child(close))
        };
        let mut card = div()
            .id(id)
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
                el.size_full()
                    .bg(theme.window_bg)
                    .rounded(px(0.0))
                    .border_0()
                    .shadow_none()
            })
            .when(self.tool_kind.is_none(), |el| {
                el.w(px(560.0))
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
            .child(header)
            .child(body);
        if is_edit_form {
            card = card.child(
                settings_style::form_footer(theme)
                    .justify_end()
                    .gap_2()
                    .child(cancel)
                    .child(submit),
            );
        } else {
            card = card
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
                        .child(submit),
                );
        }
        if matches!(kind, KnownHostsSubdialog::Add) && self.tool_kind.is_none() {
            card = card.h(px(400.0));
        }
        card
    }
}

/// Transparent full-window click-catcher behind the open row menu: a left or
/// right click outside the card dismisses the menu without reaching the
/// manager behind it. Painted through `deferred` + `anchored` (window
/// coordinates, viewport-sized) so the tool window's root inset / clip mask
/// cannot shift or clip it.
fn known_hosts_row_menu_scrim(menu: &KnownHostsRowMenu, cx: &mut Context<ShellView>) -> AnyElement {
    let scrim = div()
        .id("known-hosts-row-menu-scrim")
        .occlude()
        .w(px(menu.viewport_width.max(1.0)))
        .h(px(menu.viewport_height.max(1.0)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _ev, _window, cx| {
                cx.stop_propagation();
                this.known_hosts.close_row_menu();
                cx.notify();
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, _ev, _window, cx| {
                cx.stop_propagation();
                this.known_hosts.close_row_menu();
                cx.notify();
            }),
        );
    deferred(
        anchored()
            .position(gpui::point(px(0.0), px(0.0)))
            .child(scrim),
    )
    .with_priority(10)
    .into_any_element()
}

fn toolbar_button_id(button: KnownHostsToolbarButton) -> &'static str {
    match button {
        KnownHostsToolbarButton::Add => "known-hosts-add",
        KnownHostsToolbarButton::Edit => "known-hosts-edit",
        KnownHostsToolbarButton::Remove => "known-hosts-remove",
        KnownHostsToolbarButton::ClearAll => "known-hosts-clear-all",
        KnownHostsToolbarButton::Import => "known-hosts-import",
        KnownHostsToolbarButton::Export => "known-hosts-export",
        KnownHostsToolbarButton::Close => "known-hosts-toolbar-close",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn method_and_args(action: &ShellAction) -> (&'static str, Vec<HostArg>) {
        match action {
            ShellAction::HostUiCall { method, args } => (*method, args.clone()),
            other => panic!("unexpected non-Host action: {other:?}"),
        }
    }

    fn group(host: &str, port: u16, entries: &[(&str, &str)]) -> KnownHostGroup {
        KnownHostGroup {
            host: host.to_owned(),
            port,
            entries: entries
                .iter()
                .map(|(algorithm, fingerprint)| KnownHostEntry {
                    algorithm: (*algorithm).to_owned(),
                    fingerprint: (*fingerprint).to_owned(),
                    key_line: String::new(),
                })
                .collect(),
        }
    }

    /// Two groups / three entries with a valid Host selection on (0, 0).
    fn populated_view() -> KnownHostsView {
        KnownHostsView {
            visible: true,
            groups: vec![
                group(
                    "alpha.example",
                    22,
                    &[
                        ("ssh-ed25519", "SHA256:aaa111"),
                        ("ssh-rsa", "SHA256:bbb222"),
                    ],
                ),
                group("beta.example", 2222, &[("ssh-ed25519", "SHA256:ccc333")]),
            ],
            selected_group: 0,
            selected_entry: 0,
            key_count: 3,
            details_text:
                "Host: alpha.example\nPort: 22\nAlgorithm: ssh-ed25519\nFingerprint: SHA256:aaa111"
                    .to_owned(),
            detail_host_text: "alpha.example".to_owned(),
            detail_port_text: "22".to_owned(),
            detail_algorithm_text: "ssh-ed25519".to_owned(),
            detail_fingerprint_text: "SHA256:aaa111".to_owned(),
            detail_path_text: "C:\\cfg\\known_hosts.toml".to_owned(),
            path_text: "C:\\cfg\\known_hosts.toml".to_owned(),
            status_text: "Host keys manager opened with 2 persisted host key group(s).".to_owned(),
            status_kind_text: "host-keys-opened".to_owned(),
            status_param_1_text: "2".to_owned(),
            ..KnownHostsView::default()
        }
    }

    fn projection_with_host_keys() -> ShellProjection {
        let mut projection = ShellProjection::default();
        projection.host_keys_modal_visible = true;
        projection.host_keys_groups = vec![
            HostKeyGroupData {
                host: "alpha.example".to_owned(),
                port: 22,
                entries: vec![
                    HostKeyEntryData {
                        algorithm: "ssh-ed25519".to_owned(),
                        fingerprint: "SHA256:aaa111".to_owned(),
                        key_line: String::new(),
                    },
                    HostKeyEntryData {
                        algorithm: "ssh-rsa".to_owned(),
                        fingerprint: "SHA256:bbb222".to_owned(),
                        key_line: String::new(),
                    },
                ],
            },
            HostKeyGroupData {
                host: "beta.example".to_owned(),
                port: 2222,
                entries: vec![HostKeyEntryData {
                    algorithm: "ssh-ed25519".to_owned(),
                    fingerprint: "SHA256:ccc333".to_owned(),
                    key_line: String::new(),
                }],
            },
        ];
        projection.host_keys_selected_group = 1;
        projection.host_keys_selected_entry = 0;
        projection.host_keys_key_count = 3;
        projection.host_keys_details_text = "Host: beta.example".to_owned();
        projection.host_keys_detail_host_text = "beta.example".to_owned();
        projection.host_keys_detail_port_text = "2222".to_owned();
        projection.host_keys_detail_algorithm_text = "ssh-ed25519".to_owned();
        projection.host_keys_detail_fingerprint_text = "SHA256:ccc333".to_owned();
        projection.host_keys_detail_path_text = "C:/cfg/known_hosts.toml".to_owned();
        projection.host_keys_path_text = "C:/cfg/known_hosts.toml".to_owned();
        projection.host_keys_status_text =
            "Selected host key beta.example:2222 (ssh-ed25519).".to_owned();
        projection.host_keys_status_kind_text = "host-key-selected".to_owned();
        projection.host_keys_status_param_1_text = "beta.example:2222".to_owned();
        projection.host_keys_status_param_2_text = "ssh-ed25519".to_owned();
        projection.host_keys_import_visible = true;
        projection.host_keys_import_text = "legacy import text".to_owned();
        projection.hosts_add_visible = true;
        projection.hosts_add_text = "delta.example:22 ssh-ed25519 AAAA".to_owned();
        projection.hosts_add_error_text = "Paste a host key entry first.".to_owned();
        projection.hosts_add_edit_mode = true;
        projection.hosts_import_path_text = "C:/tmp/known_hosts".to_owned();
        projection.hosts_import_error_text = "Import failed: bad".to_owned();
        projection.hosts_export_visible = true;
        projection.hosts_export_path_text = "C:/tmp/export.txt".to_owned();
        projection.hosts_export_error_text = "Export failed: denied".to_owned();
        projection
    }

    fn mods(shift: bool) -> KnownHostsKeyMods {
        KnownHostsKeyMods {
            control: false,
            alt: false,
            shift,
            platform: false,
        }
    }

    // ---- mapping ---------------------------------------------------------

    #[test]
    fn from_projection_default_is_hidden_and_empty() {
        let view = KnownHostsView::from_projection(&ShellProjection::default());
        assert_eq!(view, KnownHostsView::default());
        assert!(!view.visible);
        assert!(view.groups.is_empty());
        // The wire struct's serde default for the integer selection fields is
        // 0 (the Host sends -1 when no key is selected); an empty group list
        // still means "no selection" and every helper validates against it.
        assert_eq!(view.selected_group, 0);
        assert_eq!(view.selected_entry, 0);
        assert_eq!(view.key_count, 0);
        assert!(!view.has_keys());
        assert!(view.selected_index().is_none());
        assert!(view.selected_group_ref().is_none());
        assert!(!view.detail_split_visible());
        assert_eq!(view.display_path(), "");
        assert_eq!(known_hosts_active_subdialog(&view), None);
    }

    #[test]
    fn from_projection_maps_groups_entries_and_every_field() {
        let projection = projection_with_host_keys();
        let view = KnownHostsView::from_projection(&projection);
        assert!(view.visible);
        assert_eq!(view.groups.len(), 2);
        assert_eq!(view.groups[0].host, "alpha.example");
        assert_eq!(view.groups[0].port, 22);
        assert_eq!(view.groups[0].entries.len(), 2);
        assert_eq!(view.groups[0].entries[1].algorithm, "ssh-rsa");
        assert_eq!(view.groups[0].entries[1].fingerprint, "SHA256:bbb222");
        assert_eq!(view.groups[0].entries[1].key_line, "");
        assert_eq!(view.groups[1].label(), "beta.example:2222");
        assert_eq!(view.selected_group, 1);
        assert_eq!(view.selected_entry, 0);
        assert_eq!(view.selected_index(), Some((1, 0)));
        assert_eq!(
            view.selected_entry_ref().unwrap().fingerprint,
            "SHA256:ccc333"
        );
        assert_eq!(view.key_count, 3);
        assert_eq!(view.details_text, "Host: beta.example");
        assert_eq!(view.detail_host_text, "beta.example");
        assert_eq!(view.detail_port_text, "2222");
        assert_eq!(view.detail_algorithm_text, "ssh-ed25519");
        assert_eq!(view.detail_fingerprint_text, "SHA256:ccc333");
        assert_eq!(view.detail_path_text, "C:/cfg/known_hosts.toml");
        assert_eq!(view.path_text, "C:/cfg/known_hosts.toml");
        assert_eq!(
            view.status_text,
            "Selected host key beta.example:2222 (ssh-ed25519)."
        );
        assert_eq!(view.status_kind_text, "host-key-selected");
        assert_eq!(view.status_param_1_text, "beta.example:2222");
        assert_eq!(view.status_param_2_text, "ssh-ed25519");
        assert!(view.add_visible);
        assert_eq!(view.add_text, "delta.example:22 ssh-ed25519 AAAA");
        assert_eq!(view.add_error_text, "Paste a host key entry first.");
        assert!(view.add_edit_mode);
        assert!(view.import_visible);
        assert_eq!(view.import_text, "legacy import text");
        assert_eq!(view.import_path_text, "C:/tmp/known_hosts");
        assert_eq!(view.import_error_text, "Import failed: bad");
        assert!(view.export_visible);
        assert_eq!(view.export_path_text, "C:/tmp/export.txt");
        assert_eq!(view.export_error_text, "Export failed: denied");
        assert_eq!(
            known_hosts_active_subdialog(&view),
            Some(KnownHostsSubdialog::Add),
            "Add wins deterministically when several Host flags are set"
        );
    }

    #[test]
    fn detail_path_never_counts_as_a_selection_and_helpers_validate_indices() {
        let mut view = populated_view();
        assert!(view.detail_split_visible());
        assert!(view.has_entry_at(1, 0));
        assert!(!view.has_entry_at(1, 1));
        assert!(!view.has_entry_at(-1, 0));
        assert!(!view.has_entry_at(0, -1));
        // Selected entry cleared: path stays but split is hidden.
        view.selected_group = -1;
        view.selected_entry = -1;
        view.detail_host_text.clear();
        view.detail_algorithm_text.clear();
        view.detail_fingerprint_text.clear();
        assert!(!view.detail_split_visible());
        assert!(view.selected_index().is_none());
        assert!(!view.has_entry_at(0, 9));
        assert_eq!(view.display_path(), "C:\\cfg\\known_hosts.toml");
        // Group label + flattened order.
        assert_eq!(view.groups[0].label(), "alpha.example:22");
        assert_eq!(view.flattened_entries(), vec![(0, 0), (0, 1), (1, 0)]);
        // Host key_count fallback to the projected group sum.
        view.key_count = 0;
        assert_eq!(view.displayed_key_count(), 3);
        assert!(view.has_keys());
    }

    // ---- localization ----------------------------------------------------

    #[test]
    fn status_localizes_known_kinds_with_params_and_falls_back_to_host_text() {
        let mut view = KnownHostsView::default();
        view.status_kind_text = "host-keys-opened".to_owned();
        view.status_param_1_text = "2".to_owned();
        view.status_text =
            "Host keys manager opened with 2 persisted host key group(s).".to_owned();
        assert_eq!(
            host_keys_status_display(&view),
            "已打开主机密钥管理器：2 个已保存的主机密钥组。"
        );
        view.status_kind_text = "host-key-selected".to_owned();
        view.status_param_1_text = "beta.example:2222".to_owned();
        view.status_param_2_text = "ssh-ed25519".to_owned();
        assert_eq!(
            host_keys_status_display(&view),
            "已选择主机密钥 beta.example:2222（ssh-ed25519）。"
        );
        view.status_kind_text = "host-keys-imported-with-skips".to_owned();
        view.status_param_1_text = "2".to_owned();
        view.status_param_2_text = "bad line".to_owned();
        assert_eq!(
            host_keys_status_display(&view),
            "已导入 2 个主机密钥；部分行被跳过：bad line"
        );
        view.status_kind_text = "host-keys-export-failed".to_owned();
        view.status_param_1_text = "permission denied".to_owned();
        assert_eq!(
            host_keys_status_display(&view),
            "导出失败：permission denied"
        );
        // Unknown kind falls back to the Host English status text verbatim.
        view.status_kind_text = "host-keys-future-kind".to_owned();
        view.status_text = "Future Host status sentence.".to_owned();
        assert_eq!(
            host_keys_status_display(&view),
            "Future Host status sentence."
        );
        // Empty kind / text -> empty.
        view.status_kind_text.clear();
        view.status_text.clear();
        assert_eq!(host_keys_status_display(&view), "");
    }

    #[test]
    fn host_error_messages_localize_fixed_sentences_and_keep_unknown_detail() {
        assert_eq!(
            host_keys_host_error_display("Paste a host key entry first."),
            "请先粘贴主机密钥条目。"
        );
        assert_eq!(
            host_keys_host_error_display("Choose a `known_hosts` file to import."),
            "请选择要导入的 `known_hosts` 文件。"
        );
        assert_eq!(
            host_keys_host_error_display("Choose a destination file first."),
            "请先选择目标文件。"
        );
        assert_eq!(
            host_keys_host_error_display("Import failed: invalid port: `x`"),
            "导入失败：invalid port: `x`"
        );
        assert_eq!(
            host_keys_host_error_display("Export failed: permission denied"),
            "导出失败：permission denied"
        );
        assert_eq!(
            host_keys_host_error_display("Could not save the host key: disk full"),
            "无法保存主机密钥：disk full"
        );
        // Unknown detail passes through verbatim; empty stays empty.
        assert_eq!(
            host_keys_host_error_display("missing host:port: `x`"),
            "缺少 host:port：`x`"
        );
        assert_eq!(
            host_keys_host_error_display("weird OS detail"),
            "weird OS detail"
        );
        assert_eq!(host_keys_host_error_display("  "), "");
    }

    #[test]
    fn confirmation_copy_names_the_group_delete_and_clear_counts() {
        let mut view = populated_view();
        view.selected_group = 0;
        view.selected_entry = 1;
        assert_eq!(
            known_hosts_confirm_title(KnownHostsConfirm::Remove),
            "移除已保存的主机密钥"
        );
        assert_eq!(
            known_hosts_confirm_button_label(KnownHostsConfirm::Remove),
            "移除"
        );
        let remove = known_hosts_confirm_message(KnownHostsConfirm::Remove, &view);
        assert!(remove.contains("alpha.example:22"), "{remove}");
        assert!(remove.contains("2 个密钥"), "{remove}");
        assert!(remove.contains("整个组"), "{remove}");
        assert!(remove.contains("无法撤销"), "{remove}");
        assert_eq!(
            known_hosts_confirm_title(KnownHostsConfirm::ClearAll),
            "清除全部已知主机"
        );
        assert_eq!(
            known_hosts_confirm_button_label(KnownHostsConfirm::ClearAll),
            "清除全部"
        );
        let clear = known_hosts_confirm_message(KnownHostsConfirm::ClearAll, &view);
        assert!(clear.contains("3 个"), "{clear}");
        assert!(clear.contains("无法撤销"), "{clear}");
        // No selection -> generic remove message.
        view.selected_group = -1;
        view.selected_entry = -1;
        let generic = known_hosts_confirm_message(KnownHostsConfirm::Remove, &view);
        assert!(generic.contains("所选主机"), "{generic}");
    }

    // ---- toolbar / actions ----------------------------------------------

    #[test]
    fn toolbar_enablement_follows_selection_counts_visibility_and_pending() {
        let mut view = KnownHostsView::default();
        // Hidden default: everything disabled even before pending.
        for button in [
            KnownHostsToolbarButton::Add,
            KnownHostsToolbarButton::Edit,
            KnownHostsToolbarButton::Remove,
            KnownHostsToolbarButton::ClearAll,
            KnownHostsToolbarButton::Import,
            KnownHostsToolbarButton::Export,
            KnownHostsToolbarButton::Close,
        ] {
            assert!(
                !known_hosts_toolbar_enabled(&view, false, button),
                "{button:?}"
            );
        }
        view.visible = true;
        assert!(known_hosts_toolbar_enabled(
            &view,
            false,
            KnownHostsToolbarButton::Add
        ));
        assert!(known_hosts_toolbar_enabled(
            &view,
            false,
            KnownHostsToolbarButton::Import
        ));
        assert!(known_hosts_toolbar_enabled(
            &view,
            false,
            KnownHostsToolbarButton::Close
        ));
        assert!(!known_hosts_toolbar_enabled(
            &view,
            false,
            KnownHostsToolbarButton::Edit
        ));
        assert!(!known_hosts_toolbar_enabled(
            &view,
            false,
            KnownHostsToolbarButton::Remove
        ));
        assert!(!known_hosts_toolbar_enabled(
            &view,
            false,
            KnownHostsToolbarButton::ClearAll
        ));
        assert!(!known_hosts_toolbar_enabled(
            &view,
            false,
            KnownHostsToolbarButton::Export
        ));
        let view = populated_view();
        for button in [
            KnownHostsToolbarButton::Add,
            KnownHostsToolbarButton::Edit,
            KnownHostsToolbarButton::Remove,
            KnownHostsToolbarButton::ClearAll,
            KnownHostsToolbarButton::Import,
            KnownHostsToolbarButton::Export,
            KnownHostsToolbarButton::Close,
        ] {
            assert!(
                known_hosts_toolbar_enabled(&view, false, button),
                "{button:?}"
            );
            assert!(
                !known_hosts_toolbar_enabled(&view, true, button),
                "pending disables {button:?}"
            );
        }
        // Keys exist but the Host selection is invalid: Edit/Remove stay off.
        let mut stale = view.clone();
        stale.selected_group = 9;
        stale.selected_entry = 9;
        assert!(!known_hosts_toolbar_enabled(
            &stale,
            false,
            KnownHostsToolbarButton::Edit
        ));
        assert!(!known_hosts_toolbar_enabled(
            &stale,
            false,
            KnownHostsToolbarButton::Remove
        ));
        assert!(known_hosts_toolbar_enabled(
            &stale,
            false,
            KnownHostsToolbarButton::ClearAll
        ));
        assert!(known_hosts_toolbar_enabled(
            &stale,
            false,
            KnownHostsToolbarButton::Export
        ));
    }

    #[test]
    fn action_builders_use_the_exact_host_methods_and_argument_types() {
        let (method, args) = method_and_args(&select_host_key_action(1, 2));
        assert_eq!(method, "select_host_key");
        assert_eq!(args, vec![HostArg::Int(1), HostArg::Int(2)]);
        let (method, args) = method_and_args(&open_host_keys_edit_dialog_action(0, 1));
        assert_eq!(method, "open_host_keys_edit_dialog");
        assert_eq!(args, vec![HostArg::Int(0), HostArg::Int(1)]);
        for (action, expected) in [
            (open_known_hosts_manager_action(), "open_host_keys_manager"),
            (
                close_known_hosts_manager_action(),
                "close_host_keys_manager",
            ),
            (
                open_host_keys_add_dialog_action(),
                "open_host_keys_add_dialog",
            ),
            (
                open_host_keys_import_dialog_action(),
                "open_host_keys_import_dialog",
            ),
            (
                open_host_keys_export_dialog_action(),
                "open_host_keys_export_dialog",
            ),
            (
                cancel_host_keys_add_dialog_action(),
                "cancel_host_keys_add_dialog",
            ),
            (
                submit_host_keys_add_dialog_action(),
                "submit_host_keys_add_dialog",
            ),
            (
                close_host_keys_import_dialog_action(),
                "close_host_keys_import_dialog",
            ),
            (
                import_host_keys_from_dialog_action(),
                "import_host_keys_from_dialog",
            ),
            (
                close_host_keys_export_dialog_action(),
                "close_host_keys_export_dialog",
            ),
            (
                export_host_keys_to_path_action(),
                "export_host_keys_to_path",
            ),
            (
                remove_selected_host_key_action(),
                "remove_selected_host_key",
            ),
            (clear_all_host_keys_action(), "clear_all_host_keys"),
        ] {
            let (method, args) = method_and_args(&action);
            assert_eq!(method, expected);
            assert!(args.is_empty(), "{expected} takes no arguments");
        }
        assert_eq!(
            method_and_args(&update_host_keys_add_text_action(
                "host:22 ssh-ed25519 AAAA"
            )),
            (
                "update_host_keys_add_text",
                vec![HostArg::Str("host:22 ssh-ed25519 AAAA".to_owned())]
            )
        );
        assert_eq!(
            method_and_args(&update_host_keys_import_path_action("C:\\a\\known_hosts")),
            (
                "update_host_keys_import_path",
                vec![HostArg::Str("C:\\a\\known_hosts".to_owned())]
            )
        );
        assert_eq!(
            method_and_args(&update_host_keys_export_path_action("C:\\a\\out.txt")),
            (
                "update_host_keys_export_path",
                vec![HostArg::Str("C:\\a\\out.txt".to_owned())]
            )
        );
    }

    // ---- state sync / pending --------------------------------------------

    #[test]
    fn sync_seeds_open_buffers_and_clears_all_when_manager_closes() {
        let mut view = populated_view();
        let mut state = KnownHostsState::default();
        state.row_menu = Some(KnownHostsRowMenu {
            group: 0,
            entry: 0,
            anchor_x: 0.0,
            anchor_y: 0.0,
            viewport_width: 1000.0,
            viewport_height: 700.0,
        });
        state.sync(&view);
        assert!(state.rendered_open);
        assert_eq!(state.focus, KnownHostsFocus::List);
        assert!(state.confirm.is_none());
        assert!(
            state.row_menu.is_none(),
            "fresh open drops a stale row menu"
        );
        assert!(state.pending.is_none());
        assert!(state.inline_error.is_none());
        // Sub-dialogs closed -> buffers empty.
        assert_eq!(state.add_text, "");
        assert_eq!(state.import_path, "");
        assert_eq!(state.export_path, "");
        // Host opens Add with a prefilled edit draft.
        view.add_visible = true;
        view.add_text = "delta.example:22 ssh-ed25519 AAAA".to_owned();
        view.add_edit_mode = true;
        state.sync(&view);
        assert!(state.rendered_add_open);
        assert_eq!(state.add_text, "delta.example:22 ssh-ed25519 AAAA");
        // Manager closes -> everything cleared (including a pending call).
        state.pending = Some(KnownHostsPending::Remove);
        state.confirm = Some(KnownHostsConfirm::Remove);
        state.row_menu = Some(KnownHostsRowMenu {
            group: 0,
            entry: 0,
            anchor_x: 0.0,
            anchor_y: 0.0,
            viewport_width: 1000.0,
            viewport_height: 700.0,
        });
        state.inline_error = Some("boom".to_owned());
        view.visible = false;
        state.sync(&view);
        assert!(!state.rendered_open);
        assert!(state.pending.is_none());
        assert!(state.confirm.is_none());
        assert!(state.row_menu.is_none());
        assert!(state.inline_error.is_none());
        assert_eq!(state.add_text, "");
        assert!(!state.rendered_add_open);
    }

    #[test]
    fn typing_keeps_local_buffer_until_the_matching_host_echo_arrives() {
        let mut view = populated_view();
        view.add_visible = true;
        view.add_text.clear();
        let mut state = KnownHostsState::default();
        state.sync(&view);
        // Local typing dispatches the full value; Host echo still old.
        assert!(state.append_add_text("abc"));
        assert_eq!(state.add_text, "abc");
        assert_eq!(state.pending_add_echo.as_deref(), Some("abc"));
        view.add_text = "ab".to_owned(); // stale projection
        state.sync(&view);
        assert_eq!(state.add_text, "abc", "late echo must not roll back typing");
        view.add_text = "abc".to_owned(); // matching echo
        state.sync(&view);
        assert_eq!(state.add_text, "abc");
        assert!(state.pending_add_echo.is_none());
        // With no pending echo, the Host becomes authoritative (e.g. edit seed).
        view.add_text = "host:22 ssh-rsa BBBB".to_owned();
        state.sync(&view);
        assert_eq!(state.add_text, "host:22 ssh-rsa BBBB");
        // Backspace syncs a new expected echo.
        assert!(state.backspace_add_text());
        assert_eq!(state.add_text, "host:22 ssh-rsa BBB");
        assert_eq!(
            state.pending_add_echo.as_deref(),
            Some("host:22 ssh-rsa BBB")
        );
        // Control characters / newlines / tabs are filtered; empty text no-op.
        assert!(state.append_add_text(" X\n\tY "));
        assert_eq!(state.add_text, "host:22 ssh-rsa BBB XY ");
        assert!(!state.append_add_text("\n\t"));
        // Import / export buffers follow the same pending-echo rule.
        view.import_visible = true;
        view.import_path_text = "C:\\old".to_owned();
        state.sync(&view);
        assert_eq!(state.import_path, "C:\\old");
        assert!(state.append_import_path("\\new"));
        view.import_path_text = "C:\\old".to_owned();
        state.sync(&view);
        assert_eq!(state.import_path, "C:\\old\\new");
        view.import_path_text = "C:\\old\\new".to_owned();
        state.sync(&view);
        assert!(state.pending_import_echo.is_none());
        view.export_visible = true;
        view.export_path_text = "C:\\out.txt".to_owned();
        state.sync(&view);
        assert_eq!(state.export_path, "C:\\out.txt");
        assert!(state.append_export_path(".bak"));
        assert_eq!(state.export_path, "C:\\out.txt.bak");
        assert!(state.backspace_export_path());
        assert_eq!(state.export_path, "C:\\out.txt.ba");
        // Closing each sub-dialog clears its own buffer only.
        view.add_visible = false;
        state.sync(&view);
        assert_eq!(state.add_text, "");
        assert!(state.rendered_import_open);
        assert_eq!(state.import_path, "C:\\old\\new");
        view.import_visible = false;
        state.sync(&view);
        assert_eq!(state.import_path, "");
    }

    #[test]
    fn pending_submits_resolve_only_from_host_projection_or_error_or_timeout() {
        let mut view = populated_view();
        view.add_visible = true;
        view.add_text = "host:22 ssh-ed25519 AAAA".to_owned();
        let mut state = KnownHostsState::default();
        state.sync(&view);
        let started = Instant::now();
        assert!(state.subdialog_can_submit(&view));
        assert!(state.begin_submit(&view, started));
        assert_eq!(state.pending, Some(KnownHostsPending::SubmitAdd));
        assert!(!state.subdialog_can_submit(&view));
        // Double submit guard.
        assert!(!state.begin_submit(&view, started));
        // A projection that changes nothing does not resolve.
        state.sync_at(&view, started + Duration::from_millis(50));
        assert_eq!(state.pending, Some(KnownHostsPending::SubmitAdd));
        // Host keeps the dialog open with an error text -> resolved.
        view.add_error_text = "Paste a host key entry first.".to_owned();
        state.sync_at(&view, started + Duration::from_millis(60));
        assert!(state.pending.is_none());
        assert!(
            state.inline_error.is_none(),
            "the Host error line is shown instead"
        );
        // Retry: Host closes the dialog -> success resolved.
        view.add_error_text.clear();
        assert!(state.begin_submit(&view, started));
        view.add_visible = false;
        view.add_text.clear();
        state.sync_at(&view, started + Duration::from_millis(80));
        assert!(state.pending.is_none());
        assert!(state.inline_error.is_none());
        assert_eq!(state.add_text, "");
        // Import: stays open with error, then closes on success.
        view.add_visible = false;
        view.import_visible = true;
        view.import_path_text = "C:\\bad".to_owned();
        state.sync_at(&view, started + Duration::from_millis(100));
        state.import_path = "C:\\bad".to_owned();
        assert!(state.begin_submit(&view, started));
        assert_eq!(state.pending, Some(KnownHostsPending::SubmitImport));
        view.import_error_text = "Import failed: nope".to_owned();
        state.sync_at(&view, started + Duration::from_millis(110));
        assert!(state.pending.is_none());
        view.import_error_text.clear();
        assert!(state.begin_submit(&view, started));
        view.import_visible = false;
        state.sync_at(&view, started + Duration::from_millis(120));
        assert!(state.pending.is_none());
        assert_eq!(state.import_path, "");
        // Export: timeout fails closed, keeps the sub-dialog open and shows an
        // inline Chinese failure; nothing assumed exported.
        view.export_visible = true;
        view.export_path_text = "C:\\out.txt".to_owned();
        state.sync_at(&view, started + Duration::from_millis(130));
        assert!(state.begin_submit(&view, started + Duration::from_millis(130)));
        assert_eq!(state.pending, Some(KnownHostsPending::SubmitExport));
        state.sync_at(
            &view,
            started + Duration::from_millis(130) + KNOWN_HOSTS_TIMEOUT - Duration::from_millis(1),
        );
        assert!(state.pending.is_some());
        state.sync_at(
            &view,
            started + Duration::from_millis(130) + KNOWN_HOSTS_TIMEOUT,
        );
        assert!(state.pending.is_none());
        assert_eq!(
            state.inline_error.as_deref(),
            Some("导出未完成。请检查路径后重试。")
        );
        assert!(state.rendered_export_open);
    }

    #[test]
    fn empty_submit_is_not_dispatched_and_whitespace_only_is_blocked() {
        let mut view = populated_view();
        view.add_visible = true;
        view.add_text = "   ".to_owned();
        let mut state = KnownHostsState::default();
        state.sync(&view);
        assert!(!state.subdialog_can_submit(&view));
        assert!(!state.begin_submit(&view, Instant::now()));
        assert!(state.pending.is_none());
        view.add_text = "host:22 ssh-ed25519 AAAA".to_owned();
        state.sync(&view);
        assert!(state.subdialog_can_submit(&view));
        // Import with empty path similarly blocked.
        view.add_visible = false;
        view.import_visible = true;
        view.import_path_text = "  ".to_owned();
        state.sync(&view);
        assert!(!state.subdialog_can_submit(&view));
        assert!(!state.begin_submit(&view, Instant::now()));
    }

    #[test]
    fn worker_error_status_resolves_pending_with_localized_inline_error() {
        let mut view = populated_view();
        let mut state = KnownHostsState::default();
        state.sync(&view);
        let started = Instant::now();
        // Remove worker error: status "<method>: <detail>".
        state.confirm = Some(KnownHostsConfirm::Remove);
        assert!(state.begin_remove(&view, started));
        assert!(
            state.confirm.is_none(),
            "commit clears the local confirmation"
        );
        state.observe_status("remove_selected_host_key: disk is read-only");
        assert!(state.pending.is_none());
        assert_eq!(
            state.inline_error.as_deref(),
            Some("移除主机密钥失败：disk is read-only")
        );
        // Unrelated status text / partial method names do not resolve.
        assert!(state.begin_clear_all(&view, started));
        state.observe_status("status bar text");
        assert!(state.pending.is_some());
        state.observe_status("clear_all_host_keys_extra: nope");
        assert!(state.pending.is_some());
        // Empty detail falls back to the timeout message.
        state.observe_status("clear_all_host_keys: ");
        assert!(state.pending.is_none());
        assert_eq!(state.inline_error.as_deref(), Some("清除未完成，请重试。"));
        // Add submit worker error.
        view.add_visible = true;
        view.add_text = "host:22 ssh-ed25519 AAAA".to_owned();
        state.sync(&view);
        state.inline_error = None;
        assert!(state.begin_submit(&view, started));
        state.observe_status("submit_host_keys_add_dialog: permission denied");
        assert!(state.pending.is_none());
        assert_eq!(
            state.inline_error.as_deref(),
            Some("添加主机密钥失败：permission denied")
        );
    }

    #[test]
    fn identical_host_error_retry_waits_for_timeout_while_a_new_error_resolves() {
        let mut view = populated_view();
        view.add_visible = true;
        view.add_text = "bad".to_owned();
        let mut state = KnownHostsState::default();
        state.sync(&view);
        let started = Instant::now();
        // First failure answers a call whose baseline was clean.
        assert!(state.begin_submit(&view, started));
        view.add_error_text = "the entry could not be parsed".to_owned();
        state.sync_at(&view, started + Duration::from_millis(20));
        assert!(state.pending.is_none());
        // Retrying with the same error text produces no observable projection
        // change: keep the pending guard until the different error or timeout.
        state.inline_error = None;
        assert!(state.begin_submit(&view, started + Duration::from_millis(30)));
        state.sync_at(&view, started + Duration::from_millis(40));
        assert!(state.pending.is_some());
        view.add_error_text = "Paste a host key entry first.".to_owned();
        state.sync_at(&view, started + Duration::from_millis(50));
        assert!(state.pending.is_none());
        // Now the baseline already carries the shown error: an identical error
        // again is resolved by the timeout, not by the stale line.
        assert!(state.begin_submit(&view, started + Duration::from_millis(60)));
        state.sync_at(
            &view,
            started + Duration::from_millis(60) + KNOWN_HOSTS_TIMEOUT - Duration::from_millis(1),
        );
        assert!(state.pending.is_some());
        state.sync_at(
            &view,
            started + Duration::from_millis(60) + KNOWN_HOSTS_TIMEOUT,
        );
        assert!(state.pending.is_none());
        assert_eq!(state.inline_error.as_deref(), Some("添加未完成，请重试。"));
        // A new, different Host error resolves the retry immediately.
        state.inline_error = None;
        view.add_error_text = "Paste a host key entry first.".to_owned();
        assert!(state.begin_submit(&view, started + Duration::from_millis(70)));
        view.add_error_text = "missing key data: `bad`".to_owned();
        state.sync_at(&view, started + Duration::from_millis(80));
        assert!(state.pending.is_none());
        assert!(state.inline_error.is_none());
    }

    #[test]
    fn remove_and_clear_pending_resolve_from_group_or_count_changes_and_timeout() {
        let mut view = populated_view();
        let mut state = KnownHostsState::default();
        state.sync(&view);
        let started = Instant::now();
        // Remove requires a valid selection; begin clears the local confirm.
        state.confirm = Some(KnownHostsConfirm::Remove);
        assert!(state.begin_remove(&view, started));
        assert!(state.confirm.is_none());
        assert_eq!(state.pending, Some(KnownHostsPending::Remove));
        assert!(!state.begin_remove(&view, started));
        // Unchanged projection keeps pending; selection-only change too.
        state.sync_at(&view, started + Duration::from_millis(20));
        assert_eq!(state.pending, Some(KnownHostsPending::Remove));
        view.selected_group = 1;
        view.selected_entry = 0;
        state.sync_at(&view, started + Duration::from_millis(30));
        assert_eq!(state.pending, Some(KnownHostsPending::Remove));
        // Key count drops -> removal resolved.
        view.groups[0].entries.pop();
        view.key_count = 2;
        state.sync_at(&view, started + Duration::from_millis(40));
        assert!(state.pending.is_none());
        assert!(state.inline_error.is_none());
        // Clear All: requires keys; resolves when groups/key count empty.
        let mut view = populated_view();
        state.sync_at(&view, started);
        state.confirm = Some(KnownHostsConfirm::ClearAll);
        assert!(state.begin_clear_all(&view, started));
        assert!(state.pending.is_some());
        state.sync_at(&view, started + Duration::from_millis(20));
        assert!(state.pending.is_some());
        view.groups.clear();
        view.key_count = 0;
        view.selected_group = -1;
        view.selected_entry = -1;
        state.sync_at(&view, started + Duration::from_millis(30));
        assert!(state.pending.is_none());
        // Timeout keeps the manager open with an inline Chinese error.
        let view = populated_view();
        state.sync_at(&view, started);
        state.inline_error = None;
        assert!(state.begin_remove(&view, started));
        state.sync_at(&view, started + KNOWN_HOSTS_TIMEOUT);
        assert!(state.pending.is_none());
        assert_eq!(state.inline_error.as_deref(), Some("移除未完成，请重试。"));
        assert!(state.rendered_open);
    }

    #[test]
    fn begin_remove_clear_reject_invalid_selection_and_empty_store() {
        let mut view = KnownHostsView::default();
        view.visible = true;
        let mut state = KnownHostsState::default();
        state.sync(&view);
        assert!(!state.begin_remove(&view, Instant::now()));
        assert!(!state.begin_clear_all(&view, Instant::now()));
        assert!(state.pending.is_none());
        let mut view = populated_view();
        view.selected_group = 5;
        state.sync(&view);
        assert!(!state.begin_remove(&view, Instant::now()));
        assert!(state.pending.is_none());
    }

    // ---- key router ------------------------------------------------------

    #[test]
    fn manager_keys_route_escape_navigation_focus_and_activation() {
        let view = populated_view();
        let state = KnownHostsState::default();
        let intent = |key: &str, mods: KnownHostsKeyMods| {
            known_hosts_key_intent(&view, &state, key, Some(key), false, mods)
        };
        assert_eq!(
            intent("escape", mods(false)),
            KnownHostsKeyIntent::CloseManager
        );
        assert_eq!(intent("tab", mods(false)), KnownHostsKeyIntent::FocusNext);
        assert_eq!(intent("tab", mods(true)), KnownHostsKeyIntent::FocusPrev);
        assert_eq!(
            intent("down", mods(false)),
            KnownHostsKeyIntent::MoveSelection(1)
        );
        assert_eq!(
            intent("up", mods(false)),
            KnownHostsKeyIntent::MoveSelection(-1)
        );
        assert_eq!(
            intent("enter", mods(false)),
            KnownHostsKeyIntent::ActivateFocus
        );
        assert_eq!(
            intent("space", mods(false)),
            KnownHostsKeyIntent::ActivateFocus
        );
        // Manager has no editable field: printable text and Ctrl+V do nothing.
        assert_eq!(intent("a", mods(false)), KnownHostsKeyIntent::Ignore);
        let ctrl_v = KnownHostsKeyMods {
            control: true,
            alt: false,
            shift: false,
            platform: false,
        };
        assert_eq!(intent("v", ctrl_v), KnownHostsKeyIntent::Ignore);
        assert_eq!(intent("c", ctrl_v), KnownHostsKeyIntent::Ignore);
    }

    #[test]
    fn row_context_menu_defaults_closed_and_only_escape_dismisses_it() {
        let view = populated_view();
        assert!(KnownHostsState::default().row_menu.is_none());
        let menu_state = KnownHostsState {
            row_menu: Some(KnownHostsRowMenu {
                group: 0,
                entry: 1,
                anchor_x: 120.0,
                anchor_y: 64.0,
                viewport_width: 1000.0,
                viewport_height: 700.0,
            }),
            ..KnownHostsState::default()
        };
        let intent = |key: &str, mods: KnownHostsKeyMods| {
            known_hosts_key_intent(&view, &menu_state, key, Some(key), false, mods)
        };
        assert_eq!(
            intent("escape", mods(false)),
            KnownHostsKeyIntent::DismissRowMenu
        );
        // The menu owns the keyboard: no navigation / activation leaks behind.
        for key in ["enter", "space", "tab", "down", "up", "a"] {
            assert_eq!(
                intent(key, mods(false)),
                KnownHostsKeyIntent::Ignore,
                "{key}"
            );
        }
        // A pending Host call still wins over the menu (Esc swallowed).
        let pending_state = KnownHostsState {
            pending: Some(KnownHostsPending::Remove),
            ..menu_state
        };
        assert_eq!(
            known_hosts_key_intent(
                &view,
                &pending_state,
                "escape",
                Some("escape"),
                false,
                mods(false)
            ),
            KnownHostsKeyIntent::Ignore
        );
    }

    #[test]
    fn focus_order_cycles_list_and_the_six_manager_controls() {
        // Visual order: List -> Add -> Import -> Export -> ClearAll -> Close.
        assert_eq!(
            KNOWN_HOSTS_FOCUS_ORDER,
            [
                KnownHostsFocus::List,
                KnownHostsFocus::Add,
                KnownHostsFocus::Import,
                KnownHostsFocus::Export,
                KnownHostsFocus::ClearAll,
                KnownHostsFocus::Close,
            ]
        );
        let mut focus = KnownHostsFocus::List;
        let mut seen = vec![focus];
        for _ in 0..KNOWN_HOSTS_FOCUS_ORDER.len() {
            focus = known_hosts_next_focus(focus, true);
            seen.push(focus);
        }
        let mut expected = KNOWN_HOSTS_FOCUS_ORDER.to_vec();
        expected.push(KnownHostsFocus::List);
        assert_eq!(seen, expected);
        assert_eq!(
            known_hosts_next_focus(KnownHostsFocus::Close, true),
            KnownHostsFocus::List
        );
        assert_eq!(
            known_hosts_next_focus(KnownHostsFocus::List, false),
            KnownHostsFocus::Close
        );
        // Edit / Remove are row-context-menu actions, not tab stops.
        assert!(!KNOWN_HOSTS_FOCUS_ORDER.contains(&KnownHostsFocus::Edit));
        assert!(!KNOWN_HOSTS_FOCUS_ORDER.contains(&KnownHostsFocus::Remove));
        assert_eq!(KnownHostsFocus::List.toolbar_button(), None);
        assert_eq!(
            KnownHostsFocus::Remove.toolbar_button(),
            Some(KnownHostsToolbarButton::Remove)
        );
        assert_eq!(
            KnownHostsFocus::from_button(KnownHostsToolbarButton::Export),
            KnownHostsFocus::Export
        );
    }

    #[test]
    fn selection_moves_across_groups_with_wraparound() {
        let mut view = populated_view();
        assert_eq!(known_hosts_next_selection(&view, 1), Some((0, 1)));
        assert_eq!(known_hosts_next_selection(&view, 2), Some((1, 0)));
        view.selected_group = 1;
        view.selected_entry = 0;
        assert_eq!(
            known_hosts_next_selection(&view, 1),
            Some((0, 0)),
            "wraps past the end"
        );
        assert_eq!(known_hosts_next_selection(&view, -1), Some((0, 1)));
        // Unset selection starts at the first / last entry.
        view.selected_group = -1;
        view.selected_entry = -1;
        assert_eq!(known_hosts_next_selection(&view, 1), Some((0, 0)));
        assert_eq!(known_hosts_next_selection(&view, -1), Some((1, 0)));
        // Empty store -> None.
        let empty = KnownHostsView::default();
        assert_eq!(known_hosts_next_selection(&empty, 1), None);
    }

    #[test]
    fn destructive_confirm_ignores_enter_space_tab_and_escape_cancels_locally() {
        let view = populated_view();
        for confirm in [KnownHostsConfirm::Remove, KnownHostsConfirm::ClearAll] {
            let state = KnownHostsState {
                confirm: Some(confirm),
                ..KnownHostsState::default()
            };
            let intent = |key: &str, mods: KnownHostsKeyMods| {
                known_hosts_key_intent(&view, &state, key, Some(key), false, mods)
            };
            // Enter / Numpad Enter / Space / Tab never produce a confirm action.
            for key in ["enter", "return", "space", "tab"] {
                assert_eq!(
                    intent(key, mods(false)),
                    KnownHostsKeyIntent::Ignore,
                    "{confirm:?} {key} must not confirm"
                );
            }
            // Escape cancels the local confirmation only.
            assert_eq!(
                intent("escape", mods(false)),
                KnownHostsKeyIntent::CancelConfirm
            );
            // Printable text, Ctrl+V and other chords are swallowed.
            assert_eq!(intent("c", mods(false)), KnownHostsKeyIntent::Ignore);
            let ctrl_v = KnownHostsKeyMods {
                control: true,
                alt: false,
                shift: false,
                platform: false,
            };
            assert_eq!(intent("v", ctrl_v), KnownHostsKeyIntent::Ignore);
        }
    }

    #[test]
    fn subdialog_keys_type_paste_submit_and_cancel_only_the_subdialog() {
        let mut view = populated_view();
        view.add_visible = true;
        let state = KnownHostsState::default();
        let intent = |key: &str, key_char: Option<&str>, mods: KnownHostsKeyMods| {
            known_hosts_key_intent(&view, &state, key, key_char, false, mods)
        };
        assert_eq!(
            intent("a", Some("a"), mods(false)),
            KnownHostsKeyIntent::AppendText("a".to_owned())
        );
        assert_eq!(
            intent("space", Some(" "), mods(false)),
            KnownHostsKeyIntent::AppendText(" ".to_owned())
        );
        assert_eq!(
            intent("backspace", None, mods(false)),
            KnownHostsKeyIntent::Backspace
        );
        assert_eq!(
            intent("enter", None, mods(false)),
            KnownHostsKeyIntent::SubmitSubdialog
        );
        assert_eq!(
            intent("escape", None, mods(false)),
            KnownHostsKeyIntent::CancelSubdialog
        );
        let ctrl_v = KnownHostsKeyMods {
            control: true,
            alt: false,
            shift: false,
            platform: false,
        };
        assert_eq!(intent("v", Some("v"), ctrl_v), KnownHostsKeyIntent::Paste);
        // Select-all / copy / cut are routed to the shared line editor.
        assert_eq!(
            intent("a", Some("a"), ctrl_v),
            KnownHostsKeyIntent::SelectAll
        );
        assert_eq!(intent("c", Some("c"), ctrl_v), KnownHostsKeyIntent::Copy);
        assert_eq!(intent("x", Some("x"), ctrl_v), KnownHostsKeyIntent::Cut);
        // Caret motion / Delete are single-line editing intents.
        assert_eq!(
            intent("left", None, mods(false)),
            KnownHostsKeyIntent::MoveCaret(Motion::Left, false)
        );
        assert_eq!(
            intent("home", None, mods(true)),
            KnownHostsKeyIntent::MoveCaret(Motion::Home, true)
        );
        assert_eq!(
            intent("delete", None, mods(false)),
            KnownHostsKeyIntent::Delete
        );
        let ctrl_left = KnownHostsKeyMods {
            control: true,
            shift: true,
            ..ctrl_v
        };
        assert_eq!(
            intent("left", Some("left"), ctrl_left),
            KnownHostsKeyIntent::MoveCaret(Motion::WordLeft, true)
        );
        // Other command chords are consumed without effect.
        assert_eq!(intent("b", Some("b"), ctrl_v), KnownHostsKeyIntent::Ignore);
        let alt = KnownHostsKeyMods {
            control: false,
            alt: true,
            shift: false,
            platform: false,
        };
        assert_eq!(intent("a", Some("a"), alt), KnownHostsKeyIntent::Ignore);
        // Named non-printable keys are swallowed, never typed as their names.
        assert_eq!(intent("f1", None, mods(false)), KnownHostsKeyIntent::Ignore);
        // Dead-key compose start (prefer_character_input) is swallowed.
        assert_eq!(
            known_hosts_key_intent(&view, &state, "^", Some("^"), true, mods(false)),
            KnownHostsKeyIntent::Ignore
        );
        // Import and Export sub-dialogs route the same text intents.
        view.add_visible = false;
        view.import_visible = true;
        let intent = |key: &str, key_char: Option<&str>, mods: KnownHostsKeyMods| {
            known_hosts_key_intent(&view, &state, key, key_char, false, mods)
        };
        assert_eq!(
            intent("enter", None, mods(false)),
            KnownHostsKeyIntent::SubmitSubdialog
        );
        assert_eq!(
            intent("escape", None, mods(false)),
            KnownHostsKeyIntent::CancelSubdialog
        );
        view.import_visible = false;
        view.export_visible = true;
        let intent = |key: &str, key_char: Option<&str>, mods: KnownHostsKeyMods| {
            known_hosts_key_intent(&view, &state, key, key_char, false, mods)
        };
        assert_eq!(
            intent("enter", None, mods(false)),
            KnownHostsKeyIntent::SubmitSubdialog
        );
        assert_eq!(
            intent("escape", None, mods(false)),
            KnownHostsKeyIntent::CancelSubdialog
        );
    }

    #[test]
    fn pending_calls_swallow_every_key_including_escape_and_enter() {
        let mut view = populated_view();
        let mut state = KnownHostsState::default();
        state.sync(&view);
        // Pending Remove in the manager.
        assert!(state.begin_remove(&view, Instant::now()));
        for key in ["escape", "enter", "tab", "down", "up", "space", "a"] {
            assert_eq!(
                known_hosts_key_intent(&view, &state, key, Some(key), false, mods(false)),
                KnownHostsKeyIntent::Ignore,
                "{key} while pending"
            );
        }
        // Pending submit in a sub-dialog.
        let mut state = KnownHostsState::default();
        view.add_visible = true;
        view.add_text = "host:22 ssh-ed25519 AAAA".to_owned();
        state.sync(&view);
        assert!(state.begin_submit(&view, Instant::now()));
        for key in ["escape", "enter", "backspace", "a"] {
            assert_eq!(
                known_hosts_key_intent(&view, &state, key, Some(key), false, mods(false)),
                KnownHostsKeyIntent::Ignore,
                "{key} while submit pending"
            );
        }
        let ctrl_v = KnownHostsKeyMods {
            control: true,
            alt: false,
            shift: false,
            platform: false,
        };
        assert_eq!(
            known_hosts_key_intent(&view, &state, "v", Some("v"), false, ctrl_v),
            KnownHostsKeyIntent::Ignore
        );
    }

    #[test]
    fn active_subdialog_priority_is_add_then_import_then_export() {
        let mut view = populated_view();
        view.add_visible = true;
        view.import_visible = true;
        view.export_visible = true;
        assert_eq!(
            known_hosts_active_subdialog(&view),
            Some(KnownHostsSubdialog::Add)
        );
        view.add_visible = false;
        assert_eq!(
            known_hosts_active_subdialog(&view),
            Some(KnownHostsSubdialog::Import)
        );
        view.import_visible = false;
        assert_eq!(
            known_hosts_active_subdialog(&view),
            Some(KnownHostsSubdialog::Export)
        );
        view.export_visible = false;
        assert_eq!(known_hosts_active_subdialog(&view), None);
    }

    #[test]
    fn host_keys_error_confirm_and_count_copy_switch_language() {
        use crate::view::language::Language;

        i18n::set_active_language(Language::ZhCn);
        assert_eq!(
            host_keys_host_error_display("Paste a host key entry first."),
            "请先粘贴主机密钥条目。"
        );
        assert_eq!(
            host_keys_host_error_display("Import failed: bad line"),
            "导入失败：bad line"
        );
        assert_eq!(
            host_keys_host_error_display("Could not save the host key: denied"),
            "无法保存主机密钥：denied"
        );
        assert_eq!(
            KnownHostsPending::SubmitImport.error_message("denied"),
            "导入主机密钥失败：denied"
        );
        assert_eq!(
            host_keys_tr(KnownHostsPending::Remove.timeout_message()),
            "移除未完成，请重试。"
        );
        assert_eq!(
            known_hosts_confirm_title(KnownHostsConfirm::Remove),
            "移除已保存的主机密钥"
        );
        assert_eq!(
            known_hosts_confirm_title(KnownHostsConfirm::ClearAll),
            "清除全部已知主机"
        );
        assert_eq!(
            known_hosts_confirm_message(KnownHostsConfirm::Remove, &KnownHostsView::default()),
            "移除所选主机的全部已保存密钥？此操作无法撤销。"
        );
        assert_eq!(
            known_hosts_confirm_message(KnownHostsConfirm::ClearAll, &KnownHostsView::default()),
            "从磁盘移除全部 0 个已保存的主机密钥？此操作无法撤销。"
        );
        assert_eq!(host_keys_tr("Cancel"), "取消");
        // Icon-only toolbar tooltips and short empty-state / details hints.
        assert_eq!(host_keys_tr("Add known host"), "添加已知主机");
        assert_eq!(host_keys_tr("Import known hosts"), "导入已知主机");
        assert_eq!(host_keys_tr("Export known hosts"), "导出已知主机");
        assert_eq!(host_keys_tr("Clear all host keys"), "清空所有主机密钥");
        assert_eq!(
            host_keys_tr("No host keys saved yet"),
            "还没有保存的主机密钥"
        );
        assert_eq!(
            host_keys_tr("Select a key to view details"),
            "选择一项查看详情"
        );

        i18n::set_active_language(Language::EnUs);
        assert_eq!(
            host_keys_host_error_display("Paste a host key entry first."),
            "Paste a host key entry first."
        );
        assert_eq!(
            host_keys_host_error_display("Import failed: bad line"),
            "Import failed: bad line"
        );
        assert_eq!(
            host_keys_host_error_display("Could not save the host key: denied"),
            "Could not save the host key: denied"
        );
        // Raw unknown Host detail stays verbatim in both languages.
        assert_eq!(
            host_keys_host_error_display("disk is read-only"),
            "disk is read-only"
        );
        assert_eq!(
            KnownHostsPending::SubmitImport.error_message("denied"),
            "Could not import host keys: denied"
        );
        assert_eq!(
            host_keys_tr(KnownHostsPending::Remove.timeout_message()),
            "Remove did not complete. Try again."
        );
        assert_eq!(
            known_hosts_confirm_title(KnownHostsConfirm::Remove),
            "Remove saved host key"
        );
        assert_eq!(
            known_hosts_confirm_title(KnownHostsConfirm::ClearAll),
            "Clear all known hosts"
        );
        assert_eq!(
            known_hosts_confirm_message(KnownHostsConfirm::Remove, &KnownHostsView::default()),
            "Remove all saved keys for the selected host? This cannot be undone."
        );
        assert_eq!(
            known_hosts_confirm_message(KnownHostsConfirm::ClearAll, &KnownHostsView::default()),
            "Remove all 0 saved host keys from disk? This cannot be undone."
        );
        assert_eq!(host_keys_tr("Cancel"), "Cancel");
        assert_eq!(host_keys_tr("Add known host"), "Add known host");
        assert_eq!(host_keys_tr("Import known hosts"), "Import known hosts");
        assert_eq!(host_keys_tr("Export known hosts"), "Export known hosts");
        assert_eq!(host_keys_tr("Clear all host keys"), "Clear all host keys");
        assert_eq!(
            host_keys_tr("No host keys saved yet"),
            "No host keys saved yet"
        );
        assert_eq!(
            host_keys_tr("Select a key to view details"),
            "Select a key to view details"
        );
        let mut view = KnownHostsView::default();
        view.status_kind_text = "host-keys-opened".to_owned();
        view.status_param_1_text = "3".to_owned();
        view.status_text = "Opened the Known Hosts manager: 3 saved host key group(s).".to_owned();
        assert_eq!(host_keys_status_display(&view), view.status_text);
        i18n::set_active_language(Language::ZhCn);
        assert_eq!(
            host_keys_status_display(&view),
            "已打开主机密钥管理器：3 个已保存的主机密钥组。"
        );
        i18n::set_active_language(Language::EnUs);

        i18n::set_active_language(Language::ZhCn);
        assert_eq!(
            KnownHostsPending::SubmitImport.error_message("denied"),
            "导入主机密钥失败：denied"
        );
        assert_eq!(
            known_hosts_confirm_message(KnownHostsConfirm::ClearAll, &KnownHostsView::default()),
            "从磁盘移除全部 0 个已保存的主机密钥？此操作无法撤销。"
        );
    }
}

/// Stage E / E10d: shared single-line [`text_edit`] caret / selection model in
/// the Known Hosts Add / Import / Export sub-dialog fields.
#[cfg(test)]
mod text_edit_model_tests {
    use super::*;

    fn open_state(
        add: Option<&str>,
        import: Option<&str>,
        export: Option<&str>,
    ) -> KnownHostsState {
        let view = KnownHostsView {
            visible: true,
            add_visible: add.is_some(),
            add_text: add.unwrap_or("").to_owned(),
            import_visible: import.is_some(),
            import_path_text: import.unwrap_or("").to_owned(),
            export_visible: export.is_some(),
            export_path_text: export.unwrap_or("").to_owned(),
            ..KnownHostsView::default()
        };
        let mut state = KnownHostsState::default();
        state.sync(&view);
        state
    }

    #[test]
    fn host_keys_caret_edits_in_the_middle_for_all_three_fields() {
        let mut state = open_state(Some("alpha.example:22 ssh-ed25519 AAAA"), None, None);
        assert_eq!(
            state.field_caret(KnownHostsSubdialog::Add),
            Caret::at(33),
            "opening seeds the caret at the end of the Host draft"
        );
        assert!(state.move_caret(KnownHostsSubdialog::Add, Motion::Home, false));
        assert!(state.append_text(KnownHostsSubdialog::Add, "ssh-ed25519 "));
        assert_eq!(
            state.add_text,
            "ssh-ed25519 alpha.example:22 ssh-ed25519 AAAA"
        );
        assert_eq!(state.field_caret(KnownHostsSubdialog::Add), Caret::at(12));
        assert_eq!(
            state.pending_add_echo.as_deref(),
            Some("ssh-ed25519 alpha.example:22 ssh-ed25519 AAAA")
        );
        // Word motions + Delete forward edit at the caret, not at the end.
        assert!(state.move_caret(KnownHostsSubdialog::Add, Motion::WordRight, false));
        assert_eq!(state.field_caret(KnownHostsSubdialog::Add), Caret::at(28));
        assert!(state.delete_text(KnownHostsSubdialog::Add));
        assert_eq!(
            state.add_text,
            "ssh-ed25519 alpha.example:22ssh-ed25519 AAAA"
        );
        assert!(state.backspace(KnownHostsSubdialog::Add));
        assert_eq!(
            state.add_text,
            "ssh-ed25519 alpha.example:2ssh-ed25519 AAAA"
        );
        // Control characters are still filtered at the caret.
        assert!(!state.append_text(KnownHostsSubdialog::Add, "\r\n\t"));
        assert_eq!(
            state.add_text,
            "ssh-ed25519 alpha.example:2ssh-ed25519 AAAA"
        );

        // Import and Export fields use the same model and keep their own caret.
        let mut state = open_state(None, Some("C:\\old\\known_hosts"), Some("D:\\out.txt"));
        assert_eq!(
            state.field_caret(KnownHostsSubdialog::Import),
            Caret::at(18)
        );
        assert!(state.move_caret(KnownHostsSubdialog::Import, Motion::Home, false));
        for _ in 0..3 {
            assert!(state.move_caret(KnownHostsSubdialog::Import, Motion::Right, false));
        }
        assert!(state.append_text(KnownHostsSubdialog::Import, "new\\"));
        assert_eq!(state.import_path, "C:\\new\\old\\known_hosts");
        assert_eq!(state.field_caret(KnownHostsSubdialog::Import), Caret::at(7));
        assert_eq!(
            state.pending_import_echo.as_deref(),
            Some("C:\\new\\old\\known_hosts")
        );
        assert_eq!(
            state.field_caret(KnownHostsSubdialog::Export),
            Caret::at(10)
        );
        assert!(state.move_caret(KnownHostsSubdialog::Export, Motion::Left, false));
        assert!(state.append_text(KnownHostsSubdialog::Export, "2"));
        assert_eq!(state.export_path, "D:\\out.tx2t");
        assert_eq!(
            state.field_caret(KnownHostsSubdialog::Export),
            Caret::at(10)
        );
        assert_eq!(state.pending_export_echo.as_deref(), Some("D:\\out.tx2t"));
        // The untouched Add field keeps its buffer and caret state.
        assert_eq!(state.field_text(KnownHostsSubdialog::Add), "");
    }

    #[test]
    fn host_keys_selection_copy_cut_paste_and_unicode_use_char_indices() {
        let mut state = open_state(None, Some("C:\\keys\\密钥文件.txt"), None);
        assert!(state.move_caret(KnownHostsSubdialog::Import, Motion::Home, true));
        assert_eq!(
            state.copy_selection(KnownHostsSubdialog::Import).as_deref(),
            Some("C:\\keys\\密钥文件.txt")
        );
        // Shift+Home from the end selects everything; right collapses to end.
        assert!(state.move_caret(KnownHostsSubdialog::Import, Motion::Right, false));
        assert_eq!(
            state.field_caret(KnownHostsSubdialog::Import),
            Caret::at(16)
        );
        // Ctrl+Shift+WordLeft extends over the (punctuation-joined) word; cut
        // removes the whole selection and collapses the caret to the start.
        assert!(state.move_caret(KnownHostsSubdialog::Import, Motion::WordLeft, true));
        assert_eq!(
            state.copy_selection(KnownHostsSubdialog::Import).as_deref(),
            Some("C:\\keys\\密钥文件.txt")
        );
        let cut = state.cut_selection(KnownHostsSubdialog::Import);
        assert_eq!(cut.as_deref(), Some("C:\\keys\\密钥文件.txt"));
        assert_eq!(state.import_path, "");
        assert_eq!(state.field_caret(KnownHostsSubdialog::Import), Caret::at(0));
        assert_eq!(state.pending_import_echo.as_deref(), Some(""));
        assert!(state.append_text(KnownHostsSubdialog::Import, &cut.unwrap()));
        assert_eq!(state.import_path, "C:\\keys\\密钥文件.txt");
        assert_eq!(
            state.field_caret(KnownHostsSubdialog::Import),
            Caret::at(16)
        );
        // Emoji is one scalar: Left / Backspace step over it as one character.
        let mut emoji = open_state(Some("a😀b"), None, None);
        assert!(emoji.move_caret(KnownHostsSubdialog::Add, Motion::Left, false));
        assert!(emoji.move_caret(KnownHostsSubdialog::Add, Motion::Left, false));
        assert_eq!(emoji.field_caret(KnownHostsSubdialog::Add), Caret::at(1));
        assert!(emoji.backspace(KnownHostsSubdialog::Add));
        assert_eq!(emoji.add_text, "😀b");
        assert_eq!(emoji.field_caret(KnownHostsSubdialog::Add), Caret::at(0));
    }

    #[test]
    fn host_keys_echo_keeps_caret_and_host_adoption_places_caret_at_end() {
        let mut state = open_state(Some("host:22 ssh-ed25519 AAAA"), None, None);
        assert!(state.move_caret(KnownHostsSubdialog::Add, Motion::Home, false));
        assert!(state.append_text(KnownHostsSubdialog::Add, "new-"));
        let echo = KnownHostsView {
            visible: true,
            add_visible: true,
            add_text: "new-host:22 ssh-ed25519 AAAA".to_owned(),
            ..KnownHostsView::default()
        };
        state.sync(&echo);
        state.sync(&echo);
        assert_eq!(state.add_text, "new-host:22 ssh-ed25519 AAAA");
        assert_eq!(
            state.field_caret(KnownHostsSubdialog::Add),
            Caret::at(4),
            "matching Host echo must not move the caret to the end"
        );
        assert_eq!(state.pending_add_echo, None);
        // A Host-initiated draft change (no local edit pending) is adopted with
        // the caret at the end of the new value.
        let host = KnownHostsView {
            visible: true,
            add_visible: true,
            add_text: "other.example:2222 ssh-rsa BBBB".to_owned(),
            ..KnownHostsView::default()
        };
        state.sync(&host);
        assert_eq!(state.add_text, "other.example:2222 ssh-rsa BBBB");
        assert_eq!(state.field_caret(KnownHostsSubdialog::Add), Caret::at(31));
        // Closing the sub-dialog clears the buffer and its caret.
        let closed = KnownHostsView {
            visible: true,
            add_visible: false,
            ..KnownHostsView::default()
        };
        state.sync(&closed);
        assert_eq!(state.add_text, "");
        assert_eq!(
            state.field_caret(KnownHostsSubdialog::Add),
            Caret::default()
        );
    }

    #[test]
    fn host_keys_key_intents_keep_pending_and_confirm_layer_guards() {
        let mut view = KnownHostsView {
            visible: true,
            add_visible: true,
            add_text: "host:22 ssh-ed25519 AAAA".to_owned(),
            ..KnownHostsView::default()
        };
        let mut state = KnownHostsState::default();
        state.sync(&view);
        let ctrl = KnownHostsKeyMods {
            control: true,
            alt: false,
            shift: false,
            platform: false,
        };
        let plain = KnownHostsKeyMods {
            control: false,
            alt: false,
            shift: false,
            platform: false,
        };
        assert_eq!(
            known_hosts_key_intent(&view, &state, "v", Some("v"), false, ctrl),
            KnownHostsKeyIntent::Paste
        );
        assert_eq!(
            known_hosts_key_intent(&view, &state, "end", None, false, ctrl),
            KnownHostsKeyIntent::MoveCaret(Motion::End, false)
        );
        assert_eq!(
            known_hosts_key_intent(&view, &state, "right", None, false, plain),
            KnownHostsKeyIntent::MoveCaret(Motion::Right, false)
        );
        // Pending submit swallows every editing / clipboard intent.
        view.add_text = "host:22 ssh-ed25519 AAAA".to_owned();
        assert!(state.begin_submit(&view, Instant::now()));
        for key in ["backspace", "delete", "left", "home"] {
            assert_eq!(
                known_hosts_key_intent(&view, &state, key, None, false, plain),
                KnownHostsKeyIntent::Ignore,
                "{key} while submit pending"
            );
        }
        for key in ["a", "c", "x", "v"] {
            assert_eq!(
                known_hosts_key_intent(&view, &state, key, Some(key), false, ctrl),
                KnownHostsKeyIntent::Ignore,
                "{key} while submit pending"
            );
        }
    }
}

/// Task-89: shared text-field context-menu capability snapshot for Known Hosts.
#[cfg(test)]
mod text_menu_caps_tests {
    use super::*;

    #[test]
    fn host_keys_text_menu_caps_follow_active_field_selection_pending_and_layer() {
        use crate::view::text_context_menu::TextMenuCaps;
        let view = KnownHostsView {
            visible: true,
            add_visible: true,
            add_text: "host:22 ssh-ed25519 AAAA".to_owned(),
            ..KnownHostsView::default()
        };
        let mut state = KnownHostsState::default();
        state.sync(&view);
        // Add field: non-secret editable text, no selection yet.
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
        // Ctrl+A creates a selection -> Copy enabled, Cut allowed (non-secret).
        assert!(state.select_all(KnownHostsSubdialog::Add));
        let caps = state.text_menu_caps(&view);
        assert!(caps.has_selection && caps.editable && !caps.masked);
        // Pending submit disables editing / all rows.
        assert!(state.begin_submit(&view, Instant::now()));
        assert_eq!(state.text_menu_caps(&view), TextMenuCaps::default());
        // Import / Export fields are non-secret editable too; closing every
        // sub-dialog reports the default (disabled) caps.
        let mut import_view = KnownHostsView {
            visible: true,
            import_visible: true,
            import_path_text: "C:\\keys\\known_hosts".to_owned(),
            ..KnownHostsView::default()
        };
        let mut state = KnownHostsState::default();
        state.sync(&import_view);
        let caps = state.text_menu_caps(&import_view);
        assert!(caps.editable && !caps.masked && caps.has_text && !caps.has_selection);
        assert!(state.append_text(KnownHostsSubdialog::Import, "!"));
        import_view.import_visible = false;
        state.sync(&import_view);
        assert_eq!(state.text_menu_caps(&import_view), TextMenuCaps::default());
        let export_view = KnownHostsView {
            visible: true,
            export_visible: true,
            export_path_text: "D:\\out.txt".to_owned(),
            ..KnownHostsView::default()
        };
        let mut state = KnownHostsState::default();
        state.sync(&export_view);
        let caps = state.text_menu_caps(&export_view);
        assert!(caps.editable && !caps.masked && caps.has_text);
        assert!(state.select_all(KnownHostsSubdialog::Export));
        assert!(state.text_menu_caps(&export_view).has_selection);
    }

    #[test]
    fn closing_the_row_menu_keeps_a_non_interactive_fade_snapshot() {
        let menu = KnownHostsRowMenu {
            group: 0,
            entry: 1,
            anchor_x: 120.0,
            anchor_y: 64.0,
            viewport_width: 1000.0,
            viewport_height: 700.0,
        };
        let mut state = KnownHostsState::default();
        state.open_row_menu(menu);
        assert_eq!(state.row_menu, Some(menu));
        assert_eq!(state.row_menu_closing_serial(), None);

        state.close_row_menu();
        assert_eq!(state.row_menu, None);
        assert_eq!(state.row_menu_closing, Some(menu));
        let serial = state.row_menu_closing_serial().expect("close serial");
        // Closing twice does not restart the fade.
        state.close_row_menu();
        assert_eq!(state.row_menu_closing_serial(), Some(serial));

        // Replacing an open menu snapshots it with a fresh serial.
        state.open_row_menu(menu);
        let other = KnownHostsRowMenu {
            group: 1,
            entry: 0,
            anchor_x: 8.0,
            anchor_y: 9.0,
            viewport_width: 1000.0,
            viewport_height: 700.0,
        };
        state.open_row_menu(other);
        assert_eq!(state.row_menu, Some(other));
        assert_eq!(state.row_menu_closing, Some(menu));
        assert!(state.row_menu_closing_serial().expect("new serial") > serial);

        // Dropping the ghost never touches the logically open menu.
        state.clear_row_menu_closing();
        assert_eq!(state.row_menu_closing, None);
        assert_eq!(state.row_menu, Some(other));
    }

    #[test]
    fn row_menu_is_window_anchored_deferred_and_clamped_into_the_viewport() {
        let source = include_str!("host_keys_dialog.rs");
        let menu_start = source
            .find("fn known_hosts_row_menu(")
            .expect("row menu fn");
        let menu_end = source[menu_start..]
            .find("fn known_hosts_manager_card(")
            .expect("next fn after row menu")
            + menu_start;
        let menu = &source[menu_start..menu_end];
        // Window-space anchoring: deferred + anchored, no overlay-relative
        // absolute left/top (which the tool window's pt(8) root would shift).
        assert!(menu.contains("deferred(anchored().position("));
        assert!(menu.contains("context_menu_origin("));
        assert!(!menu.contains(".absolute()"));
        assert!(!menu.contains(".left(px(menu.anchor_x))"));
        assert!(source.contains("known_hosts_row_menu_scrim(&menu, cx)"));

        let anchor = (24.0, 48.0);
        let viewport = (1000.0, 700.0);
        assert_eq!(
            context_menu_origin(anchor, KNOWN_HOSTS_ROW_MENU_SIZE, viewport),
            anchor,
            "a pointer with room for the card keeps the exact click position"
        );
        assert_eq!(
            context_menu_origin((995.0, 695.0), KNOWN_HOSTS_ROW_MENU_SIZE, viewport),
            (1000.0 - 200.0 - 8.0, 700.0 - 81.0 - 8.0),
            "a click near the bottom-right edge is clamped inside the viewport"
        );
    }
}

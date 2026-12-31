//! Host-driven **Private Keys** manager modal (Phase 15 / N4).
//!
//! A GPUI-native v2 in-shell card set replacing the former Slint
//! `private_keys_window` + Generate / Import / Export / Deploy sub-windows.
//! Everything shown is a 1:1 mirror of the wire projection's 48 flat
//! `private_keys_*` / `keys_generate_*` / `keys_import_*` / `keys_export_*` /
//! `keys_deploy_*` fields and the Host
//! [`yshell_gpui_wire::projection::PrivateKeyRowData`] rows.
//!
//! ## Host ownership
//!
//! * Visibility is Host-owned: `private_keys_modal_visible` gates rendering,
//!   the root key handler and the terminal IME / paste / scroll gates, and each
//!   sub-dialog renders only from its own Host flag (`keys_generate_visible` /
//!   `keys_generate_result_visible`, `keys_import_visible`, `keys_export_visible`,
//!   `private_keys_deploy_confirm_visible`, `private_keys_remove_confirm_visible`).
//!   The Host projects rows/drafts even while hidden; hidden projections reset
//!   every local transient (`PrivateKeysState::clear`).
//! * The view never patches rows, selection, status, enabled flags or dialog
//!   visibility optimistically. Every control dispatches one `ui_call` from the
//!   Host dispatch table (`crates/yshell-app/src/host/dialog_dispatch.rs:61-204`
//!   and `runtime_dispatch.rs`):
//!   `open_private_keys_manager`, `close_private_keys_manager`,
//!   `select_private_key([index])` (JSON integer), `update_private_keys_passphrase_input([text])`,
//!   `save_selected_private_key_passphrase`, `forget_selected_private_key_passphrase`,
//!   `rename_selected_private_key([label])`, `open_private_keys_generate_dialog`,
//!   `close_private_keys_generate_dialog`, `finish_private_keys_generate_dialog`,
//!   `update_private_keys_generate_label/comment/passphrase/confirm([text])`,
//!   `select_private_keys_generate_algorithm([index])` (JSON integer),
//!   `generate_private_key_from_form`, `open_private_keys_import_dialog`,
//!   `close_private_keys_import_dialog`, `select_private_keys_import_tab([0|1])`,
//!   `update_private_keys_import_label/path/passphrase/paste_text([text])`,
//!   `import_private_key_from_dialog`, `close_private_keys_export_dialog`,
//!   `update_private_keys_export_path([text])`, `export_private_key_to_path`,
//!   `close_private_keys_deploy_dialog`, `select_private_key_deploy_target([index])`,
//!   `confirm_private_key_deploy`, `confirm_private_key_remove`,
//!   `cancel_private_key_remove`.
//! * **Row actions transport note:** the Host dispatch tables expose
//!   `test_private_key_from_menu`, `export_private_key_from_menu`,
//!   `deploy_private_key_from_menu` and `remove_private_key_from_menu` but no
//!   `*_selected_*` counterparts for Test / Deploy / Remove-request. The real
//!   Host pair is `prepare_private_key_context_menu([selected_index])` (selects
//!   the row and records the sticky menu target; JSON integer) followed by the
//!   matching `*_from_menu` call, which invokes the same runtime method for the
//!   prepared key. The view therefore emits **exactly two calls in order**
//!   under one pending guard (`prepare_private_key_context_menu([i])` →
//!   `test_private_key_from_menu` / `export_private_key_from_menu` /
//!   `deploy_private_key_from_menu` / `remove_private_key_from_menu`); the
//!   selected index is asserted against the projected rows before dispatch and
//!   the same pending guard prevents a second submit. If direct dispatch
//!   entries appear later, swap the pair in [`test_private_key_context_actions`]
//!   and friends.
//! * **Import "记住口令" toggle:** `toggle_private_keys_remember_import_passphrase`
//!   takes a JSON boolean (`[HostArg::Bool(checked)]`). The Host dispatch entry
//!   for it was added by the lead (`dialog_dispatch.rs`); the Import dialog
//!   renders a real interactive checkbox/pill reflecting the Host-projected
//!   `private_keys_remember_import_passphrase` flag. Click, Enter or Space
//!   dispatches the negated projected value; the checked state is never
//!   patched locally.
//! * **Transport notes:** `open_private_keys_export_dialog` has a direct
//!   runtime-dispatch entry, but the row context menu still uses the documented
//!   menu pair (`prepare_private_key_context_menu([i])` → `export_private_key_from_menu`)
//!   so every row action has identical pending / selection semantics.
//!   `request_private_key_remove` / `request_private_key_deploy` are not
//!   dispatched directly; the same menu pair reaches them via
//!   `remove_private_key_from_menu` / `deploy_private_key_from_menu`.
//! * **Remove confirmation is Host-projected** (`private_keys_remove_confirm_visible`).
//!   The card stays until the Host clears the flag. The red `移除` button is a
//!   mouse-only control: Enter / Space / Tab / printable keys never confirm,
//!   and Esc / × / Cancel / backdrop emit `cancel_private_key_remove`.
//! * **Secrets are write-only local buffers.** The Host always projects `""`
//!   for `keys_generate_passphrase_text`, `keys_generate_confirm_text`,
//!   `keys_import_paste_text`, `private_keys_import_passphrase_text` and
//!   `private_keys_passphrase_text`. The local masked buffers are
//!   [`RedactedText`] (bullets only, redacted `Debug`, never an aria value),
//!   are never clear-rendered, and are cleared on manager close, dialog close /
//!   transition, selection change, session change and success. Every edit
//!   dispatches the **full** new value through the exact Host update method.
//!   Non-secret drafts keep an echo guard so a fast typist never sees a stale
//!   Host echo overwrite newer local input.
//! * **Pending calls / timeout / errors.** Work calls carry a
//!   [`PRIVATE_KEYS_TIMEOUT`] (6 s) budget, swallow every key / close path while
//!   in flight, and resolve only from the Host projection, a worker failure
//!   status (`"<method>: <detail>"`, localized prefix + raw detail) or the
//!   timeout (inline Chinese failure). No call closes a dialog or removes a row
//!   optimistically.
//!
//! ## Keyboard / modal priority
//!
//! Root key handler + paint order: **auth dialogs > Known Hosts > Proxies >
//! Theme Manager > Private Keys (sub-dialog > remove confirm > rename prompt >
//! manager) > Folder Editor > Session Editor > Find > Logging > SFTP
//! sub-dialogs > close-tabs confirm > Settings > local prompts > About > popup
//! > Quick Connect > docks > terminal**. While the manager or any layer is
//! visible every keydown is consumed and the terminal IME / platform paste /
//! wheel-scroll paths are off. Opening the manager closes the local popup /
//! text prompt / confirm prompt / About / Find.
//!
//! Keyboard map (pure router [`private_keys_key_intent`]):
//!
//! * Manager: Tab / Shift+Tab cycle the list, the visible passphrase controls,
//!   the two icon toolbar buttons and the footer Close (passphrase controls are
//!   skipped when no key is selected); Up / Down move the Host selection
//!   through `select_private_key([i])`; Enter / Space activate the focused
//!   button (Enter in the passphrase field saves); Esc closes the manager or
//!   dismisses the row context menu. Row actions (Rename / Test / Export /
//!   Deploy / Remove) live in the right-click menu on a key row.
//! * Generate form: Tab cycles Algorithm → Label → Comment → Passphrase →
//!   Confirm → Generate → Cancel; Left / Right / Up / Down (or Enter / Space on
//!   the algorithm chip) cycle the Host algorithm; Enter in a text field
//!   submits when allowed; Esc cancels the sub-dialog. Generate result: Tab
//!   between Copy public key and Done; Enter / Space activate; Esc closes.
//! * Import: Tab cycles tabs → Label → (Path file tab) / (Paste text paste tab)
//!   → Passphrase → Remember → Import → Cancel; Enter / Space on the Remember
//!   pill toggle `toggle_private_keys_remember_import_passphrase([checked])`;
//!   Left / Right on a tab switch tabs; Enter in the paste area inserts a
//!   newline, Enter in the other text fields submits when the Host path flag /
//!   local paste buffer allows; Esc cancels.
//! * Export: Tab Path → Export → Cancel; Enter submits; Esc cancels.
//! * Deploy confirm: Tab Target → Deploy → Cancel; Left / Right / Up / Down /
//!   Enter / Space on the target chip cycle `select_private_key_deploy_target`;
//!   Enter / Space on Deploy / Cancel activate; Esc closes.
//! * Remove confirm: Esc cancels; Enter / Space / Tab / printable keys do
//!   nothing. Only the red `移除` mouse click reaches `confirm_private_key_remove`.
//! * Rename prompt (local): Tab Input → Save → Cancel; Enter saves when the
//!   trimmed label is non-empty; Esc cancels. Nothing is renamed locally.

use std::fmt;
use std::time::{Duration, Instant};

use gpui::{
    anchored, deferred, div, prelude::*, px, rgba, AnyElement, ClipboardItem, Context, Div,
    FontWeight, KeyDownEvent, MouseButton, Role, SharedString, Stateful, Window,
};
use yshell_gpui_wire::projection::PrivateKeyRowData;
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

/// How long a Private Keys Host call may stay in flight before the pending
/// state is dropped and an inline failure is shown. Same budget as the other
/// GPUI modals.
pub const PRIVATE_KEYS_TIMEOUT: Duration = Duration::from_secs(6);

/// Manager card size (v2 overlay card).
pub const PRIVATE_KEYS_MANAGER_WIDTH: f32 = 960.0;
pub const PRIVATE_KEYS_MANAGER_HEIGHT: f32 = 680.0;

/// Explicit heights for every sub-dialog card (and the red remove card).
///
/// The cards are centred inside the full-window scrim. An auto-height
/// `flex_col` card inside `items_center`/`justify_center` gives the footer
/// buttons hitboxes outside the window's hit-test rect (the same BUG-14-2
/// class as the Proxies sub-dialogs): the click visually lands on the button
/// but never reaches its listener. Every card therefore pins an explicit
/// height; the body area takes the remaining space (`flex_1().min_h_0()`)
/// and scrolls if the content (e.g. a long Host error or deploy command)
/// exceeds it. Footer buttons stay the last child, fully inside the card.
pub const PRIVATE_KEYS_RENAME_HEIGHT: f32 = 260.0;
pub const PRIVATE_KEYS_GENERATE_HEIGHT: f32 = 460.0;
pub const PRIVATE_KEYS_GENERATE_RESULT_HEIGHT: f32 = 340.0;
pub const PRIVATE_KEYS_IMPORT_HEIGHT: f32 = 580.0;
pub const PRIVATE_KEYS_EXPORT_HEIGHT: f32 = 360.0;
pub const PRIVATE_KEYS_DEPLOY_HEIGHT: f32 = 500.0;
pub const PRIVATE_KEYS_REMOVE_HEIGHT: f32 = 250.0;

// ---------------------------------------------------------------------------
// Localization helpers (Chinese UI text; `i18n.rs` untouched)
// ---------------------------------------------------------------------------

fn private_keys_tr(en: &'static str) -> &'static str {
    if crate::view::i18n::is_english() {
        return en;
    }
    match en {
        // Titles / aria.
        "Private Keys" => "私钥",
        "Private Keys manager" => "私钥管理",
        "Close Private Keys" => "关闭私钥管理",
        "Private key list" => "私钥清单",
        "Details" => "详情",
        "Private key" => "私钥",
        "Destination" => "目标位置",
        "Public key" => "公钥",
        "Test result" => "测试结果",
        "Passphrase management" => "口令管理",
        "Rename Private Key" => "重命名私钥",
        "Generate Private Key" => "生成私钥",
        "Import Private Key" => "导入私钥",
        "Export Public Key" => "导出公钥",
        "Deploy Private Key" => "部署私钥",
        "Remove Private Key" => "移除私钥",
        "Close remove confirmation" => "关闭移除确认",
        "Close dialog" => "关闭对话框",
        "Dismiss" => "关闭",
        // Toolbar / buttons.
        "Generate private key" => "生成私钥",
        "Import private key" => "导入私钥",
        "Generate..." => "生成…",
        "Import..." => "导入…",
        "Rename..." => "重命名…",
        "Test" => "测试",
        "Testing..." => "测试中…",
        "Export..." => "导出…",
        "Deploy..." => "部署…",
        "Remove..." => "移除…",
        "Close" => "关闭",
        "Back" => "返回",
        "Cancel" => "取消",
        "Save" => "保存",
        "Generate" => "生成",
        "Generating..." => "生成中…",
        "Done" => "完成",
        "Import" => "导入",
        "Importing..." => "导入中…",
        "Export" => "导出",
        "Exporting..." => "导出中…",
        "Deploy" => "部署",
        "Deploying..." => "部署中…",
        "Remove" => "移除",
        "Removing..." => "移除中…",
        "Save passphrase" => "保存口令",
        "Forget passphrase" => "忘记口令",
        "Copy public key" => "复制公钥",
        "Copy" => "复制",
        "Copied public key" => "已复制公钥",
        // Labels / placeholders.
        "Algorithm" => "算法",
        "Label" => "标签",
        "Comment" => "注释",
        "Passphrase" => "口令",
        "Confirm passphrase" => "确认口令",
        "Path" => "路径",
        "File" => "文件",
        "Paste" => "粘贴",
        "Remember passphrase" => "记住口令",
        "Private key label" => "私钥标签",
        "Private key file path" => "私钥文件路径",
        "Export destination path" => "导出目标路径",
        "New label" => "新标签",
        "Private key text" => "私钥文本",
        "Key label" => "私钥标签",
        "Deploy target" => "目标会话",
        "Deploy command" => "部署命令",
        "Deploy summary" => "部署摘要",
        "Used by" => "引用会话",
        "Generated key" => "已生成的密钥",
        "Not tested yet." => "尚未测试。",
        "No public key." => "暂无公钥。",
        "Label, for example work-key" => "标签，例如 work-key",
        "Optional comment" => "可选注释",
        "Passphrase (empty = unencrypted)" => "口令（留空表示不加密）",
        "Enter the passphrase again" => "再次输入口令",
        "Enter or paste the private key file path" => "输入或粘贴私钥文件路径",
        "Enter the export destination path" => "输入导出目标路径",
        "Enter a new label" => "输入新标签",
        "Paste OpenSSH private key text (local masked buffer)" => {
            "在此粘贴 OpenSSH 私钥文本（仅本地缓冲，掩码显示）"
        }
        "Passphrase for the selected key" => "所选私钥的口令",
        "Passphrase for the imported key" => "导入私钥的口令",
        // Concise form helpers (Ink & Paper sub-dialog copy).
        "Create a new SSH key." => "创建新的 SSH 密钥。",
        "Exports only the public key; the private key stays on the Host." => {
            "仅导出公钥，私钥不会离开宿主。"
        }
        "Append the public key to a live SSH session." => {
            "将公钥追加到活动的 SSH 会话。"
        }
        "Copy the public key for your servers." => "复制公钥以部署到服务器。",
        "Pasted text stays masked." => "粘贴的文本以掩码显示。",
        "No algorithms available." => "没有可用算法。",
        "Remember stores the passphrase for this key." => "记住后保存此密钥的口令。",
        "This cannot be undone. Saved sessions keep their settings." => {
            "此操作无法撤销；已保存会话仍保留配置。"
        }
        // Empty states / hints / badges.
        "No private keys saved yet" => "还没有私钥",
        "Select a key to view details" => "尚未选择私钥",
        "No managed keys yet. Generate or import a private key." => {
            "尚未托管任何私钥。点击“生成…”或“导入…”添加。"
        }
        "Select a key to view its details." => "选择一个私钥查看详情。",
        "Select a managed key first." => "请先选择一个托管的私钥。",
        "Stored" => "已保存口令",
        "Not stored" => "未保存口令",
        "Material present" => "材料存在",
        "Material missing" => "材料缺失",
        "Passphrase stored" => "已保存口令",
        "Passphrase not stored" => "未保存口令",
        "Unused by saved sessions" => "未被已保存会话引用",
        "Passphrase is kept only in the local write-only buffer and synced in full to the Host." => {
            "口令仅保存在本地只写缓冲并完整同步给宿主，界面不回显明文。"
        }
        "The passphrase is validated by the Host against the stored key." => {
            "宿主会使用已存储的私钥验证口令。"
        }
        "Remember passphrase (Host-projected toggle)" => "记住口令（宿主投影开关）",
        "Click, Enter or Space toggles the Host-projected remember flag; nothing is patched locally." => {
            "点击、Enter 或 Space 切换宿主投影的记住口令开关；界面不会本地改写状态。"
        }
        "Remember passphrase checked" => "记住口令：已勾选",
        "Remember passphrase unchecked" => "记住口令：未勾选",
        "Choose the algorithm, then confirm the passphrase. The Host generates and stores the key." => {
            "选择算法并确认口令；私钥由宿主生成并托管，界面不会伪造成功状态。"
        }
        "The key was generated and stored by the Host. Keep the public key for your servers." => {
            "私钥已由宿主生成并托管。请妥善保存公钥以便部署到服务器。"
        }
        "Import an OpenSSH private key from a file path or pasted text." => {
            "从文件路径或粘贴文本导入 OpenSSH 私钥。"
        }
        "The public key of the selected managed key is exported; the private key never leaves the Host." => {
            "仅导出所选托管私钥的公钥；私钥材料不会离开宿主。"
        }
        "Select a live SSH session as the deploy target. The Host connects and appends the key idempotently; this dialog never fakes a deployed state." => {
            "选择活动的 SSH 会话作为部署目标；宿主会连接并幂等追加公钥，本对话框不会伪造已部署状态。"
        }
        "No live SSH session is available to deploy to." => "没有可部署的活动 SSH 会话。",
        "The Host executes the idempotent authorized_keys append on the selected session and reports the result in the status line." => {
            "确认后宿主会在所选会话上执行幂等 authorized_keys 追加，并在状态中报告结果。"
        }
        "Removing a managed key cannot be undone. Referencing saved sessions keep their configuration." => {
            "移除托管私钥后无法恢复；引用它的已保存会话配置会保留。"
        }
        "Move focus to the red Remove button? Enter / Space / Tab never confirm." => {
            "焦点移到红色“移除”按钮也不会确认；只有鼠标点击才会移除。"
        }
        "Manage passphrases for the selected key. Saving requires the correct current passphrase." => {
            "管理所选私钥的口令；保存时宿主会校验当前口令。"
        }
        "Passphrase saved." => "口令已保存。",
        "Passphrase forgotten." => "口令已忘记。",
        "Key test passed." => "私钥测试已通过。",
        "Key test failed." => "私钥测试失败。",
        "Ready." => "就绪。",
        "Fingerprint" => "指纹",
        _ => en,
    }
}

// ---------------------------------------------------------------------------
// View model (1:1 mirror of the 48 Host wire fields + rows)
// ---------------------------------------------------------------------------

/// Which layer of the Host-projected Private Keys modal stack is on top.
///
/// Sub-dialog flags are mutually exclusive in the Host projection; the order
/// below only defines a deterministic defensive precedence when a fixture sets
/// several flags at once: remove confirm > deploy confirm > export > import >
/// generate result > generate form > manager. `Rename` is a purely local
/// prompt layered above the manager and is resolved by
/// [`private_keys_layer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivateKeysLayer {
    Hidden,
    Manager,
    Rename,
    Generate,
    GenerateResult,
    Import,
    Export,
    DeployConfirm,
    RemoveConfirm,
}

/// Projection mirror of the Host Private Keys manager: all 48 flat
/// `private_keys_*` / `keys_generate_*` / `keys_import_*` / `keys_export_*` /
/// `keys_deploy_*` fields plus the Host rows. Field names mirror the wire
/// exactly so every value is verifiably copied 1:1; consumers gate on
/// [`Self::visible`] (the Host-projected `private_keys_modal_visible`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrivateKeysView {
    // --- private_keys_* (24 flat fields) ---
    /// `private_keys_modal_visible`: the Private Keys manager is open.
    pub private_keys_modal_visible: bool,
    /// `private_keys_rows`: managed keys in Host order.
    pub private_keys_rows: Vec<PrivateKeyRowData>,
    /// `private_keys_selected_index`: selected row index (`-1` when none).
    pub private_keys_selected_index: i32,
    /// `private_keys_summary_text`.
    pub private_keys_summary_text: String,
    /// `private_keys_details_text`.
    pub private_keys_details_text: String,
    /// `private_keys_public_key_text`.
    pub private_keys_public_key_text: String,
    /// `private_keys_test_result_text`.
    pub private_keys_test_result_text: String,
    /// `private_keys_status_text`.
    pub private_keys_status_text: String,
    /// `private_keys_status_kind_text`.
    pub private_keys_status_kind_text: String,
    /// `private_keys_status_param_1_text`.
    pub private_keys_status_param_1_text: String,
    /// `private_keys_status_param_2_text`.
    pub private_keys_status_param_2_text: String,
    /// `private_keys_remove_confirm_visible`.
    pub private_keys_remove_confirm_visible: bool,
    /// `private_keys_deploy_confirm_visible`.
    pub private_keys_deploy_confirm_visible: bool,
    /// `private_keys_deploy_command_text`.
    pub private_keys_deploy_command_text: String,
    /// `private_keys_deploy_summary_text`.
    pub private_keys_deploy_summary_text: String,
    /// `private_keys_remove_warning_text`.
    pub private_keys_remove_warning_text: String,
    /// `private_keys_import_label_text`.
    pub private_keys_import_label_text: String,
    /// `private_keys_import_path_text`.
    pub private_keys_import_path_text: String,
    /// `private_keys_import_passphrase_text` (Host always projects `""`).
    pub private_keys_import_passphrase_text: String,
    /// `private_keys_remember_import_passphrase`.
    pub private_keys_remember_import_passphrase: bool,
    /// `private_keys_import_enabled` (import path non-blank).
    pub private_keys_import_enabled: bool,
    /// `private_keys_passphrase_text` (Host always projects `""`).
    pub private_keys_passphrase_text: String,
    /// `private_keys_passphrase_stored`.
    pub private_keys_passphrase_stored: bool,
    /// `private_keys_passphrase_manage_enabled`.
    pub private_keys_passphrase_manage_enabled: bool,
    // --- keys_generate_* (12 flat fields) ---
    /// `keys_generate_visible`.
    pub keys_generate_visible: bool,
    /// `keys_generate_result_visible`.
    pub keys_generate_result_visible: bool,
    /// `keys_generate_algorithm_index`.
    pub keys_generate_algorithm_index: i32,
    /// `keys_generate_algorithm_options`.
    pub keys_generate_algorithm_options: Vec<String>,
    /// `keys_generate_label_text`.
    pub keys_generate_label_text: String,
    /// `keys_generate_comment_text`.
    pub keys_generate_comment_text: String,
    /// `keys_generate_passphrase_text` (Host always projects `""`).
    pub keys_generate_passphrase_text: String,
    /// `keys_generate_confirm_text` (Host always projects `""`).
    pub keys_generate_confirm_text: String,
    /// `keys_generate_error_text`.
    pub keys_generate_error_text: String,
    /// `keys_generate_public_key_text`.
    pub keys_generate_public_key_text: String,
    /// `keys_generate_fingerprint_text`.
    pub keys_generate_fingerprint_text: String,
    /// `keys_generate_result_label_text`.
    pub keys_generate_result_label_text: String,
    // --- keys_import_* (4 flat fields) ---
    /// `keys_import_visible`.
    pub keys_import_visible: bool,
    /// `keys_import_tab`: `0` file / `1` paste.
    pub keys_import_tab: i32,
    /// `keys_import_paste_text` (Host always projects `""`).
    pub keys_import_paste_text: String,
    /// `keys_import_error_text`.
    pub keys_import_error_text: String,
    // --- keys_export_* (4 flat fields) ---
    /// `keys_export_visible`.
    pub keys_export_visible: bool,
    /// `keys_export_path_text`.
    pub keys_export_path_text: String,
    /// `keys_export_public_key_text`.
    pub keys_export_public_key_text: String,
    /// `keys_export_error_text`.
    pub keys_export_error_text: String,
    // --- keys_deploy_* (4 flat fields) ---
    /// `keys_deploy_target_options`.
    pub keys_deploy_target_options: Vec<String>,
    /// `keys_deploy_target_index`.
    pub keys_deploy_target_index: i32,
    /// `keys_deploy_key_label_text`.
    pub keys_deploy_key_label_text: String,
    /// `keys_deploy_error_text`.
    pub keys_deploy_error_text: String,
}

impl PrivateKeysView {
    /// Map the real Host projection fields into the Private Keys view model.
    pub fn from_projection(projection: &ShellProjection) -> Self {
        Self {
            private_keys_modal_visible: projection.private_keys_modal_visible,
            private_keys_rows: projection.private_keys_rows.clone(),
            private_keys_selected_index: projection.private_keys_selected_index,
            private_keys_summary_text: projection.private_keys_summary_text.clone(),
            private_keys_details_text: projection.private_keys_details_text.clone(),
            private_keys_public_key_text: projection.private_keys_public_key_text.clone(),
            private_keys_test_result_text: projection.private_keys_test_result_text.clone(),
            private_keys_status_text: projection.private_keys_status_text.clone(),
            private_keys_status_kind_text: projection.private_keys_status_kind_text.clone(),
            private_keys_status_param_1_text: projection.private_keys_status_param_1_text.clone(),
            private_keys_status_param_2_text: projection.private_keys_status_param_2_text.clone(),
            private_keys_remove_confirm_visible: projection.private_keys_remove_confirm_visible,
            private_keys_deploy_confirm_visible: projection.private_keys_deploy_confirm_visible,
            private_keys_deploy_command_text: projection.private_keys_deploy_command_text.clone(),
            private_keys_deploy_summary_text: projection.private_keys_deploy_summary_text.clone(),
            private_keys_remove_warning_text: projection.private_keys_remove_warning_text.clone(),
            private_keys_import_label_text: projection.private_keys_import_label_text.clone(),
            private_keys_import_path_text: projection.private_keys_import_path_text.clone(),
            private_keys_import_passphrase_text: projection
                .private_keys_import_passphrase_text
                .clone(),
            private_keys_remember_import_passphrase: projection
                .private_keys_remember_import_passphrase,
            private_keys_import_enabled: projection.private_keys_import_enabled,
            private_keys_passphrase_text: projection.private_keys_passphrase_text.clone(),
            private_keys_passphrase_stored: projection.private_keys_passphrase_stored,
            private_keys_passphrase_manage_enabled: projection
                .private_keys_passphrase_manage_enabled,
            keys_generate_visible: projection.keys_generate_visible,
            keys_generate_result_visible: projection.keys_generate_result_visible,
            keys_generate_algorithm_index: projection.keys_generate_algorithm_index,
            keys_generate_algorithm_options: projection.keys_generate_algorithm_options.clone(),
            keys_generate_label_text: projection.keys_generate_label_text.clone(),
            keys_generate_comment_text: projection.keys_generate_comment_text.clone(),
            keys_generate_passphrase_text: projection.keys_generate_passphrase_text.clone(),
            keys_generate_confirm_text: projection.keys_generate_confirm_text.clone(),
            keys_generate_error_text: projection.keys_generate_error_text.clone(),
            keys_generate_public_key_text: projection.keys_generate_public_key_text.clone(),
            keys_generate_fingerprint_text: projection.keys_generate_fingerprint_text.clone(),
            keys_generate_result_label_text: projection.keys_generate_result_label_text.clone(),
            keys_import_visible: projection.keys_import_visible,
            keys_import_tab: projection.keys_import_tab,
            keys_import_paste_text: projection.keys_import_paste_text.clone(),
            keys_import_error_text: projection.keys_import_error_text.clone(),
            keys_export_visible: projection.keys_export_visible,
            keys_export_path_text: projection.keys_export_path_text.clone(),
            keys_export_public_key_text: projection.keys_export_public_key_text.clone(),
            keys_export_error_text: projection.keys_export_error_text.clone(),
            keys_deploy_target_options: projection.keys_deploy_target_options.clone(),
            keys_deploy_target_index: projection.keys_deploy_target_index,
            keys_deploy_key_label_text: projection.keys_deploy_key_label_text.clone(),
            keys_deploy_error_text: projection.keys_deploy_error_text.clone(),
        }
    }

    /// Host-projected manager visibility (`private_keys_modal_visible`).
    #[must_use]
    pub fn visible(&self) -> bool {
        self.private_keys_modal_visible
    }

    /// Host-only layer precedence (no local rename prompt). Every flag is
    /// gated by the manager visibility first: a stray sub-dialog flag while
    /// the manager is hidden is `Hidden`.
    #[must_use]
    pub fn active_layer(&self) -> PrivateKeysLayer {
        if !self.private_keys_modal_visible {
            return PrivateKeysLayer::Hidden;
        }
        if self.private_keys_remove_confirm_visible {
            return PrivateKeysLayer::RemoveConfirm;
        }
        if self.private_keys_deploy_confirm_visible {
            return PrivateKeysLayer::DeployConfirm;
        }
        if self.keys_export_visible {
            return PrivateKeysLayer::Export;
        }
        if self.keys_import_visible {
            return PrivateKeysLayer::Import;
        }
        if self.keys_generate_visible {
            if self.keys_generate_result_visible {
                return PrivateKeysLayer::GenerateResult;
            }
            return PrivateKeysLayer::Generate;
        }
        PrivateKeysLayer::Manager
    }

    /// Position of the Host-selected row (prefers the row's `selected` flag,
    /// falls back to `private_keys_selected_index` when it addresses a row).
    #[must_use]
    pub fn selected_position(&self) -> Option<usize> {
        if let Some(position) = self.private_keys_rows.iter().position(|row| row.selected) {
            return Some(position);
        }
        let index = usize::try_from(self.private_keys_selected_index).ok()?;
        (index < self.private_keys_rows.len()).then_some(index)
    }

    /// The Host-selected row index as an `i32` for Host calls.
    #[must_use]
    pub fn selected_row_index(&self) -> Option<i32> {
        self.selected_position()
            .map(|position| i32::try_from(position).unwrap_or(i32::MAX))
    }

    #[must_use]
    pub fn selected_row(&self) -> Option<&PrivateKeyRowData> {
        self.selected_position()
            .and_then(|position| self.private_keys_rows.get(position))
    }

    /// Whether `index` addresses a projected row.
    #[must_use]
    pub fn row_exists(&self, index: i32) -> bool {
        usize::try_from(index)
            .ok()
            .is_some_and(|position| position < self.private_keys_rows.len())
    }

    #[must_use]
    pub fn has_selection(&self) -> bool {
        self.selected_row().is_some()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.private_keys_rows.is_empty()
    }

    /// Whether a row renders as selected: its `selected` flag, or (when no row
    /// carries the flag) the Host `private_keys_selected_index`.
    #[must_use]
    pub fn row_is_selected(&self, index: usize, row: &PrivateKeyRowData) -> bool {
        row.selected
            || (!self.private_keys_rows.iter().any(|entry| entry.selected)
                && usize::try_from(self.private_keys_selected_index).ok() == Some(index))
    }

    /// `keys_generate_algorithm_index` normalized into the projected options
    /// range (`None` when the Host projects no options).
    #[must_use]
    pub fn normalized_algorithm_index(&self) -> Option<i32> {
        let len = self.keys_generate_algorithm_options.len();
        if len == 0 {
            return None;
        }
        let index = usize::try_from(self.keys_generate_algorithm_index).unwrap_or(0);
        Some(if index < len { index as i32 } else { 0 })
    }

    /// `keys_import_tab` normalized exactly like the Host (`1` = paste, any
    /// other value = file).
    #[must_use]
    pub fn normalized_import_tab(&self) -> i32 {
        if self.keys_import_tab == 1 {
            1
        } else {
            0
        }
    }

    /// `keys_deploy_target_index` normalized into the projected target list.
    #[must_use]
    pub fn normalized_deploy_target_index(&self) -> Option<i32> {
        let len = self.keys_deploy_target_options.len();
        if len == 0 {
            return None;
        }
        let index = usize::try_from(self.keys_deploy_target_index).unwrap_or(0);
        Some(if index < len { index as i32 } else { 0 })
    }
}

/// Effective layer including the purely local rename prompt (only ever above
/// the manager, never above a Host-projected sub-dialog).
#[must_use]
pub fn private_keys_layer(view: &PrivateKeysView, state: &PrivateKeysState) -> PrivateKeysLayer {
    match view.active_layer() {
        PrivateKeysLayer::Manager if state.rename_prompt => PrivateKeysLayer::Rename,
        other => other,
    }
}

// ---------------------------------------------------------------------------
// Localized display helpers
// ---------------------------------------------------------------------------

/// Pick a direct zh-CN literal or its English counterpart (for strings whose
/// zh copy has no matching `private_keys_tr` msgid).
fn pk_literal(zh: &'static str, en: &'static str) -> &'static str {
    if i18n::is_english() {
        en
    } else {
        zh
    }
}

/// Header context for the rename prompt: the current label, verbatim from the
/// selected Host row (the input itself starts empty).
fn pk_current_label_text(label: &str) -> String {
    if i18n::is_english() {
        format!("Current label: {label}")
    } else {
        format!("当前标签：{label}")
    }
}

/// Localize the Host-projected inline status kind + params, falling back to
/// the Host English text when the kind is unknown.
#[must_use]
pub fn private_keys_status_display(view: &PrivateKeysView) -> String {
    // en-US: the Host's own English `private_keys_status_text` is already the
    // sentence for every kind (and its parameters); use it verbatim. Unknown
    // raw details therefore stay English in both languages, as documented.
    if i18n::is_english() {
        let raw = view.private_keys_status_text.trim();
        if !raw.is_empty() {
            return raw.to_owned();
        }
        // No Host fallback sentence: compose the English template instead of
        // falling through to the zh-CN templates below.
        return crate::view::language::localize_status(
            view.private_keys_status_kind_text.trim(),
            view.private_keys_status_param_1_text.trim(),
            view.private_keys_status_param_2_text.trim(),
            "",
        );
    }
    let param = |text: &str| -> String {
        if text.is_empty() {
            String::new()
        } else {
            text.to_owned()
        }
    };
    let p1 = param(&view.private_keys_status_param_1_text);
    let p2 = param(&view.private_keys_status_param_2_text);
    let fill =
        |template: &'static str| -> String { template.replace("{0}", &p1).replace("{1}", &p2) };
    let localized = match view.private_keys_status_kind_text.as_str() {
        "" => return String::new(),
        "private-keys-opened" => fill("已打开私钥管理（{} 个托管私钥）。").replace("{}", &p1),
        "private-keys-closed" => private_keys_tr("Private Keys manager").to_owned(),
        "private-key-selected" => fill("已选择托管的私钥 `{0}`。"),
        "private-key-generate-opened" => "生成新的托管私钥：选择算法，然后确认口令。".to_owned(),
        "private-key-generate-passphrase-mismatch" => "两次输入的口令不一致。".to_owned(),
        "private-key-generate-failed" => fill("生成私钥失败：{0}"),
        "private-key-generated" => fill("已生成 `{0}`（{1}）。"),
        "private-key-import-opened" => "从文件或粘贴文本导入 OpenSSH 私钥。".to_owned(),
        "private-key-import-path-empty" => "请先输入或选择私钥文件路径。".to_owned(),
        "private-key-import-read-failed" => fill("读取 `{0}` 失败：{1}"),
        "private-key-import-text-empty" => "请先粘贴 OpenSSH 私钥。".to_owned(),
        "private-key-import-failed" => fill("导入失败：{0}"),
        "private-key-imported" => fill("已导入 `{0}`（{1}）。"),
        "private-key-export-requires-selection" => "请选择一个托管私钥以导出其公钥。".to_owned(),
        "private-key-export-path-empty" => "请先选择目标文件。".to_owned(),
        "private-key-export-failed" => fill("导出失败：{0}"),
        "private-key-exported" => fill("已将公钥导出到 `{0}`。"),
        "private-key-deploy-ready" => fill("已准备好部署到 {0}。"),
        "private-key-deploy-no-targets" => {
            "没有可部署的活动 SSH 会话。请先打开一个 SSH 会话。".to_owned()
        }
        "private-key-deploy-target" => fill("部署目标已设为 {0}。"),
        "private-key-deploy-failed" => fill("部署失败：{0}"),
        "private-key-deploy-session-gone" => "部署目标会话已不存在。".to_owned(),
        "private-key-deploy-requires-ssh" => "部署需要 SSH 会话；所选目标是本地终端。".to_owned(),
        "private-key-deployed" => fill("已将 `{0}` 部署到 {1}（幂等追加，退出状态 0）。"),
        "private-key-deploy-exit-failed" => fill("在 {0} 上执行部署命令失败，退出状态 {1}。"),
        "private-key-deploy-target-failed" => fill("在 {0} 上部署失败：{1}"),
        "private-key-passphrase-saved" => fill("已为 `{0}` 保存口令（已用存储的私钥验证）。"),
        "private-key-passphrase-save-failed" => fill("无法保存口令：{0}"),
        "private-key-passphrase-forgotten" => fill("已忘记 `{0}` 的已保存口令。"),
        "private-key-passphrase-forget-failed" => fill("无法忘记口令：{0}"),
        "private-key-renamed" => fill("已将托管私钥重命名为 `{0}`。"),
        "private-key-rename-failed" => fill("重命名失败：{0}"),
        "private-key-test-requires-selection" => "请先选择一个托管私钥。".to_owned(),
        "private-key-test-passed" => fill("`{0}` 的私钥测试已通过。"),
        "private-key-test-failed" => fill("私钥测试失败：{0}"),
        "private-key-remove-confirm" => fill("在危险区域确认移除 `{0}`。"),
        "private-key-removed" => fill("已移除托管私钥 `{0}`。"),
        "private-key-remove-failed" => fill("移除失败：{0}"),
        "private-key-remove-requires-selection" => "请先选择一个托管的私钥。".to_owned(),
        _ => {
            // Kinds covered by the shared status catalog but not listed above
            // (for example clipboard/save/dialog feedback kinds) still render
            // in the active language; unknown kinds keep the Host text.
            let resolved = crate::view::language::localize_status(
                view.private_keys_status_kind_text.as_str(),
                &p1,
                &p2,
                "",
            );
            if !resolved.trim().is_empty() {
                return resolved;
            }
            if view.private_keys_status_text.is_empty() {
                return String::new();
            }
            return view.private_keys_status_text.clone();
        }
    };
    localized
}

/// Localized presentation of the Host-composed private-key test result
/// (`<algorithm> · <fingerprint> · <lock state> · passphrase <source>`).
/// Known English fragments are mapped through the catalog; unknown raw detail
/// stays verbatim. en-US keeps the Host sentence unchanged.
#[must_use]
pub fn private_keys_test_result_display(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() || i18n::is_english() {
        return trimmed.to_owned();
    }
    let mut out = trimmed.to_owned();
    for key in [
        "encrypted (unlocked)",
        "encrypted (locked)",
        "not encrypted",
        "passphrase stored",
        "passphrase provided",
        "passphrase missing",
        "passphrase not-required",
    ] {
        out = out.replace(key, i18n::t(key));
    }
    out
}

/// Localized Host deploy summary sentence for the Private Keys deploy dialog.
#[must_use]
pub fn private_keys_deploy_summary_display(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() || i18n::is_english() {
        return trimmed.to_owned();
    }
    if let Some(target) = trimmed
        .strip_prefix("Add the public key to ~/.ssh/authorized_keys on ")
        .and_then(|rest| rest.strip_suffix(". Safe to repeat; fixes permissions."))
    {
        return i18n::t(
            "Add the public key to ~/.ssh/authorized_keys on {0}. Safe to repeat; fixes permissions.",
        )
        .replace("{0}", target);
    }
    if trimmed
        == "Connect to the target host first. The key is added safely; permissions are fixed."
    {
        return i18n::t(
            "Connect to the target host first. The key is added safely; permissions are fixed.",
        )
        .to_owned();
    }
    trimmed.to_owned()
}

/// Localized Host removal warning for the Private Keys remove confirmation.
#[must_use]
pub fn private_keys_remove_warning_display(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() || i18n::is_english() {
        return trimmed.to_owned();
    }
    if trimmed == "Select a managed key to remove." {
        return i18n::t("Select a managed key to remove.").to_owned();
    }
    if let Some(rest) = trimmed.strip_prefix("Removing `") {
        if let Some((label, used_by)) =
            rest.split_once("` deletes its key and passphrase from the secret store. Used by: ")
        {
            if let Some(used_by) = used_by.strip_suffix('.') {
                return i18n::t(
                    "Removing `{0}` deletes its key and passphrase from the secret store. Used by: {1}.",
                )
                .replace("{0}", label)
                .replace("{1}", used_by);
            }
        }
    }
    trimmed.to_owned()
}

/// Localized manager summary: the Host-composed summary when present, else a
/// count line composed from the real rows.
#[must_use]
pub fn private_keys_summary_display(view: &PrivateKeysView) -> String {
    if !view.private_keys_summary_text.trim().is_empty() {
        return view.private_keys_summary_text.clone();
    }
    let total = view.private_keys_rows.len();
    let stored = view
        .private_keys_rows
        .iter()
        .filter(|row| row.passphrase_stored)
        .count();
    let referenced = view
        .private_keys_rows
        .iter()
        .filter(|row| {
            let used = row.used_by.trim();
            !used.is_empty() && !used.eq_ignore_ascii_case("no saved session")
        })
        .count();
    if i18n::is_english() {
        format!(
            "{total} key(s) · {stored} passphrase(s) saved · {referenced} referenced by saved sessions"
        )
    } else {
        format!("{total} 个私钥 · {stored} 个已保存口令 · {referenced} 个被已保存会话引用")
    }
}

/// Details block: the Host-projected details text, else a localized block
/// composed from the selected row (never fabricated data: only projected row
/// fields).
#[must_use]
pub fn private_keys_details_display(view: &PrivateKeysView) -> String {
    if !view.private_keys_details_text.trim().is_empty() {
        return view.private_keys_details_text.clone();
    }
    let Some(row) = view.selected_row() else {
        return String::new();
    };
    if i18n::is_english() {
        return format!(
            "Label: {}\nAlgorithm: {}\nFingerprint: {}\nPassphrase: {}\nMaterial: {}\nReferences: {}",
            row.label,
            row.algorithm,
            row.fingerprint,
            if row.passphrase_stored {
                "Passphrase stored"
            } else {
                "Passphrase not stored"
            },
            if row.material_present {
                "Material present"
            } else {
                "Material missing"
            },
            private_keys_used_by_display(&row.used_by),
        );
    }
    format!(
        "标签：{}\n算法：{}\n指纹：{}\n口令：{}\n材料：{}\n引用：{}",
        row.label,
        row.algorithm,
        row.fingerprint,
        if row.passphrase_stored {
            "已保存口令"
        } else {
            "未保存口令"
        },
        if row.material_present {
            "材料存在"
        } else {
            "材料缺失"
        },
        private_keys_used_by_display(&row.used_by),
    )
}

/// Localize a row's `used_by` display label (`"no saved session"` = unused).
#[must_use]
pub fn private_keys_used_by_display(used_by: &str) -> String {
    let trimmed = used_by.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("no saved session") {
        return private_keys_tr("Unused by saved sessions").to_owned();
    }
    if i18n::is_english() {
        format!("Referenced saved sessions: {trimmed}")
    } else {
        format!("引用的已保存会话：{trimmed}")
    }
}

/// Short value for the structured "Used by" detail row.
#[must_use]
pub fn private_keys_used_by_value(used_by: &str) -> String {
    let trimmed = used_by.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("no saved session") {
        private_keys_tr("Unused by saved sessions").to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// Short key-count label for the manager toolbar and modal header.
#[must_use]
pub fn private_keys_count_display(view: &PrivateKeysView) -> String {
    let total = view.private_keys_rows.len();
    if i18n::is_english() {
        format!("{total} key(s)")
    } else {
        format!("{total} 个私钥")
    }
}

/// Algorithm label for an index, preferring the Host-projected options.
#[must_use]
pub fn private_keys_algorithm_label(view: &PrivateKeysView, index: i32) -> String {
    let position = usize::try_from(index).ok();
    if let Some(label) =
        position.and_then(|position| view.keys_generate_algorithm_options.get(position))
    {
        return label.clone();
    }
    match index {
        0 => "ED25519".to_owned(),
        1 => "RSA".to_owned(),
        _ if i18n::is_english() => format!("Algorithm #{index}"),
        _ => format!("算法 #{index}"),
    }
}

/// Result-page fingerprint line (`keys_generate_fingerprint_text`).
#[must_use]
pub fn private_keys_generated_fingerprint_display(view: &PrivateKeysView) -> String {
    view.keys_generate_fingerprint_text.clone()
}

/// Result-page label (`keys_generate_result_label_text`).
#[must_use]
pub fn private_keys_generated_label_display(view: &PrivateKeysView) -> String {
    view.keys_generate_result_label_text.clone()
}

// ---------------------------------------------------------------------------
// Secrets and echo-guarded drafts
// ---------------------------------------------------------------------------

/// Write-only sensitive text: `Debug` never prints the contents, and no
/// `Display` impl exists. Rendering only ever shows [`Self::bullets`] /
/// [`Self::masked_multiline_preview`]; the clear value is only handed to the
/// matching Host update action.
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

    /// One bullet per character (single-line masked display).
    #[must_use]
    pub fn bullets(&self) -> String {
        "•".repeat(self.len_chars())
    }

    /// Multiline masked preview preserving line breaks (paste buffer): every
    /// non-newline character becomes a bullet so key material is never shown.
    #[must_use]
    pub fn masked_multiline_preview(&self) -> String {
        let mut out = String::new();
        for character in self.0.chars() {
            match character {
                '\n' => out.push('\n'),
                '\r' => {}
                _ => out.push('•'),
            }
        }
        out
    }
}

impl From<String> for RedactedText {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for RedactedText {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

/// Non-secret draft with an echo guard: when the user edits, the local draft
/// is authoritative until the matching Host echo arrives; when no echo is
/// outstanding the draft mirrors the projection.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DraftEcho {
    pub draft: String,
    pub pending_echo: Option<String>,
    /// Caret + selection of the echo-guarded draft (char indices).
    pub caret: Caret,
}

impl DraftEcho {
    fn from_projected(projected: &str) -> Self {
        let caret = Caret::end_of(projected);
        Self {
            draft: projected.to_owned(),
            pending_echo: None,
            caret,
        }
    }

    fn sync(&mut self, projected: &str) {
        match &self.pending_echo {
            Some(expected) if projected == expected => {
                self.pending_echo = None;
            }
            Some(_) => {}
            None => {
                if self.draft != projected {
                    self.draft = projected.to_owned();
                    // Host-initiated adoption of a changed value: caret at its end.
                    self.caret = Caret::end_of(&self.draft);
                }
            }
        }
    }

    fn append_single_line(&mut self, text: &str) -> bool {
        let filtered = filter_single_line_input(text);
        if filtered.is_empty() {
            return false;
        }
        if !text_edit::insert(&mut self.draft, &mut self.caret, &filtered) {
            return false;
        }
        self.pending_echo = Some(self.draft.clone());
        true
    }

    fn backspace(&mut self) -> bool {
        if !text_edit::backspace(&mut self.draft, &mut self.caret) {
            return false;
        }
        self.pending_echo = Some(self.draft.clone());
        true
    }

    fn delete_forward(&mut self) -> bool {
        if !text_edit::delete(&mut self.draft, &mut self.caret) {
            return false;
        }
        self.pending_echo = Some(self.draft.clone());
        true
    }

    fn cut_selection(&mut self) -> Option<String> {
        let cut = text_edit::cut(&mut self.draft, &mut self.caret)?;
        self.pending_echo = Some(self.draft.clone());
        Some(cut)
    }

    fn clear_all(&mut self) {
        self.draft.clear();
        self.pending_echo = None;
        self.caret = Caret::default();
    }
}

fn filter_single_line_input(text: &str) -> String {
    text.chars()
        .filter(|character| !character.is_control())
        .collect()
}

/// Normalize pasted private-key text for the paste tab: CRLF / CR become LF,
/// other control characters (except newline / tab) are dropped. This is the
/// only editor that accepts multiline text (newlines are preserved).
fn filter_multiline_input(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut previous_cr = false;
    for character in text.chars() {
        if character == '\r' {
            out.push('\n');
            previous_cr = true;
            continue;
        }
        if character == '\n' {
            if !previous_cr {
                out.push('\n');
            }
            previous_cr = false;
            continue;
        }
        previous_cr = false;
        if character == '\t' || !character.is_control() {
            out.push(character);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Host action builders (exact Host ui_call method names / argument types)
// ---------------------------------------------------------------------------

fn private_keys_call(method: &'static str, args: Vec<HostArg>) -> ShellAction {
    ShellAction::HostUiCall { method, args }
}

/// `open_private_keys_manager` — Tools → 私钥…
pub fn open_private_keys_manager_action() -> ShellAction {
    private_keys_call("open_private_keys_manager", Vec::new())
}

/// `close_private_keys_manager`.
pub fn close_private_keys_manager_action() -> ShellAction {
    private_keys_call("close_private_keys_manager", Vec::new())
}

/// `select_private_key([index])` — JSON integer row index.
pub fn select_private_key_action(index: i32) -> ShellAction {
    private_keys_call("select_private_key", vec![HostArg::Int(i64::from(index))])
}

/// `update_private_keys_passphrase_input([text])` — full write-only value.
pub fn update_private_keys_passphrase_input_action(text: &str) -> ShellAction {
    private_keys_call(
        "update_private_keys_passphrase_input",
        vec![HostArg::Str(text.to_owned())],
    )
}

/// `save_selected_private_key_passphrase`.
pub fn save_selected_private_key_passphrase_action() -> ShellAction {
    private_keys_call("save_selected_private_key_passphrase", Vec::new())
}

/// `forget_selected_private_key_passphrase`.
pub fn forget_selected_private_key_passphrase_action() -> ShellAction {
    private_keys_call("forget_selected_private_key_passphrase", Vec::new())
}

/// `rename_selected_private_key([label])` — full new label.
pub fn rename_selected_private_key_action(label: &str) -> ShellAction {
    private_keys_call(
        "rename_selected_private_key",
        vec![HostArg::Str(label.to_owned())],
    )
}

/// `open_private_keys_generate_dialog`.
pub fn open_private_keys_generate_dialog_action() -> ShellAction {
    private_keys_call("open_private_keys_generate_dialog", Vec::new())
}

/// `close_private_keys_generate_dialog`.
pub fn close_private_keys_generate_dialog_action() -> ShellAction {
    private_keys_call("close_private_keys_generate_dialog", Vec::new())
}

/// `finish_private_keys_generate_dialog` (result Done).
pub fn finish_private_keys_generate_dialog_action() -> ShellAction {
    private_keys_call("finish_private_keys_generate_dialog", Vec::new())
}

/// `update_private_keys_generate_label([text])`.
pub fn update_private_keys_generate_label_action(text: &str) -> ShellAction {
    private_keys_call(
        "update_private_keys_generate_label",
        vec![HostArg::Str(text.to_owned())],
    )
}

/// `update_private_keys_generate_comment([text])`.
pub fn update_private_keys_generate_comment_action(text: &str) -> ShellAction {
    private_keys_call(
        "update_private_keys_generate_comment",
        vec![HostArg::Str(text.to_owned())],
    )
}

/// `update_private_keys_generate_passphrase([text])` — full write-only value.
pub fn update_private_keys_generate_passphrase_action(text: &str) -> ShellAction {
    private_keys_call(
        "update_private_keys_generate_passphrase",
        vec![HostArg::Str(text.to_owned())],
    )
}

/// `update_private_keys_generate_confirm([text])` — full write-only value.
pub fn update_private_keys_generate_confirm_action(text: &str) -> ShellAction {
    private_keys_call(
        "update_private_keys_generate_confirm",
        vec![HostArg::Str(text.to_owned())],
    )
}

/// `select_private_keys_generate_algorithm([index])` — JSON integer.
pub fn select_private_keys_generate_algorithm_action(index: i32) -> ShellAction {
    private_keys_call(
        "select_private_keys_generate_algorithm",
        vec![HostArg::Int(i64::from(index))],
    )
}

/// `generate_private_key_from_form`.
pub fn generate_private_key_from_form_action() -> ShellAction {
    private_keys_call("generate_private_key_from_form", Vec::new())
}

/// `open_private_keys_import_dialog`.
pub fn open_private_keys_import_dialog_action() -> ShellAction {
    private_keys_call("open_private_keys_import_dialog", Vec::new())
}

/// `close_private_keys_import_dialog`.
pub fn close_private_keys_import_dialog_action() -> ShellAction {
    private_keys_call("close_private_keys_import_dialog", Vec::new())
}

/// `select_private_keys_import_tab([0|1])` — JSON integer (`0` file, `1` paste).
pub fn select_private_keys_import_tab_action(tab: i32) -> ShellAction {
    private_keys_call(
        "select_private_keys_import_tab",
        vec![HostArg::Int(i64::from(tab))],
    )
}

/// `update_private_keys_import_label([text])`.
pub fn update_private_keys_import_label_action(text: &str) -> ShellAction {
    private_keys_call(
        "update_private_keys_import_label",
        vec![HostArg::Str(text.to_owned())],
    )
}

/// `update_private_keys_import_path([text])`.
pub fn update_private_keys_import_path_action(text: &str) -> ShellAction {
    private_keys_call(
        "update_private_keys_import_path",
        vec![HostArg::Str(text.to_owned())],
    )
}

/// `update_private_keys_import_passphrase([text])` — full write-only value.
pub fn update_private_keys_import_passphrase_action(text: &str) -> ShellAction {
    private_keys_call(
        "update_private_keys_import_passphrase",
        vec![HostArg::Str(text.to_owned())],
    )
}

/// `update_private_keys_import_paste_text([text])` — full write-only value
/// (multiline allowed; secret).
pub fn update_private_keys_import_paste_text_action(text: &str) -> ShellAction {
    private_keys_call(
        "update_private_keys_import_paste_text",
        vec![HostArg::Str(text.to_owned())],
    )
}

/// `import_private_key_from_dialog`.
pub fn import_private_key_from_dialog_action() -> ShellAction {
    private_keys_call("import_private_key_from_dialog", Vec::new())
}

/// `toggle_private_keys_remember_import_passphrase([checked])` — JSON boolean.
pub fn toggle_private_keys_remember_import_passphrase_action(checked: bool) -> ShellAction {
    private_keys_call(
        "toggle_private_keys_remember_import_passphrase",
        vec![HostArg::Bool(checked)],
    )
}

/// `close_private_keys_export_dialog`.
pub fn close_private_keys_export_dialog_action() -> ShellAction {
    private_keys_call("close_private_keys_export_dialog", Vec::new())
}

/// `update_private_keys_export_path([text])`.
pub fn update_private_keys_export_path_action(text: &str) -> ShellAction {
    private_keys_call(
        "update_private_keys_export_path",
        vec![HostArg::Str(text.to_owned())],
    )
}

/// `export_private_key_to_path`.
pub fn export_private_key_to_path_action() -> ShellAction {
    private_keys_call("export_private_key_to_path", Vec::new())
}

/// `close_private_keys_deploy_dialog`.
pub fn close_private_keys_deploy_dialog_action() -> ShellAction {
    private_keys_call("close_private_keys_deploy_dialog", Vec::new())
}

/// `select_private_key_deploy_target([index])` — JSON integer.
pub fn select_private_key_deploy_target_action(index: i32) -> ShellAction {
    private_keys_call(
        "select_private_key_deploy_target",
        vec![HostArg::Int(i64::from(index))],
    )
}

/// `confirm_private_key_deploy`.
pub fn confirm_private_key_deploy_action() -> ShellAction {
    private_keys_call("confirm_private_key_deploy", Vec::new())
}

/// `cancel_private_key_remove` (Esc / × / Cancel / backdrop on the remove confirm).
pub fn cancel_private_key_remove_action() -> ShellAction {
    private_keys_call("cancel_private_key_remove", Vec::new())
}

/// `confirm_private_key_remove` — only dispatched by the red mouse button.
pub fn confirm_private_key_remove_action() -> ShellAction {
    private_keys_call("confirm_private_key_remove", Vec::new())
}

/// `prepare_private_key_context_menu([index])` — selects the row and records
/// the sticky Host menu target; first call of every row-action pair.
pub fn prepare_private_key_context_menu_action(index: i32) -> ShellAction {
    private_keys_call(
        "prepare_private_key_context_menu",
        vec![HostArg::Int(i64::from(index))],
    )
}

/// `test_private_key_from_menu` — tests the prepared / selected key.
pub fn test_private_key_from_menu_action() -> ShellAction {
    private_keys_call("test_private_key_from_menu", Vec::new())
}

/// `export_private_key_from_menu` — opens Export for the prepared / selected key.
pub fn export_private_key_from_menu_action() -> ShellAction {
    private_keys_call("export_private_key_from_menu", Vec::new())
}

/// `deploy_private_key_from_menu` — opens Deploy confirmation for the
/// prepared / selected key.
pub fn deploy_private_key_from_menu_action() -> ShellAction {
    private_keys_call("deploy_private_key_from_menu", Vec::new())
}

/// `remove_private_key_from_menu` — opens the remove confirmation for the
/// prepared / selected key.
pub fn remove_private_key_from_menu_action() -> ShellAction {
    private_keys_call("remove_private_key_from_menu", Vec::new())
}

/// The exact two Host calls that test the selected row:
/// `prepare_private_key_context_menu([index])` → `test_private_key_from_menu`.
#[must_use]
pub fn test_private_key_context_actions(index: i32) -> [ShellAction; 2] {
    [
        prepare_private_key_context_menu_action(index),
        test_private_key_from_menu_action(),
    ]
}

/// `prepare_private_key_context_menu([index])` → `export_private_key_from_menu`.
#[must_use]
pub fn export_private_key_context_actions(index: i32) -> [ShellAction; 2] {
    [
        prepare_private_key_context_menu_action(index),
        export_private_key_from_menu_action(),
    ]
}

/// `prepare_private_key_context_menu([index])` → `deploy_private_key_from_menu`.
#[must_use]
pub fn deploy_private_key_context_actions(index: i32) -> [ShellAction; 2] {
    [
        prepare_private_key_context_menu_action(index),
        deploy_private_key_from_menu_action(),
    ]
}

/// `prepare_private_key_context_menu([index])` → `remove_private_key_from_menu`.
#[must_use]
pub fn remove_private_key_context_actions(index: i32) -> [ShellAction; 2] {
    [
        prepare_private_key_context_menu_action(index),
        remove_private_key_from_menu_action(),
    ]
}

// ---------------------------------------------------------------------------
// Editable text fields
// ---------------------------------------------------------------------------

/// Every editable text buffer across the Private Keys modal stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivateKeysTextField {
    /// Manager passphrase-management field (secret).
    ManagerPassphrase,
    /// Local rename prompt label (not a Host draft until submitted).
    Rename,
    /// Generate label (echo-guarded, non-secret).
    GenerateLabel,
    /// Generate comment (echo-guarded, non-secret).
    GenerateComment,
    /// Generate passphrase (secret).
    GeneratePassphrase,
    /// Generate passphrase confirmation (secret).
    GenerateConfirm,
    /// Import label (echo-guarded, non-secret).
    ImportLabel,
    /// Import file path (echo-guarded, non-secret).
    ImportPath,
    /// Import passphrase (secret).
    ImportPassphrase,
    /// Import pasted private-key text (secret, multiline allowed).
    ImportPasteText,
    /// Export destination path (echo-guarded, non-secret).
    ExportPath,
}

impl PrivateKeysTextField {
    #[must_use]
    pub fn is_secret(self) -> bool {
        matches!(
            self,
            PrivateKeysTextField::ManagerPassphrase
                | PrivateKeysTextField::GeneratePassphrase
                | PrivateKeysTextField::GenerateConfirm
                | PrivateKeysTextField::ImportPassphrase
                | PrivateKeysTextField::ImportPasteText
        )
    }

    /// Only the paste tab's private-key text area accepts newlines.
    #[must_use]
    pub fn allows_multiline(self) -> bool {
        matches!(self, PrivateKeysTextField::ImportPasteText)
    }

    /// Exact Host update method for this field (`None` for the local rename
    /// prompt, which is only sent on submit).
    #[must_use]
    pub fn host_update_method(self) -> Option<&'static str> {
        match self {
            PrivateKeysTextField::ManagerPassphrase => Some("update_private_keys_passphrase_input"),
            PrivateKeysTextField::Rename => None,
            PrivateKeysTextField::GenerateLabel => Some("update_private_keys_generate_label"),
            PrivateKeysTextField::GenerateComment => Some("update_private_keys_generate_comment"),
            PrivateKeysTextField::GeneratePassphrase => {
                Some("update_private_keys_generate_passphrase")
            }
            PrivateKeysTextField::GenerateConfirm => Some("update_private_keys_generate_confirm"),
            PrivateKeysTextField::ImportLabel => Some("update_private_keys_import_label"),
            PrivateKeysTextField::ImportPath => Some("update_private_keys_import_path"),
            PrivateKeysTextField::ImportPassphrase => Some("update_private_keys_import_passphrase"),
            PrivateKeysTextField::ImportPasteText => Some("update_private_keys_import_paste_text"),
            PrivateKeysTextField::ExportPath => Some("update_private_keys_export_path"),
        }
    }
}

/// Map one editable field to its exact Host update call with the full value.
/// `None` for the local-only rename draft.
#[must_use]
pub fn update_private_keys_field_action(
    field: PrivateKeysTextField,
    value: &str,
) -> Option<ShellAction> {
    Some(match field {
        PrivateKeysTextField::ManagerPassphrase => {
            update_private_keys_passphrase_input_action(value)
        }
        PrivateKeysTextField::Rename => return None,
        PrivateKeysTextField::GenerateLabel => update_private_keys_generate_label_action(value),
        PrivateKeysTextField::GenerateComment => update_private_keys_generate_comment_action(value),
        PrivateKeysTextField::GeneratePassphrase => {
            update_private_keys_generate_passphrase_action(value)
        }
        PrivateKeysTextField::GenerateConfirm => update_private_keys_generate_confirm_action(value),
        PrivateKeysTextField::ImportLabel => update_private_keys_import_label_action(value),
        PrivateKeysTextField::ImportPath => update_private_keys_import_path_action(value),
        PrivateKeysTextField::ImportPassphrase => {
            update_private_keys_import_passphrase_action(value)
        }
        PrivateKeysTextField::ImportPasteText => {
            update_private_keys_import_paste_text_action(value)
        }
        PrivateKeysTextField::ExportPath => update_private_keys_export_path_action(value),
    })
}

// ---------------------------------------------------------------------------
// Focus model
// ---------------------------------------------------------------------------

/// Manager toolbar buttons (global actions only; row actions live in the
/// per-row context menu).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivateKeysToolbarButton {
    Generate,
    Import,
    Close,
}

/// Keyboard focus target across the Private Keys modal stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivateKeysFocus {
    // Manager.
    List,
    PassphraseInput,
    SavePassphrase,
    ForgetPassphrase,
    GenerateButton,
    ImportButton,
    CloseButton,
    // Local rename prompt.
    RenameInput,
    RenameSave,
    RenameCancel,
    // Generate form.
    GenAlgorithm,
    GenLabel,
    GenComment,
    GenPassphrase,
    GenConfirm,
    GenSubmit,
    GenCancel,
    // Generate result.
    GenCopy,
    GenDone,
    // Import.
    ImportFileTab,
    ImportPasteTab,
    ImportLabel,
    ImportPath,
    ImportPassphrase,
    ImportRemember,
    ImportPasteText,
    ImportSubmit,
    ImportCancel,
    // Export.
    ExportPath,
    ExportSubmit,
    ExportCancel,
    // Deploy confirm.
    DeployTarget,
    DeploySubmit,
    DeployCancel,
}

impl PrivateKeysFocus {
    /// Manager toolbar button corresponding to a focus target (`None` for the
    /// list, passphrase field and passphrase buttons).
    #[must_use]
    pub fn toolbar_button(self) -> Option<PrivateKeysToolbarButton> {
        match self {
            PrivateKeysFocus::GenerateButton => Some(PrivateKeysToolbarButton::Generate),
            PrivateKeysFocus::ImportButton => Some(PrivateKeysToolbarButton::Import),
            PrivateKeysFocus::CloseButton => Some(PrivateKeysToolbarButton::Close),
            _ => None,
        }
    }

    #[must_use]
    pub fn from_button(button: PrivateKeysToolbarButton) -> Self {
        match button {
            PrivateKeysToolbarButton::Generate => PrivateKeysFocus::GenerateButton,
            PrivateKeysToolbarButton::Import => PrivateKeysFocus::ImportButton,
            PrivateKeysToolbarButton::Close => PrivateKeysFocus::CloseButton,
        }
    }

    /// Editable text buffer behind this focus target, if any.
    #[must_use]
    pub fn text_field(self) -> Option<PrivateKeysTextField> {
        match self {
            PrivateKeysFocus::PassphraseInput => Some(PrivateKeysTextField::ManagerPassphrase),
            PrivateKeysFocus::RenameInput => Some(PrivateKeysTextField::Rename),
            PrivateKeysFocus::GenLabel => Some(PrivateKeysTextField::GenerateLabel),
            PrivateKeysFocus::GenComment => Some(PrivateKeysTextField::GenerateComment),
            PrivateKeysFocus::GenPassphrase => Some(PrivateKeysTextField::GeneratePassphrase),
            PrivateKeysFocus::GenConfirm => Some(PrivateKeysTextField::GenerateConfirm),
            PrivateKeysFocus::ImportLabel => Some(PrivateKeysTextField::ImportLabel),
            PrivateKeysFocus::ImportPath => Some(PrivateKeysTextField::ImportPath),
            PrivateKeysFocus::ImportPassphrase => Some(PrivateKeysTextField::ImportPassphrase),
            PrivateKeysFocus::ImportPasteText => Some(PrivateKeysTextField::ImportPasteText),
            PrivateKeysFocus::ExportPath => Some(PrivateKeysTextField::ExportPath),
            _ => None,
        }
    }

    #[must_use]
    pub fn is_text(self) -> bool {
        self.text_field().is_some()
    }
}

/// Tab order inside the manager card while a key is selected: list, passphrase
/// field, save / forget passphrase, the two toolbar icon buttons and the
/// footer Close. Row actions live in the context menu and are not tab stops.
pub const PRIVATE_KEYS_FOCUS_ORDER: [PrivateKeysFocus; 7] = [
    PrivateKeysFocus::List,
    PrivateKeysFocus::PassphraseInput,
    PrivateKeysFocus::SavePassphrase,
    PrivateKeysFocus::ForgetPassphrase,
    PrivateKeysFocus::GenerateButton,
    PrivateKeysFocus::ImportButton,
    PrivateKeysFocus::CloseButton,
];

/// Tab order inside the manager card with no selected key: the passphrase
/// controls are hidden with the details panel, so the focus ring skips them.
pub const PRIVATE_KEYS_EMPTY_FOCUS_ORDER: [PrivateKeysFocus; 4] = [
    PrivateKeysFocus::List,
    PrivateKeysFocus::GenerateButton,
    PrivateKeysFocus::ImportButton,
    PrivateKeysFocus::CloseButton,
];

/// Generate form tab order.
pub const PRIVATE_KEYS_GENERATE_FOCUS_ORDER: [PrivateKeysFocus; 7] = [
    PrivateKeysFocus::GenAlgorithm,
    PrivateKeysFocus::GenLabel,
    PrivateKeysFocus::GenComment,
    PrivateKeysFocus::GenPassphrase,
    PrivateKeysFocus::GenConfirm,
    PrivateKeysFocus::GenSubmit,
    PrivateKeysFocus::GenCancel,
];

/// Generate result tab order.
pub const PRIVATE_KEYS_GENERATE_RESULT_FOCUS_ORDER: [PrivateKeysFocus; 2] =
    [PrivateKeysFocus::GenCopy, PrivateKeysFocus::GenDone];

/// Rename prompt tab order.
pub const PRIVATE_KEYS_RENAME_FOCUS_ORDER: [PrivateKeysFocus; 3] = [
    PrivateKeysFocus::RenameInput,
    PrivateKeysFocus::RenameSave,
    PrivateKeysFocus::RenameCancel,
];

/// Import file-tab tab order.
pub const PRIVATE_KEYS_IMPORT_FILE_FOCUS_ORDER: [PrivateKeysFocus; 8] = [
    PrivateKeysFocus::ImportFileTab,
    PrivateKeysFocus::ImportPasteTab,
    PrivateKeysFocus::ImportLabel,
    PrivateKeysFocus::ImportPath,
    PrivateKeysFocus::ImportPassphrase,
    PrivateKeysFocus::ImportRemember,
    PrivateKeysFocus::ImportSubmit,
    PrivateKeysFocus::ImportCancel,
];

/// Import paste-tab tab order (Path disappears, the paste area appears).
pub const PRIVATE_KEYS_IMPORT_PASTE_FOCUS_ORDER: [PrivateKeysFocus; 8] = [
    PrivateKeysFocus::ImportFileTab,
    PrivateKeysFocus::ImportPasteTab,
    PrivateKeysFocus::ImportLabel,
    PrivateKeysFocus::ImportPassphrase,
    PrivateKeysFocus::ImportRemember,
    PrivateKeysFocus::ImportPasteText,
    PrivateKeysFocus::ImportSubmit,
    PrivateKeysFocus::ImportCancel,
];

/// Export tab order.
pub const PRIVATE_KEYS_EXPORT_FOCUS_ORDER: [PrivateKeysFocus; 3] = [
    PrivateKeysFocus::ExportPath,
    PrivateKeysFocus::ExportSubmit,
    PrivateKeysFocus::ExportCancel,
];

/// Deploy confirm tab order.
pub const PRIVATE_KEYS_DEPLOY_FOCUS_ORDER: [PrivateKeysFocus; 3] = [
    PrivateKeysFocus::DeployTarget,
    PrivateKeysFocus::DeploySubmit,
    PrivateKeysFocus::DeployCancel,
];

/// Focus order for the current layer (empty for hidden / remove confirm /
/// generate result handled separately).
#[must_use]
pub fn private_keys_focus_order(
    view: &PrivateKeysView,
    state: &PrivateKeysState,
) -> Vec<PrivateKeysFocus> {
    match private_keys_layer(view, state) {
        PrivateKeysLayer::Manager => {
            if view.has_selection() {
                PRIVATE_KEYS_FOCUS_ORDER.to_vec()
            } else {
                PRIVATE_KEYS_EMPTY_FOCUS_ORDER.to_vec()
            }
        }
        PrivateKeysLayer::Rename => PRIVATE_KEYS_RENAME_FOCUS_ORDER.to_vec(),
        PrivateKeysLayer::Generate => PRIVATE_KEYS_GENERATE_FOCUS_ORDER.to_vec(),
        PrivateKeysLayer::GenerateResult => PRIVATE_KEYS_GENERATE_RESULT_FOCUS_ORDER.to_vec(),
        PrivateKeysLayer::Import => {
            if view.normalized_import_tab() == 1 {
                PRIVATE_KEYS_IMPORT_PASTE_FOCUS_ORDER.to_vec()
            } else {
                PRIVATE_KEYS_IMPORT_FILE_FOCUS_ORDER.to_vec()
            }
        }
        PrivateKeysLayer::Export => PRIVATE_KEYS_EXPORT_FOCUS_ORDER.to_vec(),
        PrivateKeysLayer::DeployConfirm => PRIVATE_KEYS_DEPLOY_FOCUS_ORDER.to_vec(),
        PrivateKeysLayer::RemoveConfirm | PrivateKeysLayer::Hidden => Vec::new(),
    }
}

/// Initial focus for a layer (clamped into the layer's order).
#[must_use]
pub fn private_keys_initial_focus(
    view: &PrivateKeysView,
    state: &PrivateKeysState,
) -> PrivateKeysFocus {
    match private_keys_layer(view, state) {
        PrivateKeysLayer::Generate => PrivateKeysFocus::GenAlgorithm,
        PrivateKeysLayer::GenerateResult => PrivateKeysFocus::GenCopy,
        PrivateKeysLayer::Import => PrivateKeysFocus::ImportLabel,
        PrivateKeysLayer::Export => PrivateKeysFocus::ExportPath,
        PrivateKeysLayer::DeployConfirm => PrivateKeysFocus::DeployTarget,
        PrivateKeysLayer::Rename => PrivateKeysFocus::RenameInput,
        PrivateKeysLayer::RemoveConfirm | PrivateKeysLayer::Manager | PrivateKeysLayer::Hidden => {
            PrivateKeysFocus::List
        }
    }
}

/// Cycle focus within the current layer's order (wrapping). Returns `None`
/// when the layer has no focusable controls.
#[must_use]
pub fn private_keys_next_focus(
    view: &PrivateKeysView,
    state: &PrivateKeysState,
    forward: bool,
) -> Option<PrivateKeysFocus> {
    let order = private_keys_focus_order(view, state);
    if order.is_empty() {
        return None;
    }
    let index = order
        .iter()
        .position(|candidate| *candidate == state.focus)
        .unwrap_or(0) as isize;
    let len = order.len() as isize;
    let delta = if forward { 1 } else { -1 };
    Some(order[((index + delta).rem_euclid(len)) as usize])
}

/// Whether `focus` belongs to `layer` (any focus target outside the current
/// layer is ignored by keyboard actions).
#[must_use]
pub fn private_keys_focus_in_layer(
    view: &PrivateKeysView,
    state: &PrivateKeysState,
    focus: PrivateKeysFocus,
) -> bool {
    private_keys_focus_order(view, state).contains(&focus)
}

// ---------------------------------------------------------------------------
// Enablement helpers (Host-projected flags + pending guard)
// ---------------------------------------------------------------------------

/// Enablement of one manager toolbar button. A pending call or a non-manager
/// layer disables every manager control.
#[must_use]
pub fn private_keys_toolbar_enabled(
    view: &PrivateKeysView,
    pending: bool,
    button: PrivateKeysToolbarButton,
) -> bool {
    if pending || view.active_layer() != PrivateKeysLayer::Manager {
        return false;
    }
    match button {
        PrivateKeysToolbarButton::Generate | PrivateKeysToolbarButton::Import => true,
        PrivateKeysToolbarButton::Close => true,
    }
}

/// Enablement of the per-row context menu opened for `index`: the row must
/// still exist and no call may be in flight.
#[must_use]
pub fn private_keys_row_menu_enabled(view: &PrivateKeysView, pending: bool, index: i32) -> bool {
    if pending || view.active_layer() != PrivateKeysLayer::Manager {
        return false;
    }
    view.row_exists(index)
}

/// Save passphrase is enabled only while a key is selected (Host-projected
/// `private_keys_passphrase_manage_enabled`), the manager is the top layer and
/// the local write-only buffer holds at least one character.
#[must_use]
pub fn private_keys_save_passphrase_enabled(
    view: &PrivateKeysView,
    state: &PrivateKeysState,
) -> bool {
    private_keys_layer(view, state) == PrivateKeysLayer::Manager
        && state.pending.is_none()
        && view.private_keys_passphrase_manage_enabled
        && view.has_selection()
        && !state.passphrase.is_empty()
}

/// Forget passphrase is enabled only while a selected key has a stored
/// passphrase (`private_keys_passphrase_stored`).
#[must_use]
pub fn private_keys_forget_passphrase_enabled(view: &PrivateKeysView, pending: bool) -> bool {
    !pending
        && view.active_layer() == PrivateKeysLayer::Manager
        && view.private_keys_passphrase_manage_enabled
        && view.has_selection()
        && view.private_keys_passphrase_stored
}

/// Generate is enabled on the Generate form (not the result page) when no
/// call is in flight. The Host validates the passphrase confirmation and
/// reports inline errors.
#[must_use]
pub fn private_keys_generate_submit_enabled(view: &PrivateKeysView, pending: bool) -> bool {
    !pending
        && view.active_layer() == PrivateKeysLayer::Generate
        && !view.keys_generate_result_visible
}

/// Import submit is enabled on the Import layer: the file tab follows the
/// Host-projected `private_keys_import_enabled` flag, the paste tab requires a
/// non-empty local write-only paste buffer.
#[must_use]
pub fn private_keys_import_submit_enabled(
    view: &PrivateKeysView,
    state: &PrivateKeysState,
) -> bool {
    if state.pending.is_some() || view.active_layer() != PrivateKeysLayer::Import {
        return false;
    }
    if view.normalized_import_tab() == 1 {
        !state.import_paste.is_empty()
    } else {
        view.private_keys_import_enabled
    }
}

/// Export submit is enabled on the Export layer while no call is in flight;
/// the Host validates the path and reports inline errors.
#[must_use]
pub fn private_keys_export_submit_enabled(view: &PrivateKeysView, pending: bool) -> bool {
    !pending && view.active_layer() == PrivateKeysLayer::Export
}

/// Deploy confirm is enabled on the Deploy-confirm layer while no call is in
/// flight; the Host reports "no target" errors inline when no live SSH session
/// is available.
#[must_use]
pub fn private_keys_deploy_submit_enabled(view: &PrivateKeysView, pending: bool) -> bool {
    !pending && view.active_layer() == PrivateKeysLayer::DeployConfirm
}

/// Red remove-confirm enablement (mouse-only control). Enter / Space never
/// reach the commit handler; this only decides whether the red button accepts
/// a mouse click.
#[must_use]
pub fn private_keys_remove_confirm_enabled(view: &PrivateKeysView, pending: bool) -> bool {
    !pending
        && view.active_layer() == PrivateKeysLayer::RemoveConfirm
        && view.private_keys_remove_confirm_visible
        && view.has_selection()
}

/// Whether the local rename prompt can submit: the manager is the top layer
/// with a real Host selection, the trimmed label is non-empty and differs from
/// the Host-projected current label (renaming to the identical label is a
/// no-op and never emits a Host call).
#[must_use]
pub fn private_keys_rename_can_submit(view: &PrivateKeysView, state: &PrivateKeysState) -> bool {
    if state.pending.is_some()
        || view.active_layer() != PrivateKeysLayer::Manager
        || !state.rename_prompt
        || !view.has_selection()
    {
        return false;
    }
    let trimmed = state.rename.trim();
    !trimmed.is_empty() && Some(trimmed) != view.selected_row().map(|row| row.label.as_str())
}

/// Whether the current focus can take text input (`append_text` / `backspace`)
/// in the current layer. Mirrors which fields actually exist on screen.
#[must_use]
pub fn private_keys_editable_field(
    view: &PrivateKeysView,
    state: &PrivateKeysState,
) -> Option<PrivateKeysTextField> {
    let layer = private_keys_layer(view, state);
    match layer {
        PrivateKeysLayer::Manager => (state.focus == PrivateKeysFocus::PassphraseInput)
            .then_some(PrivateKeysTextField::ManagerPassphrase),
        PrivateKeysLayer::Rename => {
            (state.focus == PrivateKeysFocus::RenameInput).then_some(PrivateKeysTextField::Rename)
        }
        PrivateKeysLayer::Generate => match state.focus {
            PrivateKeysFocus::GenLabel => Some(PrivateKeysTextField::GenerateLabel),
            PrivateKeysFocus::GenComment => Some(PrivateKeysTextField::GenerateComment),
            PrivateKeysFocus::GenPassphrase => Some(PrivateKeysTextField::GeneratePassphrase),
            PrivateKeysFocus::GenConfirm => Some(PrivateKeysTextField::GenerateConfirm),
            _ => None,
        },
        PrivateKeysLayer::Import => match state.focus {
            PrivateKeysFocus::ImportLabel => Some(PrivateKeysTextField::ImportLabel),
            PrivateKeysFocus::ImportPath if view.normalized_import_tab() == 0 => {
                Some(PrivateKeysTextField::ImportPath)
            }
            PrivateKeysFocus::ImportPassphrase => Some(PrivateKeysTextField::ImportPassphrase),
            PrivateKeysFocus::ImportPasteText if view.normalized_import_tab() == 1 => {
                Some(PrivateKeysTextField::ImportPasteText)
            }
            _ => None,
        },
        PrivateKeysLayer::Export => (state.focus == PrivateKeysFocus::ExportPath)
            .then_some(PrivateKeysTextField::ExportPath),
        PrivateKeysLayer::GenerateResult
        | PrivateKeysLayer::DeployConfirm
        | PrivateKeysLayer::RemoveConfirm
        | PrivateKeysLayer::Hidden => None,
    }
}

// ---------------------------------------------------------------------------
// Pending calls
// ---------------------------------------------------------------------------

/// Host calls that can be in flight from the Private Keys modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivateKeysPending {
    /// `prepare_private_key_context_menu` → `test_private_key_from_menu`.
    Test,
    /// `prepare_private_key_context_menu` → `export_private_key_from_menu`.
    ExportOpen,
    /// `prepare_private_key_context_menu` → `deploy_private_key_from_menu`.
    DeployRequest,
    /// `prepare_private_key_context_menu` → `remove_private_key_from_menu`.
    RemoveRequest,
    /// `confirm_private_key_remove`.
    RemoveConfirm,
    /// `generate_private_key_from_form`.
    Generate,
    /// `import_private_key_from_dialog`.
    Import,
    /// `export_private_key_to_path`.
    Export,
    /// `confirm_private_key_deploy`.
    DeployConfirm,
    /// `rename_selected_private_key`.
    Rename,
    /// `save_selected_private_key_passphrase`.
    SavePassphrase,
    /// `forget_selected_private_key_passphrase`.
    ForgetPassphrase,
}

impl PrivateKeysPending {
    /// Host UI-call method whose worker failure status resolves this pending
    /// call (`"<method>: <detail>"`).
    #[must_use]
    pub fn host_method(self) -> &'static str {
        match self {
            PrivateKeysPending::Test => "test_private_key_from_menu",
            PrivateKeysPending::ExportOpen => "export_private_key_from_menu",
            PrivateKeysPending::DeployRequest => "deploy_private_key_from_menu",
            PrivateKeysPending::RemoveRequest => "remove_private_key_from_menu",
            PrivateKeysPending::RemoveConfirm => "confirm_private_key_remove",
            PrivateKeysPending::Generate => "generate_private_key_from_form",
            PrivateKeysPending::Import => "import_private_key_from_dialog",
            PrivateKeysPending::Export => "export_private_key_to_path",
            PrivateKeysPending::DeployConfirm => "confirm_private_key_deploy",
            PrivateKeysPending::Rename => "rename_selected_private_key",
            PrivateKeysPending::SavePassphrase => "save_selected_private_key_passphrase",
            PrivateKeysPending::ForgetPassphrase => "forget_selected_private_key_passphrase",
        }
    }

    /// Inline failure shown when the call did not resolve within
    /// [`PRIVATE_KEYS_TIMEOUT`].
    #[must_use]
    pub fn timeout_message(self) -> &'static str {
        if i18n::is_english() {
            return match self {
                PrivateKeysPending::Test => "The private key test did not complete. Try again.",
                PrivateKeysPending::ExportOpen => {
                    "Opening the export window did not complete. Try again."
                }
                PrivateKeysPending::DeployRequest => {
                    "Opening the deploy confirmation did not complete. Try again."
                }
                PrivateKeysPending::RemoveRequest => {
                    "Requesting private key removal did not complete. Try again."
                }
                PrivateKeysPending::RemoveConfirm => {
                    "Removing the private key did not complete. Try again."
                }
                PrivateKeysPending::Generate => {
                    "Generating the private key did not complete. Try again."
                }
                PrivateKeysPending::Import => {
                    "Importing the private key did not complete. Try again."
                }
                PrivateKeysPending::Export => {
                    "Exporting the public key did not complete. Try again."
                }
                PrivateKeysPending::DeployConfirm => {
                    "Deploying the private key did not complete. Try again."
                }
                PrivateKeysPending::Rename => {
                    "Renaming the private key did not complete. Try again."
                }
                PrivateKeysPending::SavePassphrase => {
                    "Saving the passphrase did not complete. Try again."
                }
                PrivateKeysPending::ForgetPassphrase => {
                    "Forgetting the passphrase did not complete. Try again."
                }
            };
        }
        match self {
            PrivateKeysPending::Test => "私钥测试未完成，请重试。",
            PrivateKeysPending::ExportOpen => "打开导出窗口未完成，请重试。",
            PrivateKeysPending::DeployRequest => "打开部署确认未完成，请重试。",
            PrivateKeysPending::RemoveRequest => "请求移除私钥未完成，请重试。",
            PrivateKeysPending::RemoveConfirm => "移除私钥未完成，请重试。",
            PrivateKeysPending::Generate => "生成私钥未完成，请重试。",
            PrivateKeysPending::Import => "导入私钥未完成，请重试。",
            PrivateKeysPending::Export => "导出公钥未完成，请重试。",
            PrivateKeysPending::DeployConfirm => "部署私钥未完成，请重试。",
            PrivateKeysPending::Rename => "重命名私钥未完成，请重试。",
            PrivateKeysPending::SavePassphrase => "保存口令未完成，请重试。",
            PrivateKeysPending::ForgetPassphrase => "忘记口令未完成，请重试。",
        }
    }

    /// Inline failure with a worker-error detail appended (localized prefix +
    /// raw detail; unknown detail passes through unchanged).
    #[must_use]
    pub fn error_message(self, detail: &str) -> String {
        if detail.trim().is_empty() {
            return self.timeout_message().to_owned();
        }
        let prefix = if i18n::is_english() {
            match self {
                PrivateKeysPending::Test => "Private key test failed: {0}",
                PrivateKeysPending::ExportOpen => "Opening the export window failed: {0}",
                PrivateKeysPending::DeployRequest => "Opening the deploy confirmation failed: {0}",
                PrivateKeysPending::RemoveRequest => "Could not request private key removal: {0}",
                PrivateKeysPending::RemoveConfirm => "Removing the private key failed: {0}",
                PrivateKeysPending::Generate => "Generating the private key failed: {0}",
                PrivateKeysPending::Import => "Importing the private key failed: {0}",
                PrivateKeysPending::Export => "Exporting the public key failed: {0}",
                PrivateKeysPending::DeployConfirm => "Deploying the private key failed: {0}",
                PrivateKeysPending::Rename => "Renaming the private key failed: {0}",
                PrivateKeysPending::SavePassphrase => "Saving the passphrase failed: {0}",
                PrivateKeysPending::ForgetPassphrase => "Forgetting the passphrase failed: {0}",
            }
        } else {
            match self {
                PrivateKeysPending::Test => "私钥测试失败：{0}",
                PrivateKeysPending::ExportOpen => "打开导出窗口失败：{0}",
                PrivateKeysPending::DeployRequest => "打开部署确认失败：{0}",
                PrivateKeysPending::RemoveRequest => "无法请求移除私钥：{0}",
                PrivateKeysPending::RemoveConfirm => "移除私钥失败：{0}",
                PrivateKeysPending::Generate => "生成私钥失败：{0}",
                PrivateKeysPending::Import => "导入私钥失败：{0}",
                PrivateKeysPending::Export => "导出公钥失败：{0}",
                PrivateKeysPending::DeployConfirm => "部署私钥失败：{0}",
                PrivateKeysPending::Rename => "重命名私钥失败：{0}",
                PrivateKeysPending::SavePassphrase => "保存口令失败：{0}",
                PrivateKeysPending::ForgetPassphrase => "忘记口令失败：{0}",
            }
        };
        prefix.replace("{0}", detail.trim())
    }

    /// Worker status prefixes that resolve this pending call (the second call
    /// of a two-call pair first, then the prepare call — a failure there also
    /// resolves the pair).
    fn status_prefixes(self) -> &'static [&'static str] {
        match self {
            PrivateKeysPending::Test => &[
                "test_private_key_from_menu: ",
                "prepare_private_key_context_menu: ",
            ],
            PrivateKeysPending::ExportOpen => &[
                "export_private_key_from_menu: ",
                "prepare_private_key_context_menu: ",
            ],
            PrivateKeysPending::DeployRequest => &[
                "deploy_private_key_from_menu: ",
                "prepare_private_key_context_menu: ",
            ],
            PrivateKeysPending::RemoveRequest => &[
                "remove_private_key_from_menu: ",
                "prepare_private_key_context_menu: ",
            ],
            PrivateKeysPending::RemoveConfirm => &["confirm_private_key_remove: "],
            PrivateKeysPending::Generate => &["generate_private_key_from_form: "],
            PrivateKeysPending::Import => &["import_private_key_from_dialog: "],
            PrivateKeysPending::Export => &["export_private_key_to_path: "],
            PrivateKeysPending::DeployConfirm => &["confirm_private_key_deploy: "],
            PrivateKeysPending::Rename => &["rename_selected_private_key: "],
            PrivateKeysPending::SavePassphrase => &["save_selected_private_key_passphrase: "],
            PrivateKeysPending::ForgetPassphrase => &["forget_selected_private_key_passphrase: "],
        }
    }

    /// Extract the error detail from a worker status `"<method>: <detail>"`.
    fn status_detail(self, status_text: &str) -> Option<&str> {
        let trimmed = status_text.trim();
        self.status_prefixes()
            .iter()
            .find_map(|prefix| trimmed.strip_prefix(prefix).map(str::trim))
    }
}

/// Every Host method the Private Keys modal can emit. Used to surface a worker
/// failure even when no local pending call matches it (unknown passthrough).
const PRIVATE_KEYS_HOST_METHODS: &[&str] = &[
    "open_private_keys_manager",
    "close_private_keys_manager",
    "select_private_key",
    "update_private_keys_passphrase_input",
    "save_selected_private_key_passphrase",
    "forget_selected_private_key_passphrase",
    "rename_selected_private_key",
    "open_private_keys_generate_dialog",
    "close_private_keys_generate_dialog",
    "finish_private_keys_generate_dialog",
    "update_private_keys_generate_label",
    "update_private_keys_generate_comment",
    "update_private_keys_generate_passphrase",
    "update_private_keys_generate_confirm",
    "select_private_keys_generate_algorithm",
    "generate_private_key_from_form",
    "open_private_keys_import_dialog",
    "close_private_keys_import_dialog",
    "select_private_keys_import_tab",
    "update_private_keys_import_label",
    "update_private_keys_import_path",
    "update_private_keys_import_passphrase",
    "update_private_keys_import_paste_text",
    "import_private_key_from_dialog",
    "open_private_keys_export_dialog",
    "close_private_keys_export_dialog",
    "update_private_keys_export_path",
    "export_private_key_to_path",
    "close_private_keys_deploy_dialog",
    "select_private_key_deploy_target",
    "confirm_private_key_deploy",
    "cancel_private_key_remove",
    "confirm_private_key_remove",
    "prepare_private_key_context_menu",
    "test_private_key_from_menu",
    "export_private_key_from_menu",
    "deploy_private_key_from_menu",
    "remove_private_key_from_menu",
];

/// Parse a worker failure `"<method>: <detail>"` for any known Private Keys
/// method. Returns `(method, detail)` with the detail passed through raw.
#[must_use]
pub fn private_keys_error_from_status(status_text: &str) -> Option<(&'static str, &str)> {
    let trimmed = status_text.trim();
    PRIVATE_KEYS_HOST_METHODS.iter().find_map(|method| {
        let rest = trimmed.strip_prefix(method)?;
        let rest = rest.strip_prefix(':')?;
        let detail = rest.trim();
        (!detail.is_empty()).then_some((*method, detail))
    })
}

// ---------------------------------------------------------------------------
// Local state
// ---------------------------------------------------------------------------

/// Values snapshotted when a pending call starts; resolution compares the
/// latest projection against them so a stale status / prior error kind can
/// never resolve a new attempt.
#[derive(Debug, Clone, Default)]
pub struct PrivateKeysPendingBaseline {
    pub rows_len: usize,
    pub selected_index: i32,
    pub status_kind: String,
    pub status_text: String,
    pub test_result: String,
    pub generate_error: String,
    pub import_error: String,
    pub export_error: String,
    pub deploy_error: String,
    pub generate_result_visible: bool,
    pub generate_visible: bool,
    pub import_visible: bool,
    pub export_visible: bool,
    pub deploy_visible: bool,
    pub remove_visible: bool,
    pub selected_key_id: String,
    pub selected_label: String,
    pub passphrase_stored: bool,
    pub generate_label: String,
}

/// Local row context-menu state (right-click on a managed key row): the
/// right-clicked row index, the window-space anchor point and the window
/// viewport captured when the menu opened (used to clamp the card inside the
/// window).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PrivateKeysRowMenu {
    pub index: i32,
    pub anchor_x: f32,
    pub anchor_y: f32,
    pub viewport_width: f32,
    pub viewport_height: f32,
}

/// Estimated size `(width, height)` of the row-menu card: 200 px wide, five
/// 28 px items, two hairline separators (`my_1`), `gap_1` between the seven
/// children and `p_1` padding. Used only to keep the card inside the viewport.
const PRIVATE_KEYS_ROW_MENU_SIZE: (f32, f32) = (200.0, 190.0);

/// Actions offered by the per-row right-click menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivateKeysRowMenuAction {
    Rename,
    Test,
    Export,
    Deploy,
    Remove,
}

/// Local state for the Private Keys modal: focus, pending Host-call guard,
/// inline failure, echo-guarded non-secret drafts, write-only masked buffers
/// and copy feedback. Host-owned rows / selection / drafts / flags stay in
/// [`PrivateKeysView`].
#[derive(Debug, Clone)]
pub struct PrivateKeysState {
    /// Whether the previous `sync` saw the manager open.
    pub rendered_open: bool,
    /// Host selected key id observed on the previous projection. A change
    /// clears the write-only manager passphrase buffer (the Host clears its
    /// own passphrase input on `select_private_key`).
    pub rendered_selected_key: String,
    /// Focus inside the active layer.
    pub focus: PrivateKeysFocus,
    /// Right-click context menu for one key row (Rename / Test / Export /
    /// Deploy / Remove), if open.
    pub row_menu: Option<PrivateKeysRowMenu>,
    /// Snapshot of the row menu that just closed, kept only for the
    /// `CLOSE_MS` opacity fade-out. `row_menu` is already `None`; the ghost is
    /// non-interactive and never receives input.
    pub row_menu_closing: Option<PrivateKeysRowMenu>,
    /// Monotonic id for each row-menu fade-out (fresh animation key and
    /// stale-timer guard).
    pub row_menu_close_serial: u64,
    /// Host call currently in flight, if any.
    pub pending: Option<PrivateKeysPending>,
    /// When the in-flight call was dispatched (timeout anchor).
    pub pending_started: Option<Instant>,
    /// Inline failure (worker error / timeout / resolved Host error).
    pub inline_error: Option<String>,
    /// Baseline captured when the pending call started.
    pub pending_baseline: PrivateKeysPendingBaseline,
    /// Set when a pending Test call has observed the intermediate
    /// `private-key-selected` projection produced by
    /// `prepare_private_key_context_menu`. A repeated test can end with the
    /// same `private-key-test-passed` / `-failed` status kind and result text
    /// as the previous attempt; the intermediate projection is what proves the
    /// new attempt actually ran.
    pub pending_progress: bool,
    /// Local rename prompt visible (purely local; never optimistic).
    pub rename_prompt: bool,
    /// Local rename label draft (non-secret; sent only on submit).
    pub rename: String,
    /// Caret + selection of the rename draft (char indices).
    pub rename_caret: Caret,
    /// Manager passphrase-management buffer (write-only, masked).
    pub passphrase: RedactedText,
    /// Caret + selection of the manager passphrase buffer (bullet coords).
    pub passphrase_caret: Caret,
    /// Generate label draft (echo-guarded).
    pub generate_label: DraftEcho,
    /// Generate comment draft (echo-guarded).
    pub generate_comment: DraftEcho,
    /// Generate passphrase buffer (write-only, masked).
    pub generate_passphrase: RedactedText,
    /// Caret + selection of the generate passphrase buffer (bullet coords).
    pub generate_passphrase_caret: Caret,
    /// Generate passphrase confirmation buffer (write-only, masked).
    pub generate_confirm: RedactedText,
    /// Caret + selection of the generate confirmation buffer (bullet coords).
    pub generate_confirm_caret: Caret,
    /// Import label draft (echo-guarded).
    pub import_label: DraftEcho,
    /// Import file path draft (echo-guarded).
    pub import_path: DraftEcho,
    /// Import passphrase buffer (write-only, masked).
    pub import_passphrase: RedactedText,
    /// Caret + selection of the import passphrase buffer (bullet coords).
    pub import_passphrase_caret: Caret,
    /// Import pasted private-key text (write-only, masked multiline).
    pub import_paste: RedactedText,
    /// Caret + selection of the import pasted-key buffer (char indices,
    /// including newlines; masked bullets map 1:1).
    pub import_paste_caret: Caret,
    /// Export destination path draft (echo-guarded).
    pub export_path: DraftEcho,
    /// Local copy feedback ("public key copied"); not a Host state.
    pub copy_feedback: bool,
    // Dialog-open transition trackers.
    pub rendered_generate_open: bool,
    pub rendered_generate_result: bool,
    pub rendered_import_open: bool,
    pub rendered_import_tab: i32,
    pub rendered_export_open: bool,
    pub rendered_deploy_open: bool,
    pub rendered_remove_open: bool,
}

impl Default for PrivateKeysState {
    fn default() -> Self {
        Self {
            rendered_open: false,
            rendered_selected_key: String::new(),
            focus: PrivateKeysFocus::List,
            row_menu: None,
            row_menu_closing: None,
            row_menu_close_serial: 0,
            pending: None,
            pending_started: None,
            inline_error: None,
            pending_baseline: PrivateKeysPendingBaseline::default(),
            pending_progress: false,
            rename_prompt: false,
            rename: String::new(),
            rename_caret: Caret::default(),
            passphrase: RedactedText::default(),
            passphrase_caret: Caret::default(),
            generate_label: DraftEcho::default(),
            generate_comment: DraftEcho::default(),
            generate_passphrase: RedactedText::default(),
            generate_passphrase_caret: Caret::default(),
            generate_confirm: RedactedText::default(),
            generate_confirm_caret: Caret::default(),
            import_label: DraftEcho::default(),
            import_path: DraftEcho::default(),
            import_passphrase: RedactedText::default(),
            import_passphrase_caret: Caret::default(),
            import_paste: RedactedText::default(),
            import_paste_caret: Caret::default(),
            export_path: DraftEcho::default(),
            copy_feedback: false,
            rendered_generate_open: false,
            rendered_generate_result: false,
            rendered_import_open: false,
            rendered_import_tab: 0,
            rendered_export_open: false,
            rendered_deploy_open: false,
            rendered_remove_open: false,
        }
    }
}

impl PrivateKeysState {
    /// Close the row menu logically while keeping its last snapshot as the
    /// non-interactive fade-out ghost for `CLOSE_MS`. Closing an already
    /// closed menu does not restart the fade.
    pub fn close_row_menu(&mut self) {
        if let Some(menu) = self.row_menu.take() {
            self.row_menu_close_serial = self.row_menu_close_serial.wrapping_add(1);
            self.row_menu_closing = Some(menu);
        }
    }

    /// Open (or replace) the row menu. Replacing an open menu snapshots the
    /// old one for its fade-out ghost.
    pub fn open_row_menu(&mut self, menu: PrivateKeysRowMenu) {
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

    /// Synchronize local state with the Host projection.
    pub fn sync(&mut self, view: &PrivateKeysView) {
        self.sync_at(view, Instant::now());
    }

    /// [`Self::sync`] with an explicit clock (unit tests).
    pub fn sync_at(&mut self, view: &PrivateKeysView, now: Instant) {
        if !view.private_keys_modal_visible {
            self.clear();
            return;
        }
        if !self.rendered_open {
            // Fresh open: drop every transient / buffer from a previous session.
            *self = Self::default();
            self.rendered_open = true;
            self.focus = PrivateKeysFocus::List;
            self.rendered_selected_key = view
                .selected_row()
                .map(|row| row.id.clone())
                .unwrap_or_default();
            self.sync_dialog_transitions(view);
            self.sync_drafts(view);
            return;
        }
        self.resolve_pending_from_view(view);
        self.sync_dialog_transitions(view);
        self.sync_drafts(view);
        // The Host clears its passphrase input on a selection change; drop the
        // local write-only buffer as soon as the selected key id changes.
        let selected_key = view
            .selected_row()
            .map(|row| row.id.clone())
            .unwrap_or_default();
        if selected_key != self.rendered_selected_key {
            self.rendered_selected_key = selected_key;
            self.passphrase = RedactedText::default();
            self.passphrase_caret = Caret::default();
            self.copy_feedback = false;
        }
        // A row menu only lives on the manager layer. Leaving it (sub-dialog,
        // rename prompt, pending Host call) or closing drops the menu.
        if self.rename_prompt
            || view.active_layer() != PrivateKeysLayer::Manager
            || self.pending.is_some()
        {
            self.close_row_menu();
        }
        // Restore manager focus after a Host sub-dialog / local prompt closed.
        if view.active_layer() == PrivateKeysLayer::Manager
            && !self.rename_prompt
            && !private_keys_focus_order(view, self).contains(&self.focus)
        {
            self.focus = PrivateKeysFocus::List;
        }
        self.observe_timeout(now);
    }

    /// React to Host-projected sub-dialog open/close and layer transitions.
    fn sync_dialog_transitions(&mut self, view: &PrivateKeysView) {
        // Generate (form and result share `keys_generate_visible`).
        let generate_open = view.keys_generate_visible;
        if generate_open && !self.rendered_generate_open {
            self.focus = if view.keys_generate_result_visible {
                PrivateKeysFocus::GenCopy
            } else {
                PrivateKeysFocus::GenAlgorithm
            };
            self.generate_label.pending_echo = None;
            self.generate_comment.pending_echo = None;
            self.generate_passphrase = RedactedText::default();
            self.generate_passphrase_caret = Caret::default();
            self.generate_confirm = RedactedText::default();
            self.generate_confirm_caret = Caret::default();
            self.copy_feedback = false;
            self.inline_error = None;
        } else if !generate_open && self.rendered_generate_open {
            self.clear_generate_drafts();
        }
        self.rendered_generate_open = generate_open;
        let generate_result = generate_open && view.keys_generate_result_visible;
        if generate_result && !self.rendered_generate_result {
            self.focus = PrivateKeysFocus::GenCopy;
            self.copy_feedback = false;
            self.inline_error = None;
        }
        self.rendered_generate_result = generate_result;

        // Import.
        let import_open = view.keys_import_visible;
        if import_open && !self.rendered_import_open {
            self.focus = PrivateKeysFocus::ImportLabel;
            self.import_label.pending_echo = None;
            self.import_path.pending_echo = None;
            self.import_passphrase = RedactedText::default();
            self.import_passphrase_caret = Caret::default();
            self.import_paste = RedactedText::default();
            self.import_paste_caret = Caret::default();
            self.inline_error = None;
        } else if !import_open && self.rendered_import_open {
            self.clear_import_drafts();
        }
        if import_open && self.rendered_import_open {
            let tab = view.normalized_import_tab();
            if tab != self.rendered_import_tab {
                // Keep focus on a control that exists on the new tab.
                if self.focus == PrivateKeysFocus::ImportPath && tab == 1 {
                    self.focus = PrivateKeysFocus::ImportPasteText;
                    self.import_paste_caret = Caret::end_of(self.import_paste.as_str());
                } else if self.focus == PrivateKeysFocus::ImportPasteText && tab == 0 {
                    self.focus = PrivateKeysFocus::ImportPath;
                }
            }
            self.rendered_import_tab = tab;
        } else if import_open {
            self.rendered_import_tab = view.normalized_import_tab();
        } else {
            self.rendered_import_tab = 0;
        }
        self.rendered_import_open = import_open;

        // Export.
        let export_open = view.keys_export_visible;
        if export_open && !self.rendered_export_open {
            self.focus = PrivateKeysFocus::ExportPath;
            self.export_path.pending_echo = None;
            self.inline_error = None;
        } else if !export_open && self.rendered_export_open {
            self.export_path.clear_all();
        }
        self.rendered_export_open = export_open;

        // Deploy confirm.
        let deploy_open = view.private_keys_deploy_confirm_visible;
        if deploy_open && !self.rendered_deploy_open {
            self.focus = PrivateKeysFocus::DeployTarget;
            self.inline_error = None;
        }
        self.rendered_deploy_open = deploy_open;

        // Remove confirm.
        let remove_open = view.private_keys_remove_confirm_visible;
        if remove_open && !self.rendered_remove_open {
            self.inline_error = None;
        }
        self.rendered_remove_open = remove_open;
    }

    /// Mirror every non-secret projection draft when no echo is outstanding.
    /// Drafts are only mirrored while their Host dialog is open: closing a
    /// dialog clears the local drafts and the Host retains/clears its own
    /// draft fields independently (it re-seeds them on the next open call).
    fn sync_drafts(&mut self, view: &PrivateKeysView) {
        if view.keys_generate_visible {
            self.generate_label.sync(&view.keys_generate_label_text);
            self.generate_comment.sync(&view.keys_generate_comment_text);
        }
        if view.keys_import_visible {
            self.import_label.sync(&view.private_keys_import_label_text);
            self.import_path.sync(&view.private_keys_import_path_text);
        }
        if view.keys_export_visible {
            self.export_path.sync(&view.keys_export_path_text);
        }
    }

    fn clear_generate_drafts(&mut self) {
        self.generate_label.clear_all();
        self.generate_comment.clear_all();
        self.generate_passphrase = RedactedText::default();
        self.generate_passphrase_caret = Caret::default();
        self.generate_confirm = RedactedText::default();
        self.generate_confirm_caret = Caret::default();
    }

    fn clear_import_drafts(&mut self) {
        self.import_label.clear_all();
        self.import_path.clear_all();
        self.import_passphrase = RedactedText::default();
        self.import_passphrase_caret = Caret::default();
        self.import_paste = RedactedText::default();
        self.import_paste_caret = Caret::default();
    }

    fn clear_export_drafts(&mut self) {
        self.export_path.clear_all();
    }

    /// Clear every buffer and transient flag (manager hidden).
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Current draft text for an editable field. For secret fields this is the
    /// write-only clear value: callers must only pass it to the Host update
    /// action, never render or log it.
    #[must_use]
    pub fn draft(&self, field: PrivateKeysTextField) -> &str {
        match field {
            PrivateKeysTextField::ManagerPassphrase => self.passphrase.as_str(),
            PrivateKeysTextField::Rename => &self.rename,
            PrivateKeysTextField::GenerateLabel => &self.generate_label.draft,
            PrivateKeysTextField::GenerateComment => &self.generate_comment.draft,
            PrivateKeysTextField::GeneratePassphrase => self.generate_passphrase.as_str(),
            PrivateKeysTextField::GenerateConfirm => self.generate_confirm.as_str(),
            PrivateKeysTextField::ImportLabel => &self.import_label.draft,
            PrivateKeysTextField::ImportPath => &self.import_path.draft,
            PrivateKeysTextField::ImportPassphrase => self.import_passphrase.as_str(),
            PrivateKeysTextField::ImportPasteText => self.import_paste.as_str(),
            PrivateKeysTextField::ExportPath => &self.export_path.draft,
        }
    }

    /// Caret + selection of an editable field (char indices; masked fields use
    /// bullet coordinates: one bullet per buffer scalar). The multiline paste
    /// area uses the same model, with newlines counted as one scalar.
    #[must_use]
    pub fn field_caret(&self, field: PrivateKeysTextField) -> Caret {
        match field {
            PrivateKeysTextField::ManagerPassphrase => self.passphrase_caret,
            PrivateKeysTextField::Rename => self.rename_caret,
            PrivateKeysTextField::GenerateLabel => self.generate_label.caret,
            PrivateKeysTextField::GenerateComment => self.generate_comment.caret,
            PrivateKeysTextField::GeneratePassphrase => self.generate_passphrase_caret,
            PrivateKeysTextField::GenerateConfirm => self.generate_confirm_caret,
            PrivateKeysTextField::ImportLabel => self.import_label.caret,
            PrivateKeysTextField::ImportPath => self.import_path.caret,
            PrivateKeysTextField::ImportPassphrase => self.import_passphrase_caret,
            PrivateKeysTextField::ImportPasteText => self.import_paste_caret,
            PrivateKeysTextField::ExportPath => self.export_path.caret,
        }
    }

    /// Context-menu capability snapshot for the focused Private Keys field
    /// (task-89; multiline paste migrated in Stage F). Editable fields are the
    /// manager passphrase, rename, generate label/comment/passphrase/confirm,
    /// import label/path/passphrase/pasted-key text and export path. Masked
    /// secret fields (including the multiline pasted-key buffer) report
    /// `masked = true`: Cut / Copy stay disabled and never copy plaintext to
    /// the clipboard; Paste and Select All remain available. Pending Host
    /// calls and read-only layers (result / deploy / remove) report
    /// `editable = false`.
    #[must_use]
    pub fn text_menu_caps(
        &self,
        view: &PrivateKeysView,
    ) -> crate::view::text_context_menu::TextMenuCaps {
        use crate::view::text_context_menu::TextMenuCaps;
        if self.pending.is_some() {
            return TextMenuCaps::default();
        }
        let Some(field) = private_keys_editable_field(view, self) else {
            return TextMenuCaps::default();
        };
        let masked = field.is_secret();
        TextMenuCaps {
            has_selection: self.field_caret(field).has_selection(),
            has_text: !self.draft(field).is_empty(),
            editable: true,
            masked,
            paste_available: false,
        }
    }

    fn plain_parts_mut(
        &mut self,
        field: PrivateKeysTextField,
    ) -> Option<(&mut String, &mut Caret)> {
        Some(match field {
            PrivateKeysTextField::ManagerPassphrase => {
                (&mut self.passphrase.0, &mut self.passphrase_caret)
            }
            PrivateKeysTextField::Rename => (&mut self.rename, &mut self.rename_caret),
            PrivateKeysTextField::GeneratePassphrase => (
                &mut self.generate_passphrase.0,
                &mut self.generate_passphrase_caret,
            ),
            PrivateKeysTextField::GenerateConfirm => (
                &mut self.generate_confirm.0,
                &mut self.generate_confirm_caret,
            ),
            PrivateKeysTextField::ImportPassphrase => (
                &mut self.import_passphrase.0,
                &mut self.import_passphrase_caret,
            ),
            PrivateKeysTextField::ImportPasteText => {
                (&mut self.import_paste.0, &mut self.import_paste_caret)
            }
            _ => return None,
        })
    }

    fn draft_echo_mut(&mut self, field: PrivateKeysTextField) -> Option<&mut DraftEcho> {
        match field {
            PrivateKeysTextField::GenerateLabel => Some(&mut self.generate_label),
            PrivateKeysTextField::GenerateComment => Some(&mut self.generate_comment),
            PrivateKeysTextField::ImportLabel => Some(&mut self.import_label),
            PrivateKeysTextField::ImportPath => Some(&mut self.import_path),
            PrivateKeysTextField::ExportPath => Some(&mut self.export_path),
            _ => None,
        }
    }

    fn draft_echo(&self, field: PrivateKeysTextField) -> Option<&DraftEcho> {
        match field {
            PrivateKeysTextField::GenerateLabel => Some(&self.generate_label),
            PrivateKeysTextField::GenerateComment => Some(&self.generate_comment),
            PrivateKeysTextField::ImportLabel => Some(&self.import_label),
            PrivateKeysTextField::ImportPath => Some(&self.import_path),
            PrivateKeysTextField::ExportPath => Some(&self.export_path),
            _ => None,
        }
    }

    fn note_edit(&mut self) {
        self.inline_error = None;
        self.copy_feedback = false;
    }

    /// Insert typed / pasted text at an editable field's caret (replacing any
    /// selection). Newlines are accepted only by the paste tab's multiline
    /// area; all other fields filter controls (single-line) and use the
    /// shared [`text_edit`] model. Records the awaited Host echo for
    /// non-secret fields. Returns `true` when the draft changed.
    pub fn append_text(&mut self, field: PrivateKeysTextField, text: &str) -> bool {
        let changed = if let Some(echo) = self.draft_echo_mut(field) {
            echo.append_single_line(text)
        } else {
            let filtered = if field.allows_multiline() {
                filter_multiline_input(text)
            } else {
                filter_single_line_input(text)
            };
            if filtered.is_empty() {
                false
            } else if let Some((buffer, caret)) = self.plain_parts_mut(field) {
                text_edit::insert(buffer, caret, &filtered)
            } else {
                false
            }
        };
        if changed {
            self.note_edit();
        }
        changed
    }

    /// Backspace in an editable field: remove the selection, or the character
    /// before the caret. Returns `true` when the draft changed.
    pub fn backspace(&mut self, field: PrivateKeysTextField) -> bool {
        let changed = if let Some(echo) = self.draft_echo_mut(field) {
            echo.backspace()
        } else if let Some((buffer, caret)) = self.plain_parts_mut(field) {
            text_edit::backspace(buffer, caret)
        } else {
            false
        };
        if changed {
            self.note_edit();
        }
        changed
    }

    /// Delete forward in an editable field: remove the selection, or the
    /// character at the caret. Returns `true` when the draft changed.
    pub fn delete_text(&mut self, field: PrivateKeysTextField) -> bool {
        let changed = if let Some(echo) = self.draft_echo_mut(field) {
            echo.delete_forward()
        } else if let Some((buffer, caret)) = self.plain_parts_mut(field) {
            text_edit::delete(buffer, caret)
        } else {
            false
        };
        if changed {
            self.note_edit();
        }
        changed
    }

    /// Move an editable field's caret (Left/Right/Home/End/Up/Down/word jumps
    /// and whole-buffer Ctrl+Home/Ctrl+End); with `extend` (Shift held) the
    /// selection anchor is kept. Local only.
    pub fn move_caret(
        &mut self,
        field: PrivateKeysTextField,
        motion: Motion,
        extend: bool,
    ) -> bool {
        if let Some(echo) = self.draft_echo_mut(field) {
            return text_edit::move_caret(&echo.draft, &mut echo.caret, motion, extend);
        }
        if let Some((buffer, caret)) = self.plain_parts_mut(field) {
            return text_edit::move_caret(buffer, caret, motion, extend);
        }
        false
    }

    /// Select all text in an editable field (Ctrl+A, local only).
    pub fn select_all(&mut self, field: PrivateKeysTextField) -> bool {
        if let Some(echo) = self.draft_echo_mut(field) {
            return text_edit::select_all(&echo.draft, &mut echo.caret);
        }
        if let Some((buffer, caret)) = self.plain_parts_mut(field) {
            return text_edit::select_all(buffer, caret);
        }
        false
    }

    /// Selected text of an editable field for Ctrl+C, if copying is allowed.
    /// Masked fields (all secrets, including the multiline paste area) are a
    /// strict no-op: their clear text is never returned for the clipboard.
    #[must_use]
    pub fn copy_selection(&self, field: PrivateKeysTextField) -> Option<String> {
        if field.is_secret() {
            return None;
        }
        if let Some(echo) = self.draft_echo(field) {
            return echo.caret.selection(&echo.draft).map(str::to_owned);
        }
        match field {
            PrivateKeysTextField::Rename => {
                self.rename_caret.selection(&self.rename).map(str::to_owned)
            }
            _ => None,
        }
    }

    /// Cut an editable field's selection for Ctrl+X: returns the removed text.
    /// Masked fields are a strict no-op so the clipboard never receives a
    /// secret; non-secret drafts record the awaited Host echo.
    pub fn cut_selection(&mut self, field: PrivateKeysTextField) -> Option<String> {
        if field.is_secret() {
            return None;
        }
        let cut = if let Some(echo) = self.draft_echo_mut(field) {
            echo.cut_selection()?
        } else if field == PrivateKeysTextField::Rename {
            text_edit::cut(&mut self.rename, &mut self.rename_caret)?
        } else {
            return None;
        };
        self.note_edit();
        Some(cut)
    }

    /// Open the local rename prompt (no Host call, no optimistic rename).
    pub fn open_rename_prompt(&mut self, view: &PrivateKeysView) -> bool {
        if self.pending.is_some()
            || view.active_layer() != PrivateKeysLayer::Manager
            || !view.has_selection()
        {
            return false;
        }
        self.rename_prompt = true;
        self.rename.clear();
        self.rename_caret = Caret::default();
        self.close_row_menu();
        self.focus = PrivateKeysFocus::RenameInput;
        self.inline_error = None;
        self.copy_feedback = false;
        true
    }

    /// Close the local rename prompt without changing anything.
    pub fn close_rename_prompt(&mut self) {
        self.rename_prompt = false;
        self.rename.clear();
        self.rename_caret = Caret::default();
        self.inline_error = None;
        if self.focus == PrivateKeysFocus::RenameInput
            || self.focus == PrivateKeysFocus::RenameSave
            || self.focus == PrivateKeysFocus::RenameCancel
        {
            self.focus = PrivateKeysFocus::List;
        }
    }

    /// Record the pending call + baselines. Callers validate enablement first.
    fn start_pending(&mut self, pending: PrivateKeysPending, view: &PrivateKeysView, now: Instant) {
        let selected = view.selected_row();
        self.pending = Some(pending);
        self.pending_started = Some(now);
        self.pending_progress = false;
        self.pending_baseline = PrivateKeysPendingBaseline {
            rows_len: view.private_keys_rows.len(),
            selected_index: view.private_keys_selected_index,
            status_kind: view.private_keys_status_kind_text.clone(),
            status_text: view.private_keys_status_text.clone(),
            test_result: view.private_keys_test_result_text.clone(),
            generate_error: view.keys_generate_error_text.clone(),
            import_error: view.keys_import_error_text.clone(),
            export_error: view.keys_export_error_text.clone(),
            deploy_error: view.keys_deploy_error_text.clone(),
            generate_result_visible: view.keys_generate_result_visible,
            generate_visible: view.keys_generate_visible,
            import_visible: view.keys_import_visible,
            export_visible: view.keys_export_visible,
            deploy_visible: view.private_keys_deploy_confirm_visible,
            remove_visible: view.private_keys_remove_confirm_visible,
            selected_key_id: selected.map(|row| row.id.clone()).unwrap_or_default(),
            selected_label: selected.map(|row| row.label.clone()).unwrap_or_default(),
            passphrase_stored: view.private_keys_passphrase_stored,
            generate_label: view.keys_generate_label_text.clone(),
        };
        self.inline_error = None;
        self.copy_feedback = false;
    }

    /// Start `prepare_private_key_context_menu` → `test_private_key_from_menu`.
    pub fn begin_test(&mut self, view: &PrivateKeysView, now: Instant) -> bool {
        if self.pending.is_some()
            || view.active_layer() != PrivateKeysLayer::Manager
            || !view.has_selection()
        {
            return false;
        }
        self.start_pending(PrivateKeysPending::Test, view, now);
        true
    }

    /// Start `prepare_private_key_context_menu` → `export_private_key_from_menu`.
    pub fn begin_export_open(&mut self, view: &PrivateKeysView, now: Instant) -> bool {
        if self.pending.is_some()
            || view.active_layer() != PrivateKeysLayer::Manager
            || !view.has_selection()
        {
            return false;
        }
        self.start_pending(PrivateKeysPending::ExportOpen, view, now);
        true
    }

    /// Start `prepare_private_key_context_menu` → `deploy_private_key_from_menu`.
    pub fn begin_deploy_request(&mut self, view: &PrivateKeysView, now: Instant) -> bool {
        if self.pending.is_some()
            || view.active_layer() != PrivateKeysLayer::Manager
            || !view.has_selection()
        {
            return false;
        }
        self.start_pending(PrivateKeysPending::DeployRequest, view, now);
        true
    }

    /// Start `prepare_private_key_context_menu` → `remove_private_key_from_menu`.
    pub fn begin_remove_request(&mut self, view: &PrivateKeysView, now: Instant) -> bool {
        if self.pending.is_some()
            || view.active_layer() != PrivateKeysLayer::Manager
            || !view.has_selection()
        {
            return false;
        }
        self.start_pending(PrivateKeysPending::RemoveRequest, view, now);
        true
    }

    /// Start `confirm_private_key_remove`. Requires the Host-projected red
    /// confirmation and a real selection.
    pub fn begin_remove_confirm(&mut self, view: &PrivateKeysView, now: Instant) -> bool {
        if self.pending.is_some()
            || view.active_layer() != PrivateKeysLayer::RemoveConfirm
            || !view.private_keys_remove_confirm_visible
            || !view.has_selection()
        {
            return false;
        }
        self.start_pending(PrivateKeysPending::RemoveConfirm, view, now);
        true
    }

    /// Start `generate_private_key_from_form`. Requires the Generate form.
    pub fn begin_generate(&mut self, view: &PrivateKeysView, now: Instant) -> bool {
        if !private_keys_generate_submit_enabled(view, self.pending.is_some()) {
            return false;
        }
        self.start_pending(PrivateKeysPending::Generate, view, now);
        true
    }

    /// Start `import_private_key_from_dialog`.
    pub fn begin_import(&mut self, view: &PrivateKeysView, now: Instant) -> bool {
        if !private_keys_import_submit_enabled(view, self) {
            return false;
        }
        self.start_pending(PrivateKeysPending::Import, view, now);
        true
    }

    /// Start `export_private_key_to_path`.
    pub fn begin_export(&mut self, view: &PrivateKeysView, now: Instant) -> bool {
        if !private_keys_export_submit_enabled(view, self.pending.is_some()) {
            return false;
        }
        self.start_pending(PrivateKeysPending::Export, view, now);
        true
    }

    /// Start `confirm_private_key_deploy`.
    pub fn begin_deploy_confirm(&mut self, view: &PrivateKeysView, now: Instant) -> bool {
        if !private_keys_deploy_submit_enabled(view, self.pending.is_some()) {
            return false;
        }
        self.start_pending(PrivateKeysPending::DeployConfirm, view, now);
        true
    }

    /// Start `rename_selected_private_key` from the local prompt.
    pub fn begin_rename(&mut self, view: &PrivateKeysView, now: Instant) -> bool {
        if !private_keys_rename_can_submit(view, self) {
            return false;
        }
        self.start_pending(PrivateKeysPending::Rename, view, now);
        true
    }

    /// Start `save_selected_private_key_passphrase`.
    pub fn begin_save_passphrase(&mut self, view: &PrivateKeysView, now: Instant) -> bool {
        if !private_keys_save_passphrase_enabled(view, self) {
            return false;
        }
        self.start_pending(PrivateKeysPending::SavePassphrase, view, now);
        true
    }

    /// Start `forget_selected_private_key_passphrase`.
    pub fn begin_forget_passphrase(&mut self, view: &PrivateKeysView, now: Instant) -> bool {
        if !private_keys_forget_passphrase_enabled(view, self.pending.is_some()) {
            return false;
        }
        self.start_pending(PrivateKeysPending::ForgetPassphrase, view, now);
        true
    }

    /// Resolve the in-flight call from the Host projection only.
    fn resolve_pending_from_view(&mut self, view: &PrivateKeysView) {
        let Some(pending) = self.pending else {
            return;
        };
        let status_changed = view.private_keys_status_kind_text
            != self.pending_baseline.status_kind
            || view.private_keys_status_text != self.pending_baseline.status_text;
        let status_kind = view.private_keys_status_kind_text.as_str();
        let status_display = private_keys_status_display(view);
        // A repeated Test can finish with an identical status kind + result
        // text; the prepare call's `private-key-selected` projection is the
        // observable middle step proving this attempt ran.
        let saw_prepare = pending == PrivateKeysPending::Test
            && status_changed
            && status_kind == "private-key-selected";
        let progress = self.pending_progress || saw_prepare;
        if saw_prepare {
            self.pending_progress = true;
        }
        let baseline = &self.pending_baseline;

        let mut resolved = false;
        let mut error: Option<String> = None;
        let mut success = false;
        match pending {
            PrivateKeysPending::Test => {
                if (status_changed || progress) && status_kind == "private-key-test-failed" {
                    resolved = true;
                    error = Some(status_display);
                } else if (status_changed || progress) && status_kind == "private-key-test-passed" {
                    resolved = true;
                    success = true;
                }
            }
            PrivateKeysPending::ExportOpen => {
                if view.keys_export_visible {
                    resolved = true;
                    success = true;
                } else if status_changed
                    && matches!(
                        status_kind,
                        "private-key-export-requires-selection" | "private-key-export-failed"
                    )
                {
                    resolved = true;
                    error = Some(status_display);
                }
            }
            PrivateKeysPending::DeployRequest => {
                if view.private_keys_deploy_confirm_visible {
                    resolved = true;
                    success = true;
                } else if status_changed
                    && status_kind.starts_with("private-key-deploy-")
                    && !matches!(
                        status_kind,
                        "private-key-deploy-ready" | "private-key-deploy-target"
                    )
                {
                    resolved = true;
                    error = Some(status_display);
                }
            }
            PrivateKeysPending::RemoveRequest => {
                if view.private_keys_remove_confirm_visible {
                    resolved = true;
                    success = true;
                } else if status_changed
                    && matches!(
                        status_kind,
                        "private-key-remove-failed" | "private-key-remove-requires-selection"
                    )
                {
                    resolved = true;
                    error = Some(status_display);
                }
            }
            PrivateKeysPending::RemoveConfirm => {
                if !view.private_keys_remove_confirm_visible
                    || view.private_keys_rows.len() < baseline.rows_len
                {
                    resolved = true;
                    success = view.private_keys_rows.len() < baseline.rows_len;
                    if status_changed && status_kind == "private-key-remove-failed" {
                        error = Some(status_display);
                    }
                } else if status_changed && status_kind == "private-key-remove-failed" {
                    resolved = true;
                    error = Some(status_display);
                }
            }
            PrivateKeysPending::Generate => {
                if view.keys_generate_result_visible && !baseline.generate_result_visible {
                    resolved = true;
                    success = true;
                } else if view.keys_generate_error_text != baseline.generate_error
                    && !view.keys_generate_error_text.trim().is_empty()
                {
                    resolved = true;
                    error = Some(view.keys_generate_error_text.clone());
                } else if !view.keys_generate_visible && baseline.generate_visible {
                    resolved = true;
                }
            }
            PrivateKeysPending::Import => {
                if !view.keys_import_visible && baseline.import_visible {
                    resolved = true;
                    success = true;
                } else if view.keys_import_error_text != baseline.import_error
                    && !view.keys_import_error_text.trim().is_empty()
                {
                    resolved = true;
                    error = Some(view.keys_import_error_text.clone());
                }
            }
            PrivateKeysPending::Export => {
                if !view.keys_export_visible && baseline.export_visible {
                    resolved = true;
                    success = true;
                } else if view.keys_export_error_text != baseline.export_error
                    && !view.keys_export_error_text.trim().is_empty()
                {
                    resolved = true;
                    error = Some(view.keys_export_error_text.clone());
                }
            }
            PrivateKeysPending::DeployConfirm => {
                if !view.private_keys_deploy_confirm_visible && baseline.deploy_visible {
                    resolved = true;
                    if status_changed
                        && status_kind.starts_with("private-key-deploy-")
                        && !matches!(
                            status_kind,
                            "private-key-deploy-ready"
                                | "private-key-deploy-target"
                                | "private-key-deployed"
                        )
                    {
                        error = Some(status_display);
                    } else {
                        success = true;
                    }
                } else if view.keys_deploy_error_text != baseline.deploy_error
                    && !view.keys_deploy_error_text.trim().is_empty()
                {
                    resolved = true;
                    error = Some(view.keys_deploy_error_text.clone());
                }
            }
            PrivateKeysPending::Rename => {
                let row = view
                    .private_keys_rows
                    .iter()
                    .find(|row| row.id == baseline.selected_key_id)
                    .or_else(|| view.selected_row());
                if let Some(row) = row {
                    if row.label != baseline.selected_label {
                        resolved = true;
                        success = true;
                    }
                }
                if !resolved && status_changed && status_kind == "private-key-renamed" {
                    resolved = true;
                    success = true;
                }
                if !resolved && status_changed && status_kind == "private-key-rename-failed" {
                    resolved = true;
                    error = Some(status_display);
                }
            }
            PrivateKeysPending::SavePassphrase => {
                if view.private_keys_passphrase_stored && !baseline.passphrase_stored {
                    resolved = true;
                    success = true;
                } else if status_changed && status_kind == "private-key-passphrase-saved" {
                    resolved = true;
                    success = true;
                } else if status_changed && status_kind == "private-key-passphrase-save-failed" {
                    resolved = true;
                    error = Some(status_display);
                }
            }
            PrivateKeysPending::ForgetPassphrase => {
                if !view.private_keys_passphrase_stored && baseline.passphrase_stored {
                    resolved = true;
                    success = true;
                } else if status_changed && status_kind == "private-key-passphrase-forgotten" {
                    resolved = true;
                    success = true;
                } else if status_changed && status_kind == "private-key-passphrase-forget-failed" {
                    resolved = true;
                    error = Some(status_display);
                }
            }
        }
        if !resolved {
            return;
        }
        self.pending = None;
        self.pending_started = None;
        self.pending_progress = false;
        if let Some(error) = error {
            self.inline_error = Some(error);
        } else if success {
            self.inline_error = None;
        }
        match pending {
            PrivateKeysPending::Test => {}
            PrivateKeysPending::ExportOpen => {}
            PrivateKeysPending::DeployRequest => {}
            PrivateKeysPending::RemoveRequest => {}
            PrivateKeysPending::RemoveConfirm => {
                if success {
                    self.passphrase = RedactedText::default();
                    self.passphrase_caret = Caret::default();
                }
            }
            PrivateKeysPending::Generate => {
                if success {
                    // Host clears its passphrase + confirmation on success; the
                    // local write-only buffers must be cleared as well.
                    self.generate_passphrase = RedactedText::default();
                    self.generate_passphrase_caret = Caret::default();
                    self.generate_confirm = RedactedText::default();
                    self.generate_confirm_caret = Caret::default();
                    self.focus = PrivateKeysFocus::GenCopy;
                    self.copy_feedback = false;
                }
            }
            PrivateKeysPending::Import => {
                if success {
                    self.import_passphrase = RedactedText::default();
                    self.import_passphrase_caret = Caret::default();
                    self.import_paste = RedactedText::default();
                    self.import_paste_caret = Caret::default();
                }
            }
            PrivateKeysPending::Export => {}
            PrivateKeysPending::DeployConfirm => {}
            PrivateKeysPending::Rename => {
                if success {
                    self.rename_prompt = false;
                    self.rename.clear();
                    self.rename_caret = Caret::default();
                    self.focus = PrivateKeysFocus::List;
                }
            }
            PrivateKeysPending::SavePassphrase => {
                if success {
                    self.passphrase = RedactedText::default();
                    self.passphrase_caret = Caret::default();
                }
            }
            PrivateKeysPending::ForgetPassphrase => {
                if success {
                    self.passphrase = RedactedText::default();
                    self.passphrase_caret = Caret::default();
                }
            }
        }
    }

    /// Resolve an in-flight call from the worker's failure status text
    /// (`"<method>: <detail>"`). Other status sentences are ignored. Unknown
    /// details pass through raw behind a localized prefix.
    pub fn observe_status(&mut self, status_text: &str) {
        if let Some(pending) = self.pending {
            let Some(detail) = pending.status_detail(status_text) else {
                return;
            };
            self.pending = None;
            self.pending_started = None;
            self.pending_progress = false;
            self.inline_error = Some(pending.error_message(detail));
            return;
        }
        // No local pending call: surface a worker failure for any known
        // Private Keys method so errors are never silently lost.
        if self.rendered_open {
            if let Some((method, detail)) = private_keys_error_from_status(status_text) {
                self.inline_error = Some(if i18n::is_english() {
                    format!("Host action failed ({method}): {detail}")
                } else {
                    format!("宿主操作失败（{method}）：{detail}")
                });
            }
        }
    }

    /// Drop an in-flight call that has not resolved within
    /// [`PRIVATE_KEYS_TIMEOUT`]; the active layer stays open with an inline
    /// failure and nothing is assumed changed.
    pub fn observe_timeout(&mut self, now: Instant) {
        let Some(pending) = self.pending else {
            return;
        };
        let expired = self
            .pending_started
            .is_some_and(|started| now.saturating_duration_since(started) >= PRIVATE_KEYS_TIMEOUT);
        if expired {
            self.pending = None;
            self.pending_started = None;
            self.pending_progress = false;
            self.inline_error = Some(pending.timeout_message().to_owned());
        }
    }
}

// ---------------------------------------------------------------------------
// Keyboard router (pure)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrivateKeysKeyMods {
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    pub platform: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrivateKeysKeyIntent {
    /// Swallow the key, do nothing.
    Ignore,
    /// Esc while the row context menu is open: close only the menu.
    DismissRowMenu,
    /// Esc in the manager: `close_private_keys_manager`.
    CloseManager,
    /// Esc / cancel in the remove layer: `cancel_private_key_remove`.
    CancelRemove,
    /// Esc / cancel in a Host sub-dialog or the local rename prompt.
    CancelDialog,
    /// Enter in a non-destructive form when enablement allows; the apply
    /// handler dispatches per layer (`generate_private_key_from_form`,
    /// `import_private_key_from_dialog`, `export_private_key_to_path`,
    /// `rename_selected_private_key`).
    Submit,
    /// Enter / Space on the focused button / chip / toggle.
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
    /// Ctrl+C: copy the focused field's selection (non-secret fields only).
    Copy,
    /// Ctrl+X: cut the focused field's selection (non-secret fields only).
    Cut,
    /// Move the caret in the focused editable field (`extend` = Shift held).
    MoveCaret(Motion, bool),
    FocusNext,
    FocusPrev,
    /// Move the Host selection by `delta` rows (Up = -1, Down = +1).
    MoveSelection(isize),
    /// Cycle the Generate algorithm by `delta`.
    CycleAlgorithm(i32),
    /// Switch the Import tab (`0` file / `1` paste).
    SelectImportTab(i32),
    /// Cycle the Deploy target by `delta`.
    CycleDeployTarget(i32),
}

/// Pure key router: maps a keydown plus the current view / local state to one
/// intent. Every key in every Private Keys layer yields an intent (never
/// leaks); pending calls and the remove layer deliberately produce only safe
/// intents (no confirm on Enter / Space / Tab / characters).
#[must_use]
pub fn private_keys_key_intent(
    view: &PrivateKeysView,
    state: &PrivateKeysState,
    key: &str,
    key_char: Option<&str>,
    prefer_character_input: bool,
    mods: PrivateKeysKeyMods,
) -> PrivateKeysKeyIntent {
    if state.pending.is_some() {
        return PrivateKeysKeyIntent::Ignore;
    }
    // Row context menu: only Esc dismisses it; it owns the keyboard while open
    // so no key leaks to the manager behind it.
    if state.row_menu.is_some() {
        return if key.eq_ignore_ascii_case("escape") || key.eq_ignore_ascii_case("esc") {
            PrivateKeysKeyIntent::DismissRowMenu
        } else {
            PrivateKeysKeyIntent::Ignore
        };
    }
    let layer = private_keys_layer(view, state);
    if layer == PrivateKeysLayer::Hidden {
        return PrivateKeysKeyIntent::Ignore;
    }
    let editable_field = private_keys_editable_field(view, state);
    let editable = editable_field.is_some();
    let multiline = editable_field.is_some_and(PrivateKeysTextField::allows_multiline);
    // Dead keys / compose starts follow the other GPUI modals: only AltGr
    // (Ctrl+Alt) appends its produced character; compose starts are swallowed.
    if let Some(text) =
        quick_connect_prefer_text(prefer_character_input, mods.control, mods.alt, key_char)
    {
        return match (editable, text) {
            (true, Some(text)) => PrivateKeysKeyIntent::AppendText(text.to_owned()),
            _ => PrivateKeysKeyIntent::Ignore,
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
                return PrivateKeysKeyIntent::Paste;
            }
            if letter('a') {
                return PrivateKeysKeyIntent::SelectAll;
            }
            if letter('c') {
                return PrivateKeysKeyIntent::Copy;
            }
            if letter('x') {
                return PrivateKeysKeyIntent::Cut;
            }
            // Ctrl+arrows / Ctrl+Home / Ctrl+End: word / edge jumps; with Shift
            // they extend the selection.
            let motion = match key {
                "left" | "arrowleft" | "arrow_left" => Some(Motion::WordLeft),
                "right" | "arrowright" | "arrow_right" => Some(Motion::WordRight),
                "home" => Some(if multiline {
                    Motion::DocHome
                } else {
                    Motion::Home
                }),
                "end" => Some(if multiline {
                    Motion::DocEnd
                } else {
                    Motion::End
                }),
                _ => None,
            };
            if let Some(motion) = motion {
                return PrivateKeysKeyIntent::MoveCaret(motion, mods.shift);
            }
        }
        return PrivateKeysKeyIntent::Ignore;
    }
    let key_raw = key;
    let key_norm = key.to_ascii_lowercase();
    let key = key_norm.as_str();
    let char_fallback = |text: Option<&str>, key_raw: &str| -> PrivateKeysKeyIntent {
        if let Some(text) = text.filter(|text| !text.is_empty()) {
            PrivateKeysKeyIntent::AppendText(text.to_owned())
        } else if key_raw.chars().count() == 1 {
            PrivateKeysKeyIntent::AppendText(key_raw.to_owned())
        } else {
            PrivateKeysKeyIntent::Ignore
        }
    };
    let tab_intent = |mods: PrivateKeysKeyMods| {
        if mods.shift {
            PrivateKeysKeyIntent::FocusPrev
        } else {
            PrivateKeysKeyIntent::FocusNext
        }
    };
    // Text editing inside the focused editable field is uniform across every
    // layer that has one; non-editable focus targets (algorithm / deploy chips,
    // tabs, buttons, chips) fall through to the layer match below so their
    // Left / Right / Up / Down navigation is unchanged. Only the multiline
    // pasted-key area consumes Up / Down as caret motion.
    if editable {
        match key {
            "left" | "arrowleft" | "arrow_left" => {
                return PrivateKeysKeyIntent::MoveCaret(Motion::Left, mods.shift)
            }
            "right" | "arrowright" | "arrow_right" => {
                return PrivateKeysKeyIntent::MoveCaret(Motion::Right, mods.shift)
            }
            "home" => return PrivateKeysKeyIntent::MoveCaret(Motion::Home, mods.shift),
            "end" => return PrivateKeysKeyIntent::MoveCaret(Motion::End, mods.shift),
            "delete" | "del" => return PrivateKeysKeyIntent::Delete,
            "up" | "arrowup" | "arrow_up" if multiline => {
                return PrivateKeysKeyIntent::MoveCaret(Motion::Up, mods.shift)
            }
            "down" | "arrowdown" | "arrow_down" if multiline => {
                return PrivateKeysKeyIntent::MoveCaret(Motion::Down, mods.shift)
            }
            _ => {}
        }
    }
    match layer {
        PrivateKeysLayer::Hidden => PrivateKeysKeyIntent::Ignore,
        PrivateKeysLayer::RemoveConfirm => match key {
            // Enter / Space / Tab / printable keys do nothing here: only the
            // red `移除` mouse click reaches `confirm_private_key_remove`.
            "escape" | "esc" => PrivateKeysKeyIntent::CancelRemove,
            _ => PrivateKeysKeyIntent::Ignore,
        },
        PrivateKeysLayer::Rename => match key {
            "escape" | "esc" => PrivateKeysKeyIntent::CancelDialog,
            "tab" => tab_intent(mods),
            "backspace" | "bs" if editable => PrivateKeysKeyIntent::Backspace,
            "space" if editable => PrivateKeysKeyIntent::AppendText(" ".to_owned()),
            "enter" | "return" => {
                if state.focus == PrivateKeysFocus::RenameCancel {
                    PrivateKeysKeyIntent::ActivateFocus
                } else if !state.rename.trim().is_empty() {
                    PrivateKeysKeyIntent::ActivateFocus
                } else {
                    PrivateKeysKeyIntent::Ignore
                }
            }
            "space" => PrivateKeysKeyIntent::ActivateFocus,
            _ => {
                if editable {
                    char_fallback(key_char, key_raw)
                } else {
                    PrivateKeysKeyIntent::Ignore
                }
            }
        },
        PrivateKeysLayer::Generate => match key {
            "escape" | "esc" => PrivateKeysKeyIntent::CancelDialog,
            "tab" => tab_intent(mods),
            "backspace" | "bs" if editable => PrivateKeysKeyIntent::Backspace,
            "space" if editable => PrivateKeysKeyIntent::AppendText(" ".to_owned()),
            "enter" | "return" => match state.focus {
                PrivateKeysFocus::GenAlgorithm => PrivateKeysKeyIntent::CycleAlgorithm(1),
                PrivateKeysFocus::GenSubmit | PrivateKeysFocus::GenCancel => {
                    PrivateKeysKeyIntent::ActivateFocus
                }
                _ if editable => {
                    if private_keys_generate_submit_enabled(view, false) {
                        PrivateKeysKeyIntent::Submit
                    } else {
                        PrivateKeysKeyIntent::Ignore
                    }
                }
                _ => PrivateKeysKeyIntent::Ignore,
            },
            "space" => match state.focus {
                PrivateKeysFocus::GenAlgorithm => PrivateKeysKeyIntent::CycleAlgorithm(1),
                PrivateKeysFocus::GenSubmit | PrivateKeysFocus::GenCancel => {
                    PrivateKeysKeyIntent::ActivateFocus
                }
                _ => PrivateKeysKeyIntent::Ignore,
            },
            "left" | "arrowleft" | "arrow_left" | "up" | "arrowup" | "arrow_up"
                if state.focus == PrivateKeysFocus::GenAlgorithm =>
            {
                PrivateKeysKeyIntent::CycleAlgorithm(-1)
            }
            "right" | "arrowright" | "arrow_right" | "down" | "arrowdown" | "arrow_down"
                if state.focus == PrivateKeysFocus::GenAlgorithm =>
            {
                PrivateKeysKeyIntent::CycleAlgorithm(1)
            }
            _ => {
                if editable {
                    char_fallback(key_char, key_raw)
                } else {
                    PrivateKeysKeyIntent::Ignore
                }
            }
        },
        PrivateKeysLayer::GenerateResult => match key {
            "escape" | "esc" => PrivateKeysKeyIntent::CancelDialog,
            "tab" => tab_intent(mods),
            "enter" | "return" | "space" => PrivateKeysKeyIntent::ActivateFocus,
            _ => PrivateKeysKeyIntent::Ignore,
        },
        PrivateKeysLayer::Import => match key {
            "escape" | "esc" => PrivateKeysKeyIntent::CancelDialog,
            "tab" => tab_intent(mods),
            "backspace" | "bs" if editable => PrivateKeysKeyIntent::Backspace,
            "space" if editable => PrivateKeysKeyIntent::AppendText(" ".to_owned()),
            "left" | "arrowleft" | "arrow_left"
                if matches!(
                    state.focus,
                    PrivateKeysFocus::ImportFileTab | PrivateKeysFocus::ImportPasteTab
                ) =>
            {
                PrivateKeysKeyIntent::SelectImportTab(0)
            }
            "right" | "arrowright" | "arrow_right"
                if matches!(
                    state.focus,
                    PrivateKeysFocus::ImportFileTab | PrivateKeysFocus::ImportPasteTab
                ) =>
            {
                PrivateKeysKeyIntent::SelectImportTab(1)
            }
            "enter" | "return" => match state.focus {
                PrivateKeysFocus::ImportFileTab
                | PrivateKeysFocus::ImportPasteTab
                | PrivateKeysFocus::ImportRemember
                | PrivateKeysFocus::ImportSubmit
                | PrivateKeysFocus::ImportCancel => PrivateKeysKeyIntent::ActivateFocus,
                // The paste area is multiline: Enter inserts a newline.
                PrivateKeysFocus::ImportPasteText => {
                    PrivateKeysKeyIntent::AppendText("\n".to_owned())
                }
                _ if editable => {
                    if private_keys_import_submit_enabled(view, state) {
                        PrivateKeysKeyIntent::Submit
                    } else {
                        PrivateKeysKeyIntent::Ignore
                    }
                }
                _ => PrivateKeysKeyIntent::Ignore,
            },
            "space" => match state.focus {
                PrivateKeysFocus::ImportFileTab
                | PrivateKeysFocus::ImportPasteTab
                | PrivateKeysFocus::ImportRemember
                | PrivateKeysFocus::ImportSubmit
                | PrivateKeysFocus::ImportCancel => PrivateKeysKeyIntent::ActivateFocus,
                _ => PrivateKeysKeyIntent::Ignore,
            },
            _ => {
                if editable {
                    char_fallback(key_char, key_raw)
                } else {
                    PrivateKeysKeyIntent::Ignore
                }
            }
        },
        PrivateKeysLayer::Export => match key {
            "escape" | "esc" => PrivateKeysKeyIntent::CancelDialog,
            "tab" => tab_intent(mods),
            "backspace" | "bs" if editable => PrivateKeysKeyIntent::Backspace,
            "space" if editable => PrivateKeysKeyIntent::AppendText(" ".to_owned()),
            "enter" | "return" => match state.focus {
                PrivateKeysFocus::ExportSubmit | PrivateKeysFocus::ExportCancel => {
                    PrivateKeysKeyIntent::ActivateFocus
                }
                PrivateKeysFocus::ExportPath => {
                    if private_keys_export_submit_enabled(view, false) {
                        PrivateKeysKeyIntent::Submit
                    } else {
                        PrivateKeysKeyIntent::Ignore
                    }
                }
                _ => PrivateKeysKeyIntent::Ignore,
            },
            "space" => match state.focus {
                PrivateKeysFocus::ExportSubmit | PrivateKeysFocus::ExportCancel => {
                    PrivateKeysKeyIntent::ActivateFocus
                }
                _ => PrivateKeysKeyIntent::Ignore,
            },
            _ => {
                if editable {
                    char_fallback(key_char, key_raw)
                } else {
                    PrivateKeysKeyIntent::Ignore
                }
            }
        },
        PrivateKeysLayer::DeployConfirm => match key {
            "escape" | "esc" => PrivateKeysKeyIntent::CancelDialog,
            "tab" => tab_intent(mods),
            "left" | "arrowleft" | "arrow_left" | "up" | "arrowup" | "arrow_up"
                if state.focus == PrivateKeysFocus::DeployTarget =>
            {
                PrivateKeysKeyIntent::CycleDeployTarget(-1)
            }
            "right" | "arrowright" | "arrow_right" | "down" | "arrowdown" | "arrow_down"
                if state.focus == PrivateKeysFocus::DeployTarget =>
            {
                PrivateKeysKeyIntent::CycleDeployTarget(1)
            }
            "enter" | "return" | "space" => match state.focus {
                PrivateKeysFocus::DeployTarget => PrivateKeysKeyIntent::CycleDeployTarget(1),
                PrivateKeysFocus::DeploySubmit | PrivateKeysFocus::DeployCancel => {
                    PrivateKeysKeyIntent::ActivateFocus
                }
                _ => PrivateKeysKeyIntent::Ignore,
            },
            _ => PrivateKeysKeyIntent::Ignore,
        },
        PrivateKeysLayer::Manager => match key {
            "escape" | "esc" => PrivateKeysKeyIntent::CloseManager,
            "tab" => tab_intent(mods),
            "down" | "arrowdown" | "arrow_down" => {
                if state.focus == PrivateKeysFocus::PassphraseInput {
                    PrivateKeysKeyIntent::Ignore
                } else {
                    PrivateKeysKeyIntent::MoveSelection(1)
                }
            }
            "up" | "arrowup" | "arrow_up" => {
                if state.focus == PrivateKeysFocus::PassphraseInput {
                    PrivateKeysKeyIntent::Ignore
                } else {
                    PrivateKeysKeyIntent::MoveSelection(-1)
                }
            }
            "backspace" | "bs" if editable => PrivateKeysKeyIntent::Backspace,
            "space" if editable => PrivateKeysKeyIntent::AppendText(" ".to_owned()),
            "enter" | "return" => {
                if state.focus == PrivateKeysFocus::PassphraseInput {
                    if private_keys_save_passphrase_enabled(view, state) {
                        PrivateKeysKeyIntent::ActivateFocus
                    } else {
                        PrivateKeysKeyIntent::Ignore
                    }
                } else if state.focus.toolbar_button().is_some()
                    || matches!(
                        state.focus,
                        PrivateKeysFocus::SavePassphrase | PrivateKeysFocus::ForgetPassphrase
                    )
                {
                    PrivateKeysKeyIntent::ActivateFocus
                } else {
                    PrivateKeysKeyIntent::Ignore
                }
            }
            "space" => {
                if state.focus.toolbar_button().is_some()
                    || matches!(
                        state.focus,
                        PrivateKeysFocus::SavePassphrase | PrivateKeysFocus::ForgetPassphrase
                    )
                {
                    PrivateKeysKeyIntent::ActivateFocus
                } else {
                    PrivateKeysKeyIntent::Ignore
                }
            }
            _ => {
                if editable {
                    char_fallback(key_char, key_raw)
                } else {
                    PrivateKeysKeyIntent::Ignore
                }
            }
        },
    }
}

/// Next Host selection for a `delta` move over the projected rows (wrapping).
/// `None` when no rows exist.
#[must_use]
pub fn private_keys_next_selection(view: &PrivateKeysView, delta: isize) -> Option<i32> {
    let len = view.private_keys_rows.len();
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

/// Cycle the Generate algorithm index by `delta` across the Host-projected
/// options (wrapping). `None` when the Host projects no options.
#[must_use]
pub fn private_keys_next_algorithm(view: &PrivateKeysView, delta: i32) -> Option<i32> {
    let len = view.keys_generate_algorithm_options.len() as i32;
    if len == 0 {
        return None;
    }
    let current = view.normalized_algorithm_index().unwrap_or(0);
    Some((current + delta).rem_euclid(len))
}

/// Cycle the Deploy target index by `delta` across the Host-projected targets
/// (wrapping). `None` when the Host projects no targets.
#[must_use]
pub fn private_keys_next_deploy_target(view: &PrivateKeysView, delta: i32) -> Option<i32> {
    let len = view.keys_deploy_target_options.len() as i32;
    if len == 0 {
        return None;
    }
    let current = view.normalized_deploy_target_index().unwrap_or(0);
    Some((current + delta).rem_euclid(len))
}

// ---------------------------------------------------------------------------
// Visual helpers (v2 Theme; same idiom as the other GPUI modal cards)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PrivateKeysButtonKind {
    Primary,
    Secondary,
    Critical,
}

fn pk_close_button(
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
fn pk_button(
    id: &'static str,
    label: SharedString,
    kind: PrivateKeysButtonKind,
    enabled: bool,
    focused: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let tone = match kind {
        PrivateKeysButtonKind::Primary => settings_style::FormButtonTone::Primary,
        PrivateKeysButtonKind::Secondary => settings_style::FormButtonTone::Secondary,
        PrivateKeysButtonKind::Critical => settings_style::FormButtonTone::Danger,
    };
    let button = settings_style::form_button(
        SharedString::from(id),
        label.clone(),
        label.clone(),
        tone,
        focused,
        enabled,
        theme,
        cx,
        on_click,
    );
    accessibility::with_tooltip(button, label, theme)
}

/// Square 28 px icon-only toolbar button with the same v2 styling, disabled
/// semantics and delayed tooltip as [`pk_button`].
#[allow(clippy::too_many_arguments)]
fn pk_icon_button(
    id: &'static str,
    icon_name: &'static str,
    label: &'static str,
    kind: PrivateKeysButtonKind,
    enabled: bool,
    focused: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let (bg, fg, border) = match kind {
        PrivateKeysButtonKind::Primary => (
            theme.accent,
            theme.accent_text,
            if focused {
                theme.focus_ring
            } else {
                theme.accent
            },
        ),
        PrivateKeysButtonKind::Secondary => (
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
        PrivateKeysButtonKind::Critical => (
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
                PrivateKeysButtonKind::Primary => style.bg(theme.accent_hover),
                PrivateKeysButtonKind::Secondary => style.bg(theme.control_hover_bg),
                PrivateKeysButtonKind::Critical => style.opacity(0.9),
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
    accessibility::with_tooltip(button, SharedString::from(label), theme)
}

/// Visual body of one row-menu entry. It carries no role / a11y node, hover
/// style, cursor or listeners, so the non-interactive fade-out ghost can
/// reuse it without becoming hit-testable.
fn pk_menu_item_visual(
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

fn pk_menu_item(
    id: &'static str,
    label: &'static str,
    danger: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    pk_menu_item_visual(id, label, danger, theme)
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

#[allow(clippy::too_many_arguments)]
fn pk_chip(
    id: SharedString,
    label: SharedString,
    selected: bool,
    focused: bool,
    enabled: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let mut chip = div()
        .id(id)
        // E4c: selectable chip -> ListItem (UIA SelectionItem).
        .role(Role::ListItem)
        .aria_label(label.clone())
        .aria_selected(selected)
        .h(px(settings_style::FORM_CONTROL_H))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .px(px(10.0))
        .rounded(px(settings_style::FORM_RADIUS))
        .border_1()
        .text_size(px(13.0))
        .when(selected, |el| el.font_weight(FontWeight::SEMIBOLD))
        .bg(if selected {
            theme.accent_soft
        } else if focused {
            theme.control_hover_bg
        } else {
            theme.control_bg
        })
        .text_color(if selected {
            theme.text_primary
        } else {
            theme.text_secondary
        })
        .border_color(if focused {
            theme.focus_ring
        } else if selected {
            theme.accent
        } else {
            theme.border
        });
    if enabled {
        chip = chip
            .cursor_pointer()
            .hover(move |style| {
                style
                    .bg(theme.control_hover_bg)
                    .text_color(theme.text_primary)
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
        chip = chip.opacity(0.5).cursor_not_allowed();
    }
    chip.child(label)
}

fn pk_error_line(text: &str, theme: &Theme) -> Div {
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

/// Host and pending-status error strings can both carry the same prefix
/// ("Import failed: import failed: …" / "Importing the private key failed:
/// import failed: …"). The error block shows one sentence, so collapse a
/// doubled prefix for display without changing the Host status contract.
fn tidy_private_keys_error(text: &str) -> String {
    let trimmed = text.trim();
    let lower = trimmed.to_ascii_lowercase();
    for prefix in [
        "import failed: import failed:",
        "importing the private key failed: import failed:",
        "importing the private key failed:",
    ] {
        if lower.starts_with(prefix) {
            let detail = trimmed[prefix.len()..].trim();
            return if detail.is_empty() {
                "Import failed".to_owned()
            } else {
                format!("Import failed: {detail}")
            };
        }
    }
    for prefix in [
        "导入失败：导入失败：",
        "导入私钥失败：导入失败：",
        "导入私钥失败：",
        "导入失败：",
    ] {
        if let Some(detail) = trimmed.strip_prefix(prefix) {
            let detail = detail.trim();
            let detail = strip_import_failed_prefix(detail);
            return if detail.is_empty() {
                "导入失败".to_owned()
            } else {
                format!("导入失败：{detail}")
            };
        }
    }
    trimmed.to_owned()
}

/// Localize the fixed import-failure prefix before the dedupe pass when the
/// Host projects only the English sentence (no localized status kind). The
/// raw parser/passphrase detail after the prefix stays verbatim.
fn private_keys_import_error_display(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() || i18n::is_english() {
        return trimmed.to_owned();
    }
    let lower = trimmed.to_ascii_lowercase();
    for prefix in [
        "import failed: import failed:",
        "importing the private key failed: import failed:",
        "importing the private key failed:",
        "import failed:",
    ] {
        if lower.starts_with(prefix) {
            let detail = trimmed[prefix.len()..].trim();
            return if detail.is_empty() {
                "导入失败".to_owned()
            } else {
                format!("导入失败：{detail}")
            };
        }
    }
    trimmed.to_owned()
}

fn strip_import_failed_prefix(text: &str) -> &str {
    let lower = text.to_ascii_lowercase();
    for prefix in [
        "import failed:",
        "importing the private key failed:",
        "importing failed:",
    ] {
        if lower.starts_with(prefix) {
            return text[prefix.len()..].trim();
        }
    }
    text.trim()
}

fn pk_hint(text: impl Into<SharedString>, theme: &Theme) -> Div {
    div()
        .w_full()
        .min_w_0()
        .whitespace_normal()
        .flex_none()
        .text_xs()
        .text_color(theme.text_muted)
        .child(text.into())
}

/// Non-layout row focus frame: the 1 px `focus_ring` overlays the shared row
/// so focusing never shifts its padding or width.
fn pk_focus_frame(focused: bool, theme: &Theme, content: impl IntoElement) -> Div {
    // The field/trigger draws its own 1px focus ring; use only a soft row wash
    // here so one item never shows two nested boxes.
    div()
        .relative()
        .w_full()
        .flex_none()
        .when(focused, |el| el.bg(theme.accent.opacity(0.06)))
        .child(content)
}

fn pk_section_title(text: &'static str, theme: &Theme) -> Div {
    div()
        .flex_none()
        .text_size(px(12.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.text_secondary)
        .child(text)
}

fn pk_badge_dyn(label: impl Into<SharedString>, emphasized: bool, theme: &Theme) -> Div {
    div()
        .flex_none()
        .px_1p5()
        .py_0p5()
        .rounded_sm()
        .border_1()
        .border_color(if emphasized {
            theme.accent
        } else {
            theme.border
        })
        .bg(if emphasized {
            theme.accent_soft
        } else {
            theme.control_bg
        })
        .text_color(if emphasized {
            theme.text_primary
        } else {
            theme.text_muted
        })
        .text_size(px(10.0))
        .child(label.into())
}

fn pk_key_block(text: &str, placeholder: &'static str, theme: &Theme) -> Div {
    if text.trim().is_empty() {
        div()
            .w_full()
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .bg(theme.input_bg)
            .text_xs()
            .text_color(theme.text_muted)
            .child(placeholder)
    } else {
        div()
            .w_full()
            .p_2()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .bg(theme.input_bg)
            .font_family("Consolas")
            .text_xs()
            .text_color(theme.text_primary)
            .whitespace_normal()
            .child(SharedString::from(text.to_owned()))
    }
}

fn pk_kv_row(label: &'static str, value: &str, theme: &Theme) -> Div {
    pk_kv_row_with_mono(label, value, false, theme)
}

fn pk_kv_row_mono(label: &'static str, value: &str, theme: &Theme) -> Div {
    pk_kv_row_with_mono(label, value, true, theme)
}

fn pk_kv_row_with_mono(label: &'static str, value: &str, mono: bool, theme: &Theme) -> Div {
    div()
        .flex()
        .flex_row()
        .items_start()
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
        .child(
            div()
                .flex_1()
                .min_w_0()
                .whitespace_normal()
                .text_xs()
                .text_color(theme.text_primary)
                .when(mono, |el| el.font_family("Consolas"))
                .child(SharedString::from(value.to_owned())),
        )
}

/// Read-only Info row in an Ink & Paper form card: 13 px label left, right
/// aligned 13 px `text_secondary` value, no border or hover.
fn pk_form_info_row(label: &'static str, value: &str, mono: bool, theme: &Theme) -> Div {
    let value_el = div()
        .flex()
        .flex_row()
        .justify_end()
        .w_full()
        .min_w_0()
        .child(
            div()
                .min_w_0()
                .whitespace_normal()
                .text_size(px(13.0))
                .text_color(theme.text_secondary)
                .when(mono, |el| el.font_family("Consolas"))
                .child(SharedString::from(value.to_owned())),
        );
    settings_style::input_row(label, "", false, value_el, false, theme)
}

/// Full-width read-only key/command block inside a form card: plain surface
/// (no nested card) with 16 px row padding and optional muted placeholder.
fn pk_form_key_text(text: &str, placeholder: &'static str, theme: &Theme) -> Div {
    if text.trim().is_empty() {
        div()
            .w_full()
            .flex_none()
            .px(px(16.0))
            .py_2p5()
            .text_size(px(13.0))
            .text_color(theme.text_muted)
            .child(placeholder)
    } else {
        div()
            .w_full()
            .flex_none()
            .px(px(16.0))
            .py_2p5()
            .font_family("Consolas")
            .text_size(px(12.0))
            .text_color(theme.text_primary)
            .whitespace_normal()
            .child(SharedString::from(text.to_owned()))
    }
}

fn pk_scrim(
    id: &'static str,
    card: Stateful<Div>,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    full_bleed: bool,
    on_backdrop: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    if full_bleed {
        // Native tool window: the sub-dialog fills the window in normal flow
        // (no absolute scrim ring, rounding or shadow) and keeps inner padding.
        return div()
            .id(id)
            .occlude()
            .flex()
            .flex_col()
            .size_full()
            .p_3()
            .bg(theme.window_bg)
            .child(card);
    }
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

/// Stop mouse-down propagation inside a card so the scrim backdrop handler
/// (which closes / cancels) never fires for clicks on the card itself.
fn pk_card_mouse(mut el: Stateful<Div>, cx: &mut Context<ShellView>) -> Stateful<Div> {
    el = el.on_mouse_down(
        MouseButton::Left,
        cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
    );
    el = el.on_mouse_down(
        MouseButton::Right,
        cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
    );
    el.on_mouse_down(
        MouseButton::Middle,
        cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
    )
}

// ---------------------------------------------------------------------------
// Manager / sub-dialog button planning
// ---------------------------------------------------------------------------

/// Emit a planned action list in order. Returns the number emitted.
fn private_keys_emit_sequence(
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
/// Host projection and the local pending guard, and return the exact actions to
/// dispatch *in order*. Row actions are planned by
/// [`private_keys_row_menu_actions`].
fn private_keys_button_actions(
    state: &mut PrivateKeysState,
    view: &PrivateKeysView,
    button: PrivateKeysToolbarButton,
    _now: Instant,
) -> Vec<ShellAction> {
    let pending = state.pending.is_some();
    if !private_keys_toolbar_enabled(view, pending, button) {
        return Vec::new();
    }
    match button {
        PrivateKeysToolbarButton::Generate => vec![open_private_keys_generate_dialog_action()],
        PrivateKeysToolbarButton::Import => vec![open_private_keys_import_dialog_action()],
        PrivateKeysToolbarButton::Close => vec![close_private_keys_manager_action()],
    }
}

/// Plan one per-row context-menu action for the right-clicked row `index`.
///
/// Test / Export / Deploy / Remove return their two-call
/// `prepare_private_key_context_menu([index])` → `*_from_menu` pair under one
/// pending guard. Rename opens the local prompt and returns no Host call
/// (nothing is renamed locally); if the Host selection has not caught up with
/// the right-clicked row yet, it emits only `select_private_key([index])` so a
/// rename prompt can never bind to the previous row.
fn private_keys_row_menu_actions(
    state: &mut PrivateKeysState,
    view: &PrivateKeysView,
    index: i32,
    action: PrivateKeysRowMenuAction,
    now: Instant,
) -> Vec<ShellAction> {
    if !private_keys_row_menu_enabled(view, state.pending.is_some(), index) {
        return Vec::new();
    }
    match action {
        PrivateKeysRowMenuAction::Rename => {
            if view.selected_row_index() != Some(index) {
                return vec![select_private_key_action(index)];
            }
            state.open_rename_prompt(view);
            Vec::new()
        }
        PrivateKeysRowMenuAction::Test => {
            if state.pending.is_some() {
                return Vec::new();
            }
            state.start_pending(PrivateKeysPending::Test, view, now);
            test_private_key_context_actions(index)
                .into_iter()
                .collect()
        }
        PrivateKeysRowMenuAction::Export => {
            if state.pending.is_some() {
                return Vec::new();
            }
            state.start_pending(PrivateKeysPending::ExportOpen, view, now);
            export_private_key_context_actions(index)
                .into_iter()
                .collect()
        }
        PrivateKeysRowMenuAction::Deploy => {
            if state.pending.is_some() {
                return Vec::new();
            }
            state.start_pending(PrivateKeysPending::DeployRequest, view, now);
            deploy_private_key_context_actions(index)
                .into_iter()
                .collect()
        }
        PrivateKeysRowMenuAction::Remove => {
            if state.pending.is_some() {
                return Vec::new();
            }
            state.start_pending(PrivateKeysPending::RemoveRequest, view, now);
            remove_private_key_context_actions(index)
                .into_iter()
                .collect()
        }
    }
}

impl ShellView {
    /// The Host owns `private_keys_modal_visible`; rows and drafts are
    /// projected even while hidden, so every render / key / input gate checks
    /// this.
    pub(crate) fn private_keys_visible(&self) -> bool {
        self.state().private_keys.private_keys_modal_visible
    }

    /// Resolve a pending call / timeout from the latest worker status text.
    pub(crate) fn observe_private_keys_status(&mut self) {
        let status_text = self.state().status.status_text.clone();
        let now = Instant::now();
        self.private_keys.observe_status(&status_text);
        self.private_keys.observe_timeout(now);
    }

    /// Dispatch one Host action from the Private Keys modal while no call is
    /// in flight.
    fn private_keys_emit(
        &mut self,
        action: ShellAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.private_keys.pending.is_some() {
            return;
        }
        self.private_keys.inline_error = None;
        self.private_keys.copy_feedback = false;
        self.dispatch(action, window, cx);
        cx.notify();
    }

    /// Esc / × / backdrop / Close on the manager: Host `close_private_keys_manager`.
    fn private_keys_request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.private_keys.pending.is_some() {
            return;
        }
        self.private_keys.close_row_menu();
        self.private_keys_emit(close_private_keys_manager_action(), window, cx);
    }

    /// Open the per-row context menu on right-click and select that row through
    /// the Host when it is not already selected (`select_private_key([index])`).
    fn private_keys_open_row_menu(
        &mut self,
        index: i32,
        anchor_x: f32,
        anchor_y: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.state().private_keys.clone();
        if self.private_keys.pending.is_some()
            || view.active_layer() != PrivateKeysLayer::Manager
            || !view.row_exists(index)
        {
            return;
        }
        self.private_keys.focus = PrivateKeysFocus::List;
        let viewport = window.viewport_size();
        self.private_keys.open_row_menu(PrivateKeysRowMenu {
            index,
            anchor_x,
            anchor_y,
            viewport_width: viewport.width.as_f32(),
            viewport_height: viewport.height.as_f32(),
        });
        if view.selected_row_index() != Some(index) {
            // Host owns the selection; the menu action planner re-checks it.
            self.private_keys_select_row(index, window, cx);
        } else {
            cx.notify();
        }
    }

    /// Execute one per-row context-menu action on the right-clicked row. The
    /// menu closes first; the planner validates the target row and the pending
    /// guard, then emits the prepare → from_menu pair (or opens the local
    /// rename prompt without a Host call).
    fn private_keys_row_menu_action(
        &mut self,
        action: PrivateKeysRowMenuAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = self.private_keys.row_menu else {
            return;
        };
        self.private_keys.close_row_menu();
        cx.notify();
        let view = self.state().private_keys.clone();
        let actions = private_keys_row_menu_actions(
            &mut self.private_keys,
            &view,
            menu.index,
            action,
            Instant::now(),
        );
        if actions.is_empty() {
            return;
        }
        self.private_keys.inline_error = None;
        self.private_keys.copy_feedback = false;
        private_keys_emit_sequence(actions, |action| self.dispatch(action, window, cx));
        cx.notify();
    }

    /// Mouse click or keyboard activation of a manager toolbar button. Plans
    /// enablement + pending + exact actions in [`private_keys_button_actions`],
    /// then emits the plan unconditionally (no pending veto after planning).
    fn private_keys_activate_button(
        &mut self,
        button: PrivateKeysToolbarButton,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.state().private_keys.clone();
        let actions =
            private_keys_button_actions(&mut self.private_keys, &view, button, Instant::now());
        if actions.is_empty() {
            return;
        }
        self.private_keys.inline_error = None;
        self.private_keys.copy_feedback = false;
        // Dispatch the plan unconditionally: the pending guard was asserted
        // while planning (row actions set it before returning their two-call
        // pair). Never re-check `pending` here or the pair is lost.
        private_keys_emit_sequence(actions, |action| self.dispatch(action, window, cx));
        cx.notify();
    }

    /// Cancel the Host-projected remove confirmation: `cancel_private_key_remove`.
    /// Reachable by Esc, ×, Cancel and backdrop only.
    fn private_keys_cancel_remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.private_keys.pending.is_some() {
            return;
        }
        self.private_keys_emit(cancel_private_key_remove_action(), window, cx);
    }

    /// Red confirm button (mouse only): `confirm_private_key_remove` under a
    /// pending guard. Enter / Space / Tab never reach this method.
    fn private_keys_commit_remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.private_keys.pending.is_some() {
            return;
        }
        let view = self.state().private_keys.clone();
        let now = Instant::now();
        if !self.private_keys.begin_remove_confirm(&view, now) {
            return;
        }
        self.dispatch(confirm_private_key_remove_action(), window, cx);
        cx.notify();
    }

    /// Save passphrase: `save_selected_private_key_passphrase` under a pending
    /// guard; the full buffer was already synced via the update method.
    fn private_keys_save_passphrase(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.state().private_keys.clone();
        let now = Instant::now();
        if !self.private_keys.begin_save_passphrase(&view, now) {
            return;
        }
        self.dispatch(save_selected_private_key_passphrase_action(), window, cx);
        cx.notify();
    }

    /// Forget passphrase: `forget_selected_private_key_passphrase`.
    fn private_keys_forget_passphrase(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.state().private_keys.clone();
        let now = Instant::now();
        if !self.private_keys.begin_forget_passphrase(&view, now) {
            return;
        }
        self.dispatch(forget_selected_private_key_passphrase_action(), window, cx);
        cx.notify();
    }

    /// Generate form submit: `generate_private_key_from_form`.
    fn private_keys_generate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.state().private_keys.clone();
        let now = Instant::now();
        if !self.private_keys.begin_generate(&view, now) {
            return;
        }
        self.dispatch(generate_private_key_from_form_action(), window, cx);
        cx.notify();
    }

    /// Generate result Done: `finish_private_keys_generate_dialog` (keeps the
    /// generated key).
    fn private_keys_finish_generate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.private_keys_emit(finish_private_keys_generate_dialog_action(), window, cx);
    }

    /// Import submit: `import_private_key_from_dialog`.
    fn private_keys_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.state().private_keys.clone();
        let now = Instant::now();
        if !self.private_keys.begin_import(&view, now) {
            return;
        }
        self.dispatch(import_private_key_from_dialog_action(), window, cx);
        cx.notify();
    }

    /// Export submit: `export_private_key_to_path`.
    fn private_keys_export(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.state().private_keys.clone();
        let now = Instant::now();
        if !self.private_keys.begin_export(&view, now) {
            return;
        }
        self.dispatch(export_private_key_to_path_action(), window, cx);
        cx.notify();
    }

    /// Deploy confirm: `confirm_private_key_deploy`.
    fn private_keys_deploy_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.state().private_keys.clone();
        let now = Instant::now();
        if !self.private_keys.begin_deploy_confirm(&view, now) {
            return;
        }
        self.dispatch(confirm_private_key_deploy_action(), window, cx);
        cx.notify();
    }

    /// Rename submit from the local prompt: `rename_selected_private_key([label])`.
    fn private_keys_rename_submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.state().private_keys.clone();
        let now = Instant::now();
        if !self.private_keys.begin_rename(&view, now) {
            return;
        }
        let label = self.private_keys.rename.trim().to_owned();
        self.dispatch(rename_selected_private_key_action(&label), window, cx);
        cx.notify();
    }

    /// Esc / × / Cancel / backdrop of the active Host sub-dialog (or the local
    /// rename prompt).
    fn private_keys_cancel_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.private_keys.pending.is_some() {
            return;
        }
        let view = self.state().private_keys.clone();
        match private_keys_layer(&view, &self.private_keys) {
            PrivateKeysLayer::Rename => {
                self.private_keys.close_rename_prompt();
                cx.notify();
            }
            PrivateKeysLayer::Generate | PrivateKeysLayer::GenerateResult => {
                self.private_keys_emit(close_private_keys_generate_dialog_action(), window, cx);
            }
            PrivateKeysLayer::Import => {
                self.private_keys_emit(close_private_keys_import_dialog_action(), window, cx);
            }
            PrivateKeysLayer::Export => {
                self.private_keys_emit(close_private_keys_export_dialog_action(), window, cx);
            }
            PrivateKeysLayer::DeployConfirm => {
                self.private_keys_emit(close_private_keys_deploy_dialog_action(), window, cx);
            }
            PrivateKeysLayer::Manager => self.private_keys_request_close(window, cx),
            PrivateKeysLayer::RemoveConfirm | PrivateKeysLayer::Hidden => {}
        }
    }

    /// Row click or keyboard selection: Host `select_private_key([index])`.
    /// The Host clears its passphrase input / test result and re-projects.
    fn private_keys_select_row(&mut self, index: i32, window: &mut Window, cx: &mut Context<Self>) {
        if self.private_keys.pending.is_some() {
            return;
        }
        let view = self.state().private_keys.clone();
        if view.active_layer() != PrivateKeysLayer::Manager {
            return;
        }
        let Some(position) = usize::try_from(index).ok() else {
            return;
        };
        if position >= view.private_keys_rows.len() {
            return;
        }
        if self.private_keys.focus != PrivateKeysFocus::List {
            self.private_keys.focus = PrivateKeysFocus::List;
        }
        if view.selected_row_index() != Some(index) {
            // The Host clears its passphrase input on a selection change; drop
            // the local write-only buffer immediately (never clear-rendered).
            self.private_keys.passphrase = RedactedText::default();
        }
        self.private_keys_emit(select_private_key_action(index), window, cx);
    }

    /// Mouse / keyboard algorithm chip: `select_private_keys_generate_algorithm([index])`.
    fn private_keys_select_algorithm(
        &mut self,
        index: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.private_keys.pending.is_some() {
            return;
        }
        let view = self.state().private_keys.clone();
        if view.active_layer() != PrivateKeysLayer::Generate {
            return;
        }
        let len = view.keys_generate_algorithm_options.len() as i32;
        if !(0..len).contains(&index) {
            return;
        }
        if self.private_keys.focus != PrivateKeysFocus::GenAlgorithm {
            self.private_keys.focus = PrivateKeysFocus::GenAlgorithm;
            cx.notify();
        }
        if view.keys_generate_algorithm_index != index {
            self.private_keys_emit(
                select_private_keys_generate_algorithm_action(index),
                window,
                cx,
            );
        }
    }

    /// Cycle the algorithm from the keyboard.
    fn private_keys_cycle_algorithm(
        &mut self,
        delta: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.private_keys.pending.is_some() {
            return;
        }
        let view = self.state().private_keys.clone();
        if view.active_layer() != PrivateKeysLayer::Generate {
            return;
        }
        let Some(next) = private_keys_next_algorithm(&view, delta) else {
            return;
        };
        self.private_keys_select_algorithm(next, window, cx);
    }

    /// Import "记住口令" pill: `toggle_private_keys_remember_import_passphrase([checked])`
    /// with a JSON boolean (never a string). The dispatched value is the
    /// negation of the Host-projected flag; the checked state is not patched
    /// locally.
    fn private_keys_toggle_remember_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.private_keys.pending.is_some() {
            return;
        }
        let view = self.state().private_keys.clone();
        if view.active_layer() != PrivateKeysLayer::Import {
            return;
        }
        let checked = !view.private_keys_remember_import_passphrase;
        self.private_keys_emit(
            toggle_private_keys_remember_import_passphrase_action(checked),
            window,
            cx,
        );
    }

    /// Mouse / keyboard Import tab: `select_private_keys_import_tab([0|1])`.
    fn private_keys_select_import_tab(
        &mut self,
        tab: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.private_keys.pending.is_some() {
            return;
        }
        let view = self.state().private_keys.clone();
        if view.active_layer() != PrivateKeysLayer::Import {
            return;
        }
        let tab = if tab == 1 { 1 } else { 0 };
        let focus = if tab == 1 {
            PrivateKeysFocus::ImportPasteTab
        } else {
            PrivateKeysFocus::ImportFileTab
        };
        if self.private_keys.focus != focus {
            self.private_keys.focus = focus;
            cx.notify();
        }
        if view.normalized_import_tab() != tab {
            self.private_keys_emit(select_private_keys_import_tab_action(tab), window, cx);
        }
    }

    /// Mouse / keyboard deploy target chip: `select_private_key_deploy_target([index])`.
    fn private_keys_select_deploy_target(
        &mut self,
        index: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.private_keys.pending.is_some() {
            return;
        }
        let view = self.state().private_keys.clone();
        if view.active_layer() != PrivateKeysLayer::DeployConfirm {
            return;
        }
        let len = view.keys_deploy_target_options.len() as i32;
        if !(0..len).contains(&index) {
            return;
        }
        if self.private_keys.focus != PrivateKeysFocus::DeployTarget {
            self.private_keys.focus = PrivateKeysFocus::DeployTarget;
            cx.notify();
        }
        if view.keys_deploy_target_index != index {
            self.private_keys_emit(select_private_key_deploy_target_action(index), window, cx);
        }
    }

    /// Cycle the deploy target from the keyboard.
    fn private_keys_cycle_deploy_target(
        &mut self,
        delta: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.private_keys.pending.is_some() {
            return;
        }
        let view = self.state().private_keys.clone();
        if view.active_layer() != PrivateKeysLayer::DeployConfirm {
            return;
        }
        let Some(next) = private_keys_next_deploy_target(&view, delta) else {
            return;
        };
        self.private_keys_select_deploy_target(next, window, cx);
    }

    /// Mouse click on an editable field: keyboard focus only, no Host call.
    fn private_keys_focus(&mut self, focus: PrivateKeysFocus, cx: &mut Context<Self>) {
        if self.private_keys.pending.is_some() {
            return;
        }
        if self.private_keys.focus != focus {
            self.private_keys.focus = focus;
            if focus == PrivateKeysFocus::ImportPasteText {
                // Entering the masked multiline area puts the caret at the end
                // so typing / pasting appends instead of prepending.
                self.private_keys.import_paste_caret =
                    Caret::end_of(self.private_keys.import_paste.as_str());
            }
            cx.notify();
        }
    }

    /// Append typed / pasted text to the focused editable field and sync the
    /// **full** new value to the Host (`update_private_keys_*([text])`). The
    /// rename prompt is local only (no Host call until submit).
    fn private_keys_append_text(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.private_keys.pending.is_some() {
            return;
        }
        let view = self.state().private_keys.clone();
        let Some(field) = private_keys_editable_field(&view, &self.private_keys) else {
            return;
        };
        if !self.private_keys.append_text(field, text) {
            return;
        }
        let value = self.private_keys.draft(field).to_owned();
        if let Some(action) = update_private_keys_field_action(field, &value) {
            self.dispatch(action, window, cx);
        }
        cx.notify();
    }

    /// Backspace in the focused editable field; syncs the full value to Host.
    fn private_keys_backspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.private_keys.pending.is_some() {
            return;
        }
        let view = self.state().private_keys.clone();
        let Some(field) = private_keys_editable_field(&view, &self.private_keys) else {
            return;
        };
        if !self.private_keys.backspace(field) {
            return;
        }
        let value = self.private_keys.draft(field).to_owned();
        if let Some(action) = update_private_keys_field_action(field, &value) {
            self.dispatch(action, window, cx);
        }
        cx.notify();
    }

    /// The focused editable field, or `None` while a call is pending or the
    /// focus target cannot take text input.
    fn private_keys_active_field(&self) -> Option<PrivateKeysTextField> {
        if self.private_keys.pending.is_some() {
            return None;
        }
        let view = self.state().private_keys.clone();
        private_keys_editable_field(&view, &self.private_keys)
    }

    /// Push the focused field's full current value to the Host (a no-op for
    /// the local-only rename draft) and re-render.
    fn private_keys_commit_field(
        &mut self,
        field: PrivateKeysTextField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let value = self.private_keys.draft(field).to_owned();
        if let Some(action) = update_private_keys_field_action(field, &value) {
            self.dispatch(action, window, cx);
        }
        cx.notify();
    }

    /// Delete forward in the focused editable field, syncing the full value.
    fn private_keys_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.private_keys_active_field() else {
            return;
        };
        if self.private_keys.delete_text(field) {
            self.private_keys_commit_field(field, window, cx);
        }
    }

    /// Caret movement / selection in the focused field (local only; no Host
    /// call — the buffer text does not change).
    fn private_keys_move_caret(&mut self, motion: Motion, extend: bool, cx: &mut Context<Self>) {
        let Some(field) = self.private_keys_active_field() else {
            return;
        };
        if self.private_keys.move_caret(field, motion, extend) {
            cx.notify();
        }
    }

    /// Ctrl+A in the focused editable field (local only).
    fn private_keys_select_all(&mut self, cx: &mut Context<Self>) {
        let Some(field) = self.private_keys_active_field() else {
            return;
        };
        if self.private_keys.select_all(field) {
            cx.notify();
        }
    }

    /// Ctrl+C in the focused editable field: copy the selection. Masked secret
    /// fields are a strict no-op (no plaintext ever reaches the clipboard).
    fn private_keys_copy(&mut self, cx: &mut Context<Self>) {
        let Some(field) = self.private_keys_active_field() else {
            return;
        };
        if let Some(text) = self.private_keys.copy_selection(field) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    /// Ctrl+X in the focused editable field: cut the selection to the clipboard
    /// and sync the full new value. Masked secret fields are a strict no-op.
    fn private_keys_cut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.private_keys_active_field() else {
            return;
        };
        if let Some(text) = self.private_keys.cut_selection(field) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.private_keys_commit_field(field, window, cx);
        }
    }

    /// Cycle focus within the current layer's tab order (wrapping).
    fn private_keys_cycle_focus(&mut self, forward: bool, cx: &mut Context<Self>) {
        let view = self.state().private_keys.clone();
        let Some(next) = private_keys_next_focus(&view, &self.private_keys, forward) else {
            return;
        };
        if next != self.private_keys.focus {
            self.private_keys.focus = next;
            if next == PrivateKeysFocus::ImportPasteText {
                self.private_keys.import_paste_caret =
                    Caret::end_of(self.private_keys.import_paste.as_str());
            }
            cx.notify();
        }
    }

    /// Move the Host selection by `delta` rows: `select_private_key([index])`.
    fn private_keys_move_selection(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.private_keys.pending.is_some() {
            return;
        }
        let view = self.state().private_keys.clone();
        if view.active_layer() != PrivateKeysLayer::Manager {
            return;
        }
        let Some(next) = private_keys_next_selection(&view, delta) else {
            return;
        };
        if self.private_keys.focus != PrivateKeysFocus::List {
            self.private_keys.focus = PrivateKeysFocus::List;
            cx.notify();
        }
        if view.selected_row_index() != Some(next) {
            self.private_keys_select_row(next, window, cx);
        }
    }

    /// Copy the selected managed key's public key to the system clipboard
    /// (local clipboard write from the projected `private_keys_public_key_text`).
    fn private_keys_copy_selected_public_key(&mut self, cx: &mut Context<Self>) {
        if self.private_keys.pending.is_some() {
            return;
        }
        let text = self
            .state()
            .private_keys
            .private_keys_public_key_text
            .clone();
        if text.trim().is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.private_keys.copy_feedback = true;
        cx.notify();
    }

    /// Copy the generated public key from the result page to the clipboard
    /// (the projected `keys_generate_public_key_text`).
    fn private_keys_copy_generated_public_key(&mut self, cx: &mut Context<Self>) {
        if self.private_keys.pending.is_some() {
            return;
        }
        let text = self
            .state()
            .private_keys
            .keys_generate_public_key_text
            .clone();
        if text.trim().is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.private_keys.copy_feedback = true;
        cx.notify();
    }

    /// Copy the Export dialog public key to the clipboard.
    fn private_keys_copy_export_public_key(&mut self, cx: &mut Context<Self>) {
        if self.private_keys.pending.is_some() {
            return;
        }
        let text = self
            .state()
            .private_keys
            .keys_export_public_key_text
            .clone();
        if text.trim().is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.private_keys.copy_feedback = true;
        cx.notify();
    }

    /// Enter / Space on the focused control. Never confirms a destructive
    /// removal (the remove layer has no keyboard-activatable confirm).
    fn private_keys_activate_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.private_keys.pending.is_some() {
            return;
        }
        let view = self.state().private_keys.clone();
        match private_keys_layer(&view, &self.private_keys) {
            PrivateKeysLayer::Manager => match self.private_keys.focus {
                PrivateKeysFocus::PassphraseInput | PrivateKeysFocus::SavePassphrase => {
                    self.private_keys_save_passphrase(window, cx);
                }
                PrivateKeysFocus::ForgetPassphrase => {
                    self.private_keys_forget_passphrase(window, cx);
                }
                focus => {
                    if let Some(button) = focus.toolbar_button() {
                        self.private_keys_activate_button(button, window, cx);
                    }
                }
            },
            PrivateKeysLayer::Rename => match self.private_keys.focus {
                PrivateKeysFocus::RenameCancel => {
                    self.private_keys.close_rename_prompt();
                    cx.notify();
                }
                PrivateKeysFocus::RenameInput | PrivateKeysFocus::RenameSave => {
                    self.private_keys_rename_submit(window, cx);
                }
                _ => {}
            },
            PrivateKeysLayer::Generate => match self.private_keys.focus {
                PrivateKeysFocus::GenAlgorithm => self.private_keys_cycle_algorithm(1, window, cx),
                PrivateKeysFocus::GenSubmit => self.private_keys_generate(window, cx),
                PrivateKeysFocus::GenCancel => self.private_keys_cancel_dialog(window, cx),
                _ => {}
            },
            PrivateKeysLayer::GenerateResult => match self.private_keys.focus {
                PrivateKeysFocus::GenCopy => self.private_keys_copy_generated_public_key(cx),
                PrivateKeysFocus::GenDone => self.private_keys_finish_generate(window, cx),
                _ => {}
            },
            PrivateKeysLayer::Import => match self.private_keys.focus {
                PrivateKeysFocus::ImportFileTab => {
                    self.private_keys_select_import_tab(0, window, cx)
                }
                PrivateKeysFocus::ImportPasteTab => {
                    self.private_keys_select_import_tab(1, window, cx)
                }
                PrivateKeysFocus::ImportRemember => {
                    self.private_keys_toggle_remember_import(window, cx)
                }
                PrivateKeysFocus::ImportSubmit => self.private_keys_import(window, cx),
                PrivateKeysFocus::ImportCancel => self.private_keys_cancel_dialog(window, cx),
                _ => {}
            },
            PrivateKeysLayer::Export => match self.private_keys.focus {
                PrivateKeysFocus::ExportSubmit => self.private_keys_export(window, cx),
                PrivateKeysFocus::ExportCancel => self.private_keys_cancel_dialog(window, cx),
                _ => {}
            },
            PrivateKeysLayer::DeployConfirm => match self.private_keys.focus {
                PrivateKeysFocus::DeployTarget => {
                    self.private_keys_cycle_deploy_target(1, window, cx)
                }
                PrivateKeysFocus::DeploySubmit => self.private_keys_deploy_confirm(window, cx),
                PrivateKeysFocus::DeployCancel => self.private_keys_cancel_dialog(window, cx),
                _ => {}
            },
            PrivateKeysLayer::RemoveConfirm | PrivateKeysLayer::Hidden => {}
        }
    }

    /// Execute one pure key intent (caller already consumed the key).
    fn private_keys_apply_intent(
        &mut self,
        intent: PrivateKeysKeyIntent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.state().private_keys.clone();
        match intent {
            PrivateKeysKeyIntent::Ignore => {}
            PrivateKeysKeyIntent::DismissRowMenu => {
                if self.private_keys.row_menu.is_some() {
                    self.private_keys.close_row_menu();
                    cx.notify();
                }
            }
            PrivateKeysKeyIntent::CloseManager => self.private_keys_request_close(window, cx),
            PrivateKeysKeyIntent::CancelRemove => self.private_keys_cancel_remove(window, cx),
            PrivateKeysKeyIntent::CancelDialog => self.private_keys_cancel_dialog(window, cx),
            PrivateKeysKeyIntent::Submit => match private_keys_layer(&view, &self.private_keys) {
                PrivateKeysLayer::Rename => self.private_keys_rename_submit(window, cx),
                PrivateKeysLayer::Generate => self.private_keys_generate(window, cx),
                PrivateKeysLayer::Import => self.private_keys_import(window, cx),
                PrivateKeysLayer::Export => self.private_keys_export(window, cx),
                _ => {}
            },
            PrivateKeysKeyIntent::ActivateFocus => self.private_keys_activate_focus(window, cx),
            PrivateKeysKeyIntent::AppendText(text) => {
                self.private_keys_append_text(&text, window, cx)
            }
            PrivateKeysKeyIntent::Backspace => self.private_keys_backspace(window, cx),
            PrivateKeysKeyIntent::Delete => self.private_keys_delete(window, cx),
            PrivateKeysKeyIntent::Paste => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.private_keys_append_text(&text, window, cx);
                }
            }
            PrivateKeysKeyIntent::SelectAll => self.private_keys_select_all(cx),
            PrivateKeysKeyIntent::Copy => self.private_keys_copy(cx),
            PrivateKeysKeyIntent::Cut => self.private_keys_cut(window, cx),
            PrivateKeysKeyIntent::MoveCaret(motion, extend) => {
                self.private_keys_move_caret(motion, extend, cx)
            }
            PrivateKeysKeyIntent::FocusNext => self.private_keys_cycle_focus(true, cx),
            PrivateKeysKeyIntent::FocusPrev => self.private_keys_cycle_focus(false, cx),
            PrivateKeysKeyIntent::MoveSelection(delta) => {
                self.private_keys_move_selection(delta, window, cx)
            }
            PrivateKeysKeyIntent::CycleAlgorithm(delta) => {
                self.private_keys_cycle_algorithm(delta, window, cx)
            }
            PrivateKeysKeyIntent::SelectImportTab(tab) => {
                self.private_keys_select_import_tab(tab, window, cx)
            }
            PrivateKeysKeyIntent::CycleDeployTarget(delta) => {
                self.private_keys_cycle_deploy_target(delta, window, cx)
            }
        }
    }

    /// Root keyboard handler for the Private Keys modal stack. Always returns
    /// `true` while visible (the caller stops propagation), so no key can leak
    /// to the terminal, Quick Connect, menus or shortcuts behind it.
    pub(crate) fn handle_private_keys_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.state().private_keys.private_keys_modal_visible {
            return false;
        }
        // Resolve a pending call from the latest projection, worker status or
        // timeout before routing.
        let status_text = self.state().status.status_text.clone();
        let view = self.state().private_keys.clone();
        self.private_keys.sync(&view);
        self.private_keys.observe_status(&status_text);
        self.private_keys.observe_timeout(Instant::now());
        let view = self.state().private_keys.clone();
        if self.private_keys.pending.is_some() {
            // Pending guard: every key (Esc included) is swallowed so no close
            // or double-submit can race the in-flight Host call.
            return true;
        }
        let keystroke = &ev.keystroke;
        let modifiers = keystroke.modifiers;
        let mods = PrivateKeysKeyMods {
            control: modifiers.control,
            alt: modifiers.alt,
            shift: modifiers.shift,
            platform: modifiers.platform,
        };
        let intent = private_keys_key_intent(
            &view,
            &self.private_keys,
            &keystroke.key,
            keystroke.key_char.as_deref(),
            ev.prefer_character_input,
            mods,
        );
        self.private_keys_apply_intent(intent, window, cx);
        true
    }

    /// Context-menu capability snapshot for the focused Private Keys field
    /// (task-89; multiline paste migrated in Stage F). Editable fields are the
    /// manager passphrase, rename, generate label/comment/passphrase/confirm,
    /// import label/path/passphrase/pasted-key text and export path. Masked
    /// fields (including the multiline paste area) report `masked = true`:
    /// Cut / Copy stay disabled, while Paste / Select All remain available.
    /// Pending Host calls and read-only layers (result / deploy / remove)
    /// report `editable = false`.
    pub(crate) fn private_keys_text_menu_caps(
        &self,
    ) -> crate::view::text_context_menu::TextMenuCaps {
        self.private_keys.text_menu_caps(&self.state().private_keys)
    }
}

// ---------------------------------------------------------------------------
// Overlay rendering
// ---------------------------------------------------------------------------

impl ShellView {
    /// Private Keys overlay. Picks the topmost layer: Host-projected remove
    /// confirmation > deploy confirmation > export > import > generate result >
    /// generate form > local rename prompt > manager.
    ///
    /// Painted above Theme Manager / Known Hosts / Proxies and directly below
    /// the auth dialogs, matching the root key-handler priority.
    pub(crate) fn private_keys_overlay(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        if !self.state().private_keys.private_keys_modal_visible {
            return None;
        }
        // Defensive sync: `set_state` already syncs, but a projection may land
        // between calls. Resolve pending/status before painting the layer.
        self.observe_private_keys_status();
        let view = self.state().private_keys.clone();
        self.private_keys.sync(&view);
        let view = self.state().private_keys.clone();
        // Arm / drop the CLOSE_MS deadline for the row menu's fade-out ghost
        // (no-op when nothing is fading; reduce_motion drops it immediately).
        self.sync_private_keys_menu_fade(cx);

        match private_keys_layer(&view, &self.private_keys) {
            PrivateKeysLayer::Hidden => None,
            PrivateKeysLayer::Manager => {
                let card = self.private_keys_manager_card(&view, theme, cx);
                // Task-86: native Private Keys window shows the manager full-bleed
                // (native titlebar only); nested sub-dialogs are full-bleed too
                // with a compact sub-layer title row (see `pk_scrim`).
                let mut root = div()
                    .id("private-keys-scrim")
                    .occlude()
                    .flex()
                    .flex_col()
                    .size_full()
                    .bg(theme.window_bg)
                    .child(card);
                let reduce_motion = self.state().settings.reduce_motion;
                // Fade-out ghost of the row menu that just closed: card only
                // (no scrim / listeners / occluder / a11y), pure opacity
                // 1 → 0 over CLOSE_MS, painted below any newly opened menu.
                if let Some(closing) = self.private_keys.row_menu_closing {
                    if !reduce_motion {
                        root = root.child(self.private_keys_row_menu(
                            closing,
                            theme,
                            Some(self.private_keys.row_menu_close_serial),
                            cx,
                        ));
                    }
                }
                if let Some(menu) = self.private_keys.row_menu {
                    // Clicking anywhere outside the menu dismisses it without
                    // touching the manager behind (the scrim only lives while
                    // open).
                    root = root
                        .child(private_keys_row_menu_scrim(&menu, cx))
                        .child(self.private_keys_row_menu(menu, theme, None, cx));
                }
                Some(root)
            }
            PrivateKeysLayer::Rename => {
                let card = self.private_keys_rename_card(&view, theme, cx);
                Some(pk_scrim(
                    "private-keys-rename-scrim",
                    card,
                    theme,
                    cx,
                    self.tool_kind.is_some(),
                    |this, window, cx| this.private_keys_cancel_dialog(window, cx),
                ))
            }
            PrivateKeysLayer::Generate => {
                let card = self.private_keys_generate_card(&view, theme, cx);
                Some(pk_scrim(
                    "private-keys-generate-scrim",
                    card,
                    theme,
                    cx,
                    self.tool_kind.is_some(),
                    |this, window, cx| this.private_keys_cancel_dialog(window, cx),
                ))
            }
            PrivateKeysLayer::GenerateResult => {
                let card = self.private_keys_generate_result_card(&view, theme, cx);
                Some(pk_scrim(
                    "private-keys-generate-result-scrim",
                    card,
                    theme,
                    cx,
                    self.tool_kind.is_some(),
                    |this, window, cx| this.private_keys_cancel_dialog(window, cx),
                ))
            }
            PrivateKeysLayer::Import => {
                let card = self.private_keys_import_card(&view, theme, cx);
                Some(pk_scrim(
                    "private-keys-import-scrim",
                    card,
                    theme,
                    cx,
                    self.tool_kind.is_some(),
                    |this, window, cx| this.private_keys_cancel_dialog(window, cx),
                ))
            }
            PrivateKeysLayer::Export => {
                let card = self.private_keys_export_card(&view, theme, cx);
                Some(pk_scrim(
                    "private-keys-export-scrim",
                    card,
                    theme,
                    cx,
                    self.tool_kind.is_some(),
                    |this, window, cx| this.private_keys_cancel_dialog(window, cx),
                ))
            }
            PrivateKeysLayer::DeployConfirm => {
                let card = self.private_keys_deploy_card(&view, theme, cx);
                Some(pk_scrim(
                    "private-keys-deploy-scrim",
                    card,
                    theme,
                    cx,
                    self.tool_kind.is_some(),
                    |this, window, cx| this.private_keys_cancel_dialog(window, cx),
                ))
            }
            PrivateKeysLayer::RemoveConfirm => {
                let card = self.private_keys_remove_card(&view, theme, cx);
                Some(pk_scrim(
                    "private-keys-remove-scrim",
                    card,
                    theme,
                    cx,
                    self.tool_kind.is_some(),
                    |this, window, cx| this.private_keys_cancel_remove(window, cx),
                ))
            }
        }
    }

    /// Floating Rename / Test / Export / Deploy / Remove menu for the
    /// right-clicked key row.
    ///
    /// `closing_serial == None` builds the live menu: occluder, row listeners
    /// and a 140 ms pure-opacity fade-in. `Some(serial)` builds the
    /// non-interactive fade-out ghost of a logically closed menu: same
    /// visuals, no occluder / listeners / accessibility nodes, fading opacity
    /// 1 → 0 over `CLOSE_MS` with a fresh animation key per close.
    fn private_keys_row_menu(
        &self,
        menu: PrivateKeysRowMenu,
        theme: &Theme,
        closing_serial: Option<u64>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let interactive = closing_serial.is_none();
        let card = div()
            .id(if interactive {
                "private-keys-row-menu"
            } else {
                "private-keys-row-menu-closing"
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
        let card = if interactive {
            card.child(pk_menu_item(
                "private-keys-menu-rename",
                private_keys_tr("Rename..."),
                false,
                theme,
                cx,
                |this, window, cx| {
                    this.private_keys_row_menu_action(PrivateKeysRowMenuAction::Rename, window, cx)
                },
            ))
            .child(div().h(px(1.0)).w_full().my_1().bg(theme.border))
            .child(pk_menu_item(
                "private-keys-menu-test",
                private_keys_tr("Test"),
                false,
                theme,
                cx,
                |this, window, cx| {
                    this.private_keys_row_menu_action(PrivateKeysRowMenuAction::Test, window, cx)
                },
            ))
            .child(pk_menu_item(
                "private-keys-menu-export",
                private_keys_tr("Export..."),
                false,
                theme,
                cx,
                |this, window, cx| {
                    this.private_keys_row_menu_action(PrivateKeysRowMenuAction::Export, window, cx)
                },
            ))
            .child(pk_menu_item(
                "private-keys-menu-deploy",
                private_keys_tr("Deploy..."),
                false,
                theme,
                cx,
                |this, window, cx| {
                    this.private_keys_row_menu_action(PrivateKeysRowMenuAction::Deploy, window, cx)
                },
            ))
            .child(div().h(px(1.0)).w_full().my_1().bg(theme.border))
            .child(pk_menu_item(
                "private-keys-menu-remove",
                private_keys_tr("Remove..."),
                true,
                theme,
                cx,
                |this, window, cx| {
                    this.private_keys_row_menu_action(PrivateKeysRowMenuAction::Remove, window, cx)
                },
            ))
        } else {
            card.child(pk_menu_item_visual(
                "private-keys-menu-rename",
                private_keys_tr("Rename..."),
                false,
                theme,
            ))
            .child(div().h(px(1.0)).w_full().my_1().bg(theme.border))
            .child(pk_menu_item_visual(
                "private-keys-menu-test",
                private_keys_tr("Test"),
                false,
                theme,
            ))
            .child(pk_menu_item_visual(
                "private-keys-menu-export",
                private_keys_tr("Export..."),
                false,
                theme,
            ))
            .child(pk_menu_item_visual(
                "private-keys-menu-deploy",
                private_keys_tr("Deploy..."),
                false,
                theme,
            ))
            .child(div().h(px(1.0)).w_full().my_1().bg(theme.border))
            .child(pk_menu_item_visual(
                "private-keys-menu-remove",
                private_keys_tr("Remove..."),
                true,
                theme,
            ))
        };
        let reduce_motion = self.state().settings.reduce_motion;
        let faded: AnyElement = match closing_serial {
            // Menus only fade in (opacity, 140 ms), never slide or scale. The
            // key carries the close serial, so replacing an open menu replays
            // the fade-in instead of reusing the old animation state.
            None => {
                let fade_id = format!(
                    "private-keys-row-menu-fade-{}",
                    self.private_keys.row_menu_close_serial
                );
                crate::view::motion::fade_popup_in(card, fade_id, reduce_motion)
            }
            Some(serial) => crate::view::motion::fade_popup_out(
                card,
                crate::view::motion::enter_id(format!("private-keys-row-menu-fade-out-{serial}")),
                reduce_motion,
            ),
        };
        // Window-space top-left clamped into the viewport. `deferred` +
        // `anchored` keeps the card above every ancestor's clip / padding
        // (the native tool window's `pt(8)` root inset must not shift it).
        let (x, y) = context_menu_origin(
            (menu.anchor_x, menu.anchor_y),
            PRIVATE_KEYS_ROW_MENU_SIZE,
            (menu.viewport_width, menu.viewport_height),
        );
        deferred(anchored().position(gpui::point(px(x), px(y))).child(faded))
            .with_priority(11)
            .into_any_element()
    }

    fn private_keys_manager_card(
        &self,
        view: &PrivateKeysView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let header = self.private_keys_header(view, theme);
        let toolbar = self.private_keys_toolbar(view, theme, cx);
        let body = div()
            .flex()
            .flex_row()
            .gap_3()
            .flex_1()
            .min_h_0()
            .w_full()
            .px_5()
            .pb_3()
            .child(self.private_keys_list(view, theme, cx))
            .child(self.private_keys_details_panel(view, theme, cx));
        let footer = self.private_keys_footer(view, theme, cx);
        pk_card_mouse(
            div()
                .id("private-keys-card")
                .role(Role::Dialog)
                .aria_label(private_keys_tr("Private Keys manager"))
                .occlude()
                .flex()
                .flex_col()
                .max_w_full()
                .max_h_full()
                .overflow_hidden()
                // Task-86: full-page native window (OS titlebar only).
                .when(self.tool_kind.is_some(), |el| {
                    el.flex_1().w_full().min_h_0().bg(theme.window_bg)
                })
                .when(self.tool_kind.is_none(), |el| {
                    el.w(px(PRIVATE_KEYS_MANAGER_WIDTH))
                        .h(px(PRIVATE_KEYS_MANAGER_HEIGHT))
                        .rounded_lg()
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.overlay_bg)
                        .shadow_lg()
                })
                .when(self.tool_kind.is_none(), |el| el.child(header))
                .child(toolbar)
                .child(body)
                .child(footer),
            cx,
        )
    }

    /// Non-native manager header: `私钥` title + short key count. Native tool
    /// windows use the OS titlebar only and hide this header; Close lives in
    /// the footer's right side.
    fn private_keys_header(&self, view: &PrivateKeysView, theme: &Theme) -> Div {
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
                            .child(private_keys_tr("Private Keys")),
                    )
                    .child(
                        div()
                            .id("private-keys-summary")
                            .text_xs()
                            .text_color(theme.text_muted)
                            .whitespace_normal()
                            .child(SharedString::from(private_keys_count_display(view))),
                    ),
            )
    }

    /// Manager toolbar: icon-only Generate (accent plus) and Import (upload)
    /// with tooltips, plus the key count. Row actions live in the per-row
    /// context menu and Close sits in the footer.
    fn private_keys_toolbar(
        &self,
        view: &PrivateKeysView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let pending = self.private_keys.pending.is_some();
        let focus = self.private_keys.focus;
        let specs: [(
            &'static str,
            &'static str,
            &'static str,
            PrivateKeysButtonKind,
            PrivateKeysToolbarButton,
        ); 2] = [
            (
                "private-keys-btn-generate",
                "plus",
                "Generate private key",
                PrivateKeysButtonKind::Primary,
                PrivateKeysToolbarButton::Generate,
            ),
            (
                "private-keys-btn-import",
                "upload",
                "Import private key",
                PrivateKeysButtonKind::Secondary,
                PrivateKeysToolbarButton::Import,
            ),
        ];
        let mut row = div()
            .id("private-keys-toolbar")
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .w_full()
            .px_5()
            .pt_3()
            .pb_3();
        for (id, icon_name, label, kind, button) in specs {
            let enabled = private_keys_toolbar_enabled(view, pending, button);
            let focused = focus == PrivateKeysFocus::from_button(button);
            row = row.child(pk_icon_button(
                id,
                icon_name,
                private_keys_tr(label),
                kind,
                enabled,
                focused,
                theme,
                cx,
                move |this, window, cx| this.private_keys_activate_button(button, window, cx),
            ));
        }
        row.child(div().flex_1()).child(
            div()
                .id("private-keys-count")
                .flex_none()
                .text_xs()
                .text_color(theme.text_muted)
                .child(SharedString::from(private_keys_count_display(view))),
        )
    }

    /// Real rows from `private_keys_rows`: label + fingerprint summary and the
    /// Host selected highlight. Left click → `select_private_key([index])`;
    /// right click selects the row and opens the row context menu.
    fn private_keys_list(
        &self,
        view: &PrivateKeysView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let pending = self.private_keys.pending.is_some();
        let mut list = div()
            .id("private-keys-list")
            .flex()
            .flex_col()
            .flex_none()
            .w(px(360.0))
            .h_full()
            .min_w_0()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .bg(theme.surface_bg)
            .overflow_hidden();
        if view.private_keys_rows.is_empty() {
            return list.child(
                div()
                    .id("private-keys-empty")
                    .flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .p_4()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .whitespace_normal()
                    .child(private_keys_tr("No private keys saved yet")),
            );
        }
        let mut rows = div()
            .id("private-keys-rows")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll();
        for (index, row) in view.private_keys_rows.iter().enumerate() {
            let selected = view.row_is_selected(index, row);
            let label = if row.label.is_empty() {
                row.id.clone()
            } else {
                row.label.clone()
            };
            let aria = format!("{label} · {}", row.fingerprint);
            let index_i32 = i32::try_from(index).unwrap_or(i32::MAX);
            let row_enabled = !pending && view.active_layer() == PrivateKeysLayer::Manager;
            let mut row_el = div()
                .id(SharedString::from(format!("private-keys-row-{index}")))
                // E4c: selectable manager row -> ListItem (UIA SelectionItem).
                .role(Role::ListItem)
                .aria_label(SharedString::from(aria))
                .aria_selected(selected)
                .flex()
                .flex_col()
                .gap_1()
                .w_full()
                .flex_none()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(theme.border)
                .bg(if selected {
                    theme.accent_soft
                } else {
                    rgba(0x00000000)
                })
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .w_full()
                        .min_w_0()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_primary)
                                .child(SharedString::from(label)),
                        ),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .font_family("Consolas")
                        .child(SharedString::from(row.fingerprint.clone())),
                );
            if row_enabled {
                row_el = row_el
                    .cursor_pointer()
                    .hover(move |style| style.bg(theme.hover_bg))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
                    )
                    .on_click(cx.listener(move |this, _ev, window, cx| {
                        cx.stop_propagation();
                        this.private_keys_select_row(index_i32, window, cx);
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.private_keys_open_row_menu(
                                index_i32,
                                ev.position.x.as_f32(),
                                ev.position.y.as_f32(),
                                window,
                                cx,
                            );
                        }),
                    );
            }
            rows = rows.child(row_el);
        }
        list = list.child(rows);
        list
    }

    /// Right panel: short empty state when nothing is selected; otherwise the
    /// selected row's structured details, public key, test result and
    /// passphrase management.
    fn private_keys_details_panel(
        &self,
        view: &PrivateKeysView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let pending = self.private_keys.pending.is_some();
        let Some(row) = view.selected_row() else {
            let empty = if view.private_keys_rows.is_empty() {
                private_keys_tr("No private keys saved yet")
            } else {
                private_keys_tr("Select a key to view details")
            };
            return div()
                .id("private-keys-details")
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .id("private-keys-details-empty")
                        .whitespace_normal()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child(empty),
                );
        };
        let mut panel = div()
            .id("private-keys-details")
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .gap_2()
            .overflow_y_scroll();
        let label = if row.label.is_empty() {
            row.id.clone()
        } else {
            row.label.clone()
        };
        panel = panel
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .w_full()
                    .flex_none()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .whitespace_normal()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .child(SharedString::from(label)),
                    )
                    .child(pk_badge_dyn(
                        private_keys_tr(if row.material_present {
                            "Material present"
                        } else {
                            "Material missing"
                        }),
                        row.material_present,
                        theme,
                    )),
            )
            .child(pk_kv_row(
                private_keys_tr("Algorithm"),
                &row.algorithm,
                theme,
            ))
            .child(pk_kv_row_mono(
                private_keys_tr("Fingerprint"),
                &row.fingerprint,
                theme,
            ))
            .child(pk_kv_row(
                private_keys_tr("Used by"),
                &private_keys_used_by_value(&row.used_by),
                theme,
            ));
        let copy_enabled = !pending && !view.private_keys_public_key_text.is_empty();
        let copy_label = if self.private_keys.copy_feedback {
            private_keys_tr("Copied public key")
        } else {
            private_keys_tr("Copy public key")
        };
        panel = panel
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .w_full()
                    .flex_none()
                    .child(pk_section_title(private_keys_tr("Public key"), theme))
                    .child(pk_button(
                        "private-keys-copy",
                        SharedString::from(copy_label),
                        PrivateKeysButtonKind::Secondary,
                        copy_enabled,
                        false,
                        theme,
                        cx,
                        |this, _window, cx| {
                            cx.stop_propagation();
                            this.private_keys_copy_selected_public_key(cx);
                        },
                    )),
            )
            .child(pk_key_block(
                &view.private_keys_public_key_text,
                private_keys_tr("No public key."),
                theme,
            ));
        panel = panel
            .child(pk_section_title(private_keys_tr("Test result"), theme))
            .child(if view.private_keys_test_result_text.trim().is_empty() {
                div()
                    .id("private-keys-test-result-empty")
                    .w_full()
                    .min_w_0()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(private_keys_tr("Not tested yet."))
            } else {
                div()
                    .id("private-keys-test-result")
                    .w_full()
                    .min_w_0()
                    .whitespace_normal()
                    .text_xs()
                    .text_color(theme.success)
                    .child(SharedString::from(private_keys_test_result_display(
                        &view.private_keys_test_result_text,
                    )))
            });
        panel = panel
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .w_full()
                    .flex_none()
                    .pt_1()
                    .child(pk_section_title(
                        private_keys_tr("Passphrase management"),
                        theme,
                    ))
                    .child(pk_badge_dyn(
                        private_keys_tr(if view.private_keys_passphrase_stored {
                            "Passphrase stored"
                        } else {
                            "Passphrase not stored"
                        }),
                        view.private_keys_passphrase_stored,
                        theme,
                    )),
            )
            .child(self.private_keys_field(
                "private-keys-passphrase",
                private_keys_tr("Passphrase"),
                self.private_keys.passphrase.as_str(),
                private_keys_tr("Passphrase for the selected key"),
                true,
                PrivateKeysFocus::PassphraseInput,
                theme,
                cx,
            ))
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .w_full()
                    .flex_none()
                    .child(pk_button(
                        "private-keys-save-passphrase",
                        SharedString::from(private_keys_tr("Save passphrase")),
                        PrivateKeysButtonKind::Secondary,
                        private_keys_save_passphrase_enabled(view, &self.private_keys),
                        self.private_keys.focus == PrivateKeysFocus::SavePassphrase,
                        theme,
                        cx,
                        |this, window, cx| this.private_keys_save_passphrase(window, cx),
                    ))
                    .child(pk_button(
                        "private-keys-forget-passphrase",
                        SharedString::from(private_keys_tr("Forget passphrase")),
                        PrivateKeysButtonKind::Secondary,
                        private_keys_forget_passphrase_enabled(view, pending),
                        self.private_keys.focus == PrivateKeysFocus::ForgetPassphrase,
                        theme,
                        cx,
                        |this, window, cx| this.private_keys_forget_passphrase(window, cx),
                    )),
            );
        panel
    }

    /// Footer: inline local failure + localized Host status kind/params on the
    /// left, Close at the bottom right.
    fn private_keys_footer(
        &self,
        view: &PrivateKeysView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let pending = self.private_keys.pending.is_some();
        let status = private_keys_status_display(view);
        let mut info = div().flex().flex_col().flex_1().min_w_0().gap_1();
        if let Some(error) = self.private_keys.inline_error.as_deref() {
            info = info.child(pk_error_line(error, theme));
        }
        if !status.is_empty() {
            info = info.child(
                div()
                    .id("private-keys-status")
                    .w_full()
                    .min_w_0()
                    .whitespace_normal()
                    .text_xs()
                    .text_color(theme.text_secondary)
                    .child(SharedString::from(status)),
            );
        }
        let close_enabled =
            private_keys_toolbar_enabled(view, pending, PrivateKeysToolbarButton::Close);
        let close_focused = self.private_keys.focus == PrivateKeysFocus::CloseButton;
        div()
            .id("private-keys-footer")
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .gap_3()
            .w_full()
            .px_5()
            .py_2()
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.surface_bg)
            .child(info)
            .child(pk_button(
                "private-keys-btn-close",
                SharedString::from(private_keys_tr("Close")),
                PrivateKeysButtonKind::Secondary,
                close_enabled,
                close_focused,
                theme,
                cx,
                |this, window, cx| {
                    this.private_keys_activate_button(PrivateKeysToolbarButton::Close, window, cx)
                },
            ))
    }

    /// One labeled single-line input (masked for secrets: bullets only, never
    /// an aria value). Keyboard input is routed by the modal key handler to
    /// `self.private_keys.focus`; clicking / right-clicking sets focus. The
    /// focused non-empty field paints the shared [`text_edit`] caret / selection
    /// row over `display` (bullets for masked fields, char-indexed caret mapped
    /// 1:1); the raw secret never reaches the paint or aria layer.
    #[allow(clippy::too_many_arguments)]
    fn private_keys_field(
        &self,
        id: &'static str,
        label: &'static str,
        value: &str,
        placeholder: &'static str,
        masked: bool,
        focus_target: PrivateKeysFocus,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let focused = self.private_keys.focus == focus_target;
        let caret = focus_target
            .text_field()
            .map(|field| self.private_keys.field_caret(field))
            .unwrap_or_default();
        let mut input = div()
            .id(id)
            .role(Role::TextInput)
            .aria_label(label)
            .aria_placeholder(placeholder);
        if !masked && !value.is_empty() {
            // Never expose a secret (masked) buffer as an aria value.
            input = input.aria_value(SharedString::from(value.to_owned()));
        }
        let mut input = input
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .flex_1()
            .min_w_0()
            .h(px(settings_style::FORM_CONTROL_H))
            .px(px(10.0))
            .rounded(px(settings_style::FORM_RADIUS))
            .bg(theme.input_bg)
            .border_1()
            .border_color(theme.input_border)
            .cursor_text()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, _window, cx| {
                    cx.stop_propagation();
                    this.private_keys_focus(focus_target, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &gpui::MouseDownEvent, _window, cx| {
                    cx.stop_propagation();
                    // Right-click focuses the field first so the shared menu and
                    // its synthetic Ctrl+A/C/X/V act on the field under the
                    // pointer.
                    this.private_keys_focus(focus_target, cx);
                    this.open_text_context_menu(
                        crate::view::text_context_menu::TextMenuTarget::PrivateKeysField,
                        ev.position.x.as_f32(),
                        ev.position.y.as_f32(),
                        cx,
                    );
                }),
            );
        let display = if masked {
            "•".repeat(value.chars().count())
        } else {
            value.to_owned()
        };
        // Stage F / task-4: the focused empty field keeps its caret row while an
        // inline IME preedit is painted, so composing text is visible (masked
        // fields show the composing text, never the secret).
        let painting_preedit = super::ime_preedit::is_painting();
        if display.is_empty() && !(focused && painting_preedit) {
            if focused && !painting_preedit {
                input = input.child(div().flex_none().w(px(1.0)).h(px(16.0)).bg(theme.accent));
            }
            input = input.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(13.0))
                    .text_color(theme.text_muted)
                    .child(placeholder),
            );
        } else if focused {
            input = input.child(
                text_edit::line_with_caret(
                    &display,
                    caret,
                    13.0,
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
                    .text_size(px(13.0))
                    .text_color(theme.text_primary)
                    .child(SharedString::from(display)),
            );
        }
        pk_focus_frame(
            focused,
            theme,
            settings_style::input_row(label, "", false, input, false, theme),
        )
    }

    fn private_keys_dialog_shell(
        &self,
        id: &'static str,
        aria_label: &'static str,
        title: &'static str,
        width: f32,
        height: f32,
        theme: &Theme,
        cx: &mut Context<Self>,
        close_id: &'static str,
        close_aria: &'static str,
        on_close: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static + Clone,
        body: Div,
        buttons: Stateful<Div>,
    ) -> Stateful<Div> {
        let pending = self.private_keys.pending.is_some();
        let close = pk_close_button(close_id, close_aria, !pending, theme, cx, on_close.clone());
        let header = settings_style::form_page_header(title, "", theme);
        pk_card_mouse(
            div()
                .id(id)
                .role(Role::Dialog)
                .aria_label(aria_label)
                .occlude()
                .flex()
                .flex_col()
                .max_w_full()
                .max_h_full()
                .overflow_hidden()
                // Task-86: full-bleed native sub-dialog (OS titlebar only,
                // compact sub-layer title row above the body).
                .when(self.tool_kind.is_some(), |el| {
                    el.flex_1()
                        .w_full()
                        .min_h_0()
                        .bg(theme.window_bg)
                        .rounded(px(0.0))
                        .border_0()
                        .shadow_none()
                })
                .when(self.tool_kind.is_none(), |el| {
                    el.w(px(width))
                        .h(px(height))
                        .rounded_lg()
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.overlay_bg)
                        .shadow_lg()
                })
                .when(self.tool_kind.is_none(), |el| {
                    el.child(
                        div()
                            .flex_none()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .w_full()
                            .px(px(settings_style::FORM_PAGE_PAD_X))
                            .pt(px(24.0))
                            .pb_4()
                            .child(
                                div()
                                    .text_size(px(22.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_primary)
                                    .child(title),
                            )
                            .child(close),
                    )
                })
                .when(self.tool_kind.is_some(), |el| el.child(header))
                .child(
                    div()
                        .id("private-keys-dialog-body")
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .overflow_y_scroll()
                        .child(body),
                )
                .child(div().flex_none().w_full().h(px(1.0)).bg(theme.border))
                .child(buttons),
            cx,
        )
    }

    fn private_keys_dialog_buttons(
        &self,
        theme: &Theme,
        children: impl IntoIterator<Item = Stateful<Div>>,
    ) -> Stateful<Div> {
        let mut row = settings_style::form_footer(theme).justify_end();
        for child in children {
            row = row.child(child);
        }
        row.id("private-keys-dialog-buttons")
    }

    fn private_keys_error_block(&self, view_error: &str, theme: &Theme) -> Option<Div> {
        let mut messages: Vec<String> = Vec::new();
        if !view_error.trim().is_empty() {
            // `keys_*_error_text` mirrors the Host status sentence for the
            // import/export/deploy/generate failure kinds; localize it with the
            // same status display used for the status bar (unknown raw detail
            // still passes through verbatim).
            let localized = private_keys_status_display(&self.state().private_keys);
            let text = if localized.trim().is_empty() {
                private_keys_import_error_display(view_error)
            } else {
                localized
            };
            messages.push(tidy_private_keys_error(&text));
        } else if let Some(error) = self
            .private_keys
            .inline_error
            .as_deref()
            .map(str::trim)
            .filter(|error| !error.is_empty())
        {
            // Prefer the Host-projected sentence when both exist (they describe
            // the same failed call; showing both duplicated the message and
            // squeezed the second copy into a zero-width flex row).
            messages.push(tidy_private_keys_error(error));
        }
        if messages.is_empty() {
            return None;
        }
        let mut block = div()
            .flex()
            .flex_col()
            .items_start()
            .gap_1()
            .w_full()
            .min_w_0()
            .flex_none();
        for message in messages {
            block = block.child(pk_error_line(&message, theme));
        }
        Some(block)
    }

    fn private_keys_rename_card(
        &self,
        view: &PrivateKeysView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let pending = self.private_keys.pending.is_some();
        let current = view
            .selected_row()
            .map(|row| row.label.clone())
            .unwrap_or_default();
        let input = self.private_keys_field(
            "private-keys-rename-input",
            private_keys_tr("New label"),
            &self.private_keys.rename,
            private_keys_tr("Enter a new label"),
            false,
            PrivateKeysFocus::RenameInput,
            theme,
            cx,
        );
        let mut body = div()
            .flex()
            .flex_col()
            .gap_3()
            .w_full()
            .px(px(settings_style::FORM_PAGE_PAD_X))
            .pb_6();
        if !current.is_empty() {
            body = body.child(pk_hint(pk_current_label_text(&current), theme));
        }
        body = body.child(settings_style::group(theme).child(input));
        if let Some(error) = self.private_keys_error_block("", theme) {
            body = body.child(error);
        }
        let cancel = pk_button(
            "private-keys-rename-cancel",
            SharedString::from(private_keys_tr("Cancel")),
            PrivateKeysButtonKind::Secondary,
            !pending,
            self.private_keys.focus == PrivateKeysFocus::RenameCancel,
            theme,
            cx,
            |this, _window, cx| {
                if this.private_keys.pending.is_none() {
                    this.private_keys.close_rename_prompt();
                    cx.notify();
                }
            },
        );
        let save = pk_button(
            "private-keys-rename-save",
            SharedString::from(private_keys_tr("Save")),
            PrivateKeysButtonKind::Primary,
            private_keys_rename_can_submit(view, &self.private_keys),
            self.private_keys.focus == PrivateKeysFocus::RenameSave,
            theme,
            cx,
            |this, window, cx| this.private_keys_rename_submit(window, cx),
        );
        let buttons = self.private_keys_dialog_buttons(theme, [cancel, save]);
        self.private_keys_dialog_shell(
            "private-keys-rename-card",
            private_keys_tr("Rename Private Key"),
            private_keys_tr("Rename Private Key"),
            520.0,
            PRIVATE_KEYS_RENAME_HEIGHT,
            theme,
            cx,
            "private-keys-rename-close",
            private_keys_tr("Close dialog"),
            |this, _window, cx| {
                if this.private_keys.pending.is_none() {
                    this.private_keys.close_rename_prompt();
                    cx.notify();
                }
            },
            body,
            buttons,
        )
    }

    fn private_keys_generate_card(
        &self,
        view: &PrivateKeysView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let pending = self.private_keys.pending.is_some();
        let focus = self.private_keys.focus;
        let mut body = div()
            .flex()
            .flex_col()
            .gap_3()
            .w_full()
            .px(px(settings_style::FORM_PAGE_PAD_X))
            .pb_6()
            .child(pk_hint(private_keys_tr("Create a new SSH key."), theme));
        let selected = view.normalized_algorithm_index().unwrap_or(-1);
        let mut chips = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .flex_1()
            .min_w_0();
        for (index, label) in view.keys_generate_algorithm_options.iter().enumerate() {
            let index_i32 = i32::try_from(index).unwrap_or(i32::MAX);
            chips = chips.child(pk_chip(
                SharedString::from(format!("private-keys-algorithm-{index}")),
                SharedString::from(label.clone()),
                selected == index_i32,
                focus == PrivateKeysFocus::GenAlgorithm,
                !pending,
                theme,
                cx,
                move |this, window, cx| this.private_keys_select_algorithm(index_i32, window, cx),
            ));
        }
        if view.keys_generate_algorithm_options.is_empty() {
            chips = chips.child(pk_hint(private_keys_tr("No algorithms available."), theme));
        }
        let mut form = settings_style::group(theme).child(settings_style::input_row(
            private_keys_tr("Algorithm"),
            "",
            false,
            chips,
            false,
            theme,
        ));
        form = form
            .child(settings_style::divider(theme))
            .child(self.private_keys_field(
                "private-keys-generate-label",
                private_keys_tr("Label"),
                &self.private_keys.generate_label.draft,
                private_keys_tr("Label, for example work-key"),
                false,
                PrivateKeysFocus::GenLabel,
                theme,
                cx,
            ))
            .child(settings_style::divider(theme))
            .child(self.private_keys_field(
                "private-keys-generate-comment",
                private_keys_tr("Comment"),
                &self.private_keys.generate_comment.draft,
                private_keys_tr("Optional comment"),
                false,
                PrivateKeysFocus::GenComment,
                theme,
                cx,
            ))
            .child(settings_style::divider(theme))
            .child(self.private_keys_field(
                "private-keys-generate-passphrase",
                private_keys_tr("Passphrase"),
                self.private_keys.generate_passphrase.as_str(),
                private_keys_tr("Passphrase (empty = unencrypted)"),
                true,
                PrivateKeysFocus::GenPassphrase,
                theme,
                cx,
            ))
            .child(settings_style::divider(theme))
            .child(self.private_keys_field(
                "private-keys-generate-confirm",
                private_keys_tr("Confirm passphrase"),
                self.private_keys.generate_confirm.as_str(),
                private_keys_tr("Enter the passphrase again"),
                true,
                PrivateKeysFocus::GenConfirm,
                theme,
                cx,
            ));
        body = body.child(form);
        if let Some(error) = self.private_keys_error_block(&view.keys_generate_error_text, theme) {
            body = body.child(error);
        }
        let cancel = pk_button(
            "private-keys-generate-cancel",
            SharedString::from(private_keys_tr("Cancel")),
            PrivateKeysButtonKind::Secondary,
            !pending,
            focus == PrivateKeysFocus::GenCancel,
            theme,
            cx,
            |this, window, cx| this.private_keys_cancel_dialog(window, cx),
        );
        let generate = pk_button(
            "private-keys-generate-submit",
            SharedString::from(private_keys_tr(
                if pending && self.private_keys.pending == Some(PrivateKeysPending::Generate) {
                    "Generating..."
                } else {
                    "Generate"
                },
            )),
            PrivateKeysButtonKind::Primary,
            private_keys_generate_submit_enabled(view, pending),
            focus == PrivateKeysFocus::GenSubmit,
            theme,
            cx,
            |this, window, cx| this.private_keys_generate(window, cx),
        );
        let buttons = self.private_keys_dialog_buttons(theme, [cancel, generate]);
        self.private_keys_dialog_shell(
            "private-keys-generate-card",
            private_keys_tr("Generate Private Key"),
            private_keys_tr("Generate Private Key"),
            580.0,
            PRIVATE_KEYS_GENERATE_HEIGHT,
            theme,
            cx,
            "private-keys-generate-close",
            private_keys_tr("Close dialog"),
            |this, window, cx| this.private_keys_cancel_dialog(window, cx),
            body,
            buttons,
        )
    }

    fn private_keys_generate_result_card(
        &self,
        view: &PrivateKeysView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let pending = self.private_keys.pending.is_some();
        let focus = self.private_keys.focus;
        let label = private_keys_generated_label_display(view);
        let fingerprint = private_keys_generated_fingerprint_display(view);
        let mut body = div()
            .flex()
            .flex_col()
            .gap_3()
            .w_full()
            .px(px(settings_style::FORM_PAGE_PAD_X))
            .pb_6()
            .child(pk_hint(
                private_keys_tr("Copy the public key for your servers."),
                theme,
            ));
        let mut info = settings_style::group(theme);
        let mut has_info = false;
        if !label.is_empty() {
            info = info.child(pk_form_info_row(
                private_keys_tr("Label"),
                &label,
                false,
                theme,
            ));
            has_info = true;
        }
        if !fingerprint.is_empty() {
            if has_info {
                info = info.child(settings_style::divider(theme));
            }
            info = info.child(pk_form_info_row(
                private_keys_tr("Fingerprint"),
                &fingerprint,
                true,
                theme,
            ));
            has_info = true;
        }
        if has_info {
            body = body.child(info);
        }
        let key_card = settings_style::group(theme).child(pk_form_key_text(
            &view.keys_generate_public_key_text,
            private_keys_tr("No public key."),
            theme,
        ));
        body = body.child(settings_style::form_section(
            private_keys_tr("Public key"),
            "",
            key_card,
            theme,
        ));
        if let Some(error) = self.private_keys_error_block("", theme) {
            body = body.child(error);
        }
        let copy = pk_button(
            "private-keys-generate-copy",
            SharedString::from(if self.private_keys.copy_feedback {
                private_keys_tr("Copied public key")
            } else {
                private_keys_tr("Copy public key")
            }),
            PrivateKeysButtonKind::Secondary,
            !pending && !view.keys_generate_public_key_text.is_empty(),
            focus == PrivateKeysFocus::GenCopy,
            theme,
            cx,
            |this, _window, cx| {
                cx.stop_propagation();
                this.private_keys_copy_generated_public_key(cx);
            },
        );
        let done = pk_button(
            "private-keys-generate-done",
            SharedString::from(private_keys_tr("Done")),
            PrivateKeysButtonKind::Primary,
            !pending,
            focus == PrivateKeysFocus::GenDone,
            theme,
            cx,
            |this, window, cx| this.private_keys_finish_generate(window, cx),
        );
        let buttons = self.private_keys_dialog_buttons(theme, [copy, done]);
        self.private_keys_dialog_shell(
            "private-keys-generate-result-card",
            pk_literal("私钥已生成", "Private key generated"),
            private_keys_tr("Generated key"),
            580.0,
            PRIVATE_KEYS_GENERATE_RESULT_HEIGHT,
            theme,
            cx,
            "private-keys-generate-result-close",
            private_keys_tr("Close dialog"),
            |this, window, cx| this.private_keys_cancel_dialog(window, cx),
            body,
            buttons,
        )
    }

    fn private_keys_import_card(
        &self,
        view: &PrivateKeysView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let pending = self.private_keys.pending.is_some();
        let focus = self.private_keys.focus;
        let tab = view.normalized_import_tab();
        let submit_enabled = private_keys_import_submit_enabled(view, &self.private_keys);
        let mut body = div()
            .flex()
            .flex_col()
            .gap_3()
            .w_full()
            .px(px(settings_style::FORM_PAGE_PAD_X))
            .pb_6()
            .child(pk_hint(
                private_keys_tr("Import an OpenSSH private key from a file path or pasted text."),
                theme,
            ));
        let mut tabs = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .w_full()
            .flex_none()
            .child(pk_chip(
                SharedString::from("private-keys-import-tab-file"),
                SharedString::from(private_keys_tr("File")),
                tab == 0,
                focus == PrivateKeysFocus::ImportFileTab,
                !pending,
                theme,
                cx,
                |this, window, cx| this.private_keys_select_import_tab(0, window, cx),
            ))
            .child(pk_chip(
                SharedString::from("private-keys-import-tab-paste"),
                SharedString::from(private_keys_tr("Paste")),
                tab == 1,
                focus == PrivateKeysFocus::ImportPasteTab,
                !pending,
                theme,
                cx,
                |this, window, cx| this.private_keys_select_import_tab(1, window, cx),
            ));
        tabs = tabs.child(pk_hint(
            if tab == 1 {
                pk_literal(
                    "粘贴的私钥文本以掩码保存在本地只写缓冲并发送给宿主，不会明文显示。",
                    "Pasted key text stays masked in a local write-only buffer and is sent to the Host; it is never shown in plain text.",
                )
            } else {
                pk_literal(
                    "私钥由宿主从文件路径读取并托管；口令仅保存在本地只写缓冲。",
                    "The Host reads and manages the key from the file path; the passphrase stays in a local write-only buffer.",
                )
            },
            theme,
        )
        .flex_1()
        .min_w_0());
        let mut form = settings_style::group(theme).child(
            div()
                .flex()
                .flex_none()
                .w_full()
                .px(px(16.0))
                .py_2p5()
                .child(tabs),
        );
        form = form
            .child(settings_style::divider(theme))
            .child(self.private_keys_field(
                "private-keys-import-label",
                private_keys_tr("Label"),
                &self.private_keys.import_label.draft,
                private_keys_tr("Label, for example work-key"),
                false,
                PrivateKeysFocus::ImportLabel,
                theme,
                cx,
            ));
        form = form
            .child(settings_style::divider(theme))
            .child(self.private_keys_field(
                "private-keys-import-passphrase",
                private_keys_tr("Passphrase"),
                self.private_keys.import_passphrase.as_str(),
                private_keys_tr("Passphrase for the imported key"),
                true,
                PrivateKeysFocus::ImportPassphrase,
                theme,
                cx,
            ));
        let remember_block = div()
            .flex()
            .flex_col()
            .gap_1()
            .w_full()
            .flex_none()
            .px(px(16.0))
            .py_2p5()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .w_full()
                    .flex_none()
                    .child(pk_chip(
                        SharedString::from("private-keys-import-remember"),
                        SharedString::from(if view.private_keys_remember_import_passphrase {
                            format!("✓ {}", private_keys_tr("Remember passphrase"))
                        } else {
                            private_keys_tr("Remember passphrase").to_owned()
                        }),
                        view.private_keys_remember_import_passphrase,
                        focus == PrivateKeysFocus::ImportRemember,
                        !pending,
                        theme,
                        cx,
                        |this, window, cx| {
                            this.private_keys_focus(PrivateKeysFocus::ImportRemember, cx);
                            this.private_keys_toggle_remember_import(window, cx);
                        },
                    ))
                    .child(pk_badge_dyn(
                        private_keys_tr(if view.private_keys_remember_import_passphrase {
                            "Remember passphrase checked"
                        } else {
                            "Remember passphrase unchecked"
                        }),
                        view.private_keys_remember_import_passphrase,
                        theme,
                    )),
            )
            .child(pk_hint(
                private_keys_tr("Remember stores the passphrase for this key."),
                theme,
            ));
        form = form
            .child(settings_style::divider(theme))
            .child(remember_block);
        if tab == 0 {
            let path_hint = if view.private_keys_import_enabled {
                pk_hint(
                    pk_literal(
                        "导入按钮已启用（宿主报告路径非空）。",
                        "Import is enabled because the Host reports a non-empty path.",
                    ),
                    theme,
                )
            } else {
                pk_hint(
                    pk_literal(
                        "请输入私钥文件路径；宿主报告路径为空时不会导入。",
                        "Enter a private key file path; nothing is imported while the Host reports an empty path.",
                    ),
                    theme,
                )
            };
            form = form
                .child(settings_style::divider(theme))
                .child(self.private_keys_field(
                    "private-keys-import-path",
                    private_keys_tr("Path"),
                    &self.private_keys.import_path.draft,
                    private_keys_tr("Enter or paste the private key file path"),
                    false,
                    PrivateKeysFocus::ImportPath,
                    theme,
                    cx,
                ))
                .child(settings_style::divider(theme))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .w_full()
                        .px(px(16.0))
                        .pb_2p5()
                        .child(path_hint),
                );
        } else {
            let masked = self.private_keys.import_paste.masked_multiline_preview();
            let focused = focus == PrivateKeysFocus::ImportPasteText;
            let caret = self.private_keys.import_paste_caret;
            let mut area = div()
                .id("private-keys-import-paste")
                .role(Role::TextInput)
                .aria_label(private_keys_tr("Private key text"))
                .aria_placeholder(private_keys_tr(
                    "Paste OpenSSH private key text (local masked buffer)",
                ))
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .min_h(px(132.0))
                .p_2()
                .rounded(px(settings_style::FORM_RADIUS))
                .bg(theme.input_bg)
                .border_1()
                .border_color(if focused {
                    theme.focus_ring
                } else {
                    theme.input_border
                })
                .cursor_text()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _ev, _window, cx| {
                        cx.stop_propagation();
                        this.private_keys_focus(PrivateKeysFocus::ImportPasteText, cx);
                        // The masked area has no hit-testable glyphs; a click
                        // focuses it with the caret at the end of the buffer.
                        this.private_keys.import_paste_caret =
                            Caret::end_of(this.private_keys.import_paste.as_str());
                        cx.notify();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, ev: &gpui::MouseDownEvent, _window, cx| {
                        cx.stop_propagation();
                        this.private_keys_focus(PrivateKeysFocus::ImportPasteText, cx);
                        this.open_text_context_menu(
                            crate::view::text_context_menu::TextMenuTarget::PrivateKeysField,
                            ev.position.x.as_f32(),
                            ev.position.y.as_f32(),
                            cx,
                        );
                    }),
                );
            if masked.is_empty() {
                let placeholder = div()
                    .text_size(px(13.0))
                    .text_color(theme.text_muted)
                    .whitespace_normal()
                    .child(private_keys_tr(
                        "Paste OpenSSH private key text (local masked buffer)",
                    ));
                if focused {
                    area = area.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .min_h(px(18.0))
                            .font_family("Consolas")
                            .child(div().flex_none().w(px(1.0)).h(px(16.0)).bg(theme.accent))
                            .child(placeholder),
                    );
                } else {
                    area = area.child(placeholder);
                }
            } else {
                area = area.child(
                    text_edit::multiline_with_caret(
                        &masked,
                        caret,
                        12.0,
                        theme.text_primary,
                        theme.accent,
                        theme.accent.opacity(0.32),
                    )
                    .font_family("Consolas"),
                );
            }
            form = form.child(settings_style::divider(theme)).child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .w_full()
                    .flex_none()
                    .px(px(16.0))
                    .py_2p5()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(theme.text_primary)
                            .child(private_keys_tr("Private key text")),
                    )
                    .child(area),
            );
        }
        body = body.child(form);
        if let Some(error) = self.private_keys_error_block(&view.keys_import_error_text, theme) {
            body = body.child(error);
        }
        let cancel = pk_button(
            "private-keys-import-cancel",
            SharedString::from(private_keys_tr("Cancel")),
            PrivateKeysButtonKind::Secondary,
            !pending,
            focus == PrivateKeysFocus::ImportCancel,
            theme,
            cx,
            |this, window, cx| this.private_keys_cancel_dialog(window, cx),
        );
        let import = pk_button(
            "private-keys-import-submit",
            SharedString::from(private_keys_tr(
                if pending && self.private_keys.pending == Some(PrivateKeysPending::Import) {
                    "Importing..."
                } else {
                    "Import"
                },
            )),
            PrivateKeysButtonKind::Primary,
            submit_enabled,
            focus == PrivateKeysFocus::ImportSubmit,
            theme,
            cx,
            |this, window, cx| this.private_keys_import(window, cx),
        );
        let buttons = self.private_keys_dialog_buttons(theme, [cancel, import]);
        self.private_keys_dialog_shell(
            "private-keys-import-card",
            private_keys_tr("Import Private Key"),
            private_keys_tr("Import Private Key"),
            620.0,
            PRIVATE_KEYS_IMPORT_HEIGHT,
            theme,
            cx,
            "private-keys-import-close",
            private_keys_tr("Close dialog"),
            |this, window, cx| this.private_keys_cancel_dialog(window, cx),
            body,
            buttons,
        )
    }

    fn private_keys_export_card(
        &self,
        view: &PrivateKeysView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let pending = self.private_keys.pending.is_some();
        let focus = self.private_keys.focus;
        let copy_enabled = !pending && !view.keys_export_public_key_text.is_empty();
        let mut body = div()
            .flex()
            .flex_col()
            .gap_3()
            .w_full()
            .px(px(settings_style::FORM_PAGE_PAD_X))
            .pb_6()
            .child(pk_hint(
                private_keys_tr("Exports only the public key; the private key stays on the Host."),
                theme,
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .w_full()
                    .flex_none()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .w_full()
                            .flex_none()
                            .child(pk_section_title(private_keys_tr("Public key"), theme))
                            .child(pk_button(
                                "private-keys-export-copy",
                                SharedString::from(if self.private_keys.copy_feedback {
                                    private_keys_tr("Copied public key")
                                } else {
                                    private_keys_tr("Copy")
                                }),
                                PrivateKeysButtonKind::Secondary,
                                copy_enabled,
                                false,
                                theme,
                                cx,
                                |this, _window, cx| {
                                    cx.stop_propagation();
                                    this.private_keys_copy_export_public_key(cx);
                                },
                            )),
                    )
                    .child(settings_style::group(theme).child(pk_form_key_text(
                        &view.keys_export_public_key_text,
                        private_keys_tr("No public key."),
                        theme,
                    ))),
            )
            .child(settings_style::group(theme).child(self.private_keys_field(
                "private-keys-export-path",
                private_keys_tr("Path"),
                &self.private_keys.export_path.draft,
                private_keys_tr("Enter the export destination path"),
                false,
                PrivateKeysFocus::ExportPath,
                theme,
                cx,
            )));
        if let Some(error) = self.private_keys_error_block(&view.keys_export_error_text, theme) {
            body = body.child(error);
        }
        let cancel = pk_button(
            "private-keys-export-cancel",
            SharedString::from(private_keys_tr("Cancel")),
            PrivateKeysButtonKind::Secondary,
            !pending,
            focus == PrivateKeysFocus::ExportCancel,
            theme,
            cx,
            |this, window, cx| this.private_keys_cancel_dialog(window, cx),
        );
        let export = pk_button(
            "private-keys-export-submit",
            SharedString::from(private_keys_tr(
                if pending && self.private_keys.pending == Some(PrivateKeysPending::Export) {
                    "Exporting..."
                } else {
                    "Export"
                },
            )),
            PrivateKeysButtonKind::Primary,
            private_keys_export_submit_enabled(view, pending),
            focus == PrivateKeysFocus::ExportSubmit,
            theme,
            cx,
            |this, window, cx| this.private_keys_export(window, cx),
        );
        let buttons = self.private_keys_dialog_buttons(theme, [cancel, export]);
        self.private_keys_dialog_shell(
            "private-keys-export-card",
            private_keys_tr("Export Public Key"),
            private_keys_tr("Export Public Key"),
            540.0,
            PRIVATE_KEYS_EXPORT_HEIGHT,
            theme,
            cx,
            "private-keys-export-close",
            private_keys_tr("Close dialog"),
            |this, window, cx| this.private_keys_cancel_dialog(window, cx),
            body,
            buttons,
        )
    }

    fn private_keys_deploy_card(
        &self,
        view: &PrivateKeysView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let pending = self.private_keys.pending.is_some();
        let focus = self.private_keys.focus;
        let mut body = div()
            .flex()
            .flex_col()
            .gap_3()
            .w_full()
            .px(px(settings_style::FORM_PAGE_PAD_X))
            .pb_6()
            .child(pk_hint(
                private_keys_tr("Append the public key to a live SSH session."),
                theme,
            ));
        let mut form = settings_style::group(theme);
        let mut has_info = false;
        if !view.keys_deploy_key_label_text.is_empty() {
            form = form.child(pk_form_info_row(
                private_keys_tr("Key label"),
                &view.keys_deploy_key_label_text,
                false,
                theme,
            ));
            has_info = true;
        }
        if !view.private_keys_deploy_summary_text.trim().is_empty() {
            if has_info {
                form = form.child(settings_style::divider(theme));
            }
            form = form.child(pk_form_info_row(
                private_keys_tr("Deploy summary"),
                &private_keys_deploy_summary_display(&view.private_keys_deploy_summary_text),
                false,
                theme,
            ));
            has_info = true;
        }
        let selected_target = view.normalized_deploy_target_index();
        let mut chips = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_2()
            .flex_1()
            .min_w_0();
        for (index, label) in view.keys_deploy_target_options.iter().enumerate() {
            let index_i32 = i32::try_from(index).unwrap_or(i32::MAX);
            chips = chips.child(pk_chip(
                SharedString::from(format!("private-keys-deploy-target-{index}")),
                SharedString::from(label.clone()),
                selected_target == Some(index_i32),
                focus == PrivateKeysFocus::DeployTarget,
                !pending,
                theme,
                cx,
                move |this, window, cx| {
                    this.private_keys_select_deploy_target(index_i32, window, cx)
                },
            ));
        }
        if view.keys_deploy_target_options.is_empty() {
            chips = chips.child(pk_hint(
                private_keys_tr("No live SSH session is available to deploy to."),
                theme,
            ));
        }
        if has_info {
            form = form.child(settings_style::divider(theme));
        }
        form = form.child(settings_style::input_row(
            private_keys_tr("Deploy target"),
            "",
            false,
            chips,
            false,
            theme,
        ));
        body = body.child(form);
        if !view.private_keys_deploy_command_text.trim().is_empty() {
            let command_card = settings_style::group(theme).child(pk_form_key_text(
                &view.private_keys_deploy_command_text,
                "",
                theme,
            ));
            body = body.child(settings_style::form_section(
                private_keys_tr("Deploy command"),
                "",
                command_card,
                theme,
            ));
        }
        if let Some(error) = self.private_keys_error_block(&view.keys_deploy_error_text, theme) {
            body = body.child(error);
        }
        let cancel = pk_button(
            "private-keys-deploy-cancel",
            SharedString::from(private_keys_tr("Cancel")),
            PrivateKeysButtonKind::Secondary,
            !pending,
            focus == PrivateKeysFocus::DeployCancel,
            theme,
            cx,
            |this, window, cx| this.private_keys_cancel_dialog(window, cx),
        );
        let deploy = pk_button(
            "private-keys-deploy-submit",
            SharedString::from(private_keys_tr(
                if pending && self.private_keys.pending == Some(PrivateKeysPending::DeployConfirm) {
                    "Deploying..."
                } else {
                    "Deploy"
                },
            )),
            PrivateKeysButtonKind::Primary,
            private_keys_deploy_submit_enabled(view, pending),
            focus == PrivateKeysFocus::DeploySubmit,
            theme,
            cx,
            |this, window, cx| this.private_keys_deploy_confirm(window, cx),
        );
        let buttons = self.private_keys_dialog_buttons(theme, [cancel, deploy]);
        self.private_keys_dialog_shell(
            "private-keys-deploy-card",
            private_keys_tr("Deploy Private Key"),
            private_keys_tr("Deploy Private Key"),
            600.0,
            PRIVATE_KEYS_DEPLOY_HEIGHT,
            theme,
            cx,
            "private-keys-deploy-close",
            private_keys_tr("Close dialog"),
            |this, window, cx| this.private_keys_cancel_dialog(window, cx),
            body,
            buttons,
        )
    }

    /// Red remove confirmation. The destructive button is a mouse-only control:
    /// no keyboard path reaches `private_keys_commit_remove`.
    fn private_keys_remove_card(
        &self,
        view: &PrivateKeysView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let pending = self.private_keys.pending.is_some();
        let mut body = div()
            .id("private-keys-remove-body")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_3()
            .w_full()
            .px(px(settings_style::FORM_PAGE_PAD_X))
            .pb_6()
            .overflow_y_scroll()
            .child(pk_hint(
                private_keys_tr("This cannot be undone. Saved sessions keep their settings."),
                theme,
            ));
        if !view.private_keys_remove_warning_text.trim().is_empty() {
            body = body.child(pk_error_line(
                &private_keys_remove_warning_display(&view.private_keys_remove_warning_text),
                theme,
            ));
        }
        if let Some(error) = self.private_keys_error_block("", theme) {
            body = body.child(error);
        }
        let cancel = pk_button(
            "private-keys-remove-cancel",
            SharedString::from(private_keys_tr("Cancel")),
            PrivateKeysButtonKind::Secondary,
            !pending,
            false,
            theme,
            cx,
            |this, window, cx| this.private_keys_cancel_remove(window, cx),
        );
        // The red button is deliberately not focusable and has no keyboard
        // activation path: only this mouse-down listener can confirm.
        let remove = pk_button(
            "private-keys-remove-confirm",
            SharedString::from(private_keys_tr("Remove")),
            PrivateKeysButtonKind::Critical,
            private_keys_remove_confirm_enabled(view, pending),
            false,
            theme,
            cx,
            |this, window, cx| this.private_keys_commit_remove(window, cx),
        );
        let buttons = self.private_keys_dialog_buttons(theme, [cancel, remove]);
        let pending_label =
            pending && self.private_keys.pending == Some(PrivateKeysPending::RemoveConfirm);
        let compact_title = if pending_label {
            private_keys_tr("Removing...")
        } else {
            private_keys_tr("Remove Private Key")
        };
        let header = settings_style::form_page_header(compact_title, "", theme);
        let card = pk_card_mouse(
            div()
                .id("private-keys-remove-card")
                .role(Role::AlertDialog)
                .aria_label(private_keys_tr("Remove Private Key"))
                .occlude()
                .flex()
                .flex_col()
                .max_w_full()
                .max_h_full()
                .overflow_hidden()
                // Task-86: full-bleed native confirm (OS titlebar only,
                // compact sub-layer title row above the body).
                .when(self.tool_kind.is_some(), |el| {
                    el.flex_1()
                        .w_full()
                        .min_h_0()
                        .bg(theme.window_bg)
                        .rounded(px(0.0))
                        .border_0()
                        .shadow_none()
                })
                .when(self.tool_kind.is_none(), |el| {
                    el.w(px(520.0))
                        .h(px(PRIVATE_KEYS_REMOVE_HEIGHT))
                        .rounded_lg()
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.overlay_bg)
                        .shadow_lg()
                })
                .when(self.tool_kind.is_none(), |el| {
                    el.child(
                        div()
                            .flex_none()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .w_full()
                            .px(px(settings_style::FORM_PAGE_PAD_X))
                            .pt(px(24.0))
                            .pb_4()
                            .child(
                                div()
                                    .text_size(px(22.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.critical)
                                    .child(private_keys_tr(if pending_label {
                                        "Removing..."
                                    } else {
                                        "Remove Private Key"
                                    })),
                            )
                            .child(pk_close_button(
                                "private-keys-remove-close",
                                private_keys_tr("Close remove confirmation"),
                                !pending,
                                theme,
                                cx,
                                |this, window, cx| this.private_keys_cancel_remove(window, cx),
                            )),
                    )
                })
                .when(self.tool_kind.is_some(), |el| el.child(header))
                .child(body)
                .child(div().flex_none().w_full().h(px(1.0)).bg(theme.border))
                .child(buttons),
            cx,
        );
        // The red control stays mouse-only: nothing in the key handler /
        // focus model references `private_keys_commit_remove`.
        card
    }
}

/// Transparent full-window click-catcher behind the open row menu: a left or
/// right click outside the card dismisses the menu without reaching the
/// manager behind it. Painted through `deferred` + `anchored` (window
/// coordinates, viewport-sized) so the tool window's root inset / clip mask
/// cannot shift or clip it.
fn private_keys_row_menu_scrim(
    menu: &PrivateKeysRowMenu,
    cx: &mut Context<ShellView>,
) -> AnyElement {
    let scrim = div()
        .id("private-keys-row-menu-scrim")
        .occlude()
        .w(px(menu.viewport_width.max(1.0)))
        .h(px(menu.viewport_height.max(1.0)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _ev, _window, cx| {
                cx.stop_propagation();
                this.private_keys.close_row_menu();
                cx.notify();
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, _ev, _window, cx| {
                cx.stop_propagation();
                this.private_keys.close_row_menu();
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

#[cfg(test)]
mod tests {
    use super::*;

    fn method_and_args(action: &ShellAction) -> (&'static str, Vec<HostArg>) {
        match action {
            ShellAction::HostUiCall { method, args } => (*method, args.clone()),
            other => panic!("expected HostUiCall, got {other:?}"),
        }
    }

    fn row(id: &str, label: &str, selected: bool) -> PrivateKeyRowData {
        PrivateKeyRowData {
            id: id.to_owned(),
            label: label.to_owned(),
            algorithm: "ssh-ed25519".to_owned(),
            fingerprint: format!("SHA256:{id}"),
            passphrase_stored: false,
            material_present: true,
            used_by: "no saved session".to_owned(),
            selected,
        }
    }

    fn manager_view() -> PrivateKeysView {
        let mut view = PrivateKeysView::default();
        view.private_keys_modal_visible = true;
        view.private_keys_rows = vec![
            row("key-1", "Work key", true),
            row("key-2", "Personal key", false),
        ];
        view.private_keys_selected_index = 0;
        view.private_keys_summary_text = "2 key(s) · 0 passphrase saved · 0 referenced".to_owned();
        view.private_keys_details_text = "Label: Work key".to_owned();
        view.private_keys_public_key_text = "ssh-ed25519 AAAAC3Nza work".to_owned();
        view.private_keys_passphrase_manage_enabled = true;
        view.private_keys_status_kind_text = "private-key-selected".to_owned();
        view.private_keys_status_text = "Selected managed key `Work key`.".to_owned();
        view.private_keys_status_param_1_text = "Work key".to_owned();
        view.keys_generate_algorithm_options = vec!["ED25519".to_owned(), "RSA".to_owned()];
        view.keys_export_public_key_text = "ssh-ed25519 AAAAC3Nza work".to_owned();
        view
    }

    fn generate_view() -> PrivateKeysView {
        let mut view = manager_view();
        view.keys_generate_visible = true;
        view.keys_generate_label_text = "generated".to_owned();
        view.keys_generate_comment_text = "comment".to_owned();
        view
    }

    fn generate_result_view() -> PrivateKeysView {
        let mut view = generate_view();
        view.keys_generate_result_visible = true;
        view.keys_generate_public_key_text = "ssh-ed25519 AAAAgenerated".to_owned();
        view.keys_generate_fingerprint_text = "SHA256:generated".to_owned();
        view.keys_generate_result_label_text = "generated".to_owned();
        view
    }

    fn import_view(tab: i32) -> PrivateKeysView {
        let mut view = manager_view();
        view.keys_import_visible = true;
        view.keys_import_tab = tab;
        view
    }

    fn export_view() -> PrivateKeysView {
        let mut view = manager_view();
        view.keys_export_visible = true;
        view.keys_export_path_text = "C:/cfg/Work key.pub".to_owned();
        view
    }

    fn deploy_view() -> PrivateKeysView {
        let mut view = manager_view();
        view.private_keys_deploy_confirm_visible = true;
        view.keys_deploy_target_options =
            vec!["alice@alpha:22".to_owned(), "bob@beta:2222".to_owned()];
        view.keys_deploy_target_index = 0;
        view.keys_deploy_key_label_text = "Work key".to_owned();
        view.private_keys_deploy_summary_text = "Ready to deploy to alice@alpha:22.".to_owned();
        view.private_keys_deploy_command_text =
            "mkdir -p ~/.ssh && append-authorized-key".to_owned();
        view
    }

    fn remove_confirm_view() -> PrivateKeysView {
        let mut view = manager_view();
        view.private_keys_remove_confirm_visible = true;
        view.private_keys_remove_warning_text =
            "Confirm removal of `Work key`; used by: saved session alpha.".to_owned();
        view
    }

    fn synced(view: &PrivateKeysView) -> PrivateKeysState {
        let mut state = PrivateKeysState::default();
        state.sync(view);
        state
    }

    fn mods(shift: bool) -> PrivateKeysKeyMods {
        PrivateKeysKeyMods {
            control: false,
            alt: false,
            shift,
            platform: false,
        }
    }

    fn ctrl() -> PrivateKeysKeyMods {
        PrivateKeysKeyMods {
            control: true,
            alt: false,
            shift: false,
            platform: false,
        }
    }

    fn key_char(key: &str) -> Option<&str> {
        (key.chars().count() == 1).then_some(key)
    }

    fn intent(view: &PrivateKeysView, state: &PrivateKeysState, key: &str) -> PrivateKeysKeyIntent {
        private_keys_key_intent(view, state, key, key_char(key), false, mods(false))
    }

    fn intent_shift(
        view: &PrivateKeysView,
        state: &PrivateKeysState,
        key: &str,
    ) -> PrivateKeysKeyIntent {
        private_keys_key_intent(view, state, key, key_char(key), false, mods(true))
    }

    fn intent_mods(
        view: &PrivateKeysView,
        state: &PrivateKeysState,
        key: &str,
        mods: PrivateKeysKeyMods,
    ) -> PrivateKeysKeyIntent {
        private_keys_key_intent(view, state, key, key_char(key), false, mods)
    }

    // -----------------------------------------------------------------------
    // Projection mapping + layer selection
    // -----------------------------------------------------------------------

    #[test]
    fn projection_defaults_to_hidden_and_empty() {
        let view = PrivateKeysView::default();
        assert!(!view.visible());
        assert!(!view.private_keys_modal_visible);
        assert!(view.private_keys_rows.is_empty());
        assert_eq!(view.private_keys_selected_index, 0);
        assert_eq!(view.active_layer(), PrivateKeysLayer::Hidden);
        assert!(!view.has_selection());
        assert!(view.selected_position().is_none());
        assert!(view.keys_generate_algorithm_options.is_empty());
        assert_eq!(view.normalized_import_tab(), 0);
        assert!(view.normalized_deploy_target_index().is_none());
        assert_eq!(view.normalized_algorithm_index(), None);
        // A stray sub-dialog flag while the manager is hidden stays Hidden.
        let mut stray = view;
        stray.private_keys_remove_confirm_visible = true;
        stray.keys_generate_visible = true;
        stray.keys_import_visible = true;
        stray.keys_export_visible = true;
        stray.private_keys_deploy_confirm_visible = true;
        assert_eq!(stray.active_layer(), PrivateKeysLayer::Hidden);
    }

    #[test]
    fn from_projection_maps_all_48_fields_and_rows() {
        let json = r#"{
            "private_keys_modal_visible": true,
            "private_keys_rows": [
                {"id":"k1","label":"Work","algorithm":"ssh-ed25519","fingerprint":"SHA256:a","passphrase_stored":true,"material_present":true,"used_by":"alpha","selected":false},
                {"id":"k2","label":"Home","algorithm":"ssh-rsa","fingerprint":"SHA256:b","passphrase_stored":false,"material_present":false,"used_by":"no saved session","selected":true}
            ],
            "private_keys_selected_index": 1,
            "private_keys_summary_text": "SUMMARY",
            "private_keys_details_text": "DETAILS",
            "private_keys_public_key_text": "PUBLIC",
            "private_keys_test_result_text": "TEST-RESULT",
            "private_keys_status_text": "STATUS",
            "private_keys_status_kind_text": "private-key-test-passed",
            "private_keys_status_param_1_text": "P1",
            "private_keys_status_param_2_text": "P2",
            "private_keys_remove_confirm_visible": true,
            "private_keys_deploy_confirm_visible": true,
            "private_keys_deploy_command_text": "COMMAND",
            "private_keys_deploy_summary_text": "DEPLOY-SUMMARY",
            "private_keys_remove_warning_text": "WARNING",
            "private_keys_import_label_text": "IMPORT-LABEL",
            "private_keys_import_path_text": "IMPORT-PATH",
            "private_keys_import_passphrase_text": "SHOULD-NEVER-CROSS",
            "private_keys_remember_import_passphrase": true,
            "private_keys_import_enabled": true,
            "private_keys_passphrase_text": "SHOULD-NEVER-CROSS",
            "private_keys_passphrase_stored": true,
            "private_keys_passphrase_manage_enabled": true,
            "keys_generate_visible": true,
            "keys_generate_result_visible": true,
            "keys_generate_algorithm_index": 1,
            "keys_generate_algorithm_options": ["ED25519", "RSA"],
            "keys_generate_label_text": "GEN-LABEL",
            "keys_generate_comment_text": "GEN-COMMENT",
            "keys_generate_passphrase_text": "SHOULD-NEVER-CROSS",
            "keys_generate_confirm_text": "SHOULD-NEVER-CROSS",
            "keys_generate_error_text": "GEN-ERROR",
            "keys_generate_public_key_text": "GEN-PUBLIC",
            "keys_generate_fingerprint_text": "GEN-FINGERPRINT",
            "keys_generate_result_label_text": "GEN-RESULT-LABEL",
            "keys_import_visible": true,
            "keys_import_tab": 1,
            "keys_import_paste_text": "SHOULD-NEVER-CROSS",
            "keys_import_error_text": "IMPORT-ERROR",
            "keys_export_visible": true,
            "keys_export_path_text": "EXPORT-PATH",
            "keys_export_public_key_text": "EXPORT-PUBLIC",
            "keys_export_error_text": "EXPORT-ERROR",
            "keys_deploy_target_options": ["alice@alpha:22", "bob@beta:2222"],
            "keys_deploy_target_index": 1,
            "keys_deploy_key_label_text": "DEPLOY-KEY",
            "keys_deploy_error_text": "DEPLOY-ERROR"
        }"#;
        let projection = ShellProjection::from_json(json).expect("projection parses");
        let view = PrivateKeysView::from_projection(&projection);

        // private_keys_* (24)
        assert!(view.private_keys_modal_visible);
        assert_eq!(view.private_keys_rows.len(), 2);
        assert_eq!(view.private_keys_rows[0].id, "k1");
        assert_eq!(view.private_keys_rows[0].label, "Work");
        assert_eq!(view.private_keys_rows[0].algorithm, "ssh-ed25519");
        assert_eq!(view.private_keys_rows[0].fingerprint, "SHA256:a");
        assert!(view.private_keys_rows[0].passphrase_stored);
        assert!(view.private_keys_rows[0].material_present);
        assert_eq!(view.private_keys_rows[0].used_by, "alpha");
        assert!(!view.private_keys_rows[0].selected);
        assert_eq!(view.private_keys_rows[1].id, "k2");
        assert!(!view.private_keys_rows[1].passphrase_stored);
        assert!(!view.private_keys_rows[1].material_present);
        assert!(view.private_keys_rows[1].selected);
        assert_eq!(view.private_keys_selected_index, 1);
        assert_eq!(view.private_keys_summary_text, "SUMMARY");
        assert_eq!(view.private_keys_details_text, "DETAILS");
        assert_eq!(view.private_keys_public_key_text, "PUBLIC");
        assert_eq!(view.private_keys_test_result_text, "TEST-RESULT");
        assert_eq!(view.private_keys_status_text, "STATUS");
        assert_eq!(
            view.private_keys_status_kind_text,
            "private-key-test-passed"
        );
        assert_eq!(view.private_keys_status_param_1_text, "P1");
        assert_eq!(view.private_keys_status_param_2_text, "P2");
        assert!(view.private_keys_remove_confirm_visible);
        assert!(view.private_keys_deploy_confirm_visible);
        assert_eq!(view.private_keys_deploy_command_text, "COMMAND");
        assert_eq!(view.private_keys_deploy_summary_text, "DEPLOY-SUMMARY");
        assert_eq!(view.private_keys_remove_warning_text, "WARNING");
        assert_eq!(view.private_keys_import_label_text, "IMPORT-LABEL");
        assert_eq!(view.private_keys_import_path_text, "IMPORT-PATH");
        // Every projection field is mirrored verbatim (the real Host always
        // projects the secret fields as "", and the card never renders these
        // projected strings: secret inputs render the local RedactedText
        // buffers only).
        assert_eq!(
            view.private_keys_import_passphrase_text,
            "SHOULD-NEVER-CROSS"
        );
        assert!(view.private_keys_remember_import_passphrase);
        assert!(view.private_keys_import_enabled);
        assert_eq!(view.private_keys_passphrase_text, "SHOULD-NEVER-CROSS");
        assert!(view.private_keys_passphrase_stored);
        assert!(view.private_keys_passphrase_manage_enabled);
        // keys_generate_* (12)
        assert!(view.keys_generate_visible);
        assert!(view.keys_generate_result_visible);
        assert_eq!(view.keys_generate_algorithm_index, 1);
        assert_eq!(
            view.keys_generate_algorithm_options,
            vec!["ED25519".to_owned(), "RSA".to_owned()]
        );
        assert_eq!(view.keys_generate_label_text, "GEN-LABEL");
        assert_eq!(view.keys_generate_comment_text, "GEN-COMMENT");
        assert_eq!(view.keys_generate_passphrase_text, "SHOULD-NEVER-CROSS");
        assert_eq!(view.keys_generate_confirm_text, "SHOULD-NEVER-CROSS");
        assert_eq!(view.keys_generate_error_text, "GEN-ERROR");
        assert_eq!(view.keys_generate_public_key_text, "GEN-PUBLIC");
        assert_eq!(view.keys_generate_fingerprint_text, "GEN-FINGERPRINT");
        assert_eq!(view.keys_generate_result_label_text, "GEN-RESULT-LABEL");
        // keys_import_* (4)
        assert!(view.keys_import_visible);
        assert_eq!(view.keys_import_tab, 1);
        assert_eq!(view.keys_import_paste_text, "SHOULD-NEVER-CROSS");
        assert_eq!(view.keys_import_error_text, "IMPORT-ERROR");
        // keys_export_* (4)
        assert!(view.keys_export_visible);
        assert_eq!(view.keys_export_path_text, "EXPORT-PATH");
        assert_eq!(view.keys_export_public_key_text, "EXPORT-PUBLIC");
        assert_eq!(view.keys_export_error_text, "EXPORT-ERROR");
        // keys_deploy_* (4)
        assert_eq!(
            view.keys_deploy_target_options,
            vec!["alice@alpha:22".to_owned(), "bob@beta:2222".to_owned()]
        );
        assert_eq!(view.keys_deploy_target_index, 1);
        assert_eq!(view.keys_deploy_key_label_text, "DEPLOY-KEY");
        assert_eq!(view.keys_deploy_error_text, "DEPLOY-ERROR");

        // Every flag is set above, so the defensive precedence puts Remove
        // confirm on top; the selected row prefers the row's `selected` flag.
        assert_eq!(view.active_layer(), PrivateKeysLayer::RemoveConfirm);
        assert_eq!(view.selected_row_index(), Some(1));
        assert_eq!(view.selected_row().map(|row| row.id.as_str()), Some("k2"));
        assert!(view.row_is_selected(1, &view.private_keys_rows[1]));
        assert!(!view.row_is_selected(0, &view.private_keys_rows[0]));
        assert_eq!(view.normalized_algorithm_index(), Some(1));
        assert_eq!(view.normalized_import_tab(), 1);
        assert_eq!(view.normalized_deploy_target_index(), Some(1));
    }

    #[test]
    fn layer_precedence_follows_only_host_flags_and_local_rename_is_top_of_manager() {
        let base = manager_view();
        assert_eq!(base.active_layer(), PrivateKeysLayer::Manager);

        let mut view = base.clone();
        view.keys_export_visible = true;
        assert_eq!(view.active_layer(), PrivateKeysLayer::Export);
        view.keys_import_visible = true;
        assert_eq!(view.active_layer(), PrivateKeysLayer::Export);
        view.keys_export_visible = false;
        assert_eq!(view.active_layer(), PrivateKeysLayer::Import);
        view.keys_import_visible = false;
        view.keys_generate_visible = true;
        assert_eq!(view.active_layer(), PrivateKeysLayer::Generate);
        view.keys_generate_result_visible = true;
        assert_eq!(view.active_layer(), PrivateKeysLayer::GenerateResult);
        view.private_keys_deploy_confirm_visible = true;
        assert_eq!(view.active_layer(), PrivateKeysLayer::DeployConfirm);
        view.private_keys_remove_confirm_visible = true;
        assert_eq!(view.active_layer(), PrivateKeysLayer::RemoveConfirm);
        // The result flag is ignored when the Generate dialog itself is hidden.
        let mut orphan = base.clone();
        orphan.keys_generate_visible = false;
        orphan.keys_generate_result_visible = true;
        assert_eq!(orphan.active_layer(), PrivateKeysLayer::Manager);

        // Local rename prompt: only above the manager, never above a Host
        // sub-dialog.
        let mut state = synced(&base);
        assert!(state.open_rename_prompt(&base));
        assert_eq!(private_keys_layer(&base, &state), PrivateKeysLayer::Rename);
        let mut export = base.clone();
        export.keys_export_visible = true;
        assert_eq!(
            private_keys_layer(&export, &state),
            PrivateKeysLayer::Export
        );
        assert_eq!(
            private_keys_layer(&remove_confirm_view(), &state),
            PrivateKeysLayer::RemoveConfirm
        );
    }

    #[test]
    fn selection_prefers_host_row_flag_and_falls_back_to_index() {
        let mut view = manager_view();
        assert_eq!(view.selected_position(), Some(0));
        view.private_keys_rows[0].selected = false;
        view.private_keys_rows[1].selected = true;
        assert_eq!(view.selected_position(), Some(1));
        assert_eq!(view.selected_row_index(), Some(1));
        assert_eq!(
            view.selected_row().map(|row| row.label.as_str()),
            Some("Personal key")
        );
        // No row flagged: fall back to a valid selected index only.
        for row in &mut view.private_keys_rows {
            row.selected = false;
        }
        view.private_keys_selected_index = 1;
        assert_eq!(view.selected_position(), Some(1));
        view.private_keys_selected_index = 2;
        assert_eq!(view.selected_position(), None);
        view.private_keys_selected_index = -1;
        assert_eq!(view.selected_position(), None);
        assert!(!view.has_selection());
        // No rows: no selection even when the index addresses 0.
        view.private_keys_rows.clear();
        view.private_keys_selected_index = 0;
        assert_eq!(view.selected_position(), None);
        assert_eq!(view.selected_row_index(), None);
    }

    // -----------------------------------------------------------------------
    // Localized display helpers
    // -----------------------------------------------------------------------

    #[test]
    fn localized_status_summary_details_and_row_helpers() {
        let mut view = manager_view();
        assert_eq!(
            private_keys_status_display(&view),
            "已选择托管的私钥 `Work key`。"
        );

        view.private_keys_status_kind_text = "private-keys-opened".to_owned();
        view.private_keys_status_param_1_text = "3".to_owned();
        assert_eq!(
            private_keys_status_display(&view),
            "已打开私钥管理（3 个托管私钥）。"
        );

        view.private_keys_status_kind_text = "private-key-generate-failed".to_owned();
        view.private_keys_status_param_1_text = "denied".to_owned();
        assert_eq!(private_keys_status_display(&view), "生成私钥失败：denied");

        view.private_keys_status_kind_text = "private-key-deploy-exit-failed".to_owned();
        view.private_keys_status_param_1_text = "alice@alpha:22".to_owned();
        view.private_keys_status_param_2_text = "1".to_owned();
        assert_eq!(
            private_keys_status_display(&view),
            "在 alice@alpha:22 上执行部署命令失败，退出状态 1。"
        );

        view.private_keys_status_kind_text = "private-key-generated".to_owned();
        view.private_keys_status_param_1_text = "gen".to_owned();
        view.private_keys_status_param_2_text = "ssh-ed25519 · SHA256:g".to_owned();
        assert_eq!(
            private_keys_status_display(&view),
            "已生成 `gen`（ssh-ed25519 · SHA256:g）。"
        );

        // Unknown kind falls back to the Host English text; clean status is
        // empty (never invented).
        view.private_keys_status_kind_text = "some-future-kind".to_owned();
        view.private_keys_status_text = "Host fallback sentence.".to_owned();
        assert_eq!(
            private_keys_status_display(&view),
            "Host fallback sentence."
        );
        view.private_keys_status_kind_text.clear();
        assert_eq!(private_keys_status_display(&view), "");

        // Summary: Host text verbatim; fallback composes counts from rows.
        assert_eq!(
            private_keys_summary_display(&view),
            "2 key(s) · 0 passphrase saved · 0 referenced"
        );
        view.private_keys_summary_text.clear();
        view.private_keys_rows[0].passphrase_stored = true;
        view.private_keys_rows[0].used_by = "alpha, beta".to_owned();
        assert_eq!(
            private_keys_summary_display(&view),
            "2 个私钥 · 1 个已保存口令 · 1 个被已保存会话引用"
        );

        // Details: Host text verbatim; fallback only projected row fields.
        assert_eq!(private_keys_details_display(&view), "Label: Work key");
        view.private_keys_details_text.clear();
        let details = private_keys_details_display(&view);
        assert!(details.contains("标签：Work key"));
        assert!(details.contains("算法：ssh-ed25519"));
        assert!(details.contains("指纹：SHA256:key-1"));
        assert!(details.contains("口令：已保存口令"));
        assert!(details.contains("材料：材料存在"));
        assert!(details.contains("引用：引用的已保存会话：alpha, beta"));

        // used_by / algorithm / generated result helpers.
        assert_eq!(
            private_keys_used_by_display("no saved session"),
            "未被已保存会话引用"
        );
        assert_eq!(
            private_keys_used_by_display("alpha, beta"),
            "引用的已保存会话：alpha, beta"
        );
        assert_eq!(private_keys_algorithm_label(&view, 0), "ED25519");
        assert_eq!(private_keys_algorithm_label(&view, 1), "RSA");
        assert_eq!(private_keys_algorithm_label(&view, 7), "算法 #7");
        view.keys_generate_algorithm_options.clear();
        assert_eq!(private_keys_algorithm_label(&view, 0), "ED25519");
        assert_eq!(private_keys_algorithm_label(&view, 1), "RSA");
        view.keys_generate_result_label_text = "gen".to_owned();
        view.keys_generate_fingerprint_text = "SHA256:g".to_owned();
        assert_eq!(private_keys_generated_label_display(&view), "gen");
        assert_eq!(
            private_keys_generated_fingerprint_display(&view),
            "SHA256:g"
        );
    }

    // -----------------------------------------------------------------------
    // Exact Host methods / argument types
    // -----------------------------------------------------------------------

    #[test]
    fn host_actions_use_exact_methods_and_argument_types() {
        let str_action = |action: ShellAction, method: &str, arg: &str| {
            assert_eq!(
                method_and_args(&action),
                (method, vec![HostArg::Str(arg.to_owned())]),
                "{method}"
            );
        };
        let int_action = |action: ShellAction, method: &str, arg: i64| {
            assert_eq!(
                method_and_args(&action),
                (method, vec![HostArg::Int(arg)]),
                "{method}"
            );
        };
        let empty_action = |action: ShellAction, method: &str| {
            assert_eq!(method_and_args(&action), (method, Vec::new()), "{method}");
        };

        empty_action(
            open_private_keys_manager_action(),
            "open_private_keys_manager",
        );
        empty_action(
            close_private_keys_manager_action(),
            "close_private_keys_manager",
        );
        int_action(select_private_key_action(2), "select_private_key", 2);
        str_action(
            update_private_keys_passphrase_input_action("full pass"),
            "update_private_keys_passphrase_input",
            "full pass",
        );
        empty_action(
            save_selected_private_key_passphrase_action(),
            "save_selected_private_key_passphrase",
        );
        empty_action(
            forget_selected_private_key_passphrase_action(),
            "forget_selected_private_key_passphrase",
        );
        str_action(
            rename_selected_private_key_action("New label"),
            "rename_selected_private_key",
            "New label",
        );
        empty_action(
            open_private_keys_generate_dialog_action(),
            "open_private_keys_generate_dialog",
        );
        empty_action(
            close_private_keys_generate_dialog_action(),
            "close_private_keys_generate_dialog",
        );
        empty_action(
            finish_private_keys_generate_dialog_action(),
            "finish_private_keys_generate_dialog",
        );
        str_action(
            update_private_keys_generate_label_action("lab"),
            "update_private_keys_generate_label",
            "lab",
        );
        str_action(
            update_private_keys_generate_comment_action("com"),
            "update_private_keys_generate_comment",
            "com",
        );
        str_action(
            update_private_keys_generate_passphrase_action("gp"),
            "update_private_keys_generate_passphrase",
            "gp",
        );
        str_action(
            update_private_keys_generate_confirm_action("gc"),
            "update_private_keys_generate_confirm",
            "gc",
        );
        int_action(
            select_private_keys_generate_algorithm_action(1),
            "select_private_keys_generate_algorithm",
            1,
        );
        empty_action(
            generate_private_key_from_form_action(),
            "generate_private_key_from_form",
        );
        empty_action(
            open_private_keys_import_dialog_action(),
            "open_private_keys_import_dialog",
        );
        empty_action(
            close_private_keys_import_dialog_action(),
            "close_private_keys_import_dialog",
        );
        int_action(
            select_private_keys_import_tab_action(1),
            "select_private_keys_import_tab",
            1,
        );
        int_action(
            select_private_keys_import_tab_action(0),
            "select_private_keys_import_tab",
            0,
        );
        str_action(
            update_private_keys_import_label_action("il"),
            "update_private_keys_import_label",
            "il",
        );
        str_action(
            update_private_keys_import_path_action("C:/keys/id"),
            "update_private_keys_import_path",
            "C:/keys/id",
        );
        str_action(
            update_private_keys_import_passphrase_action("ip"),
            "update_private_keys_import_passphrase",
            "ip",
        );
        str_action(
            update_private_keys_import_paste_text_action("-----BEGIN\r\n-----END"),
            "update_private_keys_import_paste_text",
            "-----BEGIN\r\n-----END",
        );
        empty_action(
            import_private_key_from_dialog_action(),
            "import_private_key_from_dialog",
        );
        // Boolean argument, exactly as the Host dispatch expects (not a string).
        assert_eq!(
            method_and_args(&toggle_private_keys_remember_import_passphrase_action(true)),
            (
                "toggle_private_keys_remember_import_passphrase",
                vec![HostArg::Bool(true)]
            )
        );
        assert_eq!(
            method_and_args(&toggle_private_keys_remember_import_passphrase_action(
                false
            )),
            (
                "toggle_private_keys_remember_import_passphrase",
                vec![HostArg::Bool(false)]
            )
        );
        empty_action(
            close_private_keys_export_dialog_action(),
            "close_private_keys_export_dialog",
        );
        str_action(
            update_private_keys_export_path_action("C:/out.pub"),
            "update_private_keys_export_path",
            "C:/out.pub",
        );
        empty_action(
            export_private_key_to_path_action(),
            "export_private_key_to_path",
        );
        empty_action(
            close_private_keys_deploy_dialog_action(),
            "close_private_keys_deploy_dialog",
        );
        int_action(
            select_private_key_deploy_target_action(1),
            "select_private_key_deploy_target",
            1,
        );
        empty_action(
            confirm_private_key_deploy_action(),
            "confirm_private_key_deploy",
        );
        empty_action(
            cancel_private_key_remove_action(),
            "cancel_private_key_remove",
        );
        empty_action(
            confirm_private_key_remove_action(),
            "confirm_private_key_remove",
        );
        int_action(
            prepare_private_key_context_menu_action(1),
            "prepare_private_key_context_menu",
            1,
        );
        empty_action(
            test_private_key_from_menu_action(),
            "test_private_key_from_menu",
        );
        empty_action(
            export_private_key_from_menu_action(),
            "export_private_key_from_menu",
        );
        empty_action(
            deploy_private_key_from_menu_action(),
            "deploy_private_key_from_menu",
        );
        empty_action(
            remove_private_key_from_menu_action(),
            "remove_private_key_from_menu",
        );

        // Field → exact update method, with the full value.
        for (field, method) in [
            (
                PrivateKeysTextField::ManagerPassphrase,
                "update_private_keys_passphrase_input",
            ),
            (
                PrivateKeysTextField::GenerateLabel,
                "update_private_keys_generate_label",
            ),
            (
                PrivateKeysTextField::GenerateComment,
                "update_private_keys_generate_comment",
            ),
            (
                PrivateKeysTextField::GeneratePassphrase,
                "update_private_keys_generate_passphrase",
            ),
            (
                PrivateKeysTextField::GenerateConfirm,
                "update_private_keys_generate_confirm",
            ),
            (
                PrivateKeysTextField::ImportLabel,
                "update_private_keys_import_label",
            ),
            (
                PrivateKeysTextField::ImportPath,
                "update_private_keys_import_path",
            ),
            (
                PrivateKeysTextField::ImportPassphrase,
                "update_private_keys_import_passphrase",
            ),
            (
                PrivateKeysTextField::ImportPasteText,
                "update_private_keys_import_paste_text",
            ),
            (
                PrivateKeysTextField::ExportPath,
                "update_private_keys_export_path",
            ),
        ] {
            let action = update_private_keys_field_action(field, "FULL-VALUE").expect("host field");
            assert_eq!(
                method_and_args(&action),
                (method, vec![HostArg::Str("FULL-VALUE".to_owned())])
            );
            assert_eq!(field.host_update_method(), Some(method));
        }
        // The rename draft is local-only until submit.
        assert!(update_private_keys_field_action(PrivateKeysTextField::Rename, "x").is_none());
        assert_eq!(PrivateKeysTextField::Rename.host_update_method(), None);
        assert!(PrivateKeysTextField::ManagerPassphrase.is_secret());
        assert!(PrivateKeysTextField::GeneratePassphrase.is_secret());
        assert!(PrivateKeysTextField::GenerateConfirm.is_secret());
        assert!(PrivateKeysTextField::ImportPassphrase.is_secret());
        assert!(PrivateKeysTextField::ImportPasteText.is_secret());
        assert!(!PrivateKeysTextField::GenerateLabel.is_secret());
        assert!(!PrivateKeysTextField::ExportPath.is_secret());
        assert!(PrivateKeysTextField::ImportPasteText.allows_multiline());
        assert!(!PrivateKeysTextField::ImportLabel.allows_multiline());
    }

    #[test]
    fn context_action_pairs_prepare_then_from_menu_with_selected_index() {
        for index in [0_i32, 1, 7] {
            let [prepare, test] = test_private_key_context_actions(index);
            assert_eq!(
                method_and_args(&prepare),
                (
                    "prepare_private_key_context_menu",
                    vec![HostArg::Int(i64::from(index))]
                )
            );
            assert_eq!(
                method_and_args(&test),
                ("test_private_key_from_menu", Vec::new())
            );
            let [prepare, export] = export_private_key_context_actions(index);
            assert_eq!(
                method_and_args(&prepare),
                (
                    "prepare_private_key_context_menu",
                    vec![HostArg::Int(i64::from(index))]
                )
            );
            assert_eq!(
                method_and_args(&export),
                ("export_private_key_from_menu", Vec::new())
            );
            let [prepare, deploy] = deploy_private_key_context_actions(index);
            assert_eq!(
                method_and_args(&prepare),
                (
                    "prepare_private_key_context_menu",
                    vec![HostArg::Int(i64::from(index))]
                )
            );
            assert_eq!(
                method_and_args(&deploy),
                ("deploy_private_key_from_menu", Vec::new())
            );
            let [prepare, remove] = remove_private_key_context_actions(index);
            assert_eq!(
                method_and_args(&prepare),
                (
                    "prepare_private_key_context_menu",
                    vec![HostArg::Int(i64::from(index))]
                )
            );
            assert_eq!(
                method_and_args(&remove),
                ("remove_private_key_from_menu", Vec::new())
            );
        }
    }

    #[test]
    fn row_menu_actions_emit_the_prepared_pair_for_the_right_clicked_index() {
        let now = Instant::now();
        let mut view = manager_view();
        // Host selects row 1; the right-clicked row's pair must carry index 1.
        view.private_keys_rows[0].selected = false;
        view.private_keys_rows[1].selected = true;
        view.private_keys_selected_index = 1;
        for (action, second) in [
            (PrivateKeysRowMenuAction::Test, "test_private_key_from_menu"),
            (
                PrivateKeysRowMenuAction::Export,
                "export_private_key_from_menu",
            ),
            (
                PrivateKeysRowMenuAction::Deploy,
                "deploy_private_key_from_menu",
            ),
            (
                PrivateKeysRowMenuAction::Remove,
                "remove_private_key_from_menu",
            ),
        ] {
            let mut state = synced(&view);
            let actions = private_keys_row_menu_actions(&mut state, &view, 1, action, now);
            assert_eq!(actions.len(), 2, "{second}: exactly two calls");
            assert_eq!(
                method_and_args(&actions[0]),
                ("prepare_private_key_context_menu", vec![HostArg::Int(1)]),
                "{second}: prepare first with the selected index"
            );
            assert_eq!(method_and_args(&actions[1]), (second, Vec::new()));
            let pending = state.pending.expect("pending guard set");
            assert_eq!(pending.host_method(), second);
            // Same pending guard: a second activation cannot emit a pair.
            assert!(
                private_keys_row_menu_actions(&mut state, &view, 1, action, now).is_empty(),
                "{second}: pending guard blocks double dispatch"
            );
        }
        // An out-of-range menu target emits nothing.
        let mut state = synced(&view);
        assert!(private_keys_row_menu_actions(
            &mut state,
            &view,
            9,
            PrivateKeysRowMenuAction::Test,
            now
        )
        .is_empty());
        assert!(state.pending.is_none());
        // Rename on a row the Host has not selected yet only re-selects it, so
        // the prompt can never bind to the previous row.
        let mut state = synced(&view);
        let actions = private_keys_row_menu_actions(
            &mut state,
            &view,
            0,
            PrivateKeysRowMenuAction::Rename,
            now,
        );
        assert_eq!(actions.len(), 1);
        assert_eq!(
            method_and_args(&actions[0]),
            ("select_private_key", vec![HostArg::Int(0)])
        );
        assert!(!state.rename_prompt);
        // Rename opens only the local prompt (no Host call, no pending).
        let mut state = synced(&view);
        assert!(private_keys_row_menu_actions(
            &mut state,
            &view,
            1,
            PrivateKeysRowMenuAction::Rename,
            now,
        )
        .is_empty());
        assert!(state.rename_prompt);
        assert!(state.pending.is_none());
        assert_eq!(state.focus, PrivateKeysFocus::RenameInput);
    }

    // -----------------------------------------------------------------------
    // Enablement + focus model
    // -----------------------------------------------------------------------

    #[test]
    fn toolbar_and_passphrase_enablement_follow_selection_layer_and_pending() {
        let empty = PrivateKeysView {
            private_keys_modal_visible: true,
            ..PrivateKeysView::default()
        };
        let enabled = |view: &PrivateKeysView, pending: bool, button| {
            private_keys_toolbar_enabled(view, pending, button)
        };
        for button in [
            PrivateKeysToolbarButton::Generate,
            PrivateKeysToolbarButton::Import,
            PrivateKeysToolbarButton::Close,
        ] {
            assert!(enabled(&empty, false, button));
            assert!(!enabled(&empty, true, button), "pending disables all");
        }
        // Row context-menu actions need a real row in the projection.
        assert!(!private_keys_row_menu_enabled(&empty, false, 0));
        let view = manager_view();
        for button in [
            PrivateKeysToolbarButton::Generate,
            PrivateKeysToolbarButton::Import,
            PrivateKeysToolbarButton::Close,
        ] {
            assert!(enabled(&view, false, button));
            assert!(!enabled(&view, true, button));
        }
        assert!(private_keys_row_menu_enabled(&view, false, 0));
        assert!(
            !private_keys_row_menu_enabled(&view, true, 0),
            "pending blocks"
        );
        assert!(
            private_keys_row_menu_enabled(&view, false, 1),
            "row exists even before the selection projection catches up"
        );
        assert!(
            !private_keys_row_menu_enabled(&view, false, 9),
            "out of range"
        );
        // Any non-manager layer disables the manager toolbar.
        for sub in [
            generate_view(),
            import_view(0),
            export_view(),
            deploy_view(),
            remove_confirm_view(),
        ] {
            for button in [
                PrivateKeysToolbarButton::Generate,
                PrivateKeysToolbarButton::Close,
            ] {
                assert!(!enabled(&sub, false, button), "{:?}", sub.active_layer());
            }
            assert!(!private_keys_row_menu_enabled(&sub, false, 0));
        }

        // Save passphrase: selection + non-empty write-only buffer + manager.
        let mut state = synced(&view);
        assert!(!private_keys_save_passphrase_enabled(&view, &state));
        state.append_text(PrivateKeysTextField::ManagerPassphrase, "pw");
        assert!(private_keys_save_passphrase_enabled(&view, &state));
        state.append_text(PrivateKeysTextField::ManagerPassphrase, "\n");
        assert_eq!(state.passphrase.as_str(), "pw", "controls filtered");
        // No selection disables it even with a buffer.
        let mut no_selection = view.clone();
        no_selection.private_keys_passphrase_manage_enabled = false;
        assert!(!private_keys_save_passphrase_enabled(&no_selection, &state));
        // Pending disables it.
        state.pending = Some(PrivateKeysPending::Generate);
        assert!(!private_keys_save_passphrase_enabled(&view, &state));

        // Forget: requires Host-projected stored passphrase.
        let mut stored = view.clone();
        stored.private_keys_passphrase_stored = false;
        assert!(!private_keys_forget_passphrase_enabled(&stored, false));
        stored.private_keys_passphrase_stored = true;
        assert!(private_keys_forget_passphrase_enabled(&stored, false));
        assert!(!private_keys_forget_passphrase_enabled(&stored, true));
        let mut no_manage = stored.clone();
        no_manage.private_keys_passphrase_manage_enabled = false;
        assert!(!private_keys_forget_passphrase_enabled(&no_manage, false));
        // Never on another layer.
        let mut export_stored = export_view();
        export_stored.private_keys_passphrase_stored = true;
        assert!(!private_keys_forget_passphrase_enabled(
            &export_stored,
            false
        ));
    }

    #[test]
    fn dialog_submit_enablement_follows_host_flags_and_local_paste() {
        let view = generate_view();
        assert!(private_keys_generate_submit_enabled(&view, false));
        assert!(!private_keys_generate_submit_enabled(&view, true));
        assert!(!private_keys_generate_submit_enabled(
            &generate_result_view(),
            false
        ));
        assert!(!private_keys_generate_submit_enabled(
            &manager_view(),
            false
        ));

        // Import file tab follows the Host-projected private_keys_import_enabled.
        let mut file = import_view(0);
        let mut state = synced(&file);
        file.private_keys_import_enabled = false;
        assert!(!private_keys_import_submit_enabled(&file, &state));
        file.private_keys_import_enabled = true;
        assert!(private_keys_import_submit_enabled(&file, &state));
        state.pending = Some(PrivateKeysPending::Import);
        assert!(!private_keys_import_submit_enabled(&file, &state));

        // Paste tab follows the local write-only paste buffer.
        let mut paste = import_view(1);
        let mut state = synced(&paste);
        assert!(!private_keys_import_submit_enabled(&paste, &state));
        state.append_text(PrivateKeysTextField::ImportPasteText, "-----BEGIN");
        assert!(private_keys_import_submit_enabled(&paste, &state));
        // Switching back to the file tab uses the Host flag again.
        paste.keys_import_tab = 0;
        assert!(!private_keys_import_submit_enabled(&paste, &state));
        paste.private_keys_import_enabled = true;
        assert!(private_keys_import_submit_enabled(&paste, &state));

        let export = export_view();
        assert!(private_keys_export_submit_enabled(&export, false));
        assert!(!private_keys_export_submit_enabled(&export, true));
        assert!(!private_keys_export_submit_enabled(&manager_view(), false));

        let deploy = deploy_view();
        assert!(private_keys_deploy_submit_enabled(&deploy, false));
        assert!(!private_keys_deploy_submit_enabled(&deploy, true));
        assert!(!private_keys_deploy_submit_enabled(&manager_view(), false));

        let remove = remove_confirm_view();
        assert!(private_keys_remove_confirm_enabled(&remove, false));
        assert!(!private_keys_remove_confirm_enabled(&remove, true));
        assert!(!private_keys_remove_confirm_enabled(&manager_view(), false));
        assert!(!private_keys_remove_confirm_enabled(
            &generate_view(),
            false
        ));
        let mut no_selection = remove.clone();
        for row in &mut no_selection.private_keys_rows {
            row.selected = false;
        }
        no_selection.private_keys_selected_index = -1;
        assert!(!private_keys_remove_confirm_enabled(&no_selection, false));
    }

    #[test]
    fn focus_orders_initial_focus_and_tab_cycle_per_layer() {
        let manager = manager_view();
        let state = synced(&manager);
        assert_eq!(state.focus, PrivateKeysFocus::List);
        assert_eq!(
            private_keys_focus_order(&manager, &state),
            PRIVATE_KEYS_FOCUS_ORDER.to_vec()
        );
        assert_eq!(PRIVATE_KEYS_FOCUS_ORDER.len(), 7);
        assert_eq!(
            private_keys_next_focus(&manager, &state, true),
            Some(PrivateKeysFocus::PassphraseInput)
        );
        assert_eq!(
            private_keys_next_focus(&manager, &state, false),
            Some(PrivateKeysFocus::CloseButton)
        );
        let mut wrapped = state.clone();
        wrapped.focus = PrivateKeysFocus::CloseButton;
        assert_eq!(
            private_keys_next_focus(&manager, &wrapped, true),
            Some(PrivateKeysFocus::List)
        );
        // Toolbar mapping.
        for button in [
            PrivateKeysToolbarButton::Generate,
            PrivateKeysToolbarButton::Import,
            PrivateKeysToolbarButton::Close,
        ] {
            assert_eq!(
                PrivateKeysFocus::from_button(button).toolbar_button(),
                Some(button)
            );
            assert!(PRIVATE_KEYS_FOCUS_ORDER.contains(&PrivateKeysFocus::from_button(button)));
        }
        assert_eq!(PrivateKeysFocus::List.toolbar_button(), None);
        assert_eq!(PrivateKeysFocus::SavePassphrase.toolbar_button(), None);
        assert_eq!(PrivateKeysFocus::PassphraseInput.toolbar_button(), None);
        assert_eq!(
            PrivateKeysFocus::PassphraseInput.text_field(),
            Some(PrivateKeysTextField::ManagerPassphrase)
        );
        assert!(PrivateKeysFocus::PassphraseInput.is_text());
        assert!(!PrivateKeysFocus::GenerateButton.is_text());
        // Empty manager: passphrase controls are hidden, so the tab ring only
        // contains the list, the two toolbar icons and the footer Close.
        let empty = PrivateKeysView {
            private_keys_modal_visible: true,
            ..PrivateKeysView::default()
        };
        let empty_state = synced(&empty);
        assert_eq!(
            private_keys_focus_order(&empty, &empty_state),
            PRIVATE_KEYS_EMPTY_FOCUS_ORDER.to_vec()
        );
        assert_eq!(PRIVATE_KEYS_EMPTY_FOCUS_ORDER.len(), 4);
        assert_eq!(
            private_keys_next_focus(&empty, &empty_state, true),
            Some(PrivateKeysFocus::GenerateButton)
        );
        assert!(!private_keys_focus_in_layer(
            &empty,
            &empty_state,
            PrivateKeysFocus::PassphraseInput
        ));
        let mut lost = synced(&manager);
        lost.focus = PrivateKeysFocus::PassphraseInput;
        lost.sync(&empty);
        assert_eq!(
            lost.focus,
            PrivateKeysFocus::List,
            "focus leaves controls hidden by the empty state"
        );

        // Generate form.
        let gen = generate_view();
        let gen_state = synced(&gen);
        assert_eq!(gen_state.focus, PrivateKeysFocus::GenAlgorithm);
        assert_eq!(
            private_keys_initial_focus(&gen, &gen_state),
            PrivateKeysFocus::GenAlgorithm
        );
        assert_eq!(
            private_keys_focus_order(&gen, &gen_state),
            PRIVATE_KEYS_GENERATE_FOCUS_ORDER.to_vec()
        );
        let mut st = gen_state.clone();
        st.focus = PrivateKeysFocus::GenCancel;
        assert_eq!(
            private_keys_next_focus(&gen, &st, true),
            Some(PrivateKeysFocus::GenAlgorithm)
        );
        assert_eq!(
            private_keys_next_focus(&gen, &st, false),
            Some(PrivateKeysFocus::GenSubmit)
        );
        assert_eq!(
            PrivateKeysFocus::GenLabel.text_field(),
            Some(PrivateKeysTextField::GenerateLabel)
        );
        assert_eq!(
            PrivateKeysFocus::GenPassphrase.text_field(),
            Some(PrivateKeysTextField::GeneratePassphrase)
        );
        assert!(private_keys_focus_in_layer(
            &gen,
            &gen_state,
            PrivateKeysFocus::GenConfirm
        ));
        assert!(!private_keys_focus_in_layer(
            &gen,
            &gen_state,
            PrivateKeysFocus::List
        ));

        // Generate result.
        let result = generate_result_view();
        let result_state = synced(&result);
        assert_eq!(result_state.focus, PrivateKeysFocus::GenCopy);
        assert_eq!(
            private_keys_focus_order(&result, &result_state),
            PRIVATE_KEYS_GENERATE_RESULT_FOCUS_ORDER.to_vec()
        );
        let mut st = result_state.clone();
        st.focus = PrivateKeysFocus::GenDone;
        assert_eq!(
            private_keys_next_focus(&result, &st, true),
            Some(PrivateKeysFocus::GenCopy)
        );

        // Rename prompt.
        let mut rename_state = synced(&manager);
        assert!(rename_state.open_rename_prompt(&manager));
        assert_eq!(rename_state.focus, PrivateKeysFocus::RenameInput);
        assert_eq!(
            private_keys_layer(&manager, &rename_state),
            PrivateKeysLayer::Rename
        );
        assert_eq!(
            private_keys_focus_order(&manager, &rename_state),
            PRIVATE_KEYS_RENAME_FOCUS_ORDER.to_vec()
        );
        let mut st = rename_state.clone();
        st.focus = PrivateKeysFocus::RenameCancel;
        assert_eq!(
            private_keys_next_focus(&manager, &st, true),
            Some(PrivateKeysFocus::RenameInput)
        );
        assert_eq!(
            PrivateKeysFocus::RenameInput.text_field(),
            Some(PrivateKeysTextField::Rename)
        );

        // Import file tab.
        let file = import_view(0);
        let file_state = synced(&file);
        assert_eq!(file_state.focus, PrivateKeysFocus::ImportLabel);
        assert_eq!(
            private_keys_initial_focus(&file, &file_state),
            PrivateKeysFocus::ImportLabel
        );
        assert_eq!(
            private_keys_focus_order(&file, &file_state),
            PRIVATE_KEYS_IMPORT_FILE_FOCUS_ORDER.to_vec()
        );
        assert!(PRIVATE_KEYS_IMPORT_FILE_FOCUS_ORDER.contains(&PrivateKeysFocus::ImportPath));
        assert!(PRIVATE_KEYS_IMPORT_FILE_FOCUS_ORDER.contains(&PrivateKeysFocus::ImportRemember));
        assert!(!PRIVATE_KEYS_IMPORT_FILE_FOCUS_ORDER.contains(&PrivateKeysFocus::ImportPasteText));
        let mut st = file_state.clone();
        st.focus = PrivateKeysFocus::ImportPath;
        assert_eq!(
            private_keys_next_focus(&file, &st, true),
            Some(PrivateKeysFocus::ImportPassphrase)
        );
        // Import paste tab: Path disappears, Paste text appears, Remember stays.
        let paste = import_view(1);
        let paste_state = synced(&paste);
        assert_eq!(paste_state.focus, PrivateKeysFocus::ImportLabel);
        assert_eq!(
            private_keys_focus_order(&paste, &paste_state),
            PRIVATE_KEYS_IMPORT_PASTE_FOCUS_ORDER.to_vec()
        );
        assert!(PRIVATE_KEYS_IMPORT_PASTE_FOCUS_ORDER.contains(&PrivateKeysFocus::ImportPasteText));
        assert!(PRIVATE_KEYS_IMPORT_PASTE_FOCUS_ORDER.contains(&PrivateKeysFocus::ImportRemember));
        assert!(!PRIVATE_KEYS_IMPORT_PASTE_FOCUS_ORDER.contains(&PrivateKeysFocus::ImportPath));
        assert_eq!(
            PrivateKeysFocus::ImportPasteText.text_field(),
            Some(PrivateKeysTextField::ImportPasteText)
        );
        assert_eq!(PrivateKeysFocus::ImportRemember.text_field(), None);

        // Export.
        let export = export_view();
        let export_state = synced(&export);
        assert_eq!(export_state.focus, PrivateKeysFocus::ExportPath);
        assert_eq!(
            private_keys_focus_order(&export, &export_state),
            PRIVATE_KEYS_EXPORT_FOCUS_ORDER.to_vec()
        );
        let mut st = export_state.clone();
        st.focus = PrivateKeysFocus::ExportCancel;
        assert_eq!(
            private_keys_next_focus(&export, &st, true),
            Some(PrivateKeysFocus::ExportPath)
        );
        assert_eq!(
            PrivateKeysFocus::ExportPath.text_field(),
            Some(PrivateKeysTextField::ExportPath)
        );

        // Deploy confirm.
        let deploy = deploy_view();
        let deploy_state = synced(&deploy);
        assert_eq!(deploy_state.focus, PrivateKeysFocus::DeployTarget);
        assert_eq!(
            private_keys_focus_order(&deploy, &deploy_state),
            PRIVATE_KEYS_DEPLOY_FOCUS_ORDER.to_vec()
        );
        let mut st = deploy_state.clone();
        st.focus = PrivateKeysFocus::DeployCancel;
        assert_eq!(
            private_keys_next_focus(&deploy, &st, true),
            Some(PrivateKeysFocus::DeployTarget)
        );
        assert_eq!(PrivateKeysFocus::DeployTarget.text_field(), None);

        // Remove confirm: no focusable control, no next focus.
        let remove = remove_confirm_view();
        let remove_state = synced(&remove);
        assert!(private_keys_focus_order(&remove, &remove_state).is_empty());
        assert_eq!(private_keys_next_focus(&remove, &remove_state, true), None);
        assert_eq!(
            private_keys_initial_focus(&remove, &remove_state),
            PrivateKeysFocus::List
        );
    }

    // -----------------------------------------------------------------------
    // Keyboard router
    // -----------------------------------------------------------------------

    #[test]
    fn manager_router_tab_arrows_enter_esc_and_swallows_plain_text() {
        let view = manager_view();
        let mut state = synced(&view);
        assert_eq!(
            intent(&view, &state, "tab"),
            PrivateKeysKeyIntent::FocusNext
        );
        assert_eq!(
            intent_shift(&view, &state, "tab"),
            PrivateKeysKeyIntent::FocusPrev
        );
        assert_eq!(
            intent(&view, &state, "down"),
            PrivateKeysKeyIntent::MoveSelection(1)
        );
        assert_eq!(
            intent(&view, &state, "up"),
            PrivateKeysKeyIntent::MoveSelection(-1)
        );
        assert_eq!(
            intent(&view, &state, "escape"),
            PrivateKeysKeyIntent::CloseManager
        );
        // Row context menu owns the keyboard: only Esc dismisses it.
        let mut menu_state = synced(&view);
        menu_state.row_menu = Some(PrivateKeysRowMenu {
            index: 0,
            anchor_x: 10.0,
            anchor_y: 20.0,
            viewport_width: 1000.0,
            viewport_height: 700.0,
        });
        assert_eq!(
            intent(&view, &menu_state, "escape"),
            PrivateKeysKeyIntent::DismissRowMenu
        );
        assert_eq!(
            intent(&view, &menu_state, "enter"),
            PrivateKeysKeyIntent::Ignore
        );
        assert_eq!(
            intent(&view, &menu_state, "down"),
            PrivateKeysKeyIntent::Ignore
        );
        assert_eq!(
            intent(&view, &menu_state, "tab"),
            PrivateKeysKeyIntent::Ignore
        );
        assert_eq!(
            intent(&view, &menu_state, "a"),
            PrivateKeysKeyIntent::Ignore
        );
        assert_eq!(intent(&view, &state, "enter"), PrivateKeysKeyIntent::Ignore);
        assert_eq!(intent(&view, &state, "a"), PrivateKeysKeyIntent::Ignore);
        assert_eq!(intent(&view, &state, "space"), PrivateKeysKeyIntent::Ignore);

        state.focus = PrivateKeysFocus::GenerateButton;
        assert_eq!(
            intent(&view, &state, "enter"),
            PrivateKeysKeyIntent::ActivateFocus
        );
        assert_eq!(
            intent(&view, &state, "space"),
            PrivateKeysKeyIntent::ActivateFocus
        );
        assert_eq!(intent(&view, &state, "a"), PrivateKeysKeyIntent::Ignore);

        state.focus = PrivateKeysFocus::SavePassphrase;
        assert_eq!(
            intent(&view, &state, "enter"),
            PrivateKeysKeyIntent::ActivateFocus
        );
        state.focus = PrivateKeysFocus::ForgetPassphrase;
        assert_eq!(
            intent(&view, &state, "space"),
            PrivateKeysKeyIntent::ActivateFocus
        );

        // Passphrase field: full text editing only; Enter saves only when
        // Host manage-enabled + a non-empty local buffer.
        state.focus = PrivateKeysFocus::PassphraseInput;
        assert_eq!(
            intent(&view, &state, "a"),
            PrivateKeysKeyIntent::AppendText("a".to_owned())
        );
        assert_eq!(
            intent(&view, &state, "space"),
            PrivateKeysKeyIntent::AppendText(" ".to_owned())
        );
        assert_eq!(
            intent(&view, &state, "backspace"),
            PrivateKeysKeyIntent::Backspace
        );
        assert_eq!(
            intent_mods(&view, &state, "v", ctrl()),
            PrivateKeysKeyIntent::Paste
        );
        // Caret / selection / clipboard keys route to the shared line editor.
        assert_eq!(
            intent_mods(&view, &state, "a", ctrl()),
            PrivateKeysKeyIntent::SelectAll
        );
        assert_eq!(
            intent_mods(&view, &state, "c", ctrl()),
            PrivateKeysKeyIntent::Copy
        );
        assert_eq!(
            intent_mods(&view, &state, "x", ctrl()),
            PrivateKeysKeyIntent::Cut
        );
        assert_eq!(
            intent(&view, &state, "left"),
            PrivateKeysKeyIntent::MoveCaret(Motion::Left, false)
        );
        assert_eq!(
            intent_shift(&view, &state, "end"),
            PrivateKeysKeyIntent::MoveCaret(Motion::End, true)
        );
        assert_eq!(
            intent(&view, &state, "delete"),
            PrivateKeysKeyIntent::Delete
        );
        assert_eq!(intent(&view, &state, "enter"), PrivateKeysKeyIntent::Ignore);
        assert_eq!(intent(&view, &state, "down"), PrivateKeysKeyIntent::Ignore);
        state.append_text(PrivateKeysTextField::ManagerPassphrase, "pw");
        assert_eq!(
            intent(&view, &state, "enter"),
            PrivateKeysKeyIntent::ActivateFocus
        );
        // No manage-enabled flag: Enter does nothing even with a buffer.
        let mut disabled = view.clone();
        disabled.private_keys_passphrase_manage_enabled = false;
        assert_eq!(
            intent(&disabled, &state, "enter"),
            PrivateKeysKeyIntent::Ignore
        );
    }

    #[test]
    fn row_menu_clears_when_layer_changes_pending_starts_or_manager_closes() {
        let view = manager_view();
        let menu = PrivateKeysRowMenu {
            index: 0,
            anchor_x: 12.0,
            anchor_y: 24.0,
            viewport_width: 1000.0,
            viewport_height: 700.0,
        };
        let mut state = synced(&view);
        state.row_menu = Some(menu);
        state.sync(&view);
        assert!(state.row_menu.is_some(), "same manager projection keeps it");
        // A Host sub-dialog opening closes the menu.
        state.sync(&generate_view());
        assert!(state.row_menu.is_none());
        // A pending Host call closes it too.
        let mut state = synced(&view);
        state.row_menu = Some(menu);
        state.pending = Some(PrivateKeysPending::Test);
        state.sync(&view);
        assert!(state.row_menu.is_none());
        // Hiding the manager clears it.
        let mut state = synced(&view);
        state.row_menu = Some(menu);
        let mut hidden = view.clone();
        hidden.private_keys_modal_visible = false;
        state.sync(&hidden);
        assert!(state.row_menu.is_none());
    }

    #[test]
    fn generate_router_form_result_and_algorithm_cycling() {
        let view = generate_view();
        let mut state = synced(&view);
        assert_eq!(state.focus, PrivateKeysFocus::GenAlgorithm);
        assert_eq!(
            intent(&view, &state, "left"),
            PrivateKeysKeyIntent::CycleAlgorithm(-1)
        );
        assert_eq!(
            intent(&view, &state, "right"),
            PrivateKeysKeyIntent::CycleAlgorithm(1)
        );
        assert_eq!(
            intent(&view, &state, "up"),
            PrivateKeysKeyIntent::CycleAlgorithm(-1)
        );
        assert_eq!(
            intent(&view, &state, "down"),
            PrivateKeysKeyIntent::CycleAlgorithm(1)
        );
        assert_eq!(
            intent(&view, &state, "enter"),
            PrivateKeysKeyIntent::CycleAlgorithm(1)
        );
        assert_eq!(
            intent(&view, &state, "space"),
            PrivateKeysKeyIntent::CycleAlgorithm(1)
        );
        assert_eq!(
            intent(&view, &state, "escape"),
            PrivateKeysKeyIntent::CancelDialog
        );
        assert_eq!(intent(&view, &state, "a"), PrivateKeysKeyIntent::Ignore);
        assert_eq!(
            intent(&view, &state, "tab"),
            PrivateKeysKeyIntent::FocusNext
        );
        assert_eq!(
            intent_shift(&view, &state, "tab"),
            PrivateKeysKeyIntent::FocusPrev
        );

        state.focus = PrivateKeysFocus::GenLabel;
        assert_eq!(
            intent(&view, &state, "a"),
            PrivateKeysKeyIntent::AppendText("a".to_owned())
        );
        assert_eq!(
            intent(&view, &state, "space"),
            PrivateKeysKeyIntent::AppendText(" ".to_owned())
        );
        assert_eq!(
            intent(&view, &state, "backspace"),
            PrivateKeysKeyIntent::Backspace
        );
        assert_eq!(intent(&view, &state, "enter"), PrivateKeysKeyIntent::Submit);
        assert_eq!(
            intent_mods(&view, &state, "v", ctrl()),
            PrivateKeysKeyIntent::Paste
        );
        assert_eq!(
            intent(&view, &state, "escape"),
            PrivateKeysKeyIntent::CancelDialog
        );

        // Passphrase fields: characters become AppendText (full value is sent
        // by the handler); result page ignores characters and has no text edit.
        state.focus = PrivateKeysFocus::GenPassphrase;
        assert_eq!(
            intent(&view, &state, "x"),
            PrivateKeysKeyIntent::AppendText("x".to_owned())
        );
        assert_eq!(intent(&view, &state, "enter"), PrivateKeysKeyIntent::Submit);
        state.focus = PrivateKeysFocus::GenCancel;
        assert_eq!(
            intent(&view, &state, "enter"),
            PrivateKeysKeyIntent::ActivateFocus
        );
        assert_eq!(intent(&view, &state, "a"), PrivateKeysKeyIntent::Ignore);

        // Generate result page.
        let result = generate_result_view();
        let mut state = synced(&result);
        assert_eq!(state.focus, PrivateKeysFocus::GenCopy);
        assert_eq!(
            intent(&result, &state, "enter"),
            PrivateKeysKeyIntent::ActivateFocus
        );
        assert_eq!(
            intent(&result, &state, "space"),
            PrivateKeysKeyIntent::ActivateFocus
        );
        assert_eq!(
            intent(&result, &state, "tab"),
            PrivateKeysKeyIntent::FocusNext
        );
        assert_eq!(
            intent(&result, &state, "escape"),
            PrivateKeysKeyIntent::CancelDialog
        );
        assert_eq!(intent(&result, &state, "a"), PrivateKeysKeyIntent::Ignore);
        state.focus = PrivateKeysFocus::GenDone;
        assert_eq!(
            intent(&result, &state, "enter"),
            PrivateKeysKeyIntent::ActivateFocus
        );
    }

    #[test]
    fn import_router_tabs_remember_toggle_and_multiline_paste() {
        let mut view = import_view(0);
        let mut state = synced(&view);
        assert_eq!(state.focus, PrivateKeysFocus::ImportLabel);
        // Submit gated by the Host-projected private_keys_import_enabled flag.
        assert_eq!(intent(&view, &state, "enter"), PrivateKeysKeyIntent::Ignore);
        assert_eq!(
            intent(&view, &state, "a"),
            PrivateKeysKeyIntent::AppendText("a".to_owned())
        );
        view.private_keys_import_enabled = true;
        assert_eq!(intent(&view, &state, "enter"), PrivateKeysKeyIntent::Submit);
        assert_eq!(
            intent(&view, &state, "escape"),
            PrivateKeysKeyIntent::CancelDialog
        );
        assert_eq!(
            intent(&view, &state, "backspace"),
            PrivateKeysKeyIntent::Backspace
        );
        assert_eq!(
            intent(&view, &state, "space"),
            PrivateKeysKeyIntent::AppendText(" ".to_owned())
        );
        assert_eq!(
            intent_mods(&view, &state, "v", ctrl()),
            PrivateKeysKeyIntent::Paste
        );

        // Tabs: Left / Right switch; Enter / Space activate the focused tab.
        state.focus = PrivateKeysFocus::ImportFileTab;
        assert_eq!(
            intent(&view, &state, "right"),
            PrivateKeysKeyIntent::SelectImportTab(1)
        );
        assert_eq!(
            intent(&view, &state, "left"),
            PrivateKeysKeyIntent::SelectImportTab(0)
        );
        assert_eq!(
            intent(&view, &state, "enter"),
            PrivateKeysKeyIntent::ActivateFocus
        );
        state.focus = PrivateKeysFocus::ImportPasteTab;
        assert_eq!(
            intent(&view, &state, "space"),
            PrivateKeysKeyIntent::ActivateFocus
        );

        // Remember pill: Enter / Space toggle (ActivateFocus → bool Host call);
        // printable text does nothing there.
        state.focus = PrivateKeysFocus::ImportRemember;
        assert_eq!(
            intent(&view, &state, "enter"),
            PrivateKeysKeyIntent::ActivateFocus
        );
        assert_eq!(
            intent(&view, &state, "space"),
            PrivateKeysKeyIntent::ActivateFocus
        );
        assert_eq!(intent(&view, &state, "a"), PrivateKeysKeyIntent::Ignore);
        assert_eq!(
            intent_mods(&view, &state, "v", ctrl()),
            PrivateKeysKeyIntent::Ignore
        );

        state.focus = PrivateKeysFocus::ImportSubmit;
        assert_eq!(
            intent(&view, &state, "enter"),
            PrivateKeysKeyIntent::ActivateFocus
        );
        assert_eq!(intent(&view, &state, "a"), PrivateKeysKeyIntent::Ignore);
        state.focus = PrivateKeysFocus::ImportCancel;
        assert_eq!(
            intent(&view, &state, "space"),
            PrivateKeysKeyIntent::ActivateFocus
        );

        // Paste tab: multiline paste area accepts newlines; Enter inserts one.
        let mut paste = import_view(1);
        let mut state = synced(&paste);
        state.focus = PrivateKeysFocus::ImportPasteText;
        assert_eq!(
            intent(&paste, &state, "enter"),
            PrivateKeysKeyIntent::AppendText("\n".to_owned())
        );
        assert_eq!(
            intent(&paste, &state, "a"),
            PrivateKeysKeyIntent::AppendText("a".to_owned())
        );
        assert_eq!(
            intent_mods(&paste, &state, "v", ctrl()),
            PrivateKeysKeyIntent::Paste
        );
        assert_eq!(
            intent(&paste, &state, "backspace"),
            PrivateKeysKeyIntent::Backspace
        );
        assert_eq!(
            intent(&paste, &state, "escape"),
            PrivateKeysKeyIntent::CancelDialog
        );
        // Empty paste buffer: Enter in the passphrase field does not submit.
        state.focus = PrivateKeysFocus::ImportPassphrase;
        assert_eq!(
            intent(&paste, &state, "enter"),
            PrivateKeysKeyIntent::Ignore
        );
        state.append_text(PrivateKeysTextField::ImportPasteText, "-----BEGIN");
        assert_eq!(
            intent(&paste, &state, "enter"),
            PrivateKeysKeyIntent::Submit
        );
        // The Remember pill exists on the paste tab too and toggles the same way.
        state.focus = PrivateKeysFocus::ImportRemember;
        assert_eq!(
            intent(&paste, &state, "enter"),
            PrivateKeysKeyIntent::ActivateFocus
        );
        assert_eq!(
            intent(&paste, &state, "space"),
            PrivateKeysKeyIntent::ActivateFocus
        );
        paste.keys_import_tab = 0;
        assert_eq!(
            intent(&paste, &state, "enter"),
            PrivateKeysKeyIntent::ActivateFocus
        );
    }

    #[test]
    fn export_and_deploy_router() {
        let view = export_view();
        let mut state = synced(&view);
        assert_eq!(state.focus, PrivateKeysFocus::ExportPath);
        assert_eq!(intent(&view, &state, "enter"), PrivateKeysKeyIntent::Submit);
        assert_eq!(
            intent(&view, &state, "a"),
            PrivateKeysKeyIntent::AppendText("a".to_owned())
        );
        assert_eq!(
            intent(&view, &state, "space"),
            PrivateKeysKeyIntent::AppendText(" ".to_owned())
        );
        assert_eq!(
            intent(&view, &state, "backspace"),
            PrivateKeysKeyIntent::Backspace
        );
        assert_eq!(
            intent_mods(&view, &state, "v", ctrl()),
            PrivateKeysKeyIntent::Paste
        );
        assert_eq!(
            intent(&view, &state, "escape"),
            PrivateKeysKeyIntent::CancelDialog
        );
        assert_eq!(
            intent(&view, &state, "tab"),
            PrivateKeysKeyIntent::FocusNext
        );
        state.focus = PrivateKeysFocus::ExportSubmit;
        assert_eq!(
            intent(&view, &state, "enter"),
            PrivateKeysKeyIntent::ActivateFocus
        );
        state.focus = PrivateKeysFocus::ExportCancel;
        assert_eq!(
            intent(&view, &state, "space"),
            PrivateKeysKeyIntent::ActivateFocus
        );
        assert_eq!(intent(&view, &state, "a"), PrivateKeysKeyIntent::Ignore);

        let deploy = deploy_view();
        let mut state = synced(&deploy);
        assert_eq!(state.focus, PrivateKeysFocus::DeployTarget);
        assert_eq!(
            intent(&deploy, &state, "left"),
            PrivateKeysKeyIntent::CycleDeployTarget(-1)
        );
        assert_eq!(
            intent(&deploy, &state, "right"),
            PrivateKeysKeyIntent::CycleDeployTarget(1)
        );
        assert_eq!(
            intent(&deploy, &state, "up"),
            PrivateKeysKeyIntent::CycleDeployTarget(-1)
        );
        assert_eq!(
            intent(&deploy, &state, "down"),
            PrivateKeysKeyIntent::CycleDeployTarget(1)
        );
        assert_eq!(
            intent(&deploy, &state, "enter"),
            PrivateKeysKeyIntent::CycleDeployTarget(1)
        );
        assert_eq!(
            intent(&deploy, &state, "space"),
            PrivateKeysKeyIntent::CycleDeployTarget(1)
        );
        assert_eq!(
            intent(&deploy, &state, "escape"),
            PrivateKeysKeyIntent::CancelDialog
        );
        assert_eq!(intent(&deploy, &state, "a"), PrivateKeysKeyIntent::Ignore);
        assert_eq!(
            intent(&deploy, &state, "tab"),
            PrivateKeysKeyIntent::FocusNext
        );
        state.focus = PrivateKeysFocus::DeploySubmit;
        assert_eq!(
            intent(&deploy, &state, "enter"),
            PrivateKeysKeyIntent::ActivateFocus
        );
        state.focus = PrivateKeysFocus::DeployCancel;
        assert_eq!(
            intent(&deploy, &state, "space"),
            PrivateKeysKeyIntent::ActivateFocus
        );
        assert_eq!(
            intent(&deploy, &state, "enter"),
            PrivateKeysKeyIntent::ActivateFocus
        );
        // Deploy without targets still allows focus on the chip; Cycle is
        // handled by the host call side (no targets → Host error inline).
    }

    #[test]
    fn remove_confirm_never_confirms_from_enter_space_tab_or_characters() {
        let view = remove_confirm_view();
        let state = synced(&view);
        assert_eq!(
            private_keys_layer(&view, &state),
            PrivateKeysLayer::RemoveConfirm
        );
        for mods in [mods(false), mods(true), ctrl()] {
            for key in [
                "enter",
                "return",
                "space",
                "tab",
                "a",
                "y",
                "r",
                "1",
                "backspace",
                "down",
                "up",
                "left",
                "right",
            ] {
                assert_eq!(
                    private_keys_key_intent(&view, &state, key, key_char(key), false, mods),
                    PrivateKeysKeyIntent::Ignore,
                    "key {key} must never confirm removal"
                );
            }
        }
        // Ctrl+V / AltGr characters never confirm either.
        assert_eq!(
            intent_mods(&view, &state, "v", ctrl()),
            PrivateKeysKeyIntent::Ignore
        );
        assert_eq!(
            private_keys_key_intent(&view, &state, "a", Some("a"), true, mods(false)),
            PrivateKeysKeyIntent::Ignore
        );
        // Only Esc cancels the confirmation.
        assert_eq!(
            intent(&view, &state, "escape"),
            PrivateKeysKeyIntent::CancelRemove
        );
        assert_eq!(
            intent(&view, &state, "esc"),
            PrivateKeysKeyIntent::CancelRemove
        );
        // While the confirm call is pending, even Esc is swallowed.
        let mut pending = state.clone();
        pending.pending = Some(PrivateKeysPending::RemoveConfirm);
        for key in ["escape", "enter", "space", "tab", "a"] {
            assert_eq!(intent(&view, &pending, key), PrivateKeysKeyIntent::Ignore);
        }
        // The red confirm enablement flips off while pending.
        assert!(private_keys_remove_confirm_enabled(&view, false));
        assert!(!private_keys_remove_confirm_enabled(&view, true));
    }

    #[test]
    fn rename_prompt_router_and_enter_requires_a_nonempty_label() {
        let view = manager_view();
        let mut state = synced(&view);
        assert!(state.open_rename_prompt(&view));
        assert_eq!(state.focus, PrivateKeysFocus::RenameInput);
        assert_eq!(
            intent(&view, &state, "a"),
            PrivateKeysKeyIntent::AppendText("a".to_owned())
        );
        assert_eq!(
            intent(&view, &state, "space"),
            PrivateKeysKeyIntent::AppendText(" ".to_owned())
        );
        assert_eq!(
            intent(&view, &state, "backspace"),
            PrivateKeysKeyIntent::Backspace
        );
        assert_eq!(
            intent_mods(&view, &state, "v", ctrl()),
            PrivateKeysKeyIntent::Paste
        );
        assert_eq!(
            intent(&view, &state, "escape"),
            PrivateKeysKeyIntent::CancelDialog
        );
        assert_eq!(
            intent(&view, &state, "tab"),
            PrivateKeysKeyIntent::FocusNext
        );
        assert_eq!(
            intent_shift(&view, &state, "tab"),
            PrivateKeysKeyIntent::FocusPrev
        );
        // Empty label: Enter does not submit.
        assert_eq!(intent(&view, &state, "enter"), PrivateKeysKeyIntent::Ignore);
        state.append_text(PrivateKeysTextField::Rename, " New label ");
        assert_eq!(
            intent(&view, &state, "enter"),
            PrivateKeysKeyIntent::ActivateFocus
        );
        state.focus = PrivateKeysFocus::RenameSave;
        assert_eq!(
            intent(&view, &state, "space"),
            PrivateKeysKeyIntent::ActivateFocus
        );
        state.focus = PrivateKeysFocus::RenameCancel;
        assert_eq!(
            intent(&view, &state, "enter"),
            PrivateKeysKeyIntent::ActivateFocus
        );
    }

    #[test]
    fn pending_calls_swallow_every_key_in_every_layer() {
        let views = [
            manager_view(),
            generate_view(),
            generate_result_view(),
            import_view(0),
            import_view(1),
            export_view(),
            deploy_view(),
            remove_confirm_view(),
        ];
        for view in &views {
            let mut state = synced(view);
            state.pending = Some(PrivateKeysPending::Generate);
            state.pending_started = Some(Instant::now());
            for key in ["escape", "enter", "space", "tab", "a", "backspace", "down"] {
                assert_eq!(
                    intent(view, &state, key),
                    PrivateKeysKeyIntent::Ignore,
                    "pending must swallow {key} in {:?}",
                    view.active_layer()
                );
            }
            assert_eq!(
                intent_mods(view, &state, "v", ctrl()),
                PrivateKeysKeyIntent::Ignore
            );
        }
        // Hidden layer ignores everything too.
        let hidden = PrivateKeysView::default();
        let state = PrivateKeysState::default();
        for key in ["escape", "enter", "a", "tab"] {
            assert_eq!(intent(&hidden, &state, key), PrivateKeysKeyIntent::Ignore);
        }
    }

    // -----------------------------------------------------------------------
    // Drafts, filters, secrets
    // -----------------------------------------------------------------------

    #[test]
    fn secret_buffers_are_masked_redacted_and_never_cleared_by_render_state() {
        // Debug never prints secret plaintext; masked preview only bullets.
        let secret = RedactedText::from("super-secret-passphrase");
        assert_eq!(format!("{secret:?}"), "RedactedText(***)");
        assert!(!format!("{secret:?}").contains("super-secret"));
        assert_eq!(secret.as_str(), "super-secret-passphrase");
        assert!(!secret.is_empty());
        assert_eq!(
            secret.len_chars(),
            "super-secret-passphrase".chars().count()
        );
        assert_eq!(secret.bullets(), "•".repeat(23));
        assert!(!secret.bullets().contains("super"));
        let multiline =
            RedactedText::from("-----BEGIN OPENSSH PRIVATE KEY-----\nabc\n-----END-----");
        let preview = multiline.masked_multiline_preview();
        assert!(!preview.contains("BEGIN"));
        assert!(!preview.contains("abc"));
        assert!(preview.contains('\n'));
        assert!(preview.chars().all(|c| c == '•' || c == '\n'));

        let mut state = synced(&generate_view());
        state.append_text(PrivateKeysTextField::GeneratePassphrase, "gen-secret");
        state.append_text(PrivateKeysTextField::GenerateConfirm, "gen-secret");
        state.append_text(PrivateKeysTextField::ManagerPassphrase, "manage-secret");
        state.append_text(PrivateKeysTextField::ImportPassphrase, "import-secret");
        state.append_text(
            PrivateKeysTextField::ImportPasteText,
            "-----BEGIN PRIVATE KEY-----",
        );
        state.append_text(PrivateKeysTextField::ExportPath, "export-secret");
        let debug = format!("{state:?}");
        for plaintext in [
            "gen-secret",
            "manage-secret",
            "import-secret",
            "BEGIN PRIVATE KEY",
        ] {
            assert!(!debug.contains(plaintext), "Debug leaked {plaintext}");
        }
        assert!(debug.contains("RedactedText(***)"));
        // The clear values are still available to the Host update actions.
        assert_eq!(
            state.draft(PrivateKeysTextField::GeneratePassphrase),
            "gen-secret"
        );
        assert_eq!(
            state.draft(PrivateKeysTextField::ManagerPassphrase),
            "manage-secret"
        );
        assert_eq!(
            state.draft(PrivateKeysTextField::ImportPassphrase),
            "import-secret"
        );
        assert_eq!(
            state.draft(PrivateKeysTextField::ImportPasteText),
            "-----BEGIN PRIVATE KEY-----"
        );
        // Secret fields are rendered as bullets by the card; no aria value is
        // ever attached for them (asserted through the draft/display helpers).
        assert_eq!(state.generate_passphrase.bullets(), "••••••••••");
    }

    #[test]
    fn append_and_backspace_filter_input_and_record_full_value_echo() {
        let view = generate_view();
        let mut state = synced(&view);
        assert_eq!(state.generate_label.draft, "generated");
        // Single-line fields filter control characters (newlines / tabs).
        assert!(state.append_text(PrivateKeysTextField::GenerateLabel, "!\n\tX"));
        assert_eq!(state.generate_label.draft, "generated!X");
        assert_eq!(
            state.generate_label.pending_echo.as_deref(),
            Some("generated!X")
        );
        assert!(state.append_text(PrivateKeysTextField::GenerateComment, " extra\nline"));
        assert_eq!(state.generate_comment.draft, "comment extraline");
        assert_eq!(
            state.generate_comment.pending_echo.as_deref(),
            Some("comment extraline")
        );
        // Control-only text does not change the draft.
        assert!(!state.append_text(PrivateKeysTextField::GenerateLabel, "\r\n\t"));
        // Backspace pops one character and records the new full echo.
        assert!(state.backspace(PrivateKeysTextField::GenerateLabel));
        assert_eq!(state.generate_label.draft, "generated!");
        assert_eq!(
            state.generate_label.pending_echo.as_deref(),
            Some("generated!")
        );
        state.generate_label.draft.clear();
        state.generate_label.pending_echo = None;
        assert!(!state.backspace(PrivateKeysTextField::GenerateLabel));

        // Import paste keeps newlines, normalizes CRLF/CR, drops NUL and other
        // controls, and never records an echo (Host always projects "").
        assert!(state.append_text(
            PrivateKeysTextField::ImportPasteText,
            "-----BEGIN\r\nline\rX\0Y"
        ));
        assert_eq!(state.import_paste.as_str(), "-----BEGIN\nline\nXY");
        assert!(state.append_text(PrivateKeysTextField::ImportPasteText, "\nEND-----"));
        assert_eq!(
            state.import_paste.as_str(),
            "-----BEGIN\nline\nXY\nEND-----"
        );
        assert!(state.backspace(PrivateKeysTextField::ImportPasteText));
        assert_eq!(state.import_paste.as_str(), "-----BEGIN\nline\nXY\nEND----");

        // Secret single-line buffers filter controls too.
        assert!(state.append_text(PrivateKeysTextField::GeneratePassphrase, "pa\nss\r"));
        assert_eq!(state.generate_passphrase.as_str(), "pass");
        assert!(state.append_text(PrivateKeysTextField::ManagerPassphrase, "m\r\n "));
        assert_eq!(state.passphrase.as_str(), "m ");
        // Rename draft is local: append/backspace work, no echo guard exists.
        state.rename_prompt = true;
        assert!(state.append_text(PrivateKeysTextField::Rename, "New"));
        assert_eq!(state.draft(PrivateKeysTextField::Rename), "New");
        assert!(state.backspace(PrivateKeysTextField::Rename));
        assert_eq!(state.draft(PrivateKeysTextField::Rename), "Ne");
        // Append clears copy feedback / inline error.
        state.copy_feedback = true;
        state.inline_error = Some("old".to_owned());
        assert!(state.append_text(PrivateKeysTextField::ExportPath, "C:/x"));
        assert!(!state.copy_feedback);
        assert!(state.inline_error.is_none());
    }

    #[test]
    fn echo_guard_keeps_local_draft_until_matching_host_echo_arrives() {
        let mut view = generate_view();
        let mut state = synced(&view);
        state.generate_label.draft.clear();
        state.generate_label.pending_echo = None;
        assert!(state.append_text(PrivateKeysTextField::GenerateLabel, "w"));
        assert_eq!(state.generate_label.draft, "w");
        assert_eq!(state.generate_label.pending_echo.as_deref(), Some("w"));

        // Stale projection (older echo) must not overwrite newer local input.
        view.keys_generate_label_text = "generated".to_owned();
        state.sync(&view);
        assert_eq!(state.generate_label.draft, "w");
        assert_eq!(state.generate_label.pending_echo.as_deref(), Some("w"));

        // Matching echo clears the guard.
        view.keys_generate_label_text = "w".to_owned();
        state.sync(&view);
        assert_eq!(state.generate_label.draft, "w");
        assert_eq!(state.generate_label.pending_echo, None);

        // With no echo outstanding, a new Host value mirrors into the draft.
        view.keys_generate_label_text = "host-set".to_owned();
        state.sync(&view);
        assert_eq!(state.generate_label.draft, "host-set");
        // Import path / export path / generate comment follow the same rule.
        let mut import = import_view(0).clone();
        import.private_keys_import_path_text = "C:/old".to_owned();
        let mut import_state = synced(&import);
        assert_eq!(import_state.import_path.draft, "C:/old");
        assert!(import_state.append_text(PrivateKeysTextField::ImportPath, "/new"));
        assert_eq!(
            import_state.import_path.pending_echo.as_deref(),
            Some("C:/old/new")
        );
        import.private_keys_import_path_text = "C:/old".to_owned();
        import_state.sync(&import);
        assert_eq!(import_state.import_path.draft, "C:/old/new");
        import.private_keys_import_path_text = "C:/old/new".to_owned();
        import_state.sync(&import);
        assert_eq!(import_state.import_path.pending_echo, None);
    }

    // -----------------------------------------------------------------------
    // Sync / reset semantics
    // -----------------------------------------------------------------------

    #[test]
    fn sync_resets_on_fresh_open_and_hidden_projection_clears_everything() {
        let view = manager_view();
        let mut state = PrivateKeysState::default();
        // Write to a stale state before any projection arrives.
        state.pending = Some(PrivateKeysPending::Generate);
        state.pending_started = Some(Instant::now());
        state.inline_error = Some("stale".to_owned());
        state.passphrase = RedactedText::from("stale-secret");
        state.generate_passphrase = RedactedText::from("stale-gen-secret");
        state.import_paste = RedactedText::from("stale-paste-secret");
        state.copy_feedback = true;
        state.rename_prompt = true;
        state.focus = PrivateKeysFocus::GenSubmit;
        state.sync(&view);
        assert!(state.rendered_open);
        assert_eq!(state.focus, PrivateKeysFocus::List);
        assert!(state.pending.is_none());
        assert!(state.pending_started.is_none());
        assert!(state.inline_error.is_none());
        assert!(state.passphrase.is_empty());
        assert!(state.generate_passphrase.is_empty());
        assert!(state.import_paste.is_empty());
        assert!(!state.copy_feedback);
        assert!(!state.rename_prompt);
        assert_eq!(state.rendered_selected_key, "key-1");
        assert_eq!(state.generate_label.draft, "");
        assert_eq!(state.export_path.draft, "");

        // Hidden projection wipes every buffer, pending guard and transient.
        state.pending = Some(PrivateKeysPending::Generate);
        state.pending_started = Some(Instant::now());
        state.inline_error = Some("boom".to_owned());
        state.passphrase = RedactedText::from("secret-1");
        state.generate_passphrase = RedactedText::from("secret-2");
        state.import_passphrase = RedactedText::from("secret-3");
        state.import_paste = RedactedText::from("secret-4");
        state.rename_prompt = true;
        state.rename = "secret-name".to_owned();
        state.copy_feedback = true;
        let mut hidden = view.clone();
        hidden.private_keys_modal_visible = false;
        state.sync(&hidden);
        assert!(!state.rendered_open);
        assert_eq!(state.focus, PrivateKeysFocus::List);
        assert!(state.pending.is_none());
        assert!(state.pending_started.is_none());
        assert!(state.inline_error.is_none());
        assert!(state.passphrase.is_empty());
        assert!(state.generate_passphrase.is_empty());
        assert!(state.import_passphrase.is_empty());
        assert!(state.import_paste.is_empty());
        assert!(state.rename.is_empty());
        assert!(!state.rename_prompt);
        assert!(!state.copy_feedback);
        assert!(state.generate_label.draft.is_empty());
        assert_eq!(format!("{state:?}").contains("secret-"), false);
        let hidden_debug = format!("{state:?}");
        for plaintext in [
            "secret-1",
            "secret-2",
            "secret-3",
            "secret-4",
            "secret-name",
        ] {
            assert!(!hidden_debug.contains(plaintext));
        }
    }

    #[test]
    fn dialog_close_transitions_clear_secrets_and_selection_change_clears_passphrase() {
        // Generate: opening seeds non-secret drafts; closing clears secrets.
        let gen = generate_view();
        let mut state = synced(&gen);
        assert_eq!(state.focus, PrivateKeysFocus::GenAlgorithm);
        assert_eq!(state.generate_label.draft, "generated");
        assert_eq!(state.generate_comment.draft, "comment");
        state.append_text(PrivateKeysTextField::GeneratePassphrase, "gen-secret");
        state.append_text(PrivateKeysTextField::GenerateConfirm, "gen-secret");
        assert_eq!(state.generate_passphrase.as_str(), "gen-secret");
        let mut closed = gen.clone();
        closed.keys_generate_visible = false;
        state.sync(&closed);
        assert!(state.generate_passphrase.is_empty());
        assert!(state.generate_confirm.is_empty());
        assert!(!state.rendered_generate_open);
        assert_eq!(
            state.focus,
            PrivateKeysFocus::List,
            "focus restored to manager"
        );
        assert_eq!(
            private_keys_layer(&closed, &state),
            PrivateKeysLayer::Manager
        );

        // Import: opening seeds label/path, clears secrets; closing clears them.
        let mut import = import_view(0);
        import.private_keys_import_label_text = "label".to_owned();
        import.private_keys_import_path_text = "C:/key".to_owned();
        let mut state = synced(&import);
        assert_eq!(state.focus, PrivateKeysFocus::ImportLabel);
        assert_eq!(state.import_label.draft, "label");
        assert_eq!(state.import_path.draft, "C:/key");
        state.append_text(PrivateKeysTextField::ImportPassphrase, "import-secret");
        state.append_text(PrivateKeysTextField::ImportPasteText, "pasted-secret");
        let mut closed = import.clone();
        closed.keys_import_visible = false;
        state.sync(&closed);
        assert!(state.import_passphrase.is_empty());
        assert!(state.import_paste.is_empty());
        assert!(state.import_label.draft.is_empty());
        assert!(state.import_path.draft.is_empty());
        assert!(!state.rendered_import_open);
        assert_eq!(state.focus, PrivateKeysFocus::List);

        // Export open -> focus path; close -> clears drafts and focus.
        let export = export_view();
        let mut state = synced(&export);
        assert_eq!(state.focus, PrivateKeysFocus::ExportPath);
        assert_eq!(state.export_path.draft, "C:/cfg/Work key.pub");
        let mut closed = export.clone();
        closed.keys_export_visible = false;
        state.sync(&closed);
        assert_eq!(state.export_path.draft, "");
        assert_eq!(state.focus, PrivateKeysFocus::List);
        assert!(!state.rendered_export_open);

        // Deploy open -> focus target; close -> focus restored.
        let deploy = deploy_view();
        let mut state = synced(&deploy);
        assert_eq!(state.focus, PrivateKeysFocus::DeployTarget);
        let mut closed = deploy.clone();
        closed.private_keys_deploy_confirm_visible = false;
        state.sync(&closed);
        assert_eq!(state.focus, PrivateKeysFocus::List);
        assert!(!state.rendered_deploy_open);

        // Selection change clears the write-only manager passphrase buffer.
        let view = manager_view();
        let mut state = synced(&view);
        state.focus = PrivateKeysFocus::PassphraseInput;
        state.append_text(PrivateKeysTextField::ManagerPassphrase, "manager-secret");
        assert_eq!(state.passphrase.as_str(), "manager-secret");
        let mut other = view.clone();
        other.private_keys_rows[0].selected = false;
        other.private_keys_rows[1].selected = true;
        other.private_keys_selected_index = 1;
        state.sync(&other);
        assert!(state.passphrase.is_empty());
        assert_eq!(state.rendered_selected_key, "key-2");

        // Import tab switch keeps existing buffers but keeps focus on a field
        // that exists on the new tab.
        let paste = import_view(1);
        let state = synced(&paste);
        assert_eq!(state.focus, PrivateKeysFocus::ImportLabel);
        let file = import_view(0);
        let mut state = synced(&file);
        state.focus = PrivateKeysFocus::ImportPath;
        state.sync(&paste);
        assert_eq!(state.focus, PrivateKeysFocus::ImportPasteText);
        state.sync(&file);
        assert_eq!(state.focus, PrivateKeysFocus::ImportPath);
        assert_eq!(state.rendered_import_tab, 0);
    }

    // -----------------------------------------------------------------------
    // Pending resolution: passphrase, rename, generate, import/export/deploy,
    // remove, test, errors/timeouts
    // -----------------------------------------------------------------------

    #[test]
    fn save_and_forget_passphrase_pending_resolution_and_errors() {
        let now = Instant::now();
        let mut view = manager_view();
        let mut state = synced(&view);
        assert!(state.append_text(PrivateKeysTextField::ManagerPassphrase, "pw"));
        assert!(state.begin_save_passphrase(&view, now));
        assert_eq!(state.pending, Some(PrivateKeysPending::SavePassphrase));
        assert!(!private_keys_save_passphrase_enabled(&view, &state));
        // Stale projection with the old stored flag does not resolve.
        state.sync(&view);
        assert_eq!(state.pending, Some(PrivateKeysPending::SavePassphrase));
        // Host reports the passphrase as stored → success clears the buffer.
        view.private_keys_passphrase_stored = true;
        view.private_keys_status_kind_text = "private-key-passphrase-saved".to_owned();
        view.private_keys_status_text = "Passphrase saved for `Work key`.".to_owned();
        view.private_keys_status_param_1_text = "Work key".to_owned();
        state.sync(&view);
        assert_eq!(state.pending, None);
        assert!(state.passphrase.is_empty());
        assert!(state.inline_error.is_none());

        // Save failure via worker status keeps the buffer for retry and shows
        // the localized prefix + raw detail.
        let view = manager_view();
        let mut state = synced(&view);
        state.append_text(PrivateKeysTextField::ManagerPassphrase, "bad-pw");
        assert!(state.begin_save_passphrase(&view, now));
        state.observe_status("save_selected_private_key_passphrase: wrong passphrase");
        assert_eq!(state.pending, None);
        assert_eq!(state.passphrase.as_str(), "bad-pw");
        let error = state.inline_error.clone().expect("inline error");
        assert!(error.starts_with("保存口令失败："));
        assert!(error.contains("wrong passphrase"));

        // Save failure via a resolved Host status kind (not a worker error).
        let mut view = manager_view();
        let mut state = synced(&view);
        state.append_text(PrivateKeysTextField::ManagerPassphrase, "bad-pw");
        assert!(state.begin_save_passphrase(&view, now));
        view.private_keys_status_kind_text = "private-key-passphrase-save-failed".to_owned();
        view.private_keys_status_text = "Cannot save passphrase: wrong passphrase".to_owned();
        view.private_keys_status_param_1_text = "wrong passphrase".to_owned();
        state.sync(&view);
        assert_eq!(state.pending, None);
        let error = state.inline_error.clone().expect("inline error");
        assert_eq!(error, "无法保存口令：wrong passphrase");
        assert_eq!(state.passphrase.as_str(), "bad-pw");

        // Forget: only enabled with a stored passphrase; success clears.
        let mut stored = manager_view();
        stored.private_keys_passphrase_stored = true;
        let mut state = synced(&stored);
        assert!(state.begin_forget_passphrase(&stored, now));
        assert_eq!(state.pending, Some(PrivateKeysPending::ForgetPassphrase));
        state.sync(&stored);
        assert_eq!(state.pending, Some(PrivateKeysPending::ForgetPassphrase));
        let mut forgotten = stored.clone();
        forgotten.private_keys_passphrase_stored = false;
        forgotten.private_keys_status_kind_text = "private-key-passphrase-forgotten".to_owned();
        state.sync(&forgotten);
        assert_eq!(state.pending, None);
        assert!(state.inline_error.is_none());

        // Forget failure via worker status.
        let mut state = synced(&stored);
        assert!(state.begin_forget_passphrase(&stored, now));
        state.observe_status("forget_selected_private_key_passphrase: store locked");
        assert_eq!(state.pending, None);
        let error = state.inline_error.clone().expect("inline error");
        assert!(error.starts_with("忘记口令失败："));
        assert!(error.contains("store locked"));
        // No selection / non-manager layer cannot begin.
        let mut state = synced(&stored);
        assert!(!state.begin_save_passphrase(&export_view(), now));
        assert!(!state.begin_forget_passphrase(&export_view(), now));
    }

    #[test]
    fn rename_is_local_until_submit_and_commits_only_on_host_echo() {
        let now = Instant::now();
        let view = manager_view();
        let mut state = synced(&view);
        assert!(state.open_rename_prompt(&view));
        assert!(state.rename_prompt);
        assert!(state.rename.is_empty());
        assert!(state.append_text(PrivateKeysTextField::Rename, "  Renamed key  "));
        // Typing never changes the Host row.
        assert_eq!(view.private_keys_rows[0].label, "Work key");
        assert_eq!(state.draft(PrivateKeysTextField::Rename), "  Renamed key  ");
        assert!(state.begin_rename(&view, now));
        assert_eq!(state.pending, Some(PrivateKeysPending::Rename));
        assert_eq!(
            method_and_args(&rename_selected_private_key_action(state.rename.trim())),
            (
                "rename_selected_private_key",
                vec![HostArg::Str("Renamed key".to_owned())]
            )
        );
        // Stale projection with the old label does not resolve and never
        // renames optimistically.
        state.sync(&view);
        assert_eq!(state.pending, Some(PrivateKeysPending::Rename));
        // Host echo with the new label resolves and closes the prompt.
        let mut renamed = view.clone();
        renamed.private_keys_rows[0].label = "Renamed key".to_owned();
        renamed.private_keys_status_kind_text = "private-key-renamed".to_owned();
        state.sync(&renamed);
        assert_eq!(state.pending, None);
        assert!(!state.rename_prompt);
        assert!(state.rename.is_empty());
        assert_eq!(state.focus, PrivateKeysFocus::List);
        assert!(state.inline_error.is_none());

        // Empty / whitespace label never begins a Host call.
        let mut state = synced(&view);
        assert!(state.open_rename_prompt(&view));
        assert!(state.append_text(PrivateKeysTextField::Rename, "   "));
        assert!(!state.begin_rename(&view, now));
        assert!(state.pending.is_none());
        // The identical (trimmed) label is a no-op: no Host call, no pending.
        let mut state = synced(&view);
        assert!(state.open_rename_prompt(&view));
        assert!(state.append_text(PrivateKeysTextField::Rename, "  Work key  "));
        assert!(!private_keys_rename_can_submit(&view, &state));
        assert!(!state.begin_rename(&view, now));
        assert!(state.pending.is_none());
        // A Host-projected rename status is a success fallback even when the
        // row lookup cannot prove the label changed (e.g. trimmed echo).
        let mut state = synced(&view);
        assert!(state.open_rename_prompt(&view));
        assert!(state.append_text(PrivateKeysTextField::Rename, "Other"));
        assert!(private_keys_rename_can_submit(&view, &state));
        assert!(state.begin_rename(&view, now));
        let mut renamed_status = view.clone();
        renamed_status.private_keys_status_kind_text = "private-key-renamed".to_owned();
        renamed_status.private_keys_status_text = "Renamed managed key to `Work key`.".to_owned();
        state.sync(&renamed_status);
        assert_eq!(state.pending, None);
        assert!(!state.rename_prompt);

        // Failure keeps the prompt open with the draft + inline error.
        let mut state = synced(&view);
        assert!(state.open_rename_prompt(&view));
        state.append_text(PrivateKeysTextField::Rename, "Bad label");
        assert!(state.begin_rename(&view, now));
        state.observe_status("rename_selected_private_key: invalid label");
        assert_eq!(state.pending, None);
        assert!(state.rename_prompt);
        assert_eq!(state.rename, "Bad label");
        let error = state.inline_error.clone().expect("inline error");
        assert!(error.starts_with("重命名私钥失败："));
        assert!(error.contains("invalid label"));
        // Cancel closes the prompt with no Host call and clears the draft.
        state.close_rename_prompt();
        assert!(!state.rename_prompt);
        assert!(state.rename.is_empty());
        assert_eq!(state.focus, PrivateKeysFocus::List);
    }

    #[test]
    fn generate_pending_resolves_on_result_error_or_timeout() {
        let now = Instant::now();
        let mut view = generate_view();
        let mut state = synced(&view);
        assert!(state.append_text(PrivateKeysTextField::GeneratePassphrase, "pw"));
        assert!(state.append_text(PrivateKeysTextField::GenerateConfirm, "pw"));
        assert!(state.begin_generate(&view, now));
        assert_eq!(state.pending, Some(PrivateKeysPending::Generate));
        assert!(
            !state.begin_generate(&view, now),
            "pending guard blocks double submit"
        );
        // A projection with no result / no new error keeps the call pending.
        state.sync(&view);
        assert_eq!(state.pending, Some(PrivateKeysPending::Generate));
        // Result page appears → resolved, secrets cleared, focus on Copy.
        view.keys_generate_result_visible = true;
        view.keys_generate_public_key_text = "ssh-ed25519 AAAAgenerated".to_owned();
        view.keys_generate_fingerprint_text = "SHA256:generated".to_owned();
        view.keys_generate_result_label_text = "generated".to_owned();
        view.private_keys_status_kind_text = "private-key-generated".to_owned();
        state.sync(&view);
        assert_eq!(state.pending, None);
        assert!(state.inline_error.is_none());
        assert_eq!(state.focus, PrivateKeysFocus::GenCopy);
        assert!(state.generate_passphrase.is_empty());
        assert!(state.generate_confirm.is_empty());
        assert_eq!(
            private_keys_layer(&view, &state),
            PrivateKeysLayer::GenerateResult
        );

        // Passphrase mismatch: Host projects keys_generate_error_text.
        let mut view = generate_view();
        let mut state = synced(&view);
        state.append_text(PrivateKeysTextField::GeneratePassphrase, "one");
        state.append_text(PrivateKeysTextField::GenerateConfirm, "two");
        assert!(state.begin_generate(&view, now));
        view.keys_generate_error_text = "The passphrase confirmation does not match.".to_owned();
        view.private_keys_status_kind_text = "private-key-generate-passphrase-mismatch".to_owned();
        view.private_keys_status_text = view.keys_generate_error_text.clone();
        state.sync(&view);
        assert_eq!(state.pending, None);
        assert_eq!(
            state.inline_error.as_deref(),
            Some("The passphrase confirmation does not match.")
        );
        // The Host did not clear the buffers on failure; the local buffers stay.
        assert_eq!(state.generate_passphrase.as_str(), "one");
        assert_eq!(state.generate_confirm.as_str(), "two");
        assert_eq!(state.focus, PrivateKeysFocus::GenAlgorithm);
        // Timeout: inline Chinese failure, pending dropped, dialog stays open.
        let mut state = synced(&view);
        assert!(state.begin_generate(&view, now));
        state.observe_timeout(now + PRIVATE_KEYS_TIMEOUT);
        assert_eq!(state.pending, None);
        assert_eq!(
            state.inline_error.as_deref(),
            Some("生成私钥未完成，请重试。")
        );
        // Just before the budget the call stays pending.
        let mut state = synced(&view);
        assert!(state.begin_generate(&view, now));
        state.observe_timeout(now + PRIVATE_KEYS_TIMEOUT - Duration::from_millis(1));
        assert_eq!(state.pending, Some(PrivateKeysPending::Generate));
        // Worker failure resolves with the localized prefix + detail.
        state.observe_status("generate_private_key_from_form: denied");
        assert_eq!(state.pending, None);
        assert_eq!(state.inline_error.as_deref(), Some("生成私钥失败：denied"));
    }

    #[test]
    fn import_export_and_deploy_pending_resolution_and_errors() {
        let now = Instant::now();
        // Import success closes the Host dialog and clears both buffers.
        let paste = import_view(1);
        let mut state = synced(&paste);
        state.append_text(PrivateKeysTextField::ImportPassphrase, "import-pw");
        state.append_text(
            PrivateKeysTextField::ImportPasteText,
            "-----BEGIN PRIVATE KEY-----",
        );
        assert!(state.begin_import(&paste, now));
        assert_eq!(state.pending, Some(PrivateKeysPending::Import));
        state.sync(&paste);
        assert_eq!(state.pending, Some(PrivateKeysPending::Import));
        let mut done = paste.clone();
        done.keys_import_visible = false;
        done.private_keys_status_kind_text = "private-key-imported".to_owned();
        state.sync(&done);
        assert_eq!(state.pending, None);
        assert!(state.inline_error.is_none());
        assert!(state.import_passphrase.is_empty());
        assert!(state.import_paste.is_empty());
        assert_eq!(state.focus, PrivateKeysFocus::List);
        assert_eq!(state.import_label.draft, "");

        // Import failure keeps the dialog open with Host error text inline.
        let mut fail = import_view(0);
        fail.private_keys_import_enabled = true;
        let mut state = synced(&fail);
        state.append_text(PrivateKeysTextField::ImportPath, "C:/missing");
        assert!(state.begin_import(&fail, now));
        fail.keys_import_error_text = "Failed to read `C:/missing`: not found".to_owned();
        fail.private_keys_status_kind_text = "private-key-import-read-failed".to_owned();
        state.sync(&fail);
        assert_eq!(state.pending, None);
        assert!(state
            .inline_error
            .as_deref()
            .unwrap_or("")
            .contains("Failed to read"));
        assert_eq!(private_keys_layer(&fail, &state), PrivateKeysLayer::Import);
        assert_eq!(state.import_path.draft, "C:/missing");
        let mut state = synced(&fail);
        state.append_text(PrivateKeysTextField::ImportPath, "C:/missing");
        assert!(state.begin_import(&fail, now));
        state.observe_status("import_private_key_from_dialog: denied");
        assert!(state
            .inline_error
            .as_deref()
            .unwrap_or("")
            .starts_with("导入私钥失败："));

        // Export success closes the Host dialog.
        let export = export_view();
        let mut state = synced(&export);
        assert!(state.begin_export(&export, now));
        assert_eq!(state.pending, Some(PrivateKeysPending::Export));
        let mut done = export.clone();
        done.keys_export_visible = false;
        done.private_keys_status_kind_text = "private-key-exported".to_owned();
        state.sync(&done);
        assert_eq!(state.pending, None);
        assert!(state.inline_error.is_none());
        assert_eq!(state.focus, PrivateKeysFocus::List);

        // Export failure inline error, dialog stays open.
        let mut fail = export_view();
        let mut state = synced(&fail);
        assert!(state.begin_export(&fail, now));
        fail.keys_export_error_text = "Export failed: denied".to_owned();
        fail.private_keys_status_kind_text = "private-key-export-failed".to_owned();
        state.sync(&fail);
        assert_eq!(state.pending, None);
        assert_eq!(state.inline_error.as_deref(), Some("Export failed: denied"));
        assert_eq!(private_keys_layer(&fail, &state), PrivateKeysLayer::Export);
        let mut state = synced(&fail);
        assert!(state.begin_export(&fail, now));
        state.observe_status("export_private_key_to_path: access denied");
        assert_eq!(
            state.inline_error.as_deref(),
            Some("导出公钥失败：access denied")
        );

        // Deploy success: confirm visible clears with the "deployed" status.
        let deploy = deploy_view();
        let mut state = synced(&deploy);
        assert!(state.begin_deploy_confirm(&deploy, now));
        assert_eq!(state.pending, Some(PrivateKeysPending::DeployConfirm));
        let mut done = deploy.clone();
        done.private_keys_deploy_confirm_visible = false;
        done.private_keys_status_kind_text = "private-key-deployed".to_owned();
        done.private_keys_status_text =
            "Deployed `Work key` to alice@alpha:22 (idempotent append, exit status 0).".to_owned();
        done.private_keys_status_param_1_text = "Work key".to_owned();
        done.private_keys_status_param_2_text = "alice@alpha:22".to_owned();
        state.sync(&done);
        assert_eq!(state.pending, None);
        assert!(state.inline_error.is_none());
        assert_eq!(state.focus, PrivateKeysFocus::List);
        assert_eq!(
            private_keys_status_display(&done),
            "已将 `Work key` 部署到 alice@alpha:22（幂等追加，退出状态 0）。"
        );
        // Deploy exit-failure resolves with the localized failure inline and
        // never fakes success.
        let mut state = synced(&deploy);
        assert!(state.begin_deploy_confirm(&deploy, now));
        let mut failed = deploy.clone();
        failed.private_keys_deploy_confirm_visible = false;
        failed.private_keys_status_kind_text = "private-key-deploy-exit-failed".to_owned();
        failed.private_keys_status_text =
            "Deploy command failed on alice@alpha:22 with exit status 1.".to_owned();
        failed.private_keys_status_param_1_text = "alice@alpha:22".to_owned();
        failed.private_keys_status_param_2_text = "1".to_owned();
        state.sync(&failed);
        assert_eq!(state.pending, None);
        assert_eq!(
            state.inline_error.as_deref(),
            Some("在 alice@alpha:22 上执行部署命令失败，退出状态 1。")
        );
        // Deploy worker failure.
        let mut state = synced(&deploy);
        assert!(state.begin_deploy_confirm(&deploy, now));
        state.observe_status("confirm_private_key_deploy: connection refused");
        assert_eq!(state.pending, None);
        assert_eq!(
            state.inline_error.as_deref(),
            Some("部署私钥失败：connection refused")
        );
        // Deploy timeout.
        let mut state = synced(&deploy);
        assert!(state.begin_deploy_confirm(&deploy, now));
        state.observe_timeout(now + PRIVATE_KEYS_TIMEOUT);
        assert_eq!(state.pending, None);
        assert_eq!(
            state.inline_error.as_deref(),
            Some("部署私钥未完成，请重试。")
        );
    }

    #[test]
    fn remove_request_confirm_flow_host_echo_error_and_timeout() {
        let now = Instant::now();
        let view = manager_view();
        let mut state = synced(&view);
        // Row context-menu Remove → prepare + remove_from_menu pair (pending
        // guarded).
        let actions = private_keys_row_menu_actions(
            &mut state,
            &view,
            0,
            PrivateKeysRowMenuAction::Remove,
            now,
        );
        assert_eq!(actions.len(), 2);
        assert_eq!(
            method_and_args(&actions[0]),
            ("prepare_private_key_context_menu", vec![HostArg::Int(0)])
        );
        assert_eq!(
            method_and_args(&actions[1]),
            ("remove_private_key_from_menu", Vec::new())
        );
        assert_eq!(state.pending, Some(PrivateKeysPending::RemoveRequest));
        // No local confirmation: the card appears only when the Host projects
        // private_keys_remove_confirm_visible.
        state.sync(&view);
        assert_eq!(
            private_keys_layer(&view, &state),
            PrivateKeysLayer::Manager,
            "no optimistic confirmation"
        );
        assert_eq!(state.pending, Some(PrivateKeysPending::RemoveRequest));
        let mut confirm = remove_confirm_view();
        confirm.private_keys_status_kind_text = "private-key-remove-confirm".to_owned();
        confirm.private_keys_status_text = "Confirm removal of `Work key`.".to_owned();
        state.sync(&confirm);
        assert_eq!(state.pending, None);
        assert!(state.inline_error.is_none());
        assert_eq!(
            private_keys_layer(&confirm, &state),
            PrivateKeysLayer::RemoveConfirm
        );
        // Rows are untouched until the Host removes them.
        assert_eq!(confirm.private_keys_rows.len(), 2);

        // A request timeout shows the inline failure on the manager; no
        // confirmation is fabricated.
        let mut state = synced(&view);
        let actions = private_keys_row_menu_actions(
            &mut state,
            &view,
            0,
            PrivateKeysRowMenuAction::Remove,
            now,
        );
        assert_eq!(actions.len(), 2);
        state.observe_timeout(now + PRIVATE_KEYS_TIMEOUT);
        assert_eq!(state.pending, None);
        assert_eq!(
            state.inline_error.as_deref(),
            Some("请求移除私钥未完成，请重试。")
        );
        assert_eq!(private_keys_layer(&view, &state), PrivateKeysLayer::Manager);

        // Red button path only: begin_remove_confirm requires the projected
        // RemoveConfirm layer + selection; pending blocks a second click.
        let mut state = synced(&confirm);
        assert!(state.begin_remove_confirm(&confirm, now));
        assert_eq!(state.pending, Some(PrivateKeysPending::RemoveConfirm));
        assert!(!state.begin_remove_confirm(&confirm, now));
        assert!(!private_keys_remove_confirm_enabled(&confirm, true));
        // Worker failure keeps the Host confirmation visible + inline error.
        state.observe_status("confirm_private_key_remove: file in use");
        assert_eq!(state.pending, None);
        assert_eq!(
            state.inline_error.as_deref(),
            Some("移除私钥失败：file in use")
        );
        assert_eq!(
            private_keys_layer(&confirm, &state),
            PrivateKeysLayer::RemoveConfirm
        );
        assert_eq!(confirm.private_keys_rows.len(), 2);
        // Retry, then Host removes the row and clears the flag.
        assert!(state.begin_remove_confirm(&confirm, now));
        let mut removed = confirm.clone();
        removed.private_keys_remove_confirm_visible = false;
        removed.private_keys_rows.remove(0);
        removed.private_keys_rows[0].selected = true;
        removed.private_keys_selected_index = 0;
        removed.private_keys_status_kind_text = "private-key-removed".to_owned();
        removed.private_keys_status_text = "Removed managed key `Work key`.".to_owned();
        removed.private_keys_status_param_1_text = "Work key".to_owned();
        state.sync(&removed);
        assert_eq!(state.pending, None);
        assert!(state.inline_error.is_none());
        assert_eq!(
            private_keys_layer(&removed, &state),
            PrivateKeysLayer::Manager
        );
        assert_eq!(removed.private_keys_rows.len(), 1);
        assert_eq!(state.rendered_selected_key, "key-2");
        // A failure while the confirm flag stays visible resolves the pending
        // call and keeps the card open with the Host error.
        let mut state = synced(&confirm);
        assert!(state.begin_remove_confirm(&confirm, now));
        let mut failed = confirm.clone();
        failed.private_keys_status_kind_text = "private-key-remove-failed".to_owned();
        failed.private_keys_status_text = "Remove failed: denied".to_owned();
        failed.private_keys_status_param_1_text = "denied".to_owned();
        state.sync(&failed);
        assert_eq!(state.pending, None);
        assert_eq!(state.inline_error.as_deref(), Some("移除失败：denied"));
        assert_eq!(
            private_keys_layer(&failed, &state),
            PrivateKeysLayer::RemoveConfirm
        );
        assert_eq!(failed.private_keys_rows.len(), 2);
        // Remove-confirm timeout likewise stays until the Host clears it.
        let mut state = synced(&confirm);
        assert!(state.begin_remove_confirm(&confirm, now));
        state.observe_timeout(now + PRIVATE_KEYS_TIMEOUT);
        assert_eq!(state.pending, None);
        assert_eq!(
            state.inline_error.as_deref(),
            Some("移除私钥未完成，请重试。")
        );
        assert_eq!(
            private_keys_layer(&confirm, &state),
            PrivateKeysLayer::RemoveConfirm
        );
    }

    #[test]
    fn test_export_open_deploy_request_and_rename_request_pending_resolution() {
        let now = Instant::now();
        // Test: resolves when the Host projects a new test_result_text.
        let view = manager_view();
        let mut state = synced(&view);
        let actions = private_keys_row_menu_actions(
            &mut state,
            &view,
            0,
            PrivateKeysRowMenuAction::Test,
            now,
        );
        assert_eq!(actions.len(), 2);
        assert_eq!(state.pending, Some(PrivateKeysPending::Test));
        state.sync(&view);
        assert_eq!(state.pending, Some(PrivateKeysPending::Test));
        let mut tested = view.clone();
        tested.private_keys_test_result_text =
            "Parsed ssh-ed25519 key; fingerprint matches.".to_owned();
        tested.private_keys_status_kind_text = "private-key-test-passed".to_owned();
        tested.private_keys_status_text = "Key test passed for `Work key`.".to_owned();
        tested.private_keys_status_param_1_text = "Work key".to_owned();
        state.sync(&tested);
        assert_eq!(state.pending, None);
        assert!(state.inline_error.is_none());
        // Test failure: status kind + params resolve with localized error.
        let mut state = synced(&view);
        assert!(state.begin_test(&view, now));
        let mut failed = view.clone();
        failed.private_keys_status_kind_text = "private-key-test-failed".to_owned();
        failed.private_keys_status_text = "Key test failed: wrong passphrase".to_owned();
        failed.private_keys_status_param_1_text = "wrong passphrase".to_owned();
        state.sync(&failed);
        assert_eq!(state.pending, None);
        assert_eq!(
            state.inline_error.as_deref(),
            Some("私钥测试失败：wrong passphrase")
        );
        // Test worker failure via the prepare prefix also resolves the pair.
        let mut state = synced(&view);
        assert!(state.begin_test(&view, now));
        state.observe_status("prepare_private_key_context_menu: no such key");
        assert_eq!(state.pending, None);
        assert_eq!(
            state.inline_error.as_deref(),
            Some("私钥测试失败：no such key")
        );

        // Export open: resolves when keys_export_visible turns true; focus
        // moves to the Export path field.
        let mut state = synced(&view);
        let actions = private_keys_row_menu_actions(
            &mut state,
            &view,
            0,
            PrivateKeysRowMenuAction::Export,
            now,
        );
        assert_eq!(actions.len(), 2);
        assert_eq!(state.pending, Some(PrivateKeysPending::ExportOpen));
        let mut opened = view.clone();
        opened.keys_export_visible = true;
        opened.keys_export_path_text = "C:/cfg/Work key.pub".to_owned();
        state.sync(&opened);
        assert_eq!(state.pending, None);
        assert_eq!(
            private_keys_layer(&opened, &state),
            PrivateKeysLayer::Export
        );
        assert_eq!(state.focus, PrivateKeysFocus::ExportPath);
        assert_eq!(state.export_path.draft, "C:/cfg/Work key.pub");
        // Export open with no selection: Host projects requires-selection
        // status → error, no dialog.
        let mut state = synced(&view);
        assert!(state.begin_export_open(&view, now));
        let mut no_sel = view.clone();
        no_sel.private_keys_rows[0].selected = false;
        no_sel.private_keys_rows[1].selected = false;
        no_sel.private_keys_selected_index = -1;
        no_sel.private_keys_status_kind_text = "private-key-export-requires-selection".to_owned();
        no_sel.private_keys_status_text =
            "Select a managed key to export its public key.".to_owned();
        state.sync(&no_sel);
        assert_eq!(state.pending, None);
        assert_eq!(
            state.inline_error.as_deref(),
            Some("请选择一个托管私钥以导出其公钥。")
        );

        // Deploy request: resolves when private_keys_deploy_confirm_visible.
        let mut state = synced(&view);
        let actions = private_keys_row_menu_actions(
            &mut state,
            &view,
            0,
            PrivateKeysRowMenuAction::Deploy,
            now,
        );
        assert_eq!(actions.len(), 2);
        assert_eq!(state.pending, Some(PrivateKeysPending::DeployRequest));
        let mut opened = deploy_view();
        opened.private_keys_status_kind_text = "private-key-deploy-ready".to_owned();
        opened.private_keys_status_text = "Ready to deploy to alice@alpha:22.".to_owned();
        opened.private_keys_status_param_1_text = "alice@alpha:22".to_owned();
        state.sync(&opened);
        assert_eq!(state.pending, None);
        assert_eq!(
            private_keys_layer(&opened, &state),
            PrivateKeysLayer::DeployConfirm
        );
        assert_eq!(state.focus, PrivateKeysFocus::DeployTarget);
        // Deploy request with no live session: Host opens the confirm with a
        // no-targets error text; the card shows that Host error honestly.
        let mut state = synced(&view);
        assert!(state.begin_deploy_request(&view, now));
        let mut no_targets = view.clone();
        no_targets.private_keys_deploy_confirm_visible = true;
        no_targets.keys_deploy_error_text =
            "No live SSH session is available to deploy to. Open an SSH session first.".to_owned();
        no_targets.private_keys_status_kind_text = "private-key-deploy-no-targets".to_owned();
        state.sync(&no_targets);
        assert_eq!(state.pending, None);
        assert_eq!(
            private_keys_layer(&no_targets, &state),
            PrivateKeysLayer::DeployConfirm
        );
        assert!(no_targets.keys_deploy_target_options.is_empty());
        assert!(!no_targets.keys_deploy_error_text.is_empty());
        assert!(private_keys_next_deploy_target(&no_targets, 1).is_none());
    }

    #[test]
    fn worker_status_errors_localize_every_pending_and_pass_unknown_detail_through() {
        let now = Instant::now();
        let all = [
            PrivateKeysPending::Test,
            PrivateKeysPending::ExportOpen,
            PrivateKeysPending::DeployRequest,
            PrivateKeysPending::RemoveRequest,
            PrivateKeysPending::RemoveConfirm,
            PrivateKeysPending::Generate,
            PrivateKeysPending::Import,
            PrivateKeysPending::Export,
            PrivateKeysPending::DeployConfirm,
            PrivateKeysPending::Rename,
            PrivateKeysPending::SavePassphrase,
            PrivateKeysPending::ForgetPassphrase,
        ];
        for pending in all {
            let mut state = PrivateKeysState::default();
            state.rendered_open = true;
            state.pending = Some(pending);
            state.pending_started = Some(now);
            let message = format!("{}: denied: weird detail 42", pending.host_method());
            state.observe_status(&message);
            assert_eq!(state.pending, None, "{:?}", pending);
            let error = state.inline_error.clone().expect("inline error");
            assert!(
                error.contains("denied: weird detail 42"),
                "{:?}: {error}",
                pending
            );
            assert!(
                error
                    .chars()
                    .any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
                "{:?}: localized prefix expected, got {error}",
                pending
            );
            // timeout_message + error_message are non-empty, Chinese, and
            // error_message passes the detail through raw.
            assert!(pending
                .timeout_message()
                .chars()
                .any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)));
            assert!(pending.error_message("raw detail").contains("raw detail"));
            assert_eq!(pending.error_message(""), pending.timeout_message());
            // Unrelated status sentences never resolve the pending call.
            let mut state = PrivateKeysState::default();
            state.rendered_open = true;
            state.pending = Some(pending);
            state.pending_started = Some(now);
            state.observe_status("Selected managed key `Work key`.");
            assert_eq!(
                state.pending,
                Some(pending),
                "{:?} unrelated status",
                pending
            );
        }
        // Two-call pairs also resolve when the prepare call fails.
        for pending in [
            PrivateKeysPending::Test,
            PrivateKeysPending::ExportOpen,
            PrivateKeysPending::DeployRequest,
            PrivateKeysPending::RemoveRequest,
        ] {
            let mut state = PrivateKeysState::default();
            state.rendered_open = true;
            state.pending = Some(pending);
            state.pending_started = Some(now);
            state.observe_status("prepare_private_key_context_menu: bad index");
            assert_eq!(state.pending, None, "{:?}", pending);
            assert!(state
                .inline_error
                .as_deref()
                .unwrap_or("")
                .contains("bad index"));
        }
        // No local pending call: a known Private Keys method failure is still
        // surfaced (unknown detail passthrough), unrelated status is ignored.
        let mut state = PrivateKeysState::default();
        state.rendered_open = true;
        state.observe_status("select_private_key: unknown key");
        let error = state
            .inline_error
            .clone()
            .expect("generic failure surfaced");
        assert!(error.contains("select_private_key"));
        assert!(error.contains("unknown key"));
        let mut state = PrivateKeysState::default();
        state.rendered_open = true;
        state.observe_status("unrelated status sentence");
        assert!(state.inline_error.is_none());
        // Hidden state never surfaces status noise.
        let mut state = PrivateKeysState::default();
        state.observe_status("select_private_key: unknown key");
        assert!(state.inline_error.is_none());
        // Every pending's host_method matches the exact Host dispatch method.
        for (pending, method) in [
            (PrivateKeysPending::Test, "test_private_key_from_menu"),
            (
                PrivateKeysPending::ExportOpen,
                "export_private_key_from_menu",
            ),
            (
                PrivateKeysPending::DeployRequest,
                "deploy_private_key_from_menu",
            ),
            (
                PrivateKeysPending::RemoveRequest,
                "remove_private_key_from_menu",
            ),
            (
                PrivateKeysPending::RemoveConfirm,
                "confirm_private_key_remove",
            ),
            (
                PrivateKeysPending::Generate,
                "generate_private_key_from_form",
            ),
            (PrivateKeysPending::Import, "import_private_key_from_dialog"),
            (PrivateKeysPending::Export, "export_private_key_to_path"),
            (
                PrivateKeysPending::DeployConfirm,
                "confirm_private_key_deploy",
            ),
            (PrivateKeysPending::Rename, "rename_selected_private_key"),
            (
                PrivateKeysPending::SavePassphrase,
                "save_selected_private_key_passphrase",
            ),
            (
                PrivateKeysPending::ForgetPassphrase,
                "forget_selected_private_key_passphrase",
            ),
        ] {
            assert_eq!(pending.host_method(), method);
        }
        assert!(private_keys_error_from_status("not a worker error").is_none());
    }

    #[test]
    fn timeout_anchor_works_for_all_pending_kinds() {
        let now = Instant::now();
        let all = [
            PrivateKeysPending::Test,
            PrivateKeysPending::ExportOpen,
            PrivateKeysPending::DeployRequest,
            PrivateKeysPending::RemoveRequest,
            PrivateKeysPending::RemoveConfirm,
            PrivateKeysPending::Generate,
            PrivateKeysPending::Import,
            PrivateKeysPending::Export,
            PrivateKeysPending::DeployConfirm,
            PrivateKeysPending::Rename,
            PrivateKeysPending::SavePassphrase,
            PrivateKeysPending::ForgetPassphrase,
        ];
        for pending in all {
            let mut state = PrivateKeysState::default();
            state.pending = Some(pending);
            state.pending_started = Some(now);
            state.observe_timeout(now + Duration::from_millis(5_999));
            assert_eq!(state.pending, Some(pending), "{:?}", pending);
            assert!(state.inline_error.is_none());
            state.observe_timeout(now + PRIVATE_KEYS_TIMEOUT);
            assert_eq!(state.pending, None, "{:?}", pending);
            assert_eq!(
                state.inline_error.as_deref(),
                Some(pending.timeout_message()),
                "{:?}",
                pending
            );
        }
    }

    #[test]
    fn button_actions_follow_enablement_and_open_dialogs_without_pending() {
        let now = Instant::now();
        // Empty manager: row buttons return no actions and set no pending.
        let empty = PrivateKeysView {
            private_keys_modal_visible: true,
            ..PrivateKeysView::default()
        };
        let mut state = synced(&empty);
        for action in [
            PrivateKeysRowMenuAction::Rename,
            PrivateKeysRowMenuAction::Test,
            PrivateKeysRowMenuAction::Export,
            PrivateKeysRowMenuAction::Deploy,
            PrivateKeysRowMenuAction::Remove,
        ] {
            assert!(private_keys_row_menu_actions(&mut state, &empty, 0, action, now).is_empty());
            assert!(state.pending.is_none());
            assert!(!state.rename_prompt);
        }
        // Generate / Import open their Host dialogs (single call, no pending).
        let mut state = synced(&manager_view());
        let actions = private_keys_button_actions(
            &mut state,
            &manager_view(),
            PrivateKeysToolbarButton::Generate,
            now,
        );
        assert_eq!(
            method_and_args(&actions[0]),
            ("open_private_keys_generate_dialog", Vec::new())
        );
        assert!(state.pending.is_none());
        let actions = private_keys_button_actions(
            &mut state,
            &manager_view(),
            PrivateKeysToolbarButton::Import,
            now,
        );
        assert_eq!(
            method_and_args(&actions[0]),
            ("open_private_keys_import_dialog", Vec::new())
        );
        let actions = private_keys_button_actions(
            &mut state,
            &manager_view(),
            PrivateKeysToolbarButton::Close,
            now,
        );
        assert_eq!(
            method_and_args(&actions[0]),
            ("close_private_keys_manager", Vec::new())
        );
        // Rename opens only the local prompt, never a Host call.
        let mut state = synced(&manager_view());
        assert!(private_keys_row_menu_actions(
            &mut state,
            &manager_view(),
            0,
            PrivateKeysRowMenuAction::Rename,
            now,
        )
        .is_empty());
        assert!(state.rename_prompt);
        assert!(state.pending.is_none());
        assert_eq!(state.focus, PrivateKeysFocus::RenameInput);
        // Buttons on a sub-dialog layer produce no manager actions.
        let gen = generate_view();
        let mut state = synced(&gen);
        assert!(private_keys_button_actions(
            &mut state,
            &gen,
            PrivateKeysToolbarButton::Generate,
            now,
        )
        .is_empty());
        assert!(state.pending.is_none());
    }

    /// A repeated Test can finish with the same `private-key-test-passed` /
    /// `-failed` status kind, params and result text as the previous attempt.
    /// The intermediate `private-key-selected` projection from
    /// `prepare_private_key_context_menu` is the observable proof that the new
    /// attempt ran; a stale identical projection before it must not resolve.
    #[test]
    fn repeated_test_resolves_through_the_prepare_projection() {
        let now = Instant::now();
        // Prior passed run: identical kind + params + result text.
        let mut view = manager_view();
        view.private_keys_status_kind_text = "private-key-test-passed".to_owned();
        view.private_keys_status_text = "Key test passed for `Work key`.".to_owned();
        view.private_keys_test_result_text =
            "Parsed ssh-ed25519 key; fingerprint matches.".to_owned();
        let mut state = synced(&view);
        assert!(state.begin_test(&view, now));
        // Stale identical projection (before the Host answered): stays pending.
        state.sync(&view);
        assert_eq!(state.pending, Some(PrivateKeysPending::Test));
        assert!(state.inline_error.is_none());
        assert!(!state.pending_progress);
        // prepare_private_key_context_menu projects `private-key-selected`.
        let mut prepared = view.clone();
        prepared.private_keys_status_kind_text = "private-key-selected".to_owned();
        prepared.private_keys_status_text = "Selected managed key `Work key`.".to_owned();
        prepared.private_keys_test_result_text.clear();
        state.sync(&prepared);
        assert_eq!(state.pending, Some(PrivateKeysPending::Test));
        assert!(state.pending_progress);
        // The second call finishes with the identical passed status again.
        state.sync(&view);
        assert_eq!(state.pending, None);
        assert!(state.inline_error.is_none());
        assert!(!state.pending_progress);

        // Prior failed run retried: same failed kind after the prepare step.
        let mut failed = manager_view();
        failed.private_keys_status_kind_text = "private-key-test-failed".to_owned();
        failed.private_keys_status_text = "Key test failed: bad passphrase".to_owned();
        failed.private_keys_status_param_1_text = "bad passphrase".to_owned();
        let mut state = synced(&failed);
        assert!(state.begin_test(&failed, now));
        state.sync(&failed);
        assert_eq!(state.pending, Some(PrivateKeysPending::Test));
        let mut prepared = failed.clone();
        prepared.private_keys_status_kind_text = "private-key-selected".to_owned();
        prepared.private_keys_status_text = "Selected managed key `Work key`.".to_owned();
        state.sync(&prepared);
        assert_eq!(state.pending, Some(PrivateKeysPending::Test));
        assert!(state.pending_progress);
        state.sync(&failed);
        assert_eq!(state.pending, None);
        assert_eq!(
            state.inline_error.as_deref(),
            Some("私钥测试失败：bad passphrase")
        );
        assert!(!state.pending_progress);
        // Also a different failed detail resolves (progress is reset each call).
        let mut state = synced(&failed);
        assert!(state.begin_test(&failed, now));
        assert!(!state.pending_progress);
        let mut prepared = failed.clone();
        prepared.private_keys_status_kind_text = "private-key-selected".to_owned();
        prepared.private_keys_status_text = "Selected managed key `Work key`.".to_owned();
        state.sync(&prepared);
        let mut other_failure = failed.clone();
        other_failure.private_keys_status_text = "Key test failed: wrong key".to_owned();
        other_failure.private_keys_status_param_1_text = "wrong key".to_owned();
        state.sync(&other_failure);
        assert_eq!(state.pending, None);
        assert_eq!(
            state.inline_error.as_deref(),
            Some("私钥测试失败：wrong key")
        );
    }

    /// Regression for the real mouse-hit bug (same class as Proxies
    /// BUG-14-2): a card auto-sized by `flex_col` inside the centred scrim
    /// gives its footer buttons hitboxes outside the window hit-test rect, so
    /// normal mouse clicks never reach the listener. Every Private Keys
    /// sub-dialog card must pin an explicit height; the body takes the
    /// remaining space and scrolls; the footer buttons are the card's last
    /// child (inside the card with padding, so errors stay visible above
    /// them). The manager card stays explicitly 960×680.
    #[test]
    fn subdialog_cards_pin_explicit_heights_and_footer_is_last_child() {
        // Chosen explicit heights (within the lead-prescribed bands).
        assert_eq!(PRIVATE_KEYS_MANAGER_WIDTH, 960.0);
        assert_eq!(PRIVATE_KEYS_MANAGER_HEIGHT, 680.0);
        assert!((430.0..=460.0).contains(&PRIVATE_KEYS_GENERATE_HEIGHT));
        assert!((540.0..=580.0).contains(&PRIVATE_KEYS_IMPORT_HEIGHT));
        assert!((320.0..=360.0).contains(&PRIVATE_KEYS_EXPORT_HEIGHT));
        assert!((440.0..=500.0).contains(&PRIVATE_KEYS_DEPLOY_HEIGHT));
        assert!((230.0..=260.0).contains(&PRIVATE_KEYS_RENAME_HEIGHT));
        assert!((300.0..=340.0).contains(&PRIVATE_KEYS_GENERATE_RESULT_HEIGHT));
        assert!((220.0..=250.0).contains(&PRIVATE_KEYS_REMOVE_HEIGHT));
        for height in [
            PRIVATE_KEYS_RENAME_HEIGHT,
            PRIVATE_KEYS_GENERATE_HEIGHT,
            PRIVATE_KEYS_GENERATE_RESULT_HEIGHT,
            PRIVATE_KEYS_IMPORT_HEIGHT,
            PRIVATE_KEYS_EXPORT_HEIGHT,
            PRIVATE_KEYS_DEPLOY_HEIGHT,
            PRIVATE_KEYS_REMOVE_HEIGHT,
        ] {
            assert!(
                height > 200.0,
                "sub-dialog height {height} too small to be explicit"
            );
            assert!(height <= PRIVATE_KEYS_MANAGER_HEIGHT);
        }

        let source = include_str!("private_keys_dialog.rs");
        let region = |start: &str, end: &str| -> &str {
            let begin = source
                .find(start)
                .unwrap_or_else(|| panic!("missing {start}"));
            let rest = &source[begin..];
            let finish = rest
                .find(end)
                .unwrap_or_else(|| panic!("missing end marker {end} after {start}"));
            &rest[..finish]
        };

        // Shared sub-dialog shell: explicit width + height, flex_1 scrollable
        // body area, divider, footer buttons as the very last child.
        let shell = region(
            "fn private_keys_dialog_shell(",
            "fn private_keys_dialog_buttons(",
        );
        assert!(
            shell.contains("height: f32,"),
            "shell takes an explicit height"
        );
        assert!(shell.contains(".w(px(width))"));
        assert!(
            shell.contains(".h(px(height))"),
            "shell pins the card height"
        );
        assert!(shell.contains(".max_h_full()"));
        assert!(shell.contains(".id(\"private-keys-dialog-body\")"));
        assert!(shell.contains(".flex_1()"));
        assert!(shell.contains(".min_h_0()"));
        assert!(shell.contains(".overflow_y_scroll()"));
        assert!(
            shell.contains(".child(body),"),
            "body lives inside the scroll area"
        );
        assert!(shell.contains(".child(div().flex_none().w_full().h(px(1.0)).bg(theme.border))"));
        let last_child = shell.rfind(".child(").expect("shell child chain");
        assert!(
            shell[last_child..].starts_with(".child(buttons),"),
            "footer buttons must be the shell's last child: {}",
            &shell[last_child..]
        );
        // Footer row itself never shrinks, and stays right-aligned inside the
        // card padding.
        let buttons_fn = region(
            "fn private_keys_dialog_buttons(",
            "fn private_keys_error_block(",
        );
        assert!(buttons_fn.contains("settings_style::form_footer(theme)"));
        assert!(buttons_fn.contains(".justify_end()"));
        assert!(!buttons_fn.contains(".px_5()"));

        // Every Host sub-dialog passes its own explicit height constant into
        // the shell, and builds footer buttons inside the card.
        for (start, end, height_const) in [
            (
                "fn private_keys_rename_card(",
                "fn private_keys_generate_card(",
                "PRIVATE_KEYS_RENAME_HEIGHT",
            ),
            (
                "fn private_keys_generate_card(",
                "fn private_keys_generate_result_card(",
                "PRIVATE_KEYS_GENERATE_HEIGHT",
            ),
            (
                "fn private_keys_generate_result_card(",
                "fn private_keys_import_card(",
                "PRIVATE_KEYS_GENERATE_RESULT_HEIGHT",
            ),
            (
                "fn private_keys_import_card(",
                "fn private_keys_export_card(",
                "PRIVATE_KEYS_IMPORT_HEIGHT",
            ),
            (
                "fn private_keys_export_card(",
                "fn private_keys_deploy_card(",
                "PRIVATE_KEYS_EXPORT_HEIGHT",
            ),
            (
                "fn private_keys_deploy_card(",
                "fn private_keys_remove_card(",
                "PRIVATE_KEYS_DEPLOY_HEIGHT",
            ),
        ] {
            let card = region(start, end);
            assert!(
                card.contains("self.private_keys_dialog_shell("),
                "{start}: uses shell"
            );
            assert!(
                card.contains(&format!("{height_const},")),
                "{start}: passes {height_const} as the explicit shell height"
            );
            assert!(
                card.contains("self.private_keys_dialog_buttons("),
                "{start}: builds footer buttons"
            );
            assert!(card.contains("buttons,"), "{start}: footer passed to shell");
        }

        // The local rename prompt and the generate result use the same shell
        // (their heights are asserted above): both also show inline errors
        // above the footer, inside the scrollable body.
        let rename = region(
            "fn private_keys_rename_card(",
            "fn private_keys_generate_card(",
        );
        assert!(rename.contains("private_keys_error_block("));
        let result = region(
            "fn private_keys_generate_result_card(",
            "fn private_keys_import_card(",
        );
        assert!(result.contains("private_keys_error_block("));

        // Remove confirm (red card): explicit 520×250, scrollable body with
        // the warning + error, divider, footer buttons as its last child.
        let remove = region(
            "fn private_keys_remove_card(",
            "fn private_keys_row_menu_scrim(",
        );
        assert!(remove.contains(".w(px(520.0))"));
        assert!(
            remove.contains(".h(px(PRIVATE_KEYS_REMOVE_HEIGHT))"),
            "red remove card pins its explicit height"
        );
        assert!(remove.contains(".id(\"private-keys-remove-body\")"));
        assert!(remove.contains(".flex_1()"));
        assert!(remove.contains(".min_h_0()"));
        assert!(remove.contains(".overflow_y_scroll()"));
        assert!(remove.contains("private_keys_error_block("));
        assert!(remove.contains("private_keys_remove_warning_text"));
        assert!(remove.contains(".child(div().flex_none().w_full().h(px(1.0)).bg(theme.border))"));
        let last_child = remove.rfind(".child(").expect("remove card child chain");
        assert!(
            remove[last_child..].starts_with(".child(buttons),"),
            "remove footer buttons must be the card's last child: {}",
            &remove[last_child..]
        );

        // Manager card keeps its explicit 960×680 size.
        let manager = region("fn private_keys_manager_card(", "fn private_keys_header(");
        assert!(manager.contains(".w(px(PRIVATE_KEYS_MANAGER_WIDTH))"));
        assert!(manager.contains(".h(px(PRIVATE_KEYS_MANAGER_HEIGHT))"));
        assert!(manager.contains(".child(header)"));
        assert!(manager.contains(".child(toolbar)"));
        assert!(manager.contains(".child(body)"));
        assert!(manager.contains(".child(footer)"));
    }

    #[test]
    fn manager_toolbar_is_icon_only_with_row_actions_in_faded_context_menu() {
        let source = include_str!("private_keys_dialog.rs");
        let region = |start: &str, end: &str| -> &str {
            let begin = source
                .find(start)
                .unwrap_or_else(|| panic!("missing {start}"));
            let rest = &source[begin..];
            let finish = rest
                .find(end)
                .unwrap_or_else(|| panic!("missing end marker {end} after {start}"));
            &rest[..finish]
        };

        // Toolbar: only Generate (accent plus) and Import (upload) icon buttons
        // plus the key count; no row-action or Close text buttons.
        let toolbar = region("fn private_keys_toolbar(", "fn private_keys_list(");
        assert!(toolbar.contains("pk_icon_button("));
        assert!(!toolbar.contains("pk_button("));
        assert!(toolbar.contains("\"plus\""));
        assert!(toolbar.contains("\"upload\""));
        assert!(toolbar.contains("PrivateKeysButtonKind::Primary"));
        assert!(toolbar.contains("private-keys-count"));
        for removed in [
            "Rename...",
            "Test",
            "Export...",
            "Deploy...",
            "Remove...",
            "private-keys-btn-close",
        ] {
            assert!(
                !toolbar.contains(removed),
                "toolbar must not contain {removed}"
            );
        }

        // Row context menu: all row-level actions, opacity-only fade.
        let menu = region("fn private_keys_row_menu(", "fn private_keys_manager_card(");
        for label in ["Rename...", "Test", "Export...", "Deploy...", "Remove..."] {
            assert!(
                menu.contains(&format!("private_keys_tr(\"{label}\")")),
                "row menu is missing {label}"
            );
        }
        assert!(menu.contains("crate::view::motion::fade_popup_in("));
        assert!(menu.contains("crate::view::motion::fade_popup_out("));
        assert!(menu.contains("private-keys-row-menu-fade-out-{serial}"));
        assert!(!menu.contains("translate"));
        assert!(!menu.contains(".scale("));
        // Window-space anchoring: deferred + anchored and a clamped origin.
        assert!(menu.contains("deferred(anchored().position("));
        assert!(menu.contains("context_menu_origin("));
        assert!(!menu.contains(".left(px(menu.anchor_x))"));

        // Overlay: the menu sits above an outside-click scrim.
        let overlay = region(
            "pub(crate) fn private_keys_overlay(",
            "fn private_keys_row_menu(",
        );
        assert!(source.contains("fn private_keys_row_menu_scrim("));
        assert!(source.contains("\"private-keys-row-menu-scrim\""));
        assert!(overlay.contains("private_keys_row_menu_scrim(&menu, cx)"));
        assert!(overlay.contains("private_keys_row_menu(menu, theme, None, cx)"));

        // Details: short empty state; structured rows only with a selection.
        let details = region("fn private_keys_details_panel(", "fn private_keys_footer(");
        assert!(details.contains("No private keys saved yet"));
        assert!(details.contains("Select a key to view details"));
        assert!(details.contains("pk_kv_row("));
        assert!(details.contains("pk_kv_row_mono("));
        assert!(!details.contains("Passphrase is kept only"));
        assert!(!details.contains("validated by the Host"));

        // Close is the footer's right-side button.
        let footer = region("fn private_keys_footer(", "fn private_keys_field(");
        assert!(footer.contains("private-keys-btn-close"));
        assert!(footer.contains("private_keys_tr(\"Close\")"));
        assert!(footer.contains("PrivateKeysToolbarButton::Close"));
        assert!(footer.contains(".child(info)"));
        assert!(!footer.contains("Ready."));
    }

    #[test]
    fn native_subdialogs_are_full_bleed_with_a_compact_title_row() {
        let source = include_str!("private_keys_dialog.rs");
        let region = |start: &str, end: &str| -> &str {
            let begin = source
                .find(start)
                .unwrap_or_else(|| panic!("missing {start}"));
            let rest = &source[begin..];
            let finish = rest
                .find(end)
                .unwrap_or_else(|| panic!("missing end marker {end} after {start}"));
            &rest[..finish]
        };

        // Native scrim branch: normal-flow full-bleed root with padding, no
        // absolute 16 px scrim ring / rounding / shadow.
        let scrim = region("fn pk_scrim(", "fn pk_card_mouse(");
        let full_bleed = &scrim[..scrim.find(".absolute()").expect("scrim fallback")];
        assert!(full_bleed.contains("if full_bleed {"));
        assert!(full_bleed.contains(".size_full()"));
        assert!(full_bleed.contains(".p_3()"));
        assert!(full_bleed.contains(".bg(theme.window_bg)"));
        assert!(!full_bleed.contains(".rounded"));
        assert!(!full_bleed.contains(".shadow"));

        // Native sub-dialog shell: shared 22 px page header below the OS
        // titlebar, and a flex card without a fixed height.
        let shell = region(
            "fn private_keys_dialog_shell(",
            "fn private_keys_dialog_buttons(",
        );
        assert!(shell.contains("settings_style::form_page_header(title, \"\", theme)"));
        assert!(!shell.contains("private_keys_tr(\"Back\")"));
        assert!(shell.contains(".when(self.tool_kind.is_some(), |el| el.child(header))"));
        assert!(shell.contains("el.flex_1()"));
        assert!(shell.contains(".min_h_0()"));
        let remove = region(
            "fn private_keys_remove_card(",
            "fn private_keys_row_menu_scrim(",
        );
        assert!(remove.contains("settings_style::form_page_header(compact_title, \"\", theme)"));
        assert!(!remove.contains("private_keys_tr(\"Back\")"));
        assert!(remove.contains(".when(self.tool_kind.is_some(), |el| el.child(header))"));

        // All sub-dialog layers pass the native flag into the scrim helper.
        let overlay = region(
            "pub(crate) fn private_keys_overlay(",
            "fn private_keys_row_menu(",
        );
        assert_eq!(overlay.matches("self.tool_kind.is_some(),").count(), 7);
    }

    #[test]
    fn private_keys_status_summary_and_errors_switch_language() {
        use crate::view::language::Language;

        let mut view = PrivateKeysView::default();
        view.private_keys_status_kind_text = "private-key-passphrase-saved".to_owned();
        view.private_keys_status_param_1_text = "work".to_owned();
        view.private_keys_status_text =
            "Saved the passphrase for `work` (verified with the stored key).".to_owned();

        i18n::set_active_language(Language::ZhCn);
        let zh = private_keys_status_display(&view);
        assert!(zh.contains("已为 `work` 保存口令"), "{zh}");
        assert_eq!(
            private_keys_summary_display(&PrivateKeysView::default()),
            "0 个私钥 · 0 个已保存口令 · 0 个被已保存会话引用"
        );
        assert_eq!(
            private_keys_used_by_display("alpha, beta"),
            "引用的已保存会话：alpha, beta"
        );
        assert_eq!(
            private_keys_used_by_display("no saved session"),
            "未被已保存会话引用"
        );
        assert_eq!(
            private_keys_algorithm_label(&PrivateKeysView::default(), 5),
            "算法 #5"
        );
        assert_eq!(
            PrivateKeysPending::Test.timeout_message(),
            "私钥测试未完成，请重试。"
        );
        assert_eq!(
            PrivateKeysPending::Test.error_message("denied"),
            "私钥测试失败：denied"
        );

        i18n::set_active_language(Language::EnUs);
        // en-US inline status uses the Host's English sentence verbatim.
        assert_eq!(
            private_keys_status_display(&view),
            view.private_keys_status_text
        );
        assert_eq!(
            private_keys_summary_display(&PrivateKeysView::default()),
            "0 key(s) · 0 passphrase(s) saved · 0 referenced by saved sessions"
        );
        assert_eq!(
            private_keys_used_by_display("alpha, beta"),
            "Referenced saved sessions: alpha, beta"
        );
        assert_eq!(private_keys_used_by_display(""), "Unused by saved sessions");
        assert_eq!(
            private_keys_algorithm_label(&PrivateKeysView::default(), 5),
            "Algorithm #5"
        );
        assert_eq!(
            PrivateKeysPending::Test.timeout_message(),
            "The private key test did not complete. Try again."
        );
        assert_eq!(
            PrivateKeysPending::Test.error_message("denied"),
            "Private key test failed: denied"
        );
        assert_eq!(
            pk_literal("私钥已生成", "Private key generated"),
            "Private key generated"
        );

        i18n::set_active_language(Language::ZhCn);
        assert!(private_keys_status_display(&view).contains("已为 `work` 保存口令"));
        assert_eq!(private_keys_used_by_display(""), "未被已保存会话引用");
    }
}

/// Stage E / E10d + task-89 + Stage F: shared [`text_edit`] caret / selection
/// model in the Private Keys fields plus the shared text context-menu
/// capabilities. The multiline Import Paste area now uses the same model
/// (line-aware Home/End, Up/Down, Ctrl+Home/End, selection, delete) and opens
/// the shared menu with Paste / Select All enabled and Cut / Copy disabled
/// because the buffer is masked.
#[cfg(test)]
mod text_edit_model_tests {
    use super::*;

    fn row(id: &str, label: &str, selected: bool) -> PrivateKeyRowData {
        PrivateKeyRowData {
            id: id.to_owned(),
            label: label.to_owned(),
            algorithm: "ssh-ed25519".to_owned(),
            fingerprint: format!("SHA256:{id}"),
            passphrase_stored: false,
            material_present: true,
            used_by: "no saved session".to_owned(),
            selected,
        }
    }

    fn manager_view() -> PrivateKeysView {
        let mut view = PrivateKeysView::default();
        view.private_keys_modal_visible = true;
        view.private_keys_rows = vec![
            row("key-1", "Work key", true),
            row("key-2", "Personal key", false),
        ];
        view.private_keys_selected_index = 0;
        view.private_keys_passphrase_manage_enabled = true;
        view.keys_generate_algorithm_options = vec!["ED25519".to_owned(), "RSA".to_owned()];
        view
    }

    fn generate_view() -> PrivateKeysView {
        let mut view = manager_view();
        view.keys_generate_visible = true;
        view.keys_generate_label_text = "generated".to_owned();
        view.keys_generate_comment_text = "comment".to_owned();
        view
    }

    fn import_view(tab: i32) -> PrivateKeysView {
        let mut view = manager_view();
        view.keys_import_visible = true;
        view.keys_import_tab = tab;
        view
    }

    fn export_view() -> PrivateKeysView {
        let mut view = manager_view();
        view.keys_export_visible = true;
        view.keys_export_path_text = "C:/cfg/Work key.pub".to_owned();
        view
    }

    fn deploy_view() -> PrivateKeysView {
        let mut view = manager_view();
        view.private_keys_deploy_confirm_visible = true;
        view.keys_deploy_target_options =
            vec!["alice@alpha:22".to_owned(), "bob@beta:2222".to_owned()];
        view
    }

    fn remove_confirm_view() -> PrivateKeysView {
        let mut view = manager_view();
        view.private_keys_remove_confirm_visible = true;
        view
    }

    fn synced(view: &PrivateKeysView) -> PrivateKeysState {
        let mut state = PrivateKeysState::default();
        state.sync(view);
        state
    }

    fn plain_mods() -> PrivateKeysKeyMods {
        PrivateKeysKeyMods {
            control: false,
            alt: false,
            shift: false,
            platform: false,
        }
    }

    fn shift_mods() -> PrivateKeysKeyMods {
        PrivateKeysKeyMods {
            shift: true,
            ..plain_mods()
        }
    }

    fn ctrl_mods() -> PrivateKeysKeyMods {
        PrivateKeysKeyMods {
            control: true,
            ..plain_mods()
        }
    }

    fn all_plain() -> [PrivateKeysKeyMods; 3] {
        [plain_mods(), shift_mods(), ctrl_mods()]
    }

    #[test]
    fn private_keys_single_line_fields_use_shared_text_edit() {
        let mut state = PrivateKeysState::default();

        // --- Manager passphrase: masked, caret edits at the caret -------------
        let pass = PrivateKeysTextField::ManagerPassphrase;
        assert!(state.append_text(pass, "pw"));
        assert_eq!(state.passphrase.as_str(), "pw");
        assert_eq!(state.field_caret(pass), Caret::at(2));
        assert!(state.move_caret(pass, Motion::Home, false));
        assert!(state.append_text(pass, "x"));
        assert_eq!(state.passphrase.as_str(), "xpw");
        assert_eq!(state.field_caret(pass), Caret::at(1));
        // Masked copy / cut are strict no-ops: the clear text never reaches the
        // clipboard and the masked selection stays intact.
        assert_eq!(state.copy_selection(pass), None);
        assert_eq!(state.cut_selection(pass), None);
        assert_eq!(state.passphrase.as_str(), "xpw");
        // Ctrl+A + Backspace clears the whole buffer in one edit.
        assert!(state.select_all(pass));
        assert_eq!(state.copy_selection(pass), None);
        assert!(state.backspace(pass));
        assert_eq!(state.passphrase.as_str(), "");
        assert_eq!(state.field_caret(pass), Caret::at(0));
        // Unicode / surrogate scalars are one caret step; Delete removes at the
        // caret; control characters are filtered.
        assert!(state.append_text(pass, "密码😀ok"));
        assert_eq!(state.field_caret(pass), Caret::at(5));
        assert!(!state.append_text(pass, "\r\n\t"));
        assert_eq!(state.passphrase.as_str(), "密码😀ok");
        assert!(state.move_caret(pass, Motion::Home, false));
        assert!(state.delete_text(pass));
        assert_eq!(state.passphrase.as_str(), "码😀ok");
        assert_eq!(state.field_caret(pass), Caret::at(0));
        assert!(state.append_text(pass, "a"));
        assert_eq!(state.passphrase.as_str(), "a码😀ok");
        assert!(state.move_caret(pass, Motion::End, true));
        assert!(state.backspace(pass));
        // Shift+End selected "码😀ok" from the anchor at 1; Backspace removes the
        // selection in one edit, leaving "a" and the caret at the selection start.
        assert_eq!(state.passphrase.as_str(), "a");
        assert_eq!(state.field_caret(pass), Caret::at(1));

        // --- Rename (local, non-secret): copy / cut work ----------------------
        let rename = PrivateKeysTextField::Rename;
        assert!(state.append_text(rename, "new name"));
        assert_eq!(state.rename, "new name");
        assert_eq!(state.field_caret(rename), Caret::at(8));
        assert!(state.move_caret(rename, Motion::Home, false));
        for _ in 0..3 {
            assert!(state.move_caret(rename, Motion::Right, true));
        }
        assert_eq!(state.copy_selection(rename).as_deref(), Some("new"));
        let cut = state.cut_selection(rename).expect("cut rename selection");
        assert_eq!(cut, "new");
        assert_eq!(state.rename, " name");
        assert_eq!(state.field_caret(rename), Caret::at(0));
        assert!(state.append_text(rename, "old"));
        assert_eq!(state.rename, "old name");
        assert_eq!(state.field_caret(rename), Caret::at(3));
        assert!(state.move_caret(rename, Motion::WordRight, false));
        assert_eq!(state.field_caret(rename), Caret::at(8));

        // --- Generate label / comment (echo-guarded) --------------------------
        let label = PrivateKeysTextField::GenerateLabel;
        assert!(state.append_text(label, "work-key"));
        assert_eq!(state.generate_label.draft, "work-key");
        assert_eq!(
            state.generate_label.pending_echo.as_deref(),
            Some("work-key")
        );
        assert_eq!(state.field_caret(label), Caret::at(8));
        assert!(state.move_caret(label, Motion::Home, false));
        assert!(state.append_text(label, "my "));
        assert_eq!(state.generate_label.draft, "my work-key");
        assert_eq!(state.field_caret(label), Caret::at(3));
        assert_eq!(
            state.generate_label.pending_echo.as_deref(),
            Some("my work-key")
        );
        assert!(state.move_caret(label, Motion::End, true));
        assert_eq!(state.copy_selection(label).as_deref(), Some("work-key"));
        let cut = state.cut_selection(label).expect("cut label selection");
        assert_eq!(cut, "work-key");
        assert_eq!(state.generate_label.draft, "my ");
        assert_eq!(state.generate_label.pending_echo.as_deref(), Some("my "));
        assert!(!state.delete_text(label));
        assert!(state.move_caret(label, Motion::Home, false));
        assert!(state.delete_text(label));
        assert_eq!(state.generate_label.draft, "y ");
        assert_eq!(state.field_caret(label), Caret::at(0));
        assert!(state.append_text(label, "m"));
        assert_eq!(state.generate_label.draft, "my ");
        // Comment shares the same echo-guarded model.
        let comment = PrivateKeysTextField::GenerateComment;
        assert!(state.append_text(comment, "note"));
        assert_eq!(state.generate_comment.draft, "note");
        assert_eq!(state.generate_comment.pending_echo.as_deref(), Some("note"));
        assert_eq!(state.field_caret(comment), Caret::at(4));
        assert!(state.move_caret(comment, Motion::Left, false));
        assert!(state.append_text(comment, "!"));
        assert_eq!(state.generate_comment.draft, "not!e");

        // --- Generate passphrase / confirmation: masked -----------------------
        let gp = PrivateKeysTextField::GeneratePassphrase;
        assert!(state.append_text(gp, "s3cr"));
        assert_eq!(state.generate_passphrase.as_str(), "s3cr");
        assert_eq!(state.field_caret(gp), Caret::at(4));
        assert_eq!(state.copy_selection(gp), None);
        assert_eq!(state.cut_selection(gp), None);
        assert!(state.move_caret(gp, Motion::Home, false));
        assert!(state.delete_text(gp));
        assert_eq!(state.generate_passphrase.as_str(), "3cr");
        let gc = PrivateKeysTextField::GenerateConfirm;
        assert!(state.append_text(gc, "s3cr"));
        assert_eq!(state.generate_confirm.as_str(), "s3cr");
        assert_eq!(state.field_caret(gc), Caret::at(4));
        assert_eq!(state.copy_selection(gc), None);

        // --- Import label / path / passphrase; export path --------------------
        let il = PrivateKeysTextField::ImportLabel;
        assert!(state.append_text(il, "imp"));
        assert!(state.select_all(il));
        assert_eq!(state.copy_selection(il).as_deref(), Some("imp"));
        assert_eq!(state.field_caret(il), Caret { pos: 3, anchor: 0 });
        assert!(state.append_text(il, "imported"));
        assert_eq!(state.import_label.draft, "imported");
        let ip = PrivateKeysTextField::ImportPath;
        assert!(state.append_text(ip, "C:\\keys\\k"));
        assert_eq!(state.import_path.draft, "C:\\keys\\k");
        assert!(state.move_caret(ip, Motion::Home, false));
        assert!(state.append_text(ip, "D"));
        assert_eq!(state.import_path.draft, "DC:\\keys\\k");
        assert_eq!(state.field_caret(ip), Caret::at(1));
        let ipp = PrivateKeysTextField::ImportPassphrase;
        assert!(state.append_text(ipp, "pp"));
        assert_eq!(state.import_passphrase.as_str(), "pp");
        assert_eq!(state.copy_selection(ipp), None);
        assert_eq!(state.field_caret(ipp), Caret::at(2));
        let ep = PrivateKeysTextField::ExportPath;
        assert!(state.append_text(ep, "C:/out"));
        assert_eq!(state.export_path.draft, "C:/out");
        assert_eq!(state.export_path.pending_echo.as_deref(), Some("C:/out"));
        assert_eq!(state.field_caret(ep), Caret::at(6));
        assert!(state.select_all(ep));
        assert_eq!(state.copy_selection(ep).as_deref(), Some("C:/out"));

        // --- Import paste text: shared multiline caret/selection model --------
        let paste = PrivateKeysTextField::ImportPasteText;
        assert!(state.append_text(paste, "-----BEGIN\r\nline\r\n"));
        assert_eq!(state.import_paste.as_str(), "-----BEGIN\nline\n");
        assert!(state.append_text(paste, "END-----"));
        assert_eq!(state.import_paste.as_str(), "-----BEGIN\nline\nEND-----");
        assert_eq!(state.field_caret(paste), Caret::at(24));
        // Home / Up / End are line-aware; the masked buffer never copies or cuts.
        assert!(state.move_caret(paste, Motion::Home, false));
        assert_eq!(state.field_caret(paste), Caret::at(16));
        assert!(state.move_caret(paste, Motion::Up, false));
        assert_eq!(state.field_caret(paste), Caret::at(11));
        assert!(state.move_caret(paste, Motion::End, false));
        assert_eq!(state.field_caret(paste), Caret::at(15));
        // Moving down keeps column 4 on the longer last line.
        assert!(state.move_caret(paste, Motion::Down, false));
        assert_eq!(state.field_caret(paste), Caret::at(20));
        assert_eq!(state.copy_selection(paste), None);
        assert_eq!(state.cut_selection(paste), None);
        assert!(state.select_all(paste));
        assert_eq!(state.field_caret(paste), Caret { pos: 24, anchor: 0 });
        assert_eq!(state.copy_selection(paste), None);
        // Deleting / typing replaces the selection through the shared model.
        assert!(state.delete_text(paste));
        assert_eq!(state.import_paste.as_str(), "");
        assert_eq!(state.field_caret(paste), Caret::at(0));
        assert!(!state.delete_text(paste));
        assert!(state.append_text(paste, "one\ntwo\nthree"));
        assert!(state.select_all(paste));
        assert!(state.append_text(paste, "X"));
        assert_eq!(state.import_paste.as_str(), "X");
        assert_eq!(state.field_caret(paste), Caret::at(1));
        assert!(state.append_text(paste, "Y"));
        assert_eq!(state.import_paste.as_str(), "XY");
        // Forward delete at the end of the buffer is a no-op; Backspace trims.
        assert!(!state.delete_text(paste));
        assert_eq!(state.import_paste.as_str(), "XY");
        assert!(state.backspace(paste));
        assert_eq!(state.import_paste.as_str(), "X");
        assert!(state.backspace(paste));
        assert_eq!(state.import_paste.as_str(), "");
        // Selection + typed replacement across a line break; Ctrl+Home/DocEnd
        // reach whole-buffer edges while Home/End stop at line edges.
        assert!(state.append_text(paste, "ab\ncd"));
        assert_eq!(state.field_caret(paste), Caret::at(5));
        assert!(state.move_caret(paste, Motion::Home, false));
        assert_eq!(state.field_caret(paste), Caret::at(3));
        assert!(state.move_caret(paste, Motion::End, true));
        assert_eq!(state.field_caret(paste), Caret { pos: 5, anchor: 3 });
        assert!(state.append_text(paste, "Z"));
        assert_eq!(state.import_paste.as_str(), "ab\nZ");
        assert_eq!(state.field_caret(paste), Caret::at(4));
        assert!(state.move_caret(paste, Motion::DocHome, false));
        assert_eq!(state.field_caret(paste), Caret::at(0));
        assert!(state.move_caret(paste, Motion::Down, false));
        assert_eq!(state.field_caret(paste), Caret::at(3));
        assert!(state.backspace(paste));
        assert_eq!(state.import_paste.as_str(), "abZ");
        assert!(state.move_caret(paste, Motion::DocEnd, false));
        assert_eq!(state.field_caret(paste), Caret::at(3));
        // State-level secret Debug still never prints any clear buffer.
        let debug = format!("{state:?}");
        assert!(!debug.contains("xpw"));
        assert!(!debug.contains("s3cr"));
        assert!(!debug.contains("密码"));
        assert!(!debug.contains("-----BEGIN"));
    }

    #[test]
    fn private_keys_draft_echo_keeps_caret_and_host_adoption_moves_it_to_end() {
        let mut echo = DraftEcho::from_projected("seed");
        assert_eq!(echo.caret, Caret::at(4));
        assert!(echo.append_single_line("!"));
        assert_eq!(echo.draft, "seed!");
        assert_eq!(echo.pending_echo.as_deref(), Some("seed!"));
        // Matching Host echo clears the pending guard and keeps the caret.
        echo.sync("seed!");
        assert_eq!(echo.pending_echo, None);
        assert_eq!(echo.caret, Caret::at(5));
        // Moving the caret back and receiving the same projection keeps it.
        echo.caret = Caret::at(2);
        echo.sync("seed!");
        assert_eq!(echo.caret, Caret::at(2));
        // A Host-initiated value change (no local edit pending) is adopted with
        // the caret at the end of the new value.
        echo.sync("host-value");
        assert_eq!(echo.draft, "host-value");
        assert_eq!(echo.caret, Caret::at(10));
        echo.clear_all();
        assert_eq!(echo.draft, "");
        assert_eq!(echo.pending_echo, None);
        assert_eq!(echo.caret, Caret::default());
    }

    #[test]
    fn private_keys_sync_resets_carets_and_fields_keep_their_own_caret() {
        // Generate form: Host-seeded label/comment drafts get caret-at-end.
        let generate = generate_view();
        let mut state = synced(&generate);
        assert_eq!(state.focus, PrivateKeysFocus::GenAlgorithm);
        assert_eq!(state.generate_label.draft, "generated");
        assert_eq!(
            state.field_caret(PrivateKeysTextField::GenerateLabel),
            Caret::at(9)
        );
        assert_eq!(state.generate_comment.draft, "comment");
        assert_eq!(
            state.field_caret(PrivateKeysTextField::GenerateComment),
            Caret::at(7)
        );
        // Edit the label at Home; stale Host echo keeps local text + caret.
        let label = PrivateKeysTextField::GenerateLabel;
        assert!(state.move_caret(label, Motion::Home, false));
        assert!(state.append_text(label, "my-"));
        assert_eq!(state.generate_label.draft, "my-generated");
        state.sync(&generate);
        assert_eq!(state.generate_label.draft, "my-generated");
        assert_eq!(state.field_caret(label), Caret::at(3));
        // Masked generate passphrase buffers keep their own carets; a pending
        // Host call does not change them.
        let gp = PrivateKeysTextField::GeneratePassphrase;
        state.focus = PrivateKeysFocus::GenPassphrase;
        assert!(state.append_text(gp, "secret"));
        assert_eq!(state.field_caret(gp), Caret::at(6));
        assert_eq!(state.generate_comment.draft, "comment");
        assert_eq!(
            state.field_caret(PrivateKeysTextField::GenerateComment),
            Caret::at(7)
        );
        // Closing the generate dialog clears every buffer and caret.
        let mut closed = generate.clone();
        closed.keys_generate_visible = false;
        state.sync(&closed);
        assert_eq!(state.generate_label.draft, "");
        assert_eq!(state.field_caret(label), Caret::default());
        assert_eq!(state.generate_passphrase.as_str(), "");
        assert_eq!(state.field_caret(gp), Caret::default());
        assert_eq!(state.generate_confirm.as_str(), "");
        assert_eq!(
            state.field_caret(PrivateKeysTextField::GenerateConfirm),
            Caret::default()
        );

        // Manager passphrase: kept across projections, cleared (with caret) when
        // the Host selection changes.
        let manager = manager_view();
        let mut state = synced(&manager);
        state.focus = PrivateKeysFocus::PassphraseInput;
        let pass = PrivateKeysTextField::ManagerPassphrase;
        assert!(state.append_text(pass, "pw"));
        assert_eq!(state.field_caret(pass), Caret::at(2));
        state.sync(&manager);
        assert_eq!(state.passphrase.as_str(), "pw");
        assert_eq!(state.field_caret(pass), Caret::at(2));
        let mut selected = manager.clone();
        selected.private_keys_rows[0].selected = false;
        selected.private_keys_rows[1].selected = true;
        selected.private_keys_selected_index = 1;
        state.sync(&selected);
        assert_eq!(state.passphrase.as_str(), "");
        assert_eq!(state.field_caret(pass), Caret::default());

        // Local rename prompt: opening / closing clears and resets the caret.
        let manager = manager_view();
        let mut state = synced(&manager);
        assert!(state.open_rename_prompt(&manager));
        assert_eq!(
            state.field_caret(PrivateKeysTextField::Rename),
            Caret::default()
        );
        assert!(state.append_text(PrivateKeysTextField::Rename, "renamed"));
        assert_eq!(
            state.field_caret(PrivateKeysTextField::Rename),
            Caret::at(7)
        );
        state.close_rename_prompt();
        assert_eq!(state.rename, "");
        assert_eq!(
            state.field_caret(PrivateKeysTextField::Rename),
            Caret::default()
        );

        // Export dialog: Host-seeded path gets caret-at-end; closing clears it.
        let export = export_view();
        let mut state = synced(&export);
        assert_eq!(state.focus, PrivateKeysFocus::ExportPath);
        assert_eq!(state.export_path.draft, "C:/cfg/Work key.pub");
        assert_eq!(
            state.field_caret(PrivateKeysTextField::ExportPath),
            Caret::at(19)
        );
        state.sync(&export);
        assert_eq!(
            state.field_caret(PrivateKeysTextField::ExportPath),
            Caret::at(19)
        );
        let mut closed = export.clone();
        closed.keys_export_visible = false;
        state.sync(&closed);
        assert_eq!(state.export_path.draft, "");
        assert_eq!(
            state.field_caret(PrivateKeysTextField::ExportPath),
            Caret::default()
        );
    }

    #[test]
    fn private_keys_menu_caps_report_masked_editable_and_read_only_layers() {
        use crate::view::text_context_menu::{TextMenuAction, TextMenuCaps};

        // Manager passphrase: masked + editable; empty text has no selection.
        let manager = manager_view();
        let mut state = synced(&manager);
        assert_eq!(state.text_menu_caps(&manager), TextMenuCaps::default());
        state.focus = PrivateKeysFocus::PassphraseInput;
        assert_eq!(
            state.text_menu_caps(&manager),
            TextMenuCaps {
                has_selection: false,
                has_text: false,
                editable: true,
                masked: true,
                paste_available: false,
            }
        );
        state.append_text(PrivateKeysTextField::ManagerPassphrase, "pw");
        let caps = state.text_menu_caps(&manager);
        assert!(caps.has_text && caps.editable && caps.masked && !caps.has_selection);
        assert!(state.select_all(PrivateKeysTextField::ManagerPassphrase));
        let caps = state.text_menu_caps(&manager);
        assert!(
            caps.has_selection,
            "selection enables Copy only when non-masked"
        );
        // Pending Host call disables every row.
        state.pending = Some(PrivateKeysPending::SavePassphrase);
        assert_eq!(state.text_menu_caps(&manager), TextMenuCaps::default());
        state.pending = None;

        // Rename: non-secret => masked false, Copy/Cut allowed with selection.
        let mut state = synced(&manager);
        state.rename_prompt = true;
        state.focus = PrivateKeysFocus::RenameInput;
        let caps = state.text_menu_caps(&manager);
        assert!(caps.editable && !caps.masked && !caps.has_text);
        state.append_text(PrivateKeysTextField::Rename, "renamed");
        state.select_all(PrivateKeysTextField::Rename);
        let caps = state.text_menu_caps(&manager);
        assert!(caps.has_selection && caps.has_text && caps.editable && !caps.masked);

        // Generate: editable non-secret label/comment, masked passphrases,
        // default caps on the algorithm chip and the result layer.
        let generate = generate_view();
        let mut state = synced(&generate);
        assert_eq!(state.text_menu_caps(&generate), TextMenuCaps::default());
        state.focus = PrivateKeysFocus::GenLabel;
        let caps = state.text_menu_caps(&generate);
        assert!(caps.editable && !caps.masked && caps.has_text);
        state.focus = PrivateKeysFocus::GenPassphrase;
        state.append_text(PrivateKeysTextField::GeneratePassphrase, "pp");
        let caps = state.text_menu_caps(&generate);
        assert!(caps.editable && caps.masked && caps.has_text);
        state.focus = PrivateKeysFocus::GenConfirm;
        state.append_text(PrivateKeysTextField::GenerateConfirm, "pp");
        let caps = state.text_menu_caps(&generate);
        assert!(caps.editable && caps.masked && caps.has_text);
        let mut result = generate.clone();
        result.keys_generate_result_visible = true;
        let state = synced(&result);
        assert_eq!(state.focus, PrivateKeysFocus::GenCopy);
        assert_eq!(state.text_menu_caps(&result), TextMenuCaps::default());

        // Import file tab: label/path non-secret editable, passphrase masked.
        let import = import_view(0);
        let mut state = synced(&import);
        state.focus = PrivateKeysFocus::ImportLabel;
        assert!(!state.text_menu_caps(&import).masked);
        state.focus = PrivateKeysFocus::ImportPath;
        let caps = state.text_menu_caps(&import);
        assert!(caps.editable && !caps.masked);
        state.focus = PrivateKeysFocus::ImportPassphrase;
        state.append_text(PrivateKeysTextField::ImportPassphrase, "pp");
        let caps = state.text_menu_caps(&import);
        assert!(caps.editable && caps.masked && caps.has_text);

        // Import paste tab: multiline area is editable + masked. Paste and
        // Select All are available; Cut/Copy stay disabled by the masked flag.
        let paste = import_view(1);
        let mut state = synced(&paste);
        state.focus = PrivateKeysFocus::ImportPasteText;
        state.append_text(PrivateKeysTextField::ImportPasteText, "secret");
        assert_eq!(
            state.text_menu_caps(&paste),
            TextMenuCaps {
                has_selection: false,
                has_text: true,
                editable: true,
                masked: true,
                paste_available: false,
            }
        );
        assert!(state.select_all(PrivateKeysTextField::ImportPasteText));
        let selected = state.text_menu_caps(&paste);
        assert!(
            selected.has_selection && selected.has_text && selected.editable && selected.masked
        );
        assert!(!TextMenuAction::Cut.enabled(&selected));
        assert!(!TextMenuAction::Copy.enabled(&selected));
        assert!(TextMenuAction::Paste.enabled(&TextMenuCaps {
            paste_available: true,
            ..selected
        }));
        assert!(TextMenuAction::SelectAll.enabled(&selected));

        // Export path: non-secret editable with Host-seeded text.
        let export = export_view();
        let mut state = synced(&export);
        state.focus = PrivateKeysFocus::ExportPath;
        let caps = state.text_menu_caps(&export);
        assert!(caps.editable && !caps.masked && caps.has_text);

        // Deploy / remove layers have no editable text field.
        let deploy = deploy_view();
        assert_eq!(
            synced(&deploy).text_menu_caps(&deploy),
            TextMenuCaps::default()
        );
        let remove = remove_confirm_view();
        assert_eq!(
            synced(&remove).text_menu_caps(&remove),
            TextMenuCaps::default()
        );
    }

    #[test]
    fn private_keys_key_router_routes_caret_clipboard_and_preserves_navigation() {
        let intent = |view: &PrivateKeysView,
                      state: &PrivateKeysState,
                      key: &str,
                      mods: PrivateKeysKeyMods| {
            private_keys_key_intent(
                view,
                state,
                key,
                (key.chars().count() == 1).then_some(key),
                false,
                mods,
            )
        };
        let ctrl_shift_left = PrivateKeysKeyMods {
            control: true,
            shift: true,
            ..plain_mods()
        };

        // Manager passphrase focus: caret / clipboard intents are routed.
        let manager = manager_view();
        let mut state = synced(&manager);
        state.focus = PrivateKeysFocus::PassphraseInput;
        assert_eq!(
            intent(&manager, &state, "a", ctrl_mods()),
            PrivateKeysKeyIntent::SelectAll
        );
        assert_eq!(
            intent(&manager, &state, "c", ctrl_mods()),
            PrivateKeysKeyIntent::Copy
        );
        assert_eq!(
            intent(&manager, &state, "x", ctrl_mods()),
            PrivateKeysKeyIntent::Cut
        );
        assert_eq!(
            intent(&manager, &state, "v", ctrl_mods()),
            PrivateKeysKeyIntent::Paste
        );
        assert_eq!(
            intent(&manager, &state, "left", plain_mods()),
            PrivateKeysKeyIntent::MoveCaret(Motion::Left, false)
        );
        assert_eq!(
            intent(&manager, &state, "right", plain_mods()),
            PrivateKeysKeyIntent::MoveCaret(Motion::Right, false)
        );
        assert_eq!(
            intent(&manager, &state, "home", plain_mods()),
            PrivateKeysKeyIntent::MoveCaret(Motion::Home, false)
        );
        assert_eq!(
            intent(&manager, &state, "end", shift_mods()),
            PrivateKeysKeyIntent::MoveCaret(Motion::End, true)
        );
        assert_eq!(
            intent(&manager, &state, "left", ctrl_shift_left),
            PrivateKeysKeyIntent::MoveCaret(Motion::WordLeft, true)
        );
        assert_eq!(
            intent(&manager, &state, "right", ctrl_mods()),
            PrivateKeysKeyIntent::MoveCaret(Motion::WordRight, false)
        );
        assert_eq!(
            intent(&manager, &state, "delete", plain_mods()),
            PrivateKeysKeyIntent::Delete
        );
        assert_eq!(
            intent(&manager, &state, "backspace", plain_mods()),
            PrivateKeysKeyIntent::Backspace
        );
        assert_eq!(
            intent(&manager, &state, "tab", plain_mods()),
            PrivateKeysKeyIntent::FocusNext
        );
        // Manager list / toolbar focus: navigation unchanged, no caret intents.
        state.focus = PrivateKeysFocus::List;
        assert_eq!(
            intent(&manager, &state, "down", plain_mods()),
            PrivateKeysKeyIntent::MoveSelection(1)
        );
        assert_eq!(
            intent(&manager, &state, "left", plain_mods()),
            PrivateKeysKeyIntent::Ignore
        );
        assert_eq!(
            intent(&manager, &state, "a", ctrl_mods()),
            PrivateKeysKeyIntent::Ignore
        );
        assert_eq!(
            intent(&manager, &state, "delete", plain_mods()),
            PrivateKeysKeyIntent::Ignore
        );

        // Rename prompt: editable non-secret input.
        let mut state = synced(&manager);
        assert!(state.open_rename_prompt(&manager));
        assert_eq!(
            intent(&manager, &state, "a", ctrl_mods()),
            PrivateKeysKeyIntent::SelectAll
        );
        assert_eq!(
            intent(&manager, &state, "x", ctrl_mods()),
            PrivateKeysKeyIntent::Cut
        );
        assert_eq!(
            intent(&manager, &state, "left", plain_mods()),
            PrivateKeysKeyIntent::MoveCaret(Motion::Left, false)
        );
        assert_eq!(
            intent(&manager, &state, "delete", plain_mods()),
            PrivateKeysKeyIntent::Delete
        );

        // Generate: text fields move the caret; the algorithm chip still cycles.
        let generate = generate_view();
        let mut state = synced(&generate);
        state.focus = PrivateKeysFocus::GenLabel;
        assert_eq!(
            intent(&generate, &state, "left", plain_mods()),
            PrivateKeysKeyIntent::MoveCaret(Motion::Left, false)
        );
        assert_eq!(
            intent(&generate, &state, "right", plain_mods()),
            PrivateKeysKeyIntent::MoveCaret(Motion::Right, false)
        );
        assert_eq!(
            intent(&generate, &state, "home", shift_mods()),
            PrivateKeysKeyIntent::MoveCaret(Motion::Home, true)
        );
        assert_eq!(
            intent(&generate, &state, "a", ctrl_mods()),
            PrivateKeysKeyIntent::SelectAll
        );
        state.focus = PrivateKeysFocus::GenAlgorithm;
        assert_eq!(
            intent(&generate, &state, "left", plain_mods()),
            PrivateKeysKeyIntent::CycleAlgorithm(-1)
        );
        assert_eq!(
            intent(&generate, &state, "right", plain_mods()),
            PrivateKeysKeyIntent::CycleAlgorithm(1)
        );
        assert_eq!(
            intent(&generate, &state, "a", ctrl_mods()),
            PrivateKeysKeyIntent::Ignore
        );

        // Import file tab: text fields move the caret; tab chips still switch.
        let import = import_view(0);
        let mut state = synced(&import);
        state.focus = PrivateKeysFocus::ImportPath;
        assert_eq!(
            intent(&import, &state, "left", plain_mods()),
            PrivateKeysKeyIntent::MoveCaret(Motion::Left, false)
        );
        assert_eq!(
            intent(&import, &state, "right", plain_mods()),
            PrivateKeysKeyIntent::MoveCaret(Motion::Right, false)
        );
        assert_eq!(
            intent(&import, &state, "a", ctrl_mods()),
            PrivateKeysKeyIntent::SelectAll
        );
        state.focus = PrivateKeysFocus::ImportFileTab;
        assert_eq!(
            intent(&import, &state, "right", plain_mods()),
            PrivateKeysKeyIntent::SelectImportTab(1)
        );
        assert_eq!(
            intent(&import, &state, "left", plain_mods()),
            PrivateKeysKeyIntent::SelectImportTab(0)
        );

        // Import paste tab: the multiline area routes caret motion (line-aware
        // Home/End, Up/Down, Ctrl+Home/End = DocHome/DocEnd), selection,
        // clipboard and Enter-newline through the shared text model.
        let paste = import_view(1);
        let mut state = synced(&paste);
        state.focus = PrivateKeysFocus::ImportPasteText;
        assert_eq!(
            intent(&paste, &state, "enter", plain_mods()),
            PrivateKeysKeyIntent::AppendText("\n".to_owned())
        );
        assert_eq!(
            intent(&paste, &state, "v", ctrl_mods()),
            PrivateKeysKeyIntent::Paste
        );
        assert_eq!(
            intent(&paste, &state, "a", ctrl_mods()),
            PrivateKeysKeyIntent::SelectAll
        );
        assert_eq!(
            intent(&paste, &state, "x", ctrl_mods()),
            PrivateKeysKeyIntent::Cut
        );
        assert_eq!(
            intent(&paste, &state, "left", plain_mods()),
            PrivateKeysKeyIntent::MoveCaret(Motion::Left, false)
        );
        assert_eq!(
            intent(&paste, &state, "delete", plain_mods()),
            PrivateKeysKeyIntent::Delete
        );
        assert_eq!(
            intent(&paste, &state, "up", plain_mods()),
            PrivateKeysKeyIntent::MoveCaret(Motion::Up, false)
        );
        assert_eq!(
            intent(&paste, &state, "down", shift_mods()),
            PrivateKeysKeyIntent::MoveCaret(Motion::Down, true)
        );
        assert_eq!(
            intent(&paste, &state, "home", plain_mods()),
            PrivateKeysKeyIntent::MoveCaret(Motion::Home, false)
        );
        assert_eq!(
            intent(&paste, &state, "end", shift_mods()),
            PrivateKeysKeyIntent::MoveCaret(Motion::End, true)
        );
        assert_eq!(
            intent(&paste, &state, "home", ctrl_mods()),
            PrivateKeysKeyIntent::MoveCaret(Motion::DocHome, false)
        );
        assert_eq!(
            intent(&paste, &state, "end", ctrl_mods()),
            PrivateKeysKeyIntent::MoveCaret(Motion::DocEnd, false)
        );
        assert_eq!(
            intent(&paste, &state, "backspace", plain_mods()),
            PrivateKeysKeyIntent::Backspace
        );
        assert_eq!(
            intent(&paste, &state, "c", ctrl_mods()),
            PrivateKeysKeyIntent::Copy
        );
        // Other single-line fields still ignore Up/Down (they are not caret
        // motion outside the multiline paste area).
        state.focus = PrivateKeysFocus::ImportLabel;
        assert_eq!(
            intent(&paste, &state, "down", plain_mods()),
            PrivateKeysKeyIntent::Ignore
        );

        // Export path editable; buttons/tabs unchanged.
        let export = export_view();
        let mut state = synced(&export);
        state.focus = PrivateKeysFocus::ExportPath;
        assert_eq!(
            intent(&export, &state, "left", plain_mods()),
            PrivateKeysKeyIntent::MoveCaret(Motion::Left, false)
        );
        assert_eq!(
            intent(&export, &state, "x", ctrl_mods()),
            PrivateKeysKeyIntent::Cut
        );
        state.focus = PrivateKeysFocus::ExportSubmit;
        assert_eq!(
            intent(&export, &state, "x", ctrl_mods()),
            PrivateKeysKeyIntent::Ignore
        );
        assert_eq!(
            intent(&export, &state, "left", plain_mods()),
            PrivateKeysKeyIntent::Ignore
        );

        // Deploy target chip still cycles; remove confirmation swallows all.
        let deploy = deploy_view();
        let state = synced(&deploy);
        assert_eq!(state.focus, PrivateKeysFocus::DeployTarget);
        assert_eq!(
            intent(&deploy, &state, "left", plain_mods()),
            PrivateKeysKeyIntent::CycleDeployTarget(-1)
        );
        assert_eq!(
            intent(&deploy, &state, "right", plain_mods()),
            PrivateKeysKeyIntent::CycleDeployTarget(1)
        );
        assert_eq!(
            intent(&deploy, &state, "a", ctrl_mods()),
            PrivateKeysKeyIntent::Ignore
        );
        assert_eq!(
            intent(&deploy, &state, "delete", plain_mods()),
            PrivateKeysKeyIntent::Ignore
        );
        let remove = remove_confirm_view();
        let state = synced(&remove);
        for mods in all_plain() {
            for key in ["left", "right", "home", "end", "delete", "backspace"] {
                assert_eq!(
                    intent(&remove, &state, key, mods),
                    PrivateKeysKeyIntent::Ignore,
                    "remove confirm must swallow {key}"
                );
            }
        }
        assert_eq!(
            intent(&remove, &state, "a", ctrl_mods()),
            PrivateKeysKeyIntent::Ignore
        );
        assert_eq!(
            intent(&remove, &state, "x", ctrl_mods()),
            PrivateKeysKeyIntent::Ignore
        );

        // Pending call: every caret / clipboard intent is swallowed.
        let mut pending = synced(&manager);
        pending.focus = PrivateKeysFocus::PassphraseInput;
        pending.pending = Some(PrivateKeysPending::SavePassphrase);
        for key in ["left", "right", "home", "end", "delete", "backspace"] {
            assert_eq!(
                intent(&manager, &pending, key, plain_mods()),
                PrivateKeysKeyIntent::Ignore,
                "{key} while pending"
            );
        }
        for key in ["a", "c", "x", "v"] {
            assert_eq!(
                intent(&manager, &pending, key, ctrl_mods()),
                PrivateKeysKeyIntent::Ignore,
                "{key} while pending"
            );
        }
    }

    #[test]
    fn private_keys_error_block_dedupes_doubled_import_prefix() {
        assert_eq!(
            tidy_private_keys_error(
                "Import failed: import failed: the key is not a valid OpenSSH key"
            ),
            "Import failed: the key is not a valid OpenSSH key"
        );
        assert_eq!(
            tidy_private_keys_error("Importing the private key failed: import failed: damaged key"),
            "Import failed: damaged key"
        );
        assert_eq!(
            tidy_private_keys_error("import failed: import failed: damaged"),
            "Import failed: damaged"
        );
        assert_eq!(
            tidy_private_keys_error("导入失败：导入失败：密钥损坏"),
            "导入失败：密钥损坏"
        );
        assert_eq!(
            tidy_private_keys_error("导入私钥失败：导入失败：密钥损坏"),
            "导入失败：密钥损坏"
        );
        assert_eq!(
            tidy_private_keys_error("导入失败：import failed: the key is not a valid OpenSSH key"),
            "导入失败：the key is not a valid OpenSSH key"
        );
        // Unrelated / already single-prefixed text is left untouched.
        assert_eq!(
            tidy_private_keys_error("Import failed: bad passphrase"),
            "Import failed: bad passphrase"
        );
        assert_eq!(tidy_private_keys_error("  raw detail  "), "raw detail");
        // The error block now stacks messages in a column and prefers the
        // Host-projected sentence instead of rendering the inline duplicate.
        let source = include_str!("private_keys_dialog.rs");
        let block = source
            .split("fn private_keys_error_block(")
            .nth(1)
            .expect("error block present");
        let head = block
            .split("fn private_keys_rename_card(")
            .next()
            .expect("error block end");
        assert!(head.contains(".flex_col()"));
        assert!(head.contains("else if let Some(error)"));
        assert!(!head.contains("existing.child(extra)"));
    }

    #[test]
    fn closing_the_row_menu_keeps_a_non_interactive_fade_snapshot() {
        let menu = PrivateKeysRowMenu {
            index: 0,
            anchor_x: 120.0,
            anchor_y: 64.0,
            viewport_width: 1000.0,
            viewport_height: 700.0,
        };
        let mut state = PrivateKeysState::default();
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
        let other = PrivateKeysRowMenu {
            index: 1,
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
    fn row_menu_origin_keeps_the_pointer_and_clamps_into_the_viewport() {
        let anchor = (24.0, 48.0);
        let viewport = (1000.0, 700.0);
        assert_eq!(
            context_menu_origin(anchor, PRIVATE_KEYS_ROW_MENU_SIZE, viewport),
            anchor,
            "a pointer with room for the card keeps the exact click position"
        );
        assert_eq!(
            context_menu_origin((995.0, 695.0), PRIVATE_KEYS_ROW_MENU_SIZE, viewport),
            (1000.0 - 200.0 - 8.0, 700.0 - 190.0 - 8.0),
            "a click near the bottom-right edge is clamped inside the viewport"
        );
    }
}

#[cfg(test)]
mod i18n_audit_tests {
    use super::*;
    use crate::view::i18n::set_active_language;
    use crate::view::language::Language;

    #[test]
    fn host_private_key_sentences_localize_and_keep_english() {
        set_active_language(Language::ZhCn);
        assert_eq!(private_keys_tr("Fingerprint"), "指纹");
        assert_eq!(
            private_keys_test_result_display(
                "ssh-ed25519 SHA256:abc · encrypted (unlocked) · passphrase stored"
            ),
            "ssh-ed25519 SHA256:abc · 已加密（已解锁） · 口令已保存"
        );
        assert_eq!(
            private_keys_deploy_summary_display(
                "Add the public key to ~/.ssh/authorized_keys on alice@alpha:22. Safe to repeat; fixes permissions."
            ),
            "将公钥添加到 alice@alpha:22 上的 ~/.ssh/authorized_keys。可重复执行，并会修复权限。"
        );
        assert_eq!(
            private_keys_remove_warning_display(
                "Removing `Work` deletes its key and passphrase from the secret store. Used by: Prod."
            ),
            "移除 `Work` 会从密钥库删除其私钥和口令。使用者：Prod。"
        );
        let mut view = PrivateKeysView::default();
        view.private_keys_status_kind_text = "private-key-public-copied".to_owned();
        view.private_keys_status_param_1_text = "42".to_owned();
        view.private_keys_status_text =
            "Copied the derived public key (42 chars) to the clipboard.".to_owned();
        assert_eq!(
            private_keys_status_display(&view),
            "已将派生公钥（42 个字符）复制到剪贴板。"
        );
        view.private_keys_status_kind_text = "private-key-dialog-failed".to_owned();
        view.private_keys_status_param_1_text = "denied".to_owned();
        view.private_keys_status_text = "Dialog failed: denied".to_owned();
        assert_eq!(private_keys_status_display(&view), "对话框操作失败：denied");
        assert_eq!(
            tidy_private_keys_error(&private_keys_import_error_display(
                "Import failed: import failed: damaged"
            )),
            "导入失败：damaged"
        );

        set_active_language(Language::EnUs);
        assert_eq!(private_keys_tr("Fingerprint"), "Fingerprint");
        assert_eq!(
            private_keys_test_result_display(
                "ssh-ed25519 SHA256:abc · encrypted (unlocked) · passphrase stored"
            ),
            "ssh-ed25519 SHA256:abc · encrypted (unlocked) · passphrase stored"
        );
        assert_eq!(
            private_keys_deploy_summary_display(
                "Connect to the target host first. The key is added safely; permissions are fixed."
            ),
            "Connect to the target host first. The key is added safely; permissions are fixed."
        );
        assert_eq!(private_keys_status_display(&view), "Dialog failed: denied");
        assert_eq!(
            tidy_private_keys_error(&private_keys_import_error_display(
                "Import failed: import failed: damaged"
            )),
            "Import failed: damaged"
        );
        set_active_language(Language::ZhCn);
    }
}

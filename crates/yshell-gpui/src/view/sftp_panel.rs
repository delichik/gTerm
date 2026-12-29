//! D40 SFTP dock panel (`DockPanel::Sftp`, default BottomLeft) and the
//! Host-projected SFTP sub-dialogs (conflict, properties, chmod).
//!
//! Everything rendered here is real Host projection data: dual local/remote
//! panes from `local_*` / `sftp_*` rows, session/listing status, transfers,
//! conflict prompt and the properties/chmod dialogs. The view never fabricates
//! rows, selection, progress or success: every interaction dispatches a
//! `HostUiCall` with the exact method + argument shape from
//! `crates/yshell-app/src/host/runtime_dispatch.rs`, and the next Host
//! projection is authoritative.
//!
//! Layout is responsive to the estimated panel width passed by
//! `ShellView::dock_panel`:
//! * `Wide` (>= 480 px): side-by-side panes with breadcrumb buttons and
//!   sortable Name/Size/Modified/Permissions columns.
//! * `Compact` (>= 340 px): side-by-side panes with path text and Name/Size
//!   columns.
//! * `Stacked` (< 340 px, e.g. the SFTP panel moved into a side dock): local
//!   pane above the remote pane; compact columns.
//!
//! The dock has no permanent toolbar: the routine session-status line and its
//! Upload / Download / New Folder buttons were removed to give the lists back
//! that row. Those actions, the row-level actions (Open, Edit Remote File,
//! Download, Rename, Delete, Change Permissions, Copy / Copy Path, Properties)
//! and the blank-area actions (New Folder, Refresh, hidden files, Copy Current
//! Path, Paste, Parent / Root or Home) live in the dock's right-click menu,
//! which fades in/out by opacity only and owns Esc / outside-click dismissal
//! while open. A split leaf (its keys belong to the terminal) keeps a compact
//! icon-only status + ops toolbar. Each file pane's header keeps the navigation
//! (home / parent / refresh / hidden / collapse, breadcrumbs), and both row
//! lists (horizontal and vertical) draw their own overlay scrollbar while the
//! tracked container overflows.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    anchored, deferred, div, point, prelude::*, px, size, AnyElement, Bounds, ClipboardItem,
    Context, DispatchPhase, Div, ExternalPaths, FontWeight, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Rgba, Role, ScrollHandle, SharedString, Stateful,
    Window,
};
use yshell_gpui_wire::projection::{
    FileCrumbData, FileRowData, SftpPaneProjection, ShellProjection,
};

use super::accessibility;
use super::context_menu_anchor::context_menu_origin;
use super::i18n;
use super::icons;
use super::shell::ShellView;
use super::state::{DockPanel, HostArg, ShellAction};
use super::text_edit::{self, Caret, Motion};
use super::theme::Theme;
use super::transfers_panel::{
    action_button, action_button_with, icon_action_button, icon_action_button_with,
};
use crate::terminal_input::quick_connect_prefer_text;

// ---------------------------------------------------------------------------
// View models (pure mirror of the wire projection)
// ---------------------------------------------------------------------------

/// Which of the two SFTP panes owns the keyboard / is highlighted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SftpPane {
    Local,
    #[default]
    Remote,
}

impl SftpPane {
    pub fn id(self) -> &'static str {
        match self {
            SftpPane::Local => "local",
            SftpPane::Remote => "remote",
        }
    }

    /// Index into the per-side local tables in [`SftpPanelState`].
    pub fn index(self) -> usize {
        match self {
            SftpPane::Local => 0,
            SftpPane::Remote => 1,
        }
    }
}

/// Local pane slice (`local_*` fields + shared `FileRowData` / `FileCrumbData`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LocalPaneView {
    /// `local_path_text`.
    pub path_text: String,
    /// `local_rows` (includes the leading `..` marker).
    pub rows: Vec<FileRowData>,
    /// `local_crumbs`.
    pub crumbs: Vec<FileCrumbData>,
    /// `local_path_separator`.
    pub path_separator: String,
    /// `local_sort_column_text`.
    pub sort_column_text: String,
    /// `local_sort_ascending`.
    pub sort_ascending: bool,
    /// `local_show_hidden`.
    pub show_hidden: bool,
    /// `local_item_count` (excluding `..`).
    pub item_count: i32,
    /// `local_dir_count`.
    pub dir_count: i32,
    /// `local_empty_text` (Host-composed; empty when the listing is non-empty).
    pub empty_text: String,
    /// `local_error_text` (Host-composed error sentence; empty when clean).
    pub error_text: String,
    /// `local_error_kind_text` (`not-found` / `permission-denied` / ...).
    pub error_kind_text: String,
    /// `local_error_retryable`.
    pub error_retryable: bool,
    /// `local_selected_count`.
    pub selected_count: i32,
    /// `local_collapsed`.
    pub collapsed: bool,
    /// `local_selected_name_text` (up to three names).
    pub selected_name_text: String,
    /// `local_selection_key_text`.
    pub selection_key_text: String,
}

impl LocalPaneView {
    pub fn from_projection(projection: &ShellProjection) -> Self {
        Self {
            path_text: projection.local_path_text.clone(),
            rows: projection.local_rows.clone(),
            crumbs: projection.local_crumbs.clone(),
            path_separator: projection.local_path_separator.clone(),
            sort_column_text: projection.local_sort_column_text.clone(),
            sort_ascending: projection.local_sort_ascending,
            show_hidden: projection.local_show_hidden,
            item_count: projection.local_item_count,
            dir_count: projection.local_dir_count,
            empty_text: projection.local_empty_text.clone(),
            error_text: projection.local_error_text.clone(),
            error_kind_text: projection.local_error_kind_text.clone(),
            error_retryable: projection.local_error_retryable,
            selected_count: projection.local_selected_count,
            collapsed: projection.local_collapsed,
            selected_name_text: projection.local_selected_name_text.clone(),
            selection_key_text: projection.local_selection_key_text.clone(),
        }
    }

    /// The local path is usable as an upload source / download destination.
    pub fn is_usable(&self) -> bool {
        !self.path_text.trim().is_empty() && self.error_text.trim().is_empty()
    }
}

/// SFTP Ask-policy conflict prompt (`sftp_conflict_*`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SftpConflictView {
    pub visible: bool,
    pub source_text: String,
    pub destination_text: String,
    pub count: i32,
    /// Raw `sftp_conflict_paths_text` (newline-joined, up to eight paths).
    pub paths_text: String,
    /// `paths_text` split into non-empty trimmed lines for the scroll list.
    pub paths: Vec<String>,
}

impl SftpConflictView {
    pub fn from_projection(projection: &ShellProjection) -> Self {
        let paths_text = projection.sftp_conflict_paths_text.clone();
        let paths = paths_text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(ToOwned::to_owned)
            .collect();
        Self {
            visible: projection.sftp_conflict_visible,
            source_text: projection.sftp_conflict_source_text.clone(),
            destination_text: projection.sftp_conflict_destination_text.clone(),
            count: projection.sftp_conflict_count,
            paths_text,
            paths,
        }
    }
}

/// Remote Properties read-only dialog (`sftp_properties_*`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SftpPropertiesView {
    pub visible: bool,
    pub name_text: String,
    pub path_text: String,
    pub kind_text: String,
    pub size_text: String,
    pub modified_text: String,
    pub permissions_text: String,
}

impl SftpPropertiesView {
    pub fn from_projection(projection: &ShellProjection) -> Self {
        Self {
            visible: projection.sftp_properties_visible,
            name_text: projection.sftp_properties_name_text.clone(),
            path_text: projection.sftp_properties_path_text.clone(),
            kind_text: projection.sftp_properties_kind_text.clone(),
            size_text: projection.sftp_properties_size_text.clone(),
            modified_text: projection.sftp_properties_modified_text.clone(),
            permissions_text: projection.sftp_properties_permissions_text.clone(),
        }
    }
}

/// Remote chmod dialog (`sftp_chmod_*`, compact). The octal mode text is the
/// Host's draft value used to seed the local input on open; edits are kept in
/// `SftpPanelState::chmod_draft` because the current Host dispatch table has
/// no `update_sftp_chmod_mode` method.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SftpChmodView {
    pub visible: bool,
    pub path_text: String,
    pub mode_text: String,
    pub error_text: String,
}

impl SftpChmodView {
    pub fn from_projection(projection: &ShellProjection) -> Self {
        Self {
            visible: projection.sftp_chmod_visible,
            path_text: projection.sftp_chmod_path_text.clone(),
            mode_text: projection.sftp_chmod_mode_text.clone(),
            error_text: projection.sftp_chmod_error_text.clone(),
        }
    }
}

/// Host-projected SFTP workspace state. Every field is copied from the wire
/// `ShellProjection`; rows/crumbs use the wire's own structs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SftpView {
    /// `sftp_available`: the SFTP lifecycle is `ready`.
    pub available: bool,
    /// Per-leaf listing error (`SftpPaneProjection.error_text`), only set by
    /// [`Self::from_leaf_pane`]; the dock uses `listing_error_text` instead.
    pub source_error_text: String,
    /// `sftp_path_text`: current remote working directory.
    pub path_text: String,
    /// `sftp_column_ratio`: per-SFTP-tab local/remote split (0..1).
    pub column_ratio: f32,
    /// `sftp_listing_kind_text`.
    pub listing_kind_text: String,
    /// `sftp_listing_rows_text` (Host placeholder rows text; empty for `rows`).
    pub listing_rows_text: String,
    /// `sftp_listing_session_key_text` (only `sync-failed`).
    pub listing_session_key_text: String,
    /// `sftp_listing_path_text` (only `sync-failed`).
    pub listing_path_text: String,
    /// `sftp_listing_error_text` (only `sync-failed`).
    pub listing_error_text: String,
    /// `sftp_remote_target_text`.
    pub remote_target_text: String,
    /// `sftp_secondary_target_text`.
    pub secondary_target_text: String,
    /// `sftp_permissions_text`.
    pub permissions_text: String,
    /// `sftp_session_status_kind_text` (`disconnected` / `ready` / `failed`).
    pub session_status_kind_text: String,
    /// `sftp_session_status_reason_text`.
    pub session_status_reason_text: String,
    /// `sftp_session_status_detail_text`.
    pub session_status_detail_text: String,
    /// `sftp_session_status_session_key_text`.
    pub session_status_session_key_text: String,
    /// `sftp_rows` (includes the leading `..` marker).
    pub rows: Vec<FileRowData>,
    /// `sftp_crumbs`.
    pub crumbs: Vec<FileCrumbData>,
    /// `sftp_selected_index` (-1 when none; the `..` row is never selected).
    pub selected_index: i32,
    /// `sftp_sort_column_text`.
    pub sort_column_text: String,
    /// `sftp_sort_ascending`.
    pub sort_ascending: bool,
    /// `sftp_show_hidden`.
    pub show_hidden: bool,
    /// `sftp_show_local_directory`: show the local directory pane. `None` on
    /// hand-built views keeps the historical visible default.
    pub show_local_directory: Option<bool>,
    /// `sftp_item_count` (excluding `..`).
    pub item_count: i32,
    /// `sftp_dir_count`.
    pub dir_count: i32,
    /// `sftp_empty_text`.
    pub empty_text: String,
    /// `sftp_selected_name_text`.
    pub selected_name_text: String,
    /// `sftp_selected_path_text`.
    pub selected_path_text: String,
    /// `sftp_selected_permissions_text`.
    pub selected_permissions_text: String,
    /// `sftp_selection_key_text`.
    pub selection_key_text: String,
    /// `sftp_selected_count` (0 = blank-area context menu).
    pub selected_count: i32,
    /// `sftp_menu_target_kind_text` (`file` / `dir` / `blank` / `multi`).
    pub menu_target_kind_text: String,
    /// `sftp_selection_single_file`.
    pub selection_single_file: bool,
    /// `sftp_remote_edit_active`.
    pub remote_edit_active: bool,
    /// `sftp_remote_edit_loading`: a remote file download or listing load is
    /// in progress.
    pub remote_edit_loading: bool,
    /// `sftp_remote_edit_loading_text`: name of the file being loaded.
    pub remote_edit_loading_text: String,
    /// `sftp_remote_edit_remote_path_text`: remote path of the active remote
    /// edit session; empty when no remote edit session is active.
    pub remote_edit_remote_path_text: String,
    /// `sftp_remote_edit_local_path_text`: local temp path of the active remote
    /// edit session; empty when no remote edit session is active.
    pub remote_edit_local_path_text: String,
    /// `sftp_spinner_phase` (Host-driven 8-step spinner phase).
    pub spinner_phase: i32,
    /// Local pane slice.
    pub local: LocalPaneView,
    /// `clipboard_count`: entries in the Host's in-app file clipboard (0 =
    /// empty). Used only to enable the blank-area Paste entries honestly.
    pub clipboard_count: i32,
    /// Ask-policy conflict prompt.
    pub conflict: SftpConflictView,
    /// Remote properties dialog.
    pub properties: SftpPropertiesView,
    /// Remote chmod dialog.
    pub chmod: SftpChmodView,
}

impl SftpView {
    /// Map the real Host projection fields into the SFTP view model.
    pub fn from_projection(projection: &ShellProjection) -> Self {
        Self {
            available: projection.sftp_available,
            source_error_text: String::new(),
            path_text: projection.sftp_path_text.clone(),
            column_ratio: projection.sftp_column_ratio,
            listing_kind_text: projection.sftp_listing_kind_text.clone(),
            listing_rows_text: projection.sftp_listing_rows_text.clone(),
            listing_session_key_text: projection.sftp_listing_session_key_text.clone(),
            listing_path_text: projection.sftp_listing_path_text.clone(),
            listing_error_text: projection.sftp_listing_error_text.clone(),
            remote_target_text: projection.sftp_remote_target_text.clone(),
            secondary_target_text: projection.sftp_secondary_target_text.clone(),
            permissions_text: projection.sftp_permissions_text.clone(),
            session_status_kind_text: projection.sftp_session_status_kind_text.clone(),
            session_status_reason_text: projection.sftp_session_status_reason_text.clone(),
            session_status_detail_text: projection.sftp_session_status_detail_text.clone(),
            session_status_session_key_text: projection
                .sftp_session_status_session_key_text
                .clone(),
            rows: projection.sftp_rows.clone(),
            crumbs: projection.sftp_crumbs.clone(),
            selected_index: projection.sftp_selected_index,
            sort_column_text: projection.sftp_sort_column_text.clone(),
            sort_ascending: projection.sftp_sort_ascending,
            show_hidden: projection.sftp_show_hidden,
            show_local_directory: Some(projection.sftp_show_local_directory),
            item_count: projection.sftp_item_count,
            dir_count: projection.sftp_dir_count,
            empty_text: projection.sftp_empty_text.clone(),
            selected_name_text: projection.sftp_selected_name_text.clone(),
            selected_path_text: projection.sftp_selected_path_text.clone(),
            selected_permissions_text: projection.sftp_selected_permissions_text.clone(),
            selection_key_text: projection.sftp_selection_key_text.clone(),
            selected_count: projection.sftp_selected_count,
            menu_target_kind_text: projection.sftp_menu_target_kind_text.clone(),
            selection_single_file: projection.sftp_selection_single_file,
            remote_edit_active: projection.sftp_remote_edit_active,
            remote_edit_loading: projection.sftp_remote_edit_loading,
            remote_edit_loading_text: projection.sftp_remote_edit_loading_text.clone(),
            remote_edit_remote_path_text: projection.sftp_remote_edit_remote_path_text.clone(),
            remote_edit_local_path_text: projection.sftp_remote_edit_local_path_text.clone(),
            spinner_phase: projection.sftp_spinner_phase,
            local: LocalPaneView::from_projection(projection),
            clipboard_count: projection.clipboard_count,
            conflict: SftpConflictView::from_projection(projection),
            properties: SftpPropertiesView::from_projection(projection),
            chmod: SftpChmodView::from_projection(projection),
        }
    }

    /// Map one split leaf's Host `SftpPaneProjection` into the same view
    /// model the dock renders. Every displayed row/path/count comes from the
    /// leaf projection; nothing is invented for a missing state.
    pub fn from_leaf_pane(leaf: &SftpPaneProjection) -> Self {
        let selected_row = usize::try_from(leaf.selected_index)
            .ok()
            .and_then(|index| leaf.rows.get(index));
        let selected_name_text = selected_row.map(|row| row.name.clone()).unwrap_or_default();
        let selected_path_text = selected_row
            .map(|row| row.path_text.clone())
            .unwrap_or_default();
        let selected_permissions_text = selected_row
            .map(|row| row.permissions_text.clone())
            .unwrap_or_default();
        let selection_single_file = leaf.selected_count == 1
            && selected_row.is_some_and(|row| !row.is_parent && !row.is_dir);
        let menu_target_kind_text = if leaf.selected_count > 1 {
            "multi"
        } else if selected_row.is_some_and(|row| row.is_dir) {
            "dir"
        } else if leaf.selected_count == 1 {
            "file"
        } else {
            "blank"
        };
        let (remote_edit_remote_path_text, remote_edit_local_path_text) = if leaf.remote_edit_active
        {
            leaf.remote_edit_text
                .split_once(" → ")
                .map(|(remote, local)| (remote.trim().to_owned(), local.trim().to_owned()))
                .unwrap_or_default()
        } else {
            (String::new(), String::new())
        };
        Self {
            available: leaf.connected,
            source_error_text: leaf.error_text.clone(),
            path_text: leaf.path_text.clone(),
            column_ratio: leaf.column_ratio,
            listing_kind_text: String::new(),
            listing_rows_text: leaf.empty_text.clone(),
            listing_session_key_text: String::new(),
            listing_path_text: leaf.path_text.clone(),
            listing_error_text: leaf.error_text.clone(),
            remote_target_text: String::new(),
            secondary_target_text: String::new(),
            permissions_text: selected_permissions_text.clone(),
            session_status_kind_text: String::new(),
            session_status_reason_text: String::new(),
            session_status_detail_text: String::new(),
            session_status_session_key_text: String::new(),
            rows: leaf.rows.clone(),
            crumbs: leaf.crumbs.clone(),
            selected_index: leaf.selected_index,
            sort_column_text: leaf.sort_column_text.clone(),
            sort_ascending: leaf.sort_ascending,
            show_hidden: leaf.show_hidden,
            show_local_directory: None,
            item_count: leaf.item_count,
            dir_count: leaf.dir_count,
            empty_text: leaf.empty_text.clone(),
            selected_name_text,
            selected_path_text,
            selected_permissions_text,
            selection_key_text: leaf.sftp_selection_key.clone(),
            selected_count: leaf.selected_count,
            menu_target_kind_text: menu_target_kind_text.to_owned(),
            selection_single_file,
            remote_edit_active: leaf.remote_edit_active,
            remote_edit_loading: leaf.remote_edit_loading,
            remote_edit_loading_text: leaf.remote_edit_loading_text.clone(),
            remote_edit_remote_path_text,
            remote_edit_local_path_text,
            spinner_phase: leaf.spinner_phase,
            local: LocalPaneView {
                path_text: leaf.local_path_text.clone(),
                rows: leaf.local_rows.clone(),
                crumbs: leaf.local_crumbs.clone(),
                path_separator: leaf.local_path_separator.clone(),
                sort_column_text: leaf.local_sort_column_text.clone(),
                sort_ascending: leaf.local_sort_ascending,
                show_hidden: leaf.local_show_hidden,
                item_count: leaf.local_item_count,
                dir_count: leaf.local_dir_count,
                empty_text: leaf.local_empty_text.clone(),
                error_text: leaf.local_error_text.clone(),
                error_kind_text: String::new(),
                error_retryable: leaf.local_retry_visible,
                selected_count: leaf.local_selected_count,
                collapsed: leaf.local_collapsed,
                selected_name_text: leaf.local_selected_name_text.clone(),
                selection_key_text: leaf.local_selection_key.clone(),
            },
            clipboard_count: 0,
            conflict: SftpConflictView::default(),
            properties: SftpPropertiesView::default(),
            chmod: SftpChmodView::default(),
        }
    }

    /// Any SFTP sub-dialog is Host-projected visible (modal over the docks).
    pub fn subdialog_visible(&self) -> bool {
        self.conflict.visible || self.chmod.visible || self.properties.visible
    }

    /// Whether the local directory pane is shown. `None` (hand-built views /
    /// leaf projections, which get the global flag from the Shell) keeps the
    /// historical visible default.
    pub fn shows_local_directory(&self) -> bool {
        self.show_local_directory.unwrap_or(true)
    }
}

// ---------------------------------------------------------------------------
// Localization helpers (local Chinese labels; catalog-backed keys fall back)
// ---------------------------------------------------------------------------

/// GPUI-only SFTP copy not in the shared `view::i18n` catalog. Existing
/// Slint/Host catalog keys fall back to `i18n::t` (and keep their Chinese
/// translations); unknown dynamic Host text stays verbatim elsewhere.
fn sftp_tr(en: &'static str) -> &'static str {
    if crate::view::i18n::is_english() {
        return en;
    }
    match en {
        "Upload Selected" => "上传所选",
        "Local files" => "本地文件",
        "Remote files" => "远端文件",
        "Resize column" => "拖动调整列宽",
        "Parent folder" => "上一级",
        "Home folder" => "主目录",
        "Refresh listing" => "刷新列表",
        "Toggle hidden files" => "显示/隐藏隐藏文件",
        "Hide hidden files" => "隐藏隐藏文件",
        "Show hidden files" => "显示隐藏文件",
        "Collapse local pane" => "折叠本地文件面板",
        "Expand local pane" => "展开本地文件面板",
        "Local pane actions" => "本地文件操作",
        "Remote pane actions" => "远端文件操作",
        "Local directory has not been loaded yet." => "本地目录尚未加载。",
        "Could not read the local directory:" => "无法读取本地目录：",
        "Refresh the local listing." => "刷新本地文件列表。",
        "Refresh the remote SFTP listing." => "刷新远端 SFTP 列表。",
        "Go to the parent folder." => "前往上一级文件夹。",
        "Go to the home folder." => "前往主目录。",
        "Toggle hidden files in the local pane." => "切换本地面板中隐藏文件的显示。",
        "Toggle hidden files in the remote pane." => "切换远端面板中隐藏文件的显示。",
        "Collapse the local file pane." => "折叠本地文件面板，为远端面板腾出空间。",
        "Expand the local file pane." => "展开本地文件面板。",
        "SFTP is not ready. Local files are still available." => {
            "SFTP 未就绪，本地文件仍可使用。"
        }
        "SFTP is not ready. Local files are still available, but uploads are unavailable." => {
            "SFTP 未就绪，本地文件仍可使用，但无法上传。"
        }
        "Select local entries to upload, or remote entries to download." => {
            "选择本地条目可上传；选择远端条目可下载。"
        }
        "Connect SFTP before uploading." => "SFTP 未就绪，无法上传。",
        "Connect SFTP before downloading." => "SFTP 未就绪，无法下载。",
        "Connect SFTP before opening properties." => "SFTP 未就绪，无法查看属性。",
        "Connect SFTP before changing permissions." => "SFTP 未就绪，无法修改权限。",
        "Local directory is unavailable for uploads." => "本地目录不可用，无法上传。",
        "Local directory is unavailable for downloads." => "本地目录不可用，无法下载。",
        "Upload the selected local entries to the current remote directory." => {
            "将所选本地条目上传到当前远端目录。"
        }
        "Download the selected remote entries to the current local directory." => {
            "将所选远端条目下载到当前本地目录。"
        }
        "Download the selected remote entries to the default download directory." => {
            "将所选远端条目下载到默认下载目录。"
        }
        "Local directory is hidden. Show it in Settings to upload local files." => {
            "本地目录已隐藏。请在设置中显示本地目录后再上传本地文件。"
        }
        "Select remote entries to download." => "选择远端条目可下载。",
        "View the selected remote entry's properties." => "查看所选远端条目的属性。",
        "Change permissions of the selected remote entries." => "修改所选远端条目的权限。",
        "SFTP session status is not reported yet." => "Host 尚未报告 SFTP 会话状态。",
        "SFTP listing error: " => "SFTP 列表错误：",
        "unknown error" => "未知错误",
        "Loading the SFTP listing…" => "正在加载 SFTP 列表…",
        "Loading {0}…" => "正在加载 {0}…",
        "SFTP session status" => "SFTP 会话状态",
        "SFTP file pane" => "SFTP 文件面板",
        "SFTP transfer actions" => "SFTP 传输操作",
        "Enter a three-digit octal mode such as 755." => {
            "请输入三位八进制权限值，例如 755。"
        }
        "Permissions must be three octal digits (0-7), for example 755." => {
            "权限值必须为三位八进制数字（0-7），例如 755。"
        }
        "Permissions may only contain octal digits 0-7." => {
            "权限值只能包含八进制数字（0-7）。"
        }
        "Changing the mode of multiple selected items requires their current value; select a single item to enter a custom mode." => {
            "多选时只能应用 Host 提供的原权限值；如需输入自定义权限，请先只选择一个远端条目。"
        }
        "The current permission mode is three octal digits (0-7), for example 755." => {
            "当前权限值为三位八进制数字（0-7），例如 755。"
        }
        "The mode is applied to every selected remote entry." => {
            "此权限值将应用到所有所选远端条目。"
        }
        "Close properties" => "关闭属性",
        "Close chmod" => "关闭权限修改",
        // Phase 16: SFTP remote operations (mkdir / rename / delete / remote
        // edit) + local prompt/confirm dialogs.
        "Create a folder in the current remote directory." => {
            "在当前远端目录中新建文件夹。"
        }
        "Rename the selected remote entry." => "重命名所选远端条目。",
        "Delete the selected remote entries (asks for confirmation)." => {
            "删除所选远端条目（会先请求确认）。"
        }
        "Edit the selected remote file in a local temp copy." => {
            "在本地临时副本中编辑所选远端文件。"
        }
        // Right-click context menu (dock rows / blank area).
        "Open the selected remote folder." => "打开所选远端文件夹。",
        "Open the selected local folder." => "打开所选本地文件夹。",
        "Copy the selected entries to the file clipboard." => "将所选条目复制到文件剪贴板。",
        "Copy the selected remote path to the clipboard." => "将所选远端路径复制到剪贴板。",
        "Copy the selected remote paths to the clipboard." => "将所选远端路径复制到剪贴板。",
        "Copy the current remote path to the clipboard." => "将当前远端路径复制到剪贴板。",
        "Copy the selected local path to the clipboard." => "将所选本地路径复制到剪贴板。",
        "Copy the current local path to the clipboard." => "将当前本地路径复制到剪贴板。",
        "Paste the file clipboard into the current remote directory." => {
            "将文件剪贴板内容粘贴到当前远端目录。"
        }
        "Paste the file clipboard into the current local directory." => {
            "将文件剪贴板内容粘贴到当前本地目录。"
        }
        "The file clipboard is empty. Copy files first." => "文件剪贴板为空，请先复制文件。",
        "Connect SFTP before pasting." => "SFTP 未就绪，无法粘贴。",
        "Move the selected local entries to the current remote directory." => {
            "将所选本地条目移动到当前远端目录。"
        }
        "Go to the remote root directory." => "前往远端根目录。",
        "Connect SFTP before creating folders." => "SFTP 未就绪，无法新建文件夹。",
        "Connect SFTP before renaming." => "SFTP 未就绪，无法重命名。",
        "Connect SFTP before deleting." => "SFTP 未就绪，无法删除。",
        "Connect SFTP before starting remote edit." => "SFTP 未就绪，无法远端编辑。",
        "Remote edit is already active. Save or cancel it first." => {
            "远端编辑已在进行中，请先保存或取消。"
        }
        "Remote edit is loading the remote file." => "正在加载远端文件以进行编辑。",
        "Select remote entries before deleting." => "请先选择要删除的远端条目。",
        "Saving…" => "正在保存…",
        "Save the edited local file back to the remote path." => {
            "将已编辑的本地文件保存回远端路径。"
        }
        "Close remote edit and remove the local temp file." => {
            "关闭远端编辑并移除本地临时文件。"
        }
        "Remote edit save is in flight." => "正在保存远端编辑…",
        "Cancel conflict resolution" => "取消处理冲突",
        "Resolving conflict…" => "正在处理冲突…",
        "Delete Remote Entry" => "删除远端条目",
        "Rename target" => "重命名对象",
        // Inline remote rename / new-folder validation + Host errors.
        "Name cannot be empty." => "名称不能为空。",
        "Name cannot be . or .." => "名称不能为 . 或 ..",
        "Name cannot contain `/`." => "名称不能包含 `/`。",
        "Name cannot contain control characters." => "名称不能包含控制字符。",
        "That name is already in use." => "该名称已被使用。",
        "This item no longer exists." => "该项目已不存在。",
        "Permission denied." => "没有权限。",
        "SFTP operation failed: {0}" => "SFTP 操作失败：{0}",
        "SFTP operation failed. Try again." => "SFTP 操作失败，请重试。",
        "SFTP operation timed out. Try again." => "SFTP 操作超时，请重试。",
        "The remote selection changed. Close this dialog and select the entries again." => {
            "远端选择已改变，请关闭此对话框并重新选择条目。"
        }
        "Delete remote entries" => "删除远端条目",
        "Remote edit" => "远端编辑",
        "Properties" => "属性",
        "Permissions (octal)" => "权限（八进制）",
        "Apply" => "应用",
        "Cancel" => "取消",
        "Path" => "路径",
        "Name" => "名称",
        "Size" => "大小",
        "Modified" => "修改时间",
        "Kind" => "类型",
        // Stage D: dynamic summaries / selection / aria labels. English msgids
        // are the en-US text; zh-CN keeps the primary wording unchanged.
        "{0} item(s) · {1} folder(s)" => "{0} 项 · {1} 个文件夹",
        "Selected {0} local entries; ready to upload to the current remote directory." => {
            "已选 {0} 个本地条目，可上传到当前远端目录。"
        }
        "Selected {0} remote entries; ready to download to the current local directory." => {
            "已选 {0} 个远端条目，可下载到当前本地目录。"
        }
        "Selected {0} remote entries; ready to download to the default download directory." => {
            "已选 {0} 个远端条目，可下载到默认下载目录。"
        }
        "Selected {0} local and {1} remote entries; upload or download them." => {
            "已选 {0} 个本地条目、{1} 个远端条目：可上传或下载。"
        }
        "Selected {0} local and {1} remote entries; {2}" => {
            "已选 {0} 个本地条目、{1} 个远端条目；{2}"
        }
        "Could not change permissions: {0}" => "无法修改权限：{0}",
        "Selected {0} items" => "已选 {0} 项",
        "{0} · {1} selected · {2}" => "{0} · 已选 {1} 项 · {2}",
        "Open {0}" => "打开 {0}",
        "Sort by {0}" => "按{0}排序",
        "parent entry" => "上一级",
        "folder" => "文件夹",
        "symbolic link" => "符号链接",
        "file" => "文件",
        "{0}, {1}" => "{0}，{1}",
        "{0} Loading… · {1}" => "{0} 正在加载… · {1}",
        "Current remote directory:" => "当前远端目录：",
        _ => i18n::t(en),
    }
}

/// Translate a local SFTP template and fill `{0}` / `{1}` placeholders.
fn sftp_fmt(en: &'static str, args: &[&str]) -> String {
    fill_template(sftp_tr(en), args)
}

/// Fill `{0}`, `{1}`, ... placeholders in a localized template.
pub fn fill_template(template: &str, args: &[&str]) -> String {
    let mut text = template.to_owned();
    for (index, value) in args.iter().enumerate() {
        text = text.replace(&format!("{{{index}}}"), value);
    }
    text
}

/// Localize the exact Host-composed empty-state sentences the Slint catalog
/// knows; any other Host text (errors, details) is passed through verbatim.
pub fn localize_host_message(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    match trimmed {
        "No visible files. Enable Hidden to include dotfiles." => {
            i18n::t("No visible files. Enable Hidden to include dotfiles.").to_owned()
        }
        "This directory is empty." => i18n::t("This directory is empty.").to_owned(),
        "Current directory is empty." => i18n::t("Current directory is empty.").to_owned(),
        _ => trimmed.to_owned(),
    }
}

// ---------------------------------------------------------------------------
// Pure state mapping helpers (tested without a window)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SftpStatusTone {
    Ready,
    Idle,
    Failed,
}

/// Localized SFTP session status line + tone (the same sentences Slint's
/// `sftp-session-status` composes from `sftp_session_status_*`).
pub fn sftp_session_status(sftp: &SftpView) -> (String, SftpStatusTone) {
    let kind = sftp.session_status_kind_text.trim();
    let key = sftp.session_status_session_key_text.trim();
    let detail = sftp.session_status_detail_text.trim();
    let reason = sftp.session_status_reason_text.trim();
    match kind {
        "ready" => (
            fill_template(
                i18n::t("SFTP session ready for runtime session `{0}`."),
                &[key],
            ),
            SftpStatusTone::Ready,
        ),
        "disconnected" => {
            if key.is_empty() {
                (
                    i18n::t("SFTP session disconnected. Connect a runtime session first.")
                        .to_owned(),
                    SftpStatusTone::Idle,
                )
            } else {
                (
                    fill_template(
                        i18n::t("SFTP session disconnected for runtime session `{0}`."),
                        &[key],
                    ),
                    SftpStatusTone::Idle,
                )
            }
        }
        "failed" => {
            let why = if !detail.is_empty() {
                detail
            } else if !reason.is_empty() {
                reason
            } else {
                sftp_tr("unknown error")
            };
            if key.is_empty() {
                (
                    fill_template(i18n::t("SFTP session failed: {0}"), &[why]),
                    SftpStatusTone::Failed,
                )
            } else {
                (
                    fill_template(
                        i18n::t("SFTP session failed for runtime session `{0}`: {1}"),
                        &[key, why],
                    ),
                    SftpStatusTone::Failed,
                )
            }
        }
        "unavailable" => {
            let why = if !reason.is_empty() {
                reason
            } else if !detail.is_empty() {
                detail
            } else {
                sftp_tr("unknown error")
            };
            (
                fill_template(i18n::t("SFTP unavailable: {0}"), &[why]),
                SftpStatusTone::Failed,
            )
        }
        "" => (
            sftp_tr("SFTP session status is not reported yet.").to_owned(),
            SftpStatusTone::Idle,
        ),
        other => (other.to_owned(), SftpStatusTone::Idle),
    }
}

/// Slint `sftp-listing-summary`: localized sentence for the Host listing kind.
pub fn listing_summary(sftp: &SftpView) -> String {
    let kind = sftp.listing_kind_text.trim();
    match kind {
        "connect-real" => {
            i18n::t("Connect a session and refresh SFTP to browse remote files.").to_owned()
        }
        "draft-disconnected" => {
            i18n::t("SFTP session is disconnected. Connect the draft before browsing remote files.")
                .to_owned()
        }
        "refresh-needs-session" => {
            i18n::t("Connect a runtime session before refreshing the SFTP panel.").to_owned()
        }
        "empty-directory" => i18n::t("Current directory is empty.").to_owned(),
        "reconnect-failed" => {
            i18n::t("SFTP session failed because the SSH session is not connected.").to_owned()
        }
        "sync-missing-session" => {
            i18n::t("SFTP lifecycle failed because the active runtime session is missing.")
                .to_owned()
        }
        "sync-disconnected" => {
            i18n::t("SFTP session is disconnected. Connect or reconnect the runtime session first.")
                .to_owned()
        }
        "sync-reconnect" => i18n::t(
            "SFTP session is disconnected. Reconnect this runtime session before using SFTP.",
        )
        .to_owned(),
        "sync-failed" => fill_template(
            i18n::t("SFTP session is attached to `{0}`, but listing `{1}` failed: {2}"),
            &[
                sftp.listing_session_key_text.trim(),
                sftp.listing_path_text.trim(),
                sftp.listing_error_text.trim(),
            ],
        ),
        // `rows` carries the file rows, not a placeholder sentence.
        "rows" | "" => sftp.listing_rows_text.clone(),
        // Unknown future kind: show the Host's own text, never invent copy.
        _ => sftp.listing_rows_text.clone(),
    }
}

/// Displayed text for the remote empty state (Slint `sftp-empty-display`).
pub fn remote_empty_text(sftp: &SftpView) -> String {
    let empty = sftp.empty_text.trim();
    if !empty.is_empty() {
        return localize_host_message(empty);
    }
    let summary = listing_summary(sftp);
    if !summary.is_empty() {
        return summary;
    }
    i18n::t("This directory is empty.").to_owned()
}

/// What the remote pane body should show right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemotePaneState {
    /// Real rows are available (render `sftp.rows`).
    Rows,
    /// A load is in flight and no rows exist yet.
    Loading(String),
    /// A listing error (e.g. `sync-failed` with no rows).
    Error(String),
    /// Directory is empty (or no visible files with hidden files off).
    Empty(String),
    /// Informational placeholder (disconnected / connect first / ...).
    Notice(String),
}

/// Decide the remote pane body state from the Host projection. Real rows win
/// whenever the Host reported non-parent entries; a listing error with no
/// rows is shown as an error; loading only replaces an empty listing.
pub fn remote_pane_state(sftp: &SftpView) -> RemotePaneState {
    let kind = sftp.listing_kind_text.trim();
    let has_real_rows = sftp.rows.iter().any(|row| !row.is_parent);
    if has_real_rows {
        return RemotePaneState::Rows;
    }
    if sftp.remote_edit_loading && sftp.item_count <= 0 {
        let name = sftp.remote_edit_loading_text.trim();
        let text = if name.is_empty() {
            sftp_tr("Loading the SFTP listing…").to_owned()
        } else {
            fill_template(sftp_tr("Loading {0}…"), &[name])
        };
        return RemotePaneState::Loading(text);
    }
    // A split leaf carries the Host's per-leaf `SftpPaneProjection.error_text`
    // directly (the dock reports the same failure through `listing_*`).
    if !sftp.source_error_text.trim().is_empty() {
        return RemotePaneState::Error(localize_host_message(sftp.source_error_text.trim()));
    }
    match kind {
        "sync-failed" | "reconnect-failed" | "sync-missing-session" => {
            RemotePaneState::Error(listing_summary(sftp))
        }
        "empty-directory" | "rows" => RemotePaneState::Empty(remote_empty_text(sftp)),
        "" => {
            // A leaf created from a default/absent per-leaf projection is not
            // connected: say so instead of claiming an empty directory.
            if !sftp.available && sftp.empty_text.trim().is_empty() && sftp.item_count == 0 {
                RemotePaneState::Notice(
                    i18n::t(
                        "SFTP session is disconnected. Connect or reconnect the runtime session first.",
                    )
                    .to_owned(),
                )
            } else {
                RemotePaneState::Empty(remote_empty_text(sftp))
            }
        }
        _ => {
            let summary = listing_summary(sftp);
            if summary.is_empty() {
                RemotePaneState::Empty(remote_empty_text(sftp))
            } else {
                RemotePaneState::Notice(summary)
            }
        }
    }
}

/// What the local pane body should show right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LocalPaneState {
    /// Real rows are available (render `local.rows`).
    Rows,
    /// Host reports an error (with a retryable flag).
    Error { text: String, retryable: bool },
    /// Directory is empty (or no visible files with hidden files off).
    Empty(String),
    /// The Host has not reported a local listing yet.
    NotLoaded,
}

/// Decide the local pane body state from the Host projection.
pub fn local_pane_state(local: &LocalPaneView) -> LocalPaneState {
    if !local.error_text.trim().is_empty() {
        return LocalPaneState::Error {
            text: local.error_text.trim().to_owned(),
            retryable: local.error_retryable,
        };
    }
    if local.item_count > 0 || local.rows.iter().any(|row| !row.is_parent) {
        return LocalPaneState::Rows;
    }
    if !local.empty_text.trim().is_empty() {
        return LocalPaneState::Empty(localize_host_message(&local.empty_text));
    }
    if !local.path_text.trim().is_empty() || !local.crumbs.is_empty() || !local.rows.is_empty() {
        return LocalPaneState::Empty(i18n::t("This directory is empty.").to_owned());
    }
    LocalPaneState::NotLoaded
}

/// The first selected (non-parent) row index in `rows`, or `-1`.
/// The Host does not project a local selected index; the row `selected` flag
/// is the real local selection state (used for keyboard navigation).
pub fn local_selected_row_index(rows: &[FileRowData]) -> i32 {
    rows.iter()
        .position(|row| row.selected && !row.is_parent)
        .map_or(-1, |index| index as i32)
}

/// Step the selection by `delta` over selectable rows (the synthetic `..`
/// parent row is skipped; `current_index` may be `-1`). `None` means the
/// selection is already at the boundary (no Host call should be made).
pub fn step_selection(rows: &[FileRowData], current_index: i32, delta: i32) -> Option<i32> {
    if rows.is_empty() || delta == 0 {
        return None;
    }
    let selectable: Vec<i32> = rows
        .iter()
        .enumerate()
        .filter(|(_, row)| !row.is_parent)
        .map(|(index, _)| index as i32)
        .collect();
    if selectable.is_empty() {
        return None;
    }
    match selectable.iter().position(|index| *index == current_index) {
        Some(position) => {
            let next = position as isize + delta as isize;
            if next < 0 || next >= selectable.len() as isize {
                None
            } else {
                Some(selectable[next as usize])
            }
        }
        None => {
            if delta > 0 {
                Some(selectable[0])
            } else {
                Some(selectable[selectable.len() - 1])
            }
        }
    }
}

/// Localized sort summary (`名称 ↑` / `大小 ↓` / ...), mirroring Slint's
/// `sftp-sort-summary`.
pub fn sort_summary(column: &str, ascending: bool) -> String {
    let label = match column.trim().to_ascii_lowercase().as_str() {
        "size" => i18n::t("Size"),
        "modified" => i18n::t("Modified"),
        "permissions" => i18n::t("Permissions"),
        _ => i18n::t("Name"),
    };
    format!("{label} {}", if ascending { "↑" } else { "↓" })
}

/// Pane footer: item/dir counts + selection + sort summary (same sentence
/// shape as Slint's `file_pane.slint` summary line, localized here).
pub fn pane_summary_text(
    item_count: i32,
    dir_count: i32,
    selected_count: i32,
    selected_name_text: &str,
    sort_column: &str,
    sort_ascending: bool,
) -> String {
    let item_count_text = item_count.to_string();
    let dir_count_text = dir_count.to_string();
    let items = sftp_fmt(
        "{0} item(s) · {1} folder(s)",
        &[item_count_text.as_str(), dir_count_text.as_str()],
    );
    let sort = sort_summary(sort_column, sort_ascending);
    let selected_name = selected_name_text.trim();
    if !selected_name.is_empty() {
        sftp_fmt(
            "{0} · selected: {1} · {2}",
            &[items.as_str(), selected_name, sort.as_str()],
        )
    } else if selected_count > 0 {
        let selected_count_text = selected_count.to_string();
        sftp_fmt(
            "{0} · {1} selected · {2}",
            &[items.as_str(), selected_count_text.as_str(), sort.as_str()],
        )
    } else {
        sftp_fmt("{0} · {1}", &[items.as_str(), sort.as_str()])
    }
}

// ---------------------------------------------------------------------------
// Responsive layout model
// ---------------------------------------------------------------------------

/// Panel width at which the SFTP dock switches to the full (breadcrumb +
/// extra columns + text actions) layout.
pub const SFTP_WIDE_BREAKPOINT: f32 = 480.0;
/// Panel width below which the two panes stack vertically instead of sitting
/// side by side.
pub const SFTP_STACK_BREAKPOINT: f32 = 340.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SftpLayoutMode {
    Wide,
    Compact,
    Stacked,
}

impl SftpLayoutMode {
    pub fn from_width(width: f32) -> Self {
        if width >= SFTP_WIDE_BREAKPOINT {
            Self::Wide
        } else if width >= SFTP_STACK_BREAKPOINT {
            Self::Compact
        } else {
            Self::Stacked
        }
    }

    /// Local pane above remote pane (used in narrow side-dock slots).
    pub fn is_stacked(self) -> bool {
        matches!(self, Self::Stacked)
    }

    /// Render Modified/Permissions columns in the file panes.
    pub fn shows_extra_columns(self) -> bool {
        matches!(self, Self::Wide)
    }

    /// Render clickable breadcrumb chips instead of a single path line.
    pub fn shows_crumbs(self) -> bool {
        matches!(self, Self::Wide)
    }
}

/// Horizontal inset on both sides of the column header and every file row.
/// Both use the same inset so their columns line up exactly.
pub const SFTP_TABLE_INSET_X: f32 = 6.0;
/// Gap between adjacent columns (shared by the header and the rows).
pub const SFTP_COLUMN_GAP: f32 = 6.0;
/// Height of the sortable column-header row.
pub const SFTP_COLUMN_HEADER_HEIGHT: f32 = 24.0;
/// Cross-axis size of a scrollbar canvas: the band under each file table that
/// hosts the horizontal bar, and the strip at the right edge of the rows that
/// hosts the vertical bar.
pub const SFTP_SCROLLBAR_HEIGHT: f32 = 10.0;
/// Drawn thickness of both scrollbar tracks / thumbs (6 px, a rounded pill
/// that stays clearly visible on the dark pane background).
pub const SFTP_SCROLLBAR_THICKNESS: f32 = 6.0;
/// Inset of a scrollbar track from both ends along the scroll axis.
pub const SFTP_SCROLLBAR_INSET: f32 = 4.0;
/// Corner radius of the track / thumb pill (half the thickness).
pub const SFTP_SCROLLBAR_RADIUS: f32 = SFTP_SCROLLBAR_THICKNESS / 2.0;
/// Smallest thumb length (px) so a very wide table / long list stays draggable.
pub const SFTP_SCROLLBAR_MIN_THUMB: f32 = 28.0;
/// Width of the vertical rail shown when the local pane is collapsed.
pub const SFTP_COLLAPSED_RAIL_WIDTH: f32 = 36.0;
/// Width of the SFTP row context-menu card (logical px); the anchor math and
/// the card itself share this so a clamped menu never leaves the viewport.
pub const SFTP_ROW_MENU_WIDTH: f32 = 220.0;

/// One resizable column of the SFTP file tables. The drag handle on a
/// column's right edge resizes that column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SftpColumn {
    Name,
    Size,
    Modified,
    Permissions,
}

impl SftpColumn {
    pub fn id(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Size => "size",
            Self::Modified => "modified",
            Self::Permissions => "permissions",
        }
    }

    /// Smallest usable width (px) at the 12 px table type size: enough for the
    /// icon plus a few characters (Name), "1023.9 KB" (Size), a full
    /// "YYYY-MM-DD HH:MM" timestamp (Modified) and "-rwxr-xr-x" (Permissions).
    pub fn min_width(self) -> f32 {
        match self {
            Self::Name => 96.0,
            Self::Size => 60.0,
            Self::Modified => 108.0,
            Self::Permissions => 76.0,
        }
    }

    /// Largest width (px) a drag can produce.
    pub fn max_width(self) -> f32 {
        match self {
            Self::Name => 640.0,
            Self::Size => 200.0,
            Self::Modified => 260.0,
            Self::Permissions => 180.0,
        }
    }
}

/// Per-pane column widths (logical px). Purely local view state: it lives in
/// [`SftpPanelState`], is never projected by the Host and therefore survives
/// Host re-projections for the lifetime of the window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SftpColumnWidths {
    pub name: f32,
    pub size: f32,
    pub modified: f32,
    pub permissions: f32,
}

impl SftpColumnWidths {
    /// Defaults sized for the 12 px table text (icon + ~15 chars of Name, a
    /// full timestamp and "-rwxr-xr-x"). Panes narrower than the total scroll
    /// sideways; wider panes simply show blank space after the last column.
    pub const DEFAULT: Self = Self {
        name: 120.0,
        size: 64.0,
        modified: 112.0,
        permissions: 88.0,
    };

    pub fn get(&self, column: SftpColumn) -> f32 {
        match column {
            SftpColumn::Name => self.name,
            SftpColumn::Size => self.size,
            SftpColumn::Modified => self.modified,
            SftpColumn::Permissions => self.permissions,
        }
    }

    /// Set one column, clamped to its min/max. Non-finite input falls back to
    /// the default width. Returns the width actually stored.
    pub fn set(&mut self, column: SftpColumn, width: f32) -> f32 {
        let width = if width.is_finite() {
            width
        } else {
            Self::DEFAULT.get(column)
        };
        let width = width.clamp(column.min_width(), column.max_width());
        match column {
            SftpColumn::Name => self.name = width,
            SftpColumn::Size => self.size = width,
            SftpColumn::Modified => self.modified = width,
            SftpColumn::Permissions => self.permissions = width,
        }
        width
    }

    /// Resize one column by `delta_x` px. Only the column whose right boundary
    /// is dragged changes; the other columns keep their widths.
    pub fn resized(&self, column: SftpColumn, delta_x: f32) -> Self {
        let mut next = *self;
        let delta_x = if delta_x.is_finite() { delta_x } else { 0.0 };
        next.set(column, self.get(column) + delta_x);
        next
    }

    /// Total table content width (px): the visible columns, the gaps between
    /// them and the inset on both sides. The table scrolls horizontally
    /// whenever this exceeds the pane viewport.
    pub fn total_width(&self, mode: SftpLayoutMode, show_permissions: bool) -> f32 {
        let mut columns = 2.0;
        let mut total = self.name + self.size;
        if mode.shows_extra_columns() {
            total += self.modified;
            columns += 1.0;
            if show_permissions {
                total += self.permissions;
                columns += 1.0;
            }
        }
        total + SFTP_COLUMN_GAP * (columns - 1.0) + SFTP_TABLE_INSET_X * 2.0
    }
}

impl Default for SftpColumnWidths {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// An in-flight column-boundary drag. Pointer coordinates are window-space
/// (`MouseMoveEvent.position.x`), so a horizontally scrolled table does not
/// skew the delta; widths are always recomputed from the press-time snapshot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SftpColumnDrag {
    pub side: SftpPane,
    pub column: SftpColumn,
    pub start_pointer_x: f32,
    pub start_widths: SftpColumnWidths,
}

impl SftpColumnDrag {
    pub fn new(
        side: SftpPane,
        column: SftpColumn,
        pointer_x: f32,
        start_widths: SftpColumnWidths,
    ) -> Self {
        Self {
            side,
            column,
            start_pointer_x: pointer_x,
            start_widths,
        }
    }

    /// Widths for a pointer at `pointer_x` (absolute distance from the press).
    pub fn widths_at(&self, pointer_x: f32) -> SftpColumnWidths {
        let delta = pointer_x - self.start_pointer_x;
        let delta = if delta.is_finite() { delta } else { 0.0 };
        self.start_widths.resized(self.column, delta)
    }
}

/// Which axis one table scrollbar scrolls along.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SftpScrollAxis {
    /// The bar in the band under the file rows; drives the outer x-scroll.
    Horizontal,
    /// The bar at the right edge of the rows; drives the inner y-scroll list.
    Vertical,
}

impl SftpScrollAxis {
    pub fn id(self) -> &'static str {
        match self {
            Self::Horizontal => "horizontal",
            Self::Vertical => "vertical",
        }
    }
}

/// Thumb geometry of one table scrollbar along its track, in track-local px:
/// `Some((thumb_start, thumb_length))` only when the tracked container
/// actually overflows. `track_length` / `max_offset` come from the tracked
/// [`ScrollHandle`]; `offset` is GPUI's scroll offset (zero or negative px).
/// Both axes use the same math: the thumb length is the viewport / content
/// ratio of the track, clamped to a draggable minimum, and its position maps
/// `0..=max_offset` onto the remaining travel.
pub fn sftp_scrollbar_thumb(track_length: f32, max_offset: f32, offset: f32) -> Option<(f32, f32)> {
    if !track_length.is_finite() || !max_offset.is_finite() || !offset.is_finite() {
        return None;
    }
    if track_length <= 0.0 || max_offset <= 0.0 {
        return None;
    }
    let content_length = track_length + max_offset;
    let thumb_length = (track_length * track_length / content_length)
        .max(SFTP_SCROLLBAR_MIN_THUMB)
        .min(track_length);
    let travel = (track_length - thumb_length).max(0.0);
    let scrolled = (-offset).clamp(0.0, max_offset);
    let thumb_start = scrolled / max_offset * travel;
    Some((thumb_start, thumb_length))
}

/// Drawn rectangle of one scrollbar track inside its canvas bounds, in
/// window-space logical px.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SftpScrollbarTrack {
    pub axis: SftpScrollAxis,
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
}

impl SftpScrollbarTrack {
    /// Length of the track along its scroll axis (the text "viewport").
    pub fn length(&self) -> f32 {
        match self.axis {
            SftpScrollAxis::Horizontal => self.width,
            SftpScrollAxis::Vertical => self.height,
        }
    }

    /// Whether a window-space point lies inside the drawn track rectangle.
    pub fn contains(&self, x: f32, y: f32) -> bool {
        if !x.is_finite() || !y.is_finite() {
            return false;
        }
        x >= self.left
            && x <= self.left + self.width
            && y >= self.top
            && y <= self.top + self.height
    }
}

/// Track rectangle for one scrollbar canvas placed at `origin` with `size`
/// (window logical px). Both orientations draw a 6 px pill centred across the
/// canvas and inset 4 px from both ends along the scroll axis:
/// * horizontal — a full-width 10 px band under the table;
/// * vertical — a 10 px strip at the right edge of the row viewport.
pub fn sftp_scrollbar_track(
    axis: SftpScrollAxis,
    origin: (f32, f32),
    size: (f32, f32),
) -> SftpScrollbarTrack {
    let (x, y) = origin;
    let (w, h) = size;
    match axis {
        SftpScrollAxis::Horizontal => SftpScrollbarTrack {
            axis,
            left: x + SFTP_SCROLLBAR_INSET,
            top: y + ((h - SFTP_SCROLLBAR_THICKNESS) / 2.0).max(0.0),
            width: (w - SFTP_SCROLLBAR_INSET * 2.0).max(0.0),
            height: SFTP_SCROLLBAR_THICKNESS,
        },
        SftpScrollAxis::Vertical => SftpScrollbarTrack {
            axis,
            left: x + ((w - SFTP_SCROLLBAR_THICKNESS) / 2.0).max(0.0),
            top: y + SFTP_SCROLLBAR_INSET,
            width: SFTP_SCROLLBAR_THICKNESS,
            height: (h - SFTP_SCROLLBAR_INSET * 2.0).max(0.0),
        },
    }
}

/// Painted hit-test data of one scrollbar frame (window-space logical px).
#[derive(Debug, Clone, Copy, PartialEq)]
struct SftpScrollbarHit {
    track: SftpScrollbarTrack,
    thumb_left: f32,
    thumb_top: f32,
    thumb_width: f32,
    thumb_height: f32,
    /// Free room of the thumb inside the track, along the scroll axis.
    travel: f32,
    /// Maximum scroll offset along the scroll axis (positive px).
    max_offset: f32,
}

impl SftpScrollbarHit {
    /// Build this frame's hit data from the drawn track and the tracked
    /// handle's current `max_offset` / `offset` along its axis. `None` when
    /// the container does not overflow (the bar is not drawn at all).
    fn new(track: SftpScrollbarTrack, max_offset: f32, offset: f32) -> Option<Self> {
        let (thumb_start, thumb_length) = sftp_scrollbar_thumb(track.length(), max_offset, offset)?;
        let (thumb_left, thumb_top, thumb_width, thumb_height) = match track.axis {
            SftpScrollAxis::Horizontal => (
                track.left + thumb_start,
                track.top,
                thumb_length,
                track.height,
            ),
            SftpScrollAxis::Vertical => (
                track.left,
                track.top + thumb_start,
                track.width,
                thumb_length,
            ),
        };
        Some(Self {
            track,
            thumb_left,
            thumb_top,
            thumb_width,
            thumb_height,
            travel: (track.length() - thumb_length).max(0.0),
            max_offset,
        })
    }

    fn axis(&self) -> SftpScrollAxis {
        self.track.axis
    }

    fn contains(&self, x: f32, y: f32) -> bool {
        self.track.contains(x, y)
    }

    fn on_thumb(&self, x: f32, y: f32) -> bool {
        if !x.is_finite() || !y.is_finite() {
            return false;
        }
        x >= self.thumb_left
            && x <= self.thumb_left + self.thumb_width
            && y >= self.thumb_top
            && y <= self.thumb_top + self.thumb_height
    }

    /// Pointer coordinate along the scroll axis.
    fn main(&self, x: f32, y: f32) -> f32 {
        match self.track.axis {
            SftpScrollAxis::Horizontal => x,
            SftpScrollAxis::Vertical => y,
        }
    }

    /// Track origin along the scroll axis (window-space x or y).
    fn track_main(&self) -> f32 {
        match self.track.axis {
            SftpScrollAxis::Horizontal => self.track.left,
            SftpScrollAxis::Vertical => self.track.top,
        }
    }

    /// Thumb origin along the scroll axis (window-space x or y).
    fn thumb_main(&self) -> f32 {
        match self.track.axis {
            SftpScrollAxis::Horizontal => self.thumb_left,
            SftpScrollAxis::Vertical => self.thumb_top,
        }
    }

    /// Thumb length along the scroll axis.
    fn thumb_length(&self) -> f32 {
        match self.track.axis {
            SftpScrollAxis::Horizontal => self.thumb_width,
            SftpScrollAxis::Vertical => self.thumb_height,
        }
    }

    /// Thumb position after centring it on a track click at `pointer` (the
    /// along-axis pointer coordinate): `Some((thumb_main, offset))`, or
    /// `None` when the thumb cannot travel.
    fn jump_thumb_main(&self, pointer: f32) -> Option<(f32, f32)> {
        if !pointer.is_finite() || self.max_offset <= 0.0 || self.travel <= 0.0 {
            return None;
        }
        let new_left =
            (pointer - self.track_main() - self.thumb_length() / 2.0).clamp(0.0, self.travel);
        Some((
            self.track_main() + new_left,
            -(new_left / self.travel * self.max_offset),
        ))
    }
}

/// An in-flight scrollbar-thumb drag (horizontal or vertical). Like the
/// column drag, the new offset is always derived from the press-time snapshot
/// and the window-space pointer coordinate along the drag's axis, never
/// accumulated.
#[derive(Debug, Clone)]
pub struct SftpScrollbarDrag {
    pub side: SftpPane,
    pub axis: SftpScrollAxis,
    /// Tracked scroll handle of the container whose scrollbar is dragged.
    pub handle: ScrollHandle,
    /// Along-axis pointer coordinate (window x / y) at press.
    pub start_pointer: f32,
    /// Along-axis window coordinate of the thumb's leading edge at press.
    pub start_thumb: f32,
    /// Along-axis window coordinate of the track's leading edge.
    pub track_start: f32,
    /// Thumb travel inside the track (track length - thumb length).
    pub travel: f32,
    pub max_offset: f32,
}

impl SftpScrollbarDrag {
    /// New scroll offset along the drag's axis (GPUI convention: zero or
    /// negative px) for a pointer at `pointer` (window x for horizontal,
    /// window y for vertical).
    pub fn offset_at(&self, pointer: f32) -> f32 {
        if !pointer.is_finite() || self.travel <= 0.0 || self.max_offset <= 0.0 {
            return 0.0;
        }
        let delta = pointer - self.start_pointer;
        let thumb = (self.start_thumb + delta - self.track_start).clamp(0.0, self.travel);
        -(thumb / self.travel * self.max_offset)
    }
}

/// Write `offset` (zero or negative px) to the only axis the handle scrolls.
fn sftp_set_scroll_offset(handle: &ScrollHandle, axis: SftpScrollAxis, offset: f32) {
    match axis {
        SftpScrollAxis::Horizontal => handle.set_offset(point(px(offset), px(0.0))),
        SftpScrollAxis::Vertical => handle.set_offset(point(px(0.0), px(offset))),
    }
}

// ---------------------------------------------------------------------------
// Action mapping (pure; tested without a window)
// ---------------------------------------------------------------------------

/// `select_sftp_row([index, ctrl, shift])` / `select_local_row([...])`.
pub fn select_row_action(pane: SftpPane, index: i32, ctrl: bool, shift: bool) -> ShellAction {
    ShellAction::HostUiCall {
        method: match pane {
            SftpPane::Local => "select_local_row",
            SftpPane::Remote => "select_sftp_row",
        },
        args: vec![
            HostArg::Int(i64::from(index)),
            HostArg::Bool(ctrl),
            HostArg::Bool(shift),
        ],
    }
}

/// `activate_sftp_row([index])` / `activate_local_row([index])`.
pub fn activate_row_action(pane: SftpPane, index: i32) -> ShellAction {
    ShellAction::HostUiCall {
        method: match pane {
            SftpPane::Local => "activate_local_row",
            SftpPane::Remote => "activate_sftp_row",
        },
        args: vec![HostArg::Int(i64::from(index))],
    }
}

/// `refresh_active_sftp_listing([])` / `refresh_local_pane([])`.
pub fn refresh_action(pane: SftpPane) -> ShellAction {
    ShellAction::HostUiCall {
        method: match pane {
            SftpPane::Local => "refresh_local_pane",
            SftpPane::Remote => "refresh_active_sftp_listing",
        },
        args: Vec::new(),
    }
}

/// `open_sftp_parent([])` / `open_local_parent([])`.
pub fn parent_action(pane: SftpPane) -> ShellAction {
    ShellAction::HostUiCall {
        method: match pane {
            SftpPane::Local => "open_local_parent",
            SftpPane::Remote => "open_sftp_parent",
        },
        args: Vec::new(),
    }
}

/// `open_local_home([])`. The Host has no remote-home method, so a remote
/// "home" request opens the remote root through `open_sftp_path(["/"])`
/// (the same path the Slint menu's "home" handling uses).
pub fn home_action(pane: SftpPane) -> ShellAction {
    match pane {
        SftpPane::Local => ShellAction::HostUiCall {
            method: "open_local_home",
            args: Vec::new(),
        },
        SftpPane::Remote => ShellAction::HostUiCall {
            method: "open_sftp_path",
            args: vec![HostArg::Str("/".to_owned())],
        },
    }
}

/// `toggle_local_hidden([])` / `toggle_sftp_hidden_files([])`.
pub fn toggle_hidden_action(pane: SftpPane) -> ShellAction {
    ShellAction::HostUiCall {
        method: match pane {
            SftpPane::Local => "toggle_local_hidden",
            SftpPane::Remote => "toggle_sftp_hidden_files",
        },
        args: Vec::new(),
    }
}

/// `toggle_local_collapsed([])` (local pane collapse/expand).
pub fn toggle_local_collapsed_action() -> ShellAction {
    ShellAction::HostUiCall {
        method: "toggle_local_collapsed",
        args: Vec::new(),
    }
}

/// `sort_sftp_by([column])` / `sort_local_by([column])`.
pub fn sort_action(pane: SftpPane, column: &str) -> ShellAction {
    ShellAction::HostUiCall {
        method: match pane {
            SftpPane::Local => "sort_local_by",
            SftpPane::Remote => "sort_sftp_by",
        },
        args: vec![HostArg::Str(column.to_owned())],
    }
}

/// Local breadcrumb: `open_local_path([path])`; remote breadcrumb:
/// `open_sftp_crumb([index])` (the Host resolves the index against its own
/// current crumb list).
pub fn open_crumb_action(pane: SftpPane, index: usize, path: &str) -> ShellAction {
    match pane {
        SftpPane::Local => ShellAction::HostUiCall {
            method: "open_local_path",
            args: vec![HostArg::Str(path.to_owned())],
        },
        SftpPane::Remote => ShellAction::HostUiCall {
            method: "open_sftp_crumb",
            args: vec![HostArg::Int(index as i64)],
        },
    }
}

/// `retry_local_pane([])`.
pub fn retry_local_action() -> ShellAction {
    ShellAction::HostUiCall {
        method: "retry_local_pane",
        args: Vec::new(),
    }
}

/// Upload the selected local entries to the current remote directory:
/// `upload_local_selection_to_remote(["ask"])`.
pub fn upload_selected_action() -> ShellAction {
    ShellAction::HostUiCall {
        method: "upload_local_selection_to_remote",
        args: vec![HostArg::Str("ask".to_owned())],
    }
}

/// Download the selected remote entries into `local_dir`:
/// `download_sftp_selection_to([local_dir, "ask"])`.
pub fn download_selected_action(local_dir: &str) -> ShellAction {
    ShellAction::HostUiCall {
        method: "download_sftp_selection_to",
        args: vec![
            HostArg::Str(local_dir.to_owned()),
            HostArg::Str("ask".to_owned()),
        ],
    }
}

/// OS files dropped on the remote pane: `drop_on_remote(["external", index,
/// [paths], false, false])`. The Host uploads the local paths into the
/// directory at `index` when it is a real directory row, otherwise into the
/// current remote directory (`index = -1` is the pane's blank area).
pub fn drop_external_on_remote_action(index: i32, paths: Vec<String>) -> ShellAction {
    ShellAction::HostUiCall {
        method: "drop_on_remote",
        args: vec![
            HostArg::Str("external".to_owned()),
            HostArg::Int(i64::from(index)),
            HostArg::StrList(paths),
            HostArg::Bool(false),
            HostArg::Bool(false),
        ],
    }
}

/// Host `sftp_menu_action([action, local_scope])`: the menu-only runtime
/// actions (`copy`, `move-selection`, `paste-into-remote`,
/// `paste-into-local`). Dialog-opening entries (rename / delete / chmod /
/// properties) keep their dedicated Host calls above.
pub fn sftp_menu_action(action: &str, local_scope: bool) -> ShellAction {
    ShellAction::HostUiCall {
        method: "sftp_menu_action",
        args: vec![HostArg::Str(action.to_owned()), HostArg::Bool(local_scope)],
    }
}

/// `set_status_kind([kind, message, param, ""])`: real Host status feedback
/// after the Shell copied projected path text to the OS clipboard.
pub fn set_status_kind_action(kind: &str, message: &str, param: &str) -> ShellAction {
    ShellAction::HostUiCall {
        method: "set_status_kind",
        args: vec![
            HostArg::Str(kind.to_owned()),
            HostArg::Str(message.to_owned()),
            HostArg::Str(param.to_owned()),
            HostArg::Str(String::new()),
        ],
    }
}

/// `open_sftp_properties([])`.
pub fn open_properties_action() -> ShellAction {
    ShellAction::HostUiCall {
        method: "open_sftp_properties",
        args: Vec::new(),
    }
}

/// `close_sftp_properties([])`.
pub fn close_properties_action() -> ShellAction {
    ShellAction::HostUiCall {
        method: "close_sftp_properties",
        args: Vec::new(),
    }
}

/// `open_sftp_chmod_dialog([])`.
pub fn open_chmod_action() -> ShellAction {
    ShellAction::HostUiCall {
        method: "open_sftp_chmod_dialog",
        args: Vec::new(),
    }
}

/// `cancel_sftp_chmod_dialog([])`.
pub fn cancel_chmod_action() -> ShellAction {
    ShellAction::HostUiCall {
        method: "cancel_sftp_chmod_dialog",
        args: Vec::new(),
    }
}

// ---- Phase 16: remote mutation / remote edit actions ----------------------
//
// `create_sftp_directory`, `rename_sftp_path` and `start_sftp_remote_edit` are
// dispatched by the Host's four-field operation group: the bridge first calls
// `runtime.set_sftp_operation_inputs(local_path, remote_target,
// secondary_target, permissions)` and then the operation itself
// (`runtime_dispatch.rs:1231-1256`). The argument order below is therefore
// exactly `[local_path, remote_target, secondary_target, permissions]`.

/// `create_sftp_directory([local_path, remote_dir, folder_name, ""])`.
///
/// The Host creates `sftp_secondary_target_path(folder_name)` inside the
/// current remote directory (`sftp_path`) when the name is relative, or uses
/// an absolute path verbatim. `remote_target` is set to the current remote
/// directory (the Host mkdir ignores it, but the field stays meaningful).
pub fn create_directory_action(
    local_path: &str,
    remote_dir: &str,
    folder_name: &str,
) -> ShellAction {
    ShellAction::HostUiCall {
        method: "create_sftp_directory",
        args: vec![
            HostArg::Str(local_path.to_owned()),
            HostArg::Str(remote_dir.to_owned()),
            HostArg::Str(folder_name.to_owned()),
            HostArg::Str(String::new()),
        ],
    }
}

/// `rename_sftp_path([local_path, selected_path, new_name, ""])`.
///
/// `sftp_remote_target` is the from-path (`sftp_download_target`) and
/// `sftp_secondary_target` is the new name/path (`sftp_secondary_target_path`).
pub fn rename_selected_action(
    local_path: &str,
    selected_path: &str,
    new_name: &str,
) -> ShellAction {
    ShellAction::HostUiCall {
        method: "rename_sftp_path",
        args: vec![
            HostArg::Str(local_path.to_owned()),
            HostArg::Str(selected_path.to_owned()),
            HostArg::Str(new_name.to_owned()),
            HostArg::Str(String::new()),
        ],
    }
}

/// Confirmed delete action.
///
/// * one selected regular file -> `delete_sftp_selected([])` (the Host deletes
///   `selected_sftp_entry()`);
/// * a multi-selection or a directory -> `delete_sftp_selection([])` (the
///   Host's recursive batch delete, reached through `dialog_dispatch`; this
///   is what removes directories recursively and is also what the Host's
///   "Delete Selected" multi-action calls).
pub fn delete_selection_action(selected_count: i32, selection_single_file: bool) -> ShellAction {
    let method = if selected_count <= 1 && selection_single_file {
        "delete_sftp_selected"
    } else {
        "delete_sftp_selection"
    };
    ShellAction::HostUiCall {
        method,
        args: Vec::new(),
    }
}

/// `start_sftp_remote_edit([local_path, remote_path, "", ""])`.
///
/// The Host downloads `sftp_remote_target` (`sftp_download_target`) into its
/// remote-edit temp directory; `remote_path` is the selected remote file.
pub fn start_remote_edit_action(local_path: &str, remote_path: &str) -> ShellAction {
    ShellAction::HostUiCall {
        method: "start_sftp_remote_edit",
        args: vec![
            HostArg::Str(local_path.to_owned()),
            HostArg::Str(remote_path.to_owned()),
            HostArg::Str(String::new()),
            HostArg::Str(String::new()),
        ],
    }
}

/// `save_sftp_remote_edit([])`: upload the edited local temp file back to the
/// session's remote path and refresh the listing (Host owns the status text).
pub fn save_remote_edit_action() -> ShellAction {
    ShellAction::HostUiCall {
        method: "save_sftp_remote_edit",
        args: Vec::new(),
    }
}

/// `cancel_sftp_remote_edit([])`: close remote edit and remove its local temp
/// file (Host owns the status text).
pub fn cancel_remote_edit_action() -> ShellAction {
    ShellAction::HostUiCall {
        method: "cancel_sftp_remote_edit",
        args: Vec::new(),
    }
}

/// Which local SFTP prompt is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SftpPromptKind {
    NewFolder,
    Rename,
}

impl SftpPromptKind {
    /// Dialog title (shared i18n catalog).
    pub fn title(self) -> &'static str {
        match self {
            SftpPromptKind::NewFolder => "New Folder",
            SftpPromptKind::Rename => "Rename",
        }
    }

    /// Field label (shared i18n catalog).
    pub fn field_label(self) -> &'static str {
        match self {
            SftpPromptKind::NewFolder => "Folder name",
            SftpPromptKind::Rename => "New name",
        }
    }

    /// Primary button label (shared i18n catalog).
    pub fn primary_label(self) -> &'static str {
        match self {
            SftpPromptKind::NewFolder => "Create Folder",
            SftpPromptKind::Rename => "Rename",
        }
    }

    /// Placeholder shown in the empty input.
    pub fn placeholder(self) -> &'static str {
        match self {
            SftpPromptKind::NewFolder => "Folder name",
            SftpPromptKind::Rename => "New name",
        }
    }

    /// Hint under the input (shared i18n catalog).
    pub fn hint(self) -> &'static str {
        match self {
            SftpPromptKind::NewFolder => {
                "Relative names are created inside the current remote directory."
            }
            SftpPromptKind::Rename => "Relative names stay inside the current remote directory.",
        }
    }

    /// Empty-name validation message (shared i18n catalog).
    pub fn empty_error(self) -> &'static str {
        match self {
            SftpPromptKind::NewFolder => "New SFTP folder name must not be empty.",
            SftpPromptKind::Rename => "New SFTP name must not be empty.",
        }
    }
}

/// Validate and normalize a new-folder / rename prompt value. The Host trims
/// too; the UI rejects an empty (or whitespace-only) value locally so no
/// pointless Host call is sent. Returns the trimmed value to send.
pub fn validate_prompt_value(kind: SftpPromptKind, raw: &str) -> Result<String, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(kind.empty_error());
    }
    Ok(trimmed.to_owned())
}

// ---------------------------------------------------------------------------
// Inline remote rename / new-folder placeholder (dock only)
// ---------------------------------------------------------------------------

/// Which inline edit the SFTP dock's remote pane is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SftpInlineKind {
    /// Rename an existing remote row (`rename_sftp_path`).
    Rename,
    /// Create a new remote folder from a local placeholder row
    /// (`create_sftp_directory`).
    NewFolder,
}

/// Local validation failure of an inline SFTP name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SftpInlineNameProblem {
    Empty,
    Reserved,
    Slash,
    Control,
}

impl SftpInlineNameProblem {
    /// Localized message shown as the field tooltip / accessible description.
    #[must_use]
    pub fn message(self) -> &'static str {
        match self {
            SftpInlineNameProblem::Empty => sftp_tr("Name cannot be empty."),
            SftpInlineNameProblem::Reserved => sftp_tr("Name cannot be . or .."),
            SftpInlineNameProblem::Slash => sftp_tr("Name cannot contain `/`."),
            SftpInlineNameProblem::Control => sftp_tr("Name cannot contain control characters."),
        }
    }
}

/// Validate an inline remote name as a single path segment: trimmed, non-empty,
/// not `.`/`..`, no `/` and no control characters. Returns the trimmed name the
/// Host call would send. The Host/SFTP server remains the final authority
/// (permissions, collisions, server-specific rules) and its rejection is shown
/// in the same red field without leaving the editor.
pub fn validate_sftp_inline_name(raw: &str) -> Result<String, SftpInlineNameProblem> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(SftpInlineNameProblem::Empty);
    }
    if trimmed == "." || trimmed == ".." {
        return Err(SftpInlineNameProblem::Reserved);
    }
    if trimmed.contains('/') {
        return Err(SftpInlineNameProblem::Slash);
    }
    if trimmed.chars().any(char::is_control) {
        return Err(SftpInlineNameProblem::Control);
    }
    Ok(trimmed.to_owned())
}

/// Localized message for a Host `create_sftp_directory` / `rename_sftp_path`
/// rejection (the text after the worker's `method: ` prefix). Known server
/// sentences map to concise local copy; anything else keeps the raw detail.
#[must_use]
pub fn sftp_inline_host_error(detail: &str) -> String {
    let detail = detail.trim();
    if detail.is_empty() {
        return sftp_tr("SFTP operation failed. Try again.").to_owned();
    }
    let lower = detail.to_ascii_lowercase();
    if lower.contains("already exists")
        || lower.contains("already exist")
        || lower.contains("file exists")
        || lower.contains("already in use")
    {
        return sftp_tr("That name is already in use.").to_owned();
    }
    if lower.contains("permission denied") || lower.contains("access denied") {
        return sftp_tr("Permission denied.").to_owned();
    }
    if lower.contains("no such file")
        || lower.contains("not found")
        || lower.contains("does not exist")
    {
        return sftp_tr("This item no longer exists.").to_owned();
    }
    if lower.contains("must not be empty") || lower.contains("cannot be empty") {
        return sftp_tr("Name cannot be empty.").to_owned();
    }
    sftp_fmt("SFTP operation failed: {0}", &[detail])
}

/// Join a remote directory and a single segment for placeholder matching.
#[must_use]
pub fn remote_join(dir: &str, name: &str) -> String {
    let dir = dir.trim_end_matches('/');
    if dir.is_empty() {
        format!("/{name}")
    } else {
        format!("{dir}/{name}")
    }
}

/// Parent directory of a remote path (`"/"` for top-level entries).
#[must_use]
pub fn remote_parent(path: &str) -> &str {
    match path.rsplit_once('/') {
        Some(("", _)) => "/",
        Some((parent, _)) => parent,
        None => "",
    }
}

/// Inline rename / new-folder draft for the SFTP dock's remote pane.
/// View-local: the Host listing is never patched optimistically. A new folder
/// is a local placeholder row until the user confirms a valid name; only then
/// is `create_sftp_directory` sent, and the Host projection replaces it.
#[derive(Debug, Clone)]
pub struct SftpInlineEdit {
    pub kind: SftpInlineKind,
    /// Original row name (Rename); empty for NewFolder.
    pub original: String,
    /// Remote directory the operation applies to (current remote dir at start).
    pub remote_dir: String,
    /// Full remote path of the existing row (Rename); empty for NewFolder.
    pub target_path: String,
    /// Current draft text.
    pub text: String,
    /// Caret / selection over `text` (char indices).
    pub caret: Caret,
    /// Localized local-validation or Host error (red + tooltip); `Some` blocks
    /// commit and keeps the editor open.
    pub error: Option<String>,
    /// Host call in flight; the draft stays visible until the Host answers.
    pub pending: bool,
    status_baseline: String,
    sent_at: Instant,
}

/// What Enter / Tab / blur should do with the SFTP inline draft.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SftpInlineCommit {
    Invalid(String),
    Unchanged,
    Submit {
        kind: SftpInlineKind,
        name: String,
        target_path: String,
        remote_dir: String,
    },
}

/// The Host's answer to a pending inline SFTP edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SftpInlineAnswer {
    Pending,
    Done,
    Rejected(String),
}

impl SftpInlineEdit {
    /// Start renaming an existing remote row. The whole current name is
    /// selected so typing replaces it.
    #[must_use]
    pub fn start_rename(name: &str, target_path: &str, remote_dir: &str) -> Self {
        let name = if name.trim().is_empty() {
            target_path
                .rsplit('/')
                .next()
                .unwrap_or(target_path)
                .to_owned()
        } else {
            name.to_owned()
        };
        let len = text_edit::char_len(&name);
        Self {
            kind: SftpInlineKind::Rename,
            original: name.clone(),
            remote_dir: remote_dir.to_owned(),
            target_path: target_path.to_owned(),
            text: name,
            caret: Caret {
                pos: len,
                anchor: 0,
            },
            error: None,
            pending: false,
            status_baseline: String::new(),
            sent_at: Instant::now(),
        }
    }

    /// Start a new-folder placeholder row with `default_name` selected.
    #[must_use]
    pub fn start_new_folder(default_name: &str, remote_dir: &str) -> Self {
        let len = text_edit::char_len(default_name);
        Self {
            kind: SftpInlineKind::NewFolder,
            original: String::new(),
            remote_dir: remote_dir.to_owned(),
            target_path: String::new(),
            text: default_name.to_owned(),
            caret: Caret {
                pos: len,
                anchor: 0,
            },
            error: None,
            pending: false,
            status_baseline: String::new(),
            sent_at: Instant::now(),
        }
    }

    /// Recompute the local error from the current draft (after every edit).
    pub fn revalidate(&mut self) {
        self.error = validate_sftp_inline_name(&self.text)
            .err()
            .map(|problem| problem.message().to_owned());
    }

    /// Validate the draft for Enter / Tab / blur.
    pub fn decide_commit(&mut self) -> SftpInlineCommit {
        match validate_sftp_inline_name(&self.text) {
            Err(problem) => {
                let message = problem.message().to_owned();
                self.error = Some(message.clone());
                SftpInlineCommit::Invalid(message)
            }
            Ok(name) => {
                self.error = None;
                if self.kind == SftpInlineKind::Rename && name == self.original.trim() {
                    SftpInlineCommit::Unchanged
                } else {
                    SftpInlineCommit::Submit {
                        kind: self.kind,
                        name,
                        target_path: self.target_path.clone(),
                        remote_dir: self.remote_dir.clone(),
                    }
                }
            }
        }
    }

    /// Remember the Host call was dispatched (the editor stays open).
    pub fn begin_host_commit(&mut self, status_text: &str, now: Instant) {
        self.pending = true;
        // A previous rejection may still be the current status text; never let
        // an identical repeated error look like "no answer" on a retry.
        self.status_baseline = if status_text.starts_with("rename_sftp_path:")
            || status_text.starts_with("create_sftp_directory:")
        {
            String::new()
        } else {
            status_text.to_owned()
        };
        self.sent_at = now;
    }

    /// Whether the authoritative listing already reflects this edit (used as a
    /// fallback when the Host status sentence was overwritten by a concurrent
    /// projection).
    fn listing_confirms(&self, sftp: &SftpView) -> bool {
        let name = self.text.trim();
        if name.is_empty() {
            return false;
        }
        match self.kind {
            SftpInlineKind::NewFolder => {
                let expected = remote_join(&self.remote_dir, name);
                sftp.rows
                    .iter()
                    .any(|row| !row.is_parent && row.path_text == expected)
            }
            SftpInlineKind::Rename => {
                let old_gone = !sftp
                    .rows
                    .iter()
                    .any(|row| !row.is_parent && row.path_text == self.target_path);
                let parent = remote_parent(&self.target_path);
                let new_present = sftp.rows.iter().any(|row| {
                    !row.is_parent && row.name == name && remote_parent(&row.path_text) == parent
                });
                old_gone && new_present
            }
        }
    }

    /// Resolve a pending Host commit against the fresh projection + status.
    /// Success is the Host's `sftp-renamed` / `sftp-mkdir-created` status text
    /// (or the listing confirming it); a worker `rename_sftp_path: …` /
    /// `create_sftp_directory: …` error keeps the draft open with the error.
    pub fn resolve_host_answer(
        &mut self,
        status_text: &str,
        sftp: &SftpView,
        now: Instant,
    ) -> SftpInlineAnswer {
        if !self.pending {
            return SftpInlineAnswer::Pending;
        }
        if status_text != self.status_baseline {
            let error_detail = status_text
                .strip_prefix("rename_sftp_path:")
                .or_else(|| status_text.strip_prefix("create_sftp_directory:"))
                .map(str::trim);
            if let Some(detail) = error_detail {
                let message = sftp_inline_host_error(detail);
                self.pending = false;
                self.error = Some(message.clone());
                return SftpInlineAnswer::Rejected(message);
            }
            let success = match self.kind {
                SftpInlineKind::Rename => status_text.starts_with("Renamed `"),
                SftpInlineKind::NewFolder => status_text.starts_with("Created remote directory `"),
            };
            if success {
                self.pending = false;
                self.error = None;
                return SftpInlineAnswer::Done;
            }
        }
        if self.listing_confirms(sftp) {
            self.pending = false;
            self.error = None;
            return SftpInlineAnswer::Done;
        }
        if now.saturating_duration_since(self.sent_at) >= SFTP_PENDING_TIMEOUT {
            self.pending = false;
            let message = sftp_tr("SFTP operation timed out. Try again.").to_owned();
            self.error = Some(message.clone());
            return SftpInlineAnswer::Rejected(message);
        }
        SftpInlineAnswer::Pending
    }
}

/// The single remote row an inline rename targets: the Host-selected row when
/// exactly one entry is selected. Returns `(name, full_remote_path)`.
#[must_use]
pub fn sftp_inline_rename_target(sftp: &SftpView) -> Option<(String, String)> {
    if sftp.selected_count != 1 {
        return None;
    }
    let path = sftp.selected_path_text.trim();
    if path.is_empty() {
        return None;
    }
    let row = sftp
        .rows
        .iter()
        .find(|row| !row.is_parent && row.path_text == path)
        .or_else(|| {
            usize::try_from(sftp.selected_index)
                .ok()
                .and_then(|index| sftp.rows.get(index))
                .filter(|row| !row.is_parent)
        });
    let name = if !sftp.selected_name_text.trim().is_empty() {
        sftp.selected_name_text.trim().to_owned()
    } else if let Some(row) = row {
        if !row.name.trim().is_empty() {
            row.name.trim().to_owned()
        } else {
            path.rsplit('/').next().unwrap_or(path).to_owned()
        }
    } else {
        path.rsplit('/').next().unwrap_or(path).to_owned()
    };
    Some((name, path.to_owned()))
}

/// Confirm/cancel verdict of one key for a local SFTP dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalDialogKeyIntent {
    Close,
    Submit,
}

/// Pure key policy for the local SFTP dialogs:
/// * new-folder / rename prompt: Enter submits, Escape closes;
/// * destructive delete confirmation: **None** for every key — Enter, Space,
///   Tab, Escape and printable keys never confirm (or dismiss) it; only the
///   explicit Cancel / red Delete mouse buttons act.
pub fn local_dialog_confirm_key(
    dialog: &SftpLocalDialog,
    key: &str,
) -> Option<LocalDialogKeyIntent> {
    match dialog {
        SftpLocalDialog::Prompt { .. } => match key {
            "escape" | "esc" => Some(LocalDialogKeyIntent::Close),
            "enter" | "return" => Some(LocalDialogKeyIntent::Submit),
            _ => None,
        },
        SftpLocalDialog::DeleteConfirm { .. } | SftpLocalDialog::None => None,
    }
}

/// Whether the Host's current remote selection still equals the selection the
/// delete confirmation was opened for (count + selection key). A background
/// refresh that changed the selection makes the confirm refuse locally so it
/// can never delete entries the dialog did not show.
pub fn delete_selection_still_matches(
    expected_selection_key: &str,
    expected_count: i32,
    sftp: &SftpView,
) -> bool {
    expected_count > 0
        && sftp.selected_count == expected_count
        && sftp.selection_key_text == expected_selection_key
}

/// What the SFTP panel renders for the remote-edit state (Host projection).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RemoteEditState {
    /// No remote edit session and no remote-edit download in flight.
    Hidden,
    /// The Host is downloading the remote file into the local temp path:
    /// `sftp_remote_edit_loading_text` names the file.
    Loading(String),
    /// A remote edit session is active (`sftp_remote_edit_active`).
    Active {
        remote_path: String,
        local_path: String,
    },
}

/// Map the Host remote-edit projection fields into the bar state.
///
/// `sftp_remote_edit_loading` is also true during an ordinary listing refresh;
/// only a non-empty `loading_text` (the Host fills it solely while a remote
/// edit download is pending) switches the bar to `Loading`.
pub fn remote_edit_state(sftp: &SftpView) -> RemoteEditState {
    if sftp.remote_edit_active {
        return RemoteEditState::Active {
            remote_path: sftp.remote_edit_remote_path_text.trim().to_owned(),
            local_path: sftp.remote_edit_local_path_text.trim().to_owned(),
        };
    }
    let loading_name = sftp.remote_edit_loading_text.trim();
    if sftp.remote_edit_loading && !loading_name.is_empty() {
        return RemoteEditState::Loading(fill_template(sftp_tr("Loading {0}…"), &[loading_name]));
    }
    RemoteEditState::Hidden
}

/// The four Ask-policy conflict resolution choices (`resolve_sftp_conflict`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictChoice {
    Skip,
    Rename,
    Overwrite,
}

impl ConflictChoice {
    /// Policy ids accepted by `overwrite_policy_from_id` in the Host.
    pub fn policy_id(self) -> &'static str {
        match self {
            ConflictChoice::Skip => "skip",
            ConflictChoice::Rename => "rename",
            ConflictChoice::Overwrite => "overwrite",
        }
    }

    /// Shared i18n catalog label.
    pub fn label(self) -> &'static str {
        match self {
            ConflictChoice::Skip => "Skip",
            ConflictChoice::Rename => "Rename",
            ConflictChoice::Overwrite => "Overwrite",
        }
    }
}

/// `resolve_sftp_conflict([policy_id])`.
pub fn resolve_conflict_action(choice: ConflictChoice) -> ShellAction {
    ShellAction::HostUiCall {
        method: "resolve_sftp_conflict",
        args: vec![HostArg::Str(choice.policy_id().to_owned())],
    }
}

/// `cancel_sftp_conflict([])` (dismiss; conflicting paths stay skipped).
pub fn cancel_conflict_action() -> ShellAction {
    ShellAction::HostUiCall {
        method: "cancel_sftp_conflict",
        args: Vec::new(),
    }
}

// ---------------------------------------------------------------------------
// Enablement gates: derived strictly from the Host projection
// ---------------------------------------------------------------------------

/// Enablement + localized reason key for one toolbar action.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ActionGate {
    pub enabled: bool,
    /// English key resolved through `sftp_tr` (catalog or local Chinese copy).
    pub hint: &'static str,
}

/// Enablement of the SFTP toolbar actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SftpActionGates {
    pub upload: ActionGate,
    pub download: ActionGate,
    pub properties: ActionGate,
    pub chmod: ActionGate,
    /// New folder (mkdir) is available whenever the SFTP lifecycle is ready.
    pub new_folder: ActionGate,
    /// Rename needs exactly one selected remote entry.
    pub rename: ActionGate,
    /// Delete needs at least one selected remote entry (the confirm dialog is
    /// still required before any Host call).
    pub delete: ActionGate,
    /// Remote edit needs exactly one selected regular remote file and no
    /// active/loading remote edit session.
    pub remote_edit: ActionGate,
}

/// Derive the toolbar enablement from real Host fields only:
/// `sftp_available`, `local_selected_count`, `sftp_selected_count`,
/// `local_path_text`, `local_error_text`.
pub fn action_gates(sftp: &SftpView) -> SftpActionGates {
    let local_ok = sftp.local.is_usable();
    let show_local = sftp.shows_local_directory();
    let remote_sel = sftp.selected_count;
    let local_sel = sftp.local.selected_count;
    let gate = |enabled: bool, hint: &'static str| ActionGate { enabled, hint };

    let upload = if !sftp.available {
        gate(false, "Connect SFTP before uploading.")
    } else if !show_local {
        gate(
            false,
            "Local directory is hidden. Show it in Settings to upload local files.",
        )
    } else if !local_ok {
        gate(false, "Local directory is unavailable for uploads.")
    } else if local_sel <= 0 {
        gate(false, "Select local entries before uploading.")
    } else {
        gate(
            true,
            "Upload the selected local entries to the current remote directory.",
        )
    };

    let download = if !sftp.available {
        gate(false, "Connect SFTP before downloading.")
    } else if remote_sel <= 0 {
        gate(false, "Select remote entries before downloading.")
    } else if show_local && !local_ok {
        gate(false, "Local directory is unavailable for downloads.")
    } else if !show_local {
        gate(
            true,
            "Download the selected remote entries to the default download directory.",
        )
    } else {
        gate(
            true,
            "Download the selected remote entries to the current local directory.",
        )
    };

    let properties = if !sftp.available {
        gate(false, "Connect SFTP before opening properties.")
    } else if remote_sel != 1 {
        gate(false, "Select an SFTP entry before opening its properties.")
    } else {
        gate(true, "View the selected remote entry's properties.")
    };

    let chmod = if !sftp.available {
        gate(false, "Connect SFTP before changing permissions.")
    } else if remote_sel <= 0 {
        gate(false, "Select an SFTP entry before changing permissions.")
    } else {
        gate(true, "Change permissions of the selected remote entries.")
    };

    let new_folder = if !sftp.available {
        gate(false, "Connect SFTP before creating folders.")
    } else {
        gate(true, "Create a folder in the current remote directory.")
    };

    let rename = if !sftp.available {
        gate(false, "Connect SFTP before renaming.")
    } else if remote_sel != 1 {
        gate(false, "Select an SFTP entry before renaming it.")
    } else {
        gate(true, "Rename the selected remote entry.")
    };

    let delete = if !sftp.available {
        gate(false, "Connect SFTP before deleting.")
    } else if remote_sel <= 0 {
        gate(false, "Select remote entries before deleting.")
    } else {
        gate(
            true,
            "Delete the selected remote entries (asks for confirmation).",
        )
    };

    let remote_edit = if !sftp.available {
        gate(false, "Connect SFTP before starting remote edit.")
    } else if sftp.remote_edit_active {
        gate(
            false,
            "Remote edit is already active. Save or cancel it first.",
        )
    } else if sftp.remote_edit_loading {
        gate(false, "Remote edit is loading the remote file.")
    } else if remote_sel != 1 || !sftp.selection_single_file {
        gate(false, "Select an SFTP file before starting remote edit.")
    } else {
        gate(true, "Edit the selected remote file in a local temp copy.")
    };

    SftpActionGates {
        upload,
        download,
        properties,
        chmod,
        new_folder,
        rename,
        delete,
        remote_edit,
    }
}

/// One-line localized footer hint: names the real selection counts, or the
/// exact reason the relevant action is disabled. Never claims an action is
/// possible without Host selection/availability.
pub fn footer_hint(sftp: &SftpView, gates: &SftpActionGates) -> String {
    let listing_error = sftp.listing_error_text.trim();
    if !listing_error.is_empty() {
        return format!("{}{}", sftp_tr("SFTP listing error: "), listing_error);
    }
    if !sftp.available {
        return if sftp.shows_local_directory() {
            sftp_tr(
                "SFTP is not ready. Local files are still available, but uploads are unavailable.",
            )
            .to_owned()
        } else {
            sftp_tr(gates.download.hint).to_owned()
        };
    }
    let show_local = sftp.shows_local_directory();
    let local_sel = if show_local {
        sftp.local.selected_count.max(0)
    } else {
        0
    };
    let remote_sel = sftp.selected_count.max(0);
    let local_text = local_sel.to_string();
    let remote_text = remote_sel.to_string();
    match (local_sel > 0, remote_sel > 0) {
        (false, false) => {
            if show_local {
                sftp_tr("Select local entries to upload, or remote entries to download.").to_owned()
            } else {
                sftp_tr("Select remote entries to download.").to_owned()
            }
        }
        (true, false) => {
            if gates.upload.enabled {
                sftp_fmt(
                    "Selected {0} local entries; ready to upload to the current remote directory.",
                    &[local_text.as_str()],
                )
            } else {
                sftp_tr(gates.upload.hint).to_owned()
            }
        }
        (false, true) => {
            if gates.download.enabled {
                if show_local {
                    sftp_fmt(
                        "Selected {0} remote entries; ready to download to the current local directory.",
                        &[remote_text.as_str()],
                    )
                } else {
                    sftp_fmt(
                        "Selected {0} remote entries; ready to download to the default download directory.",
                        &[remote_text.as_str()],
                    )
                }
            } else {
                sftp_tr(gates.download.hint).to_owned()
            }
        }
        (true, true) => {
            if gates.download.enabled {
                sftp_fmt(
                    "Selected {0} local and {1} remote entries; upload or download them.",
                    &[local_text.as_str(), remote_text.as_str()],
                )
            } else {
                sftp_fmt(
                    "Selected {0} local and {1} remote entries; {2}",
                    &[
                        local_text.as_str(),
                        remote_text.as_str(),
                        sftp_tr(gates.download.hint),
                    ],
                )
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Chmod dialog helpers (local draft + Host apply)
// ---------------------------------------------------------------------------

/// Keep only octal digits `0..=7`, dropping an optional `0o` prefix and
/// capping at three characters (the Host's `sanitize_octal_text` rules).
pub fn sanitize_octal_input(text: &str) -> String {
    let trimmed = text.trim();
    let octal = trimmed
        .strip_prefix("0o")
        .or_else(|| trimmed.strip_prefix("0O"))
        .unwrap_or(trimmed);
    octal
        .chars()
        .filter(|ch| matches!(ch, '0'..='7'))
        .take(3)
        .collect()
}

/// Parse exactly three octal digits (`755` / `0o755`) into a mode value.
pub fn parse_three_octal(text: &str) -> Option<u16> {
    let trimmed = text.trim();
    let octal = trimmed
        .strip_prefix("0o")
        .or_else(|| trimmed.strip_prefix("0O"))
        .unwrap_or(trimmed);
    if octal.len() != 3 || !octal.chars().all(|ch| matches!(ch, '0'..='7')) {
        return None;
    }
    u16::from_str_radix(octal, 8).ok()
}

/// Symbolic permission preview for a mode draft (`755` -> `rwxr-xr-x`);
/// invalid drafts render `---------`.
pub fn mode_symbolic(text: &str) -> String {
    let Some(mode) = parse_three_octal(text) else {
        return "---------".to_owned();
    };
    let mut out = String::with_capacity(9);
    for shift in [6u16, 3, 0] {
        let digit = (mode >> shift) & 0o7;
        out.push(if digit & 4 != 0 { 'r' } else { '-' });
        out.push(if digit & 2 != 0 { 'w' } else { '-' });
        out.push(if digit & 1 != 0 { 'x' } else { '-' });
    }
    out
}

/// `update_sftp_chmod_mode([mode])`: the Host validates the octal draft and
/// projects `sftp_chmod_mode_text` / `sftp_chmod_error_text`. This method is
/// reached through `runtime_dispatch`'s `dialog_dispatch` fallback.
pub fn update_chmod_mode_action(mode: &str) -> ShellAction {
    ShellAction::HostUiCall {
        method: "update_sftp_chmod_mode",
        args: vec![HostArg::Str(mode.to_owned())],
    }
}

/// How the chmod dialog's Apply should be routed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChmodApplyPlan {
    /// The draft already equals the Host's projected mode text: one
    /// `apply_sftp_chmod_dialog` call applies it (single or multi-selection;
    /// the Host dialog owns validation and errors).
    HostApply,
    /// The draft differs from the Host's current mode (typing may have raced
    /// the projected echo): synchronize the mode with
    /// `update_sftp_chmod_mode([mode])` first, then apply through
    /// `apply_sftp_chmod_dialog`. Both single and multi-selection work: the
    /// Host's dialog apply handles `chmod_sftp_selected` / `chmod_sftp_selection`.
    SyncThenApply {
        mode: String,
    },
    InvalidMode,
    NoSelection,
}

/// Decide what Apply does from the local draft, the Host mode text and the
/// Host's remote selection size.
pub fn chmod_apply_plan(draft: &str, host_mode: &str, selected_count: i32) -> ChmodApplyPlan {
    if selected_count <= 0 {
        return ChmodApplyPlan::NoSelection;
    }
    let Some(_) = parse_three_octal(draft) else {
        return ChmodApplyPlan::InvalidMode;
    };
    let draft_norm = sanitize_octal_input(draft);
    let host_norm = sanitize_octal_input(host_mode);
    if draft_norm == host_norm {
        return ChmodApplyPlan::HostApply;
    }
    ChmodApplyPlan::SyncThenApply { mode: draft_norm }
}

/// Host calls (in order) for a chmod Apply plan. Every action is a
/// `HostUiCall`; the Host's projection decides success (dialog closes) or
/// failure (dialog stays open with the projected error).
pub fn chmod_apply_actions(plan: ChmodApplyPlan) -> Vec<ShellAction> {
    let call = |method: &'static str, args: Vec<HostArg>| ShellAction::HostUiCall { method, args };
    match plan {
        ChmodApplyPlan::HostApply => vec![call("apply_sftp_chmod_dialog", Vec::new())],
        ChmodApplyPlan::SyncThenApply { mode } => vec![
            call("update_sftp_chmod_mode", vec![HostArg::Str(mode)]),
            call("apply_sftp_chmod_dialog", Vec::new()),
        ],
        ChmodApplyPlan::InvalidMode | ChmodApplyPlan::NoSelection => Vec::new(),
    }
}

/// Localize the Host's chmod error strings where the catalogue knows them;
/// any other Host text passes through verbatim.
pub fn localize_chmod_error(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    match trimmed {
        "permissions must be a three-digit octal value such as 644 or 755" => {
            sftp_tr("Permissions must be three octal digits (0-7), for example 755.").to_owned()
        }
        "permissions must be valid octal digits (0-7)" => {
            sftp_tr("Permissions may only contain octal digits 0-7.").to_owned()
        }
        _ => {
            if let Some(rest) = trimmed.strip_prefix("Could not change permissions: ") {
                sftp_fmt("Could not change permissions: {0}", &[rest])
            } else {
                trimmed.to_owned()
            }
        }
    }
}

/// Localized target text for the chmod dialog: the Host sends either the
/// absolute path or `N selected item(s)` for a multi-selection.
pub fn chmod_target_text(path_text: &str) -> String {
    let trimmed = path_text.trim();
    if let Some(count) = trimmed
        .strip_suffix(" selected item(s)")
        .and_then(|count| count.trim().parse::<usize>().ok())
    {
        let count_text = count.to_string();
        return sftp_fmt("Selected {0} items", &[count_text.as_str()]);
    }
    trimmed.to_owned()
}

/// How long a conflict resolution / remote-edit save may stay in flight
/// before the local pending guard is released (the Host normally answers each
/// UI call with a projection or an error event well before this).
pub const SFTP_PENDING_TIMEOUT: Duration = Duration::from_secs(8);

/// Max characters accepted by the local new-folder / rename prompt.
pub const SFTP_PROMPT_MAX_CHARS: usize = 255;

/// Local (non-Host) SFTP dialog opened from the remote-operations toolbar.
/// The Host stays authoritative: these only collect input / confirmation and
/// close on submit; errors come from the Host status.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SftpLocalDialog {
    None,
    /// New folder / rename text prompt. `target_name` / `target_path` are the
    /// selected remote entry captured when a rename prompt opened (shown in
    /// the dialog); they are the `remote_target` of `rename_sftp_path`.
    Prompt {
        kind: SftpPromptKind,
        value: String,
        error: Option<&'static str>,
        target_name: String,
        target_path: String,
    },
    /// Destructive delete confirmation. Captures the exact selection that was
    /// shown when the dialog opened: the confirm is refused locally if the
    /// Host's selection changed meanwhile. `single_file` selects
    /// `delete_sftp_selected` (one file) vs `delete_sftp_selection` (multi /
    /// recursive directories).
    DeleteConfirm {
        expected_selection_key: String,
        expected_count: i32,
        single_file: bool,
        names_text: String,
        paths: Vec<String>,
        error: Option<&'static str>,
    },
}

impl Default for SftpLocalDialog {
    fn default() -> Self {
        Self::None
    }
}

impl SftpLocalDialog {
    /// Any local SFTP prompt/confirm is open.
    pub fn is_visible(&self) -> bool {
        !matches!(self, Self::None)
    }
}

// ---------------------------------------------------------------------------
// Stage F / task-10: keyboard focus chains of the SFTP sub-dialogs
//
// Every dialog renders a real Tab / Shift+Tab chain with a visible focus ring;
// Enter / Space only activate the focused stop. Destructive cards (conflict
// policy choice, delete confirmation) open on Cancel, so the default Enter /
// Space never overwrites or deletes: Tab must reach the destructive button.
// ---------------------------------------------------------------------------

/// Tab stops of the Host chmod dialog: the octal field is the default, then
/// Cancel and Apply (hidden from the chain while Apply is disabled).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SftpChmodFocus {
    #[default]
    Field,
    Cancel,
    Apply,
}

pub const SFTP_CHMOD_FOCUS_ORDER: [SftpChmodFocus; 3] = [
    SftpChmodFocus::Field,
    SftpChmodFocus::Cancel,
    SftpChmodFocus::Apply,
];

pub fn sftp_chmod_focus_step(
    current: SftpChmodFocus,
    forward: bool,
    apply_enabled: bool,
) -> SftpChmodFocus {
    let len = SFTP_CHMOD_FOCUS_ORDER.len();
    let mut index = SFTP_CHMOD_FOCUS_ORDER
        .iter()
        .position(|stop| *stop == current)
        .unwrap_or(0);
    for _ in 0..len {
        index = if forward {
            (index + 1) % len
        } else {
            (index + len - 1) % len
        };
        let candidate = SFTP_CHMOD_FOCUS_ORDER[index];
        if apply_enabled || candidate != SftpChmodFocus::Apply {
            return candidate;
        }
    }
    SftpChmodFocus::Field
}

/// Tab stops of the conflict dialog: safe default Cancel, then Skip, Rename and
/// the destructive Overwrite.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SftpConflictFocus {
    #[default]
    Cancel,
    Skip,
    Rename,
    Overwrite,
}

pub const SFTP_CONFLICT_FOCUS_ORDER: [SftpConflictFocus; 4] = [
    SftpConflictFocus::Cancel,
    SftpConflictFocus::Skip,
    SftpConflictFocus::Rename,
    SftpConflictFocus::Overwrite,
];

pub fn sftp_conflict_focus_step(current: SftpConflictFocus, forward: bool) -> SftpConflictFocus {
    let len = SFTP_CONFLICT_FOCUS_ORDER.len();
    let index = SFTP_CONFLICT_FOCUS_ORDER
        .iter()
        .position(|stop| *stop == current)
        .unwrap_or(0);
    SFTP_CONFLICT_FOCUS_ORDER[if forward {
        (index + 1) % len
    } else {
        (index + len - 1) % len
    }]
}

/// What Enter / Space does on the focused conflict stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SftpConflictActivation {
    Dismiss,
    Skip,
    Rename,
    Overwrite,
}

pub fn sftp_conflict_activation(focus: SftpConflictFocus) -> SftpConflictActivation {
    match focus {
        SftpConflictFocus::Cancel => SftpConflictActivation::Dismiss,
        SftpConflictFocus::Skip => SftpConflictActivation::Skip,
        SftpConflictFocus::Rename => SftpConflictActivation::Rename,
        SftpConflictFocus::Overwrite => SftpConflictActivation::Overwrite,
    }
}

/// Tab stops of the local SFTP New Folder / Rename prompt: the field
/// (default), Cancel and the primary button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SftpPromptFocus {
    #[default]
    Field,
    Cancel,
    Primary,
}

pub const SFTP_PROMPT_FOCUS_ORDER: [SftpPromptFocus; 3] = [
    SftpPromptFocus::Field,
    SftpPromptFocus::Cancel,
    SftpPromptFocus::Primary,
];

pub fn sftp_prompt_focus_step(current: SftpPromptFocus, forward: bool) -> SftpPromptFocus {
    let len = SFTP_PROMPT_FOCUS_ORDER.len();
    let index = SFTP_PROMPT_FOCUS_ORDER
        .iter()
        .position(|stop| *stop == current)
        .unwrap_or(0);
    SFTP_PROMPT_FOCUS_ORDER[if forward {
        (index + 1) % len
    } else {
        (index + len - 1) % len
    }]
}

/// What Enter / Space does on the focused local SFTP prompt stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SftpPromptActivation {
    Submit,
    Cancel,
}

pub fn sftp_prompt_activation(focus: SftpPromptFocus) -> SftpPromptActivation {
    match focus {
        SftpPromptFocus::Field | SftpPromptFocus::Primary => SftpPromptActivation::Submit,
        SftpPromptFocus::Cancel => SftpPromptActivation::Cancel,
    }
}

/// Focus inside the local destructive delete confirmation. Default Cancel: the
/// red Delete button only runs after an explicit Tab moved the ring onto it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SftpDeleteFocus {
    #[default]
    Cancel,
    Delete,
}

impl SftpDeleteFocus {
    pub fn other(self) -> Self {
        match self {
            SftpDeleteFocus::Cancel => SftpDeleteFocus::Delete,
            SftpDeleteFocus::Delete => SftpDeleteFocus::Cancel,
        }
    }
}

/// What Enter / Space does on the focused delete-confirmation button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SftpDeleteActivation {
    Cancel,
    Delete,
}

pub fn sftp_delete_activation(focus: SftpDeleteFocus) -> SftpDeleteActivation {
    match focus {
        SftpDeleteFocus::Cancel => SftpDeleteActivation::Cancel,
        SftpDeleteFocus::Delete => SftpDeleteActivation::Delete,
    }
}

/// Local editable state for the SFTP dock: focused pane, chmod draft, the
/// remote-operation prompt/confirm, and pending guards for Host round-trips.
/// Nothing here is Host state: the Host projection stays authoritative.
#[derive(Debug, Clone)]
pub struct SftpPanelState {
    /// Pane that receives arrow/Enter navigation while the SFTP dock is
    /// keyboard-focused.
    pub focused_pane: SftpPane,
    /// Local chmod draft (seeded from `sftp_chmod_mode_text` on open).
    pub chmod_draft: String,
    /// Caret + selection of the chmod draft (char indices).
    pub chmod_caret: Caret,
    /// Whether the draft has been seeded for the current dialog.
    pub chmod_seeded: bool,
    /// The Host `sftp_chmod_mode_text` value the draft was seeded from.
    pub chmod_host_mode: String,
    /// Local validation / routing message (Chinese); cleared on edits.
    pub chmod_error: Option<String>,
    /// Local new-folder / rename / delete-confirm dialog.
    pub local_dialog: SftpLocalDialog,
    /// Keyboard focus of the Host chmod dialog (field / Cancel / Apply).
    pub chmod_focus: SftpChmodFocus,
    /// Keyboard focus of the Host conflict dialog (Cancel default).
    pub conflict_focus: SftpConflictFocus,
    /// Keyboard focus of the local New Folder / Rename prompt.
    pub prompt_focus: SftpPromptFocus,
    /// Keyboard focus of the local delete confirmation (Cancel default).
    pub delete_focus: SftpDeleteFocus,
    /// `sftp_conflict_visible` on the previous sync (reset focus on a new open).
    conflict_focus_seen: bool,
    /// `sftp_properties_visible` on the previous sync.
    properties_focus_seen: bool,
    /// Caret + selection of the active New Folder / Rename prompt value
    /// (char indices into the `SftpLocalDialog::Prompt.value`).
    pub prompt_caret: Caret,
    /// A conflict resolve/cancel Host call is in flight (buttons disabled).
    pub conflict_pending: bool,
    conflict_pending_status: String,
    conflict_pending_key: String,
    conflict_pending_since: Option<Instant>,
    /// A remote-edit save Host call is in flight (Save/Cancel disabled).
    pub remote_edit_save_pending: bool,
    remote_edit_save_status: String,
    remote_edit_save_since: Option<Instant>,
    /// A `start_sftp_remote_edit` Host call is in flight (duplicate clicks
    /// ignored until the Host projects loading/active or answers with status).
    pub remote_edit_start_pending: bool,
    remote_edit_start_status: String,
    remote_edit_start_since: Option<Instant>,
    /// Right-click context menu of the SFTP dock (remote/local row or blank
    /// area), if open. Local pointer-only state; never Host-projected.
    pub row_menu: Option<SftpRowMenu>,
    /// Snapshot of the row menu that just closed, kept only for the
    /// `CLOSE_MS` opacity fade-out. `row_menu` is already `None`; the ghost is
    /// non-interactive and never receives input.
    pub row_menu_closing: Option<SftpRowMenu>,
    /// Monotonic id for each row-menu fade-out (fresh animation key and
    /// stale-timer guard).
    pub row_menu_close_serial: u64,
    /// Serial whose fade-out deadline is already armed by a detached timer.
    row_menu_fade_armed: u64,
    /// Local / remote file-table column widths, indexed by [`SftpPane::index`].
    /// Pure local view state (not Host-projected), kept until the window exits.
    pub column_widths: [SftpColumnWidths; 2],
    /// In-flight column-boundary drag; local, cleared on release or cancel.
    pub column_drag: Option<SftpColumnDrag>,
    /// Scroll handles of the file tables, keyed by render-scope prefix + side
    /// (`""` for the dock, `"split-<pane>-"` for an inline leaf). The outer
    /// x-scroll container tracks `<prefix><side>` (horizontal bar) and the
    /// inner y-scroll list tracks `<prefix>list-<side>` (vertical bar), so the
    /// dock and a split leaf keep independent offsets and scrollbars, and the
    /// two axes of one table never share an offset. Both overlays read the
    /// live offset / max offset / viewport from these tracked handles.
    pub table_scroll: RefCell<BTreeMap<String, ScrollHandle>>,
    /// In-flight scrollbar-thumb drag (horizontal or vertical); local.
    pub table_scroll_drag: Option<SftpScrollbarDrag>,
    /// Scrollbar key currently under the pointer (or being dragged), shared
    /// with the painted overlays so the thumb of that one bar brightens.
    pub hovered_scrollbar: Rc<RefCell<Option<String>>>,
    /// Inline remote rename / new-folder placeholder draft (SFTP dock only).
    /// View-local: the Host listing stays authoritative and the placeholder is
    /// never reported as a real row.
    pub inline_edit: Option<SftpInlineEdit>,
    /// Window-space bounds of the inline editor field, recorded by a paint
    /// probe; a capture-phase mouse-down outside it commits the draft.
    pub inline_edit_bounds: Rc<RefCell<Option<Bounds<gpui::Pixels>>>>,
    /// A Host rejection / timeout left the inline editor open: the next dock
    /// render re-seats SFTP keyboard ownership so typing corrects the draft.
    pub inline_edit_refocus: bool,
}

impl Default for SftpPanelState {
    fn default() -> Self {
        Self {
            focused_pane: SftpPane::Remote,
            chmod_draft: String::new(),
            chmod_caret: Caret::default(),
            chmod_seeded: false,
            chmod_host_mode: String::new(),
            chmod_error: None,
            local_dialog: SftpLocalDialog::None,
            chmod_focus: SftpChmodFocus::Field,
            conflict_focus: SftpConflictFocus::Cancel,
            prompt_focus: SftpPromptFocus::Field,
            delete_focus: SftpDeleteFocus::Cancel,
            conflict_focus_seen: false,
            properties_focus_seen: false,
            prompt_caret: Caret::default(),
            conflict_pending: false,
            conflict_pending_status: String::new(),
            conflict_pending_key: String::new(),
            conflict_pending_since: None,
            remote_edit_save_pending: false,
            remote_edit_save_status: String::new(),
            remote_edit_save_since: None,
            remote_edit_start_pending: false,
            remote_edit_start_status: String::new(),
            remote_edit_start_since: None,
            row_menu: None,
            row_menu_closing: None,
            row_menu_close_serial: 0,
            row_menu_fade_armed: 0,
            column_widths: [SftpColumnWidths::DEFAULT; 2],
            column_drag: None,
            table_scroll: RefCell::new(BTreeMap::new()),
            table_scroll_drag: None,
            hovered_scrollbar: Rc::new(RefCell::new(None)),
            inline_edit: None,
            inline_edit_bounds: Rc::new(RefCell::new(None)),
            inline_edit_refocus: false,
        }
    }
}

impl SftpPanelState {
    /// Column widths currently in effect for one pane.
    pub fn column_widths(&self, side: SftpPane) -> SftpColumnWidths {
        self.column_widths[side.index()]
    }

    /// Replace the column widths of one pane (the drag updates these live).
    pub fn set_column_widths(&mut self, side: SftpPane, widths: SftpColumnWidths) {
        self.column_widths[side.index()] = widths;
    }

    /// Tracked horizontal scroll handle of one table (dock or split leaf,
    /// local or remote), created on first use.
    pub fn table_scroll_handle(&self, scope_prefix: &str, side: SftpPane) -> ScrollHandle {
        let key = format!("{scope_prefix}{}", side.id());
        self.table_scroll
            .borrow_mut()
            .entry(key)
            .or_default()
            .clone()
    }

    /// Tracked vertical scroll handle of one table's row list (dock or split
    /// leaf, local or remote), created on first use. Kept in the same map as
    /// the horizontal handles but under a `list-` key so the two axes of one
    /// table stay independent.
    pub fn list_scroll_handle(&self, scope_prefix: &str, side: SftpPane) -> ScrollHandle {
        let key = format!("{scope_prefix}list-{}", side.id());
        self.table_scroll
            .borrow_mut()
            .entry(key)
            .or_default()
            .clone()
    }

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
    pub fn open_row_menu(&mut self, menu: SftpRowMenu) {
        self.close_row_menu();
        self.row_menu = Some(menu);
    }

    /// Serial of the fade-out ghost whose `CLOSE_MS` deadline should be
    /// armed, if any.
    #[must_use]
    pub fn row_menu_closing_serial(&self) -> Option<u64> {
        self.row_menu_closing
            .as_ref()
            .map(|_| self.row_menu_close_serial)
    }

    /// Drop the fade-out ghost (deadline reached, reduce_motion or close).
    pub fn clear_row_menu_closing(&mut self) {
        self.row_menu_closing = None;
    }

    /// Reset the conflict / properties focus when that dialog newly opens (a
    /// re-projection of the same visible dialog keeps whatever Tab set).
    pub fn sync_dialog_focus(&mut self, sftp: &SftpView) {
        if sftp.conflict.visible != self.conflict_focus_seen {
            self.conflict_focus_seen = sftp.conflict.visible;
            if sftp.conflict.visible {
                self.conflict_focus = SftpConflictFocus::Cancel;
            }
        }
        if sftp.properties.visible != self.properties_focus_seen {
            self.properties_focus_seen = sftp.properties.visible;
        }
    }

    /// Seed the local chmod draft when the Host dialog opens; clear on close.
    /// While visible we only track the Host's projected mode text: a lagging
    /// echo of our own `update_sftp_chmod_mode` calls must never overwrite the
    /// local draft (the Apply plan re-synchronizes the mode before applying).
    pub fn sync_chmod(&mut self, chmod: &SftpChmodView) {
        if !chmod.visible {
            self.chmod_seeded = false;
            self.chmod_host_mode.clear();
            self.chmod_draft.clear();
            self.chmod_caret = Caret::default();
            self.chmod_error = None;
            self.chmod_focus = SftpChmodFocus::Field;
            return;
        }
        let host_mode = sanitize_octal_input(&chmod.mode_text);
        if !self.chmod_seeded {
            self.chmod_draft = host_mode.clone();
            self.chmod_caret = Caret::end_of(&self.chmod_draft);
            self.chmod_seeded = true;
            self.chmod_error = None;
            self.chmod_focus = SftpChmodFocus::Field;
        }
        self.chmod_host_mode = host_mode;
    }

    /// Append octal digits (0-7) from typed/pasted text; non-octal characters
    /// are dropped and the input never exceeds three digits. Returns whether
    /// the draft changed.
    pub fn append_chmod_text(&mut self, text: &str) -> bool {
        let digits: Vec<char> = text.chars().filter(|ch| matches!(ch, '0'..='7')).collect();
        if digits.is_empty() {
            return false;
        }
        self.chmod_caret.clamp(&self.chmod_draft);
        let len = self.chmod_draft.chars().count();
        let selected = self
            .chmod_caret
            .selected_range()
            .map_or(0, |(start, end)| end.saturating_sub(start));
        let room = 3usize.saturating_sub(len.saturating_sub(selected));
        let addition: String = digits.into_iter().take(room).collect();
        if addition.is_empty() {
            return false;
        }
        if text_edit::insert(&mut self.chmod_draft, &mut self.chmod_caret, &addition) {
            self.chmod_error = None;
            true
        } else {
            false
        }
    }

    /// Backspace in the chmod input (selection first, else the character
    /// before the caret). Returns whether the draft changed.
    pub fn backspace_chmod_text(&mut self) -> bool {
        if text_edit::backspace(&mut self.chmod_draft, &mut self.chmod_caret) {
            self.chmod_error = None;
            true
        } else {
            false
        }
    }

    /// Delete forward in the chmod input (selection first).
    pub fn delete_chmod_text(&mut self) -> bool {
        if text_edit::delete(&mut self.chmod_draft, &mut self.chmod_caret) {
            self.chmod_error = None;
            true
        } else {
            false
        }
    }

    /// Move the chmod caret; with `extend` the selection anchor is kept.
    /// Local only: the draft text does not change.
    pub fn move_chmod_caret(&mut self, motion: Motion, extend: bool) -> bool {
        text_edit::move_caret(&self.chmod_draft, &mut self.chmod_caret, motion, extend)
    }

    /// Select all of the chmod draft (Ctrl+A).
    pub fn select_all_chmod(&mut self) -> bool {
        text_edit::select_all(&self.chmod_draft, &mut self.chmod_caret)
    }

    /// Selected text of the chmod draft (Ctrl+C), if any.
    #[must_use]
    pub fn copy_chmod_selection(&self) -> Option<String> {
        let mut caret = self.chmod_caret;
        caret.clamp(&self.chmod_draft);
        caret.selection(&self.chmod_draft).map(str::to_owned)
    }

    /// Cut the selection of the chmod draft (Ctrl+X): returns the removed text.
    pub fn cut_chmod_selection(&mut self) -> Option<String> {
        let cut = text_edit::cut(&mut self.chmod_draft, &mut self.chmod_caret)?;
        self.chmod_error = None;
        Some(cut)
    }

    // ---- Local remote-operation dialog (new folder / rename / delete) -----

    /// Any local SFTP prompt/confirm dialog is open (modal over the shell).
    pub fn local_dialog_visible(&self) -> bool {
        self.local_dialog.is_visible()
    }

    /// Close the local SFTP prompt/confirm without calling the Host.
    pub fn close_local_dialog(&mut self) {
        self.local_dialog = SftpLocalDialog::None;
        self.prompt_caret = Caret::default();
        self.prompt_focus = SftpPromptFocus::Field;
        self.delete_focus = SftpDeleteFocus::Cancel;
        // The shell also calls this when the SFTP dock is hidden / a modal takes
        // over / another non-Host intent is dispatched. End an inline edit that
        // is not waiting for a Host answer here; a pending Host rename is left
        // to its authoritative projection answer.
        if self.inline_edit.as_ref().is_some_and(|edit| !edit.pending) {
            self.cancel_inline_edit();
        }
    }

    /// End the local inline remote rename / new-folder placeholder without a
    /// Host call (Esc, Host-confirmed, row gone, navigation or modal).
    pub fn cancel_inline_edit(&mut self) {
        self.inline_edit = None;
        *self.inline_edit_bounds.borrow_mut() = None;
        self.inline_edit_refocus = false;
    }

    /// Open the "New Folder" prompt (empty text, validation cleared).
    pub fn open_new_folder_prompt(&mut self) {
        self.open_prompt(SftpPromptKind::NewFolder, "", "", "");
    }

    /// Open the "Rename" prompt for the selected entry. The value starts empty
    /// so typing the new name never appends to the old one; the dialog shows
    /// the captured target name/path for context.
    pub fn open_rename_prompt(&mut self, target_name: &str, target_path: &str) {
        self.open_prompt(SftpPromptKind::Rename, "", target_name, target_path);
    }

    fn open_prompt(
        &mut self,
        kind: SftpPromptKind,
        initial: &str,
        target_name: &str,
        target_path: &str,
    ) {
        self.cancel_inline_edit();
        self.local_dialog = SftpLocalDialog::Prompt {
            kind,
            value: initial.to_owned(),
            error: None,
            target_name: target_name.to_owned(),
            target_path: target_path.to_owned(),
        };
        self.prompt_caret = Caret::end_of(initial);
        self.prompt_focus = SftpPromptFocus::Field;
    }

    /// Caret + selection of the active New Folder / Rename prompt value
    /// (clamped to the displayed value; collapsed at the start when no prompt
    /// is open).
    #[must_use]
    pub fn prompt_caret(&self) -> Caret {
        let SftpLocalDialog::Prompt { value, .. } = &self.local_dialog else {
            return Caret::default();
        };
        let mut caret = self.prompt_caret;
        caret.clamp(value);
        caret
    }

    /// Open the destructive delete confirmation for the Host's current remote
    /// selection (captured into the dialog so the confirm cannot delete a
    /// different selection that arrived from a background refresh).
    pub fn open_delete_confirm(&mut self, sftp: &SftpView) {
        self.cancel_inline_edit();
        let count = sftp.selected_count.max(0);
        let mut paths: Vec<String> = sftp
            .selection_key_text
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(ToOwned::to_owned)
            .collect();
        if paths.is_empty() && !sftp.selected_path_text.trim().is_empty() {
            paths.push(sftp.selected_path_text.trim().to_owned());
        }
        let names_text = if count > 1 {
            let count_text = count.to_string();
            sftp_fmt("Selected {0} items", &[count_text.as_str()])
        } else if !sftp.selected_name_text.trim().is_empty() {
            sftp.selected_name_text.trim().to_owned()
        } else {
            sftp.selected_path_text.trim().to_owned()
        };
        self.local_dialog = SftpLocalDialog::DeleteConfirm {
            expected_selection_key: sftp.selection_key_text.clone(),
            expected_count: count,
            single_file: sftp.selection_single_file,
            names_text,
            paths,
            error: None,
        };
        self.delete_focus = SftpDeleteFocus::Cancel;
    }

    /// Append single-line text from typing / paste into the active prompt.
    /// Control characters (newlines, tabs, ...) are dropped and the value is
    /// capped at [`SFTP_PROMPT_MAX_CHARS`] (the selection is replaced first).
    /// Text is inserted at the prompt caret. Returns whether the value changed.
    pub fn prompt_append_text(&mut self, text: &str) -> bool {
        let SftpLocalDialog::Prompt { value, .. } = &mut self.local_dialog else {
            return false;
        };
        let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
        if filtered.is_empty() {
            return false;
        }
        let mut caret = self.prompt_caret;
        caret.clamp(value);
        let len = value.chars().count();
        let selected = caret
            .selected_range()
            .map_or(0, |(start, end)| end.saturating_sub(start));
        let room = SFTP_PROMPT_MAX_CHARS.saturating_sub(len.saturating_sub(selected));
        let addition: String = filtered.chars().take(room).collect();
        if addition.is_empty() || !text_edit::insert(value, &mut caret, &addition) {
            return false;
        }
        self.prompt_caret = caret;
        if let SftpLocalDialog::Prompt { error, .. } = &mut self.local_dialog {
            *error = None;
        }
        true
    }

    /// Backspace in the active prompt (selection first, else the character
    /// before the caret). Returns whether the value changed.
    pub fn prompt_backspace(&mut self) -> bool {
        let SftpLocalDialog::Prompt { value, error, .. } = &mut self.local_dialog else {
            return false;
        };
        let mut caret = self.prompt_caret;
        if !text_edit::backspace(value, &mut caret) {
            return false;
        }
        self.prompt_caret = caret;
        *error = None;
        true
    }

    /// Delete forward in the active prompt (selection first).
    pub fn prompt_delete_text(&mut self) -> bool {
        let SftpLocalDialog::Prompt { value, error, .. } = &mut self.local_dialog else {
            return false;
        };
        let mut caret = self.prompt_caret;
        if !text_edit::delete(value, &mut caret) {
            return false;
        }
        self.prompt_caret = caret;
        *error = None;
        true
    }

    /// Move the active prompt caret; with `extend` the anchor is kept.
    pub fn prompt_move_caret(&mut self, motion: Motion, extend: bool) -> bool {
        let SftpLocalDialog::Prompt { value, .. } = &self.local_dialog else {
            return false;
        };
        let value = value.clone();
        let mut caret = self.prompt_caret;
        caret.clamp(&value);
        if text_edit::move_caret(&value, &mut caret, motion, extend) {
            self.prompt_caret = caret;
            true
        } else {
            false
        }
    }

    /// Select all of the active prompt value (Ctrl+A).
    pub fn prompt_select_all(&mut self) -> bool {
        let SftpLocalDialog::Prompt { value, .. } = &self.local_dialog else {
            return false;
        };
        let value = value.clone();
        let mut caret = self.prompt_caret;
        caret.clamp(&value);
        if text_edit::select_all(&value, &mut caret) {
            self.prompt_caret = caret;
            true
        } else {
            false
        }
    }

    /// Selected text of the active prompt (Ctrl+C), if any.
    #[must_use]
    pub fn prompt_copy_selection(&self) -> Option<String> {
        let SftpLocalDialog::Prompt { value, .. } = &self.local_dialog else {
            return None;
        };
        let mut caret = self.prompt_caret;
        caret.clamp(value);
        caret.selection(value).map(str::to_owned)
    }

    /// Cut the selection of the active prompt (Ctrl+X): returns the removed
    /// text.
    pub fn prompt_cut_selection(&mut self) -> Option<String> {
        let SftpLocalDialog::Prompt { value, error, .. } = &mut self.local_dialog else {
            return None;
        };
        let mut caret = self.prompt_caret;
        caret.clamp(value);
        let cut = text_edit::cut(value, &mut caret)?;
        self.prompt_caret = caret;
        *error = None;
        Some(cut)
    }

    /// Set (or clear) the inline validation error of the active prompt.
    pub fn set_prompt_error(&mut self, error: Option<&'static str>) {
        if let SftpLocalDialog::Prompt { error: current, .. } = &mut self.local_dialog {
            *current = error;
        }
    }

    /// Set (or clear) the inline stale-selection error of the delete confirm.
    pub fn set_delete_error(&mut self, error: Option<&'static str>) {
        if let SftpLocalDialog::DeleteConfirm { error: current, .. } = &mut self.local_dialog {
            *current = error;
        }
    }

    // ---- Conflict resolve / cancel pending guard ---------------------------

    /// Start the pending guard for a conflict resolve/cancel call. The buttons
    /// and keyboard are disabled/ignored until the Host projection hides the
    /// prompt, the status text changes, the prompt identity changes (a fresh
    /// conflict) or the timeout elapses.
    pub fn begin_conflict_pending(&mut self, conflict: &SftpConflictView, status_text: &str) {
        self.conflict_pending = true;
        self.conflict_pending_status = status_text.to_owned();
        self.conflict_pending_key = conflict_identity(conflict);
        self.conflict_pending_since = Some(Instant::now());
    }

    /// Synchronize the conflict pending guard with the latest Host projection.
    pub fn sync_conflict(&mut self, conflict: &SftpConflictView, status_text: &str) {
        self.sync_conflict_at(conflict, status_text, Instant::now());
    }

    /// Testable variant of [`Self::sync_conflict`] with an explicit clock.
    pub fn sync_conflict_at(
        &mut self,
        conflict: &SftpConflictView,
        status_text: &str,
        now: Instant,
    ) {
        if !self.conflict_pending {
            return;
        }
        let timeout = self
            .conflict_pending_since
            .is_none_or(|since| now.saturating_duration_since(since) >= SFTP_PENDING_TIMEOUT);
        let status_changed = status_text != self.conflict_pending_status;
        let identity_changed =
            !conflict.visible || conflict_identity(conflict) != self.conflict_pending_key;
        if !conflict.visible || timeout || status_changed || identity_changed {
            self.conflict_pending = false;
            self.conflict_pending_status.clear();
            self.conflict_pending_key.clear();
            self.conflict_pending_since = None;
        }
    }

    // ---- Remote-edit save pending guard ------------------------------------

    /// Start the pending guard for `save_sftp_remote_edit`.
    pub fn begin_remote_edit_save(&mut self, status_text: &str) {
        self.remote_edit_save_pending = true;
        self.remote_edit_save_status = status_text.to_owned();
        self.remote_edit_save_since = Some(Instant::now());
    }

    /// Release the remote-edit save guard (e.g. remote edit was canceled or
    /// the Host already answered).
    pub fn clear_remote_edit_save_pending(&mut self) {
        self.remote_edit_save_pending = false;
        self.remote_edit_save_status.clear();
        self.remote_edit_save_since = None;
    }

    /// Start the pending guard for `start_sftp_remote_edit`.
    pub fn begin_remote_edit_start(&mut self, status_text: &str) {
        self.remote_edit_start_pending = true;
        self.remote_edit_start_status = status_text.to_owned();
        self.remote_edit_start_since = Some(Instant::now());
    }

    /// Release the remote-edit start guard.
    pub fn clear_remote_edit_start_pending(&mut self) {
        self.remote_edit_start_pending = false;
        self.remote_edit_start_status.clear();
        self.remote_edit_start_since = None;
    }

    /// Synchronize the remote-edit save guard with the latest Host projection.
    pub fn sync_remote_edit(&mut self, sftp: &SftpView, status_text: &str) {
        self.sync_remote_edit_at(sftp, status_text, Instant::now());
    }

    /// Testable variant of [`Self::sync_remote_edit`] with an explicit clock.
    pub fn sync_remote_edit_at(&mut self, sftp: &SftpView, status_text: &str, now: Instant) {
        if self.remote_edit_save_pending {
            let timeout = self
                .remote_edit_save_since
                .is_none_or(|since| now.saturating_duration_since(since) >= SFTP_PENDING_TIMEOUT);
            let status_changed = status_text != self.remote_edit_save_status;
            // A repeated save can produce the same Host status text as the
            // previous save; also resolve on the explicit save confirmation /
            // upload error so a successful save never leaves "正在保存…"
            // stuck with Cancel disabled (BUG-A3).
            let save_confirmed = status_text.starts_with("Saved remote edit");
            let upload_failed = status_text.starts_with("SFTP remote edit upload error");
            if !sftp.remote_edit_active
                || timeout
                || status_changed
                || save_confirmed
                || upload_failed
            {
                self.clear_remote_edit_save_pending();
            }
        }
        if self.remote_edit_start_pending {
            let timeout = self
                .remote_edit_start_since
                .is_none_or(|since| now.saturating_duration_since(since) >= SFTP_PENDING_TIMEOUT);
            let status_changed = status_text != self.remote_edit_start_status;
            if sftp.remote_edit_active || sftp.remote_edit_loading || timeout || status_changed {
                self.clear_remote_edit_start_pending();
            }
        }
        // Also reconcile the inline remote rename / new-folder placeholder
        // from this same fresh projection (see `sync_inline_edit_at`).
        self.sync_inline_edit_at(sftp, status_text, now);
    }

    /// Synchronize the inline remote rename / new-folder placeholder with the
    /// fresh Host projection: a pending Host call resolves from its status or
    /// the refreshed listing; a non-pending edit is cancelled when the target
    /// row / directory vanished, the session disconnected or a Host sub-dialog
    /// took over.
    pub fn sync_inline_edit_at(&mut self, sftp: &SftpView, status_text: &str, now: Instant) {
        let Some(edit) = self.inline_edit.as_ref() else {
            return;
        };
        if !sftp.available || sftp.subdialog_visible() {
            self.cancel_inline_edit();
            return;
        }
        if edit.pending {
            let answer = {
                let Some(edit) = self.inline_edit.as_mut() else {
                    return;
                };
                edit.resolve_host_answer(status_text, sftp, now)
            };
            if answer == SftpInlineAnswer::Done {
                self.cancel_inline_edit();
            } else if matches!(answer, SftpInlineAnswer::Rejected(_)) {
                // Keep editing: re-seat the SFTP dock keyboard ownership on the
                // next render so typing corrects the rejected draft.
                self.inline_edit_refocus = true;
            }
            return;
        }
        let stale = match edit.kind {
            SftpInlineKind::Rename => !sftp
                .rows
                .iter()
                .any(|row| !row.is_parent && row.path_text == edit.target_path),
            SftpInlineKind::NewFolder => sftp.path_text != edit.remote_dir,
        };
        if stale {
            self.cancel_inline_edit();
        }
    }
}

/// Identity of a projected conflict prompt: a fresh prompt (different
/// source/destination/count/paths) releases a stale pending guard.
fn conflict_identity(conflict: &SftpConflictView) -> String {
    format!(
        "{}|{}|{}|{}",
        conflict.source_text.trim(),
        conflict.destination_text.trim(),
        conflict.count,
        conflict.paths_text.trim()
    )
}

// ---------------------------------------------------------------------------
// Rendering
// ---------------------------------------------------------------------------

fn tone_color(theme: &Theme, tone: SftpStatusTone) -> gpui::Rgba {
    match tone {
        SftpStatusTone::Ready => theme.success,
        SftpStatusTone::Idle => theme.caution,
        SftpStatusTone::Failed => theme.critical,
    }
}

/// Host-driven spinner glyph (8 phases per turn; reduced to 4 visible frames).
fn spinner_glyph(phase: i32) -> &'static str {
    const FRAMES: [&str; 4] = ["◐", "◓", "◑", "◒"];
    FRAMES[phase.rem_euclid(4) as usize]
}

/// Where an SFTP tool body is rendered. The same Host projection fields feed
/// the dock and a split leaf; only click routing differs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SftpSurface {
    /// The SFTP dock panel: clicks hand keyboard ownership to the dock and
    /// operate on the focused tab.
    Dock,
    /// A split leaf: clicks focus that pane (`focus_split_pane([pane_id])`)
    /// before dispatching the same Host `sftp_*` UiCall. `focused` is the
    /// Host-reported focus flag at render time (skip the redundant focus call).
    Split { pane_id: i32, focused: bool },
}

/// Render scope for one SFTP tool body: click surface + element-id prefix, so
/// the dock and one or more inline split leaves never share an AccessKit id.
struct SftpRenderScope {
    surface: SftpSurface,
    prefix: String,
}

impl SftpRenderScope {
    fn dock() -> Self {
        Self {
            surface: SftpSurface::Dock,
            prefix: String::new(),
        }
    }

    fn split(pane_id: i32, focused: bool) -> Self {
        Self {
            surface: SftpSurface::Split { pane_id, focused },
            prefix: format!("split-{pane_id}-"),
        }
    }

    fn surface(&self) -> SftpSurface {
        self.surface
    }

    fn id(&self, base: &str) -> SharedString {
        SharedString::from(format!("{}{base}", self.prefix))
    }

    /// `sftp-local-header` for the dock, `split-2-sftp-local-header` for a leaf.
    fn pane_id(&self, side: SftpPane, suffix: &str) -> SharedString {
        SharedString::from(format!("{}sftp-{}{suffix}", self.prefix, side.id()))
    }
}

/// Compact SFTP toolbar button whose click first gives the Host the right
/// focused-pane context (`sftp_prepare_pointer`), then dispatches the real
/// `sftp_*` UiCall. Same styling/AccessKit shape as the shared dock buttons.
#[allow(clippy::too_many_arguments)]
fn sftp_action_button(
    id: SharedString,
    label: SharedString,
    hint: SharedString,
    theme: &Theme,
    enabled: bool,
    action: ShellAction,
    surface: SftpSurface,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    action_button_with(
        id,
        label,
        hint,
        theme,
        enabled,
        move |this, window, cx| {
            this.sftp_prepare_pointer(surface, None, window, cx);
            this.dispatch(action.clone(), window, cx);
        },
        cx,
    )
}

/// Icon-only variant of [`sftp_action_button`].
#[allow(clippy::too_many_arguments)]
fn sftp_icon_action_button(
    id: SharedString,
    icon_name: &'static str,
    label: SharedString,
    hint: SharedString,
    theme: &Theme,
    enabled: bool,
    action: ShellAction,
    surface: SftpSurface,
    cx: &mut Context<ShellView>,
    size: f32,
) -> Stateful<Div> {
    icon_action_button_with(
        id,
        icon_name,
        label,
        hint,
        theme,
        enabled,
        move |this, window, cx| {
            this.sftp_prepare_pointer(surface, None, window, cx);
            this.dispatch(action.clone(), window, cx);
        },
        cx,
        size,
    )
}

impl ShellView {
    /// Make the SFTP dock the keyboard owner and remember which pane was
    /// clicked. Clears platform text-input ownership so typed keys never reach
    /// the terminal behind the dock.
    pub(crate) fn focus_sftp_pane(&mut self, pane: SftpPane, cx: &mut Context<Self>) {
        // Clicking the other pane while the dock already owns the keyboard
        // still changes which pane arrow/Enter keys navigate, so repaint even
        // when `focus_dock_panel` sees no dock-focus transition.
        let pane_changed = self.sftp_panel.focused_pane != pane;
        self.sftp_panel.focused_pane = pane;
        self.focus_dock_panel(DockPanel::Sftp, cx);
        if pane_changed {
            cx.notify();
        }
    }

    /// Left press on a column-boundary handle: remember the pane, the column,
    /// the press-time widths and the window-space pointer x. Nothing resizes
    /// until the pointer moves; column resizing never calls the Host.
    pub(crate) fn begin_sftp_column_drag(
        &mut self,
        side: SftpPane,
        column: SftpColumn,
        ev: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        let start_widths = self.sftp_panel.column_widths(side);
        self.sftp_panel.column_drag = Some(SftpColumnDrag::new(
            side,
            column,
            ev.position.x.as_f32(),
            start_widths,
        ));
        cx.notify();
    }

    /// Capture-phase pointer move while a column boundary is dragged: widths
    /// follow the pointer from the press-time snapshot (clamped per column).
    /// A move reporting the left button released cancels the gesture silently.
    fn on_sftp_column_drag_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = self.sftp_panel.column_drag else {
            return;
        };
        cx.stop_propagation();
        if ev.pressed_button != Some(MouseButton::Left) {
            self.cancel_sftp_column_drag(cx);
            return;
        }
        let widths = drag.widths_at(ev.position.x.as_f32());
        self.sftp_panel.set_column_widths(drag.side, widths);
        cx.notify();
    }

    /// Capture-phase left release: finish the drag, applying the release
    /// position one last time. Any other button is ignored.
    fn on_sftp_column_drag_end(&mut self, ev: &MouseUpEvent, cx: &mut Context<Self>) {
        if ev.button != MouseButton::Left {
            return;
        }
        let Some(drag) = self.sftp_panel.column_drag.take() else {
            return;
        };
        cx.stop_propagation();
        let widths = drag.widths_at(ev.position.x.as_f32());
        self.sftp_panel.set_column_widths(drag.side, widths);
        cx.notify();
    }

    /// Esc / lost button: drop the gesture and restore the press-time widths.
    fn cancel_sftp_column_drag(&mut self, cx: &mut Context<Self>) {
        if let Some(drag) = self.sftp_panel.column_drag.take() {
            self.sftp_panel
                .set_column_widths(drag.side, drag.start_widths);
            cx.notify();
        }
    }

    /// Left press on a pane's horizontal or vertical scrollbar. A press on the
    /// thumb starts a thumb drag; a press on the bare track first jumps so the
    /// thumb is centred on the pointer, then continues as a drag. `pointer` is
    /// the along-axis window coordinate (x for horizontal, y for vertical).
    /// Only local view state and the tracked [`ScrollHandle`] change; no Host
    /// call is made.
    #[allow(clippy::too_many_arguments)]
    fn begin_sftp_scrollbar_drag(
        &mut self,
        side: SftpPane,
        key: &str,
        hit: &SftpScrollbarHit,
        pointer: f32,
        jump_to_pointer: bool,
        handle: &ScrollHandle,
        cx: &mut Context<Self>,
    ) {
        if hit.max_offset <= 0.0 || hit.travel <= 0.0 {
            return;
        }
        let axis = hit.axis();
        let mut thumb_main = hit.thumb_main();
        if jump_to_pointer {
            let Some((jumped_thumb, offset)) = hit.jump_thumb_main(pointer) else {
                return;
            };
            thumb_main = jumped_thumb;
            sftp_set_scroll_offset(handle, axis, offset);
        }
        *self.sftp_panel.hovered_scrollbar.borrow_mut() = Some(key.to_owned());
        self.sftp_panel.table_scroll_drag = Some(SftpScrollbarDrag {
            side,
            axis,
            handle: handle.clone(),
            start_pointer: pointer,
            start_thumb: thumb_main,
            track_start: hit.track_main(),
            travel: hit.travel,
            max_offset: hit.max_offset,
        });
        cx.notify();
    }

    /// Capture-phase pointer move while a scrollbar thumb is dragged: the
    /// tracked handle follows the pointer along the drag's axis (clamped to
    /// the range). A move reporting the left button released ends the drag.
    fn on_sftp_scrollbar_drag_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(drag) = self.sftp_panel.table_scroll_drag.take() else {
            return;
        };
        cx.stop_propagation();
        if ev.pressed_button != Some(MouseButton::Left) {
            *self.sftp_panel.hovered_scrollbar.borrow_mut() = None;
            cx.notify();
            return;
        }
        let pointer = match drag.axis {
            SftpScrollAxis::Horizontal => ev.position.x.as_f32(),
            SftpScrollAxis::Vertical => ev.position.y.as_f32(),
        };
        sftp_set_scroll_offset(&drag.handle, drag.axis, drag.offset_at(pointer));
        self.sftp_panel.table_scroll_drag = Some(drag);
        cx.notify();
    }

    /// Capture-phase left release: finish the scrollbar drag at the release
    /// position and let the next pointer move decide whether the bar is still
    /// hovered.
    fn on_sftp_scrollbar_drag_end(&mut self, ev: &MouseUpEvent, cx: &mut Context<Self>) {
        if ev.button != MouseButton::Left {
            return;
        }
        let Some(drag) = self.sftp_panel.table_scroll_drag.take() else {
            return;
        };
        cx.stop_propagation();
        let pointer = match drag.axis {
            SftpScrollAxis::Horizontal => ev.position.x.as_f32(),
            SftpScrollAxis::Vertical => ev.position.y.as_f32(),
        };
        sftp_set_scroll_offset(&drag.handle, drag.axis, drag.offset_at(pointer));
        *self.sftp_panel.hovered_scrollbar.borrow_mut() = None;
        cx.notify();
    }

    /// Capture-phase pointer move over a scrollbar: remember which bar is
    /// hovered so its painted thumb can brighten. Only a change of the hovered
    /// bar notifies; inert while a drag owns the pointer.
    fn on_sftp_scrollbar_hover(&mut self, key: &str, inside: bool, cx: &mut Context<Self>) {
        if self.sftp_panel.table_scroll_drag.is_some() {
            return;
        }
        let changed = {
            let mut hovered = self.sftp_panel.hovered_scrollbar.borrow_mut();
            if inside {
                if hovered.as_deref() == Some(key) {
                    false
                } else {
                    *hovered = Some(key.to_owned());
                    true
                }
            } else if hovered.as_deref() == Some(key) {
                *hovered = None;
                true
            } else {
                false
            }
        };
        if changed {
            cx.notify();
        }
    }

    /// Invisible window pointer probe painted only while a column drag is in
    /// flight (same pattern as `panel_drag_probe`): capture-phase listeners
    /// follow moves/releases anywhere in the window, so dragging keeps working
    /// when the pointer leaves the header or the pane.
    fn sftp_column_drag_probe(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let entity_for_move = entity.clone();
        let entity_for_up = entity;
        gpui::canvas(
            |_bounds, _window, _cx| {},
            move |_bounds, _size, window, _cx| {
                let entity = entity_for_move.clone();
                window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _window, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    entity.update(cx, |this, cx| this.on_sftp_column_drag_move(ev, cx));
                });
                let entity = entity_for_up.clone();
                window.on_mouse_event(move |ev: &MouseUpEvent, phase, _window, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    entity.update(cx, |this, cx| this.on_sftp_column_drag_end(ev, cx));
                });
            },
        )
        .absolute()
        .inset_0()
    }

    /// Handle a Phase-16 remote-operation entry point in the SFTP dock.
    /// Rename and New Folder edit in place in the remote listing (Enter / blur
    /// commits to the Host, Esc cancels); Delete opens the local destructive
    /// confirmation; `RemoteEdit` dispatches the Host call immediately (the
    /// Host downloads the selected file into the remote-edit temp path).
    fn handle_sftp_op(&mut self, op: SftpOp, window: &mut Window, cx: &mut Context<Self>) {
        if self.dock_focus != Some(DockPanel::Sftp) {
            self.focus_dock_panel(DockPanel::Sftp, cx);
        }
        let sftp = self.state().sftp.clone();
        match op {
            SftpOp::NewFolder => self.start_sftp_new_folder(&sftp, cx),
            SftpOp::Rename => self.start_sftp_rename(&sftp, cx),
            SftpOp::Delete => {
                self.sftp_panel.open_delete_confirm(&sftp);
                cx.notify();
            }
            SftpOp::RemoteEdit => {
                let action =
                    start_remote_edit_action(&sftp.local.path_text, &sftp.selected_path_text);
                self.dispatch(action, window, cx);
            }
        }
    }

    /// Split-leaf variant of [`Self::handle_sftp_op`]: a split leaf has no dock
    /// key routing, so its New Folder / Rename keep the in-window local prompt
    /// dialog (the delete confirm and remote edit are identical).
    fn handle_sftp_op_dialog(&mut self, op: SftpOp, window: &mut Window, cx: &mut Context<Self>) {
        if self.dock_focus != Some(DockPanel::Sftp) {
            self.focus_dock_panel(DockPanel::Sftp, cx);
        }
        let sftp = self.state().sftp.clone();
        match op {
            SftpOp::NewFolder => {
                self.sftp_panel.open_new_folder_prompt();
                cx.notify();
            }
            SftpOp::Rename => {
                self.sftp_panel
                    .open_rename_prompt(&sftp.selected_name_text, &sftp.selected_path_text);
                cx.notify();
            }
            SftpOp::Delete => {
                self.sftp_panel.open_delete_confirm(&sftp);
                cx.notify();
            }
            SftpOp::RemoteEdit => {
                let action =
                    start_remote_edit_action(&sftp.local.path_text, &sftp.selected_path_text);
                self.dispatch(action, window, cx);
            }
        }
    }

    /// Start renaming the Host-selected remote row in place. The draft is
    /// seeded from the selected row's name with the whole name selected; the
    /// Host call is only sent on Enter / blur.
    fn start_sftp_rename(&mut self, sftp: &SftpView, cx: &mut Context<Self>) {
        if self
            .sftp_panel
            .inline_edit
            .as_ref()
            .is_some_and(|edit| edit.pending)
        {
            return;
        }
        let Some((name, path)) = sftp_inline_rename_target(sftp) else {
            return;
        };
        self.sftp_panel.close_row_menu();
        self.sftp_panel.inline_edit =
            Some(SftpInlineEdit::start_rename(&name, &path, &sftp.path_text));
        *self.sftp_panel.inline_edit_bounds.borrow_mut() = None;
        self.sftp_panel.inline_edit_refocus = false;
        self.ime.set_accepts_text(false);
        cx.notify();
    }

    /// Start a new-folder placeholder row in the remote listing. Nothing is
    /// sent to the Host until the user confirms a valid name; Esc removes the
    /// placeholder without creating anything.
    fn start_sftp_new_folder(&mut self, sftp: &SftpView, cx: &mut Context<Self>) {
        if !sftp.available {
            return;
        }
        if self
            .sftp_panel
            .inline_edit
            .as_ref()
            .is_some_and(|edit| edit.pending)
        {
            return;
        }
        self.sftp_panel.close_row_menu();
        self.sftp_panel.inline_edit = Some(SftpInlineEdit::start_new_folder(
            sftp_tr("New Folder"),
            &sftp.path_text,
        ));
        *self.sftp_panel.inline_edit_bounds.borrow_mut() = None;
        self.sftp_panel.inline_edit_refocus = false;
        self.ime.set_accepts_text(false);
        cx.notify();
    }

    /// Give the Host the right focused-pane context before an SFTP tool click
    /// dispatches its `sftp_*` UiCall. The dock keeps its keyboard-ownership
    /// rule; an inline split leaf focuses its Host pane (`focus_split_pane`)
    /// or simply returns window keyboard focus when it already is the focused
    /// pane. `Some(pane)` also selects the local/remote sub-pane.
    fn sftp_prepare_pointer(
        &mut self,
        surface: SftpSurface,
        pane: Option<SftpPane>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match surface {
            SftpSurface::Dock => {
                if let Some(pane) = pane {
                    self.focus_sftp_pane(pane, cx);
                } else if self.dock_focus != Some(DockPanel::Sftp) {
                    self.focus_dock_panel(DockPanel::Sftp, cx);
                }
            }
            SftpSurface::Split { pane_id, focused } => {
                if let Some(pane) = pane {
                    if self.sftp_panel.focused_pane != pane {
                        self.sftp_panel.focused_pane = pane;
                        cx.notify();
                    }
                }
                if focused {
                    if self.dock_focus.take().is_some() {
                        cx.notify();
                    }
                    self.focus_terminal(window, cx);
                } else {
                    self.split_focus_pane(pane_id, window, cx);
                }
            }
        }
    }

    /// Render the SFTP dock body (the 30 px dock header is painted by
    /// `ShellView::dock_panel`).
    pub(crate) fn sftp_body(
        &mut self,
        theme: &Theme,
        panel_width: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        // Borrow the projected SFTP view through the frame's O(1) shared-state
        // handle instead of deep-cloning rows, crumbs and strings every frame.
        let state = self.state.clone();
        let sftp = &state.sftp;
        let mode = SftpLayoutMode::from_width(panel_width);
        let dock_focused = self.dock_focus == Some(DockPanel::Sftp);
        let focused_pane = if !sftp.shows_local_directory() || sftp.local.collapsed {
            SftpPane::Remote
        } else {
            self.sftp_panel.focused_pane
        };
        self.sftp_tool_body(
            theme,
            sftp,
            mode,
            SftpRenderScope::dock(),
            dock_focused,
            focused_pane,
            self.sftp_panel.remote_edit_save_pending,
            true,
            cx,
        )
    }

    /// Render one split leaf's inline SFTP tool from that leaf's own Host
    /// `SftpPaneProjection`. Clicks first focus this pane, so the existing
    /// focused-tab `sftp_*` Host calls resolve against this leaf's active tab.
    /// The tier-2 local dialogs (New Folder / Rename / Delete / Edit Remote
    /// File) read the focused-tab mirror in `handle_sftp_op`, so they are only
    /// offered while this leaf is the Host-focused pane; everything else is
    /// driven by the leaf's own projection.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sftp_leaf_body(
        &mut self,
        theme: &Theme,
        pane_id: i32,
        focused: bool,
        leaf_sftp: &SftpPaneProjection,
        panel_width: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let mut sftp = SftpView::from_leaf_pane(leaf_sftp);
        // The local-directory visibility is a global UI setting, not per-tab
        // state, so the leaf uses the Host-projected global flag.
        sftp.show_local_directory = self.state().sftp.show_local_directory;
        let mode = SftpLayoutMode::from_width(panel_width);
        let focused_pane = if !sftp.shows_local_directory() || sftp.local.collapsed {
            SftpPane::Remote
        } else {
            self.sftp_panel.focused_pane
        };
        self.sftp_tool_body(
            theme,
            &sftp,
            mode,
            SftpRenderScope::split(pane_id, focused),
            focused,
            focused_pane,
            self.sftp_panel.remote_edit_save_pending,
            focused,
            cx,
        )
    }

    /// Shared SFTP tool renderer for the dock and inline split leaves.
    #[allow(clippy::too_many_arguments)]
    fn sftp_tool_body(
        &mut self,
        theme: &Theme,
        sftp: &SftpView,
        mode: SftpLayoutMode,
        scope: SftpRenderScope,
        body_focused: bool,
        focused_pane: SftpPane,
        remote_edit_save_pending: bool,
        allow_remote_ops: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let surface = scope.surface();
        // A rejected / timed-out inline edit stays open: re-seat the dock's
        // keyboard ownership so the next keys correct the draft (a blur click
        // may have handed keyboard ownership to another control meanwhile).
        if matches!(surface, SftpSurface::Dock)
            && self.sftp_panel.inline_edit.is_some()
            && self.sftp_panel.inline_edit_refocus
        {
            self.sftp_panel.inline_edit_refocus = false;
            if self.dock_focus != Some(DockPanel::Sftp) {
                self.dock_focus = Some(DockPanel::Sftp);
                self.sftp_panel.focused_pane = SftpPane::Remote;
                self.ime.set_accepts_text(false);
            }
        }

        let mut body = div()
            .id(scope.id("sftp-panel-body"))
            .flex()
            .flex_col()
            .flex_1()
            .w_full()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, _window, cx| {
                    if matches!(surface, SftpSurface::Dock)
                        && this.dock_focus != Some(DockPanel::Sftp)
                    {
                        this.focus_sftp_pane(this.sftp_panel.focused_pane, cx);
                    }
                }),
            );
        // Inline remote rename / new-folder: capture-phase outside-click
        // commit probe. Registered before the pane's own capture listeners
        // (horizontal scrollbar) so a press on those still blurs the editor
        // first; it is inert while no inline edit is open.
        if matches!(surface, SftpSurface::Dock) && self.sftp_panel.inline_edit.is_some() {
            body = body.child(self.sftp_inline_edit_probe(cx));
        }

        let gates = action_gates(sftp);
        let show_local = sftp.shows_local_directory();
        let local_focused = body_focused && show_local && focused_pane == SftpPane::Local;
        let remote_focused = body_focused && (!show_local || focused_pane == SftpPane::Remote);

        // Dock: the 30 px routine "SFTP session is ready" status line and its
        // Upload / Download / New Folder buttons were removed from the panel
        // strip — the pane headers already carry the navigation, and the same
        // actions stay reachable from the right-click menus (local row / blank
        // for upload, remote row / multi-selection for download, remote file /
        // folder / blank for New Folder). Real problems still surface in the
        // footer strip below (`sftp-footer`) and each pane's error state. Only
        // a split leaf keeps the compact status + icon toolbar: its keys belong
        // to the terminal and it opens no dock context menu, so those buttons
        // plus `remote_ops_row` are its route to the operations.
        if !matches!(surface, SftpSurface::Dock) {
            let (status_text, tone) = if sftp.available {
                (i18n::t("Connected").to_owned(), SftpStatusTone::Ready)
            } else {
                (i18n::t("Disconnected").to_owned(), SftpStatusTone::Idle)
            };
            let status_hint: SharedString = sftp_tr("SFTP session status").into();
            let upload_hint: SharedString = sftp_tr(gates.upload.hint).into();
            let download_hint: SharedString = sftp_tr(gates.download.hint).into();
            // Hidden local pane: the Host resolves an empty target to the
            // default download directory instead of the (invisible) local path.
            let download_dir = if show_local {
                sftp.local.path_text.clone()
            } else {
                String::new()
            };
            let toolbar = div()
                .id(scope.id("sftp-toolbar"))
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .h(px(30.0))
                .flex_none()
                .px_2()
                .border_b_1()
                .border_color(theme.border)
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(10.0))
                        .child(
                            div()
                                .size(px(6.0))
                                .rounded(px(3.0))
                                .bg(tone_color(theme, tone)),
                        ),
                )
                .child(
                    div()
                        .id(scope.id("sftp-session-status"))
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(match tone {
                            SftpStatusTone::Failed => theme.critical,
                            SftpStatusTone::Ready => theme.text_secondary,
                            SftpStatusTone::Idle => theme.text_muted,
                        })
                        .aria_label(SharedString::from(status_text.clone()))
                        .aria_description(status_hint)
                        .child(SharedString::from(status_text)),
                )
                .child(sftp_icon_action_button(
                    scope.id("sftp-upload-selected"),
                    "upload",
                    SharedString::from(sftp_tr("Upload Selected")),
                    upload_hint,
                    theme,
                    gates.upload.enabled,
                    upload_selected_action(),
                    surface,
                    cx,
                    26.0,
                ))
                .child(sftp_icon_action_button(
                    scope.id("sftp-download-selected"),
                    "download",
                    SharedString::from(sftp_tr("Download Selected")),
                    download_hint,
                    theme,
                    gates.download.enabled,
                    download_selected_action(&download_dir),
                    surface,
                    cx,
                    26.0,
                ));
            body = body.child(toolbar);
        }
        // Split leaf: keys belong to the terminal, so its focused ops stay
        // reachable as icon-only buttons (the dock has no permanent row-action
        // strip; row-level actions live in its right-click menu).
        if allow_remote_ops && !matches!(surface, SftpSurface::Dock) {
            body = body.child(remote_ops_row(theme, &gates, &scope, cx));
        }

        if !show_local {
            // Local directory hidden: only the remote pane, filling the width
            // (Wide) or height (Stacked).
            body = body.child(
                remote_pane(
                    theme,
                    sftp,
                    mode,
                    remote_focused,
                    &self.sftp_panel,
                    &scope,
                    cx,
                )
                .flex_1()
                .min_w_0()
                .min_h_0(),
            );
        } else if sftp.local.collapsed {
            if mode.is_stacked() {
                body = body
                    .child(collapsed_local_column(theme, mode, &scope, cx))
                    .child(
                        remote_pane(
                            theme,
                            sftp,
                            mode,
                            remote_focused,
                            &self.sftp_panel,
                            &scope,
                            cx,
                        )
                        .flex_1()
                        .min_h_0(),
                    );
            } else {
                body = body.child(
                    div()
                        .flex()
                        .flex_row()
                        .flex_1()
                        .min_h_0()
                        .min_w_0()
                        .child(collapsed_local_column(theme, mode, &scope, cx))
                        .child(
                            remote_pane(
                                theme,
                                sftp,
                                mode,
                                remote_focused,
                                &self.sftp_panel,
                                &scope,
                                cx,
                            )
                            .flex_1()
                            .min_w_0()
                            .min_h_0(),
                        ),
                );
            }
        } else if mode.is_stacked() {
            body = body
                .child(
                    local_pane(
                        theme,
                        sftp,
                        mode,
                        local_focused,
                        &self.sftp_panel,
                        &scope,
                        cx,
                    )
                    .flex_1()
                    .min_h_0(),
                )
                .child(
                    remote_pane(
                        theme,
                        sftp,
                        mode,
                        remote_focused,
                        &self.sftp_panel,
                        &scope,
                        cx,
                    )
                    .flex_1()
                    .min_h_0(),
                );
        } else {
            body = body.child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .child(
                        local_pane(
                            theme,
                            sftp,
                            mode,
                            local_focused,
                            &self.sftp_panel,
                            &scope,
                            cx,
                        )
                        .flex_1()
                        .min_w_0()
                        .min_h_0(),
                    )
                    .child(
                        remote_pane(
                            theme,
                            sftp,
                            mode,
                            remote_focused,
                            &self.sftp_panel,
                            &scope,
                            cx,
                        )
                        .flex_1()
                        .min_w_0()
                        .min_h_0(),
                    ),
            );
        }

        // The bottom strip is either the Host-projected remote-edit bar
        // (active session with Save/Cancel, or the loading indicator with the
        // Host's loading_text) or a problem hint (listing error / SFTP not
        // ready). Routine selection summaries no longer take a row.
        let remote_edit = remote_edit_state(sftp);
        let mut body = if matches!(remote_edit, RemoteEditState::Hidden) {
            // The bottom strip is reserved for a real problem (listing error
            // or SFTP being unavailable). The routine selection summary is
            // already covered by the pane headers and only wasted a row.
            if !sftp.listing_error_text.trim().is_empty() || !sftp.available {
                let hint = footer_hint(sftp, &gates);
                body.child(
                    div()
                        .id(scope.id("sftp-footer"))
                        .flex()
                        .flex_row()
                        .items_center()
                        .h(px(24.0))
                        .flex_none()
                        .w_full()
                        .px_2()
                        .border_t_1()
                        .border_color(theme.border)
                        .child(
                            div()
                                .id(scope.id("sftp-footer-hint"))
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.0))
                                .text_color(theme.text_muted)
                                .aria_label(SharedString::from(hint.clone()))
                                .child(SharedString::from(hint)),
                        ),
                )
            } else {
                body
            }
        } else {
            body.child(remote_edit_bar(
                theme,
                &remote_edit,
                remote_edit_save_pending,
                &scope,
                cx,
            ))
        };

        // Dock right-click menu layer: a transparent full-window scrim plus the
        // anchored card, both painted through `deferred` + `anchored` so the
        // dock's `overflow_hidden` cannot clip them. Only opacity animates
        // (`fade_popup_in` / `fade_popup_out`); the closed snapshot is a
        // non-interactive fade-out ghost dropped after `CLOSE_MS`.
        if matches!(surface, SftpSurface::Dock) {
            self.sync_sftp_row_menu_fade(cx);
            self.prune_sftp_row_menu(sftp, body_focused);
            let reduce_motion = self.state().settings.reduce_motion;
            let dialog_open = sftp.subdialog_visible() || self.sftp_panel.local_dialog_visible();
            if let Some(closing) = self.sftp_panel.row_menu_closing.clone() {
                // The ghost fades out over the dock only; a dialog that just
                // opened from a menu entry must not be covered by it.
                if !reduce_motion && !dialog_open {
                    body = body.child(self.sftp_row_menu_layer(
                        sftp,
                        &closing,
                        theme,
                        Some(self.sftp_panel.row_menu_close_serial),
                        cx,
                    ));
                }
            }
            if let Some(menu) = self.sftp_panel.row_menu.clone() {
                body = body
                    .child(sftp_row_menu_scrim(&menu, cx))
                    .child(self.sftp_row_menu_layer(sftp, &menu, theme, None, cx));
            }
        }
        // Window pointer probe for column-boundary drags: its capture-phase
        // listeners are inert unless a drag is in flight, and are always
        // painted so a quick press/release is never missed. Invisible and
        // hitbox-free, so it never covers the header handles.
        body = body.child(self.sftp_column_drag_probe(cx));
        body
    }
}

impl ShellView {
    /// Right-click on a remote/local row: focus the pane, make the clicked row
    /// the Host selection (keeping an existing multi-selection when the row is
    /// part of it) and open the local context menu at the pointer.
    ///
    /// Only the dock opens the menu: a split leaf has no SFTP key routing
    /// (Esc belongs to the terminal), so there a right-click just selects the
    /// row like a left click.
    #[allow(clippy::too_many_arguments)]
    fn sftp_open_row_menu(
        &mut self,
        surface: SftpSurface,
        side: SftpPane,
        index: i32,
        anchor_x: f32,
        anchor_y: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sftp = self.state().sftp.clone();
        self.sftp_prepare_pointer(surface, Some(side), window, cx);
        if !matches!(surface, SftpSurface::Dock) {
            self.dispatch(select_row_action(side, index, false, false), window, cx);
            return;
        }
        let viewport = window.viewport_size();
        let viewport_width = viewport.width.as_f32();
        let viewport_height = viewport.height.as_f32();
        let anchor = |target: SftpRowMenuTarget| SftpRowMenu {
            target,
            anchor_x,
            anchor_y,
            viewport_width,
            viewport_height,
        };
        match side {
            SftpPane::Remote => {
                let Some(row) = sftp_menu_row_at(&sftp.rows, index) else {
                    return;
                };
                if row.is_parent {
                    // The synthetic `..` row is navigation, not an operation
                    // target: right-clicking it behaves like the blank area.
                    if sftp.selected_count > 0 {
                        self.dispatch(
                            select_row_action(SftpPane::Remote, -1, false, false),
                            window,
                            cx,
                        );
                    }
                    self.sftp_panel
                        .open_row_menu(anchor(SftpRowMenuTarget::RemoteBlank));
                } else {
                    let path = row.path_text.clone();
                    let in_multi =
                        sftp.selected_count > 1 && (row.selected || sftp.selected_index == index);
                    if in_multi {
                        self.sftp_panel
                            .open_row_menu(anchor(SftpRowMenuTarget::RemoteMulti { index, path }));
                    } else {
                        let already = sftp.selected_count == 1 && sftp.selection_key_text == path;
                        if !already {
                            self.dispatch(
                                select_row_action(SftpPane::Remote, index, false, false),
                                window,
                                cx,
                            );
                        }
                        let target = if row.is_dir {
                            SftpRowMenuTarget::RemoteDir { index, path }
                        } else {
                            SftpRowMenuTarget::RemoteFile { index, path }
                        };
                        self.sftp_panel.open_row_menu(anchor(target));
                    }
                }
            }
            SftpPane::Local => {
                let Some(row) = sftp_menu_row_at(&sftp.local.rows, index) else {
                    return;
                };
                if row.is_parent {
                    if sftp.local.selected_count > 0 {
                        self.dispatch(
                            select_row_action(SftpPane::Local, -1, false, false),
                            window,
                            cx,
                        );
                    }
                    self.sftp_panel
                        .open_row_menu(anchor(SftpRowMenuTarget::LocalBlank));
                } else {
                    let path = row.path_text.clone();
                    let already =
                        sftp.local.selected_count == 1 && sftp.local.selection_key_text == path;
                    if !already {
                        self.dispatch(
                            select_row_action(SftpPane::Local, index, false, false),
                            window,
                            cx,
                        );
                    }
                    self.sftp_panel
                        .open_row_menu(anchor(SftpRowMenuTarget::LocalRow {
                            index,
                            path,
                            is_dir: row.is_dir,
                        }));
                }
            }
        }
        cx.notify();
    }

    /// Right-click on a blank area (pane/list background, headers, empty
    /// state): clear the pane selection through the Host (negative index, the
    /// documented blank-area signal) and open the blank-area menu.
    fn sftp_open_blank_menu(
        &mut self,
        side: SftpPane,
        anchor_x: f32,
        anchor_y: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sftp = self.state().sftp.clone();
        self.sftp_prepare_pointer(SftpSurface::Dock, Some(side), window, cx);
        let selected = match side {
            SftpPane::Remote => sftp.selected_count > 0,
            SftpPane::Local => sftp.local.selected_count > 0,
        };
        if selected {
            self.dispatch(select_row_action(side, -1, false, false), window, cx);
        }
        let viewport = window.viewport_size();
        let target = match side {
            SftpPane::Remote => SftpRowMenuTarget::RemoteBlank,
            SftpPane::Local => SftpRowMenuTarget::LocalBlank,
        };
        self.sftp_panel.open_row_menu(SftpRowMenu {
            target,
            anchor_x,
            anchor_y,
            viewport_width: viewport.width.as_f32(),
            viewport_height: viewport.height.as_f32(),
        });
        cx.notify();
    }

    /// Execute one entry of the open right-click menu. The menu closes first,
    /// then the pure gate is re-checked against the latest Host projection so
    /// a click can never act on a stale selection. Every entry reuses the
    /// existing Host call / prompt / confirmation path.
    fn sftp_row_menu_action(
        &mut self,
        action: SftpRowMenuAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = self.sftp_panel.row_menu.clone() else {
            return;
        };
        self.sftp_panel.close_row_menu();
        cx.notify();
        let sftp = self.state().sftp.clone();
        let Some(item) = sftp_row_menu_items(&sftp, &menu)
            .into_iter()
            .find(|item| item.action == action)
        else {
            return;
        };
        if !item.gate.enabled {
            return;
        }
        let local_scope = menu.target.is_local();
        let download_dir = if sftp.shows_local_directory() {
            sftp.local.path_text.clone()
        } else {
            String::new()
        };
        match action {
            SftpRowMenuAction::Open => {
                let (pane, index) = match &menu.target {
                    SftpRowMenuTarget::RemoteFile { index, .. }
                    | SftpRowMenuTarget::RemoteDir { index, .. } => (SftpPane::Remote, *index),
                    SftpRowMenuTarget::LocalRow { index, .. } => (SftpPane::Local, *index),
                    _ => return,
                };
                self.dispatch(activate_row_action(pane, index), window, cx);
            }
            SftpRowMenuAction::EditRemote => self.handle_sftp_op(SftpOp::RemoteEdit, window, cx),
            SftpRowMenuAction::Download => {
                self.dispatch(download_selected_action(&download_dir), window, cx);
            }
            SftpRowMenuAction::NewFolder => self.handle_sftp_op(SftpOp::NewFolder, window, cx),
            SftpRowMenuAction::Rename => self.handle_sftp_op(SftpOp::Rename, window, cx),
            SftpRowMenuAction::Delete => self.handle_sftp_op(SftpOp::Delete, window, cx),
            SftpRowMenuAction::Chmod => self.dispatch(open_chmod_action(), window, cx),
            SftpRowMenuAction::Properties => self.dispatch(open_properties_action(), window, cx),
            SftpRowMenuAction::Refresh => {
                let pane = if local_scope {
                    SftpPane::Local
                } else {
                    SftpPane::Remote
                };
                self.dispatch(refresh_action(pane), window, cx);
            }
            SftpRowMenuAction::ToggleHidden => {
                let pane = if local_scope {
                    SftpPane::Local
                } else {
                    SftpPane::Remote
                };
                self.dispatch(toggle_hidden_action(pane), window, cx);
            }
            SftpRowMenuAction::Parent => {
                self.dispatch(parent_action(SftpPane::Remote), window, cx);
            }
            SftpRowMenuAction::Home => {
                let pane = if local_scope {
                    SftpPane::Local
                } else {
                    SftpPane::Remote
                };
                self.dispatch(home_action(pane), window, cx);
            }
            SftpRowMenuAction::Upload => {
                self.dispatch(upload_selected_action(), window, cx);
            }
            SftpRowMenuAction::MoveToRemote => {
                self.dispatch(sftp_menu_action("move-selection", true), window, cx);
            }
            SftpRowMenuAction::Copy => {
                self.dispatch(sftp_menu_action("copy", local_scope), window, cx);
            }
            SftpRowMenuAction::Paste => {
                let host_action = if local_scope {
                    "paste-into-local"
                } else {
                    "paste-into-remote"
                };
                self.dispatch(sftp_menu_action(host_action, local_scope), window, cx);
            }
            SftpRowMenuAction::CopyPath => {
                // The path text is already projected by the Host; the Shell
                // owns the OS clipboard. A real Host status confirms the copy.
                let text = match &menu.target {
                    SftpRowMenuTarget::RemoteBlank => sftp.path_text.clone(),
                    SftpRowMenuTarget::LocalBlank => sftp.local.path_text.clone(),
                    SftpRowMenuTarget::LocalRow { path, .. } => {
                        if sftp.local.selection_key_text.is_empty() {
                            path.clone()
                        } else {
                            sftp.local.selection_key_text.clone()
                        }
                    }
                    SftpRowMenuTarget::RemoteMulti { .. } => sftp.selection_key_text.clone(),
                    SftpRowMenuTarget::RemoteFile { path, .. }
                    | SftpRowMenuTarget::RemoteDir { path, .. } => {
                        if sftp.selection_key_text.is_empty() {
                            path.clone()
                        } else {
                            sftp.selection_key_text.clone()
                        }
                    }
                };
                let text = text.trim_end_matches('\n').to_owned();
                if text.is_empty() {
                    return;
                }
                let count = text.lines().count().max(1);
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                let (kind, message, param) = if local_scope {
                    if count > 1 {
                        (
                            "local-copied-paths",
                            format!("Copied {count} local paths."),
                            count.to_string(),
                        )
                    } else {
                        (
                            "local-copied-path",
                            format!("Copied `{text}`."),
                            text.clone(),
                        )
                    }
                } else if count > 1 {
                    (
                        "sftp-copied-paths",
                        format!("Copied {count} remote paths."),
                        count.to_string(),
                    )
                } else {
                    (
                        "sftp-copied-path",
                        format!("Copied `{text}`."),
                        text.clone(),
                    )
                };
                self.dispatch(set_status_kind_action(kind, &message, &param), window, cx);
            }
        }
    }

    /// Drop the menu when the Host/local dialog took over, the target row
    /// vanished (refresh / navigation), the selection it was opened for is
    /// gone, or the dock lost keyboard focus.
    fn prune_sftp_row_menu(&mut self, sftp: &SftpView, focused: bool) {
        let keep = {
            let Some(menu) = self.sftp_panel.row_menu.as_ref() else {
                return;
            };
            let dialog_open = sftp.subdialog_visible() || self.sftp_panel.local_dialog_visible();
            if !focused || dialog_open {
                false
            } else {
                match &menu.target {
                    SftpRowMenuTarget::RemoteFile { index, path } => {
                        sftp_menu_row_at(&sftp.rows, *index).is_some_and(|row| {
                            !row.is_parent && !row.is_dir && row.path_text == *path
                        })
                    }
                    SftpRowMenuTarget::RemoteDir { index, path } => {
                        sftp_menu_row_at(&sftp.rows, *index).is_some_and(|row| {
                            !row.is_parent && row.is_dir && row.path_text == *path
                        })
                    }
                    SftpRowMenuTarget::RemoteMulti { index, path } => {
                        sftp.selected_count > 1
                            && sftp_menu_row_at(&sftp.rows, *index)
                                .is_some_and(|row| row.path_text == *path)
                            && sftp
                                .selection_key_text
                                .split('\n')
                                .any(|selected| selected == path)
                    }
                    SftpRowMenuTarget::LocalRow { index, path, .. } => {
                        sftp_menu_row_at(&sftp.local.rows, *index)
                            .is_some_and(|row| !row.is_parent && row.path_text == *path)
                    }
                    SftpRowMenuTarget::RemoteBlank | SftpRowMenuTarget::LocalBlank => true,
                }
            }
        };
        if !keep {
            self.sftp_panel.close_row_menu();
        }
    }

    /// Arm the single `CLOSE_MS` deadline for the row menu's fade-out ghost.
    /// The logical close already happened (`row_menu` is `None`); this only
    /// drops the non-interactive snapshot at the deadline. A new close gets a
    /// fresh serial; `reduce_motion` drops the snapshot immediately.
    fn sync_sftp_row_menu_fade(&mut self, cx: &mut Context<Self>) {
        let reduce_motion = self.state().settings.reduce_motion;
        if reduce_motion {
            self.sftp_panel.clear_row_menu_closing();
            self.sftp_panel.row_menu_fade_armed = 0;
            return;
        }
        let Some(serial) = self.sftp_panel.row_menu_closing_serial() else {
            return;
        };
        if self.sftp_panel.row_menu_fade_armed == serial {
            return;
        }
        self.sftp_panel.row_menu_fade_armed = serial;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(crate::view::motion::close_duration())
                .await;
            this.update(cx, |this, cx| {
                if this.sftp_panel.row_menu_closing_serial() == Some(serial) {
                    this.sftp_panel.clear_row_menu_closing();
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Deferred, anchored card for the live menu or its non-interactive
    /// fade-out ghost. Only opacity animates (`fade_popup_in` /
    /// `fade_popup_out`), never position or scale.
    fn sftp_row_menu_layer(
        &self,
        sftp: &SftpView,
        menu: &SftpRowMenu,
        theme: &Theme,
        closing_serial: Option<u64>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let items = sftp_row_menu_items(sftp, menu);
        let (x, y) = sftp_row_menu_origin(menu, sftp_row_menu_height(&items));
        let interactive = closing_serial.is_none();
        let card = sftp_row_menu_card(theme, menu, &items, interactive, cx);
        let reduce_motion = self.state().settings.reduce_motion;
        let faded: AnyElement = match closing_serial {
            None => crate::view::motion::fade_popup_in(
                card,
                format!(
                    "sftp-row-menu-fade-{}",
                    self.sftp_panel.row_menu_close_serial
                ),
                reduce_motion,
            ),
            Some(serial) => crate::view::motion::fade_popup_out(
                card,
                crate::view::motion::enter_id(format!("sftp-row-menu-fade-out-{serial}")),
                reduce_motion,
            ),
        };
        deferred(anchored().position(gpui::point(px(x), px(y))).child(faded))
            .with_priority(11)
            .into_any_element()
    }
}

/// Transparent full-window click-catcher behind the open row menu: a left or
/// right click outside the card dismisses the menu without reaching the dock
/// behind it.
fn sftp_row_menu_scrim(menu: &SftpRowMenu, cx: &mut Context<ShellView>) -> AnyElement {
    let scrim = div()
        .id("sftp-row-menu-scrim")
        .occlude()
        .w(px(menu.viewport_width.max(1.0)))
        .h(px(menu.viewport_height.max(1.0)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _ev, _window, cx| {
                cx.stop_propagation();
                this.sftp_panel.close_row_menu();
                cx.notify();
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, _ev, _window, cx| {
                cx.stop_propagation();
                this.sftp_panel.close_row_menu();
                cx.notify();
            }),
        )
        .on_mouse_down(
            MouseButton::Middle,
            cx.listener(|_this, _ev, _window, cx| {
                cx.stop_propagation();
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

/// Estimated height of the context-menu card, used only to keep it inside the
/// viewport. Mirrors the card's `p_1` (8 px), 26 px rows, `gap_0p5` (2 px
/// between every pair of children) and separators (`my_0p5` 2 px + 1 px line +
/// 2 px gap = 7 px), so the bottom-edge clamp does not leave the card hanging
/// past the viewport and flipping it unexpectedly. Overestimating is harmless.
fn sftp_row_menu_height(items: &[SftpMenuItem]) -> f32 {
    let mut height = 8.0;
    for item in items {
        if item.separator_before {
            height += 7.0;
        }
        height += 26.0;
    }
    height + items.len().saturating_sub(1) as f32 * 2.0
}

/// Window-space top-left of the menu card. The pointer anchor captured by the
/// right-click handler (`MouseDownEvent::position`, window / client logical
/// px) is kept exactly whenever the whole card fits; near the right / bottom
/// edge it is clamped into the viewport by the shared `context_menu_origin`
/// math (8 px margin) every other local row / blank menu uses, so the card
/// never leaves the window.
fn sftp_row_menu_origin(menu: &SftpRowMenu, height: f32) -> (f32, f32) {
    context_menu_origin(
        (menu.anchor_x, menu.anchor_y),
        (SFTP_ROW_MENU_WIDTH, height.max(0.0)),
        (menu.viewport_width, menu.viewport_height),
    )
}

/// The floating card. `interactive == false` builds the non-interactive
/// fade-out ghost: same visuals, no occluder / listeners / accessibility
/// nodes.
fn sftp_row_menu_card(
    theme: &Theme,
    menu: &SftpRowMenu,
    items: &[SftpMenuItem],
    interactive: bool,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let mut card = div()
        .id(if interactive {
            "sftp-row-menu"
        } else {
            "sftp-row-menu-closing"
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
        .w(px(SFTP_ROW_MENU_WIDTH))
        .flex()
        .flex_col()
        .gap_0p5()
        .p_1()
        .rounded_md()
        .border_1()
        .border_color(theme.menu_border)
        .bg(theme.menu_bg)
        .shadow_lg();
    for item in items {
        if item.separator_before {
            card = card.child(div().h(px(1.0)).w_full().my_0p5().bg(theme.border));
        }
        card = card.child(sftp_row_menu_item(
            theme,
            &menu.target,
            item,
            interactive,
            cx,
        ));
    }
    card
}

/// One entry of the context menu. Enabled entries carry a hover surface and
/// a click listener; disabled entries stay in the accessibility tree with
/// their reason as description + tooltip and never dispatch.
fn sftp_row_menu_item(
    theme: &Theme,
    target: &SftpRowMenuTarget,
    item: &SftpMenuItem,
    interactive: bool,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let action = item.action;
    let enabled = item.gate.enabled;
    let label = sftp_tr(action.label(target));
    let hint: SharedString = sftp_tr(item.gate.hint).into();
    let id = SharedString::from(format!(
        "{}{}",
        if interactive {
            "sftp-row-menu-"
        } else {
            "sftp-row-menu-closing-"
        },
        action.id()
    ));
    let label_color = if !enabled {
        theme.text_disabled
    } else if item.danger {
        theme.critical
    } else {
        theme.text_primary
    };
    let icon_color = if !enabled {
        theme.text_disabled
    } else if item.danger {
        theme.critical
    } else {
        theme.text_secondary
    };
    let base = div()
        .id(id)
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .w_full()
        .h(px(26.0))
        .flex_none()
        .px_2()
        .rounded_sm()
        .text_xs()
        .text_color(label_color)
        .child(icons::icon(action.icon(target), 13.0, icon_color))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(SharedString::from(label)),
        );
    if !interactive {
        return if enabled { base } else { base.opacity(0.5) };
    }
    let base = base
        .role(Role::MenuItem)
        .aria_label(SharedString::from(label))
        .aria_description(hint.clone())
        .aria_disabled(!enabled);
    if !enabled {
        return accessibility::with_tooltip(base.cursor_not_allowed().opacity(0.5), hint, theme);
    }
    accessibility::with_tooltip(
        base.cursor_pointer()
            .hover(|style| style.bg(theme.hover_bg))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, window, cx| {
                    cx.stop_propagation();
                    this.sftp_row_menu_action(action, window, cx);
                }),
            ),
        hint,
        theme,
    )
}

/// Remote-operations toolbar entries (Phase 16). Clicking `NewFolder`, `Rename`
/// or `Delete` opens a local modal prompt / destructive confirm; `RemoteEdit`
/// dispatches `start_sftp_remote_edit` with the selected file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SftpOp {
    NewFolder,
    Rename,
    Delete,
    RemoteEdit,
}

impl SftpOp {
    pub const ALL: [SftpOp; 4] = [
        SftpOp::NewFolder,
        SftpOp::Rename,
        SftpOp::Delete,
        SftpOp::RemoteEdit,
    ];

    pub fn id(self) -> &'static str {
        match self {
            SftpOp::NewFolder => "new-folder",
            SftpOp::Rename => "rename",
            SftpOp::Delete => "delete",
            SftpOp::RemoteEdit => "remote-edit",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            SftpOp::NewFolder => "folder",
            SftpOp::Rename => "edit",
            SftpOp::Delete => "trash",
            SftpOp::RemoteEdit => "code",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SftpOp::NewFolder => "New Folder",
            SftpOp::Rename => "Rename",
            SftpOp::Delete => "Delete",
            SftpOp::RemoteEdit => "Edit Remote File",
        }
    }

    /// Enablement + reason for this operation from the pure Host gates.
    pub fn gate(self, gates: &SftpActionGates) -> ActionGate {
        match self {
            SftpOp::NewFolder => gates.new_folder,
            SftpOp::Rename => gates.rename,
            SftpOp::Delete => gates.delete,
            SftpOp::RemoteEdit => gates.remote_edit,
        }
    }
}

// ---------------------------------------------------------------------------
// Right-click context menu (remote / local row and blank area)
// ---------------------------------------------------------------------------

/// What an open SFTP right-click menu targets. Rows are remembered by their
/// Host visible-row index + path (identity), never by a stale label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SftpRowMenuTarget {
    RemoteFile {
        index: i32,
        path: String,
    },
    RemoteDir {
        index: i32,
        path: String,
    },
    /// Right-click on one row that is part of a multi-selection: the existing
    /// Host selection is kept and the multi actions are offered.
    RemoteMulti {
        index: i32,
        path: String,
    },
    RemoteBlank,
    LocalRow {
        index: i32,
        path: String,
        is_dir: bool,
    },
    LocalBlank,
}

impl SftpRowMenuTarget {
    fn is_local(&self) -> bool {
        matches!(
            self,
            SftpRowMenuTarget::LocalRow { .. } | SftpRowMenuTarget::LocalBlank
        )
    }
}

/// Local right-click menu state: target + window-space anchor and viewport
/// size (logical px). Painted through `deferred` + `anchored` so the scrim and
/// the menu cover the whole window above the dock, with an opacity-only fade.
#[derive(Debug, Clone, PartialEq)]
pub struct SftpRowMenu {
    pub target: SftpRowMenuTarget,
    pub anchor_x: f32,
    pub anchor_y: f32,
    pub viewport_width: f32,
    pub viewport_height: f32,
}

/// One entry of the SFTP right-click menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SftpRowMenuAction {
    Open,
    EditRemote,
    Download,
    NewFolder,
    Rename,
    Delete,
    Chmod,
    Copy,
    CopyPath,
    Paste,
    Properties,
    Refresh,
    ToggleHidden,
    Parent,
    Home,
    Upload,
    MoveToRemote,
}

impl SftpRowMenuAction {
    /// Stable element-id suffix (also used by tests / accessibility).
    pub fn id(self) -> &'static str {
        match self {
            SftpRowMenuAction::Open => "open",
            SftpRowMenuAction::EditRemote => "edit-remote",
            SftpRowMenuAction::Download => "download",
            SftpRowMenuAction::NewFolder => "new-folder",
            SftpRowMenuAction::Rename => "rename",
            SftpRowMenuAction::Delete => "delete",
            SftpRowMenuAction::Chmod => "chmod",
            SftpRowMenuAction::Copy => "copy",
            SftpRowMenuAction::CopyPath => "copy-path",
            SftpRowMenuAction::Paste => "paste",
            SftpRowMenuAction::Properties => "properties",
            SftpRowMenuAction::Refresh => "refresh",
            SftpRowMenuAction::ToggleHidden => "toggle-hidden",
            SftpRowMenuAction::Parent => "parent",
            SftpRowMenuAction::Home => "home",
            SftpRowMenuAction::Upload => "upload",
            SftpRowMenuAction::MoveToRemote => "move-to-remote",
        }
    }

    /// Visible label, resolved through `sftp_tr` (shared i18n catalog). The
    /// target decides between the singular / plural / current-path wording.
    pub fn label(self, target: &SftpRowMenuTarget) -> &'static str {
        match self {
            SftpRowMenuAction::Open => "Open",
            SftpRowMenuAction::EditRemote => "Edit Remote File",
            SftpRowMenuAction::Download => {
                if matches!(target, SftpRowMenuTarget::RemoteMulti { .. }) {
                    "Download Selected"
                } else {
                    "Download"
                }
            }
            SftpRowMenuAction::NewFolder => "New Folder",
            SftpRowMenuAction::Rename => "Rename...",
            SftpRowMenuAction::Delete => {
                if matches!(target, SftpRowMenuTarget::RemoteMulti { .. }) {
                    "Delete Selected"
                } else {
                    "Delete..."
                }
            }
            SftpRowMenuAction::Chmod => {
                if matches!(target, SftpRowMenuTarget::RemoteMulti { .. }) {
                    "Change Permissions for Selection"
                } else {
                    "Change Permissions"
                }
            }
            SftpRowMenuAction::Copy => "Copy",
            SftpRowMenuAction::CopyPath => match target {
                SftpRowMenuTarget::RemoteFile { .. } | SftpRowMenuTarget::RemoteDir { .. } => {
                    "Copy Remote Path"
                }
                SftpRowMenuTarget::RemoteMulti { .. } => "Copy Remote Paths",
                SftpRowMenuTarget::LocalRow { .. } => "Copy Path",
                SftpRowMenuTarget::RemoteBlank | SftpRowMenuTarget::LocalBlank => {
                    "Copy Current Path"
                }
            },
            SftpRowMenuAction::Paste => "Paste",
            SftpRowMenuAction::Properties => "Properties",
            SftpRowMenuAction::Refresh => "Refresh",
            SftpRowMenuAction::ToggleHidden => "Show hidden files",
            SftpRowMenuAction::Parent => "Parent directory",
            SftpRowMenuAction::Home => {
                if matches!(target, SftpRowMenuTarget::LocalBlank) {
                    "Home directory"
                } else {
                    "Root directory (/)"
                }
            }
            SftpRowMenuAction::Upload => "Upload to Remote",
            SftpRowMenuAction::MoveToRemote => "Move to Remote",
        }
    }

    /// Leading icon name (asset `icons/<name>.svg`).
    pub fn icon(self, target: &SftpRowMenuTarget) -> &'static str {
        match self {
            SftpRowMenuAction::Open => {
                let dir = matches!(
                    target,
                    SftpRowMenuTarget::RemoteDir { .. }
                        | SftpRowMenuTarget::LocalRow { is_dir: true, .. }
                );
                if dir {
                    "folder"
                } else {
                    "file"
                }
            }
            SftpRowMenuAction::EditRemote => "code",
            SftpRowMenuAction::Download => "download",
            SftpRowMenuAction::NewFolder => "folder",
            SftpRowMenuAction::Rename => "edit",
            SftpRowMenuAction::Delete => "trash",
            SftpRowMenuAction::Chmod => "shield",
            SftpRowMenuAction::Copy | SftpRowMenuAction::CopyPath => "copy",
            SftpRowMenuAction::Paste => "paste",
            SftpRowMenuAction::Properties => "file",
            SftpRowMenuAction::Refresh => "refresh",
            SftpRowMenuAction::ToggleHidden => "eye",
            SftpRowMenuAction::Parent => "up",
            SftpRowMenuAction::Home => "home",
            SftpRowMenuAction::Upload | SftpRowMenuAction::MoveToRemote => "upload",
        }
    }
}

/// One rendered menu entry: the action, its pure Host-projection gate (the
/// same `ActionGate` the toolbar uses), whether it is destructive and whether
/// a separator is drawn above it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SftpMenuItem {
    pub action: SftpRowMenuAction,
    pub gate: ActionGate,
    pub danger: bool,
    pub separator_before: bool,
}

fn menu_gate(enabled: bool, hint: &'static str) -> ActionGate {
    ActionGate { enabled, hint }
}

/// `gate` enabled only when `also` holds; the disabled hint stays the gate's
/// own reason.
fn require_gate(gate: ActionGate, also: bool) -> ActionGate {
    ActionGate {
        enabled: gate.enabled && also,
        hint: gate.hint,
    }
}

fn menu_item(
    action: SftpRowMenuAction,
    gate: ActionGate,
    danger: bool,
    separator_before: bool,
) -> SftpMenuItem {
    SftpMenuItem {
        action,
        gate,
        danger,
        separator_before,
    }
}

/// The Host selection is exactly this single remote row.
fn remote_row_selected(sftp: &SftpView, path: &str) -> bool {
    !path.is_empty() && sftp.selected_count == 1 && sftp.selection_key_text == path
}

/// The Host local selection is exactly this single local row.
fn local_row_selected(sftp: &SftpView, path: &str) -> bool {
    !path.is_empty() && sftp.local.selected_count == 1 && sftp.local.selection_key_text == path
}

/// Visible row at a Host row index (negative / out-of-range = no row).
fn sftp_menu_row_at(rows: &[FileRowData], index: i32) -> Option<&FileRowData> {
    usize::try_from(index)
        .ok()
        .and_then(|index| rows.get(index))
}

/// Entries of the SFTP right-click menu for the right-clicked target, derived
/// purely from the Host projection (availability, selection, counts, in-app
/// clipboard count, active remote edit) and the existing `action_gates`.
/// Selection-dependent entries stay disabled until the Host projection
/// confirms the right-clicked row is the selection, so a menu click can never
/// act on a different entry.
pub fn sftp_row_menu_items(sftp: &SftpView, menu: &SftpRowMenu) -> Vec<SftpMenuItem> {
    let gates = action_gates(sftp);
    let clipboard_ready = sftp.clipboard_count > 0;
    match &menu.target {
        SftpRowMenuTarget::RemoteFile { path, .. } => {
            let here = remote_row_selected(sftp, path);
            let open = require_gate(gates.remote_edit, here);
            let download = require_gate(gates.download, here);
            let rename = require_gate(gates.rename, here);
            let delete = require_gate(gates.delete, here);
            let chmod = require_gate(gates.chmod, here);
            let properties = require_gate(gates.properties, here);
            let copy = menu_gate(
                sftp.available && here,
                "Copy the selected entries to the file clipboard.",
            );
            let copy_path = menu_gate(
                sftp.available && here && !path.trim().is_empty(),
                "Copy the selected remote path to the clipboard.",
            );
            vec![
                menu_item(SftpRowMenuAction::Open, open, false, false),
                menu_item(SftpRowMenuAction::EditRemote, open, false, false),
                menu_item(SftpRowMenuAction::Download, download, false, false),
                menu_item(SftpRowMenuAction::Rename, rename, false, true),
                menu_item(SftpRowMenuAction::Delete, delete, true, false),
                menu_item(SftpRowMenuAction::Chmod, chmod, false, false),
                menu_item(SftpRowMenuAction::Copy, copy, false, true),
                menu_item(SftpRowMenuAction::CopyPath, copy_path, false, false),
                menu_item(SftpRowMenuAction::Properties, properties, false, true),
            ]
        }
        SftpRowMenuTarget::RemoteDir { path, .. } => {
            let here = remote_row_selected(sftp, path);
            let open = menu_gate(sftp.available && here, "Open the selected remote folder.");
            let download = require_gate(gates.download, here);
            let rename = require_gate(gates.rename, here);
            let delete = require_gate(gates.delete, here);
            let chmod = require_gate(gates.chmod, here);
            let properties = require_gate(gates.properties, here);
            let copy = menu_gate(
                sftp.available && here,
                "Copy the selected entries to the file clipboard.",
            );
            let copy_path = menu_gate(
                sftp.available && here && !path.trim().is_empty(),
                "Copy the selected remote path to the clipboard.",
            );
            vec![
                menu_item(SftpRowMenuAction::Open, open, false, false),
                menu_item(SftpRowMenuAction::Download, download, false, false),
                menu_item(SftpRowMenuAction::NewFolder, gates.new_folder, false, false),
                menu_item(SftpRowMenuAction::Rename, rename, false, true),
                menu_item(SftpRowMenuAction::Delete, delete, true, false),
                menu_item(SftpRowMenuAction::Chmod, chmod, false, false),
                menu_item(SftpRowMenuAction::Copy, copy, false, true),
                menu_item(SftpRowMenuAction::CopyPath, copy_path, false, false),
                menu_item(SftpRowMenuAction::Properties, properties, false, true),
            ]
        }
        SftpRowMenuTarget::RemoteMulti { .. } => {
            let copy = menu_gate(
                sftp.available,
                "Copy the selected entries to the file clipboard.",
            );
            let copy_path = menu_gate(
                sftp.available && !sftp.selection_key_text.trim().is_empty(),
                "Copy the selected remote paths to the clipboard.",
            );
            vec![
                menu_item(SftpRowMenuAction::Download, gates.download, false, false),
                menu_item(SftpRowMenuAction::Delete, gates.delete, true, false),
                menu_item(SftpRowMenuAction::Chmod, gates.chmod, false, false),
                menu_item(SftpRowMenuAction::Copy, copy, false, true),
                menu_item(SftpRowMenuAction::CopyPath, copy_path, false, false),
            ]
        }
        SftpRowMenuTarget::RemoteBlank => {
            let paste = if !sftp.available {
                menu_gate(false, "Connect SFTP before pasting.")
            } else if !clipboard_ready {
                menu_gate(false, "The file clipboard is empty. Copy files first.")
            } else {
                menu_gate(
                    true,
                    "Paste the file clipboard into the current remote directory.",
                )
            };
            vec![
                menu_item(SftpRowMenuAction::NewFolder, gates.new_folder, false, false),
                menu_item(
                    SftpRowMenuAction::Refresh,
                    menu_gate(sftp.available, "Refresh the remote SFTP listing."),
                    false,
                    false,
                ),
                menu_item(
                    SftpRowMenuAction::ToggleHidden,
                    menu_gate(true, "Toggle hidden files in the remote pane."),
                    false,
                    false,
                ),
                menu_item(
                    SftpRowMenuAction::CopyPath,
                    menu_gate(
                        !sftp.path_text.trim().is_empty(),
                        "Copy the current remote path to the clipboard.",
                    ),
                    false,
                    true,
                ),
                menu_item(SftpRowMenuAction::Paste, paste, false, false),
                menu_item(
                    SftpRowMenuAction::Parent,
                    menu_gate(sftp.available, "Go to the parent folder."),
                    false,
                    true,
                ),
                menu_item(
                    SftpRowMenuAction::Home,
                    menu_gate(sftp.available, "Go to the remote root directory."),
                    false,
                    false,
                ),
            ]
        }
        SftpRowMenuTarget::LocalRow { path, is_dir, .. } => {
            let here = local_row_selected(sftp, path);
            let mut items = Vec::new();
            if *is_dir {
                items.push(menu_item(
                    SftpRowMenuAction::Open,
                    menu_gate(sftp.local.is_usable(), "Open the selected local folder."),
                    false,
                    false,
                ));
            }
            items.push(menu_item(
                SftpRowMenuAction::Upload,
                require_gate(gates.upload, here),
                false,
                false,
            ));
            items.push(menu_item(
                SftpRowMenuAction::MoveToRemote,
                menu_gate(
                    gates.upload.enabled && here,
                    "Move the selected local entries to the current remote directory.",
                ),
                false,
                false,
            ));
            items.push(menu_item(
                SftpRowMenuAction::Copy,
                menu_gate(
                    sftp.local.is_usable() && here,
                    "Copy the selected entries to the file clipboard.",
                ),
                false,
                true,
            ));
            items.push(menu_item(
                SftpRowMenuAction::CopyPath,
                menu_gate(
                    here && !path.trim().is_empty(),
                    "Copy the selected local path to the clipboard.",
                ),
                false,
                false,
            ));
            items.push(menu_item(
                SftpRowMenuAction::Refresh,
                menu_gate(true, "Refresh the local listing."),
                false,
                true,
            ));
            items.push(menu_item(
                SftpRowMenuAction::ToggleHidden,
                menu_gate(true, "Toggle hidden files in the local pane."),
                false,
                false,
            ));
            items
        }
        SftpRowMenuTarget::LocalBlank => {
            let paste = if !clipboard_ready {
                menu_gate(false, "The file clipboard is empty. Copy files first.")
            } else {
                menu_gate(
                    true,
                    "Paste the file clipboard into the current local directory.",
                )
            };
            vec![
                menu_item(
                    SftpRowMenuAction::Refresh,
                    menu_gate(true, "Refresh the local listing."),
                    false,
                    false,
                ),
                menu_item(
                    SftpRowMenuAction::ToggleHidden,
                    menu_gate(true, "Toggle hidden files in the local pane."),
                    false,
                    false,
                ),
                menu_item(
                    SftpRowMenuAction::CopyPath,
                    menu_gate(
                        !sftp.local.path_text.trim().is_empty(),
                        "Copy the current local path to the clipboard.",
                    ),
                    false,
                    true,
                ),
                menu_item(
                    SftpRowMenuAction::Home,
                    menu_gate(true, "Go to the home folder."),
                    false,
                    false,
                ),
                menu_item(SftpRowMenuAction::Paste, paste, false, true),
            ]
        }
    }
}

/// Icon-only button for a Phase-16 remote operation (New Folder / Rename /
/// Delete / Edit Remote File): runs the existing local prompt / confirm /
/// Host remote-edit flow through [`ShellView::handle_sftp_op`].
fn sftp_op_icon_button(
    theme: &Theme,
    op: SftpOp,
    gate: ActionGate,
    scope: &SftpRenderScope,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let surface = scope.surface();
    let hint: SharedString = sftp_tr(gate.hint).into();
    icon_action_button_with(
        scope.id(&format!("sftp-op-{}", op.id())),
        op.icon(),
        SharedString::from(sftp_tr(op.label())),
        hint,
        theme,
        gate.enabled,
        move |this, window, cx| {
            this.sftp_prepare_pointer(surface, None, window, cx);
            if matches!(surface, SftpSurface::Dock) {
                this.handle_sftp_op(op, window, cx);
            } else {
                this.handle_sftp_op_dialog(op, window, cx);
            }
        },
        cx,
        26.0,
    )
}

/// Split-leaf remote-operations row: New Folder / Rename / Delete / Remote
/// Edit / Properties / Change Permissions as icon-only buttons with tooltips.
/// The dock offers these row actions from the right-click menu instead; a
/// split leaf keeps them here because its keys belong to the terminal (the
/// dock's Esc-closable menu cannot be used there).
fn remote_ops_row(
    theme: &Theme,
    gates: &SftpActionGates,
    scope: &SftpRenderScope,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let mut row = div()
        .id(scope.id("sftp-remote-ops"))
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .h(px(30.0))
        .flex_none()
        .w_full()
        .px_2()
        .border_b_1()
        .border_color(theme.border);
    for op in SftpOp::ALL {
        row = row.child(sftp_op_icon_button(theme, op, op.gate(gates), scope, cx));
    }
    let surface = scope.surface();
    row.child(sftp_icon_action_button(
        scope.id("sftp-open-properties"),
        "file",
        SharedString::from(sftp_tr("Properties")),
        SharedString::from(sftp_tr(gates.properties.hint)),
        theme,
        gates.properties.enabled,
        open_properties_action(),
        surface,
        cx,
        26.0,
    ))
    .child(sftp_icon_action_button(
        scope.id("sftp-open-chmod"),
        "shield",
        SharedString::from(sftp_tr("Change Permissions")),
        SharedString::from(sftp_tr(gates.chmod.hint)),
        theme,
        gates.chmod.enabled,
        open_chmod_action(),
        surface,
        cx,
        26.0,
    ))
}

/// Bottom strip shown while a Host-projected remote edit is loading or
/// active. Active sessions show the remote <-> local paths and Save Edit /
/// Cancel Edit; loading shows the Host's `sftp_remote_edit_loading_text`.
fn remote_edit_bar(
    theme: &Theme,
    state: &RemoteEditState,
    save_pending: bool,
    scope: &SftpRenderScope,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let mut bar = div()
        .id(scope.id("sftp-remote-edit-bar"))
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .h(px(30.0))
        .flex_none()
        .w_full()
        .px_2()
        .border_t_1()
        .border_color(theme.border)
        .bg(theme.caution.opacity(0.08));
    match state {
        RemoteEditState::Hidden => {}
        RemoteEditState::Loading(text) => {
            bar = bar
                .child(icons::icon("refresh", 14.0, theme.caution))
                .child(
                    div()
                        .id(scope.id("sftp-remote-edit-loading"))
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(theme.caution)
                        .aria_label(SharedString::from(text.clone()))
                        .child(SharedString::from(text.clone())),
                );
        }
        RemoteEditState::Active {
            remote_path,
            local_path,
        } => {
            let text = fill_template(
                sftp_tr("Remote edit: {0} <-> {1}"),
                &[remote_path.as_str(), local_path.as_str()],
            );
            let save_label = SharedString::from(if save_pending {
                sftp_tr("Saving…")
            } else {
                sftp_tr("Save Edit")
            });
            let save_hint = SharedString::from(sftp_tr(
                "Save the edited local file back to the remote path.",
            ));
            let cancel_hint = SharedString::from(if save_pending {
                sftp_tr("Remote edit save is in flight.")
            } else {
                sftp_tr("Close remote edit and remove the local temp file.")
            });
            bar = bar
                .child(icons::icon("edit", 14.0, theme.caution))
                .child(
                    div()
                        .id(scope.id("sftp-remote-edit-text"))
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(theme.caution)
                        .aria_label(SharedString::from(text.clone()))
                        .aria_description(SharedString::from(format!(
                            "{remote_path} -> {local_path}"
                        )))
                        .child(SharedString::from(text)),
                )
                .child(sftp_action_button(
                    scope.id("sftp-remote-edit-save"),
                    save_label,
                    save_hint,
                    theme,
                    !save_pending,
                    save_remote_edit_action(),
                    scope.surface(),
                    cx,
                ))
                .child(sftp_action_button(
                    scope.id("sftp-remote-edit-cancel"),
                    SharedString::from(sftp_tr("Cancel Edit")),
                    cancel_hint,
                    theme,
                    !save_pending,
                    cancel_remote_edit_action(),
                    scope.surface(),
                    cx,
                ));
        }
    }
    bar
}

/// The strip/rail shown when the Host reports `local_collapsed = true`.
///
/// Side-by-side layouts get a slim icon-only rail (the old 34 px column wrapped
/// "本地文件" into two ugly lines): one 36 px-wide, full-height hit target with
/// the chevron and the "Expand local pane" tooltip / aria label. Stacked layout
/// has room for a 30 px row with the chevron plus a single-line, non-wrapping
/// label. The whole rail / row is the button — hover highlight, pointer cursor
/// and click expanding through `toggle_local_collapsed_action`.
fn collapsed_local_column(
    theme: &Theme,
    mode: SftpLayoutMode,
    scope: &SftpRenderScope,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let surface = scope.surface();
    let label: SharedString = sftp_tr("Expand local pane").into();
    let hint: SharedString = sftp_tr("Expand the local file pane.").into();
    let action = toggle_local_collapsed_action();
    let expand = move |this: &mut ShellView, window: &mut Window, cx: &mut Context<ShellView>| {
        this.sftp_prepare_pointer(surface, None, window, cx);
        this.dispatch(action.clone(), window, cx);
    };
    let row = div()
        .id(scope.id("sftp-local-collapsed"))
        .role(Role::Button)
        .aria_label(label.clone())
        .aria_description(hint.clone())
        .flex()
        .flex_none()
        .items_center()
        .cursor_pointer()
        .hover(|style| style.bg(theme.hover_bg))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _ev, window, cx| {
                cx.stop_propagation();
                expand(this, window, cx);
            }),
        )
        .child(icons::icon("chevron-right", 14.0, theme.text_secondary));
    let strip = if mode.is_stacked() {
        row.flex_row()
            .gap_1()
            .h(px(30.0))
            .w_full()
            .px_2()
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .whitespace_nowrap()
                    .truncate()
                    .text_size(px(12.0))
                    .text_color(theme.text_secondary)
                    .child(SharedString::from(sftp_tr("Local files"))),
            )
    } else {
        row.flex_col()
            .justify_start()
            .w(px(SFTP_COLLAPSED_RAIL_WIDTH))
            .h_full()
            .pt(px(8.0))
            .border_r_1()
            .border_color(theme.border)
    };
    accessibility::with_tooltip(strip, label, theme)
}

/// Compact 24 px icon button for pane toolbars.
#[allow(clippy::too_many_arguments)]
fn pane_icon_button(
    theme: &Theme,
    side: SftpPane,
    name: &'static str,
    icon_name: &'static str,
    label: &'static str,
    hint: &'static str,
    action: ShellAction,
    scope: &SftpRenderScope,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    sftp_icon_action_button(
        scope.pane_id(side, &format!("-{name}")),
        icon_name,
        SharedString::from(sftp_tr(label)),
        SharedString::from(sftp_tr(hint)),
        theme,
        true,
        action,
        scope.surface(),
        cx,
        24.0,
    )
}

/// Pane header: home / parent / refresh / hidden (+ collapse for local), then
/// clickable breadcrumbs (Wide) or the truncated path (Compact/Stacked).
fn pane_header(
    theme: &Theme,
    side: SftpPane,
    path_text: &str,
    crumbs: &[FileCrumbData],
    show_hidden: bool,
    pane_focused: bool,
    mode: SftpLayoutMode,
    scope: &SftpRenderScope,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let surface = scope.surface();
    let local = side == SftpPane::Local;
    let hidden_label = if show_hidden {
        "Hide hidden files"
    } else {
        "Show hidden files"
    };
    let hidden_hint = if local {
        "Toggle hidden files in the local pane."
    } else {
        "Toggle hidden files in the remote pane."
    };
    let refresh_hint = if local {
        "Refresh the local listing."
    } else {
        "Refresh the remote SFTP listing."
    };
    let mut header = div()
        .id(scope.pane_id(side, "-header"))
        .flex()
        .flex_row()
        .items_center()
        .gap_0p5()
        .h(px(28.0))
        .flex_none()
        .w_full()
        .px_1()
        .child(pane_icon_button(
            theme,
            side,
            "home",
            "home",
            "Home folder",
            "Go to the home folder.",
            home_action(side),
            scope,
            cx,
        ))
        .child(pane_icon_button(
            theme,
            side,
            "up",
            "up",
            "Parent folder",
            "Go to the parent folder.",
            parent_action(side),
            scope,
            cx,
        ))
        .child(pane_icon_button(
            theme,
            side,
            "refresh",
            "refresh",
            "Refresh listing",
            refresh_hint,
            refresh_action(side),
            scope,
            cx,
        ))
        .child(pane_icon_button(
            theme,
            side,
            "hidden",
            "eye",
            hidden_label,
            hidden_hint,
            toggle_hidden_action(side),
            scope,
            cx,
        ));
    if local {
        header = header.child(pane_icon_button(
            theme,
            side,
            "collapse",
            "chevron-left",
            "Collapse local pane",
            "Collapse the local file pane.",
            toggle_local_collapsed_action(),
            scope,
            cx,
        ));
    }

    if mode.shows_crumbs() && !crumbs.is_empty() {
        let mut crumb_row = div()
            .id(scope.pane_id(side, "-crumbs"))
            .flex()
            .flex_row()
            .items_center()
            .gap_0p5()
            .flex_1()
            .min_w_0()
            .overflow_x_scroll()
            .px_1();
        for (index, crumb) in crumbs.iter().enumerate() {
            let label = if crumb.label.trim().is_empty() {
                crumb.path.clone()
            } else {
                crumb.label.clone()
            };
            let is_last = index + 1 == crumbs.len();
            let path = crumb.path.clone();
            let aria = sftp_fmt("Open {0}", &[label.as_str()]);
            crumb_row = crumb_row.child(
                div()
                    .id(scope.pane_id(side, &format!("-crumb-{index}")))
                    .role(Role::Button)
                    .aria_label(SharedString::from(aria))
                    .flex_none()
                    .px_1()
                    .py_0p5()
                    .rounded(px(3.0))
                    .cursor_pointer()
                    .text_xs()
                    .text_color(if is_last {
                        theme.text_primary
                    } else {
                        theme.text_secondary
                    })
                    .hover(|style| style.bg(theme.hover_bg).text_color(theme.text_primary))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _ev, window, cx| {
                            cx.stop_propagation();
                            this.sftp_prepare_pointer(surface, Some(side), window, cx);
                            this.dispatch(open_crumb_action(side, index, &path), window, cx);
                        }),
                    )
                    .child(SharedString::from(label)),
            );
            if !is_last {
                crumb_row = crumb_row.child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child("›"),
                );
            }
        }
        header.child(crumb_row)
    } else {
        header.child(
            div()
                .id(scope.pane_id(side, "-path"))
                .flex()
                .flex_row()
                .items_center()
                .flex_1()
                .min_w_0()
                .h_full()
                .px_1()
                .child(
                    div()
                        .id(scope.pane_id(side, "-path-text"))
                        .w_full()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(if pane_focused {
                            theme.text_primary
                        } else {
                            theme.text_secondary
                        })
                        .aria_label(SharedString::from(path_text.to_owned()))
                        .child(SharedString::from(path_text.to_owned())),
                ),
        )
    }
}

/// Right-edge resize handle of one column header. Its 8 px hit area is
/// centred on the boundary between this column and the next; a hover/active
/// tint makes the grab target discoverable without adding permanent chrome.
/// Pressing it never sorts and never selects a row.
fn sftp_column_resize_handle(
    theme: &Theme,
    side: SftpPane,
    column: SftpColumn,
    dragging: bool,
    scope: &SftpRenderScope,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    div()
        .id(scope.pane_id(side, &format!("-resize-{}", column.id())))
        .role(Role::Button)
        .aria_label(SharedString::from(sftp_tr("Resize column")))
        .absolute()
        .top(px(-2.0))
        .bottom(px(-2.0))
        .right(px(-6.0))
        .w(px(8.0))
        .rounded(px(2.0))
        .cursor_col_resize()
        .when(dragging, |el| el.bg(theme.accent.opacity(0.55)))
        .when(!dragging, |el| {
            el.hover(|style| style.bg(theme.accent.opacity(0.35)))
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                // Keep the press away from the sort-cell click and the pane
                // focus handler; a double click on the grip does not re-arm.
                cx.stop_propagation();
                if ev.click_count > 1 {
                    return;
                }
                this.begin_sftp_column_drag(side, column, ev, cx);
            }),
        )
}

/// One clickable sortable column-header cell with a right-edge resize handle.
/// Pressing the label sorts exactly as before; pressing the handle starts a
/// column drag (the handle stops propagation, so the sort listener never runs).
#[allow(clippy::too_many_arguments)]
fn sort_cell(
    theme: &Theme,
    side: SftpPane,
    column: SftpColumn,
    label: &'static str,
    width: f32,
    align_end: bool,
    active: bool,
    ascending: bool,
    dragging: bool,
    scope: &SftpRenderScope,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let surface = scope.surface();
    let arrow = if active {
        if ascending {
            " ↑"
        } else {
            " ↓"
        }
    } else {
        ""
    };
    let text = format!("{}{arrow}", i18n::t(label));
    let aria = sftp_fmt("Sort by {0}", &[i18n::t(label)]);
    let base = div()
        .id(scope.pane_id(side, &format!("-sort-{}", column.id())))
        .role(Role::Button)
        .aria_label(SharedString::from(aria))
        .relative()
        .flex()
        .flex_row()
        .items_center()
        .h(px(22.0))
        .w(px(width))
        .flex_none()
        .min_w_0()
        .rounded(px(2.0))
        .cursor_pointer()
        .when(align_end, |el| el.justify_end())
        .hover(|style| style.bg(theme.hover_bg))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _ev, window, cx| {
                cx.stop_propagation();
                this.sftp_prepare_pointer(surface, Some(side), window, cx);
                this.dispatch(sort_action(side, column.id()), window, cx);
            }),
        )
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(12.0))
                .text_color(if active {
                    theme.text_secondary
                } else {
                    theme.text_muted
                })
                .child(SharedString::from(text)),
        );
    base.child(sftp_column_resize_handle(
        theme, side, column, dragging, scope, cx,
    ))
}

/// Column headers for a pane. `show_permissions` is false on Windows local
/// panes (the Host path separator is `\`), matching the Slint pane. Every
/// visible column uses the same local width the rows use, so the header
/// boundary handles sit exactly on the row column boundaries.
#[allow(clippy::too_many_arguments)]
fn column_header(
    theme: &Theme,
    side: SftpPane,
    sort_column: &str,
    sort_ascending: bool,
    show_permissions: bool,
    mode: SftpLayoutMode,
    widths: &SftpColumnWidths,
    dragging_column: Option<SftpColumn>,
    scope: &SftpRenderScope,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let active = |column: SftpColumn| sort_column.trim().eq_ignore_ascii_case(column.id());
    let dragging = |column: SftpColumn| dragging_column == Some(column);
    let mut row = div()
        .id(scope.pane_id(side, "-columns"))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(SFTP_COLUMN_GAP))
        .h(px(SFTP_COLUMN_HEADER_HEIGHT))
        .flex_none()
        .w_full()
        .px(px(SFTP_TABLE_INSET_X))
        .border_b_1()
        .border_color(theme.border)
        .child(sort_cell(
            theme,
            side,
            SftpColumn::Name,
            "Name",
            widths.name,
            false,
            active(SftpColumn::Name),
            sort_ascending,
            dragging(SftpColumn::Name),
            scope,
            cx,
        ))
        .child(sort_cell(
            theme,
            side,
            SftpColumn::Size,
            "Size",
            widths.size,
            true,
            active(SftpColumn::Size),
            sort_ascending,
            dragging(SftpColumn::Size),
            scope,
            cx,
        ));
    if mode.shows_extra_columns() {
        row = row.child(sort_cell(
            theme,
            side,
            SftpColumn::Modified,
            "Modified",
            widths.modified,
            false,
            active(SftpColumn::Modified),
            sort_ascending,
            dragging(SftpColumn::Modified),
            scope,
            cx,
        ));
        if show_permissions {
            row = row.child(sort_cell(
                theme,
                side,
                SftpColumn::Permissions,
                "Permissions",
                widths.permissions,
                false,
                active(SftpColumn::Permissions),
                sort_ascending,
                dragging(SftpColumn::Permissions),
                scope,
                cx,
            ));
        }
    }
    row
}

/// One file row. Single click selects (Ctrl/Shift forwarded to the Host);
/// double click activates (directory navigation / file activate via Host).
#[allow(clippy::too_many_arguments)]
fn file_row(
    theme: &Theme,
    side: SftpPane,
    index: usize,
    row: &FileRowData,
    selected: bool,
    show_permissions: bool,
    mode: SftpLayoutMode,
    widths: &SftpColumnWidths,
    scope: &SftpRenderScope,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let surface = scope.surface();
    let name: &str = if row.name.trim().is_empty() {
        row.path_text.as_str()
    } else {
        row.name.as_str()
    };
    let kind_label = if row.is_parent {
        sftp_tr("parent entry")
    } else if row.is_dir {
        sftp_tr("folder")
    } else if row.is_symlink {
        sftp_tr("symbolic link")
    } else {
        sftp_tr("file")
    };
    let aria = sftp_fmt("{0}, {1}", &[name, kind_label]);
    let icon_name = if row.is_dir || row.is_parent {
        "folder"
    } else if row.is_symlink {
        "link"
    } else {
        "file"
    };
    let index_i32 = index as i32;

    let mut entry = div()
        .id(scope.pane_id(side, &format!("-row-{index}")))
        .role(Role::Button)
        .aria_label(SharedString::from(aria))
        .aria_selected(selected)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(SFTP_COLUMN_GAP))
        .w_full()
        .min_w_0()
        .h(px(26.0))
        .flex_none()
        .px(px(SFTP_TABLE_INSET_X))
        .rounded(px(3.0))
        .cursor_pointer()
        .when(selected, |el| el.bg(theme.accent_soft))
        .when(!selected, |el| el.hover(|style| style.bg(theme.hover_bg)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                this.sftp_prepare_pointer(surface, Some(side), window, cx);
                let action = if ev.click_count >= 2 {
                    activate_row_action(side, index_i32)
                } else {
                    select_row_action(side, index_i32, ev.modifiers.control, ev.modifiers.shift)
                };
                this.dispatch(action, window, cx);
            }),
        )
        // Right-click selects the row and opens the dock context menu (Open /
        // Edit / Download / Rename / Delete / Permissions / Copy path /
        // Properties). The menu never mutates Host state on open; its entries
        // reuse the existing Host calls and local prompts.
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                this.sftp_open_row_menu(
                    surface,
                    side,
                    index_i32,
                    ev.position.x.as_f32(),
                    ev.position.y.as_f32(),
                    window,
                    cx,
                );
            }),
        )
        .child(
            // Name column: the icon and the name share the fixed Name width
            // so the header boundary (and its drag handle) lines up with rows.
            div()
                .flex_none()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .w(px(widths.name))
                .min_w_0()
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(16.0))
                        .child(icons::icon(
                            icon_name,
                            14.5,
                            if selected {
                                theme.accent
                            } else {
                                theme.text_secondary
                            },
                        )),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.5))
                        .text_color(if row.is_parent {
                            theme.text_secondary
                        } else {
                            theme.text_primary
                        })
                        .child(SharedString::from(name)),
                ),
        );
    // The Size column is always present in the three layouts.
    entry = entry.child(
        div()
            .flex_none()
            .w(px(widths.size))
            .flex()
            .flex_row()
            .justify_end()
            .min_w_0()
            .child(
                div()
                    .truncate()
                    .text_size(px(12.0))
                    .text_color(theme.text_muted)
                    .child(SharedString::from(row.size_text.as_str())),
            ),
    );
    if mode.shows_extra_columns() {
        entry = entry
            .child(
                div()
                    .flex_none()
                    .w(px(widths.modified))
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.0))
                    .text_color(theme.text_muted)
                    .child(SharedString::from(row.modified_text.as_str())),
            )
            .when(show_permissions, |el| {
                el.child(
                    div()
                        .flex_none()
                        .w(px(widths.permissions))
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.0))
                        .text_color(theme.text_muted)
                        .child(SharedString::from(row.permissions_text.as_str())),
                )
            });
    }
    entry
}

/// One inline-edit row in the remote table: the Name column's label is
/// replaced by a compact single-line input while the icon and the other
/// columns keep the normal row geometry (so column widths / header alignment
/// and the horizontal scroll stay untouched). No row select / open / drag
/// handlers are attached; the input handles only its own right-click menu and
/// stops left clicks from reaching the pane's blank-area handlers.
#[allow(clippy::too_many_arguments)]
fn sftp_inline_edit_row(
    theme: &Theme,
    side: SftpPane,
    row_tag: &str,
    row: Option<&FileRowData>,
    edit: &SftpInlineEdit,
    selected: bool,
    show_permissions: bool,
    mode: SftpLayoutMode,
    widths: &SftpColumnWidths,
    bounds: &Rc<RefCell<Option<Bounds<gpui::Pixels>>>>,
    scope: &SftpRenderScope,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let invalid = edit.error.is_some();
    let text_color = if invalid {
        theme.critical
    } else {
        theme.text_primary
    };
    let caret_color = if invalid {
        theme.critical
    } else {
        theme.accent
    };
    let border_color = if invalid {
        theme.critical
    } else {
        theme.focus_ring
    };
    let icon_name = match edit.kind {
        SftpInlineKind::NewFolder => "folder",
        SftpInlineKind::Rename => match row {
            Some(row) if row.is_dir => "folder",
            Some(row) if row.is_symlink => "link",
            _ => "file",
        },
    };
    let bounds_for_probe = bounds.clone();
    let probe = gpui::canvas(
        move |bounds, _window, _cx| {
            *bounds_for_probe.borrow_mut() = Some(bounds);
        },
        |_bounds, _size, _window, _cx| {},
    )
    .absolute()
    .left(px(0.0))
    .top(px(0.0))
    .w(px(0.0))
    .h(px(0.0));
    let text_el: AnyElement = text_edit::line_with_caret(
        &edit.text,
        edit.caret,
        12.5,
        text_color,
        caret_color,
        theme.accent.opacity(0.32),
    )
    .into_any_element();
    let mut input = div()
        .id(scope.pane_id(side, &format!("-inline-{row_tag}")))
        .role(Role::TextInput)
        .aria_label(SharedString::from(sftp_tr("Rename")))
        .aria_value(SharedString::from(edit.text.clone()))
        .relative()
        .flex()
        .flex_row()
        .items_center()
        .flex_1()
        .min_w_0()
        .h(px(22.0))
        .px_1()
        .rounded(px(3.0))
        .bg(theme.input_bg)
        .border_1()
        .border_color(border_color)
        .when(edit.pending, |el| el.opacity(0.7))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, ev: &MouseDownEvent, _window, cx| {
                cx.stop_propagation();
                this.open_text_context_menu(
                    crate::view::text_context_menu::TextMenuTarget::SftpPrompt,
                    ev.position.x.as_f32(),
                    ev.position.y.as_f32(),
                    cx,
                );
            }),
        )
        .child(text_el)
        .child(probe);
    if let Some(error) = edit.error.as_ref() {
        input = input.aria_description(SharedString::from(error.clone()));
        input = accessibility::with_tooltip(input, SharedString::from(error.clone()), theme);
    }
    let mut entry = div()
        .id(scope.pane_id(side, &format!("-inline-row-{row_tag}")))
        .flex()
        .flex_row()
        .items_center()
        .gap(px(SFTP_COLUMN_GAP))
        .w_full()
        .min_w_0()
        .h(px(26.0))
        .flex_none()
        .px(px(SFTP_TABLE_INSET_X))
        .rounded(px(3.0))
        .when(selected, |el| el.bg(theme.accent_soft))
        .child(
            div()
                .flex_none()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .w(px(widths.name))
                .min_w_0()
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(16.0))
                        .child(icons::icon(icon_name, 14.5, theme.accent)),
                )
                .child(input),
        )
        .child(
            div()
                .flex_none()
                .w(px(widths.size))
                .flex()
                .flex_row()
                .justify_end()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_size(px(12.0))
                        .text_color(theme.text_muted)
                        .child(SharedString::from(
                            row.map(|row| row.size_text.clone()).unwrap_or_default(),
                        )),
                ),
        );
    if mode.shows_extra_columns() {
        entry = entry
            .child(
                div()
                    .flex_none()
                    .w(px(widths.modified))
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.0))
                    .text_color(theme.text_muted)
                    .child(SharedString::from(
                        row.map(|row| row.modified_text.clone()).unwrap_or_default(),
                    )),
            )
            .when(show_permissions, |el| {
                el.child(
                    div()
                        .flex_none()
                        .w(px(widths.permissions))
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.0))
                        .text_color(theme.text_muted)
                        .child(SharedString::from(
                            row.map(|row| row.permissions_text.clone())
                                .unwrap_or_default(),
                        )),
                )
            });
    }
    entry
}

/// Error hint under an inline-edit row (red, small); keeps the row's height.
fn sftp_inline_error_line(theme: &Theme, error: &str) -> Div {
    div()
        .flex_none()
        .w_full()
        .min_w_0()
        .px(px(SFTP_TABLE_INSET_X))
        .pb_1()
        .text_size(px(11.5))
        .text_color(theme.critical)
        .child(SharedString::from(error.to_owned()))
}

/// Shared hint / error / empty block inside a pane body.
fn pane_state_block(
    theme: &Theme,
    id: &'static str,
    text: &str,
    tone: SftpStatusTone,
    loading_icon: Option<&'static str>,
    show_warning: bool,
    retry: Option<(SharedString, ShellAction, SharedString)>,
    scope: &SftpRenderScope,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let color = match tone {
        SftpStatusTone::Failed => theme.critical,
        SftpStatusTone::Ready => theme.text_secondary,
        SftpStatusTone::Idle => theme.text_muted,
    };
    let mut block = div()
        .id(scope.id(id))
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .w_full()
        .items_center()
        .justify_center()
        .gap_1()
        .px_3()
        .py_2()
        .text_center();
    if let Some(icon_name) = loading_icon {
        block = block.child(
            div()
                .flex_none()
                .text_size(px(16.0))
                .text_color(theme.text_secondary)
                .child(icon_name),
        );
    } else if show_warning {
        block = block.child(icons::icon("warning", 18.0, theme.critical));
    }
    block = block.child(
        div()
            .w_full()
            .min_w_0()
            .text_size(px(12.5))
            .text_color(color)
            .child(SharedString::from(text.to_owned())),
    );
    if let Some((id, action, label)) = retry {
        block = block.child(sftp_action_button(
            scope.id(id.as_ref()),
            label.clone(),
            label,
            theme,
            true,
            action,
            scope.surface(),
            cx,
        ));
    }
    block
}

/// Overlay scrollbar of one file table axis, painted with a canvas so the
/// thumb geometry always uses the current frame's tracked offset / max offset
/// (GPUI paints no scrollbar chrome itself). `axis` picks the horizontal bar
/// in the 10 px band under the rows (driving the tracked x-scroll viewport)
/// or the vertical bar in the 10 px strip at the right edge of the rows
/// (driving the tracked y-scroll list). Both draw a 6 px rounded track / thumb
/// pill and only appear while their tracked container actually overflows.
///
/// The thumb and the bare track are interactive through capture-phase window
/// listeners; the canvas owns no hitbox, so row clicks outside the drawn bar
/// pass straight through. Hovering (or dragging) brightens the thumb. Like
/// the terminal scrollbar, there is no chrome when there is nothing to scroll.
#[allow(clippy::too_many_arguments)]
fn sftp_scrollbar(
    theme: &Theme,
    key: String,
    side: SftpPane,
    axis: SftpScrollAxis,
    handle: &ScrollHandle,
    hovered: Rc<RefCell<Option<String>>>,
    cx: &mut Context<ShellView>,
) -> impl IntoElement {
    let track_color = theme.text_muted.opacity(0.18);
    let thumb_color = theme.text_muted.opacity(0.75);
    let hover_color = theme.text_muted.opacity(0.95);
    let handle = handle.clone();
    let entity = cx.entity();
    let hovered_for_paint = hovered;
    let geometry: Rc<RefCell<Option<SftpScrollbarHit>>> = Rc::new(RefCell::new(None));
    let geometry_for_paint = geometry.clone();
    let key_for_paint = key.clone();
    let canvas = gpui::canvas(
        |_bounds, _window, _cx| {},
        move |bounds, _size, window, _cx| {
            let origin = (bounds.origin.x.as_f32(), bounds.origin.y.as_f32());
            let canvas_size = (bounds.size.width.as_f32(), bounds.size.height.as_f32());
            let track = sftp_scrollbar_track(axis, origin, canvas_size);
            let (max_offset, offset) = match axis {
                SftpScrollAxis::Horizontal => {
                    (handle.max_offset().x.as_f32(), handle.offset().x.as_f32())
                }
                SftpScrollAxis::Vertical => {
                    (handle.max_offset().y.as_f32(), handle.offset().y.as_f32())
                }
            };
            let Some(hit) = SftpScrollbarHit::new(track, max_offset, offset) else {
                *geometry_for_paint.borrow_mut() = None;
                return;
            };
            let highlighted =
                { hovered_for_paint.borrow().as_deref() == Some(key_for_paint.as_str()) };
            let track_bounds = Bounds::new(
                point(px(track.left), px(track.top)),
                size(px(track.width), px(track.height)),
            );
            window.paint_quad(
                gpui::fill(track_bounds, track_color).corner_radii(px(SFTP_SCROLLBAR_RADIUS)),
            );
            let thumb_bounds = Bounds::new(
                point(px(hit.thumb_left), px(hit.thumb_top)),
                size(px(hit.thumb_width), px(hit.thumb_height)),
            );
            window.paint_quad(
                gpui::fill(
                    thumb_bounds,
                    if highlighted {
                        hover_color
                    } else {
                        thumb_color
                    },
                )
                .corner_radii(px(SFTP_SCROLLBAR_RADIUS)),
            );
            *geometry_for_paint.borrow_mut() = Some(hit);

            // Press on the thumb → drag it; press on the bare track → jump the
            // thumb centre under the pointer first, then keep dragging. A press
            // outside the drawn bar is never consumed.
            let entity_down = entity.clone();
            let geometry_down = geometry_for_paint.clone();
            let handle_down = handle.clone();
            let key_down = key_for_paint.clone();
            window.on_mouse_event(move |ev: &MouseDownEvent, phase, _window, cx| {
                if phase != DispatchPhase::Capture || ev.button != MouseButton::Left {
                    return;
                }
                let Some(hit) = *geometry_down.borrow() else {
                    return;
                };
                let x = ev.position.x.as_f32();
                let y = ev.position.y.as_f32();
                if !hit.contains(x, y) {
                    return;
                }
                cx.stop_propagation();
                let on_thumb = hit.on_thumb(x, y);
                let pointer = hit.main(x, y);
                entity_down.update(cx, |this, cx| {
                    this.begin_sftp_scrollbar_drag(
                        side,
                        &key_down,
                        &hit,
                        pointer,
                        !on_thumb,
                        &handle_down,
                        cx,
                    );
                });
            });
            let entity_move = entity.clone();
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _window, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                entity_move.update(cx, |this, cx| this.on_sftp_scrollbar_drag_move(ev, cx));
            });
            let entity_up = entity.clone();
            window.on_mouse_event(move |ev: &MouseUpEvent, phase, _window, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                entity_up.update(cx, |this, cx| this.on_sftp_scrollbar_drag_end(ev, cx));
            });
            // Hover feedback: the canvas has no hitbox, so the drawn rectangle
            // is checked on every captured move; only enter / leave notifies.
            let entity_hover = entity.clone();
            let geometry_hover = geometry_for_paint.clone();
            let key_hover = key_for_paint.clone();
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _window, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                let inside = geometry_hover.borrow().as_ref().is_some_and(|hit| {
                    hit.contains(ev.position.x.as_f32(), ev.position.y.as_f32())
                });
                entity_hover.update(cx, |this, cx| {
                    this.on_sftp_scrollbar_hover(&key_hover, inside, cx)
                });
            });
        },
    );
    match axis {
        SftpScrollAxis::Horizontal => canvas
            .absolute()
            .left(px(0.0))
            .right(px(0.0))
            .bottom(px(0.0))
            .h(px(SFTP_SCROLLBAR_HEIGHT))
            .into_any_element(),
        SftpScrollAxis::Vertical => canvas
            .absolute()
            .right(px(0.0))
            .top(px(SFTP_COLUMN_HEADER_HEIGHT))
            .bottom(px(SFTP_SCROLLBAR_HEIGHT))
            .w(px(SFTP_SCROLLBAR_HEIGHT))
            .into_any_element(),
    }
}

/// Scrollable file table. The column header and the row list share one
/// fixed-width content column, so they scroll sideways together. The outer
/// container only handles the x axis and the inner list only the y axis
/// (`restrict_scroll_to_axis`), which means:
/// * plain wheel → inner list scrolls the rows;
/// * Shift + wheel, a tilt wheel or a horizontal trackpad gesture → outer
///   container scrolls the header and rows sideways;
/// * the overlay horizontal scrollbar (thumb drag / track click) drives the
///   outer tracked handle; the overlay vertical scrollbar drives the inner
///   list's tracked handle;
/// * the content column is `max(table_width, viewport)`, so a table narrower
///   than the pane still fills it (full-width row highlight) and a wider one
///   gets a real horizontal scroll range.
#[allow(clippy::too_many_arguments)]
fn scrolling_table(
    theme: &Theme,
    scope: &SftpRenderScope,
    side: SftpPane,
    table_width: f32,
    header: Stateful<Div>,
    list: Stateful<Div>,
    handle: &ScrollHandle,
    list_handle: &ScrollHandle,
    hovered: Rc<RefCell<Option<String>>>,
    cx: &mut Context<ShellView>,
) -> impl IntoElement {
    let horizontal_key = format!(
        "{}scroll-{}-{}",
        scope.prefix,
        side.id(),
        SftpScrollAxis::Horizontal.id()
    );
    let vertical_key = format!(
        "{}scroll-{}-{}",
        scope.prefix,
        side.id(),
        SftpScrollAxis::Vertical.id()
    );
    div()
        .relative()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .w_full()
        .min_w_0()
        .child(
            div()
                .id(scope.id(&format!("sftp-{}-scroll", side.id())))
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .w_full()
                .min_w_0()
                .overflow_x_scroll()
                .restrict_scroll_to_axis()
                .track_scroll(handle)
                .child(
                    div()
                        .id(scope.id(&format!("sftp-{}-table", side.id())))
                        .flex()
                        .flex_col()
                        // `flex_1` (not `h_full`) so the content column takes
                        // exactly the scroll viewport's height without relying
                        // on percentage-height resolution inside a flex item.
                        .flex_1()
                        .min_h_0()
                        .w(px(table_width))
                        .min_w_full()
                        .child(header)
                        .child(list),
                ),
        )
        // The vertical bar overlays the right edge of the rows only (below the
        // 24 px column header and above the 10 px horizontal band); the
        // horizontal bar fills the band at the bottom.
        .child(sftp_scrollbar(
            theme,
            vertical_key,
            side,
            SftpScrollAxis::Vertical,
            list_handle,
            hovered.clone(),
            cx,
        ))
        .child(sftp_scrollbar(
            theme,
            horizontal_key,
            side,
            SftpScrollAxis::Horizontal,
            handle,
            hovered,
            cx,
        ))
}

/// Local pane: header + sortable columns + scrollable rows (or error/empty
/// state) + summary footer. `local_collapsed` is handled by the caller.
fn local_pane(
    theme: &Theme,
    sftp: &SftpView,
    mode: SftpLayoutMode,
    pane_focused: bool,
    panel: &SftpPanelState,
    scope: &SftpRenderScope,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let surface = scope.surface();
    let local = &sftp.local;
    let state = local_pane_state(local);
    let is_rows = matches!(state, LocalPaneState::Rows);
    let show_permissions = mode.shows_extra_columns() && local.path_separator != "\\";
    let widths = panel.column_widths(SftpPane::Local);
    let dragging_column = panel
        .column_drag
        .filter(|drag| drag.side == SftpPane::Local)
        .map(|drag| drag.column);
    let table_width = widths.total_width(mode, show_permissions);
    let scroll_handle = panel.table_scroll_handle(&scope.prefix, SftpPane::Local);
    let list_scroll_handle = panel.list_scroll_handle(&scope.prefix, SftpPane::Local);

    let mut pane = div()
        .id(scope.id("sftp-local-pane"))
        .flex()
        .flex_col()
        .min_w_0()
        .min_h_0()
        .overflow_hidden()
        .when(mode.is_stacked(), |el| {
            el.border_b_1().border_color(theme.border)
        })
        .when(!mode.is_stacked(), |el| {
            el.border_r_1().border_color(theme.border)
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _ev, window, cx| {
                this.sftp_prepare_pointer(surface, Some(SftpPane::Local), window, cx);
            }),
        )
        // Blank-area right-click (background / headers / empty state): the
        // dock opens the blank-area menu; rows stop propagation and open their
        // own row menu. Split leaves keep their plain click behavior.
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                if matches!(surface, SftpSurface::Dock) {
                    this.sftp_open_blank_menu(
                        SftpPane::Local,
                        ev.position.x.as_f32(),
                        ev.position.y.as_f32(),
                        window,
                        cx,
                    );
                }
            }),
        )
        .child(pane_header(
            theme,
            SftpPane::Local,
            &local.path_text,
            &local.crumbs,
            local.show_hidden,
            pane_focused,
            mode,
            scope,
            cx,
        ));
    let header = column_header(
        theme,
        SftpPane::Local,
        &local.sort_column_text,
        local.sort_ascending,
        show_permissions,
        mode,
        &widths,
        dragging_column,
        scope,
        cx,
    );

    match state {
        LocalPaneState::Rows => {
            let selected_index = local_selected_row_index(&local.rows);
            let mut list = div()
                .id(scope.id("sftp-local-list"))
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scroll()
                .restrict_scroll_to_axis()
                .track_scroll(&list_scroll_handle)
                .pt_0p5()
                .pb(px(SFTP_SCROLLBAR_HEIGHT))
                .gap_0p5();
            for (index, row) in local.rows.iter().enumerate() {
                let selected = row.selected || index as i32 == selected_index;
                list = list.child(file_row(
                    theme,
                    SftpPane::Local,
                    index,
                    row,
                    selected,
                    show_permissions,
                    mode,
                    &widths,
                    scope,
                    cx,
                ));
            }
            pane = pane.child(scrolling_table(
                theme,
                scope,
                SftpPane::Local,
                table_width,
                header,
                list,
                &scroll_handle,
                &list_scroll_handle,
                panel.hovered_scrollbar.clone(),
                cx,
            ));
        }
        LocalPaneState::Error { text, retryable } => {
            let full = format!("{} {text}", sftp_tr("Could not read the local directory:"));
            pane = pane.child(header).child(pane_state_block(
                theme,
                "sftp-local-state",
                &full,
                SftpStatusTone::Failed,
                None,
                true,
                retryable.then(|| {
                    (
                        SharedString::from("sftp-local-retry"),
                        retry_local_action(),
                        SharedString::from(sftp_tr("Retry")),
                    )
                }),
                scope,
                cx,
            ));
        }
        LocalPaneState::Empty(text) => {
            pane = pane.child(header).child(pane_state_block(
                theme,
                "sftp-local-state",
                &text,
                SftpStatusTone::Idle,
                None,
                false,
                None,
                scope,
                cx,
            ));
        }
        LocalPaneState::NotLoaded => {
            pane = pane.child(header).child(pane_state_block(
                theme,
                "sftp-local-state",
                sftp_tr("Local directory has not been loaded yet."),
                SftpStatusTone::Idle,
                None,
                false,
                None,
                scope,
                cx,
            ));
        }
    }

    if !mode.is_stacked() {
        let summary = if is_rows {
            pane_summary_text(
                local.item_count,
                local.dir_count,
                local.selected_count,
                &local.selected_name_text,
                &local.sort_column_text,
                local.sort_ascending,
            )
        } else {
            String::new()
        };
        if !summary.is_empty() {
            pane = pane.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .h(px(18.0))
                    .flex_none()
                    .w_full()
                    .px_1()
                    .child(
                        div()
                            .id(scope.id("sftp-local-summary"))
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(11.5))
                            .text_color(theme.text_muted)
                            .aria_label(SharedString::from(summary.clone()))
                            .child(SharedString::from(summary)),
                    ),
            );
        }
    }
    pane
}

/// Remote pane: header + sortable columns + scrollable rows (or
/// loading/error/empty/notice state) + summary footer.
fn remote_pane(
    theme: &Theme,
    sftp: &SftpView,
    mode: SftpLayoutMode,
    pane_focused: bool,
    panel: &SftpPanelState,
    scope: &SftpRenderScope,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let surface = scope.surface();
    // Inline rename / new-folder editing is a dock-only interaction: split
    // leaves keep rendering the plain Host rows.
    let inline_edit = if matches!(surface, SftpSurface::Dock) {
        panel.inline_edit.as_ref()
    } else {
        None
    };
    let state = remote_pane_state(sftp);
    // A new-folder placeholder must be visible even when the Host listing is
    // empty (no real rows yet); the placeholder is local and never a Host row.
    let state = if inline_edit.is_some()
        && matches!(
            state,
            RemotePaneState::Empty(_) | RemotePaneState::Notice(_)
        ) {
        RemotePaneState::Rows
    } else {
        state
    };
    let show_permissions = mode.shows_extra_columns();
    let drop_available = sftp.available;
    let widths = panel.column_widths(SftpPane::Remote);
    let dragging_column = panel
        .column_drag
        .filter(|drag| drag.side == SftpPane::Remote)
        .map(|drag| drag.column);
    let table_width = widths.total_width(mode, show_permissions);
    let scroll_handle = panel.table_scroll_handle(&scope.prefix, SftpPane::Remote);
    let list_scroll_handle = panel.list_scroll_handle(&scope.prefix, SftpPane::Remote);

    let mut pane = div()
        .id(scope.id("sftp-remote-pane"))
        .flex()
        .flex_col()
        .min_w_0()
        .min_h_0()
        .overflow_hidden()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _ev, window, cx| {
                this.sftp_prepare_pointer(surface, Some(SftpPane::Remote), window, cx);
            }),
        )
        // Blank-area right-click (background / headers / empty state): the
        // dock opens the blank-area menu; rows stop propagation and open their
        // own row menu. Split leaves keep their plain click behavior.
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                if matches!(surface, SftpSurface::Dock) {
                    this.sftp_open_blank_menu(
                        SftpPane::Remote,
                        ev.position.x.as_f32(),
                        ev.position.y.as_f32(),
                        window,
                        cx,
                    );
                }
            }),
        )
        .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
            cx.stop_propagation();
            if !drop_available {
                return;
            }
            let paths: Vec<String> = paths
                .paths()
                .iter()
                .map(|path| path.to_string_lossy().into_owned())
                .collect();
            if paths.is_empty() {
                return;
            }
            this.sftp_prepare_pointer(surface, Some(SftpPane::Remote), window, cx);
            this.dispatch(drop_external_on_remote_action(-1, paths), window, cx);
        }))
        .child(pane_header(
            theme,
            SftpPane::Remote,
            &sftp.path_text,
            &sftp.crumbs,
            sftp.show_hidden,
            pane_focused,
            mode,
            scope,
            cx,
        ));
    let header = column_header(
        theme,
        SftpPane::Remote,
        &sftp.sort_column_text,
        sftp.sort_ascending,
        show_permissions,
        mode,
        &widths,
        dragging_column,
        scope,
        cx,
    );

    match &state {
        RemotePaneState::Rows => {
            let mut list = div()
                .id(scope.id("sftp-remote-list"))
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scroll()
                .restrict_scroll_to_axis()
                .track_scroll(&list_scroll_handle)
                .pt_0p5()
                .pb(px(SFTP_SCROLLBAR_HEIGHT))
                .gap_0p5();
            let new_folder = inline_edit.filter(|edit| {
                edit.kind == SftpInlineKind::NewFolder && edit.remote_dir == sftp.path_text
            });
            let mut placeholder_added = false;
            if let Some(edit) = new_folder {
                if !sftp.rows.iter().any(|row| row.is_parent) {
                    list = list.child(sftp_inline_edit_row(
                        theme,
                        SftpPane::Remote,
                        "new-folder",
                        None,
                        edit,
                        false,
                        show_permissions,
                        mode,
                        &widths,
                        &panel.inline_edit_bounds,
                        scope,
                        cx,
                    ));
                    if let Some(error) = edit.error.as_ref() {
                        list = list.child(sftp_inline_error_line(theme, error));
                    }
                    placeholder_added = true;
                }
            }
            for (index, row) in sftp.rows.iter().enumerate() {
                let selected = row.selected || index as i32 == sftp.selected_index;
                let editing = inline_edit.filter(|edit| {
                    edit.kind == SftpInlineKind::Rename
                        && !row.is_parent
                        && edit.target_path == row.path_text
                });
                if let Some(edit) = editing {
                    // Rename in place: the row's label becomes the input and
                    // none of the row's select / open / drag handlers apply.
                    list = list.child(sftp_inline_edit_row(
                        theme,
                        SftpPane::Remote,
                        &format!("row-{index}"),
                        Some(row),
                        edit,
                        selected,
                        show_permissions,
                        mode,
                        &widths,
                        &panel.inline_edit_bounds,
                        scope,
                        cx,
                    ));
                    if let Some(error) = edit.error.as_ref() {
                        list = list.child(sftp_inline_error_line(theme, error));
                    }
                } else {
                    let mut entry = file_row(
                        theme,
                        SftpPane::Remote,
                        index,
                        row,
                        selected,
                        show_permissions,
                        mode,
                        &widths,
                        scope,
                        cx,
                    );
                    // Dropping OS files on a real directory row uploads into
                    // that directory; the row index is the Host's visible-row
                    // index.
                    if row.is_dir && !row.is_parent {
                        let row_index = index as i32;
                        entry = entry.on_drop(cx.listener(
                            move |this, paths: &ExternalPaths, window, cx| {
                                cx.stop_propagation();
                                if !drop_available {
                                    return;
                                }
                                let paths: Vec<String> = paths
                                    .paths()
                                    .iter()
                                    .map(|path| path.to_string_lossy().into_owned())
                                    .collect();
                                if paths.is_empty() {
                                    return;
                                }
                                this.sftp_prepare_pointer(
                                    surface,
                                    Some(SftpPane::Remote),
                                    window,
                                    cx,
                                );
                                this.dispatch(
                                    drop_external_on_remote_action(row_index, paths),
                                    window,
                                    cx,
                                );
                            },
                        ));
                    }
                    list = list.child(entry);
                }
                // The new-folder placeholder sits right below the synthetic
                // parent row (or at the top when there is no parent row).
                if let Some(edit) = new_folder {
                    if !placeholder_added && row.is_parent {
                        list = list.child(sftp_inline_edit_row(
                            theme,
                            SftpPane::Remote,
                            "new-folder",
                            None,
                            edit,
                            false,
                            show_permissions,
                            mode,
                            &widths,
                            &panel.inline_edit_bounds,
                            scope,
                            cx,
                        ));
                        if let Some(error) = edit.error.as_ref() {
                            list = list.child(sftp_inline_error_line(theme, error));
                        }
                        placeholder_added = true;
                    }
                }
            }
            if let Some(edit) = new_folder {
                if !placeholder_added {
                    list = list.child(sftp_inline_edit_row(
                        theme,
                        SftpPane::Remote,
                        "new-folder",
                        None,
                        edit,
                        false,
                        show_permissions,
                        mode,
                        &widths,
                        &panel.inline_edit_bounds,
                        scope,
                        cx,
                    ));
                    if let Some(error) = edit.error.as_ref() {
                        list = list.child(sftp_inline_error_line(theme, error));
                    }
                }
            }
            pane = pane.child(scrolling_table(
                theme,
                scope,
                SftpPane::Remote,
                table_width,
                header,
                list,
                &scroll_handle,
                &list_scroll_handle,
                panel.hovered_scrollbar.clone(),
                cx,
            ));
        }
        RemotePaneState::Loading(text) => {
            let glyph = spinner_glyph(sftp.spinner_phase);
            pane = pane.child(header).child(pane_state_block(
                theme,
                "sftp-remote-state",
                text,
                SftpStatusTone::Ready,
                Some(glyph),
                false,
                None,
                scope,
                cx,
            ));
        }
        RemotePaneState::Error(text) => {
            pane = pane.child(header).child(pane_state_block(
                theme,
                "sftp-remote-state",
                text,
                SftpStatusTone::Failed,
                None,
                true,
                Some((
                    SharedString::from("sftp-remote-retry"),
                    refresh_action(SftpPane::Remote),
                    SharedString::from(sftp_tr("Retry")),
                )),
                scope,
                cx,
            ));
        }
        RemotePaneState::Empty(text) | RemotePaneState::Notice(text) => {
            let tone = if matches!(state, RemotePaneState::Notice(_)) {
                SftpStatusTone::Ready
            } else {
                SftpStatusTone::Idle
            };
            pane = pane.child(header).child(pane_state_block(
                theme,
                "sftp-remote-state",
                text,
                tone,
                None,
                false,
                None,
                scope,
                cx,
            ));
        }
    }

    if !mode.is_stacked() {
        let summary = if matches!(state, RemotePaneState::Rows) {
            let base = pane_summary_text(
                sftp.item_count,
                sftp.dir_count,
                sftp.selected_count,
                &sftp.selected_name_text,
                &sftp.sort_column_text,
                sftp.sort_ascending,
            );
            if sftp.remote_edit_loading {
                sftp_fmt(
                    "{0} Loading… · {1}",
                    &[spinner_glyph(sftp.spinner_phase), base.as_str()],
                )
            } else {
                base
            }
        } else if sftp.remote_edit_loading {
            format!(
                "{} {}",
                spinner_glyph(sftp.spinner_phase),
                sftp_tr("Loading the SFTP listing…")
            )
        } else {
            String::new()
        };
        if !summary.is_empty() {
            pane = pane.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .h(px(18.0))
                    .flex_none()
                    .w_full()
                    .px_1()
                    .child(
                        div()
                            .id(scope.id("sftp-remote-summary"))
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(11.5))
                            .text_color(theme.text_muted)
                            .aria_label(SharedString::from(summary.clone()))
                            .child(SharedString::from(summary)),
                    ),
            );
        }
    }
    pane
}

// ---------------------------------------------------------------------------
// Keyboard routing for the SFTP dock (consumes keys; never leaks to terminal)
// ---------------------------------------------------------------------------

impl ShellView {
    /// True while any SFTP modal is visible: a Host-projected sub-dialog
    /// (conflict / chmod / properties) or a local remote-operation prompt /
    /// destructive confirm. Such a dialog owns the keyboard and platform text
    /// input, so nothing reaches the terminal, Quick Connect or the docks.
    pub(crate) fn sftp_subdialog_visible(&self) -> bool {
        self.state().sftp.subdialog_visible() || self.sftp_panel.local_dialog_visible()
    }

    // ---- Inline remote rename / new-folder placeholder ---------------------

    fn sftp_inline_append(&mut self, text: &str, cx: &mut Context<Self>) {
        let Some(edit) = self.sftp_panel.inline_edit.as_mut() else {
            return;
        };
        let cleaned: String = text.chars().filter(|ch| !ch.is_control()).collect();
        if cleaned.is_empty() {
            return;
        }
        if text_edit::insert(&mut edit.text, &mut edit.caret, &cleaned) {
            edit.revalidate();
            cx.notify();
        }
    }

    fn sftp_inline_backspace(&mut self, cx: &mut Context<Self>) {
        if let Some(edit) = self.sftp_panel.inline_edit.as_mut() {
            if text_edit::backspace(&mut edit.text, &mut edit.caret) {
                edit.revalidate();
                cx.notify();
            }
        }
    }

    fn sftp_inline_delete(&mut self, cx: &mut Context<Self>) {
        if let Some(edit) = self.sftp_panel.inline_edit.as_mut() {
            if text_edit::delete(&mut edit.text, &mut edit.caret) {
                edit.revalidate();
                cx.notify();
            }
        }
    }

    fn sftp_inline_move(&mut self, motion: Motion, extend: bool, cx: &mut Context<Self>) {
        if let Some(edit) = self.sftp_panel.inline_edit.as_mut() {
            if text_edit::move_caret(&edit.text, &mut edit.caret, motion, extend) {
                cx.notify();
            }
        }
    }

    fn sftp_inline_select_all(&mut self, cx: &mut Context<Self>) {
        if let Some(edit) = self.sftp_panel.inline_edit.as_mut() {
            if text_edit::select_all(&edit.text, &mut edit.caret) {
                cx.notify();
            }
        }
    }

    fn sftp_inline_cut(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let edit = self.sftp_panel.inline_edit.as_mut()?;
        let cut = text_edit::cut(&mut edit.text, &mut edit.caret)?;
        edit.revalidate();
        cx.notify();
        Some(cut)
    }

    /// Esc: drop the draft / placeholder without any Host call. For a rename
    /// the Host-projected row stays as it was; for a new folder nothing is
    /// created.
    fn cancel_sftp_inline_edit(&mut self, cx: &mut Context<Self>) {
        if self.sftp_panel.inline_edit.take().is_some() {
            *self.sftp_panel.inline_edit_bounds.borrow_mut() = None;
            cx.notify();
        }
    }

    /// Commit the inline draft: returns `true` when the editor closed or the
    /// Host call was dispatched, `false` when the draft is invalid (red field
    /// + tooltip, editor stays open).
    fn try_commit_sftp_inline_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(edit) = self.sftp_panel.inline_edit.as_mut() else {
            return true;
        };
        if edit.pending {
            return true;
        }
        match edit.decide_commit() {
            SftpInlineCommit::Invalid(_) => {
                cx.notify();
                false
            }
            SftpInlineCommit::Unchanged => {
                self.cancel_sftp_inline_edit(cx);
                true
            }
            SftpInlineCommit::Submit {
                kind,
                name,
                target_path,
                remote_dir,
            } => {
                let sftp = self.state.sftp.clone();
                // The Host resolves relative names against the *current* remote
                // directory. If it changed while the draft was open (e.g. a
                // background navigation), never create / rename in the wrong
                // directory: drop the draft instead.
                if sftp.path_text != remote_dir {
                    self.cancel_sftp_inline_edit(cx);
                    return true;
                }
                let status_text = self.state.status.status_text.clone();
                if let Some(edit) = self.sftp_panel.inline_edit.as_mut() {
                    edit.begin_host_commit(&status_text, Instant::now());
                }
                let action = match kind {
                    SftpInlineKind::NewFolder => {
                        create_directory_action(&sftp.local.path_text, &remote_dir, &name)
                    }
                    SftpInlineKind::Rename => {
                        rename_selected_action(&sftp.local.path_text, &target_path, &name)
                    }
                };
                self.dispatch(action, window, cx);
                cx.notify();
                true
            }
        }
    }

    /// Capture-phase mouse-down outside the inline SFTP field: commit on blur.
    /// An invalid draft keeps editing and swallows the click; a pending Host
    /// call leaves the click to its owner.
    fn on_sftp_inline_outside_mouse_down(
        &mut self,
        ev: &MouseDownEvent,
        bounds: &Rc<RefCell<Option<Bounds<gpui::Pixels>>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(edit) = self.sftp_panel.inline_edit.as_ref() else {
            return;
        };
        // The text-field context menu (opened from the inline field) owns its
        // own clicks: clicking a menu row must not blur-commit the draft.
        if self.text_menu.is_open() {
            return;
        }
        let Some(bounds) = *bounds.borrow() else {
            return;
        };
        if bounds.contains(&ev.position) {
            // Clicking the field itself keeps (or restores) SFTP dock keyboard
            // ownership: an earlier outside click may have handed it away.
            if self.dock_focus != Some(DockPanel::Sftp)
                || self.sftp_panel.focused_pane != SftpPane::Remote
            {
                self.dock_focus = Some(DockPanel::Sftp);
                self.sftp_panel.focused_pane = SftpPane::Remote;
                self.ime.set_accepts_text(false);
                cx.notify();
            }
            return;
        }
        if edit.pending {
            return;
        }
        if !self.try_commit_sftp_inline_edit(window, cx) {
            cx.stop_propagation();
        }
    }

    /// Window-level capture listener registered while the inline SFTP editor
    /// is open (dock only). Inert otherwise.
    fn sftp_inline_edit_probe(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let bounds = self.sftp_panel.inline_edit_bounds.clone();
        gpui::canvas(
            |_bounds, _window, _cx| {},
            move |_bounds, _size, window, _cx| {
                let entity = entity.clone();
                let bounds = bounds.clone();
                window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    entity.update(cx, |this, cx| {
                        this.on_sftp_inline_outside_mouse_down(ev, &bounds, window, cx);
                    });
                });
            },
        )
        .absolute()
        .left(px(0.0))
        .top(px(0.0))
        .w(px(0.0))
        .h(px(0.0))
    }

    /// Keys while the SFTP inline rename / new-folder field is active: typing,
    /// paste, caret/selection edits, Enter / Tab (commit), Esc (cancel). Every
    /// key is consumed so nothing leaks to the rows / terminal.
    fn handle_sftp_inline_edit_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(edit) = self.sftp_panel.inline_edit.as_ref() else {
            return false;
        };
        if edit.pending {
            return true;
        }
        let keystroke = &ev.keystroke;
        let modifiers = keystroke.modifiers;
        if let Some(text) = quick_connect_prefer_text(
            ev.prefer_character_input,
            modifiers.control,
            modifiers.alt,
            keystroke.key_char.as_deref(),
        ) {
            if let Some(text) = text {
                self.sftp_inline_append(text, cx);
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
                    self.sftp_inline_move(motion, modifiers.shift, cx);
                    return true;
                }
                if letter('v') {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        self.sftp_inline_append(&text, cx);
                    }
                    return true;
                }
                if letter('a') {
                    self.sftp_inline_select_all(cx);
                    return true;
                }
                if letter('c') {
                    if let Some(text) = self
                        .sftp_panel
                        .inline_edit
                        .as_ref()
                        .and_then(|edit| edit.caret.selection(&edit.text))
                        .map(str::to_owned)
                    {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                    return true;
                }
                if letter('x') {
                    if let Some(text) = self.sftp_inline_cut(cx) {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                    return true;
                }
            }
            return true;
        }
        match keystroke.key.as_str() {
            "escape" | "esc" => self.cancel_sftp_inline_edit(cx),
            "enter" | "return" | "tab" => {
                self.try_commit_sftp_inline_edit(window, cx);
            }
            "backspace" | "bs" => self.sftp_inline_backspace(cx),
            "delete" | "del" => self.sftp_inline_delete(cx),
            "left" | "arrowleft" | "arrow_left" | "right" | "arrowright" | "arrow_right"
            | "home" | "end" => {
                let motion = match keystroke.key.as_str() {
                    "left" | "arrowleft" | "arrow_left" => Motion::Left,
                    "right" | "arrowright" | "arrow_right" => Motion::Right,
                    "home" => Motion::Home,
                    _ => Motion::End,
                };
                self.sftp_inline_move(motion, modifiers.shift, cx);
            }
            "space" => self.sftp_inline_append(" ", cx),
            "up" | "arrowup" | "arrow_up" | "down" | "arrowdown" | "arrow_down" => {}
            _ => {
                if let Some(text) = keystroke
                    .key_char
                    .as_deref()
                    .filter(|text| !text.is_empty())
                {
                    self.sftp_inline_append(text, cx);
                } else if keystroke.key.chars().count() == 1 {
                    let text = keystroke.key.clone();
                    self.sftp_inline_append(&text, cx);
                }
            }
        }
        true
    }

    /// Keyboard routing while the SFTP dock owns the keyboard.
    ///
    /// Arrow Up/Down select the next/previous real row in the focused pane
    /// (the synthetic `..` row is skipped), Enter activates the selected row,
    /// Backspace/Left goes to the parent, Home goes home, F5 refreshes, Tab
    /// switches panes and Escape releases dock focus back to the terminal.
    /// Every key is consumed here (the only `false` is "the SFTP dock is not
    /// focused"), so nothing can leak into the terminal session.
    pub(crate) fn handle_sftp_dock_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.dock_focus != Some(DockPanel::Sftp) {
            return false;
        }
        // A column-boundary drag or horizontal scrollbar drag owns the
        // keyboard until it is released: Esc cancels it (restoring the
        // press-time widths for a column drag); every other key is swallowed
        // so nothing reaches the rows or the terminal behind.
        if self.sftp_panel.column_drag.is_some() || self.sftp_panel.table_scroll_drag.is_some() {
            if matches!(ev.keystroke.key.as_str(), "escape" | "esc") {
                self.cancel_sftp_column_drag(cx);
                if self.sftp_panel.table_scroll_drag.take().is_some() {
                    *self.sftp_panel.hovered_scrollbar.borrow_mut() = None;
                    cx.notify();
                }
            }
            return true;
        }
        // Row context menu: it owns the keyboard while open. Esc only closes
        // the menu (the dock keeps focus); every other key is swallowed so
        // nothing reaches the rows or the terminal behind.
        if self.sftp_panel.row_menu.is_some() {
            if matches!(ev.keystroke.key.as_str(), "escape" | "esc") {
                self.sftp_panel.close_row_menu();
                cx.notify();
            }
            return true;
        }
        // Inline remote rename / new-folder placeholder owns the keyboard
        // while active (above the row navigation below).
        if self.sftp_panel.inline_edit.is_some() {
            self.handle_sftp_inline_edit_key(ev, window, cx);
            return true;
        }
        let sftp = self.state().sftp.clone();
        let keystroke = &ev.keystroke;
        let modifiers = keystroke.modifiers;
        let show_local = sftp.shows_local_directory();
        let pane = if self.sftp_panel.focused_pane == SftpPane::Local
            && show_local
            && !sftp.local.collapsed
        {
            SftpPane::Local
        } else {
            SftpPane::Remote
        };

        // Chords (including terminal control keys) are consumed; the root
        // handler lets only the app-level Ctrl+Q quit binding through.
        if modifiers.control || modifiers.alt || modifiers.platform {
            return true;
        }

        match keystroke.key.as_str() {
            "escape" | "esc" => {
                self.dock_focus = None;
            }
            "tab" => {
                self.sftp_panel.focused_pane = match pane {
                    SftpPane::Local => SftpPane::Remote,
                    SftpPane::Remote if show_local && !sftp.local.collapsed => SftpPane::Local,
                    SftpPane::Remote => SftpPane::Remote,
                };
            }
            "up" | "arrowup" | "arrow_up" => {
                self.sftp_keyboard_step(pane, -1, &sftp, window, cx);
            }
            "down" | "arrowdown" | "arrow_down" => {
                self.sftp_keyboard_step(pane, 1, &sftp, window, cx);
            }
            "enter" | "return" | "right" | "arrowright" => {
                let current = match pane {
                    SftpPane::Local => local_selected_row_index(&sftp.local.rows),
                    SftpPane::Remote => sftp.selected_index,
                };
                if current >= 0 {
                    self.dispatch(activate_row_action(pane, current), window, cx);
                }
            }
            "backspace" | "bs" | "left" | "arrowleft" => {
                self.dispatch(parent_action(pane), window, cx);
            }
            "home" => {
                self.dispatch(home_action(pane), window, cx);
            }
            "f5" => {
                self.dispatch(refresh_action(pane), window, cx);
            }
            _ => {}
        }
        cx.notify();
        true
    }

    fn sftp_keyboard_step(
        &mut self,
        pane: SftpPane,
        delta: i32,
        sftp: &SftpView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (rows, current) = match pane {
            SftpPane::Local => (&sftp.local.rows, local_selected_row_index(&sftp.local.rows)),
            SftpPane::Remote => (&sftp.rows, sftp.selected_index),
        };
        if let Some(next) = step_selection(rows, current, delta) {
            self.dispatch(select_row_action(pane, next, false, false), window, cx);
        }
    }

    /// Keyboard routing while a Host-projected SFTP sub-dialog is visible.
    /// The dialog is modal: every key is consumed here, so nothing reaches the
    /// terminal or the dock behind it.
    pub(crate) fn handle_sftp_subdialog_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let sftp = self.state().sftp.clone();
        let keystroke = &ev.keystroke;
        let modifiers = keystroke.modifiers;
        self.sftp_panel.sync_dialog_focus(&sftp);
        let plain = !modifiers.control && !modifiers.alt && !modifiers.platform;

        if sftp.conflict.visible {
            // Conflict prompt: the card opens on Cancel; Tab walks Cancel →
            // Skip → Rename → Overwrite and Enter / Space only activate the
            // focused button. Escape / × still dismiss through
            // `cancel_sftp_conflict` (the Host keeps conflicting paths
            // skipped). While a resolution / cancel is in flight every key is
            // swallowed.
            if matches!(keystroke.key.as_str(), "escape" | "esc")
                && !self.sftp_panel.conflict_pending
            {
                self.dispatch(cancel_conflict_action(), window, cx);
            } else if plain && !self.sftp_panel.conflict_pending {
                match keystroke.key.as_str() {
                    "tab" => {
                        self.sftp_panel.conflict_focus = sftp_conflict_focus_step(
                            self.sftp_panel.conflict_focus,
                            !modifiers.shift,
                        );
                        cx.notify();
                    }
                    "enter" | "return" | "space" => {
                        match sftp_conflict_activation(self.sftp_panel.conflict_focus) {
                            SftpConflictActivation::Dismiss => {
                                self.dispatch(cancel_conflict_action(), window, cx);
                            }
                            SftpConflictActivation::Skip => {
                                self.dispatch(
                                    resolve_conflict_action(ConflictChoice::Skip),
                                    window,
                                    cx,
                                );
                            }
                            SftpConflictActivation::Rename => {
                                self.dispatch(
                                    resolve_conflict_action(ConflictChoice::Rename),
                                    window,
                                    cx,
                                );
                            }
                            SftpConflictActivation::Overwrite => {
                                self.dispatch(
                                    resolve_conflict_action(ConflictChoice::Overwrite),
                                    window,
                                    cx,
                                );
                            }
                        }
                    }
                    _ => {}
                }
            }
            return true;
        }

        if sftp.chmod.visible {
            self.sftp_panel.sync_chmod(&sftp.chmod);
            let chmod_focus = self.sftp_panel.chmod_focus;
            // Typing / editing keys return the ring to the octal field; Tab,
            // Enter / Space and Esc act on the focused stop.
            if !matches!(
                keystroke.key.as_str(),
                "escape" | "esc" | "tab" | "enter" | "return" | "space"
            ) && chmod_focus != SftpChmodFocus::Field
            {
                self.sftp_panel.chmod_focus = SftpChmodFocus::Field;
                cx.notify();
            }
            let is_v = keystroke.key.eq_ignore_ascii_case("v")
                || keystroke
                    .key_char
                    .as_deref()
                    .is_some_and(|ch| ch.eq_ignore_ascii_case("v"));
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
                        if self.sftp_panel.move_chmod_caret(motion, modifiers.shift) {
                            cx.notify();
                        }
                        return true;
                    }
                    if is_v {
                        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                            if self.sftp_panel.append_chmod_text(&text) {
                                let mode = self.sftp_panel.chmod_draft.clone();
                                self.dispatch(update_chmod_mode_action(&mode), window, cx);
                                cx.notify();
                            }
                        }
                        return true;
                    }
                    if letter('a') {
                        self.sftp_panel.select_all_chmod();
                        cx.notify();
                        return true;
                    }
                    if letter('c') {
                        if let Some(text) = self.sftp_panel.copy_chmod_selection() {
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                        }
                        return true;
                    }
                    if letter('x') {
                        if let Some(text) = self.sftp_panel.cut_chmod_selection() {
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                            let mode = self.sftp_panel.chmod_draft.clone();
                            self.dispatch(update_chmod_mode_action(&mode), window, cx);
                            cx.notify();
                        }
                        return true;
                    }
                }
                return true;
            }
            if let Some(text) = quick_connect_prefer_text(
                ev.prefer_character_input,
                modifiers.control,
                modifiers.alt,
                keystroke.key_char.as_deref(),
            ) {
                if let Some(text) = text {
                    if self.sftp_panel.append_chmod_text(text) {
                        let mode = self.sftp_panel.chmod_draft.clone();
                        self.dispatch(update_chmod_mode_action(&mode), window, cx);
                        cx.notify();
                    }
                }
                return true;
            }
            match keystroke.key.as_str() {
                "escape" | "esc" => {
                    self.sftp_panel.chmod_error = None;
                    self.dispatch(cancel_chmod_action(), window, cx);
                }
                "enter" | "return" => {
                    if chmod_focus == SftpChmodFocus::Cancel {
                        self.sftp_panel.chmod_error = None;
                        self.dispatch(cancel_chmod_action(), window, cx);
                    } else {
                        self.sftp_chmod_apply(window, cx);
                    }
                }
                "tab" => {
                    self.sftp_panel.chmod_focus = sftp_chmod_focus_step(
                        chmod_focus,
                        !modifiers.shift,
                        sftp.selected_count > 0,
                    );
                    cx.notify();
                }
                "backspace" | "bs" => {
                    if self.sftp_panel.backspace_chmod_text() {
                        let mode = self.sftp_panel.chmod_draft.clone();
                        self.dispatch(update_chmod_mode_action(&mode), window, cx);
                        cx.notify();
                    }
                }
                "delete" | "del" => {
                    if self.sftp_panel.delete_chmod_text() {
                        let mode = self.sftp_panel.chmod_draft.clone();
                        self.dispatch(update_chmod_mode_action(&mode), window, cx);
                        cx.notify();
                    }
                }
                "left" | "arrowleft" | "arrow_left" | "right" | "arrowright" | "arrow_right"
                | "home" | "end" => {
                    let motion = match keystroke.key.as_str() {
                        "left" | "arrowleft" | "arrow_left" => Motion::Left,
                        "right" | "arrowright" | "arrow_right" => Motion::Right,
                        "home" => Motion::Home,
                        _ => Motion::End,
                    };
                    if self.sftp_panel.move_chmod_caret(motion, modifiers.shift) {
                        cx.notify();
                    }
                }
                "space" => {
                    if chmod_focus == SftpChmodFocus::Cancel {
                        self.sftp_panel.chmod_error = None;
                        self.dispatch(cancel_chmod_action(), window, cx);
                    } else if chmod_focus == SftpChmodFocus::Apply {
                        self.sftp_chmod_apply(window, cx);
                    }
                }
                _ => {
                    let text = keystroke
                        .key_char
                        .as_deref()
                        .filter(|text| !text.is_empty())
                        .map(ToOwned::to_owned)
                        .or_else(|| {
                            (keystroke.key.chars().count() == 1).then(|| keystroke.key.clone())
                        });
                    if let Some(text) = text {
                        if self.sftp_panel.append_chmod_text(&text) {
                            let mode = self.sftp_panel.chmod_draft.clone();
                            self.dispatch(update_chmod_mode_action(&mode), window, cx);
                            cx.notify();
                        }
                    }
                }
            }
            return true;
        }

        if sftp.properties.visible {
            // Properties has one interactive control (Close); it is the only
            // stop and shows the focus ring. Esc / Enter / Space all close.
            if matches!(
                keystroke.key.as_str(),
                "escape" | "esc" | "enter" | "return" | "space"
            ) {
                self.dispatch(close_properties_action(), window, cx);
            }
            return true;
        }

        // Local remote-operation dialogs (Phase 16): new-folder / rename
        // prompt and the destructive delete confirmation.
        match self.sftp_panel.local_dialog.clone() {
            SftpLocalDialog::None => {}
            SftpLocalDialog::DeleteConfirm { .. } => {
                // Destructive confirmation: opens on Cancel; Tab moves
                // Cancel ↔ Delete and Enter / Space only activate the focused
                // button. The red Delete button only runs after Tab explicitly
                // moved the ring onto it. Esc cancels. Every key is consumed.
                if plain {
                    match keystroke.key.as_str() {
                        "escape" | "esc" => self.close_sftp_local_dialog(cx),
                        "tab" => {
                            self.sftp_panel.delete_focus = self.sftp_panel.delete_focus.other();
                            cx.notify();
                        }
                        "enter" | "return" | "space" => {
                            match sftp_delete_activation(self.sftp_panel.delete_focus) {
                                SftpDeleteActivation::Cancel => self.close_sftp_local_dialog(cx),
                                SftpDeleteActivation::Delete => {
                                    self.confirm_sftp_delete(window, cx)
                                }
                            }
                        }
                        _ => {}
                    }
                }
                return true;
            }
            SftpLocalDialog::Prompt { .. } => {
                let prompt_focus = self.sftp_panel.prompt_focus;
                // Typing / editing keys return the ring to the name field.
                if !matches!(
                    keystroke.key.as_str(),
                    "escape" | "esc" | "tab" | "enter" | "return" | "space"
                ) && prompt_focus != SftpPromptFocus::Field
                {
                    self.sftp_panel.prompt_focus = SftpPromptFocus::Field;
                    cx.notify();
                }
                if (modifiers.control || modifiers.alt || modifiers.platform)
                    && self.sftp_panel.prompt_focus != SftpPromptFocus::Field
                {
                    self.sftp_panel.prompt_focus = SftpPromptFocus::Field;
                    cx.notify();
                }
                let is_v = keystroke.key.eq_ignore_ascii_case("v")
                    || keystroke
                        .key_char
                        .as_deref()
                        .is_some_and(|ch| ch.eq_ignore_ascii_case("v"));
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
                            if self.sftp_panel.prompt_move_caret(motion, modifiers.shift) {
                                cx.notify();
                            }
                            return true;
                        }
                        if is_v {
                            if let Some(text) =
                                cx.read_from_clipboard().and_then(|item| item.text())
                            {
                                if self.sftp_panel.prompt_append_text(&text) {
                                    cx.notify();
                                }
                            }
                            return true;
                        }
                        if letter('a') {
                            if self.sftp_panel.prompt_select_all() {
                                cx.notify();
                            }
                            return true;
                        }
                        if letter('c') {
                            if let Some(text) = self.sftp_panel.prompt_copy_selection() {
                                cx.write_to_clipboard(ClipboardItem::new_string(text));
                            }
                            return true;
                        }
                        if letter('x') {
                            if let Some(text) = self.sftp_panel.prompt_cut_selection() {
                                cx.write_to_clipboard(ClipboardItem::new_string(text));
                                cx.notify();
                            }
                            return true;
                        }
                    }
                    return true;
                }
                if let Some(text) = quick_connect_prefer_text(
                    ev.prefer_character_input,
                    modifiers.control,
                    modifiers.alt,
                    keystroke.key_char.as_deref(),
                ) {
                    if let Some(text) = text {
                        if self.sftp_panel.prompt_append_text(text) {
                            cx.notify();
                        }
                    }
                    return true;
                }
                // Enter / Space activate only the focused stop: the field
                // keeps Enter = submit and Space = type a space; Cancel closes
                // and the primary button submits. Escape always closes.
                match keystroke.key.as_str() {
                    "escape" | "esc" => {
                        self.close_sftp_local_dialog(cx);
                        return true;
                    }
                    "enter" | "return" => {
                        match sftp_prompt_activation(prompt_focus) {
                            SftpPromptActivation::Submit => {
                                self.submit_sftp_local_prompt(window, cx)
                            }
                            SftpPromptActivation::Cancel => self.close_sftp_local_dialog(cx),
                        }
                        return true;
                    }
                    "tab" => {
                        self.sftp_panel.prompt_focus =
                            sftp_prompt_focus_step(prompt_focus, !modifiers.shift);
                        cx.notify();
                        return true;
                    }
                    "backspace" | "bs" => {
                        if self.sftp_panel.prompt_backspace() {
                            cx.notify();
                        }
                    }
                    "delete" | "del" => {
                        if self.sftp_panel.prompt_delete_text() {
                            cx.notify();
                        }
                    }
                    "left" | "arrowleft" | "arrow_left" | "right" | "arrowright"
                    | "arrow_right" | "home" | "end" => {
                        let motion = match keystroke.key.as_str() {
                            "left" | "arrowleft" | "arrow_left" => Motion::Left,
                            "right" | "arrowright" | "arrow_right" => Motion::Right,
                            "home" => Motion::Home,
                            _ => Motion::End,
                        };
                        if self.sftp_panel.prompt_move_caret(motion, modifiers.shift) {
                            cx.notify();
                        }
                    }
                    "space" => {
                        if prompt_focus == SftpPromptFocus::Field {
                            if self.sftp_panel.prompt_append_text(" ") {
                                cx.notify();
                            }
                        } else {
                            match sftp_prompt_activation(prompt_focus) {
                                SftpPromptActivation::Submit => {
                                    self.submit_sftp_local_prompt(window, cx)
                                }
                                SftpPromptActivation::Cancel => self.close_sftp_local_dialog(cx),
                            }
                        }
                    }
                    _ => {
                        let text = keystroke
                            .key_char
                            .as_deref()
                            .filter(|text| !text.is_empty())
                            .map(ToOwned::to_owned)
                            .or_else(|| {
                                (keystroke.key.chars().count() == 1).then(|| keystroke.key.clone())
                            });
                        if let Some(text) = text {
                            if self.sftp_panel.prompt_append_text(&text) {
                                cx.notify();
                            }
                        }
                    }
                }
                return true;
            }
        }
        false
    }

    /// Close the local SFTP prompt/confirm without touching the Host.
    fn close_sftp_local_dialog(&mut self, cx: &mut Context<Self>) {
        self.sftp_panel.close_local_dialog();
        cx.notify();
    }

    /// Submit the new-folder / rename prompt (Enter or the primary button).
    ///
    /// Local validation runs first: an empty / whitespace-only name sets the
    /// inline error and sends nothing. On success the captured prompt closes
    /// and the exact four-argument Host operation call is dispatched; the Host
    /// executes it and projects the outcome (listing/selection/status/error).
    fn submit_sftp_local_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let SftpLocalDialog::Prompt {
            kind,
            value,
            target_path,
            ..
        } = self.sftp_panel.local_dialog.clone()
        else {
            return;
        };
        match validate_prompt_value(kind, &value) {
            Err(error) => {
                self.sftp_panel.set_prompt_error(Some(error));
                cx.notify();
            }
            Ok(name) => {
                let sftp = self.state().sftp.clone();
                let action = match kind {
                    SftpPromptKind::NewFolder => {
                        create_directory_action(&sftp.local.path_text, &sftp.path_text, &name)
                    }
                    SftpPromptKind::Rename => {
                        rename_selected_action(&sftp.local.path_text, &target_path, &name)
                    }
                };
                self.sftp_panel.close_local_dialog();
                self.dispatch(action, window, cx);
                cx.notify();
            }
        }
    }

    /// Confirm the destructive remote delete (explicit red button only; Enter
    /// and Space never reach this method).
    ///
    /// The Host delete operations act on the *current* remote selection, not
    /// on arguments: before dispatching we verify that the Host selection is
    /// still exactly the one the confirm dialog showed (count + selection key).
    /// If a background refresh changed it, nothing is deleted and an inline
    /// error asks the user to close and re-select.
    fn confirm_sftp_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let SftpLocalDialog::DeleteConfirm {
            expected_selection_key,
            expected_count,
            single_file: _,
            ..
        } = self.sftp_panel.local_dialog.clone()
        else {
            return;
        };
        let sftp = self.state().sftp.clone();
        let same_selection =
            delete_selection_still_matches(&expected_selection_key, expected_count, &sftp);
        if !same_selection {
            self.sftp_panel.set_delete_error(Some(
                "The remote selection changed. Close this dialog and select the entries again.",
            ));
            cx.notify();
            return;
        }
        // The captured `single_file` flag was shown to the user; the live Host
        // flag agrees for the verified selection and picks the recursive batch
        // if the entry kind changed meanwhile.
        let action = delete_selection_action(sftp.selected_count, sftp.selection_single_file);
        self.sftp_panel.close_local_dialog();
        self.dispatch(action, window, cx);
        cx.notify();
    }

    /// Apply button / Enter in the chmod dialog. Local validation happens
    /// first; the Host is only called with a valid plan. The Host dialog apply
    /// handles both one selected entry and a multi-selection, and any Host
    /// error stays projected into the open dialog.
    fn sftp_chmod_apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sftp = self.state().sftp.clone();
        let draft = self.sftp_panel.chmod_draft.clone();
        let host_mode = sanitize_octal_input(&sftp.chmod.mode_text);
        match chmod_apply_plan(&draft, &host_mode, sftp.selected_count) {
            ChmodApplyPlan::InvalidMode => {
                self.sftp_panel.chmod_error =
                    Some(sftp_tr("Enter a three-digit octal mode such as 755.").to_owned());
                cx.notify();
            }
            ChmodApplyPlan::NoSelection => {
                self.sftp_panel.chmod_error =
                    Some(sftp_tr("Select an SFTP entry before changing permissions.").to_owned());
                cx.notify();
            }
            plan => {
                self.sftp_panel.chmod_error = None;
                for action in chmod_apply_actions(plan) {
                    self.dispatch(action, window, cx);
                }
            }
        }
    }

    /// Paint the SFTP modal on top of everything else. Priority: Host
    /// conflict > Host chmod > Host properties > local new-folder/rename prompt
    /// > local destructive delete confirm.
    pub(crate) fn sftp_subdialog_overlay(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        // Borrow the projected SFTP view through the frame's shared-state
        // handle instead of deep-cloning rows/dialogs on every frame.
        let state = self.state.clone();
        let sftp = &state.sftp;
        self.sftp_panel.sync_dialog_focus(sftp);
        if sftp.conflict.visible {
            let pending = self.sftp_panel.conflict_pending;
            return Some(conflict_overlay(
                theme,
                sftp,
                pending,
                self.sftp_panel.conflict_focus,
                cx,
            ));
        }
        if sftp.chmod.visible {
            self.sftp_panel.sync_chmod(&sftp.chmod);
            return Some(chmod_overlay(theme, sftp, &self.sftp_panel, cx));
        }
        if sftp.properties.visible {
            return Some(properties_overlay(theme, sftp, cx));
        }
        match &self.sftp_panel.local_dialog {
            SftpLocalDialog::None => None,
            SftpLocalDialog::Prompt {
                kind,
                value,
                error,
                target_name,
                target_path,
            } => Some(local_prompt_overlay(
                theme,
                *kind,
                value,
                self.sftp_panel.prompt_caret(),
                *error,
                target_name,
                target_path,
                &sftp.path_text,
                self.sftp_panel.prompt_focus,
                cx,
            )),
            SftpLocalDialog::DeleteConfirm {
                expected_count,
                names_text,
                paths,
                error,
                ..
            } => Some(delete_confirm_overlay(
                theme,
                names_text,
                paths,
                *expected_count,
                *error,
                self.sftp_panel.delete_focus,
                cx,
            )),
        }
    }
}

// ---------------------------------------------------------------------------
// Sub-dialog overlays
// ---------------------------------------------------------------------------

/// Full-window scrim. `on_scrim` is the action a left click outside the card
/// dispatches (Cancel/Close); `None` swallows the click (conflict prompt has
/// no implicit dismiss).
fn dialog_scrim(
    id: &'static str,
    card: Stateful<Div>,
    theme: &Theme,
    on_scrim: Option<ShellAction>,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    // Task-86: native SFTP Host dialog — full-bleed content, no scrim/backdrop.
    let _ = (theme, on_scrim, cx);
    div()
        .id(id)
        .occlude()
        .flex()
        .flex_col()
        .size_full()
        .bg(theme.window_bg)
        .child(card)
}

/// Shared modal card chrome; clicks inside never count as scrim clicks.
fn dialog_card(
    id: &'static str,
    width: f32,
    aria_label: SharedString,
    theme: &Theme,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    // Task-86: full-bleed native dialog card (no fixed width / rounded border /
    // shadow / scrim around it; OS titlebar is the only chrome).
    let _ = (width,);
    div()
        .id(id)
        .role(Role::Dialog)
        .aria_label(aria_label)
        .occlude()
        .flex()
        .flex_col()
        .w_full()
        .h_full()
        .min_h_0()
        .max_w_full()
        .max_h_full()
        .bg(theme.window_bg)
        .overflow_hidden()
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
}

/// Close-button wiring for [`dialog_header`]: Host-backed (properties / chmod /
/// conflict dismiss) or purely local (new-folder / rename / delete prompts).
enum DialogClose {
    None,
    Host {
        id: SharedString,
        action: ShellAction,
        aria_key: &'static str,
        enabled: bool,
    },
    Local {
        id: &'static str,
    },
}

/// Dialog title row, optionally with an icon close button on the right.
fn dialog_header(
    theme: &Theme,
    title: &str,
    close: DialogClose,
    cx: &mut Context<ShellView>,
) -> Div {
    // Task-86: the native dialog titlebar carries the title + X; never paint a
    // second title row / close glyph inside the dialog content.
    let embedded = true;
    if embedded {
        let _ = (theme, title, close, cx);
        return div();
    }
    let mut header = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_2()
        .h(px(44.0))
        .flex_none()
        .w_full()
        .px_4()
        .border_b_1()
        .border_color(theme.border)
        .child(
            div()
                .text_size(px(15.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .child(SharedString::from(title.to_owned())),
        );
    match close {
        DialogClose::None => {}
        DialogClose::Host {
            id,
            action,
            aria_key,
            enabled,
        } => {
            header = header.child(icon_action_button(
                id,
                "close",
                SharedString::from(sftp_tr(aria_key)),
                SharedString::from(sftp_tr(aria_key)),
                theme,
                enabled,
                action,
                None,
                cx,
                24.0,
            ));
        }
        DialogClose::Local { id } => {
            header = header.child(
                div()
                    .id(id)
                    .role(Role::Button)
                    .aria_label(SharedString::from(i18n::t("Cancel")))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(24.0))
                    .rounded(px(4.0))
                    .cursor_pointer()
                    .hover(|style| style.bg(theme.hover_bg))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _ev, _window, cx| {
                            cx.stop_propagation();
                            this.close_sftp_local_dialog(cx);
                        }),
                    )
                    .child(icons::icon("close", 14.0, theme.text_secondary)),
            );
        }
    }
    header
}

/// Localized entry-kind value for the SFTP Properties dialog. The Host projects
/// the fixed English words `Directory` / `File` / `Symlink` / `Other`; unknown
/// values pass through verbatim.
fn sftp_kind_display(kind: &str) -> String {
    let trimmed = kind.trim();
    match trimmed {
        "Directory" => i18n::t("Directory").to_owned(),
        "File" => i18n::t("File").to_owned(),
        "Symlink" => i18n::t("Symlink").to_owned(),
        "Other" => i18n::t("Other").to_owned(),
        _ => trimmed.to_owned(),
    }
}

/// Properties row: muted label column + wrapping value.
fn property_row(theme: &Theme, label_key: &'static str, value: &str, mono: bool) -> Div {
    let mut value_div = div()
        .flex_1()
        .min_w_0()
        .text_xs()
        .text_color(theme.text_primary);
    if mono {
        value_div = value_div.font_family("Consolas");
    }
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .w_full()
        .min_w_0()
        .child(
            div()
                .flex_none()
                .w(px(72.0))
                .text_xs()
                .text_color(theme.text_muted)
                .child(i18n::t(label_key)),
        )
        .child(value_div.child(SharedString::from(value.to_owned())))
}

fn properties_overlay(
    theme: &Theme,
    sftp: &SftpView,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let p = &sftp.properties;
    let title = i18n::t("Properties");
    let header = dialog_header(
        theme,
        title,
        DialogClose::Host {
            id: SharedString::from("sftp-properties-close-icon"),
            action: close_properties_action(),
            aria_key: "Close properties",
            enabled: true,
        },
        cx,
    );
    let body = div()
        .id("sftp-properties-body")
        .flex()
        .flex_col()
        .gap_2()
        .flex_1()
        .min_h_0()
        .w_full()
        .px_4()
        .py_3()
        .overflow_y_scroll()
        .child(property_row(theme, "Name", &p.name_text, false))
        .child(property_row(theme, "Path", &p.path_text, true))
        .child(property_row(
            theme,
            "Kind",
            &sftp_kind_display(&p.kind_text),
            false,
        ))
        .child(property_row(theme, "Size", &p.size_text, false))
        .child(property_row(theme, "Modified", &p.modified_text, false))
        .child(property_row(
            theme,
            "Permissions",
            &p.permissions_text,
            true,
        ));
    let footer = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_end()
        .gap_2()
        .flex_none()
        .w_full()
        .px_4()
        .py_3()
        .border_t_1()
        .border_color(theme.border)
        .child(ShellView::focus_ring_wrap(
            action_button(
                SharedString::from("sftp-properties-close"),
                SharedString::from(i18n::t("Close")),
                SharedString::from(sftp_tr("Close properties")),
                theme,
                true,
                close_properties_action(),
                None,
                cx,
            ),
            true,
            theme,
        ));
    let card = dialog_card(
        "sftp-properties-card",
        460.0,
        SharedString::from(title),
        theme,
        cx,
    )
    .child(header)
    .child(body)
    .child(footer);
    dialog_scrim(
        "sftp-properties-scrim",
        card,
        theme,
        Some(close_properties_action()),
        cx,
    )
}

impl SftpPanelState {
    /// Right-click context-menu capability snapshot for the chmod draft.
    #[must_use]
    pub(crate) fn text_menu_caps_chmod(&self) -> crate::view::text_context_menu::TextMenuCaps {
        crate::view::text_context_menu::TextMenuCaps {
            has_selection: self.chmod_caret.has_selection(),
            has_text: !self.chmod_draft.is_empty(),
            editable: self.chmod_seeded,
            masked: false,
            paste_available: false,
        }
    }

    /// Right-click context-menu capability snapshot for the active New Folder /
    /// Rename prompt value (no prompt open => every row disabled).
    #[must_use]
    pub(crate) fn text_menu_caps_prompt(&self) -> crate::view::text_context_menu::TextMenuCaps {
        if let Some(edit) = self.inline_edit.as_ref() {
            return crate::view::text_context_menu::TextMenuCaps {
                has_selection: edit.caret.has_selection(),
                has_text: !edit.text.is_empty(),
                editable: !edit.pending,
                masked: false,
                paste_available: false,
            };
        }
        let SftpLocalDialog::Prompt { value, .. } = &self.local_dialog else {
            return crate::view::text_context_menu::TextMenuCaps::default();
        };
        crate::view::text_context_menu::TextMenuCaps {
            has_selection: self.prompt_caret().has_selection(),
            has_text: !value.is_empty(),
            editable: true,
            masked: false,
            paste_available: false,
        }
    }
}

fn chmod_overlay(
    theme: &Theme,
    sftp: &SftpView,
    panel: &SftpPanelState,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let chmod = &sftp.chmod;
    let title = i18n::t("Change Permissions");
    let header = dialog_header(
        theme,
        title,
        DialogClose::Host {
            id: SharedString::from("sftp-chmod-close-icon"),
            action: cancel_chmod_action(),
            aria_key: "Close chmod",
            enabled: true,
        },
        cx,
    );

    let host_mode = sanitize_octal_input(&chmod.mode_text);
    let draft = panel.chmod_draft.clone();
    let multi = sftp.selected_count > 1;
    let symbolic = mode_symbolic(&draft);
    let local_error = panel.chmod_error.clone().unwrap_or_default();
    let host_error = if local_error.is_empty() && draft == host_mode {
        localize_chmod_error(&chmod.error_text)
    } else {
        String::new()
    };
    let error_line = if !local_error.is_empty() {
        local_error
    } else {
        host_error
    };

    let target_row = div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .w_full()
        .min_w_0()
        .child(
            div()
                .flex_none()
                .w(px(72.0))
                .text_xs()
                .text_color(theme.text_muted)
                .child(i18n::t("Path")),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .font_family("Consolas")
                .text_color(theme.text_primary)
                .child(SharedString::from(chmod_target_text(&chmod.path_text))),
        );
    // Stage F / task-4: the chmod field is the dialog's focused field; keep its
    // caret row while an inline IME preedit is painted.
    let input_text = if draft.is_empty() && !super::ime_preedit::is_painting() {
        div()
            .flex()
            .flex_row()
            .items_center()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .flex_none()
                    .text_size(px(13.0))
                    .font_family("Consolas")
                    .text_color(theme.text_muted)
                    .child("755"),
            )
            .child(div().flex_none().w(px(1.0)).h(px(16.0)).bg(theme.accent))
    } else {
        text_edit::line_with_caret(
            &draft,
            panel.chmod_caret,
            13.0,
            theme.text_primary,
            theme.accent,
            Rgba {
                a: 0.32,
                ..theme.accent
            },
        )
        .font_family("Consolas")
    };
    let input_box = div()
        .id("sftp-chmod-input")
        .role(Role::TextInput)
        .aria_label(SharedString::from(i18n::t("Permissions (octal)")))
        .aria_description(SharedString::from(sftp_tr(
            "The current permission mode is three octal digits (0-7), for example 755.",
        )))
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .h(px(30.0))
        .flex_1()
        .min_w_0()
        .px_2()
        .rounded_md()
        .bg(theme.input_bg)
        .border_1()
        .border_color(if panel.chmod_focus == SftpChmodFocus::Field {
            theme.focus_ring
        } else {
            theme.input_border
        })
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, ev: &gpui::MouseDownEvent, _window, cx| {
                cx.stop_propagation();
                this.open_text_context_menu(
                    crate::view::text_context_menu::TextMenuTarget::SftpChmod,
                    ev.position.x.as_f32(),
                    ev.position.y.as_f32(),
                    cx,
                );
            }),
        )
        .child(input_text)
        .child(
            div()
                .flex_none()
                .text_size(px(12.0))
                .font_family("Consolas")
                .text_color(theme.text_muted)
                .child(SharedString::from(symbolic)),
        );

    let mut body = div()
        .id("sftp-chmod-body")
        .flex()
        .flex_col()
        .gap_2()
        .flex_1()
        .min_h_0()
        .w_full()
        .px_4()
        .py_3()
        .overflow_y_scroll()
        .child(target_row)
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .w_full()
                .min_w_0()
                .child(
                    div()
                        .flex_none()
                        .w(px(72.0))
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child(i18n::t("Permissions (octal)")),
                )
                .child(input_box),
        )
        .child(
            div()
                .text_size(px(12.0))
                .text_color(theme.text_muted)
                .child(sftp_tr(
                    "The current permission mode is three octal digits (0-7), for example 755.",
                )),
        );
    if multi {
        body = body.child(
            div()
                .w_full()
                .min_w_0()
                .text_xs()
                .text_color(theme.caution)
                .child(sftp_tr(
                    "The mode is applied to every selected remote entry.",
                )),
        );
    }
    if !error_line.is_empty() {
        body = body.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .w_full()
                .min_w_0()
                .child(icons::icon("warning", 14.0, theme.critical))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_color(theme.critical)
                        .child(SharedString::from(error_line)),
                ),
        );
    }

    let apply_enabled = sftp.selected_count > 0;
    let cancel = action_button(
        SharedString::from("sftp-chmod-cancel"),
        SharedString::from(i18n::t("Cancel")),
        SharedString::from(sftp_tr("Close chmod")),
        theme,
        true,
        cancel_chmod_action(),
        None,
        cx,
    );
    let apply_base = div()
        .id("sftp-chmod-apply")
        .role(Role::Button)
        .aria_label(SharedString::from(i18n::t("Apply")))
        .aria_description(SharedString::from(sftp_tr(
            "The current permission mode is three octal digits (0-7), for example 755.",
        )))
        // E4: disabled while nothing is selected (real UIA IsEnabled=false).
        .aria_disabled(!apply_enabled)
        .h(px(24.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .px_3()
        .rounded_md()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .child(i18n::t("Apply"));
    let apply = if apply_enabled {
        apply_base
            .cursor_pointer()
            .bg(theme.accent)
            .text_color(theme.accent_text)
            .hover(|style| style.bg(theme.accent_hover))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, window, cx| {
                    cx.stop_propagation();
                    this.sftp_chmod_apply(window, cx);
                }),
            )
    } else {
        apply_base
            .cursor_not_allowed()
            .bg(theme.control_bg.opacity(0.5))
            .text_color(theme.text_disabled)
            .opacity(0.55)
    };
    let apply = accessibility::with_tooltip(apply, SharedString::from(i18n::t("Apply")), theme);
    let apply = if panel.chmod_focus == SftpChmodFocus::Apply {
        apply.border_1().border_color(theme.focus_ring)
    } else {
        apply
    };
    let footer = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_end()
        .gap_2()
        .flex_none()
        .w_full()
        .px_4()
        .py_3()
        .border_t_1()
        .border_color(theme.border)
        .child(ShellView::focus_ring_wrap(
            cancel,
            panel.chmod_focus == SftpChmodFocus::Cancel,
            theme,
        ))
        .child(apply);

    let card = dialog_card(
        "sftp-chmod-card",
        440.0,
        SharedString::from(title),
        theme,
        cx,
    )
    .child(header)
    .child(body)
    .child(footer);
    dialog_scrim(
        "sftp-chmod-scrim",
        card,
        theme,
        Some(cancel_chmod_action()),
        cx,
    )
}

/// Which visual style a local SFTP dialog button uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DialogButtonKind {
    Secondary,
    Primary,
    Danger,
}

/// Local SFTP dialog button with a closure handler (no `ShellAction`): used by
/// the new-folder / rename prompt and the destructive delete confirmation.
#[allow(clippy::too_many_arguments)]
fn local_dialog_button(
    id: SharedString,
    label: SharedString,
    hint: SharedString,
    theme: &Theme,
    kind: DialogButtonKind,
    enabled: bool,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    // E4: the disabled local dialog button (empty name, pending submit, ...)
    // stays announced with its reason and a real AccessKit disabled state.
    let tooltip: SharedString = if enabled { label.clone() } else { hint.clone() };
    let base = div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
        .aria_description(hint)
        .aria_disabled(!enabled)
        .h(px(24.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .px_3()
        .rounded_md()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .child(label);
    if !enabled {
        return accessibility::with_tooltip(
            base.cursor_not_allowed()
                .bg(theme.control_bg.opacity(0.5))
                .text_color(theme.text_disabled)
                .opacity(0.55),
            tooltip,
            theme,
        );
    }
    let styled = match kind {
        DialogButtonKind::Secondary => base
            .cursor_pointer()
            .bg(theme.control_bg)
            .text_color(theme.text_secondary)
            .hover(|style| {
                style
                    .bg(theme.control_hover_bg)
                    .text_color(theme.text_primary)
            }),
        DialogButtonKind::Primary => base
            .cursor_pointer()
            .bg(theme.accent)
            .text_color(theme.accent_text)
            .hover(|style| style.bg(theme.accent_hover)),
        DialogButtonKind::Danger => base
            .cursor_pointer()
            .bg(theme.critical)
            .text_color(theme.accent_text)
            .hover(|style| style.opacity(0.9)),
    };
    accessibility::with_tooltip(
        styled.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _ev, window, cx| {
                cx.stop_propagation();
                on_click(this, window, cx);
            }),
        ),
        tooltip,
        theme,
    )
}

/// Modal scrim for the local SFTP prompts. `cancel_on_backdrop` closes the
/// dialog on a backdrop left click when true (non-destructive prompts); when
/// false (destructive delete confirm) the click is only swallowed.
fn local_dialog_scrim(
    id: &'static str,
    card: Stateful<Div>,
    theme: &Theme,
    cancel_on_backdrop: bool,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    // Task-86: native SFTP local prompt/confirm — full-bleed content, no scrim.
    let _ = (theme, cancel_on_backdrop, cx);
    div()
        .id(id)
        .occlude()
        .flex()
        .flex_col()
        .size_full()
        .bg(theme.window_bg)
        .child(card)
}

/// Error line shared by the local prompt / delete overlays.
fn local_error_line(theme: &Theme, error: &'static str) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .w_full()
        .min_w_0()
        .child(icons::icon("warning", 14.0, theme.critical))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .whitespace_normal()
                .text_xs()
                .text_color(theme.critical)
                .child(SharedString::from(sftp_tr(error).to_owned())),
        )
}

/// Local "New Folder" / "Rename" prompt (Phase 16). Single-line input:
/// typing, Space, Backspace and Ctrl+V are handled in
/// `handle_sftp_subdialog_key`; Enter submits (validated locally), Escape / × /
/// backdrop cancel without any Host call.
#[allow(clippy::too_many_arguments)]
fn local_prompt_overlay(
    theme: &Theme,
    kind: SftpPromptKind,
    value: &str,
    caret: Caret,
    error: Option<&'static str>,
    target_name: &str,
    target_path: &str,
    remote_dir: &str,
    focus: SftpPromptFocus,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let title = i18n::t(kind.title());
    let header = dialog_header(
        theme,
        title,
        DialogClose::Local {
            id: "sftp-prompt-close",
        },
        cx,
    );
    let label = i18n::t(kind.field_label());
    let placeholder = i18n::t(kind.placeholder());
    let hint = i18n::t(kind.hint());

    let mut body = div()
        .id("sftp-prompt-body")
        .flex()
        .flex_col()
        .gap_2()
        .flex_1()
        .min_h_0()
        .w_full()
        .px_4()
        .py_3()
        .overflow_y_scroll();

    // Context: what is being renamed, or where the folder will be created.
    if kind == SftpPromptKind::Rename {
        let name = target_name.trim();
        let name = if name.is_empty() { "—" } else { name };
        let path = target_path.trim();
        body = body.child(
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .w_full()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(12.0))
                        .text_color(theme.text_muted)
                        .child(sftp_tr("Rename target")),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child(SharedString::from(name.to_owned())),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .whitespace_normal()
                        .text_size(px(12.0))
                        .font_family("Consolas")
                        .text_color(theme.text_secondary)
                        .child(SharedString::from(path.to_owned())),
                ),
        );
    } else {
        body = body.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .w_full()
                .min_w_0()
                .child(
                    div()
                        .flex_none()
                        .text_size(px(12.0))
                        .text_color(theme.text_muted)
                        .child(sftp_tr("Current remote directory:")),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.0))
                        .font_family("Consolas")
                        .text_color(theme.text_secondary)
                        .child(SharedString::from(remote_dir.trim().to_owned())),
                ),
        );
    }

    body = body.child(
        div()
            .text_size(px(12.0))
            .text_color(theme.text_secondary)
            .child(SharedString::from(label.to_owned())),
    );
    let mut input = div()
        .id("sftp-prompt-input")
        .role(Role::TextInput)
        .aria_label(SharedString::from(label.to_owned()))
        .aria_description(SharedString::from(hint.to_owned()))
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .h(px(30.0))
        .w_full()
        .min_w_0()
        .px_2()
        .rounded_md()
        .bg(theme.input_bg)
        .border_1()
        .border_color(if focus == SftpPromptFocus::Field {
            if error.is_some() {
                theme.critical
            } else {
                theme.focus_ring
            }
        } else {
            theme.input_border
        })
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, ev: &gpui::MouseDownEvent, _window, cx| {
                cx.stop_propagation();
                this.open_text_context_menu(
                    crate::view::text_context_menu::TextMenuTarget::SftpPrompt,
                    ev.position.x.as_f32(),
                    ev.position.y.as_f32(),
                    cx,
                );
            }),
        );
    // Stage F / task-4: the prompt field is focused; keep its caret row while
    // an inline IME preedit is painted.
    if value.is_empty() && !super::ime_preedit::is_painting() {
        input = input
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(12.0))
                    .text_color(theme.text_muted)
                    .child(SharedString::from(placeholder.to_owned())),
            )
            .child(div().flex_none().w(px(1.0)).h(px(16.0)).bg(theme.accent));
    } else {
        input = input.child(text_edit::line_with_caret(
            value,
            caret,
            13.0,
            theme.text_primary,
            theme.accent,
            Rgba {
                a: 0.32,
                ..theme.accent
            },
        ));
    }
    body = body.child(input).child(
        div()
            .w_full()
            .min_w_0()
            .whitespace_normal()
            .text_size(px(12.0))
            .text_color(theme.text_muted)
            .child(SharedString::from(hint.to_owned())),
    );
    if let Some(error) = error {
        body = body.child(local_error_line(theme, error));
    }

    let cancel = ShellView::focus_ring_wrap(
        local_dialog_button(
            SharedString::from("sftp-prompt-cancel"),
            SharedString::from(i18n::t("Cancel")),
            SharedString::from(i18n::t("Cancel")),
            theme,
            DialogButtonKind::Secondary,
            true,
            cx,
            |this, _window, cx| this.close_sftp_local_dialog(cx),
        ),
        focus == SftpPromptFocus::Cancel,
        theme,
    );
    let primary = ShellView::focus_ring_wrap(
        local_dialog_button(
            SharedString::from("sftp-prompt-primary"),
            SharedString::from(i18n::t(kind.primary_label())),
            SharedString::from(i18n::t(kind.primary_label())),
            theme,
            DialogButtonKind::Primary,
            true,
            cx,
            |this, window, cx| this.submit_sftp_local_prompt(window, cx),
        ),
        focus == SftpPromptFocus::Primary,
        theme,
    );
    let footer = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_end()
        .gap_2()
        .flex_none()
        .w_full()
        .px_4()
        .py_3()
        .border_t_1()
        .border_color(theme.border)
        .child(cancel)
        .child(primary);

    let card = dialog_card(
        "sftp-prompt-card",
        420.0,
        SharedString::from(title),
        theme,
        cx,
    )
    .child(header)
    .child(body)
    .child(footer);
    local_dialog_scrim("sftp-prompt-scrim", card, theme, true, cx)
}

/// Local destructive delete confirmation (Phase 16). No Enter / Space / Tab /
/// Escape shortcut confirms or closes it: only the explicit red Delete button
/// dispatches (Cancel closes). The dialog shows the captured target(s) and the
/// destructive consequence.
fn delete_confirm_overlay(
    theme: &Theme,
    names_text: &str,
    paths: &[String],
    count: i32,
    error: Option<&'static str>,
    focus: SftpDeleteFocus,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let title = sftp_tr("Delete Remote Entry");
    let header = dialog_header(theme, title, DialogClose::None, cx);
    let mut body = div()
        .id("sftp-delete-body")
        .flex()
        .flex_col()
        .gap_2()
        .flex_1()
        .min_h_0()
        .w_full()
        .px_4()
        .py_3()
        .overflow_y_scroll()
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .w_full()
                .min_w_0()
                .child(icons::icon("warning", 16.0, theme.critical))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child(SharedString::from(names_text.to_owned())),
                ),
        );
    if count > 1 {
        let mut list = div()
            .id("sftp-delete-paths")
            .flex()
            .flex_col()
            .gap_0p5()
            .w_full()
            .min_w_0()
            .max_h(px(140.0))
            .overflow_y_scroll()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(theme.input_bg)
            .border_1()
            .border_color(theme.input_border);
        if paths.is_empty() {
            list = list.child(
                div()
                    .text_size(px(12.0))
                    .text_color(theme.text_muted)
                    .child("—"),
            );
        } else {
            for (index, path) in paths.iter().enumerate() {
                list = list.child(
                    div()
                        .id(SharedString::from(format!("sftp-delete-path-{index}")))
                        .w_full()
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.0))
                        .font_family("Consolas")
                        .text_color(theme.text_primary)
                        .aria_label(SharedString::from(path.clone()))
                        .child(SharedString::from(path.clone())),
                );
            }
        }
        body = body.child(list);
    } else {
        let path = paths.first().map(String::as_str).unwrap_or("");
        body = body.child(
            div()
                .w_full()
                .min_w_0()
                .whitespace_normal()
                .text_size(px(12.0))
                .font_family("Consolas")
                .text_color(theme.text_secondary)
                .child(SharedString::from(path.to_owned())),
        );
    }
    let hint = if count > 1 {
        fill_template(
            i18n::t(
                "This permanently removes the {0} selected remote entries, directories recursively.",
            ),
            &[&count.to_string()],
        )
    } else {
        i18n::t("This permanently removes the remote entry.").to_owned()
    };
    body = body.child(
        div()
            .w_full()
            .min_w_0()
            .whitespace_normal()
            .text_size(px(12.0))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme.critical)
            .child(SharedString::from(hint)),
    );
    if let Some(error) = error {
        body = body.child(local_error_line(theme, error));
    }

    let cancel = ShellView::focus_ring_wrap(
        local_dialog_button(
            SharedString::from("sftp-delete-cancel"),
            SharedString::from(i18n::t("Cancel")),
            SharedString::from(i18n::t("Cancel")),
            theme,
            DialogButtonKind::Secondary,
            true,
            cx,
            |this, _window, cx| this.close_sftp_local_dialog(cx),
        ),
        focus == SftpDeleteFocus::Cancel,
        theme,
    );
    let delete = ShellView::focus_ring_wrap(
        local_dialog_button(
            SharedString::from("sftp-delete-confirm"),
            SharedString::from(i18n::t("Delete")),
            SharedString::from(sftp_tr("Delete Remote Entry")),
            theme,
            DialogButtonKind::Danger,
            true,
            cx,
            |this, window, cx| this.confirm_sftp_delete(window, cx),
        ),
        focus == SftpDeleteFocus::Delete,
        theme,
    );
    let footer = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_end()
        .gap_2()
        .flex_none()
        .w_full()
        .px_4()
        .py_3()
        .border_t_1()
        .border_color(theme.border)
        .child(cancel)
        .child(delete);

    let card = dialog_card(
        "sftp-delete-card",
        440.0,
        SharedString::from(title),
        theme,
        cx,
    )
    .child(header)
    .child(body)
    .child(footer);
    // Destructive confirm: backdrop clicks are swallowed, never cancel/confirm.
    local_dialog_scrim("sftp-delete-scrim", card, theme, false, cx)
}

fn conflict_overlay(
    theme: &Theme,
    sftp: &SftpView,
    pending: bool,
    focus: SftpConflictFocus,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let conflict = &sftp.conflict;
    let title = i18n::t("Resolve conflicts");
    // Dismiss paths: the × close button, Escape and a backdrop click all send
    // `cancel_sftp_conflict([])` (the Host keeps the conflicting paths
    // skipped). Enter / Space never resolve a choice; only the explicit
    // policy buttons do. While a resolution is in flight, every button,
    // close, backdrop and key is ignored until the Host answers.
    let header = dialog_header(
        theme,
        title,
        DialogClose::Host {
            id: SharedString::from("sftp-conflict-close-icon"),
            action: cancel_conflict_action(),
            aria_key: "Cancel conflict resolution",
            enabled: !pending,
        },
        cx,
    );
    let headline = fill_template(
        i18n::t("{0} destination path(s) already exist."),
        &[&conflict.count.to_string()],
    );
    let route = fill_template(
        i18n::t("{0} → {1}"),
        &[
            conflict.source_text.trim(),
            conflict.destination_text.trim(),
        ],
    );

    let mut paths = div()
        .id("sftp-conflict-paths")
        .flex()
        .flex_col()
        .gap_0p5()
        .w_full()
        .min_w_0()
        .max_h(px(140.0))
        .overflow_y_scroll()
        .px_2()
        .py_1()
        .rounded_md()
        .bg(theme.input_bg)
        .border_1()
        .border_color(theme.input_border);
    if conflict.paths.is_empty() {
        paths = paths.child(
            div()
                .text_size(px(12.0))
                .font_family("Consolas")
                .text_color(theme.text_secondary)
                .child(SharedString::from(conflict.paths_text.clone())),
        );
    } else {
        for (index, path) in conflict.paths.iter().enumerate() {
            paths = paths.child(
                div()
                    .id(SharedString::from(format!("sftp-conflict-path-{index}")))
                    .w_full()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.0))
                    .font_family("Consolas")
                    .text_color(theme.text_primary)
                    .aria_label(SharedString::from(path.clone()))
                    .child(SharedString::from(path.clone())),
            );
        }
    }

    let body = div()
        .id("sftp-conflict-body")
        .flex()
        .flex_col()
        .gap_2()
        .flex_1()
        .min_h_0()
        .w_full()
        .px_4()
        .py_3()
        .overflow_y_scroll()
        .child(
            div()
                .w_full()
                .min_w_0()
                .text_size(px(13.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.text_primary)
                .child(SharedString::from(headline)),
        )
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .w_full()
                .min_w_0()
                .child(icons::icon("sync", 14.0, theme.text_secondary))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .whitespace_normal()
                        .text_size(px(12.0))
                        .font_family("Consolas")
                        .text_color(theme.text_secondary)
                        .child(SharedString::from(route)),
                ),
        )
        .child(
            div()
                .text_xs()
                .text_color(theme.text_secondary)
                .child(i18n::t("Conflicting paths")),
        )
        .child(paths)
        .child(
            div()
                .w_full()
                .min_w_0()
                .whitespace_normal()
                .text_size(px(12.0))
                .text_color(theme.text_muted)
                .child(i18n::t(
                    "Overwrite replaces, Rename keeps both, Skip leaves them as-is.",
                )),
        );

    let cancel = action_button(
        SharedString::from("sftp-conflict-cancel"),
        SharedString::from(i18n::t("Cancel")),
        SharedString::from(i18n::t("Cancel")),
        theme,
        !pending,
        cancel_conflict_action(),
        None,
        cx,
    );
    let skip = action_button(
        SharedString::from("sftp-conflict-skip"),
        SharedString::from(i18n::t(ConflictChoice::Skip.label())),
        SharedString::from(i18n::t(ConflictChoice::Skip.label())),
        theme,
        !pending,
        resolve_conflict_action(ConflictChoice::Skip),
        None,
        cx,
    );
    let rename = action_button(
        SharedString::from("sftp-conflict-rename"),
        SharedString::from(i18n::t(ConflictChoice::Rename.label())),
        SharedString::from(i18n::t(ConflictChoice::Rename.label())),
        theme,
        !pending,
        resolve_conflict_action(ConflictChoice::Rename),
        None,
        cx,
    );
    let overwrite_label = SharedString::from(i18n::t(ConflictChoice::Overwrite.label()));
    let overwrite_tip: SharedString = overwrite_label.clone();
    let overwrite_base = div()
        .id("sftp-conflict-overwrite")
        .role(Role::Button)
        .aria_label(overwrite_label.clone())
        .aria_description(overwrite_label.clone())
        // E4: disabled while the conflict resolution is in flight.
        .aria_disabled(pending)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .h(px(24.0))
        .px_3()
        .rounded_md()
        .bg(theme.critical)
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.accent_text)
        .child(overwrite_label);
    let overwrite = if pending {
        overwrite_base.cursor_not_allowed().opacity(0.55)
    } else {
        overwrite_base
            .cursor_pointer()
            .hover(|style| style.opacity(0.9))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, window, cx| {
                    cx.stop_propagation();
                    this.dispatch(
                        resolve_conflict_action(ConflictChoice::Overwrite),
                        window,
                        cx,
                    );
                }),
            )
    };
    let overwrite = accessibility::with_tooltip(overwrite, overwrite_tip, theme);

    let footer = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_end()
        .gap_2()
        .flex_none()
        .w_full()
        .px_4()
        .py_3()
        .border_t_1()
        .border_color(theme.border)
        .when(pending, |el| {
            el.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(sftp_tr("Resolving conflict…")),
            )
        })
        .child(ShellView::focus_ring_wrap(
            cancel,
            focus == SftpConflictFocus::Cancel,
            theme,
        ))
        .child(ShellView::focus_ring_wrap(
            skip,
            focus == SftpConflictFocus::Skip,
            theme,
        ))
        .child(ShellView::focus_ring_wrap(
            rename,
            focus == SftpConflictFocus::Rename,
            theme,
        ))
        .child(if focus == SftpConflictFocus::Overwrite {
            overwrite.border_1().border_color(theme.focus_ring)
        } else {
            overwrite
        });

    let card = dialog_card(
        "sftp-conflict-card",
        460.0,
        SharedString::from(title),
        theme,
        cx,
    )
    .child(header)
    .child(body)
    .child(footer);
    // Backdrop click dismisses (cancels) the prompt unless a resolution is
    // already in flight. Escape does the same through the key handler.
    dialog_scrim(
        "sftp-conflict-scrim",
        card,
        theme,
        (!pending).then_some(cancel_conflict_action()),
        cx,
    )
}

/// Debug helper so tests can describe chmod routing plans.
impl fmt::Display for ChmodApplyPlan {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ChmodApplyPlan::HostApply => write!(f, "host-apply"),
            ChmodApplyPlan::SyncThenApply { mode } => write!(f, "sync-then-apply:{mode}"),
            ChmodApplyPlan::InvalidMode => write!(f, "invalid-mode"),
            ChmodApplyPlan::NoSelection => write!(f, "no-selection"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file_row(name: &str, is_dir: bool, is_parent: bool, selected: bool) -> FileRowData {
        FileRowData {
            name: name.to_owned(),
            path_text: format!("/srv/app/{name}"),
            kind_text: if is_dir { "dir" } else { "file" }.to_owned(),
            size_text: if is_dir {
                "—".to_owned()
            } else {
                "12 B".to_owned()
            },
            modified_text: "2026-12-19 10:00".to_owned(),
            permissions_text: "rw-r--r--".to_owned(),
            is_dir,
            is_symlink: false,
            is_parent,
            selected,
            name_head: name.to_owned(),
            name_tail: name.to_owned(),
        }
    }

    fn projection_with_sftp() -> ShellProjection {
        serde_json::from_str::<ShellProjection>(r#"{
            "sftp_visible": true,
            "sftp_available": true,
            "sftp_path_text": "/srv/app",
            "sftp_column_ratio": 0.4,
            "sftp_listing_kind_text": "rows",
            "sftp_listing_rows_text": "",
            "sftp_listing_session_key_text": "",
            "sftp_listing_path_text": "",
            "sftp_listing_error_text": "",
            "sftp_remote_target_text": "/srv/app/a.txt",
            "sftp_secondary_target_text": "",
            "sftp_permissions_text": "rw-r--r--",
            "sftp_session_status_kind_text": "ready",
            "sftp_session_status_reason_text": "",
            "sftp_session_status_detail_text": "",
            "sftp_session_status_session_key_text": "sess-1",
            "sftp_remote_edit_active": false,
            "sftp_remote_edit_loading": false,
            "sftp_remote_edit_loading_text": "",
            "sftp_spinner_phase": 3,
            "sftp_rows": [
                {"name": "..", "path_text": "/srv", "is_dir": true, "is_parent": true},
                {"name": "a.txt", "path_text": "/srv/app/a.txt", "size_text": "12 B", "modified_text": "2026-12-19 10:00", "permissions_text": "rw-r--r--"},
                {"name": "src", "path_text": "/srv/app/src", "is_dir": true, "selected": true}
            ],
            "sftp_crumbs": [
                {"label": "/", "path": "/"},
                {"label": "srv", "path": "/srv"},
                {"label": "app", "path": "/srv/app"}
            ],
            "sftp_selected_index": 1,
            "sftp_sort_column_text": "size",
            "sftp_sort_ascending": false,
            "sftp_show_hidden": true,
            "sftp_item_count": 2,
            "sftp_dir_count": 1,
            "sftp_empty_text": "",
            "sftp_selected_name_text": "a.txt",
            "sftp_selected_path_text": "/srv/app/a.txt",
            "sftp_selected_permissions_text": "644",
            "sftp_selection_key_text": "/srv/app/a.txt\n/srv/app/src",
            "sftp_selected_count": 2,
            "sftp_menu_target_kind_text": "multi",
            "sftp_selection_single_file": false,
            "local_path_text": "C:\\work",
            "local_rows": [
                {"name": "..", "path_text": "C:\\", "is_dir": true, "is_parent": true},
                {"name": "notes.txt", "path_text": "C:\\work\\notes.txt", "size_text": "3 B", "selected": true}
            ],
            "local_crumbs": [
                {"label": "C:\\", "path": "C:\\"},
                {"label": "work", "path": "C:\\work"}
            ],
            "local_path_separator": "\\",
            "local_sort_column_text": "name",
            "local_sort_ascending": true,
            "local_show_hidden": false,
            "local_item_count": 1,
            "local_dir_count": 0,
            "local_empty_text": "",
            "local_error_text": "",
            "local_error_kind_text": "",
            "local_error_retryable": false,
            "local_selected_count": 1,
            "local_collapsed": false,
            "local_selected_name_text": "notes.txt",
            "local_selection_key_text": "C:\\work\\notes.txt",
            "sftp_conflict_visible": true,
            "sftp_conflict_source_text": "C:\\work",
            "sftp_conflict_destination_text": "/srv/app",
            "sftp_conflict_count": 2,
            "sftp_conflict_paths_text": "/srv/app/a.txt\n/srv/app/b.txt",
            "sftp_properties_visible": true,
            "sftp_properties_name_text": "a.txt",
            "sftp_properties_path_text": "/srv/app/a.txt",
            "sftp_properties_kind_text": "file",
            "sftp_properties_size_text": "12 B",
            "sftp_properties_modified_text": "2026-12-19 10:00",
            "sftp_properties_permissions_text": "rw-r--r--",
            "sftp_chmod_visible": true,
            "sftp_chmod_path_text": "/srv/app/a.txt",
            "sftp_chmod_mode_text": "755",
            "sftp_chmod_error_text": ""
        }"#)
        .expect("projection decodes")
    }

    #[test]
    fn sftp_view_maps_remote_local_and_dialog_projection_verbatim() {
        let view = SftpView::from_projection(&projection_with_sftp());
        assert!(view.available);
        assert_eq!(view.path_text, "/srv/app");
        assert!((view.column_ratio - 0.4).abs() < f32::EPSILON);
        assert_eq!(view.listing_kind_text, "rows");
        assert_eq!(view.session_status_kind_text, "ready");
        assert_eq!(view.session_status_session_key_text, "sess-1");
        assert_eq!(view.rows.len(), 3);
        assert_eq!(view.rows[0].name, "..");
        assert!(view.rows[0].is_parent);
        assert_eq!(view.rows[1].name, "a.txt");
        assert_eq!(view.rows[2].path_text, "/srv/app/src");
        assert!(view.rows[2].selected);
        assert_eq!(view.crumbs.len(), 3);
        assert_eq!(view.crumbs[2].label, "app");
        assert_eq!(view.crumbs[2].path, "/srv/app");
        assert_eq!(view.selected_index, 1);
        assert_eq!(view.sort_column_text, "size");
        assert!(!view.sort_ascending);
        assert!(view.show_hidden);
        assert_eq!(view.item_count, 2);
        assert_eq!(view.dir_count, 1);
        assert_eq!(view.selected_name_text, "a.txt");
        assert_eq!(view.selected_path_text, "/srv/app/a.txt");
        assert_eq!(view.selected_permissions_text, "644");
        assert_eq!(view.selected_count, 2);
        assert_eq!(view.menu_target_kind_text, "multi");
        assert!(!view.selection_single_file);
        assert_eq!(view.spinner_phase, 3);
        assert_eq!(view.remote_target_text, "/srv/app/a.txt");

        // Local pane slice (shares FileRowData).
        let local = &view.local;
        assert_eq!(local.path_text, "C:\\work");
        assert_eq!(local.rows.len(), 2);
        assert_eq!(local.rows[1].name, "notes.txt");
        assert!(local.rows[1].selected);
        assert_eq!(local.crumbs.len(), 2);
        assert_eq!(local.path_separator, "\\");
        assert_eq!(local.sort_column_text, "name");
        assert!(local.sort_ascending);
        assert!(!local.show_hidden);
        assert_eq!(local.item_count, 1);
        assert_eq!(local.dir_count, 0);
        assert_eq!(local.selected_count, 1);
        assert!(!local.collapsed);
        assert_eq!(local.selected_name_text, "notes.txt");
        assert_eq!(local.selection_key_text, "C:\\work\\notes.txt");
        assert!(local.is_usable());

        // Conflict prompt.
        let conflict = &view.conflict;
        assert!(conflict.visible);
        assert_eq!(conflict.source_text, "C:\\work");
        assert_eq!(conflict.destination_text, "/srv/app");
        assert_eq!(conflict.count, 2);
        assert_eq!(conflict.paths, vec!["/srv/app/a.txt", "/srv/app/b.txt"]);
        assert_eq!(conflict.paths_text, "/srv/app/a.txt\n/srv/app/b.txt");

        // Properties + chmod dialogs.
        let props = &view.properties;
        assert!(props.visible);
        assert_eq!(props.name_text, "a.txt");
        assert_eq!(props.path_text, "/srv/app/a.txt");
        assert_eq!(props.kind_text, "file");
        assert_eq!(props.size_text, "12 B");
        assert_eq!(props.modified_text, "2026-12-19 10:00");
        assert_eq!(props.permissions_text, "rw-r--r--");
        let chmod = &view.chmod;
        assert!(chmod.visible);
        assert_eq!(chmod.path_text, "/srv/app/a.txt");
        assert_eq!(chmod.mode_text, "755");
        assert!(chmod.error_text.is_empty());
        assert!(view.subdialog_visible());
    }

    #[test]
    fn default_sftp_view_is_empty_and_not_available() {
        let view = SftpView::from_projection(&ShellProjection::default());
        assert!(!view.available);
        assert!(view.rows.is_empty());
        assert!(view.local.rows.is_empty());
        assert!(!view.subdialog_visible());
        assert_eq!(view.selected_index, 0);
        assert_eq!(view.spinner_phase, 0);
    }

    #[test]
    fn session_status_follows_host_kind_key_and_detail() {
        let mut s = SftpView {
            available: true,
            session_status_kind_text: "ready".to_owned(),
            session_status_session_key_text: "sess-1".to_owned(),
            ..SftpView::default()
        };
        let (text, tone) = sftp_session_status(&s);
        assert_eq!(tone, SftpStatusTone::Ready);
        assert!(text.contains("sess-1"), "{text}");
        assert!(text.contains("就绪"), "{text}");

        s.session_status_kind_text = "disconnected".to_owned();
        s.session_status_session_key_text.clear();
        let (text, tone) = sftp_session_status(&s);
        assert_eq!(tone, SftpStatusTone::Idle);
        assert_eq!(text, "SFTP 会话已断开。请先连接运行时会话。");

        s.session_status_session_key_text = "sess-2".to_owned();
        let (text, _) = sftp_session_status(&s);
        assert!(text.contains("sess-2"), "{text}");
        assert!(text.contains("已断开"), "{text}");

        s.session_status_kind_text = "failed".to_owned();
        s.session_status_detail_text = "subsystem request failed".to_owned();
        let (text, tone) = sftp_session_status(&s);
        assert_eq!(tone, SftpStatusTone::Failed);
        assert!(text.contains("sess-2"), "{text}");
        assert!(text.contains("subsystem request failed"), "{text}");

        s.session_status_session_key_text.clear();
        s.session_status_detail_text.clear();
        let (text, tone) = sftp_session_status(&s);
        assert_eq!(tone, SftpStatusTone::Failed);
        assert!(text.contains("未知错误"), "{text}");

        s.session_status_kind_text = "unavailable".to_owned();
        s.session_status_reason_text = "fixture has no SFTP".to_owned();
        let (text, tone) = sftp_session_status(&s);
        assert_eq!(tone, SftpStatusTone::Failed);
        assert!(text.contains("fixture has no SFTP"), "{text}");

        s.session_status_kind_text = "future-kind".to_owned();
        let (text, tone) = sftp_session_status(&s);
        assert_eq!(text, "future-kind");
        assert_eq!(tone, SftpStatusTone::Idle);
    }

    #[test]
    fn listing_summary_maps_every_known_kind_and_keeps_host_text() {
        let mut s = SftpView {
            listing_kind_text: "connect-real".to_owned(),
            ..SftpView::default()
        };
        let connect = listing_summary(&s);
        assert!(connect.contains("连接会话并刷新 SFTP"), "{connect}");
        for (kind, fragment) in [
            ("refresh-needs-session", "请先连接运行时会话"),
            ("empty-directory", "当前目录为空"),
            ("sync-disconnected", "请先连接或重新连接运行时会话"),
            ("sync-reconnect", "请重新连接此运行时会话"),
            ("reconnect-failed", "SSH 会话未连接"),
            ("sync-missing-session", "缺少活动的运行时会话"),
        ] {
            s.listing_kind_text = kind.to_owned();
            let summary = listing_summary(&s);
            assert!(summary.contains(fragment), "{kind}: {summary}");
        }
        s.listing_kind_text = "sync-failed".to_owned();
        s.listing_session_key_text = "sess-9".to_owned();
        s.listing_path_text = "/srv/nope".to_owned();
        s.listing_error_text = "permission denied".to_owned();
        let failed = listing_summary(&s);
        assert!(failed.contains("sess-9"), "{failed}");
        assert!(failed.contains("/srv/nope"), "{failed}");
        assert!(failed.contains("permission denied"), "{failed}");

        // `rows` / unknown kinds never invent copy: the Host text is shown.
        s.listing_kind_text = "rows".to_owned();
        s.listing_rows_text = "Host rows placeholder".to_owned();
        assert_eq!(listing_summary(&s), "Host rows placeholder");
        s.listing_kind_text = "brand-new-kind".to_owned();
        assert_eq!(listing_summary(&s), "Host rows placeholder");
    }

    #[test]
    fn remote_pane_state_prefers_real_rows_then_loading_error_empty_notice() {
        // Real (non-parent) rows win even while a refresh is in flight.
        let mut s = SftpView {
            listing_kind_text: "rows".to_owned(),
            rows: vec![
                file_row("..", true, true, false),
                file_row("a.txt", false, false, false),
            ],
            item_count: 1,
            ..SftpView::default()
        };
        assert_eq!(remote_pane_state(&s), RemotePaneState::Rows);
        s.remote_edit_loading = true;
        assert_eq!(remote_pane_state(&s), RemotePaneState::Rows);

        // Only the parent marker + loading -> loading placeholder.
        s.rows = vec![file_row("..", true, true, false)];
        s.item_count = 0;
        s.remote_edit_loading = true;
        s.remote_edit_loading_text = "data.bin".to_owned();
        assert_eq!(
            remote_pane_state(&s),
            RemotePaneState::Loading("正在加载 data.bin…".to_owned())
        );
        s.remote_edit_loading_text.clear();
        assert_eq!(
            remote_pane_state(&s),
            RemotePaneState::Loading("正在加载 SFTP 列表…".to_owned())
        );
        s.remote_edit_loading = false;

        // Listing errors with no rows.
        s.listing_kind_text = "sync-failed".to_owned();
        s.listing_session_key_text = "sess-9".to_owned();
        s.listing_path_text = "/srv/nope".to_owned();
        s.listing_error_text = "permission denied".to_owned();
        match remote_pane_state(&s) {
            RemotePaneState::Error(text) => {
                assert!(text.contains("sess-9"), "{text}");
                assert!(text.contains("permission denied"), "{text}");
            }
            other => panic!("expected error, got {other:?}"),
        }

        // Empty directory: Host's localized empty sentence.
        s.listing_kind_text = "empty-directory".to_owned();
        s.empty_text = "This directory is empty.".to_owned();
        assert_eq!(
            remote_pane_state(&s),
            RemotePaneState::Empty("此目录为空。".to_owned())
        );
        // Hidden files off: the Host's "No visible files..." sentence.
        s.empty_text = "No visible files. Enable Hidden to include dotfiles.".to_owned();
        match remote_pane_state(&s) {
            RemotePaneState::Empty(text) => {
                assert!(text.contains("没有可见文件"), "{text}");
                assert!(text.contains("隐藏文件"), "{text}");
            }
            other => panic!("expected empty, got {other:?}"),
        }
        // `rows` with only the parent marker and no Host empty text -> empty.
        s.listing_kind_text = "rows".to_owned();
        s.empty_text.clear();
        s.listing_rows_text.clear();
        assert_eq!(
            remote_pane_state(&s),
            RemotePaneState::Empty("此目录为空。".to_owned())
        );
        // Host-composed unknown empty sentence stays verbatim.
        s.empty_text = "Only hidden entries match the filter.".to_owned();
        assert_eq!(
            remote_pane_state(&s),
            RemotePaneState::Empty("Only hidden entries match the filter.".to_owned())
        );

        // Disconnected / connect-first listing states are informational notices.
        s.empty_text.clear();
        s.listing_kind_text = "connect-real".to_owned();
        match remote_pane_state(&s) {
            RemotePaneState::Notice(text) => {
                assert!(text.contains("连接会话并刷新 SFTP"), "{text}")
            }
            other => panic!("expected notice, got {other:?}"),
        }
    }

    #[test]
    fn local_pane_state_covers_error_rows_empty_and_not_loaded() {
        let mut local = LocalPaneView {
            path_text: "C:\\work".to_owned(),
            error_text: "Access is denied. (os error 5)".to_owned(),
            error_retryable: true,
            ..LocalPaneView::default()
        };
        assert_eq!(
            local_pane_state(&local),
            LocalPaneState::Error {
                text: "Access is denied. (os error 5)".to_owned(),
                retryable: true,
            }
        );

        local.error_text.clear();
        local.error_retryable = false;
        local.rows = vec![
            file_row("..", true, true, false),
            file_row("notes.txt", false, false, true),
        ];
        local.item_count = 1;
        assert_eq!(local_pane_state(&local), LocalPaneState::Rows);

        // item_count is authoritative even if Host rows are momentarily empty.
        local.rows.clear();
        assert_eq!(local_pane_state(&local), LocalPaneState::Rows);

        local.item_count = 0;
        local.rows = vec![file_row("..", true, true, false)];
        local.empty_text = "This directory is empty.".to_owned();
        assert_eq!(
            local_pane_state(&local),
            LocalPaneState::Empty("此目录为空。".to_owned())
        );
        local.empty_text.clear();
        assert_eq!(
            local_pane_state(&local),
            LocalPaneState::Empty("此目录为空。".to_owned())
        );
        // No path, no crumbs, no rows and no Host empty text -> not loaded yet.
        local.rows.clear();
        local.path_text.clear();
        assert_eq!(local_pane_state(&local), LocalPaneState::NotLoaded);
    }

    #[test]
    fn step_selection_skips_the_parent_marker_and_stops_at_the_edges() {
        let rows = vec![
            file_row("..", true, true, false),
            file_row("a.txt", false, false, false),
            file_row("b.txt", false, false, false),
            file_row("c.txt", false, false, false),
        ];
        assert_eq!(step_selection(&rows, -1, 1), Some(1));
        assert_eq!(step_selection(&rows, 1, 1), Some(2));
        assert_eq!(step_selection(&rows, 2, 1), Some(3));
        assert_eq!(step_selection(&rows, 3, 1), None);
        assert_eq!(step_selection(&rows, 1, -1), None);
        assert_eq!(step_selection(&rows, -1, -1), Some(3));
        assert_eq!(step_selection(&rows, 3, -1), Some(2));
        // The synthetic parent index is never returned even if "current".
        assert_eq!(step_selection(&rows, 0, 1), Some(1));
        assert_eq!(step_selection(&rows, 0, -1), Some(3));
        assert_eq!(step_selection(&rows, 1, 0), None);
        assert_eq!(step_selection(&[], -1, 1), None);
        assert_eq!(
            step_selection(&[file_row("..", true, true, false)], -1, 1),
            None
        );

        let mut local = rows.clone();
        local[1].selected = true;
        local[2].selected = true;
        assert_eq!(local_selected_row_index(&local), 1);
        local[1].selected = false;
        assert_eq!(local_selected_row_index(&local), 2);
        local[2].selected = false;
        local[0].selected = true; // never the synthetic parent
        assert_eq!(local_selected_row_index(&local), -1);
    }

    #[test]
    fn sort_and_pane_summary_are_localized_from_host_counts() {
        assert_eq!(sort_summary("name", true), "名称 ↑");
        assert_eq!(sort_summary("size", false), "大小 ↓");
        assert_eq!(sort_summary("modified", true), "修改时间 ↑");
        assert_eq!(sort_summary("permissions", false), "权限 ↓");
        assert_eq!(sort_summary("unknown", true), "名称 ↑");
        assert_eq!(sort_summary("", false), "名称 ↓");

        assert_eq!(
            pane_summary_text(3, 1, 0, "", "name", true),
            "3 项 · 1 个文件夹 · 名称 ↑"
        );
        assert_eq!(
            pane_summary_text(3, 1, 2, "", "size", false),
            "3 项 · 1 个文件夹 · 已选 2 项 · 大小 ↓"
        );
        assert_eq!(
            pane_summary_text(3, 1, 2, "a.txt, b.txt", "modified", true),
            "3 项 · 1 个文件夹 · 已选：a.txt, b.txt · 修改时间 ↑"
        );
        // A selected name wins over the bare selected count, like Slint.
        assert_eq!(
            pane_summary_text(1, 0, 1, "notes.txt", "permissions", false),
            "1 项 · 0 个文件夹 · 已选：notes.txt · 权限 ↓"
        );
    }

    #[test]
    fn layout_mode_follows_the_estimated_panel_width_breakpoints() {
        assert_eq!(SftpLayoutMode::from_width(700.0), SftpLayoutMode::Wide);
        assert_eq!(SftpLayoutMode::from_width(480.0), SftpLayoutMode::Wide);
        assert_eq!(SftpLayoutMode::from_width(479.9), SftpLayoutMode::Compact);
        assert_eq!(SftpLayoutMode::from_width(340.0), SftpLayoutMode::Compact);
        assert_eq!(SftpLayoutMode::from_width(339.9), SftpLayoutMode::Stacked);
        assert_eq!(SftpLayoutMode::from_width(0.0), SftpLayoutMode::Stacked);

        let wide = SftpLayoutMode::Wide;
        assert!(!wide.is_stacked());
        assert!(wide.shows_extra_columns());
        assert!(wide.shows_crumbs());
        let compact = SftpLayoutMode::Compact;
        assert!(!compact.is_stacked());
        assert!(!compact.shows_extra_columns());
        assert!(!compact.shows_crumbs());
        let stacked = SftpLayoutMode::Stacked;
        assert!(stacked.is_stacked());
        // The local column widths feed both the header and the rows; the
        // total width is the visible columns plus gaps and both insets.
        let widths = SftpColumnWidths::DEFAULT;
        assert_eq!(widths.total_width(wide, true), 414.0);
        assert_eq!(widths.total_width(wide, false), 320.0);
        assert_eq!(widths.total_width(compact, true), 202.0);
        assert_eq!(widths.total_width(stacked, false), 202.0);
    }

    #[test]
    fn column_resize_clamps_each_column_and_keeps_the_others() {
        let start = SftpColumnWidths::DEFAULT;
        // Dragging the Name boundary right widens Name only; the delta is
        // measured from the press-time snapshot, so repeated moves are stable.
        let drag = SftpColumnDrag::new(SftpPane::Remote, SftpColumn::Name, 300.0, start);
        let widened = drag.widths_at(340.0);
        assert_eq!(widened.name, start.name + 40.0);
        assert_eq!(widened.size, start.size);
        assert_eq!(widened.modified, start.modified);
        assert_eq!(widened.permissions, start.permissions);
        assert_eq!(drag.widths_at(340.0), widened);
        assert_eq!(drag.widths_at(300.0), start);

        // Dragging left clamps at the column minimum instead of collapsing.
        let narrow = drag.widths_at(-10_000.0);
        assert_eq!(narrow.name, SftpColumn::Name.min_width());
        assert_eq!(narrow.size, start.size);

        // Dragging right clamps at the column maximum.
        let huge = drag.widths_at(10_000.0);
        assert_eq!(huge.name, SftpColumn::Name.max_width());

        // Each column has its own boundary and its own clamp range.
        let size_drag = SftpColumnDrag::new(SftpPane::Local, SftpColumn::Size, 100.0, start);
        let size_wide = size_drag.widths_at(400.0);
        assert_eq!(size_wide.size, SftpColumn::Size.max_width());
        assert_eq!(size_wide.name, start.name);
        let modified_drag =
            SftpColumnDrag::new(SftpPane::Remote, SftpColumn::Modified, 100.0, start);
        assert_eq!(
            modified_drag.widths_at(90.0).modified,
            SftpColumn::Modified.min_width()
        );
        let permissions_drag =
            SftpColumnDrag::new(SftpPane::Remote, SftpColumn::Permissions, 100.0, start);
        let wider = permissions_drag.widths_at(130.0);
        assert_eq!(wider.permissions, start.permissions + 30.0);
        assert!(
            wider.total_width(SftpLayoutMode::Wide, true)
                > start.total_width(SftpLayoutMode::Wide, true)
        );

        // Non-finite deltas never corrupt the stored widths.
        let mut widths = start;
        assert_eq!(widths.set(SftpColumn::Name, f32::NAN), start.name);
        assert_eq!(drag.widths_at(f32::INFINITY), start);

        // Per-side storage in SftpPanelState is independent and survives a
        // new projection (it is local state, not Host state).
        let mut panel = SftpPanelState::default();
        panel.set_column_widths(SftpPane::Local, widened);
        assert_eq!(panel.column_widths(SftpPane::Local), widened);
        assert_eq!(panel.column_widths(SftpPane::Remote), start);
        panel.column_drag = Some(drag);
        panel.column_drag = None;
        assert_eq!(panel.column_widths(SftpPane::Local), widened);
    }

    #[test]
    fn scrollbar_thumb_only_exists_while_the_tracked_container_overflows() {
        // No overflow: nothing to draw or drag.
        assert_eq!(sftp_scrollbar_thumb(400.0, 0.0, 0.0), None);
        assert_eq!(sftp_scrollbar_thumb(0.0, 100.0, 0.0), None);
        assert_eq!(sftp_scrollbar_thumb(f32::NAN, 100.0, 0.0), None);
        assert_eq!(sftp_scrollbar_thumb(400.0, f32::INFINITY, 0.0), None);

        // 400 px viewport over 800 px content: thumb is half the track, at the
        // left edge when unscrolled and at the far right at max offset.
        let (left, thumb) = sftp_scrollbar_thumb(400.0, 400.0, 0.0).unwrap();
        assert_eq!((left, thumb), (0.0, 200.0));
        let (left, thumb) = sftp_scrollbar_thumb(400.0, 400.0, -400.0).unwrap();
        assert_eq!((left, thumb), (200.0, 200.0));
        let (left, _) = sftp_scrollbar_thumb(400.0, 400.0, -200.0).unwrap();
        assert_eq!(left, 100.0);
        // Out-of-range offsets clamp to the track.
        assert_eq!(
            sftp_scrollbar_thumb(400.0, 400.0, -10_000.0).unwrap().0,
            200.0
        );
        assert_eq!(sftp_scrollbar_thumb(400.0, 400.0, 50.0).unwrap().0, 0.0);

        // A very wide table keeps a draggable minimum thumb length.
        let (left, thumb) = sftp_scrollbar_thumb(400.0, 40_000.0, 0.0).unwrap();
        assert_eq!(thumb, SFTP_SCROLLBAR_MIN_THUMB);
        assert_eq!(left, 0.0);

        // Dragging the thumb maps pointer travel linearly onto the offset and
        // clamps at both ends.
        let drag = SftpScrollbarDrag {
            side: SftpPane::Remote,
            axis: SftpScrollAxis::Horizontal,
            handle: ScrollHandle::new(),
            start_pointer: 100.0,
            start_thumb: 20.0,
            track_start: 20.0,
            travel: 200.0,
            max_offset: 400.0,
        };
        assert_eq!(drag.offset_at(100.0), 0.0);
        assert_eq!(drag.offset_at(200.0), -200.0);
        assert_eq!(drag.offset_at(300.0), -400.0);
        assert_eq!(drag.offset_at(10_000.0), -400.0);
        assert_eq!(drag.offset_at(-10_000.0), 0.0);
        assert_eq!(drag.offset_at(f32::NAN), 0.0);
        // A degenerate track never scrolls.
        let flat = SftpScrollbarDrag {
            travel: 0.0,
            ..drag
        };
        assert_eq!(flat.offset_at(200.0), 0.0);

        // Dock and inline split leaf tables keep independent scroll handles,
        // the x and y axis of one table never share an offset, and repeated
        // renders of the same surface/axis reuse one handle.
        let panel = SftpPanelState::default();
        let dock = panel.table_scroll_handle("", SftpPane::Local);
        let dock_again = panel.table_scroll_handle("", SftpPane::Local);
        let leaf = panel.table_scroll_handle("split-2-", SftpPane::Local);
        let dock_list = panel.list_scroll_handle("", SftpPane::Local);
        let dock_list_again = panel.list_scroll_handle("", SftpPane::Local);
        let leaf_list = panel.list_scroll_handle("split-2-", SftpPane::Local);
        let remote_list = panel.list_scroll_handle("", SftpPane::Remote);
        dock.set_offset(point(px(-40.0), px(0.0)));
        assert_eq!(dock_again.offset().x, px(-40.0));
        assert_eq!(leaf.offset().x, px(0.0));
        assert_eq!(dock_list.offset().y, px(0.0));
        dock_list.set_offset(point(px(0.0), px(-30.0)));
        assert_eq!(dock_list_again.offset().y, px(-30.0));
        assert_eq!(dock.offset().y, px(0.0));
        assert_eq!(leaf_list.offset().y, px(0.0));
        assert_eq!(remote_list.offset().y, px(0.0));
    }

    #[test]
    fn scrollbar_tracks_both_axes_fit_their_canvas_with_a_centered_pill() {
        // Horizontal canvas 300 x 10 at (10, 40): 6 px pill, inset 4 px at
        // both ends, vertically centred (2 px margins).
        let h = sftp_scrollbar_track(SftpScrollAxis::Horizontal, (10.0, 40.0), (300.0, 10.0));
        assert_eq!(
            h,
            SftpScrollbarTrack {
                axis: SftpScrollAxis::Horizontal,
                left: 14.0,
                top: 42.0,
                width: 292.0,
                height: 6.0,
            }
        );
        assert_eq!(h.length(), 292.0);
        assert!(h.contains(14.0, 42.0));
        assert!(h.contains(306.0, 48.0));
        assert!(!h.contains(13.9, 42.0));
        assert!(!h.contains(100.0, 41.9));
        assert!(!h.contains(f32::NAN, 42.0));

        // Vertical canvas 10 x 200 at (110, 64): 6 px pill, 2 px side margins,
        // inset 4 px from the top / bottom.
        let v = sftp_scrollbar_track(SftpScrollAxis::Vertical, (110.0, 64.0), (10.0, 200.0));
        assert_eq!(
            v,
            SftpScrollbarTrack {
                axis: SftpScrollAxis::Vertical,
                left: 112.0,
                top: 68.0,
                width: 6.0,
                height: 192.0,
            }
        );
        assert_eq!(v.length(), 192.0);
        assert!(v.contains(115.0, 68.0));
        assert!(!v.contains(111.9, 100.0));
        assert!(!v.contains(115.0, 260.1));

        // A canvas smaller than the inset never yields negative geometry.
        let tiny = sftp_scrollbar_track(SftpScrollAxis::Vertical, (0.0, 0.0), (4.0, 4.0));
        assert_eq!(tiny.height, 0.0);
        assert_eq!(tiny.width, SFTP_SCROLLBAR_THICKNESS);
        assert!(SftpScrollbarHit::new(tiny, 40.0, 0.0).is_none());
    }

    #[test]
    fn vertical_scrollbar_hit_test_jump_and_drag_map_the_y_axis() {
        let track = sftp_scrollbar_track(SftpScrollAxis::Vertical, (110.0, 40.0), (10.0, 210.0));
        // 202 px track over 404 px content: thumb is half the track, at the top
        // while unscrolled.
        let hit = SftpScrollbarHit::new(track, 202.0, 0.0).expect("overflowing list draws a bar");
        assert_eq!((hit.thumb_top, hit.thumb_height), (44.0, 101.0));
        assert_eq!((hit.thumb_left, hit.thumb_width), (112.0, 6.0));
        assert_eq!(hit.travel, 101.0);
        assert!(hit.contains(115.0, 100.0));
        assert!(!hit.contains(111.5, 100.0));
        assert!(hit.on_thumb(115.0, 60.0));
        assert!(!hit.on_thumb(115.0, 150.0));
        assert_eq!(hit.main(115.0, 170.0), 170.0);
        assert_eq!(hit.track_main(), 44.0);
        assert_eq!(hit.thumb_main(), 44.0);
        assert_eq!(hit.thumb_length(), 101.0);

        // Scrolled to the end: the thumb sits at the bottom of the track.
        let bottom = SftpScrollbarHit::new(track, 202.0, -202.0).unwrap();
        assert_eq!(bottom.thumb_top, 44.0 + 101.0);

        // A click on the bare track centres the thumb under the pointer and
        // maps that jump onto a zero-or-negative offset.
        let (thumb_main, offset) = hit.jump_thumb_main(170.0).unwrap();
        assert_eq!(thumb_main, 44.0 + 75.5);
        assert!((offset - (-151.0)).abs() < 0.001, "offset {offset}");
        assert_eq!(hit.jump_thumb_main(f32::NAN), None);
        assert_eq!(SftpScrollbarHit::new(track, 0.0, 0.0), None);

        // Dragging from that jumped thumb follows the pointer's y coordinate
        // and clamps at both ends of the range.
        let drag = SftpScrollbarDrag {
            side: SftpPane::Remote,
            axis: SftpScrollAxis::Vertical,
            handle: ScrollHandle::new(),
            start_pointer: 170.0,
            start_thumb: thumb_main,
            track_start: 44.0,
            travel: 101.0,
            max_offset: 202.0,
        };
        assert!((drag.offset_at(170.0) - (-151.0)).abs() < 0.001);
        assert_eq!(drag.offset_at(271.0), -202.0);
        assert_eq!(drag.offset_at(69.0), 0.0);
        assert_eq!(drag.offset_at(f32::NAN), 0.0);

        // The offset setter only touches the axis of the handle it belongs to.
        let vertical = ScrollHandle::new();
        sftp_set_scroll_offset(&vertical, SftpScrollAxis::Vertical, -50.0);
        assert_eq!(vertical.offset(), point(px(0.0), px(-50.0)));
        let horizontal = ScrollHandle::new();
        sftp_set_scroll_offset(&horizontal, SftpScrollAxis::Horizontal, -70.0);
        assert_eq!(horizontal.offset(), point(px(-70.0), px(0.0)));
    }

    #[test]
    fn horizontal_scrollbar_hit_uses_the_x_axis_of_the_same_track_math() {
        // 408 px canvas → 400 px track (4 px inset at both ends).
        let track = sftp_scrollbar_track(SftpScrollAxis::Horizontal, (0.0, 0.0), (408.0, 10.0));
        let hit = SftpScrollbarHit::new(track, 400.0, 0.0).unwrap();
        assert_eq!((hit.thumb_left, hit.thumb_top), (4.0, 2.0));
        assert_eq!((hit.thumb_width, hit.thumb_height), (200.0, 6.0));
        assert!(hit.on_thumb(100.0, 5.0));
        assert!(!hit.on_thumb(350.0, 5.0));
        assert_eq!(hit.main(350.0, 5.0), 350.0);
        // Clicking the bare track at x = 250 centres the 200 px thumb under the
        // pointer: 146 px into the 200 px travel.
        let (thumb_main, offset) = hit.jump_thumb_main(250.0).unwrap();
        assert_eq!(thumb_main, 4.0 + 146.0);
        assert!((offset - (-292.0)).abs() < 0.001, "offset {offset}");
        let drag = SftpScrollbarDrag {
            side: SftpPane::Remote,
            axis: SftpScrollAxis::Horizontal,
            handle: ScrollHandle::new(),
            start_pointer: 250.0,
            start_thumb: thumb_main,
            track_start: 4.0,
            travel: 200.0,
            max_offset: 400.0,
        };
        assert!((drag.offset_at(250.0) - (-292.0)).abs() < 0.001);
        assert_eq!(drag.offset_at(10_000.0), -400.0);
        assert_eq!(drag.offset_at(-10_000.0), 0.0);
    }

    #[test]
    fn action_gates_follow_host_availability_and_selection_only() {
        let mut s = SftpView::default();
        s.local.path_text = "C:\\work".to_owned();
        let g = action_gates(&s);
        assert!(
            !g.upload.enabled && !g.download.enabled && !g.properties.enabled && !g.chmod.enabled
        );
        assert_eq!(g.upload.hint, "Connect SFTP before uploading.");
        assert_eq!(g.download.hint, "Connect SFTP before downloading.");
        assert_eq!(g.properties.hint, "Connect SFTP before opening properties.");
        assert_eq!(g.chmod.hint, "Connect SFTP before changing permissions.");

        // Available, but nothing selected: every action explains its reason.
        s.available = true;
        let g = action_gates(&s);
        assert!(!g.upload.enabled);
        assert_eq!(g.upload.hint, "Select local entries before uploading.");
        assert!(!g.download.enabled);
        assert_eq!(g.download.hint, "Select remote entries before downloading.");
        assert!(!g.properties.enabled);
        assert_eq!(
            g.properties.hint,
            "Select an SFTP entry before opening its properties."
        );
        assert!(!g.chmod.enabled);
        assert_eq!(
            g.chmod.hint,
            "Select an SFTP entry before changing permissions."
        );

        // One local entry selected: upload only.
        s.local.selected_count = 1;
        let g = action_gates(&s);
        assert!(g.upload.enabled);
        assert!(!g.download.enabled && !g.properties.enabled && !g.chmod.enabled);

        // One remote entry selected (and still one local): all four enabled.
        s.selected_count = 1;
        let g = action_gates(&s);
        assert!(g.upload.enabled && g.download.enabled && g.properties.enabled && g.chmod.enabled);
        assert_eq!(
            g.upload.hint,
            "Upload the selected local entries to the current remote directory."
        );
        assert_eq!(
            g.download.hint,
            "Download the selected remote entries to the current local directory."
        );
        assert_eq!(
            g.properties.hint,
            "View the selected remote entry's properties."
        );
        assert_eq!(
            g.chmod.hint,
            "Change permissions of the selected remote entries."
        );

        // Multi-selection: properties (single-entry) is disabled, chmod stays
        // available (the Host dialog handles multi-selection).
        s.selected_count = 3;
        let g = action_gates(&s);
        assert!(g.download.enabled && g.chmod.enabled);
        assert!(!g.properties.enabled);

        // A broken local pane disables both upload and download with the
        // truthful local-directory reason (chmod/properties are unaffected).
        s.selected_count = 1;
        s.local.error_text = "Access is denied.".to_owned();
        let g = action_gates(&s);
        assert!(!g.upload.enabled);
        assert_eq!(g.upload.hint, "Local directory is unavailable for uploads.");
        assert!(!g.download.enabled);
        assert_eq!(
            g.download.hint,
            "Local directory is unavailable for downloads."
        );
        assert!(g.properties.enabled && g.chmod.enabled);
        // An empty local path is equally unusable.
        s.local.error_text.clear();
        s.local.path_text.clear();
        let g = action_gates(&s);
        assert!(!g.upload.enabled && !g.download.enabled);
    }

    #[test]
    fn footer_hint_names_real_selection_or_the_disabled_reason() {
        let mut s = SftpView::default();
        s.local.path_text = "C:\\work".to_owned();
        let hint = footer_hint(&s, &action_gates(&s));
        assert_eq!(hint, "SFTP 未就绪，本地文件仍可使用，但无法上传。");
        assert_eq!(hint.matches("SFTP 未就绪").count(), 1, "{hint}");
        assert!(hint.contains("本地文件仍可使用"), "{hint}");
        assert!(hint.contains("无法上传"), "{hint}");

        s.available = true;
        let hint = footer_hint(&s, &action_gates(&s));
        assert!(hint.contains("选择本地条目可上传"), "{hint}");
        assert!(hint.contains("选择远端条目可下载"), "{hint}");

        s.local.selected_count = 2;
        s.local.selected_name_text = "a.txt, b.txt".to_owned();
        let hint = footer_hint(&s, &action_gates(&s));
        assert_eq!(hint, "已选 2 个本地条目，可上传到当前远端目录。");

        s.selected_count = 1;
        s.selected_name_text = "remote.bin".to_owned();
        let hint = footer_hint(&s, &action_gates(&s));
        assert_eq!(hint, "已选 2 个本地条目、1 个远端条目：可上传或下载。");

        s.local.selected_count = 0;
        let hint = footer_hint(&s, &action_gates(&s));
        assert_eq!(hint, "已选 1 个远端条目，可下载到当前本地目录。");

        // Download disabled because the local directory is broken -> reason.
        s.local.error_text = "Access is denied.".to_owned();
        let hint = footer_hint(&s, &action_gates(&s));
        assert_eq!(hint, "本地目录不可用，无法下载。");

        // A listing error always wins the single footer line.
        s.local.error_text.clear();
        s.listing_error_text = "permission denied".to_owned();
        let hint = footer_hint(&s, &action_gates(&s));
        assert_eq!(hint, "SFTP 列表错误：permission denied");
    }

    #[test]
    fn sftp_action_payloads_match_the_host_dispatch_table() {
        let sftp =
            |method: &'static str, args: Vec<HostArg>| ShellAction::HostUiCall { method, args };
        let str_arg = |value: &str| HostArg::Str(value.to_owned());
        let int_arg = |value: i32| HostArg::Int(i64::from(value));

        assert_eq!(
            select_row_action(SftpPane::Remote, 2, true, false),
            sftp(
                "select_sftp_row",
                vec![int_arg(2), HostArg::Bool(true), HostArg::Bool(false)]
            )
        );
        assert_eq!(
            select_row_action(SftpPane::Local, 0, false, true),
            sftp(
                "select_local_row",
                vec![int_arg(0), HostArg::Bool(false), HostArg::Bool(true)]
            )
        );
        assert_eq!(
            activate_row_action(SftpPane::Remote, 3),
            sftp("activate_sftp_row", vec![int_arg(3)])
        );
        assert_eq!(
            activate_row_action(SftpPane::Local, 0),
            sftp("activate_local_row", vec![int_arg(0)])
        );
        assert_eq!(
            refresh_action(SftpPane::Remote),
            sftp("refresh_active_sftp_listing", vec![])
        );
        assert_eq!(
            refresh_action(SftpPane::Local),
            sftp("refresh_local_pane", vec![])
        );
        assert_eq!(
            parent_action(SftpPane::Remote),
            sftp("open_sftp_parent", vec![])
        );
        assert_eq!(
            parent_action(SftpPane::Local),
            sftp("open_local_parent", vec![])
        );
        assert_eq!(
            home_action(SftpPane::Local),
            sftp("open_local_home", vec![])
        );
        assert_eq!(
            home_action(SftpPane::Remote),
            sftp("open_sftp_path", vec![str_arg("/")])
        );
        assert_eq!(
            toggle_hidden_action(SftpPane::Remote),
            sftp("toggle_sftp_hidden_files", vec![])
        );
        assert_eq!(
            toggle_hidden_action(SftpPane::Local),
            sftp("toggle_local_hidden", vec![])
        );
        assert_eq!(
            toggle_local_collapsed_action(),
            sftp("toggle_local_collapsed", vec![])
        );
        assert_eq!(
            sort_action(SftpPane::Remote, "modified"),
            sftp("sort_sftp_by", vec![str_arg("modified")])
        );
        assert_eq!(
            sort_action(SftpPane::Local, "name"),
            sftp("sort_local_by", vec![str_arg("name")])
        );
        assert_eq!(
            open_crumb_action(SftpPane::Local, 2, "C:\\work"),
            sftp("open_local_path", vec![str_arg("C:\\work")])
        );
        assert_eq!(
            open_crumb_action(SftpPane::Remote, 2, "/srv/app"),
            sftp("open_sftp_crumb", vec![int_arg(2)])
        );
        assert_eq!(retry_local_action(), sftp("retry_local_pane", vec![]));
        assert_eq!(
            upload_selected_action(),
            sftp("upload_local_selection_to_remote", vec![str_arg("ask")])
        );
        assert_eq!(
            download_selected_action("C:\\work"),
            sftp(
                "download_sftp_selection_to",
                vec![str_arg("C:\\work"), str_arg("ask")]
            )
        );
        // OS drag-in: blank-area drops target the current remote directory
        // (`-1`), directory-row drops keep the row index; the path list stays
        // a `HostArg::StrList` (JSON string array) in the Host's exact order.
        assert_eq!(
            drop_external_on_remote_action(
                -1,
                vec!["C:\\work\\a.txt".to_owned(), "C:\\work\\b.bin".to_owned()]
            ),
            sftp(
                "drop_on_remote",
                vec![
                    str_arg("external"),
                    HostArg::Int(-1),
                    HostArg::StrList(vec![
                        "C:\\work\\a.txt".to_owned(),
                        "C:\\work\\b.bin".to_owned()
                    ]),
                    HostArg::Bool(false),
                    HostArg::Bool(false),
                ]
            )
        );
        assert_eq!(
            drop_external_on_remote_action(3, vec!["C:\\work\\a.txt".to_owned()]),
            sftp(
                "drop_on_remote",
                vec![
                    str_arg("external"),
                    int_arg(3),
                    HostArg::StrList(vec!["C:\\work\\a.txt".to_owned()]),
                    HostArg::Bool(false),
                    HostArg::Bool(false),
                ]
            )
        );
        assert_eq!(
            open_properties_action(),
            sftp("open_sftp_properties", vec![])
        );
        assert_eq!(
            close_properties_action(),
            sftp("close_sftp_properties", vec![])
        );
        assert_eq!(open_chmod_action(), sftp("open_sftp_chmod_dialog", vec![]));
        assert_eq!(
            cancel_chmod_action(),
            sftp("cancel_sftp_chmod_dialog", vec![])
        );

        // Conflict choices use the policy ids `overwrite_policy_from_id` accepts.
        assert_eq!(ConflictChoice::Skip.policy_id(), "skip");
        assert_eq!(ConflictChoice::Rename.policy_id(), "rename");
        assert_eq!(ConflictChoice::Overwrite.policy_id(), "overwrite");
        assert_eq!(
            resolve_conflict_action(ConflictChoice::Overwrite),
            sftp("resolve_sftp_conflict", vec![str_arg("overwrite")])
        );
        assert_eq!(
            resolve_conflict_action(ConflictChoice::Rename),
            sftp("resolve_sftp_conflict", vec![str_arg("rename")])
        );
        assert_eq!(
            resolve_conflict_action(ConflictChoice::Skip),
            sftp("resolve_sftp_conflict", vec![str_arg("skip")])
        );
        assert_eq!(
            cancel_conflict_action(),
            sftp("cancel_sftp_conflict", vec![])
        );
    }

    #[test]
    fn chmod_draft_is_seeded_from_the_host_and_filters_input() {
        let mut panel = SftpPanelState::default();
        let closed = SftpChmodView::default();
        panel.append_chmod_text("7");
        // Not visible: draft edits are irrelevant and sync clears everything.
        panel.sync_chmod(&closed);
        assert!(panel.chmod_draft.is_empty());
        assert!(!panel.chmod_seeded);

        let open = SftpChmodView {
            visible: true,
            path_text: "/srv/app/a.txt".to_owned(),
            mode_text: "644".to_owned(),
            error_text: String::new(),
        };
        panel.sync_chmod(&open);
        assert!(panel.chmod_seeded);
        assert_eq!(panel.chmod_draft, "644");
        assert_eq!(panel.chmod_host_mode, "644");

        // Typing appends only octal digits and stops at three characters.
        assert!(!panel.append_chmod_text("9x"));
        assert!(!panel.append_chmod_text("7")); // already full
        assert!(panel.backspace_chmod_text());
        assert!(panel.backspace_chmod_text());
        assert_eq!(panel.chmod_draft, "6");
        assert!(panel.append_chmod_text("7a58"));
        assert_eq!(panel.chmod_draft, "675");
        assert!(!panel.append_chmod_text("1")); // full again
        assert!(panel.backspace_chmod_text());
        assert_eq!(panel.chmod_draft, "67");
        assert!(panel.backspace_chmod_text());
        assert!(panel.backspace_chmod_text());
        assert_eq!(panel.chmod_draft, "");
        assert!(!panel.backspace_chmod_text());

        // While visible, a lagging Host echo or an external Host mode change
        // never clobbers the local draft: only the tracked Host mode updates.
        // Apply re-synchronizes the mode before applying when they differ.
        panel.append_chmod_text("75");
        panel.sync_chmod(&open);
        assert_eq!(panel.chmod_draft, "75");
        assert_eq!(panel.chmod_host_mode, "644");
        let echo = SftpChmodView {
            mode_text: "75".to_owned(),
            ..open.clone()
        };
        panel.sync_chmod(&echo);
        assert_eq!(panel.chmod_draft, "75");
        assert_eq!(panel.chmod_host_mode, "75");
        let changed = SftpChmodView {
            mode_text: "0o755".to_owned(),
            ..open.clone()
        };
        panel.sync_chmod(&changed);
        assert_eq!(panel.chmod_draft, "75");
        assert_eq!(panel.chmod_host_mode, "755");

        // Closing resets the draft, Host-mode tracking and local errors; the
        // next open is seeded fresh from the Host dialog mode.
        panel.chmod_error = Some("bad".to_owned());
        panel.sync_chmod(&closed);
        assert!(panel.chmod_draft.is_empty());
        assert!(panel.chmod_error.is_none());
        assert!(!panel.chmod_seeded);
        assert!(panel.chmod_host_mode.is_empty());
        panel.sync_chmod(&changed);
        assert_eq!(panel.chmod_draft, "755");

        // The per-keystroke Host sync action carries the exact draft text
        // (dialog_dispatch fallback: `update_sftp_chmod_mode([value])`).
        assert_eq!(
            update_chmod_mode_action("755"),
            ShellAction::HostUiCall {
                method: "update_sftp_chmod_mode",
                args: vec![HostArg::Str("755".to_owned())],
            }
        );
        assert_eq!(
            update_chmod_mode_action(""),
            ShellAction::HostUiCall {
                method: "update_sftp_chmod_mode",
                args: vec![HostArg::Str(String::new())],
            }
        );
    }

    #[test]
    fn octal_helpers_and_chmod_apply_plan_route_only_valid_modes() {
        assert_eq!(sanitize_octal_input("0o755"), "755");
        assert_eq!(sanitize_octal_input(" 755 "), "755");
        assert_eq!(sanitize_octal_input("9a7x"), "7");
        assert_eq!(sanitize_octal_input("12345"), "123");
        assert_eq!(sanitize_octal_input(""), "");
        assert_eq!(parse_three_octal("755"), Some(0o755));
        assert_eq!(parse_three_octal("0o644"), Some(0o644));
        assert_eq!(parse_three_octal("75"), None);
        assert_eq!(parse_three_octal("788"), None);
        assert_eq!(parse_three_octal("7555"), None);
        assert_eq!(parse_three_octal("abc"), None);

        assert_eq!(mode_symbolic("755"), "rwxr-xr-x");
        assert_eq!(mode_symbolic("644"), "rw-r--r--");
        assert_eq!(mode_symbolic("600"), "rw-------");
        assert_eq!(mode_symbolic("000"), "---------");
        assert_eq!(mode_symbolic("77"), "---------");

        // Unchanged mode -> one Host dialog apply (works for single and multi).
        assert_eq!(chmod_apply_plan("644", "644", 2), ChmodApplyPlan::HostApply);
        assert_eq!(chmod_apply_plan("644", "644", 1), ChmodApplyPlan::HostApply);
        // Custom mode -> synchronize the Host mode first, then use the Host
        // dialog apply. A multi-selection is supported: the Host dialog apply
        // chooses `chmod_sftp_selection` vs `chmod_sftp_selected`.
        assert_eq!(
            chmod_apply_plan("755", "644", 1),
            ChmodApplyPlan::SyncThenApply {
                mode: "755".to_owned()
            }
        );
        assert_eq!(
            chmod_apply_plan("755", "644", 3),
            ChmodApplyPlan::SyncThenApply {
                mode: "755".to_owned()
            }
        );
        assert_eq!(
            chmod_apply_plan("0o700", "644", 1),
            ChmodApplyPlan::SyncThenApply {
                mode: "700".to_owned()
            }
        );
        // A lagging Host echo (Host still at the previous valid mode) is
        // detected as "draft differs" and must be re-synchronized, never
        // applied with the stale mode.
        assert_eq!(
            chmod_apply_plan("755", "7", 2),
            ChmodApplyPlan::SyncThenApply {
                mode: "755".to_owned()
            }
        );
        assert_eq!(chmod_apply_plan("755", "755", 2), ChmodApplyPlan::HostApply);
        assert_eq!(
            chmod_apply_plan("75", "644", 1),
            ChmodApplyPlan::InvalidMode
        );
        assert_eq!(
            chmod_apply_plan("755", "644", 0),
            ChmodApplyPlan::NoSelection
        );

        let sftp =
            |method: &'static str, args: Vec<HostArg>| ShellAction::HostUiCall { method, args };
        assert_eq!(
            chmod_apply_actions(ChmodApplyPlan::HostApply),
            vec![sftp("apply_sftp_chmod_dialog", vec![])]
        );
        assert_eq!(
            chmod_apply_actions(ChmodApplyPlan::SyncThenApply {
                mode: "755".to_owned()
            }),
            vec![
                sftp(
                    "update_sftp_chmod_mode",
                    vec![HostArg::Str("755".to_owned())]
                ),
                sftp("apply_sftp_chmod_dialog", vec![])
            ]
        );
        assert!(chmod_apply_actions(ChmodApplyPlan::InvalidMode).is_empty());
        assert!(chmod_apply_actions(ChmodApplyPlan::NoSelection).is_empty());
        // Display helper (used in test failure messages).
        assert_eq!(
            ChmodApplyPlan::SyncThenApply {
                mode: "755".to_owned()
            }
            .to_string(),
            "sync-then-apply:755"
        );
        assert_eq!(ChmodApplyPlan::HostApply.to_string(), "host-apply");
    }

    #[test]
    fn chmod_errors_and_target_text_stay_honest() {
        assert_eq!(
            localize_chmod_error(
                "permissions must be a three-digit octal value such as 644 or 755"
            ),
            "权限值必须为三位八进制数字（0-7），例如 755。"
        );
        assert_eq!(
            localize_chmod_error("permissions must be valid octal digits (0-7)"),
            "权限值只能包含八进制数字（0-7）。"
        );
        assert_eq!(
            localize_chmod_error("Could not change permissions: permission denied"),
            "无法修改权限：permission denied"
        );
        assert_eq!(
            localize_chmod_error("some new Host error"),
            "some new Host error"
        );
        assert_eq!(localize_chmod_error(""), "");

        assert_eq!(chmod_target_text("3 selected item(s)"), "已选 3 项");
        assert_eq!(chmod_target_text(" /srv/app/a.txt "), "/srv/app/a.txt");
        assert_eq!(chmod_target_text(""), "");
    }

    #[test]
    fn host_message_localization_and_spinner_glyph() {
        assert_eq!(
            localize_host_message("This directory is empty."),
            "此目录为空。"
        );
        assert_eq!(
            localize_host_message("No visible files. Enable Hidden to include dotfiles."),
            "没有可见文件。请开启「隐藏文件」以显示点文件。"
        );
        assert_eq!(
            localize_host_message("Access is denied. (os error 5)"),
            "Access is denied. (os error 5)"
        );
        assert_eq!(localize_host_message("  "), "");

        assert_eq!(spinner_glyph(0), "◐");
        assert_eq!(spinner_glyph(1), "◓");
        assert_eq!(spinner_glyph(2), "◑");
        assert_eq!(spinner_glyph(3), "◒");
        assert_eq!(spinner_glyph(4), "◐");
        assert_eq!(spinner_glyph(-1), "◒");
    }

    #[test]
    fn subdialog_priority_prefers_conflict_then_chmod_then_properties() {
        // Pure model check: `subdialog_visible` is true for any of the three.
        let mut s = SftpView::default();
        assert!(!s.subdialog_visible());
        s.properties.visible = true;
        assert!(s.subdialog_visible());
        s.chmod.visible = true;
        assert!(s.subdialog_visible());
        s.conflict.visible = true;
        assert!(s.subdialog_visible());
        s.conflict.visible = false;
        s.chmod.visible = false;
        s.properties.visible = false;
        assert!(!s.subdialog_visible());
    }

    // ---- Phase 16: remote operations, remote edit, conflict cancel --------

    #[test]
    fn remote_operation_payloads_match_the_host_four_field_operation_inputs() {
        let call =
            |method: &'static str, args: Vec<HostArg>| ShellAction::HostUiCall { method, args };
        let s = |value: &str| HostArg::Str(value.to_owned());

        // The Host bridge sets the operation inputs in this exact order before
        // dispatching: [local_path, remote_target, secondary_target, permissions]
        // (runtime_dispatch.rs:1237-1246).
        let create = create_directory_action("C:\\work", "/upload", "newdir");
        assert_eq!(
            create,
            call(
                "create_sftp_directory",
                vec![
                    s("C:\\work"),
                    HostArg::Str("/upload".to_owned()),
                    HostArg::Str("newdir".to_owned()),
                    HostArg::Str(String::new()),
                ]
            )
        );
        match &create {
            ShellAction::HostUiCall { method, args } => {
                assert_eq!(*method, "create_sftp_directory");
                // args[2] is `sftp_secondary_target`: the Host computes
                // `sftp_secondary_target_path(folder_name)` from it.
                assert_eq!(args[2], HostArg::Str("newdir".to_owned()));
                assert_eq!(args[3], HostArg::Str(String::new()));
            }
            other => panic!("unexpected action {other:?}"),
        }

        let rename = rename_selected_action("C:\\work", "/upload/a.txt", "renamed.txt");
        assert_eq!(
            rename,
            call(
                "rename_sftp_path",
                vec![
                    s("C:\\work"),
                    HostArg::Str("/upload/a.txt".to_owned()),
                    HostArg::Str("renamed.txt".to_owned()),
                    HostArg::Str(String::new()),
                ]
            )
        );
        match &rename {
            ShellAction::HostUiCall { args, .. } => {
                // args[1] is `sftp_remote_target`: the Host's `from` path
                // (`sftp_download_target`); args[2] is the new relative name.
                assert_eq!(args[1], HostArg::Str("/upload/a.txt".to_owned()));
                assert_eq!(args[2], HostArg::Str("renamed.txt".to_owned()));
            }
            other => panic!("unexpected action {other:?}"),
        }

        let start = start_remote_edit_action("C:\\work", "/upload/data.bin");
        assert_eq!(
            start,
            call(
                "start_sftp_remote_edit",
                vec![
                    s("C:\\work"),
                    HostArg::Str("/upload/data.bin".to_owned()),
                    HostArg::Str(String::new()),
                    HostArg::Str(String::new()),
                ]
            )
        );
        match &start {
            ShellAction::HostUiCall { args, .. } => {
                // args[1] is `sftp_remote_target`: the Host downloads this path
                // into its remote-edit temp file.
                assert_eq!(args[1], HostArg::Str("/upload/data.bin".to_owned()));
            }
            other => panic!("unexpected action {other:?}"),
        }

        assert_eq!(
            save_remote_edit_action(),
            call("save_sftp_remote_edit", Vec::new())
        );
        assert_eq!(
            cancel_remote_edit_action(),
            call("cancel_sftp_remote_edit", Vec::new())
        );
    }

    #[test]
    fn delete_confirmation_picks_single_file_or_recursive_batch_action() {
        let empty = |method: &'static str| ShellAction::HostUiCall {
            method,
            args: Vec::new(),
        };
        // One selected regular file: the Host's single-entry delete.
        assert_eq!(
            delete_selection_action(1, true),
            empty("delete_sftp_selected")
        );
        // A selected directory (not a single file) or a multi-selection: the
        // Host's recursive batch delete (reachable through dialog_dispatch).
        assert_eq!(
            delete_selection_action(1, false),
            empty("delete_sftp_selection")
        );
        assert_eq!(
            delete_selection_action(2, false),
            empty("delete_sftp_selection")
        );
        assert_eq!(
            delete_selection_action(3, true),
            empty("delete_sftp_selection")
        );
    }

    #[test]
    fn prompt_validation_rejects_empty_or_whitespace_and_trims() {
        assert_eq!(
            validate_prompt_value(SftpPromptKind::NewFolder, ""),
            Err("New SFTP folder name must not be empty.")
        );
        assert_eq!(
            validate_prompt_value(SftpPromptKind::NewFolder, "  \t "),
            Err("New SFTP folder name must not be empty.")
        );
        assert_eq!(
            validate_prompt_value(SftpPromptKind::Rename, ""),
            Err("New SFTP name must not be empty.")
        );
        assert_eq!(
            validate_prompt_value(SftpPromptKind::Rename, "   "),
            Err("New SFTP name must not be empty.")
        );
        assert_eq!(
            validate_prompt_value(SftpPromptKind::NewFolder, "  newdir  "),
            Ok("newdir".to_owned())
        );
        assert_eq!(
            validate_prompt_value(SftpPromptKind::Rename, " renamed.txt "),
            Ok("renamed.txt".to_owned())
        );
        assert_eq!(SftpPromptKind::NewFolder.primary_label(), "Create Folder");
        assert_eq!(SftpPromptKind::Rename.primary_label(), "Rename");
        assert_eq!(SftpPromptKind::NewFolder.title(), "New Folder");
        assert_eq!(SftpPromptKind::Rename.title(), "Rename");
    }

    #[test]
    fn local_prompt_state_filters_input_caps_length_and_clears_errors() {
        let value = |p: &SftpPanelState| match &p.local_dialog {
            SftpLocalDialog::Prompt { value, .. } => value.clone(),
            other => panic!("expected prompt, got {other:?}"),
        };
        let mut panel = SftpPanelState::default();
        assert!(!panel.local_dialog_visible());
        panel.open_new_folder_prompt();
        assert!(panel.local_dialog_visible());
        assert_eq!(value(&panel), "");
        match &panel.local_dialog {
            SftpLocalDialog::Prompt { kind, error, .. } => {
                assert_eq!(*kind, SftpPromptKind::NewFolder);
                assert!(error.is_none());
            }
            other => panic!("expected prompt, got {other:?}"),
        }

        // Control characters (NUL, newline, tab, ESC) are dropped; nothing is
        // appended when only control characters arrive.
        assert!(!panel.prompt_append_text("\u{0}\n\t\x1b"));
        assert_eq!(value(&panel), "");
        assert!(panel.prompt_append_text("new\u{0}folder\n"));
        assert_eq!(value(&panel), "newfolder");
        assert!(panel.prompt_append_text(" x"));
        assert_eq!(value(&panel), "newfolder x");
        panel.set_prompt_error(Some("some error"));
        assert!(matches!(
            &panel.local_dialog,
            SftpLocalDialog::Prompt {
                error: Some("some error"),
                ..
            }
        ));
        assert!(panel.prompt_backspace());
        assert_eq!(value(&panel), "newfolder ");
        assert!(matches!(
            &panel.local_dialog,
            SftpLocalDialog::Prompt { error: None, .. }
        ));

        // Length is capped; further input is rejected without changing the value.
        assert!(panel.prompt_append_text(&"a".repeat(300)));
        assert_eq!(value(&panel).chars().count(), SFTP_PROMPT_MAX_CHARS);
        assert!(!panel.prompt_append_text("b"));
        while panel.prompt_backspace() {}
        assert_eq!(value(&panel), "");
        assert!(!panel.prompt_backspace());
        panel.close_local_dialog();
        assert!(!panel.local_dialog_visible());
        // Prompt-only editing is inert when another kind of dialog is open.
        panel.open_delete_confirm(&SftpView::default());
        assert!(matches!(
            &panel.local_dialog,
            SftpLocalDialog::DeleteConfirm { .. }
        ));
        assert!(!panel.prompt_append_text("x"));
        assert!(!panel.prompt_backspace());
        assert!(panel.local_dialog_visible());
        panel.close_local_dialog();

        // Rename seeds an EMPTY new-name value (typing never appends to the old
        // name) and captures the target name/path for the dialog context.
        panel.open_rename_prompt("old.txt", "/upload/old.txt");
        assert_eq!(value(&panel), "");
        match &panel.local_dialog {
            SftpLocalDialog::Prompt {
                kind,
                target_name,
                target_path,
                ..
            } => {
                assert_eq!(*kind, SftpPromptKind::Rename);
                assert_eq!(target_name, "old.txt");
                assert_eq!(target_path, "/upload/old.txt");
            }
            other => panic!("expected prompt, got {other:?}"),
        }
        assert!(panel.prompt_append_text(" new.txt"));
        assert_eq!(
            validate_prompt_value(SftpPromptKind::Rename, &value(&panel)),
            Ok("new.txt".to_owned())
        );
    }

    #[test]
    fn delete_confirm_captures_selection_and_refuses_a_changed_selection() {
        let mut sftp = SftpView {
            available: true,
            selected_count: 2,
            selection_single_file: false,
            selection_key_text: "/upload/a.txt\n/upload/b.txt".to_owned(),
            selected_name_text: "b.txt".to_owned(),
            ..SftpView::default()
        };
        let mut panel = SftpPanelState::default();
        panel.open_delete_confirm(&sftp);
        match &panel.local_dialog {
            SftpLocalDialog::DeleteConfirm {
                expected_selection_key,
                expected_count,
                single_file,
                names_text,
                paths,
                error,
            } => {
                assert_eq!(expected_selection_key, "/upload/a.txt\n/upload/b.txt");
                assert_eq!(*expected_count, 2);
                assert!(!*single_file);
                assert_eq!(names_text, "已选 2 项");
                assert_eq!(
                    paths,
                    &vec!["/upload/a.txt".to_owned(), "/upload/b.txt".to_owned()]
                );
                assert!(error.is_none());
            }
            other => panic!("expected delete confirm, got {other:?}"),
        }
        assert!(delete_selection_still_matches(
            "/upload/a.txt\n/upload/b.txt",
            2,
            &sftp
        ));
        // Background refresh changed the count: refuse locally.
        let mut changed = sftp.clone();
        changed.selected_count = 1;
        assert!(!delete_selection_still_matches(
            "/upload/a.txt\n/upload/b.txt",
            2,
            &changed
        ));
        // Background refresh changed the selection key: refuse locally.
        let mut changed = sftp.clone();
        changed.selection_key_text = "/upload/a.txt".to_owned();
        assert!(!delete_selection_still_matches(
            "/upload/a.txt\n/upload/b.txt",
            2,
            &changed
        ));
        // Empty / missing expected selection never matches.
        assert!(!delete_selection_still_matches("", 0, &SftpView::default()));

        // Single regular file: name + path captured, `single_file` true.
        sftp.selected_count = 1;
        sftp.selection_single_file = true;
        sftp.selected_name_text = "a.txt".to_owned();
        sftp.selected_path_text = "/upload/a.txt".to_owned();
        sftp.selection_key_text = "/upload/a.txt".to_owned();
        panel.open_delete_confirm(&sftp);
        match &panel.local_dialog {
            SftpLocalDialog::DeleteConfirm {
                expected_count,
                single_file,
                names_text,
                paths,
                ..
            } => {
                assert_eq!(*expected_count, 1);
                assert!(*single_file);
                assert_eq!(names_text, "a.txt");
                assert_eq!(paths, &vec!["/upload/a.txt".to_owned()]);
            }
            other => panic!("expected delete confirm, got {other:?}"),
        }
        assert!(delete_selection_still_matches("/upload/a.txt", 1, &sftp));
        assert!(!delete_selection_still_matches("/upload/b.txt", 1, &sftp));
        // Stale-selection error is shown only on the confirm, cleared on edits.
        panel.set_delete_error(Some("stale"));
        assert!(matches!(
            &panel.local_dialog,
            SftpLocalDialog::DeleteConfirm {
                error: Some("stale"),
                ..
            }
        ));
        panel.close_local_dialog();
        assert!(!panel.local_dialog_visible());
    }

    #[test]
    fn local_dialog_key_policy_never_confirms_or_dismisses_delete_with_keys() {
        let prompt = SftpLocalDialog::Prompt {
            kind: SftpPromptKind::NewFolder,
            value: String::new(),
            error: None,
            target_name: String::new(),
            target_path: String::new(),
        };
        assert_eq!(
            local_dialog_confirm_key(&prompt, "enter"),
            Some(LocalDialogKeyIntent::Submit)
        );
        assert_eq!(
            local_dialog_confirm_key(&prompt, "return"),
            Some(LocalDialogKeyIntent::Submit)
        );
        assert_eq!(
            local_dialog_confirm_key(&prompt, "escape"),
            Some(LocalDialogKeyIntent::Close)
        );
        assert_eq!(
            local_dialog_confirm_key(&prompt, "esc"),
            Some(LocalDialogKeyIntent::Close)
        );
        assert_eq!(local_dialog_confirm_key(&prompt, "space"), None);
        assert_eq!(local_dialog_confirm_key(&prompt, "tab"), None);
        assert_eq!(local_dialog_confirm_key(&prompt, "a"), None);

        let confirm = SftpLocalDialog::DeleteConfirm {
            expected_selection_key: "/upload/a.txt".to_owned(),
            expected_count: 1,
            single_file: true,
            names_text: "a.txt".to_owned(),
            paths: vec!["/upload/a.txt".to_owned()],
            error: None,
        };
        // Destructive confirmation: Enter, Space, Tab, Escape and printable
        // keys all mean "do nothing"; only explicit mouse buttons act.
        for key in [
            "enter",
            "return",
            "space",
            "tab",
            "escape",
            "esc",
            "delete",
            "backspace",
            "a",
        ] {
            assert_eq!(
                local_dialog_confirm_key(&confirm, key),
                None,
                "key `{key}` must never confirm or dismiss the delete confirm"
            );
        }
        assert_eq!(
            local_dialog_confirm_key(&SftpLocalDialog::None, "enter"),
            None
        );
    }

    #[test]
    fn remote_edit_state_tracks_host_active_loading_and_paths() {
        let mut s = SftpView::default();
        assert_eq!(remote_edit_state(&s), RemoteEditState::Hidden);
        // An ordinary listing refresh (`remote_edit_loading` without a
        // loading_text) never shows the remote-edit loading bar.
        s.remote_edit_loading = true;
        assert_eq!(remote_edit_state(&s), RemoteEditState::Hidden);
        s.remote_edit_loading_text = "data.bin".to_owned();
        assert_eq!(
            remote_edit_state(&s),
            RemoteEditState::Loading("正在加载 data.bin…".to_owned())
        );

        // Active wins over a concurrent listing load and exposes both paths.
        s.remote_edit_active = true;
        s.remote_edit_remote_path_text = "/upload/data.bin".to_owned();
        s.remote_edit_local_path_text = "C:\\cfg\\remote-edit\\data.bin".to_owned();
        assert_eq!(
            remote_edit_state(&s),
            RemoteEditState::Active {
                remote_path: "/upload/data.bin".to_owned(),
                local_path: "C:\\cfg\\remote-edit\\data.bin".to_owned(),
            }
        );
        s.remote_edit_loading = false;
        s.remote_edit_loading_text.clear();
        assert!(matches!(
            remote_edit_state(&s),
            RemoteEditState::Active { .. }
        ));
        s.remote_edit_active = false;
        assert_eq!(remote_edit_state(&s), RemoteEditState::Hidden);
        // Loading text without the loading flag is not a remote-edit load.
        s.remote_edit_loading_text = "data.bin".to_owned();
        assert_eq!(remote_edit_state(&s), RemoteEditState::Hidden);

        // Wire mapping of the Host remote-edit path fields.
        let projection = ShellProjection::from_value(serde_json::json!({
            "sftp_remote_edit_active": true,
            "sftp_remote_edit_loading": false,
            "sftp_remote_edit_loading_text": "",
            "sftp_remote_edit_remote_path_text": "/upload/data.bin",
            "sftp_remote_edit_local_path_text": "C:\\cfg\\remote-edit\\data.bin"
        }))
        .expect("remote-edit projection decodes");
        let view = SftpView::from_projection(&projection);
        assert!(view.remote_edit_active);
        assert_eq!(view.remote_edit_remote_path_text, "/upload/data.bin");
        assert_eq!(
            view.remote_edit_local_path_text,
            "C:\\cfg\\remote-edit\\data.bin"
        );
        assert_eq!(
            remote_edit_state(&view),
            RemoteEditState::Active {
                remote_path: "/upload/data.bin".to_owned(),
                local_path: "C:\\cfg\\remote-edit\\data.bin".to_owned(),
            }
        );
    }

    #[test]
    fn remote_operation_gates_follow_availability_selection_and_remote_edit_state() {
        let mut s = SftpView::default();
        let g = action_gates(&s);
        assert!(
            !g.new_folder.enabled
                && !g.rename.enabled
                && !g.delete.enabled
                && !g.remote_edit.enabled
        );
        assert_eq!(g.new_folder.hint, "Connect SFTP before creating folders.");
        assert_eq!(g.rename.hint, "Connect SFTP before renaming.");
        assert_eq!(g.delete.hint, "Connect SFTP before deleting.");
        assert_eq!(
            g.remote_edit.hint,
            "Connect SFTP before starting remote edit."
        );

        // Ready, nothing selected: only New Folder is enabled.
        s.available = true;
        let g = action_gates(&s);
        assert!(g.new_folder.enabled);
        assert_eq!(
            g.new_folder.hint,
            "Create a folder in the current remote directory."
        );
        assert!(!g.rename.enabled && !g.delete.enabled && !g.remote_edit.enabled);
        assert_eq!(g.rename.hint, "Select an SFTP entry before renaming it.");
        assert_eq!(g.delete.hint, "Select remote entries before deleting.");
        assert_eq!(
            g.remote_edit.hint,
            "Select an SFTP file before starting remote edit."
        );

        // One selected regular file: rename, delete and remote edit enabled.
        s.selected_count = 1;
        s.selection_single_file = true;
        let g = action_gates(&s);
        assert!(
            g.new_folder.enabled && g.rename.enabled && g.delete.enabled && g.remote_edit.enabled
        );
        assert_eq!(g.rename.hint, "Rename the selected remote entry.");
        assert_eq!(
            g.delete.hint,
            "Delete the selected remote entries (asks for confirmation)."
        );
        assert_eq!(
            g.remote_edit.hint,
            "Edit the selected remote file in a local temp copy."
        );

        // One selected directory: remote edit needs a regular file.
        s.selection_single_file = false;
        let g = action_gates(&s);
        assert!(g.rename.enabled && g.delete.enabled);
        assert!(!g.remote_edit.enabled);
        assert_eq!(
            g.remote_edit.hint,
            "Select an SFTP file before starting remote edit."
        );

        // Multi-selection: rename (single entry only) off; delete + new folder on.
        s.selected_count = 2;
        let g = action_gates(&s);
        assert!(g.new_folder.enabled && g.delete.enabled);
        assert!(!g.rename.enabled && !g.remote_edit.enabled);

        // An active or loading remote edit disables starting another one while
        // the other operations stay available.
        s.selected_count = 1;
        s.selection_single_file = true;
        s.remote_edit_active = true;
        let g = action_gates(&s);
        assert!(!g.remote_edit.enabled);
        assert_eq!(
            g.remote_edit.hint,
            "Remote edit is already active. Save or cancel it first."
        );
        assert!(g.new_folder.enabled && g.rename.enabled && g.delete.enabled);
        s.remote_edit_active = false;
        s.remote_edit_loading = true;
        let g = action_gates(&s);
        assert!(!g.remote_edit.enabled);
        assert_eq!(
            g.remote_edit.hint,
            "Remote edit is loading the remote file."
        );
    }

    #[test]
    fn conflict_pending_guard_blocks_duplicates_and_clears_on_host_answer() {
        let conflict = SftpConflictView {
            visible: true,
            source_text: "C:\\work".to_owned(),
            destination_text: "/upload".to_owned(),
            count: 1,
            paths_text: "/upload/a.txt".to_owned(),
            paths: vec!["/upload/a.txt".to_owned()],
        };
        let mut panel = SftpPanelState::default();
        assert!(!panel.conflict_pending);
        panel.begin_conflict_pending(&conflict, "before");
        assert!(panel.conflict_pending);
        // Same projection + unchanged status right after: guard still held.
        panel.sync_conflict_at(
            &conflict,
            "before",
            Instant::now() + Duration::from_millis(50),
        );
        assert!(panel.conflict_pending);
        // Status changed (Host answer / error event): guard released.
        panel.sync_conflict_at(
            &conflict,
            "Conflict resolved",
            Instant::now() + Duration::from_millis(100),
        );
        assert!(!panel.conflict_pending);
        // Prompt hidden by the Host projection: guard released.
        panel.begin_conflict_pending(&conflict, "before");
        let mut hidden = conflict.clone();
        hidden.visible = false;
        panel.sync_conflict_at(
            &hidden,
            "before",
            Instant::now() + Duration::from_millis(100),
        );
        assert!(!panel.conflict_pending);
        // A fresh prompt (different paths/count) releases the stale guard.
        panel.begin_conflict_pending(&conflict, "before");
        let mut fresh = conflict.clone();
        fresh.paths_text = "/upload/b.txt".to_owned();
        fresh.paths = vec!["/upload/b.txt".to_owned()];
        fresh.count = 2;
        panel.sync_conflict_at(
            &fresh,
            "before",
            Instant::now() + Duration::from_millis(100),
        );
        assert!(!panel.conflict_pending);
        // Timeout releases the guard even if nothing else arrived.
        panel.begin_conflict_pending(&conflict, "before");
        panel.sync_conflict_at(&conflict, "before", Instant::now() + SFTP_PENDING_TIMEOUT);
        assert!(!panel.conflict_pending);
        // Without a pending call, sync is a no-op.
        panel.sync_conflict_at(&hidden, "other", Instant::now());
        assert!(!panel.conflict_pending);
    }

    #[test]
    fn remote_edit_pending_guards_clear_on_host_projection_or_status() {
        let sftp = SftpView {
            remote_edit_active: true,
            remote_edit_remote_path_text: "/upload/data.bin".to_owned(),
            remote_edit_local_path_text: "C:\\cfg\\remote-edit\\data.bin".to_owned(),
            ..SftpView::default()
        };
        let mut panel = SftpPanelState::default();
        panel.begin_remote_edit_save("before");
        assert!(panel.remote_edit_save_pending);
        panel.sync_remote_edit_at(&sftp, "before", Instant::now() + Duration::from_millis(50));
        assert!(panel.remote_edit_save_pending);
        // Host status text changed (save succeeded / failed): guard released.
        panel.sync_remote_edit_at(
            &sftp,
            "Saved remote edit",
            Instant::now() + Duration::from_millis(100),
        );
        assert!(!panel.remote_edit_save_pending);
        // Remote edit inactive: guard released even with the same status.
        panel.begin_remote_edit_save("before");
        let mut inactive = sftp.clone();
        inactive.remote_edit_active = false;
        panel.sync_remote_edit_at(
            &inactive,
            "before",
            Instant::now() + Duration::from_millis(100),
        );
        assert!(!panel.remote_edit_save_pending);
        // Timeout.
        panel.begin_remote_edit_save("before");
        panel.sync_remote_edit_at(&sftp, "before", Instant::now() + SFTP_PENDING_TIMEOUT);
        assert!(!panel.remote_edit_save_pending);
        // Explicit cancel clears it immediately.
        panel.begin_remote_edit_save("before");
        panel.clear_remote_edit_save_pending();
        assert!(!panel.remote_edit_save_pending);

        // Start-remote-edit guard: cleared by projected loading/active, status
        // change, timeout, or explicit clear.
        panel.begin_remote_edit_start("before");
        assert!(panel.remote_edit_start_pending);
        let loading = SftpView {
            remote_edit_loading: true,
            remote_edit_loading_text: "data.bin".to_owned(),
            ..SftpView::default()
        };
        panel.sync_remote_edit_at(
            &loading,
            "before",
            Instant::now() + Duration::from_millis(50),
        );
        assert!(!panel.remote_edit_start_pending);
        panel.begin_remote_edit_start("before");
        panel.sync_remote_edit_at(&sftp, "before", Instant::now() + Duration::from_millis(50));
        assert!(!panel.remote_edit_start_pending);
        panel.begin_remote_edit_start("before");
        panel.sync_remote_edit_at(
            &SftpView::default(),
            "before",
            Instant::now() + SFTP_PENDING_TIMEOUT,
        );
        assert!(!panel.remote_edit_start_pending);
        panel.begin_remote_edit_start("before");
        panel.clear_remote_edit_start_pending();
        assert!(!panel.remote_edit_start_pending);
    }

    #[test]
    fn repeated_remote_edit_save_confirmation_and_upload_error_clear_pending() {
        // BUG-A3: after a first save the baseline status is already the saved
        // confirmation; a second save that yields the very same status text
        // (or a final status that returned to the baseline) must still clear
        // the save guard instead of leaving "正在保存…" and Cancel disabled.
        let sftp = SftpView {
            remote_edit_active: true,
            remote_edit_remote_path_text: "/upload/data.bin".to_owned(),
            ..SftpView::default()
        };
        let mut panel = SftpPanelState::default();
        let saved = "Saved remote edit `/upload/data.bin` from local temp file `C:\\cfg\\remote-edit\\data.bin` (sftp-transfer-1).";
        panel.begin_remote_edit_save(saved);
        assert!(panel.remote_edit_save_pending);
        panel.sync_remote_edit_at(&sftp, saved, Instant::now() + Duration::from_millis(50));
        assert!(!panel.remote_edit_save_pending);

        // Second save: same saved status as baseline, still a confirmation.
        panel.begin_remote_edit_save(saved);
        panel.sync_remote_edit_at(
            &sftp,
            "Saved remote edit `/upload/data.bin` from local temp file `C:\\cfg\\remote-edit\\data.bin` (sftp-transfer-2).",
            Instant::now() + Duration::from_millis(50),
        );
        assert!(!panel.remote_edit_save_pending);

        // Upload error also resolves the pending guard immediately.
        panel.begin_remote_edit_save(saved);
        panel.sync_remote_edit_at(
            &sftp,
            "SFTP remote edit upload error: denied",
            Instant::now() + Duration::from_millis(50),
        );
        assert!(!panel.remote_edit_save_pending);
    }

    #[test]
    fn dynamic_sftp_copy_switches_to_en_us_and_keeps_zh_cn_unchanged() {
        use crate::view::language::Language;

        // zh-CN primary wording stays exactly as before.
        i18n::set_active_language(Language::ZhCn);
        assert_eq!(sort_summary("size", false), "大小 ↓");
        assert_eq!(
            pane_summary_text(3, 1, 2, "", "size", false),
            "3 项 · 1 个文件夹 · 已选 2 项 · 大小 ↓"
        );
        assert_eq!(chmod_target_text("4 selected item(s)"), "已选 4 项");
        assert_eq!(
            localize_chmod_error("Could not change permissions: permission denied"),
            "无法修改权限：permission denied"
        );
        assert_eq!(sftp_fmt("Open {0}", &["root"]), "打开 root");

        // en-US: every dynamic helper renders English copy.
        i18n::set_active_language(Language::EnUs);
        assert_eq!(sort_summary("name", true), "Name ↑");
        assert_eq!(sort_summary("size", false), "Size ↓");
        assert_eq!(sort_summary("modified", true), "Modified ↑");
        assert_eq!(sort_summary("permissions", false), "Permissions ↓");
        assert_eq!(
            pane_summary_text(3, 1, 0, "", "name", true),
            "3 item(s) · 1 folder(s) · Name ↑"
        );
        assert_eq!(
            pane_summary_text(3, 1, 2, "", "size", false),
            "3 item(s) · 1 folder(s) · 2 selected · Size ↓"
        );
        assert_eq!(
            pane_summary_text(1, 0, 1, "notes.txt", "permissions", false),
            "1 item(s) · 0 folder(s) · selected: notes.txt · Permissions ↓"
        );
        assert_eq!(chmod_target_text("4 selected item(s)"), "Selected 4 items");
        assert_eq!(chmod_target_text("C:\\tmp\\a.txt"), "C:\\tmp\\a.txt");
        assert_eq!(
            localize_chmod_error("Could not change permissions: permission denied"),
            "Could not change permissions: permission denied"
        );
        assert_eq!(
            localize_chmod_error("permissions must be valid octal digits (0-7)"),
            "Permissions may only contain octal digits 0-7."
        );
        assert_eq!(sftp_fmt("Open {0}", &["root"]), "Open root");
        assert_eq!(sftp_fmt("Sort by {0}", &[i18n::t("Size")]), "Sort by Size");
        assert_eq!(
            sftp_fmt("{0}, {1}", &["notes.txt", sftp_tr("file")]),
            "notes.txt, file"
        );
        assert_eq!(
            sftp_fmt("{0}, {1}", &["docs", sftp_tr("folder")]),
            "docs, folder"
        );
        assert_eq!(
            sftp_fmt("{0} Loading… · {1}", &["|", "3 item(s) · Name ↑"]),
            "| Loading… · 3 item(s) · Name ↑"
        );
        assert_eq!(sftp_fmt("Selected {0} items", &["2"]), "Selected 2 items");
        assert_eq!(
            sftp_tr("Current remote directory:"),
            "Current remote directory:"
        );
        // The SFTP insertion / selection messages themselves are catalog-aware.
        assert_eq!(
            sftp_tr("Loading the SFTP listing…"),
            "Loading the SFTP listing…"
        );
        assert_eq!(
            sftp_tr("Select remote entries before deleting."),
            "Select remote entries before deleting."
        );

        let mut s = SftpView::default();
        s.available = true;
        s.local.path_text = "C:\\work".to_owned();
        s.local.selected_count = 2;
        s.selected_count = 1;
        let hint = footer_hint(&s, &action_gates(&s));
        assert_eq!(
            hint,
            "Selected 2 local and 1 remote entries; upload or download them."
        );
        s.selected_count = 0;
        let hint = footer_hint(&s, &action_gates(&s));
        assert_eq!(
            hint,
            "Selected 2 local entries; ready to upload to the current remote directory."
        );
        s.local.selected_count = 0;
        s.selected_count = 1;
        let hint = footer_hint(&s, &action_gates(&s));
        assert_eq!(
            hint,
            "Selected 1 remote entries; ready to download to the current local directory."
        );
        s.listing_error_text = "permission denied".to_owned();
        let hint = footer_hint(&s, &action_gates(&s));
        assert_eq!(hint, "SFTP listing error: permission denied");

        // Back to zh-CN for any later assertion on this thread.
        i18n::set_active_language(Language::ZhCn);
        assert_eq!(sftp_fmt("Open {0}", &["root"]), "打开 root");
        assert_eq!(
            pane_summary_text(3, 1, 2, "", "size", false),
            "3 项 · 1 个文件夹 · 已选 2 项 · 大小 ↓"
        );
    }

    #[test]
    fn hidden_local_directory_keeps_downloads_enabled_and_points_them_at_the_default_dir() {
        use crate::view::language::Language;

        i18n::set_active_language(Language::ZhCn);
        // The JSON omits the new field: older Host payloads keep the local
        // pane visible, matching the historical layout.
        let projection = projection_with_sftp();
        let view = SftpView::from_projection(&projection);
        assert!(view.shows_local_directory());

        let mut s = SftpView::default();
        s.available = true;
        s.selected_count = 2;
        s.local.path_text = "C:\\work".to_owned();
        s.show_local_directory = Some(false);

        // The local pane is hidden, so its selection/error state must not gate
        // the remote download action.
        s.local.error_text = "Access is denied.".to_owned();
        let g = action_gates(&s);
        assert!(!g.upload.enabled);
        assert_eq!(
            g.upload.hint,
            "Local directory is hidden. Show it in Settings to upload local files."
        );
        assert!(g.download.enabled);
        assert_eq!(
            g.download.hint,
            "Download the selected remote entries to the default download directory."
        );

        let hint = footer_hint(&s, &g);
        assert_eq!(hint, "已选 2 个远端条目，可下载到默认下载目录。");

        // No remote selection: the footer only asks for remote entries.
        s.selected_count = 0;
        let hint = footer_hint(&s, &action_gates(&s));
        assert_eq!(hint, "选择远端条目可下载。");

        // A stale local selection is ignored while the local pane is hidden.
        s.selected_count = 1;
        s.local.selected_count = 3;
        let g = action_gates(&s);
        assert!(g.download.enabled);
        assert!(!g.upload.enabled);
        assert_eq!(
            footer_hint(&s, &g),
            "已选 1 个远端条目，可下载到默认下载目录。"
        );
    }

    #[test]
    fn sftp_view_maps_the_show_local_directory_setting() {
        let projection = ShellProjection::from_value(serde_json::json!({
            "sftp_available": true,
            "sftp_show_local_directory": false
        }))
        .expect("projection decodes");
        let view = SftpView::from_projection(&projection);
        assert_eq!(view.show_local_directory, Some(false));
        assert!(!view.shows_local_directory());
    }

    // -----------------------------------------------------------------------
    // Right-click context menu (remote / local rows + blank area) and the
    // icon-only dock toolbar
    // -----------------------------------------------------------------------

    fn menu_view() -> SftpView {
        let mut sftp = SftpView::default();
        sftp.available = true;
        sftp.path_text = "/srv/app".to_owned();
        sftp.rows = vec![
            file_row("..", true, true, false),
            file_row("a.txt", false, false, true),
            file_row("src", true, false, false),
        ];
        sftp.local.path_text = "C:\\work".to_owned();
        sftp.local.rows = vec![
            file_row("..", true, true, false),
            file_row("notes.txt", false, false, true),
            file_row("src", true, false, false),
        ];
        sftp
    }

    fn menu_actions(items: &[SftpMenuItem]) -> Vec<SftpRowMenuAction> {
        items.iter().map(|item| item.action).collect()
    }

    fn menu_item_for(items: &[SftpMenuItem], action: SftpRowMenuAction) -> SftpMenuItem {
        *items
            .iter()
            .find(|item| item.action == action)
            .unwrap_or_else(|| panic!("menu is missing {action:?}"))
    }

    fn menu_at(target: SftpRowMenuTarget) -> SftpRowMenu {
        SftpRowMenu {
            target,
            anchor_x: 120.0,
            anchor_y: 140.0,
            viewport_width: 1000.0,
            viewport_height: 700.0,
        }
    }

    #[test]
    fn sftp_row_menu_state_opens_closes_and_keeps_a_fade_ghost() {
        let mut panel = SftpPanelState::default();
        assert!(panel.row_menu.is_none());
        assert!(panel.row_menu_closing.is_none());
        assert_eq!(panel.row_menu_closing_serial(), None);

        let menu = menu_at(SftpRowMenuTarget::RemoteBlank);
        panel.open_row_menu(menu.clone());
        assert_eq!(panel.row_menu.as_ref(), Some(&menu));
        assert_eq!(panel.row_menu_closing_serial(), None);

        panel.close_row_menu();
        assert!(panel.row_menu.is_none());
        assert_eq!(panel.row_menu_closing.as_ref(), Some(&menu));
        let serial = panel.row_menu_closing_serial().expect("close serial");
        // Closing an already closed menu never restarts the fade.
        panel.close_row_menu();
        assert_eq!(panel.row_menu_closing_serial(), Some(serial));

        // Reopening after a close keeps the old ghost until the new menu
        // itself closes.
        let other = SftpRowMenu {
            anchor_x: 40.0,
            ..menu.clone()
        };
        panel.open_row_menu(other.clone());
        assert_eq!(panel.row_menu.as_ref(), Some(&other));
        assert_eq!(panel.row_menu_closing.as_ref(), Some(&menu));
        assert_eq!(panel.row_menu_closing_serial(), Some(serial));

        // Replacing an open menu snapshots the old one for its fade-out ghost
        // and advances the serial for a fresh animation key.
        panel.open_row_menu(menu.clone());
        assert_eq!(panel.row_menu.as_ref(), Some(&menu));
        assert_eq!(panel.row_menu_closing.as_ref(), Some(&other));
        assert!(panel.row_menu_closing_serial().expect("new serial") > serial);

        panel.clear_row_menu_closing();
        assert!(panel.row_menu_closing.is_none());
        assert_eq!(panel.row_menu.as_ref(), Some(&menu));
    }

    #[test]
    fn sftp_row_menu_remote_file_entries_follow_selection_and_existing_gates() {
        let mut sftp = menu_view();
        sftp.selected_index = 1;
        sftp.selected_count = 1;
        sftp.selected_name_text = "a.txt".to_owned();
        sftp.selected_path_text = "/srv/app/a.txt".to_owned();
        sftp.selection_key_text = "/srv/app/a.txt".to_owned();
        sftp.selection_single_file = true;

        let menu = menu_at(SftpRowMenuTarget::RemoteFile {
            index: 1,
            path: "/srv/app/a.txt".to_owned(),
        });
        let items = sftp_row_menu_items(&sftp, &menu);
        assert_eq!(
            menu_actions(&items),
            vec![
                SftpRowMenuAction::Open,
                SftpRowMenuAction::EditRemote,
                SftpRowMenuAction::Download,
                SftpRowMenuAction::Rename,
                SftpRowMenuAction::Delete,
                SftpRowMenuAction::Chmod,
                SftpRowMenuAction::Copy,
                SftpRowMenuAction::CopyPath,
                SftpRowMenuAction::Properties,
            ]
        );
        let labels: Vec<&str> = items
            .iter()
            .map(|item| item.action.label(&menu.target))
            .collect();
        assert_eq!(
            labels,
            vec![
                "Open",
                "Edit Remote File",
                "Download",
                "Rename...",
                "Delete...",
                "Change Permissions",
                "Copy",
                "Copy Remote Path",
                "Properties",
            ]
        );
        // A connected single-file selection enables every real Host entry.
        assert!(
            items.iter().all(|item| item.gate.enabled),
            "unexpected disabled entry: {:?}",
            items
                .iter()
                .filter(|item| !item.gate.enabled)
                .collect::<Vec<_>>()
        );
        assert!(menu_item_for(&items, SftpRowMenuAction::Delete).danger);
        assert_eq!(items.iter().filter(|item| item.separator_before).count(), 3);
        // Old entries with no Host support are never fabricated.
        for missing in ["Download To...", "Copy To...", "Upload Here..."] {
            assert!(items
                .iter()
                .all(|item| item.action.label(&menu.target) != missing));
        }

        // The right-clicked row is not the Host selection yet: every entry
        // that would act on the selection stays disabled until the projection
        // confirms it (no click can act on a different entry).
        sftp.selection_key_text = "/srv/app/src".to_owned();
        let items = sftp_row_menu_items(&sftp, &menu);
        for item in &items {
            assert!(
                !item.gate.enabled,
                "{:?} must stay disabled for a stale selection",
                item.action
            );
        }

        // Remote edit already active: both Open (activate = remote edit for a
        // file) and Edit Remote File are disabled with the existing reason.
        sftp.selection_key_text = "/srv/app/a.txt".to_owned();
        sftp.remote_edit_active = true;
        let items = sftp_row_menu_items(&sftp, &menu);
        for action in [SftpRowMenuAction::Open, SftpRowMenuAction::EditRemote] {
            let item = menu_item_for(&items, action);
            assert!(!item.gate.enabled);
            assert_eq!(
                item.gate.hint,
                "Remote edit is already active. Save or cancel it first."
            );
        }
        // The other single-row entries stay available.
        assert!(
            menu_item_for(&items, SftpRowMenuAction::Download)
                .gate
                .enabled
        );
        assert!(
            menu_item_for(&items, SftpRowMenuAction::Rename)
                .gate
                .enabled
        );
    }

    #[test]
    fn sftp_row_menu_remote_dir_entries_offer_new_folder_and_real_actions_only() {
        let mut sftp = menu_view();
        sftp.selected_index = 2;
        sftp.selected_count = 1;
        sftp.selected_path_text = "/srv/app/src".to_owned();
        sftp.selection_key_text = "/srv/app/src".to_owned();

        let menu = menu_at(SftpRowMenuTarget::RemoteDir {
            index: 2,
            path: "/srv/app/src".to_owned(),
        });
        let items = sftp_row_menu_items(&sftp, &menu);
        assert_eq!(
            menu_actions(&items),
            vec![
                SftpRowMenuAction::Open,
                SftpRowMenuAction::Download,
                SftpRowMenuAction::NewFolder,
                SftpRowMenuAction::Rename,
                SftpRowMenuAction::Delete,
                SftpRowMenuAction::Chmod,
                SftpRowMenuAction::Copy,
                SftpRowMenuAction::CopyPath,
                SftpRowMenuAction::Properties,
            ]
        );
        let labels: Vec<&str> = items
            .iter()
            .map(|item| item.action.label(&menu.target))
            .collect();
        assert_eq!(
            labels,
            vec![
                "Open",
                "Download",
                "New Folder",
                "Rename...",
                "Delete...",
                "Change Permissions",
                "Copy",
                "Copy Remote Path",
                "Properties",
            ]
        );
        assert!(items.iter().all(|item| item.gate.enabled));
        assert_eq!(
            menu_item_for(&items, SftpRowMenuAction::Open).gate.hint,
            "Open the selected remote folder."
        );
        // No Upload Here... / Download To... / Copy To...: the GPUI Host has
        // no native SFTP picker or copy-to call.
        for missing in ["Upload Here...", "Download To...", "Copy To..."] {
            assert!(items
                .iter()
                .all(|item| item.action.label(&menu.target) != missing));
        }

        // Disconnected: navigation, download and mutation entries all follow
        // the existing availability gates.
        sftp.available = false;
        let items = sftp_row_menu_items(&sftp, &menu);
        assert!(items.iter().all(|item| !item.gate.enabled));
    }

    #[test]
    fn sftp_row_menu_multi_entries_cover_selected_download_delete_chmod_and_paths() {
        let mut sftp = menu_view();
        sftp.selected_count = 2;
        sftp.selection_key_text = "/srv/app/a.txt\n/srv/app/src".to_owned();

        let menu = menu_at(SftpRowMenuTarget::RemoteMulti {
            index: 1,
            path: "/srv/app/a.txt".to_owned(),
        });
        let items = sftp_row_menu_items(&sftp, &menu);
        assert_eq!(
            menu_actions(&items),
            vec![
                SftpRowMenuAction::Download,
                SftpRowMenuAction::Delete,
                SftpRowMenuAction::Chmod,
                SftpRowMenuAction::Copy,
                SftpRowMenuAction::CopyPath,
            ]
        );
        let labels: Vec<&str> = items
            .iter()
            .map(|item| item.action.label(&menu.target))
            .collect();
        assert_eq!(
            labels,
            vec![
                "Download Selected",
                "Delete Selected",
                "Change Permissions for Selection",
                "Copy",
                "Copy Remote Paths",
            ]
        );
        assert!(items.iter().all(|item| item.gate.enabled));
        assert!(menu_item_for(&items, SftpRowMenuAction::Delete).danger);

        // Single-only entries (Open / Edit / Rename / Properties) are absent.
        for single_only in [
            SftpRowMenuAction::Open,
            SftpRowMenuAction::EditRemote,
            SftpRowMenuAction::Rename,
            SftpRowMenuAction::Properties,
        ] {
            assert!(items.iter().all(|item| item.action != single_only));
        }

        sftp.available = false;
        let items = sftp_row_menu_items(&sftp, &menu);
        assert!(items.iter().all(|item| !item.gate.enabled));
    }

    #[test]
    fn sftp_row_menu_remote_blank_entries_reflect_availability_and_file_clipboard() {
        let mut sftp = menu_view();
        sftp.clipboard_count = 0;
        let menu = menu_at(SftpRowMenuTarget::RemoteBlank);
        let items = sftp_row_menu_items(&sftp, &menu);
        assert_eq!(
            menu_actions(&items),
            vec![
                SftpRowMenuAction::NewFolder,
                SftpRowMenuAction::Refresh,
                SftpRowMenuAction::ToggleHidden,
                SftpRowMenuAction::CopyPath,
                SftpRowMenuAction::Paste,
                SftpRowMenuAction::Parent,
                SftpRowMenuAction::Home,
            ]
        );
        let labels: Vec<&str> = items
            .iter()
            .map(|item| item.action.label(&menu.target))
            .collect();
        assert_eq!(
            labels,
            vec![
                "New Folder",
                "Refresh",
                "Show hidden files",
                "Copy Current Path",
                "Paste",
                "Parent directory",
                "Root directory (/)",
            ]
        );
        assert!(
            menu_item_for(&items, SftpRowMenuAction::NewFolder)
                .gate
                .enabled
        );
        assert!(
            menu_item_for(&items, SftpRowMenuAction::Refresh)
                .gate
                .enabled
        );
        assert!(
            menu_item_for(&items, SftpRowMenuAction::ToggleHidden)
                .gate
                .enabled
        );
        assert!(
            menu_item_for(&items, SftpRowMenuAction::CopyPath)
                .gate
                .enabled
        );
        assert!(
            menu_item_for(&items, SftpRowMenuAction::Parent)
                .gate
                .enabled
        );
        assert!(menu_item_for(&items, SftpRowMenuAction::Home).gate.enabled);
        let paste = menu_item_for(&items, SftpRowMenuAction::Paste);
        assert!(!paste.gate.enabled);
        assert_eq!(
            paste.gate.hint,
            "The file clipboard is empty. Copy files first."
        );
        // Upload Files... has no GPUI native picker / upload entry and is not
        // fabricated.
        assert!(items
            .iter()
            .all(|item| item.action.label(&menu.target) != "Upload Files..."));

        // A non-empty in-app file clipboard enables Paste (Host owns it).
        sftp.clipboard_count = 2;
        let items = sftp_row_menu_items(&sftp, &menu);
        let paste = menu_item_for(&items, SftpRowMenuAction::Paste);
        assert!(paste.gate.enabled);
        assert_eq!(
            paste.gate.hint,
            "Paste the file clipboard into the current remote directory."
        );

        // Disconnected: SFTP-backed entries are disabled; local-only toggles
        // and the projected current-path copy stay enabled.
        sftp.available = false;
        let items = sftp_row_menu_items(&sftp, &menu);
        for action in [
            SftpRowMenuAction::NewFolder,
            SftpRowMenuAction::Refresh,
            SftpRowMenuAction::Paste,
            SftpRowMenuAction::Parent,
            SftpRowMenuAction::Home,
        ] {
            assert!(
                !menu_item_for(&items, action).gate.enabled,
                "{action:?} must be disabled while SFTP is not ready"
            );
        }
        assert_eq!(
            menu_item_for(&items, SftpRowMenuAction::Paste).gate.hint,
            "Connect SFTP before pasting."
        );
        assert!(
            menu_item_for(&items, SftpRowMenuAction::ToggleHidden)
                .gate
                .enabled
        );
        assert!(
            menu_item_for(&items, SftpRowMenuAction::CopyPath)
                .gate
                .enabled
        );
    }

    #[test]
    fn sftp_row_menu_local_entries_use_only_real_host_support_and_hidden_local_gate() {
        let mut sftp = menu_view();
        sftp.local.selected_count = 1;
        sftp.local.selection_key_text = "C:\\work\\notes.txt".to_owned();

        // Local file: no fake "Open"/Rename/Delete/Properties.
        let file_menu = menu_at(SftpRowMenuTarget::LocalRow {
            index: 1,
            path: "C:\\work\\notes.txt".to_owned(),
            is_dir: false,
        });
        let items = sftp_row_menu_items(&sftp, &file_menu);
        assert_eq!(
            menu_actions(&items),
            vec![
                SftpRowMenuAction::Upload,
                SftpRowMenuAction::MoveToRemote,
                SftpRowMenuAction::Copy,
                SftpRowMenuAction::CopyPath,
                SftpRowMenuAction::Refresh,
                SftpRowMenuAction::ToggleHidden,
            ]
        );
        let labels: Vec<&str> = items
            .iter()
            .map(|item| item.action.label(&file_menu.target))
            .collect();
        assert_eq!(
            labels,
            vec![
                "Upload to Remote",
                "Move to Remote",
                "Copy",
                "Copy Path",
                "Refresh",
                "Show hidden files",
            ]
        );
        assert!(items.iter().all(|item| item.gate.enabled));

        // Local directory: Open is real (activate_local_row navigates).
        sftp.local.selection_key_text = "C:\\work\\src".to_owned();
        let dir_menu = menu_at(SftpRowMenuTarget::LocalRow {
            index: 2,
            path: "C:\\work\\src".to_owned(),
            is_dir: true,
        });
        let items = sftp_row_menu_items(&sftp, &dir_menu);
        assert_eq!(items[0].action, SftpRowMenuAction::Open);
        assert_eq!(items[0].action.label(&dir_menu.target), "Open");
        assert_eq!(items[0].gate.hint, "Open the selected local folder.");
        assert!(items[0].gate.enabled);
        assert!(items.iter().all(|item| item.gate.enabled));

        // Stale local selection: selection-dependent entries stay disabled.
        let items = sftp_row_menu_items(&sftp, &file_menu);
        for action in [
            SftpRowMenuAction::Upload,
            SftpRowMenuAction::MoveToRemote,
            SftpRowMenuAction::Copy,
            SftpRowMenuAction::CopyPath,
        ] {
            assert!(!menu_item_for(&items, action).gate.enabled, "{action:?}");
        }

        // Hidden local directory: upload / move keep the existing upload gate
        // and its Settings hint; the local pane is not shown at all.
        sftp.local.selection_key_text = "C:\\work\\notes.txt".to_owned();
        sftp.show_local_directory = Some(false);
        let items = sftp_row_menu_items(&sftp, &file_menu);
        let upload = menu_item_for(&items, SftpRowMenuAction::Upload);
        assert!(!upload.gate.enabled);
        assert_eq!(
            upload.gate.hint,
            "Local directory is hidden. Show it in Settings to upload local files."
        );
        assert!(
            !menu_item_for(&items, SftpRowMenuAction::MoveToRemote)
                .gate
                .enabled
        );
    }

    #[test]
    fn sftp_row_menu_local_blank_entries_and_paste_enablement() {
        let mut sftp = menu_view();
        sftp.clipboard_count = 0;
        let menu = menu_at(SftpRowMenuTarget::LocalBlank);
        let items = sftp_row_menu_items(&sftp, &menu);
        assert_eq!(
            menu_actions(&items),
            vec![
                SftpRowMenuAction::Refresh,
                SftpRowMenuAction::ToggleHidden,
                SftpRowMenuAction::CopyPath,
                SftpRowMenuAction::Home,
                SftpRowMenuAction::Paste,
            ]
        );
        let labels: Vec<&str> = items
            .iter()
            .map(|item| item.action.label(&menu.target))
            .collect();
        assert_eq!(
            labels,
            vec![
                "Refresh",
                "Show hidden files",
                "Copy Current Path",
                "Home directory",
                "Paste",
            ]
        );
        assert!(items
            .iter()
            .filter(|item| item.action != SftpRowMenuAction::Paste)
            .all(|item| item.gate.enabled));
        let paste = menu_item_for(&items, SftpRowMenuAction::Paste);
        assert!(!paste.gate.enabled);
        assert_eq!(
            paste.gate.hint,
            "The file clipboard is empty. Copy files first."
        );

        sftp.clipboard_count = 1;
        let items = sftp_row_menu_items(&sftp, &menu);
        let paste = menu_item_for(&items, SftpRowMenuAction::Paste);
        assert!(paste.gate.enabled);
        assert_eq!(
            paste.gate.hint,
            "Paste the file clipboard into the current local directory."
        );
        // No fake New Folder / Rename / Delete for the local pane.
        for missing in ["New Folder", "Rename...", "Delete...", "Properties"] {
            assert!(items
                .iter()
                .all(|item| item.action.label(&menu.target) != missing));
        }
    }

    #[test]
    fn sftp_row_menu_origin_is_clamped_into_the_viewport() {
        let menu = SftpRowMenu {
            target: SftpRowMenuTarget::RemoteBlank,
            anchor_x: 990.0,
            anchor_y: 690.0,
            viewport_width: 1000.0,
            viewport_height: 700.0,
        };
        let items = sftp_row_menu_items(&menu_view(), &menu);
        let height = sftp_row_menu_height(&items);
        assert!(height > 0.0);
        let (x, y) = sftp_row_menu_origin(&menu, height);
        // Near the right / bottom edge the shared context-menu clamp keeps the
        // whole card inside the viewport with its 8 px margin.
        assert_eq!(x, 1000.0 - SFTP_ROW_MENU_WIDTH - 8.0);
        assert_eq!(y, (700.0 - height - 8.0).max(8.0));
        assert!(x >= 8.0 && y >= 8.0);
        assert!(x + SFTP_ROW_MENU_WIDTH <= 1000.0);
        assert!(y + height <= 700.0);

        // A pointer away from the edges anchors the card's top-left exactly at
        // the mouse position captured by the right-click handler.
        let inside = SftpRowMenu {
            target: menu.target.clone(),
            anchor_x: 20.0,
            anchor_y: 30.0,
            ..menu
        };
        assert_eq!(sftp_row_menu_origin(&inside, height), (20.0, 30.0));
        let middle = SftpRowMenu {
            target: menu.target.clone(),
            anchor_x: 420.5,
            anchor_y: 260.25,
            ..menu
        };
        assert_eq!(sftp_row_menu_origin(&middle, height), (420.5, 260.25));
        // Non-finite / tiny viewports fall back to the margin, never NaN or a
        // negative origin.
        let broken = SftpRowMenu {
            target: menu.target.clone(),
            anchor_x: f32::NAN,
            anchor_y: f32::INFINITY,
            viewport_width: 0.0,
            viewport_height: 0.0,
        };
        assert_eq!(
            sftp_row_menu_origin(&broken, height),
            (
                crate::view::context_menu_anchor::CONTEXT_MENU_MARGIN,
                crate::view::context_menu_anchor::CONTEXT_MENU_MARGIN
            )
        );
    }

    #[test]
    fn sftp_row_menu_host_action_payloads_match_the_dispatch_table() {
        let sftp =
            |method: &'static str, args: Vec<HostArg>| ShellAction::HostUiCall { method, args };
        let str_arg = |value: &str| HostArg::Str(value.to_owned());

        // `sftp_menu_action([action, local_scope])` — the Host's menu-only
        // runtime actions (copy / move / paste); dialog-opening entries keep
        // their dedicated calls.
        assert_eq!(
            sftp_menu_action("copy", false),
            sftp(
                "sftp_menu_action",
                vec![str_arg("copy"), HostArg::Bool(false)]
            )
        );
        assert_eq!(
            sftp_menu_action("copy", true),
            sftp(
                "sftp_menu_action",
                vec![str_arg("copy"), HostArg::Bool(true)]
            )
        );
        assert_eq!(
            sftp_menu_action("move-selection", true),
            sftp(
                "sftp_menu_action",
                vec![str_arg("move-selection"), HostArg::Bool(true)]
            )
        );
        assert_eq!(
            sftp_menu_action("paste-into-remote", false),
            sftp(
                "sftp_menu_action",
                vec![str_arg("paste-into-remote"), HostArg::Bool(false)]
            )
        );
        assert_eq!(
            sftp_menu_action("paste-into-local", true),
            sftp(
                "sftp_menu_action",
                vec![str_arg("paste-into-local"), HostArg::Bool(true)]
            )
        );
        // Copy Remote/Local Path writes the projected path text to the OS
        // clipboard in the Shell and reports a real Host status afterwards.
        assert_eq!(
            set_status_kind_action(
                "sftp-copied-path",
                "Copied `/srv/app/a.txt`.",
                "/srv/app/a.txt"
            ),
            sftp(
                "set_status_kind",
                vec![
                    str_arg("sftp-copied-path"),
                    str_arg("Copied `/srv/app/a.txt`."),
                    str_arg("/srv/app/a.txt"),
                    str_arg(""),
                ]
            )
        );
        assert_eq!(
            set_status_kind_action("sftp-copied-paths", "Copied 2 remote paths.", "2"),
            sftp(
                "set_status_kind",
                vec![
                    str_arg("sftp-copied-paths"),
                    str_arg("Copied 2 remote paths."),
                    str_arg("2"),
                    str_arg(""),
                ]
            )
        );
    }

    #[test]
    fn sftp_dock_toolbar_is_icon_only_and_row_actions_live_in_the_context_menu() {
        let source = include_str!("sftp_panel.rs");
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

        // The dock no longer renders the 30 px routine session-status line or
        // its Upload / Download / New Folder buttons: the toolbar is built and
        // appended only inside the non-dock gate.
        let body = region("fn sftp_tool_body(", "impl ShellView {");
        let gate = body
            .find("if !matches!(surface, SftpSurface::Dock) {")
            .expect("the toolbar must be gated to split leaves");
        let toolbar = &body[gate..];
        let toolbar_end = toolbar
            .find("body = body.child(toolbar);")
            .expect("the split-leaf toolbar is appended inside its gate");
        let toolbar = &toolbar[..toolbar_end];
        assert!(toolbar.contains("scope.id(\"sftp-toolbar\")"));
        assert!(toolbar.contains("scope.id(\"sftp-session-status\")"));
        assert!(toolbar.contains("sftp_icon_action_button("));
        assert!(toolbar.contains("scope.id(\"sftp-upload-selected\")"));
        assert!(toolbar.contains("scope.id(\"sftp-download-selected\")"));
        // The dock-only New Folder toolbar button is gone (New Folder stays in
        // the remote file / folder / blank context menus).
        assert!(!toolbar.contains("sftp_op_icon_button("));
        assert!(!toolbar.contains("SftpOp::NewFolder"));
        assert!(!toolbar.contains("sftp_action_button("));
        assert!(!toolbar.contains("sftp_remote_ops"));
        for removed in ["sftp-open-properties", "sftp-open-chmod"] {
            assert!(
                !toolbar.contains(removed),
                "toolbar must not contain {removed}"
            );
        }
        // The old unconditional append is gone: one `sftp-toolbar` only, and it
        // is never appended outside the split-leaf gate.
        assert!(!body.contains("let mut body = body.child(toolbar);"));
        assert_eq!(body.matches("scope.id(\"sftp-toolbar\")").count(), 1);
        assert_eq!(body.matches("body = body.child(toolbar);").count(), 1);

        // The actions that left the dock strip remain in the right-click menus
        // (local row / blank upload, remote row / multi download, New Folder).
        let items = region(
            "pub fn sftp_row_menu_items(",
            "/// Icon-only button for a Phase-16 remote operation",
        );
        for action in [
            "SftpRowMenuAction::Download",
            "SftpRowMenuAction::NewFolder",
            "SftpRowMenuAction::Upload",
        ] {
            assert!(items.contains(action), "context menus must keep {action}");
        }
        // The routine status line is not rendered for the Dock; only real
        // problems keep the footer (`!sftp.listing_error_text... || !available`).
        assert!(body.contains("id(scope.id(\"sftp-footer\"))"));
        assert!(body.contains("if !sftp.listing_error_text.trim().is_empty() || !sftp.available"));

        // Dock drops the row-action strip; only a focused split leaf keeps an
        // icon-only strip (its keys belong to the terminal).
        assert!(body.contains("if allow_remote_ops && !matches!(surface, SftpSurface::Dock)"));
        assert!(body.contains("remote_ops_row(theme, &gates, &scope, cx)"));
        let ops = region("fn remote_ops_row(", "/// Bottom strip shown while");
        assert!(ops.contains("sftp_op_icon_button("));
        assert!(!ops.contains("show_label"));
        assert!(!ops.contains("show_text"));
        assert!(!ops.contains("sftp_action_button("));

        // Rows and blank areas open the menu on right-click.
        let rows = region("fn file_row(", "fn pane_state_block(");
        assert!(rows.contains("MouseButton::Right"));
        assert!(rows.contains("sftp_open_row_menu("));
        // The pointer anchor is the right-click's own window-space position,
        // captured straight from `MouseDownEvent::position` (no transformed
        // local coordinate, no row / panel origin).
        assert!(rows.contains("ev.position.x.as_f32()"));
        assert!(rows.contains("ev.position.y.as_f32()"));
        let panes = region("fn local_pane(", "pub(crate) fn sftp_subdialog_visible(");
        assert!(panes.contains("MouseButton::Right"));
        assert!(panes.contains("sftp_open_blank_menu("));
        assert!(panes.contains("SftpSurface::Dock"));
        assert!(panes.contains("ev.position.x.as_f32()"));
        assert!(panes.contains("ev.position.y.as_f32()"));

        // Menu card: accessibility roles, opacity-only motion (no scale), a
        // deferred + anchored layer, a full-window scrim and the fade ghosts.
        let card = region(
            "fn sftp_row_menu_card(",
            "/// Remote-operations toolbar entries",
        );
        assert!(card.contains("Role::MenuItem"));
        assert!(card.contains("aria_disabled(!enabled)"));
        assert!(card.contains("sftp-row-menu-closing"));
        assert!(!card.contains(".scale("));
        let layer = region("fn sftp_row_menu_layer(", "fn sftp_row_menu_scrim(");
        assert!(layer.contains("crate::view::motion::fade_popup_in("));
        assert!(layer.contains("crate::view::motion::fade_popup_out("));
        assert!(layer.contains("deferred("));
        assert!(layer.contains("anchored()"));
        assert!(layer.contains("sftp_row_menu_origin(menu,"));
        let origin = region("fn sftp_row_menu_origin(", "/// The floating card.");
        assert!(origin.contains("context_menu_origin("));
        assert!(origin.contains("menu.anchor_x"));
        assert!(origin.contains("menu.anchor_y"));
        assert!(origin.contains("menu.viewport_width"));
        assert!(origin.contains("menu.viewport_height"));
        // The card and its clamp share one width constant.
        assert!(card.contains("SFTP_ROW_MENU_WIDTH"));
        let scrim = region("fn sftp_row_menu_scrim(", "fn sftp_row_menu_height(");
        assert!(scrim.contains("sftp-row-menu-scrim"));
        assert!(scrim.contains("close_row_menu()"));
        let actions = region("fn sftp_row_menu_action(", "fn prune_sftp_row_menu(");
        assert!(actions.contains("sftp_menu_action(\"copy\", local_scope)"));
        assert!(actions.contains("sftp_menu_action(host_action, local_scope)"));
        assert!(actions.contains("cx.write_to_clipboard("));
        assert!(actions.contains("handle_sftp_op(SftpOp::Delete"));
        assert!(actions.contains("open_chmod_action()"));
        assert!(actions.contains("open_properties_action()"));
        // The dock never renders a permanent row-action strip.
        assert!(!body.contains("remote_ops_row(theme, &sftp, &gates"));

        // Keyboard: an open menu owns keys; Esc only closes it.
        let key = region(
            "pub(crate) fn handle_sftp_dock_key(",
            "fn sftp_keyboard_step(",
        );
        assert!(key.contains("if self.sftp_panel.row_menu.is_some()"));
        assert!(key.contains("close_row_menu()"));
        assert!(key.contains("return true;"));
        // The menu is pruned when a dialog opens / the target vanishes / the
        // dock loses focus, and the fade ghost has a CLOSE_MS deadline.
        let prune = region("fn prune_sftp_row_menu(", "fn sftp_row_menu_layer(");
        assert!(prune.contains("subdialog_visible()"));
        assert!(prune.contains("local_dialog_visible()"));
        assert!(prune.contains("clear_row_menu_closing()"));
        assert!(prune.contains("close_duration()"));
    }

    #[test]
    fn sftp_tables_track_both_scroll_axes_and_the_collapsed_rail_is_icon_only() {
        let source = include_str!("sftp_panel.rs");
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

        // Both panes track an inner vertical handle on their row list and hand
        // it to the shared two-axis table.
        let panes = region("fn local_pane(", "pub(crate) fn sftp_subdialog_visible(");
        assert_eq!(
            panes
                .matches("panel.list_scroll_handle(&scope.prefix,")
                .count(),
            2,
            "local and remote panes both create their own tracked list handle"
        );
        assert_eq!(
            panes.matches(".track_scroll(&list_scroll_handle)").count(),
            2
        );
        assert_eq!(panes.matches("&list_scroll_handle,").count(), 2);
        assert!(panes.contains("panel.hovered_scrollbar.clone()"));

        let table = region("fn scrolling_table(", "fn local_pane(");
        assert!(table.contains("overflow_x_scroll()"));
        assert!(table.contains(".track_scroll(handle)"));
        assert!(table.contains("SftpScrollAxis::Vertical"));
        assert!(table.contains("SftpScrollAxis::Horizontal"));
        assert_eq!(table.matches("sftp_scrollbar(").count(), 2);
        assert!(table.contains("list_handle"));

        // The overlay painter: a 6 px rounded pill on either axis, current-frame
        // max offset from the tracked handle (so it exists only while that
        // container overflows), capture-phase drag + hover, canvas hitbox-free.
        let bar = region("fn sftp_scrollbar(", "fn scrolling_table(");
        assert!(bar.contains("sftp_scrollbar_track(axis, origin, canvas_size)"));
        assert!(bar.contains("SftpScrollbarHit::new(track, max_offset, offset)"));
        assert!(bar.contains("window.paint_quad("));
        assert!(bar.contains("corner_radii(px(SFTP_SCROLLBAR_RADIUS))"));
        assert!(bar.contains("begin_sftp_scrollbar_drag("));
        assert!(bar.contains("on_sftp_scrollbar_drag_move"));
        assert!(bar.contains("on_sftp_scrollbar_drag_end"));
        assert!(bar.contains("on_sftp_scrollbar_hover"));
        assert!(bar.contains("SftpScrollAxis::Vertical => canvas"));
        assert!(bar.contains("top(px(SFTP_COLUMN_HEADER_HEIGHT))"));
        assert!(bar.contains("bottom(px(SFTP_SCROLLBAR_HEIGHT))"));
        assert!(bar.contains("hover_color"));
        assert_eq!(SFTP_SCROLLBAR_THICKNESS, 6.0);
        assert_eq!(SFTP_SCROLLBAR_HEIGHT, 10.0);
        assert_eq!(SFTP_SCROLLBAR_MIN_THUMB, 28.0);

        // Collapsed local pane: side-by-side gets a slim icon rail with a
        // tooltip + aria label (no wrapped "本地文件" text); stacked gets the
        // chevron plus one non-wrapping label. Either way the whole strip is a
        // single button that expands through toggle_local_collapsed.
        let rail = region(
            "fn collapsed_local_column(",
            "/// Compact 24 px icon button for pane toolbars.",
        );
        assert!(rail.contains("SFTP_COLLAPSED_RAIL_WIDTH"));
        assert!(rail.contains("id(scope.id(\"sftp-local-collapsed\"))"));
        assert!(rail.contains("Role::Button"));
        assert!(rail.contains("aria_label(label.clone())"));
        assert!(rail.contains("aria_description(hint.clone())"));
        assert!(rail.contains("with_tooltip(strip, label, theme)"));
        assert!(rail.contains("toggle_local_collapsed_action()"));
        assert!(rail.contains("chevron-right"));
        assert!(rail.contains("Expand local pane"));
        assert!(rail.contains("Expand the local file pane."));
        assert!(rail.contains("whitespace_nowrap()"));
        assert!(rail.contains("truncate()"));
        assert_eq!(rail.matches("on_mouse_down(").count(), 1);
        assert!(!rail.contains("icon_action_button_with("));
        assert!(!rail.contains("w(px(34.0))"));
        let stacked_branch_end = rail.find("} else {").expect("stacked / rail branches");
        let label_at = rail.find("\"Local files\"").expect("stacked label");
        assert!(
            label_at < stacked_branch_end,
            "the text label belongs only to the wide stacked row"
        );
        assert!(
            !rail[stacked_branch_end..].contains("Local files"),
            "the vertical rail must not draw the old wrapped text label"
        );
    }
}

/// Stage E / E10c: shared single-line [`text_edit`] caret / selection model in
/// the SFTP chmod draft and the local New Folder / Rename prompt value.
#[cfg(test)]
mod text_edit_model_tests {
    use super::*;

    fn open_chmod(mode: &str) -> SftpPanelState {
        let mut panel = SftpPanelState::default();
        panel.sync_chmod(&SftpChmodView {
            visible: true,
            path_text: "/srv/app/a.txt".to_owned(),
            mode_text: mode.to_owned(),
            error_text: String::new(),
        });
        panel
    }

    fn prompt_value(panel: &SftpPanelState) -> String {
        match &panel.local_dialog {
            SftpLocalDialog::Prompt { value, .. } => value.clone(),
            other => panic!("expected prompt, got {other:?}"),
        }
    }

    #[test]
    fn chmod_caret_edits_at_caret_replaces_selection_and_keeps_the_three_digit_cap() {
        let mut panel = open_chmod("644");
        assert_eq!(panel.chmod_draft, "644");
        assert_eq!(panel.chmod_caret, Caret::at(3), "seeded caret at the end");
        // Ctrl+A then paste/type replaces the whole selection.
        assert!(panel.select_all_chmod());
        assert_eq!(panel.copy_chmod_selection().as_deref(), Some("644"));
        assert!(panel.append_chmod_text("75"));
        assert_eq!(panel.chmod_draft, "75");
        assert_eq!(panel.chmod_caret, Caret::at(2));
        assert!(panel.append_chmod_text("5"));
        assert_eq!(panel.chmod_draft, "755");
        assert_eq!(panel.chmod_caret, Caret::at(3));
        assert!(
            !panel.append_chmod_text("1"),
            "full draft rejects more digits"
        );
        // Home, Shift+Right selects "7"; Ctrl+C copies it, Ctrl+X cuts it and
        // the shortened draft is the one later dispatched.
        assert!(panel.move_chmod_caret(Motion::Home, false));
        assert!(panel.move_chmod_caret(Motion::Right, true));
        assert_eq!(panel.copy_chmod_selection().as_deref(), Some("7"));
        let cut = panel.cut_chmod_selection().expect("cut chmod selection");
        assert_eq!(cut, "7");
        assert_eq!(panel.chmod_draft, "55");
        assert_eq!(panel.chmod_caret, Caret::at(0));
        // Insert at the caret in the middle: "5" + "7" + "5" = "575".
        assert!(panel.move_chmod_caret(Motion::Right, false));
        assert_eq!(panel.chmod_caret, Caret::at(1));
        assert!(panel.append_chmod_text("7"));
        assert_eq!(panel.chmod_draft, "575");
        assert_eq!(panel.chmod_caret, Caret::at(2));
        // Home + Delete removes the first digit; Delete at the end is a no-op.
        assert!(panel.move_chmod_caret(Motion::Home, false));
        assert!(panel.delete_chmod_text());
        assert_eq!(panel.chmod_draft, "75");
        assert_eq!(panel.chmod_caret, Caret::at(0));
        assert!(panel.move_chmod_caret(Motion::End, false));
        assert!(!panel.delete_chmod_text());
        // Non-octal text is filtered; Backspace at the start is a no-op.
        assert!(!panel.append_chmod_text("89abc"));
        assert!(panel.move_chmod_caret(Motion::Home, false));
        assert!(!panel.backspace_chmod_text());
        // Chmod errors clear on an edit and the Host echo never moves the caret.
        panel.chmod_error = Some("stale".to_owned());
        assert!(panel.append_chmod_text("1"));
        assert!(panel.chmod_error.is_none());
        assert_eq!(panel.chmod_draft, "175");
        assert_eq!(panel.chmod_caret, Caret::at(1));
        let echo = SftpChmodView {
            visible: true,
            path_text: "/srv/app/a.txt".to_owned(),
            mode_text: "175".to_owned(),
            error_text: String::new(),
        };
        panel.sync_chmod(&echo);
        assert_eq!(panel.chmod_draft, "175");
        assert_eq!(panel.chmod_caret, Caret::at(1));
    }

    #[test]
    fn prompt_caret_inserts_at_caret_replaces_selection_and_caps_length() {
        let mut panel = SftpPanelState::default();
        panel.open_new_folder_prompt();
        assert_eq!(panel.prompt_caret(), Caret::at(0));
        // A multi-character IME commit inserts whole at the caret.
        assert!(panel.prompt_append_text("新目录"));
        assert_eq!(prompt_value(&panel), "新目录");
        assert_eq!(panel.prompt_caret(), Caret::at(3));
        assert!(panel.prompt_move_caret(Motion::Home, false));
        assert!(panel.prompt_append_text("我的"));
        assert_eq!(prompt_value(&panel), "我的新目录");
        assert_eq!(panel.prompt_caret(), Caret::at(2));
        // Shift+End extends from the anchor (2) over "新目录"; Ctrl+C copies
        // it and Ctrl+X cuts it, leaving "我的".
        assert!(panel.prompt_move_caret(Motion::End, true));
        assert_eq!(panel.prompt_copy_selection().as_deref(), Some("新目录"));
        let cut = panel.prompt_cut_selection().expect("cut prompt selection");
        assert_eq!(cut, "新目录");
        assert_eq!(prompt_value(&panel), "我的");
        assert_eq!(panel.prompt_caret(), Caret::at(2));
        assert!(panel.prompt_append_text("X"));
        assert_eq!(prompt_value(&panel), "我的X");
        // Control characters are still filtered at the caret.
        assert!(!panel.prompt_append_text("\r\n\t\u{0}"));
        assert_eq!(prompt_value(&panel), "我的X");
        // Ctrl+A + Delete removes the whole selection in one edit.
        assert!(panel.prompt_select_all());
        assert_eq!(panel.prompt_copy_selection().as_deref(), Some("我的X"));
        assert!(panel.prompt_delete_text());
        assert_eq!(prompt_value(&panel), "");
        assert_eq!(panel.prompt_caret(), Caret::at(0));
        assert!(!panel.prompt_backspace());
        // Length cap counts the replaced selection as freed capacity.
        assert!(panel.prompt_append_text(&"a".repeat(300)));
        assert_eq!(prompt_value(&panel).chars().count(), SFTP_PROMPT_MAX_CHARS);
        assert!(!panel.prompt_append_text("b"));
        assert!(panel.prompt_move_caret(Motion::Home, false));
        assert!(panel.prompt_delete_text());
        assert_eq!(
            prompt_value(&panel).chars().count(),
            SFTP_PROMPT_MAX_CHARS - 1
        );
        assert!(panel.prompt_append_text("b"));
        assert_eq!(prompt_value(&panel).chars().count(), SFTP_PROMPT_MAX_CHARS);
        assert!(prompt_value(&panel).starts_with('b'));
        // Rename opens with an empty value and the caret at the start.
        panel.open_rename_prompt("old.txt", "/upload/old.txt");
        assert_eq!(prompt_value(&panel), "");
        assert_eq!(panel.prompt_caret(), Caret::at(0));
        assert!(panel.prompt_append_text("new.txt"));
        assert_eq!(prompt_value(&panel), "new.txt");
        assert_eq!(panel.prompt_caret(), Caret::at(7));
        // Closing clears the prompt caret; edits are inert on other dialogs.
        panel.close_local_dialog();
        assert_eq!(panel.prompt_caret(), Caret::at(0));
        panel.open_delete_confirm(&SftpView::default());
        assert!(!panel.prompt_append_text("x"));
        assert!(!panel.prompt_delete_text());
        assert!(!panel.prompt_move_caret(Motion::Left, false));
        assert!(panel.prompt_copy_selection().is_none());
        assert!(panel.prompt_cut_selection().is_none());
    }

    #[test]
    fn leaf_pane_projection_maps_real_rows_state_and_errors_without_inventing_data() {
        let mut pane = SftpPaneProjection {
            path_text: "/home/demo".to_owned(),
            connected: true,
            rows: vec![
                FileRowData {
                    name: "..".into(),
                    is_dir: true,
                    is_parent: true,
                    ..FileRowData::default()
                },
                FileRowData {
                    name: "welcome.txt".into(),
                    path_text: "/home/demo/welcome.txt".into(),
                    size_text: "12 B".into(),
                    ..FileRowData::default()
                },
            ],
            crumbs: vec![FileCrumbData {
                label: "home".into(),
                path: "/home".into(),
            }],
            selected_index: 1,
            item_count: 1,
            dir_count: 0,
            selected_count: 1,
            sort_column_text: "name".to_owned(),
            sort_ascending: true,
            ..SftpPaneProjection::default()
        };
        pane.local_path_text = "C:\\work".to_owned();
        pane.local_rows = vec![FileRowData {
            name: "notes.txt".to_owned(),
            selected: true,
            ..FileRowData::default()
        }];
        pane.local_selected_count = 1;
        pane.local_item_count = 1;
        pane.local_collapsed = false;

        let view = SftpView::from_leaf_pane(&pane);
        assert!(view.available);
        assert_eq!(view.path_text, "/home/demo");
        assert_eq!(view.rows.len(), 2);
        assert_eq!(view.rows[1].name, "welcome.txt");
        assert_eq!(view.selected_name_text, "welcome.txt");
        assert_eq!(view.selected_path_text, "/home/demo/welcome.txt");
        assert!(view.selection_single_file);
        assert_eq!(view.local.path_text, "C:\\work");
        assert_eq!(view.local.selected_count, 1);
        assert!(!view.local.collapsed);
        assert_eq!(remote_pane_state(&view), RemotePaneState::Rows);

        // Selecting a folder is not a single-file selection.
        let mut dir_selected = pane.clone();
        dir_selected.rows[1].is_dir = true;
        assert!(!SftpView::from_leaf_pane(&dir_selected).selection_single_file);

        // Missing parked state (Host default): honest notice, no fabricated rows.
        let empty = SftpView::from_leaf_pane(&SftpPaneProjection::default());
        assert!(empty.rows.is_empty());
        assert!(empty.local.rows.is_empty());
        assert!(!empty.available);
        assert!(matches!(
            remote_pane_state(&empty),
            RemotePaneState::Notice(_)
        ));

        // Per-leaf error text is the real error state, not an empty directory.
        let errored = SftpView::from_leaf_pane(&SftpPaneProjection {
            error_text: "permission denied".to_owned(),
            ..SftpPaneProjection::default()
        });
        assert!(matches!(
            remote_pane_state(&errored),
            RemotePaneState::Error(_)
        ));

        // Connected empty directory keeps the Host empty sentence.
        let empty_dir = SftpView::from_leaf_pane(&SftpPaneProjection {
            connected: true,
            empty_text: "This directory is empty.".to_owned(),
            ..SftpPaneProjection::default()
        });
        match remote_pane_state(&empty_dir) {
            RemotePaneState::Empty(text) => assert!(!text.is_empty()),
            other => panic!("expected empty state, got {other:?}"),
        }
    }

    // -----------------------------------------------------------------------
    // Stage F / task-10: SFTP dialog Tab chains + Cancel-default destructive
    // confirmations
    // -----------------------------------------------------------------------

    #[test]
    fn sftp_dialog_tab_chains_cover_buttons_and_keep_cancel_defaults() {
        use SftpChmodFocus as Chmod;
        use SftpConflictFocus as Conflict;
        use SftpDeleteFocus as DeleteFocus;
        use SftpPromptFocus as Prompt;
        // chmod: field → Cancel → Apply (skipped while Apply is disabled).
        assert_eq!(SftpChmodFocus::default(), Chmod::Field);
        assert_eq!(
            sftp_chmod_focus_step(Chmod::Field, true, false),
            Chmod::Cancel
        );
        assert_eq!(
            sftp_chmod_focus_step(Chmod::Cancel, true, false),
            Chmod::Field
        );
        assert_eq!(
            sftp_chmod_focus_step(Chmod::Field, true, true),
            Chmod::Cancel
        );
        assert_eq!(
            sftp_chmod_focus_step(Chmod::Cancel, true, true),
            Chmod::Apply
        );
        assert_eq!(
            sftp_chmod_focus_step(Chmod::Apply, true, true),
            Chmod::Field
        );
        assert_eq!(
            sftp_chmod_focus_step(Chmod::Field, false, true),
            Chmod::Apply
        );
        assert_eq!(
            sftp_chmod_focus_step(Chmod::Apply, false, true),
            Chmod::Cancel
        );

        // conflict: default Cancel; Tab reaches Skip → Rename → Overwrite.
        assert_eq!(SftpConflictFocus::default(), Conflict::Cancel);
        assert_eq!(
            sftp_conflict_activation(Conflict::Cancel),
            SftpConflictActivation::Dismiss
        );
        assert_eq!(
            sftp_conflict_activation(Conflict::Skip),
            SftpConflictActivation::Skip
        );
        assert_eq!(
            sftp_conflict_activation(Conflict::Rename),
            SftpConflictActivation::Rename
        );
        assert_eq!(
            sftp_conflict_activation(Conflict::Overwrite),
            SftpConflictActivation::Overwrite
        );
        assert_eq!(
            sftp_conflict_focus_step(Conflict::Cancel, true),
            Conflict::Skip
        );
        assert_eq!(
            sftp_conflict_focus_step(Conflict::Skip, true),
            Conflict::Rename
        );
        assert_eq!(
            sftp_conflict_focus_step(Conflict::Rename, true),
            Conflict::Overwrite
        );
        assert_eq!(
            sftp_conflict_focus_step(Conflict::Overwrite, true),
            Conflict::Cancel
        );
        assert_eq!(
            sftp_conflict_focus_step(Conflict::Cancel, false),
            Conflict::Overwrite
        );
        // The default Enter / Space only dismisses; it never overwrites.
        assert_ne!(
            sftp_conflict_activation(SftpConflictFocus::default()),
            SftpConflictActivation::Overwrite
        );

        // prompt: field → Cancel → primary → field.
        assert_eq!(SftpPromptFocus::default(), Prompt::Field);
        assert_eq!(sftp_prompt_focus_step(Prompt::Field, true), Prompt::Cancel);
        assert_eq!(
            sftp_prompt_focus_step(Prompt::Cancel, true),
            Prompt::Primary
        );
        assert_eq!(sftp_prompt_focus_step(Prompt::Primary, true), Prompt::Field);
        assert_eq!(
            sftp_prompt_focus_step(Prompt::Field, false),
            Prompt::Primary
        );
        assert_eq!(
            sftp_prompt_activation(Prompt::Field),
            SftpPromptActivation::Submit
        );
        assert_eq!(
            sftp_prompt_activation(Prompt::Primary),
            SftpPromptActivation::Submit
        );
        assert_eq!(
            sftp_prompt_activation(Prompt::Cancel),
            SftpPromptActivation::Cancel
        );

        // delete confirm: Cancel default; Tab toggles to Delete.
        assert_eq!(SftpDeleteFocus::default(), DeleteFocus::Cancel);
        assert_eq!(SftpDeleteFocus::Cancel.other(), DeleteFocus::Delete);
        assert_eq!(SftpDeleteFocus::Delete.other(), DeleteFocus::Cancel);
        assert_eq!(
            sftp_delete_activation(DeleteFocus::Cancel),
            SftpDeleteActivation::Cancel
        );
        assert_eq!(
            sftp_delete_activation(DeleteFocus::Delete),
            SftpDeleteActivation::Delete
        );
    }

    #[test]
    fn a_newly_opened_sftp_dialog_resets_to_its_safe_default_and_reprojection_keeps_focus() {
        let mut panel = SftpPanelState::default();
        let mut view = SftpView::default();
        view.conflict.visible = true;
        panel.conflict_focus = SftpConflictFocus::Overwrite;
        panel.sync_dialog_focus(&view);
        assert_eq!(panel.conflict_focus, SftpConflictFocus::Cancel);
        panel.conflict_focus = SftpConflictFocus::Skip;
        panel.sync_dialog_focus(&view);
        assert_eq!(panel.conflict_focus, SftpConflictFocus::Skip);
        view.conflict.visible = false;
        panel.sync_dialog_focus(&view);
        view.conflict.visible = true;
        panel.sync_dialog_focus(&view);
        assert_eq!(panel.conflict_focus, SftpConflictFocus::Cancel);

        // chmod: opening seeds Field; reprojection keeps Tab's button focus.
        let chmod = SftpChmodView {
            visible: true,
            mode_text: "755".to_owned(),
            ..SftpChmodView::default()
        };
        panel.sync_chmod(&chmod);
        assert_eq!(panel.chmod_focus, SftpChmodFocus::Field);
        panel.chmod_focus = SftpChmodFocus::Apply;
        panel.sync_chmod(&chmod);
        assert_eq!(panel.chmod_focus, SftpChmodFocus::Apply);
        panel.sync_chmod(&SftpChmodView::default());
        assert_eq!(panel.chmod_focus, SftpChmodFocus::Field);

        // local prompt / delete confirm reset when opened or closed.
        panel.prompt_focus = SftpPromptFocus::Primary;
        panel.close_local_dialog();
        assert_eq!(panel.prompt_focus, SftpPromptFocus::Field);
        panel.open_new_folder_prompt();
        assert_eq!(panel.prompt_focus, SftpPromptFocus::Field);
        panel.prompt_focus = SftpPromptFocus::Cancel;
        panel.open_rename_prompt("a", "/a");
        assert_eq!(panel.prompt_focus, SftpPromptFocus::Field);
        panel.delete_focus = SftpDeleteFocus::Delete;
        panel.open_delete_confirm(&SftpView::default());
        assert_eq!(panel.delete_focus, SftpDeleteFocus::Cancel);
        panel.delete_focus = SftpDeleteFocus::Delete;
        panel.close_local_dialog();
        assert_eq!(panel.delete_focus, SftpDeleteFocus::Cancel);
    }
}

/// Inline remote rename / new-folder placeholder: pure validation, draft
/// commit decisions, Host-answer resolution and stale-edit cleanup.
#[cfg(test)]
mod sftp_inline_edit_tests {
    use super::*;

    fn row(name: &str, path: &str, is_dir: bool) -> FileRowData {
        FileRowData {
            name: name.to_owned(),
            path_text: path.to_owned(),
            kind_text: if is_dir { "dir" } else { "file" }.to_owned(),
            is_dir,
            ..FileRowData::default()
        }
    }

    fn sftp_at(dir: &str, rows: Vec<FileRowData>) -> SftpView {
        SftpView {
            available: true,
            path_text: dir.to_owned(),
            rows,
            ..SftpView::default()
        }
    }

    #[test]
    fn sftp_inline_name_validation_and_host_error_copy() {
        i18n::set_active_language(crate::view::language::Language::ZhCn);
        assert_eq!(
            validate_sftp_inline_name("  folder  "),
            Ok("folder".to_owned())
        );
        assert_eq!(
            validate_sftp_inline_name("工作 目录"),
            Ok("工作 目录".to_owned())
        );
        // POSIX remote names may contain a backslash; only `/` is a separator.
        assert_eq!(validate_sftp_inline_name("a\\b"), Ok("a\\b".to_owned()));
        assert_eq!(
            validate_sftp_inline_name(""),
            Err(SftpInlineNameProblem::Empty)
        );
        assert_eq!(
            validate_sftp_inline_name(" \t "),
            Err(SftpInlineNameProblem::Empty)
        );
        assert_eq!(
            validate_sftp_inline_name("."),
            Err(SftpInlineNameProblem::Reserved)
        );
        assert_eq!(
            validate_sftp_inline_name(".."),
            Err(SftpInlineNameProblem::Reserved)
        );
        assert_eq!(
            validate_sftp_inline_name("a/b"),
            Err(SftpInlineNameProblem::Slash)
        );
        assert_eq!(
            validate_sftp_inline_name("/abs"),
            Err(SftpInlineNameProblem::Slash)
        );
        assert_eq!(
            validate_sftp_inline_name("a\nb"),
            Err(SftpInlineNameProblem::Control)
        );
        assert_eq!(
            validate_sftp_inline_name("a\u{7}b"),
            Err(SftpInlineNameProblem::Control)
        );
        assert_eq!(
            validate_sftp_inline_name("a/b").unwrap_err().message(),
            "名称不能包含 `/`。"
        );
        assert_eq!(
            validate_sftp_inline_name("").unwrap_err().message(),
            "名称不能为空。"
        );

        assert_eq!(
            sftp_inline_host_error("a folder named `Work` already exists"),
            "该名称已被使用。"
        );
        assert_eq!(sftp_inline_host_error("Permission denied"), "没有权限。");
        assert_eq!(
            sftp_inline_host_error("No such file or directory"),
            "该项目已不存在。"
        );
        assert_eq!(sftp_inline_host_error("   "), "SFTP 操作失败，请重试。");
        let raw = sftp_inline_host_error("SSH_FX_FAILURE: disk quota exceeded");
        assert!(raw.starts_with("SFTP 操作失败："));
        assert!(raw.contains("disk quota exceeded"));
        i18n::set_active_language(crate::view::language::Language::EnUs);
        assert_eq!(
            validate_sftp_inline_name("a/b").unwrap_err().message(),
            "Name cannot contain `/`."
        );
        assert_eq!(
            sftp_inline_host_error("file exists"),
            "That name is already in use."
        );
        i18n::set_active_language(crate::view::language::Language::ZhCn);
    }

    #[test]
    fn sftp_inline_remote_path_helpers() {
        assert_eq!(remote_join("/", "x"), "/x");
        assert_eq!(remote_join("/a/b/", "x"), "/a/b/x");
        assert_eq!(remote_join("", "x"), "/x");
        assert_eq!(remote_parent("/a/b"), "/a");
        assert_eq!(remote_parent("/x"), "/");
        assert_eq!(remote_parent("x"), "");
    }

    #[test]
    fn sftp_inline_drafts_validate_live_and_commit_to_existing_host_actions() {
        let mut rename = SftpInlineEdit::start_rename("old.txt", "/upload/old.txt", "/upload");
        assert_eq!(rename.text, "old.txt");
        // The whole current name is selected so typing replaces it.
        assert_eq!(rename.caret, Caret { pos: 7, anchor: 0 });
        assert!(rename.error.is_none());
        // Unchanged name closes without a Host call.
        assert_eq!(rename.decide_commit(), SftpInlineCommit::Unchanged);

        // Invalid input turns red immediately on revalidate and blocks commit.
        rename.text = "bad/name".to_owned();
        rename.caret = Caret::end_of(&rename.text);
        rename.revalidate();
        assert_eq!(rename.error.as_deref(), Some("名称不能包含 `/`。"));
        assert!(matches!(
            rename.decide_commit(),
            SftpInlineCommit::Invalid(_)
        ));
        assert!(rename.error.is_some());

        rename.text = "  new.txt  ".to_owned();
        rename.caret = Caret::end_of(&rename.text);
        rename.revalidate();
        assert!(rename.error.is_none());
        assert_eq!(
            rename.decide_commit(),
            SftpInlineCommit::Submit {
                kind: SftpInlineKind::Rename,
                name: "new.txt".to_owned(),
                target_path: "/upload/old.txt".to_owned(),
                remote_dir: "/upload".to_owned(),
            }
        );

        // A new-folder placeholder always submits its (valid) name, even when
        // it is the default placeholder text.
        let mut new_folder = SftpInlineEdit::start_new_folder("New Folder", "/upload");
        assert_eq!(
            new_folder.decide_commit(),
            SftpInlineCommit::Submit {
                kind: SftpInlineKind::NewFolder,
                name: "New Folder".to_owned(),
                target_path: String::new(),
                remote_dir: "/upload".to_owned(),
            }
        );
        new_folder.text = "   ".to_owned();
        assert!(matches!(
            new_folder.decide_commit(),
            SftpInlineCommit::Invalid(_)
        ));
        assert!(new_folder.error.is_some());

        // The Host action shapes stay the existing four-argument calls.
        assert_eq!(
            create_directory_action("/local", "/upload", "New Folder"),
            ShellAction::HostUiCall {
                method: "create_sftp_directory",
                args: vec![
                    HostArg::Str("/local".to_owned()),
                    HostArg::Str("/upload".to_owned()),
                    HostArg::Str("New Folder".to_owned()),
                    HostArg::Str(String::new()),
                ],
            }
        );
        assert_eq!(
            rename_selected_action("/local", "/upload/old.txt", "new.txt"),
            ShellAction::HostUiCall {
                method: "rename_sftp_path",
                args: vec![
                    HostArg::Str("/local".to_owned()),
                    HostArg::Str("/upload/old.txt".to_owned()),
                    HostArg::Str("new.txt".to_owned()),
                    HostArg::Str(String::new()),
                ],
            }
        );
    }

    #[test]
    fn sftp_inline_rename_target_requires_exactly_one_selected_remote_row() {
        let mut sftp = sftp_at("/upload", vec![row("old.txt", "/upload/old.txt", false)]);
        sftp.selected_count = 0;
        assert_eq!(sftp_inline_rename_target(&sftp), None);
        sftp.selected_count = 2;
        assert_eq!(sftp_inline_rename_target(&sftp), None);
        sftp.selected_count = 1;
        sftp.selected_path_text = "/upload/old.txt".to_owned();
        sftp.selected_name_text = "old.txt".to_owned();
        assert_eq!(
            sftp_inline_rename_target(&sftp),
            Some(("old.txt".to_owned(), "/upload/old.txt".to_owned()))
        );
        // A blank projected name falls back to the row's own name / path tail.
        sftp.selected_name_text.clear();
        assert_eq!(
            sftp_inline_rename_target(&sftp),
            Some(("old.txt".to_owned(), "/upload/old.txt".to_owned()))
        );
        sftp.rows.clear();
        assert_eq!(
            sftp_inline_rename_target(&sftp),
            Some(("old.txt".to_owned(), "/upload/old.txt".to_owned()))
        );
        sftp.selected_path_text.clear();
        assert_eq!(sftp_inline_rename_target(&sftp), None);
    }

    #[test]
    fn sftp_inline_waits_for_host_answer_and_keeps_draft_on_rejection_or_timeout() {
        let start = Instant::now();
        let sftp = sftp_at("/upload", vec![row("old.txt", "/upload/old.txt", false)]);
        let mut edit = SftpInlineEdit::start_rename("old.txt", "/upload/old.txt", "/upload");
        edit.text = "new.txt".to_owned();
        edit.caret = Caret::end_of(&edit.text);
        assert!(matches!(
            edit.decide_commit(),
            SftpInlineCommit::Submit { .. }
        ));
        edit.begin_host_commit("Idle", start);
        assert!(edit.pending);
        assert_eq!(
            edit.resolve_host_answer("Idle", &sftp, start + Duration::from_millis(20)),
            SftpInlineAnswer::Pending
        );
        // Host success sentence → close.
        assert_eq!(
            edit.resolve_host_answer(
                "Renamed `/upload/old.txt` to `/upload/new.txt` through SFTP.",
                &sftp,
                start + Duration::from_millis(30)
            ),
            SftpInlineAnswer::Done
        );
        assert!(!edit.pending);
        assert!(edit.error.is_none());

        // Listing-confirmed success (status text was overwritten): old row gone,
        // new row present in the same directory.
        let mut confirmed = SftpInlineEdit::start_rename("old.txt", "/upload/old.txt", "/upload");
        confirmed.text = "new.txt".to_owned();
        confirmed.begin_host_commit("Idle", start);
        let listed = sftp_at("/upload", vec![row("new.txt", "/upload/new.txt", false)]);
        assert_eq!(
            confirmed.resolve_host_answer("Idle", &listed, start + Duration::from_millis(30)),
            SftpInlineAnswer::Done
        );

        // New folder: the Host listing shows the created directory.
        let mut new_folder = SftpInlineEdit::start_new_folder("docs", "/upload");
        new_folder.begin_host_commit("Idle", start);
        let listed = sftp_at("/upload", vec![row("docs", "/upload/docs", true)]);
        assert_eq!(
            new_folder.resolve_host_answer("Idle", &listed, start + Duration::from_millis(30)),
            SftpInlineAnswer::Done
        );
        // Without it the draft stays pending (no optimistic success).
        let mut waiting = SftpInlineEdit::start_new_folder("docs", "/upload");
        waiting.begin_host_commit("Idle", start);
        assert_eq!(
            waiting.resolve_host_answer("Idle", &sftp, start + Duration::from_millis(30)),
            SftpInlineAnswer::Pending
        );

        // Host rejection (worker error prefix) keeps the draft + error.
        let mut rejected = SftpInlineEdit::start_rename("old.txt", "/upload/old.txt", "/upload");
        rejected.text = "new.txt".to_owned();
        rejected.begin_host_commit("Idle", start);
        let answer = rejected.resolve_host_answer(
            "rename_sftp_path: Permission denied",
            &sftp,
            start + Duration::from_millis(30),
        );
        assert_eq!(answer, SftpInlineAnswer::Rejected("没有权限。".to_owned()));
        assert!(!rejected.pending);
        assert_eq!(rejected.error.as_deref(), Some("没有权限。"));
        assert_eq!(rejected.text, "new.txt");
        assert!(matches!(
            rejected.decide_commit(),
            SftpInlineCommit::Submit { .. }
        ));

        // A repeated identical rejection is still observed on retry (the
        // baseline never equals an error sentence).
        rejected.begin_host_commit("rename_sftp_path: Permission denied", start);
        let answer = rejected.resolve_host_answer(
            "rename_sftp_path: Permission denied",
            &sftp,
            start + Duration::from_millis(30),
        );
        assert!(matches!(answer, SftpInlineAnswer::Rejected(_)));

        // No answer at all: timeout releases the wait with an honest error.
        let mut timed_out = SftpInlineEdit::start_rename("old.txt", "/upload/old.txt", "/upload");
        timed_out.text = "new.txt".to_owned();
        timed_out.begin_host_commit("Idle", start);
        let late = start + SFTP_PENDING_TIMEOUT + Duration::from_millis(1);
        let answer = timed_out.resolve_host_answer("Idle", &sftp, late);
        assert!(matches!(answer, SftpInlineAnswer::Rejected(_)));
        assert!(!timed_out.pending);
        assert_eq!(
            timed_out.error.as_deref(),
            Some(sftp_tr("SFTP operation timed out. Try again."))
        );
    }

    #[test]
    fn sftp_inline_sync_cancels_stale_edits_and_refocuses_after_rejection() {
        let now = Instant::now();
        let sftp = sftp_at("/upload", vec![row("old.txt", "/upload/old.txt", false)]);
        let mut panel = SftpPanelState::default();

        // A non-pending rename whose row vanished (refresh / navigation) ends.
        panel.inline_edit = Some(SftpInlineEdit::start_rename(
            "old.txt",
            "/upload/old.txt",
            "/upload",
        ));
        let gone = sftp_at(
            "/upload",
            vec![row("other.txt", "/upload/other.txt", false)],
        );
        panel.sync_inline_edit_at(&gone, "Idle", now);
        assert!(panel.inline_edit.is_none());

        // A new-folder placeholder ends when the current directory changes.
        panel.inline_edit = Some(SftpInlineEdit::start_new_folder("New Folder", "/upload"));
        let elsewhere = sftp_at("/other", vec![row("old.txt", "/other/old.txt", false)]);
        panel.sync_inline_edit_at(&elsewhere, "Idle", now);
        assert!(panel.inline_edit.is_none());

        // Pending + Host rejection: the draft stays (with the error) and the
        // dock asks for keyboard ownership again on the next render.
        panel.inline_edit = Some(SftpInlineEdit::start_rename(
            "old.txt",
            "/upload/old.txt",
            "/upload",
        ));
        if let Some(edit) = panel.inline_edit.as_mut() {
            edit.text = "new.txt".to_owned();
            edit.begin_host_commit("Idle", now);
        }
        panel.sync_inline_edit_at(&sftp, "rename_sftp_path: Permission denied", now);
        let edit = panel
            .inline_edit
            .as_ref()
            .expect("rejected edit stays open");
        assert_eq!(edit.error.as_deref(), Some("没有权限。"));
        assert!(!edit.pending);
        assert!(panel.inline_edit_refocus);

        // Pending + Host success: the editor closes.
        panel.inline_edit = Some(SftpInlineEdit::start_new_folder("New Folder", "/upload"));
        if let Some(edit) = panel.inline_edit.as_mut() {
            edit.begin_host_commit("Idle", now);
        }
        panel.sync_inline_edit_at(
            &sftp,
            "Created remote directory `/upload/New Folder` through SFTP.",
            now,
        );
        assert!(panel.inline_edit.is_none());

        // Disconnected / Host sub-dialog / delete confirmation all end it.
        panel.inline_edit = Some(SftpInlineEdit::start_new_folder("New Folder", "/upload"));
        let mut offline = sftp.clone();
        offline.available = false;
        panel.sync_inline_edit_at(&offline, "Idle", now);
        assert!(panel.inline_edit.is_none());
        panel.inline_edit = Some(SftpInlineEdit::start_new_folder("New Folder", "/upload"));
        panel.open_delete_confirm(&sftp);
        assert!(panel.inline_edit.is_none());

        // The text-field context menu reads the inline draft's capabilities.
        panel.inline_edit = Some(SftpInlineEdit::start_rename(
            "old.txt",
            "/upload/old.txt",
            "/upload",
        ));
        let caps = panel.text_menu_caps_prompt();
        assert!(caps.has_selection && caps.has_text && caps.editable && !caps.masked);
    }
}

#[cfg(test)]
mod i18n_audit_tests {
    use super::*;
    use crate::view::i18n::set_active_language;
    use crate::view::language::Language;

    #[test]
    fn sftp_property_kind_localizes_host_words() {
        set_active_language(Language::ZhCn);
        assert_eq!(sftp_kind_display("Directory"), "目录");
        assert_eq!(sftp_kind_display("File"), "文件");
        assert_eq!(sftp_kind_display("Symlink"), "符号链接");
        assert_eq!(sftp_kind_display("Other"), "其他");
        // Unknown / test ids stay verbatim.
        assert_eq!(sftp_kind_display("file"), "file");

        set_active_language(Language::EnUs);
        assert_eq!(sftp_kind_display("Directory"), "Directory");
        assert_eq!(sftp_kind_display("File"), "File");
        assert_eq!(sftp_kind_display("Symlink"), "Symlink");
        set_active_language(Language::ZhCn);
    }
}

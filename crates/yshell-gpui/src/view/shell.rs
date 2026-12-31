//! `ShellView`: the GPUI entity that renders a [`ShellState`] and emits
//! [`ShellAction`] intents. All Host state stays in `yshell-gpui-host`; the
//! view never opens a socket and never patches Host state itself.
//!
//! ## Look and layout
//!
//! The look follows the vendored GPUI 0.3.0 official examples
//! (`crates/yshell-gpui/vendor/gpui/examples/{a11y,focus_visible,popover,
//! list_example,data_table}.rs`): plain `div()`s, flat neutral surfaces, one
//! hairline border, one restrained blue accent and `.hover(...)` surface
//! shifts. GPUI ships no widget library or `Theme`, so this is an adaptation
//! of the examples' idiom (see `view/theme.rs`), not an official design
//! system. The old WinUI 3 / Fluent chrome from `docs/prototypes/_theme.css`
//! is intentionally not reproduced; functional scope and interaction intent
//! still come from the product status + prototypes.
//!
//! The MVP keeps GPUI's default **native OS titlebar** (like the official
//! examples): there is no self-drawn caption/drag strip. The in-window content
//! starts with the tab strip, whose right side carries the compact dock/focus
//! switches.
//!
//! ## Real data only
//!
//! Tabs, saved-session rows, Quick Connect rows/errors/input, status text and
//! terminal dimensions are Host projection data. When the Host has not
//! reported something (no session tree yet, no tunnels yet, no focused
//! terminal grid), the corresponding area shows an explicit empty/waiting
//! state — never sample rows, fake hosts or a placeholder `80x24`.
//!
//! ## Terminal frame
//!
//! A Host terminal snapshot is painted 1:1 at its natural logical size
//! (top-left), leaving the rest of the workspace in the terminal painter's
//! surface background (or `theme.terminal_bg` when it reports none). The
//! bitmap is never stretched to the whole workspace. Terminal colours come
//! from the Host renderer; the app theme only colours shell chrome.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    div, img, point, prelude::*, px, relative, rgba, size, AnimationExt, AnyElement, AnyView, App,
    Bounds, ClipboardItem, Context, CursorStyle, DispatchPhase, Div, ElementInputHandler,
    EntityInputHandler, EventEmitter, FocusHandle, Focusable, KeyDownEvent, ModifiersChangedEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ObjectFit, Render, RenderImage,
    Role, ScrollEvent, SharedString, Stateful, Subscription, Task, Toggled, UTF16Selection, Window,
    WindowAppearance,
};

use super::accessibility;
use super::auth_dialogs::AuthDialogsState;
use super::dataflow;
use super::dialog_style;
use super::dock_resize::{
    DockResizeSide, ResizeHandleKey, SplitResizeDrag, SplitResizeGeometry, SplitResizeSide,
    DOCK_HANDLE_THICKNESS, HANDLE_FADE_MS, RESIZE_HANDLE_LINE_THICKNESS, SPLIT_HANDLE_THICKNESS,
};
use super::find_dialog::FindDialogState;
use super::folder_editor::FolderEditorState;
use super::host_keys_dialog::KnownHostsState;
use super::i18n;
use super::icons;
use super::logging_dialog::LoggingDialogState;
use super::mcp_control;
use super::menu::{
    build_encoding_menu, build_panel_context_menu, build_quick_connect_choice_menu,
    build_sessions_context_menu, build_tab_context_menu, build_terminal_context_menu_with_link,
    build_top_menu, cycle_tab_action, quick_connect_option_label, MenuItem, SessionMenuTarget,
    TopMenu,
};
use super::motion;
use super::private_keys_dialog::PrivateKeysState;
use super::proxies_dialog::ProxiesState;
use super::session_editor::SessionEditorState;
use super::session_tree;
use super::sessions_manager::SessionsManagerState;
use super::settings_dialog::SettingsDialogState;
use super::sftp_panel::SftpPanelState;
use super::shortcuts::{KeyChord, ShortcutScope};
use super::shortcuts_window::ShortcutsWindowState;
use super::split_workspace::{self, SplitArea, SplitDragState, SplitHandle, SplitLeaf};
use super::state::{
    metrics, CloseTabsConfirmState, ConnectionToolbarAction, DockPanel, DockSlot, HostArg,
    QuickConnectField, QuickConnectFocus, ShellAction, ShellState, StatusTone, TabMode,
    WorkspaceContent,
};
use super::sync_input;
use super::text_context_menu;
use super::text_edit;
use super::theme::Theme;
use super::theme_manager_dialog::{ThemeManagerScrollState, ThemeManagerState};
use super::tool_window::ToolWindowKind;
use crate::terminal_input::{
    handler_paste_ui_call, paste_ui_call, quick_connect_prefer_text, ImeCommitAdapter,
    ImeHandlerEvent,
};
use crate::terminal_links::LinkSpan;
use crate::terminal_pointer::{
    middle_click_action, right_click_action, TerminalClickAction, TerminalPointer,
    TerminalPointerCommand, TerminalPointerMetrics,
};
use crate::terminal_scrollbar::{
    scrollbar_geometry, ScrollbarGeometry, TerminalScrollbar, TRACK_WIDTH,
};
use yshell_encoding::Encoding;

/// GPUI-only shell copy that is not in the shared `view::i18n` catalog.
/// Unknown keys fall back to `i18n::t`, so catalog-backed labels keep working.
/// Templates use `{0}`, `{1}`, ... placeholders filled by [`shell_fmt`].
fn shell_tr(en: &'static str) -> &'static str {
    if crate::view::i18n::is_english() {
        return en;
    }
    match en {
        // Saved Sessions text / delete confirmation prompts.
        "Create a folder inside `{0}`." => "在 `{0}` 中创建文件夹。",
        "Create a folder inside the selected folder." => "在所选文件夹中创建文件夹。",
        "Delete folder `{0}` and everything inside it? This cannot be undone." => {
            "删除文件夹 `{0}` 及其中的所有内容？此操作无法撤销。"
        }
        "Delete saved session `{0}`? This cannot be undone." => {
            "删除已保存会话 `{0}`？此操作无法撤销。"
        }
        "Delete Session" => "删除会话",
        // Saved Sessions tree inline rename validation / Host errors.
        "Name cannot be empty." => "名称不能为空。",
        "Name cannot be . or .." => "名称不能为 . 或 ..",
        "Name cannot end with a period." => "名称不能以句点结尾。",
        "Name cannot contain `{0}`." => "名称不能包含 `{0}`。",
        "Name cannot contain control characters." => "名称不能包含控制字符。",
        "Name contains invalid characters." => "名称包含非法字符。",
        "That name is already in use." => "该名称已被使用。",
        "This item no longer exists." => "该项目已不存在。",
        "Rename failed. Try again." => "重命名失败，请重试。",
        "Rename timed out. Try again." => "重命名超时，请重试。",
        // Tab strip, tool stripe and dialog aria labels.
        "Tab: {0}" => "标签页：{0}",
        "Close {0}" => "关闭 {0}",
        "New tab" => "新标签",
        "Toggle {0} panel" => "切换“{0}”面板",
        "Application menu" => "应用程序菜单",
        "Hide {0}" => "隐藏“{0}”",
        "Cancel prompt" => "取消输入",
        "Close About dialog" => "关闭关于对话框",
        // Dock/split resize handle tooltips + accessibility labels.
        "Drag to resize the dock" => "拖动以调整停靠栏宽度",
        "Drag to resize the bottom dock" => "拖动以调整底部停靠栏高度",
        // Workspace notices.
        "Quick Connect is closed" => "快速连接已关闭",
        // Quick Connect.
        "user@host or saved session" => "user@host 或已保存会话",
        "Clear" => "清除",
        "Enter to connect · Esc to close" => "Enter 连接 · Esc 关闭",
        "History is off" => "历史记录已关闭",
        "Recent" => "最近",
        "Saved" => "已保存",
        "Connect to {0}" => "连接到 {0}",
        "Dynamic" => "动态",
        // Host-driven close-tabs confirmation (single uses the shared catalog).
        "Close {0} tabs" => "关闭 {0} 个标签",
        "{0} of them have active connections and will be disconnected." => {
            "其中 {0} 个存在活动连接，将被断开。"
        }
        // About.
        "Version not reported by the Host." => "Host 尚未报告版本。",
        "Version {0}" => "版本 {0}",
        "Native terminal and SFTP client." => "原生终端与 SFTP 客户端。",
        "GPUI is the default shell. The Slint shell remains available as a fallback." => {
            "GPUI 是默认主壳，Slint 主壳保留为回退。"
        }
        // Status bar chips.
        "SYNC" => "同步",
        "● REC" => "● 录制",
        _ => i18n::t(en),
    }
}

/// Translate a local shell template and fill its `{0}`, `{1}`, ... placeholders.
fn shell_fmt(en: &'static str, args: &[&str]) -> String {
    let mut text = shell_tr(en).to_owned();
    for (index, value) in args.iter().enumerate() {
        text = text.replace(&format!("{{{index}}}"), value);
    }
    text
}

/// Localize the fixed English sentences emitted by the Quick Connect form and
/// serial form validation. Unknown/detail errors stay verbatim; en-US always
/// returns the Host text unchanged.
pub(crate) fn quick_connect_error_display(raw: &str) -> String {
    if i18n::is_english() {
        return raw.to_owned();
    }
    let text = raw.trim();
    let quoted = |prefix: &str, suffix: &str| -> Option<&str> {
        text.strip_prefix(prefix)?.strip_suffix(suffix)
    };
    match text {
        "quick connect target is empty" => "快速连接目标不能为空。".to_owned(),
        "only ssh:// quick connect URLs are supported" => "快速连接仅支持 ssh:// 地址。".to_owned(),
        "quick connect target is missing a host" => "快速连接目标缺少主机。".to_owned(),
        "quick connect username is invalid" => "快速连接用户名无效。".to_owned(),
        "Enter a host name or address." => "请输入主机名或地址。".to_owned(),
        "Baud rate must be a whole number." => "波特率必须是整数。".to_owned(),
        "Data bits must be a whole number." => "数据位必须是整数。".to_owned(),
        "serial port must not be empty" => "串口不能为空。".to_owned(),
        "serial baud_rate must be greater than 0" => "波特率必须大于 0。".to_owned(),
        _ => {
            if let Some(host) = text
                .strip_prefix("invalid quick connect host '")
                .and_then(|rest| rest.strip_suffix('\''))
            {
                format!("无效的快速连接主机“{host}”。")
            } else if let Some(port) = text
                .strip_prefix("invalid quick connect port '")
                .and_then(|rest| rest.strip_suffix('\''))
            {
                format!("无效的快速连接端口“{port}”。")
            } else if let Some(port) =
                quoted("Port must be a number between 1 and 65535 (got `", "`).")
            {
                format!("端口必须是 1 到 65535 之间的数字（当前为 “{port}”）。")
            } else if let Some(encoding) = quoted("Unknown character encoding `", "`.") {
                format!("未知的字符编码 “{encoding}”。")
            } else if let Some(protocol) =
                quoted("Unknown protocol `", "` (expected ssh, telnet, or serial).")
            {
                format!("未知协议 “{protocol}”（应为 ssh、telnet 或 serial）。")
            } else if let Some(mode) = quoted(
                "Unknown local echo mode `",
                "` (expected auto, force_local, or disabled).",
            ) {
                format!("未知本地回显模式 “{mode}”（应为 auto、force_local 或 disabled）。")
            } else if let Some(parity) = quoted("Unknown parity `", "`.") {
                format!("未知校验位 “{parity}”。")
            } else if let Some(stop) = quoted("Unknown stop bits `", "` (expected one or two).") {
                format!("未知停止位 “{stop}”（应为 one 或 two）。")
            } else if let Some(flow) = quoted(
                "Unknown flow control `",
                "` (expected none, software, or hardware).",
            ) {
                format!("未知流控 “{flow}”（应为 none、software 或 hardware）。")
            } else if let Some(newline) =
                quoted("Unknown newline `", "` (expected cr, lf, or cr_lf).")
            {
                format!("未知换行符 “{newline}”（应为 cr、lf 或 cr_lf）。")
            } else if let Some(echo) =
                quoted("Unknown local echo value `", "` (expected off or on).")
            {
                format!("未知本地回显值 “{echo}”（应为 off 或 on）。")
            } else if let Some(detail) = text.strip_prefix("Invalid serial settings: ") {
                let detail = match detail.trim() {
                    "serial port must not be empty" => "串口不能为空。".to_owned(),
                    "serial baud_rate must be greater than 0" => "波特率必须大于 0。".to_owned(),
                    other => {
                        if let Some(bits) = other
                            .strip_prefix("serial data_bits ")
                            .and_then(|rest| rest.strip_suffix(" is unsupported (expected 5..=8)"))
                        {
                            format!("不支持 {bits} 位数据位（应为 5 到 8 位）。")
                        } else if let Some(bits) = other.strip_prefix("serial ").and_then(|rest| {
                            rest.strip_suffix(" data bits with two stop bits is not supported")
                        }) {
                            format!("不支持 {bits} 位数据位配合 2 位停止位。")
                        } else {
                            other.to_owned()
                        }
                    }
                };
                format!("串口设置无效：{detail}")
            } else if let Some(detail) = text.strip_prefix("Could not list serial ports: ") {
                format!("无法列出串口：{detail}")
            } else {
                raw.to_owned()
            }
        }
    }
}

/// Stable element-id suffix of one connection-toolbar button.
fn toolbar_action_id(action: ConnectionToolbarAction) -> &'static str {
    match action {
        ConnectionToolbarAction::NewConnection => "new-connection",
        ConnectionToolbarAction::Disconnect => "disconnect",
        ConnectionToolbarAction::Reconnect => "reconnect",
        ConnectionToolbarAction::SaveSession => "save-session",
        ConnectionToolbarAction::Encoding => "encoding",
    }
}

/// Localized display label for a Quick Connect protocol tab; unknown ids stay
/// verbatim (Host only projects ssh / telnet / serial).
fn quick_connect_protocol_label(protocol: &str) -> String {
    match protocol {
        "ssh" => shell_tr("SSH").to_owned(),
        "telnet" => shell_tr("Telnet").to_owned(),
        "serial" => shell_tr("Serial").to_owned(),
        other => other.to_owned(),
    }
}

/// Localized label for the known Quick Connect field labels; unknown Host
/// labels pass through verbatim.
fn quick_connect_field_label(label: &str) -> String {
    let key = match label {
        "Host" => "Host",
        "Port" => "Port",
        "Username" => "Username",
        "Encoding" => "Encoding",
        "Local echo" => "Local echo",
        "Baud" => "Baud",
        "Baud rate" => "Baud rate",
        "Data bits" => "Data bits",
        "Parity" => "Parity",
        "Stop bits" => "Stop bits",
        "Flow control" => "Flow control",
        "Newline" => "Newline",
        _ => return label.to_owned(),
    };
    shell_tr(key).to_owned()
}

/// Display label of a character encoding id from the shared catalog; an id
/// outside the catalog stays verbatim.
fn encoding_display_label(id: &str) -> String {
    Encoding::from_id(id)
        .map(|encoding| encoding.label().to_owned())
        .unwrap_or_else(|| id.to_owned())
}

/// Single-line input flattening: pasted line breaks become spaces.
fn flatten_quick_connect_text(text: &str) -> String {
    let mut flattened = String::with_capacity(text.len());
    let mut after_cr = false;
    for ch in text.chars() {
        match ch {
            '\r' => {
                flattened.push(' ');
                after_cr = true;
            }
            '\n' => {
                // A CRLF pair is one line break and therefore one space.
                if !after_cr {
                    flattened.push(' ');
                }
                after_cr = false;
            }
            other => {
                flattened.push(other);
                after_cr = false;
            }
        }
    }
    flattened
}

/// Whether the tab strip labels this tab as a local shell: disconnect fallback
/// tabs always do, and `new` tabs do whenever the Quick Connect layer is not
/// covering them (the hidden layer reveals their running local shell).
fn tab_uses_local_shell(tab: &super::state::TabItem, active: bool, overlay_visible: bool) -> bool {
    tab.local_shell_fallback || (tab.mode == TabMode::New && !(active && overlay_visible))
}

/// Localize the Host's fixed Quick Connect relative-time wording (`just now`,
/// `N minutes ago`, ...). Unusable/unknown formats stay verbatim.
fn quick_connect_last_used_display(raw: &str) -> String {
    if i18n::is_english() {
        return raw.to_owned();
    }
    let text = raw.trim();
    let digits = |value: &str| !value.is_empty() && value.chars().all(|ch| ch.is_ascii_digit());
    let result = match text {
        "" => Some(String::new()),
        "just now" => Some("刚刚".to_owned()),
        "1 minute ago" => Some("1 分钟前".to_owned()),
        "1 hour ago" => Some("1 小时前".to_owned()),
        "Yesterday" => Some("昨天".to_owned()),
        _ => {
            let parse = |suffix: &str, unit: &str| {
                text.strip_suffix(suffix)
                    .map(str::trim)
                    .filter(|count| digits(count))
                    .map(|count| format!("{count} {unit}前"))
            };
            parse(" minutes ago", "分钟")
                .or_else(|| parse(" hours ago", "小时"))
                .or_else(|| parse(" days ago", "天"))
        }
    };
    result.unwrap_or_else(|| raw.to_owned())
}

/// Localize a tunnel row's `"{Kind} :{port}"` display name by its stable
/// `kind_id`. Unknown kinds and the user/id fallback stay verbatim.
fn tunnel_row_display_name(kind_id: &str, kind_text: &str, name_text: &str, id: &str) -> String {
    if name_text.is_empty() {
        return id.to_owned();
    }
    let kind = match kind_id {
        "local" => shell_tr("Local"),
        "remote" => shell_tr("Remote"),
        "dynamic" => shell_tr("Dynamic"),
        _ => "",
    };
    if !kind.is_empty() && !kind_text.is_empty() {
        if let Some(rest) = name_text.strip_prefix(kind_text) {
            return format!("{kind}{rest}");
        }
    }
    name_text.to_owned()
}

/// Display label for one tab-strip row. The Host default `New Tab` title is
/// localized only for a new tab; custom titles and the empty-title id
/// fallback stay verbatim, so unsaved drafts / renamed tabs are not rewritten.
fn tab_strip_label(tab: &crate::view::TabItem) -> String {
    i18n::tab_display_label(&tab.title, &tab.id, tab.mode == TabMode::New)
}

/// Height of the Sync Input strip drawn at the top of one split leaf's content
/// (Stage F per-leaf banner). Membership for the focused leaf comes from the
/// focused-terminal Host flags, for every other leaf from the leaf's own
/// `sync_member` / `sync_eligible` projection. Shared by the split paint probe
/// (viewport + scrollbar geometry) and the leaf renderer so they always agree.
/// Stage F (Q7): which terminal frame a split leaf renders.
///
/// Focused leaf → primary slot; any other terminal leaf → its own slot keyed
/// by Host `pane_id`; the old secondary slot is only a fallback for the first
/// non-focused leaf until its per-leaf frame arrives (Slint-compatible). A
/// 3rd+ leaf without its own frame gets `empty` (honest "Waiting for terminal"
/// notice), never the first non-focused leaf's pixels.
fn split_leaf_terminal_slot<'a, T>(
    pane_id: i32,
    leaf_focused: bool,
    focused_slot: &'a T,
    leaf_slots: &'a BTreeMap<i32, T>,
    secondary_slot: &'a T,
    empty_slot: &'a T,
    secondary_pane: Option<i32>,
) -> &'a T {
    if leaf_focused {
        focused_slot
    } else if let Some(slot) = leaf_slots.get(&pane_id) {
        slot
    } else if secondary_pane == Some(pane_id) {
        secondary_slot
    } else {
        empty_slot
    }
}

fn split_leaf_sync_banner_h(
    view: &sync_input::SyncInputView,
    leaf: &SplitLeaf,
    focused: bool,
) -> f32 {
    let member = if focused {
        view.terminal_visible_enabled
    } else {
        leaf.sync_member
    };
    let eligible = if focused {
        view.terminal_all_enabled || member
    } else {
        leaf.sync_eligible
    };
    sync_input::leaf_banner_height(view, member, eligible, focused)
}

/// Localized copy for the Host-driven close-tabs confirmation. The Host owns
/// `single` / `name_text` / `count` / `active_count` and the details/note
/// lines; the view only localizes the sentence around those dynamic fields.
fn close_tabs_confirm_message(confirm: &CloseTabsConfirmState) -> String {
    if confirm.single {
        // Reuse the shared catalog template for the single-tab sentence.
        i18n::t("Close `{0}`? Its active connection will be disconnected.")
            .replace("{0}", &confirm.name_text)
    } else {
        let count = confirm.count.to_string();
        let active_count = confirm.active_count.to_string();
        let tabs = shell_fmt("Close {0} tabs", &[count.as_str()]);
        let active = shell_fmt(
            "{0} of them have active connections and will be disconnected.",
            &[active_count.as_str()],
        );
        format!("{tabs}  {active}")
    }
}

/// What is shown in the workspace terminal slot.
#[derive(Clone)]
pub enum TerminalSlot {
    Empty,
    /// A Host-rendered terminal frame.
    ///
    /// `logical_width` / `logical_height` are the bitmap's natural size in
    /// logical pixels (physical image pixels / window scale factor), as
    /// reported by the terminal painter. The view paints the bitmap at exactly
    /// that size, anchored top-left, so one image pixel maps to one device
    /// pixel and the remaining `< 1 cell` margin stays blank.
    ///
    /// `background` is the terminal painter's surface background (Host theme /
    /// OSC 11 may differ from `theme.terminal_bg`); it fills the workspace
    /// behind the bitmap and its margin. `None` falls back to
    /// `theme.terminal_bg`.
    Image {
        image: Arc<RenderImage>,
        logical_width: f32,
        logical_height: f32,
        /// Renderer cell metrics in **physical** pixels at the time this frame
        /// was painted. Terminal mouse positions are logical pixels, so the
        /// pointer→grid mapping scales them by the window scale factor before
        /// dividing by this cell size (like the Slint Shell's
        /// `terminal_cell_at`). Kept on the slot so it always travels with the
        /// bitmap it describes.
        cell_size: (u32, u32),
        background: Option<gpui::Rgba>,
        /// Host cursor cell `(column, row)` of the rendered snapshot, when the
        /// snapshot shows one. Stage F / task-4: places the inline IME preedit
        /// overlay and the candidate-window hint at the real terminal cursor
        /// instead of a fixed workspace corner.
        cursor: Option<(u16, u16)>,
        /// Plain-text http(s) URLs detected in this frame's visible cells
        /// (viewport-relative rows/columns, computed by
        /// `terminal_links::detect_links`). Ctrl+click uses them to open the
        /// URL, and the terminal context menu offers "Open Link" when the
        /// right-click landed on one. OSC 8 hyperlinks are not parsed by the
        /// terminal core yet; this covers visible URLs only.
        links: Vec<LinkSpan>,
    },
    View(AnyView),
}

impl Default for TerminalSlot {
    fn default() -> Self {
        TerminalSlot::Empty
    }
}

/// Callback used by the binary to react to view intents and raw input.
pub type ActionHandler = Rc<dyn Fn(ShellAction, &mut Window, &mut App)>;
pub type KeyHandler = Rc<dyn Fn(&KeyDownEvent, &mut Window, &mut App)>;
pub type ScrollHandler = Rc<dyn Fn(&ScrollEvent, &mut Window, &mut App)>;
/// Receives terminal pointer-selection intents. The binary maps them to the
/// Host's `*_fast` selection calls and, for [`TerminalPointerCommand::Finish`],
/// the `auto_copy_terminal_selection` read; the view itself never talks to the
/// Host.
pub type PointerHandler = Rc<dyn Fn(TerminalPointerCommand)>;
/// Host UI-call sink for text produced by the platform input handler: an IME
/// commit (`send_active_terminal_input`) or a platform paste
/// (`paste_text_into_terminal`). The view never talks to the Host itself; the
/// binary forwards the call to the worker. Plain keydown typing does **not**
/// use this sink — it stays on the key handler path.
pub type ImeHandler = Rc<dyn Fn(&'static str, serde_json::Value)>;

/// Local popup currently shown above the main shell.
#[derive(Debug, Clone, PartialEq)]
enum PopupMenu {
    /// A titlebar menu (File/Edit/...) anchored under the menu bar at
    /// `anchor_x` (window logical pixels).
    Top { menu: TopMenu, anchor_x: f32 },
    /// Right-click context menu for one tab, anchored at the pointer.
    Tab {
        tab_id: String,
        anchor_x: f32,
        anchor_y: f32,
    },
    /// Right-click context menu for the terminal workspace.
    Terminal { anchor_x: f32, anchor_y: f32 },
    /// Right-click on the Saved Sessions header / blank area.
    SessionsRoot { anchor_x: f32, anchor_y: f32 },
    /// Right-click on a folder row in the Saved Sessions tree.
    SessionsFolder {
        id: String,
        name: String,
        anchor_x: f32,
        anchor_y: f32,
    },
    /// Right-click on a saved-session row in the Saved Sessions tree.
    SessionsSession {
        id: String,
        name: String,
        anchor_x: f32,
        anchor_y: f32,
    },
    /// Right-click on a D40 tool-stripe icon or on a dock panel header: the
    /// six-slot panel menu (Move to Left/Right/Bottom, explicit slots,
    /// Collapse/Expand, Hide). Every item emits Host
    /// `panel_action([panel_id, action])`; nothing is applied optimistically.
    Panel {
        panel: DockPanel,
        anchor_x: f32,
        anchor_y: f32,
    },
    /// Connection toolbar > Character Encoding dropdown. Rows come from the
    /// shared `yshell_encoding` catalog grouped by `EncodingGroup`; selecting a
    /// row sends `set_active_connection_encoding([id])`.
    Encoding { anchor_x: f32, anchor_y: f32 },
    /// Quick Connect choice-field dropdown (e.g. character encoding) anchored
    /// under the field trigger. Rows mirror the field's Host `options`.
    QuickConnectChoice {
        field_id: String,
        anchor_x: f32,
        anchor_y: f32,
    },
}

/// How one popup layer is painted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PopupMotion {
    /// Live, interactive popup: scrim + card, pure opacity fade-in (140 ms).
    Open,
    /// Non-interactive snapshot of a logically closed popup, fading opacity
    /// `1 → 0` over `CLOSE_MS` with a fresh animation key per close (`serial`).
    Closing(u64),
}

/// Last painted state of a shell popup. Kept so a popup that just closed (or
/// was replaced by another menu) can keep painting the exact same rows for the
/// `CLOSE_MS` fade-out after `popup` has already been cleared/changed.
#[derive(Clone)]
struct PopupSnapshot {
    popup: PopupMenu,
    items: Vec<MenuItem>,
    selected_index: usize,
}

/// A logically closed popup that is still painted at a fading opacity.
struct ClosingPopup {
    snapshot: PopupSnapshot,
    serial: u64,
}

/// Whether hovering `hovered` should switch the open popup to that top-level
/// menu: only when a different Top menu is currently open. A context menu or
/// no popup at all never hover-switches.
fn top_menu_hover_switch_target(popup: Option<&PopupMenu>, hovered: TopMenu) -> Option<TopMenu> {
    match popup {
        Some(PopupMenu::Top { menu, .. }) if *menu != hovered => Some(hovered),
        _ => None,
    }
}

/// Whether a mouse-down on the menu bar's blank area dismisses the popup.
/// Only Top menus are dismissed this way (their scrim starts below the bar);
/// context menus are dismissed by their full-window scrim instead.
fn menu_bar_blank_click_dismisses(popup: Option<&PopupMenu>) -> bool {
    matches!(popup, Some(PopupMenu::Top { .. }))
}

/// What a local text prompt is editing.
#[derive(Debug, Clone, PartialEq, Eq)]
enum TextPromptKind {
    /// New folder at the Saved Sessions root (`parent_id == None`) or inside
    /// an existing folder.
    NewFolder {
        parent_id: Option<String>,
        parent_name: Option<String>,
    },
    RenameFolder {
        id: String,
    },
    RenameSession {
        id: String,
    },
    /// Rename one tab through the same local text prompt (opened from the tab
    /// context menu's Rename...). Submitting sends Host
    /// `rename_tab([tab_id, trimmed_title])`; the tab strip updates only when
    /// the Host projection reports the new title.
    RenameTab {
        id: String,
    },
}

// ---------------------------------------------------------------------------
// Stage F / task-10: keyboard focus chains of the local prompt cards
//
// The text prompt keeps its field as the default stop and adds Cancel / Submit
// after it (Submit is skipped while the name is empty because the button is
// disabled). Both destructive confirmations default to Cancel: Enter / Space
// only cancel until Tab explicitly moved the ring onto the destructive button.
// ---------------------------------------------------------------------------

/// Tab stops of the local text prompt: the single-line field (default), then
/// Cancel and Submit in visual order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum TextPromptFocus {
    #[default]
    Field,
    Cancel,
    Submit,
}

pub(crate) const TEXT_PROMPT_FOCUS_ORDER: [TextPromptFocus; 3] = [
    TextPromptFocus::Field,
    TextPromptFocus::Cancel,
    TextPromptFocus::Submit,
];

pub(crate) fn text_prompt_focus_step(
    current: TextPromptFocus,
    forward: bool,
    can_submit: bool,
) -> TextPromptFocus {
    let len = TEXT_PROMPT_FOCUS_ORDER.len();
    let mut index = TEXT_PROMPT_FOCUS_ORDER
        .iter()
        .position(|stop| *stop == current)
        .unwrap_or(0);
    for _ in 0..len {
        index = if forward {
            (index + 1) % len
        } else {
            (index + len - 1) % len
        };
        let candidate = TEXT_PROMPT_FOCUS_ORDER[index];
        if can_submit || candidate != TextPromptFocus::Submit {
            return candidate;
        }
    }
    TextPromptFocus::Field
}

/// What Enter / Space does on the focused text-prompt stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TextPromptActivation {
    None,
    Submit,
    Cancel,
}

pub(crate) fn text_prompt_activation(
    focus: TextPromptFocus,
    can_submit: bool,
) -> TextPromptActivation {
    match focus {
        TextPromptFocus::Field | TextPromptFocus::Submit => {
            if can_submit {
                TextPromptActivation::Submit
            } else {
                TextPromptActivation::None
            }
        }
        TextPromptFocus::Cancel => TextPromptActivation::Cancel,
    }
}

/// Focus inside a destructive confirmation card (ConfirmPrompt /
/// CloseTabsConfirm). Default Cancel; Confirm only after an explicit Tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum DestructiveConfirmFocus {
    #[default]
    Cancel,
    Confirm,
}

impl DestructiveConfirmFocus {
    pub(crate) fn other(self) -> Self {
        match self {
            DestructiveConfirmFocus::Cancel => DestructiveConfirmFocus::Confirm,
            DestructiveConfirmFocus::Confirm => DestructiveConfirmFocus::Cancel,
        }
    }
}

/// What Enter / Space does on the focused destructive-confirm button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DestructiveConfirmActivation {
    Cancel,
    Confirm,
}

pub(crate) fn destructive_confirm_activation(
    focus: DestructiveConfirmFocus,
) -> DestructiveConfirmActivation {
    match focus {
        DestructiveConfirmFocus::Cancel => DestructiveConfirmActivation::Cancel,
        DestructiveConfirmFocus::Confirm => DestructiveConfirmActivation::Confirm,
    }
}

#[derive(Debug, Clone)]
pub(crate) struct TextPrompt {
    kind: TextPromptKind,
    value: String,
}

impl TextPrompt {
    fn title(&self) -> &'static str {
        match self.kind {
            TextPromptKind::NewFolder { .. } => "New Folder",
            TextPromptKind::RenameFolder { .. } => "Rename Folder",
            TextPromptKind::RenameSession { .. } => "Rename Session",
            TextPromptKind::RenameTab { .. } => "Rename Tab",
        }
    }

    fn subtitle(&self) -> String {
        match &self.kind {
            TextPromptKind::NewFolder {
                parent_id: None, ..
            } => shell_tr("Create a folder under Saved Sessions.").to_owned(),
            TextPromptKind::NewFolder {
                parent_id: Some(_),
                parent_name,
                ..
            } => match parent_name {
                Some(name) => shell_fmt("Create a folder inside `{0}`.", &[name.as_str()]),
                None => shell_tr("Create a folder inside the selected folder.").to_owned(),
            },
            TextPromptKind::RenameFolder { .. } => shell_tr("Rename this folder.").to_owned(),
            TextPromptKind::RenameSession { .. } => {
                shell_tr("Rename this saved session.").to_owned()
            }
            TextPromptKind::RenameTab { .. } => shell_tr("Rename this tab.").to_owned(),
        }
    }

    fn placeholder(&self) -> &'static str {
        match self.kind {
            TextPromptKind::NewFolder { .. } => "Folder name",
            TextPromptKind::RenameFolder { .. } => "Folder name",
            TextPromptKind::RenameSession { .. } => "Session name",
            TextPromptKind::RenameTab { .. } => "Tab title",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ConfirmKind {
    DeleteFolder { id: String },
    DeleteSession { id: String },
}

#[derive(Debug, Clone)]
pub(crate) struct ConfirmPrompt {
    kind: ConfirmKind,
    title: &'static str,
    message: String,
    confirm_label: &'static str,
}

/// Snapshot of the Shell-local prompt state of the owning main view, handed to
/// a freshly opened independent native prompt window (Stage E / E5). Only
/// these local fields are copied; the Host projection was seeded separately.
#[derive(Debug, Clone, Default)]
pub(crate) struct LocalPromptSeed {
    pub about_visible: bool,
    pub text_prompt: Option<TextPrompt>,
    pub confirm_prompt: Option<ConfirmPrompt>,
    pub window_close_quit_prompt: Option<i32>,
    pub window_close_dont_ask: bool,
    /// Stage E / E5b: SFTP dock's view-local new-folder / rename / delete
    /// confirmation draft (`sftp_panel.local_dialog`), seeded into the native
    /// `SftpLocalPrompt` window and handed back when it finishes.
    pub sftp_local_dialog: Option<super::sftp_panel::SftpLocalDialog>,
}

/// Payload of a Saved Sessions session row dragged onto a folder row.
///
/// Only session rows attach `on_drag` with this type and only folder rows
/// attach a matching `on_drop`, so OS file drops and other drag sources can
/// never trigger a session move.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SessionDragPayload {
    pub(crate) session_id: String,
    pub(crate) label: String,
    pub(crate) icon_name: &'static str,
}

/// Host call emitted when a dragged session is dropped on a folder row. The
/// Host owns the move and its persistence; the Shell never edits the tree
/// optimistically.
pub(crate) fn move_saved_session_to_folder_action(
    session_id: &str,
    folder_id: &str,
) -> ShellAction {
    ShellAction::HostUiCall {
        method: "move_saved_session_to_folder",
        args: vec![
            HostArg::Str(session_id.to_owned()),
            HostArg::Str(folder_id.to_owned()),
        ],
    }
}

/// How long an inline Saved Sessions rename waits for the Host projection
/// before it is released with an honest error (the Host call already ran).
pub(crate) const SAVED_RENAME_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// Local validation failure of an inline Saved Sessions name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SavedRenameProblem {
    Empty,
    Reserved,
    TrailingDot,
    Forbidden(char),
    Control,
}

impl SavedRenameProblem {
    /// Localized message shown in red under the edited row and as its tooltip.
    #[must_use]
    pub(crate) fn message(self) -> String {
        match self {
            SavedRenameProblem::Empty => shell_tr("Name cannot be empty.").to_owned(),
            SavedRenameProblem::Reserved => shell_tr("Name cannot be . or ..").to_owned(),
            SavedRenameProblem::TrailingDot => {
                shell_tr("Name cannot end with a period.").to_owned()
            }
            SavedRenameProblem::Forbidden(ch) => {
                shell_fmt("Name cannot contain `{0}`.", &[&ch.to_string()])
            }
            SavedRenameProblem::Control => {
                shell_tr("Name cannot contain control characters.").to_owned()
            }
        }
    }
}

/// Validate a draft name with the config layer's entry-name rules (trimmed,
/// non-empty, not `.`/`..`, no trailing period, no path/Windows-forbidden
/// characters, no control characters). Returns the trimmed name the Host call
/// would send.
pub(crate) fn validate_saved_rename_name(name: &str) -> Result<String, SavedRenameProblem> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(SavedRenameProblem::Empty);
    }
    if trimmed == "." || trimmed == ".." {
        return Err(SavedRenameProblem::Reserved);
    }
    if trimmed.ends_with('.') {
        return Err(SavedRenameProblem::TrailingDot);
    }
    if let Some(ch) = trimmed
        .chars()
        .find(|ch| matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
    {
        return Err(SavedRenameProblem::Forbidden(ch));
    }
    if trimmed.chars().any(char::is_control) {
        return Err(SavedRenameProblem::Control);
    }
    Ok(trimmed.to_owned())
}

/// Localized message for a Host `rename_saved_*` rejection (the text after
/// the method prefix in the worker's `HostEvent::Error`). Known Host sentences
/// map to concise local copy; anything else keeps the raw detail.
#[must_use]
pub(crate) fn saved_rename_host_error(detail: &str) -> String {
    let detail = detail.trim();
    if detail.is_empty() {
        return shell_tr("Rename failed. Try again.").to_owned();
    }
    let lower = detail.to_ascii_lowercase();
    if lower.contains("already exists")
        || lower.contains("collision")
        || lower.contains("already in use")
    {
        return shell_tr("That name is already in use.").to_owned();
    }
    if lower.contains("cannot be empty") || lower.contains("must not be empty") {
        return shell_tr("Name cannot be empty.").to_owned();
    }
    if lower.contains("control character") {
        return shell_tr("Name cannot contain control characters.").to_owned();
    }
    if lower.contains("must not contain") || lower.contains("forbidden") {
        if let Some(ch) = detail
            .chars()
            .find(|ch| matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        {
            return shell_fmt("Name cannot contain `{0}`.", &[&ch.to_string()]);
        }
        return shell_tr("Name contains invalid characters.").to_owned();
    }
    if lower.contains("reserved") {
        return shell_tr("Name cannot be . or ..").to_owned();
    }
    if lower.contains("not found") || lower.contains("no longer exists") {
        return shell_tr("This item no longer exists.").to_owned();
    }
    shell_tr("Rename failed: {0}").replace("{0}", detail)
}

/// Inline rename draft for one row of the left-dock Saved Sessions tree.
/// View-local: the Host-projected tree is never patched optimistically.
#[derive(Debug, Clone)]
pub(crate) struct SavedRename {
    /// Opaque Host id of the row being renamed (session or folder).
    pub(crate) id: String,
    /// Folder rows call `rename_saved_folder`; session rows call
    /// `rename_saved_session`.
    pub(crate) folder: bool,
    /// Host-projected label the edit started from (trimmed comparison base).
    pub(crate) original: String,
    /// Current draft text.
    pub(crate) text: String,
    /// Caret / selection over `text` (char indices).
    pub(crate) caret: text_edit::Caret,
    /// Localized local-validation or Host error. `Some` paints the field red,
    /// shows the hint line + tooltip and blocks commit.
    pub(crate) error: Option<String>,
    /// A Host `rename_saved_*` call is in flight; the editor waits for the
    /// authoritative projection before closing (keys are swallowed meanwhile).
    pub(crate) pending: bool,
    /// Host status baseline captured when the call was dispatched.
    status_baseline: String,
    /// Row label baseline captured when the call was dispatched.
    label_baseline: String,
    sent_at: std::time::Instant,
}

/// Host call for a valid inline rename: folders call `rename_saved_folder`,
/// sessions `rename_saved_session` (the same existing Host methods the old
/// prompt used). The Host owns validation/persistence and the projection.
pub(crate) fn saved_rename_action(id: &str, name: &str, folder: bool) -> ShellAction {
    ShellAction::HostUiCall {
        method: if folder {
            "rename_saved_folder"
        } else {
            "rename_saved_session"
        },
        args: vec![HostArg::Str(id.to_owned()), HostArg::Str(name.to_owned())],
    }
}

/// What Enter / Tab / blur should do with the current draft.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SavedRenameCommit {
    Invalid(String),
    Unchanged,
    Submit {
        id: String,
        name: String,
        folder: bool,
    },
}

/// The Host's answer to a pending inline rename, derived from the fresh
/// projection (row label) and status (`session-renamed` vs worker error).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SavedRenameAnswer {
    Pending,
    Renamed,
    Rejected(String),
}

impl SavedRename {
    #[must_use]
    pub(crate) fn start(id: String, label: String, folder: bool) -> Self {
        let label = if label.trim().is_empty() {
            id.clone()
        } else {
            label
        };
        let caret = text_edit::Caret::end_of(&label);
        Self {
            id,
            folder,
            original: label.clone(),
            text: label,
            caret,
            error: None,
            pending: false,
            status_baseline: String::new(),
            label_baseline: String::new(),
            sent_at: std::time::Instant::now(),
        }
    }

    /// Recompute the local error from the current draft (after every edit).
    pub(crate) fn revalidate(&mut self) {
        self.error = validate_saved_rename_name(&self.text)
            .err()
            .map(SavedRenameProblem::message);
    }

    /// Validate the draft for Enter / Tab / blur.
    pub(crate) fn decide_commit(&mut self) -> SavedRenameCommit {
        match validate_saved_rename_name(&self.text) {
            Err(problem) => {
                let message = problem.message();
                self.error = Some(message.clone());
                SavedRenameCommit::Invalid(message)
            }
            Ok(name) => {
                self.error = None;
                if name == self.original.trim() {
                    SavedRenameCommit::Unchanged
                } else {
                    SavedRenameCommit::Submit {
                        id: self.id.clone(),
                        name,
                        folder: self.folder,
                    }
                }
            }
        }
    }

    /// Remember the Host call was dispatched (the editor stays open).
    pub(crate) fn begin_host_commit(
        &mut self,
        status_text: &str,
        label: &str,
        now: std::time::Instant,
    ) {
        self.pending = true;
        // A previous rejection may still be the current status text; never let
        // an identical repeated error look like "no answer" on a retry.
        self.status_baseline = if status_text.starts_with("rename_saved_folder:")
            || status_text.starts_with("rename_saved_session:")
        {
            String::new()
        } else {
            status_text.to_owned()
        };
        self.label_baseline = label.to_owned();
        self.sent_at = now;
    }

    /// Resolve a pending Host commit against a fresh projection. Success is
    /// the Host-projected label change or the Host's `session-renamed` status;
    /// a worker `rename_saved_*: …` error keeps the draft open with the error.
    pub(crate) fn resolve_host_answer(
        &mut self,
        status_kind: &str,
        status_text: &str,
        row_label: &str,
        now: std::time::Instant,
    ) -> SavedRenameAnswer {
        if !self.pending {
            return SavedRenameAnswer::Pending;
        }
        if row_label != self.label_baseline {
            self.pending = false;
            self.error = None;
            return SavedRenameAnswer::Renamed;
        }
        if status_text != self.status_baseline {
            // The worker's error text is `rename_saved_*: …`. Check it before
            // the success kind: a failed call leaves `status_kind` at its
            // previous value, which may itself be a stale `session-renamed`.
            let detail = status_text
                .strip_prefix("rename_saved_folder:")
                .or_else(|| status_text.strip_prefix("rename_saved_session:"))
                .map(str::trim);
            if let Some(detail) = detail {
                let message = saved_rename_host_error(detail);
                self.pending = false;
                self.error = Some(message.clone());
                return SavedRenameAnswer::Rejected(message);
            }
            if status_kind == "session-renamed" {
                self.pending = false;
                self.error = None;
                return SavedRenameAnswer::Renamed;
            }
        }
        if now.saturating_duration_since(self.sent_at) >= SAVED_RENAME_TIMEOUT {
            self.pending = false;
            let message = shell_tr("Rename timed out. Try again.").to_owned();
            self.error = Some(message.clone());
            return SavedRenameAnswer::Rejected(message);
        }
        SavedRenameAnswer::Pending
    }
}

/// Floating pill that follows the cursor while a saved session is dragged.
pub(crate) struct SessionDragPreview {
    pub(crate) label: String,
    pub(crate) icon_name: &'static str,
    /// Pointer position inside the dragged row at drag start. GPUI paints the
    /// preview at `mouse - offset`; re-adding the offset places the pill just
    /// below/right of the cursor.
    pub(crate) offset: gpui::Point<gpui::Pixels>,
    pub(crate) theme: Theme,
}

impl Render for SessionDragPreview {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let left = self.offset.x + px(10.0);
        let top = self.offset.y + px(10.0);
        div().pl(left).pt(top).child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .max_w(px(240.0))
                .px_2()
                .py_1()
                .rounded_md()
                .border_1()
                .border_color(self.theme.accent)
                .bg(self.theme.menu_bg)
                .shadow_md()
                .text_xs()
                .text_color(self.theme.text_primary)
                .child(icons::icon(self.icon_name, 12.0, self.theme.accent))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(SharedString::from(self.label.clone())),
                ),
        )
    }
}

/// Height of the in-window menu bar (below the native titlebar).
const MENU_BAR_H: f32 = 34.0;
/// Height of the full-window connection toolbar directly below the menu bar.
const CONNECTION_TOOLBAR_H: f32 = 42.0;

/// One row in a D40 left/right tool stripe, in top-to-bottom paint order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToolStripeRow {
    Top(DockPanel),
    TopBottomDivider,
    Bottom(DockPanel),
    Spacer,
    CornerDivider,
    Corner(DockPanel),
}

/// Resolve the D40 stripe row order without GPUI elements so the layout rules
/// stay unit-testable: Top group, a divider only when the Bottom group has
/// buttons (top-only hides it), Bottom group, flexible spacer, then the
/// optional corner divider and bottom-pinned Corner group.
fn tool_stripe_rows(
    top: Vec<DockPanel>,
    bottom: Vec<DockPanel>,
    corner: Vec<DockPanel>,
) -> Vec<ToolStripeRow> {
    let mut rows = Vec::new();
    rows.extend(top.into_iter().map(ToolStripeRow::Top));
    if !bottom.is_empty() {
        rows.push(ToolStripeRow::TopBottomDivider);
    }
    rows.extend(bottom.into_iter().map(ToolStripeRow::Bottom));
    rows.push(ToolStripeRow::Spacer);
    if !corner.is_empty() {
        rows.push(ToolStripeRow::CornerDivider);
    }
    rows.extend(corner.into_iter().map(ToolStripeRow::Corner));
    rows
}

/// Root-level vertical regions, in paint/flex order. The connection toolbar
/// spans the whole window between the menu bar and the dock/workspace body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShellRootRegion {
    MenuBar,
    ConnectionToolbar,
    Body,
    StatusBar,
}

const SHELL_ROOT_REGION_ORDER: [ShellRootRegion; 4] = [
    ShellRootRegion::MenuBar,
    ShellRootRegion::ConnectionToolbar,
    ShellRootRegion::Body,
    ShellRootRegion::StatusBar,
];

/// Available toolbar width (whole window minus the bar's 8 px side padding)
/// and whether the five fixed actions must switch to icon-only labels. Side
/// docks are below the toolbar now, so they never reduce this width.
fn connection_toolbar_layout(viewport_width: f32) -> (f32, bool) {
    let available = (viewport_width - 20.0).max(0.0);
    (available, available < 536.0)
}

/// Maximum painted height of a scrollable popup menu (Character Encoding /
/// Quick Connect long choice list). Bounded so a 56-row catalog scrolls in a
/// card anchored under its trigger instead of clamping to the window top.
fn scrollable_popup_max_height(viewport_h: f32) -> f32 {
    (viewport_h - 24.0).clamp(120.0, 420.0)
}

/// Whether a split leaf's overlay scrollbar is painted and hit-testable. The
/// focused leaf's scrollbar is skipped while the Quick Connect layer covers it;
/// non-focused leaves keep their own scrollbars (the layer never covers them).
fn split_leaf_scrollbar_present(focused: bool, quick_connect_visible: bool) -> bool {
    !(focused && quick_connect_visible)
}

/// Whether Quick Connect recent/saved rows are rendered for this state: only
/// the legacy single-input SSH path (no projected form fields) shows them.
fn quick_connect_rows_visible(fields_empty: bool, protocol: &str) -> bool {
    fields_empty && protocol == "ssh"
}

/// Whether a Quick Connect `text` field should render an editable suggestion
/// list from its Host `options` (e.g. the serial port combo). Choice fields use
/// their own control; empty/failed option lists and options whose display label
/// is blank never render a blank row.
fn quick_connect_text_has_suggestions(field: &QuickConnectField) -> bool {
    field.is_text()
        && field.options.iter().any(|option| {
            !quick_connect_option_label(&field.id, &option.id, &option.label)
                .trim()
                .is_empty()
        })
}

/// Whether a local serial HEX draft/focus bound to `tracked` may stay alive for
/// the current `active` tab. A draft not yet bound to a tab (empty) is fine;
/// once bound it only survives while the active tab id is unchanged.
fn serial_hex_tab_matches(tracked: Option<&str>, active: Option<&str>) -> bool {
    tracked.is_none() || tracked == active
}

/// Take keyboard ownership for the serial HEX-send input away from every
/// transient chrome/dock/menu/popup owner. Returns true when any owner was
/// released (the caller repaints). Kept pure so the click path is unit-tested
/// without a GPUI window.
fn claim_serial_hex_keyboard(
    chrome_focus: &mut Option<accessibility::ChromeStop>,
    dock_focus: &mut Option<DockPanel>,
    panel_focus: &mut Option<accessibility::PanelStop>,
    menu_bar: &mut accessibility::MenuBarArmState,
    alt_mnemonics_held: &mut bool,
    popup: &mut Option<PopupMenu>,
) -> bool {
    let mut changed = false;
    if chrome_focus.take().is_some() {
        changed = true;
    }
    if dock_focus.take().is_some() {
        changed = true;
    }
    if panel_focus.take().is_some() {
        changed = true;
    }
    if menu_bar.reset() {
        changed = true;
    }
    if *alt_mnemonics_held {
        *alt_mnemonics_held = false;
        changed = true;
    }
    if popup.take().is_some() {
        changed = true;
    }
    changed
}

type LeafViewportMetrics = Rc<RefCell<BTreeMap<i32, (f32, f32, f32)>>>;

/// Shared, copy-on-write owner of the projected [`ShellState`] held by
/// [`ShellView`].
///
/// `ShellView` keeps one `Rc` so a render frame takes an O(1) snapshot of the
/// whole state instead of deep-cloning every `String` / `Vec` / dialog slice
/// each frame. Reads go through `Deref`. The rare view-local in-place edits
/// (Quick Connect focus/caret, Quick Commands collapsed sections,
/// `apply_local`) go through `DerefMut`, which clones only while another
/// handle — the frame's snapshot — is still alive.
#[derive(Clone)]
pub(crate) struct SharedShellState(Rc<ShellState>);

impl SharedShellState {
    fn new(state: ShellState) -> Self {
        Self(Rc::new(state))
    }

    /// O(1) snapshot handle for the frame currently being rendered.
    fn shared(&self) -> Rc<ShellState> {
        Rc::clone(&self.0)
    }
}

impl std::ops::Deref for SharedShellState {
    type Target = ShellState;

    fn deref(&self) -> &ShellState {
        &self.0
    }
}

impl std::ops::DerefMut for SharedShellState {
    fn deref_mut(&mut self) -> &mut ShellState {
        Rc::make_mut(&mut self.0)
    }
}

pub struct ShellView {
    /// Projection-derived shell state. `pub(crate)` so sibling view modules
    /// (Find, Sessions Manager, ...) can read it via `self.state`.
    pub(crate) state: SharedShellState,
    theme: Theme,
    terminal: TerminalSlot,
    /// Host terminal frame for the non-focused split leaf (secondary snapshot
    /// pumped by the binary). Only displayed while `state.split.is_split()`.
    terminal_secondary: TerminalSlot,
    /// Stage F (Q7): per-split-leaf terminal frames keyed by Host pane id.
    /// The focused leaf keeps using `terminal` (primary snapshot); every other
    /// terminal leaf renders its own slot from this map, so >2 leaves no
    /// longer share the secondary frame.
    terminal_leaves: BTreeMap<i32, TerminalSlot>,
    /// In-flight splitter drag (handle geometry copied from the Host
    /// projection at mouse down); `None` when not dragging.
    split_drag: Option<SplitDragState>,
    /// In-flight dock-edge resize drag (left / right dock width, bottom dock
    /// height). Local gesture state only: the Host owns the layout through
    /// `panel_width_preview` / `panel_width_commit`; `None` when not dragging.
    dock_resize: Option<super::dock_resize::DockResizeDrag>,
    /// Logical-pixel rectangle of the split workspace recorded by its paint
    /// probe; converts splitter pointer positions into Host ratios.
    split_area: Rc<RefCell<Option<SplitArea>>>,
    /// Secondary-pane terminal content viewport `(w, h, scale)` for the
    /// binary's secondary PTY size sync; written by the split paint probe.
    secondary_viewport_metrics: Rc<RefCell<Option<(f32, f32, f32)>>>,
    /// Stage F (Q7): per-leaf content viewport `(w, h, scale)` keyed by pane
    /// id; written by the same split paint probe (banner height excluded) so
    /// the binary can sync every split leaf's PTY grid independently.
    leaf_viewport_metrics: LeafViewportMetrics,
    focus: FocusHandle,
    action_handler: Option<ActionHandler>,
    key_handler: Option<KeyHandler>,
    scroll_handler: Option<ScrollHandler>,
    pointer_handler: Option<PointerHandler>,
    /// Platform text-input adapter (IME commit-only): tracks the gate and
    /// uncommitted preedit. Only `ReplaceText` commits become Host input;
    /// preedit is never sent or painted (the Slint Shell also has no preedit).
    /// Platform text-input adapter; `pub(crate)` so modal view modules can
    /// drop pending input when they open (`set_accepts_text(false)`).
    pub(crate) ime: ImeCommitAdapter,
    /// Stage F / task-4: inline IME preedit for this window's editable surface
    /// (the terminal in a main window, the focused field in a tool window).
    /// Composing text only: never sent to the Host or written into a buffer.
    pub(crate) ime_preedit: super::ime_preedit::ImePreedit,
    /// Caret rect (window logical pixels) recorded by the focused tool field's
    /// caret bar during paint; positions the IME candidate window.
    pub(crate) ime_caret_probe: super::ime_preedit::CaretProbe,
    ime_handler: Option<ImeHandler>,
    /// Local, non-persisted HEX-send draft for the serial advanced strip. It is
    /// passed to the Host on Send and never written into ShellState.
    pub(crate) serial_hex_draft: String,
    /// Shared single-line caret/selection for the HEX-send draft (D49 model:
    /// `text_edit::Caret` + `text_context_menu` right-click).
    pub(crate) serial_hex_caret: text_edit::Caret,
    /// Whether the serial HEX-send input owns typing focus (the key handler
    /// consumes text while this is set so nothing leaks into the terminal).
    serial_hex_focused: bool,
    /// Active tab id the local HEX draft/focus belongs to. A Host projection
    /// for another active tab clears the draft and focus so a serial draft can
    /// never be sent to a different serial tab.
    serial_hex_tab_id: Option<String>,
    /// Last accepted keyboard/button HEX send time; a short cooldown plus the
    /// key-repeat flag prevents duplicate writes for one held Enter.
    serial_hex_last_send: Option<std::time::Instant>,
    /// OS light/dark appearance last observed from the window; combined with
    /// the Host `mode_index` by `Theme::from_app_theme`.
    system_dark: bool,
    /// Last native titlebar light/dark mode pushed for the window. `None`
    /// until the first sync of a newly built window, so creating a tool window
    /// always adopts the resolved app theme (even when the OS is the opposite).
    titlebar_dark: Option<bool>,
    _appearance_subscription: Option<Subscription>,
    /// Left-button selection gesture state for the terminal bitmap.
    pointer: TerminalPointer,
    /// Overlay scrollbar drag/track state for the terminal workspace (single
    /// pane). Pointer events are routed here first by the terminal pointer
    /// handlers when the Host reports scrollback.
    scrollbar: TerminalScrollbar,
    /// Last absolute top line sent to the Host for the current scrollbar drag
    /// so duplicate moves do not emit status-spamming `scroll_to_line` calls.
    scrollbar_emitted_line: Option<u32>,
    /// Split-leaf scrollbar drag (Stage F): pane whose scrollbar is being
    /// dragged, and the window-space logical origin of that leaf's content
    /// viewport (so pointer y maps to the pinned track geometry). Both `None`
    /// for single-pane scrollbar drags.
    split_scrollbar_pane: Option<i32>,
    split_scrollbar_origin: Option<(f32, f32)>,
    /// Detected URL under the pointer when the terminal context menu was opened
    /// (drives the "Open Link" menu row). Cleared when the popup closes or
    /// another popup opens.
    context_link: Option<String>,
    /// Link URL currently under the pointer in the shown terminal snapshot
    /// (OSC 8 region or plain-text http(s) URL). Drives the pointing-hand
    /// cursor and the Ctrl/Cmd+Shift+O "open hovered link" shortcut; `None`
    /// when the pointer is not over a link. Pure view-local hover feedback.
    hovered_link: Option<String>,
    /// Latest workspace viewport recorded by the size-probe canvas:
    /// `(logical_width, logical_height, window_scale_factor)`.
    viewport_metrics: Rc<RefCell<Option<(f32, f32, f32)>>>,
    /// Window-space logical origin of the workspace (and therefore of the
    /// top-left-anchored terminal bitmap), recorded by the same size-probe
    /// canvas. Pointer events arrive in window coordinates; this is what turns
    /// them into the bitmap-relative logical pixels Slint forwards.
    terminal_origin: Rc<RefCell<Option<(f32, f32)>>>,
    /// Open top menu or context menu (local view state; always closed by a
    /// click outside, Escape, a dispatched action, or a modal overlay).
    popup: Option<PopupMenu>,
    /// Raw item index selected inside the open popup for keyboard navigation
    /// (Up/Down/Enter); separators and disabled rows are skipped.
    popup_selection: usize,
    /// Snapshot of the popup painted on the previous frame (rows, selection,
    /// terminal link). Compared against `popup` on each render to detect a
    /// close / switch and to seed the non-interactive fade-out ghost.
    popup_shown: Option<PopupSnapshot>,
    /// Window-space bounds of the connection toolbar's Character Encoding
    /// button, recorded by a paint probe. Used to anchor the encoding dropdown
    /// when opened from the keyboard (F6 chrome ring + Enter); mouse opens use
    /// the click position. View-local transient, never Host state.
    toolbar_encoding_anchor: Rc<RefCell<Option<(f32, f32)>>>,
    /// Logically closed popup still painted for `CLOSE_MS` (pure opacity
    /// fade-out, no scrim/listeners/a11y). Never receives input.
    closing_popup: Option<ClosingPopup>,
    /// Monotonic id for each popup close fade (fresh GPUI animation key and
    /// stale-timer guard).
    popup_close_serial: u64,
    /// Timer that drops `closing_popup` at its deadline. Replaced on every new
    /// close (dropping the old task cancels its timer).
    popup_close_task: Option<Task<()>>,
    /// Serial of the text-field context menu's fade-out snapshot whose
    /// `CLOSE_MS` deadline is currently armed.
    text_menu_close_serial: u64,
    /// Timer that drops the text-field context menu's fade-out ghost.
    text_menu_close_task: Option<Task<()>>,
    /// Serial of the Known Hosts row-menu fade-out ghost whose `CLOSE_MS`
    /// deadline is currently armed.
    known_hosts_menu_close_serial: u64,
    /// Timer dropping the Known Hosts row-menu fade-out ghost.
    known_hosts_menu_close_task: Option<Task<()>>,
    /// Serial of the Terminal Styles row-menu fade-out ghost whose `CLOSE_MS`
    /// deadline is currently armed.
    theme_manager_menu_close_serial: u64,
    /// Timer dropping the Terminal Styles row-menu fade-out ghost.
    theme_manager_menu_close_task: Option<Task<()>>,
    /// Serial of the Proxies row-menu fade-out ghost whose `CLOSE_MS`
    /// deadline is currently armed.
    proxies_menu_close_serial: u64,
    /// Timer dropping the Proxies row-menu fade-out ghost.
    proxies_menu_close_task: Option<Task<()>>,
    /// Serial of the Private Keys row-menu fade-out ghost whose `CLOSE_MS`
    /// deadline is currently armed.
    private_keys_menu_close_serial: u64,
    /// Timer dropping the Private Keys row-menu fade-out ghost.
    private_keys_menu_close_task: Option<Task<()>>,
    /// One-shot flag set by a hover switch between top-level menus: the next
    /// `sync_popup_motion` drops the old menu immediately (no fade-out ghost).
    popup_instant_switch: bool,
    /// True while the current popup was opened by an instant (hover) switch;
    /// it renders without the fade-in for as long as it stays open.
    popup_instant_open: bool,
    /// Right-click context menu for editable text fields (Cut / Copy / Paste /
    /// Select All; E12 task-87). Local view state, one per window; painted
    /// topmost above every overlay (`text_context_menu::TextMenuState`).
    pub(crate) text_menu: text_context_menu::TextMenuState,
    /// True while a pure Alt modifier is held (and no blocking modal is up):
    /// the menu bar advertises its access keys and `Alt+<letter>` opens the
    /// matching top-level menu. Purely transient; never a Host state flag.
    alt_mnemonics_held: bool,
    /// S4 / Stage D: Windows-style menu-bar arming (tap Alt then release
    /// without a chord, or press F10). Purely transient view chrome; see
    /// [`accessibility::MenuBarArmState`]. `alt_mnemonics_held` above remains
    /// the authoritative "pure Alt currently held" flag for `render`.
    menu_bar: accessibility::MenuBarArmState,
    /// S4 / Stage D: focused stop of the chrome roving-focus ring while the
    /// shell chrome owns the keyboard (entered with F6, left with F6 / Esc).
    /// `None` = the keyboard belongs to the terminal, a dock, a popup or a
    /// dialog exactly as before; this is view-local and never Host state.
    pub(crate) chrome_focus: Option<accessibility::ChromeStop>,
    /// Local Help > About dialog visibility.
    pub(crate) about_visible: bool,
    /// Local text prompt (new folder / rename folder / rename session).
    pub(crate) text_prompt: Option<TextPrompt>,
    /// Local destructive confirmation (delete folder / delete saved session).
    pub(crate) confirm_prompt: Option<ConfirmPrompt>,
    /// Keyboard focus of the local text prompt (field / Cancel / Submit).
    pub(crate) text_prompt_focus: TextPromptFocus,
    /// Inline rename draft for one Saved Sessions tree row (view-local; the
    /// Host projection stays authoritative).
    pub(crate) saved_rename: Option<SavedRename>,
    /// Window-space bounds of the inline rename field, recorded by a paint
    /// probe; a capture-phase mouse-down outside it commits the draft.
    saved_rename_bounds: Rc<RefCell<Option<Bounds<gpui::Pixels>>>>,
    /// Keyboard focus of the destructive confirm prompt (Cancel default).
    pub(crate) confirm_prompt_focus: DestructiveConfirmFocus,
    /// Keyboard focus of the Host-driven Close Tabs confirmation (Cancel
    /// default; a new prompt resets it in `set_state`).
    pub(crate) close_tabs_focus: DestructiveConfirmFocus,
    /// Keyboard focus of the WindowClose / Quit confirmation (Cancel default;
    /// a new prompt resets it in `set_state` / `show_quit_close_prompt`).
    pub(crate) window_close_focus: DestructiveConfirmFocus,
    /// Local input state for the Host-driven auth dialogs (password, host key,
    /// master-password unlock).
    pub(crate) auth_dialogs: AuthDialogsState,
    /// Local state for the in-shell Settings dialog.
    pub(crate) settings_dialog: SettingsDialogState,
    /// Local input buffers for the Host-driven Session Editor modal.
    pub(crate) session_editor: SessionEditorState,
    /// Local input state for the Host-driven Folder Editor modal (focused text
    /// draft, focus target, save pending / error). Rows stay Host-owned.
    pub(crate) folder_editor: FolderEditorState,
    /// Local state for the Host-driven Known Hosts modal: destructive
    /// confirmation, keyboard focus, pending call guard, inline errors and
    /// the Add / Import / Export text buffers. Groups/selection/status stay
    /// Host-owned (`ShellState::known_hosts`).
    pub(crate) known_hosts: KnownHostsState,
    /// Local state for the Host-driven Proxies modal: focus, pending call
    /// guard, inline errors and the echo-guarded editor drafts (password
    /// redacted). Rows/editor/remove flags stay Host-owned
    /// (`ShellState::proxies`).
    pub(crate) proxies: ProxiesState,
    /// Local state for the Host-driven Terminal Styles manager: focus,
    /// pending Host-call guard, inline errors and the echo-guarded editor
    /// drafts. Rows / preview / editor / confirmation stay Host-owned
    /// (`ShellState::theme_manager`).
    pub(crate) theme_manager: ThemeManagerState,
    /// Local scroll handle for the Terminal Styles row list. `set_state`
    /// requests a scroll to the Host-selected row when the manager layer
    /// (re)appears or the selection changes; GPUI consumes it in prepaint.
    pub(crate) theme_manager_scroll: ThemeManagerScrollState,
    /// Local state for the Host-driven Private Keys manager (Phase 15):
    /// focus, pending Host-call guard, inline errors, echo-guarded non-secret
    /// drafts and write-only masked secret buffers. Rows / selection / dialog
    /// visibility stay Host-owned (`ShellState::private_keys`).
    pub(crate) private_keys: PrivateKeysState,
    /// Local Find dialog state (open/query/pending).
    pub(crate) find_dialog: FindDialogState,
    /// Native modeless Keyboard Shortcuts tool-window state (search/filter/
    /// selection/recording/conflict; docs/design/shortcuts.md §6).
    pub(crate) shortcuts_dialog: ShortcutsWindowState,
    /// Pending "show and focus" for a dock panel whose visibility toggle is
    /// still travelling through the Host (`Alt+M` on a hidden Sessions panel).
    pub(crate) pending_dock_focus: Option<DockPanel>,
    /// Local Sessions Manager modal state (open, search buffer + echo guard,
    /// keyboard focus/cursor, session-action pending guard). Rows / statuses
    /// are Host-projected (`ShellState::session_tree` /
    /// `ShellState::sessions_manager`).
    pub(crate) sessions_manager: SessionsManagerState,
    /// Local buffers for the Host-driven Logging dialog.
    pub(crate) logging_dialog: LoggingDialogState,
    /// D40 dock keyboard ownership. `Some(panel)` while the SFTP or Transfers
    /// dock owns the keyboard (set when the user clicks inside the panel or
    /// toggles it open; cleared when the terminal/workspace or any non-dock
    /// action takes focus). While set, keys are consumed by the dock and the
    /// terminal loses platform text-input ownership.
    pub(crate) dock_focus: Option<DockPanel>,
    /// E4: focused stop of the side-dock keyboard traversal (Sessions /
    /// Tunnels). Mirrors the rendered toolbar buttons, tree rows and
    /// per-tunnel Start/Stop/Add buttons; see [`accessibility::panel_stops`].
    /// View-local transient state, never Host state.
    pub(crate) panel_focus: Option<accessibility::PanelStop>,
    /// Local SFTP panel state: which pane is keyboard-focused and the local
    /// chmod draft (Host dialog inputs are seeded from the projection).
    pub(crate) sftp_panel: SftpPanelState,
    /// D40 visibility-button drag state (view-local). Only the 28×28
    /// tool-stripe toggle button is draggable; the task-53-corrected gesture
    /// makes no Host call until release over a button-sized target and then
    /// sends `panel_action([panel, "move-<slot>"])`. See `view/panel_drag.rs`.
    pub(crate) panel_drag: Option<super::panel_drag::PanelDragState>,
    /// Panel-area (shell body) window-space logical origin, recorded by the
    /// `panel_drag_probe` paint probe; converts GPUI pointer coordinates into
    /// the body-relative space the 28×28 button targets are computed in.
    pub(crate) panel_area_origin: Rc<RefCell<Option<(f32, f32)>>>,
    /// Panel-area logical `(width, height)` recorded by the same probe; sizes
    /// the visibility-button targets and clamps the optional drag chip.
    pub(crate) panel_area_size: Rc<RefCell<Option<(f32, f32)>>>,
    /// Pane-header close × currently held down. The close is dispatched on a
    /// left-button release that is still inside the same button; a press only
    /// records this transient pressed state.
    pane_close_pressed: Option<DockPanel>,
    /// Hover/press driven opacity fade for the three dock resize strips and
    /// the three dock-internal split dividers.
    handle_fade: super::dock_resize::HandleFadeState,
    /// In-flight dock-internal split drag (left / right / bottom paired
    /// panes). Like `dock_resize`, local gesture state only: the Host owns the
    /// ratio through `panel_split_preview` / `panel_split_commit`.
    split_resize: Option<super::dock_resize::SplitResizeDrag>,
    /// Task-48 / D47: `Some(kind)` when this view is the root of an independent
    /// native OS tool window (`view/tool_window.rs`) and renders only that tool
    /// surface instead of the main shell chrome. `None` = a main shell window.
    pub(crate) tool_kind: Option<super::tool_window::ToolWindowKind>,
    /// Stage D / S1: tool kinds currently hosted in independent native OS
    /// windows, pushed by the binary on every pump tick. A main window
    /// suppresses each hosted kind's in-shell overlay / key / text-input path
    /// (`owns_tool_overlay` / `surface_active`); a tool window ignores this set
    /// for its own surface. Empty in isolated view tests, so every overlay
    /// stays in-shell there.
    pub(crate) native_tool_windows: BTreeSet<ToolWindowKind>,
    /// Stage D / S1: "Don't ask again" checkbox of the non-last-window close
    /// confirmation (`close_window_confirm_visible`). View-local transient:
    /// preserved across projections while the same prompt stays visible and
    /// reset whenever the Host flag drops. It is sent as the bool argument of
    /// `confirm_close_window([window_id, dont_ask])`.
    pub(crate) window_close_dont_ask: bool,
    /// Task-48 / B2: Shell-local last-window quit confirmation count (active
    /// connections) set by the binary when Host `request_close_window`
    /// answered `confirm_quit`. Rendered by `view/window_manager.rs`.
    pub(crate) window_close_quit_prompt: Option<i32>,
    /// View-local state of the Host-driven MCP consent dialog (keyboard focus,
    /// duplicate-submit guard). Visibility and the pending request stay
    /// Host-owned (`ShellState::mcp_consent_visible`).
    pub(crate) mcp_consent: mcp_control::McpConsentUi,
    /// Host window id this view belongs to (the owner's id for a tool window).
    /// Used for plugin prompt matching and `plugin_session_start`.
    pub(crate) host_window_id: u64,
    /// View-local plugin UI state: Settings → Plugins drafts/focus and the
    /// prompt overlay's local input buffers/image cache.
    pub(crate) plugin_ui: super::plugin_ui::PluginUiState,
}

impl EventEmitter<ShellAction> for ShellView {}

fn window_is_dark(appearance: WindowAppearance) -> bool {
    matches!(
        appearance,
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
}

/// Rewrite a bare [`ShellAction::QuickConnectSubmit`] into the concrete
/// [`ShellAction::QuickConnectSubmitTarget`] carrying the input that is
/// current when the action is dispatched.
///
/// `dispatch` runs inside the `ShellView` entity's update lease (element
/// listeners and the key handler are called through `Entity::update`). The
/// binary's action handler must not read the same entity back to learn the
/// Quick Connect input: GPUI panics with "cannot read
/// `gterm_ui_gpui::view::shell::ShellView` while it is already being updated".
/// Capturing the input here, while the view is already borrowed mutably, keeps
/// the handler free of any entity access.
///
/// `apply_local` has already run. `ToggleRightDock` is rewritten only when the
/// Host has no right panel to show at all (after `apply_local` the local switch
/// is on and `docks.any_right()` is false): the handler then asks the Host for
/// the default Tunnels panel. The view never fabricates panel rows, so no
/// transient dock appears before the Host projection lands.
///
/// A concrete `QuickConnectSubmitTarget` (a recent/saved row click) is passed
/// through unchanged: its clicked target must win over whatever was typed.
fn action_for_handler(action: ShellAction, state: &ShellState) -> ShellAction {
    match action {
        ShellAction::QuickConnectSubmit => ShellAction::QuickConnectSubmitTarget {
            target: state.quick_connect.input.clone(),
        },
        ShellAction::ToggleRightDock if state.right_dock_visible && !state.docks.any_right() => {
            ShellAction::TogglePanel(DockPanel::Tunnels)
        }
        other => other,
    }
}

/// Pure text-input ownership gate for the terminal (`accepts_text_input` /
/// `terminal_owns_text_input`).
///
/// The terminal may own platform text input (IME + platform paste) only when
/// a key handler is installed (plain typing route exists), the workspace is a
/// real Terminal content state (not Quick Connect, a New tab, or the no-tabs
/// empty state), no menu/popup or About dialog is open, and neither modal
/// overlay is covering it: Quick Connect owns its own field (no IME pipeline
/// yet), and the close-tabs confirmation is modal (all keyboard input is
/// swallowed). The window focus check is separate because it needs a `Window`.
///
/// The popup/About flags matter for the **text** path (WM_CHAR / IME commit /
/// platform paste), which does not go through the root keydown handler: while
/// a menu or About is open those callbacks must not write into the terminal
/// behind it. (verifier-3 BUG-1.)
fn terminal_content_accepts_keyboard(
    has_key_handler: bool,
    quick_connect_visible: bool,
    close_tabs_confirm_visible: bool,
    popup_open: bool,
    about_visible: bool,
    settings_open: bool,
    auth_visible: bool,
    prompt_open: bool,
    content_is_terminal: bool,
    dock_owns_keyboard: bool,
    chrome_owns_keyboard: bool,
) -> bool {
    has_key_handler
        && !quick_connect_visible
        && !close_tabs_confirm_visible
        && !popup_open
        && !about_visible
        && !settings_open
        && !auth_visible
        && !prompt_open
        && !dock_owns_keyboard
        && !chrome_owns_keyboard
        && content_is_terminal
}

/// Whether a wheel event at `(position_x, position_y)` (window logical px)
/// targets the terminal workspace. `origin`/`size` are the workspace bounds
/// recorded during paint by the size probe; until the first paint (or when the
/// probe has no positive size) the event falls back to the previous behaviour
/// and is forwarded. Events over the SFTP / Transfers / side docks, the tab
/// strip, menus or the status bar are outside the workspace and must not
/// scroll the terminal behind them.
fn scroll_targets_terminal(
    position_x: f32,
    position_y: f32,
    origin: Option<(f32, f32)>,
    size: Option<(f32, f32)>,
) -> bool {
    match (origin, size) {
        (Some((origin_x, origin_y)), Some((width, height))) if width > 0.0 && height > 0.0 => {
            position_x >= origin_x
                && position_x <= origin_x + width
                && position_y >= origin_y
                && position_y <= origin_y + height
        }
        _ => true,
    }
}

impl ShellView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self::with_theme(cx, ShellState::default(), Theme::light())
    }

    pub fn with_state(cx: &mut Context<Self>, state: ShellState) -> Self {
        Self::with_theme(cx, state, Theme::light())
    }

    pub fn new_with(cx: &mut Context<Self>, state: ShellState, theme: Theme) -> Self {
        Self::with_theme(cx, state, theme)
    }

    fn with_theme(cx: &mut Context<Self>, state: ShellState, theme: Theme) -> Self {
        let reduce_motion = state.settings.reduce_motion;
        let this = Self {
            state: SharedShellState::new(state),
            theme,
            terminal: TerminalSlot::Empty,
            terminal_secondary: TerminalSlot::Empty,
            terminal_leaves: BTreeMap::new(),
            split_drag: None,
            dock_resize: None,
            split_area: Rc::new(RefCell::new(None)),
            secondary_viewport_metrics: Rc::new(RefCell::new(None)),
            leaf_viewport_metrics: Rc::new(RefCell::new(BTreeMap::new())),
            focus: cx.focus_handle(),
            action_handler: None,
            key_handler: None,
            scroll_handler: None,
            pointer_handler: None,
            ime: ImeCommitAdapter::new(),
            ime_preedit: super::ime_preedit::ImePreedit::new(),
            ime_caret_probe: super::ime_preedit::new_caret_probe(),
            ime_handler: None,
            serial_hex_draft: String::new(),
            serial_hex_caret: text_edit::Caret::default(),
            serial_hex_focused: false,
            serial_hex_tab_id: None,
            serial_hex_last_send: None,
            system_dark: false,
            titlebar_dark: None,
            _appearance_subscription: None,
            pointer: TerminalPointer::new(),
            scrollbar: TerminalScrollbar::new(),
            scrollbar_emitted_line: None,
            split_scrollbar_pane: None,
            split_scrollbar_origin: None,
            context_link: None,
            hovered_link: None,
            viewport_metrics: Rc::new(RefCell::new(None)),
            terminal_origin: Rc::new(RefCell::new(None)),
            popup: None,
            popup_selection: 0,
            popup_shown: None,
            toolbar_encoding_anchor: Rc::new(RefCell::new(None)),
            closing_popup: None,
            popup_close_serial: 0,
            popup_close_task: None,
            text_menu_close_serial: 0,
            text_menu_close_task: None,
            known_hosts_menu_close_serial: 0,
            known_hosts_menu_close_task: None,
            theme_manager_menu_close_serial: 0,
            theme_manager_menu_close_task: None,
            proxies_menu_close_serial: 0,
            proxies_menu_close_task: None,
            private_keys_menu_close_serial: 0,
            private_keys_menu_close_task: None,
            popup_instant_switch: false,
            popup_instant_open: false,
            text_menu: text_context_menu::TextMenuState::default(),
            alt_mnemonics_held: false,
            menu_bar: accessibility::MenuBarArmState::default(),
            chrome_focus: None,
            about_visible: false,
            text_prompt: None,
            confirm_prompt: None,
            text_prompt_focus: TextPromptFocus::Field,
            saved_rename: None,
            saved_rename_bounds: Rc::new(RefCell::new(None)),
            confirm_prompt_focus: DestructiveConfirmFocus::Cancel,
            close_tabs_focus: DestructiveConfirmFocus::Cancel,
            window_close_focus: DestructiveConfirmFocus::Cancel,
            auth_dialogs: AuthDialogsState::default(),
            settings_dialog: SettingsDialogState::default(),
            session_editor: SessionEditorState::default(),
            folder_editor: FolderEditorState::default(),
            known_hosts: KnownHostsState::default(),
            proxies: ProxiesState::default(),
            theme_manager: ThemeManagerState::default(),
            theme_manager_scroll: ThemeManagerScrollState::default(),
            private_keys: PrivateKeysState::default(),
            find_dialog: FindDialogState::default(),
            shortcuts_dialog: ShortcutsWindowState::default(),
            pending_dock_focus: None,
            sessions_manager: SessionsManagerState::default(),
            logging_dialog: LoggingDialogState::default(),
            dock_focus: None,
            panel_focus: None,
            sftp_panel: SftpPanelState::default(),
            panel_drag: None,
            panel_area_origin: Rc::new(RefCell::new(None)),
            panel_area_size: Rc::new(RefCell::new(None)),
            pane_close_pressed: None,
            handle_fade: super::dock_resize::HandleFadeState::default(),
            split_resize: None,
            tool_kind: None,
            native_tool_windows: BTreeSet::new(),
            window_close_dont_ask: false,
            window_close_quit_prompt: None,
            mcp_consent: mcp_control::McpConsentUi::default(),
            host_window_id: 0,
            plugin_ui: super::plugin_ui::PluginUiState::default(),
        };
        // Mirror the Host-projected `[ui] reduce_motion` preference into GPUI
        // so the same value also governs built-in GPUI animations.
        cx.set_reduce_motion(reduce_motion);
        this
    }

    pub fn state(&self) -> &ShellState {
        &self.state
    }

    /// Which top-level menu, if any, is currently open.
    fn top_menu_open(&self) -> Option<TopMenu> {
        match &self.popup {
            Some(PopupMenu::Top { menu, .. }) => Some(*menu),
            _ => None,
        }
    }

    /// Whether Alt access-key mode may be advertised/opened right now: no
    /// modal overlay, prompt or Quick Connect owns the keyboard. An open menu
    /// popup does not block it (Alt+<letter> switches top-level menus).
    fn menu_mnemonics_allowed(&self) -> bool {
        // Stage D / S1: tool windows have no menu bar / chrome to mnemonic or
        // traverse; their own modal key handler owns the keyboard.
        if self.tool_kind.is_some() {
            return false;
        }
        // Stage D / S1: `surface_active` ignores a dialog that is hosted in its
        // own native tool window, so the main window's menus stay reachable
        // while e.g. Known Hosts or Find is open in a separate OS window.
        !self.surface_active(ToolWindowKind::Auth)
            && !self.surface_active(ToolWindowKind::KnownHosts)
            && !self.surface_active(ToolWindowKind::Proxies)
            && !self.surface_active(ToolWindowKind::ThemeManager)
            && !self.surface_active(ToolWindowKind::PrivateKeys)
            && !self.surface_active(ToolWindowKind::FolderEditor)
            && !self.surface_active(ToolWindowKind::SessionEditor)
            && !self.surface_active(ToolWindowKind::Find)
            && !self.surface_active(ToolWindowKind::SessionsManager)
            && !self.surface_active(ToolWindowKind::Logging)
            && !self.sftp_dialog_active()
            && !self.surface_active(ToolWindowKind::Settings)
            && !self.state.quick_connect.visible
            && !self.close_tabs_confirm_active()
            && !self.window_close_prompt_visible()
            && !self.quick_commands_modal_active()
            && !self.text_prompt_active()
            && !self.confirm_prompt_active()
            && !self.about_active()
            && !self.state.mcp_consent_visible
            && !self.plugin_prompt_active()
    }

    /// `Ctrl+Alt+]` escape-to-local-shell may only fire from the main window's
    /// plain terminal workspace: no modal surface, Quick Connect, text input,
    /// menu/popup/chrome focus, dock ownership, drag gesture, serial HEX input
    /// or independent tool window owns the keyboard.
    fn local_shell_escape_allowed(&self) -> bool {
        self.menu_mnemonics_allowed()
            && self.popup.is_none()
            && self.chrome_focus.is_none()
            && self.dock_focus.is_none()
            && self.saved_rename.is_none()
            && !self.serial_hex_focused
            && !self.text_menu.is_open()
            && !self.panel_gesture_active()
            && self.dock_resize.is_none()
            && self.split_resize.is_none()
            && self.split_drag.is_none()
    }

    /// Open one top-level menu from the keyboard (Alt+<letter>): the popup is
    /// anchored under the approximate title position and the first actionable
    /// row is selected, so Up/Down/Enter continue from there. Nothing is
    /// dispatched until the user activates an enabled row.
    fn open_top_menu_from_keyboard(&mut self, menu: TopMenu, cx: &mut Context<Self>) {
        self.clear_serial_hex_focus();
        self.ime.set_accepts_text(false);
        self.popup = Some(PopupMenu::Top {
            menu,
            anchor_x: accessibility::keyboard_menu_anchor_x(menu),
        });
        self.reset_popup_selection();
        cx.notify();
    }

    /// Hover-switch between open top-level menus: while one Top menu is open,
    /// moving the pointer onto another title closes the old menu and opens the
    /// new one immediately. This is the one menu transition with no motion —
    /// no fade-out ghost for the old menu and no fade-in for the new one
    /// (`popup_instant_switch` / `popup_instant_open`). The new menu is
    /// anchored under its title. Hovering the already-open title, or hovering
    /// a title while no Top menu is open, does nothing.
    fn switch_top_menu_on_hover(&mut self, menu: TopMenu, cx: &mut Context<Self>) {
        if top_menu_hover_switch_target(self.popup.as_ref(), menu).is_none() {
            return;
        }
        self.ime.set_accepts_text(false);
        self.popup = Some(PopupMenu::Top {
            menu,
            anchor_x: accessibility::keyboard_menu_anchor_x(menu),
        });
        self.reset_popup_selection();
        self.popup_instant_switch = true;
        self.popup_instant_open = true;
        cx.notify();
    }

    /// E4: apply a UIA `ExpandCollapsePattern` request on a top-level menu
    /// title (`Expand` opens that title's popup, `Collapse` closes it when it
    /// is the open one). The popup is anchored under the approximate title
    /// position, exactly like the keyboard path, and the title keeps the
    /// roving-ring focus so Escape returns to the menu bar. No Host call is
    /// made and nothing is dispatched; the real keyboard mnemonics/arrows/
    /// Enter/Escape handling owns the popup from then on.
    fn a11y_set_top_menu_open(&mut self, menu: TopMenu, expand: bool, cx: &mut Context<Self>) {
        if self.tool_kind.is_some() || !self.menu_mnemonics_allowed() {
            return;
        }
        let already_open = matches!(
            &self.popup,
            Some(PopupMenu::Top { menu: current, .. }) if *current == menu
        );
        if expand {
            if already_open {
                return;
            }
            self.menu_bar.disarm();
            self.open_top_menu_from_keyboard(menu, cx);
            self.chrome_focus = Some(accessibility::ChromeStop::TopMenu(menu));
            cx.notify();
        } else if already_open {
            self.popup = None;
            self.menu_bar.disarm();
            self.chrome_focus = Some(accessibility::ChromeStop::TopMenu(menu));
            cx.notify();
        }
    }

    /// Menu access keys while a popup is open. Returns `true` when the key was
    /// consumed as a mnemonic (Alt+<letter> switches top-level menus or
    /// activates a matching row; a plain letter activates a matching enabled
    /// row). Other keys return `false` to the existing popup key handling
    /// (Escape / arrows / Enter).
    fn handle_popup_mnemonic_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let keystroke = &ev.keystroke;
        let modifiers = keystroke.modifiers;
        let items = self.popup_items();
        let command = accessibility::popup_mnemonic_command(
            &items,
            keystroke.key.as_str(),
            keystroke.key_char.as_deref(),
            modifiers.alt,
            modifiers.control,
            modifiers.shift,
            modifiers.platform,
        );
        let Some(command) = command else {
            return false;
        };
        match command {
            accessibility::MenuMnemonicCommand::OpenTopMenu(menu) => {
                if self.top_menu_open() != Some(menu) {
                    self.open_top_menu_from_keyboard(menu, cx);
                }
                true
            }
            accessibility::MenuMnemonicCommand::ActivateItem(index) => {
                let Some(action) = items
                    .get(index)
                    .filter(|item| item.enabled)
                    .and_then(|item| item.action.clone())
                else {
                    return false;
                };
                self.popup_selection = index;
                self.dispatch(action, window, cx);
                true
            }
        }
    }

    /// Track a pure Alt press/release for the menu access-key hints. While Alt
    /// is held the menu bar shows its letter chips and Alt+<letter> opens the
    /// matching top-level menu. Only pure Alt (not AltGr = Ctrl+Alt, Shift+Alt
    /// or Win+Alt) is consumed here, so composing characters and OS/terminal
    /// chords keep their existing paths. Consuming the modifier change also
    /// stops the Windows DefWindowProc system-menu beep/loop from grabbing
    /// focus before the in-window mnemonic mode can run.
    fn on_modifiers_changed(&mut self, ev: &ModifiersChangedEvent, cx: &mut Context<Self>) {
        let modifiers = ev.modifiers;
        let pure_alt =
            modifiers.alt && !modifiers.control && !modifiers.shift && !modifiers.platform;
        let menu_allowed = self.menu_mnemonics_allowed();
        // Both the Alt letter access keys and the plain-Alt tap gesture come
        // from the unified keymap (and can be cleared/rebound in the shortcut
        // window). Alt tap is a pseudo chord, so it is looked up separately.
        let alt_tap_bound = KeyChord::parse(super::shortcuts::ALT_TAP)
            .and_then(|chord| self.state.keymap.lookup(ShortcutScope::App, &chord))
            .is_some();
        let alt_letter_bound = super::shortcuts::COMMANDS
            .iter()
            .filter(|command| command.id.starts_with("menu."))
            .any(|command| {
                self.state
                    .keymap
                    .primary_chord(command.id)
                    .is_some_and(|chord| {
                        chord.alt
                            && !chord.ctrl
                            && !chord.shift
                            && !chord.meta
                            && chord.key.len() == 1
                    })
            });
        if pure_alt && menu_allowed && (alt_tap_bound || alt_letter_bound) {
            cx.stop_propagation();
        }
        self.alt_mnemonics_held = pure_alt && menu_allowed && alt_letter_bound;
        // S4: tap-and-release arming. A pure Alt press that is released
        // without any other keydown in between arms the menu bar; Alt+<key>
        // chords and popups never do. `alt_mnemonics_held` above still drives
        // the existing Alt+<letter> path; the arm state additionally keeps the
        // chips visible and lets a plain letter open the top-level menu.
        let arm_allowed = menu_allowed && self.popup.is_none() && alt_tap_bound;
        if self.menu_bar.on_modifiers(pure_alt, arm_allowed) {
            cx.notify();
        }
    }

    /// Items for an arbitrary popup identity. Pure (no `ShellView` entity
    /// needed), so tests can assert every popup identity — including the D40
    /// panel menu — resolves to its builder without panicking.
    fn popup_items_for(popup: Option<&PopupMenu>, state: &ShellState) -> Vec<MenuItem> {
        Self::popup_items_for_with_link(popup, state, None)
    }

    /// Same as [`Self::popup_items_for`] with the detected terminal URL under
    /// the right-click pointer (`Some` only for a terminal context menu opened
    /// over a visible http(s) URL), which prepends the "Open Link" row.
    fn popup_items_for_with_link(
        popup: Option<&PopupMenu>,
        state: &ShellState,
        terminal_link: Option<&str>,
    ) -> Vec<MenuItem> {
        match popup {
            Some(PopupMenu::Top { menu, .. }) => build_top_menu(*menu, state),
            Some(PopupMenu::Tab { tab_id, .. }) => build_tab_context_menu(tab_id, state),
            Some(PopupMenu::Terminal { .. }) => {
                build_terminal_context_menu_with_link(state, terminal_link)
            }
            Some(PopupMenu::SessionsRoot { .. }) => {
                build_sessions_context_menu(&SessionMenuTarget::Root, state)
            }
            Some(PopupMenu::SessionsFolder { id, name, .. }) => build_sessions_context_menu(
                &SessionMenuTarget::Folder {
                    id: id.clone(),
                    name: name.clone(),
                },
                state,
            ),
            Some(PopupMenu::SessionsSession { id, name, .. }) => build_sessions_context_menu(
                &SessionMenuTarget::Session {
                    id: id.clone(),
                    name: name.clone(),
                },
                state,
            ),
            Some(PopupMenu::Panel { panel, .. }) => build_panel_context_menu(*panel, state),
            Some(PopupMenu::Encoding { .. }) => build_encoding_menu(state),
            Some(PopupMenu::QuickConnectChoice { field_id, .. }) => {
                build_quick_connect_choice_menu(field_id, state)
            }
            None => Vec::new(),
        }
    }

    /// Items currently shown in the open popup (empty when none is open).
    fn popup_items(&self) -> Vec<MenuItem> {
        Self::popup_items_for_with_link(
            self.popup.as_ref(),
            &self.state,
            self.context_link.as_deref(),
        )
    }

    fn selectable_popup_indices(items: &[MenuItem]) -> Vec<usize> {
        items
            .iter()
            .enumerate()
            .filter(|(_, item)| !item.separator && item.enabled && item.action.is_some())
            .map(|(index, _)| index)
            .collect()
    }

    /// Select the first actionable row whenever a popup opens.
    fn reset_popup_selection(&mut self) {
        let items = self.popup_items();
        self.popup_selection = Self::selectable_popup_indices(&items)
            .first()
            .copied()
            .unwrap_or(0);
    }

    fn move_popup_selection(&mut self, delta: isize) {
        let items = self.popup_items();
        let selectable = Self::selectable_popup_indices(&items);
        if selectable.is_empty() {
            return;
        }
        let position = selectable
            .iter()
            .position(|index| *index == self.popup_selection);
        let next = match (position, delta) {
            (Some(position), delta) => {
                (position as isize + delta).rem_euclid(selectable.len() as isize) as usize
            }
            (None, delta) if delta >= 0 => 0,
            (None, _) => selectable.len() - 1,
        };
        self.popup_selection = selectable[next];
    }

    fn activate_popup_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let items = self.popup_items();
        let Some(item) = items.get(self.popup_selection) else {
            return;
        };
        if !item.enabled {
            return;
        }
        if let Some(action) = item.action.clone() {
            self.dispatch(action, window, cx);
        }
    }

    pub fn set_state(&mut self, state: ShellState, cx: &mut Context<Self>) {
        let modal = state.close_tabs_confirm.visible;
        let close_tabs_became_visible = modal && !self.state.close_tabs_confirm.visible;
        let mcp_consent_became_visible =
            state.mcp_consent_visible && !self.state.mcp_consent_visible;
        let window_close_became_visible = state.flags.close_window_confirm_visible
            && !self.state.flags.close_window_confirm_visible;
        let qc_became_visible = state.quick_connect.visible && !self.state.quick_connect.visible;
        let qc_visibility_changed = state.quick_connect.visible != self.state.quick_connect.visible;
        let active_tab_changed = state.active_tab != self.state.active_tab;
        let serial_tab_changed = !serial_hex_tab_matches(
            self.serial_hex_tab_id.as_deref(),
            state.active_tab.as_deref(),
        );
        let auth_visible = state.auth.any_visible();
        let editor_visible = state.editor.visible;
        let folder_editor_visible = state.folder_editor.visible;
        let known_hosts_visible = state.known_hosts.visible;
        let proxies_visible = state.proxies.visible;
        let theme_manager_visible = state.theme_manager.visible;
        let private_keys_visible = state.private_keys.private_keys_modal_visible;
        let logging_visible = state.logging.visible;
        // Host-projected SFTP sub-dialogs (conflict / chmod / properties) are
        // modal over the shell: they own the keyboard and close any local
        // popup/prompt the same way the other Host-driven modals do.
        let sftp_dialog_visible = state.sftp.subdialog_visible();
        self.state = SharedShellState::new(state);
        self.sync_plugin_prompt_state();
        // Serial advanced strip: focus only survives while the strip and its
        // HEX block are shown; leaving serial entirely drops the local draft.
        // The draft/focus belongs to one tab id: switching the active tab or
        // receiving a projection for another tab clears both, so a HEX draft
        // can never travel to a different serial tab.
        if !self.state.serial_advanced.visible
            || !self.state.serial_advanced.hex_display
            || active_tab_changed
            || serial_tab_changed
        {
            self.reset_serial_hex_input();
        }
        if qc_visibility_changed {
            // Opening or closing the Quick Connect layer ends any inline IME
            // composition so stale preedit cannot survive into a later commit.
            self.ime.set_accepts_text(false);
            self.ime_preedit.clear();
            if self.state.quick_connect.visible {
                self.clear_serial_hex_focus();
            }
        }
        // Saved Sessions tree inline rename: a modal overlay, Quick Connect or
        // a layout that hides the Sessions dock ends the local edit; otherwise
        // a pending Host rename is resolved against the fresh projection.
        if self.saved_rename.is_some() {
            let blocked = modal
                || auth_visible
                || editor_visible
                || folder_editor_visible
                || known_hosts_visible
                || proxies_visible
                || theme_manager_visible
                || private_keys_visible
                || logging_visible
                || sftp_dialog_visible
                || self.about_visible
                || self.settings_dialog.open
                || self.find_dialog.open
                || self.sessions_manager.open
                || self.state.quick_connect.visible
                || !self.state.layout().contains(DockPanel::Sessions);
            if blocked {
                self.end_saved_rename(cx);
            } else {
                self.reconcile_saved_rename(cx);
            }
        }
        // A freshly shown Close Tabs confirmation starts on the safe Cancel
        // button; the same prompt keeps whatever Tab moved the ring to.
        if close_tabs_became_visible {
            self.close_tabs_focus = DestructiveConfirmFocus::Cancel;
        }
        // MCP consent: every fresh request starts on the safe default (Reject
        // focused, no in-flight guard). While the Host keeps the same dialog
        // visible the user's focus survives projections; once it closes
        // everything resets.
        if mcp_consent_became_visible || !self.state.mcp_consent_visible {
            self.mcp_consent.reset();
        }
        if window_close_became_visible {
            self.window_close_focus = DestructiveConfirmFocus::Cancel;
        }
        // Stage D / S1: the per-window close "Don't ask again" checkbox is
        // local transient state of the Host-pending prompt. It resets whenever
        // the prompt is not visible, so every new prompt starts unchecked while
        // the same prompt keeps the user's choice across projections.
        if !self.state.flags.close_window_confirm_visible {
            self.window_close_dont_ask = false;
        }
        // Split workspace lifecycle: once the Host no longer reports a real
        // multi-leaf split, drop any in-flight drag and the secondary frame
        // (a stale secondary bitmap must never bleed into a later split). If
        // the dragged handle vanished (pane closed while dragging), cancel the
        // drag so the release cannot commit to a dead split id.
        if !self.state.split.is_split() {
            self.split_drag = None;
            // A split-leaf scrollbar drag cannot survive leaving the split.
            if self.split_scrollbar_pane.take().is_some() {
                self.scrollbar.cancel();
                self.scrollbar_emitted_line = None;
                self.split_scrollbar_origin = None;
            }
            self.terminal_secondary = TerminalSlot::Empty;
            *self.secondary_viewport_metrics.borrow_mut() = None;
            self.terminal_leaves.clear();
            self.leaf_viewport_metrics.borrow_mut().clear();
        } else if let Some(drag) = &self.split_drag {
            if !self
                .state
                .split
                .splitters
                .iter()
                .any(|handle| handle.split_id == drag.split_id)
            {
                self.split_drag = None;
            }
        }
        // B5: re-apply the Host-projected language preference on every
        // projection. `set_ui_language` only dispatches; the catalog switches
        // when the authoritative `settings_language_text` comes back (no
        // optimistic local language state). `zh-CN` keeps the primary catalog
        // unchanged; `system` resolves through the Windows user locale with a
        // documented `zh-CN` fallback.
        let _ = crate::view::language::apply_host_preference(&self.state.settings.language_text);
        // Clear the popup when a modal opens, or when Quick Connect first
        // appears. Do NOT clear it on every projection while QC is visible:
        // the Host republishes ~5x/s, and a menu opened over the QC overlay
        // must stay open (verifier-3 BUG-2).
        if modal
            || qc_became_visible
            || mcp_consent_became_visible
            || auth_visible
            || editor_visible
            || folder_editor_visible
            || known_hosts_visible
            || proxies_visible
            || theme_manager_visible
            || private_keys_visible
            || logging_visible
            || sftp_dialog_visible
        {
            self.popup = None;
            self.text_prompt = None;
            self.confirm_prompt = None;
            self.serial_hex_focused = false;
            // A modal/dialog owns the keyboard: stop advertising Alt menu
            // access keys behind it until the next pure Alt press.
            self.alt_mnemonics_held = false;
            // S4: a modal also ends an armed/roving chrome focus session.
            self.menu_bar.reset();
            self.chrome_focus = None;
            // A modal/dialog also cancels any armed/in-flight visibility-button
            // drag gesture. Only the local state is dropped: the drag made no
            // Host call before release, so there is nothing stale to clear.
            self.panel_drag = None;
        }
        if let Some(PopupMenu::Tab { tab_id, .. }) = &self.popup {
            if !self.state.tabs.iter().any(|tab| &tab.id == tab_id) {
                self.popup = None;
            }
        }
        if modal
            || auth_visible
            || editor_visible
            || folder_editor_visible
            || known_hosts_visible
            || proxies_visible
            || theme_manager_visible
            || private_keys_visible
            || logging_visible
            || sftp_dialog_visible
        {
            self.about_visible = false;
            self.find_dialog.close();
            self.sessions_manager.close();
        }
        // S4: keep the roving chrome focus honest across projection refreshes.
        // A modal/Quick Connect state owns the keyboard (drop the ring), and
        // a focused stop that is no longer rendered (tab closed, focus mode or
        // split took the tab strip/stripes away) is dropped instead of leaving
        // Tab pointed at an invisible control. An open popup from a focused
        // menu title keeps that title marked underneath (the popup branch in
        // `on_key_down` runs first; Esc returns to the still-focused title).
        if !self.menu_mnemonics_allowed() {
            self.menu_bar.reset();
            self.chrome_focus = None;
        } else if let Some(stop) = &self.chrome_focus {
            if !accessibility::chrome_stops(&self.state).contains(stop) {
                self.chrome_focus = None;
            }
        }
        self.auth_dialogs.sync(&self.state.auth);
        self.settings_dialog.sync(&self.state.settings);
        self.session_editor.sync(&self.state.editor);
        self.folder_editor.sync(&self.state.folder_editor);
        self.observe_folder_editor_status();
        self.known_hosts.sync(&self.state.known_hosts);
        self.observe_known_hosts_status();
        self.proxies.sync(&self.state.proxies);
        self.observe_proxies_status();
        // Terminal Styles: `sync_at` also resolves pending calls / timeouts and
        // keeps the editor echo drafts in step with the latest worker status.
        self.theme_manager.sync(&self.state.theme_manager);
        self.observe_theme_manager_status();
        // Terminal Styles list auto-scroll: scroll the Host-selected row into
        // view when the manager layer (re)appears or the selection changes
        // (clone → save, apply, delete, cancel, close → reopen).
        self.theme_manager_scroll.observe(&self.state.theme_manager);
        // Private Keys: `sync` also resolves pending calls / timeouts and
        // keeps the echo-guarded drafts in step with the latest projection.
        self.private_keys.sync(&self.state.private_keys);
        self.observe_private_keys_status();
        self.find_dialog.sync(&self.state.find);
        // Sessions Manager: reconcile the search echo guard and cursor clamp
        // with the fresh Host projection.
        self.sessions_manager.sync(
            &self.state.sessions_manager,
            &self.state.flags.session_search_text,
            &self.state.status.status_text,
            &self.state.session_tree,
            std::time::Instant::now(),
        );
        self.logging_dialog.sync(&self.state.logging);
        self.sftp_panel.sync_chmod(&self.state.sftp.chmod);
        // Phase 16: resolve in-flight guards from the authoritative projection
        // / worker status, and close local SFTP prompts when another modal
        // takes over or the SFTP dock leaves the layout.
        self.sftp_panel
            .sync_conflict(&self.state.sftp.conflict, &self.state.status.status_text);
        self.sftp_panel
            .sync_remote_edit(&self.state.sftp, &self.state.status.status_text);
        let other_modal = modal
            || auth_visible
            || editor_visible
            || folder_editor_visible
            || known_hosts_visible
            || proxies_visible
            || theme_manager_visible
            || private_keys_visible
            || logging_visible
            || sftp_dialog_visible
            || self.settings_dialog_visible()
            || self.find_dialog_visible()
            || self.sessions_manager_visible();
        if other_modal || !self.state.panel_visible(DockPanel::Sftp) {
            self.sftp_panel.close_local_dialog();
        }
        // Keyboard ownership never outlives its dock: if the Host projection
        // hides the focused panel, release it so keys return to the terminal.
        if let Some(panel) = self.dock_focus {
            if !self.state.panel_visible(panel) {
                self.dock_focus = None;
                self.panel_focus = None;
                // S4: a keyboard TogglePanel of SFTP/Transfers hands the
                // keyboard to the dock locally, but a projection already in
                // flight can still report the panel hidden and reach here
                // before the Host confirms the toggle. Keep the chrome ring
                // on that panel's stripe so the handoff is not lost: the
                // ring stays visible and the next F6 enters the dock once it
                // is rendered (never a "nobody owns the keyboard" state).
                if matches!(panel, DockPanel::Sftp | DockPanel::Transfers)
                    && self.chrome_focus.is_none()
                {
                    self.chrome_focus = Some(accessibility::ChromeStop::Stripe(panel));
                }
            } else {
                // E4/E4b: keep the dock keyboard stop honest across projection
                // refreshes (rows reordered/removed, tunnel buttons enabled or
                // disabled by the Host, Quick Commands groups collapsed or a
                // modal opening, panel hidden or replaced). SFTP/Transfers have
                // no `panel_stops` (their own handlers own the keyboard).
                let stops = accessibility::panel_stops(panel, &self.state);
                if stops.is_empty() {
                    if self
                        .panel_focus
                        .as_ref()
                        .is_some_and(|stop| stop.panel() == panel)
                    {
                        self.panel_focus = None;
                    }
                } else {
                    let valid = self
                        .panel_focus
                        .as_ref()
                        .is_some_and(|stop| stop.panel() == panel && stops.contains(stop));
                    if !valid {
                        self.panel_focus = stops.first().cloned();
                    }
                }
            }
        }
        // Alt+M on a hidden Sessions panel asks the Host to show it; once the
        // projection confirms visibility, hand it the keyboard and focus its
        // first traversal stop (docs/design/shortcuts.md §3.1).
        if let Some(panel) = self.pending_dock_focus {
            if self.state.panel_visible(panel) {
                self.pending_dock_focus = None;
                self.focus_dock_panel(panel, cx);
            }
        }
        // Leaving the terminal (QC overlay, close-confirm modal, New/empty
        // tab) drops any pending composition: the terminal no longer owns
        // platform text input, so stale preedit must never survive to a later
        // commit. (The next text callback also re-checks the gate.)
        if !self.terminal_content_owns_keyboard() {
            self.ime.set_accepts_text(false);
            // A main window whose terminal no longer owns text input (Quick
            // Connect / modal / dock / chrome ring) drops its inline preedit:
            // stale composing text must never survive into a later commit.
            // Tool windows keep their own preedit here; it is cleared by the
            // platform `unmark_text` / commit callbacks and on render when the
            // tool no longer owns text input.
            if self.tool_kind.is_none() && !self.state.quick_connect.visible {
                self.ime_preedit.clear();
            }
        }
        // Stage B / B4: GPUI's own `App::reduce_motion` follows the
        // Host-persisted `[ui] reduce_motion` (projected as
        // `settings_reduce_motion`). GPUI consults it for `with_animation`
        // elements and built-in animation paths; the Settings card's open
        // fade is additionally skipped outright. `set_reduce_motion` refreshes
        // windows only when the value actually changed.
        cx.set_reduce_motion(self.state.settings.reduce_motion);
        self.sync_theme();
        cx.notify();
    }

    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }

    /// Subscribe to OS light/dark changes and resolve the initial theme.
    /// Windows does not redraw on an appearance change by itself, so this
    /// observer is the notification point (mirrors `observe_window_bounds`).
    pub fn observe_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.system_dark = window_is_dark(window.appearance());
        self.sync_theme();
        self.apply_titlebar_theme(window);
        let subscription = cx.observe_window_appearance(window, |this, window, cx| {
            let dark = window_is_dark(window.appearance());
            if dark != this.system_dark {
                this.system_dark = dark;
                this.sync_theme();
                this.apply_titlebar_theme(window);
                cx.notify();
            }
        });
        self._appearance_subscription = Some(subscription);
    }

    /// Resolve the shell chrome theme from the Host app-theme fields and the
    /// last observed OS appearance. Terminal cell colours are independent.
    fn sync_theme(&mut self) {
        let resolved = Theme::from_app_theme(&self.state.app_theme, self.system_dark);
        if self.theme != resolved {
            self.theme = resolved;
        }
    }

    /// Paint the native titlebar for the resolved application theme (not the
    /// OS appearance): light app theme -> light titlebar, dark -> dark. Only
    /// calls the platform when the value changes, so the per-render check is
    /// free once settled. New windows start with `titlebar_dark == None` and
    /// therefore adopt the app theme on their first sync, including tool
    /// windows opened while the app theme differs from the OS.
    fn apply_titlebar_theme(&mut self, window: &mut Window) {
        let dark = self.theme.dark;
        if self.titlebar_dark != Some(dark) {
            self.titlebar_dark = Some(dark);
            window.set_titlebar_dark_mode(dark);
        }
    }

    pub fn on_action(&mut self, handler: ActionHandler) {
        self.action_handler = Some(handler);
    }

    pub fn set_key_handler(&mut self, handler: KeyHandler) {
        self.key_handler = Some(handler);
    }

    pub fn set_scroll_handler(&mut self, handler: ScrollHandler) {
        self.scroll_handler = Some(handler);
    }

    pub fn set_pointer_handler(&mut self, handler: PointerHandler) {
        self.pointer_handler = Some(handler);
    }

    /// Install the Host UI-call sink used by the platform input handler (IME
    /// commit → `send_active_terminal_input`; platform paste →
    /// `paste_text_into_terminal`).
    pub fn set_ime_handler(&mut self, handler: ImeHandler) {
        self.ime_handler = Some(handler);
    }

    /// Whether the terminal content currently owns the keyboard: a Terminal
    /// workspace (not Quick Connect / New / NoTabs), no close-tabs modal, and
    /// a key handler installed for plain typing. This is the content half of
    /// [`Self::terminal_owns_text_input`]; it is also used to clear pending
    /// preedit when the state leaves the terminal.
    fn terminal_content_owns_keyboard(&self) -> bool {
        let dock_owns_keyboard = self.sftp_dialog_active()
            || self.dock_focus.is_some_and(|panel| {
                matches!(panel, DockPanel::Sftp | DockPanel::Transfers)
                    && self.state.panel_visible(panel)
            });
        terminal_content_accepts_keyboard(
            self.key_handler.is_some(),
            self.state.quick_connect.visible,
            self.close_tabs_confirm_active(),
            self.popup.is_some(),
            self.about_active(),
            // Stage D / S1: a modal hosted in its own native tool window does
            // not take platform text input away from the main window.
            self.surface_active(ToolWindowKind::Settings),
            self.surface_active(ToolWindowKind::Auth),
            // `prompt_open` folds every modal text/prompt overlay that is not
            // already an explicit parameter: local prompts, Session/Folder
            // Editors, Known Hosts, Proxies, Find and Logging. Any of them
            // takes platform text input away from the terminal behind it.
            self.text_prompt_active()
                || self.state.mcp_consent_visible
                || self.plugin_prompt_active()
                || self.confirm_prompt_active()
                || self.surface_active(ToolWindowKind::SessionEditor)
                || self.surface_active(ToolWindowKind::FolderEditor)
                || self.surface_active(ToolWindowKind::KnownHosts)
                || self.surface_active(ToolWindowKind::Proxies)
                || self.surface_active(ToolWindowKind::ThemeManager)
                || self.surface_active(ToolWindowKind::PrivateKeys)
                || self.surface_active(ToolWindowKind::Find)
                || self.surface_active(ToolWindowKind::SessionsManager)
                || self.surface_active(ToolWindowKind::Logging)
                || self.quick_commands_modal_active()
                // The Saved Sessions tree inline rename is a single-line text
                // surface of its own: the terminal behind it must not receive
                // platform text input (WM_CHAR / IME / paste) while editing.
                || self.saved_rename.is_some()
                // The serial HEX-send input is a local text surface too: while
                // it owns focus, platform text/IME/paste must not reach the
                // terminal behind it.
                || self.serial_hex_focused,
            matches!(
                self.state.workspace_content(),
                WorkspaceContent::Terminal { .. }
            ),
            dock_owns_keyboard,
            // S4: while the chrome roving-focus ring owns the keyboard, the
            // terminal must not receive platform text input (WM_CHAR / IME /
            // paste) either; F6 or Esc returns keyboard ownership.
            self.chrome_focus.is_some(),
        )
    }

    /// Whether the terminal owns **platform text input** right now:
    /// [`Self::terminal_content_owns_keyboard`] plus the shell focus handle
    /// actually being focused in this window. Mirrors the predicate main.rs
    /// passes as `focused` to `terminal_input_state`, so the keydown path and
    /// the `EntityInputHandler` path agree on who owns text.
    fn terminal_owns_text_input(&self, window: &Window) -> bool {
        self.terminal_content_owns_keyboard() && self.focus.is_focused(window)
    }

    /// Whether the Saved Sessions tree inline rename currently owns platform
    /// text input (IME commits / platform paste) in this main window. The
    /// keydown path is handled separately by `handle_saved_rename_key`; this
    /// predicate only opens the commit-only platform text path for the draft.
    fn saved_rename_owns_text_input(&self, window: &Window) -> bool {
        self.tool_kind.is_none()
            && self.saved_rename.is_some()
            && self.focus.is_focused(window)
            && self.state.layout().contains(DockPanel::Sessions)
    }

    /// Whether the serial HEX-send input owns platform text input in this main
    /// window (IME commits / platform paste). Mirrors the key-routing fence:
    /// only while the strip + HEX block are visible, the input is focused, and
    /// no modal / Quick Connect / popup / chrome ring owns the window.
    fn serial_hex_owns_text_input(&self, window: &Window) -> bool {
        self.tool_kind.is_none()
            && self.serial_hex_focused
            && self.state.serial_advanced.visible
            && self.state.serial_advanced.hex_display
            && self.focus.is_focused(window)
            && !self.window_close_prompt_visible()
            && !self.panel_gesture_active()
            && self.split_drag.is_none()
            && !self.text_menu.is_open()
            && !self.close_tabs_confirm_active()
            && !self.state.mcp_consent_visible
            && !self.quick_commands_modal_active()
            && !self.sftp_keyboard_active()
            && !self.text_prompt_active()
            && !self.confirm_prompt_active()
            && !self.about_active()
            && self.popup.is_none()
            && self.chrome_focus.is_none()
            && !self.state.quick_connect.visible
            && ![
                ToolWindowKind::Auth,
                ToolWindowKind::KnownHosts,
                ToolWindowKind::Proxies,
                ToolWindowKind::ThemeManager,
                ToolWindowKind::PrivateKeys,
                ToolWindowKind::SessionEditor,
                ToolWindowKind::FolderEditor,
                ToolWindowKind::Find,
                ToolWindowKind::SessionsManager,
                ToolWindowKind::Logging,
                ToolWindowKind::Settings,
            ]
            .iter()
            .any(|kind| self.surface_active(*kind))
    }

    /// Stage E / E5: whether this entity is an independent tool window that
    /// currently owns platform text input. A tool window is a commit-only text
    /// surface: WM_CHAR / WM_IME_CHAR / an IME result string / platform paste is
    /// delivered by the OS to the registered `ElementInputHandler` (installed in
    /// `render_tool`) and then routed into the active tool's own key/text
    /// handler, exactly like a typed character keydown. The main terminal's
    /// `ImeCommitAdapter` / Host `send_active_terminal_input` path is never used
    /// from a tool window.
    pub(crate) fn tool_owns_text_input(&self, window: &Window) -> bool {
        self.tool_kind.is_some() && self.focus.is_focused(window)
    }

    /// Main-window (non-native-tool-window) Settings text fields. The normal
    /// release path hosts Settings in its own native window, where
    /// `tool_owns_text_input` routes commits; this fallback keeps embedded
    /// Settings number/MCP fields working with real platform paste and IME
    /// commits as well.
    fn settings_inline_text_owns_input(&self, window: &Window) -> bool {
        self.tool_kind.is_none()
            && self.settings_dialog.open
            && self.focus.is_focused(window)
            && (self.settings_dialog.number_focus.is_some()
                || self.settings_dialog.mcp_focus.is_some())
    }

    /// Route platform-committed text (paste / IME result) to an embedded
    /// Settings field through the same synthetic `ime-commit` keydown used by
    /// native tool windows and by the plugin prompt path.
    fn route_settings_committed_text(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if text.is_empty() || !self.settings_inline_text_owns_input(window) {
            return;
        }
        self.ime.set_accepts_text(false);
        let committed = KeyDownEvent {
            keystroke: gpui::Keystroke {
                modifiers: gpui::Modifiers::default(),
                key: "ime-commit".to_owned(),
                key_char: Some(text.to_owned()),
            },
            is_held: false,
            prefer_character_input: false,
        };
        self.on_key_down(&committed, window, cx);
    }

    /// Feed platform-committed text (IME commit, `WM_IME_CHAR`, direct
    /// `WM_CHAR`, platform paste) into the active tool's key handler.
    ///
    /// The synthetic keydown carries the committed string in `key_char` with no
    /// modifiers and a non-special key name, so every tool's existing
    /// "printable text" branch appends it to whichever of its own buffers
    /// currently has focus (Find query, Session Editor field, Auth prompt, SFTP
    /// chmod/prompt, ...). Shortcut/cancel keys (Enter/Esc/arrows) can never be
    /// produced by this path because the key name is `ime-commit`.
    fn route_tool_committed_text(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if text.is_empty() || self.tool_kind.is_none() {
            return;
        }
        let ev = KeyDownEvent {
            keystroke: gpui::Keystroke {
                modifiers: gpui::Modifiers::default(),
                key: "ime-commit".to_owned(),
                key_char: Some(text.to_owned()),
            },
            is_held: false,
            prefer_character_input: false,
        };
        self.on_key_down(&ev, window, cx);
    }

    /// Whether the workspace currently paints at least one Host terminal
    /// frame. Terminal slots are always stored so the next visible render
    /// picks up the newest frame, but installing one only requests a redraw
    /// when a frame can actually be seen: Quick Connect covering the
    /// workspace, a no-tabs workspace and tool windows never show it, and a
    /// redraw there would repaint the whole window for nothing.
    fn terminal_frame_visible(&self) -> bool {
        if self.tool_kind.is_some() {
            return false;
        }
        if self.state.split.is_split() {
            let focused_pane = self.state.split.focused_leaf().map(|leaf| leaf.pane_id);
            return self.state.split.leaves.iter().any(|leaf| {
                let leaf_focused = focused_pane == Some(leaf.pane_id);
                let covered_by_quick_connect = leaf_focused && self.state.quick_connect.visible;
                !covered_by_quick_connect && (leaf.is_terminal() || leaf.is_new_tab())
            });
        }
        matches!(
            self.state.workspace_content(),
            WorkspaceContent::Terminal { .. }
        )
    }

    pub fn set_terminal_slot(&mut self, slot: TerminalSlot, cx: &mut Context<Self>) {
        self.terminal = slot;
        if self.terminal_frame_visible() {
            cx.notify();
        }
    }

    /// Install the Host terminal frame for the first non-focused split leaf
    /// (secondary snapshot). [`Self::set_terminal_slot`] carries the focused
    /// leaf's frame. Only displayed while `state.split.is_split()` is true;
    /// when the Host reports no secondary session the binary calls this with
    /// [`TerminalSlot::Empty`].
    pub fn set_terminal_slot_secondary(&mut self, slot: TerminalSlot, cx: &mut Context<Self>) {
        self.terminal_secondary = slot;
        if self.terminal_frame_visible() {
            cx.notify();
        }
    }

    /// Stage F (Q7): install one split leaf's own Host terminal frame, keyed by
    /// its Host `pane_id` (every leaf, focused or not). [`Self::set_terminal_slot`]
    /// still carries the focused leaf's primary frame; non-focused leaves read
    /// their own entry here so 3+ leaves never share the secondary frame.
    /// Passing [`TerminalSlot::Empty`] drops the entry (honest waiting notice).
    pub fn set_terminal_slot_leaf(
        &mut self,
        pane_id: i32,
        slot: TerminalSlot,
        cx: &mut Context<Self>,
    ) {
        if matches!(slot, TerminalSlot::Empty) {
            self.terminal_leaves.remove(&pane_id);
        } else {
            self.terminal_leaves.insert(pane_id, slot);
        }
        if self.terminal_frame_visible() {
            cx.notify();
        }
    }

    /// Stage F (Q7): every split leaf's content viewport `(logical_w,
    /// logical_h, window_scale)`, keyed by Host pane id. Empty unless a real
    /// Host split is being rendered. Read-only (never notifies), so the binary
    /// can poll it every frame without causing a render loop.
    pub fn leaf_viewport_metrics(&self) -> BTreeMap<i32, (f32, f32, f32)> {
        if !self.state.split.is_split() {
            return BTreeMap::new();
        }
        self.leaf_viewport_metrics.borrow().clone()
    }

    /// Secondary-pane terminal content viewport for the binary's
    /// `sync_window_secondary_terminal_size([window_id, columns, rows])`:
    /// `(logical_width, logical_height, window_scale_factor)` of the first
    /// non-focused leaf's content rectangle (below its own tab strip).
    /// Returns `None` unless a real Host split is being rendered; reading it
    /// never notifies, so polling from the binary cannot cause a render loop.
    pub fn secondary_terminal_viewport_metrics(&self) -> Option<(f32, f32, f32)> {
        if !self.state.split.is_split() {
            return None;
        }
        *self.secondary_viewport_metrics.borrow()
    }

    /// Latest terminal viewport in logical pixels as `(width, height)`. Kept
    /// for compatibility; [`Self::terminal_viewport_metrics`] also exposes the
    /// window scale factor needed to derive the Host grid size.
    pub fn terminal_slot_size(&self) -> Option<(f32, f32)> {
        self.viewport_metrics
            .borrow()
            .map(|(width, height, _scale)| (width, height))
    }

    /// Read-only viewport metrics for the binary's Host grid sync:
    /// `(logical_width, logical_height, window_scale_factor)`.
    ///
    /// Recorded during paint by the workspace size probe. The probe only
    /// writes positive sizes, so a minimised/collapsed window never reports
    /// `0x0` over a good measurement. Reading this never calls `cx.notify()`,
    /// so polling it from the binary cannot cause a render loop.
    pub fn terminal_viewport_metrics(&self) -> Option<(f32, f32, f32)> {
        *self.viewport_metrics.borrow()
    }

    /// Release keyboard ownership from the serial HEX-send input while keeping
    /// its local draft for the same tab. Every non-HEX click / popup / dock /
    /// chrome action calls this (or [`Self::reset_serial_hex_input`]) so the
    /// terminal input gate returns to its normal owner.
    pub(crate) fn clear_serial_hex_focus(&mut self) -> bool {
        let had = self.serial_hex_focused;
        self.serial_hex_focused = false;
        had
    }

    /// Give keyboard ownership to the serial HEX-send input from a mouse
    /// click. F6 chrome focus, dock/panel traversal, an armed menu bar, an
    /// open popup and any text context menu are released first; otherwise the
    /// root key router and `serial_hex_owns_text_input` would keep routing to
    /// the previous owner after the input looks focused.
    fn focus_serial_hex_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut changed = claim_serial_hex_keyboard(
            &mut self.chrome_focus,
            &mut self.dock_focus,
            &mut self.panel_focus,
            &mut self.menu_bar,
            &mut self.alt_mnemonics_held,
            &mut self.popup,
        );
        if self.text_menu.is_open() {
            self.text_menu.close();
            changed = true;
        }
        self.focus.focus(window, cx);
        if self.serial_hex_tab_id.is_none() {
            self.serial_hex_tab_id = self.state.active_tab.clone();
        }
        if !self.serial_hex_focused {
            self.serial_hex_caret = text_edit::Caret::end_of(&self.serial_hex_draft);
        }
        if !self.serial_hex_focused {
            changed = true;
        }
        self.serial_hex_focused = true;
        self.ime.set_accepts_text(false);
        if self.ime_preedit.clear() {
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }

    /// Drop the tab-scoped serial HEX draft, caret/selection and focus. Called
    /// when the active tab changes, the strip leaves serial/HEX display, or a
    /// page-switching intent is dispatched.
    fn reset_serial_hex_input(&mut self) {
        self.serial_hex_focused = false;
        self.serial_hex_draft.clear();
        self.serial_hex_caret = text_edit::Caret::default();
        self.serial_hex_tab_id = None;
        self.serial_hex_last_send = None;
    }

    pub fn focus_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // S4: returning to the terminal always leaves the chrome roving ring.
        self.chrome_focus = None;
        if self.clear_serial_hex_focus() {
            cx.notify();
        }
        window.focus(&self.focus, cx);
    }

    /// Hand keyboard ownership to a D40 dock panel (SFTP / Transfers). The
    /// panel's click handlers call this; `on_key_down` then consumes every
    /// dock key so nothing leaks into the terminal behind the dock, and the
    /// terminal loses platform text-input ownership. Idempotent: notifies only
    /// when the focus actually changes.
    pub(crate) fn focus_dock_panel(&mut self, panel: DockPanel, cx: &mut Context<Self>) {
        // S4: a keyboard-capable dock and the chrome ring never own the
        // keyboard at the same time.
        self.chrome_focus = None;
        let had_serial_hex_focus = self.clear_serial_hex_focus();
        let mut changed = self.dock_focus != Some(panel) || had_serial_hex_focus;
        self.dock_focus = Some(panel);
        // E4: side-dock panels (Sessions / Tunnels) traverse their rendered
        // controls with the `panel_focus` stop list. Clicking inside them hands
        // the keyboard to the panel at its first (or still valid) stop.
        let stops = accessibility::panel_stops(panel, &self.state);
        let valid = self
            .panel_focus
            .as_ref()
            .is_some_and(|stop| stop.panel() == panel && stops.contains(stop));
        if stops.is_empty() {
            if self.panel_focus.take().is_some() {
                changed = true;
            }
        } else if !valid {
            let first = stops.first().cloned();
            if self.panel_focus != first {
                self.panel_focus = first;
                changed = true;
            }
        }
        if changed {
            self.ime.set_accepts_text(false);
            cx.notify();
        }
    }

    /// Live inputs for the terminal pointer→grid mapping.
    ///
    /// Returns `None` unless the workspace is actually showing a real terminal
    /// frame: a `TerminalSlot::Image` with a positive logical size AND
    /// `workspace_content()` being `Terminal` (Quick Connect visible, a new tab
    /// and the no-tabs/empty/waiting states all fail this check). That is the
    /// GPUI counterpart of the Slint terminal `TouchArea` only existing for
    /// interactive terminal content; QC/New/empty states never begin a
    /// selection.
    ///
    /// * columns/rows: the Host-reported viewport grid in `ShellState.status`
    ///   (projection `terminal_viewport_columns/rows`), the same values
    ///   `remote_shell.rs::terminal_cell_at` reads from the window;
    /// * cell size: physical pixels carried by the shown bitmap's slot;
    /// * scale: the window scale factor at event time;
    /// * origin/surface size: the workspace/bitmap rectangle in window logical
    ///   pixels, recorded during paint.
    fn terminal_pointer_metrics(&self, window: &Window) -> Option<TerminalPointerMetrics> {
        let TerminalSlot::Image {
            logical_width,
            logical_height,
            cell_size,
            ..
        } = &self.terminal
        else {
            return None;
        };
        if *logical_width <= 0.0 || *logical_height <= 0.0 {
            return None;
        }
        // `workspace_content` resolves a visible Quick Connect overlay to
        // `QuickConnect`, so a terminal image behind the overlay is not
        // interactive; the explicit overlay check keeps that invariant local.
        if self.state.quick_connect.visible
            || self.close_tabs_confirm_active()
            || self.state.mcp_consent_visible
            || !matches!(
                self.state.workspace_content(),
                WorkspaceContent::Terminal { .. }
            )
        {
            return None;
        }
        let origin = *self.terminal_origin.borrow();
        let (origin_x, origin_y) = origin.unwrap_or((0.0, 0.0));
        let (surface_width, surface_height) = self
            .viewport_metrics
            .borrow()
            .map(|(width, height, _scale)| (width, height))
            .unwrap_or((0.0, 0.0));
        Some(TerminalPointerMetrics {
            columns: self.state.status.cols,
            rows: self.state.status.rows,
            cell_size: *cell_size,
            scale_factor: window.scale_factor(),
            origin: (origin_x, origin_y),
            surface_size: (surface_width, surface_height),
        })
    }

    fn emit_pointer_command(&self, command: TerminalPointerCommand) {
        if let Some(handler) = &self.pointer_handler {
            handler(command);
        }
    }

    /// Forward one Host UI call produced by the platform input handler (IME
    /// commit or platform paste) to the binary's sink. No Host call is sent
    /// when no sink is installed.
    fn emit_ime_call(&self, method: &'static str, args: serde_json::Value) {
        if let Some(handler) = &self.ime_handler {
            handler(method, args);
        }
    }

    /// Window-space logical position → workspace-local logical position (the
    /// origin the pointer→grid mapping subtracts; the scrollbar geometry is
    /// relative to the same workspace top-left).
    fn terminal_local_position(&self, window_position: (f32, f32)) -> (f32, f32) {
        let origin = *self.terminal_origin.borrow();
        let (origin_x, origin_y) = origin.unwrap_or((0.0, 0.0));
        (window_position.0 - origin_x, window_position.1 - origin_y)
    }

    /// Overlay scrollbar geometry for the shown terminal workspace (single
    /// pane). `None` when the split workspace is active (its leaves share the
    /// focused snapshot but have their own layout; no overlay is drawn there),
    /// when Quick Connect / the close-tabs confirmation is covering the
    /// terminal, when no real terminal bitmap is shown, when the workspace has
    /// not been measured yet, or when the Host reports no scrollback
    /// (`terminal_scrollback_lines <= viewport rows`).
    fn terminal_scrollbar_geometry(&self) -> Option<ScrollbarGeometry> {
        if self.state.split.is_split()
            || self.state.quick_connect.visible
            || self.close_tabs_confirm_active()
            || self.state.mcp_consent_visible
            || !matches!(
                self.state.workspace_content(),
                WorkspaceContent::Terminal { .. }
            )
        {
            return None;
        }
        let TerminalSlot::Image {
            logical_width,
            logical_height,
            ..
        } = &self.terminal
        else {
            return None;
        };
        if *logical_width <= 0.0 || *logical_height <= 0.0 {
            return None;
        }
        let (width, height) = self.viewport_metrics.borrow().map(|(w, h, _)| (w, h))?;
        scrollbar_geometry(
            (width, height),
            i32::from(self.state.status.rows),
            self.state.terminal_scrollback_lines,
            self.state.terminal_scroll_offset,
        )
    }

    /// Emit a scrollbar target line, suppressing consecutive duplicates (a
    /// drag move that does not change the rounded line would otherwise make the
    /// Host report a misleading "already at top" status on every event).
    fn emit_scrollbar_line(&mut self, line: u32) {
        if self.scrollbar_emitted_line == Some(line) {
            return;
        }
        self.scrollbar_emitted_line = Some(line);
        self.emit_pointer_command(TerminalPointerCommand::ScrollToLine {
            line,
            pane_id: None,
        });
    }

    /// Emit a split-leaf scrollbar target line: identical dedup to
    /// [`Self::emit_scrollbar_line`], but scoped to `pane_id` so the Host
    /// scrolls that leaf's own session (`scroll_pane_terminal_to_line_fast`)
    /// without moving focus.
    fn emit_pane_scrollbar_line(&mut self, pane_id: i32, line: u32) {
        if self.scrollbar_emitted_line == Some(line) {
            return;
        }
        self.scrollbar_emitted_line = Some(line);
        self.emit_pointer_command(TerminalPointerCommand::ScrollToLine {
            line,
            pane_id: Some(pane_id),
        });
    }

    /// Overlay scrollbar geometry for one split leaf, relative to the leaf's
    /// content viewport, plus the window-space logical origin of that viewport
    /// (what pointer positions are made relative to for hit-testing/dragging).
    fn split_leaf_scrollbar(
        &self,
        leaf: &SplitLeaf,
        area: SplitArea,
    ) -> Option<(ScrollbarGeometry, (f32, f32))> {
        let focused = self
            .state
            .split
            .focused_leaf()
            .is_some_and(|focused| focused.pane_id == leaf.pane_id);
        // While the Quick Connect layer covers the focused leaf, its overlay
        // scrollbar is not painted and captures no pointer presses: the layer
        // owns that area (focus/selection handlers behind it must not run).
        if !split_leaf_scrollbar_present(focused, self.state.quick_connect.visible) {
            return None;
        }
        let banner_h = split_leaf_sync_banner_h(&self.state.sync_input, leaf, focused);
        let content = split_workspace::leaf_content_area_with_banner(
            leaf,
            area,
            split_workspace::SPLIT_TABBAR_H,
            banner_h,
        );
        let geometry = split_workspace::leaf_scrollbar_geometry(leaf, content)?;
        Some((geometry, (content.x, content.y)))
    }

    /// Capture-phase left press in the split workspace: if it lands on a
    /// leaf's overlay scrollbar, arm the drag for that pane and emit the target
    /// line. Returns `true` when the press was claimed (propagation stopped).
    fn on_split_scrollbar_down(&mut self, ev: &MouseDownEvent, cx: &mut Context<Self>) -> bool {
        if ev.button != MouseButton::Left || self.split_drag.is_some() {
            return false;
        }
        let Some(area) = *self.split_area.borrow() else {
            return false;
        };
        let position = (ev.position.x.as_f32(), ev.position.y.as_f32());
        let leaves: Vec<SplitLeaf> = self.state.split.leaves.clone();
        for leaf in &leaves {
            let Some((geometry, origin)) = self.split_leaf_scrollbar(leaf, area) else {
                continue;
            };
            let local_x = position.0 - origin.0;
            let local_y = position.1 - origin.1;
            if !geometry.hit(local_x, local_y) {
                continue;
            }
            let on_thumb = geometry.on_thumb(local_y);
            if let Some(line) = self.scrollbar.mouse_down(&geometry, local_x, local_y) {
                self.scrollbar_emitted_line = None;
                self.split_scrollbar_pane = Some(leaf.pane_id);
                self.split_scrollbar_origin = Some(origin);
                // A thumb press keeps the grab offset (the line does not change
                // until a move); a bare-track click jumps at once.
                if !on_thumb {
                    self.emit_pane_scrollbar_line(leaf.pane_id, line);
                }
                cx.stop_propagation();
                return true;
            }
        }
        false
    }

    /// URL under a window-space logical position in the current snapshot's
    /// detected links (viewport cell → [`LinkSpan`]).
    fn link_at_window_position(
        &self,
        metrics: &TerminalPointerMetrics,
        position: (f32, f32),
    ) -> Option<String> {
        let (column, row) = metrics.grid_cell(position)?;
        let TerminalSlot::Image { links, .. } = &self.terminal else {
            return None;
        };
        crate::terminal_links::link_at(links, column, row).map(|link| link.url.clone())
    }

    /// Run the configured "paste" click action (middle click / right click
    /// policy `Paste`): identical Host path to Ctrl+V and platform paste —
    /// `paste_text_into_terminal([clipboard_text])`, falling back to the Host
    /// buffer call `paste_terminal_clipboard([])` when the OS clipboard has no
    /// text. The view never writes bytes to the PTY itself.
    fn paste_terminal_clipboard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_terminal(window, cx);
        self.ime.set_accepts_text(false);
        let text = cx.read_from_clipboard().and_then(|item| item.text());
        let (method, args) = paste_ui_call(text.as_deref());
        self.emit_ime_call(method, args);
    }

    /// Left button pressed on the terminal workspace while a real terminal
    /// frame is shown. Like the Slint `surface_touch`, this focuses the
    /// terminal and starts a selection (Host `selection-begin`). The handler is
    /// only attached to the workspace element for the shown-image case, and it
    /// claims the press by stopping propagation so no other element reacts to
    /// it. A left press that starts elsewhere (tab, dock, status bar, QC
    /// overlay) never reaches this handler and never arms the pointer state.
    fn on_terminal_pointer_down(
        &mut self,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.clear_serial_hex_focus() {
            cx.notify();
        }
        // Clicking the terminal moves keyboard ownership back from an SFTP /
        // Transfers dock panel.
        let had_chrome_focus = self.chrome_focus.take().is_some();
        if self.dock_focus.take().is_some() || had_chrome_focus {
            cx.notify();
        }
        let Some(metrics) = self.terminal_pointer_metrics(window) else {
            return;
        };
        cx.stop_propagation();
        // Slint: `terminal_focus.focus(); root.selection-begin(...)`.
        self.focus_terminal(window, cx);
        let position = (ev.position.x.as_f32(), ev.position.y.as_f32());
        // The overlay scrollbar owns left presses on its track: drag the thumb
        // or click the bare track to jump (Host `scroll_active_terminal_to_line_fast`).
        // It never starts a text selection or sends Begin/Finish.
        if let Some(geometry) = self.terminal_scrollbar_geometry() {
            let (local_x, local_y) = self.terminal_local_position(position);
            if geometry.hit(local_x, local_y) {
                let on_thumb = geometry.on_thumb(local_y);
                if let Some(line) = self.scrollbar.mouse_down(&geometry, local_x, local_y) {
                    self.scrollbar_emitted_line = None;
                    // A thumb press keeps the grab offset and emits nothing by
                    // itself (the Host line does not change); subsequent moves
                    // send the target line. A bare-track click jumps at once.
                    if !on_thumb {
                        self.emit_scrollbar_line(line);
                    }
                    return;
                }
            }
        }
        // Ctrl+click (or Cmd+click, reported as `platform`) on a detected URL
        // opens it in the system browser through GPUI's `open_url`; this does
        // not start a text selection. Both OSC 8 hyperlink regions and
        // plain-text http(s) URLs in the visible snapshot are openable.
        if ev.modifiers.control || ev.modifiers.platform {
            if let Some(url) = self.link_at_window_position(&metrics, position) {
                self.popup = None;
                self.context_link = None;
                cx.open_url(&url);
                return;
            }
        }
        if let Some(command) = self.pointer.mouse_down(Some(&metrics), position) {
            self.emit_pointer_command(command);
        }
    }

    /// Window-level pointer movement while a terminal press is tracked. Slint's
    /// `TouchArea` grabs the mouse, so moves keep extending the selection after
    /// the pointer leaves the terminal area (clamped by the grid mapping).
    /// While the drag is active it owns the pointer: propagation is stopped so
    /// hover/drag handlers elsewhere do not run mid-selection.
    fn on_terminal_pointer_move(
        &mut self,
        ev: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let position = (ev.position.x.as_f32(), ev.position.y.as_f32());
        // Hover feedback for links (OSC 8 + plain text): pointing-hand cursor
        // while the pointer is over a link cell. Independent of any pressed
        // button so plain hover works.
        self.update_link_hover(position, window, cx);
        // Scrollbar drag owns moves while a press is tracked on its track;
        // moves outside the track are allowed and clamp (button grab).
        if self.scrollbar.is_pressed() {
            cx.stop_propagation();
            let (_, local_y) = self.terminal_local_position(position);
            if let Some(line) = self.scrollbar.mouse_move(local_y) {
                self.emit_scrollbar_line(line);
            }
            return;
        }
        if !self.pointer.is_pressed() {
            return;
        }
        cx.stop_propagation();
        let metrics = self.terminal_pointer_metrics(window);
        if let Some(command) = self.pointer.mouse_move(metrics.as_ref(), position) {
            self.emit_pointer_command(command);
        }
    }

    /// Update the hovered-link state for a window-space pointer position and
    /// show the pointing-hand cursor while a link is under the pointer. Called
    /// on every pointer move while a real terminal frame is shown (single-pane
    /// and split focused leaf).
    fn update_link_hover(
        &mut self,
        position: (f32, f32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let link = self
            .terminal_pointer_metrics(window)
            .and_then(|metrics| self.link_at_window_position(&metrics, position));
        if self.hovered_link != link {
            self.hovered_link = link.clone();
            cx.notify();
        }
        // The pointing-hand cursor itself is applied during paint (GPUI only
        // allows `set_window_cursor_style` there): the workspace canvas paint
        // closure reads `hovered_link` and sets it for the frame.
    }

    /// The URL the keyboard "Open Link" shortcut should open: the hovered (or
    /// last right-clicked) link while it is still visible, else the only link
    /// visible in the focused terminal (unambiguous). `None` when there is no
    /// link or several different links are visible and none was pointed at.
    fn keyboard_open_link_target(&self) -> Option<String> {
        let TerminalSlot::Image { links, .. } = &self.terminal else {
            return None;
        };
        if links.is_empty() {
            return None;
        }
        if let Some(url) = self.hovered_link.as_ref().or(self.context_link.as_ref()) {
            if links.iter().any(|link| &link.url == url) {
                return Some(url.clone());
            }
        }
        let mut urls = links.iter().map(|link| link.url.as_str());
        let first = urls.next()?;
        if urls.all(|url| url == first) {
            Some(first.to_owned())
        } else {
            None
        }
    }

    /// Window-level left-button release while a terminal press is tracked.
    /// This is what lets a drag that ends over a dock, the status bar or
    /// outside the window still apply its release cell, finish the selection
    /// and ask for the auto-copy text. Only the release belonging to the
    /// tracked left press is consumed; other buttons and idle releases pass
    /// through untouched.
    fn on_terminal_pointer_up(
        &mut self,
        ev: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if ev.button != MouseButton::Left {
            return;
        }
        // A scrollbar drag/click owns its release: end the drag and consume the
        // event without finishing or auto-copying any terminal selection.
        if self.scrollbar.is_pressed() {
            cx.stop_propagation();
            self.scrollbar.mouse_up();
            self.scrollbar_emitted_line = None;
            return;
        }
        if !self.pointer.is_pressed() {
            return;
        }
        cx.stop_propagation();
        let metrics = self.terminal_pointer_metrics(window);
        let position = (ev.position.x.as_f32(), ev.position.y.as_f32());
        for command in self
            .pointer
            .mouse_up(metrics.as_ref(), position, ev.click_count)
        {
            self.emit_pointer_command(command);
        }
    }

    /// Middle-button press on the shown terminal surface. Policy comes from the
    /// Host-persisted Settings → Terminal value
    /// (`settings_terminal_middle_click_index`): `0` paste through the Host
    /// paste path (same call as Ctrl+V / platform paste), `1` do nothing. The
    /// click claims the event and focuses the terminal; it never starts a text
    /// selection. (Slint had no middle-click handler; this wires the product
    /// setting that was already persisted and projected.)
    fn on_terminal_middle_down(
        &mut self,
        _ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.clear_serial_hex_focus() {
            cx.notify();
        }
        if self.terminal_pointer_metrics(window).is_none() {
            return;
        }
        let had_chrome_focus = self.chrome_focus.take().is_some();
        if self.dock_focus.take().is_some() || had_chrome_focus {
            cx.notify();
        }
        cx.stop_propagation();
        match middle_click_action(self.state.terminal_middle_click_index) {
            TerminalClickAction::Paste => self.paste_terminal_clipboard(window, cx),
            // "Do nothing" still claims the click so it cannot start a text
            // selection or leak to a background handler; ContextMenu is not a
            // valid middle-click action (the Host mapping never produces it).
            TerminalClickAction::Ignore | TerminalClickAction::ContextMenu => {
                self.focus_terminal(window, cx);
            }
        }
    }

    /// Right-button press on the shown terminal surface. Policy comes from
    /// `settings_terminal_right_click_index`: `0` context menu (with an
    /// additional "Open Link" row when the pointer is over a detected URL),
    /// `1` paste through the Host paste path, `2` do nothing. Unknown values
    /// keep the historical context menu.
    fn on_terminal_right_down(
        &mut self,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.clear_serial_hex_focus() {
            cx.notify();
        }
        let Some(metrics) = self.terminal_pointer_metrics(window) else {
            return;
        };
        cx.stop_propagation();
        self.dock_focus = None;
        self.ime.set_accepts_text(false);
        match right_click_action(self.state.terminal_right_click_index) {
            TerminalClickAction::Paste => self.paste_terminal_clipboard(window, cx),
            TerminalClickAction::Ignore => {
                self.popup = None;
                self.context_link = None;
                self.focus_terminal(window, cx);
                cx.notify();
            }
            TerminalClickAction::ContextMenu => {
                let anchor_x = ev.position.x.as_f32();
                let anchor_y = ev.position.y.as_f32();
                self.focus_terminal(window, cx);
                self.context_link = self.link_at_window_position(&metrics, (anchor_x, anchor_y));
                self.popup = Some(PopupMenu::Terminal { anchor_x, anchor_y });
                self.reset_popup_selection();
                cx.notify();
            }
        }
    }

    /// Forward one Host UI call to the binary's action handler without running
    /// any of [`Self::dispatch`]'s view-local side effects (closing a popup,
    /// clearing dock focus, optimistic chrome toggles). The D40
    /// visibility-button drop uses this for the Host
    /// `panel_action([panel, "move-<slot>"])` move intent: a drop must not
    /// dismiss an open menu or toggle local flags, and only the Host may
    /// apply/persist the slot change. No call is sent when no handler is
    /// installed.
    pub(crate) fn emit_host_ui_call(
        &self,
        action: ShellAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(handler) = &self.action_handler {
            let handler = handler.clone();
            handler(action, window, cx);
        }
    }

    /// Apply a user intent. The view-local / optimistic part is applied to the
    /// projection copy immediately (dock toggles, focus mode, tab highlight /
    /// close, Quick Connect overlay + typed text); every intent is also
    /// forwarded to the binary handler so the Host keeps ownership. The next
    /// Host projection replaces the optimistic fields with authoritative data.
    pub fn dispatch(&mut self, action: ShellAction, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(&action, ShellAction::PrepareTabContextMenu { .. }) {
            // Host bookkeeping request sent when a tab context menu opens; the
            // local menu is already showing and must stay open.
            self.clear_serial_hex_focus();
            if let Some(handler) = &self.action_handler {
                let handler = handler.clone();
                handler(action, window, cx);
            }
            return;
        }
        // A click on any other control, a popup/dock/open intent or a page
        // switch releases the serial HEX input's keyboard ownership. Only the
        // HEX Send call itself keeps the input focused for the same tab.
        let serial_hex_send = matches!(
            &action,
            ShellAction::HostUiCall { method, .. } if *method == "serial_hex_send"
        );
        let mut serial_hex_changed = if !serial_hex_send {
            self.clear_serial_hex_focus()
        } else {
            false
        };
        if matches!(
            &action,
            ShellAction::SelectTab { .. }
                | ShellAction::NewTab
                | ShellAction::CloseTab { .. }
                | ShellAction::CloseOtherTabs { .. }
                | ShellAction::CloseLeftTabs { .. }
                | ShellAction::CloseRightTabs { .. }
                | ShellAction::CloseAllTabs
                | ShellAction::CloseDisconnectedTabs
                | ShellAction::ReconnectTab { .. }
                | ShellAction::DisconnectTab { .. }
                | ShellAction::NewLocalTerminal
                | ShellAction::DuplicateActiveTab { .. }
                | ShellAction::OpenSavedSession { .. }
                | ShellAction::OpenSelectedSavedSession
                | ShellAction::QuickConnectSubmit
                | ShellAction::QuickConnectSubmitTarget { .. }
                | ShellAction::QuickConnectFormSubmit
                | ShellAction::OpenQuickConnect
                | ShellAction::CloseQuickConnect
        ) {
            self.reset_serial_hex_input();
            serial_hex_changed = true;
        }
        // Any dispatched intent dismisses whatever menu/context popup is open.
        self.popup = None;
        // S4: any real intent (menu row, tab, stripe, Host call, local prompt,
        // ...) ends the chrome roving-focus session. Keyboard activation of a
        // tab / stripe re-seats the ring on that stop after this dispatch
        // returns (see `activate_chrome_stop`), so arrowing/tabbing continues
        // from the control just used. Mouse-driven clicks simply drop the ring.
        self.chrome_focus = None;
        let toggled_panel = match &action {
            ShellAction::TogglePanel(panel) => Some(*panel),
            _ => None,
        };
        // Phase 16 pending guards for Host round-trips that can be clicked /
        // keyed repeatedly before the next projection arrives:
        //   * conflict resolve / cancel: duplicate calls are swallowed and the
        //     overlay disables every path until the Host answers;
        //   * remote-edit start / save / cancel: one in-flight call at a time.
        if let ShellAction::HostUiCall { method, .. } = &action {
            match *method {
                "resolve_sftp_conflict" | "cancel_sftp_conflict" => {
                    if self.sftp_panel.conflict_pending {
                        return;
                    }
                    self.sftp_panel.begin_conflict_pending(
                        &self.state.sftp.conflict,
                        &self.state.status.status_text,
                    );
                    cx.notify();
                }
                "save_sftp_remote_edit" => {
                    if self.sftp_panel.remote_edit_save_pending {
                        return;
                    }
                    self.sftp_panel
                        .begin_remote_edit_save(&self.state.status.status_text);
                    cx.notify();
                }
                "cancel_sftp_remote_edit" => {
                    self.sftp_panel.clear_remote_edit_save_pending();
                    self.sftp_panel.clear_remote_edit_start_pending();
                }
                "start_sftp_remote_edit" => {
                    if self.sftp_panel.remote_edit_start_pending {
                        return;
                    }
                    self.sftp_panel
                        .begin_remote_edit_start(&self.state.status.status_text);
                    cx.notify();
                }
                _ => {}
            }
        }
        // Keyboard ownership follows focus: any non-Host intent (clicking a
        // tab / saved session / tunnel / menu item, opening a local prompt) or
        // a toggle of another panel moves it away from the SFTP/Transfers
        // dock. Row/button clicks inside those docks are `HostUiCall`s and
        // their handlers set `dock_focus` explicitly. `TogglePanel` is handled
        // after `apply_local` below so it can follow the new visibility.
        if toggled_panel.is_none() && !matches!(action, ShellAction::HostUiCall { .. }) {
            self.dock_focus = None;
            // A non-dock intent (tab, menu item, local dialog, ...) also closes
            // an open local SFTP prompt/confirm; the SFTP prompt submit path is
            // a `HostUiCall` and closes the prompt itself.
            self.sftp_panel.close_local_dialog();
        }
        match &action {
            ShellAction::MinimizeWindow => {
                window.minimize_window();
                return;
            }
            ShellAction::ToggleMaximizeWindow => {
                window.zoom_window();
                return;
            }
            ShellAction::CloseWindow => {
                // Task-48 / B2: route the in-window close intent through the
                // same native-close confirmation path as the OS titlebar X.
                // The binary owns that decision. Without a handler (unit tests)
                // keep the historical direct close.
                if let Some(handler) = &self.action_handler {
                    let handler = handler.clone();
                    handler(action, window, cx);
                } else {
                    window.remove_window();
                }
                return;
            }
            ShellAction::ToggleFullScreen => {
                window.toggle_fullscreen();
                return;
            }
            ShellAction::About => {
                self.about_visible = true;
                self.ime.set_accepts_text(false);
                cx.notify();
                return;
            }
            ShellAction::CloseAbout => {
                self.about_visible = false;
                cx.notify();
                return;
            }
            ShellAction::OpenSettings => {
                // Task-48 / D47: with a binary action handler attached, Settings
                // opens as an independent native OS tool window (the binary
                // owns its lifecycle). Without one (isolated view tests) keep
                // the historical in-shell overlay fallback.
                if let Some(handler) = &self.action_handler {
                    let handler = handler.clone();
                    handler(ShellAction::OpenSettings, window, cx);
                } else {
                    self.settings_dialog.open = true;
                    self.ime.set_accepts_text(false);
                    cx.notify();
                }
                return;
            }
            ShellAction::OpenSessionsManager => {
                self.popup = None;
                // Stage D / S1: with a binary action handler attached the
                // Sessions Manager opens as an independent native OS tool
                // window (the binary owns its lifecycle). Isolated view tests
                // (no handler) keep the historical in-shell overlay.
                if let Some(handler) = &self.action_handler {
                    let handler = handler.clone();
                    handler(ShellAction::OpenSessionsManager, window, cx);
                } else {
                    self.open_sessions_manager(cx);
                }
                return;
            }
            ShellAction::OpenFind => {
                self.popup = None;
                // Stage D / S1: same native-tool-window routing as Settings.
                if let Some(handler) = &self.action_handler {
                    let handler = handler.clone();
                    handler(ShellAction::OpenFind, window, cx);
                } else {
                    self.find_dialog.open_seeded(&self.state.find);
                    self.ime.set_accepts_text(false);
                    cx.notify();
                }
                return;
            }
            ShellAction::OpenShortcuts => {
                self.popup = None;
                // Native modeless Keyboard Shortcuts window (binary-owned
                // lifecycle). Settings forwards the same action from inside
                // its own tool window.
                if let Some(handler) = &self.action_handler {
                    let handler = handler.clone();
                    handler(ShellAction::OpenShortcuts, window, cx);
                }
                return;
            }
            ShellAction::OpenPluginsManager => {
                self.popup = None;
                // Native Plugin Manager window (binary-owned lifecycle;
                // Shell-local open state on the tool window itself).
                if let Some(handler) = &self.action_handler {
                    let handler = handler.clone();
                    handler(ShellAction::OpenPluginsManager, window, cx);
                }
                return;
            }
            // Terminal context menu "Open Link" (shown only when the
            // right-click landed on a detected http(s) URL). Local-only: GPUI
            // hands the URL to the OS default browser; the Host is not
            // involved and no session bytes are sent.
            ShellAction::OpenTerminalLink { url } => {
                self.popup = None;
                self.context_link = None;
                if !url.trim().is_empty() {
                    cx.open_url(url.trim());
                }
                cx.notify();
                return;
            }
            // Stage D / S1: local "Don't ask again" checkbox of the non-last
            // window close confirmation. No Host call of its own: the value
            // travels in `ConfirmCloseWindow { dont_ask }` ->
            // `confirm_close_window([window_id, dont_ask])`, and the Host
            // persists `confirm_close_session = false` when it is true.
            ShellAction::SetCloseWindowDontAsk { value } => {
                if !self.owns_tool_overlay(ToolWindowKind::WindowClose)
                    || !self.state.flags.close_window_confirm_visible
                {
                    return;
                }
                if self.window_close_dont_ask != *value {
                    self.window_close_dont_ask = *value;
                    cx.notify();
                }
                return;
            }
            ShellAction::RenameFolderPrompt { id, name } => {
                // Saved Sessions tree Rename… edits the row label in place
                // (Enter / blur commits to the Host, Esc cancels).
                self.start_saved_rename(id, name, window, cx);
                return;
            }
            ShellAction::RenameSessionPrompt { id, name } => {
                self.start_saved_rename(id, name, window, cx);
                return;
            }
            ShellAction::RenameTabPrompt { id, name } => {
                // Same local 380px text prompt as New Folder / Rename Folder /
                // Rename Session, seeded with the tab title shown in the strip.
                // Submitting sends Host `rename_tab([id, trimmed])`; the title
                // is not patched here, it follows the next Host projection.
                self.text_prompt = Some(TextPrompt {
                    kind: TextPromptKind::RenameTab { id: id.clone() },
                    value: name.clone(),
                });
                self.text_prompt_focus = TextPromptFocus::Field;
                self.ime.set_accepts_text(false);
                cx.notify();
                return;
            }
            ShellAction::DeleteFolderPrompt { id, name } => {
                self.confirm_prompt = Some(ConfirmPrompt {
                    kind: ConfirmKind::DeleteFolder { id: id.clone() },
                    title: "Delete Folder",
                    message: shell_fmt(
                        "Delete folder `{0}` and everything inside it? This cannot be undone.",
                        &[name.as_str()],
                    ),
                    confirm_label: "Delete Folder",
                });
                self.confirm_prompt_focus = DestructiveConfirmFocus::Cancel;
                self.ime.set_accepts_text(false);
                cx.notify();
                return;
            }
            ShellAction::DeleteSessionPrompt { id, name } => {
                self.confirm_prompt = Some(ConfirmPrompt {
                    kind: ConfirmKind::DeleteSession { id: id.clone() },
                    title: "Delete Saved Session",
                    message: shell_fmt(
                        "Delete saved session `{0}`? This cannot be undone.",
                        &[name.as_str()],
                    ),
                    confirm_label: "Delete Session",
                });
                self.confirm_prompt_focus = DestructiveConfirmFocus::Cancel;
                self.ime.set_accepts_text(false);
                cx.notify();
                return;
            }
            ShellAction::CancelNewFolder => {
                self.text_prompt = None;
                cx.notify();
                return;
            }
            ShellAction::CancelPrompt => {
                self.text_prompt = None;
                self.confirm_prompt = None;
                cx.notify();
                return;
            }
            ShellAction::ConfirmPrompt => {
                let Some(prompt) = self.confirm_prompt.take() else {
                    return;
                };
                self.ime.set_accepts_text(false);
                match prompt.kind {
                    ConfirmKind::DeleteFolder { id } => {
                        self.dispatch(
                            ShellAction::HostUiCall {
                                method: "delete_saved_folder",
                                args: vec![HostArg::Str(id)],
                            },
                            window,
                            cx,
                        );
                    }
                    ConfirmKind::DeleteSession { id } => {
                        self.dispatch(
                            ShellAction::SelectSavedSession { id: id.clone() },
                            window,
                            cx,
                        );
                        self.dispatch(
                            ShellAction::HostUiCall {
                                method: "delete_selected_saved_session",
                                args: Vec::new(),
                            },
                            window,
                            cx,
                        );
                    }
                }
                cx.notify();
                return;
            }
            ShellAction::DuplicateSavedSession { id } => {
                self.dispatch(
                    ShellAction::SelectSavedSession { id: id.clone() },
                    window,
                    cx,
                );
                self.dispatch(
                    ShellAction::HostUiCall {
                        method: "duplicate_selected_saved_session",
                        args: Vec::new(),
                    },
                    window,
                    cx,
                );
                return;
            }
            ShellAction::OpenSavedInNewTab { id } => {
                self.dispatch(
                    ShellAction::SelectSavedSession { id: id.clone() },
                    window,
                    cx,
                );
                self.dispatch(
                    ShellAction::HostUiCall {
                        method: "open_selected_saved_session_in_new_tab",
                        args: Vec::new(),
                    },
                    window,
                    cx,
                );
                return;
            }
            ShellAction::EditSavedSession { id } => {
                self.dispatch(
                    ShellAction::SelectSavedSession { id: id.clone() },
                    window,
                    cx,
                );
                self.dispatch(
                    ShellAction::HostUiCall {
                        method: "load_selected_saved_session_into_editor",
                        args: Vec::new(),
                    },
                    window,
                    cx,
                );
                return;
            }
            ShellAction::UpdateSavedFromActive { id } => {
                self.dispatch(
                    ShellAction::SelectSavedSession { id: id.clone() },
                    window,
                    cx,
                );
                self.dispatch(
                    ShellAction::HostUiCall {
                        method: "update_selected_saved_session_from_active",
                        args: Vec::new(),
                    },
                    window,
                    cx,
                );
                return;
            }
            ShellAction::CreateRootFolder { .. } => {
                self.text_prompt = None;
            }
            // Task-48 / B2: cancel the Shell-local last-window quit prompt
            // locally, then fall through so the binary's action handler clears
            // its close-request guard for this window.
            ShellAction::CancelQuitWindow => {
                self.window_close_quit_prompt = None;
                cx.notify();
            }
            _ => {}
        }
        let active_tab_before = self.state.active_tab.clone();
        let changed = self.state.apply_local(&action);
        if self.state.active_tab != active_tab_before {
            self.reset_serial_hex_input();
            serial_hex_changed = true;
        }
        // A local layout change (focus mode, sidebar / panel toggle) can hide
        // the Sessions dock; an inline rename cannot outlive its editor.
        if self.saved_rename.is_some() && !self.state.layout().contains(DockPanel::Sessions) {
            self.end_saved_rename(cx);
        }
        let mut focus_changed = false;
        if let Some(panel) = toggled_panel {
            if self.state.panel_visible(panel) {
                if self.dock_focus != Some(panel) {
                    self.dock_focus = Some(panel);
                    self.ime.set_accepts_text(false);
                    focus_changed = true;
                }
                // E4: a keyboard-opened side dock (Sessions / Tunnels) starts at
                // its first traversal stop; the bottom docks keep their own
                // handlers and `panel_focus` stays for them.
                let stops = accessibility::panel_stops(panel, &self.state);
                if !stops.is_empty() {
                    let valid = self
                        .panel_focus
                        .as_ref()
                        .is_some_and(|stop| stop.panel() == panel && stops.contains(stop));
                    if !valid {
                        let first = stops.first().cloned();
                        if self.panel_focus != first {
                            self.panel_focus = first;
                            focus_changed = true;
                        }
                    }
                }
            } else if self.dock_focus == Some(panel) {
                self.dock_focus = None;
                self.panel_focus = None;
                focus_changed = true;
            } else if self
                .panel_focus
                .as_ref()
                .is_some_and(|stop| stop.panel() == panel)
            {
                self.panel_focus = None;
                focus_changed = true;
            }
        }
        // The handler runs inside this entity's update lease. Hand it the
        // concrete target instead of a bare Submit that would force it to read
        // the view back (which GPUI rejects as a re-entrant entity read).
        let action = action_for_handler(action, &self.state);
        if let Some(handler) = &self.action_handler {
            let handler = handler.clone();
            handler(action, window, cx);
        }
        if changed || focus_changed || serial_hex_changed {
            cx.notify();
        }
    }

    /// S4 / Stage D: leave the chrome roving-focus ring and give the keyboard
    /// back to the terminal. Nothing is dispatched and no Host call is made;
    /// returns true when a focused stop was actually released.
    fn leave_chrome_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let had = self.chrome_focus.take().is_some();
        if had {
            self.ime.set_accepts_text(false);
            self.focus_terminal(window, cx);
            cx.notify();
        }
        had
    }

    /// S4: rove Left/Right/Up/Down inside the focused stop's region (wrapping
    /// at the region boundary, never crossing into another region).
    fn rove_chrome_focus(
        &mut self,
        stops: &[accessibility::ChromeStop],
        current: &accessibility::ChromeStop,
        delta: isize,
        cx: &mut Context<Self>,
    ) {
        if let Some(next) = accessibility::chrome_step_in_region(stops, current, delta) {
            if &next != current || self.chrome_focus.as_ref() != Some(&next) {
                self.chrome_focus = Some(next);
                cx.notify();
            }
        }
    }

    /// Activate one enabled connection-toolbar button from the keyboard ring
    /// (F6 / Tab + Enter / Space). Mirrors the mouse path: the four action
    /// buttons dispatch the same `ShellAction`s; Character Encoding opens its
    /// dropdown anchored under the button recorded by the paint probe. Disabled
    /// buttons are never stops and also guard here. The ring is re-seated after
    /// a Host-backed action unless the projection/overlay takes the keyboard.
    fn activate_connection_toolbar(
        &mut self,
        action: ConnectionToolbarAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_serial_hex_focus();
        if !action.enabled(&self.state) {
            return;
        }
        match action {
            ConnectionToolbarAction::Encoding => {
                self.ime.set_accepts_text(false);
                let (anchor_x, anchor_y) = (*self.toolbar_encoding_anchor.borrow()).unwrap_or((
                    accessibility::keyboard_menu_anchor_x(TopMenu::File),
                    MENU_BAR_H + CONNECTION_TOOLBAR_H + 2.0,
                ));
                self.chrome_focus = None;
                self.popup = Some(PopupMenu::Encoding { anchor_x, anchor_y });
                self.reset_popup_selection();
                cx.notify();
            }
            ConnectionToolbarAction::NewConnection => {
                self.dispatch(ShellAction::OpenQuickConnect, window, cx);
                // OpenQuickConnect takes the keyboard (Quick Connect overlay).
                self.chrome_focus = None;
                self.ime.set_accepts_text(false);
                cx.notify();
            }
            ConnectionToolbarAction::Disconnect => {
                self.dispatch(ShellAction::DisconnectActiveSession, window, cx);
                if self.menu_mnemonics_allowed() && action.enabled(&self.state) {
                    self.chrome_focus = Some(accessibility::ChromeStop::Toolbar(action));
                }
                self.ime.set_accepts_text(false);
                cx.notify();
            }
            ConnectionToolbarAction::Reconnect => {
                self.dispatch(ShellAction::ReconnectActiveSession, window, cx);
                if self.menu_mnemonics_allowed() && action.enabled(&self.state) {
                    self.chrome_focus = Some(accessibility::ChromeStop::Toolbar(action));
                }
                self.ime.set_accepts_text(false);
                cx.notify();
            }
            ConnectionToolbarAction::SaveSession => {
                self.dispatch(ShellAction::SaveActiveConnectionAsSession, window, cx);
                if self.menu_mnemonics_allowed() && action.enabled(&self.state) {
                    self.chrome_focus = Some(accessibility::ChromeStop::Toolbar(action));
                }
                self.ime.set_accepts_text(false);
                cx.notify();
            }
        }
    }

    /// S4: activate the focused chrome stop (Enter / Space).
    ///
    /// * a menu title opens that top-level menu and keeps the title marked
    ///   underneath, so Escape from the popup returns to the menu bar;
    /// * a tab selects it and the ring stays on it (roving continues);
    /// * `+` opens a new tab and the ring stays on `+`;
    /// * a tool-stripe button mirrors the real click (`TogglePanel`); opening
    ///   SFTP/Transfers lets the panel take the keyboard with its own Tab/arrow
    ///   contract (the ring is released, exactly as on click).
    fn activate_chrome_stop(
        &mut self,
        stop: accessibility::ChromeStop,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use accessibility::ChromeStop;
        match stop.clone() {
            ChromeStop::TopMenu(menu) => {
                self.open_top_menu_from_keyboard(menu, cx);
            }
            ChromeStop::Toolbar(action) => {
                self.activate_connection_toolbar(action, window, cx);
            }
            ChromeStop::Tab { id } => {
                if self.state.tabs.iter().any(|tab| tab.id == id) {
                    self.dispatch(ShellAction::SelectTab { tab_id: id }, window, cx);
                    if self.menu_mnemonics_allowed() {
                        self.chrome_focus = Some(stop);
                    }
                    self.ime.set_accepts_text(false);
                    cx.notify();
                }
            }
            ChromeStop::NewTab => {
                self.dispatch(ShellAction::NewTab, window, cx);
                if self.menu_mnemonics_allowed() {
                    self.chrome_focus = Some(stop);
                }
                self.ime.set_accepts_text(false);
                cx.notify();
            }
            ChromeStop::SplitTab { pane_id, id } => {
                // Every split leaf owns its own tab strip (Stage E / E4). Select
                // the tab and, when it belongs to another leaf, first move the
                // Host focus there so the tab is the focused leaf's active tab.
                let leaf = self
                    .state
                    .split
                    .leaves
                    .iter()
                    .find(|leaf| leaf.pane_id == pane_id);
                let Some(leaf) = leaf else {
                    return;
                };
                if !leaf.contains_tab(&id) {
                    return;
                }
                if !leaf.focused {
                    self.dispatch(
                        ShellAction::HostUiCall {
                            method: "focus_split_pane",
                            args: vec![HostArg::Int(i64::from(pane_id))],
                        },
                        window,
                        cx,
                    );
                }
                self.dispatch(ShellAction::SelectTab { tab_id: id.clone() }, window, cx);
                if self.menu_mnemonics_allowed() {
                    self.chrome_focus = Some(stop);
                }
                self.ime.set_accepts_text(false);
                cx.notify();
            }
            ChromeStop::SplitNewTab { pane_id } => {
                // Per-leaf `+`: move the Host focus to that leaf, then open a
                // new tab in it (exactly like the per-leaf mouse path).
                if let Some(leaf) = self
                    .state
                    .split
                    .leaves
                    .iter()
                    .find(|leaf| leaf.pane_id == pane_id)
                {
                    if !leaf.focused {
                        self.dispatch(
                            ShellAction::HostUiCall {
                                method: "focus_split_pane",
                                args: vec![HostArg::Int(i64::from(pane_id))],
                            },
                            window,
                            cx,
                        );
                    }
                    self.dispatch(ShellAction::NewTab, window, cx);
                    if self.menu_mnemonics_allowed() {
                        self.chrome_focus = Some(stop);
                    }
                    self.ime.set_accepts_text(false);
                    cx.notify();
                }
            }
            ChromeStop::StatusSync => {
                // Real Host action: stop the sync group, or dismiss a residual
                // notice when no group is active.
                self.dispatch(sync_input::stop_action(), window, cx);
                if self.menu_mnemonics_allowed() && sync_input::chip_visible(&self.state.sync_input)
                {
                    self.chrome_focus = Some(stop);
                }
                self.ime.set_accepts_text(false);
                cx.notify();
            }
            ChromeStop::StatusMcpExit => {
                // Real Host action: end AI control. The agent has to request
                // control (and consent) again; the chip disappears when the
                // Host projection drops `mcp_controlling`.
                if self.state.mcp_controlling {
                    self.dispatch(
                        ShellAction::HostUiCall {
                            method: "exit_mcp_control",
                            args: Vec::new(),
                        },
                        window,
                        cx,
                    );
                    if self.menu_mnemonics_allowed() && self.state.mcp_controlling {
                        self.chrome_focus = Some(stop);
                    }
                }
                self.ime.set_accepts_text(false);
                cx.notify();
            }
            ChromeStop::Stripe(panel) => {
                self.dispatch(ShellAction::TogglePanel(panel), window, cx);
                if self.dock_focus.is_some() {
                    // The SFTP / Transfers dock just took the keyboard.
                    self.chrome_focus = None;
                } else if self.menu_mnemonics_allowed() {
                    self.chrome_focus = Some(stop);
                }
                self.ime.set_accepts_text(false);
                cx.notify();
            }
        }
    }

    /// S4: F6 / Shift+F6 cycles the keyboard-owning regions:
    /// menu bar → tab strip → tool stripe → (SFTP or Transfers dock when
    /// visible) → terminal → menu bar … Regions that are not rendered are
    /// skipped (tool stripe in focus mode, tab strip in a split workspace).
    /// Entering a dock hands the keyboard to the panel's own key handler;
    /// returning to the terminal releases the ring and calls
    /// [`Self::focus_terminal`]. Returns true when the key was consumed.
    fn cycle_chrome_region(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // Entering chrome (menu bar / tabs / stripes / docks) releases the
        // serial HEX input's keyboard ownership.
        self.clear_serial_hex_focus();
        let stops = accessibility::chrome_stops(&self.state);
        // E4: after the chrome regions (menu bar → tab strip → tool stripe →
        // status chip) F6 visits every visible dock panel in layout order
        // (left dock → right dock → bottom dock), then returns to the terminal.
        // Bottom SFTP/Transfers keep their own dock key handlers; side panels
        // (Sessions/Tunnels) start their `panel_focus` traversal on entry.
        let dock_panels: Vec<DockPanel> = [
            DockPanel::Sessions,
            DockPanel::Plugins,
            DockPanel::Tunnels,
            DockPanel::QuickCommands,
            DockPanel::Sftp,
            DockPanel::Transfers,
        ]
        .into_iter()
        .filter(|panel| self.state.panel_visible(*panel))
        .collect();
        let dock_start = accessibility::CHROME_REGIONS.len() as isize;
        let terminal_index = dock_start + dock_panels.len() as isize;
        let total = terminal_index + 1;
        let current: isize = if let Some(stop) = &self.chrome_focus {
            accessibility::CHROME_REGIONS
                .iter()
                .position(|region| *region == stop.region())
                .map_or(0, |index| index as isize)
        } else if let Some(index) = self
            .dock_focus
            .filter(|panel| self.state.panel_visible(*panel))
            .and_then(|panel| dock_panels.iter().position(|candidate| *candidate == panel))
        {
            dock_start + index as isize
        } else {
            terminal_index
        };
        let step: isize = if delta < 0 { -1 } else { 1 };
        let mut index = current;
        for _ in 0..total {
            index = (index + step).rem_euclid(total);
            if index == terminal_index {
                self.chrome_focus = None;
                self.dock_focus = None;
                self.panel_focus = None;
                self.focus_terminal(window, cx);
                cx.notify();
                return true;
            }
            if index >= dock_start {
                let panel = dock_panels[(index - dock_start) as usize];
                self.chrome_focus = None;
                if self.dock_focus != Some(panel) {
                    self.dock_focus = Some(panel);
                }
                let panel_stops = accessibility::panel_stops(panel, &self.state);
                if panel_stops.is_empty() {
                    if self
                        .panel_focus
                        .as_ref()
                        .is_some_and(|stop| stop.panel() == panel)
                    {
                        self.panel_focus = None;
                    }
                } else {
                    let valid = self
                        .panel_focus
                        .as_ref()
                        .is_some_and(|stop| stop.panel() == panel && panel_stops.contains(stop));
                    if !valid {
                        self.panel_focus = panel_stops.first().cloned();
                    }
                }
                self.ime.set_accepts_text(false);
                cx.notify();
                return true;
            }
            let region = accessibility::CHROME_REGIONS[index as usize];
            if let Some(stop) = accessibility::chrome_region_edge(&stops, region, false) {
                self.dock_focus = None;
                self.panel_focus = None;
                self.chrome_focus = Some(stop);
                self.ime.set_accepts_text(false);
                cx.notify();
                return true;
            }
        }
        false
    }

    /// E4: keys while a side-dock panel (Sessions / Tunnels) owns the keyboard
    /// (`dock_focus` = that panel). Up/Down and Tab/Shift+Tab walk the rendered
    /// controls in visual order (wrapping), Left/Right step backward/forward,
    /// Home/End jump to the ends, Enter/Space activates the focused control and
    /// Escape returns the keyboard to the terminal. Every other key is
    /// consumed so nothing leaks into the terminal session behind the panel.
    fn handle_panel_dock_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(panel) = self.dock_focus else {
            return false;
        };
        let stops = accessibility::panel_stops(panel, &self.state);
        if stops.is_empty() {
            return false;
        }
        let modifiers = ev.keystroke.modifiers;
        if modifiers.control || modifiers.alt || modifiers.platform {
            // Wired shortcuts / Ctrl+Q were already offered before this handler;
            // consume every other chord so it cannot reach the terminal behind
            // the panel.
            return true;
        }
        let current = self
            .panel_focus
            .clone()
            .filter(|stop| stops.contains(stop))
            .unwrap_or_else(|| stops[0].clone());
        match ev.keystroke.key.as_str() {
            "escape" | "esc" => {
                self.dock_focus = None;
                self.panel_focus = None;
                self.chrome_focus = None;
                self.ime.set_accepts_text(false);
                self.focus_terminal(window, cx);
                cx.notify();
            }
            "tab" => {
                let delta = if modifiers.shift { -1 } else { 1 };
                if let Some(next) = accessibility::panel_step(&stops, Some(&current), delta) {
                    self.panel_focus = Some(next);
                    cx.notify();
                }
            }
            "down" | "arrowdown" | "arrow_down" => {
                if let Some(next) = accessibility::panel_step(&stops, Some(&current), 1) {
                    self.panel_focus = Some(next);
                    cx.notify();
                }
            }
            "up" | "arrowup" | "arrow_up" => {
                if let Some(next) = accessibility::panel_step(&stops, Some(&current), -1) {
                    self.panel_focus = Some(next);
                    cx.notify();
                }
            }
            "left" | "arrowleft" | "arrow_left" => {
                // E4b: on a Quick Commands collapsible group header Left
                // collapses that section (same local state as the chevron);
                // everywhere else it steps backward like Up.
                if let accessibility::PanelStop::QuickCommandsGroupToggle(key) = &current {
                    self.set_quick_commands_section_collapsed(key, true, cx);
                } else if let Some(next) = accessibility::panel_step(&stops, Some(&current), -1) {
                    self.panel_focus = Some(next);
                    cx.notify();
                }
            }
            "right" | "arrowright" | "arrow_right" => {
                if let accessibility::PanelStop::QuickCommandsGroupToggle(key) = &current {
                    self.set_quick_commands_section_collapsed(key, false, cx);
                } else if let Some(next) = accessibility::panel_step(&stops, Some(&current), 1) {
                    self.panel_focus = Some(next);
                    cx.notify();
                }
            }
            "home" => {
                self.panel_focus = stops.first().cloned();
                cx.notify();
            }
            "end" => {
                self.panel_focus = stops.last().cloned();
                cx.notify();
            }
            "enter" | "return" | "space" => {
                self.activate_panel_stop(current, window, cx);
            }
            _ => {}
        }
        true
    }

    /// E4: activate the focused side-dock control through the same real
    /// `ShellAction` its mouse handler dispatches (nothing forged or applied
    /// optimistically). The panel keeps the keyboard afterwards when it is
    /// still rendered — `dispatch` itself drops dock/chrome focus for ordinary
    /// intents, so the ownership is re-seated here.
    fn activate_panel_stop(
        &mut self,
        stop: accessibility::PanelStop,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use accessibility::PanelStop as Stop;
        let panel = stop.panel();
        match stop.clone() {
            Stop::Hide(target) => {
                self.dispatch(ShellAction::TogglePanel(target), window, cx);
                if !self.state.panel_visible(target) {
                    if self.dock_focus == Some(target) {
                        self.dock_focus = None;
                    }
                    self.panel_focus = None;
                    cx.notify();
                    return;
                }
            }
            Stop::SessionsRefresh => self.dispatch(ShellAction::RefreshSavedSessions, window, cx),
            Stop::SessionsExpandAll => {
                self.dispatch(ShellAction::ExpandAllSavedFolders, window, cx)
            }
            Stop::SessionsCollapseAll => {
                self.dispatch(ShellAction::CollapseAllSavedFolders, window, cx)
            }
            Stop::SessionsNewFolder => self.dispatch(ShellAction::NewFolder, window, cx),
            Stop::SessionsRow(index) => {
                let Some(row) = self.state.session_tree.get(index).cloned() else {
                    return;
                };
                if row.is_folder() {
                    self.dispatch(ShellAction::ToggleFolder { id: row.id }, window, cx);
                } else if row.is_session() {
                    // First Enter selects the saved session; Enter on the
                    // already-selected row opens it (double-click equivalent).
                    if row.selected {
                        self.dispatch(ShellAction::OpenSavedSession { id: row.id }, window, cx);
                    } else {
                        self.dispatch(ShellAction::SelectSavedSession { id: row.id }, window, cx);
                    }
                }
            }
            Stop::TunnelStart(id) => self.dispatch(ShellAction::StartTunnel { id }, window, cx),
            Stop::TunnelStop(id) => self.dispatch(ShellAction::StopTunnel { id }, window, cx),
            Stop::TunnelsAdd => self.dispatch(ShellAction::AddTunnel, window, cx),
            // ---- E4b: Quick Commands panel (groups + command rows) ---------
            Stop::QuickCommandsAdd => self.dispatch(
                super::quick_commands::open_quick_command_editor_action(),
                window,
                cx,
            ),
            Stop::QuickCommandsNewGroup => self.dispatch(
                super::quick_commands::open_quick_command_group_editor_action(),
                window,
                cx,
            ),
            Stop::QuickCommandsGroupToggle(key) => {
                // Local collapse state only (view-local, never persisted), the
                // same toggle the chevron click performs.
                self.toggle_quick_commands_section(&key, cx);
            }
            Stop::QuickCommandsGroupAdd(key) => {
                let group_id = if key == super::quick_commands::UNGROUPED_SECTION_KEY {
                    ""
                } else {
                    key.as_str()
                };
                self.dispatch(
                    super::quick_commands::open_quick_command_editor_in_group_action(group_id),
                    window,
                    cx,
                )
            }
            Stop::QuickCommandsGroupRename(id) => self.dispatch(
                super::quick_commands::edit_quick_command_group_action(&id),
                window,
                cx,
            ),
            Stop::QuickCommandsGroupUp(id) => self.dispatch(
                super::quick_commands::move_quick_command_group_action(&id, -1),
                window,
                cx,
            ),
            Stop::QuickCommandsGroupDown(id) => self.dispatch(
                super::quick_commands::move_quick_command_group_action(&id, 1),
                window,
                cx,
            ),
            Stop::QuickCommandsGroupDelete(id) => {
                // Opens the Host-projected destructive confirmation; that
                // dialog only confirms via the explicit red Delete button.
                self.dispatch(
                    super::quick_commands::request_delete_quick_command_group_action(&id),
                    window,
                    cx,
                )
            }
            Stop::QuickCommandRowRun(id) => self.dispatch(
                super::quick_commands::run_quick_command_action(&id),
                window,
                cx,
            ),
            Stop::QuickCommandRowEdit(id) => self.dispatch(
                super::quick_commands::edit_quick_command_action(&id),
                window,
                cx,
            ),
            Stop::QuickCommandRowDuplicate(id) => self.dispatch(
                super::quick_commands::duplicate_quick_command_action(&id),
                window,
                cx,
            ),
            Stop::QuickCommandRowCopy(id) => {
                // Local clipboard copy of the command text (same as the copy
                // icon click); no Host state changes.
                if let Some(command) = self
                    .state
                    .quick_commands
                    .rows
                    .iter()
                    .find(|row| row.id == id)
                    .map(|row| row.command.clone())
                {
                    cx.write_to_clipboard(ClipboardItem::new_string(command));
                }
            }
            Stop::QuickCommandRowMove(id) => self.dispatch(
                super::quick_commands::open_quick_command_move_picker_action(&id),
                window,
                cx,
            ),
            Stop::QuickCommandRowDelete(id) => self.dispatch(
                super::quick_commands::request_delete_quick_command_action(&id),
                window,
                cx,
            ),
            Stop::QuickCommandRowUp(id) => self.dispatch(
                super::quick_commands::move_quick_command_action(&id, -1),
                window,
                cx,
            ),
            Stop::QuickCommandRowDown(id) => self.dispatch(
                super::quick_commands::move_quick_command_action(&id, 1),
                window,
                cx,
            ),
            Stop::PluginPaneRefresh(pane_id) => {
                if let Some((plugin_id, panel_id)) = self
                    .state
                    .plugin_ui
                    .panes
                    .iter()
                    .find(|pane| pane.id == pane_id)
                    .map(|pane| {
                        let prefix = format!("plugin:{}:", pane.plugin_id);
                        let panel_id = pane
                            .id
                            .strip_prefix(&prefix)
                            .unwrap_or(pane.id.as_str())
                            .to_owned();
                        (pane.plugin_id.clone(), panel_id)
                    })
                {
                    self.dispatch(
                        ShellAction::HostUiCall {
                            method: "plugin_panel_action",
                            args: vec![
                                HostArg::Str(plugin_id),
                                HostArg::Str(panel_id),
                                HostArg::Str("refresh".to_owned()),
                                HostArg::Str("{}".to_owned()),
                            ],
                        },
                        window,
                        cx,
                    );
                }
            }
        }
        // Re-seat keyboard ownership after the dispatched intent (the projection
        // may still be in flight). A row that disappeared or a Host-disabled
        // tunnel button falls back to the panel's first remaining stop.
        let stops = accessibility::panel_stops(panel, &self.state);
        if !stops.is_empty() && self.tool_kind.is_none() {
            if self.dock_focus.is_none() {
                self.dock_focus = Some(panel);
            }
            if self.dock_focus == Some(panel) {
                if stops.contains(&stop) {
                    self.panel_focus = Some(stop);
                } else {
                    self.panel_focus = stops.first().cloned();
                }
            }
            self.ime.set_accepts_text(false);
            cx.notify();
        } else {
            self.panel_focus = None;
        }
    }

    /// E4b: set a Quick Commands section's view-local collapsed state (the
    /// same `collapsed_groups` set the chevron click mutates). Returns whether
    /// anything changed. Never persisted and never dispatched to the Host.
    pub(crate) fn set_quick_commands_section_collapsed(
        &mut self,
        key: &str,
        collapsed: bool,
        cx: &mut Context<Self>,
    ) {
        let changed = if collapsed {
            self.state
                .quick_commands
                .collapsed_groups
                .insert(key.to_owned())
        } else {
            self.state.quick_commands.collapsed_groups.remove(key)
        };
        if changed {
            cx.notify();
        }
    }

    /// E4b: toggle a Quick Commands section (Enter/Space on its header toggle).
    fn toggle_quick_commands_section(&mut self, key: &str, cx: &mut Context<Self>) {
        let collapsed = !self.state.quick_commands.is_group_collapsed(key);
        self.set_quick_commands_section_collapsed(key, collapsed, cx);
    }

    /// S4: keys while the chrome ring owns the keyboard.
    ///
    /// Tab / Shift+Tab walk every rendered stop in visual order (wrapping);
    /// Left/Right/Up/Down rove inside the current region; Home/End jump to the
    /// region edges; Enter/Space activate; Esc returns to the terminal. Any
    /// command chord (Ctrl/Alt/Win) or other key leaves the ring and continues
    /// to its normal owner, so Ctrl+Q / Ctrl+Tab / typing are never trapped.
    fn handle_chrome_focus_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let stops = accessibility::chrome_stops(&self.state);
        let Some(current) = self.chrome_focus.clone() else {
            return false;
        };
        let key = ev.keystroke.key.as_str();
        let modifiers = ev.keystroke.modifiers;
        if modifiers.control || modifiers.alt || modifiers.platform {
            self.chrome_focus = None;
            self.ime.set_accepts_text(false);
            cx.notify();
            return false;
        }
        match key {
            "tab" => {
                let delta = if modifiers.shift { -1 } else { 1 };
                if let Some(next) = accessibility::chrome_step(&stops, Some(&current), delta) {
                    self.chrome_focus = Some(next);
                    cx.notify();
                }
                true
            }
            "left" | "arrowleft" | "arrow_left" | "up" | "arrowup" | "arrow_up" => {
                self.rove_chrome_focus(&stops, &current, -1, cx);
                true
            }
            "right" | "arrowright" | "arrow_right" | "down" | "arrowdown" | "arrow_down" => {
                self.rove_chrome_focus(&stops, &current, 1, cx);
                true
            }
            "home" => {
                if let Some(edge) =
                    accessibility::chrome_region_edge(&stops, current.region(), false)
                {
                    self.chrome_focus = Some(edge);
                    cx.notify();
                }
                true
            }
            "end" => {
                if let Some(edge) =
                    accessibility::chrome_region_edge(&stops, current.region(), true)
                {
                    self.chrome_focus = Some(edge);
                    cx.notify();
                }
                true
            }
            "enter" | "return" | "space" => {
                self.activate_chrome_stop(current, window, cx);
                true
            }
            "escape" | "esc" => {
                self.leave_chrome_focus(window, cx);
                true
            }
            _ => {
                self.chrome_focus = None;
                self.ime.set_accepts_text(false);
                cx.notify();
                false
            }
        }
    }

    /// Normalize a GPUI keydown to the keymap's logical chord. AltGr-produced
    /// characters, dead keys and pure modifier presses never become app
    /// shortcuts (they must reach the terminal / IME path).
    fn keymap_chord_for_event(ev: &KeyDownEvent) -> Option<KeyChord> {
        let modifiers = ev.keystroke.modifiers;
        if modifiers.function {
            return None;
        }
        if modifiers.control
            && modifiers.alt
            && (ev.prefer_character_input
                || ev
                    .keystroke
                    .key_char
                    .as_deref()
                    .is_some_and(|text| !text.is_empty()))
        {
            return None;
        }
        KeyChord::from_key(
            &ev.keystroke.key,
            modifiers.control,
            modifiers.shift,
            modifiers.alt,
            modifiers.platform,
        )
    }

    /// Whether a shortcut command is currently enabled. Manual menus and key
    /// dispatch share this single predicate (docs/design/shortcuts.md §2.2).
    fn shortcut_command_enabled(&self, command_id: &str) -> bool {
        let flags = &self.state.flags;
        if let Some(slot) = command_id.strip_prefix("tab.select.") {
            if let Ok(number) = slot.parse::<usize>() {
                return (1..=9).contains(&number) && self.state.tabs.get(number - 1).is_some();
            }
        }
        match command_id {
            "tab.next" | "tab.prev" => self.state.tabs.len() >= 2,
            "tab.new"
            | "session.new"
            | "sessions_manager.open"
            | "window.new"
            | "view.toggle_fullscreen"
            | "view.focus_mode"
            | "settings.open"
            | "app.quit"
            | "panel.sessions.toggle"
            | "panel.sessions.focus"
            | "panel.tunnels.toggle"
            | "panel.sftp.toggle"
            | "panel.transfers.toggle"
            | "panel.quick_commands.toggle"
            | "terminal.new_local"
            | "find.open"
            | "tools.known_hosts.open"
            | "tools.private_keys.open"
            | "tools.proxies.open"
            | "tools.terminal_styles.open"
            | "tools.logging.open"
            | "tools.shortcuts.open"
            | "help.about.open" => true,
            "tab.close" => self.state.active_tab().is_some(),
            "tab.duplicate" => self.state.active_tab().is_some() && flags.has_active_session,
            "session.save" => flags.has_active_session,
            "session.disconnect" => self.state.connection_toolbar.disconnect_enabled,
            "session.reconnect" => self.state.connection_toolbar.reconnect_enabled,
            "saved.edit" => flags.has_saved_selection,
            "view.split_right" | "view.split_down" => self
                .state
                .split
                .can_split_for_menu(flags.tab_menu_split_enabled),
            "view.close_pane" => self
                .state
                .split
                .can_close_pane_for_menu(flags.tab_menu_close_pane_enabled),
            "terminal.copy" => flags.terminal_has_selection,
            "terminal.paste"
            | "terminal.select_all"
            | "terminal.clear_screen"
            | "terminal.clear_screen_and_scrollback" => flags.has_active_session,
            "terminal.paste_bracketed" => {
                flags.has_active_session && flags.active_session_connected
            }
            "terminal.clear_scrollback" => flags.terminal_has_scrollback,
            "terminal.scroll.line_up"
            | "terminal.scroll.line_down"
            | "terminal.scroll.page_up"
            | "terminal.scroll.page_down"
            | "terminal.scroll.top"
            | "terminal.scroll.bottom"
            | "dock.refresh" => true,
            "nav.focus_next" | "nav.focus_prev" | "nav.menu_arm_f10" | "nav.menu_arm_alt_tap" => {
                self.menu_mnemonics_allowed()
            }
            "menu.file" | "menu.edit" | "menu.session" | "menu.view" | "menu.tools"
            | "menu.help" => self.menu_mnemonics_allowed(),
            "link.open" => self.keyboard_open_link_target().is_some(),
            _ => false,
        }
    }

    /// Execute one keymap command. The caller already resolved the binding in
    /// the active context; a registered command always consumes the chord even
    /// when it is currently disabled (it just performs no action).
    fn execute_shortcut_command(
        &mut self,
        command_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let known = super::shortcuts::command_spec(command_id).is_some();
        if !known {
            return false;
        }
        if !self.shortcut_command_enabled(command_id) {
            return true;
        }
        let call =
            |method: &'static str, args: Vec<HostArg>| ShellAction::HostUiCall { method, args };
        let action = match command_id {
            "session.new" => Some(ShellAction::NewSession),
            "sessions_manager.open" => Some(ShellAction::OpenSessionsManager),
            "saved.edit" => Some(ShellAction::EditSelectedSavedSession),
            "window.new" => Some(ShellAction::NewWindow),
            "view.toggle_fullscreen" => Some(ShellAction::ToggleFullScreen),
            "view.focus_mode" => Some(ShellAction::ToggleFocusMode),
            "view.split_right" => Some(call(
                "split_workspace",
                vec![HostArg::Str("right".to_owned())],
            )),
            "view.split_down" => Some(call(
                "split_workspace",
                vec![HostArg::Str("down".to_owned())],
            )),
            "view.close_pane" => Some(call(
                "close_split_pane",
                self.state
                    .split
                    .focused_pane_id()
                    .and_then(|id| i64::try_from(id).ok())
                    .map(|id| vec![HostArg::Int(id)])
                    .unwrap_or_default(),
            )),
            "settings.open" => Some(ShellAction::OpenSettings),
            "app.quit" => Some(ShellAction::Quit),
            "panel.sessions.toggle" => Some(ShellAction::TogglePanel(DockPanel::Sessions)),
            "panel.tunnels.toggle" => Some(ShellAction::TogglePanel(DockPanel::Tunnels)),
            "panel.sftp.toggle" => Some(ShellAction::TogglePanel(DockPanel::Sftp)),
            "panel.transfers.toggle" => Some(ShellAction::TogglePanel(DockPanel::Transfers)),
            "panel.quick_commands.toggle" => {
                Some(ShellAction::TogglePanel(DockPanel::QuickCommands))
            }
            "tab.new" => Some(ShellAction::NewTab),
            "tab.close" => self.state.active_tab().map(|tab| ShellAction::CloseTab {
                tab_id: tab.id.clone(),
            }),
            "tab.duplicate" => self
                .state
                .active_tab()
                .map(|tab| ShellAction::DuplicateActiveTab {
                    tab_id: tab.id.clone(),
                }),
            "tab.next" => cycle_tab_action(&self.state, 1),
            "tab.prev" => cycle_tab_action(&self.state, -1),
            "session.save" => Some(ShellAction::SaveActiveSession),
            "session.disconnect" => Some(ShellAction::DisconnectActiveSession),
            "session.reconnect" => Some(ShellAction::ReconnectActiveSession),
            "terminal.new_local" => Some(ShellAction::NewLocalTerminal),
            "terminal.copy" => Some(ShellAction::CopyTerminalSelection),
            "terminal.paste" => Some(ShellAction::PasteClipboard),
            "terminal.paste_bracketed" => Some(ShellAction::PasteBracketed),
            "terminal.select_all" => Some(ShellAction::SelectAllTerminal),
            "terminal.clear_screen" => Some(ShellAction::ClearTerminal),
            "terminal.clear_scrollback" => Some(ShellAction::ClearScrollback),
            "terminal.clear_screen_and_scrollback" => {
                self.dispatch(ShellAction::ClearTerminal, window, cx);
                Some(ShellAction::ClearScrollback)
            }
            "terminal.scroll.line_up" => {
                Some(call("scroll_active_terminal_fast", vec![HostArg::Int(1)]))
            }
            "terminal.scroll.line_down" => {
                Some(call("scroll_active_terminal_fast", vec![HostArg::Int(-1)]))
            }
            "terminal.scroll.page_up" | "terminal.scroll.page_down" => {
                let rows = self.state.status.rows;
                let page = if rows == 0 {
                    10
                } else {
                    i32::from(rows.saturating_sub(1)).max(1)
                };
                let lines = if command_id == "terminal.scroll.page_up" {
                    page
                } else {
                    -page
                };
                Some(call(
                    "scroll_active_terminal_fast",
                    vec![HostArg::Int(i64::from(lines))],
                ))
            }
            "terminal.scroll.top" => Some(call(
                "scroll_active_terminal_fast",
                vec![HostArg::Int(i64::from(i32::MAX))],
            )),
            "terminal.scroll.bottom" => {
                Some(call("scroll_active_terminal_to_bottom_fast", Vec::new()))
            }
            "find.open" => Some(ShellAction::OpenFind),
            "tools.known_hosts.open" => {
                Some(super::host_keys_dialog::open_known_hosts_manager_action())
            }
            "tools.private_keys.open" => {
                Some(super::private_keys_dialog::open_private_keys_manager_action())
            }
            "tools.proxies.open" => Some(super::proxies_dialog::open_proxies_manager_action()),
            "tools.terminal_styles.open" => {
                Some(super::theme_manager_dialog::theme_manager_open_action())
            }
            "tools.logging.open" => Some(ShellAction::OpenLogging),
            "tools.shortcuts.open" => Some(ShellAction::OpenShortcuts),
            "help.about.open" => Some(ShellAction::About),
            _ => None,
        };
        if let Some(action) = action {
            self.dispatch(action, window, cx);
            return true;
        }
        // Local-only commands without a ShellAction.
        if let Some(slot) = command_id.strip_prefix("tab.select.") {
            if let Ok(number) = slot.parse::<usize>() {
                if let Some(tab) = self.state.tabs.get(number - 1) {
                    let action = ShellAction::SelectTab {
                        tab_id: tab.id.clone(),
                    };
                    self.dispatch(action, window, cx);
                    return true;
                }
            }
            return true;
        }
        match command_id {
            "panel.sessions.focus" => {
                if self.state.panel_visible(DockPanel::Sessions) {
                    self.focus_dock_panel(DockPanel::Sessions, cx);
                    cx.notify();
                } else {
                    self.pending_dock_focus = Some(DockPanel::Sessions);
                    self.dispatch(ShellAction::TogglePanel(DockPanel::Sessions), window, cx);
                }
                true
            }
            "dock.refresh" => {
                if self.dock_focus == Some(DockPanel::Sftp) {
                    let sftp = self.state.sftp.clone();
                    let pane = if self.sftp_panel.focused_pane == super::sftp_panel::SftpPane::Local
                        && sftp.shows_local_directory()
                        && !sftp.local.collapsed
                    {
                        super::sftp_panel::SftpPane::Local
                    } else {
                        super::sftp_panel::SftpPane::Remote
                    };
                    self.dispatch(super::sftp_panel::refresh_action(pane), window, cx);
                }
                true
            }
            "link.open" => {
                if let Some(url) = self.keyboard_open_link_target() {
                    self.popup = None;
                    self.context_link = None;
                    cx.open_url(&url);
                }
                true
            }
            "nav.focus_next" => {
                self.menu_bar.disarm();
                self.cycle_chrome_region(1, window, cx);
                true
            }
            "nav.focus_prev" => {
                self.menu_bar.disarm();
                self.cycle_chrome_region(-1, window, cx);
                true
            }
            "nav.menu_arm_f10" => {
                self.menu_bar.toggle_f10();
                self.chrome_focus = None;
                self.ime.set_accepts_text(false);
                cx.notify();
                true
            }
            "nav.menu_arm_alt_tap" => true,
            "menu.file" => {
                self.open_top_menu_from_keyboard(TopMenu::File, cx);
                true
            }
            "menu.edit" => {
                self.open_top_menu_from_keyboard(TopMenu::Edit, cx);
                true
            }
            "menu.session" => {
                self.open_top_menu_from_keyboard(TopMenu::Session, cx);
                true
            }
            "menu.view" => {
                self.open_top_menu_from_keyboard(TopMenu::View, cx);
                true
            }
            "menu.tools" => {
                self.open_top_menu_from_keyboard(TopMenu::Tools, cx);
                true
            }
            "menu.help" => {
                self.open_top_menu_from_keyboard(TopMenu::Help, cx);
                true
            }
            _ => false,
        }
    }

    /// Resolve and execute one binding in exactly `scope` (or `App` when
    /// `scope == App`). Does not claim anything when no binding is active.
    fn run_shortcut_scope(
        &mut self,
        scope: ShortcutScope,
        chord: &KeyChord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let binding = self.state.keymap.lookup(scope, chord);
        let Some(command_id) = binding.map(|binding| binding.spec.command.to_owned()) else {
            return false;
        };
        self.execute_shortcut_command(&command_id, window, cx)
    }

    /// Resolve and execute an App-scope binding allowed to fire while the
    /// terminal owns the keyboard (terminal-safe chords only).
    fn run_terminal_safe_shortcut(
        &mut self,
        chord: &KeyChord,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let binding = self.state.keymap.lookup_terminal_safe(chord);
        let Some(command_id) = binding.map(|binding| binding.spec.command.to_owned()) else {
            return false;
        };
        self.execute_shortcut_command(&command_id, window, cx)
    }

    /// Route a main-window key in the active context after modal/popup/overlay
    /// handlers have declined it. Terminal scope runs first and only
    /// terminal-safe App bindings may preempt raw terminal input; while a dock
    /// owns the keyboard, Dock bindings win over App then Window bindings; on
    /// the chrome, App wins over Window. Returns true when the chord was
    /// claimed (including disabled commands).
    fn run_main_window_keymap(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(chord) = Self::keymap_chord_for_event(ev) else {
            return false;
        };
        if self.dock_focus.is_some() {
            return self.run_shortcut_scope(ShortcutScope::Dock, &chord, window, cx)
                || self.run_shortcut_scope(ShortcutScope::App, &chord, window, cx)
                || self.run_shortcut_scope(ShortcutScope::Window, &chord, window, cx);
        }
        if self.terminal_content_owns_keyboard() {
            return self.run_shortcut_scope(ShortcutScope::Terminal, &chord, window, cx)
                || self.run_terminal_safe_shortcut(&chord, window, cx);
        }
        self.run_shortcut_scope(ShortcutScope::App, &chord, window, cx)
            || self.run_shortcut_scope(ShortcutScope::Window, &chord, window, cx)
    }

    /// The stable `menu.*` command id for a top-level menu.
    fn top_menu_command_id(menu: TopMenu) -> &'static str {
        match menu {
            TopMenu::File => "menu.file",
            TopMenu::Edit => "menu.edit",
            TopMenu::Session => "menu.session",
            TopMenu::View => "menu.view",
            TopMenu::Tools => "menu.tools",
            TopMenu::Help => "menu.help",
        }
    }

    /// Map a keymap command id back to its top-level menu (if it is one).
    fn top_menu_for_command_id(command_id: &str) -> Option<TopMenu> {
        TopMenu::ALL
            .into_iter()
            .find(|menu| Self::top_menu_command_id(*menu) == command_id)
    }

    /// Top-level menu whose active App binding is exactly `chord`.
    fn top_menu_for_access_chord(&self, chord: &KeyChord) -> Option<TopMenu> {
        let binding = self.state.keymap.lookup(ShortcutScope::App, chord)?;
        if !binding.spec.command.starts_with("menu.") {
            return None;
        }
        Self::top_menu_for_command_id(binding.spec.command)
    }

    /// While the menu bar is F10-armed, a plain letter opens the menu whose
    /// active binding is `Alt+<letter>` (derived from the keymap, not a fixed
    /// top-menu mnemonic table).
    fn menu_for_armed_letter(&self, key: &str, key_char: Option<&str>) -> Option<TopMenu> {
        let letter = key_char
            .filter(|text| text.chars().count() == 1)
            .unwrap_or(key);
        let chord = KeyChord::from_key(letter, false, false, true, false)?;
        self.top_menu_for_access_chord(&chord)
    }

    /// The single-letter Alt access key currently bound to `menu`, if any
    /// (drives title chips / aria labels; a rebound non-Alt-Letter binding
    /// returns `None`).
    fn menu_access_letter(&self, menu: TopMenu) -> Option<char> {
        let chord = self
            .state
            .keymap
            .primary_chord(Self::top_menu_command_id(menu))?;
        if chord.alt && !chord.ctrl && !chord.shift && !chord.meta && chord.key.len() == 1 {
            chord
                .key
                .chars()
                .next()
                .filter(|ch| ch.is_ascii_alphanumeric())
        } else {
            None
        }
    }

    /// `aria-keyshortcuts` for one top-level menu title, derived from the
    /// keymap (e.g. `"F10 Alt+F"`; cleared/rebound bindings update it).
    fn menu_aria_keyshortcuts(&self, menu: TopMenu) -> String {
        let mut keys = Vec::new();
        if let Some(label) = self.state.keymap.primary_label("nav.menu_arm_f10") {
            keys.push(label);
        }
        if let Some(label) = self
            .state
            .keymap
            .primary_label(Self::top_menu_command_id(menu))
        {
            keys.push(label);
        }
        keys.join(" ")
    }

    /// `aria-keyshortcuts` for the whole menu bar (F10 + each menu access key).
    fn menu_bar_aria_keyshortcuts(&self) -> String {
        let mut keys = Vec::new();
        if let Some(label) = self.state.keymap.primary_label("nav.menu_arm_f10") {
            keys.push(label);
        }
        for menu in TopMenu::ALL {
            if let Some(label) = self
                .state
                .keymap
                .primary_label(Self::top_menu_command_id(menu))
            {
                keys.push(label);
            }
        }
        keys.join(" ")
    }

    /// Root key handler. While Quick Connect is open it owns the keyboard so
    /// typed text cannot leak into a terminal session behind the overlay; the
    /// app-level Ctrl+Q chord is passed through to the global key binding.
    pub(crate) fn on_key_down(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // S4: any keydown during a pure Alt hold makes the press an Alt+<key>
        // chord; record it before any branch so releasing Alt afterwards never
        // arms the menu bar. (A bare Alt tap has no keydown and arms on release.)
        self.menu_bar.note_key_while_alt();
        // Keyboard Shortcuts native tool window owns every keydown while its
        // surface is active (search field, list, buttons, recording). It never
        // falls through to main-window shortcuts or the terminal.
        if self.surface_active(ToolWindowKind::Shortcuts) {
            self.handle_shortcuts_key(ev, window, cx);
            cx.stop_propagation();
            return;
        }
        // Plugin Manager native tool window owns every keydown while open
        // (settings field editing, Tab focus ring, uninstall confirmation, Esc).
        if self.surface_active(ToolWindowKind::Plugins) {
            self.handle_plugin_manager_key(ev, window, cx);
            cx.stop_propagation();
            return;
        }
        // Plugin prompt overlay is the topmost surface: while it is visible in
        // this window it owns every keydown (Esc cancels, Enter submits, Tab
        // moves fields/items/buttons, typing edits the focused field).
        if self.plugin_prompt_active() {
            self.handle_plugin_prompt_key(ev, window, cx);
            cx.stop_propagation();
            return;
        }
        // Host-driven MCP consent dialog: the highest-priority modal in every
        // main window. It owns every keydown (Esc rejects, Tab/Shift+Tab move
        // the focus ring between Reject and Allow, Enter/Space only activate
        // the focused control) and emits
        // the real Host `resolve_mcp_consent` call; nothing reaches the
        // terminal, Quick Connect, menus, popups or other overlays behind it.
        // Tool windows never render the consent surface and keep their own
        // modal key contract.
        if self.state.mcp_consent_visible && self.tool_kind.is_none() {
            self.handle_mcp_consent_key(ev, window, cx);
            cx.stop_propagation();
            return;
        }
        // E12 (task-87): an open text-field context menu owns the keyboard
        // first — Esc closes, Up/Down move over the enabled rows, Enter
        // activates, any other key closes it without reaching the field or the
        // modal behind it.
        if self.text_menu.is_open() && self.handle_text_menu_key(ev, window, cx) {
            cx.stop_propagation();
            return;
        }
        // Task-48 / B2: the window-level close confirmation (Host-pending
        // `confirm_close` for a non-last window, or the Shell-local
        // `confirm_quit` prompt for the last window) is modal. Esc cancels;
        // Enter/Space never confirm (only the explicit destructive button
        // click does); every other key is swallowed. In `on_key_down` before
        // every other modal so a close prompt always owns the keyboard.
        // Stage E / E5: the confirmation is presented in its own native
        // `WindowClose` window, seeded from the owning main window. Esc /
        // Cancel still cancels (Host `cancel_close_window` for the pending
        // per-window prompt, local quit-prompt clear for the last window);
        // Enter/Space never confirm. The main window keeps its shell usable
        // and only the owning window routes these keys.
        if self.window_close_prompt_visible() {
            let keystroke = &ev.keystroke;
            let modifiers = keystroke.modifiers;
            let host_close = self.state.flags.close_window_confirm_visible;
            if !modifiers.control && !modifiers.alt && !modifiers.platform {
                match keystroke.key.as_str() {
                    "escape" | "esc" => {
                        if host_close {
                            self.dispatch(ShellAction::CancelCloseWindow, window, cx);
                        } else {
                            self.dispatch(ShellAction::CancelQuitWindow, window, cx);
                        }
                    }
                    "tab" => {
                        self.window_close_focus = self.window_close_focus.other();
                        cx.notify();
                    }
                    "enter" | "return" | "space" => {
                        match destructive_confirm_activation(self.window_close_focus) {
                            DestructiveConfirmActivation::Cancel => {
                                if host_close {
                                    self.dispatch(ShellAction::CancelCloseWindow, window, cx);
                                } else {
                                    self.dispatch(ShellAction::CancelQuitWindow, window, cx);
                                }
                            }
                            DestructiveConfirmActivation::Confirm => {
                                if host_close {
                                    self.dispatch(
                                        ShellAction::ConfirmCloseWindow {
                                            dont_ask: self.window_close_dont_ask,
                                        },
                                        window,
                                        cx,
                                    );
                                } else {
                                    self.dispatch(ShellAction::ConfirmQuitWindow, window, cx);
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            cx.stop_propagation();
            return;
        }
        // The D40 visibility-button drag owns the keyboard while the pointer
        // gesture is armed/in flight: Escape cancels it locally (no Host call,
        // no state change) and every other key is swallowed so nothing leaks
        // to the terminal mid-drag. A modal always cancels the gesture when it
        // opens (see `set_state`), so this never steals keys from a dialog.
        if self.tool_kind.is_none() && self.panel_gesture_active() {
            if super::panel_drag::is_escape_key(ev) {
                self.cancel_panel_gesture(window, cx);
            }
            cx.stop_propagation();
            return;
        }
        // Dock-edge resize drag: Esc restores the size the drag started from
        // (preview the original width/height back, then persist) and ends the
        // gesture; every other key is swallowed while dragging so nothing
        // leaks into the terminal.
        if self.tool_kind.is_none() && self.dock_resize.is_some() {
            if ev.keystroke.key.eq_ignore_ascii_case("escape")
                || ev.keystroke.key.eq_ignore_ascii_case("esc")
            {
                self.cancel_dock_resize(window, cx);
            }
            cx.stop_propagation();
            return;
        }
        // Dock-internal paired-split drag (LeftTop/LeftBottom,
        // RightTop/RightBottom, BottomLeft/BottomRight): Esc restores the
        // drag-start ratio through the Host and commits, then ends the
        // gesture; every other key is swallowed while dragging.
        if self.tool_kind.is_none() && self.split_resize.is_some() {
            if ev.keystroke.key.eq_ignore_ascii_case("escape")
                || ev.keystroke.key.eq_ignore_ascii_case("esc")
            {
                self.cancel_split_resize(window, cx);
            }
            cx.stop_propagation();
            return;
        }
        // Splitter drag (Stage F): the drag only paints a local ghost until the
        // button is released. Esc cancels it locally (no Host call, the Host
        // layout stays where it was); every other key is swallowed so typing
        // never leaks into the terminal mid-drag.
        if self.tool_kind.is_none() && self.split_drag.is_some() {
            if ev.keystroke.key.eq_ignore_ascii_case("escape")
                || ev.keystroke.key.eq_ignore_ascii_case("esc")
            {
                self.cancel_split_drag(cx);
            }
            cx.stop_propagation();
            return;
        }
        // Authentication prompts are the highest-priority modal: they own the
        // keyboard while visible (Host-driven password / host-key / master
        // unlock). Never let text or shortcuts reach the terminal behind them.
        if self.surface_active(ToolWindowKind::Auth) {
            if self.handle_auth_dialog_key(ev, window, cx) {
                cx.stop_propagation();
                return;
            }
        }
        // Known Hosts modal stack (Phase 13): Host-projected Add / Import /
        // Export sub-dialogs > local destructive confirmation > manager card.
        // It sits directly under the auth dialogs (highest) and above the
        // Proxies modal, Folder/Session Editors, Settings, QC, docks and
        // terminal.
        if self.surface_active(ToolWindowKind::KnownHosts) {
            if self.handle_known_hosts_key(ev, window, cx) {
                cx.stop_propagation();
                return;
            }
        }
        // Proxies modal stack (Phase 14): Host-projected remove layer (blocked
        // warning / red confirmation) > Host-projected editor > manager card.
        // It sits below Known Hosts and above the Folder/Session Editors,
        // Settings, QC, docks and terminal. Destructive confirmation never
        // accepts Enter / Space; only the red button click confirms.
        if self.surface_active(ToolWindowKind::Proxies) {
            if self.handle_proxies_key(ev, window, cx) {
                cx.stop_propagation();
                return;
            }
        }
        // Terminal Styles modal stack (Phase 14 / TERM-1): Host-projected
        // delete confirmation > Host-projected editor > manager card. It sits
        // below Known Hosts / Proxies and above the Folder/Session Editors,
        // Settings, QC, docks and terminal. Destructive confirmation never
        // accepts Enter / Space; only the red button click confirms.
        if self.surface_active(ToolWindowKind::ThemeManager) {
            if self.handle_theme_manager_key(ev, window, cx) {
                cx.stop_propagation();
                return;
            }
        }
        // Private Keys modal stack (Phase 15 / N4): Host-projected Generate
        // (form / result) / Import / Export / Deploy confirm / Remove confirm
        // > local rename prompt > manager. It sits below Theme Manager and
        // above the Folder/Session Editors, Settings, QC, docks and terminal.
        // Destructive removal never accepts Enter / Space / Tab; only the red
        // button mouse click confirms.
        if self.surface_active(ToolWindowKind::PrivateKeys) {
            if self.handle_private_keys_key(ev, window, cx) {
                cx.stop_propagation();
                return;
            }
        }
        // Folder Editor is a Host-driven modal (per-folder Appearance /
        // Terminal / Logging defaults). It is painted above the Session Editor
        // and claims every keydown while Host reports `folder_editor_visible`,
        // before the terminal, Quick Connect, menus or other lower modals.
        if self.surface_active(ToolWindowKind::FolderEditor) {
            if self.handle_folder_editor_key(ev, window, cx) {
                cx.stop_propagation();
                return;
            }
        }
        // Session Editor is a Host-driven modal (new/edit saved session); it
        // owns the keyboard while visible, including its discard sub-dialog.
        if self.surface_active(ToolWindowKind::SessionEditor) {
            if self.handle_session_editor_key(ev, window, cx) {
                cx.stop_propagation();
                return;
            }
        }
        if self.surface_active(ToolWindowKind::Find) {
            if self.handle_find_dialog_key(ev, window, cx) {
                cx.stop_propagation();
                return;
            }
        }
        // Sessions Manager modal: owns every keydown while open (search typing,
        // Up/Down/Enter/Tab, Esc close) so nothing reaches the terminal, Quick
        // Connect, menus or docks behind it.
        if self.surface_active(ToolWindowKind::SessionsManager) {
            if self.handle_sessions_manager_key(ev, window, cx) {
                cx.stop_propagation();
                return;
            }
        }
        if self.surface_active(ToolWindowKind::Logging) {
            if self.handle_logging_dialog_key(ev, window, cx) {
                cx.stop_propagation();
                return;
            }
        }
        // SFTP modals (Host conflict / chmod / properties and the local
        // new-folder / rename prompt + destructive delete confirm) own the
        // keyboard while visible, before the docks and the terminal behind
        // them. The conflict prompt cancels on Escape (never resolves on
        // Enter/Space); the delete confirm ignores every key and needs the
        // explicit red Delete button.
        if self.sftp_keyboard_active() {
            if self.handle_sftp_subdialog_key(ev, window, cx) {
                cx.stop_propagation();
                return;
            }
        }
        // Quick Commands add/edit dialog and red delete confirmation are
        // Host-projected modal state on the right-bottom dock; while either is
        // visible the panel owns the keyboard so typing cannot leak to the
        // terminal or Quick Connect field behind it.
        if self.quick_commands_modal_active() {
            if self.handle_quick_commands_key(ev, window, cx) {
                cx.stop_propagation();
                return;
            }
        }
        // The close-tabs confirmation is modal: it owns the keyboard so nothing
        // can leak into the terminal or Quick Connect field behind it.
        if self.close_tabs_confirm_active() {
            self.handle_close_tabs_confirm_key(ev, window, cx);
            // Claim the keydown so Windows does not also TranslateMessage it
            // into WM_CHAR (which would reach the platform input handler).
            cx.stop_propagation();
            return;
        }
        if self.surface_active(ToolWindowKind::Settings) {
            if self.handle_settings_dialog_key(ev, window, cx) {
                cx.stop_propagation();
                return;
            }
        }
        if self.text_prompt_active() {
            self.handle_text_prompt_key(ev, window, cx);
            cx.stop_propagation();
            return;
        }
        if self.confirm_prompt_active() {
            self.handle_confirm_prompt_key(ev, window, cx);
            cx.stop_propagation();
            return;
        }
        if self.about_active() {
            if ev.keystroke.key == "escape" || ev.keystroke.key == "esc" {
                self.about_visible = false;
                cx.notify();
            }
            cx.stop_propagation();
            return;
        }
        if self.tool_kind.is_none() && self.popup.is_some() {
            // B6: access keys inside the open popup. Alt+<letter> switches
            // top-level menus (or activates a matching row); a plain letter
            // activates a matching enabled row. Anything else continues to
            // the existing Escape/arrow/Enter handling below.
            if self.handle_popup_mnemonic_key(ev, window, cx) {
                cx.stop_propagation();
                return;
            }
            match ev.keystroke.key.as_str() {
                "escape" | "esc" => {
                    self.popup = None;
                    // S4: Escape out of a popup also clears any armed menu-bar
                    // state; a title focused by the chrome ring stays focused
                    // underneath so a second Escape returns to the terminal.
                    self.menu_bar.disarm();
                    cx.notify();
                }
                "down" | "arrowdown" | "arrow_down" => {
                    self.move_popup_selection(1);
                    cx.notify();
                }
                "up" | "arrowup" | "arrow_up" => {
                    self.move_popup_selection(-1);
                    cx.notify();
                }
                "enter" | "return" => {
                    self.activate_popup_selection(window, cx);
                }
                _ => {}
            }
            // A popup owns the keyboard (menus are transient); a click on a
            // menu item closes it and dispatches its action. Up/Down/Enter are
            // the keyboard menu path; other keys are swallowed while open.
            cx.stop_propagation();
            return;
        }
        // Saved Sessions tree inline rename owns the keyboard while active:
        // typing edits the draft, Enter / Tab commits, Esc cancels, and every
        // other key is consumed so nothing leaks into the dock / terminal.
        // It sits below the modals / prompts / popups above (those win if they
        // are open) and above the dock / chrome / shortcut handlers.
        if self.saved_rename.is_some() && self.handle_saved_rename_key(ev, window, cx) {
            cx.stop_propagation();
            return;
        }
        // S4 / Stage D: chrome keyboard traversal. F10 arms/disarms the menu
        // bar (Windows convention; a pure Alt tap-and-release does the same in
        // `on_modifiers_changed`). While armed, Left/Right rove across the six
        // titles, Enter/Down open the selected title and a plain access-key
        // letter opens its top-level menu. F6 / Shift+F6 cycles the
        // keyboard-owning chrome regions (menu bar → tab strip → tool stripe →
        // SFTP/Transfers dock → terminal). Once the ring is active, Tab /
        // Shift+Tab walk every rendered stop, arrows rove within a region,
        // Enter/Space activate and Esc returns to the terminal. All of this is
        // gated by `menu_mnemonics_allowed()` (no modal / Quick Connect).
        let modifiers = ev.keystroke.modifiers;
        let pure_unmodified =
            !modifiers.alt && !modifiers.control && !modifiers.shift && !modifiers.platform;
        let key = ev.keystroke.key.as_str();
        if self.menu_mnemonics_allowed() {
            // F10 / F6 / Shift+F6 come from the unified keymap (App scope) and
            // can be cleared or rebound in the Keyboard Shortcuts window.
            if let Some(chord) = Self::keymap_chord_for_event(ev) {
                let command = self
                    .state
                    .keymap
                    .lookup(ShortcutScope::App, &chord)
                    .map(|binding| binding.spec.command);
                match command {
                    Some("nav.menu_arm_f10") => {
                        self.menu_bar.toggle_f10();
                        self.chrome_focus = None;
                        self.ime.set_accepts_text(false);
                        cx.notify();
                        cx.stop_propagation();
                        return;
                    }
                    Some("nav.focus_next") | Some("nav.focus_prev") => {
                        // Handled before the dock owner below so F6 leaves a
                        // focused SFTP / Transfers dock and enters chrome.
                        let delta = if command == Some("nav.focus_prev") {
                            -1
                        } else {
                            1
                        };
                        self.menu_bar.disarm();
                        self.cycle_chrome_region(delta, window, cx);
                        cx.stop_propagation();
                        return;
                    }
                    _ => {}
                }
            }
        }
        if self.menu_mnemonics_allowed() && self.menu_bar.armed() {
            let handled = if pure_unmodified && matches!(key, "left" | "arrowleft" | "arrow_left") {
                self.menu_bar.step_menu(-1);
                cx.notify();
                true
            } else if pure_unmodified && matches!(key, "right" | "arrowright" | "arrow_right") {
                self.menu_bar.step_menu(1);
                cx.notify();
                true
            } else if pure_unmodified
                && matches!(
                    key,
                    "enter" | "return" | "down" | "arrowdown" | "arrow_down" | "space"
                )
            {
                if let Some(menu) = self.menu_bar.open_selected() {
                    self.open_top_menu_from_keyboard(menu, cx);
                    self.chrome_focus = Some(accessibility::ChromeStop::TopMenu(menu));
                }
                true
            } else if matches!(key, "escape" | "esc") {
                self.menu_bar.disarm();
                cx.notify();
                true
            } else if pure_unmodified {
                if let Some(menu) =
                    self.menu_for_armed_letter(key, ev.keystroke.key_char.as_deref())
                {
                    self.menu_bar.disarm();
                    self.open_top_menu_from_keyboard(menu, cx);
                    self.chrome_focus = Some(accessibility::ChromeStop::TopMenu(menu));
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if handled {
                cx.stop_propagation();
                return;
            }
            // Not a menu-bar key: leave armed mode and let the key continue to
            // its normal owner (terminal / QC / dock), so tapping Alt then a
            // non-mnemonic key never swallows input.
            if self.menu_bar.disarm() {
                cx.notify();
            }
        }
        if self.menu_mnemonics_allowed() && self.chrome_focus.is_some() {
            if self.handle_chrome_focus_key(ev, window, cx) {
                cx.stop_propagation();
                return;
            }
        }
        if self.tool_kind.is_none() && self.state.quick_connect.visible {
            if self.handle_quick_connect_key(ev, window, cx) {
                // The overlay consumed the key: claim it so no WM_CHAR is
                // generated for the platform input handler (whose gate is
                // false while Quick Connect is visible anyway).
                cx.stop_propagation();
                return;
            }
        }
        // Serial HEX-send input: while focused it owns plain typing, paste,
        // Backspace and Enter so no key leaks into the terminal or triggers
        // chrome/dock shortcuts behind the strip.
        if self.tool_kind.is_none()
            && self.serial_hex_focused
            && self.state.serial_advanced.visible
            && self.state.serial_advanced.hex_display
        {
            if self.handle_serial_hex_key(ev, window, cx) {
                cx.stop_propagation();
                return;
            }
        }
        // B6: Alt+<letter> access keys for the menu bar. A pure Alt chord
        // opens (or, when the key matches another title, switches to) the
        // matching top-level menu before the dock keyboard owner or the
        // terminal key handler can see it. AltGr (Ctrl+Alt), Shift/Win chords
        // and modal / Quick Connect states are excluded, so typing AltGr
        // characters in the terminal keeps its existing path.
        if self.menu_mnemonics_allowed() {
            if let Some(chord) = Self::keymap_chord_for_event(ev) {
                if let Some(menu) = self.top_menu_for_access_chord(&chord) {
                    self.open_top_menu_from_keyboard(menu, cx);
                    cx.stop_propagation();
                    return;
                }
            }
        }
        // D40 SFTP / Transfers dock keyboard ownership. While a dock owns the
        // keyboard, every key is consumed here and can never reach the
        // terminal key handler behind the dock: F5 refreshes the focused
        // pane, the other wired global shortcuts still run, and Ctrl+Q falls
        // through to the app-level Quit binding without touching the terminal.
        if let Some(panel) = self.dock_focus.filter(|_| self.tool_kind.is_none()) {
            let still_visible = self.state.panel_visible(panel);
            if still_visible {
                // Dock scope wins first (F5 refresh), then terminal-safe App
                // and Window bindings; the dock's own handlers consume the rest.
                if self.run_main_window_keymap(ev, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                match panel {
                    DockPanel::Sftp => {
                        self.handle_sftp_dock_key(ev, window, cx);
                    }
                    DockPanel::Transfers => {
                        self.handle_transfers_dock_key(ev, window, cx);
                    }
                    _ => {
                        // E4: Sessions / Tunnels side-dock traversal (rows,
                        // toolbar buttons, row Start/Stop, footer buttons).
                        self.handle_panel_dock_key(ev, window, cx);
                    }
                }
                // Always claim the event: keys the dock ignores must not leak
                // to the terminal either.
                cx.stop_propagation();
                return;
            }
            self.dock_focus = None;
            self.panel_focus = None;
        }
        // Stage D / S1: an independent native tool window has no main-shell
        // tab/dock/settings shortcuts or terminal key handler. Its own modal
        // key handler above has already consumed (or deliberately ignored) the
        // key; the only app-level chord, plain Ctrl+Q, is handled by the
        // binary's per-window keystroke interceptor.
        if self.tool_kind.is_some() {
            return;
        }
        // Unified main-window keymap (docs/design/shortcuts.md §2.5):
        // terminal scope -> terminal-safe App bindings -> PTY fallthrough, or
        // App -> Window on the chrome. All labels/overrides come from the same
        // table; there is no GPUI global Ctrl+Q binding any more.
        if self.run_main_window_keymap(ev, window, cx) {
            cx.stop_propagation();
            return;
        }
        if let Some(handler) = self.key_handler.clone() {
            handler(ev, window, cx);
        }
    }

    /// Consume a key while the serial HEX-send input is focused. Returns
    /// `false` only for Ctrl+Q so the app-level Quit binding still runs.
    /// The draft uses the shared D49 single-line model (`text_edit::Caret`):
    /// printable text / paste insert at the caret replacing the selection,
    /// Backspace/Delete, Left/Right/Home/End (Shift extends), Ctrl+A/C/X/V all
    /// work, Enter dispatches one `serial_hex_send([draft])` with a short
    /// cooldown and ignores key-repeat, Esc returns the keyboard to the
    /// terminal. No key reaches the terminal or the chrome/dock shortcuts.
    fn handle_serial_hex_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let keystroke = &ev.keystroke;
        let modifiers = keystroke.modifiers;
        if modifiers.control
            && !modifiers.alt
            && !modifiers.shift
            && !modifiers.platform
            && keystroke.key.eq_ignore_ascii_case("q")
        {
            return false;
        }
        if let Some(text) = quick_connect_prefer_text(
            ev.prefer_character_input,
            modifiers.control,
            modifiers.alt,
            keystroke.key_char.as_deref(),
        ) {
            if let Some(text) = text {
                self.serial_hex_insert(text, cx);
            }
            return true;
        }
        if modifiers.control || modifiers.alt || modifiers.platform {
            if modifiers.control && !modifiers.alt && !modifiers.platform {
                match keystroke.key.to_ascii_lowercase().as_str() {
                    "v" => {
                        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                            self.serial_hex_insert(&text, cx);
                        }
                    }
                    "a" => {
                        let mut caret = self.serial_hex_caret;
                        if text_edit::select_all(&self.serial_hex_draft, &mut caret) {
                            self.serial_hex_caret = caret;
                            cx.notify();
                        }
                    }
                    "c" => {
                        if let Some(selection) =
                            self.serial_hex_caret.selection(&self.serial_hex_draft)
                        {
                            cx.write_to_clipboard(ClipboardItem::new_string(selection.to_owned()));
                        }
                    }
                    "x" => {
                        let mut caret = self.serial_hex_caret;
                        let mut draft = std::mem::take(&mut self.serial_hex_draft);
                        if let Some(cut) = text_edit::cut(&mut draft, &mut caret) {
                            cx.write_to_clipboard(ClipboardItem::new_string(cut));
                            self.serial_hex_caret = caret;
                            if self.serial_hex_tab_id.is_none() {
                                self.serial_hex_tab_id = self.state.active_tab.clone();
                            }
                            cx.notify();
                        }
                        self.serial_hex_draft = draft;
                    }
                    _ => {}
                }
            }
            return true;
        }
        match keystroke.key.as_str() {
            "escape" | "esc" => {
                self.clear_serial_hex_focus();
                cx.notify();
                true
            }
            "enter" | "return" => {
                if super::serial_advanced::hex_send_allowed(
                    ev.is_held,
                    self.serial_hex_last_send
                        .map(|sent| sent.elapsed().as_millis()),
                ) && super::serial_advanced::hex_send_ready(
                    self.state.serial_advanced.visible,
                    self.state.serial_advanced.hex_display,
                    &self.serial_hex_draft,
                ) {
                    self.serial_hex_last_send = Some(std::time::Instant::now());
                    let action = super::serial_advanced::hex_send_action(&self.serial_hex_draft);
                    self.dispatch(action, window, cx);
                }
                true
            }
            "backspace" | "bs" => {
                if text_edit::backspace(&mut self.serial_hex_draft, &mut self.serial_hex_caret) {
                    cx.notify();
                }
                true
            }
            "delete" | "del" => {
                if text_edit::delete(&mut self.serial_hex_draft, &mut self.serial_hex_caret) {
                    cx.notify();
                }
                true
            }
            "left" | "arrowleft" | "arrow_left" => {
                let changed = text_edit::move_caret(
                    &self.serial_hex_draft,
                    &mut self.serial_hex_caret,
                    text_edit::Motion::Left,
                    modifiers.shift,
                );
                if changed {
                    cx.notify();
                }
                true
            }
            "right" | "arrowright" | "arrow_right" => {
                let changed = text_edit::move_caret(
                    &self.serial_hex_draft,
                    &mut self.serial_hex_caret,
                    text_edit::Motion::Right,
                    modifiers.shift,
                );
                if changed {
                    cx.notify();
                }
                true
            }
            "up" | "arrowup" | "arrow_up" | "home" => {
                let changed = text_edit::move_caret(
                    &self.serial_hex_draft,
                    &mut self.serial_hex_caret,
                    text_edit::Motion::Home,
                    modifiers.shift,
                );
                if changed {
                    cx.notify();
                }
                true
            }
            "down" | "arrowdown" | "arrow_down" | "end" => {
                let changed = text_edit::move_caret(
                    &self.serial_hex_draft,
                    &mut self.serial_hex_caret,
                    text_edit::Motion::End,
                    modifiers.shift,
                );
                if changed {
                    cx.notify();
                }
                true
            }
            "space" => {
                self.serial_hex_insert(" ", cx);
                true
            }
            "tab" => true,
            _ => {
                if let Some(text) = keystroke
                    .key_char
                    .as_deref()
                    .filter(|text| !text.is_empty())
                {
                    self.serial_hex_insert(text, cx);
                } else if keystroke.key.chars().count() == 1 {
                    let text = keystroke.key.clone();
                    self.serial_hex_insert(&text, cx);
                }
                true
            }
        }
    }

    /// Insert editable text into the serial HEX draft at the shared caret,
    /// replacing any selection and dropping control characters. The first
    /// local edit binds the draft to the current active tab id.
    fn serial_hex_insert(&mut self, text: &str, cx: &mut Context<Self>) {
        let text = super::serial_advanced::sanitize_draft(text);
        if text.is_empty() {
            return;
        }
        if self.serial_hex_tab_id.is_none() {
            self.serial_hex_tab_id = self.state.active_tab.clone();
        }
        if text_edit::insert(
            &mut self.serial_hex_draft,
            &mut self.serial_hex_caret,
            &text,
        ) {
            self.serial_hex_caret.clamp(&self.serial_hex_draft);
            cx.notify();
        }
    }

    /// Consume a key for the Quick Connect layer. Returns `false` only for
    /// Ctrl+Q so it still reaches the binary handler / global Quit binding.
    ///
    /// Form mode (`fields` non-empty): Tab / Shift+Tab walk the protocol
    /// tabs, projected fields, serial refresh, Connect, Save as Session and
    /// Close; Enter / Space activate the focused stop (Enter in a text field
    /// submits); Esc always hides the layer; text fields use the shared
    /// `text_edit` caret/selection model, Ctrl+A/C/X/V, IME preedit/commit and
    /// paste. Choice fields are Host-authoritative (Enter / Space / arrows emit
    /// `update_quick_connect_field` and wait for the projection).
    ///
    /// Legacy mode (older Host with no projected fields) keeps the old
    /// single-input contract: printable text via `keystroke.key_char`, Space,
    /// Backspace, Enter (submit), Escape (dismiss) and Ctrl+V. Dead keys /
    /// compose starts follow [`quick_connect_prefer_text`] in both modes.
    fn handle_quick_connect_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let keystroke = &ev.keystroke;
        let modifiers = keystroke.modifiers;

        // Ctrl+Q is the application-level Quit binding; let it through.
        if modifiers.control
            && !modifiers.alt
            && !modifiers.shift
            && !modifiers.platform
            && keystroke.key.eq_ignore_ascii_case("q")
        {
            return false;
        }

        if self.state.quick_connect.fields.is_empty() {
            return self.handle_quick_connect_legacy_key(ev, window, cx);
        }

        // Keep a valid form focus (normalization is idempotent after the Host
        // projection; this covers local/isolated tests too).
        self.state.quick_connect.normalize_focus();
        let focused_text = self.state.quick_connect.focused_text_field().is_some();

        // `prefer_character_input` keys: AltGr (Ctrl+Alt) appends its produced
        // text to the focused text field; every other prefer-character key is
        // a dead-key/compose start and is swallowed WITHOUT appending, even
        // when GPUI puts the dead accent in `key_char` (the same policy as the
        // terminal's `map_key`, see [`quick_connect_prefer_text`]).
        if let Some(text) = quick_connect_prefer_text(
            ev.prefer_character_input,
            modifiers.control,
            modifiers.alt,
            keystroke.key_char.as_deref(),
        ) {
            if let Some(text) = text {
                if focused_text {
                    self.quick_connect_insert_text(text, window, cx);
                }
            }
            return true;
        }

        if modifiers.control || modifiers.alt || modifiers.platform {
            if modifiers.control && !modifiers.alt && !modifiers.platform && focused_text {
                match keystroke.key.to_ascii_lowercase().as_str() {
                    "v" => {
                        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                            self.quick_connect_insert_text(text.trim(), window, cx);
                        }
                    }
                    "a" => self.quick_connect_select_all(cx),
                    "c" => self.quick_connect_copy_selection(cx),
                    "x" => self.quick_connect_cut_selection(window, cx),
                    _ => {}
                }
            }
            // Every other command chord is swallowed while the overlay is
            // open so terminal shortcuts cannot reach a session behind it.
            return true;
        }

        match keystroke.key.as_str() {
            "escape" | "esc" => {
                self.dispatch(ShellAction::CloseQuickConnect, window, cx);
                true
            }
            "tab" => {
                self.state.quick_connect.focus_step(!modifiers.shift);
                self.state.quick_connect.clamp_caret();
                cx.notify();
                true
            }
            "enter" | "return" | "space" if !focused_text => {
                self.activate_quick_connect_focus(window, cx);
                true
            }
            "enter" | "return" => {
                self.dispatch(ShellAction::QuickConnectFormSubmit, window, cx);
                true
            }
            _ if focused_text => match keystroke.key.as_str() {
                "backspace" | "bs" => {
                    self.quick_connect_apply_text_edit(text_edit::backspace, window, cx);
                    true
                }
                "delete" | "del" => {
                    self.quick_connect_apply_text_edit(text_edit::delete, window, cx);
                    true
                }
                "left" | "arrowleft" | "arrow_left" => {
                    self.quick_connect_move_caret(text_edit::Motion::Left, modifiers.shift, cx);
                    true
                }
                "right" | "arrowright" | "arrow_right" => {
                    self.quick_connect_move_caret(text_edit::Motion::Right, modifiers.shift, cx);
                    true
                }
                "up" | "arrowup" | "arrow_up" => {
                    self.quick_connect_move_caret(text_edit::Motion::Home, modifiers.shift, cx);
                    true
                }
                "down" | "arrowdown" | "arrow_down" => {
                    self.quick_connect_move_caret(text_edit::Motion::End, modifiers.shift, cx);
                    true
                }
                "home" => {
                    self.quick_connect_move_caret(text_edit::Motion::Home, modifiers.shift, cx);
                    true
                }
                "end" => {
                    self.quick_connect_move_caret(text_edit::Motion::End, modifiers.shift, cx);
                    true
                }
                "space" => {
                    self.quick_connect_insert_text(" ", window, cx);
                    true
                }
                _ => {
                    if let Some(text) = keystroke
                        .key_char
                        .as_deref()
                        .filter(|text| !text.is_empty())
                    {
                        self.quick_connect_insert_text(text, window, cx);
                    } else if keystroke.key.chars().count() == 1 {
                        let text = keystroke.key.clone();
                        self.quick_connect_insert_text(&text, window, cx);
                    }
                    // Named navigation/media keys are swallowed, never typed
                    // as their key names.
                    true
                }
            },
            _ => {
                // Non-text focus: arrows step a choice value / protocol tab;
                // every other key is swallowed so nothing edits text or leaks
                // to the terminal behind the layer.
                match keystroke.key.as_str() {
                    "left" | "arrowleft" | "arrow_left" | "up" | "arrowup" | "arrow_up" => {
                        self.quick_connect_step_choice_or_protocol(false, window, cx);
                    }
                    "right" | "arrowright" | "arrow_right" | "down" | "arrowdown"
                    | "arrow_down" => {
                        self.quick_connect_step_choice_or_protocol(true, window, cx);
                    }
                    _ => {}
                }
                true
            }
        }
    }

    /// Legacy single-input Quick Connect key path (older Host projection with
    /// no form fields). Kept verbatim so the old input/rows keyboard contract
    /// keeps working; Esc / Enter / Backspace / text / Ctrl+V stay on the same
    /// Host calls as before.
    fn handle_quick_connect_legacy_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let keystroke = &ev.keystroke;
        let modifiers = keystroke.modifiers;

        if let Some(text) = quick_connect_prefer_text(
            ev.prefer_character_input,
            modifiers.control,
            modifiers.alt,
            keystroke.key_char.as_deref(),
        ) {
            if let Some(text) = text {
                self.append_quick_connect_text(text, window, cx);
            }
            return true;
        }

        if modifiers.control || modifiers.alt || modifiers.platform {
            let is_v = keystroke.key.eq_ignore_ascii_case("v")
                || keystroke
                    .key_char
                    .as_deref()
                    .is_some_and(|ch| ch.eq_ignore_ascii_case("v"));
            if modifiers.control && !modifiers.alt && !modifiers.platform && is_v {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.append_quick_connect_text(text.trim(), window, cx);
                }
            }
            // Every other command chord is swallowed while the overlay is
            // open so terminal shortcuts cannot reach a session behind it.
            return true;
        }

        match keystroke.key.as_str() {
            "escape" | "esc" => {
                self.dispatch(ShellAction::CloseQuickConnect, window, cx);
                true
            }
            "enter" | "return" => {
                self.dispatch(ShellAction::QuickConnectSubmit, window, cx);
                true
            }
            "backspace" | "bs" => {
                let mut text = self.state.quick_connect.input.clone();
                if text.pop().is_some() {
                    self.dispatch(ShellAction::QuickConnectInput { text }, window, cx);
                }
                true
            }
            "space" => {
                self.append_quick_connect_text(" ", window, cx);
                true
            }
            _ => {
                if let Some(text) = keystroke
                    .key_char
                    .as_deref()
                    .filter(|text| !text.is_empty())
                {
                    self.append_quick_connect_text(text, window, cx);
                } else if keystroke.key.chars().count() == 1 {
                    let text = keystroke.key.clone();
                    self.append_quick_connect_text(&text, window, cx);
                }
                // Named navigation/media keys are swallowed, never typed as
                // their key names.
                true
            }
        }
    }

    /// Activate the focused non-text Quick Connect stop (Enter / Space).
    fn activate_quick_connect_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(focus) = self.state.quick_connect.focus.clone() else {
            return;
        };
        match focus {
            QuickConnectFocus::Protocol(id) => {
                if self.state.quick_connect.protocol_id() != id.as_str() {
                    self.dispatch(
                        ShellAction::QuickConnectProtocol { protocol: id },
                        window,
                        cx,
                    );
                } else {
                    cx.notify();
                }
            }
            QuickConnectFocus::Field(id) => {
                let is_choice = self
                    .state
                    .quick_connect
                    .field(&id)
                    .is_some_and(|field| field.is_choice());
                let is_text = self
                    .state
                    .quick_connect
                    .field(&id)
                    .is_some_and(|field| field.is_text());
                if is_choice {
                    self.quick_connect_cycle_choice(&id, true, window, cx);
                } else if is_text {
                    self.dispatch(ShellAction::QuickConnectFormSubmit, window, cx);
                }
            }
            QuickConnectFocus::RefreshSerialPorts => {
                self.dispatch(ShellAction::RefreshQuickConnectSerialPorts, window, cx);
            }
            QuickConnectFocus::Submit => {
                self.dispatch(ShellAction::QuickConnectFormSubmit, window, cx);
            }
            QuickConnectFocus::SaveAsSession => {
                self.dispatch(ShellAction::QuickConnectSaveSession, window, cx);
            }
            QuickConnectFocus::Dismiss => {
                self.dispatch(ShellAction::CloseQuickConnect, window, cx);
            }
        }
    }

    /// Arrow navigation on a non-text stop: a choice field cycles its Host
    /// options; a protocol tab roves across SSH / Telnet / Serial and switches
    /// through `set_quick_connect_protocol` when the target differs.
    fn quick_connect_step_choice_or_protocol(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(focus) = self.state.quick_connect.focus.clone() else {
            return;
        };
        match focus {
            QuickConnectFocus::Field(id) => {
                if self
                    .state
                    .quick_connect
                    .field(&id)
                    .is_some_and(|field| field.is_choice())
                {
                    self.quick_connect_cycle_choice(&id, forward, window, cx);
                }
            }
            QuickConnectFocus::Protocol(id) => {
                let order = ["ssh", "telnet", "serial"];
                if let Some(index) = order.iter().position(|candidate| *candidate == id) {
                    let next =
                        (index as isize + if forward { 1 } else { -1 }).rem_euclid(3) as usize;
                    let target = order[next].to_owned();
                    self.dispatch(
                        ShellAction::QuickConnectFocus {
                            focus: QuickConnectFocus::Protocol(target.clone()),
                        },
                        window,
                        cx,
                    );
                    if self.state.quick_connect.protocol_id() != target.as_str() {
                        self.dispatch(
                            ShellAction::QuickConnectProtocol { protocol: target },
                            window,
                            cx,
                        );
                    }
                }
            }
            _ => {}
        }
    }

    /// Cycle one Host-projected choice field through its `options` (Enter /
    /// Space / arrows). No optimistic selection: the Host projection updates
    /// the value; the focus ring stays on the field.
    fn quick_connect_cycle_choice(
        &mut self,
        field_id: &str,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(field) = self.state.quick_connect.field(field_id) else {
            return;
        };
        if !field.is_choice() || field.options.is_empty() {
            return;
        }
        let len = field.options.len() as isize;
        let current = field
            .options
            .iter()
            .position(|option| option.id == field.value)
            .map(|index| index as isize);
        let next = match current {
            Some(index) => (index + if forward { 1 } else { -1 }).rem_euclid(len) as usize,
            None if forward => 0,
            None => field.options.len() - 1,
        };
        let value = field.options[next].id.clone();
        self.dispatch(
            ShellAction::QuickConnectField {
                field_id: field_id.to_owned(),
                value,
            },
            window,
            cx,
        );
        self.state.quick_connect.focus = Some(QuickConnectFocus::Field(field_id.to_owned()));
        self.state.quick_connect.clamp_caret();
        cx.notify();
    }

    /// Apply one caret-aware edit (`text_edit` model) to the focused text field
    /// and send the full new value through `update_quick_connect_field`. The
    /// Host projection confirms the optimistic value (pending echo guard).
    fn quick_connect_apply_text_edit(
        &mut self,
        edit: impl FnOnce(&mut String, &mut text_edit::Caret) -> bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(field) = self.state.quick_connect.focused_text_field() else {
            return false;
        };
        let field_id = field.id.clone();
        let mut value = field.value.clone();
        let mut caret = self.state.quick_connect.caret;
        if !edit(&mut value, &mut caret) {
            return false;
        }
        self.state.quick_connect.caret = caret;
        self.dispatch(
            ShellAction::QuickConnectField { field_id, value },
            window,
            cx,
        );
        // The caret may have moved even when the value was already the pending
        // text (apply_local returned false); keep the field repainting.
        cx.notify();
        true
    }

    /// Insert text at the focused `text` field's caret (single-line: line
    /// breaks from paste become spaces).
    fn quick_connect_insert_text(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = flatten_quick_connect_text(text);
        if text.is_empty() {
            return;
        }
        self.quick_connect_apply_text_edit(
            |value, caret| text_edit::insert(value, caret, &text),
            window,
            cx,
        );
    }

    fn quick_connect_select_all(&mut self, cx: &mut Context<Self>) {
        let Some(field) = self.state.quick_connect.focused_text_field() else {
            return;
        };
        let value = field.value.clone();
        let mut caret = self.state.quick_connect.caret;
        if text_edit::select_all(&value, &mut caret) {
            self.state.quick_connect.caret = caret;
            cx.notify();
        }
    }

    fn quick_connect_copy_selection(&mut self, cx: &mut Context<Self>) {
        let Some(field) = self.state.quick_connect.focused_text_field() else {
            return;
        };
        let value = field.value.clone();
        if let Some(selection) = self.state.quick_connect.caret.selection(&value) {
            cx.write_to_clipboard(ClipboardItem::new_string(selection.to_owned()));
        }
    }

    fn quick_connect_cut_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.state.quick_connect.focused_text_field() else {
            return;
        };
        let field_id = field.id.clone();
        let mut value = field.value.clone();
        let mut caret = self.state.quick_connect.caret;
        let Some(cut) = text_edit::cut(&mut value, &mut caret) else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(cut));
        self.state.quick_connect.caret = caret;
        self.dispatch(
            ShellAction::QuickConnectField { field_id, value },
            window,
            cx,
        );
        cx.notify();
    }

    fn quick_connect_move_caret(
        &mut self,
        motion: text_edit::Motion,
        extend: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(field) = self.state.quick_connect.focused_text_field() else {
            return;
        };
        let value = field.value.clone();
        let mut caret = self.state.quick_connect.caret;
        if text_edit::move_caret(&value, &mut caret, motion, extend) {
            self.state.quick_connect.caret = caret;
            cx.notify();
        }
    }

    fn append_quick_connect_text(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // New form: platform paste / IME commits insert at the focused text
        // field's caret. Legacy projection with no fields keeps the old
        // Host-backed single-input append below.
        if !self.state.quick_connect.fields.is_empty() {
            self.quick_connect_insert_text(text, window, cx);
            return;
        }
        // The target is a single-line field: flatten line breaks from a
        // pasted multi-line block into spaces before handing it to the Host.
        let text = flatten_quick_connect_text(text);
        if text.is_empty() {
            return;
        }
        let mut next = self.state.quick_connect.input.clone();
        next.push_str(&text);
        self.dispatch(ShellAction::QuickConnectInput { text: next }, window, cx);
    }

    /// Keyboard routing while the close-tabs confirmation is visible.
    ///
    /// Mirrors the Slint `CompactConfirmWindow` dialog scope:
    /// * Escape cancels through the same `CancelCloseTabs` path as the Cancel
    ///   button / scrim click. The confirm is a non-blocking confirmation, so
    ///   the L2 Esc rule applies; Slint's `dialog_scope` accepts Esc for every
    ///   confirm kind.
    /// * Enter does **not** confirm (Slint: "no Enter-to-confirm by default";
    ///   the destructive confirm is never default-focused).
    /// * Every other key is swallowed. In the Slint Shell the main window is
    ///   disabled while the confirm window is open, so no terminal / Quick
    ///   Connect / shortcut key can reach it; here the root key handler returns
    ///   before the terminal key handler and Quick Connect field.
    fn handle_close_tabs_confirm_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keystroke = &ev.keystroke;
        let modifiers = keystroke.modifiers;
        if !modifiers.control && !modifiers.alt && !modifiers.platform {
            match keystroke.key.as_str() {
                "escape" | "esc" => {
                    self.dispatch(ShellAction::CancelCloseTabs, window, cx);
                }
                "tab" => {
                    self.close_tabs_focus = self.close_tabs_focus.other();
                    cx.notify();
                }
                "enter" | "return" | "space" => {
                    match destructive_confirm_activation(self.close_tabs_focus) {
                        DestructiveConfirmActivation::Cancel => {
                            self.dispatch(ShellAction::CancelCloseTabs, window, cx);
                        }
                        DestructiveConfirmActivation::Confirm => {
                            let dont_ask = self.state.close_tabs_confirm.dont_ask_again;
                            self.dispatch(ShellAction::ConfirmCloseTabs { dont_ask }, window, cx);
                        }
                    }
                }
                _ => {}
            }
        }
        // Everything else (including printable text) is consumed.
    }

    /// One keydown for the Host-driven MCP consent dialog.
    ///
    /// Safety contract: the dialog opens with **Reject** focused and Enter /
    /// Space only activate the focused control, so a reflexive Enter rejects
    /// rather than grants. Esc always rejects. Tab / Shift+Tab cycle
    /// Reject ↔ Allow. Every key is consumed by the caller; a
    /// repeated decision while one is in flight is ignored by
    /// [`Self::mcp_consent_submit`] (the Host projection still owns closing).
    fn handle_mcp_consent_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use mcp_control::McpConsentKeyAction as ConsentKey;
        if self.mcp_consent_submitting() {
            return;
        }
        let keystroke = &ev.keystroke;
        let modifiers = keystroke.modifiers;
        match mcp_control::consent_key_action(
            keystroke.key.as_str(),
            modifiers.control,
            modifiers.alt,
            modifiers.shift,
            modifiers.platform,
            self.mcp_consent.focus,
        ) {
            ConsentKey::Reject => self.mcp_consent_submit(false, window, cx),
            ConsentKey::Accept => self.mcp_consent_submit(true, window, cx),
            ConsentKey::Focus(focus) => {
                self.mcp_consent.focus = focus;
                cx.notify();
            }
            ConsentKey::None => {}
        }
    }

    /// Whether a consent decision was sent to the Host and is still in flight
    /// (short guard that ignores double activations; see
    /// [`mcp_control::CONSENT_RETRY_WINDOW`]).
    pub(crate) fn mcp_consent_submitting(&self) -> bool {
        self.mcp_consent.submitting(std::time::Instant::now())
    }

    /// Send the real Host `resolve_mcp_consent([accept, false])` call.
    ///
    /// The dialog no longer exposes a "Don't ask again" checkbox: the second
    /// argument is always `false` (session-scoped approval reuse and timeout
    /// are Host policy, not a persisted global auto-approval). No optimistic
    /// local close: the dialog stays until the Host projection drops
    /// `mcp_consent_visible` (the Host state machine is authoritative and
    /// completes the blocked `request_control` worker only on that decision).
    pub(crate) fn mcp_consent_submit(
        &mut self,
        accept: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.mcp_consent_submitting() {
            return;
        }
        self.mcp_consent.note_submitted();
        let args = mcp_control::consent_host_args(accept);
        self.ime.set_accepts_text(false);
        self.dispatch(
            ShellAction::HostUiCall {
                method: "resolve_mcp_consent",
                args,
            },
            window,
            cx,
        );
        cx.notify();
    }
}

impl Focusable for ShellView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Platform text input for the terminal (IME **commit-only**, no inline preedit).
///
/// This is the GPUI `EntityInputHandler` side of the contract documented in
/// `terminal_input.rs` ("EntityInputHandler wiring"):
///
/// * `replace_text_in_range` — IME commit (`GCS_RESULTSTR`) / direct `WM_CHAR`
///   text: runs [`ImeCommitAdapter::handle`] and forwards a non-empty
///   `TerminalInputAction::SendText` as `send_active_terminal_input` (raw
///   UTF-8, exactly like the keydown `SendText` arm). Empty text sends nothing.
/// * `replace_and_mark_text_in_range` — composition update (`GCS_COMPSTR`):
///   only tracks preedit in the adapter; **never** sends or paints it (the
///   Slint Shell also has no preedit). The UTF-16 ranges and returned `None`
///   are ignored: there is no terminal document to mark.
/// * `unmark_text` — drops the pending composition without sending it (an
///   unmark is not a commit). The Windows backend never calls it; implemented
///   because the trait requires it on other platforms.
/// * `paste` — overridden so a platform-initiated paste with text goes through
///   the Host's `paste_text_into_terminal` (same call as Ctrl+V), never through
///   the raw-commit path. A non-text item does nothing and never falls back to
///   the Host clipboard buffer. Ctrl+V itself remains a keydown →
///   `TerminalInputAction::Paste` in `main.rs`.
/// * `accepts_text_input` — true only while the terminal owns the keyboard
///   (Terminal workspace, not Quick Connect, not the close-tabs modal, key
///   handler installed, shell focus focused). Every text callback re-checks
///   the same predicate and sets the adapter gate, so stale platform events
///   after the overlay/modal appears are dropped and pending preedit is
///   cleared.
/// * `selected_text_range` → an empty selection at 0..0; `text_for_range`,
///   `marked_text_range`, `character_index_for_point` → `None` (the terminal
///   has no editable document). `bounds_for_range` returns a small caret rect
///   near the terminal's bottom-left from the workspace `element_bounds`; the
///   view does not track the terminal cursor, so this is a placement hint for
///   the IME candidate window, not a cursor claim.
///
/// Plain keydown typing stays on the key handler path; `main.rs` claims those
/// keydowns (`claims_keydown` → `cx.stop_propagation()`) so Windows does not
/// also deliver `WM_CHAR` here. Real Microsoft Pinyin / Japanese IME input,
/// candidate-window placement and real cancel/unmark behaviour are not yet
/// exercised end to end.
impl ShellView {
    /// Stage F / task-4: whether the main window's Quick Connect target field
    /// currently owns platform text input (IME composition, `WM_CHAR` commits,
    /// platform paste). Mirrors the key-routing precedence in `on_key_down`:
    /// Quick Connect is below every modal/overlay/popup/chrome-ring state and
    /// owns text only while none of them is active.
    pub(crate) fn quick_connect_owns_text_input(&self, window: &Window) -> bool {
        if self.tool_kind.is_some()
            || !self.state.quick_connect.visible
            || !self.focus.is_focused(window)
        {
            return false;
        }
        if self.window_close_prompt_visible()
            || self.panel_gesture_active()
            || self.split_drag.is_some()
            || self.text_menu.is_open()
            || self.close_tabs_confirm_active()
            || self.state.mcp_consent_visible
            || self.quick_commands_modal_active()
            || self.sftp_keyboard_active()
            || self.text_prompt_active()
            || self.confirm_prompt_active()
            || self.about_active()
            || self.popup.is_some()
            || self.chrome_focus.is_some()
        {
            return false;
        }
        // In-shell overlays (isolated view tests / non-native hosting) still
        // sit above Quick Connect; native-hosted kinds are not active here.
        ![
            ToolWindowKind::Auth,
            ToolWindowKind::KnownHosts,
            ToolWindowKind::Proxies,
            ToolWindowKind::ThemeManager,
            ToolWindowKind::PrivateKeys,
            ToolWindowKind::SessionEditor,
            ToolWindowKind::FolderEditor,
            ToolWindowKind::Find,
            ToolWindowKind::SessionsManager,
            ToolWindowKind::Logging,
            ToolWindowKind::Settings,
        ]
        .iter()
        .any(|kind| self.surface_active(*kind))
            // New form: only the focused `text` field owns platform IME text;
            // choice / button stops keep the keyboard on the shell key handler.
            // A legacy projection with no fields keeps the single-input path.
            && (self.state.quick_connect.fields.is_empty()
                || self.state.quick_connect.focused_text_field().is_some())
    }
}

impl EntityInputHandler for ShellView {
    fn text_for_range(
        &mut self,
        _range: Range<usize>,
        _adjusted_range: &mut Option<Range<usize>>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _ignore_disabled_input: bool,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: 0..0,
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        None
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let accepts = self.terminal_owns_text_input(window);
        self.ime.set_accepts_text(accepts);
        // Cancel/drop a pending composition; never flush the old preedit.
        let _ = self.ime.handle(ImeHandlerEvent::UnmarkText);
        // Stage F / task-4: `WM_IME_ENDCOMPOSITION` (and other platforms'
        // unmark) drop the visible inline preedit without committing it.
        if self.ime_preedit.clear() {
            cx.notify();
        }
    }

    fn paste(&mut self, item: ClipboardItem, window: &mut Window, cx: &mut Context<Self>) {
        // A platform paste ends any pending composition; the old preedit is
        // discarded, never committed.
        let had_preedit = self.ime_preedit.clear();
        // Saved Sessions tree inline rename: a platform paste appends to the
        // local draft (single-line: control characters / line breaks dropped).
        if self.saved_rename_owns_text_input(window) {
            self.ime.set_accepts_text(false);
            if let Some(text) = item.text() {
                self.saved_rename_append(&text, cx);
            }
            if had_preedit {
                cx.notify();
            }
            return;
        }
        // Serial HEX-send input: platform paste inserts at the shared caret
        // (replacing any selection), never into the terminal or Host state.
        if self.serial_hex_owns_text_input(window) {
            self.ime.set_accepts_text(false);
            if let Some(text) = item.text() {
                self.serial_hex_insert(&text, cx);
            } else if had_preedit {
                cx.notify();
            }
            return;
        }
        // Embedded main-window Settings (fallback when Settings is not in its
        // native tool window): paste belongs to the focused number/MCP field.
        if self.settings_inline_text_owns_input(window) {
            if let Some(text) = item.text() {
                self.route_settings_committed_text(&text, window, cx);
            } else {
                self.ime.set_accepts_text(false);
            }
            if had_preedit {
                cx.notify();
            }
            return;
        }
        // Stage E / E5: a platform-initiated paste inside a tool window routes
        // its text into that tool's focused field (the tool's own Ctrl+V
        // keydown path is unchanged).
        if self.tool_kind.is_some() && self.tool_owns_text_input(window) {
            if let Some(text) = item.text() {
                self.route_tool_committed_text(&text, window, cx);
            }
            if had_preedit {
                cx.notify();
            }
            return;
        }
        // Stage F / task-4: a platform paste into the main window's Quick
        // Connect field extends its Host-backed input (newlines flattened like
        // typed/pasted text there); it never reaches the terminal behind it.
        if self.tool_kind.is_none() && self.quick_connect_owns_text_input(window) {
            self.ime.set_accepts_text(false);
            if let Some(text) = item.text() {
                self.append_quick_connect_text(&text, window, cx);
            }
            if had_preedit {
                cx.notify();
            }
            return;
        }
        let accepts = self.terminal_owns_text_input(window);
        self.ime.set_accepts_text(accepts);
        if !accepts {
            if had_preedit {
                cx.notify();
            }
            return;
        }
        // Platform paste carries its own clipboard item: text goes through the
        // Host's paste path (`paste_text_into_terminal`); a non-text item is
        // ignored (no fallback to the Host clipboard buffer). Do NOT fall
        // through to the default `replace_text_in_range`, which would turn a
        // paste into a raw SendText commit.
        if let Some((method, args)) = handler_paste_ui_call(item.text().as_deref()) {
            self.emit_ime_call(method, args);
        }
        if had_preedit {
            cx.notify();
        }
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Stage F / task-4: any commit (`GCS_RESULTSTR`, `WM_CHAR`) ends the
        // inline preedit first; the committed text then takes the existing
        // path exactly once (raw Host input / the tool field's key handler).
        let had_preedit = self.ime_preedit.clear();
        // Plugin surfaces own committed platform text first (topmost prompt, or
        // a Plugin Manager settings field): route it through the same synthetic
        // `ime-commit` keydown the regular key handler uses.
        if self.plugin_prompt_active()
            || (self.surface_active(ToolWindowKind::Plugins)
                && self.plugin_ui.setting_focus.is_some())
        {
            self.ime.set_accepts_text(false);
            let committed = KeyDownEvent {
                keystroke: gpui::Keystroke {
                    modifiers: gpui::Modifiers::default(),
                    key: "ime-commit".to_owned(),
                    key_char: Some(text.to_owned()),
                },
                is_held: false,
                prefer_character_input: false,
            };
            self.on_key_down(&committed, window, cx);
            if had_preedit {
                cx.notify();
            }
            return;
        }
        // Saved Sessions tree inline rename: IME commits / WM_CHAR append to
        // the local draft and never reach the terminal IME adapter or Host.
        if self.saved_rename_owns_text_input(window) {
            self.ime.set_accepts_text(false);
            self.saved_rename_append(text, cx);
            if had_preedit {
                cx.notify();
            }
            return;
        }
        // Serial HEX-send input: IME commits / WM_CHAR insert at the shared
        // caret, never to the terminal and never to Host state.
        if self.serial_hex_owns_text_input(window) {
            self.ime.set_accepts_text(false);
            self.serial_hex_insert(text, cx);
            if had_preedit {
                cx.notify();
            }
            return;
        }
        // Embedded main-window Settings: committed platform text goes to the
        // focused number/MCP field, never to the terminal adapter behind it.
        if self.settings_inline_text_owns_input(window) {
            self.route_settings_committed_text(text, window, cx);
            if had_preedit {
                cx.notify();
            }
            return;
        }
        // Stage E / E5 (tool-window IME): in a tool window the committed text
        // (WM_CHAR / WM_IME_CHAR / IME GCS_RESULTSTR / platform paste) is routed
        // into the tool's focused text field through its own key handler. It
        // never goes through the terminal IME adapter or the Host.
        if self.tool_kind.is_some() {
            self.ime.set_accepts_text(false);
            if self.tool_owns_text_input(window) {
                self.route_tool_committed_text(text, window, cx);
            }
            if had_preedit {
                cx.notify();
            }
            return;
        }
        // Stage F / task-4: main-window Quick Connect commits append the
        // committed text to the Host-backed target field (same path as typed
        // `QuickConnectInput` text). Composition text itself was never sent.
        if self.quick_connect_owns_text_input(window) {
            self.ime.set_accepts_text(false);
            self.append_quick_connect_text(text, window, cx);
            if had_preedit {
                cx.notify();
            }
            return;
        }
        let accepts = self.terminal_owns_text_input(window);
        self.ime.set_accepts_text(accepts);
        let action = self.ime.handle(ImeHandlerEvent::ReplaceText {
            replacement_range: range,
            text: text.to_owned(),
        });
        // Only a non-empty commit while the terminal owns text input yields
        // `SendText`; the adapter returns `None` for empty text / dropped
        // events. `SendText` maps to `send_active_terminal_input` (raw UTF-8).
        if let Some((method, args)) = action.to_ui_call() {
            self.emit_ime_call(method, args);
        }
        if had_preedit {
            cx.notify();
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _range: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Stage F / task-4: the composing text is shown inline at the caret and
        // tracked here only. It is never sent to the PTY / Host, never inserted
        // into a tool field's buffer and never written to a Host-projected
        // value. An empty `new_text` (Microsoft Pinyin Esc) clears it.
        if self.saved_rename_owns_text_input(window) {
            // Inline Saved Sessions rename: track the composing text only;
            // the field paints it inline at the caret, nothing is committed
            // until `replace_text_in_range` receives the result string.
            self.ime.set_accepts_text(false);
            let changed = self.ime_preedit.mark(new_text, new_selected_range);
            if changed {
                window.invalidate_character_coordinates();
                cx.notify();
            }
            return;
        }
        // Serial HEX-send input: track composition only; the commit arrives
        // through `replace_text_in_range` above.
        if self.serial_hex_owns_text_input(window) {
            self.ime.set_accepts_text(false);
            let changed = self.ime_preedit.mark(new_text, new_selected_range);
            if changed {
                window.invalidate_character_coordinates();
                cx.notify();
            }
            return;
        }
        if self.tool_kind.is_some() {
            self.ime.set_accepts_text(false);
            let changed = if self.tool_owns_text_input(window) {
                self.ime_preedit.mark(new_text, new_selected_range)
            } else {
                self.ime_preedit.clear()
            };
            if changed {
                window.invalidate_character_coordinates();
                cx.notify();
            }
            return;
        }
        // Stage F / task-4: Quick Connect shows its composing text inline at
        // the end of its Host-backed target text; nothing is sent while
        // composing.
        if self.quick_connect_owns_text_input(window) {
            self.ime.set_accepts_text(false);
            let changed = self.ime_preedit.mark(new_text, new_selected_range);
            if changed {
                window.invalidate_character_coordinates();
                cx.notify();
            }
            return;
        }
        let accepts = self.terminal_owns_text_input(window);
        self.ime.set_accepts_text(accepts);
        // Track the composition in the commit adapter (unchanged commit/cancel
        // state machine) and keep the visible inline preedit in sync.
        let _ = self
            .ime
            .handle(ImeHandlerEvent::MarkText(new_text.to_owned()));
        let changed = if accepts {
            self.ime_preedit.mark(new_text, new_selected_range)
        } else {
            self.ime_preedit.clear()
        };
        if changed {
            // Repaint the inline overlay at the Host cursor cell and ask the
            // platform to move the candidate window there too.
            window.invalidate_character_coordinates();
            cx.notify();
        }
    }

    fn bounds_for_range(
        &mut self,
        _range_utf16: Range<usize>,
        element_bounds: Bounds<gpui::Pixels>,
        window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Bounds<gpui::Pixels>> {
        // Stage F / task-4: in the main window the shown terminal snapshot's
        // Host cursor cell gives the real caret rect (the workspace rect
        // `element_bounds` is the terminal bitmap origin). In a tool window the
        // focused field's caret bar recorded its bounds during the last paint
        // (see `ime_preedit::paint_scope`). Fall back to a small rect near the
        // workspace's bottom-left only when neither is available.
        if self.tool_kind.is_none() && !self.state.quick_connect.visible {
            if let TerminalSlot::Image {
                cursor: Some((column, row)),
                cell_size,
                ..
            } = &self.terminal
            {
                if let Some(geometry) = super::ime_preedit::terminal_preedit_geometry(
                    Some((*column, *row)),
                    *cell_size,
                    window.scale_factor(),
                ) {
                    return Some(Bounds::new(
                        point(
                            px(element_bounds.origin.x.as_f32() + geometry.x),
                            px(element_bounds.origin.y.as_f32() + geometry.y),
                        ),
                        size(px(geometry.cell_width.max(2.0)), px(geometry.cell_height)),
                    ));
                }
            }
        } else if let Some(caret) = *self.ime_caret_probe.borrow() {
            return Some(caret);
        }
        let caret_height = 18.0_f32;
        let x = element_bounds.origin.x.as_f32() + 4.0;
        let bottom = element_bounds.origin.y.as_f32() + element_bounds.size.height.as_f32();
        let y = (bottom - caret_height).max(element_bounds.origin.y.as_f32());
        Some(Bounds::new(
            point(px(x), px(y)),
            size(px(2.0), px(caret_height)),
        ))
    }

    fn character_index_for_point(
        &mut self,
        _point: gpui::Point<gpui::Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }

    fn accepts_text_input(&self, window: &mut Window, _cx: &mut Context<Self>) -> bool {
        // Stage E / E5: every independent tool window is a commit-only text
        // surface while its root focus is held (the OS IME context is attached
        // only for the focused window, so the main terminal's IME state never
        // leaks across windows).
        if self.tool_kind.is_some() {
            return self.tool_owns_text_input(window);
        }
        // Stage F / task-4: Quick Connect is a main-window text surface too; it
        // owns the IME context while visible (terminal behind it does not), so
        // real composition/commit reaches its Host-backed field.
        self.terminal_owns_text_input(window)
            || self.quick_connect_owns_text_input(window)
            || self.saved_rename_owns_text_input(window)
            || self.serial_hex_owns_text_input(window)
            || self.settings_inline_text_owns_input(window)
    }
}

impl Render for ShellView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Read the live window appearance before resolving the chrome theme;
        // an OS switch also arrives through `observe_appearance` (the only
        // notification point on Windows when nothing else repaints).
        let system_dark = window_is_dark(window.appearance());
        if system_dark != self.system_dark {
            self.system_dark = system_dark;
            self.sync_theme();
        }
        self.apply_titlebar_theme(window);
        let theme = self.theme.clone();
        let state = self.state.shared();
        let viewport = window.viewport_size();
        let window_active = window.is_window_active();

        let mut root = div()
            .id("shell-root")
            .role(Role::Application)
            .aria_label("gTerm")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme.window_bg)
            .text_color(theme.text_primary)
            .text_size(px(13.0))
            .overflow_hidden();

        // Task-48 / D47: independent native tool-window root. The OS window keeps
        // its native titlebar; its content is only the tool surface (no menu bar,
        // docks, tab strip or terminal). Always install the root key handler so
        // the tool's modal keyboard contract (Esc, field typing, Tab) works in
        // this OS window exactly as it did in the in-shell overlay.
        if self.tool_kind.is_some() {
            // Native tool windows start directly below the OS titlebar. Keep a
            // uniform top inset so their first row never appears glued to or
            // drawn over the titlebar.
            let root =
                root.pt(px(8.0))
                    .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                        this.on_key_down(ev, window, cx)
                    }));
            let root = self.render_tool(root, &theme, window, cx);
            // E12 (task-87): the text-field context menu is painted topmost in
            // this native tool window too, above the tool surface it belongs to
            // (and never in the main window).
            self.sync_text_menu_fade(cx);
            let root = if self.text_menu.is_open() || self.text_menu.has_closing() {
                let layer = self.text_menu_layer(
                    &theme,
                    viewport.width.as_f32(),
                    viewport.height.as_f32(),
                    cx,
                );
                root.child(layer)
            } else {
                root
            };
            // Plugin prompt overlay: topmost in this tool window too.
            if let Some(overlay) = self.plugin_prompt_overlay(&theme, cx) {
                return root.child(overlay);
            }
            return root;
        }

        // B6: track pure Alt presses so the menu bar advertises (and
        // Alt+<letter> opens) its access keys. Always attached, independent
        // of whether a key/scroll handler is wired.
        root = root.on_modifiers_changed(cx.listener(
            |this, ev: &ModifiersChangedEvent, _window, cx| this.on_modifiers_changed(ev, cx),
        ));

        if self.key_handler.is_some()
            || state.quick_connect.visible
            || self.close_tabs_confirm_active()
            || state.mcp_consent_visible
            || self.plugin_prompt_active()
            || self.about_active()
            || self.popup.is_some()
            || self.surface_active(ToolWindowKind::Settings)
            || self.surface_active(ToolWindowKind::Auth)
            || self.text_prompt_active()
            || self.confirm_prompt_active()
            || self.surface_active(ToolWindowKind::SessionEditor)
            || self.surface_active(ToolWindowKind::FolderEditor)
            || self.surface_active(ToolWindowKind::KnownHosts)
            || self.surface_active(ToolWindowKind::Proxies)
            || self.surface_active(ToolWindowKind::ThemeManager)
            || self.surface_active(ToolWindowKind::PrivateKeys)
            || self.surface_active(ToolWindowKind::Find)
            || self.surface_active(ToolWindowKind::SessionsManager)
            || self.surface_active(ToolWindowKind::Logging)
            || self.sftp_keyboard_active()
        {
            root =
                root.on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                    this.on_key_down(ev, window, cx)
                }));
        }
        // While Quick Connect is open the wheel must not scroll the terminal
        // behind the overlay; the overlay's own row list is scrollable. The
        // close-tabs confirmation is modal: the terminal behind it must not
        // scroll either.
        if !state.quick_connect.visible
            && !self.close_tabs_confirm_active()
            && !state.mcp_consent_visible
            && !self.plugin_prompt_active()
            && !self.surface_active(ToolWindowKind::Settings)
            && !self.surface_active(ToolWindowKind::Auth)
            && !self.text_prompt_active()
            && !self.confirm_prompt_active()
            && !self.surface_active(ToolWindowKind::SessionEditor)
            && !self.surface_active(ToolWindowKind::FolderEditor)
            && !self.surface_active(ToolWindowKind::KnownHosts)
            && !self.surface_active(ToolWindowKind::Proxies)
            && !self.surface_active(ToolWindowKind::ThemeManager)
            && !self.surface_active(ToolWindowKind::PrivateKeys)
            && !self.surface_active(ToolWindowKind::Find)
            && !self.surface_active(ToolWindowKind::SessionsManager)
            && !self.surface_active(ToolWindowKind::Logging)
            && !self.sftp_keyboard_active()
        {
            if let Some(handler) = self.scroll_handler.clone() {
                // Only forward wheel events that target the terminal workspace
                // itself (bounds captured by the size-probe canvas). Scrolling
                // the SFTP / Transfers / side-dock lists, tab strip, menus or
                // status bar must not scroll the terminal behind them.
                let scroll_origin = self.terminal_origin.clone();
                let scroll_metrics = self.viewport_metrics.clone();
                root = root.on_scroll(move |ev, window, cx| {
                    let origin = *scroll_origin.borrow();
                    let size = scroll_metrics
                        .borrow()
                        .map(|(width, height, _)| (width, height));
                    if scroll_targets_terminal(
                        ev.position.x.as_f32(),
                        ev.position.y.as_f32(),
                        origin,
                        size,
                    ) {
                        handler(ev, window, cx);
                    }
                });
            }
        }

        // Native OS titlebar: the in-window content starts with a full-width
        // menu bar, then the full-window connection toolbar below it. The tab
        // strip belongs to the workspace column below (each pane leaf owns its
        // own tab strip), never to the dock rows.
        root = root.child(Self::menu_bar(
            &theme,
            &state,
            self.top_menu_open(),
            // S4: chips show while pure Alt is held OR after a tap-Alt /
            // F10 armed the bar; the roved title and the chrome ring stop are
            // drawn as focus-ring outlines.
            self.menu_bar.hints_visible(),
            self.menu_bar.armed_menu(),
            self.chrome_focus.as_ref(),
            cx,
        ));
        // Connection toolbar: one root-level row spanning the whole window,
        // directly below the menu bar and above the dock/workspace body. The
        // left/right docks therefore start below the toolbar instead of
        // flanking it.
        let (_, compact_toolbar) = connection_toolbar_layout(viewport.width.as_f32());
        root = root.child(Self::connection_toolbar(
            &theme,
            &state,
            self.chrome_focus.as_ref(),
            compact_toolbar,
            self.toolbar_encoding_anchor.clone(),
            cx,
        ));

        // Body: left dock column | workspace (+ optional bottom dock) | right dock column.
        let layout = state.layout();
        let left_panels = layout.left_panels();
        let right_panels = layout.right_panels();
        let bottom_panels = layout.bottom_panels();
        // Per-slot visible panels (slot order, not just the flattened lists) so
        // each paired side / bottom slot can be drawn at its share.
        let left_top_visible = layout.left_top.filter(|panel| left_panels.contains(panel));
        let left_bottom_visible = layout
            .left_bottom
            .filter(|panel| left_panels.contains(panel));
        let right_top_visible = layout
            .right_top
            .filter(|panel| right_panels.contains(panel));
        let right_bottom_visible = layout
            .right_bottom
            .filter(|panel| right_panels.contains(panel));
        let bottom_left_visible = layout
            .bottom_left
            .filter(|panel| bottom_panels.contains(panel));
        let bottom_right_visible = layout
            .bottom_right
            .filter(|panel| bottom_panels.contains(panel));
        // Reset stale hover state for resize handles that are not mounted in
        // this layout (their dock/split closed while the pointer was over the
        // line, so no hover-leave callback can arrive).
        self.handle_fade.prune_unmounted([
            !left_panels.is_empty(),
            !right_panels.is_empty(),
            !bottom_panels.is_empty(),
            left_top_visible.is_some() && left_bottom_visible.is_some(),
            right_top_visible.is_some() && right_bottom_visible.is_some(),
            bottom_left_visible.is_some() && bottom_right_visible.is_some(),
        ]);

        let mut body = div()
            .id("shell-body")
            .flex()
            .flex_row()
            .flex_1()
            .min_h_0()
            .overflow_hidden();

        // D40: JetBrains-style tool stripes on the far left/right edges. They
        // are always reachable (even when a dock is empty) and toggle the five
        // real dock panels; focus mode hides the whole dock system.
        let stripes_visible = !state.focus_mode;
        if stripes_visible {
            body = body.child(Self::tool_stripe(
                &theme,
                &state,
                false,
                self.chrome_focus.as_ref(),
                cx,
            ));
        }

        if !left_panels.is_empty() {
            let mut column = div()
                .id("left-dock")
                .flex()
                .flex_col()
                .flex_none()
                .w(px(state.left_dock_width.max(160.0)))
                .h_full()
                .bg(theme.surface_bg)
                .border_r_1()
                .border_color(theme.border)
                .overflow_hidden();
            match (left_top_visible, left_bottom_visible) {
                (Some(top), Some(bottom)) => {
                    // Paired left slots: LeftTop takes `left_split_ratio` of
                    // the column height, with the draggable divider between.
                    let ratio = state.left_split_ratio;
                    column = column
                        .child(self.split_pane_box(
                            &theme,
                            "left-top-pane",
                            top,
                            ratio,
                            false,
                            viewport.width.as_f32(),
                            cx,
                        ))
                        .child(self.split_resize_handle(&theme, SplitResizeSide::Left, cx))
                        .child(self.split_pane_box(
                            &theme,
                            "left-bottom-pane",
                            bottom,
                            1.0 - ratio,
                            false,
                            viewport.width.as_f32(),
                            cx,
                        ));
                }
                (Some(top), None) => {
                    column =
                        column.child(self.dock_panel(&theme, top, viewport.width.as_f32(), cx));
                }
                (None, Some(bottom)) => {
                    column =
                        column.child(self.dock_panel(&theme, bottom, viewport.width.as_f32(), cx));
                }
                (None, None) => {}
            }
            body = body.child(column);
            // Drag strip on the left dock's inner (right) edge: dragging it
            // rightwards widens the dock (Host panel_width_preview "left").
            body = body.child(self.dock_resize_handle(&theme, DockResizeSide::Left, cx));
        }

        let mut center = div()
            .id("workspace-column")
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden();
        // Serial advanced strip: a separate flex-none block in the center
        // column (never a sixth connection-toolbar action). It is shown only
        // while the Host reports a connected serial terminal for the focused
        // tab; expanding the HEX block shrinks the measured workspace rect, so
        // the existing viewport/PTY size sync and pointer/scrollbar geometry
        // below adapt automatically.
        if state.serial_advanced.visible {
            center = center.child(Self::serial_advanced_strip(
                &theme,
                &state,
                &self.serial_hex_draft,
                self.serial_hex_caret,
                self.serial_hex_focused,
                cx,
            ));
        }
        // Workspace = TabBar + active content, exactly like the historical
        // main-shell IA: the strip spans only the center column so left/right
        // docks run the body height (from below the full-window connection
        // toolbar) and are not invaded by a window-wide tab row.
        //
        // Real Host split (WP4): when `workspace_split` reports an active
        // multi-leaf layout, the single strip + workspace are replaced by the
        // split workspace — every leaf paints its own tab strip (Host leaf
        // `tabs`) and its own content (focused leaf = primary snapshot /
        // secondary leaves = secondary snapshot), with Host splitters between
        // them. The single-pane path below stays byte-for-byte the old layout.
        let split_active = state.split.is_split();
        if split_active {
            center = center.child(self.split_workspace_view(
                &theme,
                &state,
                window.scale_factor(),
                window_active,
                cx,
            ));
        } else {
            center = center.child(Self::tab_strip(
                &theme,
                &state,
                self.chrome_focus.as_ref(),
                cx,
            ));
            // N9 Sync Input banner: below the tab strip and above the terminal
            // workspace, only while the group is active and the focused terminal
            // is a member. It is real Host-projected state; the workspace bounds
            // probe starts below it, so wheel events over the banner never scroll
            // the terminal. Modal overlays paint above it later in `render`.
            // Stage F: in a split workspace the banner is drawn per leaf (inside
            // each leaf, below its own tab strip) from that leaf's real sync
            // membership; the single global banner stays for the unsplit view.
            if !state.split.is_split() {
                if let Some(banner) = sync_input::banner(&theme, &state.sync_input, cx) {
                    center = center.child(banner);
                }
            }
            // Stage F / task-4: inline IME preedit is painted only while the
            // terminal owns platform text input; otherwise the stored preedit
            // is treated as empty (not painted).
            let terminal_preedit = if self.terminal_owns_text_input(window)
                || self.quick_connect_owns_text_input(window)
            {
                self.ime_preedit.clone()
            } else {
                super::ime_preedit::ImePreedit::new()
            };
            center = center.child(Self::workspace(
                &theme,
                &state,
                &self.terminal,
                window.scale_factor(),
                window_active,
                self.viewport_metrics.clone(),
                self.terminal_origin.clone(),
                &terminal_preedit,
                self.focus.clone(),
                cx,
            ));
        }
        if !bottom_panels.is_empty() {
            // Drag strip on the bottom dock's top edge: dragging it upwards
            // makes the dock taller (Host panel_width_preview "bottom").
            center = center.child(self.dock_resize_handle(&theme, DockResizeSide::Bottom, cx));
            let mut row = div()
                .id("bottom-dock")
                .flex()
                .flex_row()
                .flex_none()
                .w_full()
                .h(px(state.bottom_dock_height.max(120.0)))
                .bg(theme.surface_bg)
                .border_t_1()
                .border_color(theme.border)
                .overflow_hidden();
            match (bottom_left_visible, bottom_right_visible) {
                (Some(left), Some(right)) => {
                    // Paired bottom slots: BottomLeft takes
                    // `bottom_split_ratio` of the row width, divider between.
                    let ratio = state.bottom_split_ratio;
                    row = row
                        .child(self.split_pane_box(
                            &theme,
                            "bottom-left-pane",
                            left,
                            ratio,
                            true,
                            viewport.width.as_f32(),
                            cx,
                        ))
                        .child(self.split_resize_handle(&theme, SplitResizeSide::Bottom, cx))
                        .child(self.split_pane_box(
                            &theme,
                            "bottom-right-pane",
                            right,
                            1.0 - ratio,
                            true,
                            viewport.width.as_f32(),
                            cx,
                        ));
                }
                (Some(left), None) => {
                    row = row.child(self.dock_panel(&theme, left, viewport.width.as_f32(), cx));
                }
                (None, Some(right)) => {
                    row = row.child(self.dock_panel(&theme, right, viewport.width.as_f32(), cx));
                }
                (None, None) => {}
            }
            center = center.child(row);
        }
        body = body.child(center);

        if !right_panels.is_empty() {
            // Drag strip on the right dock's inner (left) edge: dragging it
            // leftwards widens the dock (Host panel_width_preview "right").
            body = body.child(self.dock_resize_handle(&theme, DockResizeSide::Right, cx));
            let mut column = div()
                .id("right-dock")
                .flex()
                .flex_col()
                .flex_none()
                .w(px(state.right_dock_width.max(180.0)))
                .h_full()
                .bg(theme.surface_bg)
                .border_l_1()
                .border_color(theme.border)
                .overflow_hidden();
            match (right_top_visible, right_bottom_visible) {
                (Some(top), Some(bottom)) => {
                    let ratio = state.right_split_ratio;
                    column = column
                        .child(self.split_pane_box(
                            &theme,
                            "right-top-pane",
                            top,
                            ratio,
                            false,
                            viewport.width.as_f32(),
                            cx,
                        ))
                        .child(self.split_resize_handle(&theme, SplitResizeSide::Right, cx))
                        .child(self.split_pane_box(
                            &theme,
                            "right-bottom-pane",
                            bottom,
                            1.0 - ratio,
                            false,
                            viewport.width.as_f32(),
                            cx,
                        ));
                }
                (Some(top), None) => {
                    column =
                        column.child(self.dock_panel(&theme, top, viewport.width.as_f32(), cx));
                }
                (None, Some(bottom)) => {
                    column =
                        column.child(self.dock_panel(&theme, bottom, viewport.width.as_f32(), cx));
                }
                (None, None) => {}
            }
            body = body.child(column);
        }
        if stripes_visible {
            body = body.child(Self::tool_stripe(
                &theme,
                &state,
                true,
                self.chrome_focus.as_ref(),
                cx,
            ));
        }

        // D40 visibility-button drag feedback (task-53 corrected model). The
        // probe records the body's window-space origin/logical size (to convert
        // pointer coordinates into body-relative button-target space) and owns
        // the window pointer capture while a stripe-button press is armed/in
        // flight; the overlay paints the same-size 28×28 border-only blue frame
        // on the target visibility button / empty-slot placeholder and the
        // optional small floating drag chip. Both are absolute children: zero
        // effect on the flex layout or terminal geometry, and neither owns a
        // hitbox. No Host positional drag/indicator state is rendered.
        body = body.child(self.panel_drag_probe(cx));
        // Capture-phase pointer probe for dock-edge resizing. Paints nothing
        // and owns no hitbox; the visible handles above start the gesture.
        body = body.child(self.dock_resize_probe(cx));
        // Same capture-phase move/up probe for the three dock-internal split
        // dividers (no paint, no hitbox).
        body = body.child(self.split_resize_probe(cx));
        if let Some(overlay) = self.panel_drag_overlay(&theme, &state, viewport.width.as_f32(), cx)
        {
            body = body.child(overlay);
        }

        root = root.child(body);
        root = root.child(Self::status_bar(
            &theme,
            &state,
            self.chrome_focus.as_ref(),
            cx,
        ));
        if self.about_active() {
            root = root.child(Self::about_overlay(&theme, &state, cx, false));
        }
        // Stage D / S1: each modal is painted only while this view owns it.
        // A dialog hosted in its own native tool window is suppressed here, so
        // it never appears twice; `surface_active` also checks the raw
        // Shell-local / Host-projected visibility.
        if self.surface_active(ToolWindowKind::Settings) {
            if let Some(overlay) = self.settings_dialog_overlay(
                &theme,
                (viewport.width.as_f32(), viewport.height.as_f32()),
                cx,
            ) {
                root = root.child(overlay);
            }
        }
        // Popup motion: reconcile the logical popup with the one painted last
        // frame. A closed / replaced / switched menu starts a pure-opacity
        // fade-out from its last painted snapshot; a hover switch between
        // top-level menus is instant (no fade-out, no fade-in). The fading
        // snapshot is painted below the newly opened menu, if any.
        self.sync_popup_motion(cx);
        let reduce_motion = state.settings.reduce_motion;
        if let Some(closing) = self.closing_popup.as_ref() {
            if !reduce_motion {
                root = root.child(Self::popup_layer(
                    &theme,
                    &closing.snapshot.popup,
                    &closing.snapshot.items,
                    viewport.width.as_f32(),
                    viewport.height.as_f32(),
                    closing.snapshot.selected_index,
                    PopupMotion::Closing(closing.serial),
                    reduce_motion,
                    cx,
                ));
            }
        }
        if let Some(popup) = self.popup.clone() {
            let items =
                Self::popup_items_for_with_link(Some(&popup), &state, self.context_link.as_deref());
            let snapshot = PopupSnapshot {
                popup,
                items,
                selected_index: self.popup_selection,
            };
            let layer = Self::popup_layer(
                &theme,
                &snapshot.popup,
                &snapshot.items,
                viewport.width.as_f32(),
                viewport.height.as_f32(),
                snapshot.selected_index,
                PopupMotion::Open,
                // A hover-switched menu mounts without replaying the fade-in
                // for as long as it stays open.
                reduce_motion || self.popup_instant_open,
                cx,
            );
            self.popup_shown = Some(snapshot);
            root = root.child(layer);
        }
        if let Some(overlay) = self.text_prompt_overlay(&theme, cx) {
            root = root.child(overlay);
        }
        if let Some(overlay) = self.confirm_prompt_overlay(&theme, cx) {
            root = root.child(overlay);
        }
        // Modal confirmation layer: painted last so its scrim covers the tab
        // strip, docks, terminal and status bar. The Host projection decides
        // when it is shown/hidden (`close_tabs_confirm_visible`).
        if self.close_tabs_confirm_active() {
            root = root.child(Self::close_tabs_confirm_overlay(
                &theme,
                &state,
                cx,
                false,
                self.close_tabs_focus,
            ));
        }
        if self.surface_active(ToolWindowKind::SessionEditor) {
            if let Some(overlay) = self.session_editor_overlay(&theme, cx) {
                root = root.child(overlay);
            }
        }
        if self.surface_active(ToolWindowKind::Find) {
            if let Some(overlay) = self.find_dialog_overlay(&theme, cx) {
                root = root.child(overlay);
            }
        }
        // In-shell Sessions Manager modal (Stage A): local overlay over the
        // shell, painted with the Find/Logging layer. Rows/statuses/summary
        // come from the Host projection; visibility is Shell-local.
        if self.surface_active(ToolWindowKind::SessionsManager) {
            if let Some(overlay) = self.sessions_manager_overlay(&theme, cx) {
                root = root.child(overlay);
            }
        }
        if self.surface_active(ToolWindowKind::Logging) {
            if let Some(overlay) = self.logging_dialog_overlay(&theme, cx) {
                root = root.child(overlay);
            }
        }
        // Host-projected SFTP sub-dialogs (conflict / chmod / properties) are
        // painted last so their scrim covers the docks, workspace and status
        // bar; the Host projection decides when each is visible.
        if self.sftp_keyboard_active() {
            if let Some(overlay) = self.sftp_subdialog_overlay(&theme, cx) {
                root = root.child(overlay);
            }
        }
        // Host-driven Folder Editor modal: painted after the other shell
        // overlays (Session Editor, Find, Logging, SFTP sub-dialogs) so its
        // scrim covers them, matching its root key-handler priority (auth
        // dialogs are the only higher-priority modal and paint last). The
        // render is gated exclusively on `folder_editor_visible`; the Host
        // projects rows even while hidden and they are never rendered then.
        if self.surface_active(ToolWindowKind::FolderEditor) {
            if let Some(overlay) = self.folder_editor_overlay(&theme, cx) {
                root = root.child(overlay);
            }
        }
        // Host-driven Proxies modal (Phase 14): painted above the Folder
        // Editor / Settings overlays and below Known Hosts and auth dialogs,
        // matching its root key-handler priority (Auth > Known Hosts > Proxies
        // > Folder Editor …). Gated exclusively on the Host-projected
        // `proxies_modal_visible`; its remove layer / editor are chosen by
        // `proxies_overlay`.
        if self.surface_active(ToolWindowKind::Proxies) {
            if let Some(overlay) = self.proxies_overlay(&theme, cx) {
                root = root.child(overlay);
            }
        }
        // Host-driven Known Hosts modal (Phase 13): painted above the Folder
        // Editor / Settings overlays and directly below the auth dialogs,
        // matching its root key-handler priority. Gated exclusively on the
        // Host-projected `host_keys_modal_visible`; its Add / Import / Export
        // sub-dialogs and the local destructive confirmation are chosen by
        // `known_hosts_overlay`.
        if self.surface_active(ToolWindowKind::KnownHosts) {
            if let Some(overlay) = self.known_hosts_overlay(&theme, cx) {
                root = root.child(overlay);
            }
        }
        // Host-driven Terminal Styles modal (Phase 14 / TERM-1): painted above
        // Proxies and Known Hosts and directly below the auth dialogs. Gated
        // exclusively on the Host-projected `theme_manager_visible`; its
        // delete confirmation / editor / manager layers are chosen by
        // `theme_manager_overlay`. Root key priority is Auth > Known Hosts >
        // Proxies > Theme Manager > Folder Editor …: the managers are
        // mutually exclusive in the Host projection, so paint order keeps the
        // newest modal on top while auth remains highest.
        if self.surface_active(ToolWindowKind::ThemeManager) {
            if let Some(overlay) = self.theme_manager_overlay(&theme, cx) {
                root = root.child(overlay);
            }
        }
        // Host-driven Private Keys modal (Phase 15): painted above Theme
        // Manager / Proxies / Known Hosts and directly below the auth dialogs,
        // matching its root key-handler priority (Auth > Known Hosts > Proxies
        // > Theme Manager > Private Keys > Folder Editor …). Gated exclusively
        // on the Host-projected `private_keys_modal_visible`; its sub-dialogs
        // / remove confirm / local rename prompt are chosen by
        // `private_keys_overlay`.
        if self.surface_active(ToolWindowKind::PrivateKeys) {
            if let Some(overlay) = self.private_keys_overlay(&theme, cx) {
                root = root.child(overlay);
            }
        }
        // Authentication prompts are the highest-priority modal (root key
        // handler first) and therefore paint above every other overlay.
        if self.surface_active(ToolWindowKind::Auth) {
            if let Some(overlay) = self.auth_dialog_overlay(&theme, cx) {
                root = root.child(overlay);
            }
        }
        // Task-48 / B2: window-level close confirmation. Host-pending per-window
        // `confirm_close` (`close_window_confirm_visible`) or the Shell-local
        // last-window quit prompt. Painted topmost; explicit button click
        // confirms, Enter never does, Esc cancels.
        if let Some(overlay) = self.window_close_confirm_overlay(&theme, cx) {
            root = root.child(overlay);
        }
        // E12 (task-87): the text-field context menu is the last layer painted,
        // so it sits above the field's own modal (Settings, Find, Logging,
        // Sessions Manager, Terminal Styles, Quick Commands, Folder Editor,
        // SFTP dialogs) without duplicating in a main/tool pair.
        self.sync_text_menu_fade(cx);
        if self.text_menu.is_open() || self.text_menu.has_closing() {
            let layer = self.text_menu_layer(
                &theme,
                viewport.width.as_f32(),
                viewport.height.as_f32(),
                cx,
            );
            root = root.child(layer);
        }
        // Host-driven MCP consent dialog: painted last, above every other
        // overlay (including the text-field context menu), so it truly is
        // modal in the main window. Visibility is the Host projection; the
        // overlay owns every mouse/key event while it is shown and the Host
        // only drops the flag after `resolve_mcp_consent` was answered.
        if state.mcp_consent_visible {
            let presentation = mcp_control::McpConsentPresentation {
                kind: &state.mcp_consent_kind,
                agent_name: &state.mcp_consent_agent_name,
                agent_icon: &state.mcp_consent_agent_icon,
                target_title: &state.mcp_consent_target_title,
                target_detail: &state.mcp_consent_target_detail,
                grant_minutes: state.mcp_control_grant_minutes,
                timeout_secs: state.mcp_consent_timeout_secs,
                timeout_allow: state.mcp_consent_timeout_allow,
            };
            root = root.child(mcp_control::consent_overlay(
                &theme,
                &self.mcp_consent,
                self.mcp_consent_submitting(),
                &presentation,
                cx,
            ));
        }
        // Plugin prompt overlay: the topmost surface in this window, above the
        // MCP consent dialog and every other overlay. Visibility/ownership comes
        // from the Host projection's `plugin_ui.active_prompt` (matched to this
        // window's Host id).
        if let Some(overlay) = self.plugin_prompt_overlay(&theme, cx) {
            root = root.child(overlay);
        }

        // Saved Sessions tree inline rename: a capture-phase mouse-down
        // outside the editor commits the draft (an invalid draft keeps editing
        // and swallows the click). Registered every frame while editing.
        if self.saved_rename.is_some() && !state.mcp_consent_visible {
            let entity = cx.entity();
            let bounds = self.saved_rename_bounds.clone();
            root = root.child(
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
                                this.on_saved_rename_outside_mouse_down(ev, &bounds, window, cx);
                            });
                        });
                    },
                )
                .absolute()
                .left(px(0.0))
                .top(px(0.0))
                .w(px(0.0))
                .h(px(0.0)),
            );
        }

        root
    }
}

impl ShellView {
    /// Connection toolbar: five fixed actions in a root-level row spanning the
    /// whole window, directly below the menu bar and above the dock/workspace
    /// body. New
    /// Connection, Disconnect, Reconnect, Save as Session, Character Encoding.
    /// Every enablement flag comes from the Host projection; disabled buttons
    /// stay in place with an aria reason + tooltip. Narrow whole-window widths keep
    /// all five buttons as icon-only controls (labels remain in aria/tooltip).
    /// Serial advanced strip (connected serial terminal only).
    ///
    /// A compact first row holds DTR / RTS toggles, one-shot BREAK, the HEX
    /// display toggle, HEX-log clear and the CR / LF / CRLF send-newline
    /// choice. With HEX display on it adds the local draft input + Send button
    /// and a read-only, height-capped, scrollable monospace RX/TX log block.
    /// Every state comes from the Host projection; clicks only dispatch
    /// `UiCall`s. The input's draft is local and never enters `ShellState`.
    fn serial_advanced_strip(
        theme: &Theme,
        state: &ShellState,
        draft: &str,
        caret: text_edit::Caret,
        focused: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let serial = &state.serial_advanced;
        let mut strip = div()
            .id("serial-advanced-strip")
            .accessibility_id("serial-advanced-strip")
            .role(Role::Toolbar)
            .aria_label(shell_tr("Serial tools"))
            .flex()
            .flex_col()
            .flex_none()
            .w_full()
            .gap_1()
            .px(px(8.0))
            .py(px(5.0))
            .bg(theme.surface_bg)
            .border_b_1()
            .border_color(theme.border);

        let mut controls = div()
            .id("serial-advanced-controls")
            .flex()
            .flex_row()
            .items_center()
            .flex_wrap()
            .gap_1()
            .child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(shell_tr("Serial tools")),
            )
            .child(Self::toggle_button(
                "serial-dtr-toggle",
                "DTR",
                serial.dtr,
                theme,
                cx,
                super::serial_advanced::dtr_action(!serial.dtr),
            ))
            .child(Self::toggle_button(
                "serial-rts-toggle",
                "RTS",
                serial.rts,
                theme,
                cx,
                super::serial_advanced::rts_action(!serial.rts),
            ))
            .child(Self::secondary_button(
                "serial-send-break",
                "Send Break",
                theme,
                cx,
                super::serial_advanced::send_break_action(),
            ))
            .child(Self::toggle_button(
                "serial-hex-display-toggle",
                "HEX display",
                serial.hex_display,
                theme,
                cx,
                super::serial_advanced::hex_toggle_action(),
            ))
            .child(Self::secondary_button(
                "serial-hex-clear",
                "Clear HEX",
                theme,
                cx,
                super::serial_advanced::hex_clear_action(),
            ))
            .child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(shell_tr("HEX send newline")),
            );
        for (id, label) in super::serial_advanced::HEX_NEWLINE_OPTIONS {
            controls = controls.child(Self::toggle_button(
                super::serial_advanced::newline_button_id(id),
                label,
                serial.hex_send_newline_id == id,
                theme,
                cx,
                super::serial_advanced::newline_action(id),
            ));
        }
        strip = strip.child(controls);

        // Inline Host error (invalid HEX / exact raw write unavailable / line
        // error). Shown verbatim only while non-empty; no terminal output.
        if !serial.error_text.is_empty() {
            strip = strip.child(
                div()
                    .id("serial-advanced-error")
                    .text_xs()
                    .text_color(theme.critical)
                    .aria_label(SharedString::from(
                        super::serial_advanced::serial_error_display(&serial.error_text),
                    ))
                    .child(SharedString::from(
                        super::serial_advanced::serial_error_display(&serial.error_text),
                    )),
            );
        }

        if !serial.hex_display {
            return strip;
        }

        let send_enabled = super::serial_advanced::hex_send_ready(true, true, draft);
        let mut input_row = div()
            .id("serial-hex-send-row")
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .w_full()
            .child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(shell_tr("HEX to send")),
            );
        let mut field = div()
            .id("serial-hex-input")
            .accessibility_id("serial-hex-input")
            .role(Role::TextInput)
            .flex_1()
            .min_w_0()
            .h(px(30.0))
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .px_2()
            .rounded_md()
            .border_1()
            .border_color(if focused {
                theme.focus_ring
            } else {
                theme.input_border
            })
            .bg(theme.input_bg)
            .text_size(px(12.5))
            .font_family("Consolas")
            .cursor_text()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, window, cx| {
                    cx.stop_propagation();
                    this.focus_serial_hex_input(window, cx);
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.focus_serial_hex_input(window, cx);
                    this.open_text_context_menu(
                        text_context_menu::TextMenuTarget::SerialHex,
                        ev.position.x.as_f32(),
                        ev.position.y.as_f32(),
                        cx,
                    );
                    cx.notify();
                }),
            );
        if focused {
            field = field.child(text_edit::line_with_caret(
                draft,
                caret,
                12.5,
                theme.text_primary,
                theme.text_primary,
                theme.accent.opacity(0.32),
            ));
        } else if draft.is_empty() {
            field = field.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(theme.text_muted)
                    .child(SharedString::from("48 65 6C 6C 6F")),
            );
        } else {
            field = field.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(theme.text_primary)
                    .child(SharedString::from(draft.to_owned())),
            );
        }
        field = field.aria_label(shell_tr("HEX to send"));
        field =
            accessibility::with_tooltip(field, SharedString::from(shell_tr("HEX to send")), theme);
        input_row = input_row.child(field);

        let mut send = div()
            .id("serial-hex-send-button")
            .accessibility_id("serial-hex-send-button")
            .role(Role::Button)
            .aria_label(shell_tr("Send"))
            .aria_disabled(!send_enabled)
            .flex_none()
            .h(px(28.0))
            .flex()
            .items_center()
            .justify_center()
            .px(px(14.0))
            .rounded(px(6.0))
            .text_size(px(13.0))
            .bg(if send_enabled {
                theme.accent
            } else {
                theme.control_bg
            })
            .text_color(if send_enabled {
                theme.accent_text
            } else {
                theme.text_disabled
            });
        if send_enabled {
            send = send
                .cursor_pointer()
                .hover(|style| style.bg(theme.accent_hover))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _ev, window, cx| {
                        cx.stop_propagation();
                        if super::serial_advanced::hex_send_allowed(
                            false,
                            this.serial_hex_last_send
                                .map(|sent| sent.elapsed().as_millis()),
                        ) {
                            this.serial_hex_last_send = Some(std::time::Instant::now());
                            let action =
                                super::serial_advanced::hex_send_action(&this.serial_hex_draft);
                            this.dispatch(action, window, cx);
                        }
                    }),
                );
        } else {
            send = send.cursor_not_allowed().opacity(0.55);
        }
        send = send.child(shell_tr("Send"));
        input_row = input_row.child(accessibility::with_tooltip(
            send,
            SharedString::from(shell_tr("Send")),
            theme,
        ));
        strip = strip.child(input_row);

        let mut log = div()
            .id("serial-hex-log")
            .accessibility_id("serial-hex-log")
            .w_full()
            .max_h(px(132.0))
            .overflow_y_scroll()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .bg(theme.terminal_bg)
            .px_2()
            .py_1()
            .font_family("Consolas")
            .text_size(px(11.5))
            .text_color(theme.text_secondary);
        if serial.hex_text.is_empty() {
            log = log
                .text_color(theme.text_muted)
                .child(SharedString::from(shell_tr("No HEX traffic yet.")));
        } else {
            log = log.child(SharedString::from(serial.hex_text.clone()));
        }
        strip.child(log)
    }

    fn connection_toolbar(
        theme: &Theme,
        state: &ShellState,
        focused: Option<&accessibility::ChromeStop>,
        compact: bool,
        encoding_anchor: Rc<RefCell<Option<(f32, f32)>>>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let mut bar = div()
            .id("connection-toolbar")
            .accessibility_id("connection-toolbar")
            .role(Role::Toolbar)
            .aria_label(shell_tr("Connection toolbar"))
            .flex()
            .flex_row()
            .items_center()
            .flex_wrap()
            .gap_1p5()
            .flex_none()
            .w_full()
            .min_h(px(CONNECTION_TOOLBAR_H))
            .px(px(10.0))
            .py(px(6.0))
            .bg(theme.window_bg)
            .border_b_1()
            .border_color(theme.border);
        for action in ConnectionToolbarAction::ALL {
            if matches!(
                action,
                ConnectionToolbarAction::Disconnect | ConnectionToolbarAction::Encoding
            ) {
                bar = bar.child(
                    div()
                        .flex_none()
                        .w(px(1.0))
                        .h(px(16.0))
                        .mx(px(2.0))
                        .bg(theme.border),
                );
            }
            let is_focused = matches!(
                focused,
                Some(accessibility::ChromeStop::Toolbar(stop)) if *stop == action
            );
            bar = bar.child(Self::connection_toolbar_button(
                theme,
                state,
                action,
                is_focused,
                compact,
                encoding_anchor.clone(),
                cx,
            ));
        }
        bar
    }

    /// One connection-toolbar button. `28 px` high in the existing v2 control
    /// style, icon + short label (icon-only when compact). Disabled buttons
    /// keep their space and expose the short Host-state reason via tooltip and
    /// `aria_description`; no click handler is attached.
    fn connection_toolbar_button(
        theme: &Theme,
        state: &ShellState,
        action: ConnectionToolbarAction,
        focused: bool,
        compact: bool,
        encoding_anchor: Rc<RefCell<Option<(f32, f32)>>>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let enabled = action.enabled(state);
        let is_primary = action == ConnectionToolbarAction::NewConnection;
        // The Encoding trigger shows the Host-projected current encoding
        // (e.g. UTF-8), not a fixed label. Disabled keeps the same current
        // encoding text as a placeholder and appends the disabled reason to
        // the tooltip.
        let encoding_label = encoding_display_label(&state.connection_toolbar.encoding_id);
        let label = if action == ConnectionToolbarAction::Encoding {
            encoding_label.clone()
        } else {
            i18n::t(action.label()).to_owned()
        };
        let reason = if enabled {
            ""
        } else {
            i18n::t(action.disabled_reason(state))
        };
        let aria_label = if action == ConnectionToolbarAction::Encoding {
            format!("{}: {}", i18n::t(action.label()), label)
        } else {
            label.clone()
        };
        let tooltip = if enabled {
            aria_label.clone()
        } else if action == ConnectionToolbarAction::Encoding {
            format!("{label} · {reason}")
        } else {
            reason.to_owned()
        };
        let mut button = div()
            .id(SharedString::from(format!(
                "connection-toolbar-{}",
                toolbar_action_id(action)
            )))
            .accessibility_id(SharedString::from(format!(
                "connection-toolbar-{}",
                toolbar_action_id(action)
            )))
            .role(Role::Button)
            .aria_label(SharedString::from(aria_label))
            .aria_disabled(!enabled)
            .relative()
            .h(px(30.0))
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .gap_1()
            .when(compact, |el| el.px_1())
            .when(!compact, |el| el.px(px(10.0)))
            .rounded(px(7.0))
            .border_1()
            .border_color(if focused {
                theme.focus_ring
            } else if is_primary && enabled {
                theme.accent.opacity(0.30)
            } else {
                rgba(0x00000000)
            })
            .when(focused, |el| el.bg(theme.selection_bg))
            .when(!focused && is_primary && enabled, |el| {
                el.bg(theme.accent_soft)
            })
            .text_color(if enabled {
                if is_primary {
                    theme.accent
                } else {
                    theme.text_secondary
                }
            } else {
                theme.text_disabled
            })
            .when(enabled, |el| {
                let el = el.cursor_pointer();
                if is_primary {
                    el.hover(|style| style.bg(theme.accent_soft))
                } else {
                    el.hover(|style| {
                        style
                            .bg(theme.surface_bg)
                            .border_color(theme.border)
                            .text_color(theme.text_primary)
                    })
                }
            })
            .when(!enabled, |el| el.cursor_not_allowed().opacity(0.55))
            .child(icons::icon(
                action.icon(),
                icons::ICON_MD,
                if enabled {
                    if is_primary {
                        theme.accent
                    } else {
                        theme.text_secondary
                    }
                } else {
                    theme.text_disabled
                },
            ));
        if !compact {
            button = button.child(
                div()
                    .whitespace_nowrap()
                    .text_size(px(12.0))
                    .child(SharedString::from(label)),
            );
        }
        if !compact && action == ConnectionToolbarAction::Encoding {
            button = button.child(icons::icon(
                "chevron-down",
                icons::ICON_SM,
                if enabled {
                    theme.text_secondary
                } else {
                    theme.text_disabled
                },
            ));
        }
        if !enabled {
            button = button.aria_description(SharedString::from(reason));
        }
        if enabled {
            button = match action {
                ConnectionToolbarAction::NewConnection => button.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.dispatch(ShellAction::OpenQuickConnect, window, cx);
                    }),
                ),
                ConnectionToolbarAction::Disconnect => button.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.dispatch(ShellAction::DisconnectActiveSession, window, cx);
                    }),
                ),
                ConnectionToolbarAction::Reconnect => button.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.dispatch(ShellAction::ReconnectActiveSession, window, cx);
                    }),
                ),
                ConnectionToolbarAction::SaveSession => button.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.dispatch(ShellAction::SaveActiveConnectionAsSession, window, cx);
                    }),
                ),
                ConnectionToolbarAction::Encoding => button.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                        cx.stop_propagation();
                        this.clear_serial_hex_focus();
                        this.ime.set_accepts_text(false);
                        this.popup = Some(PopupMenu::Encoding {
                            anchor_x: ev.position.x.as_f32(),
                            anchor_y: ev.position.y.as_f32() + 18.0,
                        });
                        this.reset_popup_selection();
                        cx.notify();
                    }),
                ),
            };
        }
        if action == ConnectionToolbarAction::Encoding {
            // Paint-only probe: records the button bounds for keyboard-opened
            // dropdown anchoring without owning any hitbox.
            let anchor = encoding_anchor;
            button = button.child(
                gpui::canvas(
                    move |bounds, _window, _cx| {
                        *anchor.borrow_mut() = Some((
                            bounds.origin.x.as_f32(),
                            bounds.origin.y.as_f32() + bounds.size.height.as_f32() + 2.0,
                        ));
                    },
                    |_bounds, _state, _window, _cx| {},
                )
                .absolute()
                .inset_0(),
            );
        }
        accessibility::with_tooltip(button, SharedString::from(tooltip), theme)
    }

    /// Compact top row: tabs, the `+` new-tab button, and dock/focus switches.
    ///
    /// There is deliberately no window title or drag region here; the MVP uses
    /// the native OS titlebar.
    fn tab_strip(
        theme: &Theme,
        state: &ShellState,
        focused: Option<&accessibility::ChromeStop>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let active_id = state.active_tab().map(|tab| tab.id.clone());

        let mut tabs = div()
            .id("tabs")
            .accessibility_id("open-tabs")
            .role(Role::TabList)
            .aria_label(shell_tr("Open tabs"))
            // B6: keyboard access to the tab strip is wired (keymap App binding
            // cycles with Ctrl+Tab / Ctrl+Shift+Tab via the real SelectTab
            // action); advertise it on the TabList for UIA consumers.
            .aria_keyshortcuts(SharedString::from("Ctrl+Tab Ctrl+Shift+Tab"))
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .flex_1()
            .min_w_0()
            .overflow_hidden();

        for tab in &state.tabs {
            let tab_id = tab.id.clone();
            let is_active = active_id.as_deref() == Some(tab.id.as_str());
            let label = tab_strip_label(tab);
            let connected = tab.connected;
            let ai_origin = tab.ai_origin;
            // Disconnect fallback tabs always read as local shells; a `new` tab
            // reveals its local shell whenever the Quick Connect layer is not
            // covering it. Both are visible text tags (not colour-only).
            let local_shell = tab_uses_local_shell(tab, is_active, state.quick_connect.visible);
            let disconnected = tab.connection_badge == "disconnected";
            let mut accessible = shell_fmt("Tab: {0}", &[label.as_str()]);
            if local_shell {
                accessible.push_str(" · ");
                accessible.push_str(shell_tr("Local shell"));
            }
            if disconnected {
                accessible.push_str(" · ");
                accessible.push_str(shell_tr("Disconnected"));
            }
            let tab_label = SharedString::from(accessible);
            // S4: roving chrome focus — the focused tab carries the 1px
            // `focus_ring` border while the chrome ring owns the keyboard.
            let tab_focused = matches!(
                focused,
                Some(accessibility::ChromeStop::Tab { id }) if id == &tab.id
            );

            let mut tab_el = div()
                .id(SharedString::from(format!("tab-{}", tab.id)))
                .accessibility_id(SharedString::from(format!("tab-{}", tab.id)))
                .role(Role::Tab)
                .aria_label(tab_label.clone())
                .aria_selected(is_active)
                .flex()
                .flex_row()
                .items_center()
                .gap_1p5()
                .h(px(30.0))
                .max_w(px(metrics::TAB_MAX_W))
                .flex_none()
                .pl(px(10.0))
                .pr(px(4.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(if tab_focused {
                    theme.focus_ring
                } else if is_active {
                    theme.border
                } else {
                    rgba(0x00000000)
                })
                .bg(if tab_focused {
                    theme.selection_bg
                } else if is_active {
                    theme.surface_bg
                } else {
                    rgba(0x00000000)
                })
                .text_color(if is_active {
                    theme.text_primary
                } else {
                    theme.text_secondary
                })
                .cursor_pointer()
                .when(is_active, |el| el.font_weight(gpui::FontWeight::SEMIBOLD))
                .when(!is_active, |el| {
                    el.hover(|style| style.bg(theme.hover_bg).text_color(theme.text_primary))
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _ev, window, cx| {
                        this.dispatch(
                            ShellAction::SelectTab {
                                tab_id: tab_id.clone(),
                            },
                            window,
                            cx,
                        );
                    }),
                )
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener({
                        let tab_id = tab.id.clone();
                        move |this, _ev, window, cx| {
                            this.dispatch(
                                ShellAction::CloseTab {
                                    tab_id: tab_id.clone(),
                                },
                                window,
                                cx,
                            );
                        }
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener({
                        let tab_id = tab.id.clone();
                        move |this, ev: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.ime.set_accepts_text(false);
                            this.popup = Some(PopupMenu::Tab {
                                tab_id: tab_id.clone(),
                                anchor_x: ev.position.x.as_f32(),
                                anchor_y: ev.position.y.as_f32(),
                            });
                            this.reset_popup_selection();
                            // Keep the Host's sticky tab-menu target in sync;
                            // dispatch special-cases this action so the local
                            // popup is not dismissed by sending it.
                            this.dispatch(
                                ShellAction::PrepareTabContextMenu {
                                    tab_id: tab_id.clone(),
                                },
                                window,
                                cx,
                            );
                            cx.notify();
                        }
                    }),
                );

            let tab_icon = if tab.mode == TabMode::New {
                if local_shell {
                    "terminal"
                } else {
                    "plus"
                }
            } else if local_shell {
                "terminal"
            } else {
                icons::known_icon_name(&tab.icon_name, "terminal")
            };
            tab_el = tab_el.child(div().flex_none().flex().items_center().child(icons::icon(
                tab_icon,
                icons::ICON_SM,
                if connected {
                    theme.success
                } else {
                    theme.text_muted
                },
            )));
            tab_el = tab_el.child(
                div()
                    .min_w_0()
                    .truncate()
                    .child(SharedString::from(label.clone())),
            );
            if local_shell {
                tab_el = tab_el.child(
                    div()
                        .id(SharedString::from(format!("tab-local-shell-{}", tab.id)))
                        .role(Role::Label)
                        .aria_label(SharedString::from(shell_tr("Local shell")))
                        .flex_none()
                        .px_1()
                        .rounded_sm()
                        .border_1()
                        .border_color(theme.border)
                        .text_size(px(10.0))
                        .text_color(theme.text_secondary)
                        .child(shell_tr("Local shell")),
                );
            }
            if disconnected {
                tab_el = tab_el.child(
                    div()
                        .id(SharedString::from(format!("tab-disconnected-{}", tab.id)))
                        .role(Role::Label)
                        .aria_label(SharedString::from(shell_tr("Disconnected")))
                        .flex_none()
                        .px_1()
                        .rounded_sm()
                        .border_1()
                        .border_color(theme.border)
                        .text_size(px(10.0))
                        .text_color(theme.text_secondary)
                        .child(shell_tr("Disconnected")),
                );
            }
            // N9: Host-projected input-sync membership badge (`sync_role_text`
            // == "sync"). The tab strip badges every member; the banner/toggle
            // remains scoped to the focused terminal.
            if !tab.sync_role_text.is_empty() {
                tab_el = tab_el.child(sync_input::tab_badge(
                    theme,
                    SharedString::from(format!("tab-sync-{}", tab.id)),
                ));
            }
            if ai_origin {
                tab_el = tab_el.child(
                    div()
                        .flex_none()
                        .px_1()
                        .rounded_sm()
                        .bg(theme.accent_soft)
                        .text_size(px(10.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child("AI"),
                );
            }
            tab_el = tab_el.child(Self::icon_action_button(
                SharedString::from(format!("close-tab-{}", tab.id)),
                "close",
                SharedString::from(shell_fmt("Close {0}", &[label.as_str()])),
                theme,
                cx,
                ShellAction::CloseTab {
                    tab_id: tab.id.clone(),
                },
                20.0,
            ));
            // B6: delayed hover description mirroring the accessible label.
            tab_el = accessibility::with_tooltip(tab_el, tab_label, theme);
            tabs = tabs.child(tab_el);
        }

        let mut new_tab_button = Self::icon_action_button(
            SharedString::from("new-tab"),
            "plus",
            SharedString::from(shell_tr("New tab")),
            theme,
            cx,
            ShellAction::NewTab,
            24.0,
        );
        // S4: the `+` stop is part of the tab-strip region; draw the same
        // focus ring used for tabs while the ring is on it.
        if matches!(focused, Some(accessibility::ChromeStop::NewTab)) {
            new_tab_button = new_tab_button
                .border_1()
                .border_color(theme.focus_ring)
                .rounded_md()
                .bg(theme.selection_bg);
        }
        tabs = tabs.child(new_tab_button);

        div()
            .id("tab-strip")
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .h(px(metrics::TABBAR_H))
            .flex_none()
            .w_full()
            .px(px(10.0))
            .bg(theme.window_bg)
            .border_b_1()
            .border_color(theme.border)
            .child(tabs)
    }

    /// Embedded GPUI icon asset for one D40 panel's stripe button. The Host
    /// wire `stripe_buttons[].icon` uses its own ids (`sessions` / `sftp` /
    /// `tunnels` / `commands` / `transfers`); the shell keeps its existing
    /// embedded glyphs per panel identity.
    pub(crate) fn stripe_icon(panel: DockPanel) -> &'static str {
        match panel {
            DockPanel::Sessions => "folder",
            DockPanel::Sftp => "file",
            DockPanel::Tunnels => "link",
            DockPanel::QuickCommands => "code",
            DockPanel::Transfers => "sync",
            DockPanel::Plugins => "settings",
        }
    }

    /// One D40 tool-stripe icon button. The active state follows the Host
    /// projection (`stripe_buttons[].active` mapped into `panel_slots`, with
    /// the resolved-layout fallback before the first projection); clicking
    /// with the left button sends `toggle_panel_visible`, right-clicking opens
    /// the panel menu.
    fn stripe_button(
        theme: &Theme,
        state: &ShellState,
        panel: DockPanel,
        icon_name: &'static str,
        focused: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let active = state.panel_active(panel);
        let label = SharedString::from(shell_fmt("Toggle {0} panel", &[i18n::t(panel.title())]));
        let button = div()
            .id(SharedString::from(format!(
                "tool-stripe-{}",
                panel.host_id()
            )))
            .accessibility_id(SharedString::from(format!(
                "tool-stripe-{}",
                panel.host_id()
            )))
            .role(Role::Button)
            .aria_label(label.clone())
            .aria_toggled(if active {
                Toggled::True
            } else {
                Toggled::False
            })
            .size(px(30.0))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.0))
            // S4: roving chrome focus — same 1px focus ring as tabs/titles.
            .border_1()
            .border_color(if focused {
                theme.focus_ring
            } else {
                rgba(0x00000000)
            })
            .cursor_pointer()
            .when(active && !focused, |el| {
                el.bg(theme.accent_soft)
                    .border_color(theme.accent.opacity(0.28))
            })
            .when(focused, |el| el.bg(theme.selection_bg))
            .hover(move |style| {
                style.bg(if active {
                    theme.accent_soft
                } else {
                    theme.hover_bg
                })
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                    // Task-53: the 28×28 visibility button is the ONLY drag
                    // source. A left press arms a candidate
                    // (`view/panel_drag.rs`); below the 5 px threshold the
                    // release is still the existing toggle click, past it the
                    // button is dragged onto another visibility button (or an
                    // empty-slot placeholder) and released as Host
                    // `panel_action([panel, "move-<slot>"])`.
                    this.on_panel_pointer_down(panel, ev, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                    // D40 panel menu: same popup/scrim/keyboard machinery as
                    // the other context menus, anchored at the pointer. The
                    // left-click TogglePanel path above is untouched.
                    cx.stop_propagation();
                    this.ime.set_accepts_text(false);
                    this.popup = Some(PopupMenu::Panel {
                        panel,
                        anchor_x: ev.position.x.as_f32(),
                        anchor_y: ev.position.y.as_f32(),
                    });
                    this.reset_popup_selection();
                    cx.notify();
                }),
            )
            .child(icons::icon(
                icon_name,
                icons::ICON_MD,
                if active {
                    theme.accent
                } else {
                    theme.text_secondary
                },
            ));
        // B6: icon-only button — its accessible name doubles as the delayed
        // hover tooltip ("Toggle Sessions panel" etc.).
        accessibility::with_tooltip(button, label, theme)
    }

    /// Left/right tool stripes (D40). The Host six-slot layout decides which
    /// stripe a panel's icon belongs to (`panel_slot`), in slot order:
    /// `LeftTop` / `RightTop` at the top, a 13 px divider only when the
    /// `LeftBottom` / `RightBottom` group has buttons, that bottom group
    /// directly below it, the flexible spacer, then the optional corner
    /// separator and `BottomLeft` / `BottomRight` pinned to the bottom. With the
    /// default fixed slots this is exactly Sessions + corner SFTP on the left,
    /// Tunnels / Quick Commands + corner Transfers on the right. Empty slots
    /// are not fabricated.
    fn tool_stripe(
        theme: &Theme,
        state: &ShellState,
        right: bool,
        focused: Option<&accessibility::ChromeStop>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let is_focused = |panel: DockPanel| {
            matches!(
                focused,
                Some(accessibility::ChromeStop::Stripe(active)) if *active == panel
            )
        };
        let (top_slot, bottom_slot, corner_slot) = if right {
            (
                DockSlot::RightTop,
                DockSlot::RightBottom,
                DockSlot::BottomRight,
            )
        } else {
            (
                DockSlot::LeftTop,
                DockSlot::LeftBottom,
                DockSlot::BottomLeft,
            )
        };
        let mut top = Vec::new();
        let mut bottom = Vec::new();
        let mut corner = Vec::new();
        for panel in DockPanel::ALL {
            let slot = state.panel_slot(panel);
            if slot == top_slot {
                top.push(panel);
            } else if slot == bottom_slot {
                bottom.push(panel);
            } else if slot == corner_slot {
                corner.push(panel);
            }
        }
        let mut stripe = div()
            .id(if right {
                "tool-stripe-right"
            } else {
                "tool-stripe-left"
            })
            .flex()
            .flex_col()
            .items_center()
            // Slint `tool_dock.slint` stacks the stripe slots with zero
            // spacing: Top / divider / Bottom read as one button group, and
            // the corner group sits flush at the bottom.
            .gap_0()
            .flex_none()
            .w(px(40.0))
            .h_full()
            .py(px(8.0))
            .bg(theme.window_bg)
            .when(right, |el| el.border_l_1())
            .when(!right, |el| el.border_r_1())
            .border_color(theme.border);
        // 13 px tall / 20 px wide hairline container, matching Slint
        // `tool_dock.slint`: the 1 px line sits centered in the full-width slot.
        let divider = || {
            div()
                .flex_none()
                .w_full()
                .h(px(13.0))
                .flex()
                .items_center()
                .justify_center()
                .child(div().w(px(20.0)).h(px(1.0)).bg(theme.border))
        };
        for row in tool_stripe_rows(top, bottom, corner) {
            stripe = match row {
                ToolStripeRow::Top(panel)
                | ToolStripeRow::Bottom(panel)
                | ToolStripeRow::Corner(panel) => stripe.child(Self::stripe_button(
                    theme,
                    state,
                    panel,
                    Self::stripe_icon(panel),
                    is_focused(panel),
                    cx,
                )),
                ToolStripeRow::TopBottomDivider | ToolStripeRow::CornerDivider => {
                    stripe.child(divider())
                }
                ToolStripeRow::Spacer => stripe.child(div().flex_1()),
            };
        }
        stripe
    }

    fn dock_panel(
        &mut self,
        theme: &Theme,
        panel: DockPanel,
        viewport_width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let title = panel.title();
        // E4: side-dock focus ring target (Sessions / Tunnels); the bottom
        // SFTP/Transfers panels use their own `dock_focus` handlers.
        let panel_focus = self
            .panel_focus
            .clone()
            .filter(|stop| stop.panel() == panel);
        // Task-53: a dock panel header is NOT a drag source (PANEs are not
        // draggable; only the tool-stripe visibility button is). Right-click
        // still opens the panel menu; the × child still hides the panel.
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_2()
            .h(px(34.0))
            .flex_none()
            .px(px(12.0))
            .pr(px(4.0))
            .border_b_1()
            .border_color(theme.border)
            .text_size(px(12.0))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(theme.text_secondary)
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                    // Right-clicking a dock panel header opens the same D40
                    // panel menu as its tool-stripe icon (optional entry; the
                    // stripe right-click is the primary one).
                    cx.stop_propagation();
                    this.ime.set_accepts_text(false);
                    this.popup = Some(PopupMenu::Panel {
                        panel,
                        anchor_x: ev.position.x.as_f32(),
                        anchor_y: ev.position.y.as_f32(),
                    });
                    this.reset_popup_selection();
                    cx.notify();
                }),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    .flex_1()
                    .min_w_0()
                    .child(icons::icon(
                        Self::stripe_icon(panel),
                        icons::ICON_SM,
                        theme.text_muted,
                    ))
                    .child(div().min_w_0().truncate().child(i18n::t(title))),
            )
            // Pane close ×: press only arms it; the Host hide intent is sent on
            // a release still inside the button. No focus-ring wrapper (the
            // old conditional blue border); hover/pressed background only.
            .child(self.pane_close_button(theme, panel, cx));

        // Every arm yields the same `Stateful<Div>` body type: the Sessions,
        // Tunnels and Quick Commands bodies are plain `Div`s, so they are
        // wrapped in a stateful flex column that fills the dock below its
        // header. SFTP and Transfers already own stateful roots.
        let body = match panel {
            DockPanel::Sessions => div()
                .id("dock-sessions-body")
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(Self::sessions_body(
                    theme,
                    &self.state,
                    panel_focus.as_ref(),
                    self.saved_rename.as_ref(),
                    &self.saved_rename_bounds,
                    &self.ime_preedit,
                    cx,
                )),
            DockPanel::Tunnels => div()
                .id("dock-tunnels-body")
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(Self::tunnels_body(
                    theme,
                    &self.state,
                    panel_focus.as_ref(),
                    cx,
                )),
            DockPanel::QuickCommands => self.quick_commands_body(theme, panel_focus.as_ref(), cx),
            // D40: real Host-projection-driven SFTP workspace (local + remote
            // panes, selection/navigation, upload/download, conflict prompt,
            // properties/chmod) and the real transfer queue. The estimated
            // panel width only picks the responsive Wide/Compact/Stacked layout.
            DockPanel::Sftp => {
                let width = self
                    .state
                    .estimated_panel_width(DockPanel::Sftp, viewport_width);
                self.sftp_body(theme, width, cx)
            }
            DockPanel::Transfers => {
                let width = self
                    .state
                    .estimated_panel_width(DockPanel::Transfers, viewport_width);
                self.transfers_body(theme, width, cx)
            }
            DockPanel::Plugins => self.plugin_panes_body(theme, cx),
        };

        let root = div()
            .id(SharedString::from(format!("dock-{}", panel.host_id())))
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .bg(theme.surface_bg)
            .child(header)
            .child(body);
        // Task-88 / motion: dock panels fade + slide 6 px in from their dock
        // edge over 160 ms (ease-out-quint). The key is the stable panel host
        // id: while a panel stays open its re-renders continue the same enter
        // (and selection changes never replay it); hiding the panel unmounts
        // it and drops GPUI's animation state, so re-showing it replays the
        // enter. `[ui] reduce_motion` mounts the panel untouched.
        let layout = self.state.layout();
        let enter_kind = if layout.left_panels().contains(&panel) {
            motion::EnterKind::PanelLeft
        } else if layout.right_panels().contains(&panel) {
            motion::EnterKind::PanelRight
        } else {
            motion::EnterKind::PanelBottom
        };
        motion::enter(
            root,
            motion::enter_id(format!("dock-open-{}", panel.host_id())),
            self.state.settings.reduce_motion,
            enter_kind,
        )
    }

    /// Live Tunnels panel for the active session.
    ///
    /// Rows and the empty-state kind come verbatim from the Host projection
    /// (`tunnel_rows` / `tunnels_summary_kind_text`); the view never invents a
    /// tunnel. Start/Stop are only rendered when the Host enables them for
    /// that row (`can_start` / `can_stop`); the Host provisions real SSH
    /// forwarding through the SessionWorker, so the buttons drive real
    /// `start_tunnel` / `stop_tunnel` worker commands. Row status words are
    /// localized by `status_id`; `detail_text` shows the real bound address or
    /// failure reason verbatim (raw technical detail). The existing Host
    /// `add_tunnel_from_dock_panel` intent stays reachable.
    fn tunnels_body(
        theme: &Theme,
        state: &ShellState,
        focused: Option<&accessibility::PanelStop>,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut body = div().flex().flex_col().flex_1().min_h_0().p_2().gap_2();
        let tunnels = &state.tunnels;
        if tunnels.rows.is_empty() {
            // Copy follows `ui/components/tunnel_panel.slint`: only the
            // `summary_kind == "none"` case says "no configured tunnels".
            let (title, detail) = if tunnels.shows_no_configured_tunnels() {
                (
                    "No configured tunnels",
                    "No configured tunnels for the active session.",
                )
            } else {
                (
                    "No active session",
                    "Open a session with tunnel forwards to manage them here.",
                )
            };
            body = body.child(Self::dock_empty(theme, title, detail));
        } else {
            let mut list = div()
                .id("tunnels-list")
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .gap_1()
                .overflow_y_scroll();
            for row in &tunnels.rows {
                let name =
                    tunnel_row_display_name(&row.kind_id, &row.kind_text, &row.name_text, &row.id);
                // Status word localized by the Host's stable status id (the
                // i18n table already carries Idle / Starting / Active /
                // Failed). Unknown ids fall back to the Host status text.
                let status: SharedString = match row.status_id.as_str() {
                    "idle" => shell_tr("Idle").into(),
                    "starting" => shell_tr("Starting").into(),
                    "active" => shell_tr("Active").into(),
                    "error" => shell_tr("Failed").into(),
                    _ if row.status_text.is_empty() => row.status_id.clone().into(),
                    _ => row.status_text.clone().into(),
                };
                let status_color = if row.is_error() {
                    theme.critical
                } else if row.is_active() {
                    theme.accent
                } else {
                    theme.text_muted
                };
                let summary = row.summary_text.clone();
                let id = row.id.clone();
                // E4: row focus for the keyboard Start/Stop buttons.
                let start_focused = matches!(
                    focused,
                    Some(accessibility::PanelStop::TunnelStart(target)) if *target == id
                );
                let stop_focused = matches!(
                    focused,
                    Some(accessibility::PanelStop::TunnelStop(target)) if *target == id
                );
                let mut card = div()
                    .id(SharedString::from(format!("tunnel-row-{}", id)))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(if start_focused || stop_focused {
                        theme.focus_ring
                    } else {
                        rgba(0x00000000)
                    })
                    .bg(if start_focused || stop_focused {
                        theme.selection_bg
                    } else {
                        theme.window_bg
                    })
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(accessibility::with_tooltip(
                                div()
                                    .id(SharedString::from(format!("tunnel-name-{}", id)))
                                    .min_w_0()
                                    .truncate()
                                    .text_color(theme.text_primary)
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .child(SharedString::from(name.clone())),
                                SharedString::from(name),
                                theme,
                            ))
                            .child(
                                div()
                                    .flex_none()
                                    .text_xs()
                                    .text_color(status_color)
                                    .child(status),
                            ),
                    );
                if !summary.is_empty() {
                    card = card.child(accessibility::with_tooltip(
                        div()
                            .id(SharedString::from(format!("tunnel-summary-{}", id)))
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(theme.text_secondary)
                            .child(SharedString::from(summary.clone())),
                        SharedString::from(summary),
                        theme,
                    ));
                }
                // Raw technical detail from the Host: the real bound
                // `host:port` while listening/active, or the real error text
                // on failure. Never fabricated by the view.
                if !row.detail_text.is_empty() {
                    let detail_color = if row.is_error() {
                        theme.critical
                    } else {
                        theme.text_muted
                    };
                    card = card.child(accessibility::with_tooltip(
                        div()
                            .id(SharedString::from(format!("tunnel-detail-{}", id)))
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(detail_color)
                            .child(SharedString::from(row.detail_text.clone())),
                        SharedString::from(row.detail_text.clone()),
                        theme,
                    ));
                }
                if row.can_start || row.can_stop {
                    let mut actions = div().flex().flex_row().gap_1().flex_none();
                    if row.can_start {
                        actions = actions.child(Self::focus_ring_wrap(
                            Self::icon_action_button(
                                SharedString::from(format!("start-tunnel-{}", id)),
                                "play",
                                SharedString::from(shell_tr("Start tunnel")),
                                theme,
                                cx,
                                ShellAction::StartTunnel { id: id.clone() },
                                24.0,
                            ),
                            start_focused,
                            theme,
                        ));
                    }
                    if row.can_stop {
                        actions = actions.child(Self::focus_ring_wrap(
                            Self::icon_action_button(
                                SharedString::from(format!("stop-tunnel-{}", id)),
                                "pause",
                                SharedString::from(shell_tr("Stop tunnel")),
                                theme,
                                cx,
                                ShellAction::StopTunnel { id: id.clone() },
                                24.0,
                            ),
                            stop_focused,
                            theme,
                        ));
                    }
                    card = card.child(actions);
                }
                list = list.child(card);
            }
            body = body.child(list);
        }
        body = body.child(
            div()
                .flex()
                .flex_row()
                .flex_none()
                .child(Self::focus_ring_wrap(
                    Self::icon_action_button(
                        SharedString::from("add-tunnel"),
                        "plus",
                        SharedString::from(shell_tr("Add tunnel")),
                        theme,
                        cx,
                        ShellAction::AddTunnel,
                        24.0,
                    ),
                    matches!(focused, Some(accessibility::PanelStop::TunnelsAdd)),
                    theme,
                )),
        );
        body
    }

    /// E4: 1px focus-ring frame around a helper-rendered control that cannot
    /// take a focus parameter without changing every caller. The 1px border is
    /// always reserved (transparent when unfocused) so focusing never shifts
    /// the layout.
    pub(crate) fn focus_ring_wrap(el: impl gpui::IntoElement, focused: bool, theme: &Theme) -> Div {
        div()
            .flex_none()
            .rounded_sm()
            .border_1()
            .border_color(if focused {
                theme.focus_ring
            } else {
                rgba(0x00000000)
            })
            .child(el)
    }

    /// Flat Host saved-session tree, rendered in wire order with `depth` as
    /// indentation. Nothing is rendered when the Host has not reported rows.
    fn sessions_body(
        theme: &Theme,
        state: &ShellState,
        focused: Option<&accessibility::PanelStop>,
        rename: Option<&SavedRename>,
        rename_bounds: &Rc<RefCell<Option<Bounds<gpui::Pixels>>>>,
        preedit: &super::ime_preedit::ImePreedit,
        cx: &mut Context<Self>,
    ) -> Div {
        // The Sessions dock is just the tree: its root row is the Saved
        // Sessions folder itself. Refresh / Expand All / Collapse All / New
        // Folder / New Session live in the tree's right-click menu, so there
        // is no redundant "Saved Sessions" toolbar or footer button strip.
        let mut rows = div()
            .id("sessions-tree")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .px_1p5()
            .py_2()
            .gap_0()
            .overflow_y_scroll();
        rows = rows.on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, ev: &MouseDownEvent, _window, cx| {
                cx.stop_propagation();
                this.ime.set_accepts_text(false);
                this.popup = Some(PopupMenu::SessionsRoot {
                    anchor_x: ev.position.x.as_f32(),
                    anchor_y: ev.position.y.as_f32(),
                });
                this.reset_popup_selection();
                cx.notify();
            }),
        );

        if state.session_tree.is_empty() {
            return div()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(rows.child(Self::dock_empty(theme, "No session data", "")));
        }

        for (index, row) in state.session_tree.iter().enumerate() {
            let depth = row.indent_depth();
            let indent = session_tree::indent(depth);
            let session_icon = icons::session_row_icon_name(&row.icon_name, &row.session_type);
            let label = if row.label.is_empty() {
                row.id.clone()
            } else {
                row.label.clone()
            };
            // The saved-sessions root folder is the tree's own root: show the
            // localized title (the Host projects the English canonical label).
            let label =
                if row.is_folder() && row.id == "saved-sessions" && row.label == "Saved Sessions" {
                    i18n::t("Saved Sessions").to_string()
                } else {
                    label
                };
            let detail = row.detail.clone();
            // E4: keyboard focus ring target for side-dock tree traversal.
            let row_focused = matches!(
                focused,
                Some(accessibility::PanelStop::SessionsRow(focused_index)) if *focused_index == index
            );
            // The one row being renamed in place: its label becomes the text
            // input and the row's click / drag / context-menu handlers are not
            // attached, so editing never selects, opens, drags or opens a menu.
            let editing = rename.filter(|rename| rename.id == row.id);
            if let Some(rename) = editing {
                // In-place edit row: keep the row's indent, expand chevron /
                // icon, height and detail, but attach none of the row's
                // select / open / context-menu / drag handlers.
                let row_el = div()
                    .id(SharedString::from(format!("session-row-{}", index)))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    .w_full()
                    .pl(indent)
                    .pr_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(if row_focused {
                        theme.focus_ring
                    } else {
                        rgba(0x00000000)
                    })
                    .text_color(if row.is_folder() {
                        theme.text_secondary
                    } else {
                        theme.text_primary
                    })
                    .when(row.is_session() && row.selected, |el| {
                        el.bg(theme.accent_soft)
                    })
                    .when(row.is_folder(), |el| {
                        el.bg(theme.selection_bg)
                            .child(icons::icon(
                                if row.expanded {
                                    "chevron-down"
                                } else {
                                    "chevron-right"
                                },
                                12.0,
                                theme.text_secondary,
                            ))
                            .child(icons::icon("folder", 14.0, theme.accent))
                    })
                    .when(row.is_session(), |el| {
                        el.child(icons::icon(session_icon, 14.0, theme.accent))
                    })
                    .child(Self::saved_rename_field(
                        theme,
                        rename,
                        rename_bounds,
                        preedit,
                        cx,
                    ))
                    // Rename keeps the folder's count badge; a session's
                    // connection detail is intentionally not shown.
                    .when(row.is_folder() && !detail.is_empty(), |el| {
                        el.child(
                            div()
                                .flex_none()
                                .max_w(px(110.0))
                                .truncate()
                                .text_xs()
                                .text_color(theme.text_muted)
                                .child(SharedString::from(detail.clone())),
                        )
                    });
                rows = rows.child(session_tree::with_guides(row_el, depth, theme));
                if let Some(error) = rename.error.as_ref() {
                    rows = rows.child(Self::saved_rename_error_line(theme, indent, error));
                }
                continue;
            }

            if row.is_folder() {
                let id = row.id.clone();
                let expanded = row.expanded;
                let menu_id = id.clone();
                let menu_name = label.clone();
                let folder_tip = SharedString::from(label.clone());
                let a11y_entity = cx.entity();
                let a11y_id = id.clone();
                // Drop target for a dragged saved session: any folder row
                // (including the Saved Sessions root and collapsed folders)
                // moves the session into that folder.
                let drop_folder_id = id.clone();
                let row_el = div()
                    .id(SharedString::from(format!("session-row-{}", index)))
                    .role(Role::Button)
                    .aria_label(SharedString::from(label.clone()))
                    .aria_expanded(expanded)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    .w_full()
                    .pl(indent)
                    .pr_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(if row_focused {
                        theme.focus_ring
                    } else {
                        rgba(0x00000000)
                    })
                    .cursor_pointer()
                    .text_color(theme.text_secondary)
                    .when(row_focused, |el| el.bg(theme.selection_bg))
                    .hover(|style| style.bg(theme.hover_bg).text_color(theme.text_primary))
                    .drag_over::<SessionDragPayload>({
                        let theme = theme.clone();
                        move |style, _, _, _| style.bg(theme.accent_soft)
                    })
                    .on_drop(
                        cx.listener(move |this, payload: &SessionDragPayload, window, cx| {
                            let action = move_saved_session_to_folder_action(
                                &payload.session_id,
                                &drop_folder_id,
                            );
                            this.dispatch(action, window, cx);
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _ev, window, cx| {
                            this.dispatch(ShellAction::ToggleFolder { id: id.clone() }, window, cx);
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                            cx.stop_propagation();
                            this.ime.set_accepts_text(false);
                            this.popup = Some(PopupMenu::SessionsFolder {
                                id: menu_id.clone(),
                                name: menu_name.clone(),
                                anchor_x: ev.position.x.as_f32(),
                                anchor_y: ev.position.y.as_f32(),
                            });
                            this.reset_popup_selection();
                            cx.notify();
                        }),
                    )
                    // E4: UIA `ExpandCollapsePattern.Expand()` / `.Collapse()`
                    // on a folder row really sends the Host `toggle_folder`
                    // intent (the same one a click dispatches); the Host's
                    // projection is the only thing that flips `expanded`.
                    .on_a11y_action(gpui::AccessibleAction::Expand, {
                        let entity = a11y_entity.clone();
                        let id = a11y_id.clone();
                        move |_data, window, app| {
                            entity.update(app, |this, cx| {
                                this.dispatch(
                                    ShellAction::ToggleFolder { id: id.clone() },
                                    window,
                                    cx,
                                );
                            });
                        }
                    })
                    .on_a11y_action(gpui::AccessibleAction::Collapse, {
                        let entity = a11y_entity.clone();
                        let id = a11y_id.clone();
                        move |_data, window, app| {
                            entity.update(app, |this, cx| {
                                this.dispatch(
                                    ShellAction::ToggleFolder { id: id.clone() },
                                    window,
                                    cx,
                                );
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
                    .child(icons::icon(
                        "folder",
                        14.0,
                        if row_focused {
                            theme.accent
                        } else {
                            theme.text_secondary
                        },
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(SharedString::from(label)),
                    )
                    .when(!detail.is_empty(), |el| {
                        el.child(
                            div()
                                .flex_none()
                                .text_xs()
                                .text_color(theme.text_muted)
                                .child(SharedString::from(detail.clone())),
                        )
                    });
                // E4: hover tooltip mirrors the accessible row label.
                rows = rows.child(accessibility::with_tooltip(
                    session_tree::with_guides(row_el, depth, theme),
                    folder_tip,
                    theme,
                ));
            } else if row.is_session() {
                let id = row.id.clone();
                let selected = row.selected;
                let menu_id = id.clone();
                let menu_name = label.clone();
                let session_tip = SharedString::from(label.clone());
                let a11y_row_id = id.clone();
                let row_el = div()
                    .id(SharedString::from(format!("session-row-{}", index)))
                    .role(Role::Button)
                    .aria_label(SharedString::from(label.clone()))
                    // E4: do NOT set aria-selected on Role::Button — the UIA
                    // adapter maps SelectionItem only to ListItem/Tab/TreeItem
                    // style roles, and a selected Button would expose neither
                    // Invoke nor SelectionItem. Instead the row offers UIA
                    // Invoke and the handler below mirrors the keyboard/double-
                    // click contract: first activate selects, activating the
                    // already-selected row opens the saved session.
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    .w_full()
                    .pl(indent)
                    .pr_2()
                    .py_1()
                    .rounded_md()
                    .border_1()
                    .border_color(if row_focused {
                        theme.focus_ring
                    } else {
                        rgba(0x00000000)
                    })
                    .cursor_pointer()
                    .text_color(theme.text_primary)
                    .when(selected, |el| el.bg(theme.accent_soft))
                    .when(row_focused, |el| el.bg(theme.selection_bg))
                    .hover(|style| style.bg(theme.hover_bg))
                    // Session rows are the only drag source for
                    // `SessionDragPayload`; the pill preview follows the cursor
                    // and the folder row's `on_drop` asks the Host to move it.
                    .on_drag(
                        SessionDragPayload {
                            session_id: id.clone(),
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
                            let action = if ev.click_count >= 2 {
                                ShellAction::OpenSavedSession { id: id.clone() }
                            } else {
                                ShellAction::SelectSavedSession { id: id.clone() }
                            };
                            this.dispatch(action, window, cx);
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                            cx.stop_propagation();
                            this.ime.set_accepts_text(false);
                            this.popup = Some(PopupMenu::SessionsSession {
                                id: menu_id.clone(),
                                name: menu_name.clone(),
                                anchor_x: ev.position.x.as_f32(),
                                anchor_y: ev.position.y.as_f32(),
                            });
                            this.reset_popup_selection();
                            cx.notify();
                        }),
                    )
                    .on_a11y_action(gpui::AccessibleAction::Click, {
                        let entity = cx.entity();
                        let row_id = a11y_row_id.clone();
                        move |_data, window, app| {
                            entity.update(app, |this, cx| {
                                let selected = this.state.session_tree.iter().any(|row| {
                                    row.id == row_id && row.is_session() && row.selected
                                });
                                let action = if selected {
                                    ShellAction::OpenSavedSession { id: row_id.clone() }
                                } else {
                                    ShellAction::SelectSavedSession { id: row_id.clone() }
                                };
                                this.dispatch(action, window, cx);
                            });
                        }
                    })
                    .child(icons::icon(
                        session_icon,
                        14.0,
                        if selected {
                            theme.accent
                        } else {
                            theme.text_secondary
                        },
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(SharedString::from(label)),
                    );
                rows = rows.child(accessibility::with_tooltip(
                    session_tree::with_guides(row_el, depth, theme),
                    session_tip,
                    theme,
                ));
            } else {
                // Unknown future row kind: show the Host label read-only
                // instead of guessing an interaction.
                let row_el = div()
                    .pl(indent)
                    .pr_2()
                    .py_1()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(SharedString::from(label));
                rows = rows.child(session_tree::with_guides(row_el, depth, theme));
            }
        }
        div().flex().flex_col().flex_1().min_h_0().child(rows)
    }

    /// Inline rename field for one Saved Sessions tree row: a compact single-
    /// line editor in the label slot, keeping the row's indent, icons, height
    /// and detail. The draft/caret live in `SavedRename`; keys are routed by
    /// `handle_saved_rename_key`, IME commits / paste by the platform input
    /// handler. A local/Host error paints the border + text red, adds a
    /// tooltip and is exposed as the field's accessible description.
    fn saved_rename_field(
        theme: &Theme,
        rename: &SavedRename,
        bounds: &Rc<RefCell<Option<Bounds<gpui::Pixels>>>>,
        preedit: &super::ime_preedit::ImePreedit,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let invalid = rename.error.is_some();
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
        let text_el: AnyElement = if preedit.is_active() {
            super::ime_preedit::line_with_caret_and_preedit(
                &rename.text,
                rename.caret,
                preedit,
                13.0,
                text_color,
                caret_color,
                theme.accent.opacity(0.32),
            )
            .into_any_element()
        } else {
            text_edit::line_with_caret(
                &rename.text,
                rename.caret,
                13.0,
                text_color,
                caret_color,
                theme.accent.opacity(0.32),
            )
            .into_any_element()
        };
        let mut field = div()
            .id("saved-session-rename-input")
            .role(Role::TextInput)
            .aria_label(shell_tr("Rename"))
            .aria_value(SharedString::from(rename.text.clone()))
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .flex_1()
            .min_w_0()
            .h(px(22.0))
            .px_2()
            .rounded(px(4.0))
            .bg(theme.input_bg)
            .border_1()
            .border_color(border_color)
            .when(rename.pending, |el| el.opacity(0.7))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, ev: &MouseDownEvent, _window, cx| {
                    cx.stop_propagation();
                    this.open_text_context_menu(
                        crate::view::text_context_menu::TextMenuTarget::SavedRename,
                        ev.position.x.as_f32(),
                        ev.position.y.as_f32(),
                        cx,
                    );
                }),
            )
            .child(text_el)
            .child(probe);
        if let Some(error) = rename.error.as_ref() {
            field = field.aria_description(SharedString::from(error.clone()));
            return accessibility::with_tooltip(field, SharedString::from(error.clone()), theme);
        }
        field
    }

    /// Error hint line under the edited row (red, small); keeps the row's own
    /// height untouched.
    fn saved_rename_error_line(theme: &Theme, indent: gpui::Pixels, error: &str) -> Div {
        div()
            .pl(indent)
            .pr_2()
            .pb_1()
            .text_xs()
            .text_color(theme.critical)
            .child(SharedString::from(error.to_owned()))
    }

    /// Centered empty state for a dock panel body.
    fn dock_empty(theme: &Theme, title: &'static str, detail: &'static str) -> Div {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .items_center()
            .justify_center()
            .gap(px(8.0))
            .p_4()
            .text_center()
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icons::icon("folder", 18.0, theme.text_muted)),
            )
            .child(
                div()
                    .text_size(px(13.0))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(theme.text_secondary)
                    .child(i18n::t(title)),
            )
            .when(!detail.is_empty(), |el| {
                el.child(
                    div()
                        .text_size(px(12.0))
                        .text_color(theme.text_muted)
                        .child(i18n::t(detail)),
                )
            })
    }

    /// The terminal workspace: a size-probing canvas, the Host terminal slot
    /// (only for the Terminal content state), waiting/empty states and the
    /// Quick Connect overlay.
    fn workspace(
        theme: &Theme,
        state: &ShellState,
        terminal: &TerminalSlot,
        window_scale: f32,
        _window_active: bool,
        viewport_metrics: Rc<RefCell<Option<(f32, f32, f32)>>>,
        terminal_origin: Rc<RefCell<Option<(f32, f32)>>>,
        preedit: &super::ime_preedit::ImePreedit,
        focus: FocusHandle,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let content = state.workspace_content();
        let is_terminal = matches!(content, WorkspaceContent::Terminal { .. });

        // The terminal bitmap is shown only for real terminal content: never
        // over Quick Connect (visible overlay), a new/quick-connect tab or the
        // no-tabs welcome state. The stale frame must not bleed through.
        let image_slot = match terminal {
            TerminalSlot::Image {
                image,
                logical_width,
                logical_height,
                background,
                ..
            } if is_terminal => Some((image.clone(), *logical_width, *logical_height, *background)),
            _ => None,
        };
        let has_view = is_terminal && matches!(terminal, TerminalSlot::View(_));
        let shown_slot = image_slot.is_some() || has_view;

        // Overlay scrollbar geometry for this frame: only a shown, real
        // terminal frame in the single-pane workspace with Host-reported
        // scrollback and a measured workspace. The pointer handlers in
        // `ShellView` compute the same geometry (via
        // `terminal_scrollbar_geometry`) to route press/drag/click; the drawn
        // overlay itself is pointer-transparent (it has no listeners).
        let scrollbar = if image_slot.is_some() && !state.split.is_split() {
            viewport_metrics
                .borrow()
                .map(|(width, height, _)| (width, height))
                .and_then(|viewport| {
                    scrollbar_geometry(
                        viewport,
                        i32::from(state.status.rows),
                        state.terminal_scrollback_lines,
                        state.terminal_scroll_offset,
                    )
                })
        } else {
            None
        };

        // Host-provided surface background wins over the theme backdrop so the
        // margin around the bitmap matches a full-screen TUI / OSC 11 colour.
        let workspace_bg = match &image_slot {
            Some((_, _, _, background)) => background.unwrap_or(theme.terminal_bg),
            None => theme.terminal_bg,
        };

        let entity = cx.entity();

        let mut workspace = div()
            .id("workspace")
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .w_full()
            .min_w_0()
            .min_h_0()
            .bg(workspace_bg)
            .overflow_hidden();

        // Clicking anywhere in the workspace (including the no-tabs / Quick
        // Connect / waiting placeholders) moves keyboard ownership back from
        // the SFTP / Transfers docks to the workspace. Terminal frames clear it
        // in `on_terminal_pointer_down` as well (that handler stops the bubble).
        workspace = workspace.on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _ev, _window, cx| {
                if this.dock_focus.take().is_some() {
                    cx.notify();
                }
            }),
        );

        // Only a shown real terminal frame receives terminal pointer events:
        // QC/New/empty/waiting workspaces have no such handler and no cursor.
        if image_slot.is_some() {
            workspace = workspace
                .cursor_text()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(Self::on_terminal_pointer_down),
                )
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(Self::on_terminal_middle_down),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(Self::on_terminal_right_down),
                );
        }

        // Size probe for the binary's Host grid sync: the logical workspace
        // bounds plus the window scale factor read from `render`'s window.
        // The probe writes the shared Rc only; it never notifies the view (so
        // there is no render loop) and skips zero sizes (minimised window).
        //
        // The same probe records the workspace's window-space logical origin
        // for the pointer→grid mapping. Its paint callback registers
        // window-level mouse listeners for the duration of the frame: Slint's
        // terminal `TouchArea` grabs the pointer, so moves/releases that leave
        // the terminal area must still reach the gesture. The listeners act in
        // the capture phase only and do nothing unless a terminal press is
        // active (see `on_terminal_pointer_move` / `on_terminal_pointer_up`).
        let entity_for_move = entity.clone();
        let entity_for_up = entity.clone();
        let entity_for_input = entity.clone();
        let entity_for_hover = entity.clone();
        let focus_for_input = focus;
        workspace = workspace.child(
            gpui::canvas(
                move |bounds, _window, _cx| {
                    let width = bounds.size.width.as_f32();
                    let height = bounds.size.height.as_f32();
                    if width > 0.0 && height > 0.0 {
                        *viewport_metrics.borrow_mut() = Some((width, height, window_scale));
                    }
                    *terminal_origin.borrow_mut() =
                        Some((bounds.origin.x.as_f32(), bounds.origin.y.as_f32()));
                },
                move |bounds, _size, window, cx| {
                    // Register the terminal's platform text-input handler
                    // (IME commit-only + platform paste) for this frame. The
                    // workspace canvas is the same paint site that registers
                    // the pointer listeners; `ElementInputHandler` carries the
                    // workspace bounds for `bounds_for_range` (IME candidate
                    // placement). `Window::handle_input` only installs it while
                    // the shell focus handle is focused, and
                    // `ShellView::accepts_text_input` keeps the IME disabled
                    // outside a real terminal (QC / modal / New / empty).
                    window.handle_input(
                        &focus_for_input,
                        ElementInputHandler::new(bounds, entity_for_input.clone()),
                        cx,
                    );
                    window.on_mouse_event({
                        let entity = entity_for_move.clone();
                        move |ev: &MouseMoveEvent, phase, window, cx| {
                            if phase != DispatchPhase::Capture {
                                return;
                            }
                            entity.update(cx, |this, cx| {
                                this.on_terminal_pointer_move(ev, window, cx)
                            });
                        }
                    });
                    window.on_mouse_event({
                        let entity = entity_for_up.clone();
                        move |ev: &MouseUpEvent, phase, window, cx| {
                            if phase != DispatchPhase::Capture {
                                return;
                            }
                            entity
                                .update(cx, |this, cx| this.on_terminal_pointer_up(ev, window, cx));
                        }
                    });
                    // Pointing-hand cursor over a link cell (OSC 8 or plain
                    // http(s) URL). GPUI only allows cursor-style updates
                    // during paint, so this reads the hover state maintained by
                    // the move handler above.
                    if entity_for_hover.read(cx).hovered_link.is_some() {
                        window.set_window_cursor_style(CursorStyle::PointingHand);
                    }
                },
            )
            .absolute()
            .inset_0()
            .size_full(),
        );

        if let Some((image, logical_width, logical_height, _background)) = &image_slot {
            if *logical_width > 0.0 && *logical_height > 0.0 {
                // `Fill` is intentional: the bounds are already the bitmap's
                // natural logical size, so filling them maps one image pixel to
                // one device pixel (no stretching, no letterboxing). The image
                // stays top-left anchored and the remaining margin keeps the
                // Host surface background.
                workspace = workspace.child(
                    img(image.clone())
                        .absolute()
                        .left(px(0.0))
                        .top(px(0.0))
                        .w(px(*logical_width))
                        .h(px(*logical_height))
                        .object_fit(ObjectFit::Fill),
                );
            }
        } else if let TerminalSlot::View(view) = terminal {
            if is_terminal {
                workspace = workspace.child(div().absolute().inset_0().child(view.clone()));
            }
        }

        // Stage F / task-4: inline terminal preedit at the Host cursor cell.
        // Painted over the bitmap only (never sent to the PTY). The single-pane
        // terminal has the cursor/cell geometry; the split workspace and a
        // scrolled-back viewport skip the overlay (the commit/cancel path is
        // unchanged there).
        if image_slot.is_some() && preedit.is_active() && state.terminal_scroll_offset == 0 {
            if let TerminalSlot::Image {
                cursor,
                cell_size,
                background,
                ..
            } = terminal
            {
                if let Some(layer) = super::ime_preedit::terminal_preedit_layer(
                    preedit,
                    *cursor,
                    *cell_size,
                    *background,
                    theme,
                    window_scale,
                ) {
                    workspace = workspace.child(layer);
                }
            }
        }

        if !shown_slot {
            match content {
                WorkspaceContent::NoTabs => {
                    workspace = workspace.child(Self::workspace_notice(
                        theme,
                        "No tabs open",
                        "Open a new tab or use New Connection in the toolbar.",
                        Some(("New tab", ShellAction::NewTab)),
                        cx,
                    ));
                }
                WorkspaceContent::Terminal { .. } => {
                    workspace = workspace.child(Self::workspace_notice(
                        theme,
                        "Waiting for terminal",
                        "The Host has not sent a terminal snapshot for this tab yet.",
                        None,
                        cx,
                    ));
                }
                // The overlay fills the workspace; no notice behind it.
                WorkspaceContent::QuickConnect => {}
            }
        }

        // Overlay scrollbar visual: a thin track with a thumb sized/positioned
        // from the Host scroll geometry (`terminal_scrollback_lines`,
        // `terminal_scroll_offset`, `terminal_viewport_rows`). Drawn above the
        // terminal bitmap and below the Quick Connect overlay / modals. Two
        // sibling bars so the thumb is not dimmed by the track's opacity.
        if let Some(bar) = scrollbar {
            workspace = workspace
                .child(
                    div()
                        .id("terminal-scrollbar-track")
                        .absolute()
                        .left(px(bar.track_x))
                        .top(px(bar.track_y))
                        .w(px(TRACK_WIDTH))
                        .h(px(bar.track_height))
                        .rounded_full()
                        .bg(theme.text_muted)
                        .opacity(0.18),
                )
                .child(
                    div()
                        .id("terminal-scrollbar-thumb")
                        .absolute()
                        .left(px(bar.track_x))
                        .top(px(bar.thumb_top))
                        .w(px(TRACK_WIDTH))
                        .h(px(bar.thumb_height))
                        .rounded_full()
                        .bg(theme.text_muted)
                        .opacity(0.75),
                );
        }

        // MCP AI-control indicator: a static paint-only overlay (no listeners,
        // no occluder) around the real terminal workspace. It is hidden while
        // the Quick Connect overlay fills the workspace (that is not a
        // terminal view).
        if state.mcp_controlling && is_terminal && !state.quick_connect.visible {
            workspace = workspace.child(mcp_control::controlling_indicator(
                theme,
                &state.mcp_controlling_agent_name,
                &state.mcp_controlling_agent_icon,
                false,
            ));
        }

        if state.quick_connect.visible {
            workspace = workspace.child(Self::quick_connect_overlay(theme, state, preedit, cx));
        }

        workspace
    }

    /// Real split workspace (`workspace_split` Host projection).
    ///
    /// Host leaf/splitter rectangles are normalized (`0..=1`); each leaf is
    /// absolutely positioned inside this container, paints its own tab strip
    /// (Host per-leaf `tabs`; `active` is relative to the leaf), and then its
    /// content:
    ///
    /// * focused leaf → primary Host terminal snapshot, Quick Connect overlay
    ///   (new tab) or an honest waiting/unsupported notice;
    /// * non-focused leaves → the Host's secondary-pane terminal snapshot (the
    ///   same first-non-focused approximation the Slint split view uses); new
    ///   / SFTP / empty leaves show an honest notice instead of a stale frame.
    ///
    /// The split paint probe records the split area plus the focused and
    /// secondary terminal content rectangles so the binary can sync both PTY
    /// grids (`sync_window_terminal_size` / `sync_window_secondary_terminal_size`)
    /// and the pointer→grid mapping stays aligned with the focused pane.
    ///
    /// Interaction: clicking a non-focused leaf focuses its pane through
    /// `focus_split_pane`; clicking a tab in any leaf goes through `activate_tab`
    /// (the Host also focuses that tab's pane); per-leaf `+` focuses the pane
    /// first and then opens a New Tab there; the pane close button / menu rows
    /// send `close_split_pane`. Dragging a splitter (the Host `splitters[]`
    /// handles) computes the new ratio from the pointer position and commits
    /// `set_split_ratio([split_id, ratio])`; the Host clamps it to 0.2..=0.8
    /// and owns the resulting layout. No split state is patched locally.
    fn split_workspace_view(
        &mut self,
        theme: &Theme,
        state: &ShellState,
        window_scale: f32,
        _window_active: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        // Stage F / task-4: the focused leaf's Quick Connect overlay paints the
        // window's inline preedit (only present while QC owns text input).
        let qc_preedit = self.ime_preedit.clone();
        let split = state.split.clone();
        // E4: per-leaf tab strips and their `+` buttons are stops of the chrome
        // roving-focus ring (`ChromeStop::SplitTab` / `SplitNewTab`).
        let chrome_focus = self.chrome_focus.clone();
        let focus = self.focus.clone();
        let split_area = self.split_area.clone();
        let viewport_metrics = self.viewport_metrics.clone();
        let secondary_metrics = self.secondary_viewport_metrics.clone();
        let leaf_metrics = self.leaf_viewport_metrics.clone();
        let terminal_origin = self.terminal_origin.clone();
        let current_split_area = *split_area.borrow();
        let entity_for_move = cx.entity();
        let entity_for_up = cx.entity();
        let entity_for_down = cx.entity();
        let entity_for_hover = cx.entity();
        let entity_for_input = cx.entity();
        let primary_for_probe = split.clone();
        let secondary_for_probe = split.clone();
        // Per-leaf Sync Input banner heights for the probe's content rects (the
        // PTY viewport / scrollbar geometry excludes the strip drawn above the
        // terminal content).
        let sync_for_probe = state.sync_input.clone();

        let mut root = div()
            .id("split-workspace")
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .w_full()
            .min_w_0()
            .min_h_0()
            .bg(theme.window_bg)
            .overflow_hidden();

        // Paint probe: split area + per-leaf terminal content rectangles.
        // Writes only the shared Rc cells (never notifies), so it cannot cause
        // a render loop; zero-sized paints (minimized window) are ignored.
        root = root.child(
            gpui::canvas(
                move |bounds, _window, _cx| {
                    let area = SplitArea {
                        x: bounds.origin.x.as_f32(),
                        y: bounds.origin.y.as_f32(),
                        w: bounds.size.width.as_f32(),
                        h: bounds.size.height.as_f32(),
                    };
                    if area.w > 0.0 && area.h > 0.0 {
                        *split_area.borrow_mut() = Some(area);
                        if let Some(leaf) = primary_for_probe.focused_leaf() {
                            let banner_h = split_leaf_sync_banner_h(&sync_for_probe, leaf, true);
                            let content = split_workspace::leaf_content_area_with_banner(
                                leaf,
                                area,
                                split_workspace::SPLIT_TABBAR_H,
                                banner_h,
                            );
                            *viewport_metrics.borrow_mut() =
                                Some((content.w, content.h, window_scale));
                            *terminal_origin.borrow_mut() = Some((content.x, content.y));
                        } else {
                            *viewport_metrics.borrow_mut() = None;
                        }
                        match secondary_for_probe.secondary_leaf() {
                            Some(leaf) => {
                                let banner_h =
                                    split_leaf_sync_banner_h(&sync_for_probe, leaf, false);
                                let content = split_workspace::leaf_content_area_with_banner(
                                    leaf,
                                    area,
                                    split_workspace::SPLIT_TABBAR_H,
                                    banner_h,
                                );
                                *secondary_metrics.borrow_mut() =
                                    Some((content.w, content.h, window_scale));
                            }
                            None => *secondary_metrics.borrow_mut() = None,
                        }
                        // Stage F (Q7): every leaf's own content rect (focused
                        // included; banner height excluded with the same helper
                        // the scrollbar / render use). The binary computes each
                        // leaf's PTY grid from this map.
                        let focused_pane =
                            primary_for_probe.focused_leaf().map(|leaf| leaf.pane_id);
                        let mut rects: BTreeMap<i32, (f32, f32, f32)> = BTreeMap::new();
                        for leaf in &primary_for_probe.leaves {
                            let leaf_focused = focused_pane == Some(leaf.pane_id);
                            let banner_h =
                                split_leaf_sync_banner_h(&sync_for_probe, leaf, leaf_focused);
                            let content = split_workspace::leaf_content_area_with_banner(
                                leaf,
                                area,
                                split_workspace::SPLIT_TABBAR_H,
                                banner_h,
                            );
                            if content.w > 0.0 && content.h > 0.0 {
                                rects.insert(leaf.pane_id, (content.w, content.h, window_scale));
                            }
                        }
                        *leaf_metrics.borrow_mut() = rects;
                    }
                },
                move |bounds, _size, window, cx| {
                    // The focused terminal still owns platform text input (IME
                    // commit + platform paste); the candidate window uses the
                    // whole split workspace bounds.
                    window.handle_input(
                        &focus,
                        ElementInputHandler::new(bounds, entity_for_input.clone()),
                        cx,
                    );
                    window.on_mouse_event({
                        let entity = entity_for_move.clone();
                        move |ev: &MouseMoveEvent, phase, window, cx| {
                            if phase != DispatchPhase::Capture {
                                return;
                            }
                            entity.update(cx, |this, cx| this.on_split_drag_move(ev, window, cx));
                        }
                    });
                    window.on_mouse_event({
                        let entity = entity_for_up.clone();
                        move |ev: &MouseUpEvent, phase, window, cx| {
                            if phase != DispatchPhase::Capture {
                                return;
                            }
                            entity.update(cx, |this, cx| this.on_split_drag_end(ev, window, cx));
                        }
                    });
                    // Capture-phase left press: a press on a leaf's overlay
                    // scrollbar claims the event (focus/selection handlers do
                    // not see it) and arms that leaf's scrollbar drag.
                    window.on_mouse_event({
                        let entity = entity_for_down.clone();
                        move |ev: &MouseDownEvent, phase, _window, cx| {
                            if phase != DispatchPhase::Capture || ev.button != MouseButton::Left {
                                return;
                            }
                            entity.update(cx, |this, cx| {
                                this.on_split_scrollbar_down(ev, cx);
                            });
                        }
                    });
                    // Link hover cursor for the focused split leaf (same paint-
                    // time rule as the single-pane workspace).
                    if entity_for_hover.read(cx).hovered_link.is_some() {
                        window.set_window_cursor_style(CursorStyle::PointingHand);
                    }
                },
            )
            .absolute()
            .inset_0()
            .size_full(),
        );

        // Leaves: absolute normalized geometry; each paints its own tab strip
        // and content. Focused leaf = primary frame; every other leaf = the
        // Host's secondary frame.
        for leaf in &split.leaves {
            let leaf_focused = split
                .focused_leaf()
                .is_some_and(|focused| focused.pane_id == leaf.pane_id);
            let pane_id = leaf.pane_id;
            let rect = leaf.normalized_rect();
            let leaf_tint = if leaf_focused {
                theme.accent
            } else {
                theme.border
            };

            let mut leaf_el = div()
                .id(SharedString::from(format!("split-leaf-{pane_id}")))
                .relative()
                .flex()
                .flex_col()
                .absolute()
                .left(relative(rect.x))
                .top(relative(rect.y))
                .w(relative(rect.w))
                .h(relative(rect.h))
                .overflow_hidden()
                .bg(theme.window_bg)
                .border_2()
                .border_color(leaf_tint)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _ev, window, cx| {
                        if leaf_focused {
                            if this.dock_focus.take().is_some() {
                                cx.notify();
                            }
                        } else {
                            // Host `focus_split_pane([pane_id])` moves focus,
                            // active tab and the PTY input target.
                            this.split_focus_pane(pane_id, window, cx);
                        }
                    }),
                );

            // ---- per-leaf tab strip (Host leaf `tabs`) -------------------
            let mut strip = div()
                .id(SharedString::from(format!("split-leaf-tabs-{pane_id}")))
                .role(Role::TabList)
                .aria_label(shell_tr("Open tabs"))
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .h(px(split_workspace::SPLIT_TABBAR_H))
                .flex_none()
                .w_full()
                .min_w_0()
                .overflow_hidden()
                .px_1()
                .bg(theme.surface_bg)
                .border_b_1()
                .border_color(leaf_tint);
            for tab in leaf.tab_rows() {
                let tab_id = tab.id.clone();
                let is_active = tab.active;
                let label = tab.display_label();
                let connected = tab.connected;
                let ai_origin = tab.ai_origin;
                let is_new = tab.is_new_tab();
                // Same semantics as the main strip: a `new` tab shows its
                // running local shell whenever Quick Connect is not covering
                // this leaf, and a fallback tab always reads as local shell.
                let local_shell =
                    tab.shows_local_shell(leaf_focused && state.quick_connect.visible);
                let disconnected = tab.shows_disconnected();
                let mut accessible = shell_fmt("Tab: {0}", &[label.as_str()]);
                if local_shell {
                    accessible.push_str(" · ");
                    accessible.push_str(shell_tr("Local shell"));
                }
                if disconnected {
                    accessible.push_str(" · ");
                    accessible.push_str(shell_tr("Disconnected"));
                }
                let accessible = SharedString::from(accessible);
                let tab_focused = matches!(
                    &chrome_focus,
                    Some(accessibility::ChromeStop::SplitTab { pane_id: focused_pane, id })
                        if *focused_pane == pane_id && id == &tab_id
                );
                let mut chip = div()
                    .id(SharedString::from(format!("split-tab-{pane_id}-{tab_id}")))
                    .role(Role::Tab)
                    .aria_label(accessible.clone())
                    .aria_selected(is_active)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .h(px(26.0))
                    .max_w(px(metrics::TAB_MAX_W))
                    .flex_none()
                    .pl_2()
                    .pr_1()
                    .rounded_md()
                    .border_1()
                    .border_color(if tab_focused {
                        theme.focus_ring
                    } else if is_active {
                        theme.border
                    } else {
                        rgba(0x00000000)
                    })
                    .bg(if tab_focused {
                        theme.selection_bg
                    } else if is_active {
                        theme.tab_active_bg
                    } else {
                        rgba(0x00000000)
                    })
                    .text_color(if is_active || tab_focused {
                        theme.text_primary
                    } else {
                        theme.text_secondary
                    })
                    .cursor_pointer()
                    .when(!is_active, |el| {
                        el.hover(|style| style.bg(theme.hover_bg).text_color(theme.text_primary))
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener({
                            let tab_id = tab_id.clone();
                            move |this, _ev, window, cx| {
                                this.dispatch(
                                    ShellAction::SelectTab {
                                        tab_id: tab_id.clone(),
                                    },
                                    window,
                                    cx,
                                );
                            }
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener({
                            let tab_id = tab_id.clone();
                            move |this, _ev, window, cx| {
                                this.dispatch(
                                    ShellAction::CloseTab {
                                        tab_id: tab_id.clone(),
                                    },
                                    window,
                                    cx,
                                );
                            }
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener({
                            let tab_id = tab_id.clone();
                            move |this, ev: &MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                this.ime.set_accepts_text(false);
                                this.popup = Some(PopupMenu::Tab {
                                    tab_id: tab_id.clone(),
                                    anchor_x: ev.position.x.as_f32(),
                                    anchor_y: ev.position.y.as_f32(),
                                });
                                this.reset_popup_selection();
                                // Keep the Host tab-context target on this tab;
                                // dispatch special-cases PrepareTabContextMenu
                                // so the local popup is not dismissed.
                                this.dispatch(
                                    ShellAction::PrepareTabContextMenu {
                                        tab_id: tab_id.clone(),
                                    },
                                    window,
                                    cx,
                                );
                                cx.notify();
                            }
                        }),
                    );
                let tab_icon = if is_new {
                    if local_shell {
                        "terminal"
                    } else {
                        "plus"
                    }
                } else if local_shell {
                    "terminal"
                } else {
                    icons::known_icon_name(&tab.icon_name, "terminal")
                };
                chip = chip.child(div().flex_none().flex().items_center().child(icons::icon(
                    tab_icon,
                    icons::ICON_SM,
                    if connected {
                        theme.success
                    } else {
                        theme.text_muted
                    },
                )));
                chip = chip.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(SharedString::from(label.clone())),
                );
                if local_shell {
                    chip = chip.child(
                        div()
                            .id(SharedString::from(format!(
                                "split-tab-local-shell-{pane_id}-{tab_id}"
                            )))
                            .role(Role::Label)
                            .aria_label(SharedString::from(shell_tr("Local shell")))
                            .flex_none()
                            .px_1()
                            .rounded_sm()
                            .border_1()
                            .border_color(theme.border)
                            .text_size(px(10.0))
                            .text_color(theme.text_secondary)
                            .child(shell_tr("Local shell")),
                    );
                }
                if disconnected {
                    chip = chip.child(
                        div()
                            .id(SharedString::from(format!(
                                "split-tab-disconnected-{pane_id}-{tab_id}"
                            )))
                            .role(Role::Label)
                            .aria_label(SharedString::from(shell_tr("Disconnected")))
                            .flex_none()
                            .px_1()
                            .rounded_sm()
                            .border_1()
                            .border_color(theme.border)
                            .text_size(px(10.0))
                            .text_color(theme.text_secondary)
                            .child(shell_tr("Disconnected")),
                    );
                }
                if !tab.sync_role_text.is_empty() {
                    chip = chip.child(sync_input::tab_badge(
                        theme,
                        SharedString::from(format!("split-tab-sync-{pane_id}-{tab_id}")),
                    ));
                }
                if ai_origin {
                    chip = chip.child(
                        div()
                            .flex_none()
                            .px_1()
                            .rounded_sm()
                            .bg(theme.accent_soft)
                            .text_size(px(10.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .child("AI"),
                    );
                }
                chip = chip.child(Self::icon_action_button(
                    SharedString::from(format!("split-close-tab-{pane_id}-{tab_id}")),
                    "close",
                    SharedString::from(shell_fmt("Close {0}", &[label.as_str()])),
                    theme,
                    cx,
                    ShellAction::CloseTab {
                        tab_id: tab_id.clone(),
                    },
                    20.0,
                ));
                chip = accessibility::with_tooltip(chip, accessible, theme);
                strip = strip.child(chip);
            }

            // Per-leaf "+": focus this leaf first (Host focus_split_pane), then
            // open a New Tab in it (Host assigns the new tab to the focused
            // pane). Mirrors the Slint leaf `new-session` handler.
            let new_tab_label: SharedString = SharedString::from(shell_tr("New tab"));
            let new_tab_focused = matches!(
                &chrome_focus,
                Some(accessibility::ChromeStop::SplitNewTab { pane_id: focused_pane })
                    if *focused_pane == pane_id
            );
            let new_tab_button = div()
                .id(SharedString::from(format!("split-new-tab-{pane_id}")))
                .role(Role::Button)
                .aria_label(new_tab_label.clone())
                .size(px(24.0))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .rounded_sm()
                .border_1()
                .border_color(if new_tab_focused {
                    theme.focus_ring
                } else {
                    rgba(0x00000000)
                })
                .when(new_tab_focused, |el| el.bg(theme.selection_bg))
                .cursor_pointer()
                .text_color(theme.text_secondary)
                .hover(|style| style.bg(theme.hover_bg).text_color(theme.text_primary))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _ev, window, cx| {
                        cx.stop_propagation();
                        if !leaf_focused {
                            this.split_focus_pane(pane_id, window, cx);
                        }
                        this.dispatch(ShellAction::NewTab, window, cx);
                    }),
                )
                .child(icons::icon("plus", 14.0, theme.text_secondary));
            strip = strip.child(accessibility::with_tooltip(
                new_tab_button,
                new_tab_label,
                theme,
            ));

            // Per-leaf close-pane button: Host `close_split_pane([pane_id])`,
            // only while the Host reports another pane can be closed.
            if split.can_close_pane && split.is_split() {
                strip = strip.child(Self::icon_action_button(
                    SharedString::from(format!("split-close-pane-{pane_id}")),
                    "close",
                    SharedString::from(shell_tr("Close pane")),
                    theme,
                    cx,
                    ShellAction::HostUiCall {
                        method: "close_split_pane",
                        args: vec![HostArg::Int(i64::from(pane_id))],
                    },
                    24.0,
                ));
            }
            leaf_el = leaf_el.child(strip);

            // ---- per-leaf Sync Input banner (Stage F) ---------------------
            // Each split leaf shows its own real sync role/state: the focused
            // member leaf keeps the full banner (Pause / End all / On-Off
            // controls); other member / eligible leaves get a compact strip
            // ("In the sync group" / "Not in the sync group" / "Paused"). The
            // strip height is reserved in the paint probe's content rects so the
            // terminal viewport and scrollbar line up with the drawn content.
            let leaf_banner_h = split_leaf_sync_banner_h(&state.sync_input, leaf, leaf_focused);
            if leaf_banner_h > 0.0 {
                if leaf_focused && sync_input::banner_visible(&state.sync_input) {
                    if let Some(banner) = sync_input::banner(theme, &state.sync_input, cx) {
                        leaf_el = leaf_el.child(banner);
                    }
                } else {
                    let member = if leaf_focused {
                        state.sync_input.terminal_visible_enabled
                    } else {
                        leaf.sync_member
                    };
                    let eligible = if leaf_focused {
                        state.sync_input.terminal_all_enabled || member
                    } else {
                        leaf.sync_eligible
                    };
                    if let Some(banner) = sync_input::leaf_banner(
                        theme,
                        &state.sync_input,
                        member,
                        eligible,
                        pane_id,
                        cx,
                    ) {
                        leaf_el = leaf_el.child(banner);
                    }
                }
            }

            // ---- per-leaf content ----------------------------------------
            let mut content = div()
                .id(SharedString::from(format!("split-content-{pane_id}")))
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .w_full()
                .overflow_hidden()
                .bg(theme.terminal_bg);

            // The Quick Connect layer covers the focused leaf whenever the
            // Host reports it visible (a reused local-shell/disconnected tab
            // can still be `mode_text == "terminal"`). With the layer hidden,
            // `new` leaves render their running local-shell terminal like a
            // terminal tab; non-focused leaves never show the layer.
            let focused_overlay = leaf_focused && state.quick_connect.visible;
            let shows_terminal = !focused_overlay && (leaf.is_terminal() || leaf.is_new_tab());
            if focused_overlay {
                content = content.child(Self::quick_connect_overlay(theme, state, &qc_preedit, cx));
            } else if shows_terminal {
                // Stage F (Q7): focused leaf → primary snapshot; every other
                // terminal leaf → its own frame keyed by Host pane id. The old
                // secondary frame is only a fallback for the first non-focused
                // leaf until its per-leaf frame arrives (Slint-compatible);
                // the 3rd+ leaf never borrows it.
                let secondary_pane = split.secondary_leaf().map(|leaf| leaf.pane_id);
                let empty_slot = TerminalSlot::Empty;
                let slot = split_leaf_terminal_slot(
                    pane_id,
                    leaf_focused,
                    &self.terminal,
                    &self.terminal_leaves,
                    &self.terminal_secondary,
                    &empty_slot,
                    secondary_pane,
                );
                let image = match slot {
                    TerminalSlot::Image {
                        image,
                        logical_width,
                        logical_height,
                        background,
                        ..
                    } if *logical_width > 0.0 && *logical_height > 0.0 => {
                        Some((image.clone(), *logical_width, *logical_height, *background))
                    }
                    _ => None,
                };
                if let Some((image, logical_width, logical_height, background)) = image {
                    // Host surface background fills the pane behind and around
                    // the top-left-anchored bitmap (same rule as single pane).
                    content = content.bg(background.unwrap_or(theme.terminal_bg));
                    if leaf_focused {
                        // Terminal pointer selection + terminal context menu
                        // only on the focused leaf's real frame; the same
                        // handlers/routing as the single-pane workspace. Input
                        // continues to go to the Host's active (focused) pane.
                        content = content
                            .cursor_text()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(Self::on_terminal_pointer_down),
                            )
                            .on_mouse_down(
                                MouseButton::Middle,
                                cx.listener(Self::on_terminal_middle_down),
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(Self::on_terminal_right_down),
                            );
                    }
                    content = content.child(
                        img(image)
                            .absolute()
                            .left(px(0.0))
                            .top(px(0.0))
                            .w(px(logical_width))
                            .h(px(logical_height))
                            .object_fit(ObjectFit::Fill),
                    );
                } else {
                    let detail = if leaf_focused {
                        "The Host has not sent a terminal snapshot for this tab yet."
                    } else {
                        "The Host has not sent a terminal snapshot for this pane yet."
                    };
                    content = content.child(Self::workspace_notice(
                        theme,
                        "Waiting for terminal",
                        detail,
                        None,
                        cx,
                    ));
                }
            } else if leaf.is_sftp() {
                // Stage F / Q9: inline real SFTP tool for this leaf, rendered
                // from its own Host per-leaf `sftp` projection. Clicks first
                // focus this pane so the existing focused-tab `sftp_*` Host
                // calls operate on this leaf's tab; missing/unconnected state
                // stays an honest notice.
                let leaf_width = current_split_area
                    .map(|area| {
                        split_workspace::leaf_content_area_with_banner(
                            leaf,
                            area,
                            split_workspace::SPLIT_TABBAR_H,
                            leaf_banner_h,
                        )
                        .w
                    })
                    .unwrap_or(0.0);
                content = content.bg(theme.surface_bg).child(self.sftp_leaf_body(
                    theme,
                    pane_id,
                    leaf_focused,
                    &leaf.sftp,
                    leaf_width,
                    cx,
                ));
            } else {
                // Empty leaf (no active tab) or an unknown mode: never show a
                // stale frame, only an honest notice.
                let (title, detail) = if leaf.empty || leaf.tab_id.is_empty() {
                    (
                        "Activate a tab for this pane",
                        "Use the + button in this pane's tab strip to open a tab.",
                    )
                } else {
                    (
                        "Waiting for terminal",
                        "The Host has not sent a terminal snapshot for this tab yet.",
                    )
                };
                content = content.child(Self::workspace_notice(theme, title, detail, None, cx));
            }
            // Per-leaf overlay scrollbar (Stage F): every terminal leaf draws
            // its own track/thumb from its Host-projected scroll geometry
            // (`leaf.scroll_offset/scrollback_lines/viewport_rows`), relative to
            // its content viewport. The pane whose scrollbar is being dragged is
            // highlighted in accent. Non-terminal / scrollback-less leaves draw
            // nothing (`leaf_scrollbar_geometry` returns `None`).
            if let Some(area) = current_split_area {
                if let Some((bar, _origin)) = self.split_leaf_scrollbar(leaf, area) {
                    let pane = leaf.pane_id;
                    let active_drag =
                        self.split_scrollbar_pane == Some(pane) && self.scrollbar.is_pressed();
                    content = content
                        .child(
                            div()
                                .id(SharedString::from(format!("split-scrollbar-track-{pane}")))
                                .absolute()
                                .left(px(bar.track_x))
                                .top(px(bar.track_y))
                                .w(px(TRACK_WIDTH))
                                .h(px(bar.track_height))
                                .rounded_full()
                                .bg(theme.text_muted)
                                .opacity(0.18),
                        )
                        .child(
                            div()
                                .id(SharedString::from(format!("split-scrollbar-thumb-{pane}")))
                                .absolute()
                                .left(px(bar.track_x))
                                .top(px(bar.thumb_top))
                                .w(px(TRACK_WIDTH))
                                .h(px(bar.thumb_height))
                                .rounded_full()
                                .bg(if active_drag {
                                    theme.accent
                                } else {
                                    theme.text_muted
                                })
                                .opacity(if active_drag { 0.95 } else { 0.75 }),
                        );
                }
            }
            leaf_el = leaf_el.child(content);
            root = root.child(leaf_el);
        }

        // Host splitter handles: normalized rects, draggable along their axis.
        // Rendered after the leaves so they sit on top; mouse-down stops
        // propagation so the leaf underneath does not also change focus. The
        // capture-phase move/up listeners installed by the paint probe commit
        // the ratio through `SetSplitRatio`.
        for handle in &split.splitters {
            let handle_for_drag = handle.clone();
            let rect = handle.normalized_rect();
            let dragging = self
                .split_drag
                .as_ref()
                .is_some_and(|drag| drag.split_id == handle.split_id);
            let mut handle_el = div()
                .id(SharedString::from(format!(
                    "split-handle-{}",
                    handle.split_id
                )))
                .role(Role::Button)
                .aria_label(SharedString::from(if handle.vertical {
                    "Resize left and right panes"
                } else {
                    "Resize top and bottom panes"
                }))
                .absolute()
                .left(relative(rect.x))
                .top(relative(rect.y))
                .cursor(if handle.vertical {
                    CursorStyle::ResizeColumn
                } else {
                    CursorStyle::ResizeRow
                })
                .bg(if dragging { theme.accent } else { theme.border })
                .hover(|style| style.bg(theme.accent))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.begin_split_drag(handle_for_drag.clone(), ev, window, cx);
                    }),
                );
            if handle.vertical {
                handle_el = handle_el
                    .w(px(split_workspace::SPLIT_HANDLE_MIN_HIT))
                    .h(relative(rect.h.max(0.0)));
            } else {
                handle_el = handle_el
                    .w(relative(rect.w.max(0.0)))
                    .h(px(split_workspace::SPLIT_HANDLE_MIN_HIT));
            }
            let tip: SharedString = if handle.vertical {
                SharedString::from("Drag to resize the left and right panes")
            } else {
                SharedString::from("Drag to resize the top and bottom panes")
            };
            root = root.child(accessibility::with_tooltip(handle_el, tip, theme));
        }

        // Local splitter ghost (Stage F): while dragging, a thin accent line
        // follows the pointer at the ghost ratio; the leaves stay where the
        // Host laid them out. `set_split_ratio` is sent once on release; Esc
        // drops the ghost without any Host call.
        if let Some(drag) = self.split_drag.as_ref() {
            if let Some(permille) = drag.last_permille {
                let ratio = split_workspace::permille_to_ratio(permille);
                let (ghost_x, ghost_y, ghost_w, ghost_h) = if drag.vertical {
                    (
                        (drag.parent_x + drag.parent_w * ratio - 0.0015).max(0.0),
                        drag.parent_y.max(0.0),
                        0.003,
                        drag.parent_h.max(0.0),
                    )
                } else {
                    (
                        drag.parent_x.max(0.0),
                        (drag.parent_y + drag.parent_h * ratio - 0.0015).max(0.0),
                        drag.parent_w.max(0.0),
                        0.003,
                    )
                };
                root = root.child(
                    div()
                        .id("split-drag-ghost")
                        .absolute()
                        .left(relative(ghost_x))
                        .top(relative(ghost_y))
                        .w(relative(ghost_w))
                        .h(relative(ghost_h))
                        .bg(theme.accent)
                        .rounded_sm(),
                );
            }
        }

        // MCP AI-control indicator for the split workspace: the same static
        // paint-only overlay as the single pane (pointer/keyboard/IME
        // transparent), covering the whole split area so every leaf shows AI
        // is controlling. Hidden while the focused leaf's Quick Connect
        // overlay owns the workspace.
        if state.mcp_controlling && !state.quick_connect.visible {
            root = root.child(mcp_control::controlling_indicator(
                theme,
                &state.mcp_controlling_agent_name,
                &state.mcp_controlling_agent_icon,
                true,
            ));
        }

        root
    }

    /// Focus another split leaf through the Host: `focus_split_pane([pane_id])`.
    /// Also returns shell keyboard focus to the window and clears any D40 dock
    /// keyboard ownership. The Host moves active-tab/session/PTY input to the
    /// focused pane; the next projection re-renders focus and swaps the
    /// primary/secondary frames via the snapshot pump.
    pub(crate) fn split_focus_pane(
        &mut self,
        pane_id: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dock_focus = None;
        self.focus_terminal(window, cx);
        self.dispatch(
            ShellAction::HostUiCall {
                method: "focus_split_pane",
                args: vec![HostArg::Int(i64::from(pane_id))],
            },
            window,
            cx,
        );
    }

    /// Begin a splitter drag on mouse down over a Host split handle. The
    /// handle's parent geometry is copied from the projection; pointer moves
    /// are handled by the capture-phase listeners installed in
    /// [`Self::split_workspace_view`]. The drag is a **local ghost preview**:
    /// nothing is sent to the Host until the button is released (Esc cancels
    /// without any Host call).
    fn begin_split_drag(
        &mut self,
        handle: SplitHandle,
        _ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.popup = None;
        self.split_drag = Some(SplitDragState::from_handle(&handle));
        self.hovered_link = None;
        self.ime.set_accepts_text(false);
        self.focus_terminal(window, cx);
        cx.notify();
    }

    /// Cancel an in-flight splitter drag locally: drop the ghost preview with
    /// no Host call, so the Host layout stays exactly where it was. Invoked by
    /// Esc (and by state replacement when the split disappears).
    fn cancel_split_drag(&mut self, cx: &mut Context<Self>) {
        if self.split_drag.take().is_some() {
            cx.notify();
        }
    }

    /// Capture-phase pointer move while dragging a splitter: convert the
    /// window-space pointer position into a local **ghost** ratio (Slint
    /// formula along the handle axis, clamped 0.2..=0.8). Nothing is sent to
    /// the Host while dragging; [`Self::split_workspace_view`] paints the ghost
    /// line at this ratio. The Host remains the owner of the layout and only
    /// receives the final `set_split_ratio` on release.
    fn on_split_drag_move(
        &mut self,
        ev: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A split-leaf scrollbar drag owns moves while pressed: pointer y is
        // made relative to that leaf's content viewport and mapped through the
        // pinned press-time geometry, then sent for that pane only.
        if self.scrollbar.is_pressed() {
            cx.stop_propagation();
            if let (Some(pane_id), Some(origin)) =
                (self.split_scrollbar_pane, self.split_scrollbar_origin)
            {
                let local_y = ev.position.y.as_f32() - origin.1;
                if let Some(line) = self.scrollbar.mouse_move(local_y) {
                    self.emit_pane_scrollbar_line(pane_id, line);
                }
            }
            return;
        }
        let Some(drag) = self.split_drag.clone() else {
            // No splitter drag: the same capture listener drives link hover
            // feedback for the focused split leaf (hand cursor over links).
            self.update_link_hover((ev.position.x.as_f32(), ev.position.y.as_f32()), window, cx);
            return;
        };
        let Some(area) = *self.split_area.borrow() else {
            return;
        };
        let Some(permille) = drag.permille_at(ev.position.x.as_f32(), ev.position.y.as_f32(), area)
        else {
            return;
        };
        if drag.last_permille == Some(permille) {
            return;
        }
        if let Some(state) = self.split_drag.as_mut() {
            state.last_permille = Some(permille);
        }
        // Local ghost only: the Host is told once, on release.
        cx.notify();
    }

    /// Capture-phase mouse up: commit the final ghost ratio to the Host with a
    /// single `set_split_ratio` call, then drop the drag state. A drag cancelled
    /// with Esc has already been dropped, so its release commits nothing.
    fn on_split_drag_end(
        &mut self,
        ev: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Finish a split-leaf scrollbar drag: consume the release so it never
        // reaches a leaf handler; no split ratio is committed.
        if self.scrollbar.is_pressed() {
            cx.stop_propagation();
            self.scrollbar.mouse_up();
            self.scrollbar_emitted_line = None;
            self.split_scrollbar_pane = None;
            self.split_scrollbar_origin = None;
            cx.notify();
            return;
        }
        let Some(drag) = self.split_drag.clone() else {
            return;
        };
        // Copy the area first: the `RefCell` borrow must end before `dispatch`
        // (which may update the view through the entity update lease).
        let area = *self.split_area.borrow();
        let permille = drag.last_permille.or_else(|| {
            area.and_then(|area| {
                drag.permille_at(ev.position.x.as_f32(), ev.position.y.as_f32(), area)
            })
        });
        self.split_drag = None;
        if let Some(permille) = permille {
            self.dispatch(
                ShellAction::SetSplitRatio {
                    split_id: drag.split_id,
                    ratio_permille: permille,
                },
                window,
                cx,
            );
        }
        cx.notify();
    }

    // ---- Dock-edge resizing (left/right width, bottom height) -------------
    //
    // The old Slint `tool_dock.slint` exposed resize strips on the three dock
    // edges; the GPUI shell had dropped them, so the docks were stuck at the
    // Host-reported size. These handlers restore that gesture with the same
    // Host contract: preview while dragging (`panel_width_preview`), commit on
    // release (`panel_width_commit`), and restore on Esc. The splitter drag
    // (`split_drag`) and this drag (`dock_resize`) are mutually exclusive
    // local states and each capture listener returns immediately unless its
    // own state is active.

    /// 5 px drag strip on one dock edge. The left dock's strip sits on its right
    /// edge, the right dock's on its left edge and the bottom dock's on its top
    /// edge (all as `flex_none` siblings in the body layout). A thin centred
    /// accent line is faded by `HandleFadeState`: transparent at rest (hitbox
    /// stays hoverable), a short pure-opacity fade in on hover / drag start and
    /// fade out on leave / drag end. No travel.
    fn dock_resize_handle(
        &mut self,
        theme: &Theme,
        side: DockResizeSide,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = ResizeHandleKey::from(side);
        let id = match side {
            DockResizeSide::Left => "dock-resize-left",
            DockResizeSide::Right => "dock-resize-right",
            DockResizeSide::Bottom => "dock-resize-bottom",
        };
        let tip: SharedString = match side {
            DockResizeSide::Bottom => {
                SharedString::from(shell_tr("Drag to resize the bottom dock"))
            }
            DockResizeSide::Left | DockResizeSide::Right => {
                SharedString::from(shell_tr("Drag to resize the dock"))
            }
        };
        let dragging = self.dock_resize.is_some_and(|drag| drag.side == side);
        let line_color = theme.accent.opacity(if dragging { 0.8 } else { 0.45 });
        let line = if side == DockResizeSide::Bottom {
            div()
                .w_full()
                .h(px(RESIZE_HANDLE_LINE_THICKNESS))
                .rounded_full()
                .bg(line_color)
        } else {
            div()
                .w(px(RESIZE_HANDLE_LINE_THICKNESS))
                .h_full()
                .rounded_full()
                .bg(line_color)
        };
        let handle = div()
            .id(id)
            .role(Role::Button)
            .aria_label(tip.clone())
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .cursor(if side == DockResizeSide::Bottom {
                CursorStyle::ResizeRow
            } else {
                CursorStyle::ResizeColumn
            })
            .child(line)
            .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                if this.handle_fade.hovered(key, *hovered) {
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.begin_dock_resize(side, ev, window, cx);
                }),
            );
        let handle = match side {
            DockResizeSide::Bottom => handle.w_full().h(px(DOCK_HANDLE_THICKNESS)),
            DockResizeSide::Left | DockResizeSide::Right => {
                handle.w(px(DOCK_HANDLE_THICKNESS)).h_full()
            }
        };
        let handle = accessibility::with_tooltip(handle, tip, theme);
        Self::resize_handle_with_fade(
            handle,
            key,
            &self.handle_fade,
            self.state.settings.reduce_motion,
        )
    }

    /// Invisible capture-phase pointer probe for dock-edge resizing (same
    /// pattern as `panel_drag_probe`): paints nothing, owns no hitbox, and only
    /// listens while the window delivers mouse moves / releases.
    pub(crate) fn dock_resize_probe(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let entity_for_move = entity.clone();
        let entity_for_up = entity;
        gpui::canvas(
            |_bounds, _window, _cx| {},
            move |_bounds, _size, window, _cx| {
                let entity = entity_for_move.clone();
                window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    entity.update(cx, |this, cx| this.on_dock_resize_move(ev, window, cx));
                });
                let entity = entity_for_up.clone();
                window.on_mouse_event(move |ev: &MouseUpEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    entity.update(cx, |this, cx| this.on_dock_resize_end(ev, window, cx));
                });
            },
        )
        .absolute()
        .inset_0()
    }

    /// Mouse-down on a dock edge strip: remember the side, the pointer
    /// coordinate on its drag axis and the dock's current (Host-projected)
    /// size. Nothing is sent until the pointer moves.
    fn begin_dock_resize(
        &mut self,
        side: DockResizeSide,
        ev: &MouseDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let start_size = {
            let state = self.state();
            // Same effective sizes the render uses for the dock columns.
            match side {
                DockResizeSide::Left => state.left_dock_width.max(160.0),
                DockResizeSide::Right => state.right_dock_width.max(180.0),
                DockResizeSide::Bottom => state.bottom_dock_height.max(120.0),
            }
        };
        self.popup = None;
        self.dock_resize = Some(super::dock_resize::DockResizeDrag::new(
            side,
            (ev.position.x.as_f32(), ev.position.y.as_f32()),
            start_size,
        ));
        self.handle_fade.press(ResizeHandleKey::from(side));
        cx.notify();
    }

    /// Capture-phase pointer move while dragging a dock edge: ask the Host to
    /// preview the new size (in-memory only, not persisted). Identical rounded
    /// sizes are not re-sent.
    fn on_dock_resize_move(
        &mut self,
        ev: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut drag) = self.dock_resize else {
            return;
        };
        let Some(size) = drag.preview_size((ev.position.x.as_f32(), ev.position.y.as_f32())) else {
            return;
        };
        self.dock_resize = Some(drag);
        cx.stop_propagation();
        self.dispatch(
            ShellAction::HostUiCall {
                method: "panel_width_preview",
                args: vec![
                    HostArg::Str(drag.side.as_str().to_owned()),
                    HostArg::Int(i64::from(size)),
                ],
            },
            window,
            cx,
        );
        cx.notify();
    }

    /// Capture-phase release: persist the previewed dock layout on the Host
    /// and end the gesture.
    fn on_dock_resize_end(
        &mut self,
        _ev: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.dock_resize.take() else {
            return;
        };
        cx.stop_propagation();
        self.handle_fade.release(ResizeHandleKey::from(drag.side));
        self.dispatch(
            ShellAction::HostUiCall {
                method: "panel_width_commit",
                args: Vec::new(),
            },
            window,
            cx,
        );
        cx.notify();
    }

    /// Esc during a dock-edge drag: preview the size the drag started from,
    /// then commit, so the persisted layout matches what the user sees and the
    /// dock snaps back.
    fn cancel_dock_resize(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.dock_resize.take() else {
            return;
        };
        cx.stop_propagation();
        self.handle_fade.release(ResizeHandleKey::from(drag.side));
        let original = i64::from(drag.start_size.round() as i32);
        self.dispatch(
            ShellAction::HostUiCall {
                method: "panel_width_preview",
                args: vec![
                    HostArg::Str(drag.side.as_str().to_owned()),
                    HostArg::Int(original),
                ],
            },
            window,
            cx,
        );
        self.dispatch(
            ShellAction::HostUiCall {
                method: "panel_width_commit",
                args: Vec::new(),
            },
            window,
            cx,
        );
        cx.notify();
    }

    // ---- Dock-internal paired-split dividers -------------------------------
    //
    // LeftTop/LeftBottom share the left column by `left_split_ratio`,
    // RightTop/RightBottom share the right column by `right_split_ratio`, and
    // BottomLeft/BottomRight share the bottom row by `bottom_split_ratio`. The
    // divider is a 5 px accent strip between the two panes (only mounted when
    // both panes of that side are visible) whose opacity fades in/out with the
    // shared handle fade state. Dragging sends the existing Host
    // `panel_split_preview([side, 0, pointer])` on every changed integer pixel;
    // the Host projection updates the ratio live, release sends
    // `panel_split_commit`, and Esc previews the original ratio back and
    // commits. Mutually exclusive with `dock_resize`, `panel_drag`,
    // `split_drag` and the SFTP/scrollbar pointer gestures because the capture
    // probe stops propagation whenever `split_resize` is active.

    /// Wrap a handle element in its opacity fade: a one-shot opacity-only GPUI
    /// animation keyed by `(handle, serial, fade_in/out)`, or a static opacity
    /// for the resting hidden/visible phases (and for reduce-motion). The
    /// element is never unmounted, so its hitbox stays hoverable at opacity 0.
    fn resize_handle_with_fade(
        handle: Stateful<Div>,
        key: ResizeHandleKey,
        fade: &super::dock_resize::HandleFadeState,
        reduce_motion: bool,
    ) -> AnyElement {
        let plan = fade.plan(key, reduce_motion);
        let Some((serial, fade_in)) = plan.animation else {
            return handle.opacity(plan.opacity).into_any_element();
        };
        let animation = gpui::Animation::new(std::time::Duration::from_millis(HANDLE_FADE_MS))
            .with_easing(gpui::ease_out_quint());
        let id = gpui::ElementId::Name(SharedString::from(format!(
            "resize-handle-fade-{}-{}-{}",
            key.label(),
            serial,
            if fade_in { "in" } else { "out" }
        )));
        handle
            .with_animation(id, animation, move |el, delta| {
                let opacity = if fade_in {
                    delta.clamp(0.0, 1.0)
                } else {
                    (1.0 - delta).clamp(0.0, 1.0)
                };
                el.opacity(opacity)
            })
            .into_any_element()
    }

    /// Divider between the two visible panes of one dock side. Horizontal for
    /// the left/right columns (drag = ResizeRow), vertical for the bottom row
    /// (drag = ResizeColumn). The full band ([`SPLIT_HANDLE_THICKNESS`]) is a
    /// transparent hit target; only a thin centred accent line is painted and
    /// faded by hover/press state.
    fn split_resize_handle(
        &mut self,
        theme: &Theme,
        side: SplitResizeSide,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = ResizeHandleKey::from(side);
        let id = match side {
            SplitResizeSide::Left => "split-resize-left",
            SplitResizeSide::Right => "split-resize-right",
            SplitResizeSide::Bottom => "split-resize-bottom",
        };
        let tip: SharedString = match side {
            SplitResizeSide::Left | SplitResizeSide::Right => {
                SharedString::from(shell_tr("Drag to resize the top and bottom panes"))
            }
            SplitResizeSide::Bottom => {
                SharedString::from(shell_tr("Drag to resize the left and right panes"))
            }
        };
        let dragging = self.split_resize.is_some_and(|drag| drag.side == side);
        let line_color = theme.accent.opacity(if dragging { 0.8 } else { 0.48 });
        let line = if side.is_horizontal() {
            div()
                .w_full()
                .h(px(RESIZE_HANDLE_LINE_THICKNESS))
                .rounded_full()
                .bg(line_color)
        } else {
            div()
                .w(px(RESIZE_HANDLE_LINE_THICKNESS))
                .h_full()
                .rounded_full()
                .bg(line_color)
        };
        let handle = div()
            .id(id)
            .role(Role::Button)
            .aria_label(tip.clone())
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .cursor(if side.is_horizontal() {
                CursorStyle::ResizeRow
            } else {
                CursorStyle::ResizeColumn
            })
            .child(line)
            .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                if this.handle_fade.hovered(key, *hovered) {
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    this.begin_split_resize(side, ev, window, cx);
                }),
            );
        let handle = if side.is_horizontal() {
            handle.w_full().h(px(SPLIT_HANDLE_THICKNESS))
        } else {
            handle.w(px(SPLIT_HANDLE_THICKNESS)).h_full()
        };
        let handle = accessibility::with_tooltip(handle, tip, theme);
        Self::resize_handle_with_fade(
            handle,
            key,
            &self.handle_fade,
            self.state.settings.reduce_motion,
        )
    }

    /// Flex-grow wrapper that gives one pane of a paired region its split
    /// share. `horizontal` is true for a row of side-by-side bottom panes;
    /// false for a column of stacked side panes.
    fn split_pane_box(
        &mut self,
        theme: &Theme,
        id: &'static str,
        panel: DockPanel,
        grow: f32,
        horizontal: bool,
        viewport_width: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let panel_el = self.dock_panel(theme, panel, viewport_width, cx);
        let wrapper = div()
            .id(id)
            .flex()
            .flex_basis(px(0.0))
            .flex_grow(grow.max(0.0))
            .min_h_0()
            .min_w_0()
            .overflow_hidden();
        if horizontal {
            wrapper.flex_row().child(panel_el)
        } else {
            wrapper.flex_col().child(panel_el)
        }
    }

    /// Invisible capture-phase pointer probe for dock-internal split dividers
    /// (same pattern as `dock_resize_probe`): no paint, no hitbox; only
    /// listens for moves/releases anywhere in the window.
    pub(crate) fn split_resize_probe(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let entity_for_move = entity.clone();
        let entity_for_up = entity;
        gpui::canvas(
            |_bounds, _window, _cx| {},
            move |_bounds, _size, window, _cx| {
                let entity = entity_for_move.clone();
                window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    entity.update(cx, |this, cx| this.on_split_resize_move(ev, window, cx));
                });
                let entity = entity_for_up.clone();
                window.on_mouse_event(move |ev: &MouseUpEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    entity.update(cx, |this, cx| this.on_split_resize_end(ev, window, cx));
                });
            },
        )
        .absolute()
        .inset_0()
    }

    /// Mouse-down on a split divider: snapshot the rendered local geometry and
    /// the Host effective side widths, remember the current ratio, and mark the
    /// handle pressed (it stays visible while dragged). The Host pointer is
    /// derived from the local pointer against the Host's fixed default content
    /// area, so GPUI never needs to report its own body size. No ratio is sent
    /// until the pointer moves.
    fn begin_split_resize(
        &mut self,
        side: SplitResizeSide,
        _ev: &MouseDownEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((body_width, body_height)) = *self.panel_area_size.borrow() else {
            return;
        };
        if !(body_width.is_finite()
            && body_height.is_finite()
            && body_width > 0.0
            && body_height > 0.0)
        {
            return;
        }
        if self.panel_area_origin.borrow().is_none() {
            return;
        }
        let (geometry, start_ratio) = {
            let state = &self.state;
            let layout = state.layout();
            let left_visible = !layout.left_panels().is_empty();
            let right_visible = !layout.right_panels().is_empty();
            let geometry = SplitResizeGeometry {
                body_width,
                body_height,
                left_width: state.left_dock_width.max(160.0),
                right_width: state.right_dock_width.max(180.0),
                left_visible,
                right_visible,
                host_left_effective_width: state.left_effective_width,
                host_right_effective_width: state.right_effective_width,
            };
            let ratio = match side {
                SplitResizeSide::Left => state.left_split_ratio,
                SplitResizeSide::Right => state.right_split_ratio,
                SplitResizeSide::Bottom => state.bottom_split_ratio,
            };
            (geometry, ratio)
        };
        self.popup = None;
        self.split_resize = Some(SplitResizeDrag::new(side, start_ratio, geometry));
        self.handle_fade.press(ResizeHandleKey::from(side));
        cx.notify();
    }

    /// Capture-phase pointer move while dragging a split divider. Converts the
    /// window pointer into body-relative coordinates, then sends the Host the
    /// integer content-area pointer (`panel_split_preview`) that yields the
    /// pointer-following ratio. Dedupes identical integer pointers.
    fn on_split_resize_move(
        &mut self,
        ev: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut drag) = self.split_resize else {
            return;
        };
        // Lost the button (release outside the window / focus loss): restore
        // the start ratio and end the gesture instead of following hover.
        if ev.pressed_button != Some(MouseButton::Left) {
            self.cancel_split_resize(window, cx);
            return;
        }
        let Some((origin_x, origin_y)) = *self.panel_area_origin.borrow() else {
            return;
        };
        let rel_x = ev.position.x.as_f32() - origin_x;
        let rel_y = ev.position.y.as_f32() - origin_y;
        let Some(pointer) = drag.preview_pointer(rel_x, rel_y) else {
            return;
        };
        self.split_resize = Some(drag);
        cx.stop_propagation();
        self.dispatch(
            ShellAction::HostUiCall {
                method: "panel_split_preview",
                args: vec![
                    HostArg::Str(drag.side.as_str().to_owned()),
                    HostArg::Int(0),
                    HostArg::Int(i64::from(pointer)),
                ],
            },
            window,
            cx,
        );
        cx.notify();
    }

    /// Capture-phase release: persist the last previewed ratio on the Host
    /// (`panel_split_commit`) and end the gesture. Releasing outside the 5 px
    /// line is fine: the drag was captured, so the release still lands here.
    fn on_split_resize_end(
        &mut self,
        ev: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if ev.button != MouseButton::Left {
            return;
        }
        let Some(drag) = self.split_resize.take() else {
            return;
        };
        cx.stop_propagation();
        self.handle_fade.release(ResizeHandleKey::from(drag.side));
        self.dispatch(
            ShellAction::HostUiCall {
                method: "panel_split_commit",
                args: Vec::new(),
            },
            window,
            cx,
        );
        cx.notify();
    }

    /// Esc (or lost-button) cancel for a split drag: preview the drag-start
    /// ratio back through the Host, commit so the persisted layout matches,
    /// and end the gesture.
    fn cancel_split_resize(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.split_resize.take() else {
            return;
        };
        cx.stop_propagation();
        self.handle_fade.release(ResizeHandleKey::from(drag.side));
        self.dispatch(
            ShellAction::HostUiCall {
                method: "panel_split_preview",
                args: vec![
                    HostArg::Str(drag.side.as_str().to_owned()),
                    HostArg::Int(0),
                    HostArg::Int(i64::from(drag.restore_pointer())),
                ],
            },
            window,
            cx,
        );
        self.dispatch(
            ShellAction::HostUiCall {
                method: "panel_split_commit",
                args: Vec::new(),
            },
            window,
            cx,
        );
        cx.notify();
    }

    /// Centered notice on the dark terminal backdrop (waiting / no tabs / QC closed).
    fn workspace_notice(
        theme: &Theme,
        title: &'static str,
        detail: &'static str,
        action: Option<(&'static str, ShellAction)>,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut notice = div()
            .absolute()
            .inset_0()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(10.0))
            .p_4()
            .text_center()
            .child(
                div()
                    .flex_none()
                    .size(px(38.0))
                    .rounded(px(10.0))
                    .border_1()
                    .border_color(rgba(0xffffff24))
                    .bg(rgba(0xffffff0d))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icons::icon("terminal", 18.0, theme.terminal_fg)),
            )
            .child(
                div()
                    .text_size(px(15.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(theme.terminal_fg)
                    .child(shell_tr(title)),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.terminal_muted)
                    .child(shell_tr(detail)),
            );
        if let Some((label, action)) = action {
            notice = notice.child(Self::primary_button(
                "workspace-notice-action",
                label,
                theme,
                cx,
                action,
            ));
        }
        notice
    }

    /// Quick Connect layer: a protocol-tabbed form over the still-running
    /// terminal. Everything shown is Host projection data (`protocol`,
    /// `fields`, `error`, `rows`, legacy `input`). When `fields` is empty the
    /// old single SSH input is rendered as a compatibility fallback. The layer
    /// only hides on Close / Esc (dismiss_quick_connect); it never closes the
    /// underlying tab.
    fn quick_connect_overlay(
        theme: &Theme,
        state: &ShellState,
        preedit: &super::ime_preedit::ImePreedit,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let quick_connect = &state.quick_connect;
        let legacy = quick_connect.fields.is_empty();
        let focused_text = quick_connect
            .focused_text_field()
            .map(|field| field.id.clone());
        let focus = quick_connect.focus.clone();
        let protocol = quick_connect.protocol_id().to_owned();

        let mut card = div()
            .id("quick-connect")
            .role(Role::Dialog)
            .aria_label(i18n::t("Quick Connect"))
            .flex()
            .flex_col()
            .gap(px(16.0))
            .w(px(600.0))
            .max_w_full()
            .max_h_full()
            .overflow_y_scroll()
            .p(px(dialog_style::DIALOG_PAD))
            .rounded(px(14.0))
            .bg(theme.overlay_bg)
            .border_1()
            .border_color(theme.menu_border)
            .shadow_lg();

        card = card.child(
            div()
                .flex()
                .flex_row()
                .items_start()
                .justify_between()
                .gap_3()
                .w_full()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap_3()
                        .flex_1()
                        .min_w_0()
                        .child(dialog_style::header_badge(
                            "link",
                            dialog_style::DialogBadgeTone::Accent,
                            theme,
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .pt(px(2.0))
                                .text_size(px(22.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(theme.text_primary)
                                .child(i18n::t("Quick Connect")),
                        ),
                )
                .child(Self::icon_action_button(
                    SharedString::from("quick-connect-close"),
                    "close",
                    SharedString::from(shell_tr("Close Quick Connect")),
                    theme,
                    cx,
                    ShellAction::CloseQuickConnect,
                    24.0,
                )),
        );

        if !legacy {
            // Protocol tabs (SSH / Telnet / Serial), selected from the Host.
            let mut protocol_row = div()
                .id("quick-connect-protocols")
                .role(Role::TabList)
                .aria_label(SharedString::from(shell_tr("Protocol")))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(2.0))
                .p(px(3.0))
                .rounded(px(9.0))
                .bg(theme.window_bg)
                .border_1()
                .border_color(theme.border)
                .w_full();
            for id in ["ssh", "telnet", "serial"] {
                let selected = protocol == id;
                let focused = focus
                    .as_ref()
                    .is_some_and(|stop| stop == &QuickConnectFocus::Protocol(id.to_owned()));
                let label = quick_connect_protocol_label(id);
                let tab = div()
                    .id(SharedString::from(format!("quick-connect-protocol-{id}")))
                    .role(Role::Tab)
                    .aria_label(SharedString::from(label.clone()))
                    .aria_selected(selected)
                    .flex_1()
                    .min_w_0()
                    .h(px(32.0))
                    .px(px(8.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_center()
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(if focused {
                        theme.focus_ring
                    } else if selected {
                        theme.border
                    } else {
                        rgba(0x00000000)
                    })
                    .when(selected, |el| {
                        el.bg(theme.surface_bg)
                            .text_color(theme.text_primary)
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                    })
                    .when(!selected, |el| el.text_color(theme.text_secondary))
                    .cursor_pointer()
                    .when(!selected, |el| {
                        el.hover(|style| style.bg(theme.hover_bg).text_color(theme.text_primary))
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener({
                            let id = id.to_owned();
                            move |this, _ev: &MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                this.dispatch(
                                    ShellAction::QuickConnectFocus {
                                        focus: QuickConnectFocus::Protocol(id.clone()),
                                    },
                                    window,
                                    cx,
                                );
                                if this.state.quick_connect.protocol_id() != id.as_str() {
                                    this.dispatch(
                                        ShellAction::QuickConnectProtocol {
                                            protocol: id.clone(),
                                        },
                                        window,
                                        cx,
                                    );
                                }
                            }
                        }),
                    )
                    .child(SharedString::from(label));
                protocol_row = protocol_row.child(tab);
            }
            if protocol == "serial" {
                let focused = focus
                    .as_ref()
                    .is_some_and(|stop| stop == &QuickConnectFocus::RefreshSerialPorts);
                let mut refresh = div()
                    .id("quick-connect-refresh-ports")
                    .role(Role::Button)
                    .aria_label(SharedString::from(shell_tr("Refresh Ports")))
                    .flex_none()
                    .h(px(32.0))
                    .px(px(10.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(if focused {
                        theme.focus_ring
                    } else {
                        rgba(0x00000000)
                    })
                    .cursor_pointer()
                    .hover(|style| style.bg(theme.surface_bg))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _ev: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.dispatch(
                                ShellAction::QuickConnectFocus {
                                    focus: QuickConnectFocus::RefreshSerialPorts,
                                },
                                window,
                                cx,
                            );
                            this.dispatch(ShellAction::RefreshQuickConnectSerialPorts, window, cx);
                        }),
                    )
                    .child(icons::icon("refresh", icons::ICON_SM, theme.text_secondary))
                    .child(
                        div()
                            .whitespace_nowrap()
                            .text_size(px(12.0))
                            .text_color(theme.text_secondary)
                            .child(shell_tr("Refresh Ports")),
                    );
                refresh = accessibility::with_tooltip(
                    refresh,
                    SharedString::from(shell_tr("Refresh Ports")),
                    theme,
                );
                protocol_row = protocol_row.child(div().flex_1()).child(refresh);
            }
            card = card.child(protocol_row);

            // Dynamic fields: text (single-line) / choice (segmented or dropdown).
            let mut form = div()
                .id("quick-connect-form")
                .flex()
                .flex_col()
                .gap_2()
                .w_full();
            for field in &quick_connect.fields {
                let field_id = field.id.clone();
                let field_label = quick_connect_field_label(&field.label);
                let field_stop = QuickConnectFocus::Field(field.id.clone());
                let field_focused = focus.as_ref() == Some(&field_stop);
                let mut row = div()
                    .id(SharedString::from(format!(
                        "quick-connect-field-row-{}",
                        field.id
                    )))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .w_full()
                    .child(
                        div()
                            .flex_none()
                            .w(px(96.0))
                            .text_size(px(13.0))
                            .text_color(theme.text_secondary)
                            .child(SharedString::from(field_label.clone())),
                    );
                if field.is_text() {
                    let value = field.value.clone();
                    let focused_here = focused_text.as_deref() == Some(field.id.as_str());
                    let placeholder = if field.placeholder.is_empty() {
                        field_label.clone()
                    } else {
                        field.placeholder.clone()
                    };
                    let mut input = div()
                        .id(SharedString::from(format!(
                            "quick-connect-field-{}",
                            field.id
                        )))
                        .role(Role::TextInput)
                        .aria_label(SharedString::from(field_label.clone()))
                        .aria_placeholder(SharedString::from(placeholder.clone()))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .min_w_0()
                        .h(px(32.0))
                        .px(px(10.0))
                        .rounded(px(6.0))
                        .bg(theme.input_bg)
                        .border_1()
                        .border_color(if field_focused {
                            theme.focus_ring
                        } else {
                            theme.input_border
                        })
                        .cursor_text();
                    if !value.is_empty() {
                        input = input.aria_value(SharedString::from(value.clone()));
                    }
                    if focused_here && (!value.is_empty() || preedit.is_active()) {
                        input = input.child(super::ime_preedit::line_with_caret_and_preedit(
                            &value,
                            quick_connect.caret,
                            preedit,
                            13.0,
                            theme.text_primary,
                            theme.accent,
                            theme.accent.opacity(0.32),
                        ));
                    } else if value.is_empty() {
                        input = input.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(theme.text_muted)
                                .child(SharedString::from(placeholder)),
                        );
                        if focused_here {
                            input = input
                                .child(div().flex_none().w(px(1.0)).h(px(16.0)).bg(theme.accent));
                        }
                    } else {
                        input = input.child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(theme.text_primary)
                                .child(SharedString::from(value.clone())),
                        );
                    }
                    let focus_id = field.id.clone();
                    input = input.on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _ev: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.dispatch(
                                ShellAction::QuickConnectFocus {
                                    focus: QuickConnectFocus::Field(focus_id.clone()),
                                },
                                window,
                                cx,
                            );
                        }),
                    );
                    let menu_focus_id = field.id.clone();
                    input = input.on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.dispatch(
                                ShellAction::QuickConnectFocus {
                                    focus: QuickConnectFocus::Field(menu_focus_id.clone()),
                                },
                                window,
                                cx,
                            );
                            this.open_text_context_menu(
                                crate::view::text_context_menu::TextMenuTarget::QuickConnectField,
                                ev.position.x.as_f32(),
                                ev.position.y.as_f32(),
                                cx,
                            );
                        }),
                    );
                    if quick_connect_text_has_suggestions(field) {
                        let mut suggestions = div()
                            .id(SharedString::from(format!(
                                "quick-connect-field-{}-suggestions",
                                field.id
                            )))
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .items_center()
                            .gap(px(2.0))
                            .w_full();
                        let mut suggestion_count = 0usize;
                        for option in &field.options {
                            let option_label =
                                quick_connect_option_label(&field.id, &option.id, &option.label);
                            if option_label.trim().is_empty() && option.id.trim().is_empty() {
                                continue;
                            }
                            suggestion_count += 1;
                            let option_id = option.id.clone();
                            let selected = option_id == field.value;
                            let chip_id = SharedString::from(format!(
                                "quick-connect-field-{}-suggestion-{}",
                                field.id, option.id
                            ));
                            let aria = format!("{}: {}", field_label, option_label);
                            let focus_field_id = field.id.clone();
                            let field_id_for_click = field.id.clone();
                            let chip = div()
                                .id(chip_id)
                                .role(Role::Button)
                                .aria_label(SharedString::from(aria))
                                .aria_selected(selected)
                                .flex_none()
                                .h(px(24.0))
                                .px_2()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_md()
                                .border_1()
                                .border_color(if selected {
                                    theme.focus_ring
                                } else {
                                    theme.input_border
                                })
                                .when(selected, |el| {
                                    el.bg(theme.accent_soft).text_color(theme.text_primary)
                                })
                                .when(!selected, |el| el.text_color(theme.text_secondary))
                                .text_size(px(11.5))
                                .cursor_pointer()
                                .hover(|style| {
                                    style.bg(theme.hover_bg).text_color(theme.text_primary)
                                })
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _ev: &MouseDownEvent, window, cx| {
                                        cx.stop_propagation();
                                        this.dispatch(
                                            ShellAction::QuickConnectFocus {
                                                focus: QuickConnectFocus::Field(
                                                    focus_field_id.clone(),
                                                ),
                                            },
                                            window,
                                            cx,
                                        );
                                        if !selected {
                                            this.dispatch(
                                                ShellAction::QuickConnectField {
                                                    field_id: field_id_for_click.clone(),
                                                    value: option_id.clone(),
                                                },
                                                window,
                                                cx,
                                            );
                                        }
                                    }),
                                )
                                .child(SharedString::from(option_label));
                            suggestions = suggestions.child(chip);
                        }
                        let mut control = div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(input);
                        if suggestion_count > 0 {
                            control = control.child(suggestions);
                        }
                        row = row.child(control);
                    } else {
                        row = row.child(input.flex_1());
                    }
                } else if field.is_choice() {
                    let current_label = field
                        .options
                        .iter()
                        .find(|option| option.id == field.value)
                        .map(|option| {
                            quick_connect_option_label(&field.id, &option.id, &option.label)
                        })
                        .unwrap_or_else(|| {
                            if field.id == "port" && field.value.trim().is_empty() {
                                shell_tr("No serial port selected").to_owned()
                            } else {
                                field.value.clone()
                            }
                        });
                    if field.options.len() <= 4 {
                        let mut track = div()
                            .id(SharedString::from(format!(
                                "quick-connect-choice-{}",
                                field.id
                            )))
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .flex_1()
                            .min_w_0()
                            .flex_wrap()
                            .p(px(3.0))
                            .rounded(px(8.0))
                            .bg(theme.window_bg)
                            .border_1()
                            .border_color(if field_focused {
                                theme.focus_ring
                            } else {
                                theme.border
                            });
                        for option in &field.options {
                            let selected = option.id == field.value;
                            let chip_id = SharedString::from(format!(
                                "quick-connect-field-{}-option-{}",
                                field.id, option.id
                            ));
                            let option_label =
                                quick_connect_option_label(&field.id, &option.id, &option.label);
                            let aria = format!("{}: {}", field_label, option_label);
                            let option_id = option.id.clone();
                            let field_id_for_click = field_id.clone();
                            let chip = div()
                                .id(chip_id)
                                .role(Role::RadioButton)
                                .aria_label(SharedString::from(aria))
                                .aria_selected(selected)
                                .flex_none()
                                .h(px(28.0))
                                .px(px(10.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(6.0))
                                .text_size(px(13.0))
                                .border_1()
                                .border_color(if field_focused && selected {
                                    theme.focus_ring
                                } else if selected {
                                    theme.border
                                } else {
                                    rgba(0x00000000)
                                })
                                .text_color(if selected {
                                    theme.text_primary
                                } else {
                                    theme.text_secondary
                                })
                                .when(selected, |el| {
                                    el.bg(theme.surface_bg)
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                })
                                .cursor_pointer()
                                .hover(|style| style.text_color(theme.text_primary))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _ev: &MouseDownEvent, window, cx| {
                                        cx.stop_propagation();
                                        this.dispatch(
                                            ShellAction::QuickConnectFocus {
                                                focus: QuickConnectFocus::Field(
                                                    field_id_for_click.clone(),
                                                ),
                                            },
                                            window,
                                            cx,
                                        );
                                        if !selected {
                                            this.dispatch(
                                                ShellAction::QuickConnectField {
                                                    field_id: field_id_for_click.clone(),
                                                    value: option_id.clone(),
                                                },
                                                window,
                                                cx,
                                            );
                                        }
                                    }),
                                )
                                .child(SharedString::from(option_label));
                            track = track.child(chip);
                        }
                        row = row.child(track);
                    } else {
                        let mut trigger = div()
                            .id(SharedString::from(format!(
                                "quick-connect-field-{}-trigger",
                                field.id
                            )))
                            .role(Role::ComboBox)
                            .aria_label(SharedString::from(field_label.clone()))
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .flex_1()
                            .min_w_0()
                            .h(px(32.0))
                            .px(px(10.0))
                            .rounded(px(6.0))
                            .bg(theme.input_bg)
                            .border_1()
                            .border_color(if field_focused {
                                theme.focus_ring
                            } else {
                                theme.input_border
                            })
                            .cursor_pointer()
                            .hover(|style| style.border_color(theme.focus_ring))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(theme.text_primary)
                                    .child(SharedString::from(current_label)),
                            )
                            .child(icons::icon(
                                "chevron-down",
                                icons::ICON_SM,
                                theme.text_secondary,
                            ));
                        let field_id_for_popup = field_id.clone();
                        trigger = trigger.on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                this.dispatch(
                                    ShellAction::QuickConnectFocus {
                                        focus: QuickConnectFocus::Field(field_id_for_popup.clone()),
                                    },
                                    window,
                                    cx,
                                );
                                this.ime.set_accepts_text(false);
                                this.popup = Some(PopupMenu::QuickConnectChoice {
                                    field_id: field_id_for_popup.clone(),
                                    anchor_x: ev.position.x.as_f32(),
                                    anchor_y: ev.position.y.as_f32() + 18.0,
                                });
                                this.reset_popup_selection();
                                cx.notify();
                            }),
                        );
                        row = row.child(trigger);
                    }
                } else {
                    // Unknown field kind: plain read-only value; never invent a
                    // control for a kind the Host did not project.
                    row = row.child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(theme.text_secondary)
                            .child(SharedString::from(field.value.clone())),
                    );
                }
                form = form.child(row);
            }
            card = card.child(form);
        } else {
            // Legacy single SSH target input (older Host projection without
            // `quick_connect_fields`). Keeps rows + keyboard path working.
            let has_input = !quick_connect.input.is_empty();
            let preedit_active = preedit.is_active();
            let mut field = div()
                .id("quick-connect-input")
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .w_full()
                .min_h(px(34.0))
                .px(px(12.0))
                .py_1()
                .rounded(px(6.0))
                .bg(theme.input_bg)
                .border_1()
                .border_color(theme.accent);
            if has_input && !preedit_active {
                field = field.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(theme.text_primary)
                        .child(SharedString::from(quick_connect.input.clone())),
                );
            } else if preedit_active {
                let caret = super::text_edit::Caret::end_of(&quick_connect.input);
                field = field.child(super::ime_preedit::line_with_caret_and_preedit(
                    &quick_connect.input,
                    caret,
                    preedit,
                    13.0,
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
                        .text_color(theme.text_muted)
                        .child(shell_tr("user@host or saved session")),
                );
            }
            if !preedit_active {
                field = field.child(div().flex_none().w(px(1.0)).h(px(16.0)).bg(theme.accent));
            }
            card = card.child(field);
        }

        if let Some(error) = quick_connect
            .error
            .as_deref()
            .filter(|text| !text.is_empty())
        {
            card = card.child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap_1p5()
                    .w_full()
                    .child(icons::icon("warning", icons::ICON_SM, theme.critical))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(12.0))
                            .text_color(theme.critical)
                            .child(SharedString::from(quick_connect_error_display(error))),
                    ),
            );
        }

        // Action row: primary Connect, Save as Session, then a spacer and a
        // compact Close (dismiss only). Legacy mode keeps the old "Clear"
        // button and bare Submit rewrite; form mode uses submit_quick_connect_form.
        let mut actions = div().flex().flex_row().items_center().gap_2().w_full();
        let mut connect = Self::primary_button(
            "quick-connect-submit",
            "Connect",
            theme,
            cx,
            if legacy {
                ShellAction::QuickConnectSubmit
            } else {
                ShellAction::QuickConnectFormSubmit
            },
        );
        if focus.as_ref() == Some(&QuickConnectFocus::Submit) {
            connect = connect.border_1().border_color(theme.focus_ring);
        }
        actions = actions.child(connect);
        let mut save = Self::secondary_button(
            "quick-connect-save-session",
            "Save as Session",
            theme,
            cx,
            ShellAction::QuickConnectSaveSession,
        );
        if focus.as_ref() == Some(&QuickConnectFocus::SaveAsSession) {
            save = save.border_1().border_color(theme.focus_ring);
        }
        actions = actions.child(save);
        if legacy && !quick_connect.input.is_empty() {
            actions = actions.child(Self::secondary_button(
                "quick-connect-clear",
                "Clear",
                theme,
                cx,
                ShellAction::ClearQuickConnect,
            ));
        }
        actions = actions.child(div().flex_1());
        let mut dismiss = Self::secondary_button(
            "quick-connect-dismiss",
            "Close",
            theme,
            cx,
            ShellAction::CloseQuickConnect,
        );
        if focus.as_ref() == Some(&QuickConnectFocus::Dismiss) {
            dismiss = dismiss.border_1().border_color(theme.focus_ring);
        }
        actions = actions.child(dismiss);
        card = card.child(actions);
        card = card.child(
            div()
                .text_size(px(11.5))
                .text_color(theme.text_muted)
                .child(shell_tr("Tab to move · Enter to connect · Esc to close")),
        );

        // Recent / saved rows belong to the legacy single-input SSH path only.
        // A projected form (including SSH) never shows them, so a row click can
        // never bypass `submit_quick_connect_form`.
        if quick_connect_rows_visible(legacy, &protocol) {
            let mut rows = div()
                .id("quick-connect-rows")
                .flex()
                .flex_col()
                .gap_1()
                .w_full()
                .max_h(px(240.0))
                .overflow_y_scroll();
            if quick_connect.rows.is_empty() {
                let (title, detail) = if quick_connect.history_enabled {
                    ("No recent connections", "Type a target above to connect.")
                } else {
                    (
                        "History is off",
                        "Recent connections are hidden while history is disabled.",
                    )
                };
                rows = rows.child(
                    div()
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap_1()
                        .w_full()
                        .py_3()
                        .text_center()
                        .child(
                            div()
                                .text_color(theme.text_secondary)
                                .child(shell_tr(title)),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.text_muted)
                                .child(shell_tr(detail)),
                        ),
                );
            } else {
                for (index, row) in quick_connect.rows.iter().enumerate() {
                    let target = row.target.clone();
                    let title = row.title.clone();
                    let last_used = row.last_used.clone();
                    let kind_label = match row.kind.as_str() {
                        "" => None,
                        "recent" => Some(shell_tr("Recent").to_owned()),
                        "saved" => Some(shell_tr("Saved").to_owned()),
                        other => Some(other.to_owned()),
                    };
                    let mut row_el = div()
                        .id(SharedString::from(format!("quick-connect-row-{}", index)))
                        .role(Role::Button)
                        .aria_label(SharedString::from(if target.is_empty() {
                            title.clone()
                        } else {
                            shell_fmt("Connect to {0}", &[target.as_str()])
                        }))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .w_full()
                        .px_2()
                        .py_2()
                        .rounded_md()
                        .text_color(theme.text_primary);
                    if !target.is_empty() {
                        let target_for_click = target.clone();
                        row_el = row_el
                            .cursor_pointer()
                            .hover(|style| style.bg(theme.hover_bg))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _ev: &MouseDownEvent, window, cx| {
                                    this.dispatch(
                                        ShellAction::QuickConnectSubmitTarget {
                                            target: target_for_click.clone(),
                                        },
                                        window,
                                        cx,
                                    );
                                }),
                            );
                    }
                    if let Some(kind) = kind_label {
                        row_el = row_el.child(
                            div()
                                .flex_none()
                                .px_1()
                                .rounded_sm()
                                .bg(theme.accent_soft)
                                .text_size(px(10.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(theme.text_primary)
                                .child(SharedString::from(kind)),
                        );
                    }
                    let mut text = div().flex().flex_col().flex_1().min_w_0().gap_1().child(
                        div()
                            .w_full()
                            .min_w_0()
                            .truncate()
                            .child(SharedString::from(if title.is_empty() {
                                target.clone()
                            } else {
                                title
                            })),
                    );
                    if !target.is_empty() {
                        text = text.child(
                            div()
                                .w_full()
                                .min_w_0()
                                .truncate()
                                .text_xs()
                                .text_color(theme.text_muted)
                                .child(SharedString::from(target)),
                        );
                    }
                    row_el = row_el.child(text);
                    if !last_used.is_empty() {
                        row_el = row_el.child(
                            div()
                                .flex_none()
                                .text_xs()
                                .text_color(theme.text_muted)
                                .child(SharedString::from(quick_connect_last_used_display(
                                    &last_used,
                                ))),
                        );
                    }
                    rows = rows.child(row_el);
                }
            }
            card = card.child(rows);
        }

        // Task-88 / motion: same scrim + card fade-in as the old overlay. The
        // overlay unmounts when the Host closes/hides it (state-driven); Esc /
        // Close only call dismiss_quick_connect and never close the tab.
        let reduce_motion = state.settings.reduce_motion;
        let backdrop = motion::fade_in(
            div()
                .id("quick-connect-backdrop")
                .absolute()
                .inset_0()
                .bg(theme.scrim),
            ("quick-connect-backdrop-fade", 1usize),
            reduce_motion,
            motion::OPEN_MS,
        );
        let card = motion::enter(
            card,
            ("quick-connect-card-open", 1usize),
            reduce_motion,
            motion::EnterKind::Dialog,
        );
        div()
            .id("quick-connect-scrim")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_this, _ev, _window, cx| {
                    // Keep clicks on the scrim from bubbling into whatever sits
                    // behind the overlay; dismiss is explicit (× / Close / Esc).
                    cx.stop_propagation();
                }),
            )
            .child(backdrop)
            .child(card)
    }

    /// Host-driven "close tab(s)?" modal (wire: `close_tabs_confirm_*`).
    ///
    /// Rendered above the whole shell whenever `close_tabs_confirm_visible` is
    /// true. The copy follows the Slint Shell's `CompactConfirmWindow` /
    /// `TextFormats`:
    /// * title `Close Session` (single) / `Close Tabs` (batch);
    /// * the critical-coloured message composed from `single` / `name_text` /
    ///   `count` / `active_count`;
    /// * the Host's `details` lines verbatim as bullets and the Host's
    ///   `note_text` below them when non-empty;
    /// * a `Don't ask again` checkbox (the Slint confirm window shows it for
    ///   close-tabs), then `Cancel` and the destructive `Close` button.
    ///
    /// It is a non-blocking confirmation: Esc, the scrim, Cancel and the title
    /// close button all dispatch `CancelCloseTabs`; Enter never confirms. The
    /// modal stays visible until the Host projection clears
    /// `close_tabs_confirm_visible` after `cancel_close_tabs` /
    /// `confirm_close_tabs_with` (the Slint confirm window also hides only when
    /// the Host projection says the confirm is gone).
    pub(crate) fn close_tabs_confirm_overlay(
        theme: &Theme,
        state: &ShellState,
        cx: &mut Context<Self>,
        embedded: bool,
        focus: DestructiveConfirmFocus,
    ) -> Stateful<Div> {
        let confirm = &state.close_tabs_confirm;
        let title = i18n::t(confirm.title());
        let message = close_tabs_confirm_message(confirm);
        let dont_ask = confirm.dont_ask_again;

        let header = if embedded {
            div().flex().flex_col().gap_1().w_full().child(
                div()
                    .text_size(px(22.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child(title),
            )
        } else {
            div()
                .flex()
                .flex_row()
                .items_start()
                .justify_between()
                .gap_3()
                .w_full()
                .child(dialog_style::dialog_header(
                    "warning",
                    dialog_style::DialogBadgeTone::Critical,
                    title,
                    "",
                    theme,
                ))
                .child(Self::icon_action_button(
                    SharedString::from("close-tabs-confirm-close"),
                    "close",
                    SharedString::from(shell_tr("Cancel")),
                    theme,
                    cx,
                    ShellAction::CancelCloseTabs,
                    24.0,
                ))
        };

        let mut card = dialog_style::modal_card(theme)
            .id("close-tabs-confirm")
            .role(Role::Dialog)
            .aria_label(title)
            .gap(px(16.0))
            .max_w_full()
            // Native close-tabs window (task-86): full-bleed content only.
            .when(embedded, |el| {
                el.w_full()
                    .h_full()
                    .min_w_0()
                    .min_h_0()
                    .p(px(28.0))
                    .bg(theme.window_bg)
                    .rounded(px(0.0))
                    .border_0()
                    .shadow_none()
            })
            .when(!embedded, |el| {
                el.w(px(480.0)).p(px(dialog_style::DIALOG_PAD))
            })
            // Clicks inside the card must not count as a scrim click (which
            // cancels). Button listeners run first in the bubble phase; this
            // handler then stops the event before it reaches the scrim.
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
            .child(
                div()
                    .text_size(px(13.5))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(theme.critical)
                    .child(SharedString::from(message)),
            );

        if !confirm.details.is_empty() {
            let mut list = div()
                .flex()
                .flex_col()
                .gap_2()
                .w_full()
                .p(px(12.0))
                .rounded(px(8.0))
                .border_1()
                .border_color(theme.border)
                .bg(theme.control_bg);
            for line in &confirm.details {
                list = list.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_start()
                        .gap_2()
                        .child(div().flex_none().text_color(theme.critical).child("•"))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(13.0))
                                .text_color(theme.text_primary)
                                .child(SharedString::from(
                                    super::window_manager::consequence_bullet_display(line),
                                )),
                        ),
                );
            }
            card = card.child(list);
        }
        if !confirm.note_text.is_empty() {
            card = card.child(
                div()
                    .text_size(px(12.0))
                    .text_color(theme.text_muted)
                    .child(SharedString::from(
                        super::window_manager::consequence_note_display(&confirm.note_text),
                    )),
            );
        }

        let checkbox = div()
            .id("close-tabs-confirm-dont-ask")
            .role(Role::CheckBox)
            .aria_label(shell_tr("Don't ask again"))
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
                cx.listener(move |this, _ev, window, cx| {
                    this.dispatch(
                        ShellAction::SetCloseTabsDontAskAgain { value: !dont_ask },
                        window,
                        cx,
                    );
                }),
            )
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
                        rgba(0x00000000)
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(theme.accent_text)
                    .when(dont_ask, |el| {
                        el.child(icons::icon("check", 12.0, theme.accent_text))
                    }),
            )
            .child(
                div()
                    .text_size(px(13.0))
                    .text_color(theme.text_secondary)
                    .child(shell_tr("Don't ask again")),
            );

        let footer = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .w_full()
            .child(checkbox)
            .child(div().flex_1())
            .child(Self::focus_ring_wrap(
                Self::secondary_button(
                    "close-tabs-confirm-cancel",
                    confirm.cancel_label(),
                    theme,
                    cx,
                    ShellAction::CancelCloseTabs,
                ),
                focus == DestructiveConfirmFocus::Cancel,
                theme,
            ))
            .child(Self::focus_ring_wrap(
                Self::critical_button(
                    "close-tabs-confirm-accept",
                    confirm.confirm_label(),
                    theme,
                    cx,
                    ShellAction::ConfirmCloseTabs { dont_ask },
                ),
                focus == DestructiveConfirmFocus::Confirm,
                theme,
            ));
        if embedded {
            card = card.child(div().flex_1());
        }
        card = card.child(footer);

        let root = div()
            .id("close-tabs-confirm-scrim")
            .occlude()
            .flex()
            .flex_col();
        if embedded {
            root.size_full().bg(theme.window_bg).child(card)
        } else {
            root.absolute()
                .inset_0()
                .items_center()
                .justify_center()
                .p_4()
                .bg(theme.scrim)
                // L2: a left click on the scrim takes the same cancel path as
                // Cancel/Esc. Right/middle clicks are only swallowed so they cannot
                // reach the UI behind the modal. Clicks on the card stop at the card
                // handler above and never reach this listener.
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _ev, window, cx| {
                        cx.stop_propagation();
                        this.dispatch(ShellAction::CancelCloseTabs, window, cx);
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
    }

    /// In-window menu bar (below the native titlebar). Clicking a title opens
    /// its popup; clicking the open title again closes it. When a menu is
    /// open, hovering or clicking another title switches menus (hover is
    /// instant, no fade) because the popup scrim starts below this row;
    /// clicking the bar's blank space dismisses the open Top menu.
    fn menu_bar(
        theme: &Theme,
        state: &ShellState,
        open: Option<TopMenu>,
        alt_hints: bool,
        armed_menu: Option<TopMenu>,
        focused: Option<&accessibility::ChromeStop>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let mut titles = div().flex().flex_row().items_center().gap_0().flex_none();
        for menu in TopMenu::ALL {
            let is_open = open == Some(menu);
            // S4: roving chrome focus / F10-armed title selection. The focused
            // title keeps its 1px `focus_ring` border while the ring owns the
            // keyboard; the armed roved title gets the same selection wash.
            let focused_stop = matches!(
                focused,
                Some(accessibility::ChromeStop::TopMenu(candidate)) if *candidate == menu
            );
            let armed_selected = armed_menu == Some(menu);
            let title = menu.title();
            let title_label = i18n::t(title);
            let menu_command = Self::top_menu_command_id(menu);
            let menu_chord = state.keymap.primary_chord(menu_command);
            // Letter chip + Alt+<letter> only while the keymap still binds an
            // Alt+letter chord to this menu (cleared/rebound hides it).
            let mnemonic = menu_chord.and_then(|chord| {
                if chord.alt && !chord.ctrl && !chord.shift && !chord.meta && chord.key.len() == 1 {
                    chord
                        .key
                        .chars()
                        .next()
                        .filter(|ch| ch.is_ascii_alphanumeric())
                } else {
                    None
                }
            });
            let mut access_keys = Vec::new();
            if let Some(label) = state.keymap.primary_label("nav.menu_arm_f10") {
                access_keys.push(label);
            }
            if let Some(label) = state.keymap.primary_label(menu_command) {
                access_keys.push(label);
            }
            let access_key = SharedString::from(access_keys.join(" "));
            let menu_tooltip = SharedString::from(match state.keymap.primary_label(menu_command) {
                Some(label) => format!("{title_label} ({label})"),
                None => title_label.to_owned(),
            });
            let title_a11y_entity = cx.entity();
            let mut title_el = div()
                .id(SharedString::from(format!("menu-title-{title}")))
                .accessibility_id(SharedString::from(format!("menu-title-{title}")))
                // AccessKit: MenuBar > MenuItem. `aria-expanded` mirrors the
                // open popup and `aria-keyshortcuts` advertises Alt+<letter>
                // plus F10 for the armed menu-bar mode.
                .role(Role::MenuItem)
                .aria_label(title_label)
                .aria_keyshortcuts(access_key)
                .aria_expanded(is_open)
                .h(px(MENU_BAR_H - 6.0))
                .px(px(10.0))
                .flex()
                .items_center()
                .rounded(px(6.0))
                .border_1()
                .border_color(if focused_stop {
                    theme.focus_ring
                } else {
                    rgba(0x00000000)
                })
                .cursor_pointer()
                .text_size(px(12.5))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(if is_open || armed_selected || focused_stop {
                    theme.text_primary
                } else {
                    theme.text_secondary
                })
                .when(is_open || armed_selected || focused_stop, |el| {
                    el.bg(theme.accent_soft)
                })
                .hover(|style| style.bg(theme.menu_hover_bg).text_color(theme.text_primary))
                // Hover-switch: with a Top menu open, moving onto another
                // title closes the old menu and opens this one immediately
                // (no fade — see `switch_top_menu_on_hover`).
                .on_mouse_move(cx.listener(move |this, _ev: &MouseMoveEvent, _window, cx| {
                    this.switch_top_menu_on_hover(menu, cx);
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _ev: &MouseDownEvent, _window, cx| {
                        // The menu-bar container closes a Top menu on a blank
                        // click; a title click must not also bubble into that
                        // handler (it toggles/switches the menu itself).
                        cx.stop_propagation();
                        let already_open = matches!(
                            &this.popup,
                            Some(PopupMenu::Top { menu: current, .. }) if *current == menu
                        );
                        this.clear_serial_hex_focus();
                        this.ime.set_accepts_text(false);
                        this.popup = if already_open {
                            None
                        } else {
                            Some(PopupMenu::Top {
                                menu,
                                // Menus always anchor under their own title,
                                // never under the mouse click point. Same
                                // fixed anchor as keyboard / hover-switch.
                                anchor_x: accessibility::keyboard_menu_anchor_x(menu),
                            })
                        };
                        if this.popup.is_some() {
                            this.reset_popup_selection();
                        }
                        cx.notify();
                    }),
                )
                // E4: UIA `ExpandCollapsePattern.Expand()` / `.Collapse()` now
                // really opens / closes the GPUI popup for this title. The
                // AccessKit request is routed through the window's action
                // listeners into the ShellView entity.
                .on_a11y_action(gpui::AccessibleAction::Expand, {
                    let entity = title_a11y_entity.clone();
                    move |_data, _window, app| {
                        entity.update(app, |this, cx| {
                            this.a11y_set_top_menu_open(menu, true, cx);
                        });
                    }
                })
                .on_a11y_action(gpui::AccessibleAction::Collapse, {
                    let entity = title_a11y_entity.clone();
                    move |_data, _window, app| {
                        entity.update(app, |this, cx| {
                            this.a11y_set_top_menu_open(menu, false, cx);
                        });
                    }
                });
            // While Alt is held the title shows its access-key letter next to
            // the localized label; the tooltip always carries `Title (Alt+X)`.
            if alt_hints {
                if let Some(mnemonic) = mnemonic {
                    title_el = title_el.child(accessibility::mnemonic_badge(theme, mnemonic));
                }
            }
            title_el = title_el.child(title_label);
            titles = titles.child(accessibility::with_tooltip(title_el, menu_tooltip, theme));
        }
        // A subtle right-hand caption gives the window a finished top edge
        // without duplicating the native titlebar text.
        let mut bar = div()
            .id("menu-bar")
            .accessibility_id("menu-bar")
            .role(Role::MenuBar)
            .aria_label(shell_tr("Application menu"))
            .aria_keyshortcuts({
                let mut keys = Vec::new();
                if let Some(label) = state.keymap.primary_label("nav.menu_arm_f10") {
                    keys.push(label);
                }
                for menu in TopMenu::ALL {
                    if let Some(label) = state.keymap.primary_label(Self::top_menu_command_id(menu))
                    {
                        keys.push(label);
                    }
                }
                SharedString::from(keys.join(" "))
            })
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .h(px(MENU_BAR_H))
            .flex_none()
            .w_full()
            .px(px(10.0))
            .bg(theme.window_bg)
            .border_b_1()
            .border_color(theme.border)
            // Clicking blank space in the menu bar (gaps, version label)
            // dismisses an open Top menu. The popup scrim starts below
            // the bar so it cannot catch these clicks; title clicks stop
            // propagation and handle their own toggle/switch above.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, _window, cx| {
                    if menu_bar_blank_click_dismisses(this.popup.as_ref()) {
                        cx.stop_propagation();
                        this.popup = None;
                        cx.notify();
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _ev, _window, cx| {
                    if menu_bar_blank_click_dismisses(this.popup.as_ref()) {
                        cx.stop_propagation();
                        this.popup = None;
                        cx.notify();
                    }
                }),
            )
            // No brand icon: the six menu titles start directly at the bar's
            // left padding (the title's own `px_2` provides its hover inset).
            .child(titles);
        let version = state.flags.app_version_text.trim();
        if !version.is_empty() {
            bar = bar.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .justify_end()
                    .text_size(px(11.0))
                    .font_family("Consolas")
                    .text_color(theme.text_muted)
                    .child(SharedString::from(format!("gTerm {version}"))),
            );
        }
        bar
    }

    /// Reconcile the popup painted last frame with the logical `popup` state.
    /// A popup that closed, was replaced or was switched starts a pure-opacity
    /// fade-out from its last painted snapshot; the logical state is already
    /// authoritative for input. `[ui] reduce_motion` drops the snapshot
    /// immediately instead of animating it.
    fn sync_popup_motion(&mut self, cx: &mut Context<Self>) {
        let reduce_motion = self.state.settings.reduce_motion;
        let instant_switch = std::mem::take(&mut self.popup_instant_switch);
        if reduce_motion {
            self.closing_popup = None;
            self.popup_close_task = None;
        }
        if self.popup_shown.is_none() {
            // A fresh open with no previously painted popup always plays the
            // normal fade-in (unless the owner marks it instant below).
            if self.popup.is_some() && !instant_switch {
                self.popup_instant_open = false;
            }
            return;
        }
        let same_popup = self
            .popup_shown
            .as_ref()
            .is_some_and(|shown| self.popup.as_ref() == Some(&shown.popup));
        if same_popup {
            // Still the same open popup (selection-only re-render): keep the
            // instant-open flag and continue the enter animation.
            return;
        }
        let snapshot = self.popup_shown.take().expect("popup_shown checked above");
        if instant_switch && self.popup.is_some() {
            // Hover switch between top-level menus: the old menu disappears
            // immediately (no fade-out ghost) and `popup_instant_open` stays
            // set so the new menu mounts without the fade-in.
            self.closing_popup = None;
            self.popup_close_task = None;
        } else if reduce_motion {
            self.popup_instant_open = false;
        } else {
            // Normal close or switch: fade the old snapshot out over CLOSE_MS.
            self.begin_popup_fade_out(snapshot, cx);
            self.popup_instant_open = false;
        }
    }

    /// Start the `CLOSE_MS` fade-out for `snapshot` (a popup that is no longer
    /// the logical `popup`). The ghost is painted by [`Self::popup_layer`] in
    /// `PopupMotion::Closing` mode: card only, no scrim/listeners/a11y.
    fn begin_popup_fade_out(&mut self, snapshot: PopupSnapshot, cx: &mut Context<Self>) {
        self.popup_close_serial = self.popup_close_serial.wrapping_add(1);
        let serial = self.popup_close_serial;
        self.closing_popup = Some(ClosingPopup { snapshot, serial });
        // Replacing the stored task drops the previous timer, so only the
        // newest close deadline stays pending.
        self.popup_close_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(motion::close_duration())
                .await;
            this.update(cx, |this, cx| {
                if this
                    .closing_popup
                    .as_ref()
                    .is_some_and(|closing| closing.serial == serial)
                {
                    this.closing_popup = None;
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    /// Arm the single `CLOSE_MS` deadline for the text-field context menu's
    /// fade-out ghost. The logical close is already done (`is_open()` is
    /// false); this only decides when the non-interactive snapshot is dropped.
    /// A new close replaces the previous timer; `reduce_motion` drops the
    /// snapshot immediately.
    fn sync_text_menu_fade(&mut self, cx: &mut Context<Self>) {
        if self.state.settings.reduce_motion {
            self.text_menu.clear_closing();
            self.text_menu_close_task = None;
            self.text_menu_close_serial = 0;
            return;
        }
        let Some(serial) = self.text_menu.closing_serial() else {
            return;
        };
        Self::arm_menu_close_timer(
            cx,
            &mut self.text_menu_close_task,
            &mut self.text_menu_close_serial,
            serial,
            |this, serial| this.text_menu.closing_serial() == Some(serial),
            |this| this.text_menu.clear_closing(),
        );
    }

    /// Arm the single `CLOSE_MS` deadline for the Known Hosts row-menu
    /// fade-out ghost. The menu is already logically closed (`row_menu` is
    /// `None`); this only drops the non-interactive snapshot at the deadline.
    /// `reduce_motion` drops the snapshot immediately.
    pub(crate) fn sync_known_hosts_menu_fade(&mut self, cx: &mut Context<Self>) {
        if self.state.settings.reduce_motion {
            self.known_hosts.clear_row_menu_closing();
            self.known_hosts_menu_close_task = None;
            self.known_hosts_menu_close_serial = 0;
            return;
        }
        let Some(serial) = self.known_hosts.row_menu_closing_serial() else {
            return;
        };
        Self::arm_menu_close_timer(
            cx,
            &mut self.known_hosts_menu_close_task,
            &mut self.known_hosts_menu_close_serial,
            serial,
            |this, serial| this.known_hosts.row_menu_closing_serial() == Some(serial),
            |this| this.known_hosts.clear_row_menu_closing(),
        );
    }

    /// Arm the single `CLOSE_MS` deadline for the Terminal Styles row-menu
    /// fade-out ghost (same contract as [`Self::sync_known_hosts_menu_fade`]).
    pub(crate) fn sync_theme_manager_menu_fade(&mut self, cx: &mut Context<Self>) {
        if self.state.settings.reduce_motion {
            self.theme_manager.clear_row_menu_closing();
            self.theme_manager_menu_close_task = None;
            self.theme_manager_menu_close_serial = 0;
            return;
        }
        let Some(serial) = self.theme_manager.row_menu_closing_serial() else {
            return;
        };
        Self::arm_menu_close_timer(
            cx,
            &mut self.theme_manager_menu_close_task,
            &mut self.theme_manager_menu_close_serial,
            serial,
            |this, serial| this.theme_manager.row_menu_closing_serial() == Some(serial),
            |this| this.theme_manager.clear_row_menu_closing(),
        );
    }

    /// Arm the single `CLOSE_MS` deadline for the Proxies row-menu fade-out
    /// ghost (same contract as [`Self::sync_known_hosts_menu_fade`]).
    pub(crate) fn sync_proxies_menu_fade(&mut self, cx: &mut Context<Self>) {
        if self.state.settings.reduce_motion {
            self.proxies.clear_row_menu_closing();
            self.proxies_menu_close_task = None;
            self.proxies_menu_close_serial = 0;
            return;
        }
        let Some(serial) = self.proxies.row_menu_closing_serial() else {
            return;
        };
        Self::arm_menu_close_timer(
            cx,
            &mut self.proxies_menu_close_task,
            &mut self.proxies_menu_close_serial,
            serial,
            |this, serial| this.proxies.row_menu_closing_serial() == Some(serial),
            |this| this.proxies.clear_row_menu_closing(),
        );
    }

    /// Arm the single `CLOSE_MS` deadline for the Private Keys row-menu
    /// fade-out ghost (same contract as [`Self::sync_known_hosts_menu_fade`]).
    pub(crate) fn sync_private_keys_menu_fade(&mut self, cx: &mut Context<Self>) {
        if self.state.settings.reduce_motion {
            self.private_keys.clear_row_menu_closing();
            self.private_keys_menu_close_task = None;
            self.private_keys_menu_close_serial = 0;
            return;
        }
        let Some(serial) = self.private_keys.row_menu_closing_serial() else {
            return;
        };
        Self::arm_menu_close_timer(
            cx,
            &mut self.private_keys_menu_close_task,
            &mut self.private_keys_menu_close_serial,
            serial,
            |this, serial| this.private_keys.row_menu_closing_serial() == Some(serial),
            |this| this.private_keys.clear_row_menu_closing(),
        );
    }

    /// Arm the single `CLOSE_MS` timer for a menu fade-out ghost identified by
    /// `serial`. An already armed timer for the same serial is kept; a new
    /// serial replaces the stored task (dropping the old timer). At the
    /// deadline `drop_ghost` runs only while `is_current` still reports the
    /// same serial, so a newer close / reopened menu is never disturbed.
    fn arm_menu_close_timer(
        cx: &mut Context<Self>,
        task: &mut Option<Task<()>>,
        armed_serial: &mut u64,
        serial: u64,
        is_current: fn(&Self, u64) -> bool,
        drop_ghost: fn(&mut Self),
    ) {
        if *armed_serial == serial && task.is_some() {
            return;
        }
        *armed_serial = serial;
        *task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(motion::close_duration())
                .await;
            this.update(cx, |this, cx| {
                if is_current(this, serial) {
                    drop_ghost(this);
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    /// Render one popup layer (top menu or context menu) above the shell.
    ///
    /// `PopupMotion::Open` paints the live menu: transparent click-outside
    /// scrim plus the interactive card, entering with a pure opacity fade.
    /// `PopupMotion::Closing(serial)` paints only the last snapshot of a
    /// logically closed menu — no scrim, no listeners, no occluder, no
    /// accessibility nodes — fading opacity `1 → 0` over `CLOSE_MS`. Top menus
    /// leave the menu bar uncovered so another title can be clicked to switch
    /// menus.
    #[allow(clippy::too_many_arguments)]
    fn popup_layer(
        theme: &Theme,
        popup: &PopupMenu,
        items: &[MenuItem],
        viewport_w: f32,
        viewport_h: f32,
        selected_index: usize,
        motion: PopupMotion,
        reduce_motion: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let interactive = matches!(motion, PopupMotion::Open);
        let (prefix, anchor_x, anchor_y, scrim_top, width) = match popup {
            PopupMenu::Top { anchor_x, .. } => {
                ("top", *anchor_x, MENU_BAR_H + 2.0, MENU_BAR_H, 236.0)
            }
            PopupMenu::Tab {
                anchor_x, anchor_y, ..
            } => ("tab", *anchor_x, *anchor_y, 0.0, 236.0),
            PopupMenu::Terminal { anchor_x, anchor_y } => {
                ("terminal", *anchor_x, *anchor_y, 0.0, 224.0)
            }
            PopupMenu::SessionsRoot { anchor_x, anchor_y } => {
                ("sessions-root", *anchor_x, *anchor_y, 0.0, 236.0)
            }
            PopupMenu::SessionsFolder {
                anchor_x, anchor_y, ..
            } => ("sessions-folder", *anchor_x, *anchor_y, 0.0, 236.0),
            PopupMenu::SessionsSession {
                anchor_x, anchor_y, ..
            } => ("sessions-session", *anchor_x, *anchor_y, 0.0, 236.0),
            PopupMenu::Panel {
                anchor_x, anchor_y, ..
            } => ("panel", *anchor_x, *anchor_y, 0.0, 236.0),
            PopupMenu::Encoding {
                anchor_x, anchor_y, ..
            } => ("encoding", *anchor_x, *anchor_y, 0.0, 256.0),
            PopupMenu::QuickConnectChoice {
                anchor_x, anchor_y, ..
            } => ("quick-connect-choice", *anchor_x, *anchor_y, 0.0, 236.0),
        };

        // Estimate the card height from the same row metrics used below, then
        // clamp both axes so the menu never opens off-screen.
        let selected_hint = items
            .get(selected_index)
            .filter(|item| !item.separator && !item.hint.is_empty())
            .map(|item| item.hint)
            .unwrap_or("");
        let raw_height: f32 = 8.0
            + items
                .iter()
                .map(|item| if item.separator { 9.0 } else { 27.0 })
                .sum::<f32>()
            + if selected_hint.is_empty() { 0.0 } else { 34.0 };
        // Long catalogs (56 encodings / grouped headers) scroll inside a
        // bounded card instead of stretching to the window top. The height
        // used for clamping is the clamped card height, so the menu stays
        // anchored under its trigger whenever there is room below it.
        let scrollable = matches!(
            popup,
            PopupMenu::Encoding { .. } | PopupMenu::QuickConnectChoice { .. }
        );
        let max_card_h = scrollable_popup_max_height(viewport_h);
        let height = if scrollable {
            raw_height.min(max_card_h)
        } else {
            raw_height
        };
        let max_left = (viewport_w - width - 8.0).max(8.0);
        let max_top = (viewport_h - height - 8.0).max(8.0);
        let left = anchor_x.clamp(8.0, max_left);
        let top = anchor_y.clamp(8.0, max_top);

        let scrim = div()
            .id("popup-scrim")
            .absolute()
            .left(px(0.0))
            .right(px(0.0))
            .top(px(scrim_top))
            .bottom(px(0.0))
            .bg(rgba(0x00000000))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, _window, cx| {
                    cx.stop_propagation();
                    this.popup = None;
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _ev, _window, cx| {
                    cx.stop_propagation();
                    this.popup = None;
                    cx.notify();
                }),
            );

        let card_id = match motion {
            PopupMotion::Open => SharedString::from("popup-card"),
            PopupMotion::Closing(serial) => {
                SharedString::from(format!("popup-card-closing-{serial}"))
            }
        };
        let mut card = div()
            .id(card_id)
            // Only the live menu is exposed to assistive tech and hit-testing;
            // the fade-out ghost is pure paint (no occluder, no listeners).
            .when(interactive, |el| {
                el.accessibility_id("popup-card")
                    .role(Role::Menu)
                    .occlude()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
                    )
            })
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            // Long catalogs (56 encodings / grouped headers) clamp to the
            // bounded card height and scroll inside it. Other menus keep their
            // original fixed behaviour.
            .when(scrollable, |el| {
                el.max_h(px(max_card_h)).overflow_y_scroll()
            })
            .flex()
            .flex_col()
            .p_1()
            .rounded(px(8.0))
            .border_1()
            .border_color(theme.menu_border)
            .bg(theme.menu_bg)
            .shadow_lg()
            .text_xs();

        // B6: one deterministic access-key letter per row, shown as a small
        // chip and used by `handle_popup_mnemonic_key`.
        let mnemonics = accessibility::menu_item_mnemonics(items);
        for (index, item) in items.iter().enumerate() {
            if item.separator {
                card = card.child(
                    div()
                        .flex_none()
                        .h(px(9.0))
                        .w_full()
                        .flex()
                        .items_center()
                        .child(div().h(px(1.0)).w_full().mx_1().bg(theme.border)),
                );
                continue;
            }
            let action = item.action.clone();
            let enabled = item.enabled && action.is_some();
            let selected = enabled && index == selected_index;
            // AccessKit exposure from the tested model: MenuItem /
            // MenuItemCheckBox, localized label, hint (+ shortcut) as
            // description, wired shortcut and toggled state.
            let a11y = accessibility::menu_row_a11y(item, index, selected_index, items);
            let row_role = a11y.as_ref().map(|a| a.role).unwrap_or(Role::MenuItem);
            let row_disabled = a11y.as_ref().is_some_and(|a| a.disabled);
            let row_label = a11y
                .as_ref()
                .map(|a| a.label.clone())
                .unwrap_or_else(|| SharedString::from(item.localized_label()));
            let row_id = if interactive {
                SharedString::from(format!("menu-{prefix}-item-{index}"))
            } else {
                SharedString::from(format!("menu-closing-{prefix}-item-{index}"))
            };
            let mut row = div()
                .id(row_id)
                // Only the live menu row is interactive / exposed to
                // assistive tech. The fade-out ghost keeps the same visuals
                // but has no a11y node, hover, tooltip or listeners.
                .when(interactive, |el| {
                    let el = el
                        .accessibility_id(SharedString::from(format!("menu-{prefix}-item-{index}")))
                        .role(row_role)
                        .aria_label(row_label)
                        // S4: real disabled semantics. Menu rows use the vendored GPUI
                        // `aria_disabled` builder -> AccessKit `set_disabled()` -> UIA
                        // `IsEnabled = false`. Disabled rows stay in the tree with
                        // their reason as the accessible description; they expose no
                        // click listener and are never selected/highlighted.
                        .aria_disabled(row_disabled)
                        // E4: menu rows deliberately expose no `aria-selected` — an
                        // AccessKit node with `selected` is a selection item, not an
                        // invocable one, so UIA `InvokePattern.Invoke()` would not be
                        // offered for rows. The roving keyboard highlight is visual
                        // and announced through the hint footer; `Invoke` now works on
                        // every enabled row (checkbox rows expose Toggle, disabled rows
                        // are `IsEnabled=false` and refuse the action).
                        .on_mouse_move(cx.listener(move |this, _ev, _window, cx| {
                            if this.popup_selection != index {
                                this.popup_selection = index;
                                cx.notify();
                            }
                        }));
                    let el = match a11y.as_ref().and_then(|a| a.description.clone()) {
                        Some(description) => el.aria_description(description),
                        None => el,
                    };
                    let el = match a11y.as_ref().and_then(|a| a.key_shortcut.clone()) {
                        Some(shortcut) => el.aria_keyshortcuts(shortcut),
                        None => el,
                    };
                    match a11y.as_ref().and_then(|a| a.toggled) {
                        Some(toggled) => el.aria_toggled(toggled),
                        None => el,
                    }
                })
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .h(px(27.0))
                .flex_none()
                .w_full()
                .px_2()
                .rounded_md()
                .when(selected, |el| el.bg(theme.selection_bg))
                .text_color(if enabled {
                    theme.text_primary
                } else {
                    theme.text_disabled
                });
            // Every non-separator row reserves the same 12 px leading slot:
            // the View > Sessions/Tunnels check column. A checkable row draws
            // its ✓ (or an empty placeholder for an unchecked toggle); an
            // ordinary row draws its optional icon in that same slot; rows
            // with neither keep the empty slot so every label starts at the
            // same x. Disabled icons stay neutral instead of taking accent.
            let leading_color = if enabled {
                if selected {
                    theme.accent
                } else {
                    theme.text_secondary
                }
            } else {
                theme.text_disabled
            };
            let mut leading = div()
                .w(px(12.0))
                .flex_none()
                .flex()
                .items_center()
                .justify_center();
            if let Some(icon_name) = item.icon {
                leading = leading
                    .child(icons::icon(icon_name, icons::ICON_SM, leading_color).flex_none());
            } else if let Some(checked) = item.checked {
                leading = leading
                    .text_color(if enabled {
                        theme.accent
                    } else {
                        theme.text_disabled
                    })
                    .child(if checked { "✓" } else { "" });
            }
            row = row.child(leading);
            row = row.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(SharedString::from(item.localized_label())),
            );
            if let Some(letter) = mnemonics.get(index).copied().flatten() {
                row = row.child(accessibility::mnemonic_badge(theme, letter));
            }
            if let Some(shortcut) = item.shortcut.as_deref() {
                row = row.child(
                    div()
                        .flex_none()
                        .text_color(theme.text_muted)
                        .child(SharedString::from(shortcut.to_owned())),
                );
            }
            if interactive && enabled {
                row = row
                    .cursor_pointer()
                    .hover(|style| style.bg(theme.menu_hover_bg))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _ev, window, cx| {
                            if let Some(action) = action.clone() {
                                this.dispatch(action, window, cx);
                            }
                        }),
                    );
            }
            // Real delayed hover tooltip (native GPUI overlay, 400 ms): the
            // localized hint for every row, including disabled reasons. The
            // selected-row footer above stays as the keyboard-navigation hint.
            // The fade-out ghost gets no tooltip (it is non-interactive).
            if interactive {
                if let Some(tip) = accessibility::item_tooltip(item) {
                    row = accessibility::with_tooltip(row, tip, theme);
                }
            }
            card = card.child(row);
        }
        if !selected_hint.is_empty() {
            card = card.child(
                div()
                    .flex_none()
                    .w_full()
                    .px_2()
                    .pt_1()
                    .pb_1()
                    .border_t_1()
                    .border_color(theme.border)
                    .text_size(px(11.0))
                    .text_color(theme.text_muted)
                    .child(i18n::t(selected_hint)),
            );
        }

        // Task-88 / motion: every popup/context menu (menu bar top menus,
        // right-click on tabs / terminal / sessions / panel headers) is a pure
        // opacity fade — no rise, no slide, no scale. A fresh open or a
        // re-anchored menu replays the 140 ms fade-in; re-renders of the same
        // open menu (keyboard/mouse selection moving) keep the key and
        // continue the same animation. A logically closed menu keeps painting
        // its last snapshot (non-interactive, see `PopupMotion::Closing`) and
        // fades opacity 1 → 0 over CLOSE_MS. `[ui] reduce_motion` mounts the
        // card untouched and skips the fade-out ghost entirely.
        let card = match motion {
            PopupMotion::Open => motion::fade_popup_in(
                card,
                motion::enter_id(format!(
                    "popup-open-{prefix}-{:.0}-{:.0}",
                    anchor_x, anchor_y
                )),
                reduce_motion,
            ),
            PopupMotion::Closing(serial) => motion::fade_popup_out(
                card,
                motion::enter_id(format!(
                    "popup-close-{prefix}-{:.0}-{:.0}-{serial}",
                    anchor_x, anchor_y
                )),
                reduce_motion,
            ),
        };

        let layer_id = match motion {
            PopupMotion::Open => SharedString::from("popup-layer"),
            PopupMotion::Closing(serial) => {
                SharedString::from(format!("popup-closing-layer-{serial}"))
            }
        };
        let mut layer = div().id(layer_id).absolute().inset_0();
        if interactive {
            layer = layer.child(scrim);
        }
        layer.child(card)
    }

    /// Local text prompt for Saved Sessions operations: new folder at the
    /// root or inside a folder, rename folder, rename saved session.
    /// Submitting sends the matching Host UiCall; the tree refreshes from the
    /// projection (no optimistic fake row).
    fn handle_text_prompt_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keystroke = &ev.keystroke;
        let modifiers = keystroke.modifiers;
        let Some(prompt) = self.text_prompt.clone() else {
            return;
        };
        let can_submit = !prompt.value.trim().is_empty();
        let focus = self.text_prompt_focus;
        if let Some(text) = quick_connect_prefer_text(
            ev.prefer_character_input,
            modifiers.control,
            modifiers.alt,
            keystroke.key_char.as_deref(),
        ) {
            if let Some(text) = text {
                self.text_prompt_focus = TextPromptFocus::Field;
                self.append_text_prompt_text(text, cx);
            }
            return;
        }
        if modifiers.control || modifiers.alt || modifiers.platform {
            if modifiers.control && !modifiers.alt && !modifiers.platform {
                let is_v = keystroke.key.eq_ignore_ascii_case("v")
                    || keystroke
                        .key_char
                        .as_deref()
                        .is_some_and(|ch| ch.eq_ignore_ascii_case("v"));
                if is_v {
                    self.text_prompt_focus = TextPromptFocus::Field;
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        self.append_text_prompt_text(text.trim(), cx);
                    }
                }
            }
            return;
        }
        match keystroke.key.as_str() {
            "escape" | "esc" => {
                self.text_prompt = None;
                cx.notify();
            }
            "enter" | "return" => self.activate_text_prompt_focus(focus, can_submit, window, cx),
            "tab" => {
                self.text_prompt_focus =
                    text_prompt_focus_step(focus, !modifiers.shift, can_submit);
                cx.notify();
            }
            "backspace" | "bs" => {
                self.text_prompt_focus = TextPromptFocus::Field;
                if let Some(prompt) = &mut self.text_prompt {
                    prompt.value.pop();
                    cx.notify();
                }
            }
            "space" => {
                if focus == TextPromptFocus::Field {
                    self.append_text_prompt_text(" ", cx);
                } else {
                    self.activate_text_prompt_focus(focus, can_submit, window, cx);
                }
            }
            _ => {
                if let Some(ch) = keystroke.key_char.as_deref() {
                    self.text_prompt_focus = TextPromptFocus::Field;
                    self.append_text_prompt_text(ch, cx);
                } else if keystroke.key.chars().count() == 1 {
                    self.text_prompt_focus = TextPromptFocus::Field;
                    self.append_text_prompt_text(keystroke.key.as_str(), cx);
                }
            }
        }
    }

    /// Enter / Space on the focused text-prompt stop. Only the focused button
    /// is activated; on the field Enter keeps its existing submit semantics and
    /// Space inserts a space.
    fn activate_text_prompt_focus(
        &mut self,
        focus: TextPromptFocus,
        can_submit: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match text_prompt_activation(focus, can_submit) {
            TextPromptActivation::Submit => self.submit_text_prompt(window, cx),
            TextPromptActivation::Cancel => {
                self.text_prompt = None;
                cx.notify();
            }
            TextPromptActivation::None => {}
        }
    }

    fn append_text_prompt_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let Some(prompt) = &mut self.text_prompt else {
            return;
        };
        let mut changed = false;
        for ch in text.chars() {
            if ch.is_control() || prompt.value.chars().count() >= 120 {
                continue;
            }
            prompt.value.push(ch);
            changed = true;
        }
        if changed {
            cx.notify();
        }
    }

    fn submit_text_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(prompt) = self.text_prompt.clone() else {
            return;
        };
        let name = prompt.value.trim().to_owned();
        if name.is_empty() {
            return;
        }
        self.text_prompt = None;
        match prompt.kind {
            TextPromptKind::NewFolder {
                parent_id: None, ..
            } => {
                self.dispatch(ShellAction::CreateRootFolder { name }, window, cx);
            }
            TextPromptKind::NewFolder {
                parent_id: Some(parent_id),
                ..
            } => {
                self.dispatch(
                    ShellAction::HostUiCall {
                        method: "create_saved_folder_in_parent",
                        args: vec![HostArg::Str(parent_id), HostArg::Str(name)],
                    },
                    window,
                    cx,
                );
            }
            TextPromptKind::RenameFolder { id } => {
                self.dispatch(
                    ShellAction::HostUiCall {
                        method: "rename_saved_folder",
                        args: vec![HostArg::Str(id), HostArg::Str(name)],
                    },
                    window,
                    cx,
                );
            }
            TextPromptKind::RenameSession { id } => {
                self.dispatch(
                    ShellAction::HostUiCall {
                        method: "rename_saved_session",
                        args: vec![HostArg::Str(id), HostArg::Str(name)],
                    },
                    window,
                    cx,
                );
            }
            TextPromptKind::RenameTab { id } => {
                // Host `rename_tab([tab_id, title])`: the trimmed, non-empty
                // prompt value (validated above, ≤120 chars, no control chars).
                // No optimistic title change; the tab strip repaints from the
                // next Host projection.
                self.dispatch(
                    ShellAction::HostUiCall {
                        method: "rename_tab",
                        args: vec![HostArg::Str(id), HostArg::Str(name)],
                    },
                    window,
                    cx,
                );
            }
        }
    }

    // ---- Saved Sessions tree inline rename ---------------------------------

    /// Start inline rename for one Saved Sessions tree row. Only real rows
    /// from the current Host projection can be renamed, and the built-in root
    /// folder (`saved-sessions`) never can. The draft is seeded from the
    /// Host-projected label; nothing is patched or sent until Enter / blur.
    fn start_saved_rename(
        &mut self,
        id: &str,
        _name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A Host rename already in flight keeps owning the row until the Host
        // answers; starting another draft would drop its pending state.
        if self
            .saved_rename
            .as_ref()
            .is_some_and(|rename| rename.pending)
        {
            return;
        }
        let Some(row) = self.state.session_tree.iter().find(|row| row.id == id) else {
            return;
        };
        let folder = row.is_folder();
        if !folder && !row.is_session() {
            return;
        }
        if folder && id == "saved-sessions" {
            return;
        }
        let label = if row.label.trim().is_empty() {
            row.id.clone()
        } else {
            row.label.clone()
        };
        self.popup = None;
        self.text_prompt = None;
        self.text_menu.close();
        self.ime.set_accepts_text(false);
        *self.saved_rename_bounds.borrow_mut() = None;
        self.saved_rename = Some(SavedRename::start(id.to_owned(), label, folder));
        // The root focus handle owns keydown + platform text input (IME
        // commits / paste) while the inline editor is open.
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// End the local inline edit (cancel / Host-confirmed / row gone).
    fn end_saved_rename(&mut self, cx: &mut Context<Self>) {
        let had = self.saved_rename.take().is_some();
        *self.saved_rename_bounds.borrow_mut() = None;
        if had && self.text_menu.is_open() {
            self.text_menu.close();
        }
        if had {
            cx.notify();
        }
    }

    /// Esc: drop the draft and keep the Host-projected name. No Host call.
    fn cancel_saved_rename(&mut self, cx: &mut Context<Self>) {
        self.end_saved_rename(cx);
    }

    /// Resolve a pending Host rename from the fresh projection: a changed row
    /// label or the Host `session-renamed` status closes the editor; a worker
    /// `rename_saved_*: …` error (or timeout) keeps the draft open in red.
    fn reconcile_saved_rename(&mut self, cx: &mut Context<Self>) {
        let Some(rename) = self.saved_rename.as_ref() else {
            return;
        };
        let Some(row) = self
            .state
            .session_tree
            .iter()
            .find(|row| row.id == rename.id)
        else {
            self.end_saved_rename(cx);
            return;
        };
        if !rename.pending {
            return;
        }
        let row_label = row.label.clone();
        let status_kind = self.state.status.status_kind.clone();
        let status_text = self.state.status.status_text.clone();
        let now = std::time::Instant::now();
        let Some(rename) = self.saved_rename.as_mut() else {
            return;
        };
        match rename.resolve_host_answer(&status_kind, &status_text, &row_label, now) {
            SavedRenameAnswer::Pending => {}
            SavedRenameAnswer::Renamed => self.end_saved_rename(cx),
            SavedRenameAnswer::Rejected(_) => cx.notify(),
        }
    }

    fn saved_rename_append(&mut self, text: &str, cx: &mut Context<Self>) {
        if let Some(rename) = self.saved_rename.as_mut() {
            let cleaned: String = text.chars().filter(|ch| !ch.is_control()).collect();
            if cleaned.is_empty() {
                return;
            }
            if text_edit::insert(&mut rename.text, &mut rename.caret, &cleaned) {
                rename.revalidate();
                cx.notify();
            }
        }
    }

    fn saved_rename_backspace(&mut self, cx: &mut Context<Self>) {
        if let Some(rename) = self.saved_rename.as_mut() {
            if text_edit::backspace(&mut rename.text, &mut rename.caret) {
                rename.revalidate();
                cx.notify();
            }
        }
    }

    fn saved_rename_delete(&mut self, cx: &mut Context<Self>) {
        if let Some(rename) = self.saved_rename.as_mut() {
            if text_edit::delete(&mut rename.text, &mut rename.caret) {
                rename.revalidate();
                cx.notify();
            }
        }
    }

    fn saved_rename_move(
        &mut self,
        motion: text_edit::Motion,
        extend: bool,
        cx: &mut Context<Self>,
    ) {
        if let Some(rename) = self.saved_rename.as_mut() {
            if text_edit::move_caret(&rename.text, &mut rename.caret, motion, extend) {
                cx.notify();
            }
        }
    }

    fn saved_rename_select_all(&mut self, cx: &mut Context<Self>) {
        if let Some(rename) = self.saved_rename.as_mut() {
            if text_edit::select_all(&rename.text, &mut rename.caret) {
                cx.notify();
            }
        }
    }

    fn saved_rename_cut(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let rename = self.saved_rename.as_mut()?;
        let cut = text_edit::cut(&mut rename.text, &mut rename.caret)?;
        rename.revalidate();
        cx.notify();
        Some(cut)
    }

    /// Commit the inline draft: returns `true` when the editor closed or the
    /// Host call was dispatched, `false` when the draft is invalid (the editor
    /// stays open, red, with its error tooltip / hint).
    fn try_commit_saved_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(rename) = self.saved_rename.as_mut() else {
            return true;
        };
        if rename.pending {
            return true;
        }
        match rename.decide_commit() {
            SavedRenameCommit::Invalid(_) => {
                cx.notify();
                false
            }
            SavedRenameCommit::Unchanged => {
                self.end_saved_rename(cx);
                true
            }
            SavedRenameCommit::Submit { id, name, folder } => {
                let label = self
                    .state
                    .session_tree
                    .iter()
                    .find(|row| row.id == id)
                    .map(|row| row.label.clone())
                    .unwrap_or_default();
                let status_text = self.state.status.status_text.clone();
                if let Some(rename) = self.saved_rename.as_mut() {
                    rename.begin_host_commit(&status_text, &label, std::time::Instant::now());
                }
                self.dispatch(saved_rename_action(&id, &name, folder), window, cx);
                cx.notify();
                true
            }
        }
    }

    /// Capture-phase mouse-down outside the inline editor: commit on blur.
    /// An invalid draft keeps editing and swallows the click so it cannot
    /// select / toggle / open a row behind the error; a pending Host call or
    /// the open text-field context menu leaves the click to its owner.
    fn on_saved_rename_outside_mouse_down(
        &mut self,
        ev: &MouseDownEvent,
        bounds: &Rc<RefCell<Option<Bounds<gpui::Pixels>>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(rename) = self.saved_rename.as_ref() else {
            return;
        };
        if rename.pending || self.text_menu.is_open() {
            return;
        }
        let Some(bounds) = *bounds.borrow() else {
            return;
        };
        if bounds.contains(&ev.position) {
            return;
        }
        if !self.try_commit_saved_rename(window, cx) {
            cx.stop_propagation();
        }
    }

    /// Keys while the Saved Sessions tree inline rename is active: typing,
    /// paste, caret/selection edits, Enter / Tab (commit), Esc (cancel). Every
    /// key is consumed so nothing reaches the terminal / dock / shortcuts.
    fn handle_saved_rename_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(rename) = self.saved_rename.as_ref() else {
            return false;
        };
        if rename.pending {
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
                self.saved_rename_append(text, cx);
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
                    "left" | "arrowleft" | "arrow_left" => Some(text_edit::Motion::WordLeft),
                    "right" | "arrowright" | "arrow_right" => Some(text_edit::Motion::WordRight),
                    "home" => Some(text_edit::Motion::Home),
                    "end" => Some(text_edit::Motion::End),
                    _ => None,
                };
                if let Some(motion) = motion {
                    self.saved_rename_move(motion, modifiers.shift, cx);
                    return true;
                }
                if letter('v') {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        self.saved_rename_append(&text, cx);
                    }
                    return true;
                }
                if letter('a') {
                    self.saved_rename_select_all(cx);
                    return true;
                }
                if letter('c') {
                    if let Some(text) = self
                        .saved_rename
                        .as_ref()
                        .and_then(|rename| rename.caret.selection(&rename.text))
                        .map(str::to_owned)
                    {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                    return true;
                }
                if letter('x') {
                    if let Some(text) = self.saved_rename_cut(cx) {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                    return true;
                }
            }
            return true;
        }
        match keystroke.key.as_str() {
            "escape" | "esc" => self.cancel_saved_rename(cx),
            "enter" | "return" | "tab" => {
                self.try_commit_saved_rename(window, cx);
            }
            "backspace" | "bs" => self.saved_rename_backspace(cx),
            "delete" | "del" => self.saved_rename_delete(cx),
            "left" | "arrowleft" | "arrow_left" | "right" | "arrowright" | "arrow_right"
            | "home" | "end" => {
                let motion = match keystroke.key.as_str() {
                    "left" | "arrowleft" | "arrow_left" => text_edit::Motion::Left,
                    "right" | "arrowright" | "arrow_right" => text_edit::Motion::Right,
                    "home" => text_edit::Motion::Home,
                    _ => text_edit::Motion::End,
                };
                self.saved_rename_move(motion, modifiers.shift, cx);
            }
            "space" => self.saved_rename_append(" ", cx),
            "up" | "arrowup" | "arrow_up" | "down" | "arrowdown" | "arrow_down" => {}
            _ => {
                if let Some(text) = keystroke
                    .key_char
                    .as_deref()
                    .filter(|text| !text.is_empty())
                {
                    self.saved_rename_append(text, cx);
                } else if keystroke.key.chars().count() == 1 {
                    let text = keystroke.key.clone();
                    self.saved_rename_append(&text, cx);
                }
            }
        }
        true
    }

    /// Destructive confirmation: the card opens on Cancel; Tab moves the ring
    /// Cancel ↔ Delete and Enter / Space only activate the focused button. Esc
    /// cancels. The red button is never triggered by a default Enter.
    fn handle_confirm_prompt_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keystroke = &ev.keystroke;
        let modifiers = keystroke.modifiers;
        if modifiers.control || modifiers.alt || modifiers.platform {
            return;
        }
        match keystroke.key.as_str() {
            "escape" | "esc" => {
                self.confirm_prompt = None;
                cx.notify();
            }
            "tab" => {
                self.confirm_prompt_focus = self.confirm_prompt_focus.other();
                cx.notify();
            }
            "enter" | "return" | "space" => {
                match destructive_confirm_activation(self.confirm_prompt_focus) {
                    DestructiveConfirmActivation::Cancel => {
                        self.confirm_prompt = None;
                        cx.notify();
                    }
                    DestructiveConfirmActivation::Confirm => {
                        self.dispatch(ShellAction::ConfirmPrompt, window, cx);
                    }
                }
            }
            _ => {}
        }
    }

    pub(crate) fn text_prompt_overlay(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        // Stage E / E5: only the window that owns the local prompt paints it
        // (the independent `TextPrompt` tool window, or the main window while
        // no such tool window is hosted).
        if !self.text_prompt_active() {
            return None;
        }
        let prompt = self.text_prompt.clone()?;
        let name = prompt.value.clone();
        let can_submit = !name.trim().is_empty();
        let focus = self.text_prompt_focus;
        let submit_label = match prompt.kind {
            TextPromptKind::NewFolder { .. } => shell_tr("Create"),
            TextPromptKind::RenameFolder { .. }
            | TextPromptKind::RenameSession { .. }
            | TextPromptKind::RenameTab { .. } => shell_tr("Rename"),
        };
        let input = div()
            .flex()
            .flex_row()
            .items_center()
            .h(px(34.0))
            .w_full()
            .px(px(12.0))
            .rounded(px(7.0))
            .bg(theme.input_bg)
            .border_1()
            .border_color(if focus == TextPromptFocus::Field {
                theme.focus_ring
            } else {
                theme.input_border
            })
            .text_size(px(13.0))
            .text_color(if name.is_empty() {
                theme.text_muted
            } else {
                theme.text_primary
            })
            .child(if name.is_empty() {
                SharedString::from(shell_tr(prompt.placeholder()))
            } else {
                SharedString::from(format!("{name}▏"))
            });

        let mut submit = div()
            .id("text-prompt-submit")
            .role(Role::Button)
            .aria_label(submit_label)
            .h(px(30.0))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .px(px(14.0))
            .rounded(px(6.0))
            .border_1()
            .border_color(if focus == TextPromptFocus::Submit {
                theme.focus_ring
            } else if can_submit {
                theme.accent
            } else {
                theme.border
            })
            .text_size(px(13.0))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(if can_submit {
                theme.accent_text
            } else {
                theme.text_disabled
            })
            .bg(if can_submit {
                theme.accent
            } else {
                theme.control_bg
            })
            .child(submit_label);
        if can_submit {
            submit = submit
                .cursor_pointer()
                .hover(|style| style.opacity(0.9))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _ev, window, cx| {
                        cx.stop_propagation();
                        this.submit_text_prompt(window, cx);
                    }),
                );
        }

        let native = self.tool_kind.is_some();
        let title = shell_tr(prompt.title());
        let subtitle = prompt.subtitle();
        let header = if native {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .w_full()
                .child(
                    div()
                        .text_size(px(22.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(theme.text_secondary)
                        .child(subtitle),
                )
        } else {
            div()
                .flex()
                .flex_row()
                .items_start()
                .justify_between()
                .gap_3()
                .w_full()
                .child(dialog_style::header_text(title, subtitle, theme))
                .child(Self::icon_action_button(
                    SharedString::from("text-prompt-close-x"),
                    "close",
                    SharedString::from(shell_tr("Cancel prompt")),
                    theme,
                    cx,
                    ShellAction::CancelPrompt,
                    24.0,
                ))
        };
        let card = dialog_style::modal_card(theme)
            .id("text-prompt-card")
            .occlude()
            .gap(px(16.0))
            .when(native, |el| {
                el.w_full()
                    .h_full()
                    .min_w_0()
                    .min_h_0()
                    .p(px(28.0))
                    .bg(theme.window_bg)
                    .rounded(px(0.0))
                    .border_0()
                    .shadow_none()
            })
            .when(!native, |el| {
                el.w(px(420.0)).p(px(dialog_style::DIALOG_PAD))
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
            )
            .child(header)
            .child(input)
            .child(
                dialog_style::modal_actions()
                    .child(Self::focus_ring_wrap(
                        Self::secondary_button(
                            "text-prompt-cancel",
                            "Cancel",
                            theme,
                            cx,
                            ShellAction::CancelPrompt,
                        ),
                        focus == TextPromptFocus::Cancel,
                        theme,
                    ))
                    .child(submit),
            );

        let root = div().id("text-prompt-scrim").occlude().flex().flex_col();
        Some(if self.tool_kind.is_some() {
            root.size_full().bg(theme.window_bg).child(card)
        } else {
            root.absolute()
                .inset_0()
                .items_center()
                .justify_center()
                .p_4()
                .bg(theme.scrim)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _ev, _window, cx| {
                        cx.stop_propagation();
                        this.text_prompt = None;
                        cx.notify();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
                )
                .child(card)
        })
    }

    pub(crate) fn confirm_prompt_overlay(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        if !self.confirm_prompt_active() {
            return None;
        }
        let prompt = self.confirm_prompt.clone()?;
        let focus = self.confirm_prompt_focus;
        let native = self.tool_kind.is_some();
        let title = shell_tr(prompt.title);
        let header = if native {
            div().flex().flex_col().gap_1().w_full().child(
                div()
                    .text_size(px(22.0))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child(title),
            )
        } else {
            div()
                .flex()
                .flex_row()
                .items_start()
                .justify_between()
                .gap_3()
                .w_full()
                .child(dialog_style::dialog_header(
                    "warning",
                    dialog_style::DialogBadgeTone::Critical,
                    title,
                    "",
                    theme,
                ))
                .child(Self::icon_action_button(
                    SharedString::from("confirm-prompt-close-x"),
                    "close",
                    SharedString::from(shell_tr("Cancel")),
                    theme,
                    cx,
                    ShellAction::CancelPrompt,
                    24.0,
                ))
        };
        let card = dialog_style::modal_card(theme)
            .id("confirm-prompt-card")
            .occlude()
            .gap(px(16.0))
            .when(native, |el| {
                el.w_full()
                    .h_full()
                    .min_w_0()
                    .min_h_0()
                    .p(px(28.0))
                    .bg(theme.window_bg)
                    .rounded(px(0.0))
                    .border_0()
                    .shadow_none()
            })
            .when(!native, |el| {
                el.w(px(440.0)).p(px(dialog_style::DIALOG_PAD))
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
            )
            .child(header)
            .child(
                div()
                    .text_size(px(13.0))
                    .text_color(theme.text_secondary)
                    .child(prompt.message.clone()),
            )
            .child(
                dialog_style::modal_actions()
                    .child(Self::focus_ring_wrap(
                        Self::secondary_button(
                            "confirm-prompt-cancel",
                            "Cancel",
                            theme,
                            cx,
                            ShellAction::CancelPrompt,
                        ),
                        focus == DestructiveConfirmFocus::Cancel,
                        theme,
                    ))
                    .child(Self::focus_ring_wrap(
                        Self::critical_button(
                            "confirm-prompt-delete",
                            prompt.confirm_label,
                            theme,
                            cx,
                            ShellAction::ConfirmPrompt,
                        ),
                        focus == DestructiveConfirmFocus::Confirm,
                        theme,
                    )),
            );

        let root = div().id("confirm-prompt-scrim").occlude().flex().flex_col();
        Some(if self.tool_kind.is_some() {
            root.size_full().bg(theme.window_bg).child(card)
        } else {
            root.absolute()
                .inset_0()
                .items_center()
                .justify_center()
                .p_4()
                .bg(theme.scrim)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _ev, _window, cx| {
                        cx.stop_propagation();
                        this.confirm_prompt = None;
                        cx.notify();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
                )
                .child(card)
        })
    }

    /// Local Help > About dialog (no Host call; version comes from the Host
    /// projection when reported).
    pub(crate) fn about_overlay(
        theme: &Theme,
        state: &ShellState,
        cx: &mut Context<Self>,
        embedded: bool,
    ) -> Stateful<Div> {
        let version = state.flags.app_version_text.trim();
        let version_text = if version.is_empty() {
            shell_tr("Version not reported by the Host.").to_owned()
        } else {
            shell_fmt("Version {0}", &[version])
        };
        let title = i18n::t("About gTerm");
        let subtitle = shell_tr("Native terminal and SFTP client.");
        let header = if embedded {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .w_full()
                .child(
                    div()
                        .text_size(px(22.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child(title),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(theme.text_secondary)
                        .child(subtitle),
                )
        } else {
            div()
                .flex()
                .flex_row()
                .items_start()
                .justify_between()
                .gap_3()
                .w_full()
                .child(dialog_style::header_text(title, subtitle, theme))
                .child(Self::icon_action_button(
                    SharedString::from("about-close-x"),
                    "close",
                    SharedString::from(shell_tr("Close About dialog")),
                    theme,
                    cx,
                    ShellAction::CloseAbout,
                    24.0,
                ))
        };
        let card = dialog_style::modal_card(theme)
            .id("about-card")
            .occlude()
            .gap(px(18.0))
            // Native About window (task-86): full-bleed content, normal
            // padding, no card border/shadow/scrim and no duplicate inner
            // title/× (the OS titlebar carries both).
            .when(embedded, |el| {
                el.w_full()
                    .h_full()
                    .min_w_0()
                    .min_h_0()
                    .p(px(28.0))
                    .bg(theme.window_bg)
                    .rounded(px(0.0))
                    .border_0()
                    .shadow_none()
            })
            .when(!embedded, |el| {
                el.w(px(420.0)).p(px(dialog_style::DIALOG_PAD))
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
            )
            .child(header)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .w_full()
                    .pt(px(2.0))
                    .text_size(px(12.0))
                    .text_color(theme.text_muted)
                    .child(SharedString::from(version_text)),
            )
            .child(dialog_style::modal_actions().child(Self::primary_button(
                "about-close",
                "Close",
                theme,
                cx,
                ShellAction::CloseAbout,
            )));

        let root = div().id("about-scrim").occlude().flex().flex_col();
        if embedded {
            root.size_full().bg(theme.window_bg).child(card)
        } else {
            root.absolute()
                .inset_0()
                .items_center()
                .justify_center()
                .p_4()
                .bg(theme.scrim)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _ev, _window, cx| {
                        cx.stop_propagation();
                        this.about_visible = false;
                        cx.notify();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
                )
                .child(card)
        }
    }

    /// Thin, compact status bar. Only Host-reported fields are shown; the
    /// dimensions are hidden unless both are positive and optional strings are
    /// hidden when empty.
    fn status_bar(
        theme: &Theme,
        state: &ShellState,
        focused: Option<&accessibility::ChromeStop>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let status = &state.status;
        let flags = &state.flags;
        let tone = match status.connection.tone() {
            StatusTone::Success => theme.success,
            StatusTone::Caution => theme.caution,
            StatusTone::Critical => theme.critical,
            StatusTone::Neutral => theme.text_muted,
        };
        // `connection_text` is the Host's state id (e.g. `connected`); the enum
        // already owns the canonical label. Recognize the static state values
        // so they render in Chinese, while any other Host-provided text stays
        // verbatim. Empty falls back to the enum label.
        let raw_connection = status.connection_text.as_str();
        let connection_label: SharedString = if raw_connection.is_empty()
            || raw_connection.eq_ignore_ascii_case(status.connection.label())
        {
            SharedString::from(shell_tr(status.connection.label()))
        } else {
            SharedString::from(raw_connection.to_owned())
        };

        let state_readout = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1p5()
            .h(px(22.0))
            .text_color(theme.text_primary)
            .font_weight(gpui::FontWeight::MEDIUM)
            .child(div().flex_none().size(px(6.0)).rounded_full().bg(tone))
            .child(div().flex_none().child(connection_label));
        let mut left = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .flex_1()
            .min_w_0()
            .child(state_readout);
        if !status.connection_target.is_empty() {
            left = left.child(
                div()
                    .flex_none()
                    .text_color(theme.text_muted)
                    .child(SharedString::from(status.connection_target.clone())),
            );
        }
        // The left side only carries the persistent connection state (dot +
        // label + target). Per-operation Host sentences ("已打开新标签。" …)
        // are intentionally not shown: the user asked to drop the routine
        // bottom-left operation notes. Selection / SYNC / REC / dimensions on
        // the right stay untouched.
        // The right chip group may shrink below its content width when the
        // window is narrow; `overflow_hidden` clips the trailing readouts
        // instead of pushing them outside the bar. Selection / SYNC / REC and
        // the MCP exit chip are ordered before the dimensions and encoding so
        // they keep their space longest.
        let mut right = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_3()
            .min_w_0()
            .overflow_hidden()
            .text_color(theme.text_muted);
        // Live selection readout on the right, independent of the transient
        // Host status sentence so dragging never overwrites or flickers it.
        if let Some(selection_summary) = status.selection_summary_text() {
            right = right.child(
                div()
                    .flex_none()
                    .text_color(theme.text_secondary)
                    .child(SharedString::from(selection_summary)),
            );
        }
        // N9 Sync Input chip: `SYNC → n targets` / paused copy + one-shot
        // notice; a click sends the real Host `stop_input_sync_command` (stop
        // the group, or dismiss a residual notice when inactive).
        let sync_focused = matches!(focused, Some(accessibility::ChromeStop::StatusSync));
        if let Some(chip) = sync_input::status_bar_chip(theme, &state.sync_input, sync_focused, cx)
        {
            right = right.child(chip);
        }
        if flags.logging_active {
            right = right.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .px_1()
                    .py(px(1.0))
                    .rounded_sm()
                    .bg(theme.accent_soft)
                    .text_color(theme.critical)
                    .child(shell_tr("● REC")),
            );
        }
        // MCP control: the Host-projected quiet agent chip. A click (or the
        // chrome-ring stop with F6 + Enter) sends the real Host
        // `exit_mcp_control` call; the chip disappears only when the Host
        // projection reports the lock released.
        if state.mcp_controlling {
            let mcp_focused = matches!(focused, Some(accessibility::ChromeStop::StatusMcpExit));
            right = right.child(mcp_control::status_bar_chip(
                theme,
                mcp_focused,
                &state.mcp_controlling_agent_name,
                &state.mcp_controlling_agent_icon,
                cx,
            ));
        }
        // Terminal data-flow indicator: ↑ input / ↓ output for the active tab.
        // Always rendered; both arrows stay dim when idle or when the active
        // tab is not a terminal. Host-projected flags only — no local fading
        // state, no timer, no extra chrome focus stop.
        right = right.child(dataflow::status_bar_indicator(theme, status));
        if status.cols > 0 && status.rows > 0 {
            right = right.child(
                div()
                    .flex_none()
                    .font_family("Consolas")
                    .child(format!("{}×{}", status.cols, status.rows)),
            );
        }
        if !status.encoding.is_empty() {
            right = right.child(
                div()
                    .flex_none()
                    .font_family("Consolas")
                    .child(SharedString::from(status.encoding.clone())),
            );
        }
        if !status.backend.is_empty() {
            right = right.child(SharedString::from(status.backend.clone()));
        }

        div()
            .id("status-bar")
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .h(px(metrics::STATUS_H))
            .flex_none()
            .w_full()
            .px(px(12.0))
            .bg(theme.surface_bg)
            .border_t_1()
            .border_color(theme.border)
            .text_size(px(11.5))
            .text_color(theme.text_muted)
            // E4: expose the status bar as a named region so UIA/NVDA lands on
            // the connection state, sync chip and dimensions; static readouts
            // stay plain text children.
            .role(Role::Status)
            .aria_label(shell_tr("Status bar"))
            .child(left)
            .child(right)
    }

    /// Filled primary action button (`.rounded_md()`, accent fill) in the
    /// style of the official `a11y.rs` accent button.
    pub(crate) fn primary_button(
        id: &'static str,
        label: &'static str,
        theme: &Theme,
        cx: &mut Context<Self>,
        action: ShellAction,
    ) -> Stateful<Div> {
        let button = div()
            .id(id)
            .role(Role::Button)
            .aria_label(shell_tr(label))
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
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(theme.accent_text)
            .hover(|style| style.bg(theme.accent_hover))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, window, cx| {
                    this.dispatch(action.clone(), window, cx);
                }),
            )
            .child(shell_tr(label));
        // S4 tooltip tail: consistent delayed hover hint on every shell action
        // button, not only the icon-only ones. Mirrors the accessible label.
        accessibility::with_tooltip(button, SharedString::from(shell_tr(label)), theme)
    }

    /// Destructive action button (critical fill, e.g. the confirm dialog's
    /// `Close`): the GPUI counterpart of Slint `WinButton { critical: true }`.
    /// Uses the critical colour with the accent-text contrast pair; the hover
    /// state only softens the fill slightly.
    pub(crate) fn critical_button(
        id: &'static str,
        label: &'static str,
        theme: &Theme,
        cx: &mut Context<Self>,
        action: ShellAction,
    ) -> Stateful<Div> {
        let button = div()
            .id(id)
            .role(Role::Button)
            .aria_label(shell_tr(label))
            .h(px(28.0))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .px(px(14.0))
            .rounded(px(6.0))
            .cursor_pointer()
            .bg(theme.critical.opacity(0.12))
            .border_1()
            .border_color(theme.critical.opacity(0.45))
            .text_size(px(13.0))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(theme.critical)
            .hover(|style| style.bg(theme.critical.opacity(0.20)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, window, cx| {
                    cx.stop_propagation();
                    this.dispatch(action.clone(), window, cx);
                }),
            )
            .child(shell_tr(label));
        accessibility::with_tooltip(button, SharedString::from(shell_tr(label)), theme)
    }

    /// Restrained secondary button: neutral fill, hairline-free (matches the
    /// `a11y.rs` reset button idea, tuned to the neutral surfaces).
    pub(crate) fn secondary_button(
        id: &'static str,
        label: &'static str,
        theme: &Theme,
        cx: &mut Context<Self>,
        action: ShellAction,
    ) -> Stateful<Div> {
        let button = div()
            .id(id)
            .role(Role::Button)
            .aria_label(shell_tr(label))
            .h(px(30.0))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .px(px(14.0))
            .rounded(px(6.0))
            .border_1()
            .border_color(theme.border)
            .cursor_pointer()
            .bg(theme.control_bg)
            .text_size(px(13.0))
            .text_color(theme.text_secondary)
            .hover(|style| {
                style
                    .bg(theme.control_hover_bg)
                    .text_color(theme.text_primary)
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, window, cx| {
                    this.dispatch(action.clone(), window, cx);
                }),
            )
            .child(shell_tr(label));
        accessibility::with_tooltip(button, SharedString::from(shell_tr(label)), theme)
    }

    /// Square SVG-icon button used by tabs, the new-tab `+`, the Sessions
    /// toolbar and popup/modal headers. Stops mouse-down propagation so a
    /// close button inside a tab does not also select that tab.
    fn icon_action_button(
        id: SharedString,
        icon_name: &'static str,
        aria_label: SharedString,
        theme: &Theme,
        cx: &mut Context<Self>,
        action: ShellAction,
        size: f32,
    ) -> Stateful<Div> {
        let button = div()
            .id(id)
            .role(Role::Button)
            .aria_label(aria_label.clone())
            .size(px(size))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_sm()
            .cursor_pointer()
            .text_color(theme.text_secondary)
            .hover(|style| style.bg(theme.hover_bg).text_color(theme.text_primary))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, window, cx| {
                    cx.stop_propagation();
                    this.dispatch(action.clone(), window, cx);
                }),
            )
            .child(icons::icon(
                icon_name,
                (size * 0.62).clamp(12.0, 16.0),
                theme.text_secondary,
            ));
        // B6: icon-only control — delayed hover tooltip mirrors its label.
        accessibility::with_tooltip(button, aria_label, theme)
    }

    /// Pane-header close ×. Mouse-down only records the pressed state and stops
    /// propagation; the hide intent (`TogglePanel`) is dispatched on a
    /// left-button release that is still over this same button. Releasing
    /// elsewhere clears the press without dispatching. Hover/pressed background
    /// only: no focus-ring wrapper, so no stray blue border can appear.
    fn pane_close_button(
        &self,
        theme: &Theme,
        panel: DockPanel,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let title = panel.title();
        let aria_label = SharedString::from(shell_fmt("Hide {0}", &[i18n::t(title)]));
        let pressed = self.pane_close_pressed == Some(panel);
        let button = div()
            .id(SharedString::from(format!(
                "panel-close-{}",
                panel.host_id()
            )))
            .role(Role::Button)
            .aria_label(aria_label.clone())
            .size(px(22.0))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_sm()
            .cursor_pointer()
            .text_color(theme.text_muted)
            .when(pressed, |el| {
                el.bg(theme.hover_bg).text_color(theme.text_primary)
            })
            .hover(|style| style.bg(theme.hover_bg).text_color(theme.text_primary))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, _window, cx| {
                    cx.stop_propagation();
                    if this.pane_close_pressed != Some(panel) {
                        this.pane_close_pressed = Some(panel);
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(move |this, _ev, window, cx| {
                    // GPUI only fires this when the hitbox is still hovered, so
                    // a release outside the × never reaches here.
                    cx.stop_propagation();
                    if this.pane_close_pressed.take() == Some(panel) {
                        this.dispatch(ShellAction::TogglePanel(panel), window, cx);
                    }
                    cx.notify();
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(move |this, _ev, _window, cx| {
                    if this.pane_close_pressed == Some(panel) {
                        this.pane_close_pressed = None;
                        cx.notify();
                    }
                }),
            )
            .on_mouse_down_out(cx.listener(move |this, _ev, _window, cx| {
                if this.pane_close_pressed == Some(panel) {
                    this.pane_close_pressed = None;
                    cx.notify();
                }
            }))
            .child("×");
        accessibility::with_tooltip(button, aria_label, theme)
    }

    /// Small square icon button (`+`, `×`). Stops mouse-down propagation so a
    /// close button inside a tab does not also select that tab.
    fn ghost_icon_button(
        id: SharedString,
        glyph: &'static str,
        aria_label: SharedString,
        theme: &Theme,
        cx: &mut Context<Self>,
        action: ShellAction,
        size: f32,
    ) -> Stateful<Div> {
        let button = div()
            .id(id)
            .role(Role::Button)
            .aria_label(aria_label.clone())
            .size(px(size))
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
                    this.dispatch(action.clone(), window, cx);
                }),
            )
            .child(glyph);
        accessibility::with_tooltip(button, aria_label, theme)
    }

    /// Tab-strip toggle switch for the sidebar, right dock and focus mode.
    fn toggle_button(
        id: &'static str,
        label: &'static str,
        on: bool,
        theme: &Theme,
        cx: &mut Context<Self>,
        action: ShellAction,
    ) -> Stateful<Div> {
        let button = div()
            .id(id)
            .role(Role::Button)
            .aria_label(shell_tr(label))
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .h(px(24.0))
            .flex_none()
            .flex()
            .items_center()
            .px_2()
            .rounded_md()
            .cursor_pointer()
            .text_xs()
            .text_color(if on {
                theme.text_primary
            } else {
                theme.text_secondary
            })
            .when(on, |el| el.bg(theme.hover_bg))
            .hover(|style| style.bg(theme.hover_bg).text_color(theme.text_primary))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, window, cx| {
                    this.dispatch(action.clone(), window, cx);
                }),
            )
            .child(shell_tr(label));
        accessibility::with_tooltip(button, SharedString::from(shell_tr(label)), theme)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view::menu::build_terminal_context_menu;

    /// Regression for the P0 Quick Connect Enter/Connect panic: the handler
    /// must receive the typed input inside the action itself, so it never has
    /// to read the `ShellView` entity back while `dispatch` holds its update
    /// lease. `dispatch` applies local state first; a bare Submit is a no-op
    /// there, so the captured text is the input current at dispatch time.
    #[test]
    fn quick_connect_submit_is_rewritten_to_a_concrete_target_for_the_handler() {
        let mut state = ShellState::default();
        state.quick_connect.visible = true;
        assert!(state.apply_local(&ShellAction::QuickConnectInput {
            text: "alice@edge.example.com:22".to_owned()
        }));

        // What `dispatch` does: apply local state first, then rewrite.
        assert!(!state.apply_local(&ShellAction::QuickConnectSubmit));
        let action = action_for_handler(ShellAction::QuickConnectSubmit, &state);

        assert_eq!(
            action,
            ShellAction::QuickConnectSubmitTarget {
                target: "alice@edge.example.com:22".to_owned()
            }
        );
        let call = action
            .suggested_host_call()
            .expect("rewritten submit must map to a Host call");
        assert_eq!(call.method, "handle_quick_connect");
        assert_eq!(call.args, vec!["alice@edge.example.com:22".to_owned()]);
        // A bare Submit has no Host call of its own (state.rs); the rewrite is
        // the only thing that turns Enter / Connect into `handle_quick_connect`.
        assert!(ShellAction::QuickConnectSubmit
            .suggested_host_call()
            .is_none());
    }

    /// Submitting an empty field must not need any view read either: the
    /// handler gets an explicit empty target and the Host decides what to do
    /// with it (same `handle_quick_connect([""])` call the old handler sent).
    #[test]
    fn quick_connect_submit_with_empty_input_rewrites_to_an_empty_target() {
        let state = ShellState::default();
        let action = action_for_handler(ShellAction::QuickConnectSubmit, &state);
        assert_eq!(
            action,
            ShellAction::QuickConnectSubmitTarget {
                target: String::new()
            }
        );
        let call = action.suggested_host_call().expect("host call");
        assert_eq!(call.method, "handle_quick_connect");
        assert_eq!(call.args, vec![String::new()]);
    }

    /// A recent/saved row click already carries its own target. `dispatch`
    /// optimistically copies it into the input field; the rewrite must pass
    /// that action through unchanged so the clicked row wins over typed text.
    #[test]
    fn quick_connect_row_click_target_is_passed_through_unchanged() {
        let mut state = ShellState::default();
        state.quick_connect.visible = true;
        state.quick_connect.input = "typed@elsewhere".to_owned();
        state.quick_connect.error = Some("stale error".to_owned());

        let row_click = ShellAction::QuickConnectSubmitTarget {
            target: "bob@jump".to_owned(),
        };
        assert!(state.apply_local(&row_click));
        assert_eq!(state.quick_connect.input, "bob@jump");
        let action = action_for_handler(row_click, &state);
        assert_eq!(
            action,
            ShellAction::QuickConnectSubmitTarget {
                target: "bob@jump".to_owned()
            }
        );
        let call = action.suggested_host_call().expect("host call");
        assert_eq!(call.method, "handle_quick_connect");
        assert_eq!(call.args, vec!["bob@jump".to_owned()]);
    }

    #[test]
    fn quick_connect_and_tunnel_host_words_localize_and_keep_raw_in_english() {
        use crate::view::language::Language;
        i18n::set_active_language(Language::ZhCn);
        assert_eq!(
            quick_connect_error_display("quick connect target is empty"),
            "快速连接目标不能为空。"
        );
        assert_eq!(
            quick_connect_error_display("invalid quick connect host 'bad host'"),
            "无效的快速连接主机“bad host”。"
        );
        assert_eq!(
            quick_connect_error_display("invalid quick connect port '99999'"),
            "无效的快速连接端口“99999”。"
        );
        assert_eq!(
            quick_connect_error_display("upstream refused the connection"),
            "upstream refused the connection",
            "unknown Host detail stays verbatim"
        );
        assert_eq!(quick_connect_last_used_display("just now"), "刚刚");
        assert_eq!(quick_connect_last_used_display("1 minute ago"), "1 分钟前");
        assert_eq!(quick_connect_last_used_display("7 minutes ago"), "7 分钟前");
        assert_eq!(quick_connect_last_used_display("1 hour ago"), "1 小时前");
        assert_eq!(quick_connect_last_used_display("2 hours ago"), "2 小时前");
        assert_eq!(quick_connect_last_used_display("Yesterday"), "昨天");
        assert_eq!(quick_connect_last_used_display("3 days ago"), "3 天前");
        assert_eq!(
            quick_connect_last_used_display("last Tuesday"),
            "last Tuesday"
        );
        assert_eq!(
            tunnel_row_display_name("local", "Local", "Local :8080", "tunnel-1"),
            "本地 :8080"
        );
        assert_eq!(
            tunnel_row_display_name("remote", "Remote", "Remote :22", "tunnel-2"),
            "远端 :22"
        );
        assert_eq!(
            tunnel_row_display_name("dynamic", "Dynamic", "Dynamic :1080", "tunnel-3"),
            "动态 :1080"
        );
        assert_eq!(
            tunnel_row_display_name("socks", "Socks", "Socks :1080", "tunnel-4"),
            "Socks :1080"
        );
        assert_eq!(
            tunnel_row_display_name("local", "Local", "", "tunnel-5"),
            "tunnel-5"
        );

        i18n::set_active_language(Language::EnUs);
        assert_eq!(
            quick_connect_error_display("quick connect target is empty"),
            "quick connect target is empty"
        );
        assert_eq!(
            quick_connect_last_used_display("3 minutes ago"),
            "3 minutes ago"
        );
        assert_eq!(
            tunnel_row_display_name("local", "Local", "Local :8080", "tunnel-1"),
            "Local :8080"
        );
        i18n::set_active_language(Language::ZhCn);
    }

    /// Non-Submit actions keep their identity, except `ToggleRightDock` when
    /// the Host reports no right panel at all (the view then asks the Host for
    /// the default Tunnels panel instead of fabricating one).
    #[test]
    fn action_rewrite_only_touches_the_bare_quick_connect_submit() {
        let unchanged = [
            ShellAction::QuickConnectInput {
                text: "x".to_owned(),
            },
            ShellAction::CloseQuickConnect,
            ShellAction::OpenQuickConnect,
            ShellAction::ClearQuickConnect,
            ShellAction::NewTab,
            ShellAction::CloseTab {
                tab_id: "7".to_owned(),
            },
        ];
        for action in unchanged {
            assert_eq!(
                action_for_handler(action.clone(), &ShellState::default()),
                action,
                "only QuickConnectSubmit / an empty right dock may be rewritten"
            );
        }
    }

    #[test]
    fn right_dock_toggle_rewrites_to_host_tunnels_only_with_no_host_panels() {
        let mut state = ShellState::default();
        state.docks.tunnels = false;
        state.docks.quick_commands = false;
        state.right_dock_visible = true;
        assert!(!state.apply_local(&ShellAction::ToggleRightDock));
        assert_eq!(
            action_for_handler(ShellAction::ToggleRightDock, &state),
            ShellAction::TogglePanel(DockPanel::Tunnels)
        );
        let call = action_for_handler(ShellAction::ToggleRightDock, &state)
            .suggested_host_call()
            .expect("Host call for default right panel");
        assert_eq!(call.method, "toggle_panel_visible");
        assert_eq!(call.args, vec!["tunnels".to_owned()]);
    }

    #[test]
    fn right_dock_toggle_with_host_panels_stays_local() {
        let mut state = ShellState::default();
        // Default state has Tunnels + Quick Commands visible; hiding the stack
        // is local and must not toggle a Host panel off.
        assert!(state.apply_local(&ShellAction::ToggleRightDock));
        assert!(!state.right_dock_visible);
        assert_eq!(
            action_for_handler(ShellAction::ToggleRightDock, &state),
            ShellAction::ToggleRightDock
        );
        assert!(ShellAction::ToggleRightDock.suggested_host_call().is_none());

        // Re-showing the already-reported Host stack is local too.
        assert!(state.apply_local(&ShellAction::ToggleRightDock));
        assert!(state.right_dock_visible);
        assert_eq!(
            action_for_handler(ShellAction::ToggleRightDock, &state),
            ShellAction::ToggleRightDock
        );
    }

    /// `accepts_text_input` / the IME gate: platform text input belongs to the
    /// terminal only when plain keydown typing is wired, the workspace is a
    /// Terminal (not QC/New/NoTabs) and no overlay/modal covers it. Quick
    /// Connect and the close-tabs modal must never let a stale platform text
    /// event reach the terminal.
    #[test]
    fn terminal_text_input_ownership_gate_excludes_qc_modal_and_non_terminal() {
        let gate = |has_key_handler,
                    quick_connect_visible,
                    close_tabs_confirm_visible,
                    popup_open,
                    about_visible,
                    settings_open,
                    auth_visible,
                    folder_prompt_open,
                    content_is_terminal| {
            terminal_content_accepts_keyboard(
                has_key_handler,
                quick_connect_visible,
                close_tabs_confirm_visible,
                popup_open,
                about_visible,
                settings_open,
                auth_visible,
                folder_prompt_open,
                content_is_terminal,
                false,
                false,
            )
        };
        // Terminal workspace, key handler installed, no overlays: owner.
        assert!(gate(
            true, false, false, false, false, false, false, false, true
        ));
        // No key handler: the plain typing route does not exist -> fail closed.
        assert!(!gate(
            false, false, false, false, false, false, false, false, true
        ));
        // Quick Connect owns its own field (no IME pipeline there).
        assert!(!gate(
            true, true, false, false, false, false, false, false, true
        ));
        // Close-tabs confirmation is modal and swallows all keyboard input.
        assert!(!gate(
            true, false, true, false, false, false, false, false, true
        ));
        // A menu/popup or the About dialog is open: WM_CHAR / IME commit /
        // platform paste must not reach the terminal behind it (BUG-1).
        assert!(!gate(
            true, false, false, true, false, false, false, false, true
        ));
        assert!(!gate(
            true, false, false, false, true, false, false, false, true
        ));
        // Settings, auth and the New Folder prompt are modal too: their text
        // paths must not leak into the terminal behind them.
        assert!(!gate(
            true, false, false, false, false, true, false, false, true
        ));
        assert!(!gate(
            true, false, false, false, false, false, true, false, true
        ));
        assert!(!gate(
            true, false, false, false, false, false, false, true, true
        ));
        // New tab / no tabs / waiting-empty workspace is not Terminal content.
        assert!(!gate(
            true, false, false, false, false, false, false, false, false
        ));
        // Any combination of overlays also fails closed.
        assert!(!gate(
            true, true, true, false, false, false, false, false, true
        ));
        assert!(!gate(
            true, true, false, false, false, false, false, false, false
        ));
        assert!(!gate(
            true, false, true, false, false, false, false, false, false
        ));
        assert!(!gate(
            false, true, true, false, false, false, false, false, false
        ));
        // A dock panel (SFTP / Transfers) or an SFTP sub-dialog owning the
        // keyboard takes platform text input away from the terminal behind it.
        assert!(!terminal_content_accepts_keyboard(
            true, false, false, false, false, false, false, false, true, true, false
        ));
        // S4: while the chrome roving-focus ring owns the keyboard (F6), the
        // terminal loses platform text input just like with a dock owner; the
        // same state with chrome unfocused still accepts text.
        assert!(!terminal_content_accepts_keyboard(
            true, false, false, false, false, false, false, false, true, false, true
        ));
        assert!(terminal_content_accepts_keyboard(
            true, false, false, false, false, false, false, false, true, false, false
        ));
    }

    /// Phase 15: the Private Keys modal must own the keyboard / platform text
    /// input gate. `terminal_content_owns_keyboard` folds
    /// `private_keys_visible()` into the `prompt_open` argument (alongside the
    /// Session/Folder editors, Known Hosts, Proxies, Theme Manager, Find,
    /// Logging and the local prompts), so a visible manager blocks terminal
    /// IME commits / WM_CHAR / platform paste exactly like the other modals.
    /// The root key handler and the wheel gate are separately gated on
    /// `private_keys_visible()` in `on_key_down` / `render`.
    #[test]
    fn private_keys_modal_gate_blocks_terminal_platform_text_input() {
        let mut state = ShellState::default();
        state.private_keys = crate::view::PrivateKeysView {
            private_keys_modal_visible: true,
            ..crate::view::PrivateKeysView::default()
        };
        assert!(state.private_keys.private_keys_modal_visible);
        // prompt_open = true (the fold includes private_keys_visible()).
        assert!(!terminal_content_accepts_keyboard(
            true, false, false, false, false, false, false, true, true, false, false
        ));
        // Any sub-dialog flag alone is NOT enough: the manager flag gates.
        let mut hidden = ShellState::default();
        hidden.private_keys = crate::view::PrivateKeysView {
            keys_generate_visible: true,
            keys_import_visible: true,
            keys_export_visible: true,
            private_keys_deploy_confirm_visible: true,
            private_keys_remove_confirm_visible: true,
            ..crate::view::PrivateKeysView::default()
        };
        assert!(!hidden.private_keys.private_keys_modal_visible);
        assert_eq!(
            hidden.private_keys.active_layer(),
            crate::view::private_keys_dialog::PrivateKeysLayer::Hidden
        );
        // With no modal/prompt open the same terminal content owns the
        // keyboard again.
        assert!(terminal_content_accepts_keyboard(
            true, false, false, false, false, false, false, false, true, false, false
        ));
    }

    #[test]
    fn tab_strip_label_localizes_host_default_new_tab_only() {
        use crate::view::language::Language;
        use crate::view::TabItem;
        let new_tab = TabItem::new("t-new", "New Tab", TabMode::New);
        let named_new = TabItem::new("t-custom", "Release notes", TabMode::New);
        let terminal_named = TabItem::new("t-term", "New Tab", TabMode::Terminal);
        let empty = TabItem::new("t-empty", "", TabMode::New);
        i18n::set_active_language(Language::ZhCn);
        assert_eq!(tab_strip_label(&new_tab), "新标签");
        assert_eq!(tab_strip_label(&named_new), "Release notes");
        assert_eq!(tab_strip_label(&terminal_named), "New Tab");
        assert_eq!(tab_strip_label(&empty), "t-empty");
        i18n::set_active_language(Language::EnUs);
        assert_eq!(tab_strip_label(&new_tab), "New Tab");
        i18n::set_active_language(Language::ZhCn);
    }

    #[test]
    fn shell_copy_localizes_gpui_only_strings_and_fills_placeholders() {
        // GPUI-only copy added locally to this file.
        assert_eq!(shell_tr("New tab"), "新标签");
        assert_eq!(shell_tr("Delete Session"), "删除会话");
        assert_eq!(shell_tr("History is off"), "历史记录已关闭");
        assert_eq!(shell_tr("SYNC"), "同步");
        assert_eq!(shell_tr("● REC"), "● 录制");
        // Catalog-backed strings still resolve through `i18n::t`.
        assert_eq!(shell_tr("Connected"), "已连接");
        assert_eq!(shell_tr("Quick Connect"), "快速连接");
        assert_eq!(shell_tr("Delete Saved Session"), "删除已保存会话");
        // Unknown keys stay verbatim; no translation is invented.
        assert_eq!(shell_tr("gTerm"), "gTerm");
        assert_eq!(
            shell_tr("a string that is not in either table"),
            "a string that is not in either table"
        );

        // Dynamic labels keep their Host data and only localize the frame.
        assert_eq!(shell_fmt("Tab: {0}", &["build"]), "标签页：build");
        assert_eq!(shell_fmt("Close {0}", &["build"]), "关闭 build");
        assert_eq!(
            shell_fmt("Connect to {0}", &["alice@edge"]),
            "连接到 alice@edge"
        );
        assert_eq!(
            shell_fmt("Toggle {0} panel", &[i18n::t("Sessions")]),
            "切换“会话”面板"
        );
        assert_eq!(shell_fmt("Hide {0}", &[i18n::t("Tunnels")]), "隐藏“隧道”");
        assert_eq!(
            shell_fmt(
                "Delete folder `{0}` and everything inside it? This cannot be undone.",
                &["work"]
            ),
            "删除文件夹 `work` 及其中的所有内容？此操作无法撤销。"
        );

        // B5: en-US returns the English msgids / templates live and zh-CN
        // restores the primary copy (thread-local catalog switch, no reload).
        i18n::set_active_language(crate::view::language::Language::EnUs);
        assert_eq!(shell_tr("New tab"), "New tab");
        assert_eq!(shell_tr("SYNC"), "SYNC");
        assert_eq!(shell_tr("● REC"), "● REC");
        assert_eq!(shell_tr("Connected"), "Connected");
        assert_eq!(shell_tr("Delete Saved Session"), "Delete Saved Session");
        assert_eq!(
            shell_tr("a string that is not in either table"),
            "a string that is not in either table"
        );
        assert_eq!(shell_fmt("Tab: {0}", &["build"]), "Tab: build");
        assert_eq!(
            shell_fmt(
                "Delete folder `{0}` and everything inside it? This cannot be undone.",
                &["work"]
            ),
            "Delete folder `work` and everything inside it? This cannot be undone."
        );
        i18n::set_active_language(crate::view::language::Language::ZhCn);
        assert_eq!(shell_tr("New tab"), "新标签");
    }

    #[test]
    fn close_tabs_confirm_message_localizes_host_fields_without_changing_them() {
        let mut confirm = CloseTabsConfirmState::default();
        confirm.single = true;
        confirm.name_text = "build".to_owned();
        assert_eq!(
            close_tabs_confirm_message(&confirm),
            "关闭 `build`？其活动连接将被断开。"
        );

        confirm.single = false;
        confirm.count = 1;
        confirm.active_count = 1;
        assert_eq!(
            close_tabs_confirm_message(&confirm),
            "关闭 1 个标签  其中 1 个存在活动连接，将被断开。"
        );
        confirm.count = 3;
        confirm.active_count = 2;
        assert_eq!(
            close_tabs_confirm_message(&confirm),
            "关闭 3 个标签  其中 2 个存在活动连接，将被断开。"
        );
    }

    #[test]
    fn text_prompt_copy_is_localized_and_keeps_the_folder_name() {
        let root = TextPrompt {
            kind: TextPromptKind::NewFolder {
                parent_id: None,
                parent_name: None,
            },
            value: String::new(),
        };
        assert_eq!(root.subtitle(), "在“已保存会话”下创建文件夹。");

        let inside = TextPrompt {
            kind: TextPromptKind::NewFolder {
                parent_id: Some("f1".to_owned()),
                parent_name: Some("work".to_owned()),
            },
            value: String::new(),
        };
        assert_eq!(inside.subtitle(), "在 `work` 中创建文件夹。");

        let selected = TextPrompt {
            kind: TextPromptKind::NewFolder {
                parent_id: Some("f1".to_owned()),
                parent_name: None,
            },
            value: String::new(),
        };
        assert_eq!(selected.subtitle(), "在所选文件夹中创建文件夹。");

        // Phase 10: the tab rename prompt reuses the same 380px card and
        // localized copy; its initial value is the tab's displayed title.
        let rename_tab = TextPrompt {
            kind: TextPromptKind::RenameTab {
                id: "tab-1".to_owned(),
            },
            value: "alpha".to_owned(),
        };
        assert_eq!(rename_tab.title(), "Rename Tab");
        assert_eq!(rename_tab.subtitle(), "重命名此标签页。");
        assert_eq!(rename_tab.placeholder(), "Tab title");
        assert_eq!(shell_tr(rename_tab.title()), "重命名标签页");
        assert_eq!(shell_tr(rename_tab.placeholder()), "标签页标题");
        assert_eq!(rename_tab.value, "alpha");
        // Existing prompt copy is untouched by the new kind.
        assert_eq!(shell_tr("Rename Folder"), "重命名文件夹");
        assert_eq!(shell_tr("Rename Session"), "重命名会话");
        assert_eq!(shell_tr("Folder name"), "文件夹名称");
        assert_eq!(shell_tr("Session name"), "会话名称");
    }

    /// Every popup identity resolves to its menu builder without panicking;
    /// the D40 panel identity (opened by right-clicking a tool-stripe icon or
    /// a dock panel header) yields Host `panel_action` rows anchored at the
    /// pointer for every panel.
    #[test]
    fn popup_items_resolve_every_menu_identity_including_the_panel_menu() {
        let mut state = ShellState::default();
        state.tabs = vec![crate::view::TabItem::new(
            "tab-1",
            "alpha",
            TabMode::Terminal,
        )];
        state.active_tab = Some("tab-1".to_owned());
        for menu in TopMenu::ALL {
            let popup = PopupMenu::Top {
                menu,
                anchor_x: 12.0,
            };
            assert_eq!(
                ShellView::popup_items_for(Some(&popup), &state),
                crate::view::menu::build_top_menu(menu, &state)
            );
        }
        let folder = SessionMenuTarget::Folder {
            id: "folder-1".to_owned(),
            name: "Work".to_owned(),
        };
        let session = SessionMenuTarget::Session {
            id: "saved-1".to_owned(),
            name: "Prod".to_owned(),
        };
        let identities = [
            (
                PopupMenu::Tab {
                    tab_id: "tab-1".to_owned(),
                    anchor_x: 40.0,
                    anchor_y: 80.0,
                },
                crate::view::menu::build_tab_context_menu("tab-1", &state),
            ),
            (
                PopupMenu::Terminal {
                    anchor_x: 40.0,
                    anchor_y: 80.0,
                },
                crate::view::menu::build_terminal_context_menu(&state),
            ),
            (
                PopupMenu::SessionsRoot {
                    anchor_x: 40.0,
                    anchor_y: 80.0,
                },
                build_sessions_context_menu(&SessionMenuTarget::Root, &state),
            ),
            (
                PopupMenu::SessionsFolder {
                    id: "folder-1".to_owned(),
                    name: "Work".to_owned(),
                    anchor_x: 40.0,
                    anchor_y: 80.0,
                },
                build_sessions_context_menu(&folder, &state),
            ),
            (
                PopupMenu::SessionsSession {
                    id: "saved-1".to_owned(),
                    name: "Prod".to_owned(),
                    anchor_x: 40.0,
                    anchor_y: 80.0,
                },
                build_sessions_context_menu(&session, &state),
            ),
            (
                PopupMenu::Encoding {
                    anchor_x: 40.0,
                    anchor_y: 80.0,
                },
                build_encoding_menu(&state),
            ),
        ];
        for (popup, expected) in identities {
            assert_eq!(
                ShellView::popup_items_for(Some(&popup), &state),
                expected,
                "popup identity {popup:?} must resolve to its builder"
            );
        }
        for panel in DockPanel::ALL {
            let popup = PopupMenu::Panel {
                panel,
                anchor_x: 1244.0,
                anchor_y: 96.0,
            };
            let items = ShellView::popup_items_for(Some(&popup), &state);
            assert_eq!(items, build_panel_context_menu(panel, &state));
            assert!(items.iter().any(|item| {
                item.label == "Move to Left"
                    && item.action
                        == Some(ShellAction::HostUiCall {
                            method: "panel_action",
                            args: vec![
                                HostArg::Str(panel.host_id().to_owned()),
                                HostArg::Str("move-left".to_owned()),
                            ],
                        })
            }));
            assert!(items.iter().all(|item| item.separator
                || item.action.as_ref().is_some_and(|action| matches!(
                    action,
                    ShellAction::HostUiCall {
                        method: "panel_action",
                        ..
                    }
                ))));
        }
        state.quick_connect.fields = vec![crate::view::QuickConnectField {
            id: "encoding".to_owned(),
            value: "gbk".to_owned(),
            kind: "choice".to_owned(),
            options: vec![crate::view::QuickConnectOption {
                id: "utf-8".to_owned(),
                label: "UTF-8".to_owned(),
            }],
            ..crate::view::QuickConnectField::default()
        }];
        let choice = PopupMenu::QuickConnectChoice {
            field_id: "encoding".to_owned(),
            anchor_x: 40.0,
            anchor_y: 80.0,
        };
        assert_eq!(
            ShellView::popup_items_for(Some(&choice), &state),
            build_quick_connect_choice_menu("encoding", &state)
        );
        assert!(ShellView::popup_items_for(None, &state).is_empty());
    }

    /// Top-menu hover switching only reacts while a *different* Top menu is
    /// open: no popup or a context menu never switches, hovering the open
    /// title is a no-op, and hovering another title targets that title.
    #[test]
    fn top_menu_hover_switch_only_targets_another_title_while_a_top_menu_is_open() {
        assert_eq!(top_menu_hover_switch_target(None, TopMenu::Edit), None);
        let terminal = PopupMenu::Terminal {
            anchor_x: 40.0,
            anchor_y: 80.0,
        };
        assert_eq!(
            top_menu_hover_switch_target(Some(&terminal), TopMenu::Edit),
            None
        );
        let file = PopupMenu::Top {
            menu: TopMenu::File,
            anchor_x: 12.0,
        };
        assert_eq!(
            top_menu_hover_switch_target(Some(&file), TopMenu::File),
            None
        );
        for menu in TopMenu::ALL {
            let expected = (menu != TopMenu::File).then_some(menu);
            assert_eq!(top_menu_hover_switch_target(Some(&file), menu), expected);
        }
    }

    /// Clicking the menu bar's blank area dismisses only Top menus; context
    /// menus rely on their full-window scrim.
    #[test]
    fn menu_bar_blank_click_only_dismisses_top_menus() {
        assert!(!menu_bar_blank_click_dismisses(None));
        assert!(menu_bar_blank_click_dismisses(Some(&PopupMenu::Top {
            menu: TopMenu::View,
            anchor_x: 0.0,
        })));
        for popup in [
            PopupMenu::Tab {
                tab_id: "tab-1".to_owned(),
                anchor_x: 1.0,
                anchor_y: 2.0,
            },
            PopupMenu::Terminal {
                anchor_x: 1.0,
                anchor_y: 2.0,
            },
            PopupMenu::SessionsRoot {
                anchor_x: 1.0,
                anchor_y: 2.0,
            },
            PopupMenu::SessionsFolder {
                id: "folder-1".to_owned(),
                name: "Work".to_owned(),
                anchor_x: 1.0,
                anchor_y: 2.0,
            },
            PopupMenu::SessionsSession {
                id: "saved-1".to_owned(),
                name: "Prod".to_owned(),
                anchor_x: 1.0,
                anchor_y: 2.0,
            },
            PopupMenu::Panel {
                panel: DockPanel::Sessions,
                anchor_x: 1.0,
                anchor_y: 2.0,
            },
            PopupMenu::Encoding {
                anchor_x: 1.0,
                anchor_y: 2.0,
            },
            PopupMenu::QuickConnectChoice {
                field_id: "encoding".to_owned(),
                anchor_x: 1.0,
                anchor_y: 2.0,
            },
        ] {
            assert!(!menu_bar_blank_click_dismisses(Some(&popup)), "{popup:?}");
        }
    }

    /// The tab Rename... action is view-local when dispatched: opening it has
    /// no Host call and never edits the title; `action_for_handler` passes the
    /// identity through unchanged (the submitted prompt emits the HostUiCall).
    #[test]
    fn rename_tab_prompt_keeps_action_identity_and_does_not_touch_the_tab() {
        let mut state = ShellState::default();
        state.tabs = vec![crate::view::TabItem::new(
            "tab-1",
            "alpha",
            TabMode::Terminal,
        )];
        state.active_tab = Some("tab-1".to_owned());
        let prompt = ShellAction::RenameTabPrompt {
            id: "tab-1".to_owned(),
            name: "alpha".to_owned(),
        };
        assert_eq!(action_for_handler(prompt.clone(), &state), prompt);
        assert!(prompt.suggested_host_call().is_none());
        assert!(!state.apply_local(&prompt));
        assert_eq!(state.tabs[0].title, "alpha");
    }

    /// Wheel events only reach the terminal when they target the workspace
    /// rectangle recorded by the size probe. Scrolling the SFTP / Transfers
    /// dock lists (below the workspace), a side dock, the tab strip or the
    /// status bar must not scroll the terminal behind them. Until the first
    /// measurement the old forwarding behaviour is kept.
    #[test]
    fn wheel_outside_the_terminal_workspace_does_not_scroll_the_terminal() {
        let origin = Some((100.0, 80.0));
        let size = Some((600.0, 400.0));
        // Workspace interior and edges (window logical px).
        assert!(scroll_targets_terminal(100.0, 80.0, origin, size));
        assert!(scroll_targets_terminal(350.0, 300.0, origin, size));
        assert!(scroll_targets_terminal(700.0, 480.0, origin, size));
        // Bottom dock (SFTP / Transfers) sits below the workspace.
        assert!(!scroll_targets_terminal(350.0, 500.0, origin, size));
        assert!(!scroll_targets_terminal(350.0, 481.0, origin, size));
        // Left / right side docks and the tab strip are outside the workspace.
        assert!(!scroll_targets_terminal(50.0, 200.0, origin, size));
        assert!(!scroll_targets_terminal(950.0, 200.0, origin, size));
        assert!(!scroll_targets_terminal(350.0, 40.0, origin, size));
        // No measurement yet / zero size: fall back to forwarding.
        assert!(scroll_targets_terminal(0.0, 0.0, None, size));
        assert!(scroll_targets_terminal(0.0, 0.0, origin, None));
        assert!(scroll_targets_terminal(0.0, 0.0, origin, Some((0.0, 0.0))));
    }

    /// The dock keyboard ownership flag used by `terminal_content_accepts_keyboard`
    /// is derived from the same state transitions the dock handlers use: a
    /// focused SFTP / Transfers panel or any SFTP sub-dialog takes platform
    /// text input away from the terminal; hiding the focused panel (Host
    /// projection) or toggling it off releases it. `ShellState::panel_visible`
    /// is the single source of truth for "still shown".
    #[test]
    fn dock_keyboard_ownership_follows_panel_visibility_and_subdialogs() {
        use super::super::sftp_panel::{SftpConflictView, SftpView};
        let mut state = ShellState::default();
        // Default: bottom panels hidden, so a stale focus cannot own keys.
        assert!(!state.panel_visible(DockPanel::Sftp));
        assert!(!state.sftp.subdialog_visible());

        // Showing SFTP/Transfers makes them real dock panels.
        assert!(state.apply_local(&ShellAction::TogglePanel(DockPanel::Sftp)));
        assert!(state.apply_local(&ShellAction::TogglePanel(DockPanel::Transfers)));
        assert!(state.panel_visible(DockPanel::Sftp));
        assert!(state.panel_visible(DockPanel::Transfers));

        // Any Host-projected SFTP sub-dialog is modal and gates terminal input
        // even while the docks themselves remain visible.
        state.sftp = SftpView {
            conflict: SftpConflictView {
                visible: true,
                ..SftpConflictView::default()
            },
            ..SftpView::default()
        };
        assert!(state.sftp.subdialog_visible());
        state.sftp.conflict.visible = false;
        state.sftp.chmod.visible = true;
        assert!(state.sftp.subdialog_visible());
        state.sftp.chmod.visible = false;
        state.sftp.properties.visible = true;
        assert!(state.sftp.subdialog_visible());
        state.sftp.properties.visible = false;
        assert!(!state.sftp.subdialog_visible());
        // Hidden again -> visibility false (the view clears stale dock focus).
        assert!(state.apply_local(&ShellAction::TogglePanel(DockPanel::Sftp)));
        assert!(!state.panel_visible(DockPanel::Sftp));
        assert!(state.panel_visible(DockPanel::Transfers));
    }

    /// N9 Sync Input: the terminal context menu rows are reachable through
    /// the real popup keyboard path (Up/Down/Enter uses `selectable_popup_indices`
    /// + `activate_popup_selection`), disabled rows are skipped, and sync
    /// chrome never changes terminal keyboard / IME / scroll ownership.
    #[test]
    fn sync_input_menu_rows_are_keyboard_selectable_and_sync_gates_hold() {
        use super::super::sync_input;
        use crate::view::{sync_input::SyncInputView, TabItem, TabMode};

        let mut state = ShellState::default();
        state.tabs = vec![
            TabItem::new("tab-a", "edge-01", TabMode::Terminal),
            TabItem::new("tab-b", "edge-02", TabMode::Terminal),
        ];
        state.tabs[0].connected = true;
        state.tabs[0].sync_role_text = "sync".to_owned();
        state.active_tab = Some("tab-a".to_owned());
        state.sync_input = SyncInputView {
            active: true,
            mode_text: "group".to_owned(),
            target_count: 1,
            terminal_all_enabled: true,
            terminal_visible_enabled: true,
            terminal_stop_enabled: true,
            ..SyncInputView::default()
        };
        let items = build_terminal_context_menu(&state);
        let row = |items: &[MenuItem], label: &str| {
            items
                .iter()
                .position(|item| item.label == label)
                .expect("sync row exists")
        };
        let selectable = ShellView::selectable_popup_indices(&items);
        let member = row(&items, "Sync Input for This Session (On)");
        let pause = row(&items, "Pause Sync Input");
        let resume = row(&items, "Resume Sync Input");
        let stop = row(&items, "Stop Sync Input");
        assert!(selectable.contains(&member));
        assert!(selectable.contains(&pause));
        assert!(
            !selectable.contains(&resume),
            "Resume is disabled while broadcasting"
        );
        assert!(selectable.contains(&stop));
        assert_eq!(
            items[member].action,
            Some(sync_input::toggle_focused_member_action())
        );
        assert_eq!(items[member].checked, Some(true));
        assert_eq!(
            items[pause].action,
            Some(sync_input::start_mode_action("pause"))
        );
        assert_eq!(items[stop].action, Some(sync_input::stop_action()));
        // Keyboard menu activation dispatches the item's action untouched.
        assert_eq!(
            action_for_handler(items[stop].action.clone().unwrap(), &state),
            sync_input::stop_action()
        );

        // Paused: Pause is skipped, Resume is reachable, Stop stays reachable.
        state.sync_input.mode_text = "paused".to_owned();
        let items = build_terminal_context_menu(&state);
        let selectable = ShellView::selectable_popup_indices(&items);
        let pause = row(&items, "Pause Sync Input");
        let resume = row(&items, "Resume Sync Input");
        let stop = row(&items, "Stop Sync Input");
        assert!(!selectable.contains(&pause));
        assert!(selectable.contains(&resume));
        assert!(selectable.contains(&stop));
        assert_eq!(
            items[resume].action,
            Some(sync_input::start_mode_action("resume"))
        );

        // Idle Host state: every sync row is visible but disabled, so the
        // keyboard skips all of them (no fake action / no hidden Host call).
        let idle = ShellState::default();
        let items = build_terminal_context_menu(&idle);
        let selectable = ShellView::selectable_popup_indices(&items);
        for label in [
            "Sync Input for This Session",
            "Pause Sync Input",
            "Resume Sync Input",
            "Stop Sync Input",
        ] {
            let index = row(&items, label);
            assert!(!items[index].enabled, "{label} disabled without a session");
            assert!(items[index].action.is_none());
            assert!(!selectable.contains(&index));
        }

        // Gates: an active sync group / visible banner must NOT take platform
        // text input (IME / paste) or plain keys away from a real terminal.
        assert!(terminal_content_accepts_keyboard(
            true, false, false, false, false, false, false, false, true, false, false
        ));
        // A modal always wins, sync active or not.
        assert!(!terminal_content_accepts_keyboard(
            true, false, false, false, false, true, false, false, true, false, false
        ));
        // The banner occupies its own 40 px strip above the workspace; wheel
        // events over it are outside the recorded workspace bounds and must
        // not scroll/forward to the terminal.
        let workspace_origin = Some((0.0, 60.0 + sync_input::SYNC_BANNER_H));
        let workspace_size = Some((900.0, 600.0));
        assert!(!scroll_targets_terminal(
            400.0,
            60.0 + sync_input::SYNC_BANNER_H - 1.0,
            workspace_origin,
            workspace_size
        ));
        assert!(scroll_targets_terminal(
            400.0,
            60.0 + sync_input::SYNC_BANNER_H + 10.0,
            workspace_origin,
            workspace_size
        ));
    }

    /// Stage F (Q7): a >2 leaf split resolves each terminal leaf to its own
    /// Host pane-keyed frame slot. The 3rd leaf must never borrow the first
    /// non-focused leaf's (legacy secondary) frame; the secondary slot is only
    /// a fallback for the first non-focused leaf while its own frame is absent.
    #[test]
    fn three_split_leaves_map_to_three_distinct_terminal_frames() {
        use crate::view::split_workspace::SplitLeaf;
        use crate::view::SplitWorkspaceState;
        let leaf = |pane_id: i32, focused: bool| SplitLeaf {
            pane_id,
            focused,
            tab_id: format!("tab-{pane_id}"),
            mode_text: "terminal".to_owned(),
            ..Default::default()
        };
        let state = SplitWorkspaceState {
            active: true,
            focused_pane: 10,
            pane_count: 3,
            can_split: true,
            can_close_pane: true,
            leaves: vec![leaf(10, true), leaf(11, false), leaf(12, false)],
            ..Default::default()
        };
        let secondary_pane = state.secondary_leaf().map(|leaf| leaf.pane_id);
        assert_eq!(secondary_pane, Some(11), "first non-focused leaf");

        let mut leaf_slots: BTreeMap<i32, String> = BTreeMap::new();
        leaf_slots.insert(10, "leaf-frame-10".to_owned());
        leaf_slots.insert(11, "leaf-frame-11".to_owned());
        leaf_slots.insert(12, "leaf-frame-12".to_owned());
        let focused = "primary-frame".to_owned();
        let secondary = "legacy-secondary-frame".to_owned();
        let empty = "empty-slot".to_owned();
        let slot_for = |pane_id: i32, focused_leaf: bool, slots: &BTreeMap<i32, String>| {
            split_leaf_terminal_slot(
                pane_id,
                focused_leaf,
                &focused,
                slots,
                &secondary,
                &empty,
                secondary_pane,
            )
            .clone()
        };

        // Focused leaf → primary; leaf 11 and leaf 12 → their own frames.
        assert_eq!(slot_for(10, true, &leaf_slots), "primary-frame");
        assert_eq!(slot_for(11, false, &leaf_slots), "leaf-frame-11");
        assert_eq!(slot_for(12, false, &leaf_slots), "leaf-frame-12");
        assert_ne!(
            slot_for(11, false, &leaf_slots),
            slot_for(12, false, &leaf_slots),
            "3rd leaf must not share the first non-focused leaf's frame"
        );

        // Before per-leaf frames arrive: only the first non-focused leaf may
        // use the legacy secondary fallback; the 3rd+ leaf shows the honest
        // waiting (empty) slot instead of another leaf's pixels.
        let mut partial = leaf_slots.clone();
        partial.remove(&11);
        partial.remove(&12);
        assert_eq!(slot_for(11, false, &partial), "legacy-secondary-frame");
        assert_eq!(slot_for(12, false, &partial), "empty-slot");

        // A leaf's own frame wins over the legacy secondary fallback.
        partial.insert(11, "leaf-frame-11".to_owned());
        assert_eq!(slot_for(11, false, &partial), "leaf-frame-11");
    }

    // -----------------------------------------------------------------------
    // Stage F / task-10: prompt focus chains + Cancel-default confirmations
    // -----------------------------------------------------------------------

    #[test]
    fn text_prompt_tab_chain_skips_disabled_submit_and_defaults_to_the_field() {
        use TextPromptFocus::*;
        assert_eq!(TextPromptFocus::default(), Field);
        // Empty name: Submit is disabled and skipped by Tab.
        assert_eq!(text_prompt_focus_step(Field, true, false), Cancel);
        assert_eq!(text_prompt_focus_step(Cancel, true, false), Field);
        assert_eq!(text_prompt_focus_step(Field, false, false), Cancel);
        // With a name Submit joins the chain right after Cancel.
        assert_eq!(text_prompt_focus_step(Field, true, true), Cancel);
        assert_eq!(text_prompt_focus_step(Cancel, true, true), Submit);
        assert_eq!(text_prompt_focus_step(Submit, true, true), Field);
        assert_eq!(text_prompt_focus_step(Field, false, true), Submit);
        assert_eq!(text_prompt_focus_step(Submit, false, true), Cancel);
        // Enter / Space only activate the focused stop.
        assert_eq!(
            text_prompt_activation(Field, true),
            TextPromptActivation::Submit
        );
        assert_eq!(
            text_prompt_activation(Submit, true),
            TextPromptActivation::Submit
        );
        assert_eq!(
            text_prompt_activation(Submit, false),
            TextPromptActivation::None
        );
        assert_eq!(
            text_prompt_activation(Cancel, true),
            TextPromptActivation::Cancel
        );
        assert_eq!(
            text_prompt_activation(Cancel, false),
            TextPromptActivation::Cancel
        );
    }

    #[test]
    fn destructive_confirm_focus_defaults_to_cancel_and_activates_only_the_focused_button() {
        assert_eq!(
            DestructiveConfirmFocus::default(),
            DestructiveConfirmFocus::Cancel
        );
        assert_eq!(
            destructive_confirm_activation(DestructiveConfirmFocus::Cancel),
            DestructiveConfirmActivation::Cancel
        );
        assert_eq!(
            destructive_confirm_activation(DestructiveConfirmFocus::Confirm),
            DestructiveConfirmActivation::Confirm
        );
        assert_eq!(
            DestructiveConfirmFocus::Cancel.other(),
            DestructiveConfirmFocus::Confirm
        );
        assert_eq!(
            DestructiveConfirmFocus::Confirm.other(),
            DestructiveConfirmFocus::Cancel
        );
    }

    /// Saved Sessions drag/drop: dropping a session payload on any folder row
    /// emits the Host `move_saved_session_to_folder` call with the session id
    /// first and the target folder id second. The action is a plain Host call:
    /// the Shell applies no optimistic local tree edit.
    #[test]
    fn session_drag_payload_emits_host_move_call_for_folder_targets() {
        let payload = SessionDragPayload {
            session_id: "saved-one".to_owned(),
            label: "One".to_owned(),
            icon_name: "terminal",
        };
        assert_eq!(payload.session_id, "saved-one");
        let root_action =
            move_saved_session_to_folder_action(&payload.session_id, "saved-sessions");
        assert_eq!(
            root_action,
            ShellAction::HostUiCall {
                method: "move_saved_session_to_folder",
                args: vec![
                    HostArg::Str("saved-one".to_owned()),
                    HostArg::Str("saved-sessions".to_owned()),
                ],
            }
        );
        let mut state = ShellState::default();
        assert!(
            !state.apply_local(&root_action),
            "moving a session must wait for the Host projection"
        );
        let nested_action = move_saved_session_to_folder_action(&payload.session_id, "folder-prod");
        assert_eq!(
            nested_action,
            ShellAction::HostUiCall {
                method: "move_saved_session_to_folder",
                args: vec![
                    HostArg::Str("saved-one".to_owned()),
                    HostArg::Str("folder-prod".to_owned()),
                ],
            }
        );
        assert!(!state.apply_local(&nested_action));
    }

    // -----------------------------------------------------------------------
    // Saved Sessions tree inline rename
    // -----------------------------------------------------------------------

    #[test]
    fn saved_rename_local_validation_matches_config_name_rules() {
        use super::validate_saved_rename_name as validate;
        use super::SavedRenameProblem as P;
        assert_eq!(validate("  Work  "), Ok("Work".to_owned()));
        assert_eq!(validate("工作"), Ok("工作".to_owned()));
        assert_eq!(validate("a b"), Ok("a b".to_owned()));
        assert_eq!(validate(""), Err(P::Empty));
        assert_eq!(validate("   \t "), Err(P::Empty));
        assert_eq!(validate("."), Err(P::Reserved));
        assert_eq!(validate(".."), Err(P::Reserved));
        assert_eq!(validate("work."), Err(P::TrailingDot));
        assert_eq!(validate("work. "), Err(P::TrailingDot));
        assert_eq!(validate("a/b"), Err(P::Forbidden('/')));
        assert_eq!(validate("a\\b"), Err(P::Forbidden('\\')));
        assert_eq!(validate("a:b"), Err(P::Forbidden(':')));
        assert_eq!(validate("a*b"), Err(P::Forbidden('*')));
        assert_eq!(validate("a?b"), Err(P::Forbidden('?')));
        assert_eq!(validate("a\"b"), Err(P::Forbidden('"')));
        assert_eq!(validate("a<b"), Err(P::Forbidden('<')));
        assert_eq!(validate("a>b"), Err(P::Forbidden('>')));
        assert_eq!(validate("a|b"), Err(P::Forbidden('|')));
        assert_eq!(validate("a\u{7}b"), Err(P::Control));
        assert_eq!(validate("a\nb"), Err(P::Control));
        assert_eq!(validate("a\0b"), Err(P::Control));
        assert!(validate("bad/name.").is_err());
    }

    #[test]
    fn saved_rename_copy_localizes_validation_and_host_errors() {
        i18n::set_active_language(crate::view::language::Language::ZhCn);
        assert_eq!(
            validate_saved_rename_name("").unwrap_err().message(),
            "名称不能为空。"
        );
        assert_eq!(
            validate_saved_rename_name("a/b").unwrap_err().message(),
            "名称不能包含 `/`。"
        );
        assert_eq!(
            saved_rename_host_error("name `Work` already exists in this location"),
            "该名称已被使用。"
        );
        assert_eq!(
            saved_rename_host_error("a folder named `Work` already exists"),
            "该名称已被使用。"
        );
        assert_eq!(
            saved_rename_host_error("folder name cannot be empty"),
            "名称不能为空。"
        );
        assert_eq!(
            saved_rename_host_error("folder name must not contain `/` or null characters"),
            "名称不能包含 `/`。"
        );
        assert_eq!(
            saved_rename_host_error("saved session `gone` was not found"),
            "该项目已不存在。"
        );
        assert_eq!(
            saved_rename_host_error("name `a` must not contain control characters"),
            "名称不能包含控制字符。"
        );
        assert!(saved_rename_host_error("disk is read-only").starts_with("重命名失败："));
        assert!(saved_rename_host_error("disk is read-only").contains("disk is read-only"));
        assert_eq!(saved_rename_host_error("   "), "重命名失败，请重试。");
        i18n::set_active_language(crate::view::language::Language::EnUs);
        assert_eq!(
            validate_saved_rename_name("a/b").unwrap_err().message(),
            "Name cannot contain `/`."
        );
        assert_eq!(
            saved_rename_host_error("already exists"),
            "That name is already in use."
        );
        i18n::set_active_language(crate::view::language::Language::ZhCn);
    }

    #[test]
    fn saved_rename_draft_validates_live_and_commits_only_valid_changes() {
        use text_edit::{Caret, Motion};
        let mut rename = SavedRename::start("saved-1".to_owned(), "Prod".to_owned(), false);
        assert_eq!(rename.text, "Prod");
        assert_eq!(rename.caret, Caret::at(4));
        assert!(rename.error.is_none());
        // Unchanged name: no Host call, editor closes (Unchanged).
        assert_eq!(rename.decide_commit(), SavedRenameCommit::Unchanged);

        // Typing invalid input turns the draft red immediately on revalidate.
        rename.text = "bad/name".to_owned();
        rename.caret = Caret::end_of(&rename.text);
        rename.revalidate();
        assert_eq!(
            rename.error.as_deref(),
            Some(
                validate_saved_rename_name("bad/name")
                    .unwrap_err()
                    .message()
                    .as_str()
            )
        );
        // Enter on an invalid name keeps editing (Invalid), never submits.
        match rename.decide_commit() {
            SavedRenameCommit::Invalid(message) => {
                assert_eq!(
                    message,
                    validate_saved_rename_name("bad/name")
                        .unwrap_err()
                        .message()
                )
            }
            other => panic!("invalid draft must not commit: {other:?}"),
        }
        assert!(rename.error.is_some());

        // Empty / whitespace-only is invalid too.
        rename.text = "   ".to_owned();
        rename.caret = Caret::at(3);
        assert!(matches!(
            rename.decide_commit(),
            SavedRenameCommit::Invalid(_)
        ));

        // A valid changed name submits the trimmed value; editing clears the error.
        rename.text = "  Prod 2  ".to_owned();
        rename.caret = Caret::end_of(&rename.text);
        rename.revalidate();
        assert!(rename.error.is_none());
        assert_eq!(
            rename.decide_commit(),
            SavedRenameCommit::Submit {
                id: "saved-1".to_owned(),
                name: "Prod 2".to_owned(),
                folder: false,
            }
        );

        // Text-edit helpers keep the draft/caret model consistent.
        let mut draft = SavedRename::start("f".to_owned(), "abc".to_owned(), true);
        assert!(text_edit::insert(&mut draft.text, &mut draft.caret, "你"));
        draft.revalidate();
        assert_eq!(draft.text, "abc你");
        assert!(text_edit::move_caret(
            &draft.text,
            &mut draft.caret,
            Motion::Left,
            false
        ));
        assert!(text_edit::backspace(&mut draft.text, &mut draft.caret));
        draft.revalidate();
        // Moving Left put the caret before the inserted character, so
        // Backspace deletes the preceding `c` and keeps the Unicode char.
        assert_eq!(draft.text, "ab你");
        assert!(draft.error.is_none());

        // Folder drafts call the folder Host method; sessions the session one.
        assert_eq!(
            saved_rename_action("folder-1", "Work 2", true),
            ShellAction::HostUiCall {
                method: "rename_saved_folder",
                args: vec![
                    HostArg::Str("folder-1".to_owned()),
                    HostArg::Str("Work 2".to_owned()),
                ],
            }
        );
        assert_eq!(
            saved_rename_action("saved-1", "Prod 2", false),
            ShellAction::HostUiCall {
                method: "rename_saved_session",
                args: vec![
                    HostArg::Str("saved-1".to_owned()),
                    HostArg::Str("Prod 2".to_owned()),
                ],
            }
        );
    }

    #[test]
    fn saved_rename_waits_for_host_answer_and_keeps_draft_on_rejection_or_timeout() {
        use std::time::{Duration, Instant};
        let start = Instant::now();
        let mut rename = SavedRename::start("folder-1".to_owned(), "Work".to_owned(), true);
        rename.text = "Production".to_owned();
        rename.caret = text_edit::Caret::end_of(&rename.text);
        assert!(matches!(
            rename.decide_commit(),
            SavedRenameCommit::Submit { .. }
        ));
        rename.begin_host_commit("Idle", "Work", start);
        assert!(rename.pending);
        // The commit stays pending while the projection is still the old tree.
        assert_eq!(
            rename.resolve_host_answer("", "Idle", "Work", start + Duration::from_millis(20)),
            SavedRenameAnswer::Pending
        );
        assert!(rename.pending);

        // Host success: the projection carries the new label → close.
        assert_eq!(
            rename.resolve_host_answer(
                "session-renamed",
                "Renamed folder to `Production`.",
                "Production",
                start + Duration::from_millis(30)
            ),
            SavedRenameAnswer::Renamed
        );
        assert!(!rename.pending);
        assert!(rename.error.is_none());

        // Host success without a label change (status only) also closes.
        let mut renamed = SavedRename::start("saved-1".to_owned(), "One".to_owned(), false);
        renamed.text = "Two".to_owned();
        renamed.begin_host_commit("Idle", "One", start);
        assert_eq!(
            renamed.resolve_host_answer(
                "session-renamed",
                "Renamed saved session `saved-1`.",
                "One",
                start + Duration::from_millis(30)
            ),
            SavedRenameAnswer::Renamed
        );

        // Host rejection (worker error prefix) keeps the draft + error, never
        // pretends success.
        let mut rejected = SavedRename::start("folder-1".to_owned(), "Work".to_owned(), true);
        rejected.text = "Prod".to_owned();
        rejected.begin_host_commit("Idle", "Work", start);
        let answer = rejected.resolve_host_answer(
            "session-renamed",
            "rename_saved_folder: a folder named `Prod` already exists",
            "Work",
            start + Duration::from_millis(30),
        );
        assert_eq!(
            answer,
            SavedRenameAnswer::Rejected(saved_rename_host_error("already exists"))
        );
        assert!(!rejected.pending);
        assert_eq!(rejected.error.as_deref(), Some("该名称已被使用。"));
        assert_eq!(rejected.text, "Prod", "the draft survives the rejection");
        // Retrying the same valid changed name re-submits (never silently drops).
        assert!(matches!(
            rejected.decide_commit(),
            SavedRenameCommit::Submit { .. }
        ));

        // No answer at all: timeout releases the wait with an honest error.
        let mut timed_out = SavedRename::start("saved-1".to_owned(), "One".to_owned(), false);
        timed_out.text = "Two".to_owned();
        timed_out.begin_host_commit("Idle", "One", start);
        let late = start + SAVED_RENAME_TIMEOUT + Duration::from_millis(1);
        let answer = timed_out.resolve_host_answer("", "Idle", "One", late);
        assert!(matches!(answer, SavedRenameAnswer::Rejected(_)));
        assert!(!timed_out.pending);
        assert_eq!(
            timed_out.error.as_deref(),
            Some(shell_tr("Rename timed out. Try again."))
        );
    }

    #[test]
    fn quick_connect_protocol_and_field_labels_localize_known_values() {
        use crate::view::language::Language;
        i18n::set_active_language(Language::ZhCn);
        assert_eq!(quick_connect_protocol_label("ssh"), "SSH");
        assert_eq!(quick_connect_protocol_label("telnet"), "Telnet");
        assert_eq!(quick_connect_protocol_label("serial"), "串口");
        assert_eq!(quick_connect_protocol_label("custom"), "custom");
        assert_eq!(quick_connect_field_label("Host"), "主机");
        assert_eq!(quick_connect_field_label("Port"), "端口");
        assert_eq!(quick_connect_field_label("Username"), "用户名");
        assert_eq!(quick_connect_field_label("Encoding"), "编码");
        assert_eq!(quick_connect_field_label("Local echo"), "本地回显");
        assert_eq!(quick_connect_field_label("Baud rate"), "波特率");
        assert_eq!(quick_connect_field_label("Data bits"), "数据位");
        assert_eq!(quick_connect_field_label("Parity"), "校验位");
        assert_eq!(quick_connect_field_label("Stop bits"), "停止位");
        assert_eq!(quick_connect_field_label("Flow control"), "流控");
        assert_eq!(quick_connect_field_label("Newline"), "换行符");
        assert_eq!(quick_connect_field_label("Vendor field"), "Vendor field");
        let gbk = Encoding::from_id("gbk").expect("gbk in catalog");
        assert_eq!(encoding_display_label("gbk"), gbk.label());
        assert_eq!(encoding_display_label("not-an-encoding"), "not-an-encoding");
        assert_eq!(flatten_quick_connect_text("a\r\nb\nc\rd"), "a b c d");

        i18n::set_active_language(Language::EnUs);
        assert_eq!(quick_connect_protocol_label("serial"), "Serial");
        assert_eq!(quick_connect_field_label("Local echo"), "Local echo");
        assert_eq!(quick_connect_field_label("Vendor field"), "Vendor field");
        i18n::set_active_language(Language::ZhCn);
    }

    #[test]
    fn tab_local_shell_marker_follows_fallback_and_overlay_visibility() {
        use crate::view::TabItem;
        let new_tab = TabItem::new("t-new", "New Tab", TabMode::New);
        // Hidden overlay reveals the new tab's local shell (no "new" page).
        assert!(tab_uses_local_shell(&new_tab, true, false));
        // The active new tab covered by the visible layer is not tagged yet.
        assert!(!tab_uses_local_shell(&new_tab, true, true));
        // A background new tab still runs its local shell.
        assert!(tab_uses_local_shell(&new_tab, false, true));
        // Disconnect fallback tags always read as local shell, even when the
        // layer is visible over another/active tab.
        let mut fallback = TabItem::new("t-fb", "edge-01", TabMode::Terminal);
        fallback.local_shell_fallback = true;
        assert!(tab_uses_local_shell(&fallback, true, true));
        assert!(tab_uses_local_shell(&fallback, false, true));
        let terminal = TabItem::new("t-term", "edge-02", TabMode::Terminal);
        assert!(!tab_uses_local_shell(&terminal, true, false));
        assert!(!tab_uses_local_shell(&terminal, false, true));
    }

    #[test]
    fn quick_connect_rows_are_legacy_only() {
        assert!(quick_connect_rows_visible(true, "ssh"));
        assert!(!quick_connect_rows_visible(false, "ssh"));
        assert!(!quick_connect_rows_visible(true, "telnet"));
        assert!(!quick_connect_rows_visible(true, "serial"));
    }

    #[test]
    fn quick_connect_text_suggestions_only_render_readable_options() {
        use crate::view::state::QuickConnectOption;
        let mut port = QuickConnectField {
            id: "port".to_owned(),
            kind: "text".to_owned(),
            ..Default::default()
        };
        // No options (or a failed refresh) never adds an empty suggestion row.
        assert!(!quick_connect_text_has_suggestions(&port));
        // The serial port's empty option still has a readable placeholder label.
        port.options = vec![QuickConnectOption::default()];
        assert!(quick_connect_text_has_suggestions(&port));
        // Blank options on other text fields are skipped as bad controls.
        let mut host = QuickConnectField {
            id: "host".to_owned(),
            kind: "text".to_owned(),
            options: vec![QuickConnectOption::default()],
            ..Default::default()
        };
        assert!(!quick_connect_text_has_suggestions(&host));
        host.options = vec![QuickConnectOption {
            id: "COM3".to_owned(),
            label: "COM3".to_owned(),
        }];
        assert!(quick_connect_text_has_suggestions(&host));
        // Projected choice fields keep using their own dropdown/chip control.
        host.kind = "choice".to_owned();
        assert!(!quick_connect_text_has_suggestions(&host));
    }

    #[test]
    fn quick_connect_validation_errors_localize_host_sentences() {
        use crate::view::language::Language;
        i18n::set_active_language(Language::ZhCn);
        assert_eq!(
            quick_connect_error_display("Enter a host name or address."),
            "请输入主机名或地址。"
        );
        assert_eq!(
            quick_connect_error_display("Port must be a number between 1 and 65535 (got `99999`)."),
            "端口必须是 1 到 65535 之间的数字（当前为 “99999”）。"
        );
        assert_eq!(
            quick_connect_error_display("Baud rate must be a whole number."),
            "波特率必须是整数。"
        );
        assert_eq!(
            quick_connect_error_display("Data bits must be a whole number."),
            "数据位必须是整数。"
        );
        assert_eq!(
            quick_connect_error_display("Unknown parity `weird`."),
            "未知校验位 “weird”。"
        );
        assert_eq!(
            quick_connect_error_display("Unknown stop bits `three` (expected one or two)."),
            "未知停止位 “three”（应为 one 或 two）。"
        );
        assert_eq!(
            quick_connect_error_display(
                "Unknown flow control `x` (expected none, software, or hardware)."
            ),
            "未知流控 “x”（应为 none、software 或 hardware）。"
        );
        assert_eq!(
            quick_connect_error_display("Unknown newline `x` (expected cr, lf, or cr_lf)."),
            "未知换行符 “x”（应为 cr、lf 或 cr_lf）。"
        );
        assert_eq!(
            quick_connect_error_display("Unknown local echo value `x` (expected off or on)."),
            "未知本地回显值 “x”（应为 off 或 on）。"
        );
        assert_eq!(
            quick_connect_error_display(
                "Invalid serial settings: serial baud_rate must be greater than 0"
            ),
            "串口设置无效：波特率必须大于 0。"
        );
        assert_eq!(
            quick_connect_error_display("Invalid serial settings: serial port must not be empty"),
            "串口设置无效：串口不能为空。"
        );
        assert_eq!(
            quick_connect_error_display("Could not list serial ports: access denied"),
            "无法列出串口：access denied"
        );
        assert_eq!(
            quick_connect_error_display("upstream refused the connection"),
            "upstream refused the connection"
        );
        i18n::set_active_language(Language::EnUs);
        assert_eq!(
            quick_connect_error_display("Enter a host name or address."),
            "Enter a host name or address."
        );
        i18n::set_active_language(Language::ZhCn);
    }

    #[test]
    fn popup_scroll_cap_and_quick_connect_scrollbar_gate() {
        // A 56-row encoding popup is bounded well below a typical window height
        // so it stays anchored under the trigger instead of clamping to the top.
        let cap = scrollable_popup_max_height(900.0);
        assert_eq!(cap, 420.0);
        assert!(cap < 900.0);
        assert_eq!(scrollable_popup_max_height(200.0), 176.0);
        // The focused split leaf's scrollbar is hidden while Quick Connect
        // covers it; background leaves and the normal view keep theirs.
        assert!(!split_leaf_scrollbar_present(true, true));
        assert!(split_leaf_scrollbar_present(true, false));
        assert!(split_leaf_scrollbar_present(false, true));
    }

    #[test]
    fn serial_hex_draft_is_scoped_to_its_active_tab() {
        assert!(serial_hex_tab_matches(None, Some("tab-a")));
        assert!(serial_hex_tab_matches(Some("tab-a"), Some("tab-a")));
        assert!(!serial_hex_tab_matches(Some("tab-a"), Some("tab-b")));
        assert!(!serial_hex_tab_matches(Some("tab-a"), None));
    }

    #[test]
    fn serial_hex_click_claims_keyboard_from_chrome_dock_menu_and_popup() {
        let mut chrome = Some(accessibility::ChromeStop::Toolbar(
            ConnectionToolbarAction::NewConnection,
        ));
        let mut dock = Some(DockPanel::Sftp);
        let mut panel = Some(accessibility::PanelStop::Hide(DockPanel::Tunnels));
        let mut menu = accessibility::MenuBarArmState::default();
        assert!(menu.toggle_f10());
        assert!(menu.armed());
        let mut alt_held = true;
        let mut popup = Some(PopupMenu::Terminal {
            anchor_x: 1.0,
            anchor_y: 2.0,
        });
        assert!(claim_serial_hex_keyboard(
            &mut chrome,
            &mut dock,
            &mut panel,
            &mut menu,
            &mut alt_held,
            &mut popup,
        ));
        assert!(chrome.is_none());
        assert!(dock.is_none());
        assert!(panel.is_none());
        assert!(!menu.armed());
        assert_eq!(menu, accessibility::MenuBarArmState::default());
        assert!(!alt_held);
        assert!(popup.is_none());
        // Nothing left to release: repeated clicks do not request a repaint
        // for stale chrome owners.
        assert!(!claim_serial_hex_keyboard(
            &mut chrome,
            &mut dock,
            &mut panel,
            &mut menu,
            &mut alt_held,
            &mut popup,
        ));
    }

    #[test]
    fn connection_toolbar_is_a_full_window_root_row_between_menu_and_body() {
        assert_eq!(
            SHELL_ROOT_REGION_ORDER,
            [
                ShellRootRegion::MenuBar,
                ShellRootRegion::ConnectionToolbar,
                ShellRootRegion::Body,
                ShellRootRegion::StatusBar,
            ]
        );
        // The toolbar width is the whole window (minus its own horizontal
        // padding), not the center column between the docks. A 1280 px window
        // keeps labels even with both side docks open; 400 px switches to
        // compact icon-only controls but still has all five actions.
        let (available, compact) = connection_toolbar_layout(1280.0);
        assert_eq!(available, 1260.0);
        assert!(!compact);
        let (available, compact) = connection_toolbar_layout(400.0);
        assert_eq!(available, 380.0);
        assert!(compact);
        let (available, compact) = connection_toolbar_layout(556.0);
        assert_eq!(available, 536.0);
        assert!(!compact);
        let (available, compact) = connection_toolbar_layout(555.0);
        assert_eq!(available, 535.0);
        assert!(compact);
        // Menu 34 + toolbar 42 + status 28 leave 696 px for the body at 800 px.
        let viewport_h = 800.0;
        let body_h = viewport_h - MENU_BAR_H - CONNECTION_TOOLBAR_H - metrics::STATUS_H;
        assert_eq!(body_h, 800.0 - 34.0 - 42.0 - 28.0);
        assert_eq!(body_h, 696.0);
    }

    #[test]
    fn tool_stripe_rows_keep_top_and_bottom_together_above_the_corner() {
        let top = vec![DockPanel::Sessions];
        let bottom = vec![DockPanel::QuickCommands];
        let corner = vec![DockPanel::Sftp];
        assert_eq!(
            tool_stripe_rows(top.clone(), bottom.clone(), corner.clone()),
            vec![
                ToolStripeRow::Top(DockPanel::Sessions),
                ToolStripeRow::TopBottomDivider,
                ToolStripeRow::Bottom(DockPanel::QuickCommands),
                ToolStripeRow::Spacer,
                ToolStripeRow::CornerDivider,
                ToolStripeRow::Corner(DockPanel::Sftp),
            ]
        );
        // Top-only: the top/bottom divider is hidden (Slint parity).
        assert_eq!(
            tool_stripe_rows(top.clone(), Vec::new(), corner.clone()),
            vec![
                ToolStripeRow::Top(DockPanel::Sessions),
                ToolStripeRow::Spacer,
                ToolStripeRow::CornerDivider,
                ToolStripeRow::Corner(DockPanel::Sftp),
            ]
        );
        // Bottom-only: the divider still precedes the bottom group, followed
        // by the flexible spacer (no fabricated top buttons).
        assert_eq!(
            tool_stripe_rows(Vec::new(), bottom.clone(), Vec::new()),
            vec![
                ToolStripeRow::TopBottomDivider,
                ToolStripeRow::Bottom(DockPanel::QuickCommands),
                ToolStripeRow::Spacer,
            ]
        );
        // Empty stripe: only the spacer remains; no divider is fabricated.
        assert_eq!(
            tool_stripe_rows(Vec::new(), Vec::new(), Vec::new()),
            vec![ToolStripeRow::Spacer]
        );
    }
}

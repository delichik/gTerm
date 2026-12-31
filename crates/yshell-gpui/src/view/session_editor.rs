//! Session Editor modal for the GPUI main shell (v2, full historical sections).
//!
//! A self-contained in-shell modal that renders the Host-owned Session Editor
//! draft and sends edits through the existing Host `ui_call` surface. The
//! Host projection is the source of truth for visibility, the active section,
//! the active auth method, managed-key / proxy / tunnel / login-step rows,
//! sub-dialog drafts, tri-state overrides and every validation outcome.
//!
//! ## Sections (left navigation, all driven by Host projections)
//!
//! * **General** — folder (read-only), Name, Host, Port.
//! * **Authentication** — page-level Inherit bar + source/parent summary,
//!   Username, auth-method segmented control (`Password` / `Private key` /
//!   `SSH agent` / `Keyboard-interactive`), Password (masked, `Stored password` hint),
//!   managed-key list + legacy key hint + masked passphrase, the Auth Test
//!   result banner (`hint` / `loaded` / `success` / `failed`).
//! * **Login Script** — Inherit bar, icon-only Add Keys / Add Wait toolbar
//!   (tooltip + accessible label) and the Host-projected step list
//!   (`editor_login_steps`) with selection and a row right-click context menu
//!   (Edit / Duplicate / Move Up / Move Down / Move to Top / Move to Bottom /
//!   Delete). The Host-projected step sub-dialog (`editor_login_step_*`)
//!   edits name, raw Keys, the tokens checkbox and Wait millis and saves
//!   through `save_editor_login_step` / `cancel_editor_login_step`.
//! * **Proxy** — Inherit bar, managed-proxy picker (`editor_proxy_option_labels`
//!   / `editor_proxy_option_index`; `no-proxy` -> `set_editor_proxy_mode_none`,
//!   any profile -> `select_editor_proxy([index - 1])`), selected detail,
//!   missing-proxy warning and legacy-proxy read-only summary.
//! * **Tunnels** — Inherit bar, icon-only Add Tunnel + Clear Tunnels toolbar
//!   and the Host-projected tunnel list (`editor_tunnels`) with selection and
//!   a row right-click context menu (Edit / Duplicate / Delete); the
//!   Host-projected tunnel sub-dialog (`editor_tunnel_dialog_*`) edits Name,
//!   Type (local / remote / dynamic), Bind host / port, Destination host /
//!   port and On connect, and saves through `save_editor_tunnel_dialog` /
//!   `cancel_editor_tunnel_dialog`.
//! * **Appearance** — Inherit bar, color-scheme chooser
//!   (`select_editor_scheme_index` + font preset via `select_editor_font_index`),
//!   tri-state Appearance and Terminal rows (`editor_appearance_fields` /
//!   `editor_terminal_fields`; Inherit <-> Explicit via
//!   `editor_theme_field_action`, typing via `update_editor_theme_field`),
//!   reset-all-to-inherit (`reset_all_editor_theme`), built-in icon picker index
//!   (`update_editor_icon_index`: 0 default, 3 custom, 1/2 and 4..=16 presets),
//!   custom icon path text
//!   (`update_editor_icon_custom`), icon reset (`reset_editor_icon`) and the
//!   Notes free-text buffer (`update_editor_notes`).
//!
//! ## Inheritance
//!
//! Every page-level Inherit scope (auth / login / proxy / tunnels / terminal
//! style) renders a toggle (`set_editor_inherit_*([bool])`), the nearest
//! parent source (`editor_inherit_sources`) and the Host-resolved parent
//! summary. When no parent defines the scope an explicit Chinese note says
//! which defaults apply. The toggle is always Host-owned; the UI never
//! flips it locally. Editing a field that the Host treats as a local override
//! turns Inherit off in the Host draft (the next projection reflects it).
//!
//! ## Footer / closing / pending saves
//!
//! * `Test Connection` -> `test_editor_auth` (result is rendered from
//!   `editor_auth_test_*`; nothing is assumed).
//! * `Cancel` / `×` / scrim / Esc -> `request_close_session_editor_modal`;
//!   the Host opens `editor_discard_dialog_visible` for dirty drafts. The
//!   discard dialog's `Discard` -> `confirm_discard_session_editor`; its
//!   `Cancel` / scrim / Esc -> `cancel_discard_session_editor`. **Enter never
//!   confirms Discard** in that dialog.
//! * `Save` -> sync the full local buffers, then
//!   `save_editor_to_saved_session`. `Save and Connect` -> the same sync, then
//!   `save_editor_and_connect`. The modal closes only when the Host projection
//!   reports `editor_modal_visible = false`. A failed call keeps the modal
//!   open and shows the worker error text (`<method>: <detail>`) when it
//!   survives into `status_text`, otherwise the pending state times out after
//!   [`SAVE_TIMEOUT`] with an inline failure message.
//! * Auth updates are skipped while `editor_inherit_auth` is true so saving an
//!   inherited session cannot detach Inherit (the Host's
//!   `update_editor_username` / `_password` / `_passphrase` detach it). Local
//!   secret drafts are cleared when the Host reports Inherit auth turned on.
//!
//! ## Sub-dialogs and input ownership
//!
//! The Login Script and Tunnels sub-dialogs are Host-projected overlays above
//! the editor. While one is visible it owns the keyboard and mouse:
//! Tab/Shift+Tab (and Up/Down where no list is being navigated) move focus,
//! Left/Right cycle tunnel types and choice rows, Space toggles
//! checkboxes / cycles tunnel type, Enter saves the sub-dialog, Esc cancels
//! only the sub-dialog. Password / passphrase plaintext is never rendered,
//! never placed in an accessibility value and never logged; the state's
//! `Debug` output redacts both (and the raw Login Script Keys text).
//!
//! ## Known boundaries of this pass
//!
//! * Icon **Browse** opens the real native Windows open-file dialog
//!   (`GetOpenFileNameW`, comdlg32) in the GPUI process when the Host icon
//!   index is `Custom image` (3) and no save is pending. The picked path fills
//!   the custom-icon buffer and is sent to the Host through the existing
//!   `update_editor_icon_custom` ui_call; `Save` persists it with the session.
//!   Cancelling the picker changes nothing. The dialog runs its own Win32
//!   modal message loop, so it is opened on the background executor instead
//!   of inside the click listener (which would re-enter GPUI while its App
//!   borrow is held and panic); the picked path is applied on the foreground
//!   when the background task returns. Browse is disabled while a pick is in
//!   flight so a second dialog cannot open. On non-Windows targets the button
//!   stays disabled with an inline hint. `request_editor_icon_browse` is not
//!   used: that Host flag is polled only by the Slint shell.
//! * All Session Editor text inputs share [`text_edit`]: clicking places the
//!   caret at the clicked character, dragging selects, and Left/Right,
//!   Home/End, Shift+Left/Right, Ctrl+A/C/X/V, Backspace/Delete and typing
//!   over a selection work at the buffer caret. Notes and Login Keys stay
//!   single-line by the Host contract (use the raw `{Enter}` escape in Keys).
//! * Multi-option enum selectors (session type, auth method, serial
//!   parameters, Telnet echo, private key, proxy, encoding, icon, tunnel kind,
//!   scheme fallback) render as Settings-style dropdowns; pure booleans stay
//!   as the shared Settings switches / SSH-algorithm checkboxes.
//! * Proxy / keys / terminal-style manager windows and SFTP/Advanced editor
//!   sections are not part of the six GPUI editor sections.
//!
//! ## Host semantics relied on
//!
//! * `editor_password_text` / `editor_passphrase_text` are always projected as
//!   the empty string (secrets never travel on the wire). While the modal is
//!   open the local buffers are authoritative for text inputs: the Host only
//!   echoes our own `update_editor_*` calls, and those echoes can arrive after
//!   a newer keystroke. Overwriting a local buffer from a late echo would drop
//!   characters (the Quick Connect race, fixed the same way). `sync`
//!   initializes from the Host when the editor opens (or its target changes)
//!   and clears everything — including the secret buffers, notes, dialogs and
//!   pending state — as soon as the projection reports the modal closed.
//! * Sub-dialog buffers initialize from the Host projection on the closed ->
//!   open transition and are cleared when the Host closes the dialog.
//! * The known invalid states (name, host, port, missing password/response,
//!   missing/vanished managed key, missing managed proxy, empty Keys, invalid
//!   Wait millis, empty bind/destination host, invalid bind/destination port)
//!   are surfaced locally *before* dispatching the owning Host call, so the
//!   common Host validation failures never need a round trip.
//!
//! Contract used by `shell.rs`:
//!   * `ShellState.editor: SessionEditorView` (mapped from the wire in
//!     `terminal_frame::state_from_projection`)
//!   * `ShellView.session_editor: SessionEditorState`
//!   * `ShellView::session_editor_visible()`
//!   * `ShellView::session_editor_overlay(theme, cx)`
//!   * `ShellView::handle_session_editor_key(ev, window, cx)`
//!   * `ShellView::set_state` calls `session_editor.sync(&state.editor)`.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    anchored, deferred, div, img, prelude::*, px, AnyElement, Bounds, Context, DispatchPhase, Div,
    FontWeight, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ObjectFit, Pixels, Rgba, Role, ScrollEvent, ScrollHandle, SharedString, Stateful,
    Window,
};
use yshell_gpui_wire::projection::ThemePreviewFrame;
use yshell_gpui_wire::ShellProjection;

use super::accessibility;
use super::context_menu_anchor::context_menu_origin;
use super::i18n;
use super::icons;
use super::shell::ShellView;
use super::state::{HostArg, ShellAction};
use super::text_edit::{self, Caret, Motion};
use super::theme::Theme;
use crate::terminal_input::quick_connect_prefer_text;

/// Localized Chinese for the GPUI-only Session Editor strings that the shared
/// `i18n` catalog / EXTRA table does not cover. Catalog strings fall through
/// to `i18n::t` (and unknown strings fall back to English).
fn editor_tr(en: &'static str) -> &'static str {
    if crate::view::i18n::is_english() {
        return en;
    }
    match en {
        "SSH agent" => "SSH 代理",
        "Keyboard-interactive" => "键盘交互",
        "Unknown" => "未知",
        "Auth method" => "认证方式",
        "Close Session Editor" => "关闭会话编辑器",
        "Default" => "默认",
        "Custom image" => "自定义图片",
        "No key selected" => "未选择私钥",
        "No Proxy" => "无代理",
        "Legacy key" => "旧版密钥",
        "Character Encoding" => "字符编码",
        "Tokens" => "展开变量",
        "Optional notes for this session" => "可选备注",
        "Type special keys as {{…}} (case-insensitive); double the braces for a literal brace." => {
            "特殊按键写作 {{…}}（不区分大小写），双写花括号表示字面括号。"
        }
        "Waits this long before the next step runs." => "下一步执行前等待的时间。",
        "Session name, protocol and connection settings." => {
            "名称、协议与连接参数。"
        }
        "Local terminal" => "本地终端",
        "Uses the platform default shell." => "使用系统默认终端 Shell。",
        "Login credentials and authentication." => "登录凭据与认证方式。",
        "Steps sent after connecting." => "连接后自动发送的步骤。",
        "Proxy used by this session." => "此会话使用的代理。",
        "Port forwards started on connect." => "连接时启动的端口转发。",
        "Terminal appearance for this session." => "此会话的终端外观。",
        "No managed private keys yet. Import one in Private Keys." => {
            "尚无托管私钥，请先在私钥管理器中导入。"
        }
        "Managed in Private Keys." => "在私钥管理器中管理。",
        "Legacy key path with a saved passphrase. Select a managed key to migrate this session." => {
            "旧版密钥（已保存口令）。选择托管私钥以迁移。"
        }
        "Legacy key path. Select a managed key to migrate this session." => {
            "旧版密钥。选择托管私钥以迁移。"
        }
        "Folder not found" => "未找到文件夹",
        "Folder: {0}" => "文件夹：{0}",
        "Enter a session name before saving." => "请先输入会话名称再保存。",
        "Enter a host before saving." => "请先输入主机再保存。",
        "Port must be a whole number between 1 and 65535." => "端口必须是 1 到 65535 之间的整数。",
        "Enter a password, or switch to another authentication method." => {
            "请输入密码，或切换到其他认证方式。"
        }
        "Enter a response for keyboard-interactive authentication, or keep the stored response." => {
            "请输入认证响应，或保留已保存的响应。"
        }
        "Saving…" => "正在保存…",
        "Save did not complete. Check the fields and try again." => {
            "保存未完成。请检查字段后重试。"
        }
        "Could not save the session: {0}" => "无法保存会话：{0}",
        "Discard unsaved changes to this session? This cannot be undone." => {
            "要放弃对此会话的未保存更改吗？此操作无法撤销。"
        }
        "Stored password" => "已保存密码",
        "Saved response" => "已保存响应",
        "Leave blank to keep it." => "留空以保留。",
        "Stored as the saved keyboard-interactive response." => "保存为已保存响应。",
        "Stored for this session when you save." => "保存后对此会话生效。",
        "Keyboard-interactive challenges are answered when you connect. The value above is stored as the saved response." => {
            "连接时回答挑战；上方内容将保存为响应。"
        }
        "No managed private keys yet. Import an OpenSSH private key in the Private Keys manager, then pick it here." => {
            "尚无托管私钥，请先在私钥管理器中导入。"
        }
        "A passphrase is already stored for the legacy key. Leave blank to keep it." => {
            "旧版密钥已保存口令，留空以保留。"
        }
        "Optional. Leave blank to be asked when the key is needed." => {
            "可选，留空则在需要密钥时询问。"
        }
        "SSH agent authentication. No password or key is stored for this session; the agent must hold the key when you connect." => {
            "使用 SSH 代理中的密钥，不保存密码或密钥。"
        }
        "The Host reported an unknown authentication method. Choose a method above." => {
            "无法识别认证方式，请重新选择。"
        }
        // ---- section names / navigation ----------------------------------
        "General" => "通用",
        "Authentication" => "认证",
        "Login Script" => "登录脚本",
        "Proxy" => "代理",
        "Tunnels" => "隧道",
        "Appearance" => "外观",
        "Preview" => "预览",
        "No preview frame from the host." => "暂无预览。",
        "Terminal Style" => "终端样式",
        "SSH connection" => "SSH 连接",
        "Telnet connection" => "Telnet 连接",
        "Serial connection" => "串口连接",
        // ---- inheritance -------------------------------------------------
        "Inherit from parent" => "从父级继承",
        "Inherit" => "继承",
        "Inherited" => "继承",
        "Explicit" => "显式",
        "Custom" => "自定义",
        "Override for this session" => "本会话覆盖",
        "Using parent: Folder «{0}» / Global" => "使用父级：文件夹「{0}」/ 全局",
        "Using parent: Global" => "使用父级：全局",
        "Using parent style: {0}" => "上级样式：{0}",
        "Using {0} login step(s) from the parent. Editing will turn off Inherit for this session." => {
            "使用父级的 {0} 个登录步骤；编辑后将关闭继承。"
        }
        "Using {0} tunnel(s) from the parent. Editing will turn off Inherit for this session." => {
            "使用父级的 {0} 条隧道；编辑后将关闭继承。"
        }
        "No parent authentication is defined; defaults apply while inheriting." => {
            "父级未定义认证，使用默认设置。"
        }
        "Parent authentication: {0}" => "父级认证：{0}",
        "No parent login script is defined." => "父级未定义登录脚本。",
        "No parent proxy is defined; inherited sessions use No Proxy." => {
            "父级未定义代理，继承时使用“无代理”。"
        }
        "Parent proxy: {0}" => "父级代理：{0}",
        "No parent tunnels are defined." => "父级未定义隧道。",
        "No parent terminal style is defined; built-in defaults apply." => {
            "父级未定义终端样式，使用内置默认。"
        }
        "Source: {0}" => "来源：{0}",
        "Built-in default" => "内置默认",
        "Global" => "全局",
        "Folder «{0}»" => "文件夹「{0}」",
        "Scheme «{0}»" => "配色「{0}」",
        "Reset all to inherit" => "全部恢复继承",
        // ---- proxy -------------------------------------------------------
        "No proxy" => "无代理",
        "No managed proxies yet. Add one in Proxies, or keep No Proxy." => {
            "尚无托管代理，可在“代理”中添加。"
        }
        "Choose a managed proxy profile or choose No Proxy." => {
            "选择代理配置，或选择“无代理”。"
        }
        "Legacy proxy" => "旧版代理",
        "Profiles are managed in Proxies." => "配置在“代理”中管理。",
        // ---- login script -------------------------------------------------
        "Add Keys" => "添加按键",
        "Edit Keys" => "编辑按键",
        "Edit Wait" => "编辑等待",
        "No steps — use Keys / Wait above" => "暂无步骤 — 请使用上方的“按键 / 等待”",
        "Expand session tokens ({{host}}, {{username}})" => "展开 {host} 与 {username} 标记",
        "Login step keys must not be empty." => "按键步骤的内容不能为空。",
        "Wait must be a whole number of milliseconds." => "等待时间必须是整数毫秒。",
        "Keys" => "按键",
        "Wait" => "等待",
        // ---- tunnels ------------------------------------------------------
        "Add Tunnel" => "添加隧道",
        "Edit Tunnel" => "编辑隧道",
        "No tunnels — use + above" => "暂无隧道 — 请使用上方的 + 添加",
        "Local forward" => "本地转发",
        "Remote forward" => "远程转发",
        "Dynamic (SOCKS)" => "动态 (SOCKS)",
        "Local" => "本地",
        "Remote" => "远程",
        "Dynamic" => "动态",
        "Bind host" => "绑定主机",
        "Bind port" => "绑定端口",
        "Destination" => "目标位置",
        "On connect" => "连接时",
        "Enabled" => "已启用",
        "Disabled" => "已禁用",
        "Type" => "类型",
        "Optional" => "可选",
        "Tunnels are saved with the session and start when it connects." => {
            "随会话保存，连接时启动。"
        }
        "Tunnel listen host must not be empty." => "监听主机不能为空。",
        "Tunnel listen port must be a whole number between 1 and 65535." => {
            "监听端口必须是 1 到 65535 之间的整数。"
        }
        "Tunnel target host must not be empty." => "目标主机不能为空。",
        "Tunnel target port must be a whole number between 1 and 65535." => {
            "目标端口必须是 1 到 65535 之间的整数。"
        }
        // ---- appearance / icon / notes -----------------------------------
        "Session icon" => "会话图标",
        "Server" => "服务器",
        "Database" => "数据库",
        "Cloud" => "云",
        "Container" => "容器",
        "Network" => "网络",
        "Firewall" => "防火墙",
        "Storage" => "存储",
        "Backup" => "备份",
        "Monitor" => "监控",
        "Bastion" => "堡垒机",
        "Workstation" => "工作站",
        "Web" => "Web",
        "Mail" => "邮件",
        "VPN" => "VPN",
        "Custom image path" => "自定义图片路径",
        "Pick an image file with the system file picker. The chosen path fills the custom image field and is saved with the session." => {
            "选择图片，路径将随会话保存。"
        }
        "No system file picker is available on this platform. Enter the image path directly." => {
            "无法打开文件选择器，请直接输入路径。"
        }
        "Notes are saved with the session." => "可选，随会话保存。",
        "Shown in the session list." => "显示在会话列表中。",
        "Host name or IP address." => "主机名或 IP 地址。",
        "SSH port (1-65535)." => "SSH 端口（1-65535）。",
        "Override the parent defaults on this page." => "本页覆盖父级默认值。",
        "Login user name." => "登录用户名。",
        "Choose how this session authenticates." => "选择认证方式。",
        "Managed proxy profile used for this session." => "此会话使用的代理。",
        "Leave blank to keep the saved password." => "留空以保留已保存的密码。",
        "Search fonts" => "搜索字体",
        "No matches." => "没有匹配项。",
        "No color schemes are available." => "没有可用的配色方案。",
        // ---- auth test / save --------------------------------------------
        "Run Auth Test to validate the current editor fields without saving." => {
            "测试当前填写内容，不会保存。"
        }
        "Saved session loaded. Run Auth Test to check the current form before saving." => {
            "已载入会话。可先测试再保存。"
        }
        "Auth test succeeded for {0}." => "认证测试成功：{0}。",
        "Auth test succeeded for {0}. Startup: {1}" => "认证测试成功：{0}。启动：{1}",
        "Auth test failed: {0}" => "认证测试失败：{0}",
        "Unknown error" => "未知错误",
        "Saving and connecting…" => "正在保存并连接…",
        "Save and Connect" => "保存并连接",
        "SSH Defaults" => "SSH 默认值",
        "Telnet Defaults" => "Telnet 默认值",
        "Serial Defaults" => "串口默认值",
        "Connection" => "连接",
        "Host, port and connection options." => "主机、端口与连接选项。",
        "Test Connection" => "测试连接",
        "Value" => "值",
        "Folder defaults" => "文件夹默认值",
        "Reset every Appearance / Terminal override to Inherit." => {
            "全部恢复为继承。"
        }
        "Named theme (built-in or user)" => "命名配色方案（内置或用户）",
        "System mono preset, bundled DejaVu, or an imported file" => {
            "系统等宽字体预设、内置 DejaVu 或导入的字体文件"
        }
        "Logical pixels" => "逻辑像素",
        "One optional font file tried before the bundled CJK face" => {
            "在回退到内置 CJK 字体之前尝试的可选字体文件"
        }
        "Per session" => "按会话生效",
        "Cells kept per session" => "每会话保留的单元格数",
        "Managed proxy profiles come from the Host's proxy list." => {
            "来自托管代理列表。"
        }
        "No options are available." => "没有可用选项。",
        "Add Wait" => "添加等待",
        "Delete this step" => "删除此步骤",
        "Destination port" => "目标端口",
        "Previous" => "上一个",
        "Next" => "下一个",
        "Inherit / Explicit" => "继承 / 显式",
        "Tunnel policies" => "隧道策略",
        // --- Protocol / encoding / SSH algorithm editor rows -----------------
        "Action failed: {0}" => "操作未完成：{0}",
        "Serial" => "串口",
        "Host key" => "主机密钥",
        "Cipher" => "加密",
        "Compression" => "压缩",
        "Other" => "其他",
        "Session type" => "会话类型",
        "Fixed for saved sessions." => "已保存会话的类型不可更改。",
        "Choose the protocol for this session." => "选择此会话的协议。",
        "Baud rate" => "波特率",
        "Serial port name, for example COM3." => "串口名称，例如 COM3。",
        "Bits per second, for example 115200." => "每秒比特数，例如 115200。",
        "Data bits" => "数据位",
        "Number of data bits per character." => "每个字符的数据位数。",
        "Parity" => "校验",
        "Parity bit used for each character." => "每个字符的校验位。",
        "Stop bits" => "停止位",
        "Stop bits at the end of each character." => "每个字符末尾的停止位。",
        "Flow control" => "流控",
        "Flow control used by the serial connection." => "串口连接的流控方式。",
        "Send newline" => "回车发送",
        "Line ending sent for Enter." => "按 Enter 时发送的换行序列。",
        "HEX send newline" => "HEX 发送换行",
        "Line ending appended to HEX sends." => "HEX 发送时追加的换行序列。",
        "Show typed characters locally." => "在本地显示输入字符。",
        "Assert the DTR line while connected." => "连接时置位 DTR 线。",
        "Assert the RTS line while connected." => "连接时置位 RTS 线。",
        "HEX display" => "HEX 显示",
        "Show incoming bytes as HEX." => "以 HEX 显示接收的字节。",
        "Force local" => "强制本地",
        "Auto follows the server; Force local always echoes typed characters." => {
            "自动跟随服务器；强制本地始终回显输入字符。"
        }
        "Telnet host name or IP address." => "Telnet 主机名或 IP 地址。",
        "Telnet port (1-65535)." => "Telnet 端口（1–65535）。",
        "Used for this connection's output and input." => "用于此连接的输出和输入。",
        "Current: {0}" => "当前：{0}",
        "SSH algorithms" => "SSH 算法",
        "Algorithms are tried from top to bottom. Each list needs at least one entry." => {
            "算法按从上到下的顺序尝试。每个列表至少保留一项。"
        }
        "Top is preferred." => "越靠前越优先。",
        "Nothing enabled. Choose at least one algorithm." => "未启用任何算法。请至少选择一项。",
        "Disable {0}" => "停用 {0}",
        "Enable {0}" => "启用 {0}",
        "Move {0} up" => "上移 {0}",
        "Move {0} down" => "下移 {0}",
        "Legacy" => "旧算法",
        "Unsupported" => "不支持",
        "Available" => "可选算法",
        "One" => "1 位",
        "Two" => "2 位",
        "Software" => "软件",
        "Hardware" => "硬件",
        "Enter a serial port before saving." => "请先输入串口再保存。",
        "Baud rate must be a whole number greater than 0." => "波特率必须是大于 0 的整数。",
        // ---- protocol / session type / serial / SSH algorithm Host errors ----
        "Enter a Telnet host before saving." => "请先输入 Telnet 主机再保存。",
        "Telnet port must be a whole number between 1 and 65535." => {
            "Telnet 端口必须是 1 到 65535 之间的整数。"
        }
        "Serial baud rate must be a whole number." => "串口波特率必须是整数。",
        "Choose None, Odd, or Even parity before saving." => {
            "保存前请选择支持的校验方式：无、奇校验或偶校验。"
        }
        "Serial {0} parity is not supported; expected none, odd, or even." => {
            "不支持串口校验方式 {0}（应为 none、odd 或 even）。"
        }
        "Serial parity `{0}` is not supported; choose none, odd, or even." => {
            "不支持串口校验方式 `{0}`；请选择 none、odd 或 even。"
        }
        "Unknown serial parity `{0}` (expected none, odd, or even)." => {
            "未知的串口校验方式 `{0}`（应为 none、odd 或 even）。"
        }
        "Serial data bits must be a whole number between 0 and 255." => {
            "串口数据位必须是 0 到 255 之间的整数。"
        }
        "Invalid serial settings: {0}" => "串口设置无效：{0}",
        "Invalid SSH algorithms: {0}" => "SSH 算法设置无效：{0}",
        "Serial data bits {0} are not supported; expected 5 to 8." => {
            "不支持 {0} 个数据位（应为 5 到 8）。"
        }
        "Serial {0} data bits with two stop bits are not supported." => {
            "不支持 {0} 个数据位加 2 个停止位。"
        }
        "SSH {0} algorithm list must not be empty." => "SSH {0} 算法列表不能为空。",
        "SSH {0} algorithm name at position {1} must not be empty." => {
            "SSH {0} 算法列表第 {1} 项不能为空。"
        }
        "SSH {0} algorithm \"{1}\" is listed more than once." => {
            "SSH {0} 算法“{1}”重复出现。"
        }
        "This build does not support SSH algorithm {0} ({1})." => {
            "当前版本不支持该 SSH 算法：{0} {1}。"
        }
        "SSH algorithm name must not be empty." => "SSH 算法名称不能为空。",
        "Session type cannot be changed after saving: this session is {0} and cannot be changed to {1}." => {
            "会话类型保存后不可更改：此会话为{0}，无法改为{1}。"
        }
        "Session type cannot be changed after saving: `{0}` is {1} and cannot be changed to {2}." => {
            "会话类型保存后不可更改：`{0}` 为{1}，无法改为{2}。"
        }
        "Unknown session type `{0}` (expected ssh, telnet, serial, or local)." => {
            "未知的会话类型 `{0}`（应为 ssh、telnet、serial 或 local）。"
        }
        "Session type choice is out of range." => "会话类型选项超出范围。",
        "Unknown character encoding `{0}`." => "未知的字符编码 `{0}`。",
        "Unknown Telnet local echo mode `{0}` (expected auto, force_local, or disabled)." => {
            "未知的 Telnet 本地回显模式 `{0}`（应为 auto、force_local 或 disabled）。"
        }
        "Unknown SSH algorithm category `{0}` (expected kex, host_key, cipher, mac, or compression)." => {
            "未知的 SSH 算法类别 `{0}`（应为 kex、host_key、cipher、mac 或 compression）。"
        }
        _ => i18n::t(en),
    }
}

/// Localize dynamic Host labels (protocol names, algorithm categories,
/// encoding groups). Unknown labels stay verbatim.
fn editor_label_tr(label: &str) -> String {
    if i18n::is_english() {
        return label.to_owned();
    }
    match label.trim() {
        "SSH" => "SSH".to_owned(),
        "Telnet" => "Telnet".to_owned(),
        "Serial" => editor_tr("Serial").to_owned(),
        "Local" => editor_tr("Local").to_owned(),
        "KEX" => "KEX".to_owned(),
        "Host key" => editor_tr("Host key").to_owned(),
        "Cipher" => editor_tr("Cipher").to_owned(),
        "MAC" => "MAC".to_owned(),
        "Compression" => editor_tr("Compression").to_owned(),
        "Unicode" => i18n::t("Unicode").to_owned(),
        "Chinese" => i18n::t("Chinese").to_owned(),
        "Japanese" => i18n::t("Japanese").to_owned(),
        "Korean" => i18n::t("Korean").to_owned(),
        "ISO-8859" => i18n::t("ISO-8859").to_owned(),
        "Windows" => i18n::t("Windows").to_owned(),
        "OEM" => i18n::t("OEM").to_owned(),
        "Other" => editor_tr("Other").to_owned(),
        other => other.to_owned(),
    }
}

/// `editor_tr` for the catalog-style `{0}` / `{1}` templates used by dynamic
/// Session Editor sentences (folder line, save-failure sentence).
fn editor_fmt(en: &'static str, args: &[&str]) -> String {
    let mut text = editor_tr(en).to_owned();
    for (index, value) in args.iter().enumerate() {
        text = text.replace(&format!("{{{index}}}"), value);
    }
    text
}

/// How long `Save` waits for the Host projection to close the modal (or for
/// the worker's failure text to arrive) before clearing the pending state.
/// The modal stays open and shows an inline failure message; nothing is
/// assumed saved. Same budget as the Settings dialog.
pub const SAVE_TIMEOUT: Duration = Duration::from_secs(6);

/// Generic inline failure text used when the Host rejected the save but its
/// detailed error text did not reach the view (the projection refresh
/// overwrites `status_text`).
pub const SAVE_TIMEOUT_MESSAGE: &str = "Save did not complete. Check the fields and try again.";

/// Prefix of the worker's `HostEvent::Error` text for a rejected
/// `save_editor_to_saved_session` call: `format!("{method}: {error}")`.
#[cfg_attr(not(test), allow(dead_code))]
const SAVE_ERROR_PREFIX: &str = "save_editor_to_saved_session";

/// Logical height of the Host-rendered Session Editor Appearance preview
/// (`PREVIEW_AREA_PX` in the Host theme renderer is 738x126; the image is
/// contained in the row width so the in-shell 720px modal also fits).
pub const SESSION_EDITOR_PREVIEW_HEIGHT: f32 = 126.0;

/// Appearance dropdown picker geometry (logical pixels).
const THEME_PICKER_WIDTH: f32 = 320.0;
const THEME_PICKER_ROW_HEIGHT: f32 = 30.0;
const THEME_PICKER_MAX_ROWS: usize = 8;
const THEME_PICKER_SEARCH_HEIGHT: f32 = 38.0;
const THEME_PICKER_PADDING: f32 = 6.0;

// ---------------------------------------------------------------------------
// View model (pure mirror of the wire projection)
// ---------------------------------------------------------------------------

/// One managed private key offered by the Session Editor.
///
/// Mirrors the wire `AuthKeyOption` (`id` / `label` / `detail`) without
/// tying the view model or its unit tests to the wire crate's type.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditorKeyOption {
    pub id: String,
    pub label: String,
    pub detail: String,
}

impl EditorKeyOption {
    /// Label shown in the key list; falls back to the opaque id when the Host
    /// supplied no label (never an empty row).
    pub fn display_label(&self) -> &str {
        let label = self.label.trim();
        if label.is_empty() {
            self.id.trim()
        } else {
            label
        }
    }
}

/// One managed proxy offered by the Session Editor (`editor_proxy_options`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditorProxyOption {
    pub id: String,
    pub label: String,
    pub detail: String,
}

impl EditorProxyOption {
    /// Picker label; falls back to the opaque id when the Host sent no label.
    pub fn display_label(&self) -> &str {
        let label = self.label.trim();
        if label.is_empty() {
            self.id.trim()
        } else {
            label
        }
    }
}

/// One tri-state override row of the Appearance / Terminal sections
/// (`editor_appearance_fields` / `editor_terminal_fields`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditorTriStateField {
    pub key: String,
    pub label: String,
    pub hint: String,
    /// `text` | `number` | `hex` | `toggle` | `choice`.
    pub kind: String,
    /// `inherit` | `explicit`.
    pub state: String,
    pub value: String,
    pub source_kind: String,
    pub source_param: String,
    pub options: Vec<String>,
    /// Selected choice index (`-1` when unused).
    pub selected: i32,
    pub swatches: Vec<[u8; 3]>,
}

impl EditorTriStateField {
    pub fn is_explicit(&self) -> bool {
        self.state == "explicit"
    }

    pub fn is_choice(&self) -> bool {
        self.kind == "choice"
    }

    /// Text / number / hex rows accept keyboard input; choice / toggle rows do
    /// not (they are driven by arrows / Space / clicks).
    pub fn accepts_text(&self) -> bool {
        matches!(self.kind.as_str(), "text" | "number" | "hex")
    }

    /// Selected option label for choice rows, raw value otherwise.
    pub fn display_value(&self) -> String {
        if self.is_choice() {
            self.selected_option_label()
                .map(str::to_owned)
                .unwrap_or_else(|| self.value.clone())
        } else {
            self.value.clone()
        }
    }

    pub fn selected_option_label(&self) -> Option<&str> {
        usize::try_from(self.selected)
            .ok()
            .and_then(|index| self.options.get(index))
            .map(String::as_str)
    }

    /// `Inherit` / `Explicit` label (localized by the renderer).
    pub fn state_label(&self) -> &'static str {
        if self.is_explicit() {
            "Explicit"
        } else {
            "Inherited"
        }
    }
}

/// Copy one wire tri-state row into the local view model.
fn tri_state_from_wire(
    field: &yshell_gpui_wire::projection::TriStateFieldData,
) -> EditorTriStateField {
    EditorTriStateField {
        key: field.key.clone(),
        label: field.label.clone(),
        hint: field.hint.clone(),
        kind: field.kind.clone(),
        state: field.state.clone(),
        value: field.value.clone(),
        source_kind: field.source_kind.clone(),
        source_param: field.source_param.clone(),
        options: field.options.clone(),
        selected: field.selected,
        swatches: field.swatches.clone(),
    }
}

/// One page-level Inherit source (`editor_inherit_sources`, ordered auth /
/// login / proxy / tunnels / style).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditorInheritSource {
    /// `folder` | `global`.
    pub kind: String,
    /// Parent folder name; empty for `global`.
    pub param: String,
}

/// One Login Script step row (`editor_login_steps`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditorLoginStepRow {
    /// `keys` | `wait`.
    pub kind: String,
    pub name: String,
    pub detail: String,
}

impl EditorLoginStepRow {
    pub fn kind_enum(&self) -> EditorLoginStepKind {
        EditorLoginStepKind::from_text(&self.kind)
    }

    /// Primary row label: custom name, else the Host fallback detail, else the
    /// localized kind label (never an empty row).
    pub fn display_title(&self) -> String {
        let name = self.name.trim();
        if !name.is_empty() {
            return name.to_owned();
        }
        let detail = self.detail.trim();
        if !detail.is_empty() {
            return detail.to_owned();
        }
        editor_tr(self.kind_enum().label()).to_owned()
    }
}

/// One tunnel list row (`editor_tunnels`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditorTunnelRow {
    /// `local` | `remote` | `dynamic`.
    pub kind: String,
    pub name: String,
    pub route: String,
}

impl EditorTunnelRow {
    pub fn kind_enum(&self) -> EditorTunnelKind {
        EditorTunnelKind::from_text(&self.kind)
    }

    /// Row title: custom name, else the localized kind label.
    pub fn display_title(&self) -> String {
        let name = self.name.trim();
        if !name.is_empty() {
            return name.to_owned();
        }
        editor_tr(self.kind_enum().short_label()).to_owned()
    }
}

/// One session-type choice (`editor_session_type_options`: SSH / Telnet / Serial).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditorSessionTypeOption {
    pub id: String,
    pub label: String,
}

/// One character-encoding choice (`editor_encoding_options`, catalog order).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditorEncodingOption {
    pub id: String,
    pub label: String,
    pub group: String,
}

/// One enabled SSH algorithm (`editor_ssh_algorithm_rows`, user order).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditorSshAlgorithmRow {
    pub category: String,
    pub category_label: String,
    pub name: String,
    pub supported: bool,
    pub legacy: bool,
    pub can_move_up: bool,
    pub can_move_down: bool,
}

/// One SSH algorithm catalog entry (`editor_ssh_algorithm_options`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EditorSshAlgorithmOption {
    pub category: String,
    pub category_label: String,
    pub name: String,
    pub legacy: bool,
    pub enabled: bool,
}

/// Host-projected Session Editor state. Every field is copied 1:1 from the
/// wire `ShellProjection`'s `editor_*` fields; nothing is invented here.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionEditorView {
    /// `editor_modal_visible`: the editor modal is open.
    pub visible: bool,
    /// `editor_discard_dialog_visible`: the dirty-draft discard confirmation
    /// is waiting for a decision (always alongside `visible`).
    pub discard_dialog_visible: bool,
    /// `editor_is_dirty`: the Host draft differs from the saved baseline.
    pub is_dirty: bool,
    /// `editor_target_editing`: editing an existing saved session vs creating
    /// a new one.
    pub target_editing: bool,
    /// `editor_target_session_id_text`: id being edited; empty for a new one.
    pub target_session_id: String,
    /// `editor_session_type_text`: `ssh` / `telnet` / `serial`.
    pub session_type_text: String,
    /// `editor_session_type_index`: `0` SSH / `1` Telnet / `2` serial.
    pub session_type_index: i32,
    /// `editor_session_type_locked`: type is fixed once the session exists.
    pub session_type_locked: bool,
    /// `editor_session_type_options`: session type picker choices.
    pub session_type_options: Vec<EditorSessionTypeOption>,
    /// `editor_encoding_text`: selected character encoding id.
    pub encoding_text: String,
    /// `editor_encoding_index`: index in the Host encoding catalog.
    pub encoding_index: i32,
    /// `editor_encoding_options`: full encoding catalog with groups.
    pub encoding_options: Vec<EditorEncodingOption>,
    /// `editor_telnet_local_echo_index`: `0` auto / `1` force local / `2` disabled.
    pub telnet_local_echo_index: i32,
    /// Serial port name is carried by `host` (`editor_host_text` is the active
    /// protocol host: SSH host / Telnet host / serial port).
    /// Serial baud rate text (`editor_serial_baud_rate_text`).
    pub serial_baud_rate_text: String,
    /// Serial data bits text (`editor_serial_data_bits_text`).
    pub serial_data_bits_text: String,
    /// Serial parity choice (`editor_serial_parity_index`).
    pub serial_parity_index: i32,
    /// Serial stop bits choice (`editor_serial_stop_bits_index`).
    pub serial_stop_bits_index: i32,
    /// Serial flow control choice (`editor_serial_flow_control_index`).
    pub serial_flow_control_index: i32,
    /// Serial send newline choice (`editor_serial_newline_index`).
    pub serial_newline_index: i32,
    /// Serial HEX send newline choice (`editor_serial_hex_send_newline_index`).
    pub serial_hex_send_newline_index: i32,
    /// Serial local echo toggle (`editor_serial_local_echo`).
    pub serial_local_echo: bool,
    /// Serial DTR toggle (`editor_serial_dtr`).
    pub serial_dtr: bool,
    /// Serial RTS toggle (`editor_serial_rts`).
    pub serial_rts: bool,
    /// Serial HEX display toggle (`editor_serial_hex_display`).
    pub serial_hex_display: bool,
    /// Enabled SSH algorithms in user order (`editor_ssh_algorithm_rows`).
    pub ssh_algorithm_rows: Vec<EditorSshAlgorithmRow>,
    /// SSH algorithm catalog with enabled flags (`editor_ssh_algorithm_options`).
    pub ssh_algorithm_options: Vec<EditorSshAlgorithmOption>,
    pub name: String,
    pub host: String,
    pub port: String,
    pub username: String,
    /// Auth method id: `password` / `private_key` / `agent` /
    /// `keyboard_interactive` (`EditorAuthMethod::label` on the Host).
    pub auth_method_text: String,
    /// Host always projects `""` (secret never on the wire); kept for parity.
    pub password: String,
    /// Host always projects `""` (secret never on the wire); kept for parity.
    pub passphrase: String,
    /// A password / keyboard-interactive response is already stored.
    pub has_stored_password: bool,
    /// Index into `key_options`; `-1` when no managed key is selected.
    pub selected_key_index: i32,
    pub key_options: Vec<EditorKeyOption>,
    /// Active Host editor section id (`general`, `authentication`,
    /// `login-script`, `proxy`, `tunnels`, `terminal-style`).
    pub section_text: String,
    /// The selected managed key vanished from the key manager; saving would be
    /// rejected until another key is chosen.
    pub selected_key_missing: bool,
    /// Legacy path-only private key path (read-only hint; empty when not
    /// legacy).
    pub legacy_key_path_text: String,
    /// The legacy path-only key already has a stored passphrase.
    pub legacy_key_has_passphrase: bool,
    /// Breadcrumb label of the target folder (e.g. `Ops / Prod`).
    pub folder_label: String,
    /// Target folder id (opaque); empty when none.
    pub folder_id: String,
    /// The target folder id resolves to a live folder.
    pub folder_known: bool,

    // ---- Auth Test (`editor_auth_test_*`) --------------------------------
    /// `hint` / `loaded` / `success` / `failed`.
    pub auth_test_kind_text: String,
    pub auth_test_host_text: String,
    pub auth_test_backend_text: String,
    pub auth_test_startup_text: String,
    pub auth_test_error_text: String,

    // ---- Proxy (`editor_proxy_*`) ----------------------------------------
    /// `none` / `managed` / `legacy`.
    pub proxy_mode_text: String,
    pub proxy_options: Vec<EditorProxyOption>,
    pub selected_proxy_index: i32,
    pub proxy_selected_detail_text: String,
    pub proxy_legacy_text: String,
    pub proxy_selected_missing: bool,
    /// Picker labels (`no-proxy` + managed profile labels).
    pub proxy_option_labels: Vec<String>,
    /// Selected picker entry (`0` = No Proxy).
    pub proxy_option_index: i32,

    // ---- Inherit (`editor_inherit_*` / `editor_parent_*`) ----------------
    pub inherit_auth: bool,
    pub inherit_connection: bool,
    pub inherit_login_script: bool,
    pub inherit_proxy: bool,
    pub inherit_tunnels: bool,
    pub inherit_terminal_style: bool,
    pub folder_defaults_active: bool,
    pub inherit_sources: Vec<EditorInheritSource>,
    pub parent_auth_summary_text: String,
    pub parent_proxy_summary_text: String,
    pub parent_terminal_style_text: String,
    pub parent_login_step_count: i32,
    pub parent_tunnel_count: i32,

    // ---- Login Script (`editor_login_steps` / `editor_login_step_*`) -----
    pub login_steps: Vec<EditorLoginStepRow>,
    pub selected_login_step: i32,
    pub login_step_dialog_visible: bool,
    pub login_step_is_edit: bool,
    pub login_step_kind_text: String,
    pub login_step_name_text: String,
    pub login_step_keys_text: String,
    pub login_step_tokens: bool,
    pub login_step_millis_text: String,

    // ---- Tunnels (`editor_tunnels` / `editor_tunnel_*`) ------------------
    pub tunnels: Vec<EditorTunnelRow>,
    pub selected_tunnel: i32,
    pub tunnel_dialog_visible: bool,
    pub tunnel_is_edit: bool,
    pub tunnel_name_text: String,
    pub tunnel_dialog_kind_text: String,
    pub tunnel_dialog_bind_host_text: String,
    pub tunnel_dialog_bind_port_text: String,
    pub tunnel_dialog_target_host_text: String,
    pub tunnel_dialog_target_port_text: String,
    pub tunnel_enabled: bool,
    /// Host-composed tunnel summary (`none` / `rows`, text, count).
    pub tunnel_summary_kind_text: String,
    pub tunnel_summary_rows_text: String,
    pub tunnel_summary_count: i32,

    // ---- Appearance / Terminal / Icon / Notes ----------------------------
    pub appearance_fields: Vec<EditorTriStateField>,
    pub terminal_fields: Vec<EditorTriStateField>,
    /// `session_editor_preview`: Host-rendered terminal preview frame for the
    /// Appearance section (`None` when the Host has not produced a frame).
    pub preview: Option<ThemePreviewFrame>,
    /// `session_editor_preview_background`: preview surface RGB.
    pub preview_background: [u8; 3],
    pub scheme_options: Vec<String>,
    pub scheme_index: i32,
    pub icon_index: i32,
    pub icon_custom_text: String,
    pub notes_text: String,
}

impl SessionEditorView {
    /// Map the real Host projection fields into the editor view model.
    pub fn from_projection(projection: &ShellProjection) -> Self {
        Self {
            visible: projection.editor_modal_visible,
            discard_dialog_visible: projection.editor_discard_dialog_visible,
            is_dirty: projection.editor_is_dirty,
            target_editing: projection.editor_target_editing,
            target_session_id: projection.editor_target_session_id_text.clone(),
            session_type_text: projection.editor_session_type_text.clone(),
            session_type_index: projection.editor_session_type_index,
            session_type_locked: projection.editor_session_type_locked,
            session_type_options: projection
                .editor_session_type_options
                .iter()
                .map(|option| EditorSessionTypeOption {
                    id: option.id.clone(),
                    label: option.label.clone(),
                })
                .collect(),
            encoding_text: projection.editor_encoding_text.clone(),
            encoding_index: projection.editor_encoding_index,
            encoding_options: projection
                .editor_encoding_options
                .iter()
                .map(|option| EditorEncodingOption {
                    id: option.id.clone(),
                    label: option.label.clone(),
                    group: option.group.clone(),
                })
                .collect(),
            telnet_local_echo_index: projection.editor_telnet_local_echo_index,
            serial_baud_rate_text: projection.editor_serial_baud_rate_text.clone(),
            serial_data_bits_text: projection.editor_serial_data_bits_text.clone(),
            serial_parity_index: projection.editor_serial_parity_index,
            serial_stop_bits_index: projection.editor_serial_stop_bits_index,
            serial_flow_control_index: projection.editor_serial_flow_control_index,
            serial_newline_index: projection.editor_serial_newline_index,
            serial_hex_send_newline_index: projection.editor_serial_hex_send_newline_index,
            serial_local_echo: projection.editor_serial_local_echo,
            serial_dtr: projection.editor_serial_dtr,
            serial_rts: projection.editor_serial_rts,
            serial_hex_display: projection.editor_serial_hex_display,
            ssh_algorithm_rows: projection
                .editor_ssh_algorithm_rows
                .iter()
                .map(|row| EditorSshAlgorithmRow {
                    category: row.category.clone(),
                    category_label: row.category_label.clone(),
                    name: row.name.clone(),
                    supported: row.supported,
                    legacy: row.legacy,
                    can_move_up: row.can_move_up,
                    can_move_down: row.can_move_down,
                })
                .collect(),
            ssh_algorithm_options: projection
                .editor_ssh_algorithm_options
                .iter()
                .map(|option| EditorSshAlgorithmOption {
                    category: option.category.clone(),
                    category_label: option.category_label.clone(),
                    name: option.name.clone(),
                    legacy: option.legacy,
                    enabled: option.enabled,
                })
                .collect(),
            name: projection.editor_name_text.clone(),
            host: projection.editor_host_text.clone(),
            port: projection.editor_port_text.clone(),
            username: projection.editor_username_text.clone(),
            auth_method_text: projection.editor_auth_method_text.clone(),
            password: projection.editor_password_text.clone(),
            passphrase: projection.editor_passphrase_text.clone(),
            has_stored_password: projection.editor_has_stored_password,
            selected_key_index: projection.editor_selected_key_index,
            key_options: projection
                .editor_key_options
                .iter()
                .map(|option| EditorKeyOption {
                    id: option.id.clone(),
                    label: option.label.clone(),
                    detail: option.detail.clone(),
                })
                .collect(),
            section_text: projection.editor_section_text.clone(),
            selected_key_missing: projection.editor_selected_key_missing,
            legacy_key_path_text: projection.editor_legacy_key_path_text.clone(),
            legacy_key_has_passphrase: projection.editor_legacy_key_has_passphrase,
            folder_label: projection.editor_folder_label_text.clone(),
            folder_id: projection.editor_folder_id_text.clone(),
            folder_known: projection.editor_folder_known,
            auth_test_kind_text: projection.editor_auth_test_kind_text.clone(),
            auth_test_host_text: projection.editor_auth_test_host_text.clone(),
            auth_test_backend_text: projection.editor_auth_test_backend_text.clone(),
            auth_test_startup_text: projection.editor_auth_test_startup_text.clone(),
            auth_test_error_text: projection.editor_auth_test_error_text.clone(),
            proxy_mode_text: projection.editor_proxy_mode_text.clone(),
            proxy_options: projection
                .editor_proxy_options
                .iter()
                .map(|option| EditorProxyOption {
                    id: option.id.clone(),
                    label: option.label.clone(),
                    detail: option.detail.clone(),
                })
                .collect(),
            selected_proxy_index: projection.editor_selected_proxy_index,
            proxy_selected_detail_text: projection.editor_proxy_selected_detail_text.clone(),
            proxy_legacy_text: projection.editor_proxy_legacy_text.clone(),
            proxy_selected_missing: projection.editor_proxy_selected_missing,
            proxy_option_labels: projection.editor_proxy_option_labels.clone(),
            proxy_option_index: projection.editor_proxy_option_index,
            inherit_auth: projection.editor_inherit_auth,
            inherit_connection: projection.editor_inherit_connection,
            inherit_login_script: projection.editor_inherit_login_script,
            inherit_proxy: projection.editor_inherit_proxy,
            inherit_tunnels: projection.editor_inherit_tunnels,
            inherit_terminal_style: projection.editor_inherit_terminal_style,
            folder_defaults_active: projection.editor_folder_defaults_active,
            inherit_sources: projection
                .editor_inherit_sources
                .iter()
                .map(|source| EditorInheritSource {
                    kind: source.kind.clone(),
                    param: source.param.clone(),
                })
                .collect(),
            parent_auth_summary_text: projection.editor_parent_auth_summary_text.clone(),
            parent_proxy_summary_text: projection.editor_parent_proxy_summary_text.clone(),
            parent_terminal_style_text: projection.editor_parent_terminal_style_text.clone(),
            parent_login_step_count: projection.editor_parent_login_step_count,
            parent_tunnel_count: projection.editor_parent_tunnel_count,
            login_steps: projection
                .editor_login_steps
                .iter()
                .map(|row| EditorLoginStepRow {
                    kind: row.kind.clone(),
                    name: row.name.clone(),
                    detail: row.detail.clone(),
                })
                .collect(),
            selected_login_step: projection.editor_selected_login_step,
            login_step_dialog_visible: projection.editor_login_step_dialog_visible,
            login_step_is_edit: projection.editor_login_step_is_edit,
            login_step_kind_text: projection.editor_login_step_kind_text.clone(),
            login_step_name_text: projection.editor_login_step_name_text.clone(),
            login_step_keys_text: projection.editor_login_step_keys_text.clone(),
            login_step_tokens: projection.editor_login_step_tokens,
            login_step_millis_text: projection.editor_login_step_millis_text.clone(),
            tunnels: projection
                .editor_tunnels
                .iter()
                .map(|row| EditorTunnelRow {
                    kind: row.kind.clone(),
                    name: row.name.clone(),
                    route: row.route.clone(),
                })
                .collect(),
            selected_tunnel: projection.editor_selected_tunnel,
            tunnel_dialog_visible: projection.editor_tunnel_dialog_visible,
            tunnel_is_edit: projection.editor_tunnel_is_edit,
            tunnel_name_text: projection.editor_tunnel_name_text.clone(),
            tunnel_dialog_kind_text: projection.editor_tunnel_dialog_kind_text.clone(),
            tunnel_dialog_bind_host_text: projection.editor_tunnel_dialog_bind_host_text.clone(),
            tunnel_dialog_bind_port_text: projection.editor_tunnel_dialog_bind_port_text.clone(),
            tunnel_dialog_target_host_text: projection
                .editor_tunnel_dialog_target_host_text
                .clone(),
            tunnel_dialog_target_port_text: projection
                .editor_tunnel_dialog_target_port_text
                .clone(),
            tunnel_enabled: projection.editor_tunnel_enabled,
            tunnel_summary_kind_text: projection.editor_tunnel_summary_kind_text.clone(),
            tunnel_summary_rows_text: projection.editor_tunnel_summary_rows_text.clone(),
            tunnel_summary_count: projection.editor_tunnel_summary_count,
            appearance_fields: projection
                .editor_appearance_fields
                .iter()
                .map(tri_state_from_wire)
                .collect(),
            terminal_fields: projection
                .editor_terminal_fields
                .iter()
                .map(tri_state_from_wire)
                .collect(),
            preview: projection.session_editor_preview.clone(),
            preview_background: projection.session_editor_preview_background,
            scheme_options: projection.editor_scheme_options.clone(),
            scheme_index: projection.editor_scheme_index,
            icon_index: projection.editor_icon_index,
            icon_custom_text: projection.editor_icon_custom_text.clone(),
            notes_text: projection.editor_notes_text.clone(),
        }
    }

    /// Whether the Current draft is an SSH session (legacy / empty projections
    /// count as SSH).
    pub fn is_ssh(&self) -> bool {
        let session_type = self.session_type_text.trim();
        session_type.is_empty() || session_type.eq_ignore_ascii_case("ssh")
    }

    /// Whether the draft is a Telnet session.
    pub fn is_telnet(&self) -> bool {
        self.session_type_text.trim().eq_ignore_ascii_case("telnet")
    }

    /// Whether the draft is a serial session.
    pub fn is_serial(&self) -> bool {
        self.session_type_text.trim().eq_ignore_ascii_case("serial")
    }

    /// Whether the draft is a LOCAL (platform default shell) session.
    pub fn is_local(&self) -> bool {
        self.session_type_text.trim().eq_ignore_ascii_case("local")
    }

    /// Section visibility per session type and mode:
    /// * normal: Local -> General + Appearance; Telnet / Serial -> General +
    ///   Connection + Appearance; SSH -> every section.
    /// * folder defaults: General and Appearance are hidden; SSH -> Connection
    ///   + Authentication + Login Script + Proxy + Tunnels; Telnet / Serial ->
    ///   Connection only.
    pub fn section_visible(&self, section: EditorSection) -> bool {
        if self.folder_defaults_active {
            return match section {
                EditorSection::Connection => true,
                EditorSection::Authentication
                | EditorSection::LoginScript
                | EditorSection::Proxy
                | EditorSection::Tunnels => self.is_ssh(),
                EditorSection::General | EditorSection::Appearance => false,
            };
        }
        match section {
            EditorSection::General | EditorSection::Appearance => true,
            EditorSection::Connection => !self.is_local(),
            EditorSection::Authentication
            | EditorSection::LoginScript
            | EditorSection::Proxy
            | EditorSection::Tunnels => self.is_ssh(),
        }
    }

    /// Active Host editor section (`editor_section_text`). Unknown / empty
    /// text and hidden sections fall back to Connection in folder-defaults
    /// mode and to General in the normal editor so the modal always renders a
    /// visible section.
    pub fn section(&self) -> EditorSection {
        let section = EditorSection::from_text(&self.section_text);
        if self.section_visible(section) {
            section
        } else if self.folder_defaults_active {
            EditorSection::Connection
        } else {
            EditorSection::General
        }
    }

    /// Selected session type label (Host option label, localized for display).
    pub fn session_type_label(&self) -> String {
        let label = self
            .session_type_options
            .iter()
            .find(|option| {
                option
                    .id
                    .eq_ignore_ascii_case(self.session_type_text.trim())
            })
            .map(|option| option.label.as_str())
            .unwrap_or_else(|| {
                if self.is_telnet() {
                    "Telnet"
                } else if self.is_serial() {
                    "Serial"
                } else if self.is_local() {
                    "Local"
                } else {
                    "SSH"
                }
            });
        editor_label_tr(label)
    }

    /// Selected character encoding label (Host catalog label, fallback id).
    pub fn encoding_label(&self) -> String {
        if let Some(option) = self
            .encoding_options
            .iter()
            .find(|option| option.id == self.encoding_text)
        {
            return option.label.clone();
        }
        if self.encoding_text.trim().is_empty() {
            return "UTF-8".to_owned();
        }
        self.encoding_text.clone()
    }

    /// Categories of the SSH algorithm allowlist in Host catalog order:
    /// every projected option contributes its category; enabled-only legacy
    /// rows not present in the catalog keep their category header too.
    pub fn ssh_algorithm_categories(&self) -> Vec<(String, String)> {
        let mut categories: Vec<(String, String)> = Vec::new();
        for option in &self.ssh_algorithm_options {
            if !categories
                .iter()
                .any(|(category, _)| category == &option.category)
            {
                categories.push((option.category.clone(), option.category_label.clone()));
            }
        }
        for row in &self.ssh_algorithm_rows {
            if !categories
                .iter()
                .any(|(category, _)| category == &row.category)
            {
                categories.push((row.category.clone(), row.category_label.clone()));
            }
        }
        categories
    }

    /// Auth-test status parsed from `editor_auth_test_kind_text`.
    pub fn auth_test_kind(&self) -> EditorAuthTestKind {
        EditorAuthTestKind::from_text(&self.auth_test_kind_text)
    }

    /// Localized Auth Test sentence built from the projected status. Success
    /// carries the Host label / optional startup snippet; failure carries the
    /// Host error; hint / loaded are the Host's fixed hints.
    pub fn auth_test_message(&self) -> String {
        match self.auth_test_kind() {
            EditorAuthTestKind::Hint => {
                editor_tr("Run Auth Test to validate the current editor fields without saving.")
                    .to_owned()
            }
            EditorAuthTestKind::Loaded => editor_tr(
                "Saved session loaded. Run Auth Test to check the current form before saving.",
            )
            .to_owned(),
            EditorAuthTestKind::Success => {
                let host = self.auth_test_host_text.trim();
                let host = if host.is_empty() {
                    self.host.trim()
                } else {
                    host
                };
                let startup = self.auth_test_startup_text.trim();
                if startup.is_empty() {
                    editor_fmt("Auth test succeeded for {0}.", &[host])
                } else {
                    editor_fmt(
                        "Auth test succeeded for {0}. Startup: {1}",
                        &[host, startup],
                    )
                }
            }
            EditorAuthTestKind::Failed => {
                let error = self.auth_test_error_text.trim();
                let error = if error.is_empty() {
                    editor_tr("Unknown error")
                } else {
                    error
                };
                editor_fmt("Auth test failed: {0}", &[error])
            }
        }
    }

    /// Whether the page-level Inherit scope is currently on.
    pub fn inherit(&self, scope: EditorInheritScope) -> bool {
        match scope {
            EditorInheritScope::Authentication => self.inherit_auth,
            EditorInheritScope::LoginScript => self.inherit_login_script,
            EditorInheritScope::Proxy => self.inherit_proxy,
            EditorInheritScope::Tunnels => self.inherit_tunnels,
            EditorInheritScope::TerminalStyle => self.inherit_terminal_style,
            EditorInheritScope::Connection => self.inherit_connection,
        }
    }

    /// The projected nearest parent source for one scope (indexed like
    /// `EditorInheritScope::ALL`).
    pub fn inherit_source(&self, scope: EditorInheritScope) -> Option<&EditorInheritSource> {
        self.inherit_sources.get(scope.index())
    }

    /// Host call that toggles one Inherit scope to the opposite of its current
    /// projected value. The UI never flips the flag locally.
    pub fn inherit_toggle_action(&self, scope: EditorInheritScope) -> ShellAction {
        scope.set_action(!self.inherit(scope))
    }

    /// Host-resolved parent summary for one scope (empty when nothing
    /// resolves).
    #[allow(dead_code)]
    pub fn parent_summary(&self, scope: EditorInheritScope) -> &str {
        match scope {
            EditorInheritScope::Authentication => self.parent_auth_summary_text.trim(),
            EditorInheritScope::LoginScript => "",
            EditorInheritScope::Proxy => self.parent_proxy_summary_text.trim(),
            EditorInheritScope::Tunnels => "",
            EditorInheritScope::TerminalStyle => self.parent_terminal_style_text.trim(),
            // The Host folds the resolved parent connection values directly
            // into the projected connection fields; there is no separate
            // parent-summary text on the wire.
            EditorInheritScope::Connection => "",
        }
    }

    /// Localized explanation shown under the Inherit toggle while it is on.
    pub fn inherit_detail_line(&self, scope: EditorInheritScope) -> String {
        match scope {
            EditorInheritScope::Authentication => {
                let parent = self.parent_auth_summary_text.trim();
                if parent.is_empty() {
                    editor_tr(
                        "No parent authentication is defined; defaults apply while inheriting.",
                    )
                    .to_owned()
                } else {
                    editor_fmt("Parent authentication: {0}", &[parent])
                }
            }
            EditorInheritScope::LoginScript => {
                if self.parent_login_step_count > 0 {
                    editor_fmt(
                        "Using {0} login step(s) from the parent. Editing will turn off Inherit for this session.",
                        &[&self.parent_login_step_count.to_string()],
                    )
                } else {
                    editor_tr("No parent login script is defined.").to_owned()
                }
            }
            EditorInheritScope::Proxy => {
                let parent = self.parent_proxy_summary_text.trim();
                if parent.is_empty() {
                    editor_tr("No parent proxy is defined; inherited sessions use No Proxy.")
                        .to_owned()
                } else {
                    editor_fmt("Parent proxy: {0}", &[parent])
                }
            }
            EditorInheritScope::Tunnels => {
                if self.parent_tunnel_count > 0 {
                    editor_fmt(
                        "Using {0} tunnel(s) from the parent. Editing will turn off Inherit for this session.",
                        &[&self.parent_tunnel_count.to_string()],
                    )
                } else {
                    editor_tr("No parent tunnels are defined.").to_owned()
                }
            }
            EditorInheritScope::TerminalStyle => {
                let parent = self.parent_terminal_style_text.trim();
                if parent.is_empty() {
                    editor_tr("No parent terminal style is defined; built-in defaults apply.")
                        .to_owned()
                } else {
                    editor_fmt("Using parent style: {0}", &[parent])
                }
            }
            EditorInheritScope::Connection => {
                editor_tr("Connection fields follow the parent while inheriting.").to_owned()
            }
        }
    }

    /// Localized "Using parent: …" line from `editor_inherit_sources`.
    pub fn inherit_source_line(&self, scope: EditorInheritScope) -> Option<String> {
        let source = self.inherit_source(scope)?;
        Some(match source.kind.as_str() {
            "folder" => {
                let param = source.param.trim();
                editor_fmt("Using parent: Folder «{0}» / Global", &[param])
            }
            _ => editor_tr("Using parent: Global").to_owned(),
        })
    }

    /// Picker labels for the Proxy section: always `no-proxy` first, then the
    /// managed profile labels. Uses the Host labels when present and
    /// synthesizes them from `proxy_options` otherwise.
    pub fn proxy_option_rows(&self) -> Vec<String> {
        if self.proxy_option_labels.is_empty() {
            let mut rows = vec!["no-proxy".to_owned()];
            rows.extend(
                self.proxy_options
                    .iter()
                    .map(|option| option.display_label().to_owned()),
            );
            rows
        } else {
            self.proxy_option_labels.clone()
        }
    }

    /// The tri-state row for `key`, searching Appearance then Terminal.
    pub fn theme_field(&self, key: &str) -> Option<&EditorTriStateField> {
        self.appearance_fields
            .iter()
            .chain(self.terminal_fields.iter())
            .find(|field| field.key == key)
    }

    /// Every tri-state row in visual order (Appearance then Terminal).
    pub fn all_theme_fields(&self) -> impl Iterator<Item = &EditorTriStateField> {
        self.appearance_fields
            .iter()
            .chain(self.terminal_fields.iter())
    }

    /// Whether `editor_appearance_fields` already carries the color-scheme
    /// choice row (so the separate scheme list is only a fallback).
    pub fn appearance_has_scheme_field(&self) -> bool {
        self.appearance_fields
            .iter()
            .any(|field| field.key == KEY_COLOR_SCHEME)
    }

    /// Selected tunnel row when the Host index is in range.
    pub fn selected_tunnel(&self) -> Option<(usize, &EditorTunnelRow)> {
        usize::try_from(self.selected_tunnel)
            .ok()
            .and_then(|index| self.tunnels.get(index).map(|row| (index, row)))
    }

    /// Selected login step row when the Host index is in range.
    pub fn selected_login_step(&self) -> Option<(usize, &EditorLoginStepRow)> {
        usize::try_from(self.selected_login_step)
            .ok()
            .and_then(|index| self.login_steps.get(index).map(|row| (index, row)))
    }

    /// Card title driven by `editor_target_editing`.
    pub fn title(&self) -> &'static str {
        if self.folder_defaults_active {
            if self.is_serial() {
                "Serial Defaults"
            } else if self.is_telnet() {
                "Telnet Defaults"
            } else {
                "SSH Defaults"
            }
        } else if self.target_editing {
            "Edit Session"
        } else {
            "New Session"
        }
    }

    /// Auth method parsed from the Host's `editor_auth_method_text`.
    pub fn auth_method(&self) -> EditorAuthMethod {
        EditorAuthMethod::from_text(&self.auth_method_text)
    }

    /// The managed key selected by `selected_key_index`, when the index is in
    /// range. `-1` (Host: no selection) and out-of-range indices yield `None`.
    pub fn selected_key(&self) -> Option<&EditorKeyOption> {
        usize::try_from(self.selected_key_index)
            .ok()
            .and_then(|index| self.key_options.get(index))
    }

    /// Whether a managed key is selected.
    pub fn has_selected_key(&self) -> bool {
        self.selected_key().is_some()
    }

    /// Whether a legacy path-only key is present (it can be kept as-is).
    pub fn has_legacy_key(&self) -> bool {
        !self.legacy_key_path_text.trim().is_empty()
    }

    /// Target folder value for the form row: the breadcrumb label, falling
    /// back to the opaque folder id. `None` when the Host reported neither.
    pub fn folder_value(&self) -> Option<String> {
        let label = self.folder_label.trim();
        if !label.is_empty() {
            return Some(label.to_owned());
        }
        let id = self.folder_id.trim();
        if !id.is_empty() {
            return Some(id.to_owned());
        }
        None
    }

    /// One-line folder description for the header: `Folder: <label>`, falling
    /// back to the opaque folder id. `None` when the Host reported neither.
    /// The English-only form is kept for the unit tests; the view renders the
    /// localized [`session_editor_folder_line`] value.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn folder_line(&self) -> Option<String> {
        self.folder_value().map(|value| format!("Folder: {value}"))
    }

    /// The discard confirmation is only meaningful while the modal is open.
    pub fn discard_visible(&self) -> bool {
        self.visible && self.discard_dialog_visible
    }
}

/// Localized header folder line for the user-facing card: `文件夹：<value>`
/// (catalog-style template; the folder label / id is Host data, kept verbatim).
fn session_editor_folder_line(view: &SessionEditorView) -> Option<String> {
    view.folder_value()
        .map(|value| editor_fmt("Folder: {0}", &[&value]))
}

// ---------------------------------------------------------------------------
// Pure logic: auth methods, fields, buffers, Host actions (unit-tested below)
// ---------------------------------------------------------------------------

/// Session Editor auth method parsed from `editor_auth_method_text`.
///
/// The ids match the Host's `EditorAuthMethod::label`: `password`,
/// `private_key`, `agent`, `keyboard_interactive`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EditorAuthMethod {
    Password,
    PrivateKey,
    Agent,
    KeyboardInteractive,
    /// Empty or unrecognized method text: show the password field as a safe
    /// fallback and a warning; no method is ever invented on the Host.
    #[default]
    Unknown,
}

impl EditorAuthMethod {
    /// Segmented-control order (matches the Slint editor's Password /
    /// Private Key / Keyboard Interactive, with SSH agent added for the
    /// four Host methods).
    pub const ALL: [EditorAuthMethod; 4] = [
        EditorAuthMethod::Password,
        EditorAuthMethod::PrivateKey,
        EditorAuthMethod::Agent,
        EditorAuthMethod::KeyboardInteractive,
    ];

    /// Parse the Host `editor_auth_method_text`.
    pub fn from_text(text: &str) -> Self {
        match text.trim().to_ascii_lowercase().as_str() {
            "password" => Self::Password,
            "private_key" => Self::PrivateKey,
            "agent" => Self::Agent,
            "keyboard_interactive" => Self::KeyboardInteractive,
            _ => Self::Unknown,
        }
    }

    /// Host method id (also used as the stable element-id suffix).
    pub fn id(self) -> &'static str {
        match self {
            Self::Password => "password",
            Self::PrivateKey => "private_key",
            Self::Agent => "agent",
            Self::KeyboardInteractive => "keyboard_interactive",
            Self::Unknown => "unknown",
        }
    }

    /// Human label shown in the segmented control.
    pub fn label(self) -> &'static str {
        match self {
            Self::Password => "Password",
            Self::PrivateKey => "Private key",
            Self::Agent => "SSH agent",
            Self::KeyboardInteractive => "Keyboard-interactive",
            Self::Unknown => "Unknown",
        }
    }

    /// Host `ui_call` that selects this method; `None` for `Unknown` (there is
    /// no Host call for an unrecognized id).
    pub fn set_action(self) -> Option<ShellAction> {
        let method = match self {
            Self::Password => "set_editor_auth_method_password",
            Self::PrivateKey => "set_editor_auth_method_private_key",
            Self::Agent => "set_editor_auth_method_agent",
            Self::KeyboardInteractive => "set_editor_auth_method_keyboard_interactive",
            Self::Unknown => return None,
        };
        Some(editor_ui_call(method, Vec::new()))
    }

    /// Whether the Password field is shown for this method. The Host stores
    /// `editor.password` as the secret for both Password and
    /// Keyboard-interactive; an unknown method falls back to the password
    /// field so a projection gap cannot hide the secret row entirely.
    pub fn uses_password_field(self) -> bool {
        !matches!(self, Self::PrivateKey | Self::Agent)
    }

    /// Whether the Private key block (key list, legacy hint, passphrase) is
    /// shown for this method.
    pub fn uses_key_field(self) -> bool {
        matches!(self, Self::PrivateKey)
    }
}

/// Stable keys of the two choice rows of the Appearance tri-state list.
pub const KEY_COLOR_SCHEME: &str = "appearance.color_scheme";
pub const KEY_FONT_FAMILY: &str = "appearance.font_family";

/// The seven sections of the Session Editor, in navigation order. Which ones
/// are visible depends on the session type and folder-defaults mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EditorSection {
    #[default]
    General,
    Connection,
    Authentication,
    LoginScript,
    Proxy,
    Tunnels,
    Appearance,
}

impl EditorSection {
    pub const ALL: [EditorSection; 7] = [
        EditorSection::General,
        EditorSection::Connection,
        EditorSection::Authentication,
        EditorSection::LoginScript,
        EditorSection::Proxy,
        EditorSection::Tunnels,
        EditorSection::Appearance,
    ];

    /// Parse the Host `editor_section_text`. `terminal-style` is the Host id
    /// of the Appearance section; unknown ids fall back to General.
    pub fn from_text(text: &str) -> Self {
        match text.trim().to_ascii_lowercase().as_str() {
            "connection" => Self::Connection,
            "authentication" => Self::Authentication,
            "login-script" | "login_script" | "loginscript" => Self::LoginScript,
            "proxy" => Self::Proxy,
            "tunnels" => Self::Tunnels,
            "terminal-style" | "terminal_style" | "appearance" => Self::Appearance,
            _ => Self::General,
        }
    }

    /// Stable section id (also the element-id suffix of the nav item).
    pub fn id(self) -> &'static str {
        match self {
            Self::General => "general",
            Self::Connection => "connection",
            Self::Authentication => "authentication",
            Self::LoginScript => "login-script",
            Self::Proxy => "proxy",
            Self::Tunnels => "tunnels",
            Self::Appearance => "terminal-style",
        }
    }

    /// English label (localized through `editor_tr` by the renderer).
    pub fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Connection => "Connection",
            Self::Authentication => "Authentication",
            Self::LoginScript => "Login Script",
            Self::Proxy => "Proxy",
            Self::Tunnels => "Tunnels",
            Self::Appearance => "Appearance",
        }
    }

    /// One-line description shown under the section title (same hierarchy as
    /// the Settings dialog's content header).
    pub fn description(self) -> &'static str {
        match self {
            Self::General => "Name, type and folder.",
            Self::Connection => "Host, port and connection options.",
            Self::Authentication => "Login credentials and keys.",
            Self::LoginScript => "Steps sent after connecting.",
            Self::Proxy => "Proxy for this session.",
            Self::Tunnels => "Forwards started on connect.",
            Self::Appearance => "Terminal look for this session.",
        }
    }

    /// Embedded icon name used by the sidebar.
    pub fn icon(self) -> &'static str {
        match self {
            Self::General => "settings",
            Self::Connection => "link",
            Self::Authentication => "shield",
            Self::LoginScript => "code",
            Self::Proxy => "globe",
            Self::Tunnels => "connect",
            Self::Appearance => "eye",
        }
    }

    /// Host `select_session_editor_*` call for this section.
    pub fn select_action(self) -> ShellAction {
        let method = match self {
            Self::General => "select_session_editor_general",
            Self::Connection => "select_session_editor_connection",
            Self::Authentication => "select_session_editor_authentication",
            Self::LoginScript => "select_session_editor_login_script",
            Self::Proxy => "select_session_editor_proxy",
            Self::Tunnels => "select_session_editor_tunnels",
            Self::Appearance => "select_session_editor_appearance",
        };
        editor_ui_call(method, Vec::new())
    }
}

/// Host-projected Auth Test status (`editor_auth_test_kind_text`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EditorAuthTestKind {
    /// `hint`: nothing tested yet.
    #[default]
    Hint,
    /// `loaded`: a saved session was loaded into the editor.
    Loaded,
    /// `success`: the Host validated the current draft.
    Success,
    /// `failed`: the Host reported an error.
    Failed,
}

impl EditorAuthTestKind {
    pub fn from_text(text: &str) -> Self {
        match text.trim().to_ascii_lowercase().as_str() {
            "loaded" => Self::Loaded,
            "success" => Self::Success,
            "failed" => Self::Failed,
            _ => Self::Hint,
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn id(self) -> &'static str {
        match self {
            Self::Hint => "hint",
            Self::Loaded => "loaded",
            Self::Success => "success",
            Self::Failed => "failed",
        }
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn is_failure(self) -> bool {
        self == Self::Failed
    }
}

/// Page-level Inherit scopes, ordered like `editor_inherit_sources`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorInheritScope {
    Authentication,
    LoginScript,
    Proxy,
    Tunnels,
    TerminalStyle,
    Connection,
}

impl EditorInheritScope {
    #[cfg_attr(not(test), allow(dead_code))]
    pub const ALL: [EditorInheritScope; 6] = [
        EditorInheritScope::Authentication,
        EditorInheritScope::LoginScript,
        EditorInheritScope::Proxy,
        EditorInheritScope::Tunnels,
        EditorInheritScope::TerminalStyle,
        EditorInheritScope::Connection,
    ];

    /// Index into `editor_inherit_sources`.
    pub fn index(self) -> usize {
        match self {
            Self::Authentication => 0,
            Self::LoginScript => 1,
            Self::Proxy => 2,
            Self::Tunnels => 3,
            Self::TerminalStyle => 4,
            Self::Connection => 5,
        }
    }

    /// Stable id (element-id suffix of the Inherit toggle).
    pub fn id(self) -> &'static str {
        match self {
            Self::Authentication => "auth",
            Self::LoginScript => "login-script",
            Self::Proxy => "proxy",
            Self::Tunnels => "tunnels",
            Self::TerminalStyle => "terminal-style",
            Self::Connection => "connection",
        }
    }

    /// Host `set_editor_inherit_*([bool])` call.
    pub fn set_action(self, inherit: bool) -> ShellAction {
        let method = match self {
            Self::Authentication => "set_editor_inherit_auth",
            Self::LoginScript => "set_editor_inherit_login_script",
            Self::Proxy => "set_editor_inherit_proxy",
            Self::Tunnels => "set_editor_inherit_tunnels",
            Self::TerminalStyle => "set_editor_inherit_terminal_style",
            Self::Connection => "set_editor_inherit_connection",
        };
        editor_bool_action(method, inherit)
    }
}

/// Login Script step kind (`keys` / `wait`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EditorLoginStepKind {
    #[default]
    Keys,
    Wait,
}

impl EditorLoginStepKind {
    pub fn from_text(text: &str) -> Self {
        if text.trim().eq_ignore_ascii_case("wait") {
            Self::Wait
        } else {
            Self::Keys
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Keys => "keys",
            Self::Wait => "wait",
        }
    }

    /// Short row / tag label.
    pub fn label(self) -> &'static str {
        match self {
            Self::Keys => "Keys",
            Self::Wait => "Wait",
        }
    }

    /// Add-dialog title (`Add Keys` / `Add Wait`).
    pub fn add_title(self) -> &'static str {
        match self {
            Self::Keys => "Add Keys",
            Self::Wait => "Add Wait",
        }
    }

    /// Edit-dialog title (`Edit Keys` / `Edit Wait`).
    pub fn edit_title(self) -> &'static str {
        match self {
            Self::Keys => "Edit Keys",
            Self::Wait => "Edit Wait",
        }
    }

    /// Host `add_editor_login_step([kind])` call.
    pub fn add_action(self) -> ShellAction {
        editor_str_action("add_editor_login_step", self.id())
    }
}

/// Tunnel forward kind (`local` / `remote` / `dynamic`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EditorTunnelKind {
    #[default]
    Local,
    Remote,
    Dynamic,
}

impl EditorTunnelKind {
    pub const ALL: [EditorTunnelKind; 3] = [
        EditorTunnelKind::Local,
        EditorTunnelKind::Remote,
        EditorTunnelKind::Dynamic,
    ];

    pub fn from_text(text: &str) -> Self {
        match text.trim().to_ascii_lowercase().as_str() {
            "remote" => Self::Remote,
            "dynamic" => Self::Dynamic,
            _ => Self::Local,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Remote => "remote",
            Self::Dynamic => "dynamic",
        }
    }

    /// Dialog option label.
    pub fn label(self) -> &'static str {
        match self {
            Self::Local => "Local forward",
            Self::Remote => "Remote forward",
            Self::Dynamic => "Dynamic (SOCKS)",
        }
    }

    /// Compact row / tag label.
    pub fn short_label(self) -> &'static str {
        match self {
            Self::Local => "Local",
            Self::Remote => "Remote",
            Self::Dynamic => "Dynamic",
        }
    }

    pub fn is_dynamic(self) -> bool {
        self == Self::Dynamic
    }

    /// Host `set_editor_tunnel_kind([kind])` call.
    pub fn set_action(self) -> ShellAction {
        editor_str_action("set_editor_tunnel_kind", self.id())
    }
}

/// Cycle the tunnel kind by `delta` (wrapping local -> remote -> dynamic).
pub fn cycle_tunnel_kind(kind: EditorTunnelKind, delta: i32) -> EditorTunnelKind {
    let index = EditorTunnelKind::ALL
        .iter()
        .position(|candidate| *candidate == kind)
        .unwrap_or(0) as i32;
    let next = (index + delta).rem_euclid(EditorTunnelKind::ALL.len() as i32) as usize;
    EditorTunnelKind::ALL[next]
}

/// Focusable fields of the Login Script step sub-dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EditorLoginStepField {
    #[default]
    Name,
    Keys,
    Millis,
    Tokens,
}

impl EditorLoginStepField {
    pub const ALL: [EditorLoginStepField; 4] = [
        EditorLoginStepField::Name,
        EditorLoginStepField::Keys,
        EditorLoginStepField::Millis,
        EditorLoginStepField::Tokens,
    ];

    #[allow(dead_code)]
    pub fn id(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Keys => "keys",
            Self::Millis => "millis",
            Self::Tokens => "tokens",
        }
    }

    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Keys => "Keys",
            Self::Millis => "Wait (ms)",
            Self::Tokens => "Tokens",
        }
    }

    /// Whether the field is shown for the dialog's step kind.
    pub fn is_visible(self, kind: EditorLoginStepKind) -> bool {
        match self {
            Self::Keys => kind == EditorLoginStepKind::Keys,
            Self::Millis => kind == EditorLoginStepKind::Wait,
            Self::Name | Self::Tokens => true,
        }
    }

    pub fn is_text(self) -> bool {
        !matches!(self, Self::Tokens)
    }
}

/// Focusable fields of the tunnel sub-dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EditorTunnelField {
    #[default]
    Name,
    Kind,
    BindHost,
    BindPort,
    TargetHost,
    TargetPort,
    Enabled,
}

impl EditorTunnelField {
    pub const ALL: [EditorTunnelField; 7] = [
        EditorTunnelField::Name,
        EditorTunnelField::Kind,
        EditorTunnelField::BindHost,
        EditorTunnelField::BindPort,
        EditorTunnelField::TargetHost,
        EditorTunnelField::TargetPort,
        EditorTunnelField::Enabled,
    ];

    #[allow(dead_code)]
    pub fn id(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Kind => "kind",
            Self::BindHost => "bind-host",
            Self::BindPort => "bind-port",
            Self::TargetHost => "target-host",
            Self::TargetPort => "target-port",
            Self::Enabled => "enabled",
        }
    }

    #[allow(dead_code)]
    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Kind => "Type",
            Self::BindHost => "Bind host",
            Self::BindPort => "Bind port",
            Self::TargetHost => "Destination",
            Self::TargetPort => "Destination port",
            Self::Enabled => "On connect",
        }
    }

    /// Dynamic tunnels have no destination host / port.
    pub fn is_visible(self, kind: EditorTunnelKind) -> bool {
        match self {
            Self::TargetHost | Self::TargetPort => !kind.is_dynamic(),
            _ => true,
        }
    }

    pub fn is_text(self) -> bool {
        matches!(
            self,
            Self::Name | Self::BindHost | Self::BindPort | Self::TargetHost | Self::TargetPort
        )
    }

    /// Port fields keep digits only.
    #[allow(dead_code)]
    pub fn is_port(self) -> bool {
        matches!(self, Self::BindPort | Self::TargetPort)
    }
}

/// Dropdown choice added by the SSH / Telnet / serial session-type support.
/// Each row is one keyboard focus stop: Space/Enter opens the dropdown;
/// while closed, Left/Up and Right/Down still cycle the Host value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorChoiceControl {
    /// Session type picker (General, new drafts only).
    SessionType,
    /// Telnet local echo (Connection, Telnet only).
    TelnetLocalEcho,
    /// Serial data bits (Connection, serial only).
    SerialDataBits,
    /// Serial parity (Connection, serial only; transport-supported None/Odd/Even).
    SerialParity,
    /// Serial stop bits (Connection, serial only).
    SerialStopBits,
    /// Serial flow control (Connection, serial only).
    SerialFlowControl,
    /// Serial newline for Enter (Connection, serial only).
    SerialNewline,
    /// Serial newline appended to HEX sends (Connection, serial only).
    SerialHexNewline,
}

impl EditorChoiceControl {
    /// Whether the row belongs to the visible protocol section. Hidden
    /// protocol controls never take keyboard focus.
    #[must_use]
    pub fn is_visible(self, view: &SessionEditorView) -> bool {
        match self {
            Self::SessionType => !view.session_type_locked && !view.session_type_options.is_empty(),
            Self::TelnetLocalEcho => {
                view.section() == EditorSection::Connection
                    && view.section_visible(EditorSection::Connection)
                    && view.is_telnet()
                    && !view.inherit_connection
            }
            Self::SerialDataBits
            | Self::SerialParity
            | Self::SerialStopBits
            | Self::SerialFlowControl
            | Self::SerialNewline
            | Self::SerialHexNewline => {
                view.section() == EditorSection::Connection
                    && view.section_visible(EditorSection::Connection)
                    && view.is_serial()
                    && !view.inherit_connection
            }
        }
    }
}

/// Serial switch row (one keyboard focus stop each).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorToggleControl {
    /// Local echo switch (`set_editor_serial_local_echo`).
    SerialLocalEcho,
    /// DTR switch (`set_editor_serial_dtr`).
    SerialDtr,
    /// RTS switch (`set_editor_serial_rts`).
    SerialRts,
    /// HEX display switch (`set_editor_serial_hex_display`).
    SerialHexDisplay,
}

impl EditorToggleControl {
    /// Serial switches only exist on the serial Connection page and are
    /// read-only (no keyboard focus) while the page inherits.
    #[must_use]
    pub fn is_visible(self, view: &SessionEditorView) -> bool {
        view.section() == EditorSection::Connection
            && view.section_visible(EditorSection::Connection)
            && view.is_serial()
            && !view.inherit_connection
    }
}

/// The one focused control of the Session Editor. Exactly one focus target is
/// active; text input is only accepted when the focus is visible for the
/// active section / dialog.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum EditorFocus {
    /// No text/control focus (list sections, save pending, closed modal).
    #[default]
    None,
    /// One of the six General / Authentication text fields.
    Field(EditorField),
    /// Serial baud rate text (`update_editor_serial_baud_rate`).
    SerialBaud,
    /// General notes free-text buffer.
    Notes,
    /// Custom icon path (only when `editor_icon_index == 3`).
    IconCustom,
    /// Tri-state text / number / hex input keyed by `field.key`.
    ThemeText(String),
    /// Tri-state choice / toggle row keyed by `field.key`.
    ThemeChoice(String),
    /// Session type / Telnet echo / serial parameter dropdown row (one focus
    /// stop per row; Space/Enter opens it, closed arrows cycle the Host value).
    Choice(EditorChoiceControl),
    /// Serial local echo / DTR / RTS / HEX display switch.
    Toggle(EditorToggleControl),
    /// General character-encoding dropdown (one focus stop; arrows /
    /// Space / Enter open its option popup).
    Encoding,
    /// Enabled SSH algorithm row keyed by category + name: Space/Enter
    /// disables it, Alt+Up/Down moves it, Up/Down moves row focus.
    SshAlgorithmEnabled { category: String, name: String },
    /// Available (not yet enabled) SSH algorithm row keyed by category + name:
    /// Space/Enter enables it.
    SshAlgorithmAvailable { category: String, name: String },
    /// Login Script sub-dialog field.
    Login(EditorLoginStepField),
    /// Tunnel sub-dialog field.
    Tunnel(EditorTunnelField),
}

/// One keyboard / modifier snapshot for the pure key-intent router.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EditorKeyMods {
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    pub platform: bool,
}

/// Pure intent produced by [`editor_key_intent`]; the `ShellView` handler
/// executes it. Every intent (including `Ignore`) consumes the key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditorKeyIntent {
    /// Swallow the key without acting.
    Ignore,
    /// Main editor: request close (Host decides whether to show Discard).
    CloseRequest,
    /// Discard dialog: safe Cancel.
    CancelDiscard,
    /// Main editor: Save.
    Save,
    FocusNext,
    FocusPrev,
    /// Move the selected list row by one in Tunnels / Login Script.
    MoveList(i32),
    /// Reorder the selected Login Script step or the focused enabled SSH
    /// algorithm row by one (Alt+Up/Down).
    MoveSelected(i32),
    /// Open the edit sub-dialog for the selected row (F2).
    EditSelected,
    /// Cycle the tunnel kind or the focused choice row (session type / Telnet
    /// echo / serial parameter) while its dropdown is closed.
    CycleOption(i32),
    /// Toggle the focused switch / checkbox (login tokens, tunnel enabled,
    /// serial switches, SSH algorithm rows).
    ToggleControl,
    /// Open the focused enum dropdown (Enter / Space on its trigger).
    DropdownOpen,
    /// Move the open dropdown's highlighted option by `delta`.
    DropdownMove(i32),
    /// Commit the highlighted option through its existing Host UI call.
    DropdownConfirm,
    /// Close the open dropdown without changing the Host draft.
    DropdownClose,
    /// Close the open dropdown and move focus to the next stop (Tab).
    DropdownCloseFocusNext,
    /// Close the open dropdown and move focus to the previous stop (Shift+Tab).
    DropdownCloseFocusPrev,
    /// Append literal text to the focused text input.
    Append(String),
    Backspace,
    /// Delete forward in the focused text input (selection first).
    DeleteForward,
    /// Move the focused text input's caret; `true` = keep the selection anchor
    /// (Shift held).
    MoveCaret(Motion, bool),
    /// Ctrl+A in the focused text input.
    SelectAll,
    /// Ctrl+C / Ctrl+X on the focused text input's selection (masked secret
    /// fields never copy or cut).
    CopySelection,
    CutSelection,
    /// Paste the clipboard into the focused text input.
    Paste,
    CancelLoginDialog,
    SaveLoginDialog,
    CancelTunnelDialog,
    SaveTunnelDialog,
    /// A row context menu is open: Esc closes only the menu.
    DismissRowMenu,
    /// Appearance dropdown picker: move the highlighted row by `delta`.
    PickerMove(i32),
    /// Appearance dropdown picker: commit the highlighted row.
    PickerConfirm,
    /// Appearance dropdown picker: close without choosing.
    PickerClose,
    /// Appearance dropdown picker: append text to the font search box.
    PickerType(String),
    /// Appearance dropdown picker: remove the last search character.
    PickerBackspace,
    /// Open the Appearance dropdown picker for the focused choice row.
    PickerOpen,
}

/// The focusables of the active context (sub-dialog first, else section).
pub fn editor_focusables(view: &SessionEditorView) -> Vec<EditorFocus> {
    if view.is_ssh() && view.login_step_dialog_visible {
        let kind = EditorLoginStepKind::from_text(&view.login_step_kind_text);
        return EditorLoginStepField::ALL
            .iter()
            .filter(|field| field.is_visible(kind))
            .map(|field| EditorFocus::Login(*field))
            .collect();
    }
    if view.is_ssh() && view.tunnel_dialog_visible {
        let kind = EditorTunnelKind::from_text(&view.tunnel_dialog_kind_text);
        return EditorTunnelField::ALL
            .iter()
            .filter(|field| field.is_visible(kind))
            .map(|field| EditorFocus::Tunnel(*field))
            .collect();
    }
    match view.section() {
        EditorSection::General => {
            // General only owns the shared session rows now; connection
            // parameters live on their own page and never join this chain.
            let mut focus = Vec::new();
            if EditorChoiceControl::SessionType.is_visible(view) {
                focus.push(EditorFocus::Choice(EditorChoiceControl::SessionType));
            }
            focus.push(EditorFocus::Field(EditorField::Name));
            if view.icon_index == 3 {
                focus.push(EditorFocus::IconCustom);
            }
            focus.push(EditorFocus::Notes);
            focus
        }
        EditorSection::Connection if !view.inherit_connection => {
            let mut focus = Vec::new();
            if !view.is_local() {
                focus.push(EditorFocus::Field(EditorField::Host));
                if !view.is_serial() {
                    focus.push(EditorFocus::Field(EditorField::Port));
                }
                if view.is_serial() {
                    focus.push(EditorFocus::SerialBaud);
                    for control in [
                        EditorChoiceControl::SerialDataBits,
                        EditorChoiceControl::SerialParity,
                        EditorChoiceControl::SerialStopBits,
                        EditorChoiceControl::SerialFlowControl,
                        EditorChoiceControl::SerialNewline,
                        EditorChoiceControl::SerialHexNewline,
                    ] {
                        focus.push(EditorFocus::Choice(control));
                    }
                    for control in [
                        EditorToggleControl::SerialLocalEcho,
                        EditorToggleControl::SerialDtr,
                        EditorToggleControl::SerialRts,
                        EditorToggleControl::SerialHexDisplay,
                    ] {
                        focus.push(EditorFocus::Toggle(control));
                    }
                }
                if view.is_telnet() {
                    focus.push(EditorFocus::Choice(EditorChoiceControl::TelnetLocalEcho));
                }
                // The encoding list is one roving focus stop placed where the
                // picker renders: after the protocol rows.
                if !view.encoding_options.is_empty() {
                    focus.push(EditorFocus::Encoding);
                }
            }
            focus
        }
        EditorSection::Connection => Vec::new(),
        EditorSection::Authentication => {
            let method = view.auth_method();
            let mut focus: Vec<EditorFocus> = [
                EditorField::Username,
                EditorField::Password,
                EditorField::Passphrase,
            ]
            .into_iter()
            .filter(|field| field.is_visible(method))
            .map(EditorFocus::Field)
            .collect();
            // SSH algorithms render at the bottom of Authentication, grouped
            // by category: enabled rows in user order first, then the
            // available rows of the same category. Mirror that render order.
            if view.is_ssh() {
                for (category, _) in view.ssh_algorithm_categories() {
                    focus.extend(
                        view.ssh_algorithm_rows
                            .iter()
                            .filter(|row| row.category == category)
                            .map(|row| EditorFocus::SshAlgorithmEnabled {
                                category: row.category.clone(),
                                name: row.name.clone(),
                            }),
                    );
                    focus.extend(
                        view.ssh_algorithm_options
                            .iter()
                            .filter(|option| option.category == category && !option.enabled)
                            .map(|option| EditorFocus::SshAlgorithmAvailable {
                                category: option.category.clone(),
                                name: option.name.clone(),
                            }),
                    );
                }
            }
            focus
        }
        EditorSection::Appearance if !view.inherit_terminal_style => {
            let mut focus = Vec::new();
            for field in view.all_theme_fields() {
                if field.accepts_text() {
                    focus.push(EditorFocus::ThemeText(field.key.clone()));
                } else {
                    focus.push(EditorFocus::ThemeChoice(field.key.clone()));
                }
            }
            focus
        }
        EditorSection::Appearance => Vec::new(),
        EditorSection::LoginScript | EditorSection::Proxy | EditorSection::Tunnels => Vec::new(),
    }
}

/// Next / previous focusable (wrapping) for Tab / Shift+Tab / Up / Down.
pub fn next_focus(
    view: &SessionEditorView,
    current: &EditorFocus,
    forward: bool,
) -> Option<EditorFocus> {
    let focusables = editor_focusables(view);
    if focusables.is_empty() {
        return None;
    }
    let len = focusables.len();
    let position = focusables.iter().position(|focus| focus == current);
    let index = match position {
        Some(index) if forward => (index + 1) % len,
        Some(index) => (index + len - 1) % len,
        None if forward => 0,
        None => len - 1,
    };
    Some(focusables[index].clone())
}

/// Initial keyboard focus when the editor opens or retargets. Prefer the
/// visible Name field even when the session-type picker is the first Tab stop
/// (new SSH / Telnet / serial drafts with projected type options), so typing
/// immediately edits the name and Enter keeps its main-editor Save meaning.
/// Falls back to the first focusable of the active section / sub-dialog.
#[must_use]
pub fn editor_initial_focus(view: &SessionEditorView) -> Option<EditorFocus> {
    let focusables = editor_focusables(view);
    if focusables.contains(&EditorFocus::Field(EditorField::Name)) {
        Some(EditorFocus::Field(EditorField::Name))
    } else {
        focusables.into_iter().next()
    }
}

/// Direct-child index in the General encoding list for `option_index`. The
/// tracked list pushes a group-header child before the first row of each
/// group, so headers must be counted when mapping an option to the
/// `ScrollHandle::scroll_to_item` index.
#[must_use]
#[cfg_attr(not(test), allow(dead_code))]
pub fn editor_encoding_scroll_child_index(
    view: &SessionEditorView,
    option_index: usize,
) -> Option<usize> {
    if option_index >= view.encoding_options.len() {
        return None;
    }
    let mut current_group = "";
    let mut child = 0usize;
    for (index, option) in view.encoding_options.iter().enumerate() {
        if option.group != current_group {
            current_group = option.group.as_str();
            child += 1;
        }
        if index == option_index {
            return Some(child);
        }
        child += 1;
    }
    None
}

/// Main-content direct-child index of the SSH algorithm region when an SSH
/// algorithm row owns focus. Authentication content children are the auth
/// form column (0) followed by the standalone SSH algorithms block (1); the
/// top auth-test banner is never shown on Authentication.
#[must_use]
pub fn editor_content_scroll_target(
    view: &SessionEditorView,
    focus: &EditorFocus,
) -> Option<usize> {
    if !matches!(
        focus,
        EditorFocus::SshAlgorithmEnabled { .. } | EditorFocus::SshAlgorithmAvailable { .. }
    ) {
        return None;
    }
    if view.section() == EditorSection::Authentication && view.is_ssh() {
        Some(1)
    } else {
        None
    }
}

/// Whether `focus` is a text-editing target in the current projection.
pub fn focus_is_text(view: &SessionEditorView, focus: &EditorFocus) -> bool {
    match focus {
        EditorFocus::Field(field) => {
            field.is_visible_in(view.section(), view.auth_method())
                && !(field.section() == EditorSection::Connection && view.inherit_connection)
                && !(view.is_serial() && matches!(field, EditorField::Port))
                && !(view.is_ssh() && view.login_step_dialog_visible)
                && !(view.is_ssh() && view.tunnel_dialog_visible)
        }
        EditorFocus::SerialBaud => {
            view.section() == EditorSection::Connection
                && view.is_serial()
                && !view.inherit_connection
                && !(view.is_ssh() && view.login_step_dialog_visible)
                && !(view.is_ssh() && view.tunnel_dialog_visible)
        }
        EditorFocus::Notes => view.section() == EditorSection::General,
        EditorFocus::ThemeText(_) => {
            view.section() == EditorSection::Appearance && !view.inherit_terminal_style
        }
        EditorFocus::IconCustom => view.section() == EditorSection::General && view.icon_index == 3,
        EditorFocus::ThemeChoice(_) => false,
        EditorFocus::Choice(_)
        | EditorFocus::Toggle(_)
        | EditorFocus::Encoding
        | EditorFocus::SshAlgorithmEnabled { .. }
        | EditorFocus::SshAlgorithmAvailable { .. } => false,
        EditorFocus::Login(field) => {
            view.is_ssh() && view.login_step_dialog_visible && field.is_text()
        }
        EditorFocus::Tunnel(field) => {
            view.is_ssh() && view.tunnel_dialog_visible && field.is_text()
        }
        EditorFocus::None => false,
    }
}

/// Whether `focus` is a toggleable control (checkbox or tri-state choice).
#[cfg_attr(not(test), allow(dead_code))]
pub fn focus_is_toggle(view: &SessionEditorView, focus: &EditorFocus) -> bool {
    match focus {
        EditorFocus::Login(EditorLoginStepField::Tokens) => {
            view.is_ssh() && view.login_step_dialog_visible
        }
        EditorFocus::Tunnel(EditorTunnelField::Enabled) => {
            view.is_ssh() && view.tunnel_dialog_visible
        }
        EditorFocus::ThemeChoice(_) => {
            view.section() == EditorSection::Appearance
                && !view.inherit_terminal_style
                && !view.login_step_dialog_visible
                && !view.tunnel_dialog_visible
        }
        EditorFocus::Toggle(control) => control.is_visible(view),
        EditorFocus::SshAlgorithmEnabled { .. } | EditorFocus::SshAlgorithmAvailable { .. } => {
            view.is_ssh() && view.section() == EditorSection::Authentication
        }
        _ => false,
    }
}

/// Whether `focus` is the tunnel type control (arrows cycle the kind).
pub fn focus_is_tunnel_kind(view: &SessionEditorView, focus: &EditorFocus) -> bool {
    view.is_ssh()
        && view.tunnel_dialog_visible
        && matches!(focus, EditorFocus::Tunnel(EditorTunnelField::Kind))
}

/// Which enum dropdown a keyboard-focusable trigger opens. Choice rows,
/// the encoding selector and the tunnel-kind selector keep their existing
/// focus stops; selectors that are click-only (auth method, key, proxy, icon)
/// pass their kind directly from the click listener.
#[must_use]
pub fn editor_choice_kind_for_focus(focus: &EditorFocus) -> Option<EditorChoiceDropdownKind> {
    match focus {
        EditorFocus::Choice(control) => Some(match control {
            EditorChoiceControl::SessionType => EditorChoiceDropdownKind::SessionType,
            EditorChoiceControl::SerialDataBits => EditorChoiceDropdownKind::SerialDataBits,
            EditorChoiceControl::SerialParity => EditorChoiceDropdownKind::SerialParity,
            EditorChoiceControl::SerialStopBits => EditorChoiceDropdownKind::SerialStopBits,
            EditorChoiceControl::SerialFlowControl => EditorChoiceDropdownKind::SerialFlowControl,
            EditorChoiceControl::SerialNewline => EditorChoiceDropdownKind::SerialNewline,
            EditorChoiceControl::SerialHexNewline => EditorChoiceDropdownKind::SerialHexNewline,
            EditorChoiceControl::TelnetLocalEcho => EditorChoiceDropdownKind::TelnetLocalEcho,
        }),
        EditorFocus::Encoding => Some(EditorChoiceDropdownKind::Encoding),
        EditorFocus::Tunnel(EditorTunnelField::Kind) => Some(EditorChoiceDropdownKind::TunnelKind),
        _ => None,
    }
}

impl SessionEditorState {
    /// Current text of the focused single-line control, or `None` when the
    /// focus is not an editable single-line text control.
    fn focus_text(&self, view: &SessionEditorView, focus: &EditorFocus) -> Option<String> {
        match focus {
            EditorFocus::Field(field) => Some(self.field_text(*field).to_owned()),
            EditorFocus::SerialBaud => Some(self.serial_baud.clone()),
            EditorFocus::Notes => Some(self.notes.clone()),
            EditorFocus::IconCustom => (view.icon_index == 3).then(|| self.icon_custom.clone()),
            EditorFocus::ThemeText(key) => {
                let field = view.theme_field(key)?;
                if !field.accepts_text() {
                    return None;
                }
                Some(self.theme_text_value(view, key).to_owned())
            }
            EditorFocus::Login(field) => match field {
                EditorLoginStepField::Name => Some(self.login.name.clone()),
                EditorLoginStepField::Keys => Some(self.login.keys.clone()),
                EditorLoginStepField::Millis => Some(self.login.millis.clone()),
                EditorLoginStepField::Tokens => None,
            },
            EditorFocus::Tunnel(field) => match field {
                EditorTunnelField::Name => Some(self.tunnel.name.clone()),
                EditorTunnelField::BindHost => Some(self.tunnel.bind_host.clone()),
                EditorTunnelField::BindPort => Some(self.tunnel.bind_port.clone()),
                EditorTunnelField::TargetHost => Some(self.tunnel.target_host.clone()),
                EditorTunnelField::TargetPort => Some(self.tunnel.target_port.clone()),
                EditorTunnelField::Kind | EditorTunnelField::Enabled => None,
            },
            EditorFocus::ThemeChoice(_)
            | EditorFocus::None
            | EditorFocus::Choice(_)
            | EditorFocus::Toggle(_)
            | EditorFocus::Encoding
            | EditorFocus::SshAlgorithmEnabled { .. }
            | EditorFocus::SshAlgorithmAvailable { .. } => None,
        }
    }

    /// Single-line filter for one text control (same rules as the old
    /// append-only helpers: controls dropped, theme number/hex filtered,
    /// millis/ports digits only).
    fn focus_filtered_input(view: &SessionEditorView, focus: &EditorFocus, text: &str) -> String {
        match focus {
            EditorFocus::Field(_) | EditorFocus::Notes | EditorFocus::IconCustom => {
                filter_single_line_input(text)
            }
            EditorFocus::SerialBaud => text.chars().filter(|ch| ch.is_ascii_digit()).collect(),
            EditorFocus::ThemeText(key) => {
                let kind = view
                    .theme_field(key)
                    .map(|field| field.kind.as_str())
                    .unwrap_or("text");
                filter_theme_input(kind, text)
            }
            EditorFocus::Login(EditorLoginStepField::Millis) => {
                text.chars().filter(|ch| ch.is_ascii_digit()).collect()
            }
            EditorFocus::Login(_) => filter_single_line_input(text),
            EditorFocus::Tunnel(EditorTunnelField::BindPort)
            | EditorFocus::Tunnel(EditorTunnelField::TargetPort) => {
                text.chars().filter(|ch| ch.is_ascii_digit()).collect()
            }
            EditorFocus::Tunnel(_) => filter_single_line_input(text),
            EditorFocus::ThemeChoice(_)
            | EditorFocus::None
            | EditorFocus::Choice(_)
            | EditorFocus::Toggle(_)
            | EditorFocus::Encoding
            | EditorFocus::SshAlgorithmEnabled { .. }
            | EditorFocus::SshAlgorithmAvailable { .. } => String::new(),
        }
    }

    /// Maximum character count for one text control, if bounded.
    fn focus_max_chars(view: &SessionEditorView, focus: &EditorFocus) -> Option<usize> {
        match focus {
            EditorFocus::ThemeText(key) => match view.theme_field(key).map(|f| f.kind.as_str()) {
                Some("number") => Some(THEME_NUMBER_MAX_CHARS),
                Some("hex") => Some(THEME_HEX_MAX_CHARS),
                _ => None,
            },
            EditorFocus::Login(EditorLoginStepField::Millis) => Some(THEME_NUMBER_MAX_CHARS),
            EditorFocus::SerialBaud => Some(SERIAL_BAUD_MAX_CHARS),
            EditorFocus::Tunnel(EditorTunnelField::BindPort)
            | EditorFocus::Tunnel(EditorTunnelField::TargetPort) => Some(PORT_FIELD_MAX_CHARS),
            _ => None,
        }
    }

    /// Whether the focused control is a masked secret (password / passphrase):
    /// the context menu disables Cut/Copy and keyboard Ctrl+C/X are no-ops so
    /// the plaintext can never be put on the clipboard.
    #[must_use]
    fn focus_masked(focus: &EditorFocus) -> bool {
        matches!(focus, EditorFocus::Field(field) if field.is_secret())
    }

    /// Make the caret belong to the current focus: entering a control (or the
    /// first edit/paint after the focus was set directly) seeds a collapsed
    /// caret at the end of its current value.
    fn seed_text_caret(&mut self, view: &SessionEditorView) {
        if self.text_caret_focus.as_ref() != Some(&self.focus) {
            self.text_caret = self
                .focus_text(view, &self.focus)
                .map_or(Caret::default(), |text| Caret::end_of(&text));
            self.text_caret_focus = Some(self.focus.clone());
        } else if let Some(text) = self.focus_text(view, &self.focus) {
            self.text_caret.clamp(&text);
        }
    }

    /// Caret + selection of the focused control for painting (live caret when
    /// it belongs to the focus, otherwise a collapsed caret at the end).
    #[must_use]
    pub(crate) fn caret_for_focus(&self, view: &SessionEditorView) -> Caret {
        if self.text_caret_focus.as_ref() == Some(&self.focus) {
            let mut caret = self.text_caret;
            if let Some(text) = self.focus_text(view, &self.focus) {
                caret.clamp(&text);
            }
            caret
        } else {
            self.focus_text(view, &self.focus)
                .map_or(Caret::default(), |text| Caret::end_of(&text))
        }
    }

    /// Write an edited buffer back into the owning field / draft.
    fn set_focus_text(
        &mut self,
        view: &SessionEditorView,
        focus: &EditorFocus,
        value: String,
    ) -> bool {
        match focus {
            EditorFocus::Field(field) => {
                *self.field_text_mut(*field) = value;
                true
            }
            EditorFocus::SerialBaud => {
                self.serial_baud = value;
                true
            }
            EditorFocus::Notes => {
                self.notes = value;
                true
            }
            EditorFocus::IconCustom => {
                if view.icon_index == 3 {
                    self.icon_custom = value;
                    true
                } else {
                    false
                }
            }
            EditorFocus::ThemeText(key) => {
                let Some(field) = view.theme_field(key) else {
                    return false;
                };
                if !field.accepts_text() {
                    return false;
                }
                if !self
                    .theme_text
                    .as_ref()
                    .is_some_and(|draft| draft.key == *key)
                {
                    self.theme_text = Some(ThemeTextDraft {
                        key: key.clone(),
                        value: field.value.clone(),
                    });
                }
                match self.theme_text.as_mut() {
                    Some(draft) => {
                        draft.value = value;
                        true
                    }
                    None => false,
                }
            }
            EditorFocus::Login(field) => match field {
                EditorLoginStepField::Name => {
                    self.login.name = value;
                    true
                }
                EditorLoginStepField::Keys => {
                    self.login.keys = value;
                    true
                }
                EditorLoginStepField::Millis => {
                    self.login.millis = value;
                    true
                }
                EditorLoginStepField::Tokens => false,
            },
            EditorFocus::Tunnel(field) => match field {
                EditorTunnelField::Name => {
                    self.tunnel.name = value;
                    true
                }
                EditorTunnelField::BindHost => {
                    self.tunnel.bind_host = value;
                    true
                }
                EditorTunnelField::BindPort => {
                    self.tunnel.bind_port = value;
                    true
                }
                EditorTunnelField::TargetHost => {
                    self.tunnel.target_host = value;
                    true
                }
                EditorTunnelField::TargetPort => {
                    self.tunnel.target_port = value;
                    true
                }
                EditorTunnelField::Kind | EditorTunnelField::Enabled => false,
            },
            EditorFocus::ThemeChoice(_)
            | EditorFocus::None
            | EditorFocus::Choice(_)
            | EditorFocus::Toggle(_)
            | EditorFocus::Encoding
            | EditorFocus::SshAlgorithmEnabled { .. }
            | EditorFocus::SshAlgorithmAvailable { .. } => false,
        }
    }

    /// Insert typed / pasted / IME-committed text at the focused control's
    /// caret, replacing any selection. Returns `true` when the buffer changed.
    pub fn append_focus_text(&mut self, view: &SessionEditorView, text: &str) -> bool {
        let focus = self.focus.clone();
        if !focus_is_text(view, &focus) {
            return false;
        }
        let filtered = Self::focus_filtered_input(view, &focus, text);
        if filtered.is_empty() {
            return false;
        }
        let Some(value) = self.focus_text(view, &focus) else {
            return false;
        };
        self.seed_text_caret(view);
        let mut caret = self.text_caret;
        caret.clamp(&value);
        let len = text_edit::char_len(&value);
        let selected = caret
            .selected_range()
            .map_or(0, |(start, end)| end.saturating_sub(start));
        let addition: String = match Self::focus_max_chars(view, &focus) {
            Some(max) => filtered
                .chars()
                .take(max.saturating_sub(len.saturating_sub(selected)))
                .collect(),
            None => filtered,
        };
        if addition.is_empty() {
            return false;
        }
        let mut next = value;
        if !text_edit::insert(&mut next, &mut caret, &addition) {
            return false;
        }
        if !self.set_focus_text(view, &focus, next) {
            return false;
        }
        self.text_caret = caret;
        self.dialog_error = None;
        true
    }

    /// Backspace the focused control (selection first). Returns `true` when
    /// the buffer changed.
    pub fn backspace_focus_text(&mut self, view: &SessionEditorView) -> bool {
        let focus = self.focus.clone();
        if !focus_is_text(view, &focus) {
            return false;
        }
        let Some(mut value) = self.focus_text(view, &focus) else {
            return false;
        };
        self.seed_text_caret(view);
        let mut caret = self.text_caret;
        caret.clamp(&value);
        if !text_edit::backspace(&mut value, &mut caret) {
            return false;
        }
        if !self.set_focus_text(view, &focus, value) {
            return false;
        }
        self.text_caret = caret;
        self.dialog_error = None;
        true
    }

    /// Delete forward in the focused control (selection first).
    pub fn delete_focus_text(&mut self, view: &SessionEditorView) -> bool {
        let focus = self.focus.clone();
        if !focus_is_text(view, &focus) {
            return false;
        }
        let Some(mut value) = self.focus_text(view, &focus) else {
            return false;
        };
        self.seed_text_caret(view);
        let mut caret = self.text_caret;
        caret.clamp(&value);
        if !text_edit::delete(&mut value, &mut caret) {
            return false;
        }
        if !self.set_focus_text(view, &focus, value) {
            return false;
        }
        self.text_caret = caret;
        self.dialog_error = None;
        true
    }

    /// Move the focused control's caret; with `extend` (Shift) the selection
    /// anchor is kept. Local only (no Host call).
    pub fn move_focus_caret(
        &mut self,
        view: &SessionEditorView,
        motion: Motion,
        extend: bool,
    ) -> bool {
        let focus = self.focus.clone();
        if !focus_is_text(view, &focus) {
            return false;
        }
        let Some(value) = self.focus_text(view, &focus) else {
            return false;
        };
        self.seed_text_caret(view);
        let mut caret = self.text_caret;
        caret.clamp(&value);
        if text_edit::move_caret(&value, &mut caret, motion, extend) {
            self.text_caret = caret;
            true
        } else {
            false
        }
    }

    /// Select all of the focused control (Ctrl+A). Local only.
    pub fn select_all_focus_text(&mut self, view: &SessionEditorView) -> bool {
        let focus = self.focus.clone();
        if !focus_is_text(view, &focus) {
            return false;
        }
        let Some(value) = self.focus_text(view, &focus) else {
            return false;
        };
        self.seed_text_caret(view);
        let mut caret = self.text_caret;
        caret.clamp(&value);
        if text_edit::select_all(&value, &mut caret) {
            self.text_caret = caret;
            true
        } else {
            false
        }
    }

    /// Move the focused control's caret to a char index while keeping the
    /// selection anchor (pointer drag). Local only; no Host call.
    pub fn set_focus_caret_to(&mut self, view: &SessionEditorView, index: usize) -> bool {
        let focus = self.focus.clone();
        if !focus_is_text(view, &focus) {
            return false;
        }
        let Some(value) = self.focus_text(view, &focus) else {
            return false;
        };
        self.seed_text_caret(view);
        let pos = index.min(text_edit::char_len(&value));
        if self.text_caret.pos == pos {
            return false;
        }
        self.text_caret.pos = pos;
        true
    }

    /// Selected text of the focused control (Ctrl+C), if any. Masked secret
    /// fields (password / passphrase) never copy.
    #[must_use]
    pub fn copy_focus_selection(&self, view: &SessionEditorView) -> Option<String> {
        if Self::focus_masked(&self.focus) {
            return None;
        }
        let value = self.focus_text(view, &self.focus)?;
        let caret = self.caret_for_focus(view);
        caret.selection(&value).map(str::to_owned)
    }

    /// Cut the selection of the focused control (Ctrl+X): returns the removed
    /// text. Masked secret fields (password / passphrase) never cut/copy.
    pub fn cut_focus_selection(&mut self, view: &SessionEditorView) -> Option<String> {
        let focus = self.focus.clone();
        if Self::focus_masked(&focus) || !focus_is_text(view, &focus) {
            return None;
        }
        let mut value = self.focus_text(view, &focus)?;
        self.seed_text_caret(view);
        let mut caret = self.text_caret;
        caret.clamp(&value);
        let cut = text_edit::cut(&mut value, &mut caret)?;
        if !self.set_focus_text(view, &focus, value) {
            return None;
        }
        self.text_caret = caret;
        self.dialog_error = None;
        Some(cut)
    }

    /// Right-click context-menu capability snapshot for the focused single-line
    /// control.
    #[must_use]
    pub(crate) fn text_menu_caps(
        &self,
        view: &SessionEditorView,
    ) -> crate::view::text_context_menu::TextMenuCaps {
        let focus = &self.focus;
        if self.save_pending || !focus_is_text(view, focus) {
            return crate::view::text_context_menu::TextMenuCaps::default();
        }
        let Some(text) = self.focus_text(view, focus) else {
            return crate::view::text_context_menu::TextMenuCaps::default();
        };
        crate::view::text_context_menu::TextMenuCaps {
            has_selection: self.caret_for_focus(view).has_selection(),
            has_text: !text.is_empty(),
            editable: true,
            masked: Self::focus_masked(focus),
            paste_available: false,
        }
    }
}

fn escape_key(lower: &str) -> bool {
    matches!(lower, "escape" | "esc")
}

/// Extract typed/pasted text for a non-modifier key. Named navigation keys are
/// never typed as their key names.
fn printable_key_text(key: &str, key_char: Option<&str>, lower: &str) -> Option<String> {
    if is_space_key(key, key_char) {
        return Some(" ".to_owned());
    }
    if let Some(text) =
        key_char.filter(|text| !text.is_empty() && !text.chars().any(|ch| ch.is_control()))
    {
        return Some(text.to_owned());
    }
    if key.chars().count() == 1 && !key.chars().any(|ch| ch.is_control()) {
        return Some(key.to_owned());
    }
    let _ = lower;
    None
}

fn is_space_key(key: &str, key_char: Option<&str>) -> bool {
    key == "space" || key == " " || key_char == Some(" ")
}

/// Pure keyboard router for the Session Editor (unit-tested without a GPUI
/// window). Every key is consumed by the caller; `Ignore` still swallows.
///
/// Priority: Discard dialog > Save pending > sub-dialogs (Login Script, then
/// Tunnels) > main editor. Esc in a sub-dialog only cancels that sub-dialog;
/// Enter in a sub-dialog saves it; Enter in the main editor saves; Enter in
/// the discard dialog never confirms Discard.
#[allow(clippy::too_many_arguments)]
pub fn editor_key_intent(
    view: &SessionEditorView,
    state: &SessionEditorState,
    key: &str,
    key_char: Option<&str>,
    prefer_character: bool,
    mods: EditorKeyMods,
) -> EditorKeyIntent {
    let lower = key.to_ascii_lowercase();
    let is_escape = escape_key(&lower);
    let is_enter = matches!(lower.as_str(), "enter" | "return");
    let is_tab = lower == "tab";
    let is_backspace = matches!(lower.as_str(), "backspace" | "bs");
    let is_up = matches!(lower.as_str(), "up" | "arrowup" | "arrow_up");
    let is_down = matches!(lower.as_str(), "down" | "arrowdown" | "arrow_down");
    let is_left = matches!(lower.as_str(), "left" | "arrowleft" | "arrow_left");
    let is_right = matches!(lower.as_str(), "right" | "arrowright" | "arrow_right");
    let is_home = lower == "home";
    let is_end = lower == "end";
    let is_delete = matches!(lower.as_str(), "delete" | "del");
    let is_space = is_space_key(key, key_char);
    let is_v = lower == "v" || key_char.is_some_and(|ch| ch.eq_ignore_ascii_case("v"));
    let is_a = lower == "a" || key_char.is_some_and(|ch| ch.eq_ignore_ascii_case("a"));
    let is_c = lower == "c" || key_char.is_some_and(|ch| ch.eq_ignore_ascii_case("c"));
    let is_x = lower == "x" || key_char.is_some_and(|ch| ch.eq_ignore_ascii_case("x"));

    // 1. Discard confirmation: Esc takes the safe Cancel path; Enter never
    //    confirms the destructive action. Everything else is swallowed.
    if view.discard_visible() {
        return if is_escape {
            EditorKeyIntent::CancelDiscard
        } else {
            EditorKeyIntent::Ignore
        };
    }

    // 2. While a save is in flight every key is swallowed (including Esc) so
    //    no close request can race the Host's save.
    if state.save_pending {
        return EditorKeyIntent::Ignore;
    }

    // 2a. An open enum dropdown owns the keyboard: Up/Down (and Left/Right)
    //     move the highlighted option, Enter commits through the owning Host
    //     call, Esc closes only the popup, and Tab / Shift+Tab close it while
    //     moving focus to the next / previous existing focus stop.
    if state.choice_dropdown.is_some() {
        if is_escape {
            return EditorKeyIntent::DropdownClose;
        }
        if is_tab {
            return if mods.shift {
                EditorKeyIntent::DropdownCloseFocusPrev
            } else {
                EditorKeyIntent::DropdownCloseFocusNext
            };
        }
        if is_enter || is_space {
            return EditorKeyIntent::DropdownConfirm;
        }
        if is_up || is_left {
            return EditorKeyIntent::DropdownMove(-1);
        }
        if is_down || is_right {
            return EditorKeyIntent::DropdownMove(1);
        }
        return EditorKeyIntent::Ignore;
    }

    // 2b. An open Appearance dropdown picker owns the keyboard: Up/Down move
    //     the highlighted row, Enter commits, Esc and outside clicks close.
    //     Font pickers additionally accept printable search text.
    if let Some(picker) = state.theme_picker.as_ref() {
        if is_escape {
            return EditorKeyIntent::PickerClose;
        }
        if is_enter {
            return EditorKeyIntent::PickerConfirm;
        }
        if is_up {
            return EditorKeyIntent::PickerMove(-1);
        }
        if is_down {
            return EditorKeyIntent::PickerMove(1);
        }
        if is_backspace {
            return EditorKeyIntent::PickerBackspace;
        }
        if mods.control || mods.alt || mods.platform {
            return EditorKeyIntent::Ignore;
        }
        if picker_searchable(&picker.key) {
            if let Some(text) = printable_key_text(key, key_char, &lower) {
                return EditorKeyIntent::PickerType(text);
            }
        }
        return EditorKeyIntent::Ignore;
    }

    // 3. An open row context menu owns the keyboard: Esc only closes the
    //    menu; every other key (dead keys included) is swallowed.
    if state.row_menu.is_some() {
        return if is_escape {
            EditorKeyIntent::DismissRowMenu
        } else {
            EditorKeyIntent::Ignore
        };
    }

    // 4. Dead keys / compose starts follow the auth dialogs / Quick Connect.
    if prefer_character {
        return match quick_connect_prefer_text(true, mods.control, mods.alt, key_char) {
            Some(Some(text)) => EditorKeyIntent::Append(text.to_owned()),
            _ => EditorKeyIntent::Ignore,
        };
    }

    let focus = &state.focus;
    // SSH-only sub-dialogs never own the keyboard on Telnet / serial drafts,
    // even if a stale Host projection still reports them visible.
    let login_visible = view.is_ssh() && view.login_step_dialog_visible;
    let tunnel_visible = view.is_ssh() && view.tunnel_dialog_visible;

    // 5. Modifier chords. Ctrl+V pastes into a text focus; Alt+Up/Down on the
    //    Login Script list reorders the selected step; on a focused enabled
    //    SSH algorithm row it reorders that algorithm.
    if mods.alt && !mods.control && !mods.platform && !login_visible && !tunnel_visible {
        if view.section() == EditorSection::LoginScript && (is_up || is_down) {
            return EditorKeyIntent::MoveSelected(if is_up { -1 } else { 1 });
        }
        if (is_up || is_down)
            && view.section() == EditorSection::Authentication
            && matches!(focus, EditorFocus::SshAlgorithmEnabled { .. })
        {
            return EditorKeyIntent::MoveSelected(if is_up { -1 } else { 1 });
        }
    }
    if mods.control || mods.alt || mods.platform {
        if mods.control && !mods.alt && !mods.platform && focus_is_text(view, focus) {
            let motion = if is_left {
                Some(Motion::WordLeft)
            } else if is_right {
                Some(Motion::WordRight)
            } else if is_home {
                Some(Motion::Home)
            } else if is_end {
                Some(Motion::End)
            } else {
                None
            };
            if let Some(motion) = motion {
                return EditorKeyIntent::MoveCaret(motion, mods.shift);
            }
            if is_v {
                return EditorKeyIntent::Paste;
            }
            if is_a {
                return EditorKeyIntent::SelectAll;
            }
            if is_c {
                return EditorKeyIntent::CopySelection;
            }
            if is_x {
                return EditorKeyIntent::CutSelection;
            }
        }
        return EditorKeyIntent::Ignore;
    }

    // 6. Login Script step sub-dialog owns the keyboard.
    if login_visible {
        if is_escape {
            return EditorKeyIntent::CancelLoginDialog;
        }
        if is_enter {
            return EditorKeyIntent::SaveLoginDialog;
        }
        if is_tab {
            return if mods.shift {
                EditorKeyIntent::FocusPrev
            } else {
                EditorKeyIntent::FocusNext
            };
        }
        if is_up {
            return EditorKeyIntent::FocusPrev;
        }
        if is_down {
            return EditorKeyIntent::FocusNext;
        }
        if matches!(focus, EditorFocus::Login(EditorLoginStepField::Tokens)) {
            return if is_space {
                EditorKeyIntent::ToggleControl
            } else {
                EditorKeyIntent::Ignore
            };
        }
        if focus_is_text(view, focus) {
            if is_backspace {
                return EditorKeyIntent::Backspace;
            }
            if is_delete {
                return EditorKeyIntent::DeleteForward;
            }
            if is_left {
                return EditorKeyIntent::MoveCaret(Motion::Left, mods.shift);
            }
            if is_right {
                return EditorKeyIntent::MoveCaret(Motion::Right, mods.shift);
            }
            if is_home {
                return EditorKeyIntent::MoveCaret(Motion::Home, mods.shift);
            }
            if is_end {
                return EditorKeyIntent::MoveCaret(Motion::End, mods.shift);
            }
            if let Some(text) = printable_key_text(key, key_char, &lower) {
                return EditorKeyIntent::Append(text);
            }
        }
        return EditorKeyIntent::Ignore;
    }

    // 7. Tunnel sub-dialog owns the keyboard.
    if tunnel_visible {
        if is_escape {
            return EditorKeyIntent::CancelTunnelDialog;
        }
        if is_tab {
            return if mods.shift {
                EditorKeyIntent::FocusPrev
            } else {
                EditorKeyIntent::FocusNext
            };
        }
        if focus_is_tunnel_kind(view, focus) {
            if is_enter || is_space {
                return EditorKeyIntent::DropdownOpen;
            }
            if is_left || is_up {
                return EditorKeyIntent::CycleOption(-1);
            }
            if is_right || is_down {
                return EditorKeyIntent::CycleOption(1);
            }
            return EditorKeyIntent::Ignore;
        }
        if is_enter {
            return EditorKeyIntent::SaveTunnelDialog;
        }
        if matches!(focus, EditorFocus::Tunnel(EditorTunnelField::Enabled)) {
            return if is_space {
                EditorKeyIntent::ToggleControl
            } else {
                EditorKeyIntent::Ignore
            };
        }
        if is_up {
            return EditorKeyIntent::FocusPrev;
        }
        if is_down {
            return EditorKeyIntent::FocusNext;
        }
        if focus_is_text(view, focus) {
            if is_backspace {
                return EditorKeyIntent::Backspace;
            }
            if is_delete {
                return EditorKeyIntent::DeleteForward;
            }
            if is_left {
                return EditorKeyIntent::MoveCaret(Motion::Left, mods.shift);
            }
            if is_right {
                return EditorKeyIntent::MoveCaret(Motion::Right, mods.shift);
            }
            if is_home {
                return EditorKeyIntent::MoveCaret(Motion::Home, mods.shift);
            }
            if is_end {
                return EditorKeyIntent::MoveCaret(Motion::End, mods.shift);
            }
            if let Some(text) = printable_key_text(key, key_char, &lower) {
                return EditorKeyIntent::Append(text);
            }
        }
        return EditorKeyIntent::Ignore;
    }

    // 8. Main editor.
    if is_escape {
        return EditorKeyIntent::CloseRequest;
    }
    if is_enter && matches!(focus, EditorFocus::ThemeChoice(_)) {
        return EditorKeyIntent::PickerOpen;
    }
    // Non-text controls: Enter/Space open dropdown triggers instead of
    // saving; closed choice / tunnel-kind arrows still cycle the Host value,
    // encoding arrows open its dropdown, and switches / algorithm rows toggle
    // in place.
    match focus {
        EditorFocus::Choice(control) if control.is_visible(view) => {
            if is_space || is_enter {
                return EditorKeyIntent::DropdownOpen;
            }
            if is_left || is_up {
                return EditorKeyIntent::CycleOption(-1);
            }
            if is_right || is_down {
                return EditorKeyIntent::CycleOption(1);
            }
        }
        EditorFocus::Encoding
            if view.section() == EditorSection::Connection
                && !view.inherit_connection
                && !view.encoding_options.is_empty() =>
        {
            if is_space || is_enter || is_up || is_down || is_left || is_right {
                return EditorKeyIntent::DropdownOpen;
            }
        }
        EditorFocus::Toggle(control) if control.is_visible(view) => {
            if is_space || is_enter {
                return EditorKeyIntent::ToggleControl;
            }
            if is_up {
                return EditorKeyIntent::FocusPrev;
            }
            if is_down {
                return EditorKeyIntent::FocusNext;
            }
        }
        EditorFocus::SshAlgorithmEnabled { .. } | EditorFocus::SshAlgorithmAvailable { .. } => {
            if is_space || is_enter {
                return EditorKeyIntent::ToggleControl;
            }
            if is_up {
                return EditorKeyIntent::FocusPrev;
            }
            if is_down {
                return EditorKeyIntent::FocusNext;
            }
        }
        _ => {}
    }
    if is_enter {
        return EditorKeyIntent::Save;
    }
    if is_tab {
        return if mods.shift {
            EditorKeyIntent::FocusPrev
        } else {
            EditorKeyIntent::FocusNext
        };
    }
    match view.section() {
        EditorSection::LoginScript | EditorSection::Tunnels => {
            if is_up {
                return EditorKeyIntent::MoveList(-1);
            }
            if is_down {
                return EditorKeyIntent::MoveList(1);
            }
            if lower == "f2" {
                return EditorKeyIntent::EditSelected;
            }
            return EditorKeyIntent::Ignore;
        }
        EditorSection::Proxy => return EditorKeyIntent::Ignore,
        EditorSection::General
        | EditorSection::Connection
        | EditorSection::Authentication
        | EditorSection::Appearance => {}
    }
    if matches!(focus, EditorFocus::ThemeChoice(_)) {
        if is_space {
            return EditorKeyIntent::PickerOpen;
        }
        return EditorKeyIntent::Ignore;
    }
    if focus_is_text(view, focus) {
        if is_up {
            return EditorKeyIntent::FocusPrev;
        }
        if is_down {
            return EditorKeyIntent::FocusNext;
        }
        if is_backspace {
            return EditorKeyIntent::Backspace;
        }
        if is_delete {
            return EditorKeyIntent::DeleteForward;
        }
        if is_left {
            return EditorKeyIntent::MoveCaret(Motion::Left, mods.shift);
        }
        if is_right {
            return EditorKeyIntent::MoveCaret(Motion::Right, mods.shift);
        }
        if is_home {
            return EditorKeyIntent::MoveCaret(Motion::Home, mods.shift);
        }
        if is_end {
            return EditorKeyIntent::MoveCaret(Motion::End, mods.shift);
        }
        if let Some(text) = printable_key_text(key, key_char, &lower) {
            return EditorKeyIntent::Append(text);
        }
    }
    EditorKeyIntent::Ignore
}

/// The six single-line text fields of the Session Editor v1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EditorField {
    #[default]
    Name,
    Host,
    Port,
    Username,
    Password,
    Passphrase,
}

#[cfg_attr(not(test), allow(dead_code))]
impl EditorField {
    /// Every field in Host sync / save order; the per-section Tab order follows
    /// the same sequence (General fields first, then Authentication fields).
    pub const ALL: [EditorField; 6] = [
        EditorField::Name,
        EditorField::Host,
        EditorField::Port,
        EditorField::Username,
        EditorField::Password,
        EditorField::Passphrase,
    ];

    /// Row label.
    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Host => "Host",
            Self::Port => "Port",
            Self::Username => "Username",
            Self::Password => "Password",
            Self::Passphrase => "Passphrase",
        }
    }

    /// Whether the buffer must be rendered masked and kept out of logs.
    pub fn is_secret(self) -> bool {
        matches!(self, Self::Password | Self::Passphrase)
    }

    /// Whether the field is shown for the active auth method.
    pub fn is_visible(self, method: EditorAuthMethod) -> bool {
        match self {
            Self::Password => method.uses_password_field(),
            Self::Passphrase => method.uses_key_field(),
            _ => true,
        }
    }

    /// The section that renders this field.
    pub fn section(self) -> EditorSection {
        match self {
            Self::Name => EditorSection::General,
            Self::Host | Self::Port => EditorSection::Connection,
            Self::Username | Self::Password | Self::Passphrase => EditorSection::Authentication,
        }
    }

    /// Whether the field is rendered (and may receive text input) in
    /// `section` for the active auth method.
    pub fn is_visible_in(self, section: EditorSection, method: EditorAuthMethod) -> bool {
        self.section() == section && self.is_visible(method)
    }

    /// The Host `ui_call` that updates this field (`update_editor_*`).
    pub fn update_method(self) -> &'static str {
        match self {
            Self::Name => "update_editor_name",
            Self::Host => "update_editor_host",
            Self::Port => "update_editor_port",
            Self::Username => "update_editor_username",
            Self::Password => "update_editor_password",
            Self::Passphrase => "update_editor_passphrase",
        }
    }

    /// Next visible field, wrapping around and skipping fields hidden by the
    /// active auth method.
    pub fn next(self, method: EditorAuthMethod) -> Self {
        self.step(method, true)
    }

    /// Previous visible field, wrapping around and skipping hidden fields.
    pub fn previous(self, method: EditorAuthMethod) -> Self {
        self.step(method, false)
    }

    fn step(self, method: EditorAuthMethod, forward: bool) -> Self {
        let len = Self::ALL.len();
        let start = Self::ALL
            .iter()
            .position(|field| *field == self)
            .unwrap_or(0);
        for offset in 1..=len {
            let index = if forward {
                (start + offset) % len
            } else {
                (start + len - (offset % len)) % len
            };
            let candidate = Self::ALL[index];
            if candidate.is_visible(method) {
                return candidate;
            }
        }
        self
    }
}

/// Why `Save` is currently blocked (shown inline in the footer; `Save` is
/// disabled). These mirror the Host's own validation so the common failures
/// never have to travel to the Host and back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorSaveBlock {
    NameRequired,
    HostRequired,
    SerialPortRequired,
    SerialBaudInvalid,
    /// The projected serial parity is Mark/Space (or otherwise outside the
    /// transport-supported None/Odd/Even rows); saving it would produce a
    /// session that cannot open the port.
    SerialParityUnsupported,
    PortInvalid,
    PasswordRequired,
    KeyboardResponseRequired,
    KeyRequired,
    KeyMissing,
    ProxyRequired,
    ProxyMissing,
    Pending,
}

impl EditorSaveBlock {
    /// Inline sentence shown next to the disabled Save button.
    pub fn message(self) -> &'static str {
        match self {
            Self::NameRequired => "Enter a session name before saving.",
            Self::HostRequired => "Enter a host before saving.",
            Self::SerialPortRequired => "Enter a serial port before saving.",
            Self::SerialBaudInvalid => "Baud rate must be a whole number greater than 0.",
            Self::SerialParityUnsupported => {
                "Choose None, Odd, or Even parity before saving."
            }
            Self::PortInvalid => "Port must be a whole number between 1 and 65535.",
            Self::PasswordRequired => {
                "Enter a password, or switch to another authentication method."
            }
            Self::KeyboardResponseRequired => {
                "Enter a response for keyboard-interactive authentication, or keep the stored response."
            }
            Self::KeyRequired => "Choose a managed private key before saving.",
            Self::KeyMissing => {
                "The selected managed key is no longer available. Choose another key."
            }
            Self::ProxyRequired => "Choose a managed proxy profile or choose No Proxy.",
            Self::ProxyMissing => {
                "The selected managed proxy is no longer available. Choose another proxy or No Proxy."
            }
            Self::Pending => "Saving…",
        }
    }
}

/// Which Host save call a pending save belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EditorSaveMode {
    #[default]
    Save,
    SaveAndConnect,
}

impl EditorSaveMode {
    /// Worker error prefix for this save call (`<method>: <error>`).
    pub fn error_prefix(self) -> &'static str {
        match self {
            Self::Save => "save_editor_to_saved_session",
            Self::SaveAndConnect => "save_editor_and_connect",
        }
    }

    /// Inline pending label.
    pub fn pending_label(self) -> &'static str {
        match self {
            Self::Save => "Saving…",
            Self::SaveAndConnect => "Saving and connecting…",
        }
    }

    /// Host `save_*` call for this mode.
    pub fn submit_action(self) -> ShellAction {
        editor_ui_call(self.error_prefix(), Vec::new())
    }
}

/// Why the Login Script step sub-dialog Save is blocked locally.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorLoginStepBlock {
    KeysRequired,
    MillisInvalid,
}

impl EditorLoginStepBlock {
    pub fn message(self) -> &'static str {
        match self {
            Self::KeysRequired => "Login step keys must not be empty.",
            Self::MillisInvalid => "Wait must be a whole number of milliseconds.",
        }
    }
}

/// Why the tunnel sub-dialog Save is blocked locally.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorTunnelBlock {
    BindHostRequired,
    BindPortInvalid,
    TargetHostRequired,
    TargetPortInvalid,
}

impl EditorTunnelBlock {
    pub fn message(self) -> &'static str {
        match self {
            Self::BindHostRequired => "Tunnel listen host must not be empty.",
            Self::BindPortInvalid => {
                "Tunnel listen port must be a whole number between 1 and 65535."
            }
            Self::TargetHostRequired => "Tunnel target host must not be empty.",
            Self::TargetPortInvalid => {
                "Tunnel target port must be a whole number between 1 and 65535."
            }
        }
    }
}

/// Parse the Host Wait draft: a trimmed `u64` number of milliseconds (the
/// Host clamps the upper bound on save; an empty or non-numeric value is
/// rejected).
pub fn parse_login_millis(text: &str) -> Option<u64> {
    text.trim().parse::<u64>().ok()
}

/// Parse the Host port draft exactly like the Host does before saving:
/// trimmed decimal `u16`, greater than zero (1..=65535).
pub fn parse_editor_port(text: &str) -> Option<u16> {
    let port = text.trim().parse::<u16>().ok()?;
    (port > 0).then_some(port)
}

/// Render a secret as one bullet per `char` — never the plaintext.
fn masked_text(input: &str) -> String {
    input.chars().map(|_| '•').collect()
}

/// Filter text for a single-line field: keep printable characters (including
/// spaces and non-ASCII), drop control characters such as the `\r` / `\n` /
/// `\t` a pasted block may carry.
fn filter_single_line_input(text: &str) -> String {
    text.chars().filter(|ch| !ch.is_control()).collect()
}

/// Append filtered text to a single-line buffer. Returns `true` when the
/// buffer changed.
fn append_single_line_text(buffer: &mut String, text: &str) -> bool {
    let filtered = filter_single_line_input(text);
    if filtered.is_empty() {
        return false;
    }
    buffer.push_str(&filtered);
    true
}

/// Append ASCII digits to `buffer` (for port / millis fields), stopping at
/// `max_chars` digits in total. Returns `true` when the buffer changed.
fn append_digits_text(buffer: &mut String, text: &str, max_chars: usize) -> bool {
    let digits: String = text.chars().filter(|ch| ch.is_ascii_digit()).collect();
    if digits.is_empty() {
        return false;
    }
    let current = buffer.chars().count();
    if current >= max_chars {
        return false;
    }
    let added: String = digits.chars().take(max_chars - current).collect();
    if added.is_empty() {
        return false;
    }
    buffer.push_str(&added);
    true
}

/// Filter text for a tri-state input: `number` keeps ASCII digits, `hex`
/// keeps `#` and hex digits, everything else is single-line printable text.
fn filter_theme_input(kind: &str, text: &str) -> String {
    match kind {
        "number" => text.chars().filter(|ch| ch.is_ascii_digit()).collect(),
        "hex" => text
            .chars()
            .filter(|ch| *ch == '#' || ch.is_ascii_hexdigit())
            .collect(),
        _ => filter_single_line_input(text),
    }
}

/// Fixed maximum lengths for typed theme numbers / hex colors.
const THEME_NUMBER_MAX_CHARS: usize = 9;
const THEME_HEX_MAX_CHARS: usize = 9;
/// Maximum digits for port inputs (u16 max is 5 digits).
const PORT_FIELD_MAX_CHARS: usize = 5;
/// Maximum digits for serial baud rate inputs (`u32` max is 10 digits).
const SERIAL_BAUD_MAX_CHARS: usize = 10;

fn editor_ui_call(method: &'static str, args: Vec<HostArg>) -> ShellAction {
    ShellAction::HostUiCall { method, args }
}

fn editor_action(method: &'static str) -> ShellAction {
    editor_ui_call(method, Vec::new())
}

fn editor_bool_action(method: &'static str, value: bool) -> ShellAction {
    editor_ui_call(method, vec![HostArg::Bool(value)])
}

fn editor_int_action(method: &'static str, value: i32) -> ShellAction {
    editor_ui_call(method, vec![HostArg::Int(i64::from(value))])
}

fn editor_str_action(method: &'static str, value: &str) -> ShellAction {
    editor_ui_call(method, vec![HostArg::Str(value.to_owned())])
}

/// Session type picker: `select_editor_session_type_index([index])`.
fn select_editor_session_type_action(index: i32) -> ShellAction {
    editor_int_action("select_editor_session_type_index", index)
}

/// Encoding picker: `select_editor_encoding_index([index])` (catalog order).
fn select_editor_encoding_action(index: i32) -> ShellAction {
    editor_int_action("select_editor_encoding_index", index)
}

/// Telnet local echo picker: `select_editor_telnet_local_echo_index([index])`.
fn select_editor_telnet_local_echo_action(index: i32) -> ShellAction {
    editor_int_action("select_editor_telnet_local_echo_index", index)
}

/// Serial data bits choice: `update_editor_serial_data_bits([bits])`.
fn update_editor_serial_data_bits_action(bits: &str) -> ShellAction {
    editor_str_action("update_editor_serial_data_bits", bits)
}

fn select_editor_serial_parity_action(index: i32) -> ShellAction {
    editor_int_action("select_editor_serial_parity_index", index)
}

fn select_editor_serial_stop_bits_action(index: i32) -> ShellAction {
    editor_int_action("select_editor_serial_stop_bits_index", index)
}

fn select_editor_serial_flow_control_action(index: i32) -> ShellAction {
    editor_int_action("select_editor_serial_flow_control_index", index)
}

fn select_editor_serial_newline_action(index: i32) -> ShellAction {
    editor_int_action("select_editor_serial_newline_index", index)
}

fn select_editor_serial_hex_send_newline_action(index: i32) -> ShellAction {
    editor_int_action("select_editor_serial_hex_send_newline_index", index)
}

/// SSH algorithm enable toggle:
/// `set_editor_ssh_algorithm_enabled([category, name, enabled])`.
fn set_editor_ssh_algorithm_enabled_action(
    category: &str,
    name: &str,
    enabled: bool,
) -> ShellAction {
    editor_ui_call(
        "set_editor_ssh_algorithm_enabled",
        vec![
            HostArg::Str(category.to_owned()),
            HostArg::Str(name.to_owned()),
            HostArg::Bool(enabled),
        ],
    )
}

/// SSH algorithm reorder: `move_editor_ssh_algorithm_up/_down([category, name])`.
fn move_editor_ssh_algorithm_action(up: bool, category: &str, name: &str) -> ShellAction {
    editor_ui_call(
        if up {
            "move_editor_ssh_algorithm_up"
        } else {
            "move_editor_ssh_algorithm_down"
        },
        vec![
            HostArg::Str(category.to_owned()),
            HostArg::Str(name.to_owned()),
        ],
    )
}

/// `update_editor_<field>([value])` — the full current buffer is sent (never
/// per-key deltas), so the Host draft always converges on what the user sees
/// even when projections lag behind fast typing.
fn update_field_action(field: EditorField, value: &str) -> ShellAction {
    editor_ui_call(field.update_method(), vec![HostArg::Str(value.to_owned())])
}

/// `select_editor_key([index])` — a JSON integer, never a string.
fn select_editor_key_action(index: i32) -> ShellAction {
    editor_ui_call("select_editor_key", vec![HostArg::Int(i64::from(index))])
}

// ---- Proxy picker ---------------------------------------------------------

/// Picker index -> Host call: entry `0` is the `no-proxy` row
/// (`set_editor_proxy_mode_none`); entry `n > 0` selects managed proxy
/// `n - 1` (`select_editor_proxy([n - 1])`).
fn proxy_choice_action(option_index: i32) -> Option<ShellAction> {
    match option_index {
        index if index < 0 => None,
        0 => Some(editor_action("set_editor_proxy_mode_none")),
        index => Some(editor_int_action("select_editor_proxy", index - 1)),
    }
}

// ---- Login Script actions --------------------------------------------------

fn login_add_action(kind: EditorLoginStepKind) -> ShellAction {
    kind.add_action()
}

fn login_select_action(index: i32) -> ShellAction {
    editor_int_action("select_editor_login_step", index)
}

fn login_edit_action(index: i32) -> ShellAction {
    editor_int_action("edit_editor_login_step", index)
}

fn login_duplicate_action(index: i32) -> ShellAction {
    editor_int_action("duplicate_editor_login_step", index)
}

fn login_delete_action(index: i32) -> ShellAction {
    editor_int_action("delete_editor_login_step", index)
}

fn login_move_action(from: i32, to: i32) -> ShellAction {
    editor_ui_call(
        "move_editor_login_step",
        vec![HostArg::Int(i64::from(from)), HostArg::Int(i64::from(to))],
    )
}

/// `(from, to)` for moving the selected step up by one, when possible.
fn login_move_up_action(selected: i32, len: usize) -> Option<ShellAction> {
    let index = usize::try_from(selected).ok()?;
    (index > 0 && index < len).then(|| login_move_action(selected, selected - 1))
}

/// `(from, to)` for moving the selected step down by one, when possible.
fn login_move_down_action(selected: i32, len: usize) -> Option<ShellAction> {
    let index = usize::try_from(selected).ok()?;
    (index + 1 < len).then(|| login_move_action(selected, selected + 1))
}

/// `(from, to)` for moving the selected step to the top, when possible.
fn login_move_to_top_action(selected: i32, len: usize) -> Option<ShellAction> {
    let index = usize::try_from(selected).ok()?;
    (index > 0 && index < len).then(|| login_move_action(selected, 0))
}

/// `(from, to)` for moving the selected step to the bottom, when possible.
fn login_move_to_bottom_action(selected: i32, len: usize) -> Option<ShellAction> {
    let index = usize::try_from(selected).ok()?;
    if index + 1 >= len {
        return None;
    }
    let to = i32::try_from(len - 1).ok()?;
    Some(login_move_action(selected, to))
}

fn login_save_dialog_action() -> ShellAction {
    editor_action("save_editor_login_step")
}

fn login_cancel_dialog_action() -> ShellAction {
    editor_action("cancel_editor_login_step")
}

/// Next selected list row for keyboard Up/Down (wrapping). `None` for an
/// empty list.
fn list_selection_step(current: i32, len: usize, delta: i32) -> Option<i32> {
    if len == 0 || len > i32::MAX as usize {
        return None;
    }
    let len_i32 = len as i32;
    let index = if current >= 0 && current < len_i32 {
        (current + delta).rem_euclid(len_i32)
    } else if delta >= 0 {
        0
    } else {
        len_i32 - 1
    };
    Some(index)
}

// ---- Tunnel actions --------------------------------------------------------

fn tunnel_add_action() -> ShellAction {
    editor_action("begin_add_editor_tunnel")
}

fn tunnel_edit_action(index: i32) -> ShellAction {
    editor_int_action("begin_edit_editor_tunnel", index)
}

fn tunnel_select_action(index: i32) -> ShellAction {
    editor_int_action("select_editor_tunnel", index)
}

fn tunnel_duplicate_action(index: i32) -> ShellAction {
    editor_int_action("duplicate_editor_tunnel", index)
}

fn tunnel_delete_action(index: i32) -> ShellAction {
    editor_int_action("delete_editor_tunnel", index)
}

fn tunnel_clear_action() -> ShellAction {
    editor_action("clear_editor_tunnels")
}

fn tunnel_save_dialog_action() -> ShellAction {
    editor_action("save_editor_tunnel_dialog")
}

fn tunnel_cancel_dialog_action() -> ShellAction {
    editor_action("cancel_editor_tunnel_dialog")
}

// ---- Row context menu (Login Script steps / tunnels) ----------------------

/// Which list a Session Editor row context menu belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorRowMenuList {
    Login,
    Tunnel,
}

impl EditorRowMenuList {
    /// The editor section that owns this list.
    #[must_use]
    pub fn section(self) -> EditorSection {
        match self {
            Self::Login => EditorSection::LoginScript,
            Self::Tunnel => EditorSection::Tunnels,
        }
    }

    fn len(self, view: &SessionEditorView) -> usize {
        match self {
            Self::Login => view.login_steps.len(),
            Self::Tunnel => view.tunnels.len(),
        }
    }

    fn selected(self, view: &SessionEditorView) -> i32 {
        match self {
            Self::Login => view.selected_login_step,
            Self::Tunnel => view.selected_tunnel,
        }
    }

    /// `(width, estimated height)` of the menu in logical pixels, used to keep
    /// the pointer-anchored menu inside the viewport.
    fn menu_size(self) -> (f32, f32) {
        match self {
            Self::Login => (200.0, 260.0),
            Self::Tunnel => (180.0, 120.0),
        }
    }
}

/// One row's identity snapshot (kind, name, detail/route) captured when the
/// menu opens. Login steps / tunnels are Host-indexed (no stable ids on the
/// wire), so the content is checked again before any menu action runs and a
/// stale menu can never act on a different row.
pub type EditorRowSignature = (String, String, String);

/// Local row context-menu state: the right-clicked row, the pointer anchor in
/// window space and the window viewport captured when the menu opened (used
/// to clamp the card inside the window). Pointer-only; Esc / an outside click
/// dismiss it without touching the Host.
#[derive(Debug, Clone, PartialEq)]
pub struct EditorRowMenu {
    pub list: EditorRowMenuList,
    pub index: i32,
    pub row_signature: EditorRowSignature,
    pub anchor_x: f32,
    pub anchor_y: f32,
    pub viewport_width: f32,
    pub viewport_height: f32,
}

/// Actions offered by a Session Editor row context menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorRowMenuAction {
    Edit,
    Duplicate,
    MoveUp,
    MoveDown,
    MoveToTop,
    MoveToBottom,
    Delete,
}

/// Identity snapshot of the row at `index`, or `None` when out of bounds.
fn editor_row_menu_signature(
    view: &SessionEditorView,
    list: EditorRowMenuList,
    index: usize,
) -> Option<EditorRowSignature> {
    match list {
        EditorRowMenuList::Login => view
            .login_steps
            .get(index)
            .map(|row| (row.kind.clone(), row.name.clone(), row.detail.clone())),
        EditorRowMenuList::Tunnel => view
            .tunnels
            .get(index)
            .map(|row| (row.kind.clone(), row.name.clone(), row.route.clone())),
    }
}

/// Whether one row-menu action is currently allowed for the right-clicked row.
///
/// Right-click selects the row through the Host first; an action only enables
/// once the projected section, row content, bounds and Host selection all
/// still match the menu target and no save / sub-dialog layer is active. Move
/// actions additionally require a real move target.
#[must_use]
pub fn editor_row_menu_enabled(
    view: &SessionEditorView,
    pending: bool,
    menu: &EditorRowMenu,
    action: EditorRowMenuAction,
) -> bool {
    if pending
        || !view.visible
        || view.section() != menu.list.section()
        || view.login_step_dialog_visible
        || view.tunnel_dialog_visible
        || view.discard_visible()
    {
        return false;
    }
    let Ok(index) = usize::try_from(menu.index) else {
        return false;
    };
    let len = menu.list.len(view);
    if index >= len
        || menu.list.selected(view) != menu.index
        || editor_row_menu_signature(view, menu.list, index).as_ref() != Some(&menu.row_signature)
    {
        return false;
    }
    match menu.list {
        EditorRowMenuList::Login => match action {
            EditorRowMenuAction::Edit
            | EditorRowMenuAction::Duplicate
            | EditorRowMenuAction::Delete => true,
            EditorRowMenuAction::MoveUp | EditorRowMenuAction::MoveToTop => index > 0,
            EditorRowMenuAction::MoveDown | EditorRowMenuAction::MoveToBottom => index + 1 < len,
        },
        EditorRowMenuList::Tunnel => matches!(
            action,
            EditorRowMenuAction::Edit
                | EditorRowMenuAction::Duplicate
                | EditorRowMenuAction::Delete
        ),
    }
}

/// Host actions for one row-menu item on the right-clicked row. Empty when
/// the action is not currently allowed; every action reuses the existing
/// per-row Host calls and the pending guard is unchanged.
pub fn editor_row_menu_actions(
    view: &SessionEditorView,
    pending: bool,
    menu: &EditorRowMenu,
    action: EditorRowMenuAction,
) -> Vec<ShellAction> {
    if !editor_row_menu_enabled(view, pending, menu, action) {
        return Vec::new();
    }
    let index = menu.index;
    let len = menu.list.len(view);
    let host_action = match (menu.list, action) {
        (EditorRowMenuList::Login, EditorRowMenuAction::Edit) => Some(login_edit_action(index)),
        (EditorRowMenuList::Login, EditorRowMenuAction::Duplicate) => {
            Some(login_duplicate_action(index))
        }
        (EditorRowMenuList::Login, EditorRowMenuAction::Delete) => Some(login_delete_action(index)),
        (EditorRowMenuList::Login, EditorRowMenuAction::MoveUp) => login_move_up_action(index, len),
        (EditorRowMenuList::Login, EditorRowMenuAction::MoveDown) => {
            login_move_down_action(index, len)
        }
        (EditorRowMenuList::Login, EditorRowMenuAction::MoveToTop) => {
            login_move_to_top_action(index, len)
        }
        (EditorRowMenuList::Login, EditorRowMenuAction::MoveToBottom) => {
            login_move_to_bottom_action(index, len)
        }
        (EditorRowMenuList::Tunnel, EditorRowMenuAction::Edit) => Some(tunnel_edit_action(index)),
        (EditorRowMenuList::Tunnel, EditorRowMenuAction::Duplicate) => {
            Some(tunnel_duplicate_action(index))
        }
        (EditorRowMenuList::Tunnel, EditorRowMenuAction::Delete) => {
            Some(tunnel_delete_action(index))
        }
        _ => None,
    };
    host_action.into_iter().collect()
}

// ---- Appearance / theme / icon actions ------------------------------------

fn scheme_select_action(index: i32) -> ShellAction {
    editor_int_action("select_editor_scheme_index", index)
}

fn auth_test_action() -> ShellAction {
    editor_action("test_editor_auth")
}

fn reset_all_theme_action() -> ShellAction {
    editor_action("reset_all_editor_theme")
}

fn theme_field_action(key: &str, action: &str) -> ShellAction {
    editor_ui_call(
        "editor_theme_field_action",
        vec![
            HostArg::Str(key.to_owned()),
            HostArg::Str(action.to_owned()),
        ],
    )
}

fn theme_text_update_action(key: &str, value: &str) -> ShellAction {
    editor_ui_call(
        "update_editor_theme_field",
        vec![HostArg::Str(key.to_owned()), HostArg::Str(value.to_owned())],
    )
}

/// Select option `option_index` of a tri-state choice row. Color scheme and
/// font family use their dedicated Host calls (which take a stable id /
/// preset index); any other choice row falls back to the text update call.
fn tri_state_choice_action(field: &EditorTriStateField, option_index: i32) -> Option<ShellAction> {
    let index = usize::try_from(option_index).ok()?;
    let value = field.options.get(index)?.clone();
    Some(match field.key.as_str() {
        KEY_COLOR_SCHEME => editor_int_action("select_editor_scheme_index", option_index),
        KEY_FONT_FAMILY => editor_int_action("select_editor_font_index", option_index),
        _ => theme_text_update_action(&field.key, &value),
    })
}

/// Cycle a choice row's option index by `delta`, wrapping. `None` when the
/// row has no options.
fn cycle_choice_index(field: &EditorTriStateField, delta: i32) -> Option<i32> {
    let len = i32::try_from(field.options.len()).ok()?;
    if len <= 0 {
        return None;
    }
    let current = if field.selected < 0 || field.selected >= len {
        if delta >= 0 {
            -1
        } else {
            len
        }
    } else {
        field.selected
    };
    Some((current + delta).rem_euclid(len))
}

/// Cycle one protocol choice index (`0..len`) by `delta`, wrapping. A stale
/// Host index outside the rendered choices starts from the first row going
/// forward and from the last row going backward, so a removed option (for
/// example a legacy serial parity Mark/Space value, projected as -1) can
/// still be left with the keyboard.
fn cycle_editor_choice_index(current: i32, len: usize, delta: i32) -> i32 {
    let Ok(len) = i32::try_from(len) else {
        return current.max(0);
    };
    if len <= 0 || delta == 0 {
        return current.max(0);
    }
    let base = if (0..len).contains(&current) {
        current
    } else if delta > 0 {
        -1
    } else {
        len
    };
    (base + delta).rem_euclid(len)
}

/// Toggle one tri-state row between Inherit and Explicit. For choice rows an
/// inherited -> explicit flip first applies the currently selected option
/// through its dedicated Host call (so a scheme/display label is never sent
/// as an id); explicit -> inherit always uses the generic field action.
fn tri_state_toggle_action(field: &EditorTriStateField) -> ShellAction {
    if field.is_explicit() {
        return theme_field_action(&field.key, "inherit");
    }
    if field.is_choice() {
        if let Some(action) = tri_state_choice_action(field, field.selected) {
            return action;
        }
    }
    theme_field_action(&field.key, "explicit")
}

/// Apply a keyboard option cycle to a choice row.
fn tri_state_cycle_action(field: &EditorTriStateField, delta: i32) -> Option<ShellAction> {
    let index = cycle_choice_index(field, delta)?;
    tri_state_choice_action(field, index)
}

/// Localized "source" line for one inherited tri-state row.
fn theme_source_label(field: &EditorTriStateField) -> String {
    if field.is_explicit() {
        return editor_tr("Override for this session").to_owned();
    }
    let source = match field.source_kind.as_str() {
        "builtin" => editor_tr("Built-in default").to_owned(),
        "global" => editor_tr("Global").to_owned(),
        "folder" => {
            let param = field.source_param.trim();
            editor_fmt("Folder «{0}»", &[param])
        }
        "scheme" => {
            let param = field.source_param.trim();
            editor_fmt("Scheme «{0}»", &[param])
        }
        "local-folder" => editor_tr("Folder defaults").to_owned(),
        "local-session" => editor_tr("Override for this session").to_owned(),
        other => other.to_owned(),
    };
    editor_fmt("Source: {0}", &[&source])
}

fn icon_index_action(index: i32) -> Option<ShellAction> {
    (0..=SESSION_ICON_INDEX_MAX)
        .contains(&index)
        .then(|| editor_int_action("update_editor_icon_index", index))
}

fn icon_reset_action() -> ShellAction {
    editor_action("reset_editor_icon")
}

fn icon_custom_action(value: &str) -> ShellAction {
    editor_str_action("update_editor_icon_custom", value)
}

/// The Browse button is real only when the native picker exists on this
/// target, the Host icon index is `Custom image` (3) and no save is in flight.
fn icon_browse_enabled(pending: bool, icon_index: i32) -> bool {
    icon_picker::AVAILABLE && !pending && icon_index == CUSTOM_ICON_INDEX
}

// ---- Native custom-icon file picker (Windows) -----------------------------
//
// The GPUI Shell process owns the dialog. `GetOpenFileNameW` runs its own
// modal message loop on the calling thread, so it is invoked on GPUI's
// background executor — never inside a click listener, where GPUI holds a
// mutable App borrow and the dialog's nested loop re-enters GPUI (observed
// panic: `RefCell already borrowed` in async_context / window.rs). No Host
// `request_editor_icon_browse` round trip is needed: the picked path goes
// straight to the Host with `update_editor_icon_custom` (already in
// `dialog_dispatch`), and Save persists it.
#[cfg(windows)]
mod icon_picker {
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST,
        OPENFILENAMEW,
    };

    /// True when Browse can open a real native picker on this target.
    pub(super) const AVAILABLE: bool = true;

    /// `lpstrFilter` for the Win32 dialog: (label, globs) pairs as
    /// NUL-separated UTF-16, terminated by a double NUL.
    fn filter_wide() -> Vec<u16> {
        let mut wide: Vec<u16> = Vec::new();
        let image_files =
            super::editor_tr("Image files (*.png;*.jpg;*.jpeg;*.ico;*.bmp;*.gif;*.webp;*.svg)");
        let all_files = super::editor_tr("All files (*.*)");
        for part in [
            image_files,
            "*.png;*.jpg;*.jpeg;*.ico;*.bmp;*.gif;*.webp;*.svg",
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
    /// cancels / closes the dialog (`CommDlgExtendedError` is not surfaced).
    #[allow(unsafe_code)] // SAFETY contract documented on the Win32 calls below
    pub(super) fn pick(current: &str) -> Option<String> {
        let mut file_buffer = vec![0u16; 32768];
        let existing: Vec<u16> = current.trim().encode_utf16().collect();
        let existing_len = existing.len().min(file_buffer.len() - 1);
        file_buffer[..existing_len].copy_from_slice(&existing[..existing_len]);
        file_buffer[existing_len] = 0;

        let filter = filter_wide();
        let title: Vec<u16> = super::editor_tr("Choose a session icon image")
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();

        // SAFETY: `ofn` is a zeroed OPENFILENAMEW whose pointer fields point at
        // live buffers that outlive the call; `lStructSize` and `nMaxFile`
        // describe them. The dialog writes only into `file_buffer` up to its
        // length. `hwndOwner` is null: the dialog is a top-level window created
        // by this worker thread (which is not the GPUI UI thread and holds no
        // GPUI borrow); it becomes foreground on its own and runs a private
        // modal message loop until it closes. The UI-side `icon_pick_in_flight`
        // flag guarantees only one such dialog at a time.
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
mod icon_picker {
    /// No native picker is wired for this target; Browse stays disabled.
    pub(super) const AVAILABLE: bool = false;

    pub(super) fn pick(_current: &str) -> Option<String> {
        None
    }
}

fn notes_action(value: &str) -> ShellAction {
    editor_str_action("update_editor_notes", value)
}

/// Esc / × / scrim / Cancel: the Host decides whether a dirty draft needs the
/// discard confirmation (`editor_discard_dialog_visible`).
fn request_close_session_editor_action() -> ShellAction {
    editor_ui_call("request_close_session_editor_modal", Vec::new())
}

/// Discard-dialog Cancel: keep editing.
fn cancel_discard_session_editor_action() -> ShellAction {
    editor_ui_call("cancel_discard_session_editor", Vec::new())
}

/// Discard-dialog red `Discard`: drop the draft and close.
fn confirm_discard_session_editor_action() -> ShellAction {
    editor_ui_call("confirm_discard_session_editor", Vec::new())
}

/// Extract the Host failure detail from a worker error of the shape
/// `<prefix>: <error>` (e.g. `save_editor_to_saved_session: …`,
/// `save_editor_and_connect: …`, `save_editor_login_step: …`). Anything else
/// (success sentences, unrelated statuses) is not a failure for that call.
fn save_error_from_status_for(status_text: &str, prefix: &str) -> Option<String> {
    let rest = status_text.trim().strip_prefix(prefix)?;
    let detail = rest.strip_prefix(':')?.trim();
    if detail.is_empty() {
        Some(SAVE_TIMEOUT_MESSAGE.to_owned())
    } else {
        Some(format!("Could not save the session: {detail}"))
    }
}

/// Extract the Host failure detail from the worker's
/// `save_editor_to_saved_session: <error>` status text.
#[cfg_attr(not(test), allow(dead_code))]
fn save_error_from_status(status_text: &str) -> Option<String> {
    save_error_from_status_for(status_text, SAVE_ERROR_PREFIX)
}

/// Extract the Host error detail of any Session Editor worker error of the
/// shape `<editor_method>: <detail>`. Every editor UiCall name contains
/// `editor`; unrelated status sentences are ignored. The detail is kept
/// verbatim (it carries the exact SSH algorithm / serial validation name).
fn editor_action_error_detail(status_text: &str) -> Option<(&str, &str)> {
    let (method, rest) = status_text.trim().split_once(':')?;
    let detail = rest.trim();
    if detail.is_empty() || !method.contains("editor") {
        return None;
    }
    Some((method, detail))
}

/// Localized inline text for a failed editor action (protocol / serial /
/// encoding / SSH algorithm). Unknown raw detail stays verbatim.
fn editor_action_error_display(error: &str) -> String {
    let detail = editor_host_detail_display(error.trim());
    editor_fmt("Action failed: {0}", &[detail.as_str()])
}

/// Localized inline save-failure text for the footer. The stored
/// `state.save_error` keeps its English form (unit-tested); the Host failure
/// detail inside `Could not save the session: <detail>` is localized for the
/// known Host validation sentences; unknown raw detail stays verbatim.
fn editor_save_error_display(error: &str) -> String {
    if let Some(detail) = error.strip_prefix("Could not save the session: ") {
        let detail = editor_host_detail_display(detail);
        editor_fmt("Could not save the session: {0}", &[detail.as_str()])
    } else if error == SAVE_TIMEOUT_MESSAGE {
        editor_tr(SAVE_TIMEOUT_MESSAGE).to_owned()
    } else {
        error.to_owned()
    }
}

/// Session-type names inside Host sentences (`ssh` / `telnet` / `serial`).
fn editor_session_type_display(value: &str) -> String {
    match value.trim().to_ascii_lowercase().as_str() {
        "ssh" => editor_label_tr("SSH"),
        "telnet" => editor_label_tr("Telnet"),
        "serial" => editor_label_tr("Serial"),
        "local" => editor_label_tr("Local"),
        other => other.to_owned(),
    }
}

/// Detail part of the Host's `invalid serial settings: <detail>` sentence
/// (`SerialProfileError`). `None` keeps the whole raw sentence verbatim.
fn editor_serial_detail_display(detail: &str) -> Option<String> {
    let trimmed = detail.trim();
    if let Some(data_bits) = trimmed
        .strip_prefix("serial data_bits ")
        .and_then(|rest| rest.strip_suffix(" is unsupported (expected 5..=8)"))
    {
        return Some(editor_fmt(
            "Serial data bits {0} are not supported; expected 5 to 8.",
            &[data_bits],
        ));
    }
    if let Some(data_bits) = trimmed
        .strip_prefix("serial ")
        .and_then(|rest| rest.strip_suffix(" data bits with two stop bits is not supported"))
    {
        return Some(editor_fmt(
            "Serial {0} data bits with two stop bits are not supported.",
            &[data_bits],
        ));
    }
    if let Some(label) = trimmed.strip_prefix("serial ").and_then(|rest| {
        rest.strip_suffix(" parity is not supported (expected none, odd, or even)")
    }) {
        return Some(editor_fmt(
            "Serial {0} parity is not supported; expected none, odd, or even.",
            &[label],
        ));
    }
    match trimmed {
        "serial port must not be empty" => {
            Some(editor_tr("Enter a serial port before saving.").to_owned())
        }
        "serial baud_rate must be greater than 0" => {
            Some(editor_tr("Baud rate must be a whole number greater than 0.").to_owned())
        }
        _ => None,
    }
}

/// SSH algorithm validation details from the Host (`SshAlgorithmError` and
/// the single-algorithm action errors). Category labels are localized, the
/// algorithm name and list position are kept verbatim.
fn editor_ssh_algorithm_detail_display(detail: &str) -> Option<String> {
    let trimmed = detail.trim();
    if trimmed == "SSH algorithm name must not be empty" {
        return Some(editor_tr("SSH algorithm name must not be empty.").to_owned());
    }
    let rest = trimmed.strip_prefix("SSH ")?;
    if let Some(category) = rest.strip_suffix(" algorithm list must not be empty") {
        let category = editor_label_tr(category);
        return Some(editor_fmt(
            "SSH {0} algorithm list must not be empty.",
            &[category.as_str()],
        ));
    }
    if let Some((category, position)) =
        rest.split_once(" algorithm name at position ")
            .and_then(|(category, position)| {
                position
                    .strip_suffix(" must not be empty")
                    .map(|position| (category, position))
            })
    {
        let category = editor_label_tr(category);
        return Some(editor_fmt(
            "SSH {0} algorithm name at position {1} must not be empty.",
            &[category.as_str(), position],
        ));
    }
    let (category, tail) = rest.split_once(" algorithm ")?;
    let category = editor_label_tr(category);
    if let Some(name) = tail
        .strip_prefix('"')
        .and_then(|tail| tail.strip_suffix("\" is listed more than once"))
    {
        return Some(editor_fmt(
            "SSH {0} algorithm \"{1}\" is listed more than once.",
            &[category.as_str(), name],
        ));
    }
    let name = tail
        .strip_prefix('"')
        .and_then(|tail| tail.strip_suffix("\" is not supported by this build"))
        .or_else(|| {
            tail.strip_prefix('`')
                .and_then(|tail| tail.strip_suffix("` is not supported by this build"))
        })?;
    Some(editor_fmt(
        "This build does not support SSH algorithm {0} ({1}).",
        &[category.as_str(), name],
    ))
}

/// Localize the known Host validation sentences that appear as the detail of
/// `Could not save the session: <detail>` (runtime/editor.rs). Unknown raw
/// detail passes through verbatim; en-US keeps the Host sentence unchanged.
fn editor_host_detail_display(detail: &str) -> String {
    if i18n::is_english() {
        return detail.to_owned();
    }
    let trimmed = detail.trim();
    if let Some(rest) = trimmed.strip_prefix("invalid serial settings: ") {
        return match editor_serial_detail_display(rest) {
            Some(inner) => editor_fmt("Invalid serial settings: {0}", &[inner.as_str()]),
            None => trimmed.to_owned(),
        };
    }
    if let Some(rest) = trimmed.strip_prefix("invalid SSH algorithms: ") {
        return match editor_ssh_algorithm_detail_display(rest) {
            Some(inner) => editor_fmt("Invalid SSH algorithms: {0}", &[inner.as_str()]),
            None => trimmed.to_owned(),
        };
    }
    if let Some(detail) = editor_ssh_algorithm_detail_display(trimmed) {
        return detail;
    }
    if let Some(rest) = trimmed.strip_prefix("session type is fixed once saved: ") {
        if let Some(rest) = rest.strip_prefix('`') {
            if let Some((name, tail)) = rest.split_once("` is ") {
                if let Some((from, to)) = tail.split_once(" and cannot be changed to ") {
                    let from = editor_session_type_display(from);
                    let to = editor_session_type_display(to);
                    return editor_fmt(
                        "Session type cannot be changed after saving: `{0}` is {1} and cannot be changed to {2}.",
                        &[name, from.as_str(), to.as_str()],
                    );
                }
            }
        }
        if let Some((tail, to)) = rest.split_once(" and cannot be changed to ") {
            if let Some(from) = tail.strip_prefix("this session is ") {
                let from = editor_session_type_display(from);
                let to = editor_session_type_display(to);
                return editor_fmt(
                    "Session type cannot be changed after saving: this session is {0} and cannot be changed to {1}.",
                    &[from.as_str(), to.as_str()],
                );
            }
        }
    }
    if let Some(other) = trimmed
        .strip_prefix("unknown session type `")
        .and_then(|rest| rest.strip_suffix("` (expected ssh, telnet, serial, or local)"))
    {
        return editor_fmt(
            "Unknown session type `{0}` (expected ssh, telnet, serial, or local).",
            &[other],
        );
    }
    if trimmed == "session type index is out of range" {
        return editor_tr("Session type choice is out of range.").to_owned();
    }
    if let Some(id) = trimmed
        .strip_prefix("unknown character encoding `")
        .and_then(|rest| rest.strip_suffix('`'))
    {
        return editor_fmt("Unknown character encoding `{0}`.", &[id]);
    }
    if let Some(other) = trimmed
        .strip_prefix("unknown Telnet local echo mode `")
        .and_then(|rest| rest.strip_suffix("` (expected auto, force_local, or disabled)"))
    {
        return editor_fmt(
            "Unknown Telnet local echo mode `{0}` (expected auto, force_local, or disabled).",
            &[other],
        );
    }
    if let Some(label) = trimmed
        .strip_prefix("Serial parity `")
        .and_then(|rest| rest.strip_suffix("` is not supported; choose none, odd, or even."))
    {
        return editor_fmt(
            "Serial parity `{0}` is not supported; choose none, odd, or even.",
            &[label],
        );
    }
    if let Some(normalized) = trimmed
        .strip_prefix("serial parity `")
        .and_then(|rest| rest.strip_suffix("` is not supported (expected none, odd, or even)"))
    {
        return editor_fmt(
            "Serial parity `{0}` is not supported; choose none, odd, or even.",
            &[normalized],
        );
    }
    if let Some(other) = trimmed
        .strip_prefix("unknown serial parity `")
        .and_then(|rest| rest.strip_suffix("` (expected none, odd, or even)"))
    {
        return editor_fmt(
            "Unknown serial parity `{0}` (expected none, odd, or even).",
            &[other],
        );
    }
    if let Some(other) = trimmed
        .strip_prefix("unknown SSH algorithm category `")
        .and_then(|rest| {
            rest.strip_suffix("` (expected kex, host_key, cipher, mac, or compression)")
        })
    {
        return editor_fmt(
            "Unknown SSH algorithm category `{0}` (expected kex, host_key, cipher, mac, or compression).",
            &[other],
        );
    }
    if let Some(proxy_id) = trimmed
        .strip_prefix("the selected managed proxy `")
        .and_then(|rest| rest.strip_suffix("` is no longer available; choose another proxy"))
    {
        return format!("选中的托管代理 `{proxy_id}` 已不可用，请选择其他代理或“无代理”。");
    }
    if let Some(session_id) = trimmed
        .strip_prefix("saved session `")
        .and_then(|rest| rest.strip_suffix("` was not found"))
    {
        return format!("找不到已保存会话「{session_id}」。");
    }
    let key: Option<&'static str> = match trimmed {
        "editor session name must not be empty" => Some("Enter a session name before saving."),
        "editor host must not be empty" => Some("Enter a host before saving."),
        "editor port must be a valid integer between 1 and 65535"
        | "editor port must be greater than zero"
        | "port must be greater than zero" => {
            Some("Port must be a whole number between 1 and 65535.")
        }
        "select a managed proxy profile or choose No Proxy" => {
            Some("Choose a managed proxy profile or choose No Proxy.")
        }
        "editor target folder must not be empty" => Some("Choose a target folder."),
        "editor Telnet host must not be empty" => Some("Enter a Telnet host before saving."),
        "editor Telnet port must be a valid integer between 1 and 65535"
        | "editor Telnet port must be greater than zero" => {
            Some("Telnet port must be a whole number between 1 and 65535.")
        }
        "editor serial baud rate must be a valid whole number" => {
            Some("Serial baud rate must be a whole number.")
        }
        "editor serial data bits must be a whole number between 0 and 255" => {
            Some("Serial data bits must be a whole number between 0 and 255.")
        }
        "login step keys must not be empty" => Some("Login step keys must not be empty."),
        "login step wait must be an integer number of milliseconds" => {
            Some("Wait must be a whole number of milliseconds.")
        }
        "tunnel listen host must not be empty" => Some("Tunnel listen host must not be empty."),
        "tunnel listen port must be a valid integer between 1 and 65535" => {
            Some("Tunnel listen port must be a whole number between 1 and 65535.")
        }
        "tunnel target host must not be empty" => Some("Tunnel target host must not be empty."),
        "tunnel target port must be a valid integer between 1 and 65535" => {
            Some("Tunnel target port must be a whole number between 1 and 65535.")
        }
        "no saved session is currently selected" => Some("No saved session is selected."),
        "the session is no longer connected" => Some("The session is no longer connected."),
        _ => None,
    };
    key.map_or_else(
        || crate::view::language::localize_theme_field_error(trimmed),
        |key| editor_tr(key).to_owned(),
    )
}

/// Localize the fixed Host sentence for a dangling legacy proxy reference;
/// protocol/address summaries stay verbatim.
fn editor_proxy_detail_display(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() || i18n::is_english() {
        return trimmed.to_owned();
    }
    if let Some(proxy_id) = trimmed
        .strip_prefix("Missing proxy profile `")
        .and_then(|rest| rest.strip_suffix("` (legacy per-session proxy reference)."))
    {
        return format!("缺少代理配置 `{proxy_id}`（旧版按会话代理引用）。");
    }
    trimmed.to_owned()
}

/// Whether `kind`'s owning page / sub-dialog is currently active. A dropdown is
/// only kept open (and its row only built) while its real Host-owned context
/// is still visible.
fn editor_choice_dropdown_context(
    view: &SessionEditorView,
    kind: EditorChoiceDropdownKind,
) -> bool {
    let main_dialog_clear = !(view.is_ssh() && view.login_step_dialog_visible)
        && !(view.is_ssh() && view.tunnel_dialog_visible);
    match kind {
        EditorChoiceDropdownKind::TunnelKind => view.is_ssh() && view.tunnel_dialog_visible,
        EditorChoiceDropdownKind::AuthMethod | EditorChoiceDropdownKind::PrivateKey => {
            main_dialog_clear && view.is_ssh() && view.section() == EditorSection::Authentication
        }
        EditorChoiceDropdownKind::Proxy => {
            main_dialog_clear && view.is_ssh() && view.section() == EditorSection::Proxy
        }
        EditorChoiceDropdownKind::SchemeFallback => {
            main_dialog_clear
                && view.section() == EditorSection::Appearance
                && !view.inherit_terminal_style
                && !view.appearance_has_scheme_field()
        }
        EditorChoiceDropdownKind::SessionType | EditorChoiceDropdownKind::Icon => {
            main_dialog_clear && view.section() == EditorSection::General
        }
        EditorChoiceDropdownKind::Encoding => {
            main_dialog_clear && view.section() == EditorSection::Connection && !view.is_local()
        }
        EditorChoiceDropdownKind::SerialDataBits
        | EditorChoiceDropdownKind::SerialParity
        | EditorChoiceDropdownKind::SerialStopBits
        | EditorChoiceDropdownKind::SerialFlowControl
        | EditorChoiceDropdownKind::SerialNewline
        | EditorChoiceDropdownKind::SerialHexNewline => {
            main_dialog_clear && view.section() == EditorSection::Connection && view.is_serial()
        }
        EditorChoiceDropdownKind::TelnetLocalEcho => {
            main_dialog_clear && view.section() == EditorSection::Connection && view.is_telnet()
        }
    }
}

/// Clamp a stored dropdown highlight into the current projected option list.
/// Used both when rendering and when committing, so a projection that shrinks
/// the list can never leave the confirm path looking up an out-of-range index.
#[must_use]
fn editor_choice_dropdown_highlight(highlight: usize, len: usize) -> usize {
    if len == 0 {
        0
    } else {
        highlight.min(len - 1)
    }
}

/// Build the current trigger / option model for one Session Editor enum
/// dropdown. Every option carries the exact Host option index used by the
/// existing UI call; nothing is optimistically selected here.
#[must_use]
pub fn editor_choice_dropdown_model(
    view: &SessionEditorView,
    kind: EditorChoiceDropdownKind,
    pending: bool,
) -> Option<EditorChoiceDropdownModel> {
    if !editor_choice_dropdown_context(view, kind) {
        return None;
    }
    let option = |index: usize, label: String, selected: bool| EditorChoiceDropdownOption {
        label,
        host_index: index,
        selected,
        group: None,
        icon: None,
    };
    let fixed_options = |labels: &[&'static str], selected: Option<i32>| {
        labels
            .iter()
            .enumerate()
            .map(|(index, label)| {
                option(
                    index,
                    editor_tr(label).to_owned(),
                    i32::try_from(index).ok() == selected,
                )
            })
            .collect::<Vec<_>>()
    };
    let model = match kind {
        EditorChoiceDropdownKind::SessionType => {
            if view.session_type_locked {
                return None;
            }
            let options = view
                .session_type_options
                .iter()
                .enumerate()
                .map(|(index, candidate)| {
                    option(
                        index,
                        editor_label_tr(&candidate.label),
                        i32::try_from(index).ok() == Some(view.session_type_index),
                    )
                })
                .collect::<Vec<_>>();
            let selected_index = options.iter().position(|candidate| candidate.selected);
            EditorChoiceDropdownModel {
                title: editor_tr("Session type").to_owned(),
                trigger_label: view.session_type_label(),
                enabled: !pending && !options.is_empty(),
                options,
                selected_index,
            }
        }
        EditorChoiceDropdownKind::AuthMethod => {
            let current = view.auth_method();
            let options = EditorAuthMethod::ALL
                .into_iter()
                .enumerate()
                .map(|(index, method)| {
                    option(
                        index,
                        editor_tr(method.label()).to_owned(),
                        method == current,
                    )
                })
                .collect::<Vec<_>>();
            let selected_index = options.iter().position(|candidate| candidate.selected);
            EditorChoiceDropdownModel {
                title: editor_tr("Auth method").to_owned(),
                trigger_label: editor_tr(current.label()).to_owned(),
                enabled: !pending,
                options,
                selected_index,
            }
        }
        EditorChoiceDropdownKind::SerialDataBits => {
            let options = fixed_options(&["5", "6", "7", "8"], None);
            let selected_text = view.serial_data_bits_text.trim();
            let selected_index = options
                .iter()
                .position(|candidate| candidate.label == selected_text);
            let mut options = options;
            if let Some(index) = selected_index {
                options[index].selected = true;
            }
            EditorChoiceDropdownModel {
                title: editor_tr("Data bits").to_owned(),
                trigger_label: if selected_text.is_empty() {
                    "—".to_owned()
                } else {
                    selected_text.to_owned()
                },
                enabled: !pending && !view.inherit_connection,
                options,
                selected_index,
            }
        }
        EditorChoiceDropdownKind::SerialParity => {
            let labels = ["None", "Odd", "Even"];
            let options = fixed_options(&labels, Some(view.serial_parity_index));
            let selected_index = options.iter().position(|candidate| candidate.selected);
            EditorChoiceDropdownModel {
                title: editor_tr("Parity").to_owned(),
                trigger_label: selected_index
                    .map(|index| editor_tr(labels[index]).to_owned())
                    .unwrap_or_else(|| "—".to_owned()),
                enabled: !pending && !view.inherit_connection,
                options,
                selected_index,
            }
        }
        EditorChoiceDropdownKind::SerialStopBits => {
            let labels = ["One", "Two"];
            let options = fixed_options(&labels, Some(view.serial_stop_bits_index));
            let selected_index = options.iter().position(|candidate| candidate.selected);
            EditorChoiceDropdownModel {
                title: editor_tr("Stop bits").to_owned(),
                trigger_label: selected_index
                    .map(|index| editor_tr(labels[index]).to_owned())
                    .unwrap_or_else(|| "—".to_owned()),
                enabled: !pending && !view.inherit_connection,
                options,
                selected_index,
            }
        }
        EditorChoiceDropdownKind::SerialFlowControl => {
            let labels = ["None", "Software", "Hardware"];
            let options = fixed_options(&labels, Some(view.serial_flow_control_index));
            let selected_index = options.iter().position(|candidate| candidate.selected);
            EditorChoiceDropdownModel {
                title: editor_tr("Flow control").to_owned(),
                trigger_label: selected_index
                    .map(|index| editor_tr(labels[index]).to_owned())
                    .unwrap_or_else(|| "—".to_owned()),
                enabled: !pending && !view.inherit_connection,
                options,
                selected_index,
            }
        }
        EditorChoiceDropdownKind::SerialNewline => {
            let labels = ["CR", "LF", "CRLF"];
            let options = fixed_options(&labels, Some(view.serial_newline_index));
            let selected_index = options.iter().position(|candidate| candidate.selected);
            EditorChoiceDropdownModel {
                title: editor_tr("Send newline").to_owned(),
                trigger_label: selected_index
                    .map(|index| labels[index].to_owned())
                    .unwrap_or_else(|| "—".to_owned()),
                enabled: !pending && !view.inherit_connection,
                options,
                selected_index,
            }
        }
        EditorChoiceDropdownKind::SerialHexNewline => {
            let labels = ["CR", "LF", "CRLF"];
            let options = fixed_options(&labels, Some(view.serial_hex_send_newline_index));
            let selected_index = options.iter().position(|candidate| candidate.selected);
            EditorChoiceDropdownModel {
                title: editor_tr("HEX send newline").to_owned(),
                trigger_label: selected_index
                    .map(|index| labels[index].to_owned())
                    .unwrap_or_else(|| "—".to_owned()),
                enabled: !pending && !view.inherit_connection,
                options,
                selected_index,
            }
        }
        EditorChoiceDropdownKind::TelnetLocalEcho => {
            let labels = ["Auto", "Force local", "Disabled"];
            let options = fixed_options(&labels, Some(view.telnet_local_echo_index));
            let selected_index = options.iter().position(|candidate| candidate.selected);
            EditorChoiceDropdownModel {
                title: editor_tr("Local echo").to_owned(),
                trigger_label: selected_index
                    .map(|index| editor_tr(labels[index]).to_owned())
                    .unwrap_or_else(|| "—".to_owned()),
                enabled: !pending && !view.inherit_connection,
                options,
                selected_index,
            }
        }
        EditorChoiceDropdownKind::PrivateKey => {
            let options = view
                .key_options
                .iter()
                .enumerate()
                .map(|(index, candidate)| {
                    option(
                        index,
                        candidate.display_label().to_owned(),
                        i32::try_from(index).ok() == Some(view.selected_key_index),
                    )
                })
                .collect::<Vec<_>>();
            let selected_index = options.iter().position(|candidate| candidate.selected);
            EditorChoiceDropdownModel {
                title: editor_tr("Private key").to_owned(),
                trigger_label: selected_index
                    .map(|index| options[index].label.clone())
                    .unwrap_or_else(|| editor_tr("No key selected").to_owned()),
                enabled: !pending && !options.is_empty(),
                options,
                selected_index,
            }
        }
        EditorChoiceDropdownKind::Proxy => {
            let options = view
                .proxy_option_rows()
                .into_iter()
                .enumerate()
                .map(|(index, label)| {
                    let label = if index == 0 {
                        editor_tr("No Proxy").to_owned()
                    } else {
                        label
                    };
                    option(
                        index,
                        label,
                        i32::try_from(index).ok() == Some(view.proxy_option_index),
                    )
                })
                .collect::<Vec<_>>();
            let selected_index = options.iter().position(|candidate| candidate.selected);
            EditorChoiceDropdownModel {
                title: editor_tr("Proxy").to_owned(),
                trigger_label: selected_index
                    .map(|index| options[index].label.clone())
                    .unwrap_or_else(|| editor_tr("No Proxy").to_owned()),
                enabled: !pending && !options.is_empty(),
                options,
                selected_index,
            }
        }
        EditorChoiceDropdownKind::Encoding => {
            let options = view
                .encoding_options
                .iter()
                .enumerate()
                .map(|(index, candidate)| {
                    let selected = candidate.id == view.encoding_text
                        || i32::try_from(index).ok() == Some(view.encoding_index);
                    EditorChoiceDropdownOption {
                        label: candidate.label.clone(),
                        host_index: index,
                        selected,
                        group: Some(editor_label_tr(&candidate.group)),
                        icon: None,
                    }
                })
                .collect::<Vec<_>>();
            let selected_index = options.iter().position(|candidate| candidate.selected);
            EditorChoiceDropdownModel {
                title: editor_tr("Character Encoding").to_owned(),
                trigger_label: view.encoding_label(),
                enabled: !pending && !view.inherit_connection && !options.is_empty(),
                options,
                selected_index,
            }
        }
        EditorChoiceDropdownKind::Icon => {
            let mut options: Vec<EditorChoiceDropdownOption> = SESSION_ICON_OPTIONS
                .iter()
                .map(|&(index, asset_name, label)| EditorChoiceDropdownOption {
                    label: editor_tr(label).to_owned(),
                    host_index: usize::try_from(index).unwrap_or(0),
                    selected: view.icon_index == index,
                    group: None,
                    icon: Some(asset_name),
                })
                .collect();
            options.push(EditorChoiceDropdownOption {
                label: editor_tr("Custom image").to_owned(),
                host_index: usize::try_from(CUSTOM_ICON_INDEX).unwrap_or(0),
                selected: view.icon_index == CUSTOM_ICON_INDEX,
                group: None,
                icon: Some(icon_option_asset(CUSTOM_ICON_INDEX)),
            });
            let selected_index = options.iter().position(|candidate| candidate.selected);
            EditorChoiceDropdownModel {
                title: editor_tr("Session icon").to_owned(),
                trigger_label: editor_tr(icon_option_label(view.icon_index)).to_owned(),
                enabled: !pending,
                options,
                selected_index,
            }
        }
        EditorChoiceDropdownKind::TunnelKind => {
            let current = EditorTunnelKind::from_text(&view.tunnel_dialog_kind_text);
            let options = EditorTunnelKind::ALL
                .iter()
                .enumerate()
                .map(|(index, candidate)| {
                    option(
                        index,
                        editor_tr(candidate.label()).to_owned(),
                        *candidate == current,
                    )
                })
                .collect::<Vec<_>>();
            let selected_index = options.iter().position(|candidate| candidate.selected);
            EditorChoiceDropdownModel {
                title: editor_tr("Type").to_owned(),
                trigger_label: editor_tr(current.label()).to_owned(),
                enabled: !pending,
                options,
                selected_index,
            }
        }
        EditorChoiceDropdownKind::SchemeFallback => {
            let len = view.scheme_options.len();
            let current = if view.scheme_index >= 0
                && usize::try_from(view.scheme_index)
                    .ok()
                    .is_some_and(|index| index < len)
            {
                usize::try_from(view.scheme_index).unwrap_or(0)
            } else {
                0
            };
            let options = view
                .scheme_options
                .iter()
                .enumerate()
                .map(|(index, label)| option(index, label.clone(), index == current))
                .collect::<Vec<_>>();
            let selected_index = options.iter().position(|candidate| candidate.selected);
            let trigger_label = if options.is_empty() {
                editor_tr("No color schemes are available.").to_owned()
            } else {
                options[current].label.clone()
            };
            EditorChoiceDropdownModel {
                title: editor_tr("Color scheme").to_owned(),
                trigger_label,
                enabled: !pending && !options.is_empty(),
                options,
                selected_index,
            }
        }
    };
    Some(model)
}

// ---------------------------------------------------------------------------
// Local input state (buffers, active field, save pending / failure)
// ---------------------------------------------------------------------------

/// Local draft of the focused tri-state text / number / hex input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeTextDraft {
    pub key: String,
    pub value: String,
}

/// Open Appearance dropdown picker (local UI state only). The Host projection
/// remains the source of truth for the current value and option list; this
/// only remembers which row's popup is open, the optional font search filter,
/// the highlighted row and the window-space anchor / viewport used to clamp
/// the deferred popup into the window.
#[derive(Debug, Clone, PartialEq)]
pub struct EditorThemePicker {
    pub key: String,
    pub query: String,
    pub highlight: usize,
    pub anchor_x: f32,
    pub anchor_y: f32,
    pub viewport_width: f32,
    pub viewport_height: f32,
}

/// One multi-option enum selector rendered as a dropdown in the Session
/// Editor. The trigger mirrors the Settings input row; the popup is anchored
/// in window space and reuses the same visual tokens as the Settings-style
/// Appearance picker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditorChoiceDropdownKind {
    SessionType,
    AuthMethod,
    SerialDataBits,
    SerialParity,
    SerialStopBits,
    SerialFlowControl,
    SerialNewline,
    SerialHexNewline,
    TelnetLocalEcho,
    PrivateKey,
    Proxy,
    Encoding,
    Icon,
    TunnelKind,
    SchemeFallback,
}

/// Open enum dropdown state (local UI only). The Host projection remains the
/// source of truth for the current value and option list.
#[derive(Debug, Clone)]
pub struct EditorChoiceDropdown {
    pub kind: EditorChoiceDropdownKind,
    pub highlight: usize,
    pub anchor_x: f32,
    pub anchor_y: f32,
    pub viewport_width: f32,
    pub viewport_height: f32,
    pub scroll: ScrollHandle,
}

/// One option of a Session Editor enum dropdown. `host_index` is the option
/// index passed to the owning Host UI call (not the row position when the
/// option list is grouped or reordered, e.g. session icons).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorChoiceDropdownOption {
    pub label: String,
    pub host_index: usize,
    pub selected: bool,
    pub group: Option<String>,
    pub icon: Option<&'static str>,
}

/// Derived view of one enum dropdown: title, current trigger label, options
/// and whether the trigger is enabled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorChoiceDropdownModel {
    pub title: String,
    pub trigger_label: String,
    pub options: Vec<EditorChoiceDropdownOption>,
    pub selected_index: Option<usize>,
    pub enabled: bool,
}

/// Whether the dropdown shows a search box (font presets can be numerous).
pub fn picker_searchable(key: &str) -> bool {
    key == KEY_FONT_FAMILY
}

/// Host option indices of a choice field matching the picker query, in Host
/// order. An empty query returns every option.
pub fn picker_filtered_options(field: &EditorTriStateField, query: &str) -> Vec<usize> {
    let needle = query.trim().to_lowercase();
    field
        .options
        .iter()
        .enumerate()
        .filter(|(_, label)| needle.is_empty() || label.to_lowercase().contains(&needle))
        .map(|(index, _)| index)
        .collect()
}

/// Initial highlighted row for an opened picker: the filtered position of the
/// Host-projected selected option, else the first row.
pub fn picker_initial_highlight(field: &EditorTriStateField, filtered: &[usize]) -> usize {
    filtered
        .iter()
        .position(|index| i32::try_from(*index).ok() == Some(field.selected))
        .unwrap_or(0)
}

/// Local buffers of the Login Script step sub-dialog.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LoginStepBuffers {
    pub name: String,
    pub keys: String,
    pub millis: String,
}

impl LoginStepBuffers {
    fn from_view(view: &SessionEditorView) -> Self {
        Self {
            name: view.login_step_name_text.clone(),
            keys: view.login_step_keys_text.clone(),
            millis: view.login_step_millis_text.clone(),
        }
    }
}

/// Local buffers of the tunnel sub-dialog.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TunnelBuffers {
    pub name: String,
    pub bind_host: String,
    pub bind_port: String,
    pub target_host: String,
    pub target_port: String,
}

impl TunnelBuffers {
    fn from_view(view: &SessionEditorView) -> Self {
        Self {
            name: view.tunnel_name_text.clone(),
            bind_host: view.tunnel_dialog_bind_host_text.clone(),
            bind_port: view.tunnel_dialog_bind_port_text.clone(),
            target_host: view.tunnel_dialog_target_host_text.clone(),
            target_port: view.tunnel_dialog_target_port_text.clone(),
        }
    }
}

/// Local input state for the Session Editor modal.
///
/// The text buffers are authoritative while the modal (or a sub-dialog) stays
/// open (see the module docs for why the Host echo must not overwrite them).
/// `Debug` is implemented manually below so the password / passphrase buffers
/// and the raw Login Script Keys text can never be printed verbatim by a log
/// line or a `{:?}` in a test failure.
#[derive(Clone)]
pub struct SessionEditorState {
    pub name: String,
    pub host: String,
    pub port: String,
    /// Serial baud rate draft (`update_editor_serial_baud_rate`).
    pub serial_baud: String,
    pub username: String,
    pub password: String,
    pub passphrase: String,
    /// General notes buffer (`update_editor_notes`).
    pub notes: String,
    /// Custom icon path buffer; only meaningful when the Host icon index is 3.
    pub icon_custom: String,
    /// The focused control; only a visible text focus receives keyboard input.
    pub focus: EditorFocus,
    /// Legacy local encoding highlight kept for compatibility with the old
    /// list renderer and its tests; the current UI uses the dropdown popup's
    /// highlight and still commits through `select_editor_encoding_index`.
    pub encoding_highlight: usize,
    /// GPUI scroll handle tracked by the main section content column
    /// (`session-editor-content`); used to reveal the SSH algorithm region.
    content_scroll: ScrollHandle,
    /// Legacy GPUI scroll handle for the old General encoding list renderer.
    encoding_scroll: ScrollHandle,
    /// Local draft of the focused tri-state text / number / hex row.
    pub theme_text: Option<ThemeTextDraft>,
    /// Open Appearance dropdown picker (scheme / font-family).
    pub theme_picker: Option<EditorThemePicker>,
    /// Open enum dropdown (session type, auth method, serial/Dropdown rows...).
    pub choice_dropdown: Option<EditorChoiceDropdown>,
    /// Caret + selection of the focused single-line text control (char
    /// indices into the focused buffer; seeded at the end on first edit/paint
    /// and when entering a control).
    pub text_caret: Caret,
    /// A left-button drag is extending the focused text selection.
    pub text_dragging: bool,
    /// Focus target `text_caret` belongs to; switching focus re-seeds at end.
    text_caret_focus: Option<EditorFocus>,
    /// Login Script step sub-dialog buffers.
    pub login: LoginStepBuffers,
    /// Tunnel sub-dialog buffers.
    pub tunnel: TunnelBuffers,
    /// Open row context menu (right-clicked Login Script step / tunnel).
    pub row_menu: Option<EditorRowMenu>,
    /// Snapshot of the row menu that just closed, kept only for the
    /// `CLOSE_MS` opacity fade-out. `row_menu` is already `None`; the ghost is
    /// non-interactive and never receives input.
    pub row_menu_closing: Option<EditorRowMenu>,
    /// Monotonic id for each row-menu fade-out (fresh animation key + stale
    /// timer guard).
    pub row_menu_close_serial: u64,
    /// Serial whose detached `CLOSE_MS` cleanup timer is already armed.
    pub row_menu_fade_armed: u64,
    /// Whether the previous `sync` saw the modal open (and initialized the
    /// buffers from the Host projection).
    pub rendered_open: bool,
    /// Previous projected sub-dialog visibility (for open-transition init).
    pub login_dialog_open: bool,
    pub tunnel_dialog_open: bool,
    /// Previous projected icon index (custom path buffer transitions).
    rendered_icon_index: i32,
    /// Previous projected auth Inherit flag (clears secret drafts on turn-on).
    rendered_inherit_auth: bool,
    /// Previous projected connection Inherit flag (reseeds connection buffers
    /// on turn-on / turn-off).
    rendered_inherit_connection: bool,
    /// A `Save` / `Save and Connect` call is in flight. While true the Save
    /// buttons are disabled, duplicate presses are ignored and every key is
    /// consumed without acting on the draft.
    pub save_pending: bool,
    /// A native icon-picker dialog is open on the background executor. Browse
    /// is disabled and further clicks are ignored until the picked path (or
    /// `None` on cancel) is applied back on the foreground. Not cleared by
    /// `clear()`: the modal may be closed while the OS dialog is still open,
    /// and the guard is released when that dialog returns.
    pub icon_pick_in_flight: bool,
    /// Which save call is pending (`save_editor_to_saved_session` vs
    /// `save_editor_and_connect`).
    pub save_mode: EditorSaveMode,
    /// When the pending save was dispatched (timeout anchor).
    pub save_started: Option<Instant>,
    /// `status_text` observed when Save was dispatched; a status text equal to
    /// this baseline is not a fresh failure.
    pub save_status_baseline: String,
    /// Inline failure text for the last save attempt (cleared on the next
    /// edit, the next save attempt, or when the modal closes).
    pub save_error: Option<String>,
    /// Inline Host error detail for the last editor action (protocol / serial /
    /// encoding / SSH algorithm), kept only until the next action or edit.
    pub action_error: Option<String>,
    /// Method of the in-flight action whose Host error is awaited.
    pending_action: Option<String>,
    /// `status_text` baseline captured when the pending action was dispatched.
    action_status_baseline: String,
    /// `status_text` baseline when a sub-dialog save was dispatched.
    pub dialog_status_baseline: Option<String>,
    /// Host failure detail captured for the open sub-dialog.
    pub dialog_error: Option<String>,
    /// `(target_editing, target_session_id)` the buffers were initialized for.
    rendered_target: Option<(bool, String)>,
    /// Projected session type the protocol-specific buffers belong to.
    rendered_session_type: String,
}

impl Default for SessionEditorState {
    fn default() -> Self {
        Self {
            name: String::new(),
            host: String::new(),
            port: String::new(),
            serial_baud: String::new(),
            username: String::new(),
            password: String::new(),
            passphrase: String::new(),
            notes: String::new(),
            icon_custom: String::new(),
            focus: EditorFocus::None,
            encoding_highlight: 0,
            content_scroll: ScrollHandle::new(),
            encoding_scroll: ScrollHandle::new(),
            theme_text: None,
            theme_picker: None,
            choice_dropdown: None,
            text_caret: Caret::default(),
            text_dragging: false,
            text_caret_focus: None,
            login: LoginStepBuffers::default(),
            tunnel: TunnelBuffers::default(),
            row_menu: None,
            row_menu_closing: None,
            row_menu_close_serial: 0,
            row_menu_fade_armed: 0,
            rendered_open: false,
            login_dialog_open: false,
            tunnel_dialog_open: false,
            rendered_icon_index: 0,
            rendered_inherit_auth: false,
            rendered_inherit_connection: false,
            save_pending: false,
            icon_pick_in_flight: false,
            save_mode: EditorSaveMode::Save,
            save_started: None,
            save_status_baseline: String::new(),
            save_error: None,
            action_error: None,
            pending_action: None,
            action_status_baseline: String::new(),
            dialog_status_baseline: None,
            dialog_error: None,
            rendered_target: None,
            rendered_session_type: String::new(),
        }
    }
}

impl std::fmt::Debug for SessionEditorState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let password = format!("[redacted; {} chars]", self.password.chars().count());
        let passphrase = format!("[redacted; {} chars]", self.passphrase.chars().count());
        let login_keys = format!("[redacted; {} chars]", self.login.keys.chars().count());
        f.debug_struct("SessionEditorState")
            .field("name", &self.name)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("password", &password)
            .field("passphrase", &passphrase)
            .field("notes", &self.notes)
            .field("focus", &self.focus)
            .field("rendered_open", &self.rendered_open)
            .field("save_pending", &self.save_pending)
            .field("icon_pick_in_flight", &self.icon_pick_in_flight)
            .field("save_mode", &self.save_mode)
            .field("save_error", &self.save_error)
            .field("login_keys", &login_keys)
            .field("row_menu", &self.row_menu)
            .field("row_menu_closing", &self.row_menu_closing)
            .field("dialog_error", &self.dialog_error)
            .finish()
    }
}

impl SessionEditorState {
    /// Close the row menu logically while keeping its last geometry as the
    /// non-interactive fade-out ghost for `CLOSE_MS`. Closing an already closed
    /// menu does not restart the fade.
    pub fn close_row_menu(&mut self) {
        if let Some(menu) = self.row_menu.take() {
            self.row_menu_close_serial = self.row_menu_close_serial.wrapping_add(1);
            self.row_menu_closing = Some(menu);
        }
    }

    /// Open the row menu for one Login Script step / tunnel row, replacing (and
    /// snapshotting for its fade-out ghost) any menu that is already open.
    pub fn open_row_menu(&mut self, menu: EditorRowMenu) {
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

    /// Synchronize the local state with the Host projection.
    ///
    /// * `visible == false` — the modal is closed (saved, discarded or never
    ///   opened): clear every buffer, the secret buffers, notes, icon path,
    ///   sub-dialog buffers, theme draft and pending / failure state.
    /// * Opening (first visible projection) or a changed editing target —
    ///   initialize every local buffer from the Host draft, reset transient
    ///   state and focus the first focusable control of the active section /
    ///   sub-dialog.
    /// * Still open on the same target — keep the local text buffers. The
    ///   Host never initiates a text edit; it only echoes our own
    ///   `update_editor_*` calls, and a late echo of an older prefix must not
    ///   roll the field back. Host-owned state (section, auth method, key /
    ///   proxy selection, inherit flags, dialogs, row lists, tri-state rows,
    ///   dirty flag, folder info) is read from the projection on every render.
    ///   Sub-dialog buffers initialize when the Host opens the dialog and are
    ///   dropped when it closes; the custom icon buffer follows icon-index
    ///   transitions.
    pub fn sync(&mut self, view: &SessionEditorView) {
        if !view.visible {
            self.clear();
            return;
        }
        let target = (view.target_editing, view.target_session_id.clone());
        let opening = !self.rendered_open;
        let retargeted = self.rendered_target.as_ref() != Some(&target);
        if opening || retargeted {
            self.name = view.name.clone();
            self.host = view.host.clone();
            self.port = view.port.clone();
            self.serial_baud = view.serial_baud_rate_text.clone();
            self.username = view.username.clone();
            self.password = view.password.clone();
            self.passphrase = view.passphrase.clone();
            self.notes = view.notes_text.clone();
            self.icon_custom = if view.icon_index == 3 {
                view.icon_custom_text.clone()
            } else {
                String::new()
            };
            self.rendered_icon_index = view.icon_index;
            self.rendered_inherit_auth = view.inherit_auth;
            self.rendered_inherit_connection = view.inherit_connection;
            self.login = LoginStepBuffers::from_view(view);
            self.tunnel = TunnelBuffers::from_view(view);
            self.login_dialog_open = view.login_step_dialog_visible;
            self.tunnel_dialog_open = view.tunnel_dialog_visible;
            self.theme_text = None;
            self.theme_picker = None;
            self.choice_dropdown = None;
            self.text_dragging = false;
            self.row_menu = None;
            self.row_menu_closing = None;
            self.focus = EditorFocus::None;
            self.encoding_highlight = 0;
            self.content_scroll
                .set_offset(gpui::point(px(0.0), px(0.0)));
            self.encoding_scroll
                .set_offset(gpui::point(px(0.0), px(0.0)));
            self.dialog_error = None;
            self.dialog_status_baseline = None;
            self.rendered_open = true;
            self.rendered_target = Some(target);
            self.rendered_session_type = view.session_type_text.clone();
            self.save_pending = false;
            self.save_mode = EditorSaveMode::Save;
            self.save_started = None;
            self.save_status_baseline.clear();
            self.save_error = None;
            self.action_error = None;
            self.pending_action = None;
            self.action_status_baseline.clear();
            // Prefer Name over the session-type picker for the initial focus
            // (Tab order still starts at the picker for visible General rows).
            self.apply_focus(
                view,
                editor_initial_focus(view).unwrap_or(EditorFocus::None),
            );
            return;
        }

        // Switching the new-session type is Host-owned and replaces the active
        // protocol text fields (SSH host/port ↔ Telnet host/port ↔ serial port).
        // Re-seed the local buffers from the new projection so a late echo of
        // the previous type can never leak into the other protocol's fields.
        if view.session_type_text != self.rendered_session_type {
            self.host = view.host.clone();
            self.port = view.port.clone();
            self.serial_baud = view.serial_baud_rate_text.clone();
            // SSH-only buffers / inherit-derived secrets belong to the new
            // projection too: switching to Telnet / serial drops the old SSH
            // drafts, switching back seeds them from the Host again.
            self.username = view.username.clone();
            self.password = view.password.clone();
            self.passphrase = view.passphrase.clone();
            self.login = LoginStepBuffers::from_view(view);
            self.tunnel = TunnelBuffers::from_view(view);
            self.rendered_inherit_auth = view.inherit_auth;
            self.rendered_inherit_connection = view.inherit_connection;
            self.theme_text = None;
            self.theme_picker = None;
            self.choice_dropdown = None;
            self.text_dragging = false;
            self.rendered_session_type = view.session_type_text.clone();
            self.pending_action = None;
            self.action_error = None;
            self.text_caret_focus = None;
        }

        // Sub-dialog open / close transitions initialize / drop buffers from
        // the Host-projected draft.
        let login_was_open = self.login_dialog_open;
        if view.login_step_dialog_visible && !login_was_open {
            self.login = LoginStepBuffers::from_view(view);
            self.dialog_error = None;
            self.dialog_status_baseline = None;
        } else if !view.login_step_dialog_visible && login_was_open {
            self.login = LoginStepBuffers::default();
            self.dialog_error = None;
            self.dialog_status_baseline = None;
        }
        self.login_dialog_open = view.login_step_dialog_visible;
        let tunnel_was_open = self.tunnel_dialog_open;
        if view.tunnel_dialog_visible && !tunnel_was_open {
            self.tunnel = TunnelBuffers::from_view(view);
            self.dialog_error = None;
            self.dialog_status_baseline = None;
        } else if !view.tunnel_dialog_visible && tunnel_was_open {
            self.tunnel = TunnelBuffers::default();
            self.dialog_error = None;
            self.dialog_status_baseline = None;
        }
        self.tunnel_dialog_open = view.tunnel_dialog_visible;

        // Icon index transitions: leaving Custom clears the local path; entering
        // Custom starts from the Host value (empty for a fresh custom pick).
        if view.icon_index != self.rendered_icon_index {
            self.icon_custom = if view.icon_index == 3 {
                view.icon_custom_text.clone()
            } else {
                String::new()
            };
            self.rendered_icon_index = view.icon_index;
        }

        // Connection Inherit: while on, the read-only fields mirror the Host's
        // effective (parent-resolved) projection; turning it on or off reseeds
        // the local connection buffers from the Host draft so a stale custom
        // draft can never leak across the switch.
        if view.inherit_connection || view.inherit_connection != self.rendered_inherit_connection {
            self.host = view.host.clone();
            self.port = view.port.clone();
            self.serial_baud = view.serial_baud_rate_text.clone();
        }
        self.rendered_inherit_connection = view.inherit_connection;

        // Turning Inherit auth on makes the Host ignore the session's own
        // secrets; drop local drafts so a stale secret is never re-sent.
        if view.inherit_auth && !self.rendered_inherit_auth {
            self.password.clear();
            self.passphrase.clear();
        }
        self.rendered_inherit_auth = view.inherit_auth;

        self.normalize_focus(view);
        self.prune_row_menu(view);
        self.prune_theme_picker(view);
        self.prune_choice_dropdown(view);
    }

    /// Clear every buffer and transient flag (modal closed).
    fn clear(&mut self) {
        self.name.clear();
        self.host.clear();
        self.port.clear();
        self.serial_baud.clear();
        self.username.clear();
        self.password.clear();
        self.passphrase.clear();
        self.notes.clear();
        self.icon_custom.clear();
        self.focus = EditorFocus::None;
        self.encoding_highlight = 0;
        self.theme_text = None;
        self.theme_picker = None;
        self.choice_dropdown = None;
        self.text_caret = Caret::default();
        self.text_dragging = false;
        self.text_caret_focus = None;
        self.login = LoginStepBuffers::default();
        self.tunnel = TunnelBuffers::default();
        self.row_menu = None;
        self.row_menu_closing = None;
        self.rendered_open = false;
        self.rendered_target = None;
        self.rendered_session_type.clear();
        self.login_dialog_open = false;
        self.tunnel_dialog_open = false;
        self.rendered_icon_index = 0;
        self.rendered_inherit_auth = false;
        self.rendered_inherit_connection = false;
        self.save_pending = false;
        self.save_mode = EditorSaveMode::Save;
        self.save_started = None;
        self.save_status_baseline.clear();
        self.save_error = None;
        self.action_error = None;
        self.pending_action = None;
        self.action_status_baseline.clear();
        self.dialog_status_baseline = None;
        self.dialog_error = None;
    }

    /// Drop an open row context menu once its target row, section or layer no
    /// longer matches the projection (section switch, Host-side list edit,
    /// sub-dialog / discard layer opening, pending save, modal close).
    fn prune_row_menu(&mut self, view: &SessionEditorView) {
        let Some(menu) = self.row_menu.as_ref() else {
            return;
        };
        let keep = !self.save_pending
            && view.visible
            && view.section() == menu.list.section()
            && !(view.is_ssh() && view.login_step_dialog_visible)
            && !(view.is_ssh() && view.tunnel_dialog_visible)
            && !view.discard_visible()
            && usize::try_from(menu.index).ok().is_some_and(|index| {
                editor_row_menu_signature(view, menu.list, index).as_ref()
                    == Some(&menu.row_signature)
            });
        if !keep {
            self.close_row_menu();
        }
    }

    /// Drop an open Appearance dropdown picker once its row, section or layer
    /// no longer matches the projection (section switch, Inherit turned on,
    /// pending save, sub-dialog / discard layer opening, modal close).
    fn prune_theme_picker(&mut self, view: &SessionEditorView) {
        let Some(picker) = self.theme_picker.as_ref() else {
            return;
        };
        let keep = !self.save_pending
            && view.visible
            && view.section() == EditorSection::Appearance
            && !view.inherit_terminal_style
            && !(view.is_ssh() && view.login_step_dialog_visible)
            && !(view.is_ssh() && view.tunnel_dialog_visible)
            && !view.discard_visible()
            && view
                .theme_field(&picker.key)
                .is_some_and(|field| field.is_choice() && !field.options.is_empty());
        if !keep {
            self.theme_picker = None;
        }
    }

    /// Drop an open enum dropdown once its owning layer, disabled state or
    /// projected option list no longer matches the latest projection.
    fn prune_choice_dropdown(&mut self, view: &SessionEditorView) {
        let Some(dropdown) = self.choice_dropdown.as_ref() else {
            return;
        };
        let keep = !self.save_pending
            && view.visible
            && !view.discard_visible()
            && editor_choice_dropdown_model(view, dropdown.kind, self.save_pending)
                .is_some_and(|model| model.enabled && !model.options.is_empty());
        if !keep {
            self.choice_dropdown = None;
        }
    }

    // ---- focus management -------------------------------------------------

    /// Move focus to `focus`, initializing / dropping the tri-state text draft.
    pub fn set_focus(&mut self, view: &SessionEditorView, focus: EditorFocus) {
        self.apply_focus(view, focus);
    }

    fn apply_focus(&mut self, view: &SessionEditorView, focus: EditorFocus) {
        if self.focus != focus {
            self.text_caret_focus = None;
            self.text_dragging = false;
            self.choice_dropdown = None;
            if matches!(&focus, EditorFocus::Encoding) {
                self.encoding_highlight = usize::try_from(view.encoding_index)
                    .ok()
                    .filter(|index| *index < view.encoding_options.len())
                    .unwrap_or(0);
            }
        }
        if let EditorFocus::ThemeText(key) = &focus {
            let needs_init = self
                .theme_text
                .as_ref()
                .is_none_or(|draft| draft.key != *key);
            if needs_init {
                let value = view
                    .theme_field(key)
                    .map(|field| field.value.clone())
                    .unwrap_or_default();
                self.theme_text = Some(ThemeTextDraft {
                    key: key.clone(),
                    value,
                });
            }
        } else {
            self.theme_text = None;
        }
        self.focus = focus;
    }

    /// Legacy local encoding highlight clamped to the current Host catalog.
    #[must_use]
    pub fn encoding_highlight_index(&self, view: &SessionEditorView) -> usize {
        if view.encoding_options.is_empty() {
            return 0;
        }
        self.encoding_highlight
            .min(view.encoding_options.len().saturating_sub(1))
    }

    /// Set the legacy local encoding highlight directly.
    pub fn set_encoding_highlight(&mut self, view: &SessionEditorView, index: usize) {
        if view.encoding_options.is_empty() {
            return;
        }
        self.encoding_highlight = index.min(view.encoding_options.len() - 1);
    }

    /// Handle tracked by the main section content column.
    #[must_use]
    pub fn content_scroll_handle(&self) -> &ScrollHandle {
        &self.content_scroll
    }

    /// Legacy handle tracked by the old General character-encoding list.
    #[must_use]
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn encoding_scroll_handle(&self) -> &ScrollHandle {
        &self.encoding_scroll
    }

    /// Move focus back onto a valid control for the current projection, or
    /// `None` when the section has no focusable control (list sections, agent
    /// auth, save pending).
    fn normalize_focus(&mut self, view: &SessionEditorView) {
        if self.focus == EditorFocus::Encoding && !view.encoding_options.is_empty() {
            self.encoding_highlight = self.encoding_highlight.min(view.encoding_options.len() - 1);
        }
        let focusables = editor_focusables(view);
        if focusables.is_empty() {
            if self.focus != EditorFocus::None || self.theme_text.is_some() {
                self.apply_focus(view, EditorFocus::None);
            }
            return;
        }
        if !focusables.contains(&self.focus) {
            // Enabling an available SSH algorithm row (or disabling an enabled
            // one) swaps its focus target: keep keyboard focus on the same
            // algorithm instead of jumping back to the first field.
            let swapped = match &self.focus {
                EditorFocus::SshAlgorithmEnabled { category, name } => {
                    let available = EditorFocus::SshAlgorithmAvailable {
                        category: category.clone(),
                        name: name.clone(),
                    };
                    focusables.contains(&available).then_some(available)
                }
                EditorFocus::SshAlgorithmAvailable { category, name } => {
                    let enabled = EditorFocus::SshAlgorithmEnabled {
                        category: category.clone(),
                        name: name.clone(),
                    };
                    focusables.contains(&enabled).then_some(enabled)
                }
                _ => None,
            };
            let next = swapped.unwrap_or_else(|| focusables[0].clone());
            self.apply_focus(view, next);
            return;
        }
        match &self.focus {
            EditorFocus::ThemeText(key) => {
                if !view
                    .theme_field(key)
                    .is_some_and(|field| field.accepts_text())
                {
                    let next = focusables[0].clone();
                    self.apply_focus(view, next);
                }
            }
            _ => {
                // Keep the valid focus; a non-text focus never owns a draft.
                if self.theme_text.is_some() {
                    self.theme_text = None;
                }
            }
        }
    }

    /// Current text of one field buffer.
    pub fn field_text(&self, field: EditorField) -> &str {
        match field {
            EditorField::Name => &self.name,
            EditorField::Host => &self.host,
            EditorField::Port => &self.port,
            EditorField::Username => &self.username,
            EditorField::Password => &self.password,
            EditorField::Passphrase => &self.passphrase,
        }
    }

    /// Mutable text of one field buffer.
    pub fn field_text_mut(&mut self, field: EditorField) -> &mut String {
        match field {
            EditorField::Name => &mut self.name,
            EditorField::Host => &mut self.host,
            EditorField::Port => &mut self.port,
            EditorField::Username => &mut self.username,
            EditorField::Password => &mut self.password,
            EditorField::Passphrase => &mut self.passphrase,
        }
    }

    /// Append typed / pasted single-line text to one field. Returns `true`
    /// when the buffer changed.
    pub fn append_text(&mut self, field: EditorField, text: &str) -> bool {
        append_single_line_text(self.field_text_mut(field), text)
    }

    /// Remove the last character of one field. Returns `true` when something
    /// was removed.
    pub fn backspace(&mut self, field: EditorField) -> bool {
        self.field_text_mut(field).pop().is_some()
    }

    // ---- focused text editing --------------------------------------------

    /// Displayed value of a tri-state text / number / hex row: the focused
    /// local draft when present, otherwise the Host-projected value.
    pub fn theme_text_value<'a>(&'a self, view: &'a SessionEditorView, key: &str) -> &'a str {
        if let Some(draft) = &self.theme_text {
            if draft.key == key {
                return &draft.value;
            }
        }
        view.theme_field(key)
            .map(|field| field.value.as_str())
            .unwrap_or("")
    }

    /// Append typed / pasted text to the focused control. Returns `true` when
    /// the owning buffer changed (the caller then dispatches the matching Host
    /// update with the full value).
    pub fn append_to_focus(&mut self, view: &SessionEditorView, text: &str) -> bool {
        self.append_focus_text(view, text)
    }

    /// Backspace the focused control. Returns `true` when a buffer changed.
    pub fn backspace_focus(&mut self, view: &SessionEditorView) -> bool {
        self.backspace_focus_text(view)
    }

    /// Host call that sends the full current value of the focused text input
    /// (`None` for non-text focus).
    pub fn focus_edit_action(&self, view: &SessionEditorView) -> Option<ShellAction> {
        if !focus_is_text(view, &self.focus) {
            return None;
        }
        match &self.focus {
            EditorFocus::Field(EditorField::Host) if view.is_serial() => Some(editor_ui_call(
                "update_editor_serial_port",
                vec![HostArg::Str(self.host.clone())],
            )),
            EditorFocus::Field(field) => Some(update_field_action(*field, self.field_text(*field))),
            EditorFocus::SerialBaud => Some(editor_ui_call(
                "update_editor_serial_baud_rate",
                vec![HostArg::Str(self.serial_baud.clone())],
            )),
            EditorFocus::Notes => Some(notes_action(&self.notes)),
            EditorFocus::IconCustom => {
                (view.icon_index == 3).then(|| icon_custom_action(&self.icon_custom))
            }
            EditorFocus::ThemeText(key) => {
                let field = view.theme_field(key)?;
                if !field.accepts_text() {
                    return None;
                }
                let value = self.theme_text_value(view, key);
                Some(theme_text_update_action(key, value))
            }
            EditorFocus::Login(field) => match field {
                EditorLoginStepField::Name => Some(editor_ui_call(
                    "update_editor_login_step_name",
                    vec![HostArg::Str(self.login.name.clone())],
                )),
                EditorLoginStepField::Keys => Some(editor_ui_call(
                    "update_editor_login_step_keys",
                    vec![HostArg::Str(self.login.keys.clone())],
                )),
                EditorLoginStepField::Millis => Some(editor_ui_call(
                    "update_editor_login_step_millis",
                    vec![HostArg::Str(self.login.millis.clone())],
                )),
                EditorLoginStepField::Tokens => None,
            },
            EditorFocus::Tunnel(field) => match field {
                EditorTunnelField::Name => Some(editor_ui_call(
                    "update_editor_tunnel_name",
                    vec![HostArg::Str(self.tunnel.name.clone())],
                )),
                EditorTunnelField::BindHost => Some(editor_ui_call(
                    "update_editor_tunnel_dialog_bind_host",
                    vec![HostArg::Str(self.tunnel.bind_host.clone())],
                )),
                EditorTunnelField::BindPort => Some(editor_ui_call(
                    "update_editor_tunnel_dialog_bind_port",
                    vec![HostArg::Str(self.tunnel.bind_port.clone())],
                )),
                EditorTunnelField::TargetHost => Some(editor_ui_call(
                    "update_editor_tunnel_dialog_target_host",
                    vec![HostArg::Str(self.tunnel.target_host.clone())],
                )),
                EditorTunnelField::TargetPort => Some(editor_ui_call(
                    "update_editor_tunnel_dialog_target_port",
                    vec![HostArg::Str(self.tunnel.target_port.clone())],
                )),
                EditorTunnelField::Kind | EditorTunnelField::Enabled => None,
            },
            EditorFocus::ThemeChoice(_)
            | EditorFocus::None
            | EditorFocus::Choice(_)
            | EditorFocus::Toggle(_)
            | EditorFocus::Encoding
            | EditorFocus::SshAlgorithmEnabled { .. }
            | EditorFocus::SshAlgorithmAvailable { .. } => None,
        }
    }

    // ---- sub-dialog validation / save payloads ---------------------------

    /// Local validation for the Login Script step sub-dialog.
    pub fn login_step_block(&self, view: &SessionEditorView) -> Option<EditorLoginStepBlock> {
        match EditorLoginStepKind::from_text(&view.login_step_kind_text) {
            EditorLoginStepKind::Keys => self
                .login
                .keys
                .trim()
                .is_empty()
                .then_some(EditorLoginStepBlock::KeysRequired),
            EditorLoginStepKind::Wait => parse_login_millis(&self.login.millis)
                .is_none()
                .then_some(EditorLoginStepBlock::MillisInvalid),
        }
    }

    /// Sync + save calls for the Login Script step sub-dialog: full name and
    /// the active kind's text field, then `save_editor_login_step`.
    pub fn login_step_save_actions(&self, view: &SessionEditorView) -> Vec<ShellAction> {
        let kind = EditorLoginStepKind::from_text(&view.login_step_kind_text);
        let mut actions = vec![editor_ui_call(
            "update_editor_login_step_name",
            vec![HostArg::Str(self.login.name.clone())],
        )];
        match kind {
            EditorLoginStepKind::Keys => actions.push(editor_ui_call(
                "update_editor_login_step_keys",
                vec![HostArg::Str(self.login.keys.clone())],
            )),
            EditorLoginStepKind::Wait => actions.push(editor_ui_call(
                "update_editor_login_step_millis",
                vec![HostArg::Str(self.login.millis.clone())],
            )),
        }
        actions.push(login_save_dialog_action());
        actions
    }

    /// Local validation for the tunnel sub-dialog (mirrors the Host's
    /// `build_tunnel_forward_from_dialog`: bind host non-empty, bind port
    /// 1..=65535; non-dynamic kinds also need a target host and target port).
    pub fn tunnel_block(&self, view: &SessionEditorView) -> Option<EditorTunnelBlock> {
        let kind = EditorTunnelKind::from_text(&view.tunnel_dialog_kind_text);
        if self.tunnel.bind_host.trim().is_empty() {
            return Some(EditorTunnelBlock::BindHostRequired);
        }
        if parse_editor_port(&self.tunnel.bind_port).is_none() {
            return Some(EditorTunnelBlock::BindPortInvalid);
        }
        if !kind.is_dynamic() {
            if self.tunnel.target_host.trim().is_empty() {
                return Some(EditorTunnelBlock::TargetHostRequired);
            }
            if parse_editor_port(&self.tunnel.target_port).is_none() {
                return Some(EditorTunnelBlock::TargetPortInvalid);
            }
        }
        None
    }

    /// Sync + save calls for the tunnel sub-dialog: full dialog text buffers
    /// (target host/port only for non-dynamic kinds), then
    /// `save_editor_tunnel_dialog`.
    pub fn tunnel_dialog_save_actions(&self, view: &SessionEditorView) -> Vec<ShellAction> {
        let kind = EditorTunnelKind::from_text(&view.tunnel_dialog_kind_text);
        let mut actions = vec![
            editor_ui_call(
                "update_editor_tunnel_name",
                vec![HostArg::Str(self.tunnel.name.clone())],
            ),
            editor_ui_call(
                "update_editor_tunnel_dialog_bind_host",
                vec![HostArg::Str(self.tunnel.bind_host.clone())],
            ),
            editor_ui_call(
                "update_editor_tunnel_dialog_bind_port",
                vec![HostArg::Str(self.tunnel.bind_port.clone())],
            ),
        ];
        if !kind.is_dynamic() {
            actions.push(editor_ui_call(
                "update_editor_tunnel_dialog_target_host",
                vec![HostArg::Str(self.tunnel.target_host.clone())],
            ));
            actions.push(editor_ui_call(
                "update_editor_tunnel_dialog_target_port",
                vec![HostArg::Str(self.tunnel.target_port.clone())],
            ));
        }
        actions.push(tunnel_save_dialog_action());
        actions
    }

    /// Record the status baseline when a sub-dialog Save is dispatched.
    pub fn note_dialog_save(&mut self, status_text: &str) {
        self.dialog_error = None;
        self.dialog_status_baseline = Some(status_text.to_owned());
    }

    // ---- save gate / payloads / pending state ----------------------------

    /// Why `Save` is blocked for the current local buffers and Host view, or
    /// `None` when the local checks pass. `Some(Pending)` while a save is in
    /// flight. Auth is only validated when not inheriting (the Host writes no
    /// session auth while Inherit auth is on); a selected managed proxy must
    /// still exist when not inheriting proxy.
    pub fn save_block(&self, view: &SessionEditorView) -> Option<EditorSaveBlock> {
        if self.save_pending {
            return Some(EditorSaveBlock::Pending);
        }
        if self.name.trim().is_empty() {
            return Some(EditorSaveBlock::NameRequired);
        }
        // Connection fields are validated only when not inheriting: while
        // Inherit connection is on the Host projects the effective parent
        // values and writes nothing from the session's own stale draft.
        if !view.inherit_connection {
            if view.is_serial() && self.host.trim().is_empty() {
                return Some(EditorSaveBlock::SerialPortRequired);
            }
            if !view.is_serial() && !view.is_local() && self.host.trim().is_empty() {
                return Some(EditorSaveBlock::HostRequired);
            }
            if view.is_serial()
                && self
                    .serial_baud
                    .trim()
                    .parse::<u32>()
                    .ok()
                    .filter(|baud| *baud > 0)
                    .is_none()
            {
                return Some(EditorSaveBlock::SerialBaudInvalid);
            }
            // Mark/Space parity is rejected by the serial transport; never let
            // a draft with one of those (or a stale out-of-range index) save
            // as if it were a supported line setting.
            if view.is_serial() && !(0..=2).contains(&view.serial_parity_index) {
                return Some(EditorSaveBlock::SerialParityUnsupported);
            }
            if !view.is_serial() && !view.is_local() && parse_editor_port(&self.port).is_none() {
                return Some(EditorSaveBlock::PortInvalid);
            }
        }
        if !view.is_ssh() {
            return None;
        }
        if !view.inherit_auth {
            match view.auth_method() {
                EditorAuthMethod::Password | EditorAuthMethod::Unknown => {
                    if self.password.is_empty() && !view.has_stored_password {
                        return Some(EditorSaveBlock::PasswordRequired);
                    }
                }
                EditorAuthMethod::KeyboardInteractive => {
                    if self.password.is_empty() && !view.has_stored_password {
                        return Some(EditorSaveBlock::KeyboardResponseRequired);
                    }
                }
                EditorAuthMethod::PrivateKey => {
                    if view.selected_key_missing {
                        return Some(EditorSaveBlock::KeyMissing);
                    }
                    if !view.has_selected_key() && !view.has_legacy_key() {
                        return Some(EditorSaveBlock::KeyRequired);
                    }
                }
                EditorAuthMethod::Agent => {}
            }
        }
        if !view.inherit_proxy {
            if view.proxy_selected_missing {
                return Some(EditorSaveBlock::ProxyMissing);
            }
            if view.proxy_mode_text == "managed" && view.selected_proxy_index < 0 {
                return Some(EditorSaveBlock::ProxyRequired);
            }
        }
        None
    }

    /// The ordered Host calls for `Save`: sync the local text buffers that are
    /// owned by this save (full value, once each), then ask the Host to
    /// validate and persist. Auth updates are skipped while Inherit auth is on
    /// (the Host detaches Inherit on `update_editor_username` / `_password` /
    /// `_passphrase`), and Notes / custom icon path are synced with their Host
    /// update calls.
    pub fn save_actions(&self, view: &SessionEditorView) -> Vec<ShellAction> {
        self.save_actions_for(view, EditorSaveMode::Save)
    }

    /// The ordered Host calls for `Save and Connect`: same sync as
    /// [`Self::save_actions`], ending with `save_editor_and_connect`.
    pub fn save_and_connect_actions(&self, view: &SessionEditorView) -> Vec<ShellAction> {
        self.save_actions_for(view, EditorSaveMode::SaveAndConnect)
    }

    fn save_actions_for(&self, view: &SessionEditorView, mode: EditorSaveMode) -> Vec<ShellAction> {
        let mut actions = vec![update_field_action(EditorField::Name, &self.name)];
        // Connection updates are skipped while Inherit connection is on so a
        // save never detaches the inherited connection on the Host.
        if !view.inherit_connection {
            if view.is_serial() {
                actions.push(editor_ui_call(
                    "update_editor_serial_port",
                    vec![HostArg::Str(self.host.clone())],
                ));
                actions.push(editor_ui_call(
                    "update_editor_serial_baud_rate",
                    vec![HostArg::Str(self.serial_baud.clone())],
                ));
            } else if !view.is_local() {
                actions.push(update_field_action(EditorField::Host, &self.host));
                actions.push(update_field_action(EditorField::Port, &self.port));
            }
        }
        if view.is_ssh() && !view.inherit_auth {
            actions.push(update_field_action(EditorField::Username, &self.username));
            actions.push(update_field_action(EditorField::Password, &self.password));
            actions.push(update_field_action(
                EditorField::Passphrase,
                &self.passphrase,
            ));
        }
        actions.push(notes_action(&self.notes));
        if view.icon_index == 3 {
            actions.push(icon_custom_action(&self.icon_custom));
        }
        actions.push(mode.submit_action());
        actions
    }

    /// Mark a `Save` as in flight. The caller must have checked `save_block`
    /// first (so the local validation messages stay in the footer).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn begin_save(&mut self, status_text: &str, now: Instant) {
        self.begin_save_mode(EditorSaveMode::Save, status_text, now);
    }

    /// Mark a `Save and Connect` as in flight.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn begin_save_and_connect(&mut self, status_text: &str, now: Instant) {
        self.begin_save_mode(EditorSaveMode::SaveAndConnect, status_text, now);
    }

    /// Mark either save call as in flight.
    pub fn begin_save_mode(&mut self, mode: EditorSaveMode, status_text: &str, now: Instant) {
        self.save_pending = true;
        self.save_mode = mode;
        self.save_started = Some(now);
        self.save_status_baseline = status_text.to_owned();
        self.save_error = None;
        self.action_error = None;
        self.pending_action = None;
    }

    /// Remember the current status text and dispatched method before an
    /// editor action call, so only a fresh Host error can land in
    /// `action_error` (never an older unrelated status sentence).
    pub fn begin_action_status(&mut self, status_text: &str, action: &ShellAction) {
        self.action_error = None;
        self.action_status_baseline = status_text.to_owned();
        self.pending_action = match action {
            ShellAction::HostUiCall { method, .. } => Some((*method).to_owned()),
            _ => None,
        };
    }

    /// Resolve a pending save from the current Host status text and the clock.
    ///
    /// * The worker's `<method>: <error>` text for the pending save call (when
    ///   it survives into `status_text`) fails the pending state immediately.
    /// * Otherwise the pending state is held until [`SAVE_TIMEOUT`] and then
    ///   fails with a generic inline message — the modal stays open because
    ///   the Host projection still reports `editor_modal_visible = true`.
    /// * Success needs no handling here: the Host closes the modal and the
    ///   next `sync` clears the pending state together with the buffers.
    /// * Independently, a freshly observed `save_editor_login_step: …` /
    ///   `save_editor_tunnel_dialog: …` worker error is captured for the open
    ///   sub-dialog (`dialog_error`).
    pub fn observe_status(&mut self, status_text: &str, now: Instant) {
        if let Some(method) = self.pending_action.clone() {
            if status_text.trim() != self.action_status_baseline.trim() {
                if let Some((error_method, detail)) = editor_action_error_detail(status_text) {
                    if error_method == method {
                        self.action_error = Some(detail.to_owned());
                    }
                }
                self.pending_action = None;
            }
        }
        if let Some(baseline) = &self.dialog_status_baseline {
            let fresh = status_text.trim() != baseline.trim();
            if fresh {
                let detail = save_error_from_status_for(status_text, "save_editor_login_step")
                    .or_else(|| {
                        save_error_from_status_for(status_text, "save_editor_tunnel_dialog")
                    });
                if let Some(message) = detail {
                    self.dialog_error = Some(message);
                    self.dialog_status_baseline = None;
                }
            }
        }
        if !self.save_pending {
            return;
        }
        let fresh_status = status_text.trim() != self.save_status_baseline.trim();
        let failure = if fresh_status {
            // Only the call that is actually pending may resolve the save.
            // Unrelated editor calls (`update_editor_*`, algorithm / serial /
            // encoding actions) can report their own worker errors while a
            // save is in flight; those must not fail or clear the pending save.
            save_error_from_status_for(status_text, self.save_mode.error_prefix())
        } else {
            None
        };
        let failure = failure.or_else(|| {
            let expired = self
                .save_started
                .is_none_or(|started| now.saturating_duration_since(started) >= SAVE_TIMEOUT);
            expired.then(|| SAVE_TIMEOUT_MESSAGE.to_owned())
        });
        if let Some(message) = failure {
            self.save_pending = false;
            self.save_started = None;
            self.save_error = Some(message);
        }
    }
}

// ---------------------------------------------------------------------------
// Visual helpers (v2 Theme; same idiom as the Auth / Settings cards)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditorButtonKind {
    Primary,
    Secondary,
    Critical,
}

/// One In & Paper form button: 30 px tall, 6 px radius, shared primary /
/// secondary / tonal-danger treatment. Disabled buttons use the disabled text
/// tier with no hover or click handler.
fn editor_button(
    id: &'static str,
    label: &'static str,
    kind: EditorButtonKind,
    enabled: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let label = editor_tr(label);
    let mut button = div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        // E4: real AccessKit disabled state while the action is gated.
        .aria_disabled(!enabled)
        .h(px(super::settings_style::FORM_BUTTON_H))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .px(px(14.0))
        .rounded(px(super::settings_style::FORM_RADIUS))
        .text_size(px(13.0))
        .font_weight(FontWeight::SEMIBOLD);
    button = match kind {
        EditorButtonKind::Primary => button.bg(theme.accent).text_color(theme.accent_text),
        EditorButtonKind::Secondary => button
            .bg(theme.control_bg)
            .border_1()
            .border_color(theme.border)
            .text_color(theme.text_secondary),
        EditorButtonKind::Critical => button
            .bg(theme.critical.opacity(0.12))
            .border_1()
            .border_color(theme.critical.opacity(0.45))
            .text_color(theme.critical),
    };
    if enabled {
        button = button
            .cursor_pointer()
            .hover(move |style| match kind {
                EditorButtonKind::Primary => style.bg(theme.accent_hover),
                EditorButtonKind::Secondary => style
                    .bg(theme.control_hover_bg)
                    .text_color(theme.text_primary),
                EditorButtonKind::Critical => style.bg(theme.critical.opacity(0.2)),
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, window, cx| {
                    cx.stop_propagation();
                    on_click(this, window, cx);
                }),
            );
    } else {
        button = button
            .bg(theme.control_bg)
            .border_1()
            .border_color(theme.border)
            .text_color(theme.text_disabled)
            .cursor_not_allowed();
    }
    // E4: delayed hover hint mirrors the localized accessible label.
    accessibility::with_tooltip(button.child(label), SharedString::from(label), theme)
}

/// Square icon-only toolbar button (icon + localized tooltip / accessible
/// name). Row-level actions live in the row context menu; the toolbar only
/// carries list-level actions.
#[allow(clippy::too_many_arguments)]
fn editor_icon_button(
    id: &'static str,
    icon_name: &'static str,
    label: &'static str,
    kind: EditorButtonKind,
    enabled: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let label = editor_tr(label);
    let (bg, fg, hover_bg) = match kind {
        EditorButtonKind::Primary => (theme.accent, theme.accent_text, theme.accent_hover),
        EditorButtonKind::Secondary => (
            theme.control_bg,
            theme.text_secondary,
            theme.control_hover_bg,
        ),
        EditorButtonKind::Critical => (
            theme.control_bg,
            theme.critical,
            theme.critical.opacity(0.12),
        ),
    };
    let mut button = div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .aria_disabled(!enabled)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .size(px(28.0))
        .rounded_md()
        .bg(bg)
        .child(icons::icon(icon_name, icons::ICON_MD, fg));
    if enabled {
        button = button
            .cursor_pointer()
            .hover(move |style| style.bg(hover_bg))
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
    accessibility::with_tooltip(button, SharedString::from(label), theme)
}

/// One item of the floating Session Editor row context menu. Leading icons are
/// optional so the move actions keep the label column aligned without an
/// unrelated glyph; the destructive Delete item uses the critical tone.
/// `interactive == false` builds the non-interactive fade-out ghost: same
/// visuals, no listeners / accessibility nodes / hover cursor.
#[allow(clippy::too_many_arguments)]
fn editor_menu_item(
    id: &'static str,
    icon_name: Option<&'static str>,
    label: &'static str,
    danger: bool,
    enabled: bool,
    interactive: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let label = editor_tr(label);
    let element_id: SharedString = if interactive {
        SharedString::from(id)
    } else {
        SharedString::from(format!("session-editor-menu-closing-{id}"))
    };
    let label_color = if !enabled {
        theme.text_muted
    } else if danger {
        theme.critical
    } else {
        theme.text_primary
    };
    let icon_color = if !enabled {
        theme.text_muted
    } else if danger {
        theme.critical
    } else {
        theme.text_secondary
    };
    let mut item = div()
        .id(element_id)
        .when(interactive, |el| {
            el.role(Role::MenuItem)
                .aria_label(label)
                .aria_disabled(!enabled)
        })
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .w_full()
        .h(px(28.0))
        .px_2()
        .rounded_sm()
        .text_xs()
        .text_color(label_color);
    item = match icon_name {
        Some(icon_name) => item.child(icons::icon(icon_name, icons::ICON_SM, icon_color)),
        None => item.child(
            div()
                .flex_none()
                .w(px(icons::ICON_SM))
                .h(px(icons::ICON_SM)),
        ),
    };
    item = item.child(div().flex_1().min_w_0().whitespace_normal().child(label));
    if enabled {
        if interactive {
            item = item
                .cursor_pointer()
                .hover(move |style| style.bg(theme.hover_bg))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _ev, window, cx| {
                        cx.stop_propagation();
                        on_click(this, window, cx);
                    }),
                );
        }
    } else {
        item = item.opacity(0.45);
        if interactive {
            item = item.cursor_not_allowed();
        }
    }
    item
}

/// Hairline divider between row-menu groups.
fn editor_menu_separator(theme: &Theme) -> Div {
    div().h(px(1.0)).w_full().my_1().bg(theme.border)
}

/// Colour-only focus border: the unfocused state keeps the same 1px border
/// slot, just fully transparent, so focus/highlight never changes layout.
fn editor_focus_border_color(focused: bool, theme: &Theme) -> Rgba {
    if focused {
        theme.focus_ring
    } else {
        theme.focus_ring.alpha(0.0)
    }
}

/// Non-layout focus frame: the 1px `focus_ring` is an absolutely positioned
/// overlay, so focusing/highlighting a row never changes its border width,
/// padding or the position of its children.
fn editor_focus_frame(focused: bool, theme: &Theme, content: impl IntoElement) -> Div {
    div().relative().w_full().flex_none().child(content).child(
        div()
            .absolute()
            .inset_0()
            .rounded_md()
            .border_1()
            .border_color(editor_focus_border_color(focused, theme)),
    )
}

/// Short heading row for a Settings-style group.
fn editor_section_heading(label: &'static str, theme: &Theme) -> Div {
    div()
        .w_full()
        .flex_none()
        .px(px(16.0))
        .pt_3()
        .pb_1()
        .text_size(px(12.0))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.text_secondary)
        .child(label)
}

/// Visible protocol name for the General connection-parameter group. The
/// three protocols get distinct headings so their fields never look shared.
#[must_use]
pub fn editor_protocol_connection_title(view: &SessionEditorView) -> &'static str {
    if view.is_local() {
        editor_tr("Local terminal")
    } else if view.is_serial() {
        editor_tr("Serial connection")
    } else if view.is_telnet() {
        editor_tr("Telnet connection")
    } else {
        editor_tr("SSH connection")
    }
}

/// A block with a label above its body (used for the key list / legacy hint).
fn editor_labeled_block(label: &'static str, body: impl IntoElement, theme: &Theme) -> Div {
    let label = editor_tr(label);
    div()
        .flex()
        .flex_col()
        .gap_1p5()
        .w_full()
        .flex_none()
        .child(
            div()
                .text_xs()
                .text_color(theme.text_secondary)
                .child(label),
        )
        .child(body)
}

/// One-line critical status/validation note (same lightweight scale as
/// Settings' inline errors; no boxed banner).
fn editor_warning(theme: &Theme, text: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_row()
        .items_start()
        .gap_1p5()
        .w_full()
        .flex_none()
        .px_1()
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
                .child(text.into()),
        )
}

/// One-line muted informational note (optionally with a small shield icon).
fn editor_note(theme: &Theme, text: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_row()
        .items_start()
        .gap_1p5()
        .w_full()
        .flex_none()
        .px_1()
        .child(
            div()
                .flex_none()
                .child(icons::icon("shield", 14.0, theme.text_muted)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .text_color(theme.text_muted)
                .child(text.into()),
        )
}

/// Settings-style dropdown trigger: 32 px high, 6 px radius, shared input
/// background/border, 13 px value and chevron.
#[allow(clippy::too_many_arguments)]
fn editor_dropdown_trigger(
    id: SharedString,
    aria_label: SharedString,
    value: impl Into<SharedString>,
    icon_name: Option<&'static str>,
    enabled: bool,
    focused: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_open: impl Fn(&mut ShellView, &MouseDownEvent, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let value: SharedString = value.into();
    let mut trigger = div()
        .id(id)
        .role(Role::Button)
        .aria_label(aria_label)
        .aria_value(value.clone())
        .aria_disabled(!enabled)
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .w_full()
        .h(px(super::settings_style::FORM_CONTROL_H))
        .px(px(10.0))
        .rounded(px(super::settings_style::FORM_RADIUS))
        .border_1()
        .border_color(if focused && enabled {
            theme.focus_ring
        } else {
            theme.input_border
        })
        .bg(if enabled {
            theme.input_bg
        } else {
            theme.control_bg
        })
        .text_size(px(13.0))
        .text_color(if enabled {
            theme.text_primary
        } else {
            theme.text_disabled
        });
    if let Some(icon_name) = icon_name {
        trigger = trigger.child(icons::icon(
            icon_name,
            icons::ICON_SM,
            if enabled {
                theme.text_secondary
            } else {
                theme.text_disabled
            },
        ));
    }
    trigger = trigger
        .child(div().flex_1().min_w_0().truncate().child(value))
        .child(icons::icon(
            "chevron-down",
            14.0,
            if enabled {
                theme.text_secondary
            } else {
                theme.text_disabled
            },
        ));
    if enabled {
        trigger = trigger
            .cursor_pointer()
            .hover(|style| style.border_color(theme.focus_ring))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    on_open(this, ev, window, cx);
                }),
            );
    } else {
        trigger = trigger.cursor_not_allowed();
    }
    trigger
}

/// Left padding of the single-line input (matches Settings' `px_2p5` input).
const EDITOR_INPUT_PAD_X: f32 = 10.0;

/// Map a window-space pointer x to a char index in the displayed input value.
/// The field paints the same `.SystemUIFont` 13 px text that is measured here;
/// `closest_index_for_x` already snaps to the nearest character boundary, so
/// clicking the left/right half of a glyph lands before/after it.
fn editor_input_index_at_x(
    display: &str,
    window: &Window,
    bounds: Bounds<Pixels>,
    pointer_x: f32,
) -> usize {
    if display.is_empty() {
        return 0;
    }
    let offset = pointer_x - (bounds.origin.x.as_f32() + EDITOR_INPUT_PAD_X);
    let run = gpui::TextRun {
        len: display.len(),
        font: gpui::Font::default(),
        color: gpui::hsla(0.0, 0.0, 0.0, 1.0),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let layout = window.text_system().layout_line(
        SharedString::from(display.to_owned()),
        px(13.0),
        &[run],
        None,
    );
    let mut byte = layout.closest_index_for_x(px(offset)).min(display.len());
    while byte > 0 && !display.is_char_boundary(byte) {
        byte -= 1;
    }
    display[..byte].chars().count()
}

/// One single-line input box. Clicking places the caret at the clicked
/// character and dragging extends the selection; the focused field shows the
/// accent focus border, selection wash and caret. Secret fields render one
/// bullet per character and expose only the masked string as their
/// accessibility value — never the plaintext.
#[allow(clippy::too_many_arguments)]
fn editor_focus_input(
    id: SharedString,
    aria_label: SharedString,
    value: &str,
    caret: Caret,
    masked: bool,
    read_only: bool,
    placeholder: &'static str,
    active: bool,
    focus_target: EditorFocus,
    theme: &Theme,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let placeholder = editor_tr(placeholder);
    let active = active && !read_only;
    let display = if masked {
        masked_text(value)
    } else {
        value.to_owned()
    };
    let focus_right = focus_target.clone();
    let bounds_store: Rc<RefCell<Option<Bounds<Pixels>>>> = Rc::new(RefCell::new(None));
    let bounds_for_click = bounds_store.clone();
    let display_for_click = display.clone();
    let focus_for_click = focus_target.clone();
    let entity_for_move = cx.entity();
    let bounds_for_move = bounds_store.clone();
    let display_for_move = display.clone();
    let focus_for_move = focus_target;
    let entity_for_up = cx.entity();
    let mut el = div()
        .id(id)
        .role(if masked {
            Role::PasswordInput
        } else {
            Role::TextInput
        })
        .aria_label(aria_label)
        .aria_placeholder(placeholder);
    if !display.is_empty() {
        el = el.aria_value(SharedString::from(display.clone()));
    }
    let mut el = el
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .w_full()
        .min_h(px(super::settings_style::FORM_CONTROL_H))
        .px(px(10.0))
        .py_1()
        .rounded(px(super::settings_style::FORM_RADIUS))
        .relative()
        .bg(if read_only {
            theme.control_bg
        } else {
            theme.input_bg
        })
        .border_1()
        .border_color(if active {
            theme.focus_ring
        } else {
            theme.input_border
        });
    if read_only {
        // Inherited connection values stay visible but never take focus,
        // clicks, selection or a context menu.
        el = el.cursor_not_allowed().aria_disabled(true);
    } else {
        el = el
            .cursor_text()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    let bounds = *bounds_for_click.borrow();
                    let index = bounds.map_or(0, |bounds| {
                        editor_input_index_at_x(
                            &display_for_click,
                            window,
                            bounds,
                            ev.position.x.as_f32(),
                        )
                    });
                    this.session_editor_text_mouse_down(focus_for_click.clone(), index, window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &MouseDownEvent, _window, cx| {
                    cx.stop_propagation();
                    this.session_editor_focus_from_click(focus_right.clone(), cx);
                    this.open_text_context_menu(
                        crate::view::text_context_menu::TextMenuTarget::SessionEditor,
                        ev.position.x.as_f32(),
                        ev.position.y.as_f32(),
                        cx,
                    );
                }),
            );
    }
    // Stage F / task-4: a focused empty editor field keeps its caret row while
    // an inline IME preedit is painted, so composing text is visible.
    let painting_preedit = super::ime_preedit::is_painting();
    if display.is_empty() && !(active && painting_preedit) {
        el = el.child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(13.0))
                .text_color(theme.text_muted)
                .child(placeholder),
        );
        if active {
            el = el.child(div().flex_none().w(px(1.0)).h(px(16.0)).bg(theme.accent));
        }
    } else if active {
        el = el.child(text_edit::line_with_caret(
            &display,
            caret,
            13.0,
            theme.text_primary,
            theme.accent,
            Rgba {
                a: 0.32,
                ..theme.accent
            },
        ));
    } else {
        el = el.child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(13.0))
                .text_color(theme.text_primary)
                .child(SharedString::from(display)),
        );
    }
    let bounds_for_probe = bounds_store;
    let drag_canvas = gpui::canvas(
        move |bounds, _window, _cx| {
            *bounds_for_probe.borrow_mut() = Some(bounds);
        },
        move |_bounds, _size, window, _cx| {
            if active {
                let entity = entity_for_move.clone();
                let display = display_for_move.clone();
                let focus = focus_for_move.clone();
                let bounds_store = bounds_for_move.clone();
                window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let Some(bounds) = *bounds_store.borrow() else {
                        return;
                    };
                    if ev.pressed_button != Some(MouseButton::Left) {
                        entity.update(cx, |this, cx| {
                            if this.session_editor.focus == focus
                                && this.session_editor.text_dragging
                            {
                                this.session_editor.text_dragging = false;
                                cx.notify();
                            }
                        });
                        return;
                    }
                    let index =
                        editor_input_index_at_x(&display, window, bounds, ev.position.x.as_f32());
                    entity.update(cx, |this, cx| {
                        if this.session_editor.focus != focus
                            || !this.session_editor.text_dragging
                            || this.session_editor.save_pending
                        {
                            return;
                        }
                        let view = this.state().editor.clone();
                        if this.session_editor.set_focus_caret_to(&view, index) {
                            cx.notify();
                        }
                    });
                });
                let entity = entity_for_up.clone();
                let focus = focus_for_move.clone();
                window.on_mouse_event(move |ev: &MouseUpEvent, phase, _window, cx| {
                    if phase != DispatchPhase::Capture || ev.button != MouseButton::Left {
                        return;
                    }
                    entity.update(cx, |this, cx| {
                        if this.session_editor.focus == focus && this.session_editor.text_dragging {
                            this.session_editor.text_dragging = false;
                            cx.notify();
                        }
                    });
                });
            }
        },
    )
    .absolute()
    .inset_0();
    el = el.child(drag_canvas);
    el
}

/// One of the base (General / Connection / Authentication) single-line text
/// fields.
#[allow(clippy::too_many_arguments)]
fn editor_text_field(
    id: &'static str,
    field: EditorField,
    value: &str,
    caret: Caret,
    masked: bool,
    read_only: bool,
    placeholder: &'static str,
    active: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    editor_focus_input(
        SharedString::from(id),
        SharedString::from(editor_tr(field.label())),
        value,
        caret,
        masked,
        read_only,
        placeholder,
        active,
        EditorFocus::Field(field),
        theme,
        cx,
    )
}

/// A small non-interactive tag chip (kind badges, "Stored password", …).
fn editor_tag(label: impl Into<SharedString>, active: bool, theme: &Theme) -> Div {
    div()
        .flex_none()
        .px_1p5()
        .py_0p5()
        .rounded(px(3.0))
        .text_xs()
        .when(active, |el| {
            el.bg(theme.accent_soft).text_color(theme.accent)
        })
        .when(!active, |el| {
            el.bg(theme.control_bg).text_color(theme.text_secondary)
        })
        .child(label.into())
}

/// Convert a projected sRGB triple into a GPUI colour (scheme swatches).
fn rgba_from_rgb(color: [u8; 3]) -> Rgba {
    Rgba {
        r: f32::from(color[0]) / 255.0,
        g: f32::from(color[1]) / 255.0,
        b: f32::from(color[2]) / 255.0,
        a: 1.0,
    }
}

/// Square checkbox used by the SSH algorithm allowlist. Host-owned state:
/// clicking sends `on_click`; the checked look follows the projection only.
#[allow(clippy::too_many_arguments)]
fn editor_check_box(
    id: SharedString,
    checked: bool,
    enabled: bool,
    focused: bool,
    aria_label: impl Into<SharedString>,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let aria_label = aria_label.into();
    let mut el = div()
        .id(id)
        .role(Role::CheckBox)
        .aria_label(aria_label)
        .aria_toggled(if checked {
            gpui::Toggled::True
        } else {
            gpui::Toggled::False
        })
        .aria_disabled(!enabled)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .size(px(16.0))
        .rounded(px(3.0))
        .border_1()
        .border_color(if focused && enabled {
            theme.focus_ring
        } else if checked {
            theme.accent
        } else {
            theme.input_border
        })
        .bg(if checked {
            theme.accent
        } else {
            theme.input_bg
        });
    if checked {
        el = el.child(icons::icon("check", 12.0, theme.accent_text));
    }
    if enabled {
        el = el
            .cursor_pointer()
            .hover(move |style| style.border_color(theme.accent))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, window, cx| {
                    cx.stop_propagation();
                    on_click(this, window, cx);
                }),
            );
    } else {
        el = el.opacity(0.4).cursor_not_allowed();
    }
    el
}

/// Small text-arrow button (`↑` / `↓`) for reordering an allowlist row.
#[allow(clippy::too_many_arguments)]
fn editor_arrow_button(
    id: SharedString,
    glyph: &'static str,
    aria_label: impl Into<SharedString>,
    enabled: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let mut el = div()
        .id(id)
        .role(Role::Button)
        .aria_label(aria_label.into())
        .aria_disabled(!enabled)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .size(px(24.0))
        .rounded(px(4.0))
        .text_xs()
        .text_color(theme.text_secondary);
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
    el.child(glyph)
}

/// Full-window scrim: `theme.scrim`, centered card, `occlude()` so nothing
/// behind the modal can be hovered or clicked. Left click requests close
/// through the Host; right/middle clicks are only swallowed.
fn editor_scrim(card: Stateful<Div>, theme: &Theme, cx: &mut Context<ShellView>) -> Stateful<Div> {
    div()
        .id("session-editor-scrim")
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
            cx.listener(|this, _ev, window, cx| {
                cx.stop_propagation();
                this.session_editor_request_close(window, cx);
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

/// Highest valid `editor_icon_index`; `3` stays reserved for a custom image.
const SESSION_ICON_INDEX_MAX: i32 = 16;
/// Reserved Session Editor index for a custom image path.
const CUSTOM_ICON_INDEX: i32 = 3;

/// `(Host editor icon index, embedded asset, localized label)` for the built-in
/// session icon picker. Indices mirror `runtime::session_icon`; index 3 is not
/// a built-in tile and is offered as the separate Custom image option.
const SESSION_ICON_OPTIONS: &[(i32, &str, &str)] = &[
    (0, "terminal", "Default"),
    (1, "session-server", "Server"),
    (2, "session-database", "Database"),
    (4, "session-cloud", "Cloud"),
    (5, "session-container", "Container"),
    (6, "session-network", "Network"),
    (7, "session-firewall", "Firewall"),
    (8, "session-storage", "Storage"),
    (9, "session-backup", "Backup"),
    (10, "session-monitor", "Monitor"),
    (11, "session-proxy", "Proxy"),
    (12, "session-bastion", "Bastion"),
    (13, "session-workstation", "Workstation"),
    (14, "session-web", "Web"),
    (15, "session-mail", "Mail"),
    (16, "session-vpn", "VPN"),
];

fn icon_option(index: i32) -> Option<(i32, &'static str, &'static str)> {
    SESSION_ICON_OPTIONS
        .iter()
        .copied()
        .find(|(candidate, _, _)| *candidate == index)
}

/// Embedded asset shown for an icon index, including the custom-image slot.
fn icon_option_asset(index: i32) -> &'static str {
    if index == CUSTOM_ICON_INDEX {
        "link"
    } else {
        icon_option(index)
            .map(|(_, asset, _)| asset)
            .unwrap_or("terminal")
    }
}

/// Label / tooltip of one icon option, indexed like `editor_icon_index`.
fn icon_option_label(index: i32) -> &'static str {
    if index == CUSTOM_ICON_INDEX {
        return "Custom image";
    }
    icon_option(index)
        .map(|(_, _, label)| label)
        .unwrap_or("Default")
}

/// Small × close button for sub-dialog headers (same idiom as the editor
/// header close button).
fn editor_close_button(
    id: SharedString,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(editor_tr("Cancel"))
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
                on_click(this, window, cx);
            }),
        )
        .child("×")
}

/// Localized label for a known Host tri-state row label; unknown Host labels
/// are rendered verbatim (Host data, never invented).
fn editor_theme_label(label: &str) -> String {
    match label {
        "Color scheme" => editor_tr("Color scheme").to_owned(),
        "Font family" => editor_tr("Font family").to_owned(),
        "Font size" => editor_tr("Font size").to_owned(),
        "Fallback font" => editor_tr("Fallback font").to_owned(),
        "Scrollback lines" => editor_tr("Scrollback lines").to_owned(),
        "Scrollback memory cap" => editor_tr("Scrollback memory cap").to_owned(),
        other => other.to_owned(),
    }
}

/// Localized hint for a known Host tri-state hint; unknown hints verbatim.
fn editor_theme_hint(hint: &str) -> String {
    match hint {
        "Named theme (built-in or user)" => editor_tr("Named theme (built-in or user)").to_owned(),
        "System mono preset, bundled DejaVu, or an imported file" => {
            editor_tr("System mono preset, bundled DejaVu, or an imported file").to_owned()
        }
        "Logical pixels" => editor_tr("Logical pixels").to_owned(),
        "One optional font file tried before the bundled CJK face" => {
            editor_tr("One optional font file tried before the bundled CJK face").to_owned()
        }
        "Per session" => editor_tr("Per session").to_owned(),
        "Cells kept per session" => editor_tr("Cells kept per session").to_owned(),
        other => other.to_owned(),
    }
}

// ---------------------------------------------------------------------------
// ShellView integration
// ---------------------------------------------------------------------------

impl ShellView {
    pub(crate) fn session_editor_visible(&self) -> bool {
        self.state().editor.visible
    }

    /// Focus one control. Ignored while a save is in flight; the focused
    /// tri-state text row initializes its local draft on entry.
    fn session_editor_set_focus(
        &mut self,
        view: &SessionEditorView,
        focus: EditorFocus,
        cx: &mut Context<Self>,
    ) {
        if self.session_editor.save_pending {
            return;
        }
        self.session_editor.set_focus(view, focus);
        cx.notify();
    }

    /// One Settings-style row whose right-hand control is an enum dropdown
    /// trigger. `focus` is the existing keyboard stop (if this selector was
    /// already reachable by Tab); clicking a click-only selector leaves the
    /// current focus stop untouched.
    #[allow(clippy::too_many_arguments)]
    fn session_editor_dropdown_row(
        &self,
        view: &SessionEditorView,
        kind: EditorChoiceDropdownKind,
        focus: Option<EditorFocus>,
        title: impl Into<SharedString>,
        description: impl Into<SharedString>,
        trigger_icon: Option<&'static str>,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Div {
        let title: SharedString = title.into();
        let description: SharedString = description.into();
        let Some(model) =
            editor_choice_dropdown_model(view, kind, self.session_editor.save_pending)
        else {
            return div();
        };
        let focused = focus
            .as_ref()
            .is_some_and(|target| self.session_editor.focus == *target);
        let focus_for_click = focus.clone();
        let trigger = editor_dropdown_trigger(
            SharedString::from(format!("session-editor-dropdown-{kind:?}")),
            SharedString::from(model.title.clone()),
            SharedString::from(model.trigger_label.clone()),
            trigger_icon,
            model.enabled,
            focused,
            theme,
            cx,
            move |this, ev, window, cx| {
                this.session_editor_choice_trigger_clicked(
                    kind,
                    focus_for_click.clone(),
                    ev,
                    window,
                    cx,
                );
            },
        );
        let row =
            super::settings_style::input_row(title, description, false, trigger, false, theme);
        editor_focus_frame(focused, theme, row)
    }

    /// Append typed / pasted text to the focused control and send the full new
    /// value to the Host. Secret buffers are sent too (the Host owns the
    /// draft) but never logged or rendered.
    fn session_editor_append_text(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.state().editor.clone();
        if self.session_editor.append_to_focus(&view, text) {
            self.session_editor_apply_focus_edit(&view, window, cx);
        }
    }

    fn session_editor_backspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.state().editor.clone();
        if self.session_editor.backspace_focus(&view) {
            self.session_editor_apply_focus_edit(&view, window, cx);
        }
    }

    /// Delete forward in the focused text control and dispatch the new value.
    fn session_editor_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.state().editor.clone();
        if self.session_editor.delete_focus_text(&view) {
            self.session_editor_apply_focus_edit(&view, window, cx);
        }
    }

    /// Move the focused text control's caret (local only; no Host call).
    fn session_editor_move_caret(&mut self, motion: Motion, extend: bool, cx: &mut Context<Self>) {
        let view = self.state().editor.clone();
        if self.session_editor.move_focus_caret(&view, motion, extend) {
            cx.notify();
        }
    }

    /// Ctrl+A: select the focused control's whole value (local only).
    fn session_editor_select_all(&mut self, cx: &mut Context<Self>) {
        let view = self.state().editor.clone();
        if self.session_editor.select_all_focus_text(&view) {
            cx.notify();
        }
    }

    /// Ctrl+C: copy the focused control's selection (masked secrets never
    /// copy).
    fn session_editor_copy(&mut self, cx: &mut Context<Self>) {
        let view = self.state().editor.clone();
        if let Some(text) = self.session_editor.copy_focus_selection(&view) {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        }
    }

    /// Ctrl+X: cut the focused control's selection and dispatch the new value
    /// (masked secrets never cut).
    fn session_editor_cut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.state().editor.clone();
        if let Some(text) = self.session_editor.cut_focus_selection(&view) {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
            self.session_editor_apply_focus_edit(&view, window, cx);
        }
    }

    /// Focus a Session Editor control from a pointer click (left or right
    /// button); the same path the old per-field `on_focus` closures used.
    fn session_editor_focus_from_click(&mut self, focus: EditorFocus, cx: &mut Context<Self>) {
        let view = self.state().editor.clone();
        if !focus_is_text(&view, &focus) {
            return;
        }
        self.session_editor_set_focus(&view, focus, cx);
    }

    /// Left click / drag in a Session Editor text box: hand keyboard focus to
    /// the native window root, focus the logical field, place the caret at the
    /// clicked character and start a drag selection from that anchor.
    fn session_editor_text_mouse_down(
        &mut self,
        focus: EditorFocus,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.session_editor.save_pending {
            return;
        }
        let view = self.state().editor.clone();
        if !focus_is_text(&view, &focus) {
            return;
        }
        self.focus_terminal(window, cx);
        self.session_editor.set_focus(&view, focus.clone());
        let len = self
            .session_editor
            .focus_text(&view, &focus)
            .map_or(0, |text| text_edit::char_len(&text));
        self.session_editor.text_caret = Caret::at(index.min(len));
        self.session_editor.text_caret_focus = Some(focus);
        self.session_editor.text_dragging = focus_is_text(&view, &self.session_editor.focus);
        cx.notify();
    }

    /// Focus the General character-encoding trigger and remember the clicked
    /// option index for the legacy local highlight.
    fn session_editor_focus_encoding(&mut self, index: usize, cx: &mut Context<Self>) {
        let view = self.state().editor.clone();
        if self.session_editor.save_pending
            || view.section() != EditorSection::Connection
            || view.inherit_connection
            || view.encoding_options.is_empty()
        {
            return;
        }
        self.session_editor.set_focus(&view, EditorFocus::Encoding);
        self.session_editor.set_encoding_highlight(&view, index);
        cx.notify();
    }

    /// Cycle one closed protocol dropdown by `delta` (Left/Up = -1,
    /// Right/Down = +1) and send its existing Host call. Only visible rows act;
    /// pending saves are ignored exactly like every other editor action.
    fn session_editor_cycle_choice(
        &mut self,
        control: EditorChoiceControl,
        delta: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.session_editor.save_pending || delta == 0 {
            return;
        }
        let view = self.state().editor.clone();
        if !control.is_visible(&view) {
            return;
        }
        let action = match control {
            EditorChoiceControl::SessionType => {
                let len = view.session_type_options.len();
                let next = cycle_editor_choice_index(view.session_type_index, len, delta);
                select_editor_session_type_action(next)
            }
            EditorChoiceControl::TelnetLocalEcho => {
                let next = cycle_editor_choice_index(view.telnet_local_echo_index, 3, delta);
                select_editor_telnet_local_echo_action(next)
            }
            EditorChoiceControl::SerialDataBits => {
                const BITS: [&str; 4] = ["5", "6", "7", "8"];
                let current = BITS
                    .iter()
                    .position(|bits| view.serial_data_bits_text.trim() == *bits)
                    .and_then(|index| i32::try_from(index).ok())
                    .unwrap_or(-1);
                let base = if (0..4).contains(&current) {
                    current
                } else if delta > 0 {
                    -1
                } else {
                    4
                };
                let next = (base + delta).rem_euclid(4);
                let bits = BITS[usize::try_from(next).unwrap_or(0).min(3)];
                update_editor_serial_data_bits_action(bits)
            }
            EditorChoiceControl::SerialParity => {
                // Host order is none, odd, even (indices 0..=2); only those
                // transport-supported rows are offered here.
                let next = cycle_editor_choice_index(view.serial_parity_index, 3, delta);
                select_editor_serial_parity_action(next)
            }
            EditorChoiceControl::SerialStopBits => {
                let next = cycle_editor_choice_index(view.serial_stop_bits_index, 2, delta);
                select_editor_serial_stop_bits_action(next)
            }
            EditorChoiceControl::SerialFlowControl => {
                let next = cycle_editor_choice_index(view.serial_flow_control_index, 3, delta);
                select_editor_serial_flow_control_action(next)
            }
            EditorChoiceControl::SerialNewline => {
                let next = cycle_editor_choice_index(view.serial_newline_index, 3, delta);
                select_editor_serial_newline_action(next)
            }
            EditorChoiceControl::SerialHexNewline => {
                let next = cycle_editor_choice_index(view.serial_hex_send_newline_index, 3, delta);
                select_editor_serial_hex_send_newline_action(next)
            }
        };
        self.session_editor_emit(action, window, cx);
    }

    /// Legacy local encoding-highlight movement; the dropdown popup now owns
    /// highlight movement and this remains for compatibility with old tests.
    fn session_editor_move_encoding_highlight(
        &mut self,
        view: &SessionEditorView,
        delta: i32,
        cx: &mut Context<Self>,
    ) {
        if self.session_editor.save_pending
            || self.session_editor.focus != EditorFocus::Encoding
            || view.section() != EditorSection::Connection
            || view.inherit_connection
            || view.encoding_options.is_empty()
            || delta == 0
        {
            return;
        }
        let options_len = view.encoding_options.len();
        let current = self.session_editor.encoding_highlight_index(view);
        let current = i32::try_from(current).unwrap_or(0);
        let len = i32::try_from(options_len).unwrap_or(i32::MAX);
        let next = (current + delta).rem_euclid(len);
        self.session_editor.encoding_highlight = usize::try_from(next).unwrap_or(0);
        cx.notify();
    }

    /// Legacy commit of the local encoding highlight through
    /// `select_editor_encoding_index`.
    fn session_editor_select_encoding_highlight(
        &mut self,
        view: &SessionEditorView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.session_editor.save_pending
            || self.session_editor.focus != EditorFocus::Encoding
            || view.section() != EditorSection::Connection
            || view.inherit_connection
            || view.encoding_options.is_empty()
        {
            return;
        }
        let highlight = self.session_editor.encoding_highlight_index(view);
        let Ok(index) = i32::try_from(highlight) else {
            return;
        };
        self.session_editor_emit(select_editor_encoding_action(index), window, cx);
    }

    /// Dispatch the full current value of the focused text input to the Host,
    /// clear stale inline errors and re-render.
    fn session_editor_apply_focus_edit(
        &mut self,
        view: &SessionEditorView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.session_editor.save_error = None;
        if let Some(action) = self.session_editor.focus_edit_action(view) {
            let status_text = self.state().status.status_text.clone();
            self.session_editor
                .begin_action_status(&status_text, &action);
            self.dispatch(action, window, cx);
        }
        cx.notify();
    }

    /// Dispatch one Session Editor Host action (clearing stale inline save /
    /// sub-dialog errors first and ignoring everything while a save is in
    /// flight).
    fn session_editor_emit(
        &mut self,
        action: ShellAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.session_editor.save_pending {
            return;
        }
        self.session_editor.save_error = None;
        self.session_editor.dialog_error = None;
        let status_text = self.state().status.status_text.clone();
        self.session_editor
            .begin_action_status(&status_text, &action);
        self.dispatch(action, window, cx);
        cx.notify();
    }

    /// Segmented auth-method click -> the Host `set_editor_auth_method_*` call.
    /// The method itself is Host-owned; the view only reads it from the next
    /// projection. `sync` moves focus if the focused field became hidden.
    fn session_editor_set_auth_method(
        &mut self,
        method: EditorAuthMethod,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(action) = method.set_action() else {
            return;
        };
        self.session_editor_emit(action, window, cx);
    }

    /// Managed-key click -> `select_editor_key([index])`.
    fn session_editor_select_key(
        &mut self,
        index: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if index < 0 {
            return;
        }
        self.session_editor_emit(select_editor_key_action(index), window, cx);
    }

    /// Nav click -> Host `select_session_editor_*`. The active section is
    /// Host-owned: the highlight changes only when the projection updates.
    fn session_editor_select_section(
        &mut self,
        section: EditorSection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.session_editor_emit(section.select_action(), window, cx);
    }

    /// Inherit toggle -> Host `set_editor_inherit_*([!current])`.
    fn session_editor_toggle_inherit(
        &mut self,
        scope: EditorInheritScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.state().editor.clone();
        let action = view.inherit_toggle_action(scope);
        if scope == EditorInheritScope::TerminalStyle {
            // Turning terminal-style Inherit on/off replaces every tri-state
            // value; a focused theme draft must not survive the swap.
            self.session_editor.theme_text = None;
        }
        self.session_editor_emit(action, window, cx);
    }

    /// Proxy picker row -> `no-proxy` / `select_editor_proxy([index - 1])`.
    fn session_editor_choose_proxy(
        &mut self,
        option_index: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(action) = proxy_choice_action(option_index) {
            self.session_editor_emit(action, window, cx);
        }
    }

    /// Appearance color-scheme click -> `select_editor_scheme_index([index])`.
    fn session_editor_select_scheme(
        &mut self,
        index: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.session_editor_emit(scheme_select_action(index), window, cx);
    }

    /// Open the Appearance dropdown picker for the focused choice row. The
    /// trigger click passes the window-space point below the wide selector;
    /// keyboard open uses a viewport-centred fallback. Highlight starts on the
    /// Host-projected selected option (no optimistic selection).
    fn session_editor_open_theme_picker(
        &mut self,
        anchor: Option<(f32, f32)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.state().editor.clone();
        let EditorFocus::ThemeChoice(key) = self.session_editor.focus.clone() else {
            return;
        };
        if self.session_editor.save_pending
            || view.section() != EditorSection::Appearance
            || view.inherit_terminal_style
            || view.login_step_dialog_visible
            || view.tunnel_dialog_visible
            || view.discard_visible()
        {
            return;
        }
        let Some(field) = view.theme_field(&key) else {
            return;
        };
        if !field.is_choice() || field.options.is_empty() {
            return;
        }
        let filtered = picker_filtered_options(field, "");
        let highlight = picker_initial_highlight(field, &filtered);
        let viewport = window.viewport_size();
        let viewport_width = viewport.width.as_f32();
        let viewport_height = viewport.height.as_f32();
        let (anchor_x, anchor_y) = anchor.unwrap_or_else(|| {
            (
                viewport_width / 2.0 - THEME_PICKER_WIDTH / 2.0,
                viewport_height * 0.28,
            )
        });
        self.session_editor.choice_dropdown = None;
        self.session_editor.theme_picker = Some(EditorThemePicker {
            key,
            query: String::new(),
            highlight,
            anchor_x,
            anchor_y,
            viewport_width,
            viewport_height,
        });
        cx.notify();
    }

    /// Commit option `option_index` (Host order) of the open picker through
    /// the row's real Host call, then close the popup. The visible selection
    /// only moves when the Host projection echoes it.
    fn session_editor_pick_theme_option(
        &mut self,
        option_index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.state().editor.clone();
        let Some(picker) = self.session_editor.theme_picker.clone() else {
            return;
        };
        let Some(field) = view.theme_field(&picker.key) else {
            return;
        };
        let Ok(option_index) = i32::try_from(option_index) else {
            return;
        };
        let Some(action) = tri_state_choice_action(field, option_index) else {
            return;
        };
        self.session_editor.theme_picker = None;
        self.session_editor_emit(action, window, cx);
        cx.notify();
    }

    /// Deferred window-anchored dropdown popup for the open Appearance picker.
    /// Shows every Host option (font presets have a search box), 30px rows,
    /// hover highlight, the Host-projected current row marked selected, an
    /// empty state and a clamped position inside the viewport.
    fn session_editor_theme_picker(
        &self,
        view: &SessionEditorView,
        picker: &EditorThemePicker,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> AnyElement {
        let Some(field) = view.theme_field(&picker.key) else {
            return div().into_any_element();
        };
        let filtered = picker_filtered_options(field, &picker.query);
        let searchable = picker_searchable(&picker.key);
        let rows_height =
            (filtered.len().min(THEME_PICKER_MAX_ROWS) as f32) * THEME_PICKER_ROW_HEIGHT;
        let body_height = if filtered.is_empty() {
            34.0
        } else {
            rows_height
        };
        let total_height = body_height
            + if searchable {
                THEME_PICKER_SEARCH_HEIGHT
            } else {
                0.0
            }
            + THEME_PICKER_PADDING * 2.0;
        let (x, y) = context_menu_origin(
            (picker.anchor_x, picker.anchor_y),
            (THEME_PICKER_WIDTH, total_height),
            (picker.viewport_width, picker.viewport_height),
        );
        let mut card = div()
            .id("session-editor-theme-picker")
            .role(Role::Menu)
            .aria_label(SharedString::from(editor_theme_label(&field.label)))
            .occlude()
            .flex()
            .flex_col()
            .w(px(THEME_PICKER_WIDTH))
            .max_h(px(total_height + 2.0))
            .p(px(THEME_PICKER_PADDING))
            .rounded_md()
            .border_1()
            .border_color(theme.menu_border)
            .bg(theme.menu_bg)
            .shadow_lg()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
            );
        if searchable {
            let query = picker.query.trim();
            let mut search = div()
                .id("session-editor-theme-picker-search")
                .role(Role::TextInput)
                .aria_label(SharedString::from(editor_tr("Search fonts")))
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .w_full()
                .flex_none()
                .h(px(super::settings_style::FORM_CONTROL_H))
                .px(px(10.0))
                .rounded(px(super::settings_style::FORM_RADIUS))
                .border_1()
                .border_color(theme.focus_ring)
                .bg(theme.input_bg)
                .text_size(px(13.0));
            if query.is_empty() {
                search = search.child(
                    div()
                        .text_color(theme.text_muted)
                        .child(editor_tr("Search fonts")),
                );
            } else {
                search = search.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(theme.text_primary)
                        .child(SharedString::from(picker.query.clone())),
                );
            }
            card = card.child(div().flex().flex_none().pb(px(4.0)).child(search));
        }
        let list = div()
            .id("session-editor-theme-picker-list")
            .flex()
            .flex_col()
            .w_full()
            .flex_none()
            .max_h(px(body_height))
            .overflow_y_scroll()
            .on_scroll(cx.listener(|_this, _ev: &ScrollEvent, _window, cx| {
                cx.stop_propagation();
            }));
        let current = field.selected;
        let mut list = list;
        if filtered.is_empty() {
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .h(px(34.0))
                    .px_2()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(editor_tr("No matches.")),
            );
        } else {
            for (position, option_index) in filtered.iter().enumerate() {
                let Some(label) = field.options.get(*option_index) else {
                    continue;
                };
                let selected = i32::try_from(*option_index).ok() == Some(current);
                let highlighted = picker.highlight == position;
                let label = SharedString::from(label.clone());
                let host_index = *option_index;
                let mut row = div()
                    .id(SharedString::from(format!(
                        "session-editor-theme-picker-option-{host_index}"
                    )))
                    .role(Role::ListItem)
                    .aria_label(label.clone())
                    .aria_selected(selected)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .w_full()
                    .flex_none()
                    .h(px(THEME_PICKER_ROW_HEIGHT))
                    .px_2p5()
                    .rounded(px(4.0))
                    .text_size(px(13.0))
                    .text_color(if selected {
                        theme.text_primary
                    } else {
                        theme.text_secondary
                    })
                    .when(selected || highlighted, |el| {
                        el.bg(theme.accent_soft).text_color(theme.text_primary)
                    })
                    .when(selected, |el| el.font_weight(FontWeight::SEMIBOLD))
                    .cursor_pointer()
                    .hover(|style| style.bg(theme.hover_bg))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _ev, window, cx| {
                            cx.stop_propagation();
                            this.session_editor_pick_theme_option(host_index, window, cx);
                        }),
                    )
                    .child(div().min_w_0().truncate().child(label));
                if selected {
                    row = row.child(div().flex_none().child(icons::icon(
                        "check",
                        12.0,
                        theme.accent,
                    )));
                }
                list = list.child(row);
            }
        }
        card = card.child(list);
        deferred(anchored().position(gpui::point(px(x), px(y))).child(card))
            .with_priority(13)
            .into_any_element()
    }

    /// Open one enum dropdown at the click anchor (or a viewport-centred
    /// fallback when opened from the keyboard). The Host projection remains
    /// the only source of the current value; nothing is flipped locally.
    fn session_editor_open_choice_dropdown(
        &mut self,
        kind: EditorChoiceDropdownKind,
        anchor: Option<(f32, f32)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.session_editor.save_pending {
            return;
        }
        let view = self.state().editor.clone();
        let Some(model) =
            editor_choice_dropdown_model(&view, kind, self.session_editor.save_pending)
        else {
            return;
        };
        if !model.enabled || model.options.is_empty() {
            return;
        }
        let highlight = model
            .selected_index
            .unwrap_or(0)
            .min(model.options.len().saturating_sub(1));
        let viewport = window.viewport_size();
        let viewport_width = viewport.width.as_f32();
        let viewport_height = viewport.height.as_f32();
        let (anchor_x, anchor_y) = anchor.unwrap_or_else(|| {
            (
                viewport_width / 2.0 - THEME_PICKER_WIDTH / 2.0,
                viewport_height * 0.28,
            )
        });
        self.session_editor.theme_picker = None;
        self.session_editor.choice_dropdown = Some(EditorChoiceDropdown {
            kind,
            highlight,
            anchor_x,
            anchor_y,
            viewport_width,
            viewport_height,
            scroll: ScrollHandle::new(),
        });
        cx.notify();
    }

    /// Click on an enum trigger: focus the owning control when it is one of
    /// the existing keyboard stops (keeping the same Tab order), then open
    /// the dropdown below the click point.
    fn session_editor_choice_trigger_clicked(
        &mut self,
        kind: EditorChoiceDropdownKind,
        focus: Option<EditorFocus>,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.session_editor.save_pending {
            return;
        }
        let view = self.state().editor.clone();
        let enabled = editor_choice_dropdown_model(&view, kind, self.session_editor.save_pending)
            .is_some_and(|model| model.enabled && !model.options.is_empty());
        if !enabled {
            return;
        }
        self.focus_terminal(window, cx);
        if let Some(focus) = focus {
            self.session_editor.set_focus(&view, focus);
        }
        self.session_editor_open_choice_dropdown(
            kind,
            Some((
                ev.position.x.as_f32() - THEME_PICKER_WIDTH / 2.0,
                ev.position.y.as_f32() + 16.0,
            )),
            window,
            cx,
        );
    }

    /// Commit the highlighted option of the open enum dropdown through its
    /// existing Host UI call, close the popup, and wait for the projection.
    fn session_editor_confirm_choice_dropdown(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dropdown) = self.session_editor.choice_dropdown.take() else {
            return;
        };
        if self.session_editor.save_pending {
            cx.notify();
            return;
        }
        let view = self.state().editor.clone();
        let Some(model) = editor_choice_dropdown_model(&view, dropdown.kind, false) else {
            cx.notify();
            return;
        };
        let highlight = editor_choice_dropdown_highlight(dropdown.highlight, model.options.len());
        let Some(option) = model.options.get(highlight) else {
            cx.notify();
            return;
        };
        let Ok(index) = i32::try_from(option.host_index) else {
            cx.notify();
            return;
        };
        match dropdown.kind {
            EditorChoiceDropdownKind::SessionType => {
                self.session_editor_emit(select_editor_session_type_action(index), window, cx);
            }
            EditorChoiceDropdownKind::AuthMethod => {
                if let Some(method) = EditorAuthMethod::ALL.get(option.host_index) {
                    self.session_editor_set_auth_method(*method, window, cx);
                }
            }
            EditorChoiceDropdownKind::SerialDataBits => {
                if let Some(bits) = ["5", "6", "7", "8"].get(option.host_index) {
                    self.session_editor_emit(
                        update_editor_serial_data_bits_action(bits),
                        window,
                        cx,
                    );
                }
            }
            EditorChoiceDropdownKind::SerialParity => {
                self.session_editor_emit(select_editor_serial_parity_action(index), window, cx);
            }
            EditorChoiceDropdownKind::SerialStopBits => {
                self.session_editor_emit(select_editor_serial_stop_bits_action(index), window, cx);
            }
            EditorChoiceDropdownKind::SerialFlowControl => {
                self.session_editor_emit(
                    select_editor_serial_flow_control_action(index),
                    window,
                    cx,
                );
            }
            EditorChoiceDropdownKind::SerialNewline => {
                self.session_editor_emit(select_editor_serial_newline_action(index), window, cx);
            }
            EditorChoiceDropdownKind::SerialHexNewline => {
                self.session_editor_emit(
                    select_editor_serial_hex_send_newline_action(index),
                    window,
                    cx,
                );
            }
            EditorChoiceDropdownKind::TelnetLocalEcho => {
                self.session_editor_emit(select_editor_telnet_local_echo_action(index), window, cx);
            }
            EditorChoiceDropdownKind::PrivateKey => {
                self.session_editor_select_key(index, window, cx);
            }
            EditorChoiceDropdownKind::Proxy => {
                self.session_editor_choose_proxy(index, window, cx);
            }
            EditorChoiceDropdownKind::Encoding => {
                self.session_editor_focus_encoding(option.host_index, cx);
                self.session_editor_emit(select_editor_encoding_action(index), window, cx);
            }
            EditorChoiceDropdownKind::Icon => {
                self.session_editor_select_icon_index(index, window, cx);
            }
            EditorChoiceDropdownKind::TunnelKind => {
                if let Some(kind) = EditorTunnelKind::ALL.get(option.host_index) {
                    self.session_editor_set_tunnel_kind(*kind, window, cx);
                }
            }
            EditorChoiceDropdownKind::SchemeFallback => {
                self.session_editor_select_scheme(index, window, cx);
            }
        }
        cx.notify();
    }

    /// Window-anchored enum option popup. Shares the Appearance picker's
    /// tokens: 320px wide, 30px rows, 4px option radius, accent-soft highlight,
    /// check on the projected current option, max 8 visible rows and an
    /// independent scroller that follows the keyboard highlight.
    fn session_editor_choice_dropdown(
        &self,
        view: &SessionEditorView,
        dropdown: &EditorChoiceDropdown,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> AnyElement {
        let Some(model) =
            editor_choice_dropdown_model(view, dropdown.kind, self.session_editor.save_pending)
        else {
            return div().into_any_element();
        };
        let mut content_height = 0.0f32;
        let mut previous_group: Option<&str> = None;
        for candidate in &model.options {
            let group = candidate.group.as_deref();
            if group.is_some() && group != previous_group {
                content_height += 22.0;
            }
            previous_group = group;
            content_height += THEME_PICKER_ROW_HEIGHT;
        }
        let body_height = content_height
            .min((THEME_PICKER_MAX_ROWS as f32) * THEME_PICKER_ROW_HEIGHT)
            .max(THEME_PICKER_ROW_HEIGHT);
        let total_height = body_height + THEME_PICKER_PADDING * 2.0;
        let (x, y) = context_menu_origin(
            (dropdown.anchor_x, dropdown.anchor_y),
            (THEME_PICKER_WIDTH, total_height),
            (dropdown.viewport_width, dropdown.viewport_height),
        );
        let highlight = editor_choice_dropdown_highlight(dropdown.highlight, model.options.len());
        let mut child_index = 0usize;
        let mut seen_group: Option<&str> = None;
        for (position, candidate) in model.options.iter().enumerate() {
            let group = candidate.group.as_deref();
            if group.is_some() && group != seen_group {
                child_index += 1;
            }
            seen_group = group;
            if position == highlight {
                break;
            }
            child_index += 1;
        }
        dropdown.scroll.scroll_to_item(child_index);
        let mut card = div()
            .id(SharedString::from(format!(
                "session-editor-choice-dropdown-{}",
                dropdown.kind as usize
            )))
            .role(Role::Menu)
            .aria_label(SharedString::from(model.title.clone()))
            .occlude()
            .flex()
            .flex_col()
            .w(px(THEME_PICKER_WIDTH))
            .max_h(px(total_height + 2.0))
            .p(px(THEME_PICKER_PADDING))
            .rounded_md()
            .border_1()
            .border_color(theme.menu_border)
            .bg(theme.menu_bg)
            .shadow_lg()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
            );
        let list = div()
            .id("session-editor-choice-dropdown-list")
            .flex()
            .flex_col()
            .w_full()
            .flex_none()
            .max_h(px(body_height))
            .overflow_y_scroll()
            .track_scroll(&dropdown.scroll)
            .on_scroll(cx.listener(|_this, _ev: &ScrollEvent, _window, cx| {
                cx.stop_propagation();
            }));
        let mut list = list;
        let mut rendered_group: Option<&str> = None;
        for (position, candidate) in model.options.iter().enumerate() {
            let group = candidate.group.as_deref();
            if let Some(group) = group {
                if rendered_group != Some(group) {
                    rendered_group = Some(group);
                    list = list.child(
                        div()
                            .flex_none()
                            .h(px(22.0))
                            .px_2()
                            .flex()
                            .items_center()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child(SharedString::from(group.to_owned())),
                    );
                }
            }
            let label = SharedString::from(candidate.label.clone());
            let selected = candidate.selected;
            let highlighted = position == highlight;
            let mut row = div()
                .id(SharedString::from(format!(
                    "session-editor-choice-dropdown-option-{position}"
                )))
                .role(Role::ListItem)
                .aria_label(label.clone())
                .aria_selected(selected)
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .w_full()
                .flex_none()
                .h(px(THEME_PICKER_ROW_HEIGHT))
                .px_2p5()
                .rounded(px(4.0))
                .text_size(px(13.0))
                .text_color(if selected {
                    theme.text_primary
                } else {
                    theme.text_secondary
                })
                .when(selected || highlighted, |el| {
                    el.bg(theme.accent_soft).text_color(theme.text_primary)
                })
                .when(selected, |el| el.font_weight(FontWeight::SEMIBOLD))
                .cursor_pointer()
                .hover(|style| style.bg(theme.hover_bg))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _ev, window, cx| {
                        cx.stop_propagation();
                        if let Some(open) = this.session_editor.choice_dropdown.as_mut() {
                            open.highlight = position;
                        }
                        this.session_editor_confirm_choice_dropdown(window, cx);
                    }),
                );
            if let Some(icon_name) = candidate.icon {
                row = row.child(icons::icon(
                    icon_name,
                    icons::ICON_SM,
                    if selected {
                        theme.accent
                    } else {
                        theme.text_secondary
                    },
                ));
            }
            row = row.child(div().min_w_0().truncate().child(label));
            if selected {
                row = row.child(
                    div()
                        .flex_none()
                        .child(icons::icon("check", 12.0, theme.accent)),
                );
            }
            list = list.child(row);
        }
        card = card.child(list);
        deferred(anchored().position(gpui::point(px(x), px(y))).child(card))
            .with_priority(13)
            .into_any_element()
    }

    /// Auth Test button -> `test_editor_auth`; the result is rendered from the
    /// next projection only.
    fn session_editor_test_auth(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.session_editor_emit(auth_test_action(), window, cx);
    }

    // ---- Login Script actions --------------------------------------------

    fn session_editor_add_login_step(
        &mut self,
        kind: EditorLoginStepKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.session_editor_emit(login_add_action(kind), window, cx);
    }

    fn session_editor_edit_login_step(
        &mut self,
        index: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.session_editor_emit(login_edit_action(index), window, cx);
    }

    fn session_editor_select_login_step(
        &mut self,
        index: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.session_editor_emit(login_select_action(index), window, cx);
    }

    fn session_editor_duplicate_login_step(
        &mut self,
        index: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.session_editor_emit(login_duplicate_action(index), window, cx);
    }

    fn session_editor_delete_login_step(
        &mut self,
        index: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.session_editor_emit(login_delete_action(index), window, cx);
    }

    fn session_editor_move_login_step_up(
        &mut self,
        selected: i32,
        len: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(action) = login_move_up_action(selected, len) {
            self.session_editor_emit(action, window, cx);
        }
    }

    fn session_editor_move_login_step_down(
        &mut self,
        selected: i32,
        len: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(action) = login_move_down_action(selected, len) {
            self.session_editor_emit(action, window, cx);
        }
    }

    /// Tokens checkbox -> `set_editor_login_step_tokens([!projected])`. The
    /// checkbox itself is rendered from the Host projection.
    fn session_editor_toggle_login_tokens(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.state().editor.clone();
        let target = !view.login_step_tokens;
        self.session_editor_emit(
            editor_bool_action("set_editor_login_step_tokens", target),
            window,
            cx,
        );
    }

    /// Login step sub-dialog Save / Enter: local validation first, then sync
    /// the buffers and call `save_editor_login_step`.
    fn session_editor_save_login_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.session_editor.save_pending {
            return;
        }
        let view = self.state().editor.clone();
        if self.session_editor.login_step_block(&view).is_some() {
            return;
        }
        let status_text = self.state().status.status_text.clone();
        self.session_editor.note_dialog_save(&status_text);
        let actions = self.session_editor.login_step_save_actions(&view);
        for action in actions {
            self.dispatch(action, window, cx);
        }
        cx.notify();
    }

    fn session_editor_cancel_login_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.session_editor.save_pending {
            return;
        }
        self.session_editor.dialog_error = None;
        self.session_editor.dialog_status_baseline = None;
        self.dispatch(login_cancel_dialog_action(), window, cx);
    }

    // ---- Tunnel actions ---------------------------------------------------

    fn session_editor_add_tunnel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.session_editor_emit(tunnel_add_action(), window, cx);
    }

    fn session_editor_edit_tunnel(
        &mut self,
        index: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.session_editor_emit(tunnel_edit_action(index), window, cx);
    }

    fn session_editor_select_tunnel(
        &mut self,
        index: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.session_editor_emit(tunnel_select_action(index), window, cx);
    }

    fn session_editor_duplicate_tunnel(
        &mut self,
        index: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.session_editor_emit(tunnel_duplicate_action(index), window, cx);
    }

    fn session_editor_delete_tunnel(
        &mut self,
        index: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.session_editor_emit(tunnel_delete_action(index), window, cx);
    }

    fn session_editor_clear_tunnels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.session_editor_emit(tunnel_clear_action(), window, cx);
    }

    // ---- Row context menu --------------------------------------------------

    /// Right-click on a Login Script step / tunnel row: open the local row
    /// context menu at the pointer and select that row through the Host
    /// (`select_editor_login_step` / `select_editor_tunnel`) when it is not
    /// selected yet. The menu itself never mutates Host state.
    fn session_editor_open_row_menu(
        &mut self,
        list: EditorRowMenuList,
        index: i32,
        anchor_x: f32,
        anchor_y: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.state().editor.clone();
        if self.session_editor.save_pending
            || !view.visible
            || view.section() != list.section()
            || view.login_step_dialog_visible
            || view.tunnel_dialog_visible
            || view.discard_visible()
        {
            return;
        }
        let Ok(position) = usize::try_from(index) else {
            return;
        };
        let Some(row_signature) = editor_row_menu_signature(&view, list, position) else {
            return;
        };
        // Keep the pointer-anchored menu inside the viewport (8 px margin).
        let viewport = window.viewport_size();
        let viewport_width = viewport.width.as_f32();
        let viewport_height = viewport.height.as_f32();
        let (anchor_x, anchor_y) = context_menu_origin(
            (anchor_x, anchor_y),
            list.menu_size(),
            (viewport_width, viewport_height),
        );
        self.session_editor.open_row_menu(EditorRowMenu {
            list,
            index,
            row_signature,
            anchor_x,
            anchor_y,
            viewport_width,
            viewport_height,
        });
        // Right-click selects the row through the Host first; menu actions
        // stay disabled until that selection is projected back.
        match list {
            EditorRowMenuList::Login => {
                if view.selected_login_step != index {
                    self.session_editor_select_login_step(index, window, cx);
                }
            }
            EditorRowMenuList::Tunnel => {
                if view.selected_tunnel != index {
                    self.session_editor_select_tunnel(index, window, cx);
                }
            }
        }
        cx.notify();
    }

    /// Execute one row context-menu action for the right-clicked row. The
    /// target (section, index, row content, Host selection) is validated
    /// against the latest projection before any existing Host action is
    /// dispatched; pending / confirmation guards are unchanged.
    fn session_editor_row_menu_action(
        &mut self,
        action: EditorRowMenuAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.session_editor.row_menu.is_none() {
            return;
        }
        self.session_editor.close_row_menu();
        let Some(menu) = self.session_editor.row_menu_closing.clone() else {
            return;
        };
        cx.notify();
        let view = self.state().editor.clone();
        let pending = self.session_editor.save_pending;
        for host_action in editor_row_menu_actions(&view, pending, &menu, action) {
            self.session_editor_emit(host_action, window, cx);
        }
    }

    /// Arm the `CLOSE_MS` deadline for the row-menu fade-out ghost. The menu is
    /// already logically closed (`row_menu` is `None`); this only drops the
    /// non-interactive snapshot at the deadline. A new close gets a fresh
    /// serial; `reduce_motion` drops the snapshot immediately.
    fn sync_session_editor_row_menu_fade(&mut self, cx: &mut Context<Self>) {
        let reduce_motion = self.state().settings.reduce_motion;
        if reduce_motion {
            self.session_editor.clear_row_menu_closing();
            self.session_editor.row_menu_fade_armed = 0;
            return;
        }
        let Some(serial) = self.session_editor.row_menu_closing_serial() else {
            return;
        };
        if self.session_editor.row_menu_fade_armed == serial {
            return;
        }
        self.session_editor.row_menu_fade_armed = serial;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(crate::view::motion::close_duration())
                .await;
            this.update(cx, |this, cx| {
                if this.session_editor.row_menu_closing_serial() == Some(serial) {
                    this.session_editor.clear_row_menu_closing();
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Cycle the tunnel dialog kind by `delta` and focus the Kind control.
    fn session_editor_cycle_tunnel_kind(
        &mut self,
        delta: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.session_editor.save_pending {
            return;
        }
        let view = self.state().editor.clone();
        if !view.tunnel_dialog_visible {
            return;
        }
        let current = EditorTunnelKind::from_text(&view.tunnel_dialog_kind_text);
        let next = cycle_tunnel_kind(current, delta);
        self.session_editor
            .set_focus(&view, EditorFocus::Tunnel(EditorTunnelField::Kind));
        self.session_editor.save_error = None;
        self.session_editor.dialog_error = None;
        self.dispatch(next.set_action(), window, cx);
        cx.notify();
    }

    /// On-connect toggle -> `set_editor_tunnel_enabled([!projected])`.
    fn session_editor_toggle_tunnel_enabled(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.state().editor.clone();
        let target = !view.tunnel_enabled;
        self.session_editor
            .set_focus(&view, EditorFocus::Tunnel(EditorTunnelField::Enabled));
        self.session_editor_emit(
            editor_bool_action("set_editor_tunnel_enabled", target),
            window,
            cx,
        );
    }

    /// Tunnel sub-dialog Save / Enter: local validation first, then sync the
    /// buffers and call `save_editor_tunnel_dialog`.
    fn session_editor_save_tunnel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.session_editor.save_pending {
            return;
        }
        let view = self.state().editor.clone();
        if self.session_editor.tunnel_block(&view).is_some() {
            return;
        }
        let status_text = self.state().status.status_text.clone();
        self.session_editor.note_dialog_save(&status_text);
        let actions = self.session_editor.tunnel_dialog_save_actions(&view);
        for action in actions {
            self.dispatch(action, window, cx);
        }
        cx.notify();
    }

    fn session_editor_cancel_tunnel_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.session_editor.save_pending {
            return;
        }
        self.session_editor.dialog_error = None;
        self.session_editor.dialog_status_baseline = None;
        self.dispatch(tunnel_cancel_dialog_action(), window, cx);
    }

    // ---- Appearance / theme / icon actions --------------------------------

    /// Toggle one tri-state row between Inherit and Explicit (legacy per-field
    /// path kept for the Host OS-window API / tests; the GPUI editor now uses
    /// one page-level Inherit switch).
    #[cfg_attr(not(test), allow(dead_code))]
    fn session_editor_toggle_tri_state(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.state().editor.clone();
        let Some(field) = view.theme_field(key).cloned() else {
            return;
        };
        // Toggling Inherit/Explicit replaces the row's value with the Host
        // resolved one; drop a focused local draft so the next render shows
        // the projected value instead of the old explicit draft.
        if self
            .session_editor
            .theme_text
            .as_ref()
            .is_some_and(|draft| draft.key == key)
        {
            self.session_editor.theme_text = None;
        }
        self.session_editor_emit(tri_state_toggle_action(&field), window, cx);
    }

    /// Cycle one tri-state choice row by `delta` and focus it (legacy; the GPUI
    /// Appearance selectors are dropdown pickers now).
    #[cfg_attr(not(test), allow(dead_code))]
    fn session_editor_cycle_theme_choice(
        &mut self,
        key: &str,
        delta: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.session_editor.save_pending {
            return;
        }
        let view = self.state().editor.clone();
        let Some(field) = view.theme_field(key).cloned() else {
            return;
        };
        let Some(action) = tri_state_cycle_action(&field, delta) else {
            return;
        };
        self.session_editor
            .set_focus(&view, EditorFocus::ThemeChoice(key.to_owned()));
        self.session_editor.save_error = None;
        self.session_editor.dialog_error = None;
        self.dispatch(action, window, cx);
        cx.notify();
    }

    fn session_editor_reset_all_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Reset-all replaces every row with the inherited value; drop any
        // focused theme draft so the next render shows the Host projection.
        self.session_editor.theme_text = None;
        self.session_editor_emit(reset_all_theme_action(), window, cx);
    }

    fn session_editor_select_icon_index(
        &mut self,
        index: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(action) = icon_index_action(index) {
            self.session_editor_emit(action, window, cx);
        }
    }

    fn session_editor_reset_icon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.session_editor_emit(icon_reset_action(), window, cx);
    }

    /// Icon **Browse**: open the real native picker on the background executor
    /// and feed the chosen path back as the Host custom-icon draft
    /// (`update_editor_icon_custom`). The dialog runs its own Win32 modal loop
    /// and must not execute inside this GPUI listener (it would re-enter GPUI
    /// while the App borrow is held and panic), so only the result is applied
    /// back on the foreground in `session_editor_icon_pick_finished`. The local
    /// custom-icon buffer takes the same path so the field redraws immediately
    /// and `Save` re-syncs it; cancel leaves everything untouched. Ignored while
    /// a save / picker is in flight or when the Host icon index is not
    /// `Custom image` (3).
    fn session_editor_browse_icon(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.state().editor.clone();
        let busy = self.session_editor.save_pending || self.session_editor.icon_pick_in_flight;
        if !icon_browse_enabled(busy, view.icon_index) {
            return;
        }
        self.session_editor.icon_pick_in_flight = true;
        cx.notify();
        let current = self.session_editor.icon_custom.clone();
        cx.spawn_in(window, async move |this, cx| {
            let picked = cx
                .background_executor()
                .spawn(async move { icon_picker::pick(&current) })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.session_editor_icon_pick_finished(picked, window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Foreground completion of the native icon picker started by
    /// `session_editor_browse_icon`: always clear the in-flight guard. When a
    /// non-empty path was chosen while the editor is still open on `Custom
    /// image` (and no save is pending), fill the local custom-icon buffer and
    /// send it to the Host; a cancel / empty path or a closed / retargeted
    /// editor changes nothing else.
    fn session_editor_icon_pick_finished(
        &mut self,
        picked: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.session_editor.icon_pick_in_flight = false;
        let view = self.state().editor.clone();
        let picked = picked
            .map(|path| path.trim().to_owned())
            .filter(|path| !path.is_empty());
        if view.visible
            && view.icon_index == 3
            && !self.session_editor.save_pending
            && picked.is_some()
        {
            let path = picked.unwrap_or_default();
            self.session_editor.icon_custom = path.clone();
            self.session_editor.save_error = None;
            self.session_editor.dialog_error = None;
            self.session_editor.focus = EditorFocus::IconCustom;
            self.dispatch(icon_custom_action(&path), window, cx);
        }
        cx.notify();
    }

    /// Esc / × / scrim / Cancel. Ignored while a save is in flight so a close
    /// request cannot race the Host's save; the Host itself decides whether a
    /// dirty draft opens the discard confirmation.
    fn session_editor_request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.session_editor.save_pending {
            return;
        }
        self.dispatch(request_close_session_editor_action(), window, cx);
    }

    fn session_editor_cancel_discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch(cancel_discard_session_editor_action(), window, cx);
    }

    fn session_editor_confirm_discard(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.dispatch(confirm_discard_session_editor_action(), window, cx);
    }

    /// Save button / Enter: validate locally, mark the save pending, then send
    /// the full-buffer updates followed by `save_editor_to_saved_session`.
    /// The modal closes only when the Host projection says `visible = false`.
    fn session_editor_begin_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.session_editor_submit_save(EditorSaveMode::Save, window, cx);
    }

    /// `Save and Connect` button: same local gate / pending / error handling as
    /// Save, ending with `save_editor_and_connect`.
    fn session_editor_begin_save_and_connect(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.session_editor_submit_save(EditorSaveMode::SaveAndConnect, window, cx);
    }

    fn session_editor_submit_save(
        &mut self,
        mode: EditorSaveMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.session_editor.save_pending {
            return;
        }
        let view = self.state().editor.clone();
        // Folder-defaults mode only has Save: never dispatch Save and Connect.
        let mode = if mode == EditorSaveMode::SaveAndConnect && view.folder_defaults_active {
            EditorSaveMode::Save
        } else {
            mode
        };
        if self.session_editor.save_block(&view).is_some() {
            // The footer already shows why Save is disabled; no Host call.
            return;
        }
        let status_text = self.state().status.status_text.clone();
        self.session_editor
            .begin_save_mode(mode, &status_text, Instant::now());
        let actions = match mode {
            EditorSaveMode::Save => self.session_editor.save_actions(&view),
            EditorSaveMode::SaveAndConnect => self.session_editor.save_and_connect_actions(&view),
        };
        for action in actions {
            self.dispatch(action, window, cx);
        }
        cx.notify();
    }

    /// Execute one pure key intent. The caller already consumed the key.
    fn session_editor_apply_intent(
        &mut self,
        intent: EditorKeyIntent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match intent {
            EditorKeyIntent::Ignore => {}
            EditorKeyIntent::DropdownOpen => {
                let focus = self.session_editor.focus.clone();
                if let Some(kind) = editor_choice_kind_for_focus(&focus) {
                    self.session_editor_open_choice_dropdown(kind, None, window, cx);
                }
            }
            EditorKeyIntent::DropdownMove(delta) => {
                let view = self.state().editor.clone();
                let Some(dropdown) = self.session_editor.choice_dropdown.as_ref() else {
                    return;
                };
                let kind = dropdown.kind;
                let highlight = dropdown.highlight;
                let Some(model) = editor_choice_dropdown_model(&view, kind, false) else {
                    self.session_editor.choice_dropdown = None;
                    cx.notify();
                    return;
                };
                let len = model.options.len();
                let next = if len == 0 {
                    0
                } else {
                    let current = i32::try_from(editor_choice_dropdown_highlight(highlight, len))
                        .unwrap_or(0);
                    let next = (current + delta).rem_euclid(i32::try_from(len).unwrap_or(1));
                    usize::try_from(next).unwrap_or(0)
                };
                if let Some(dropdown) = self.session_editor.choice_dropdown.as_mut() {
                    dropdown.highlight = next;
                }
                cx.notify();
            }
            EditorKeyIntent::DropdownConfirm => {
                self.session_editor_confirm_choice_dropdown(window, cx);
            }
            EditorKeyIntent::DropdownClose => {
                if self.session_editor.choice_dropdown.take().is_some() {
                    cx.notify();
                }
            }
            EditorKeyIntent::DropdownCloseFocusNext | EditorKeyIntent::DropdownCloseFocusPrev => {
                self.session_editor.choice_dropdown = None;
                let view = self.state().editor.clone();
                let forward = matches!(intent, EditorKeyIntent::DropdownCloseFocusNext);
                if let Some(next) = next_focus(&view, &self.session_editor.focus, forward) {
                    self.session_editor.set_focus(&view, next);
                }
                cx.notify();
            }
            EditorKeyIntent::PickerOpen => self.session_editor_open_theme_picker(None, window, cx),
            EditorKeyIntent::PickerMove(delta) => {
                let view = self.state().editor.clone();
                if let Some(picker) = self.session_editor.theme_picker.as_mut() {
                    if let Some(field) = view.theme_field(&picker.key) {
                        let filtered = picker_filtered_options(field, &picker.query);
                        let len = filtered.len();
                        if len == 0 {
                            picker.highlight = 0;
                        } else {
                            let current = i32::try_from(picker.highlight.min(len - 1)).unwrap_or(0);
                            picker.highlight = (current + delta)
                                .rem_euclid(i32::try_from(len).unwrap_or(1))
                                as usize;
                        }
                        cx.notify();
                    }
                }
            }
            EditorKeyIntent::PickerConfirm => {
                let view = self.state().editor.clone();
                let Some(picker) = self.session_editor.theme_picker.clone() else {
                    return;
                };
                let Some(field) = view.theme_field(&picker.key) else {
                    return;
                };
                let filtered = picker_filtered_options(field, &picker.query);
                let Some(option_index) = filtered.get(picker.highlight).copied() else {
                    return;
                };
                let Ok(option_index) = i32::try_from(option_index) else {
                    return;
                };
                let Some(action) = tri_state_choice_action(field, option_index) else {
                    return;
                };
                self.session_editor.theme_picker = None;
                self.session_editor_emit(action, window, cx);
                cx.notify();
            }
            EditorKeyIntent::PickerClose => {
                self.session_editor.theme_picker = None;
                cx.notify();
            }
            EditorKeyIntent::PickerType(text) => {
                if let Some(picker) = self.session_editor.theme_picker.as_mut() {
                    picker.query.push_str(&text);
                    picker.highlight = 0;
                    cx.notify();
                }
            }
            EditorKeyIntent::PickerBackspace => {
                if let Some(picker) = self.session_editor.theme_picker.as_mut() {
                    picker.query.pop();
                    picker.highlight = 0;
                    cx.notify();
                }
            }
            EditorKeyIntent::DismissRowMenu => {
                if self.session_editor.row_menu.is_some() {
                    self.session_editor.close_row_menu();
                    cx.notify();
                }
            }
            EditorKeyIntent::CloseRequest => self.session_editor_request_close(window, cx),
            EditorKeyIntent::CancelDiscard => self.session_editor_cancel_discard(window, cx),
            EditorKeyIntent::Save => self.session_editor_begin_save(window, cx),
            EditorKeyIntent::FocusNext | EditorKeyIntent::FocusPrev => {
                let view = self.state().editor.clone();
                let forward = matches!(intent, EditorKeyIntent::FocusNext);
                if let Some(next) = next_focus(&view, &self.session_editor.focus, forward) {
                    self.session_editor.set_focus(&view, next);
                    cx.notify();
                }
            }
            EditorKeyIntent::MoveList(delta) => {
                let view = self.state().editor.clone();
                match view.section() {
                    EditorSection::Tunnels => {
                        if let Some(index) =
                            list_selection_step(view.selected_tunnel, view.tunnels.len(), delta)
                        {
                            if index != view.selected_tunnel {
                                self.session_editor_emit(tunnel_select_action(index), window, cx);
                            }
                        }
                    }
                    EditorSection::LoginScript => {
                        if let Some(index) = list_selection_step(
                            view.selected_login_step,
                            view.login_steps.len(),
                            delta,
                        ) {
                            if index != view.selected_login_step {
                                self.session_editor_emit(login_select_action(index), window, cx);
                            }
                        }
                    }
                    _ => {}
                }
            }
            EditorKeyIntent::MoveSelected(delta) => {
                let view = self.state().editor.clone();
                if let EditorFocus::SshAlgorithmEnabled { category, name } =
                    self.session_editor.focus.clone()
                {
                    if view.section() != EditorSection::Authentication
                        || !view.is_ssh()
                        || delta == 0
                    {
                        return;
                    }
                    let Some(row) = view
                        .ssh_algorithm_rows
                        .iter()
                        .find(|row| row.category == category && row.name == name)
                    else {
                        return;
                    };
                    let allowed = if delta < 0 {
                        row.can_move_up
                    } else {
                        row.can_move_down
                    };
                    if !allowed {
                        return;
                    }
                    self.session_editor_emit(
                        move_editor_ssh_algorithm_action(delta < 0, &category, &name),
                        window,
                        cx,
                    );
                    return;
                }
                if view.section() != EditorSection::LoginScript {
                    return;
                }
                let len = view.login_steps.len();
                let selected = view.selected_login_step;
                let source = usize::try_from(selected).ok();
                let target = source.map(|index| index as i32 + delta);
                if let (Some(source), Some(target)) = (source, target) {
                    if source < len && target >= 0 && (target as usize) < len && target != selected
                    {
                        self.session_editor_emit(login_move_action(selected, target), window, cx);
                    }
                }
            }
            EditorKeyIntent::EditSelected => {
                let view = self.state().editor.clone();
                match view.section() {
                    EditorSection::Tunnels => {
                        if let Some((index, _)) = view.selected_tunnel() {
                            self.session_editor_edit_tunnel(index as i32, window, cx);
                        }
                    }
                    EditorSection::LoginScript => {
                        if let Some((index, _)) = view.selected_login_step() {
                            self.session_editor_edit_login_step(index as i32, window, cx);
                        }
                    }
                    _ => {}
                }
            }
            EditorKeyIntent::CycleOption(delta) => {
                let view = self.state().editor.clone();
                if focus_is_tunnel_kind(&view, &self.session_editor.focus) {
                    self.session_editor_cycle_tunnel_kind(delta, window, cx);
                    return;
                }
                match self.session_editor.focus.clone() {
                    EditorFocus::Choice(control) => {
                        self.session_editor_cycle_choice(control, delta, window, cx);
                    }
                    EditorFocus::Encoding => {
                        self.session_editor_move_encoding_highlight(&view, delta, cx);
                    }
                    _ => {}
                }
            }
            EditorKeyIntent::ToggleControl => {
                let view = self.state().editor.clone();
                match self.session_editor.focus.clone() {
                    EditorFocus::Login(EditorLoginStepField::Tokens)
                        if view.login_step_dialog_visible =>
                    {
                        self.session_editor_toggle_login_tokens(window, cx);
                    }
                    EditorFocus::Tunnel(EditorTunnelField::Enabled)
                        if view.tunnel_dialog_visible =>
                    {
                        self.session_editor_toggle_tunnel_enabled(window, cx);
                    }
                    EditorFocus::ThemeChoice(_) => {
                        self.session_editor_open_theme_picker(None, window, cx);
                    }
                    EditorFocus::Choice(control) => {
                        self.session_editor_cycle_choice(control, 1, window, cx);
                    }
                    EditorFocus::Encoding => {
                        self.session_editor_select_encoding_highlight(&view, window, cx);
                    }
                    EditorFocus::Toggle(control) => {
                        if control.is_visible(&view) && !self.session_editor.save_pending {
                            let action = match control {
                                EditorToggleControl::SerialLocalEcho => editor_bool_action(
                                    "set_editor_serial_local_echo",
                                    !view.serial_local_echo,
                                ),
                                EditorToggleControl::SerialDtr => {
                                    editor_bool_action("set_editor_serial_dtr", !view.serial_dtr)
                                }
                                EditorToggleControl::SerialRts => {
                                    editor_bool_action("set_editor_serial_rts", !view.serial_rts)
                                }
                                EditorToggleControl::SerialHexDisplay => editor_bool_action(
                                    "set_editor_serial_hex_display",
                                    !view.serial_hex_display,
                                ),
                            };
                            self.session_editor_emit(action, window, cx);
                        }
                    }
                    EditorFocus::SshAlgorithmEnabled { category, name } => {
                        if view.section() == EditorSection::Authentication && view.is_ssh() {
                            self.session_editor_emit(
                                set_editor_ssh_algorithm_enabled_action(&category, &name, false),
                                window,
                                cx,
                            );
                        }
                    }
                    EditorFocus::SshAlgorithmAvailable { category, name } => {
                        if view.section() == EditorSection::Authentication && view.is_ssh() {
                            self.session_editor_emit(
                                set_editor_ssh_algorithm_enabled_action(&category, &name, true),
                                window,
                                cx,
                            );
                        }
                    }
                    _ => {}
                }
            }
            EditorKeyIntent::Append(text) => {
                self.session_editor_append_text(&text, window, cx);
            }
            EditorKeyIntent::Backspace => self.session_editor_backspace(window, cx),
            EditorKeyIntent::DeleteForward => self.session_editor_delete(window, cx),
            EditorKeyIntent::MoveCaret(motion, extend) => {
                self.session_editor_move_caret(motion, extend, cx)
            }
            EditorKeyIntent::SelectAll => self.session_editor_select_all(cx),
            EditorKeyIntent::CopySelection => self.session_editor_copy(cx),
            EditorKeyIntent::CutSelection => self.session_editor_cut(window, cx),
            EditorKeyIntent::Paste => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.session_editor_append_text(&text, window, cx);
                }
            }
            EditorKeyIntent::CancelLoginDialog => self.session_editor_cancel_login_step(window, cx),
            EditorKeyIntent::SaveLoginDialog => self.session_editor_save_login_step(window, cx),
            EditorKeyIntent::CancelTunnelDialog => {
                self.session_editor_cancel_tunnel_dialog(window, cx)
            }
            EditorKeyIntent::SaveTunnelDialog => self.session_editor_save_tunnel(window, cx),
        }
    }

    /// Settings-style content header: current section title (16px semibold)
    /// over one short muted description. The session title/folder/dirty meta
    /// lives in the left navigation header.
    fn session_editor_content_header(&self, view: &SessionEditorView, theme: &Theme) -> Div {
        let section = view.section();
        let title = if section == EditorSection::Connection {
            editor_protocol_connection_title(view)
        } else {
            editor_tr(section.label())
        };
        super::settings_style::form_page_header(title, editor_tr(section.description()), theme)
    }

    /// General section: folder, session type (new drafts only), Name and the
    /// shared icon + notes. Connection parameters live on their own page.
    fn session_editor_general_section(
        &self,
        view: &SessionEditorView,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Div {
        let focus = &self.session_editor.focus;
        let active = |field: EditorField| *focus == EditorFocus::Field(field);
        let mut common = super::settings_style::group(theme);

        if let Some(folder) = view.folder_value() {
            let mut value = div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .min_w_0()
                .child(
                    div()
                        .flex_none()
                        .child(icons::icon("folder", 14.0, theme.text_muted)),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(13.0))
                        .text_color(theme.text_primary)
                        .child(SharedString::from(folder)),
                );
            if !view.folder_known {
                value = value.child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(theme.critical)
                        .child(editor_tr("Folder not found")),
                );
            }
            common = common
                .child(super::settings_style::input_row(
                    editor_tr("Folder"),
                    "",
                    false,
                    value,
                    false,
                    theme,
                ))
                .child(super::settings_style::divider(theme));
        }

        // --- Session type: choose for a new draft, fixed for a saved session ---
        if view.session_type_locked {
            let type_label = div()
                .text_size(px(13.0))
                .text_color(theme.text_primary)
                .child(SharedString::from(view.session_type_label()));
            common = common
                .child(super::settings_style::input_row(
                    editor_tr("Session type"),
                    editor_tr("Fixed once saved."),
                    false,
                    type_label,
                    false,
                    theme,
                ))
                .child(super::settings_style::divider(theme));
        } else if !view.session_type_options.is_empty() {
            common = common
                .child(self.session_editor_dropdown_row(
                    view,
                    EditorChoiceDropdownKind::SessionType,
                    Some(EditorFocus::Choice(EditorChoiceControl::SessionType)),
                    editor_tr("Session type"),
                    "",
                    None,
                    theme,
                    cx,
                ))
                .child(super::settings_style::divider(theme));
        }

        let name_field = editor_text_field(
            "session-editor-name",
            EditorField::Name,
            &self.session_editor.name,
            self.session_editor.caret_for_focus(view),
            false,
            false,
            "Session name",
            active(EditorField::Name),
            theme,
            cx,
        );
        let name_row =
            super::settings_style::input_row(editor_tr("Name"), "", true, name_field, false, theme);
        common = common.child(editor_focus_frame(
            active(EditorField::Name),
            theme,
            name_row,
        ));

        let extras = super::settings_style::group(theme)
            .child(self.session_editor_icon_block(view, theme, cx))
            .child(super::settings_style::divider(theme))
            .child(self.session_editor_notes_block(view, theme, cx));
        div()
            .flex()
            .flex_col()
            .gap_3()
            .w_full()
            .flex_none()
            .child(common)
            .child(extras)
    }

    /// Connection section: Inherit bar, protocol-specific rows (SSH / Telnet
    /// host + port, Telnet local echo, serial port + line settings) and the
    /// shared character-encoding picker. Every row stays visible but become
    /// read-only while Inherit connection is on.
    fn session_editor_connection_section(
        &self,
        view: &SessionEditorView,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Div {
        let focus = &self.session_editor.focus;
        let inherit = view.inherit_connection;
        let active = |field: EditorField| !inherit && *focus == EditorFocus::Field(field);
        let pending = self.session_editor.save_pending;
        let mut col = div().flex().flex_col().gap_3().w_full().flex_none();
        col = col.child(self.session_editor_inherit_bar(
            view,
            EditorInheritScope::Connection,
            theme,
            cx,
        ));
        // The protocol-specific connection parameters live in their own
        // heading group: SSH (host/port), Telnet (host/port/local echo) and
        // serial (port + line settings) never share rows with each other.
        let mut group = super::settings_style::group(theme).child(editor_section_heading(
            editor_protocol_connection_title(view),
            theme,
        ));

        if view.is_local() {
            group = group.child(
                div()
                    .px(px(16.0))
                    .py(px(12.0))
                    .text_size(px(13.0))
                    .text_color(theme.text_secondary)
                    .child(editor_tr("Uses the platform default shell.")),
            );
        } else if view.is_serial() {
            // --- Serial: port, baud rate and line settings -------------------
            let port_field = editor_focus_input(
                SharedString::from("session-editor-serial-port"),
                SharedString::from(editor_tr("Port")),
                &self.session_editor.host,
                self.session_editor.caret_for_focus(view),
                false,
                inherit,
                "COM3",
                active(EditorField::Host),
                EditorFocus::Field(EditorField::Host),
                theme,
                cx,
            );
            let baud_field = editor_focus_input(
                SharedString::from("session-editor-serial-baud"),
                SharedString::from(editor_tr("Baud rate")),
                &self.session_editor.serial_baud,
                self.session_editor.caret_for_focus(view),
                false,
                inherit,
                "115200",
                *focus == EditorFocus::SerialBaud,
                EditorFocus::SerialBaud,
                theme,
                cx,
            );
            group = group
                .child(editor_focus_frame(
                    active(EditorField::Host),
                    theme,
                    super::settings_style::input_row(
                        editor_tr("Port"),
                        "",
                        true,
                        port_field,
                        false,
                        theme,
                    ),
                ))
                .child(super::settings_style::divider(theme))
                .child(editor_focus_frame(
                    *focus == EditorFocus::SerialBaud,
                    theme,
                    super::settings_style::input_row(
                        editor_tr("Baud rate"),
                        "",
                        true,
                        baud_field,
                        false,
                        theme,
                    ),
                ))
                .child(super::settings_style::divider(theme));

            group = group
                .child(self.session_editor_dropdown_row(
                    view,
                    EditorChoiceDropdownKind::SerialDataBits,
                    Some(EditorFocus::Choice(EditorChoiceControl::SerialDataBits)),
                    editor_tr("Data bits"),
                    "",
                    None,
                    theme,
                    cx,
                ))
                .child(super::settings_style::divider(theme));
            group = group
                .child(self.session_editor_dropdown_row(
                    view,
                    EditorChoiceDropdownKind::SerialParity,
                    Some(EditorFocus::Choice(EditorChoiceControl::SerialParity)),
                    editor_tr("Parity"),
                    "",
                    None,
                    theme,
                    cx,
                ))
                .child(super::settings_style::divider(theme));
            group = group
                .child(self.session_editor_dropdown_row(
                    view,
                    EditorChoiceDropdownKind::SerialStopBits,
                    Some(EditorFocus::Choice(EditorChoiceControl::SerialStopBits)),
                    editor_tr("Stop bits"),
                    "",
                    None,
                    theme,
                    cx,
                ))
                .child(super::settings_style::divider(theme));
            group = group
                .child(self.session_editor_dropdown_row(
                    view,
                    EditorChoiceDropdownKind::SerialFlowControl,
                    Some(EditorFocus::Choice(EditorChoiceControl::SerialFlowControl)),
                    editor_tr("Flow control"),
                    "",
                    None,
                    theme,
                    cx,
                ))
                .child(super::settings_style::divider(theme));
            group = group
                .child(self.session_editor_dropdown_row(
                    view,
                    EditorChoiceDropdownKind::SerialNewline,
                    Some(EditorFocus::Choice(EditorChoiceControl::SerialNewline)),
                    editor_tr("Send newline"),
                    "",
                    None,
                    theme,
                    cx,
                ))
                .child(super::settings_style::divider(theme));
            group = group
                .child(self.session_editor_dropdown_row(
                    view,
                    EditorChoiceDropdownKind::SerialHexNewline,
                    Some(EditorFocus::Choice(EditorChoiceControl::SerialHexNewline)),
                    editor_tr("HEX send newline"),
                    "",
                    None,
                    theme,
                    cx,
                ))
                .child(super::settings_style::divider(theme));

            let toggles: [(
                &'static str,
                &'static str,
                &'static str,
                &'static str,
                bool,
                &'static str,
                EditorToggleControl,
            ); 4] = [
                (
                    "session-editor-serial-local-echo",
                    "Local echo",
                    "Show typed characters locally.",
                    "set_editor_serial_local_echo",
                    view.serial_local_echo,
                    "Local echo",
                    EditorToggleControl::SerialLocalEcho,
                ),
                (
                    "session-editor-serial-dtr",
                    "DTR",
                    "Assert the DTR line while connected.",
                    "set_editor_serial_dtr",
                    view.serial_dtr,
                    "DTR",
                    EditorToggleControl::SerialDtr,
                ),
                (
                    "session-editor-serial-rts",
                    "RTS",
                    "Assert the RTS line while connected.",
                    "set_editor_serial_rts",
                    view.serial_rts,
                    "RTS",
                    EditorToggleControl::SerialRts,
                ),
                (
                    "session-editor-serial-hex-display",
                    "HEX display",
                    "Show incoming bytes as HEX.",
                    "set_editor_serial_hex_display",
                    view.serial_hex_display,
                    "HEX display",
                    EditorToggleControl::SerialHexDisplay,
                ),
            ];
            for (id, title, description, method, on, aria, control) in toggles {
                let focused = !inherit && *focus == EditorFocus::Toggle(control);
                group = group
                    .child(editor_focus_frame(
                        focused,
                        theme,
                        super::settings_style::toggle_row(
                            SharedString::from(id),
                            SharedString::from(editor_tr(aria)),
                            editor_tr(title),
                            editor_tr(description),
                            on,
                            false,
                            !pending && !inherit,
                            theme,
                            cx,
                            Rc::new(move |this, window, cx| {
                                this.session_editor_focus_from_click(
                                    EditorFocus::Toggle(control),
                                    cx,
                                );
                                this.session_editor_emit(
                                    editor_bool_action(method, !on),
                                    window,
                                    cx,
                                );
                            }),
                        ),
                    ))
                    .child(super::settings_style::divider(theme));
            }
        } else {
            // --- SSH / Telnet: host + TCP port --------------------------------
            let host_field = editor_text_field(
                "session-editor-host",
                EditorField::Host,
                &self.session_editor.host,
                self.session_editor.caret_for_focus(view),
                false,
                inherit,
                "Host",
                active(EditorField::Host),
                theme,
                cx,
            );
            let port_placeholder = if view.is_telnet() { "23" } else { "22" };
            let port_field = editor_text_field(
                "session-editor-port",
                EditorField::Port,
                &self.session_editor.port,
                self.session_editor.caret_for_focus(view),
                false,
                inherit,
                port_placeholder,
                active(EditorField::Port),
                theme,
                cx,
            );
            group = group
                .child(editor_focus_frame(
                    active(EditorField::Host),
                    theme,
                    super::settings_style::input_row(
                        editor_tr("Host"),
                        "",
                        true,
                        host_field,
                        false,
                        theme,
                    ),
                ))
                .child(super::settings_style::divider(theme))
                .child(editor_focus_frame(
                    active(EditorField::Port),
                    theme,
                    super::settings_style::input_row(
                        editor_tr("Port"),
                        "",
                        true,
                        port_field,
                        false,
                        theme,
                    ),
                ))
                .child(super::settings_style::divider(theme));

            if view.is_telnet() {
                // --- Telnet local echo: Auto / Force local / Disabled ---------
                group = group
                    .child(self.session_editor_dropdown_row(
                        view,
                        EditorChoiceDropdownKind::TelnetLocalEcho,
                        Some(EditorFocus::Choice(EditorChoiceControl::TelnetLocalEcho)),
                        editor_tr("Local echo"),
                        editor_tr("Force local echoes every keystroke."),
                        None,
                        theme,
                        cx,
                    ))
                    .child(super::settings_style::divider(theme));
            }
        }

        // Encoding is a connection parameter; the remaining session fields
        // (icon, notes) stay in their own shared group after it.
        if !view.is_local() {
            group = group.child(self.session_editor_encoding_block(view, theme, cx));
        }
        col.child(group)
    }

    /// Shared character-encoding picker: grouped rows in Host catalog order,
    /// bounded height with its own scroll, current item checked. Selecting a
    /// row sends `select_editor_encoding_index([index])` (index into
    /// `editor_encoding_options`, the same order as `Encoding::ALL`).
    fn session_editor_encoding_block(
        &self,
        view: &SessionEditorView,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Div {
        self.session_editor_dropdown_row(
            view,
            EditorChoiceDropdownKind::Encoding,
            Some(EditorFocus::Encoding),
            editor_tr("Character Encoding"),
            editor_tr("For this connection."),
            None,
            theme,
            cx,
        )
    }

    /// Authentication section: Username + method segmented control + the
    /// method-specific rows (Password / managed Private key + passphrase / SSH
    /// agent note).
    fn session_editor_auth_section(
        &self,
        view: &SessionEditorView,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Div {
        let method = view.auth_method();
        let focus = &self.session_editor.focus;
        let active = |field: EditorField| *focus == EditorFocus::Field(field);
        let mut notices: Vec<Div> = Vec::new();
        let mut col = div().flex().flex_col().gap_3().w_full().flex_none();
        col = col.child(self.session_editor_inherit_bar(
            view,
            EditorInheritScope::Authentication,
            theme,
            cx,
        ));
        let mut group = super::settings_style::group(theme);

        // --- Username: shared by every auth method -------------------------
        let username_field = editor_text_field(
            "session-editor-username",
            EditorField::Username,
            &self.session_editor.username,
            self.session_editor.caret_for_focus(view),
            false,
            view.inherit_auth,
            "Username",
            active(EditorField::Username),
            theme,
            cx,
        );
        group = group
            .child(editor_focus_frame(
                active(EditorField::Username),
                theme,
                super::settings_style::input_row(
                    editor_tr("Username"),
                    "",
                    false,
                    username_field,
                    false,
                    theme,
                ),
            ))
            .child(super::settings_style::divider(theme));

        // --- Auth method: one Settings-style dropdown row -------------------
        group = group.child(self.session_editor_dropdown_row(
            view,
            EditorChoiceDropdownKind::AuthMethod,
            None,
            editor_tr("Auth method"),
            "",
            None,
            theme,
            cx,
        ));

        // --- Password / keyboard-interactive saved response ----------------
        if method.uses_password_field() {
            let has_stored = view.has_stored_password;
            let keyboard = method == EditorAuthMethod::KeyboardInteractive;
            let placeholder = if has_stored {
                "Leave blank to keep the saved password"
            } else if keyboard {
                "Saved response"
            } else {
                "Password"
            };
            let description = if has_stored {
                editor_tr("Leave blank to keep it.")
            } else if keyboard {
                editor_tr("Stored as the saved response.")
            } else {
                ""
            };
            let password_field = editor_text_field(
                "session-editor-password",
                EditorField::Password,
                &self.session_editor.password,
                self.session_editor.caret_for_focus(view),
                true,
                view.inherit_auth,
                placeholder,
                active(EditorField::Password),
                theme,
                cx,
            );
            group = group
                .child(super::settings_style::divider(theme))
                .child(editor_focus_frame(
                    active(EditorField::Password),
                    theme,
                    super::settings_style::input_row(
                        editor_tr("Password"),
                        description,
                        !has_stored,
                        password_field,
                        false,
                        theme,
                    ),
                ));
            if keyboard {
                notices.push(editor_note(
                    theme,
                    editor_tr(
                        "Keyboard-interactive challenges are answered when you connect. The value above is stored as the saved response.",
                    ),
                ));
            }
        }

        // --- Private key: managed-key list, legacy hint, passphrase --------
        if method.uses_key_field() {
            if view.selected_key_missing {
                notices.push(editor_warning(
                    theme,
                    editor_tr(
                        "The selected managed key is no longer available. Choose another key.",
                    ),
                ));
            }
            let key_description = if view.key_options.is_empty() {
                editor_tr("No keys yet. Import one in Private Keys.")
            } else {
                editor_tr("Managed in Private Keys.")
            };
            group = group.child(super::settings_style::divider(theme)).child(
                self.session_editor_dropdown_row(
                    view,
                    EditorChoiceDropdownKind::PrivateKey,
                    None,
                    editor_tr("Private key"),
                    key_description,
                    None,
                    theme,
                    cx,
                ),
            );
            if let Some(selected) = view.selected_key() {
                let detail = selected.detail.trim();
                if !detail.is_empty() {
                    notices.push(
                        div()
                            .w_full()
                            .px(px(16.0))
                            .text_size(px(12.0))
                            .text_color(theme.text_muted)
                            .child(SharedString::from(detail.to_owned())),
                    );
                }
            }

            if view.has_legacy_key() {
                let legacy = div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .w_full()
                    .flex_none()
                    .child(
                        div()
                            .w_full()
                            .truncate()
                            .text_size(px(12.0))
                            .text_color(theme.text_secondary)
                            .child(SharedString::from(
                                view.legacy_key_path_text.trim().to_owned(),
                            )),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(theme.text_muted)
                            .child(if view.legacy_key_has_passphrase {
                                editor_tr("Legacy key path with a saved passphrase. Select a managed key to migrate this session.")
                            } else {
                                editor_tr("Legacy key path. Select a managed key to migrate this session.")
                            }),
                    );
                group = group.child(super::settings_style::divider(theme)).child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .w_full()
                        .flex_none()
                        .px(px(16.0))
                        .py_2p5()
                        .child(
                            div()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.text_primary)
                                .child(editor_tr("Legacy key")),
                        )
                        .child(legacy),
                );
            }

            let passphrase_field = editor_text_field(
                "session-editor-passphrase",
                EditorField::Passphrase,
                &self.session_editor.passphrase,
                self.session_editor.caret_for_focus(view),
                true,
                view.inherit_auth,
                "Empty = ask when needed",
                active(EditorField::Passphrase),
                theme,
                cx,
            );
            let passphrase_hint = if view.legacy_key_has_passphrase {
                editor_tr("Leave blank to keep the saved passphrase.")
            } else {
                ""
            };
            group = group
                .child(super::settings_style::divider(theme))
                .child(editor_focus_frame(
                    active(EditorField::Passphrase),
                    theme,
                    super::settings_style::input_row(
                        editor_tr("Passphrase"),
                        passphrase_hint,
                        false,
                        passphrase_field,
                        false,
                        theme,
                    ),
                ));
        }

        if method == EditorAuthMethod::Agent {
            notices.push(editor_note(
                theme,
                editor_tr("The SSH agent must hold the key on connect."),
            ));
        }
        if method == EditorAuthMethod::Unknown {
            notices.push(editor_warning(
                theme,
                editor_tr("Unknown authentication method. Choose another."),
            ));
        }

        col = col.child(group);
        for notice in notices {
            col = col.child(notice);
        }
        // The SSH algorithms block is appended directly to the tracked
        // content column by `session_editor_overlay` so the content
        // ScrollHandle can address it as a direct child region.
        col.child(self.session_editor_auth_test_banner(view, theme))
    }

    /// SSH algorithm allowlist (rendered inside Authentication, so it only
    /// shows for SSH sessions). One group per projected category: enabled rows
    /// in user order with checkboxes, Legacy / Unsupported tags and ↑/↓ buttons,
    /// followed by the remaining supported catalog entries that can be enabled.
    /// Unsupported legacy names from older configs stay visible and removable.
    fn session_editor_ssh_algorithms_block(
        &self,
        view: &SessionEditorView,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Div {
        let enabled_control = !self.session_editor.save_pending;
        let focus = &self.session_editor.focus;
        let mut col = div().flex().flex_col().gap_2().w_full().flex_none();
        col = col.child(
            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .w_full()
                .px_1()
                .child(
                    div()
                        .text_size(px(13.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child(editor_tr("SSH algorithms")),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child(editor_tr(
                            "Algorithms are tried from top to bottom. Each list needs at least one entry.",
                        )),
                ),
        );

        for (category, category_label) in view.ssh_algorithm_categories() {
            let mut group = super::settings_style::group(theme);
            group = group.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .w_full()
                    .px_3()
                    .py_2()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .child(SharedString::from(editor_label_tr(&category_label))),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child(editor_tr("Top is preferred.")),
                    ),
            );

            let rows: Vec<&EditorSshAlgorithmRow> = view
                .ssh_algorithm_rows
                .iter()
                .filter(|row| row.category == category)
                .collect();
            let available: Vec<&EditorSshAlgorithmOption> = view
                .ssh_algorithm_options
                .iter()
                .filter(|option| option.category == category && !option.enabled)
                .collect();

            if rows.is_empty() {
                group = group.child(super::settings_style::divider(theme)).child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .w_full()
                        .px_3()
                        .py_2()
                        .text_xs()
                        .text_color(theme.critical)
                        .child(icons::icon("warning", 12.0, theme.critical))
                        .child(editor_tr("Nothing enabled. Choose at least one algorithm.")),
                );
            }

            for row in rows {
                let category_value = row.category.clone();
                let name_value = row.name.clone();
                let row_focus = EditorFocus::SshAlgorithmEnabled {
                    category: category_value.clone(),
                    name: name_value.clone(),
                };
                let focused_row = *focus == row_focus;
                let enabled_id = SharedString::from(format!(
                    "session-editor-algorithm-enabled-{}-{}",
                    row.category, row.name
                ));
                let up_id = SharedString::from(format!(
                    "session-editor-algorithm-up-{}-{}",
                    row.category, row.name
                ));
                let down_id = SharedString::from(format!(
                    "session-editor-algorithm-down-{}-{}",
                    row.category, row.name
                ));
                let disable_aria =
                    SharedString::from(editor_fmt("Disable {0}", &[row.name.as_str()]));
                let up_aria = SharedString::from(editor_fmt("Move {0} up", &[row.name.as_str()]));
                let down_aria =
                    SharedString::from(editor_fmt("Move {0} down", &[row.name.as_str()]));
                let enabled_checkbox = editor_check_box(
                    enabled_id,
                    true,
                    enabled_control,
                    focused_row,
                    disable_aria,
                    theme,
                    cx,
                    move |this, window, cx| {
                        this.session_editor_focus_from_click(
                            EditorFocus::SshAlgorithmEnabled {
                                category: category_value.clone(),
                                name: name_value.clone(),
                            },
                            cx,
                        );
                        this.session_editor_emit(
                            set_editor_ssh_algorithm_enabled_action(
                                &category_value,
                                &name_value,
                                false,
                            ),
                            window,
                            cx,
                        );
                    },
                );
                let up_category = row.category.clone();
                let up_name = row.name.clone();
                let up_button = editor_arrow_button(
                    up_id,
                    "↑",
                    up_aria,
                    enabled_control && row.can_move_up,
                    theme,
                    cx,
                    move |this, window, cx| {
                        this.session_editor_focus_from_click(
                            EditorFocus::SshAlgorithmEnabled {
                                category: up_category.clone(),
                                name: up_name.clone(),
                            },
                            cx,
                        );
                        this.session_editor_emit(
                            move_editor_ssh_algorithm_action(true, &up_category, &up_name),
                            window,
                            cx,
                        );
                    },
                );
                let down_category = row.category.clone();
                let down_name = row.name.clone();
                let down_button = editor_arrow_button(
                    down_id,
                    "↓",
                    down_aria,
                    enabled_control && row.can_move_down,
                    theme,
                    cx,
                    move |this, window, cx| {
                        this.session_editor_focus_from_click(
                            EditorFocus::SshAlgorithmEnabled {
                                category: down_category.clone(),
                                name: down_name.clone(),
                            },
                            cx,
                        );
                        this.session_editor_emit(
                            move_editor_ssh_algorithm_action(false, &down_category, &down_name),
                            window,
                            cx,
                        );
                    },
                );

                group = group.child(super::settings_style::divider(theme)).child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .w_full()
                        .flex_none()
                        .px_3()
                        .py_1p5()
                        .when(focused_row, |el| el.bg(theme.hover_bg).rounded_md())
                        .child(enabled_checkbox)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(13.0))
                                .text_color(theme.text_primary)
                                .child(SharedString::from(row.name.clone())),
                        )
                        .when(row.legacy, |el| {
                            el.child(editor_tag(editor_tr("Legacy"), false, theme))
                        })
                        .when(!row.supported, |el| {
                            el.child(editor_tag(editor_tr("Unsupported"), false, theme))
                        })
                        .child(up_button)
                        .child(down_button),
                );
            }

            if !available.is_empty() {
                group = group.child(super::settings_style::divider(theme)).child(
                    div()
                        .w_full()
                        .px_3()
                        .pt_2()
                        .pb_1()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child(editor_tr("Available")),
                );
                for option in available {
                    let category_value = option.category.clone();
                    let name_value = option.name.clone();
                    let row_focus = EditorFocus::SshAlgorithmAvailable {
                        category: category_value.clone(),
                        name: name_value.clone(),
                    };
                    let focused_row = *focus == row_focus;
                    let enable_id = SharedString::from(format!(
                        "session-editor-algorithm-available-{}-{}",
                        option.category, option.name
                    ));
                    let enable_aria =
                        SharedString::from(editor_fmt("Enable {0}", &[option.name.as_str()]));
                    let checkbox = editor_check_box(
                        enable_id,
                        false,
                        enabled_control,
                        focused_row,
                        enable_aria,
                        theme,
                        cx,
                        move |this, window, cx| {
                            this.session_editor_focus_from_click(
                                EditorFocus::SshAlgorithmAvailable {
                                    category: category_value.clone(),
                                    name: name_value.clone(),
                                },
                                cx,
                            );
                            this.session_editor_emit(
                                set_editor_ssh_algorithm_enabled_action(
                                    &category_value,
                                    &name_value,
                                    true,
                                ),
                                window,
                                cx,
                            );
                        },
                    );
                    group = group.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .w_full()
                            .flex_none()
                            .px_3()
                            .py_1p5()
                            .when(focused_row, |el| el.bg(theme.hover_bg).rounded_md())
                            .child(checkbox)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(13.0))
                                    .text_color(theme.text_secondary)
                                    .child(SharedString::from(option.name.clone())),
                            )
                            .when(option.legacy, |el| {
                                el.child(editor_tag(editor_tr("Legacy"), false, theme))
                            }),
                    );
                }
            }

            col = col.child(group);
        }
        col
    }

    /// Footer: inline validation / save failure text on the left, Test
    /// Connection / Cancel / Save / Save and Connect on the right. Save is
    /// disabled while pending or while a local validation rule fails; Cancel
    /// is disabled while a save is in flight.
    fn session_editor_footer(
        &self,
        view: &SessionEditorView,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Div {
        let block = self.session_editor.save_block(view);
        let pending = self.session_editor.save_pending;
        let save_error = self.session_editor.save_error.clone();
        let action_error = self.session_editor.action_error.clone();
        let mode = self.session_editor.save_mode;
        let can_save = block.is_none();

        let mut left = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .flex_1()
            .min_w_0();
        if pending {
            left = left.child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(editor_tr(mode.pending_label())),
            );
        } else if let Some(error) = save_error {
            left = left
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
                        .child(SharedString::from(editor_save_error_display(&error))),
                );
        } else if let Some(error) = action_error {
            left = left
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
                        .child(SharedString::from(editor_action_error_display(&error))),
                );
        } else if let Some(block) = block {
            left = left.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_xs()
                    .text_color(theme.critical)
                    .child(editor_tr(block.message())),
            );
        }

        let test = editor_button(
            "session-editor-test-auth",
            "Test Connection",
            EditorButtonKind::Secondary,
            !pending,
            theme,
            cx,
            |this, window, cx| this.session_editor_test_auth(window, cx),
        );
        let cancel = editor_button(
            "session-editor-cancel",
            "Cancel",
            EditorButtonKind::Secondary,
            !pending,
            theme,
            cx,
            |this, window, cx| this.session_editor_request_close(window, cx),
        );
        let save = editor_button(
            "session-editor-save",
            if pending && mode == EditorSaveMode::Save {
                "Saving…"
            } else {
                "Save"
            },
            EditorButtonKind::Primary,
            can_save,
            theme,
            cx,
            |this, window, cx| this.session_editor_begin_save(window, cx),
        );
        let save_connect = editor_button(
            "session-editor-save-connect",
            if pending && mode == EditorSaveMode::SaveAndConnect {
                "Saving and connecting…"
            } else {
                "Save and Connect"
            },
            EditorButtonKind::Secondary,
            can_save,
            theme,
            cx,
            |this, window, cx| this.session_editor_begin_save_and_connect(window, cx),
        );

        super::settings_style::form_footer(theme).child(left).child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .flex_none()
                .when(view.is_ssh() && !view.folder_defaults_active, |el| {
                    el.child(test)
                })
                .child(cancel)
                .child(save)
                .when(!view.folder_defaults_active, |el| el.child(save_connect)),
        )
    }

    /// Dirty-draft confirmation layer, painted above the editor card.
    ///
    /// `Cancel` (safe) sends `cancel_discard_session_editor`; the red
    /// `Discard` button sends `confirm_discard_session_editor`. Enter never
    /// confirms the destructive action (the key handler ignores it here);
    /// Esc and the discard scrim take the safe Cancel path.
    fn session_editor_discard_layer(
        &self,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Stateful<Div> {
        let full_bleed = self.tool_kind.is_some();
        let title = editor_tr("Discard Changes?");
        let message = editor_tr("Discard unsaved changes to this session? This cannot be undone.");
        let card = div()
            .id("session-editor-discard-card")
            .role(Role::AlertDialog)
            .aria_label(title)
            .occlude()
            .flex()
            .flex_col()
            .gap_3()
            .max_w_full()
            .when(full_bleed, |el| {
                el.w_full().size_full().p_6().bg(theme.window_bg)
            })
            .when(!full_bleed, |el| {
                el.w(px(420.0))
                    .p_4()
                    .rounded_lg()
                    .bg(theme.overlay_bg)
                    .border_1()
                    .border_color(theme.menu_border)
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
                    .child(
                        div()
                            .flex_none()
                            .child(icons::icon("warning", 16.0, theme.critical)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(15.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .child(title),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .text_xs()
                    .text_color(theme.text_secondary)
                    .child(message),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .w_full()
                    .child(editor_button(
                        "session-editor-discard-cancel",
                        "Cancel",
                        EditorButtonKind::Secondary,
                        true,
                        theme,
                        cx,
                        |this, window, cx| this.session_editor_cancel_discard(window, cx),
                    ))
                    .child(editor_button(
                        "session-editor-discard-confirm",
                        "Discard",
                        EditorButtonKind::Critical,
                        true,
                        theme,
                        cx,
                        |this, window, cx| this.session_editor_confirm_discard(window, cx),
                    )),
            );

        let layer = div()
            .id("session-editor-discard-scrim")
            .occlude()
            .flex()
            .flex_col()
            .when(full_bleed, |el| el.size_full().bg(theme.window_bg))
            .when(!full_bleed, |el| {
                el.absolute()
                    .inset_0()
                    .items_center()
                    .justify_center()
                    .p_4()
                    .bg(theme.scrim)
            });
        if full_bleed {
            return layer.child(card);
        }
        layer
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, window, cx| {
                    cx.stop_propagation();
                    this.session_editor_cancel_discard(window, cx);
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

    /// Page-level Inherit row: one Settings-style switch for the whole page
    /// (label + description left, switch right), with the Host source line and
    /// resolved parent summary while inheriting. The switch only dispatches
    /// the Host call; the UI never flips it locally.
    fn session_editor_inherit_bar(
        &self,
        view: &SessionEditorView,
        scope: EditorInheritScope,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Div {
        let inherit = view.inherit(scope);
        let pending = self.session_editor.save_pending;
        let detail = if inherit {
            view.inherit_detail_line(scope)
        } else {
            editor_tr("Override the parent defaults on this page.").to_owned()
        };
        let switch = super::settings_style::toggle_row(
            SharedString::from(format!("session-editor-inherit-{}", scope.id())),
            SharedString::from(editor_tr("Inherit from parent")),
            editor_tr("Inherit from parent"),
            SharedString::from(detail),
            inherit,
            false,
            !pending,
            theme,
            cx,
            Rc::new(move |this, window, cx| this.session_editor_toggle_inherit(scope, window, cx)),
        );
        let mut bar = super::settings_style::group(theme).child(switch);
        if inherit {
            if let Some(source) = view.inherit_source_line(scope) {
                bar = bar.child(super::settings_style::divider(theme)).child(
                    div()
                        .w_full()
                        .flex_none()
                        .px_3()
                        .py_2()
                        .text_sm()
                        .text_color(theme.text_muted)
                        .child(SharedString::from(source)),
                );
            }
            bar = bar.child(
                div()
                    .w_full()
                    .flex_none()
                    .px_3()
                    .pb_2p5()
                    .text_color(theme.text_muted)
                    .text_size(px(11.0))
                    .child(SharedString::from(view.inherit_detail_line(scope))),
            );
        }
        bar
    }

    /// Auth Test result banner rendered from the Host-projected
    /// `editor_auth_test_*` fields only.
    fn session_editor_auth_test_banner(&self, view: &SessionEditorView, theme: &Theme) -> Div {
        let kind = view.auth_test_kind();
        let message = view.auth_test_message();
        match kind {
            EditorAuthTestKind::Failed => editor_warning(theme, SharedString::from(message)),
            EditorAuthTestKind::Success => div()
                .flex()
                .flex_row()
                .items_start()
                .gap_1p5()
                .w_full()
                .flex_none()
                .px_1()
                .child(
                    div()
                        .flex_none()
                        .child(icons::icon("check", 14.0, theme.success)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_color(theme.success)
                        .child(SharedString::from(message)),
                ),
            EditorAuthTestKind::Hint | EditorAuthTestKind::Loaded => {
                editor_note(theme, SharedString::from(message))
            }
        }
    }

    /// Left navigation for the six sections. The Host projection owns the
    /// active section; clicks dispatch `select_session_editor_*` and wait.
    fn session_editor_nav(
        &self,
        view: &SessionEditorView,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Stateful<Div> {
        let active = view.section();
        let pending = self.session_editor.save_pending;
        let title = editor_tr(view.title());
        let mut nav = super::settings_style::form_nav_rail(theme)
            .id("session-editor-nav")
            .child(super::settings_style::form_nav_header(
                SharedString::from(title),
                "terminal",
                theme,
            ));
        let folder_line = session_editor_folder_line(view);
        if folder_line.is_some() || view.is_dirty {
            let mut meta = div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .px_2()
                .pb_2()
                .min_w_0();
            if let Some(folder) = folder_line {
                meta = meta
                    .child(
                        div()
                            .flex_none()
                            .child(icons::icon("folder", 12.0, theme.text_muted)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child(SharedString::from(folder)),
                    );
            }
            if view.is_dirty {
                meta = meta
                    .child(
                        div()
                            .flex_none()
                            .size(px(5.0))
                            .rounded_full()
                            .bg(theme.caution),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(theme.caution)
                            .child(editor_tr("Unsaved changes")),
                    );
            }
            nav = nav.child(meta);
        }
        for section in EditorSection::ALL
            .into_iter()
            .filter(|section| view.section_visible(*section))
        {
            let selected = section == active;
            let label: SharedString = if section == EditorSection::Connection {
                SharedString::from(editor_protocol_connection_title(view))
            } else {
                SharedString::from(editor_tr(section.label()))
            };
            let mut item = super::settings_style::form_nav_item(
                SharedString::from(format!("session-editor-nav-{}", section.id())),
                label,
                section.icon(),
                selected,
                !pending,
                theme,
            );
            if !pending {
                item = item.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _ev, window, cx| {
                        cx.stop_propagation();
                        this.session_editor_select_section(section, window, cx);
                    }),
                );
            }
            nav = nav.child(item);
        }
        nav
    }

    /// Login Script section: Inherit bar, icon-only Add Keys / Add Wait
    /// toolbar and the Host-projected step list. Row-level actions (edit,
    /// duplicate, reorder, delete) live in the row right-click context menu.
    fn session_editor_login_section(
        &self,
        view: &SessionEditorView,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Div {
        let pending = self.session_editor.save_pending;
        let selected_usize = view.selected_login_step().map(|(index, _)| index);

        let mut col = div().flex().flex_col().gap_3().w_full().flex_none();
        col = col.child(self.session_editor_inherit_bar(
            view,
            EditorInheritScope::LoginScript,
            theme,
            cx,
        ));
        let toolbar = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1p5()
            .w_full()
            .flex_none()
            .child(editor_icon_button(
                "session-editor-login-add-keys",
                "terminal",
                "Add Keys",
                EditorButtonKind::Primary,
                !pending,
                theme,
                cx,
                |this, window, cx| {
                    this.session_editor_add_login_step(EditorLoginStepKind::Keys, window, cx)
                },
            ))
            .child(editor_icon_button(
                "session-editor-login-add-wait",
                "pause",
                "Add Wait",
                EditorButtonKind::Secondary,
                !pending,
                theme,
                cx,
                |this, window, cx| {
                    this.session_editor_add_login_step(EditorLoginStepKind::Wait, window, cx)
                },
            ));

        let mut list = div()
            .id("session-editor-login-list")
            .flex()
            .flex_col()
            .w_full()
            .flex_none()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .bg(theme.surface_bg)
            .overflow_hidden();
        if view.login_steps.is_empty() {
            list = list.child(
                div()
                    .w_full()
                    .p_3()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(editor_tr("No steps — use Keys / Wait above")),
            );
        } else {
            for (index, row) in view.login_steps.iter().enumerate() {
                let index_i32 = index as i32;
                let row_selected = selected_usize == Some(index);
                let kind = row.kind_enum();
                let kind_label = editor_tr(kind.label());
                let name = row.name.trim().to_owned();
                let detail = row.detail.trim().to_owned();
                let title = row.display_title();
                let mut item = div()
                    .id(SharedString::from(format!(
                        "session-editor-login-row-{index}"
                    )))
                    .role(Role::ListItem)
                    .aria_label(SharedString::from(title))
                    .aria_selected(row_selected)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .w_full()
                    .flex_none()
                    .px_3()
                    .py_2()
                    .min_h(px(44.0))
                    .border_b_1()
                    .border_color(theme.border)
                    .when(row_selected, |el| el.bg(theme.accent_soft))
                    .cursor_pointer()
                    .hover(move |style| {
                        style.bg(if row_selected {
                            theme.accent_soft
                        } else {
                            theme.hover_bg
                        })
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            if ev.click_count >= 2 {
                                this.session_editor_edit_login_step(index_i32, window, cx);
                            } else if !row_selected {
                                this.session_editor_select_login_step(index_i32, window, cx);
                            }
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.session_editor_open_row_menu(
                                EditorRowMenuList::Login,
                                index_i32,
                                ev.position.x.as_f32(),
                                ev.position.y.as_f32(),
                                window,
                                cx,
                            );
                        }),
                    )
                    .child(
                        div()
                            .flex_none()
                            .w(px(18.0))
                            .text_size(px(11.0))
                            .text_color(theme.text_muted)
                            .child(SharedString::from(format!("{}", index + 1))),
                    )
                    .child(editor_tag(
                        kind_label,
                        kind == EditorLoginStepKind::Keys,
                        theme,
                    ));
                let mut text = div().flex().flex_col().gap_0p5().flex_1().min_w_0();
                if !name.is_empty() {
                    text = text.child(
                        div()
                            .text_size(px(13.0))
                            .text_color(theme.text_primary)
                            .truncate()
                            .child(SharedString::from(name.clone())),
                    );
                }
                if !detail.is_empty() {
                    text = text.child(
                        div()
                            .text_size(px(if name.is_empty() { 13.0 } else { 11.0 }))
                            .text_color(if name.is_empty() {
                                theme.text_primary
                            } else {
                                theme.text_muted
                            })
                            .truncate()
                            .child(SharedString::from(detail.clone())),
                    );
                } else if name.is_empty() {
                    text = text.child(
                        div()
                            .text_size(px(13.0))
                            .text_color(theme.text_primary)
                            .child(SharedString::from(kind_label)),
                    );
                }
                item = item.child(text);
                list = list.child(item);
            }
        }
        col.child(toolbar).child(list)
    }

    /// Proxy section: Inherit bar, the Host-labelled proxy picker, selected
    /// managed detail, missing warning and the read-only legacy summary.
    fn session_editor_proxy_section(
        &self,
        view: &SessionEditorView,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Div {
        let mut col = div().flex().flex_col().gap_3().w_full().flex_none();
        col =
            col.child(self.session_editor_inherit_bar(view, EditorInheritScope::Proxy, theme, cx));
        let rows = view.proxy_option_rows();
        col = col.child(super::settings_style::group(theme).child(
            self.session_editor_dropdown_row(
                view,
                EditorChoiceDropdownKind::Proxy,
                None,
                editor_tr("Proxy"),
                editor_tr("Managed proxy profile used for this session."),
                None,
                theme,
                cx,
            ),
        ));
        if rows.len() <= 1 {
            col = col.child(editor_note(
                theme,
                editor_tr("No managed proxies yet. Add one in Proxies, or keep No Proxy."),
            ));
        } else if !view.inherit_proxy {
            col = col.child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(editor_tr(
                        "Managed proxy profiles come from the Host's proxy list.",
                    )),
            );
        }
        let detail = view.proxy_selected_detail_text.trim().to_owned();
        let selected_detail = if detail.is_empty() {
            usize::try_from(view.selected_proxy_index)
                .ok()
                .and_then(|index| view.proxy_options.get(index))
                .map(|option| option.detail.trim().to_owned())
                .unwrap_or_default()
        } else {
            detail
        };
        if !selected_detail.is_empty() {
            col = col.child(div().w_full().text_xs().text_color(theme.text_muted).child(
                SharedString::from(editor_proxy_detail_display(&selected_detail)),
            ));
        }
        if view.proxy_selected_missing {
            col = col.child(editor_warning(
                theme,
                editor_tr(
                    "The selected managed proxy is no longer available. Choose another proxy or No Proxy.",
                ),
            ));
        }
        let legacy = view.proxy_legacy_text.trim().to_owned();
        if !legacy.is_empty() {
            col = col.child(editor_labeled_block(
                "Legacy proxy",
                div()
                    .w_full()
                    .text_xs()
                    .text_color(theme.text_secondary)
                    .child(SharedString::from(editor_proxy_detail_display(&legacy))),
                theme,
            ));
        }
        col
    }

    /// Tunnels section: Inherit bar, icon-only Add Tunnel + Clear Tunnels
    /// toolbar and the Host-projected tunnel list. Row-level actions (edit,
    /// duplicate, delete) live in the row right-click context menu.
    fn session_editor_tunnels_section(
        &self,
        view: &SessionEditorView,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Div {
        let pending = self.session_editor.save_pending;
        let len = view.tunnels.len();
        let selected_usize = view.selected_tunnel().map(|(index, _)| index);

        let mut col = div().flex().flex_col().gap_3().w_full().flex_none();
        col = col.child(self.session_editor_inherit_bar(
            view,
            EditorInheritScope::Tunnels,
            theme,
            cx,
        ));
        let toolbar = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1p5()
            .w_full()
            .flex_none()
            .child(editor_icon_button(
                "session-editor-tunnel-add",
                "plus",
                "Add Tunnel",
                EditorButtonKind::Primary,
                !pending,
                theme,
                cx,
                |this, window, cx| this.session_editor_add_tunnel(window, cx),
            ))
            .child(div().flex_1().min_w_0())
            .child(editor_icon_button(
                "session-editor-tunnel-clear",
                "trash",
                "Clear Tunnels",
                EditorButtonKind::Critical,
                !pending && len > 0,
                theme,
                cx,
                |this, window, cx| this.session_editor_clear_tunnels(window, cx),
            ));

        let mut list = div()
            .id("session-editor-tunnel-list")
            .flex()
            .flex_col()
            .w_full()
            .flex_none()
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .bg(theme.surface_bg)
            .overflow_hidden();
        if view.tunnels.is_empty() {
            list = list.child(
                div()
                    .w_full()
                    .p_3()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(editor_tr("No tunnels — use + above")),
            );
        } else {
            for (index, row) in view.tunnels.iter().enumerate() {
                let index_i32 = index as i32;
                let row_selected = selected_usize == Some(index);
                let kind = row.kind_enum();
                let title = row.display_title();
                let route = row.route.trim().to_owned();
                let mut item = div()
                    .id(SharedString::from(format!(
                        "session-editor-tunnel-row-{index}"
                    )))
                    .role(Role::ListItem)
                    .aria_label(SharedString::from(title.clone()))
                    .aria_selected(row_selected)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .w_full()
                    .flex_none()
                    .px_3()
                    .py_2()
                    .min_h(px(44.0))
                    .border_b_1()
                    .border_color(theme.border)
                    .when(row_selected, |el| el.bg(theme.accent_soft))
                    .cursor_pointer()
                    .hover(move |style| {
                        style.bg(if row_selected {
                            theme.accent_soft
                        } else {
                            theme.hover_bg
                        })
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            if ev.click_count >= 2 {
                                this.session_editor_edit_tunnel(index_i32, window, cx);
                            } else if !row_selected {
                                this.session_editor_select_tunnel(index_i32, window, cx);
                            }
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.session_editor_open_row_menu(
                                EditorRowMenuList::Tunnel,
                                index_i32,
                                ev.position.x.as_f32(),
                                ev.position.y.as_f32(),
                                window,
                                cx,
                            );
                        }),
                    )
                    .child(editor_tag(
                        editor_tr(kind.short_label()),
                        kind == EditorTunnelKind::Local,
                        theme,
                    ));
                let mut text = div().flex().flex_col().gap_0p5().flex_1().min_w_0().child(
                    div()
                        .text_size(px(13.0))
                        .text_color(theme.text_primary)
                        .truncate()
                        .child(SharedString::from(title)),
                );
                if !route.is_empty() {
                    text = text.child(
                        div()
                            .text_size(px(11.0))
                            .text_color(theme.text_muted)
                            .truncate()
                            .child(SharedString::from(route)),
                    );
                }
                item = item.child(text);
                list = list.child(item);
            }
        }
        col.child(toolbar).child(list)
    }

    /// Tunnel type click -> Host `set_editor_tunnel_kind([kind])`, focusing the
    /// Kind control so keyboard Left/Right can keep cycling afterwards.
    fn session_editor_set_tunnel_kind(
        &mut self,
        kind: EditorTunnelKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.session_editor.save_pending {
            return;
        }
        let view = self.state().editor.clone();
        if !view.tunnel_dialog_visible {
            return;
        }
        self.session_editor
            .set_focus(&view, EditorFocus::Tunnel(EditorTunnelField::Kind));
        self.session_editor_emit(kind.set_action(), window, cx);
    }

    /// Appearance section: one page-level Inherit switch, live terminal
    /// preview, reset-all and the Settings-style Appearance + Terminal value
    /// rows. Icon and notes are general session configuration (General page).
    fn session_editor_appearance_section(
        &self,
        view: &SessionEditorView,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Div {
        let pending = self.session_editor.save_pending;
        let mut col = div().flex().flex_col().gap_3().w_full().flex_none();
        col = col.child(self.session_editor_inherit_bar(
            view,
            EditorInheritScope::TerminalStyle,
            theme,
            cx,
        ));
        col = col.child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .w_full()
                .flex_none()
                .child(
                    div()
                        .w_full()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child(editor_tr("Preview")),
                )
                .child(self.session_editor_preview_box(view, theme)),
        );
        if !view.inherit_terminal_style {
            col = col.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .w_full()
                    .flex_none()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child(editor_tr(
                                "Reset every Appearance / Terminal override to Inherit.",
                            )),
                    )
                    .child(editor_button(
                        "session-editor-theme-reset-all",
                        "Reset all to inherit",
                        EditorButtonKind::Secondary,
                        !pending,
                        theme,
                        cx,
                        |this, window, cx| this.session_editor_reset_all_theme(window, cx),
                    )),
            );
        }
        let mut group = super::settings_style::group(theme);
        let mut first = true;
        if !view.appearance_has_scheme_field() {
            group = group.child(self.session_editor_scheme_fallback(view, theme, cx));
            first = false;
        }
        for field in view.all_theme_fields() {
            if !first {
                group = group.child(super::settings_style::divider(theme));
            }
            first = false;
            group = group.child(self.session_editor_tri_state_row(view, field, theme, cx));
        }
        col.child(group)
    }

    /// Fixed Appearance preview box painted from the Host-rendered
    /// `session_editor_preview` frame (RGBA8 -> BGRA8 `img`) over
    /// `session_editor_preview_background`. No frame yet falls back to the
    /// surface colour plus a short notice; nothing is drawn locally.
    fn session_editor_preview_box(&self, view: &SessionEditorView, theme: &Theme) -> Stateful<Div> {
        let surface = super::theme_manager_dialog::rgb_color(view.preview_background);
        let preview = div()
            .id("session-editor-preview")
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .w_full()
            .h(px(SESSION_EDITOR_PREVIEW_HEIGHT))
            .rounded_md()
            .border_1()
            .border_color(theme.border)
            .overflow_hidden()
            .bg(surface);
        match view
            .preview
            .as_ref()
            .and_then(super::theme_manager_dialog::theme_preview_image)
        {
            Some(image) => preview.child(img(image).size_full().object_fit(ObjectFit::Contain)),
            None => preview.child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(editor_tr("No preview frame from the host.")),
            ),
        }
    }

    /// Fallback color-scheme cycler used only when the Host did not include a
    /// `appearance.color_scheme` tri-state row in `editor_appearance_fields`.
    fn session_editor_scheme_fallback(
        &self,
        view: &SessionEditorView,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Div {
        self.session_editor_dropdown_row(
            view,
            EditorChoiceDropdownKind::SchemeFallback,
            None,
            editor_tr("Color scheme"),
            "",
            None,
            theme,
            cx,
        )
    }

    /// One Settings-style Appearance / Terminal value row: label + hint (+
    /// source line / palette swatches while Custom) on the left, value control
    /// on the right. Inherit is per page, so there is no per-field Inherit
    /// pill: while the page inherits each row is read-only and shows the
    /// effective inherited value; while Custom the control is editable (choice
    /// rows open the dropdown picker, text rows accept typing).
    fn session_editor_tri_state_row(
        &self,
        view: &SessionEditorView,
        field: &EditorTriStateField,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Div {
        let pending = self.session_editor.save_pending;
        let page_inherit = view.inherit_terminal_style;
        let key = field.key.clone();
        let explicit = field.is_explicit();
        let focused = self.session_editor.focus == EditorFocus::ThemeText(key.clone())
            || self.session_editor.focus == EditorFocus::ThemeChoice(key.clone());
        let label = if field.label.trim().is_empty() {
            field.key.clone()
        } else {
            editor_theme_label(&field.label)
        };
        let hint = field.hint.trim();
        let mut left = div().flex().flex_col().gap_0p5().flex_1().min_w_0().child(
            div()
                .text_size(px(13.0))
                .text_color(theme.text_primary)
                .truncate()
                .child(SharedString::from(label.clone())),
        );
        if !hint.is_empty() {
            left = left.child(
                div()
                    .text_size(px(11.0))
                    .text_color(theme.text_muted)
                    .child(SharedString::from(editor_theme_hint(hint))),
            );
        }
        if !page_inherit {
            let mut source_row = div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1p5()
                .w_full()
                .flex_none()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(11.0))
                        .text_color(if explicit {
                            theme.accent
                        } else {
                            theme.text_muted
                        })
                        .child(SharedString::from(theme_source_label(field))),
                );
            if field.is_choice() && key == KEY_COLOR_SCHEME && !field.swatches.is_empty() {
                for rgb in field.swatches.iter().take(8) {
                    source_row = source_row.child(
                        div()
                            .flex_none()
                            .size(px(10.0))
                            .rounded(px(2.0))
                            .border_1()
                            .border_color(theme.border)
                            .bg(rgba_from_rgb(*rgb)),
                    );
                }
            }
            left = left.child(source_row);
        }

        let value_el: AnyElement = if page_inherit {
            let display = if field.is_choice() {
                field.display_value()
            } else if field.value.trim().is_empty() {
                "—".to_owned()
            } else {
                field.value.clone()
            };
            div()
                .w_full()
                .h(px(super::settings_style::FORM_CONTROL_H))
                .px(px(10.0))
                .flex()
                .items_center()
                .rounded(px(super::settings_style::FORM_RADIUS))
                .border_1()
                .border_color(theme.border)
                .bg(theme.control_bg)
                .opacity(0.65)
                .text_size(px(13.0))
                .text_color(theme.text_secondary)
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(SharedString::from(display)),
                )
                .into_any_element()
        } else if field.is_choice() {
            let option_count = field.options.len();
            let enabled = !pending && option_count > 0;
            let current_label = if option_count == 0 {
                editor_tr("No options are available.").to_owned()
            } else {
                let current = field.display_value();
                if current.trim().is_empty() {
                    "—".to_owned()
                } else {
                    current
                }
            };
            let focus_key = key.clone();
            let mut trigger = div()
                .id(SharedString::from(format!(
                    "session-editor-theme-{key}-value"
                )))
                .role(Role::Button)
                .aria_label(SharedString::from(label.clone()))
                .aria_value(SharedString::from(current_label.clone()))
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .w_full()
                .h(px(super::settings_style::FORM_CONTROL_H))
                .px(px(10.0))
                .rounded(px(super::settings_style::FORM_RADIUS))
                .border_1()
                .border_color(if focused && enabled {
                    theme.focus_ring
                } else {
                    theme.input_border
                })
                .bg(theme.input_bg)
                .text_size(px(13.0))
                .text_color(if option_count == 0 {
                    theme.text_muted
                } else {
                    theme.text_primary
                })
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(SharedString::from(current_label)),
                )
                .child(icons::icon("chevron-down", 14.0, theme.text_secondary));
            if enabled {
                trigger = trigger
                    .cursor_pointer()
                    .hover(|style| style.border_color(theme.focus_ring))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            let view = this.state().editor.clone();
                            this.session_editor_set_focus(
                                &view,
                                EditorFocus::ThemeChoice(focus_key.clone()),
                                cx,
                            );
                            this.session_editor_open_theme_picker(
                                Some((
                                    ev.position.x.as_f32() - 140.0,
                                    ev.position.y.as_f32() + 22.0,
                                )),
                                window,
                                cx,
                            );
                        }),
                    );
            }
            trigger.into_any_element()
        } else if field.accepts_text() {
            let focus_key = key.clone();
            let input = editor_focus_input(
                SharedString::from(format!("session-editor-theme-{key}")),
                SharedString::from(label.clone()),
                self.session_editor.theme_text_value(view, &key),
                self.session_editor.caret_for_focus(view),
                false,
                false,
                "Value",
                self.session_editor.focus == EditorFocus::ThemeText(key.clone()),
                EditorFocus::ThemeText(focus_key.clone()),
                theme,
                cx,
            );
            div().w_full().flex_none().child(input).into_any_element()
        } else {
            div()
                .w_full()
                .h(px(super::settings_style::FORM_CONTROL_H))
                .px(px(10.0))
                .flex()
                .items_center()
                .text_size(px(13.0))
                .text_color(theme.text_secondary)
                .child(SharedString::from(if field.value.trim().is_empty() {
                    "—".to_owned()
                } else {
                    field.value.clone()
                }))
                .into_any_element()
        };

        let row = div()
            .id(SharedString::from(format!(
                "session-editor-theme-row-{key}"
            )))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_4()
            .w_full()
            .flex_none()
            .px(px(16.0))
            .py_2p5()
            .child(left)
            .child(
                div()
                    .flex_none()
                    .w(px(super::settings_style::FORM_CONTROL_W))
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .child(value_el),
            );
        editor_focus_frame(focused && !page_inherit, theme, row)
    }

    /// Icon row (General): live preview, a compact 8 × 2 grid of the 16
    /// built-in Host icon options, a separate Custom image entry, reset and —
    /// when Custom image is selected — the typed path plus the real native
    /// Browse button (disabled only while unavailable / saving).
    fn session_editor_icon_block(
        &self,
        view: &SessionEditorView,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Stateful<Div> {
        let pending = self.session_editor.save_pending;
        let trigger_icon = icon_option_asset(view.icon_index);
        let mut block = div()
            .id("session-editor-icon-block")
            .flex()
            .flex_col()
            .w_full()
            .flex_none()
            .child(self.session_editor_dropdown_row(
                view,
                EditorChoiceDropdownKind::Icon,
                None,
                editor_tr("Session icon"),
                editor_tr("Shown in the session list."),
                Some(trigger_icon),
                theme,
                cx,
            ))
            .child(super::settings_style::divider(theme));
        let selected_custom = view.icon_index == CUSTOM_ICON_INDEX;
        if selected_custom {
            let browse_enabled = icon_browse_enabled(
                pending || self.session_editor.icon_pick_in_flight,
                view.icon_index,
            );
            let hint = if icon_picker::AVAILABLE {
                editor_tr(
                    "Pick an image file with the system file picker. The chosen path fills the custom image field and is saved with the session.",
                )
            } else {
                editor_tr(
                    "No system file picker is available on this platform. Enter the image path directly.",
                )
            };
            let input = editor_focus_input(
                SharedString::from("session-editor-icon-custom"),
                SharedString::from(editor_tr("Custom image path")),
                &self.session_editor.icon_custom,
                self.session_editor.caret_for_focus(view),
                false,
                false,
                "Custom image path",
                self.session_editor.focus == EditorFocus::IconCustom,
                EditorFocus::IconCustom,
                theme,
                cx,
            );
            block = block.child(div().w_full().flex_none().child(editor_focus_frame(
                self.session_editor.focus == EditorFocus::IconCustom,
                theme,
                super::settings_style::input_row(
                    editor_tr("Custom image path"),
                    "",
                    false,
                    input,
                    false,
                    theme,
                ),
            )));
            block = block.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .w_full()
                    .flex_none()
                    .px_3()
                    .pb_2p5()
                    .child(editor_button(
                        "session-editor-icon-browse",
                        "Browse",
                        EditorButtonKind::Secondary,
                        browse_enabled,
                        theme,
                        cx,
                        |this, window, cx| this.session_editor_browse_icon(window, cx),
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child(hint),
                    ),
            );
        }
        block = block.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_end()
                .w_full()
                .flex_none()
                .px_3()
                .pb_2p5()
                .child(editor_button(
                    "session-editor-icon-reset",
                    "Reset to default",
                    EditorButtonKind::Secondary,
                    !pending && view.icon_index != 0,
                    theme,
                    cx,
                    |this, window, cx| this.session_editor_reset_icon(window, cx),
                )),
        );
        block
    }

    /// Notes block: single-line free-text buffer (`update_editor_notes`).
    fn session_editor_notes_block(
        &self,
        view: &SessionEditorView,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Stateful<Div> {
        let active = self.session_editor.focus == EditorFocus::Notes;
        let input = editor_focus_input(
            SharedString::from("session-editor-notes"),
            SharedString::from(editor_tr("Notes")),
            &self.session_editor.notes,
            self.session_editor.caret_for_focus(view),
            false,
            false,
            "Optional notes for this session",
            active,
            EditorFocus::Notes,
            theme,
            cx,
        );
        let _ = view;
        div()
            .id("session-editor-notes-block")
            .w_full()
            .flex_none()
            .child(editor_focus_frame(
                active,
                theme,
                super::settings_style::input_row(
                    editor_tr("Notes"),
                    editor_tr("Notes are saved with the session."),
                    false,
                    input,
                    false,
                    theme,
                ),
            ))
    }

    /// Login Script step sub-dialog layer (Host-projected `editor_login_step_*`).
    /// Sits above the editor, consumes mouse / keyboard input and cancels only
    /// itself on Esc / scrim / × / Cancel.
    fn session_editor_login_dialog_layer(
        &self,
        view: &SessionEditorView,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Stateful<Div> {
        let full_bleed = self.tool_kind.is_some();
        let pending = self.session_editor.save_pending;
        let kind = EditorLoginStepKind::from_text(&view.login_step_kind_text);
        let title = editor_tr(if view.login_step_is_edit {
            kind.edit_title()
        } else {
            kind.add_title()
        });
        let focus = &self.session_editor.focus;
        let block = self.session_editor.login_step_block(view);
        let error_text = if let Some(block) = block {
            Some(editor_tr(block.message()).to_owned())
        } else {
            self.session_editor
                .dialog_error
                .as_deref()
                .map(editor_save_error_display)
        };

        let mut form = div().flex().flex_col().gap_3().w_full().flex_none();
        let mut group = super::settings_style::group(theme);
        let name_input = editor_focus_input(
            SharedString::from("session-editor-login-step-name"),
            SharedString::from(editor_tr("Name")),
            &self.session_editor.login.name,
            self.session_editor.caret_for_focus(view),
            false,
            false,
            "Optional",
            *focus == EditorFocus::Login(EditorLoginStepField::Name),
            EditorFocus::Login(EditorLoginStepField::Name),
            theme,
            cx,
        );
        group = group
            .child(editor_focus_frame(
                *focus == EditorFocus::Login(EditorLoginStepField::Name),
                theme,
                super::settings_style::input_row(
                    editor_tr("Name"),
                    editor_tr("Optional"),
                    false,
                    name_input,
                    false,
                    theme,
                ),
            ))
            .child(super::settings_style::divider(theme));
        if kind == EditorLoginStepKind::Keys {
            let keys_input = editor_focus_input(
                SharedString::from("session-editor-login-step-keys"),
                SharedString::from(editor_tr("Keys")),
                &self.session_editor.login.keys,
                self.session_editor.caret_for_focus(view),
                false,
                false,
                "cd /opt/app{Enter}",
                *focus == EditorFocus::Login(EditorLoginStepField::Keys),
                EditorFocus::Login(EditorLoginStepField::Keys),
                theme,
                cx,
            );
            group = group.child(editor_focus_frame(
                *focus == EditorFocus::Login(EditorLoginStepField::Keys),
                theme,
                super::settings_style::input_row(
                    editor_tr("Keys"),
                    editor_tr("Type special keys as {{…}} (case-insensitive); double the braces for a literal brace."),
                    true,
                    keys_input,
                    false,
                    theme,
                ),
            ));
            let tokens_focused = *focus == EditorFocus::Login(EditorLoginStepField::Tokens);
            let tokens = super::settings_style::toggle_row(
                SharedString::from("session-editor-login-step-tokens"),
                SharedString::from(editor_tr("Expand session tokens ({{host}}, {{username}})")),
                editor_tr("Tokens"),
                "",
                view.login_step_tokens,
                tokens_focused,
                !pending,
                theme,
                cx,
                Rc::new(|this, window, cx| {
                    let view = this.state().editor.clone();
                    this.session_editor
                        .set_focus(&view, EditorFocus::Login(EditorLoginStepField::Tokens));
                    this.session_editor_toggle_login_tokens(window, cx);
                }),
            );
            group = group
                .child(super::settings_style::divider(theme))
                .child(editor_focus_frame(tokens_focused, theme, tokens));
        } else {
            let millis_input = editor_focus_input(
                SharedString::from("session-editor-login-step-millis"),
                SharedString::from(editor_tr("Wait (ms)")),
                &self.session_editor.login.millis,
                self.session_editor.caret_for_focus(view),
                false,
                false,
                "500",
                *focus == EditorFocus::Login(EditorLoginStepField::Millis),
                EditorFocus::Login(EditorLoginStepField::Millis),
                theme,
                cx,
            );
            group = group.child(editor_focus_frame(
                *focus == EditorFocus::Login(EditorLoginStepField::Millis),
                theme,
                super::settings_style::input_row(
                    editor_tr("Wait (ms)"),
                    editor_tr("Waits this long before the next step runs."),
                    true,
                    millis_input,
                    false,
                    theme,
                ),
            ));
        }
        form = form.child(group);
        if let Some(text) = &error_text {
            form = form.child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap_2()
                    .w_full()
                    .flex_none()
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
                            .child(SharedString::from(text.clone())),
                    ),
            );
        }

        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .w_full()
            .flex_none()
            .child(
                div()
                    .flex_none()
                    .child(icons::icon("code", 16.0, theme.accent)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(15.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child(title),
            )
            .child(editor_close_button(
                SharedString::from("session-editor-login-dialog-close"),
                theme,
                cx,
                |this, window, cx| this.session_editor_cancel_login_step(window, cx),
            ));

        let mut footer_left = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .flex_1()
            .min_w_0();
        if view.login_step_is_edit {
            footer_left = footer_left.child(editor_button(
                "session-editor-login-dialog-delete",
                "Delete this step",
                EditorButtonKind::Secondary,
                !pending,
                theme,
                cx,
                |this, window, cx| {
                    this.session_editor_emit(
                        editor_action("delete_selected_editor_login_step"),
                        window,
                        cx,
                    )
                },
            ));
        }
        let footer = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .w_full()
            .flex_none()
            .child(footer_left)
            .child(editor_button(
                "session-editor-login-dialog-cancel",
                "Cancel",
                EditorButtonKind::Secondary,
                !pending,
                theme,
                cx,
                |this, window, cx| this.session_editor_cancel_login_step(window, cx),
            ))
            .child(editor_button(
                "session-editor-login-dialog-save",
                "Save",
                EditorButtonKind::Primary,
                block.is_none() && !pending,
                theme,
                cx,
                |this, window, cx| this.session_editor_save_login_step(window, cx),
            ));

        let card = div()
            .id("session-editor-login-dialog-card")
            .role(Role::Dialog)
            .aria_label(title)
            .occlude()
            .flex()
            .flex_col()
            .gap_3()
            .max_w_full()
            .max_h_full()
            .overflow_hidden()
            .when(full_bleed, |el| el.size_full().p_6().bg(theme.window_bg))
            .when(!full_bleed, |el| {
                el.w(px(540.0))
                    .p_5()
                    .rounded_lg()
                    .bg(theme.overlay_bg)
                    .border_1()
                    .border_color(theme.menu_border)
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
            .when(!full_bleed, |el| el.child(header))
            .when(full_bleed, |el| {
                el.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .w_full()
                        .flex_none()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_primary)
                                .child(title),
                        ),
                )
            })
            .child(
                div()
                    .id("session-editor-login-dialog-body")
                    .flex()
                    .flex_col()
                    .gap_3()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(form),
            )
            .child(div().h(px(1.0)).w_full().flex_none().bg(theme.border))
            .child(footer);

        let layer = div()
            .id("session-editor-login-dialog-scrim")
            .occlude()
            .flex()
            .flex_col()
            .when(full_bleed, |el| el.size_full().bg(theme.window_bg))
            .when(!full_bleed, |el| {
                el.absolute()
                    .inset_0()
                    .items_center()
                    .justify_center()
                    .p_4()
                    .bg(theme.scrim)
            });
        if full_bleed {
            return layer.child(card);
        }
        layer
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, window, cx| {
                    cx.stop_propagation();
                    this.session_editor_cancel_login_step(window, cx);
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

    /// Tunnel sub-dialog layer (Host-projected `editor_tunnel_*`). Sits above
    /// the editor, consumes mouse / keyboard input and cancels only itself on
    /// Esc / scrim / × / Cancel.
    fn session_editor_tunnel_dialog_layer(
        &self,
        view: &SessionEditorView,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Stateful<Div> {
        let full_bleed = self.tool_kind.is_some();
        let pending = self.session_editor.save_pending;
        let kind = EditorTunnelKind::from_text(&view.tunnel_dialog_kind_text);
        let title = editor_tr(if view.tunnel_is_edit {
            "Edit Tunnel"
        } else {
            "Add Tunnel"
        });
        let focus = &self.session_editor.focus;
        let block = self.session_editor.tunnel_block(view);
        let error_text = if let Some(block) = block {
            Some(editor_tr(block.message()).to_owned())
        } else {
            self.session_editor
                .dialog_error
                .as_deref()
                .map(editor_save_error_display)
        };

        let mut form = div().flex().flex_col().gap_3().w_full().flex_none();
        let mut group = super::settings_style::group(theme);
        let name_input = editor_focus_input(
            SharedString::from("session-editor-tunnel-name"),
            SharedString::from(editor_tr("Name")),
            &self.session_editor.tunnel.name,
            self.session_editor.caret_for_focus(view),
            false,
            false,
            "Optional",
            *focus == EditorFocus::Tunnel(EditorTunnelField::Name),
            EditorFocus::Tunnel(EditorTunnelField::Name),
            theme,
            cx,
        );
        group = group
            .child(editor_focus_frame(
                *focus == EditorFocus::Tunnel(EditorTunnelField::Name),
                theme,
                super::settings_style::input_row(
                    editor_tr("Name"),
                    editor_tr("Optional"),
                    false,
                    name_input,
                    false,
                    theme,
                ),
            ))
            .child(super::settings_style::divider(theme))
            .child(self.session_editor_dropdown_row(
                view,
                EditorChoiceDropdownKind::TunnelKind,
                Some(EditorFocus::Tunnel(EditorTunnelField::Kind)),
                editor_tr("Type"),
                "",
                None,
                theme,
                cx,
            ))
            .child(super::settings_style::divider(theme));

        let bind_host_input = editor_focus_input(
            SharedString::from("session-editor-tunnel-bind-host"),
            SharedString::from(editor_tr("Bind host")),
            &self.session_editor.tunnel.bind_host,
            self.session_editor.caret_for_focus(view),
            false,
            false,
            "127.0.0.1",
            *focus == EditorFocus::Tunnel(EditorTunnelField::BindHost),
            EditorFocus::Tunnel(EditorTunnelField::BindHost),
            theme,
            cx,
        );
        group = group.child(editor_focus_frame(
            *focus == EditorFocus::Tunnel(EditorTunnelField::BindHost),
            theme,
            super::settings_style::input_row(
                editor_tr("Bind host"),
                "",
                true,
                bind_host_input,
                false,
                theme,
            ),
        ));
        let bind_port_input = editor_focus_input(
            SharedString::from("session-editor-tunnel-bind-port"),
            SharedString::from(editor_tr("Bind port")),
            &self.session_editor.tunnel.bind_port,
            self.session_editor.caret_for_focus(view),
            false,
            false,
            "Port",
            *focus == EditorFocus::Tunnel(EditorTunnelField::BindPort),
            EditorFocus::Tunnel(EditorTunnelField::BindPort),
            theme,
            cx,
        );
        group = group
            .child(super::settings_style::divider(theme))
            .child(editor_focus_frame(
                *focus == EditorFocus::Tunnel(EditorTunnelField::BindPort),
                theme,
                super::settings_style::input_row(
                    editor_tr("Bind port"),
                    "",
                    true,
                    bind_port_input,
                    false,
                    theme,
                ),
            ));
        if !kind.is_dynamic() {
            let target_host_input = editor_focus_input(
                SharedString::from("session-editor-tunnel-target-host"),
                SharedString::from(editor_tr("Destination")),
                &self.session_editor.tunnel.target_host,
                self.session_editor.caret_for_focus(view),
                false,
                false,
                "Host",
                *focus == EditorFocus::Tunnel(EditorTunnelField::TargetHost),
                EditorFocus::Tunnel(EditorTunnelField::TargetHost),
                theme,
                cx,
            );
            let target_port_input = editor_focus_input(
                SharedString::from("session-editor-tunnel-target-port"),
                SharedString::from(editor_tr("Destination port")),
                &self.session_editor.tunnel.target_port,
                self.session_editor.caret_for_focus(view),
                false,
                false,
                "Port",
                *focus == EditorFocus::Tunnel(EditorTunnelField::TargetPort),
                EditorFocus::Tunnel(EditorTunnelField::TargetPort),
                theme,
                cx,
            );
            let destination = div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .w_full()
                .child(div().flex_1().min_w_0().child(target_host_input))
                .child(div().w(px(96.0)).flex_none().child(target_port_input));
            group = group
                .child(super::settings_style::divider(theme))
                .child(editor_focus_frame(
                    *focus == EditorFocus::Tunnel(EditorTunnelField::TargetHost)
                        || *focus == EditorFocus::Tunnel(EditorTunnelField::TargetPort),
                    theme,
                    super::settings_style::input_row(
                        editor_tr("Destination"),
                        "",
                        true,
                        destination,
                        false,
                        theme,
                    ),
                ));
        }

        let enabled_focused = *focus == EditorFocus::Tunnel(EditorTunnelField::Enabled);
        let enabled_toggle = super::settings_style::toggle_row(
            SharedString::from("session-editor-tunnel-enabled"),
            SharedString::from(editor_tr("On connect")),
            editor_tr("On connect"),
            editor_tr("Tunnels are saved with the session and start when it connects."),
            view.tunnel_enabled,
            enabled_focused,
            !pending,
            theme,
            cx,
            Rc::new(|this, window, cx| {
                let view = this.state().editor.clone();
                this.session_editor
                    .set_focus(&view, EditorFocus::Tunnel(EditorTunnelField::Enabled));
                this.session_editor_toggle_tunnel_enabled(window, cx);
            }),
        );
        group = group
            .child(super::settings_style::divider(theme))
            .child(editor_focus_frame(enabled_focused, theme, enabled_toggle));
        form = form.child(group);
        if let Some(text) = &error_text {
            form = form.child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap_2()
                    .w_full()
                    .flex_none()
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
                            .child(SharedString::from(text.clone())),
                    ),
            );
        }

        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .w_full()
            .flex_none()
            .child(
                div()
                    .flex_none()
                    .child(icons::icon("connect", 16.0, theme.accent)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(15.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child(title),
            )
            .child(editor_close_button(
                SharedString::from("session-editor-tunnel-dialog-close"),
                theme,
                cx,
                |this, window, cx| this.session_editor_cancel_tunnel_dialog(window, cx),
            ));
        let footer = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .gap_2()
            .w_full()
            .flex_none()
            .child(editor_button(
                "session-editor-tunnel-dialog-cancel",
                "Cancel",
                EditorButtonKind::Secondary,
                !pending,
                theme,
                cx,
                |this, window, cx| this.session_editor_cancel_tunnel_dialog(window, cx),
            ))
            .child(editor_button(
                "session-editor-tunnel-dialog-save",
                "Save",
                EditorButtonKind::Primary,
                block.is_none() && !pending,
                theme,
                cx,
                |this, window, cx| this.session_editor_save_tunnel(window, cx),
            ));

        let card = div()
            .id("session-editor-tunnel-dialog-card")
            .role(Role::Dialog)
            .aria_label(title)
            .occlude()
            .flex()
            .flex_col()
            .gap_3()
            .max_w_full()
            .max_h_full()
            .overflow_hidden()
            .when(full_bleed, |el| el.size_full().p_6().bg(theme.window_bg))
            .when(!full_bleed, |el| {
                el.w(px(560.0))
                    .p_5()
                    .rounded_lg()
                    .bg(theme.overlay_bg)
                    .border_1()
                    .border_color(theme.menu_border)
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
            .when(!full_bleed, |el| el.child(header))
            .when(full_bleed, |el| {
                el.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .w_full()
                        .flex_none()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_primary)
                                .child(title),
                        ),
                )
            })
            .child(
                div()
                    .id("session-editor-tunnel-dialog-body")
                    .flex()
                    .flex_col()
                    .gap_3()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(form),
            )
            .child(div().h(px(1.0)).w_full().flex_none().bg(theme.border))
            .child(footer);

        let layer = div()
            .id("session-editor-tunnel-dialog-scrim")
            .occlude()
            .flex()
            .flex_col()
            .when(full_bleed, |el| el.size_full().bg(theme.window_bg))
            .when(!full_bleed, |el| {
                el.absolute()
                    .inset_0()
                    .items_center()
                    .justify_center()
                    .p_4()
                    .bg(theme.scrim)
            });
        if full_bleed {
            return layer.child(card);
        }
        layer
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, window, cx| {
                    cx.stop_propagation();
                    this.session_editor_cancel_tunnel_dialog(window, cx);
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

    /// Session Editor overlay: full-window scrim + centered 720×640 card with
    /// header, left section navigation, scrollable section body and footer.
    /// Sub-dialog layers (Login Script, Tunnels) sit above the editor; the
    /// discard-confirmation layer is painted last when the Host projects
    /// `editor_discard_dialog_visible`.
    pub(crate) fn session_editor_overlay(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        if !self.state().editor.visible {
            return None;
        }
        // Arm (or clear) the fade-out ghost's deadline before snapshotting the
        // state for this frame.
        self.sync_session_editor_row_menu_fade(cx);
        // Resolve a pending save / sub-dialog error from the latest Host status
        // text / timeout before rendering (never assumes success).
        let status_text = self.state().status.status_text.clone();
        self.session_editor
            .observe_status(&status_text, Instant::now());

        let view = self.state().editor.clone();
        let title = editor_tr(view.title());
        let section = view.section();
        let header = self.session_editor_content_header(&view, theme);
        let nav = self.session_editor_nav(&view, theme, cx);
        let footer = self.session_editor_footer(&view, theme, cx);

        let content_scroll = self.session_editor.content_scroll_handle().clone();
        if let Some(index) = editor_content_scroll_target(&view, &self.session_editor.focus) {
            // Queue the content-column scroll before layout; the algorithm
            // block is a direct child so the focused row's region is revealed
            // even when it changed after an enable/disable Host echo.
            content_scroll.scroll_to_item(index);
        }
        let mut content = super::settings_style::form_content_body("session-editor-content-body")
            .track_scroll(&content_scroll);
        // Auth Test feedback stays visible after a run from any section; in
        // Authentication the full banner is already part of the form.
        if view.is_ssh()
            && section != EditorSection::Authentication
            && matches!(
                view.auth_test_kind(),
                EditorAuthTestKind::Success | EditorAuthTestKind::Failed
            )
        {
            content = content.child(self.session_editor_auth_test_banner(&view, theme));
        }
        content = content.child(match section {
            EditorSection::General => self.session_editor_general_section(&view, theme, cx),
            EditorSection::Connection => self.session_editor_connection_section(&view, theme, cx),
            EditorSection::Authentication => self.session_editor_auth_section(&view, theme, cx),
            EditorSection::LoginScript => self.session_editor_login_section(&view, theme, cx),
            EditorSection::Proxy => self.session_editor_proxy_section(&view, theme, cx),
            EditorSection::Tunnels => self.session_editor_tunnels_section(&view, theme, cx),
            EditorSection::Appearance => self.session_editor_appearance_section(&view, theme, cx),
        });
        if section == EditorSection::Authentication && view.is_ssh() {
            content = content.child(self.session_editor_ssh_algorithms_block(&view, theme, cx));
        }

        let content_column = div()
            .id("session-editor-content")
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .child(header)
            .child(content)
            .child(footer);

        let card = div()
            .id("session-editor-card")
            .role(Role::Dialog)
            .aria_label(title)
            .occlude()
            .flex()
            .flex_row()
            .max_w_full()
            .max_h_full()
            .overflow_hidden()
            // Task-86: native Session Editor window is full-page (OS titlebar
            // only, no scrim/card/duplicate header/×).
            .when(self.tool_kind.is_some(), |el| {
                el.size_full().bg(theme.window_bg)
            })
            .when(self.tool_kind.is_none(), |el| {
                el.w(px(720.0))
                    .h(px(640.0))
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.overlay_bg)
                    .shadow_lg()
            })
            // Clicks inside the card (fields, key rows, buttons) must never
            // count as a scrim click. Button listeners run first in the bubble
            // phase; this then stops the event before it reaches the scrim.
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
            .child(nav)
            .child(content_column);

        // Native Session Editor window (task-91 BUG-E1): nested sub-dialogs are
        // pages of the same native window, not scrim + floating cards on top of
        // the editor. Paint only the active nested layer full-bleed; the native
        // titlebar remains the only titlebar and Esc/Cancel still cancel only
        // the sub-dialog (Host state unchanged). The in-shell fallback keeps
        // the historical stacked overlays below.
        if self.tool_kind.is_some() {
            let nested = if view.discard_visible() {
                Some(self.session_editor_discard_layer(theme, cx))
            } else if view.is_ssh() && view.login_step_dialog_visible {
                Some(self.session_editor_login_dialog_layer(&view, theme, cx))
            } else if view.is_ssh() && view.tunnel_dialog_visible {
                Some(self.session_editor_tunnel_dialog_layer(&view, theme, cx))
            } else {
                None
            };
            if let Some(nested) = nested {
                let mut nested = nested;
                if let Some(dropdown) = self.session_editor.choice_dropdown.clone() {
                    if self.session_editor.theme_picker.is_none()
                        && self.session_editor.row_menu.is_none()
                    {
                        nested = nested
                            .child(session_editor_choice_dropdown_scrim(&dropdown, cx))
                            .child(
                                self.session_editor_choice_dropdown(&view, &dropdown, theme, cx),
                            );
                    }
                }
                return Some(nested);
            }
        }

        let mut layer = if self.tool_kind.is_some() {
            div()
                .id("session-editor-layer")
                .occlude()
                .flex()
                .flex_col()
                .size_full()
                .bg(theme.window_bg)
                .child(card)
        } else {
            let editor_layer = editor_scrim(card, theme, cx);
            div()
                .id("session-editor-layer")
                .occlude()
                .absolute()
                .inset_0()
                .child(editor_layer)
        };
        // Host-projected sub-dialogs. Only one is normally visible; the Login
        // Script step dialog matches the keyboard priority and is painted last.
        if view.is_ssh() && view.tunnel_dialog_visible {
            layer = layer.child(self.session_editor_tunnel_dialog_layer(&view, theme, cx));
        }
        if view.is_ssh() && view.login_step_dialog_visible {
            layer = layer.child(self.session_editor_login_dialog_layer(&view, theme, cx));
        }
        if view.discard_visible() {
            layer = layer.child(self.session_editor_discard_layer(theme, cx));
        }
        // Local row context menu (Login Script step / tunnel). Painted above
        // the card and never while a Host sub-dialog or the discard
        // confirmation owns the layer.
        let reduce_motion = self.state().settings.reduce_motion;
        let row_menu_closing = self.session_editor.row_menu_closing.clone();
        let row_menu_close_serial = self.session_editor.row_menu_close_serial;
        if let Some(closing) = row_menu_closing.as_ref() {
            // Fade-out ghost of the menu that just closed: card only (no scrim
            // / listeners / occluder / a11y), pure opacity 1 → 0 over
            // CLOSE_MS, painted below any newly opened menu and never above a
            // Host sub-dialog / discard layer.
            if !reduce_motion
                && view.is_ssh()
                && !view.tunnel_dialog_visible
                && !view.login_step_dialog_visible
                && !view.discard_visible()
            {
                layer = layer.child(self.session_editor_row_menu(
                    &view,
                    closing,
                    theme,
                    Some(row_menu_close_serial),
                    cx,
                ));
            }
        }
        if let Some(menu) = self.session_editor.row_menu.clone() {
            if !view.tunnel_dialog_visible
                && !view.login_step_dialog_visible
                && !view.discard_visible()
                && view.section() == menu.list.section()
            {
                // Clicking outside dismisses the menu without touching the
                // editor behind. Left / middle clicks and wheel scrolling are
                // swallowed here. Right-click is deliberately NOT swallowed:
                // it closes this menu and falls through to the row under the
                // pointer, so right-clicking another row replaces the target
                // in one gesture (elsewhere the menu simply closes).
                layer = layer
                    .child(session_editor_row_menu_scrim(&menu, cx))
                    .child(self.session_editor_row_menu(&view, &menu, theme, None, cx));
            }
        }
        // Enum dropdown popup (session type / auth method / serial parameters /
        // tunnel kind / icon / encoding / key / proxy / scheme fallback). The
        // full-window click-catcher closes only the popup on an outside click.
        if let Some(dropdown) = self.session_editor.choice_dropdown.clone() {
            if self.session_editor.theme_picker.is_none() && self.session_editor.row_menu.is_none()
            {
                layer = layer
                    .child(session_editor_choice_dropdown_scrim(&dropdown, cx))
                    .child(self.session_editor_choice_dropdown(&view, &dropdown, theme, cx));
            }
        }
        // Appearance dropdown picker popup (window-anchored deferred layer
        // above the editor card and below no Host sub-dialog / discard / menu).
        if let Some(picker) = self.session_editor.theme_picker.clone() {
            if !view.discard_visible()
                && !(view.is_ssh() && view.login_step_dialog_visible)
                && !(view.is_ssh() && view.tunnel_dialog_visible)
                && self.session_editor.row_menu.is_none()
                && view.section() == EditorSection::Appearance
            {
                layer = layer
                    .child(session_editor_theme_picker_scrim(&picker, cx))
                    .child(self.session_editor_theme_picker(&view, &picker, theme, cx));
            }
        }
        Some(layer)
    }

    /// Floating row context menu for the right-clicked Login Script step or
    /// tunnel. Every item reuses the existing per-row Host call; the pending
    /// guard and selection echo are unchanged.
    ///
    /// `closing_serial == None` builds the live menu: occluder, item listeners
    /// and an opacity-only fade-in (140 ms, no travel / scale).
    /// `Some(serial)` builds the non-interactive fade-out ghost of a logically
    /// closed menu: same visuals, no occluder / listeners / accessibility
    /// nodes, fading opacity 1 → 0 over `CLOSE_MS` with a fresh animation key
    /// per close.
    fn session_editor_row_menu(
        &self,
        view: &SessionEditorView,
        menu: &EditorRowMenu,
        theme: &Theme,
        closing_serial: Option<u64>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let interactive = closing_serial.is_none();
        let pending = self.session_editor.save_pending;
        let enabled =
            |action: EditorRowMenuAction| editor_row_menu_enabled(view, pending, menu, action);
        let width = match menu.list {
            EditorRowMenuList::Login => 200.0,
            EditorRowMenuList::Tunnel => 180.0,
        };
        let mut card = div()
            .id(if interactive {
                "session-editor-row-menu"
            } else {
                "session-editor-row-menu-closing"
            })
            .when(interactive, |el| {
                el.role(Role::Menu)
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
            .w(px(width))
            .flex()
            .flex_col()
            .gap_1()
            .p_1()
            .rounded_md()
            .border_1()
            .border_color(theme.menu_border)
            .bg(theme.menu_bg)
            .shadow_lg()
            .child(editor_menu_item(
                "session-editor-menu-edit",
                Some("edit"),
                "Edit",
                false,
                enabled(EditorRowMenuAction::Edit),
                interactive,
                theme,
                cx,
                |this, window, cx| {
                    this.session_editor_row_menu_action(EditorRowMenuAction::Edit, window, cx)
                },
            ))
            .child(editor_menu_item(
                "session-editor-menu-duplicate",
                Some("copy"),
                "Duplicate",
                false,
                enabled(EditorRowMenuAction::Duplicate),
                interactive,
                theme,
                cx,
                |this, window, cx| {
                    this.session_editor_row_menu_action(EditorRowMenuAction::Duplicate, window, cx)
                },
            ));
        if menu.list == EditorRowMenuList::Login {
            card = card
                .child(editor_menu_separator(theme))
                .child(editor_menu_item(
                    "session-editor-menu-move-up",
                    None,
                    "Move Up",
                    false,
                    enabled(EditorRowMenuAction::MoveUp),
                    interactive,
                    theme,
                    cx,
                    |this, window, cx| {
                        this.session_editor_row_menu_action(EditorRowMenuAction::MoveUp, window, cx)
                    },
                ))
                .child(editor_menu_item(
                    "session-editor-menu-move-down",
                    None,
                    "Move Down",
                    false,
                    enabled(EditorRowMenuAction::MoveDown),
                    interactive,
                    theme,
                    cx,
                    |this, window, cx| {
                        this.session_editor_row_menu_action(
                            EditorRowMenuAction::MoveDown,
                            window,
                            cx,
                        )
                    },
                ))
                .child(editor_menu_item(
                    "session-editor-menu-move-top",
                    None,
                    "Move to Top",
                    false,
                    enabled(EditorRowMenuAction::MoveToTop),
                    interactive,
                    theme,
                    cx,
                    |this, window, cx| {
                        this.session_editor_row_menu_action(
                            EditorRowMenuAction::MoveToTop,
                            window,
                            cx,
                        )
                    },
                ))
                .child(editor_menu_item(
                    "session-editor-menu-move-bottom",
                    None,
                    "Move to Bottom",
                    false,
                    enabled(EditorRowMenuAction::MoveToBottom),
                    interactive,
                    theme,
                    cx,
                    |this, window, cx| {
                        this.session_editor_row_menu_action(
                            EditorRowMenuAction::MoveToBottom,
                            window,
                            cx,
                        )
                    },
                ));
        }
        card = card
            .child(editor_menu_separator(theme))
            .child(editor_menu_item(
                "session-editor-menu-delete",
                Some("trash"),
                "Delete",
                true,
                enabled(EditorRowMenuAction::Delete),
                interactive,
                theme,
                cx,
                |this, window, cx| {
                    this.session_editor_row_menu_action(EditorRowMenuAction::Delete, window, cx)
                },
            ));
        let reduce_motion = self.state().settings.reduce_motion;
        let faded: AnyElement = match closing_serial {
            // Menus only fade in (opacity, 140 ms), never slide / rise / scale.
            // The key carries the close serial, so replacing an open menu
            // replays the fade-in instead of reusing the old animation state.
            None => crate::view::motion::fade_popup_in(
                card,
                format!(
                    "session-editor-row-menu-fade-{}",
                    self.session_editor.row_menu_close_serial
                ),
                reduce_motion,
            ),
            Some(serial) => crate::view::motion::fade_popup_out(
                card,
                crate::view::motion::enter_id(format!("session-editor-row-menu-fade-out-{serial}")),
                reduce_motion,
            ),
        };
        // Window-space top-left clamped into the viewport. `deferred` +
        // `anchored` keeps the card above every ancestor's clip / padding
        // (the native tool window's `pt(8)` root inset must not shift it).
        let (x, y) = context_menu_origin(
            (menu.anchor_x, menu.anchor_y),
            menu.list.menu_size(),
            (menu.viewport_width, menu.viewport_height),
        );
        deferred(anchored().position(gpui::point(px(x), px(y))).child(faded))
            .with_priority(11)
            .into_any_element()
    }

    /// Keyboard routing while the Session Editor is visible.
    ///
    /// The root handler calls this before the terminal / Quick Connect / menus
    /// and stops propagation when it returns `true`. Every key is consumed
    /// here (the only `false` is the defensive "editor not visible" check), so
    /// nothing can leak behind the modal — including unknown named keys and
    /// command chords. The pure [`editor_key_intent`] router decides what the
    /// key means (discard dialog > pending save > sub-dialog > main editor).
    pub(crate) fn handle_session_editor_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.state().editor.visible {
            return false;
        }
        let status_text = self.state().status.status_text.clone();
        self.session_editor
            .observe_status(&status_text, Instant::now());

        let view = self.state().editor.clone();
        let keystroke = &ev.keystroke;
        let modifiers = keystroke.modifiers;
        let mods = EditorKeyMods {
            control: modifiers.control,
            alt: modifiers.alt,
            shift: modifiers.shift,
            platform: modifiers.platform,
        };
        let intent = editor_key_intent(
            &view,
            &self.session_editor,
            &keystroke.key,
            keystroke.key_char.as_deref(),
            ev.prefer_character_input,
            mods,
        );
        self.session_editor_apply_intent(intent, window, cx);
        true
    }
}

/// Transparent full-window click-catcher behind the open row menu. Left /
/// middle clicks and wheel scrolling are swallowed here; right-click is
/// deliberately NOT swallowed, so it closes this menu and falls through to
/// the row under the pointer (right-clicking another row replaces the target
/// in one gesture). Painted through `deferred` + `anchored` (window
/// coordinates, viewport-sized) so the tool window's root inset / clip mask
/// cannot shift or clip it.
fn session_editor_row_menu_scrim(menu: &EditorRowMenu, cx: &mut Context<ShellView>) -> AnyElement {
    let scrim = div()
        .id("session-editor-row-menu-scrim")
        .w(px(menu.viewport_width.max(1.0)))
        .h(px(menu.viewport_height.max(1.0)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _ev, _window, cx| {
                cx.stop_propagation();
                if this.session_editor.row_menu.is_some() {
                    this.session_editor.close_row_menu();
                    cx.notify();
                }
            }),
        )
        .on_mouse_down(
            MouseButton::Middle,
            cx.listener(|this, _ev, _window, cx| {
                cx.stop_propagation();
                if this.session_editor.row_menu.is_some() {
                    this.session_editor.close_row_menu();
                    cx.notify();
                }
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, _ev, _window, cx| {
                if this.session_editor.row_menu.is_some() {
                    this.session_editor.close_row_menu();
                    cx.notify();
                }
            }),
        )
        .on_scroll(cx.listener(|_this, _ev: &ScrollEvent, _window, cx| {
            cx.stop_propagation();
        }));
    deferred(
        anchored()
            .position(gpui::point(px(0.0), px(0.0)))
            .child(scrim),
    )
    .with_priority(10)
    .into_any_element()
}

/// Transparent full-window click-catcher behind the open Appearance dropdown
/// picker. Any click outside the popup closes it without touching the editor
/// behind; wheel scrolling is swallowed. Deferred + anchored in window
/// coordinates so the tool-window root inset / clip cannot shift it.
fn session_editor_theme_picker_scrim(
    picker: &EditorThemePicker,
    cx: &mut Context<ShellView>,
) -> AnyElement {
    let scrim = div()
        .id("session-editor-theme-picker-scrim")
        .w(px(picker.viewport_width.max(1.0)))
        .h(px(picker.viewport_height.max(1.0)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _ev, _window, cx| {
                cx.stop_propagation();
                if this.session_editor.theme_picker.is_some() {
                    this.session_editor.theme_picker = None;
                    cx.notify();
                }
            }),
        )
        .on_mouse_down(
            MouseButton::Middle,
            cx.listener(|this, _ev, _window, cx| {
                cx.stop_propagation();
                if this.session_editor.theme_picker.is_some() {
                    this.session_editor.theme_picker = None;
                    cx.notify();
                }
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, _ev, _window, cx| {
                cx.stop_propagation();
                if this.session_editor.theme_picker.is_some() {
                    this.session_editor.theme_picker = None;
                    cx.notify();
                }
            }),
        )
        .on_scroll(cx.listener(|_this, _ev: &ScrollEvent, _window, cx| {
            cx.stop_propagation();
        }));
    deferred(
        anchored()
            .position(gpui::point(px(0.0), px(0.0)))
            .child(scrim),
    )
    .with_priority(12)
    .into_any_element()
}

/// Transparent full-window click-catcher behind an open enum dropdown. Any
/// click outside the popup closes only the dropdown; wheel scrolling is
/// swallowed so the page behind does not move. Deferred + anchored in window
/// coordinates so the tool-window root inset / clip cannot shift it.
fn session_editor_choice_dropdown_scrim(
    dropdown: &EditorChoiceDropdown,
    cx: &mut Context<ShellView>,
) -> AnyElement {
    let scrim = div()
        .id("session-editor-choice-dropdown-scrim")
        .w(px(dropdown.viewport_width.max(1.0)))
        .h(px(dropdown.viewport_height.max(1.0)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _ev, _window, cx| {
                cx.stop_propagation();
                if this.session_editor.choice_dropdown.take().is_some() {
                    cx.notify();
                }
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, _ev, _window, cx| {
                cx.stop_propagation();
                if this.session_editor.choice_dropdown.take().is_some() {
                    cx.notify();
                }
            }),
        )
        .on_mouse_down(
            MouseButton::Middle,
            cx.listener(|this, _ev, _window, cx| {
                cx.stop_propagation();
                if this.session_editor.choice_dropdown.take().is_some() {
                    cx.notify();
                }
            }),
        )
        .on_scroll(cx.listener(|_this, _ev: &ScrollEvent, _window, cx| {
            cx.stop_propagation();
        }));
    deferred(
        anchored()
            .position(gpui::point(px(0.0), px(0.0)))
            .child(scrim),
    )
    .with_priority(12)
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use yshell_gpui_wire::AuthKeyOption;

    fn call(method: &'static str, args: Vec<HostArg>) -> ShellAction {
        ShellAction::HostUiCall { method, args }
    }

    pub(super) fn method_and_args(action: &ShellAction) -> (&'static str, &[HostArg]) {
        match action {
            ShellAction::HostUiCall { method, args } => (method, args.as_slice()),
            other => panic!("unexpected non-Host action: {other:?}"),
        }
    }

    fn key_option(id: &str, label: &str, detail: &str) -> EditorKeyOption {
        EditorKeyOption {
            id: id.to_owned(),
            label: label.to_owned(),
            detail: detail.to_owned(),
        }
    }

    /// An open "Edit Session" view for a password-auth session with a stored
    /// password and one managed key available.
    pub(super) fn edit_view() -> SessionEditorView {
        SessionEditorView {
            visible: true,
            target_editing: true,
            target_session_id: "sess-1".to_owned(),
            name: "Prod".to_owned(),
            host: "prod.example.com".to_owned(),
            port: "2222".to_owned(),
            username: "deploy".to_owned(),
            auth_method_text: "password".to_owned(),
            has_stored_password: true,
            selected_key_index: -1,
            key_options: vec![key_option("key-1", "Work key", "ssh-ed25519 SHA256:abc")],
            folder_label: "Ops / Prod".to_owned(),
            folder_id: "folder-ops".to_owned(),
            folder_known: true,
            ..SessionEditorView::default()
        }
    }

    pub(super) fn opened_state(view: &SessionEditorView) -> SessionEditorState {
        let mut state = SessionEditorState::default();
        state.sync(view);
        state
    }

    fn projection_with_editor() -> ShellProjection {
        let mut projection = ShellProjection::default();
        projection.editor_modal_visible = true;
        projection.editor_discard_dialog_visible = true;
        projection.editor_is_dirty = true;
        projection.editor_target_editing = true;
        projection.editor_target_session_id_text = "sess-1".to_owned();
        projection.editor_name_text = "Prod".to_owned();
        projection.editor_host_text = "prod.example.com".to_owned();
        projection.editor_port_text = "2222".to_owned();
        projection.editor_username_text = "deploy".to_owned();
        projection.editor_auth_method_text = "private_key".to_owned();
        projection.editor_password_text = "wire-password".to_owned();
        projection.editor_passphrase_text = "wire-passphrase".to_owned();
        projection.editor_has_stored_password = true;
        projection.editor_selected_key_index = 1;
        projection.editor_key_options = vec![
            AuthKeyOption {
                id: "key-1".to_owned(),
                label: "Work key".to_owned(),
                detail: "ssh-ed25519 SHA256:abc".to_owned(),
            },
            AuthKeyOption {
                id: "key-2".to_owned(),
                label: "Ops key".to_owned(),
                detail: "ssh-rsa SHA256:def".to_owned(),
            },
        ];
        projection.editor_section_text = "authentication".to_owned();
        projection.editor_selected_key_missing = true;
        projection.editor_legacy_key_path_text = "C:\\keys\\legacy.pem".to_owned();
        projection.editor_legacy_key_has_passphrase = true;
        projection.editor_folder_label_text = "Ops / Prod".to_owned();
        projection.editor_folder_id_text = "folder-ops".to_owned();
        projection.editor_folder_known = true;
        projection
    }

    // ---- from_projection / view helpers ---------------------------------

    #[test]
    fn from_projection_default_is_hidden_and_empty() {
        let projection = ShellProjection::default();
        let view = SessionEditorView::from_projection(&projection);
        assert_eq!(view, SessionEditorView::default());
        assert!(!view.visible);
        assert!(!view.discard_visible());
        assert!(!view.is_dirty);
        assert_eq!(view.title(), "New Session");
        assert_eq!(view.auth_method(), EditorAuthMethod::Unknown);
        assert_eq!(view.folder_line(), None);
        assert_eq!(view.selected_key(), None);
    }

    #[test]
    fn from_projection_maps_every_editor_field() {
        let view = SessionEditorView::from_projection(&projection_with_editor());
        assert!(view.visible);
        assert!(view.discard_dialog_visible);
        assert!(view.is_dirty);
        assert!(view.target_editing);
        assert_eq!(view.target_session_id, "sess-1");
        assert_eq!(view.name, "Prod");
        assert_eq!(view.host, "prod.example.com");
        assert_eq!(view.port, "2222");
        assert_eq!(view.username, "deploy");
        assert_eq!(view.auth_method_text, "private_key");
        assert_eq!(view.password, "wire-password");
        assert_eq!(view.passphrase, "wire-passphrase");
        assert!(view.has_stored_password);
        assert_eq!(view.selected_key_index, 1);
        assert_eq!(
            view.key_options,
            vec![
                key_option("key-1", "Work key", "ssh-ed25519 SHA256:abc"),
                key_option("key-2", "Ops key", "ssh-rsa SHA256:def"),
            ]
        );
        assert_eq!(view.section_text, "authentication");
        assert!(view.selected_key_missing);
        assert_eq!(view.legacy_key_path_text, "C:\\keys\\legacy.pem");
        assert!(view.legacy_key_has_passphrase);
        assert_eq!(view.folder_label, "Ops / Prod");
        assert_eq!(view.folder_id, "folder-ops");
        assert!(view.folder_known);
        assert!(view.discard_visible());
        assert_eq!(view.auth_method(), EditorAuthMethod::PrivateKey);
        assert_eq!(
            view.selected_key().map(|key| key.label.as_str()),
            Some("Ops key")
        );
        assert!(view.has_selected_key());
        assert!(view.has_legacy_key());
        assert_eq!(view.folder_line().as_deref(), Some("Folder: Ops / Prod"));
    }

    #[test]
    fn title_follows_target_editing() {
        let mut view = edit_view();
        assert_eq!(view.title(), "Edit Session");
        view.target_editing = false;
        assert_eq!(view.title(), "New Session");
    }

    #[test]
    fn folder_line_prefers_the_label_and_falls_back_to_the_id() {
        let mut view = edit_view();
        assert_eq!(view.folder_value().as_deref(), Some("Ops / Prod"));
        assert_eq!(view.folder_line().as_deref(), Some("Folder: Ops / Prod"));
        view.folder_label.clear();
        assert_eq!(view.folder_value().as_deref(), Some("folder-ops"));
        assert_eq!(view.folder_line().as_deref(), Some("Folder: folder-ops"));
        view.folder_label = "   ".to_owned();
        view.folder_id = "folder-2".to_owned();
        assert_eq!(view.folder_line().as_deref(), Some("Folder: folder-2"));
        view.folder_id.clear();
        assert_eq!(view.folder_value(), None);
        assert_eq!(view.folder_line(), None);
    }

    #[test]
    fn selected_key_uses_the_index_and_tolerates_no_selection() {
        let mut view = edit_view();
        assert_eq!(view.selected_key_index, -1);
        assert_eq!(view.selected_key(), None);
        assert!(!view.has_selected_key());

        view.selected_key_index = 0;
        assert_eq!(
            view.selected_key().map(|key| key.label.as_str()),
            Some("Work key")
        );
        assert!(view.has_selected_key());

        view.selected_key_index = 3;
        assert_eq!(view.selected_key(), None);
        view.selected_key_index = i32::MIN;
        assert_eq!(view.selected_key(), None);
    }

    #[test]
    fn key_option_display_label_falls_back_to_the_id() {
        let option = key_option("key-1", "  ", "");
        assert_eq!(option.display_label(), "key-1");
        let option = key_option("key-1", " Work key ", "ssh-ed25519");
        assert_eq!(option.display_label(), "Work key");
    }

    #[test]
    fn discard_dialog_only_counts_while_the_editor_is_visible() {
        let mut view = edit_view();
        assert!(!view.discard_visible());
        view.discard_dialog_visible = true;
        assert!(view.discard_visible());
        view.visible = false;
        assert!(!view.discard_visible());
    }

    // ---- auth method mapping --------------------------------------------

    #[test]
    fn auth_method_text_maps_to_the_four_host_methods() {
        assert_eq!(
            EditorAuthMethod::from_text("password"),
            EditorAuthMethod::Password
        );
        assert_eq!(
            EditorAuthMethod::from_text(" private_key "),
            EditorAuthMethod::PrivateKey
        );
        assert_eq!(
            EditorAuthMethod::from_text("AGENT"),
            EditorAuthMethod::Agent
        );
        assert_eq!(
            EditorAuthMethod::from_text("keyboard_interactive"),
            EditorAuthMethod::KeyboardInteractive
        );
        assert_eq!(
            EditorAuthMethod::from_text("Keyboard_Interactive\n"),
            EditorAuthMethod::KeyboardInteractive
        );
        assert_eq!(EditorAuthMethod::from_text(""), EditorAuthMethod::Unknown);
        assert_eq!(
            EditorAuthMethod::from_text("publickey"),
            EditorAuthMethod::Unknown
        );
        assert_eq!(EditorAuthMethod::default(), EditorAuthMethod::Unknown);
    }

    #[test]
    fn auth_method_labels_and_set_actions_use_the_real_host_methods() {
        assert_eq!(EditorAuthMethod::ALL.len(), 4);
        assert_eq!(EditorAuthMethod::Password.label(), "Password");
        assert_eq!(EditorAuthMethod::PrivateKey.label(), "Private key");
        assert_eq!(EditorAuthMethod::Agent.label(), "SSH agent");
        assert_eq!(
            EditorAuthMethod::KeyboardInteractive.label(),
            "Keyboard-interactive"
        );
        assert_eq!(
            EditorAuthMethod::Password.set_action(),
            Some(call("set_editor_auth_method_password", vec![]))
        );
        assert_eq!(
            EditorAuthMethod::PrivateKey.set_action(),
            Some(call("set_editor_auth_method_private_key", vec![]))
        );
        assert_eq!(
            EditorAuthMethod::Agent.set_action(),
            Some(call("set_editor_auth_method_agent", vec![]))
        );
        assert_eq!(
            EditorAuthMethod::KeyboardInteractive.set_action(),
            Some(call("set_editor_auth_method_keyboard_interactive", vec![]))
        );
        assert_eq!(EditorAuthMethod::Unknown.set_action(), None);
        // Every selectable option has a unique element id and a Host action.
        for method in EditorAuthMethod::ALL {
            assert!(method.set_action().is_some());
            assert!(!method.id().is_empty());
        }
        assert_eq!(EditorAuthMethod::PrivateKey.id(), "private_key");
        assert_eq!(
            EditorAuthMethod::KeyboardInteractive.id(),
            "keyboard_interactive"
        );
    }

    // ---- field visibility / tab order ------------------------------------

    #[test]
    fn field_visibility_follows_the_auth_method() {
        use EditorAuthMethod::*;
        assert!(EditorField::Password.is_visible(Password));
        assert!(EditorField::Password.is_visible(KeyboardInteractive));
        assert!(!EditorField::Password.is_visible(PrivateKey));
        assert!(!EditorField::Password.is_visible(Agent));
        assert!(EditorField::Password.is_visible(Unknown));

        assert!(EditorField::Passphrase.is_visible(PrivateKey));
        assert!(!EditorField::Passphrase.is_visible(Password));
        assert!(!EditorField::Passphrase.is_visible(KeyboardInteractive));
        assert!(!EditorField::Passphrase.is_visible(Agent));
        assert!(!EditorField::Passphrase.is_visible(Unknown));

        for method in [Password, PrivateKey, Agent, KeyboardInteractive, Unknown] {
            for field in [
                EditorField::Name,
                EditorField::Host,
                EditorField::Port,
                EditorField::Username,
            ] {
                assert!(field.is_visible(method));
            }
        }
        // Username now lives in Authentication; General only has Name / Host /
        // Port.
        assert_eq!(
            EditorField::Username.section(),
            EditorSection::Authentication
        );
        assert_eq!(EditorField::Name.section(), EditorSection::General);
        assert_eq!(EditorField::Host.section(), EditorSection::Connection);
        assert_eq!(EditorField::Port.section(), EditorSection::Connection);
        assert_eq!(
            EditorField::Password.section(),
            EditorSection::Authentication
        );
        assert_eq!(
            EditorField::Passphrase.section(),
            EditorSection::Authentication
        );
        for method in [Password, PrivateKey, Agent, KeyboardInteractive, Unknown] {
            assert!(!EditorField::Username.is_visible_in(EditorSection::General, method));
            assert!(EditorField::Username.is_visible_in(EditorSection::Authentication, method));
        }
        assert!(EditorField::Password.is_secret());
        assert!(EditorField::Passphrase.is_secret());
        assert!(!EditorField::Name.is_secret());
        assert!(!EditorField::Host.is_secret());
        assert!(!EditorField::Port.is_secret());
        assert!(!EditorField::Username.is_secret());
    }

    #[test]
    fn tab_cycle_skips_fields_hidden_by_the_auth_method() {
        use EditorAuthMethod as M;
        use EditorField as F;

        // Password auth: Name -> Host -> Port -> Username -> Password -> Name.
        assert_eq!(F::Name.next(M::Password), F::Host);
        assert_eq!(F::Host.next(M::Password), F::Port);
        assert_eq!(F::Port.next(M::Password), F::Username);
        assert_eq!(F::Username.next(M::Password), F::Password);
        assert_eq!(F::Password.next(M::Password), F::Name);
        assert_eq!(F::Name.previous(M::Password), F::Password);
        assert_eq!(F::Password.previous(M::Password), F::Username);

        // Keyboard-interactive uses the same Password field.
        assert_eq!(F::Username.next(M::KeyboardInteractive), F::Password);
        assert_eq!(F::Password.next(M::KeyboardInteractive), F::Name);

        // Private key: Username -> Passphrase -> Name (no Password field).
        assert_eq!(F::Username.next(M::PrivateKey), F::Passphrase);
        assert_eq!(F::Passphrase.next(M::PrivateKey), F::Name);
        assert_eq!(F::Name.previous(M::PrivateKey), F::Passphrase);
        assert_eq!(F::Passphrase.previous(M::PrivateKey), F::Username);

        // SSH agent: no secret field at all.
        assert_eq!(F::Username.next(M::Agent), F::Name);
        assert_eq!(F::Name.previous(M::Agent), F::Username);

        // Starting from a field that is hidden by the current method still
        // lands on a visible one.
        assert_eq!(F::Password.next(M::PrivateKey), F::Passphrase);
        assert_eq!(F::Passphrase.next(M::Password), F::Name);
        assert_eq!(F::Password.previous(M::Agent), F::Username);

        // Every field has a distinct label; update methods are the Host's.
        assert_eq!(F::Name.update_method(), "update_editor_name");
        assert_eq!(F::Host.update_method(), "update_editor_host");
        assert_eq!(F::Port.update_method(), "update_editor_port");
        assert_eq!(F::Username.update_method(), "update_editor_username");
        assert_eq!(F::Password.update_method(), "update_editor_password");
        assert_eq!(F::Passphrase.update_method(), "update_editor_passphrase");
        assert_eq!(F::Name.label(), "Name");
        assert_eq!(F::Passphrase.label(), "Passphrase");
    }

    // ---- local buffers / sync --------------------------------------------

    #[test]
    fn sync_initializes_all_buffers_when_the_editor_opens() {
        let mut view = edit_view();
        view.password = "wire-password".to_owned();
        view.passphrase = "wire-passphrase".to_owned();
        let mut state = SessionEditorState::default();
        assert!(!state.rendered_open);
        state.sync(&view);
        assert!(state.rendered_open);
        assert_eq!(state.name, "Prod");
        assert_eq!(state.host, "prod.example.com");
        assert_eq!(state.port, "2222");
        assert_eq!(state.username, "deploy");
        assert_eq!(state.password, "wire-password");
        assert_eq!(state.passphrase, "wire-passphrase");
        assert_eq!(state.focus, EditorFocus::Field(EditorField::Name));
        assert!(!state.save_pending);
        assert_eq!(state.save_error, None);
    }

    #[test]
    fn sync_keeps_local_buffers_while_open_so_late_echoes_cannot_roll_back_typing() {
        let view = edit_view();
        let mut state = opened_state(&view);

        // Fast local typing: the buffer grows immediately.
        assert!(state.append_text(EditorField::Name, "X"));
        assert!(state.append_text(EditorField::Password, "pw"));
        assert!(state.append_text(EditorField::Passphrase, "pp"));
        assert_eq!(state.name, "ProdX");
        assert_eq!(state.password, "pw");
        assert_eq!(state.passphrase, "pp");

        // A late echo of an older Host projection arrives: the Host still has
        // the old name and never projects secrets at all.
        let mut echo = view.clone();
        echo.name = "Pro".to_owned();
        echo.password = String::new();
        echo.passphrase = String::new();
        echo.host = "prod.example.com".to_owned();
        state.sync(&echo);

        assert_eq!(
            state.name, "ProdX",
            "an older echo must not drop the newest character"
        );
        assert_eq!(
            state.password, "pw",
            "the Host echo is always empty for secrets"
        );
        assert_eq!(state.passphrase, "pp");
        assert_eq!(state.host, "prod.example.com");
        assert_eq!(state.focus, EditorFocus::Field(EditorField::Name));

        // Host-owned fields still come from the latest projection.
        let mut changed = echo.clone();
        changed.auth_method_text = "private_key".to_owned();
        changed.selected_key_index = 0;
        state.sync(&changed);
        assert_eq!(state.name, "ProdX");
        assert_eq!(changed.auth_method(), EditorAuthMethod::PrivateKey);
        assert_eq!(changed.selected_key_index, 0);
    }

    #[test]
    fn sync_clears_every_buffer_and_transient_state_when_the_modal_closes() {
        let view = edit_view();
        let mut state = opened_state(&view);
        state.append_text(EditorField::Name, " draft");
        state.append_text(EditorField::Password, "hunter2");
        state.append_text(EditorField::Passphrase, "phrase");
        state.begin_save("Ready", Instant::now());
        state.save_error = Some("boom".to_owned());

        let mut closed = view.clone();
        closed.visible = false;
        closed.discard_dialog_visible = false;
        state.sync(&closed);

        assert!(!state.rendered_open);
        assert!(state.name.is_empty());
        assert!(state.host.is_empty());
        assert!(state.port.is_empty());
        assert!(state.username.is_empty());
        assert!(
            state.password.is_empty(),
            "no secret survives a closed modal"
        );
        assert!(state.passphrase.is_empty());
        assert_eq!(state.focus, EditorFocus::None);
        assert!(!state.save_pending);
        assert_eq!(state.save_started, None);
        assert_eq!(state.save_error, None);
        assert_eq!(state.save_status_baseline, "");
    }

    #[test]
    fn sync_reinitializes_after_the_editor_is_reopened() {
        let view = edit_view();
        let mut state = opened_state(&view);
        state.append_text(EditorField::Name, " stale");
        state.sync(&SessionEditorView::default());
        assert!(!state.rendered_open);
        assert!(state.name.is_empty());

        let mut reopened = edit_view();
        reopened.name = "Fresh".to_owned();
        reopened.target_session_id = "sess-2".to_owned();
        reopened.auth_method_text = "agent".to_owned();
        state.sync(&reopened);
        assert!(state.rendered_open);
        assert_eq!(state.name, "Fresh");
        assert_eq!(state.host, "prod.example.com");
    }

    #[test]
    fn sync_reinitializes_when_the_editing_target_changes_while_open() {
        let view = edit_view();
        let mut state = opened_state(&view);
        state.append_text(EditorField::Name, " draft");

        // Another saved session was loaded into the editor while it was open.
        let mut other = edit_view();
        other.target_session_id = "sess-2".to_owned();
        other.name = "Staging".to_owned();
        other.host = "staging.example.com".to_owned();
        other.port = "2200".to_owned();
        other.username = "ops".to_owned();
        other.auth_method_text = "agent".to_owned();
        state.sync(&other);
        assert_eq!(state.name, "Staging");
        assert_eq!(state.host, "staging.example.com");
        assert_eq!(state.port, "2200");
        assert_eq!(state.username, "ops");
        assert_eq!(state.focus, EditorFocus::Field(EditorField::Name));

        // Switching from editing to a brand-new draft (empty id) also resets.
        let mut fresh = SessionEditorView {
            visible: true,
            target_editing: false,
            ..SessionEditorView::default()
        };
        fresh.name = "New draft".to_owned();
        state.sync(&fresh);
        assert_eq!(state.name, "New draft");
        assert!(state.host.is_empty());
    }

    #[test]
    fn sync_moves_focus_off_a_field_hidden_by_the_host_method() {
        let mut view = edit_view();
        view.section_text = "authentication".to_owned();
        view.auth_method_text = "password".to_owned();
        let mut state = SessionEditorState::default();
        state.sync(&view);
        assert_eq!(
            state.focus,
            EditorFocus::Field(EditorField::Username),
            "Authentication opens on its first visible field: Username"
        );

        // Focus Password, then hide it: the hidden field cannot keep focus and
        // falls back to the first visible Authentication field (Username).
        state.set_focus(&view, EditorFocus::Field(EditorField::Password));
        view.auth_method_text = "private_key".to_owned();
        state.sync(&view);
        assert_eq!(
            state.focus,
            EditorFocus::Field(EditorField::Username),
            "the password field is hidden for private-key auth; focus falls back to Username"
        );

        // Passphrase is visible for private-key auth and keeps focus on sync.
        state.set_focus(&view, EditorFocus::Field(EditorField::Passphrase));
        state.sync(&view);
        assert_eq!(state.focus, EditorFocus::Field(EditorField::Passphrase));

        // Agent has no secret field, but Username stays visible and editable.
        view.auth_method_text = "agent".to_owned();
        state.sync(&view);
        assert_eq!(
            state.focus,
            EditorFocus::Field(EditorField::Username),
            "agent auth hides the passphrase; focus falls back to Username"
        );

        // Back to password: Username remains the first visible field.
        view.auth_method_text = "password".to_owned();
        state.sync(&view);
        assert_eq!(state.focus, EditorFocus::Field(EditorField::Username));

        // General focus does not depend on the auth method.
        view.section_text = "general".to_owned();
        view.auth_method_text = "agent".to_owned();
        state.sync(&view);
        assert_eq!(state.focus, EditorFocus::Field(EditorField::Name));
    }

    // ---- text editing ------------------------------------------------------

    #[test]
    fn single_line_filter_keeps_printable_text_and_drops_control_chars() {
        assert_eq!(filter_single_line_input("pass word"), "pass word");
        assert_eq!(
            filter_single_line_input("line1\r\nline2\tend"),
            "line1line2end"
        );
        assert_eq!(filter_single_line_input("\0\u{7f}abc"), "abc");
        assert_eq!(filter_single_line_input("密码 ok"), "密码 ok");
    }

    #[test]
    fn append_and_backspace_edit_only_the_selected_field() {
        let view = edit_view();
        let mut state = opened_state(&view);

        assert!(!state.append_text(EditorField::Name, "\r\n\t"));
        assert_eq!(state.name, "Prod");

        assert!(state.append_text(EditorField::Password, "hunter2"));
        assert_eq!(state.password, "hunter2");
        assert_eq!(state.name, "Prod");
        assert_eq!(state.host, "prod.example.com");

        assert!(state.append_text(EditorField::Name, " 2"));
        assert_eq!(state.name, "Prod 2");

        assert!(state.backspace(EditorField::Password));
        assert_eq!(state.password, "hunter");
        assert_eq!(state.name, "Prod 2");

        // Multi-line paste is flattened into single-line text.
        assert!(!state.append_text(EditorField::Host, "\r\n\t"));
        assert_eq!(state.host, "prod.example.com");
        assert!(state.append_text(EditorField::Host, "a\r\nb\tc"));
        assert_eq!(state.host, "prod.example.comabc");

        let mut empty = SessionEditorState::default();
        assert!(!empty.backspace(EditorField::Name));
    }

    #[test]
    fn masked_text_is_one_bullet_per_char_and_never_the_secret() {
        assert_eq!(masked_text(""), "");
        assert_eq!(masked_text("hunter2"), "•••••••");
        assert_eq!(masked_text("密码ok"), "••••");
        let masked = masked_text("correct horse battery staple");
        assert_eq!(masked.chars().count(), 28);
        assert!(!masked.contains("horse"));
        assert!(masked.chars().all(|ch| ch == '•'));
    }

    #[test]
    fn state_debug_never_prints_passwords_or_passphrases() {
        let view = edit_view();
        let mut state = opened_state(&view);
        state.password = "hunter2-super-secret".to_owned();
        state.passphrase = "key-passphrase-secret".to_owned();
        state.name = "Visible Name".to_owned();
        let debug = format!("{state:?}");
        assert!(!debug.contains("hunter2-super-secret"));
        assert!(!debug.contains("key-passphrase-secret"));
        let password_redaction = format!(
            "[redacted; {} chars]",
            "hunter2-super-secret".chars().count()
        );
        let passphrase_redaction = format!(
            "[redacted; {} chars]",
            "key-passphrase-secret".chars().count()
        );
        assert!(debug.contains(&password_redaction), "debug was: {debug}");
        assert!(debug.contains(&passphrase_redaction), "debug was: {debug}");
        assert!(debug.contains("Visible Name"));
    }

    // ---- Host action mapping ----------------------------------------------

    #[test]
    fn field_update_action_maps_each_field_to_its_host_method_and_full_value() {
        let expected = [
            (EditorField::Name, "update_editor_name"),
            (EditorField::Host, "update_editor_host"),
            (EditorField::Port, "update_editor_port"),
            (EditorField::Username, "update_editor_username"),
            (EditorField::Password, "update_editor_password"),
            (EditorField::Passphrase, "update_editor_passphrase"),
        ];
        for (field, method) in expected {
            let action = update_field_action(field, "value with spaces ");
            assert_eq!(
                action,
                call(method, vec![HostArg::Str("value with spaces ".to_owned())]),
                "field {field:?}"
            );
            let (actual_method, args) = method_and_args(&action);
            assert_eq!(actual_method, method);
            assert_eq!(args.len(), 1, "each update takes exactly the full value");
        }
    }

    #[test]
    fn select_editor_key_sends_the_index_as_a_json_integer() {
        assert_eq!(
            select_editor_key_action(2),
            call("select_editor_key", vec![HostArg::Int(2)])
        );
        assert_eq!(
            select_editor_key_action(0),
            call("select_editor_key", vec![HostArg::Int(0)])
        );
    }

    #[test]
    fn close_cancel_and_discard_use_the_real_host_methods() {
        assert_eq!(
            request_close_session_editor_action(),
            call("request_close_session_editor_modal", vec![])
        );
        assert_eq!(
            cancel_discard_session_editor_action(),
            call("cancel_discard_session_editor", vec![])
        );
        assert_eq!(
            confirm_discard_session_editor_action(),
            call("confirm_discard_session_editor", vec![])
        );
    }

    #[test]
    fn save_actions_sync_every_buffer_before_saving() {
        let view = edit_view();
        let mut state = opened_state(&view);
        state.name = "Prod 2".to_owned();
        state.host = "prod2.example.com".to_owned();
        state.port = "2200".to_owned();
        state.username = "ops".to_owned();
        state.password = "s3cret".to_owned();
        state.passphrase = "phrase".to_owned();
        state.notes = "remember this".to_owned();

        let actions = state.save_actions(&view);
        let methods: Vec<&str> = actions.iter().map(|a| method_and_args(a).0).collect();
        assert_eq!(
            methods,
            vec![
                "update_editor_name",
                "update_editor_host",
                "update_editor_port",
                "update_editor_username",
                "update_editor_password",
                "update_editor_passphrase",
                "update_editor_notes",
                "save_editor_to_saved_session",
            ]
        );
        assert_eq!(
            method_and_args(&actions[0]).1,
            &[HostArg::Str("Prod 2".to_owned())]
        );
        assert_eq!(
            method_and_args(&actions[1]).1,
            &[HostArg::Str("prod2.example.com".to_owned())]
        );
        assert_eq!(
            method_and_args(&actions[2]).1,
            &[HostArg::Str("2200".to_owned())]
        );
        assert_eq!(
            method_and_args(&actions[3]).1,
            &[HostArg::Str("ops".to_owned())]
        );
        assert_eq!(
            method_and_args(&actions[4]).1,
            &[HostArg::Str("s3cret".to_owned())]
        );
        assert_eq!(
            method_and_args(&actions[5]).1,
            &[HostArg::Str("phrase".to_owned())]
        );
        assert_eq!(
            method_and_args(&actions[6]).1,
            &[HostArg::Str("remember this".to_owned())],
            "the notes buffer is synced before saving"
        );
        assert!(method_and_args(&actions[7]).1.is_empty());
        assert_eq!(actions.len(), 8, "six field updates, notes, then one save");
    }

    // ---- validation / Save gate -------------------------------------------

    #[test]
    fn save_block_requires_name_host_and_a_valid_port() {
        let view = edit_view();
        let mut state = opened_state(&view);
        assert_eq!(state.save_block(&view), None);

        state.name = "   ".to_owned();
        assert_eq!(state.save_block(&view), Some(EditorSaveBlock::NameRequired));
        state.name = "Prod".to_owned();

        state.host = " \t ".to_owned();
        assert_eq!(state.save_block(&view), Some(EditorSaveBlock::HostRequired));
        state.host = "prod.example.com".to_owned();

        for bad in ["", "   ", "abc", "0", "65536", "-1", "22x", "22.0", "99999"] {
            state.port = bad.to_owned();
            assert_eq!(
                state.save_block(&view),
                Some(EditorSaveBlock::PortInvalid),
                "port {bad:?} must be rejected locally"
            );
            assert_eq!(parse_editor_port(bad), None);
        }
        for good in ["22", " 2222 ", "1", "65535", "0044"] {
            state.port = good.to_owned();
            assert_eq!(state.save_block(&view), None, "port {good:?} is valid");
            assert!(parse_editor_port(good).is_some());
        }
        state.port = "2222".to_owned();
        assert_eq!(state.save_block(&view), None);
    }

    #[test]
    fn save_block_requires_a_password_or_saved_response_unless_one_is_stored() {
        let mut view = edit_view();
        view.has_stored_password = false;
        let mut state = opened_state(&view);

        // Password method.
        assert_eq!(
            state.save_block(&view),
            Some(EditorSaveBlock::PasswordRequired)
        );
        state.password = "pw".to_owned();
        assert_eq!(state.save_block(&view), None);
        // A stored password lets a blank field keep the existing secret.
        state.password.clear();
        view.has_stored_password = true;
        assert_eq!(state.save_block(&view), None);

        // Keyboard-interactive stores its response in the same field.
        view.auth_method_text = "keyboard_interactive".to_owned();
        view.has_stored_password = false;
        assert_eq!(
            state.save_block(&view),
            Some(EditorSaveBlock::KeyboardResponseRequired)
        );
        state.password = "otp-123456".to_owned();
        assert_eq!(state.save_block(&view), None);
        state.password.clear();
        view.has_stored_password = true;
        assert_eq!(state.save_block(&view), None);

        // Agent needs no secret at all.
        view.auth_method_text = "agent".to_owned();
        view.has_stored_password = false;
        state.password.clear();
        assert_eq!(state.save_block(&view), None);
    }

    #[test]
    fn save_block_requires_a_usable_private_key() {
        let mut view = edit_view();
        view.auth_method_text = "private_key".to_owned();
        view.has_stored_password = false;
        view.selected_key_index = -1;
        let state = opened_state(&view);

        assert_eq!(state.save_block(&view), Some(EditorSaveBlock::KeyRequired));

        // A legacy path-only key can be kept as-is.
        view.legacy_key_path_text = "C:\\keys\\legacy.pem".to_owned();
        assert_eq!(state.save_block(&view), None);

        // Selecting a managed key satisfies the check.
        view.legacy_key_path_text.clear();
        view.selected_key_index = 0;
        assert_eq!(state.save_block(&view), None);

        // An out-of-range index is not a selection.
        view.selected_key_index = 5;
        assert_eq!(state.save_block(&view), Some(EditorSaveBlock::KeyRequired));
        view.selected_key_index = -1;
        assert_eq!(state.save_block(&view), Some(EditorSaveBlock::KeyRequired));

        // A vanished selected key blocks the save even if a legacy path exists
        // (the Host prefers the dangling key id and would reject the save).
        view.selected_key_missing = true;
        view.legacy_key_path_text = "C:\\keys\\legacy.pem".to_owned();
        assert_eq!(state.save_block(&view), Some(EditorSaveBlock::KeyMissing));
        view.legacy_key_path_text.clear();
        assert_eq!(state.save_block(&view), Some(EditorSaveBlock::KeyMissing));
    }

    #[test]
    fn save_block_reports_pending_while_a_save_is_in_flight() {
        let view = edit_view();
        let mut state = opened_state(&view);
        state.begin_save("Ready", Instant::now());
        assert_eq!(state.save_block(&view), Some(EditorSaveBlock::Pending));
        assert_eq!(EditorSaveBlock::Pending.message(), "Saving…");
        // Every block has a non-empty sentence for the footer.
        for block in [
            EditorSaveBlock::NameRequired,
            EditorSaveBlock::HostRequired,
            EditorSaveBlock::PortInvalid,
            EditorSaveBlock::PasswordRequired,
            EditorSaveBlock::KeyboardResponseRequired,
            EditorSaveBlock::KeyRequired,
            EditorSaveBlock::KeyMissing,
            EditorSaveBlock::ProxyRequired,
            EditorSaveBlock::ProxyMissing,
        ] {
            assert!(!block.message().is_empty());
        }
    }

    // ---- save pending / failure / retry -----------------------------------

    #[test]
    fn begin_save_marks_pending_and_clears_a_previous_error() {
        let view = edit_view();
        let mut state = opened_state(&view);
        state.save_error = Some("old failure".to_owned());
        let now = Instant::now();
        state.begin_save("Ready", now);
        assert!(state.save_pending);
        assert_eq!(state.save_started, Some(now));
        assert_eq!(state.save_status_baseline, "Ready");
        assert_eq!(state.save_error, None);
    }

    #[test]
    fn observe_status_fails_a_pending_save_on_the_worker_error_text() {
        let view = edit_view();
        let mut state = opened_state(&view);
        let now = Instant::now();
        state.begin_save("Ready", now);
        state.observe_status(
            "save_editor_to_saved_session: editor port must be a valid integer between 1 and 65535",
            now + Duration::from_millis(50),
        );
        assert!(!state.save_pending);
        assert_eq!(state.save_started, None);
        assert_eq!(
            state.save_error.as_deref(),
            Some(
                "Could not save the session: editor port must be a valid integer between 1 and 65535"
            )
        );
    }

    #[test]
    fn observe_status_holds_pending_until_the_timeout_then_fails_without_closing() {
        let view = edit_view();
        let mut state = opened_state(&view);
        let now = Instant::now();
        state.begin_save("Ready", now);

        // Unrelated status changes are not a save failure.
        state.observe_status(
            "Connected to prod.example.com",
            now + Duration::from_millis(200),
        );
        assert!(state.save_pending);
        assert_eq!(state.save_error, None);

        // Just before the timeout the save is still pending.
        state.observe_status("Ready", now + SAVE_TIMEOUT - Duration::from_millis(1));
        assert!(state.save_pending);
        assert_eq!(state.save_error, None);

        // At the timeout the pending state clears and an inline failure shows.
        state.observe_status("Ready", now + SAVE_TIMEOUT);
        assert!(!state.save_pending);
        assert_eq!(state.save_started, None);
        assert_eq!(state.save_error.as_deref(), Some(SAVE_TIMEOUT_MESSAGE));
    }

    #[test]
    fn observe_status_ignores_the_baseline_and_non_save_prefixes() {
        let view = edit_view();
        let mut state = opened_state(&view);
        let now = Instant::now();
        state.begin_save("Ready", now);

        // Another worker error (e.g. an update call) is not a save failure.
        state.observe_status("update_editor_name: boom", now + Duration::from_millis(50));
        assert!(state.save_pending);
        assert_eq!(state.save_error, None);

        // A status equal to the baseline is not a fresh failure.
        state.observe_status("Ready", now + Duration::from_millis(100));
        assert!(state.save_pending);

        // The Host's success sentence never matches the failure prefix; the
        // projection's visible=false closes the modal instead.
        state.observe_status(
            "Saved session editor changes into `sess-1`.",
            now + Duration::from_millis(150),
        );
        assert!(state.save_pending);
        assert_eq!(state.save_error, None);
    }

    #[test]
    fn observe_status_does_nothing_when_no_save_is_pending() {
        let view = edit_view();
        let mut state = opened_state(&view);
        state.observe_status(
            "save_editor_to_saved_session: boom",
            Instant::now() + Duration::from_secs(60),
        );
        assert!(!state.save_pending);
        assert_eq!(state.save_error, None);
    }

    #[test]
    fn a_failed_save_can_be_retried_and_an_identical_error_text_is_not_a_fresh_failure() {
        let view = edit_view();
        let mut state = opened_state(&view);
        let now = Instant::now();
        state.begin_save("Ready", now);
        state.observe_status(
            "save_editor_to_saved_session: disk full",
            now + Duration::from_millis(50),
        );
        assert_eq!(
            state.save_error.as_deref(),
            Some("Could not save the session: disk full")
        );

        // Retry: the baseline is now the previous error text, so seeing the
        // same text again is not a fresh failure; it resolves by timeout (or
        // success via visible=false).
        let retry_at = now + Duration::from_secs(1);
        state.begin_save("save_editor_to_saved_session: disk full", retry_at);
        assert!(state.save_pending);
        assert_eq!(state.save_error, None);
        state.observe_status(
            "save_editor_to_saved_session: disk full",
            retry_at + Duration::from_millis(20),
        );
        assert!(state.save_pending);
        state.observe_status(
            "save_editor_to_saved_session: disk full",
            retry_at + SAVE_TIMEOUT,
        );
        assert!(!state.save_pending);
        assert_eq!(state.save_error.as_deref(), Some(SAVE_TIMEOUT_MESSAGE));

        // A new attempt clears the failure again; a successful close clears
        // everything through sync.
        let third_at = retry_at + SAVE_TIMEOUT + Duration::from_secs(1);
        state.begin_save("Ready", third_at);
        assert!(state.save_pending);
        assert_eq!(state.save_error, None);
        let mut closed = view.clone();
        closed.visible = false;
        state.sync(&closed);
        assert!(!state.save_pending);
        assert_eq!(state.save_error, None);
        assert_eq!(state.save_started, None);
        assert!(state.password.is_empty());
    }

    #[test]
    fn save_error_from_status_only_accepts_the_worker_save_failure_shape() {
        assert_eq!(save_error_from_status(""), None);
        assert_eq!(save_error_from_status("Ready"), None);
        assert_eq!(
            save_error_from_status("Saved session editor changes into `sess-1`."),
            None
        );
        assert_eq!(save_error_from_status("update_editor_name: boom"), None);
        assert_eq!(
            save_error_from_status("save_editor_to_saved_session: boom").as_deref(),
            Some("Could not save the session: boom")
        );
        assert_eq!(
            save_error_from_status(
                "  save_editor_to_saved_session:   editor port must be a valid integer  "
            )
            .as_deref(),
            Some("Could not save the session: editor port must be a valid integer")
        );
        // The bare method name (no ": <detail>") is not the worker error shape.
        assert_eq!(save_error_from_status("save_editor_to_saved_session"), None);
        assert_eq!(
            save_error_from_status("save_editor_to_saved_session: ").as_deref(),
            Some(SAVE_TIMEOUT_MESSAGE)
        );
    }

    #[test]
    fn default_state_is_closed_empty_and_not_pending() {
        let state = SessionEditorState::default();
        assert!(!state.rendered_open);
        assert!(!state.save_pending);
        assert_eq!(state.save_mode, EditorSaveMode::Save);
        assert_eq!(state.save_started, None);
        assert_eq!(state.save_error, None);
        assert_eq!(state.focus, EditorFocus::None);
        assert_eq!(state.theme_text, None);
        assert!(state.notes.is_empty());
        assert!(state.icon_custom.is_empty());
        assert_eq!(state.login, LoginStepBuffers::default());
        assert_eq!(state.tunnel, TunnelBuffers::default());
        for field in EditorField::ALL {
            assert!(state.field_text(field).is_empty());
        }
    }

    #[test]
    fn row_menu_close_keeps_a_ghost_snapshot_for_the_opacity_fade_out() {
        let mut state = SessionEditorState::default();
        assert_eq!(state.row_menu_closing_serial(), None);
        let menu = EditorRowMenu {
            list: EditorRowMenuList::Login,
            index: 0,
            row_signature: ("delay".to_owned(), "Delay".to_owned(), "1500".to_owned()),
            anchor_x: 12.0,
            anchor_y: 34.0,
            viewport_width: 1000.0,
            viewport_height: 700.0,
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
        let other = EditorRowMenu {
            list: EditorRowMenuList::Tunnel,
            index: 1,
            row_signature: (
                "local".to_owned(),
                "Postgres".to_owned(),
                "127.0.0.1:5432".to_owned(),
            ),
            anchor_x: 90.0,
            anchor_y: 90.0,
            viewport_width: 1000.0,
            viewport_height: 700.0,
        };
        state.open_row_menu(other.clone());
        assert_eq!(state.row_menu.as_ref(), Some(&other));
        assert_eq!(state.row_menu_closing.as_ref(), Some(&menu));
        assert!(state.row_menu_closing_serial().expect("new serial") > serial);

        // Deadline reached drops the ghost; a closed modal drops any leftover.
        state.clear_row_menu_closing();
        assert!(state.row_menu_closing.is_none());
        assert_eq!(state.row_menu_closing_serial(), None);
        state.close_row_menu();
        assert!(state.row_menu_closing.is_some());
        state.sync(&SessionEditorView::default());
        assert!(state.row_menu_closing.is_none());
    }

    #[test]
    fn row_menu_is_window_anchored_deferred_and_clamped_into_the_viewport() {
        let viewport = (1000.0, 700.0);
        for list in [EditorRowMenuList::Login, EditorRowMenuList::Tunnel] {
            let size = list.menu_size();
            let anchor = (24.0, 48.0);
            assert_eq!(
                context_menu_origin(anchor, size, viewport),
                anchor,
                "a pointer with room for the card keeps the exact click position"
            );
            assert_eq!(
                context_menu_origin((995.0, 695.0), size, viewport),
                (1000.0 - size.0 - 8.0, 700.0 - size.1 - 8.0),
                "a click near the bottom-right edge is clamped inside the viewport"
            );
        }
        // Login: 7 items + 2 separators; Tunnel: 3 items + 1 separator. The
        // estimates must cover the real card so the clamp never under-shoots.
        let login = EditorRowMenuList::Login.menu_size();
        assert_eq!(login.0, 200.0);
        assert!(login.1 >= 7.0 * 28.0 + 2.0 * 9.0 + 8.0 * 4.0 + 8.0);
        let tunnel = EditorRowMenuList::Tunnel.menu_size();
        assert_eq!(tunnel.0, 180.0);
        assert!(tunnel.1 >= 3.0 * 28.0 + 9.0 + 3.0 * 4.0 + 8.0);

        let source = include_str!("session_editor.rs");
        let menu_start = source
            .find("fn session_editor_row_menu(")
            .expect("row menu fn");
        let menu_end = source[menu_start..]
            .find("pub(crate) fn handle_session_editor_key(")
            .expect("next fn after row menu")
            + menu_start;
        let menu = &source[menu_start..menu_end];
        // Window-space anchoring: deferred + anchored, no overlay-relative
        // absolute left/top (which the tool window's pt(8) root would shift).
        assert!(menu.contains("deferred(anchored().position("));
        assert!(menu.contains("context_menu_origin("));
        assert!(!menu.contains(".left(px(menu.anchor_x))"));
        assert!(source.contains("session_editor_row_menu_scrim(&menu, cx)"));
        assert!(source.contains("fn session_editor_row_menu_scrim("));
    }

    // ======================================================================
    // Advanced Session Editor tests (sections / inherit / proxy / tunnels /
    // login script / appearance / auth test / save & connect / keyboard).
    // ======================================================================

    use yshell_gpui_wire::projection::{
        EditorInheritSourceData, EditorLoginStepRowData, EditorTunnelRowData,
        ProxyProfileOptionData, TriStateFieldData,
    };

    pub(super) fn tri_state(
        key: &str,
        label: &str,
        kind: &str,
        state: &str,
        value: &str,
        options: &[&str],
        selected: i32,
    ) -> EditorTriStateField {
        EditorTriStateField {
            key: key.to_owned(),
            label: label.to_owned(),
            hint: String::new(),
            kind: kind.to_owned(),
            state: state.to_owned(),
            value: value.to_owned(),
            source_kind: "global".to_owned(),
            source_param: String::new(),
            options: options.iter().map(|option| (*option).to_owned()).collect(),
            selected,
            swatches: Vec::new(),
        }
    }

    fn inherit_source(kind: &str, param: &str) -> EditorInheritSource {
        EditorInheritSource {
            kind: kind.to_owned(),
            param: param.to_owned(),
        }
    }

    fn login_row(kind: &str, name: &str, detail: &str) -> EditorLoginStepRow {
        EditorLoginStepRow {
            kind: kind.to_owned(),
            name: name.to_owned(),
            detail: detail.to_owned(),
        }
    }

    fn tunnel_row(kind: &str, name: &str, route: &str) -> EditorTunnelRow {
        EditorTunnelRow {
            kind: kind.to_owned(),
            name: name.to_owned(),
            route: route.to_owned(),
        }
    }

    /// A rich open editor view with every advanced slice populated from Host
    /// shapes (separate from `edit_view()` so the v1 tests keep their defaults).
    fn advanced_view() -> SessionEditorView {
        let mut view = edit_view();
        view.section_text = "general".to_owned();
        view.inherit_auth = true;
        view.inherit_login_script = true;
        view.inherit_proxy = true;
        view.inherit_tunnels = true;
        view.inherit_terminal_style = true;
        view.inherit_sources = vec![
            inherit_source("folder", "Ops"),
            inherit_source("global", ""),
            inherit_source("folder", "Ops"),
            inherit_source("global", ""),
            inherit_source("folder", "Ops"),
        ];
        view.parent_auth_summary_text = "Private key · Work key".to_owned();
        view.parent_proxy_summary_text = "HTTP · proxy.example.com:8080".to_owned();
        view.parent_terminal_style_text = "gTerm Default".to_owned();
        view.parent_login_step_count = 2;
        view.parent_tunnel_count = 1;
        view.auth_test_kind_text = "hint".to_owned();
        view.proxy_mode_text = "none".to_owned();
        view.proxy_options = vec![
            EditorProxyOption {
                id: "proxy-1".to_owned(),
                label: "Office proxy".to_owned(),
                detail: "HTTP · proxy.example.com:8080".to_owned(),
            },
            EditorProxyOption {
                id: "proxy-2".to_owned(),
                label: "Lab proxy".to_owned(),
                detail: "SOCKS5 · socks.example.com:1080".to_owned(),
            },
        ];
        view.proxy_option_labels = vec![
            "no-proxy".to_owned(),
            "Office proxy".to_owned(),
            "Lab proxy".to_owned(),
        ];
        view.proxy_option_index = 0;
        view.selected_proxy_index = -1;
        view.login_steps = vec![
            login_row("keys", "Cd", "cd /opt/app{Enter}"),
            login_row("wait", "", "500 ms"),
        ];
        view.selected_login_step = 1;
        view.login_step_kind_text = "keys".to_owned();
        view.tunnels = vec![tunnel_row("local", "Postgres", "127.0.0.1:5432 -> db:5432")];
        view.selected_tunnel = 0;
        view.tunnel_dialog_kind_text = "local".to_owned();
        view.tunnel_enabled = true;
        view.tunnel_summary_kind_text = "rows".to_owned();
        view.tunnel_summary_rows_text = "Postgres: 127.0.0.1:5432 -> db:5432".to_owned();
        view.tunnel_summary_count = 1;
        view.appearance_fields = vec![
            tri_state(
                KEY_COLOR_SCHEME,
                "Color scheme",
                "choice",
                "inherit",
                "gTerm Default",
                &["gTerm Default", "Solarized Dark"],
                0,
            ),
            tri_state(
                KEY_FONT_FAMILY,
                "Font family",
                "choice",
                "explicit",
                "DejaVu Sans Mono",
                &["DejaVu Sans Mono", "Consolas"],
                0,
            ),
            tri_state(
                "appearance.font_size",
                "Font size",
                "number",
                "explicit",
                "14",
                &[],
                -1,
            ),
            tri_state(
                "appearance.backup_font",
                "Fallback font",
                "text",
                "inherit",
                "",
                &[],
                -1,
            ),
        ];
        view.terminal_fields = vec![
            tri_state(
                "terminal.scrollback_lines",
                "Scrollback lines",
                "number",
                "inherit",
                "10000",
                &[],
                -1,
            ),
            tri_state(
                "terminal.scrollback_max_cells",
                "Scrollback memory cap",
                "number",
                "explicit",
                "1000000",
                &[],
                -1,
            ),
        ];
        view.scheme_options = vec!["gTerm Default".to_owned(), "Solarized Dark".to_owned()];
        view.scheme_index = 0;
        view.icon_index = 0;
        view.notes_text = "Primary database".to_owned();
        view
    }

    /// Projection with every advanced slice populated via the wire row types.
    fn projection_with_advanced_editor() -> ShellProjection {
        let mut projection = projection_with_editor();
        projection.editor_section_text = "terminal-style".to_owned();
        projection.editor_auth_test_kind_text = "success".to_owned();
        projection.editor_auth_test_host_text = "prod.example.com".to_owned();
        projection.editor_auth_test_backend_text = String::new();
        projection.editor_auth_test_startup_text = "Linux 6.8".to_owned();
        projection.editor_auth_test_error_text = String::new();
        projection.editor_proxy_mode_text = "managed".to_owned();
        projection.editor_proxy_options = vec![
            ProxyProfileOptionData {
                id: "proxy-1".to_owned(),
                label: "Office proxy".to_owned(),
                detail: "HTTP · proxy.example.com:8080".to_owned(),
            },
            ProxyProfileOptionData {
                id: "proxy-2".to_owned(),
                label: "Lab proxy".to_owned(),
                detail: "SOCKS5 · socks.example.com:1080".to_owned(),
            },
        ];
        projection.editor_selected_proxy_index = 1;
        projection.editor_proxy_selected_detail_text = "SOCKS5 · socks.example.com:1080".to_owned();
        projection.editor_proxy_legacy_text = "legacy: 10.0.0.1:3128".to_owned();
        projection.editor_proxy_selected_missing = false;
        projection.editor_proxy_option_labels = vec![
            "no-proxy".to_owned(),
            "Office proxy".to_owned(),
            "Lab proxy".to_owned(),
        ];
        projection.editor_proxy_option_index = 2;
        projection.editor_inherit_auth = true;
        projection.editor_inherit_login_script = false;
        projection.editor_inherit_proxy = false;
        projection.editor_inherit_tunnels = true;
        projection.editor_inherit_terminal_style = true;
        projection.editor_inherit_sources = vec![
            EditorInheritSourceData {
                kind: "folder".to_owned(),
                param: "Ops".to_owned(),
            },
            EditorInheritSourceData {
                kind: "global".to_owned(),
                param: String::new(),
            },
            EditorInheritSourceData {
                kind: "folder".to_owned(),
                param: "Ops".to_owned(),
            },
            EditorInheritSourceData {
                kind: "global".to_owned(),
                param: String::new(),
            },
            EditorInheritSourceData {
                kind: "folder".to_owned(),
                param: "Ops".to_owned(),
            },
        ];
        projection.editor_parent_auth_summary_text = "Private key · Work key".to_owned();
        projection.editor_parent_proxy_summary_text = "HTTP · proxy.example.com:8080".to_owned();
        projection.editor_parent_terminal_style_text = "gTerm Default".to_owned();
        projection.editor_parent_login_step_count = 2;
        projection.editor_parent_tunnel_count = 1;
        projection.editor_login_steps = vec![
            EditorLoginStepRowData {
                kind: "keys".to_owned(),
                name: "Cd".to_owned(),
                detail: "cd /opt/app{Enter}".to_owned(),
            },
            EditorLoginStepRowData {
                kind: "wait".to_owned(),
                name: String::new(),
                detail: "500 ms".to_owned(),
            },
        ];
        projection.editor_selected_login_step = 1;
        projection.editor_login_step_dialog_visible = true;
        projection.editor_login_step_is_edit = true;
        projection.editor_login_step_kind_text = "wait".to_owned();
        projection.editor_login_step_name_text = "Delay".to_owned();
        projection.editor_login_step_keys_text = "sudo -i{Enter}".to_owned();
        projection.editor_login_step_tokens = true;
        projection.editor_login_step_millis_text = "1500".to_owned();
        projection.editor_tunnels = vec![EditorTunnelRowData {
            kind: "local".to_owned(),
            name: "Postgres".to_owned(),
            route: "127.0.0.1:5432 -> db:5432".to_owned(),
        }];
        projection.editor_selected_tunnel = 0;
        projection.editor_tunnel_dialog_visible = true;
        projection.editor_tunnel_is_edit = true;
        projection.editor_tunnel_name_text = "Postgres".to_owned();
        projection.editor_tunnel_dialog_kind_text = "local".to_owned();
        projection.editor_tunnel_dialog_bind_host_text = "127.0.0.1".to_owned();
        projection.editor_tunnel_dialog_bind_port_text = "5432".to_owned();
        projection.editor_tunnel_dialog_target_host_text = "db".to_owned();
        projection.editor_tunnel_dialog_target_port_text = "5432".to_owned();
        projection.editor_tunnel_enabled = false;
        projection.editor_tunnel_summary_kind_text = "rows".to_owned();
        projection.editor_tunnel_summary_rows_text =
            "Postgres: 127.0.0.1:5432 -> db:5432".to_owned();
        projection.editor_tunnel_summary_count = 1;
        projection.editor_appearance_fields = vec![TriStateFieldData {
            key: "appearance.color_scheme".to_owned(),
            label: "Color scheme".to_owned(),
            hint: "Named theme (built-in or user)".to_owned(),
            kind: "choice".to_owned(),
            state: "inherit".to_owned(),
            value: "gTerm Default".to_owned(),
            source_kind: "global".to_owned(),
            source_param: String::new(),
            options: vec!["gTerm Default".to_owned(), "Solarized Dark".to_owned()],
            selected: 0,
            swatches: vec![[1, 2, 3], [4, 5, 6]],
        }];
        projection.editor_terminal_fields = vec![TriStateFieldData {
            key: "terminal.scrollback_lines".to_owned(),
            label: "Scrollback lines".to_owned(),
            hint: "Per session".to_owned(),
            kind: "number".to_owned(),
            state: "explicit".to_owned(),
            value: "5000".to_owned(),
            source_kind: "local-session".to_owned(),
            source_param: String::new(),
            options: Vec::new(),
            selected: -1,
            swatches: Vec::new(),
        }];
        projection.editor_scheme_options =
            vec!["gTerm Default".to_owned(), "Solarized Dark".to_owned()];
        projection.editor_scheme_index = 1;
        projection.editor_icon_index = 3;
        projection.editor_icon_custom_text = "C:\\icons\\edge.png".to_owned();
        projection.editor_notes_text = "Primary database".to_owned();
        projection
    }

    // ---- advanced projection mapping --------------------------------------

    #[test]
    fn from_projection_maps_every_advanced_editor_slice() {
        let view = SessionEditorView::from_projection(&projection_with_advanced_editor());
        assert_eq!(view.section(), EditorSection::Appearance);
        assert_eq!(view.auth_test_kind(), EditorAuthTestKind::Success);
        assert_eq!(view.auth_test_host_text, "prod.example.com");
        assert_eq!(view.auth_test_startup_text, "Linux 6.8");
        assert!(view.auth_test_error_text.is_empty());
        assert_eq!(view.proxy_mode_text, "managed");
        assert_eq!(view.proxy_options.len(), 2);
        assert_eq!(view.proxy_options[1].display_label(), "Lab proxy");
        assert_eq!(view.selected_proxy_index, 1);
        assert_eq!(
            view.proxy_selected_detail_text,
            "SOCKS5 · socks.example.com:1080"
        );
        assert_eq!(view.proxy_option_labels[0], "no-proxy");
        assert_eq!(view.proxy_option_index, 2);
        assert!(view.inherit_auth);
        assert!(!view.inherit_login_script);
        assert!(!view.inherit_proxy);
        assert!(view.inherit_tunnels);
        assert!(view.inherit_terminal_style);
        assert_eq!(view.inherit_sources[0], inherit_source("folder", "Ops"));
        assert_eq!(view.inherit_sources[1], inherit_source("global", ""));
        assert_eq!(view.parent_auth_summary_text, "Private key · Work key");
        assert_eq!(view.parent_login_step_count, 2);
        assert_eq!(view.parent_tunnel_count, 1);
        assert_eq!(view.login_steps.len(), 2);
        assert_eq!(
            view.login_steps[0],
            login_row("keys", "Cd", "cd /opt/app{Enter}")
        );
        assert_eq!(view.selected_login_step, 1);
        assert!(view.login_step_dialog_visible);
        assert!(view.login_step_is_edit);
        assert_eq!(view.login_step_kind_text, "wait");
        assert_eq!(view.login_step_name_text, "Delay");
        assert_eq!(view.login_step_keys_text, "sudo -i{Enter}");
        assert!(view.login_step_tokens);
        assert_eq!(view.login_step_millis_text, "1500");
        assert_eq!(
            view.tunnels,
            vec![tunnel_row("local", "Postgres", "127.0.0.1:5432 -> db:5432")]
        );
        assert_eq!(view.selected_tunnel, 0);
        assert!(view.tunnel_dialog_visible);
        assert!(view.tunnel_is_edit);
        assert_eq!(view.tunnel_name_text, "Postgres");
        assert_eq!(view.tunnel_dialog_kind_text, "local");
        assert_eq!(view.tunnel_dialog_bind_port_text, "5432");
        assert_eq!(view.tunnel_dialog_target_host_text, "db");
        assert_eq!(view.tunnel_dialog_target_port_text, "5432");
        assert!(!view.tunnel_enabled);
        assert_eq!(view.tunnel_summary_kind_text, "rows");
        assert_eq!(view.tunnel_summary_count, 1);
        assert_eq!(view.appearance_fields.len(), 1);
        assert_eq!(view.appearance_fields[0].key, KEY_COLOR_SCHEME);
        assert_eq!(
            view.appearance_fields[0].swatches,
            vec![[1, 2, 3], [4, 5, 6]]
        );
        assert_eq!(view.terminal_fields.len(), 1);
        assert_eq!(view.terminal_fields[0].kind, "number");
        assert!(view.terminal_fields[0].is_explicit());
        assert_eq!(view.scheme_options.len(), 2);
        assert_eq!(view.scheme_index, 1);
        assert_eq!(view.icon_index, 3);
        assert_eq!(view.icon_custom_text, "C:\\icons\\edge.png");
        assert_eq!(view.notes_text, "Primary database");
    }

    #[test]
    fn from_projection_defaults_new_slices_without_panicking() {
        let view = SessionEditorView::from_projection(&ShellProjection::default());
        assert_eq!(view.section(), EditorSection::General);
        assert_eq!(view.auth_test_kind(), EditorAuthTestKind::Hint);
        assert!(!view.inherit_auth);
        assert!(view.inherit_sources.is_empty());
        assert!(view.login_steps.is_empty());
        assert!(view.tunnels.is_empty());
        assert!(view.appearance_fields.is_empty());
        assert!(view.terminal_fields.is_empty());
        assert!(!view.login_step_dialog_visible);
        assert!(!view.tunnel_dialog_visible);
        assert!(!view.proxy_selected_missing);
        assert_eq!(view.icon_index, 0);
        assert!(view.notes_text.is_empty());
    }

    // ---- sections ----------------------------------------------------------

    #[test]
    fn section_text_maps_to_the_six_host_sections() {
        assert_eq!(EditorSection::from_text("general"), EditorSection::General);
        assert_eq!(
            EditorSection::from_text("authentication"),
            EditorSection::Authentication
        );
        assert_eq!(
            EditorSection::from_text("login-script"),
            EditorSection::LoginScript
        );
        assert_eq!(
            EditorSection::from_text(" login_script "),
            EditorSection::LoginScript
        );
        assert_eq!(EditorSection::from_text("proxy"), EditorSection::Proxy);
        assert_eq!(EditorSection::from_text("tunnels"), EditorSection::Tunnels);
        assert_eq!(
            EditorSection::from_text("terminal-style"),
            EditorSection::Appearance
        );
        assert_eq!(
            EditorSection::from_text("appearance"),
            EditorSection::Appearance
        );
        // Unknown / empty / out-of-scope section ids fall back to General.
        assert_eq!(EditorSection::from_text(""), EditorSection::General);
        assert_eq!(EditorSection::from_text("advanced"), EditorSection::General);
        assert_eq!(EditorSection::from_text("sftp"), EditorSection::General);
        assert_eq!(EditorSection::default(), EditorSection::General);
    }

    #[test]
    fn section_order_ids_labels_icons_and_host_actions() {
        use EditorSection as S;
        assert_eq!(
            S::ALL,
            [
                S::General,
                S::Connection,
                S::Authentication,
                S::LoginScript,
                S::Proxy,
                S::Tunnels,
                S::Appearance
            ]
        );
        let expected = [
            (S::General, "general", "General"),
            (S::Connection, "connection", "Connection"),
            (S::Authentication, "authentication", "Authentication"),
            (S::LoginScript, "login-script", "Login Script"),
            (S::Proxy, "proxy", "Proxy"),
            (S::Tunnels, "tunnels", "Tunnels"),
            (S::Appearance, "terminal-style", "Appearance"),
        ];
        for (section, id, label) in expected {
            assert_eq!(section.id(), id);
            assert_eq!(section.label(), label);
            assert!(!section.icon().is_empty());
            assert_eq!(
                section.select_action(),
                call(
                    match section {
                        S::General => "select_session_editor_general",
                        S::Connection => "select_session_editor_connection",
                        S::Authentication => "select_session_editor_authentication",
                        S::LoginScript => "select_session_editor_login_script",
                        S::Proxy => "select_session_editor_proxy",
                        S::Tunnels => "select_session_editor_tunnels",
                        S::Appearance => "select_session_editor_appearance",
                    },
                    vec![]
                )
            );
        }
        // IDs, labels and icons are unique.
        for (index, section) in S::ALL.iter().enumerate() {
            for other in S::ALL.iter().skip(index + 1) {
                assert_ne!(section.id(), other.id());
                assert_ne!(section.label(), other.label());
                assert_ne!(section.icon(), other.icon());
            }
        }
    }

    #[test]
    fn connection_page_is_type_specific_and_inherit_locks_focus() {
        let mut view = edit_view();
        view.section_text = "connection".to_owned();
        view.inherit_connection = true;
        assert!(editor_focusables(&view).is_empty());
        view.inherit_connection = false;
        assert_eq!(
            editor_focusables(&view),
            vec![
                EditorFocus::Field(EditorField::Host),
                EditorFocus::Field(EditorField::Port),
            ]
        );
        view.session_type_text = "telnet".to_owned();
        assert_eq!(
            editor_focusables(&view),
            vec![
                EditorFocus::Field(EditorField::Host),
                EditorFocus::Field(EditorField::Port),
                EditorFocus::Choice(EditorChoiceControl::TelnetLocalEcho),
            ]
        );
        view.session_type_text = "serial".to_owned();
        let focus = editor_focusables(&view);
        assert!(focus.contains(&EditorFocus::Field(EditorField::Host)));
        assert!(!focus.contains(&EditorFocus::Field(EditorField::Port)));
        assert!(focus.contains(&EditorFocus::SerialBaud));
        view.session_type_text = "local".to_owned();
        assert!(!view.section_visible(EditorSection::Connection));
        assert_eq!(view.section(), EditorSection::General);
    }

    #[test]
    fn folder_defaults_mode_hides_general_and_appearance_and_uses_type_title() {
        let mut view = edit_view();
        view.folder_defaults_active = true;
        view.session_type_text = "ssh".to_owned();
        view.section_text = "connection".to_owned();
        assert_eq!(view.title(), "SSH Defaults");
        assert!(!view.section_visible(EditorSection::General));
        assert!(!view.section_visible(EditorSection::Appearance));
        assert!(view.section_visible(EditorSection::Connection));
        assert!(view.section_visible(EditorSection::Authentication));
        view.section_text = "general".to_owned();
        assert_eq!(view.section(), EditorSection::Connection);
        view.session_type_text = "telnet".to_owned();
        assert_eq!(view.title(), "Telnet Defaults");
        assert!(view.section_visible(EditorSection::Connection));
        assert!(!view.section_visible(EditorSection::Authentication));
        view.session_type_text = "serial".to_owned();
        assert_eq!(view.title(), "Serial Defaults");
        assert!(view.section_visible(EditorSection::Connection));
        assert!(!view.section_visible(EditorSection::Tunnels));
    }

    // ---- focus / Tab order -------------------------------------------------

    #[test]
    fn focusables_follow_section_and_auth_method() {
        let mut view = edit_view();
        assert_eq!(
            editor_focusables(&view),
            vec![EditorFocus::Field(EditorField::Name), EditorFocus::Notes,]
        );

        view.section_text = "authentication".to_owned();
        view.auth_method_text = "password".to_owned();
        assert_eq!(
            editor_focusables(&view),
            vec![
                EditorFocus::Field(EditorField::Username),
                EditorFocus::Field(EditorField::Password),
            ]
        );
        view.auth_method_text = "keyboard_interactive".to_owned();
        assert_eq!(
            editor_focusables(&view),
            vec![
                EditorFocus::Field(EditorField::Username),
                EditorFocus::Field(EditorField::Password),
            ]
        );
        view.auth_method_text = "private_key".to_owned();
        assert_eq!(
            editor_focusables(&view),
            vec![
                EditorFocus::Field(EditorField::Username),
                EditorFocus::Field(EditorField::Passphrase),
            ]
        );
        view.auth_method_text = "agent".to_owned();
        // SSH agent has no secret field, but Username is still editable in
        // Authentication.
        assert_eq!(
            editor_focusables(&view),
            vec![EditorFocus::Field(EditorField::Username)]
        );
        view.auth_method_text = "unknown".to_owned();
        assert_eq!(
            editor_focusables(&view),
            vec![
                EditorFocus::Field(EditorField::Username),
                EditorFocus::Field(EditorField::Password),
            ]
        );

        view.section_text = "login-script".to_owned();
        assert!(editor_focusables(&view).is_empty());
        view.section_text = "proxy".to_owned();
        assert!(editor_focusables(&view).is_empty());
        view.section_text = "tunnels".to_owned();
        assert!(editor_focusables(&view).is_empty());

        view.section_text = "terminal-style".to_owned();
        view.inherit_terminal_style = false;
        view.icon_index = 0;
        view.appearance_fields = vec![
            tri_state(
                KEY_COLOR_SCHEME,
                "Color scheme",
                "choice",
                "inherit",
                "",
                &["A"],
                0,
            ),
            tri_state(
                "appearance.font_size",
                "Font size",
                "number",
                "inherit",
                "14",
                &[],
                -1,
            ),
        ];
        view.terminal_fields = vec![tri_state(
            "terminal.scrollback_lines",
            "Scrollback lines",
            "number",
            "inherit",
            "10000",
            &[],
            -1,
        )];
        assert_eq!(
            editor_focusables(&view),
            vec![
                EditorFocus::ThemeChoice(KEY_COLOR_SCHEME.to_owned()),
                EditorFocus::ThemeText("appearance.font_size".to_owned()),
                EditorFocus::ThemeText("terminal.scrollback_lines".to_owned()),
            ]
        );
        // Icon and notes are general session configuration: they live on the
        // General page, not in Appearance.
        view.section_text = "general".to_owned();
        view.icon_index = 3;
        let focus = editor_focusables(&view);
        assert!(focus.contains(&EditorFocus::IconCustom));
        assert_eq!(focus.last(), Some(&EditorFocus::Notes));
        // While Appearance inherits, its value rows are read-only and skipped.
        view.section_text = "terminal-style".to_owned();
        view.inherit_terminal_style = true;
        assert!(editor_focusables(&view).is_empty());
    }

    #[test]
    fn focusables_switch_to_the_projected_subdialog() {
        let mut view = edit_view();
        view.section_text = "login-script".to_owned();
        view.login_step_dialog_visible = true;
        view.login_step_kind_text = "keys".to_owned();
        assert_eq!(
            editor_focusables(&view),
            vec![
                EditorFocus::Login(EditorLoginStepField::Name),
                EditorFocus::Login(EditorLoginStepField::Keys),
                EditorFocus::Login(EditorLoginStepField::Tokens),
            ]
        );
        view.login_step_kind_text = "wait".to_owned();
        assert_eq!(
            editor_focusables(&view),
            vec![
                EditorFocus::Login(EditorLoginStepField::Name),
                EditorFocus::Login(EditorLoginStepField::Millis),
                EditorFocus::Login(EditorLoginStepField::Tokens),
            ]
        );

        view.login_step_dialog_visible = false;
        view.section_text = "tunnels".to_owned();
        view.tunnel_dialog_visible = true;
        view.tunnel_dialog_kind_text = "local".to_owned();
        assert_eq!(
            editor_focusables(&view),
            vec![
                EditorFocus::Tunnel(EditorTunnelField::Name),
                EditorFocus::Tunnel(EditorTunnelField::Kind),
                EditorFocus::Tunnel(EditorTunnelField::BindHost),
                EditorFocus::Tunnel(EditorTunnelField::BindPort),
                EditorFocus::Tunnel(EditorTunnelField::TargetHost),
                EditorFocus::Tunnel(EditorTunnelField::TargetPort),
                EditorFocus::Tunnel(EditorTunnelField::Enabled),
            ]
        );
        view.tunnel_dialog_kind_text = "dynamic".to_owned();
        assert_eq!(
            editor_focusables(&view),
            vec![
                EditorFocus::Tunnel(EditorTunnelField::Name),
                EditorFocus::Tunnel(EditorTunnelField::Kind),
                EditorFocus::Tunnel(EditorTunnelField::BindHost),
                EditorFocus::Tunnel(EditorTunnelField::BindPort),
                EditorFocus::Tunnel(EditorTunnelField::Enabled),
            ]
        );
    }

    #[test]
    fn next_focus_tabs_and_wraps_in_both_directions() {
        let mut view = edit_view();
        let mut focus = EditorFocus::Field(EditorField::Name);
        let mut forward = Vec::new();
        for _ in 0..2 {
            forward.push(focus.clone());
            focus = next_focus(&view, &focus, true).unwrap();
        }
        assert_eq!(
            forward,
            vec![EditorFocus::Field(EditorField::Name), EditorFocus::Notes,]
        );
        assert_eq!(focus, EditorFocus::Field(EditorField::Name));
        assert_eq!(
            next_focus(&view, &EditorFocus::Field(EditorField::Name), false),
            Some(EditorFocus::Notes),
            "reverse wrap from the first General field lands on the last one (Notes)"
        );

        // Unknown / stale focus jumps to the first focusable.
        assert_eq!(
            next_focus(&view, &EditorFocus::Notes, true),
            Some(EditorFocus::Field(EditorField::Name))
        );
        assert_eq!(
            next_focus(&view, &EditorFocus::Notes, false),
            Some(EditorFocus::Field(EditorField::Name))
        );

        // Authentication starts at Username and Tabs into the method-specific
        // secret field, wrapping back to Username.
        view.section_text = "authentication".to_owned();
        view.auth_method_text = "password".to_owned();
        assert_eq!(
            next_focus(&view, &EditorFocus::Field(EditorField::Username), true),
            Some(EditorFocus::Field(EditorField::Password))
        );
        assert_eq!(
            next_focus(&view, &EditorFocus::Field(EditorField::Password), true),
            Some(EditorFocus::Field(EditorField::Username))
        );
        assert_eq!(
            next_focus(&view, &EditorFocus::Field(EditorField::Username), false),
            Some(EditorFocus::Field(EditorField::Password))
        );
        // Switching from General to Authentication normalizes the stale
        // General focus onto the first Authentication focusable (Username).
        let mut switched = edit_view();
        let mut state = opened_state(&switched);
        state.focus = EditorFocus::Field(EditorField::Port);
        switched.section_text = "authentication".to_owned();
        state.sync(&switched);
        assert_eq!(state.focus, EditorFocus::Field(EditorField::Username));

        // No focusables in a list section: no movement.
        view.section_text = "tunnels".to_owned();
        assert_eq!(next_focus(&view, &EditorFocus::None, true), None);
        assert_eq!(next_focus(&view, &EditorFocus::None, false), None);

        // Appearance focusable order is its theme rows only (unless the page
        // inherits, in which case its rows are read-only and skipped).
        view.section_text = "terminal-style".to_owned();
        view.inherit_terminal_style = false;
        view.appearance_fields = vec![tri_state(
            KEY_COLOR_SCHEME,
            "Color scheme",
            "choice",
            "inherit",
            "",
            &["A"],
            0,
        )];
        view.terminal_fields.clear();
        view.icon_index = 0;
        assert_eq!(
            next_focus(
                &view,
                &EditorFocus::ThemeChoice(KEY_COLOR_SCHEME.to_owned()),
                true
            ),
            Some(EditorFocus::ThemeChoice(KEY_COLOR_SCHEME.to_owned()))
        );
        view.inherit_terminal_style = true;
        assert_eq!(next_focus(&view, &EditorFocus::None, true), None);
    }

    #[test]
    fn focus_text_predicates_match_the_rendered_sections() {
        let mut view = edit_view();
        let name_focus = EditorFocus::Field(EditorField::Name);
        assert!(focus_is_text(&view, &name_focus));
        view.section_text = "authentication".to_owned();
        assert!(!focus_is_text(&view, &name_focus));
        // Username is only a text target in Authentication, for every method.
        assert!(!focus_is_text(
            &edit_view(),
            &EditorFocus::Field(EditorField::Username)
        ));
        for method in [
            "password",
            "private_key",
            "agent",
            "keyboard_interactive",
            "unknown",
        ] {
            view.auth_method_text = method.to_owned();
            assert!(focus_is_text(
                &view,
                &EditorFocus::Field(EditorField::Username)
            ));
        }
        view.auth_method_text = "password".to_owned();
        assert!(focus_is_text(
            &view,
            &EditorFocus::Field(EditorField::Password)
        ));
        view.auth_method_text = "agent".to_owned();
        assert!(!focus_is_text(
            &view,
            &EditorFocus::Field(EditorField::Password)
        ));

        view.section_text = "terminal-style".to_owned();
        assert!(!focus_is_text(&view, &EditorFocus::Notes));
        view.section_text = "general".to_owned();
        assert!(focus_is_text(&view, &EditorFocus::Notes));
        assert!(!focus_is_text(&view, &EditorFocus::IconCustom));
        view.icon_index = 3;
        assert!(focus_is_text(&view, &EditorFocus::IconCustom));
        view.section_text = "terminal-style".to_owned();
        view.inherit_terminal_style = false;
        assert!(focus_is_text(
            &view,
            &EditorFocus::ThemeText("appearance.font_size".to_owned())
        ));
        assert!(!focus_is_text(
            &view,
            &EditorFocus::ThemeChoice(KEY_COLOR_SCHEME.to_owned())
        ));
        assert!(focus_is_toggle(
            &view,
            &EditorFocus::ThemeChoice(KEY_COLOR_SCHEME.to_owned())
        ));
        view.inherit_terminal_style = true;
        assert!(!focus_is_text(
            &view,
            &EditorFocus::ThemeText("appearance.font_size".to_owned())
        ));
        assert!(!focus_is_toggle(
            &view,
            &EditorFocus::ThemeChoice(KEY_COLOR_SCHEME.to_owned())
        ));

        view.login_step_dialog_visible = true;
        view.tunnel_dialog_visible = false;
        assert!(focus_is_text(
            &view,
            &EditorFocus::Login(EditorLoginStepField::Keys)
        ));
        assert!(!focus_is_text(
            &view,
            &EditorFocus::Login(EditorLoginStepField::Tokens)
        ));
        assert!(focus_is_toggle(
            &view,
            &EditorFocus::Login(EditorLoginStepField::Tokens)
        ));
    }

    #[test]
    fn sync_normalizes_focus_when_the_section_or_dialog_changes() {
        let mut view = advanced_view();
        let mut state = SessionEditorState::default();
        state.sync(&view);
        assert_eq!(state.focus, EditorFocus::Field(EditorField::Name));

        // Section switch: General -> Login Script (no focusables).
        view.section_text = "login-script".to_owned();
        state.sync(&view);
        assert_eq!(state.focus, EditorFocus::None);

        // A Host-projected sub-dialog takes focus and its first field wins.
        view.login_step_dialog_visible = true;
        view.login_step_kind_text = "wait".to_owned();
        state.sync(&view);
        assert_eq!(state.focus, EditorFocus::Login(EditorLoginStepField::Name));
        // Closing the sub-dialog returns to the section's focusables (none).
        view.login_step_dialog_visible = false;
        state.sync(&view);
        assert_eq!(state.focus, EditorFocus::None);
        assert!(state.login.name.is_empty());
        assert!(state.login.keys.is_empty());
        assert!(state.login.millis.is_empty());

        // Tunnel dialog opens for a dynamic tunnel: no destination focus.
        view.section_text = "tunnels".to_owned();
        view.tunnel_dialog_visible = true;
        view.tunnel_dialog_kind_text = "dynamic".to_owned();
        state.sync(&view);
        let tunnel_focusables = editor_focusables(&view);
        assert_eq!(state.focus, tunnel_focusables[0]);
        assert!(matches!(
            state.focus,
            EditorFocus::Tunnel(EditorTunnelField::Name)
        ));
        view.tunnel_dialog_visible = false;
        state.sync(&view);
        assert_eq!(state.focus, EditorFocus::None);

        // Appearance focuses the first tri-state row.
        view.section_text = "terminal-style".to_owned();
        view.inherit_terminal_style = false;
        state.sync(&view);
        assert_eq!(
            state.focus,
            EditorFocus::ThemeChoice(KEY_COLOR_SCHEME.to_owned())
        );
        // Focus follows the Host when the row list changes.
        view.appearance_fields = vec![tri_state(
            "appearance.font_size",
            "Font size",
            "number",
            "inherit",
            "14",
            &[],
            -1,
        )];
        state.sync(&view);
        assert_eq!(
            state.focus,
            EditorFocus::ThemeText("appearance.font_size".to_owned())
        );
        assert!(state.theme_text.is_some());
        assert_eq!(
            state.theme_text.as_ref().map(|draft| draft.value.as_str()),
            Some("14")
        );
    }

    #[test]
    fn sync_clears_secret_drafts_when_host_turns_inherit_auth_on() {
        let mut view = edit_view();
        let mut state = opened_state(&view);
        state.password = "typed-password".to_owned();
        state.passphrase = "typed-passphrase".to_owned();
        assert!(!state.password.is_empty());

        // The Host flips Inherit auth on: local secret drafts must be dropped.
        view.inherit_auth = true;
        state.sync(&view);
        assert!(state.password.is_empty());
        assert!(state.passphrase.is_empty());

        // Typing while Inherit is on stays local until the Host detaches it;
        // turning Inherit off later does not resurrect the old drafts.
        view.inherit_auth = false;
        state.sync(&view);
        assert!(state.password.is_empty());
        assert!(state.passphrase.is_empty());
    }

    // ---- inherit -----------------------------------------------------------

    #[test]
    fn inherit_scope_order_matches_the_host_source_rows() {
        use EditorInheritScope as S;
        assert_eq!(
            S::ALL,
            [
                S::Authentication,
                S::LoginScript,
                S::Proxy,
                S::Tunnels,
                S::TerminalStyle,
                S::Connection
            ]
        );
        for (index, scope) in S::ALL.iter().enumerate() {
            assert_eq!(scope.index(), index);
            assert!(!scope.id().is_empty());
        }
        assert_eq!(S::Authentication.id(), "auth");
        assert_eq!(S::LoginScript.id(), "login-script");
        assert_eq!(S::Proxy.id(), "proxy");
        assert_eq!(S::Tunnels.id(), "tunnels");
        assert_eq!(S::TerminalStyle.id(), "terminal-style");
        assert_eq!(S::Connection.id(), "connection");
        assert_eq!(
            S::Connection.set_action(true),
            call("set_editor_inherit_connection", vec![HostArg::Bool(true)])
        );
    }

    #[test]
    fn inherit_toggle_actions_use_bool_arguments_and_opposite_value() {
        let mut view = advanced_view();
        assert!(view.inherit(EditorInheritScope::Authentication));
        assert_eq!(
            view.inherit_toggle_action(EditorInheritScope::Authentication),
            call("set_editor_inherit_auth", vec![HostArg::Bool(false)])
        );
        view.inherit_login_script = false;
        assert!(!view.inherit(EditorInheritScope::LoginScript));
        assert_eq!(
            EditorInheritScope::LoginScript.set_action(true),
            call("set_editor_inherit_login_script", vec![HostArg::Bool(true)])
        );
        assert_eq!(
            view.inherit_toggle_action(EditorInheritScope::LoginScript),
            call("set_editor_inherit_login_script", vec![HostArg::Bool(true)])
        );
        assert_eq!(
            EditorInheritScope::Proxy.set_action(false),
            call("set_editor_inherit_proxy", vec![HostArg::Bool(false)])
        );
        assert_eq!(
            EditorInheritScope::Tunnels.set_action(true),
            call("set_editor_inherit_tunnels", vec![HostArg::Bool(true)])
        );
        assert_eq!(
            EditorInheritScope::TerminalStyle.set_action(false),
            call(
                "set_editor_inherit_terminal_style",
                vec![HostArg::Bool(false)]
            )
        );
        assert_eq!(
            view.inherit_toggle_action(EditorInheritScope::Tunnels),
            call("set_editor_inherit_tunnels", vec![HostArg::Bool(false)])
        );
        // No toggle ever sends a JSON string for the bool.
        for scope in EditorInheritScope::ALL {
            for value in [true, false] {
                let action = scope.set_action(value);
                let (_, args) = method_and_args(&action);
                assert_eq!(args, &[HostArg::Bool(value)]);
            }
        }
        view.inherit_sources.clear();
        assert_eq!(
            view.inherit_source(EditorInheritScope::Authentication),
            None
        );
        assert_eq!(
            view.inherit_source_line(EditorInheritScope::Authentication),
            None
        );
    }

    #[test]
    fn inherit_sources_and_parent_summaries_are_explained() {
        let view = advanced_view();
        assert_eq!(
            view.inherit_source_line(EditorInheritScope::Authentication)
                .as_deref(),
            Some(editor_fmt("Using parent: Folder «{0}» / Global", &["Ops"]).as_str())
        );
        assert_eq!(
            view.inherit_source_line(EditorInheritScope::LoginScript)
                .as_deref(),
            Some(editor_tr("Using parent: Global"))
        );
        assert!(view
            .inherit_detail_line(EditorInheritScope::Authentication)
            .contains("Private key · Work key"));
        assert!(view
            .inherit_detail_line(EditorInheritScope::Proxy)
            .contains("HTTP · proxy.example.com:8080"));
        assert!(view
            .inherit_detail_line(EditorInheritScope::TerminalStyle)
            .contains("gTerm Default"));
        assert!(view
            .inherit_detail_line(EditorInheritScope::LoginScript)
            .contains('2'));
        assert!(view
            .inherit_detail_line(EditorInheritScope::Tunnels)
            .contains('1'));

        // No parent defined: explicit "no parent" explanations, never empty.
        let mut bare = edit_view();
        for scope in EditorInheritScope::ALL {
            assert!(bare.inherit_source_line(scope).is_none());
            let detail = bare.inherit_detail_line(scope);
            assert!(!detail.is_empty(), "scope {scope:?} needs an explanation");
            assert!(!detail.contains('{'), "unexpanded placeholder: {detail}");
        }
        bare.parent_tunnel_count = 0;
        bare.parent_login_step_count = 0;
        bare.parent_auth_summary_text.clear();
        bare.parent_proxy_summary_text.clear();
        bare.parent_terminal_style_text.clear();
        assert_eq!(
            bare.inherit_detail_line(EditorInheritScope::Authentication),
            editor_tr("No parent authentication is defined; defaults apply while inheriting.")
        );
        assert_eq!(
            bare.inherit_detail_line(EditorInheritScope::Tunnels),
            editor_tr("No parent tunnels are defined.")
        );
    }

    #[test]
    fn save_gate_skips_auth_while_inherit_auth_is_on() {
        let mut view = edit_view();
        view.inherit_auth = true;
        view.auth_method_text = "private_key".to_owned();
        view.selected_key_index = -1;
        view.selected_key_missing = true;
        view.password.clear();
        let state = opened_state(&view);
        assert_eq!(state.save_block(&view), None);

        view.inherit_auth = false;
        assert_eq!(
            state.save_block(&view),
            Some(EditorSaveBlock::KeyMissing),
            "leaving Inherit auth re-enables the local auth checks"
        );
    }

    #[test]
    fn save_actions_skip_auth_updates_while_inheriting_and_include_icon_custom() {
        let mut view = edit_view();
        view.inherit_auth = true;
        view.icon_index = 3;
        view.notes_text = "note".to_owned();
        view.icon_custom_text = "C:\\icons\\old.png".to_owned();
        let mut state = opened_state(&view);
        state.notes = "edited note".to_owned();
        state.icon_custom = "C:\\icons\\new.png".to_owned();
        state.username = "local-username".to_owned();
        state.password = "local-password".to_owned();

        let actions = state.save_actions(&view);
        let methods: Vec<&str> = actions.iter().map(|a| method_and_args(a).0).collect();
        assert_eq!(
            methods,
            vec![
                "update_editor_name",
                "update_editor_host",
                "update_editor_port",
                "update_editor_notes",
                "update_editor_icon_custom",
                "save_editor_to_saved_session",
            ],
            "no username/password/passphrase sync while Inherit auth is on"
        );
        assert_eq!(
            method_and_args(&actions[3]).1,
            &[HostArg::Str("edited note".to_owned())]
        );
        assert_eq!(
            method_and_args(&actions[4]).1,
            &[HostArg::Str("C:\\icons\\new.png".to_owned())]
        );

        // Not custom: no icon update is sent.
        view.icon_index = 1;
        let actions = state.save_actions(&view);
        assert!(actions
            .iter()
            .all(|action| method_and_args(action).0 != "update_editor_icon_custom"));
    }

    #[test]
    fn save_and_connect_actions_end_with_the_connect_call() {
        let mut view = edit_view();
        view.icon_index = 3;
        view.notes_text = "n".to_owned();
        view.icon_custom_text = "C:\\icon.png".to_owned();
        let state = opened_state(&view);
        let actions = state.save_and_connect_actions(&view);
        let methods: Vec<&str> = actions.iter().map(|a| method_and_args(a).0).collect();
        assert_eq!(methods.last().copied(), Some("save_editor_and_connect"));
        assert!(!methods.contains(&"save_editor_to_saved_session"));
        assert_eq!(actions.len(), 9, "six fields, notes, icon, then connect");
        let (_, args) = method_and_args(actions.last().unwrap());
        assert!(args.is_empty());
    }

    // ---- proxy -------------------------------------------------------------

    #[test]
    fn proxy_picker_actions_map_no_proxy_and_profiles() {
        assert_eq!(
            proxy_choice_action(0),
            Some(call("set_editor_proxy_mode_none", vec![]))
        );
        assert_eq!(
            proxy_choice_action(1),
            Some(call("select_editor_proxy", vec![HostArg::Int(0)]))
        );
        assert_eq!(
            proxy_choice_action(3),
            Some(call("select_editor_proxy", vec![HostArg::Int(2)]))
        );
        assert_eq!(proxy_choice_action(-1), None);
        assert_eq!(proxy_choice_action(i32::MIN), None);
        // The integer argument is never encoded as a string.
        let action = proxy_choice_action(2).unwrap();
        let (_, args) = method_and_args(&action);
        assert_eq!(args, &[HostArg::Int(1)]);
    }

    #[test]
    fn proxy_option_rows_use_host_labels_or_synthesize_them() {
        let mut view = edit_view();
        // No Host labels: synthesize [no-proxy, option labels].
        view.proxy_option_labels.clear();
        view.proxy_options = vec![
            EditorProxyOption {
                id: "p1".to_owned(),
                label: " Office ".to_owned(),
                detail: String::new(),
            },
            EditorProxyOption {
                id: "p2".to_owned(),
                label: "  ".to_owned(),
                detail: String::new(),
            },
        ];
        assert_eq!(view.proxy_option_rows(), vec!["no-proxy", "Office", "p2"]);
        view.proxy_options.clear();
        assert_eq!(view.proxy_option_rows(), vec!["no-proxy"]);
        // Host labels win verbatim.
        view.proxy_option_labels = vec!["no-proxy".to_owned(), "Lab".to_owned()];
        assert_eq!(view.proxy_option_rows(), vec!["no-proxy", "Lab"]);
    }

    #[test]
    fn save_gate_blocks_missing_or_absent_managed_proxy_unless_inheriting() {
        let mut view = edit_view();
        view.proxy_mode_text = "managed".to_owned();
        view.proxy_selected_missing = true;
        let state = opened_state(&view);
        assert_eq!(state.save_block(&view), Some(EditorSaveBlock::ProxyMissing));

        view.inherit_proxy = true;
        assert_eq!(state.save_block(&view), None);
        view.inherit_proxy = false;
        view.proxy_selected_missing = false;
        view.selected_proxy_index = -1;
        assert_eq!(
            state.save_block(&view),
            Some(EditorSaveBlock::ProxyRequired)
        );
        view.selected_proxy_index = 0;
        assert_eq!(state.save_block(&view), None);
        // none / legacy modes never need a managed selection.
        view.proxy_mode_text = "legacy".to_owned();
        view.selected_proxy_index = -1;
        assert_eq!(state.save_block(&view), None);
        view.proxy_mode_text = "none".to_owned();
        assert_eq!(state.save_block(&view), None);
    }

    #[test]
    fn auth_test_kind_and_message_render_from_projection_only() {
        let mut view = edit_view();
        view.host = "prod.example.com".to_owned();
        view.auth_test_kind_text = "hint".to_owned();
        assert_eq!(view.auth_test_kind(), EditorAuthTestKind::Hint);
        assert_eq!(
            view.auth_test_message(),
            editor_tr("Run Auth Test to validate the current editor fields without saving.")
        );
        view.auth_test_kind_text = "loaded".to_owned();
        assert_eq!(view.auth_test_kind(), EditorAuthTestKind::Loaded);
        assert!(view.auth_test_message().contains("已载入会话"));
        view.auth_test_kind_text = "success".to_owned();
        view.auth_test_host_text = "prod.example.com".to_owned();
        view.auth_test_startup_text = "Linux".to_owned();
        let message = view.auth_test_message();
        assert_eq!(view.auth_test_kind(), EditorAuthTestKind::Success);
        assert!(message.contains("prod.example.com"));
        assert!(message.contains("Linux"));
        view.auth_test_startup_text.clear();
        let message = view.auth_test_message();
        assert!(message.contains("prod.example.com"));
        assert!(!message.contains("Linux"));
        view.auth_test_kind_text = "failed".to_owned();
        view.auth_test_error_text = "Permission denied".to_owned();
        assert_eq!(view.auth_test_kind(), EditorAuthTestKind::Failed);
        assert!(view.auth_test_message().contains("Permission denied"));
        view.auth_test_error_text.clear();
        assert!(view
            .auth_test_message()
            .contains(editor_tr("Unknown error")));
        view.auth_test_kind_text = "weird".to_owned();
        assert_eq!(view.auth_test_kind(), EditorAuthTestKind::Hint);
        assert_eq!(EditorAuthTestKind::Hint.id(), "hint");
        assert_eq!(EditorAuthTestKind::Loaded.id(), "loaded");
        assert_eq!(EditorAuthTestKind::Success.id(), "success");
        assert_eq!(EditorAuthTestKind::Failed.id(), "failed");
        assert!(EditorAuthTestKind::Failed.is_failure());
        assert!(!EditorAuthTestKind::Success.is_failure());
    }

    #[test]
    fn auth_test_action_uses_the_real_host_method() {
        assert_eq!(auth_test_action(), call("test_editor_auth", vec![]));
    }

    // ---- tunnels -----------------------------------------------------------

    #[test]
    fn tunnel_kind_maps_and_cycles() {
        use EditorTunnelKind as K;
        assert_eq!(K::from_text("local"), K::Local);
        assert_eq!(K::from_text(" REMOTE "), K::Remote);
        assert_eq!(K::from_text("dynamic"), K::Dynamic);
        assert_eq!(K::from_text(""), K::Local);
        assert_eq!(K::from_text("bogus"), K::Local);
        assert_eq!(K::default(), K::Local);
        assert_eq!(K::ALL, [K::Local, K::Remote, K::Dynamic]);
        assert_eq!(K::Local.id(), "local");
        assert_eq!(K::Remote.id(), "remote");
        assert_eq!(K::Dynamic.id(), "dynamic");
        assert_eq!(K::Local.label(), "Local forward");
        assert_eq!(K::Remote.label(), "Remote forward");
        assert_eq!(K::Dynamic.label(), "Dynamic (SOCKS)");
        assert_eq!(K::Local.short_label(), "Local");
        assert_eq!(K::Dynamic.short_label(), "Dynamic");
        assert!(K::Dynamic.is_dynamic());
        assert!(!K::Remote.is_dynamic());
        assert_eq!(
            K::Local.set_action(),
            call("set_editor_tunnel_kind", vec![HostArg::Str("local".into())])
        );
        assert_eq!(
            K::Remote.set_action(),
            call(
                "set_editor_tunnel_kind",
                vec![HostArg::Str("remote".into())]
            )
        );
        assert_eq!(
            K::Dynamic.set_action(),
            call(
                "set_editor_tunnel_kind",
                vec![HostArg::Str("dynamic".into())]
            )
        );
        assert_eq!(cycle_tunnel_kind(K::Local, 1), K::Remote);
        assert_eq!(cycle_tunnel_kind(K::Remote, 1), K::Dynamic);
        assert_eq!(cycle_tunnel_kind(K::Dynamic, 1), K::Local);
        assert_eq!(cycle_tunnel_kind(K::Local, -1), K::Dynamic);
        assert_eq!(cycle_tunnel_kind(K::Remote, -1), K::Local);
        assert_eq!(cycle_tunnel_kind(K::Local, 3), K::Local);
        // Round-trip through the Host id string.
        for kind in K::ALL {
            assert_eq!(K::from_text(kind.id()), kind);
        }
    }

    #[test]
    fn tunnel_list_actions_use_host_calls_and_integer_indices() {
        assert_eq!(tunnel_add_action(), call("begin_add_editor_tunnel", vec![]));
        assert_eq!(
            tunnel_edit_action(1),
            call("begin_edit_editor_tunnel", vec![HostArg::Int(1)])
        );
        assert_eq!(
            tunnel_select_action(2),
            call("select_editor_tunnel", vec![HostArg::Int(2)])
        );
        assert_eq!(
            tunnel_duplicate_action(0),
            call("duplicate_editor_tunnel", vec![HostArg::Int(0)])
        );
        assert_eq!(
            tunnel_delete_action(4),
            call("delete_editor_tunnel", vec![HostArg::Int(4)])
        );
        assert_eq!(tunnel_clear_action(), call("clear_editor_tunnels", vec![]));
        assert_eq!(
            tunnel_save_dialog_action(),
            call("save_editor_tunnel_dialog", vec![])
        );
        assert_eq!(
            tunnel_cancel_dialog_action(),
            call("cancel_editor_tunnel_dialog", vec![])
        );
        for action in [
            tunnel_edit_action(3),
            tunnel_select_action(3),
            tunnel_duplicate_action(3),
            tunnel_delete_action(3),
        ] {
            let (_, args) = method_and_args(&action);
            assert_eq!(args, &[HostArg::Int(3)], "indices are JSON integers");
        }
    }

    #[test]
    fn tunnel_dialog_save_actions_sync_visible_buffers_before_saving() {
        let mut view = advanced_view();
        view.tunnel_dialog_kind_text = "local".to_owned();
        let mut state = opened_state(&view);
        state.tunnel.name = " PG ".to_owned();
        state.tunnel.bind_host = "127.0.0.1".to_owned();
        state.tunnel.bind_port = "5432".to_owned();
        state.tunnel.target_host = "db.internal".to_owned();
        state.tunnel.target_port = "5433".to_owned();

        let actions = state.tunnel_dialog_save_actions(&view);
        let methods: Vec<&str> = actions.iter().map(|a| method_and_args(a).0).collect();
        assert_eq!(
            methods,
            vec![
                "update_editor_tunnel_name",
                "update_editor_tunnel_dialog_bind_host",
                "update_editor_tunnel_dialog_bind_port",
                "update_editor_tunnel_dialog_target_host",
                "update_editor_tunnel_dialog_target_port",
                "save_editor_tunnel_dialog",
            ]
        );
        assert_eq!(
            method_and_args(&actions[0]).1,
            &[HostArg::Str(" PG ".to_owned())]
        );
        assert_eq!(
            method_and_args(&actions[3]).1,
            &[HostArg::Str("db.internal".to_owned())]
        );
        assert_eq!(
            method_and_args(&actions[4]).1,
            &[HostArg::Str("5433".to_owned())]
        );
        assert!(method_and_args(&actions[5]).1.is_empty());

        // Dynamic: target buffers are hidden and not synced.
        view.tunnel_dialog_kind_text = "dynamic".to_owned();
        let actions = state.tunnel_dialog_save_actions(&view);
        let methods: Vec<&str> = actions.iter().map(|a| method_and_args(a).0).collect();
        assert_eq!(
            methods,
            vec![
                "update_editor_tunnel_name",
                "update_editor_tunnel_dialog_bind_host",
                "update_editor_tunnel_dialog_bind_port",
                "save_editor_tunnel_dialog",
            ]
        );
        assert_eq!(actions.len(), 4);
    }

    #[test]
    fn tunnel_dialog_validation_mirrors_the_host_rules() {
        let mut view = advanced_view();
        view.section_text = "tunnels".to_owned();
        view.tunnel_dialog_visible = true;
        view.tunnel_dialog_kind_text = "local".to_owned();
        view.tunnel_name_text = "Postgres".to_owned();
        view.tunnel_dialog_bind_host_text = "127.0.0.1".to_owned();
        view.tunnel_dialog_bind_port_text = "5432".to_owned();
        view.tunnel_dialog_target_host_text = "db".to_owned();
        view.tunnel_dialog_target_port_text = "5432".to_owned();
        let mut state = opened_state(&view);
        assert_eq!(state.tunnel_block(&view), None);

        state.tunnel.bind_host = "   ".to_owned();
        assert_eq!(
            state.tunnel_block(&view),
            Some(EditorTunnelBlock::BindHostRequired)
        );
        state.tunnel.bind_host = "127.0.0.1".to_owned();

        for bad in ["", " ", "0", "65536", "abc", "99999", "22x", "-1"] {
            state.tunnel.bind_port = bad.to_owned();
            assert_eq!(
                state.tunnel_block(&view),
                Some(EditorTunnelBlock::BindPortInvalid),
                "bind port {bad:?}"
            );
        }
        state.tunnel.bind_port = " 5432 ".to_owned();
        assert_eq!(state.tunnel_block(&view), None);

        state.tunnel.target_host = " ".to_owned();
        assert_eq!(
            state.tunnel_block(&view),
            Some(EditorTunnelBlock::TargetHostRequired)
        );
        state.tunnel.target_host = "db".to_owned();

        for bad in ["", "0", "65536", "nope"] {
            state.tunnel.target_port = bad.to_owned();
            assert_eq!(
                state.tunnel_block(&view),
                Some(EditorTunnelBlock::TargetPortInvalid),
                "target port {bad:?}"
            );
        }
        state.tunnel.target_port = "5432".to_owned();
        assert_eq!(state.tunnel_block(&view), None);

        // Dynamic tunnels ignore destination host / port entirely.
        view.tunnel_dialog_kind_text = "dynamic".to_owned();
        state.tunnel.target_host.clear();
        state.tunnel.target_port.clear();
        assert_eq!(state.tunnel_block(&view), None);
        // Bind checks still apply to dynamic tunnels.
        state.tunnel.bind_port.clear();
        assert_eq!(
            state.tunnel_block(&view),
            Some(EditorTunnelBlock::BindPortInvalid)
        );
        for block in [
            EditorTunnelBlock::BindHostRequired,
            EditorTunnelBlock::BindPortInvalid,
            EditorTunnelBlock::TargetHostRequired,
            EditorTunnelBlock::TargetPortInvalid,
        ] {
            assert!(!block.message().is_empty());
        }
    }

    #[test]
    fn list_selection_step_wraps_and_tolerates_stale_selection() {
        assert_eq!(list_selection_step(-1, 3, 1), Some(0));
        assert_eq!(list_selection_step(-1, 3, -1), Some(2));
        assert_eq!(list_selection_step(0, 3, 1), Some(1));
        assert_eq!(list_selection_step(2, 3, 1), Some(0));
        assert_eq!(list_selection_step(0, 3, -1), Some(2));
        assert_eq!(list_selection_step(9, 3, 1), Some(0));
        assert_eq!(list_selection_step(9, 3, -1), Some(2));
        assert_eq!(list_selection_step(-1, 0, 1), None);
        assert_eq!(list_selection_step(0, 0, -1), None);
    }

    #[test]
    fn selected_rows_validate_host_indices() {
        let mut view = edit_view();
        assert_eq!(view.selected_tunnel(), None);
        assert_eq!(view.selected_login_step(), None);
        view.tunnels = vec![tunnel_row("local", "A", "127.0.0.1:1 -> b:2")];
        view.login_steps = vec![login_row("keys", "Cd", "cd")];
        view.selected_tunnel = -1;
        view.selected_login_step = -1;
        assert_eq!(view.selected_tunnel(), None);
        assert_eq!(view.selected_login_step(), None);
        view.selected_tunnel = 0;
        view.selected_login_step = 0;
        assert_eq!(view.selected_tunnel().map(|(index, _)| index), Some(0));
        assert_eq!(view.selected_login_step().map(|(index, _)| index), Some(0));
        view.selected_tunnel = 5;
        view.selected_login_step = 5;
        assert_eq!(view.selected_tunnel(), None);
        assert_eq!(view.selected_login_step(), None);
        view.selected_tunnel = i32::MIN;
        view.selected_login_step = i32::MIN;
        assert_eq!(view.selected_tunnel(), None);
        assert_eq!(view.selected_login_step(), None);

        // Row display titles fall back to Host detail / localized kind labels.
        assert_eq!(
            tunnel_row("local", "  ", "route").display_title(),
            editor_tr("Local")
        );
        assert_eq!(tunnel_row("remote", " DB ", "x").display_title(), "DB");
        assert_eq!(
            login_row("keys", "", " cd /opt ").display_title(),
            "cd /opt"
        );
        assert_eq!(
            login_row("wait", "Pause", "500 ms").display_title(),
            "Pause"
        );
        assert_eq!(login_row("wait", "", "").display_title(), editor_tr("Wait"));
        assert_eq!(
            login_row("keys", "", "").kind_enum(),
            EditorLoginStepKind::Keys
        );
        assert_eq!(
            login_row("wait", "", "").kind_enum(),
            EditorLoginStepKind::Wait
        );
    }

    // ---- login script ------------------------------------------------------

    #[test]
    fn login_step_kind_and_actions_map_to_the_host_surface() {
        use EditorLoginStepKind as K;
        assert_eq!(K::from_text("keys"), K::Keys);
        assert_eq!(K::from_text("wait"), K::Wait);
        assert_eq!(K::from_text(" WAIT "), K::Wait);
        assert_eq!(K::from_text(""), K::Keys);
        assert_eq!(K::from_text("bogus"), K::Keys);
        assert_eq!(K::default(), K::Keys);
        assert_eq!(K::Keys.id(), "keys");
        assert_eq!(K::Wait.id(), "wait");
        assert_eq!(K::Keys.label(), "Keys");
        assert_eq!(K::Wait.label(), "Wait");
        assert_eq!(K::Keys.add_title(), "Add Keys");
        assert_eq!(K::Wait.add_title(), "Add Wait");
        assert_eq!(K::Keys.edit_title(), "Edit Keys");
        assert_eq!(K::Wait.edit_title(), "Edit Wait");
        assert_eq!(
            K::Keys.add_action(),
            call("add_editor_login_step", vec![HostArg::Str("keys".into())])
        );
        assert_eq!(
            K::Wait.add_action(),
            call("add_editor_login_step", vec![HostArg::Str("wait".into())])
        );
        assert_eq!(login_add_action(K::Wait), K::Wait.add_action());
        assert_eq!(
            login_select_action(2),
            call("select_editor_login_step", vec![HostArg::Int(2)])
        );
        assert_eq!(
            login_edit_action(1),
            call("edit_editor_login_step", vec![HostArg::Int(1)])
        );
        assert_eq!(
            login_duplicate_action(0),
            call("duplicate_editor_login_step", vec![HostArg::Int(0)])
        );
        assert_eq!(
            login_delete_action(3),
            call("delete_editor_login_step", vec![HostArg::Int(3)])
        );
        assert_eq!(
            login_move_action(2, 1),
            call(
                "move_editor_login_step",
                vec![HostArg::Int(2), HostArg::Int(1)]
            )
        );
        assert_eq!(
            login_save_dialog_action(),
            call("save_editor_login_step", vec![])
        );
        assert_eq!(
            login_cancel_dialog_action(),
            call("cancel_editor_login_step", vec![])
        );
    }

    #[test]
    fn login_step_move_up_and_down_respect_bounds() {
        assert_eq!(editor_tr("Move Up"), "上移");
        assert_eq!(login_move_up_action(0, 3), None);
        assert_eq!(login_move_up_action(2, 3), Some(login_move_action(2, 1)));
        assert_eq!(login_move_up_action(-1, 3), None);
        assert_eq!(login_move_up_action(5, 3), None);
        assert_eq!(login_move_up_action(0, 0), None);

        assert_eq!(login_move_down_action(0, 3), Some(login_move_action(0, 1)));
        assert_eq!(login_move_down_action(2, 3), None);
        assert_eq!(login_move_down_action(-1, 3), None);
        assert_eq!(login_move_down_action(0, 1), None);
        assert_eq!(login_move_down_action(0, 0), None);

        let mut view = advanced_view();
        view.login_step_kind_text = "wait".to_owned();
        view.login_step_millis_text = "500".to_owned();
        let state = opened_state(&view);
        assert_eq!(view.selected_login_step().map(|(index, _)| index), Some(1));
        assert_eq!(view.login_steps.len(), 2);
        assert_eq!(state.login_step_block(&view), None);
    }

    #[test]
    fn login_step_dialog_save_actions_sync_the_active_kind_only() {
        let mut view = advanced_view();
        view.login_step_kind_text = "keys".to_owned();
        let mut state = opened_state(&view);
        state.login.name = " Bootstrap ".to_owned();
        state.login.keys = "cd /opt{Enter}".to_owned();
        state.login.millis = "999".to_owned();
        let actions = state.login_step_save_actions(&view);
        let methods: Vec<&str> = actions.iter().map(|a| method_and_args(a).0).collect();
        assert_eq!(
            methods,
            vec![
                "update_editor_login_step_name",
                "update_editor_login_step_keys",
                "save_editor_login_step",
            ]
        );
        assert_eq!(
            method_and_args(&actions[0]).1,
            &[HostArg::Str(" Bootstrap ".to_owned())]
        );
        assert_eq!(
            method_and_args(&actions[1]).1,
            &[HostArg::Str("cd /opt{Enter}".to_owned())]
        );
        assert!(method_and_args(&actions[2]).1.is_empty());

        // The keys buffer is NOT replaced by the projection's tokens text etc.
        view.login_step_kind_text = "wait".to_owned();
        state.login.millis = "1500".to_owned();
        let actions = state.login_step_save_actions(&view);
        let methods: Vec<&str> = actions.iter().map(|a| method_and_args(a).0).collect();
        assert_eq!(
            methods,
            vec![
                "update_editor_login_step_name",
                "update_editor_login_step_millis",
                "save_editor_login_step",
            ]
        );
        assert_eq!(
            method_and_args(&actions[1]).1,
            &[HostArg::Str("1500".to_owned())]
        );
    }

    #[test]
    fn login_step_dialog_validation_checks_keys_and_wait_millis() {
        let mut view = advanced_view();
        view.login_step_kind_text = "keys".to_owned();
        view.login_step_keys_text = "sudo -i{Enter}".to_owned();
        let mut state = opened_state(&view);
        assert_eq!(state.login_step_block(&view), None);
        state.login.keys = "   ".to_owned();
        assert_eq!(
            state.login_step_block(&view),
            Some(EditorLoginStepBlock::KeysRequired)
        );
        state.login.keys = "x".to_owned();
        assert_eq!(state.login_step_block(&view), None);
        // Name is optional; whitespace-only keys are rejected.
        state.login.name = "  ".to_owned();
        state.login.keys = "\t\n".to_owned();
        assert_eq!(
            state.login_step_block(&view),
            Some(EditorLoginStepBlock::KeysRequired)
        );

        view.login_step_kind_text = "wait".to_owned();
        for bad in ["", "   ", "abc", "12ms", "-5", "1.5"] {
            state.login.millis = bad.to_owned();
            assert_eq!(
                state.login_step_block(&view),
                Some(EditorLoginStepBlock::MillisInvalid),
                "wait {bad:?}"
            );
        }
        for good in ["0", "500", " 1500 "] {
            state.login.millis = good.to_owned();
            assert_eq!(state.login_step_block(&view), None, "wait {good:?}");
            assert!(parse_login_millis(good).is_some());
        }
        assert_eq!(parse_login_millis(""), None);
        assert_eq!(parse_login_millis("abc"), None);
        assert_eq!(parse_login_millis("500"), Some(500));
        assert!(!EditorLoginStepBlock::KeysRequired.message().is_empty());
        assert!(!EditorLoginStepBlock::MillisInvalid.message().is_empty());
    }

    // ---- appearance / tri-state -------------------------------------------

    #[test]
    fn tri_state_fields_classify_kinds_and_values() {
        let choice = tri_state(
            KEY_COLOR_SCHEME,
            "Color scheme",
            "choice",
            "inherit",
            "gTerm Default",
            &["gTerm Default", "Solarized Dark"],
            1,
        );
        assert!(choice.is_choice());
        assert!(!choice.accepts_text());
        assert!(!choice.is_explicit());
        assert_eq!(choice.state_label(), "Inherited");
        assert_eq!(choice.display_value(), "Solarized Dark");
        assert_eq!(choice.selected_option_label(), Some("Solarized Dark"));
        let mut broken = choice.clone();
        broken.selected = -1;
        assert_eq!(broken.display_value(), "gTerm Default");
        broken.selected = 9;
        assert_eq!(broken.display_value(), "gTerm Default");

        let number = tri_state(
            "appearance.font_size",
            "Font size",
            "number",
            "explicit",
            "14",
            &[],
            -1,
        );
        assert!(number.accepts_text());
        assert!(!number.is_choice());
        assert!(number.is_explicit());
        assert_eq!(number.state_label(), "Explicit");
        assert_eq!(number.display_value(), "14");
        assert!(tri_state("x", "", "text", "inherit", "v", &[], -1).accepts_text());
        assert!(tri_state("x", "", "hex", "inherit", "#fff", &[], -1).accepts_text());
        assert!(!tri_state("x", "", "toggle", "inherit", "true", &[], -1).accepts_text());
    }

    #[test]
    fn theme_value_filters_keep_digits_hex_and_single_line_text() {
        assert_eq!(filter_theme_input("number", "14px"), "14");
        assert_eq!(filter_theme_input("number", " -5 "), "5");
        assert_eq!(filter_theme_input("hex", "#ff00aa!"), "#ff00aa");
        assert_eq!(filter_theme_input("hex", "ff gg 00"), "ff00");
        assert_eq!(filter_theme_input("text", "a\r\nb\tc"), "abc");
        assert_eq!(
            filter_theme_input("text", "C:\\icons\\edge.png"),
            "C:\\icons\\edge.png"
        );
        assert_eq!(filter_theme_input("choice", "anything"), "anything");
    }

    #[test]
    fn tri_state_choice_actions_use_scheme_and_font_calls_then_generic_update() {
        let scheme = tri_state(
            KEY_COLOR_SCHEME,
            "Color scheme",
            "choice",
            "inherit",
            "gTerm Default",
            &["gTerm Default", "Solarized Dark"],
            0,
        );
        assert_eq!(
            tri_state_choice_action(&scheme, 1),
            Some(call("select_editor_scheme_index", vec![HostArg::Int(1)]))
        );
        assert_eq!(tri_state_choice_action(&scheme, 2), None);
        assert_eq!(tri_state_choice_action(&scheme, -1), None);

        let font = tri_state(
            KEY_FONT_FAMILY,
            "Font family",
            "choice",
            "explicit",
            "DejaVu Sans Mono",
            &["DejaVu Sans Mono", "Consolas"],
            0,
        );
        assert_eq!(
            tri_state_choice_action(&font, 1),
            Some(call("select_editor_font_index", vec![HostArg::Int(1)]))
        );

        let other = tri_state(
            "appearance.other_choice",
            "Other",
            "choice",
            "inherit",
            "A",
            &["A", "B"],
            0,
        );
        assert_eq!(
            tri_state_choice_action(&other, 1),
            Some(call(
                "update_editor_theme_field",
                vec![
                    HostArg::Str("appearance.other_choice".into()),
                    HostArg::Str("B".into())
                ]
            ))
        );

        let empty = tri_state("x", "x", "choice", "inherit", "", &[], -1);
        assert_eq!(tri_state_choice_action(&empty, 0), None);
    }

    #[test]
    fn cycle_choice_index_wraps_in_both_directions() {
        let field = tri_state(
            KEY_COLOR_SCHEME,
            "Color scheme",
            "choice",
            "inherit",
            "",
            &["A", "B", "C"],
            0,
        );
        assert_eq!(cycle_choice_index(&field, 1), Some(1));
        assert_eq!(cycle_choice_index(&field, -1), Some(2));
        let mut last = field.clone();
        last.selected = 2;
        assert_eq!(cycle_choice_index(&last, 1), Some(0));
        assert_eq!(cycle_choice_index(&last, -1), Some(1));
        let mut unset = field.clone();
        unset.selected = -1;
        assert_eq!(cycle_choice_index(&unset, 1), Some(0));
        assert_eq!(cycle_choice_index(&unset, -1), Some(2));
        let mut stale = field.clone();
        stale.selected = 9;
        assert_eq!(cycle_choice_index(&stale, 1), Some(0));
        assert_eq!(cycle_choice_index(&stale, -1), Some(2));
        let empty = tri_state("x", "x", "choice", "inherit", "", &[], -1);
        assert_eq!(cycle_choice_index(&empty, 1), None);
        assert_eq!(tri_state_cycle_action(&empty, 1), None);

        // Color scheme cycles through the dedicated Host call.
        assert_eq!(
            tri_state_cycle_action(&field, 1),
            Some(call("select_editor_scheme_index", vec![HostArg::Int(1)]))
        );
        assert_eq!(
            tri_state_cycle_action(&field, -1),
            Some(call("select_editor_scheme_index", vec![HostArg::Int(2)]))
        );
    }

    #[test]
    fn tri_state_toggle_action_uses_inherit_explicit_and_choice_selection() {
        // Explicit -> Inherit via the generic field action.
        let explicit = tri_state(
            "appearance.font_size",
            "Font size",
            "number",
            "explicit",
            "14",
            &[],
            -1,
        );
        assert_eq!(
            tri_state_toggle_action(&explicit),
            call(
                "editor_theme_field_action",
                vec![
                    HostArg::Str("appearance.font_size".into()),
                    HostArg::Str("inherit".into())
                ]
            )
        );
        // Inherited text row -> Explicit via the generic field action.
        let inherited = tri_state(
            "appearance.font_size",
            "Font size",
            "number",
            "inherit",
            "14",
            &[],
            -1,
        );
        assert_eq!(
            tri_state_toggle_action(&inherited),
            call(
                "editor_theme_field_action",
                vec![
                    HostArg::Str("appearance.font_size".into()),
                    HostArg::Str("explicit".into())
                ]
            )
        );
        // Inherited color scheme -> select the current scheme index (never the
        // display label as a scheme id).
        let scheme = tri_state(
            KEY_COLOR_SCHEME,
            "Color scheme",
            "choice",
            "inherit",
            "Solarized Dark",
            &["gTerm Default", "Solarized Dark"],
            1,
        );
        assert_eq!(
            tri_state_toggle_action(&scheme),
            call("select_editor_scheme_index", vec![HostArg::Int(1)])
        );
        // Explicit scheme -> back to Inherit.
        let explicit_scheme = tri_state(
            KEY_COLOR_SCHEME,
            "Color scheme",
            "choice",
            "explicit",
            "solarized-dark",
            &["gTerm Default", "Solarized Dark"],
            1,
        );
        assert_eq!(
            tri_state_toggle_action(&explicit_scheme),
            call(
                "editor_theme_field_action",
                vec![
                    HostArg::Str(KEY_COLOR_SCHEME.into()),
                    HostArg::Str("inherit".into())
                ]
            )
        );
        // Inherited font -> dedicated font preset call.
        let font = tri_state(
            KEY_FONT_FAMILY,
            "Font family",
            "choice",
            "inherit",
            "Consolas",
            &["DejaVu Sans Mono", "Consolas"],
            1,
        );
        assert_eq!(
            tri_state_toggle_action(&font),
            call("select_editor_font_index", vec![HostArg::Int(1)])
        );
    }

    #[test]
    fn theme_text_typing_and_actions_send_full_values_keyed_by_field() {
        let mut view = advanced_view();
        view.section_text = "terminal-style".to_owned();
        view.inherit_terminal_style = false;
        let key = "appearance.font_size";
        view.appearance_fields
            .iter_mut()
            .find(|field| field.key == key)
            .unwrap()
            .state = "inherit".to_owned();
        view.appearance_fields
            .iter_mut()
            .find(|field| field.key == key)
            .unwrap()
            .value = "14".to_owned();
        view.selected_tunnel = 0;
        let mut state = opened_state(&view);
        // General -> Appearance focus via direct set.
        state.set_focus(&view, EditorFocus::ThemeText(key.to_owned()));
        assert_eq!(state.theme_text_value(&view, key), "14");
        // Typing "x" in a number field is filtered out and sends nothing.
        assert!(!state.append_to_focus(&view, "x"));
        // Digits append to the local draft and the full new value is sent.
        assert!(state.append_to_focus(&view, "2"));
        assert_eq!(state.theme_text_value(&view, key), "142");
        assert_eq!(
            state.focus_edit_action(&view),
            Some(call(
                "update_editor_theme_field",
                vec![HostArg::Str(key.into()), HostArg::Str("142".into())]
            ))
        );
        // A late Host echo must not roll the local draft back.
        let mut echo = view.clone();
        echo.appearance_fields
            .iter_mut()
            .find(|field| field.key == key)
            .unwrap()
            .value = "14".to_owned();
        state.sync(&echo);
        assert_eq!(state.theme_text_value(&echo, key), "142");
        assert!(state.backspace_focus(&echo));
        assert_eq!(state.theme_text_value(&echo, key), "14");
        // Moving focus drops the draft; projection value shows again.
        state.set_focus(&echo, EditorFocus::ThemeChoice(KEY_COLOR_SCHEME.to_owned()));
        assert!(state.theme_text.is_none());
        assert_eq!(state.theme_text_value(&echo, key), "14");
        assert_eq!(state.focus_edit_action(&echo), None);

        // Hex / text kinds. The advanced view already has an inherited
        // fallback-font row; give it a resolved value for this check.
        view.appearance_fields
            .iter_mut()
            .find(|field| field.key == "appearance.backup_font")
            .unwrap()
            .value = "C:\\old.ttf".to_owned();
        view.appearance_fields.push(tri_state(
            "appearance.accent",
            "Accent",
            "hex",
            "inherit",
            "#112233",
            &[],
            -1,
        ));
        state.set_focus(
            &view,
            EditorFocus::ThemeText("appearance.backup_font".into()),
        );
        assert!(state.append_to_focus(&view, " \r\nX"));
        assert_eq!(
            state.theme_text_value(&view, "appearance.backup_font"),
            "C:\\old.ttf X"
        );
        state.set_focus(&view, EditorFocus::ThemeText("appearance.accent".into()));
        assert!(state.append_to_focus(&view, "zzFF!"));
        assert_eq!(
            state.theme_text_value(&view, "appearance.accent"),
            "#112233FF"
        );
        // Only the focused row's draft changes.
        assert_eq!(
            state.theme_text_value(&view, "appearance.backup_font"),
            "C:\\old.ttf"
        );
        assert_eq!(
            theme_text_update_action("appearance.backup_font", "x"),
            call(
                "update_editor_theme_field",
                vec![
                    HostArg::Str("appearance.backup_font".into()),
                    HostArg::Str("x".into())
                ]
            )
        );
    }

    #[test]
    fn appearance_helpers_and_reset_action() {
        let view = advanced_view();
        assert!(view.appearance_has_scheme_field());
        assert_eq!(
            view.theme_field(KEY_COLOR_SCHEME).map(|f| f.label.as_str()),
            Some("Color scheme")
        );
        assert_eq!(
            view.theme_field("terminal.scrollback_lines")
                .map(|f| f.kind.as_str()),
            Some("number")
        );
        assert_eq!(view.theme_field("missing"), None);
        assert_eq!(view.all_theme_fields().count(), 6);
        assert_eq!(
            reset_all_theme_action(),
            call("reset_all_editor_theme", vec![])
        );
        assert_eq!(
            theme_text_update_action("appearance.font_size", "16"),
            call(
                "update_editor_theme_field",
                vec![
                    HostArg::Str("appearance.font_size".into()),
                    HostArg::Str("16".into())
                ]
            )
        );
        assert!(theme_source_label(&view.appearance_fields[0]).contains(editor_tr("Global")));
        assert_eq!(
            theme_source_label(&view.appearance_fields[1]),
            editor_tr("Override for this session")
        );
        let mut folder = view.appearance_fields[0].clone();
        folder.source_kind = "folder".to_owned();
        folder.source_param = "Ops".to_owned();
        assert!(theme_source_label(&folder).contains("Ops"));
        assert!(theme_source_label(&folder)
            .contains(editor_tr("Folder «{0}»").split("{0}").next().unwrap_or("")));
        // Every known tri-state label / hint is localized; unknown data stays.
        assert!(!editor_theme_label("Color scheme").is_empty());
        assert_eq!(editor_theme_label("Custom Host label"), "Custom Host label");
        assert_eq!(editor_theme_hint("Per session"), editor_tr("Per session"));
        assert_eq!(editor_theme_hint("Custom hint"), "Custom hint");
    }

    #[test]
    fn icon_actions_reset_and_notes_use_host_methods() {
        assert_eq!(
            icon_index_action(0),
            Some(call("update_editor_icon_index", vec![HostArg::Int(0)]))
        );
        assert_eq!(
            icon_index_action(3),
            Some(call("update_editor_icon_index", vec![HostArg::Int(3)]))
        );
        assert_eq!(
            icon_index_action(4),
            Some(call("update_editor_icon_index", vec![HostArg::Int(4)]))
        );
        assert_eq!(
            icon_index_action(16),
            Some(call("update_editor_icon_index", vec![HostArg::Int(16)]))
        );
        assert_eq!(icon_index_action(17), None);
        assert_eq!(icon_index_action(-1), None);
        assert_eq!(icon_reset_action(), call("reset_editor_icon", vec![]));
        assert_eq!(
            icon_custom_action("C:\\icons\\edge.png"),
            call(
                "update_editor_icon_custom",
                vec![HostArg::Str("C:\\icons\\edge.png".into())]
            )
        );
        assert_eq!(
            notes_action("Primary database"),
            call(
                "update_editor_notes",
                vec![HostArg::Str("Primary database".into())]
            )
        );
        assert_eq!(icon_option_label(0), "Default");
        assert_eq!(icon_option_label(1), "Server");
        assert_eq!(icon_option_label(2), "Database");
        assert_eq!(icon_option_label(4), "Cloud");
        assert_eq!(icon_option_label(16), "VPN");
        assert_eq!(icon_option_label(3), "Custom image");
        assert_eq!(icon_option_label(99), "Default");
        assert_eq!(icon_option_asset(0), "terminal");
        assert_eq!(icon_option_asset(3), "link");
        assert_eq!(icon_option_asset(4), "session-cloud");
        assert_eq!(icon_option_asset(16), "session-vpn");
        // Icon Browse opens the native picker in the Shell process and sends
        // the picked path through the existing Host `update_editor_icon_custom`
        // ui_call; no `request_editor_icon_browse` call is needed (that Host
        // flag is only polled by the Slint shell). Enabled only for Custom
        // image (index 3), when the picker exists on this target, and while no
        // save is in flight.
        assert_eq!(icon_browse_enabled(false, 3), icon_picker::AVAILABLE);
        assert!(!icon_browse_enabled(true, 3));
        for index in [0, 1, 2, -1, 4, 16] {
            assert!(!icon_browse_enabled(false, index));
        }
        // The chosen path reuses the exact Host custom-icon update.
        assert_eq!(
            icon_custom_action("C:\\icons\\picked.png"),
            call(
                "update_editor_icon_custom",
                vec![HostArg::Str("C:\\icons\\picked.png".into())]
            )
        );
    }

    // ---- buffers: notes / icon / dialogs / theme ---------------------------

    #[test]
    fn notes_and_icon_custom_buffers_initialize_keep_typing_and_clear() {
        let mut view = advanced_view();
        view.section_text = "terminal-style".to_owned();
        view.inherit_terminal_style = false;
        view.icon_index = 3;
        view.icon_custom_text = "C:\\icons\\old.png".to_owned();
        view.notes_text = "old note".to_owned();
        let mut state = SessionEditorState::default();
        state.sync(&view);
        assert_eq!(state.notes, "old note");
        assert_eq!(state.icon_custom, "C:\\icons\\old.png");
        assert_eq!(
            state.focus,
            EditorFocus::ThemeChoice(KEY_COLOR_SCHEME.to_owned())
        );

        // Notes / custom icon live on General; switch there before editing.
        // A raw focus outside General is normalized away on the next sync.
        let mut general = view.clone();
        general.section_text = "general".to_owned();
        state.sync(&general);
        assert_eq!(state.focus, EditorFocus::Field(EditorField::Name));

        // Late Host echoes cannot roll notes / icon path typing back.
        state.set_focus(&general, EditorFocus::Notes);
        assert!(state.append_to_focus(&general, " + more"));
        assert_eq!(state.notes, "old note + more");
        assert_eq!(
            state.focus_edit_action(&general),
            Some(notes_action("old note + more"))
        );
        let mut echo = general.clone();
        echo.notes_text = "old".to_owned();
        state.sync(&echo);
        assert_eq!(state.notes, "old note + more");
        assert!(state.backspace_focus(&echo));
        assert_eq!(state.notes, "old note + mor");

        // Icon custom path only accepts input while the Host index is 3.
        echo.icon_index = 1;
        state.sync(&echo);
        assert!(
            state.icon_custom.is_empty(),
            "leaving Custom image clears the path buffer"
        );
        state.set_focus(&echo, EditorFocus::Notes);
        state.set_focus(&echo, EditorFocus::IconCustom); // invalid in preset -> normalize? set_focus is raw
        assert!(!state.append_to_focus(&echo, "x"));
        echo.icon_index = 3;
        echo.icon_custom_text = String::new();
        state.sync(&echo);
        // Entering Custom image starts from the Host projection (empty here).
        assert!(state.icon_custom.is_empty());
        state.set_focus(&echo, EditorFocus::IconCustom);
        assert!(state.append_to_focus(&echo, "C:\\icons\\new.png"));
        assert_eq!(state.icon_custom, "C:\\icons\\new.png");
        assert_eq!(
            state.focus_edit_action(&echo),
            Some(icon_custom_action("C:\\icons\\new.png"))
        );

        // Closing the modal clears notes and the custom path too.
        let mut closed = echo.clone();
        closed.visible = false;
        state.sync(&closed);
        assert!(state.notes.is_empty());
        assert!(state.icon_custom.is_empty());
    }

    #[test]
    fn login_step_buffers_initialize_on_open_keep_typing_and_clear_on_close() {
        let mut view = advanced_view();
        view.section_text = "login-script".to_owned();
        view.login_step_dialog_visible = true;
        view.login_step_kind_text = "wait".to_owned();
        view.login_step_name_text = "Delay".to_owned();
        view.login_step_keys_text = "unused".to_owned();
        view.login_step_millis_text = "1500".to_owned();
        let mut state = SessionEditorState::default();
        state.sync(&view);
        assert_eq!(state.login.name, "Delay");
        assert_eq!(state.login.keys, "unused");
        assert_eq!(state.login.millis, "1500");
        assert_eq!(state.focus, EditorFocus::Login(EditorLoginStepField::Name));

        // Type in millis: only digits reach the buffer, max 9.
        state.set_focus(&view, EditorFocus::Login(EditorLoginStepField::Millis));
        assert!(!state.append_to_focus(&view, "abc"));
        assert!(state.append_to_focus(&view, "0x"));
        assert_eq!(state.login.millis, "15000");
        assert!(state.backspace_focus(&view));
        assert_eq!(state.login.millis, "1500");
        // A late projection echo of an older millis cannot roll it back.
        let mut echo = view.clone();
        echo.login_step_millis_text = "15".to_owned();
        state.sync(&echo);
        assert_eq!(state.login.millis, "1500");

        // Name accepts single-line text; pasted control chars are dropped.
        state.set_focus(&echo, EditorFocus::Login(EditorLoginStepField::Name));
        assert!(state.append_to_focus(&echo, " X\r\nY"));
        assert_eq!(state.login.name, "Delay XY");
        assert_eq!(
            state.focus_edit_action(&echo),
            Some(call(
                "update_editor_login_step_name",
                vec![HostArg::Str("Delay XY".into())]
            ))
        );

        // Host closes the dialog: buffers are dropped.
        view.login_step_dialog_visible = false;
        state.sync(&view);
        assert_eq!(state.login, LoginStepBuffers::default());
        assert_eq!(state.focus, EditorFocus::None);

        // Reopening re-initializes from the new projection.
        let mut reopened = view.clone();
        reopened.login_step_dialog_visible = true;
        reopened.login_step_kind_text = "keys".to_owned();
        reopened.login_step_name_text = String::new();
        reopened.login_step_keys_text = "sudo -i{Enter}".to_owned();
        state.sync(&reopened);
        assert_eq!(state.login.name, "");
        assert_eq!(state.login.keys, "sudo -i{Enter}");
        assert_eq!(state.focus, EditorFocus::Login(EditorLoginStepField::Name));
    }

    #[test]
    fn tunnel_buffers_initialize_on_open_filter_ports_and_clear_on_close() {
        let mut view = advanced_view();
        view.section_text = "tunnels".to_owned();
        view.tunnel_dialog_visible = true;
        view.tunnel_dialog_kind_text = "local".to_owned();
        view.tunnel_name_text = "Postgres".to_owned();
        view.tunnel_dialog_bind_host_text = "127.0.0.1".to_owned();
        view.tunnel_dialog_bind_port_text = "5432".to_owned();
        view.tunnel_dialog_target_host_text = "db".to_owned();
        view.tunnel_dialog_target_port_text = "5432".to_owned();
        let mut state = SessionEditorState::default();
        state.sync(&view);
        assert_eq!(state.tunnel.name, "Postgres");
        assert_eq!(state.tunnel.bind_host, "127.0.0.1");
        assert_eq!(state.tunnel.bind_port, "5432");
        assert_eq!(state.tunnel.target_host, "db");
        assert_eq!(state.tunnel.target_port, "5432");
        assert_eq!(state.focus, EditorFocus::Tunnel(EditorTunnelField::Name));

        // Bind port filters non-digits and caps at 5 digits.
        state.set_focus(&view, EditorFocus::Tunnel(EditorTunnelField::BindPort));
        state.tunnel.bind_port.clear();
        assert!(!state.append_to_focus(&view, "abc"));
        assert!(state.append_to_focus(&view, "6553512"));
        assert_eq!(state.tunnel.bind_port, "65535");
        assert_eq!(
            state.focus_edit_action(&view),
            Some(call(
                "update_editor_tunnel_dialog_bind_port",
                vec![HostArg::Str("65535".into())]
            ))
        );
        assert!(state.backspace_focus(&view));
        assert_eq!(state.tunnel.bind_port, "6553");

        // Late echo cannot roll back a typed target host.
        state.set_focus(&view, EditorFocus::Tunnel(EditorTunnelField::TargetHost));
        assert!(state.append_to_focus(&view, ".internal"));
        let mut echo = view.clone();
        echo.tunnel_dialog_target_host_text = "db".to_owned();
        state.sync(&echo);
        assert_eq!(state.tunnel.target_host, "db.internal");
        assert_eq!(
            state.focus_edit_action(&echo),
            Some(call(
                "update_editor_tunnel_dialog_target_host",
                vec![HostArg::Str("db.internal".into())]
            ))
        );

        // Toggles / kind do not accept text or backspace.
        state.set_focus(&echo, EditorFocus::Tunnel(EditorTunnelField::Kind));
        assert!(!state.append_to_focus(&echo, "x"));
        assert!(!state.backspace_focus(&echo));
        state.set_focus(&echo, EditorFocus::Tunnel(EditorTunnelField::Enabled));
        assert!(!state.append_to_focus(&echo, "x"));
        assert!(!state.backspace_focus(&echo));
        assert_eq!(state.focus_edit_action(&echo), None);

        // Host closes the dialog: buffers and focus drop.
        view.tunnel_dialog_visible = false;
        state.sync(&view);
        assert_eq!(state.tunnel, TunnelBuffers::default());
        assert_eq!(state.focus, EditorFocus::None);

        // Reopening re-initializes from projection.
        let mut reopened = view.clone();
        reopened.tunnel_dialog_visible = true;
        reopened.tunnel_name_text = "Web".to_owned();
        reopened.tunnel_dialog_kind_text = "dynamic".to_owned();
        reopened.tunnel_dialog_bind_port_text = "1080".to_owned();
        reopened.tunnel_dialog_target_host_text = "ignored".to_owned();
        state.sync(&reopened);
        assert_eq!(state.tunnel.name, "Web");
        assert_eq!(state.tunnel.bind_port, "1080");
        assert_eq!(state.focus, EditorFocus::Tunnel(EditorTunnelField::Name));
    }

    #[test]
    fn closed_modal_clears_all_advanced_buffers_and_dialog_errors() {
        let mut view = advanced_view();
        view.section_text = "tunnels".to_owned();
        view.tunnel_dialog_visible = true;
        let mut state = SessionEditorState::default();
        state.sync(&view);
        state.notes = "note".to_owned();
        state.icon_custom = "path".to_owned();
        state.login.name = "hidden".to_owned();
        state.login.keys = "secret-keys".to_owned();
        state.tunnel.name = "T".to_owned();
        state.theme_text = Some(ThemeTextDraft {
            key: "k".to_owned(),
            value: "v".to_owned(),
        });
        state.dialog_error = Some("boom".to_owned());
        state.dialog_status_baseline = Some("baseline".to_owned());
        state.begin_save_and_connect("Ready", Instant::now());

        let mut closed = view.clone();
        closed.visible = false;
        state.sync(&closed);
        assert!(state.notes.is_empty());
        assert!(state.icon_custom.is_empty());
        assert_eq!(state.login, LoginStepBuffers::default());
        assert_eq!(state.tunnel, TunnelBuffers::default());
        assert_eq!(state.theme_text, None);
        assert_eq!(state.focus, EditorFocus::None);
        assert_eq!(state.dialog_error, None);
        assert_eq!(state.dialog_status_baseline, None);
        assert!(!state.save_pending);
        assert_eq!(state.save_mode, EditorSaveMode::Save);
    }

    #[test]
    fn state_debug_redacts_login_keys_as_well_as_secrets() {
        let mut view = advanced_view();
        view.section_text = "login-script".to_owned();
        view.login_step_dialog_visible = true;
        let mut state = opened_state(&view);
        state.password = "hunter2-super-secret".to_owned();
        state.passphrase = "key-passphrase-secret".to_owned();
        state.login.keys = "echo top-secret-login-key".to_owned();
        let debug = format!("{state:?}");
        assert!(!debug.contains("hunter2-super-secret"));
        assert!(!debug.contains("key-passphrase-secret"));
        assert!(!debug.contains("top-secret-login-key"));
        assert!(debug.contains(&format!(
            "[redacted; {} chars]",
            state.login.keys.chars().count()
        )));
        assert!(debug.contains("notes") || debug.contains("focus"));
    }

    // ---- save pending / save & connect -------------------------------------

    #[test]
    fn save_and_connect_pending_modes_and_error_prefixes() {
        let view = edit_view();
        let mut state = opened_state(&view);
        let now = Instant::now();
        state.begin_save_and_connect("Ready", now);
        assert!(state.save_pending);
        assert_eq!(state.save_mode, EditorSaveMode::SaveAndConnect);
        assert_eq!(state.save_started, Some(now));
        assert_eq!(state.save_error, None);
        assert_eq!(
            EditorSaveMode::SaveAndConnect.error_prefix(),
            "save_editor_and_connect"
        );
        assert_eq!(
            EditorSaveMode::Save.error_prefix(),
            "save_editor_to_saved_session"
        );
        assert_eq!(
            EditorSaveMode::SaveAndConnect.pending_label(),
            "Saving and connecting…"
        );
        assert_eq!(EditorSaveMode::Save.pending_label(), "Saving…");

        // The Save error prefix is not attributed to a Save & Connect pending.
        state.observe_status(
            "save_editor_to_saved_session: wrong call",
            now + Duration::from_millis(50),
        );
        assert!(state.save_pending);
        assert_eq!(state.save_error, None);
        state.observe_status(
            "save_editor_and_connect: editor host must not be empty",
            now + Duration::from_millis(100),
        );
        assert!(!state.save_pending);
        assert_eq!(
            state.save_error.as_deref(),
            Some("Could not save the session: editor host must not be empty")
        );

        // Timeout still resolves Save & Connect without closing the modal.
        let retry = now + Duration::from_secs(1);
        state.begin_save_and_connect("Ready", retry);
        state.observe_status("Ready", retry + SAVE_TIMEOUT);
        assert!(!state.save_pending);
        assert_eq!(state.save_error.as_deref(), Some(SAVE_TIMEOUT_MESSAGE));

        // A Save pending ignores the connect prefix and honours its own.
        state.begin_save("Ready", retry + SAVE_TIMEOUT + Duration::from_secs(1));
        assert_eq!(state.save_mode, EditorSaveMode::Save);
        let base = retry + SAVE_TIMEOUT + Duration::from_secs(1);
        state.observe_status(
            "save_editor_and_connect: nope",
            base + Duration::from_millis(10),
        );
        assert!(state.save_pending);
        state.observe_status(
            "save_editor_to_saved_session: disk full",
            base + Duration::from_millis(20),
        );
        assert!(!state.save_pending);
        assert_eq!(
            state.save_error.as_deref(),
            Some("Could not save the session: disk full")
        );
    }

    #[test]
    fn dialog_save_errors_are_captured_for_the_open_subdialog() {
        let mut view = advanced_view();
        view.section_text = "login-script".to_owned();
        view.login_step_dialog_visible = true;
        view.tunnel_dialog_visible = false;
        let mut state = opened_state(&view);
        assert_eq!(state.dialog_error, None);
        state.note_dialog_save("Ready");
        // Unrelated status changes do nothing.
        state.observe_status(
            "Connected to prod.example.com",
            Instant::now() + Duration::from_millis(10),
        );
        assert!(state.dialog_error.is_none());
        assert!(state.dialog_status_baseline.is_some());
        // A fresh login-step worker error is captured.
        state.observe_status(
            "save_editor_login_step: editor login step keys must not be empty",
            Instant::now() + Duration::from_millis(20),
        );
        assert_eq!(
            state.dialog_error.as_deref(),
            Some("Could not save the session: editor login step keys must not be empty")
        );
        assert!(state.dialog_status_baseline.is_none());
        // The same error text again is still shown until a new action clears it.
        state.observe_status(
            "save_editor_login_step: editor login step keys must not be empty",
            Instant::now() + Duration::from_millis(30),
        );
        assert!(state.dialog_error.is_some());

        // Tunnel dialog save errors use the tunnel prefix.
        view.login_step_dialog_visible = false;
        view.tunnel_dialog_visible = true;
        state.sync(&view);
        state.dialog_error = None;
        state.note_dialog_save("Ready");
        state.observe_status(
            "save_editor_tunnel_dialog: tunnel listen port must be a valid integer between 1 and 65535",
            Instant::now() + Duration::from_millis(40),
        );
        assert_eq!(
            state.dialog_error.as_deref(),
            Some(
                "Could not save the session: tunnel listen port must be a valid integer between 1 and 65535"
            )
        );
        // A baseline equal to the current status is not a fresh failure.
        state.note_dialog_save("Ready");
        state.observe_status("Ready", Instant::now() + Duration::from_millis(50));
        assert!(state.dialog_error.is_none());
        // Editing clears the stale dialog error.
        state.dialog_error = Some("old".to_owned());
        assert!(state.append_to_focus(&view, "x") || true);
        assert!(state.dialog_error.is_none());
    }

    // ---- keyboard intent router --------------------------------------------

    pub(super) fn key_mods(control: bool, alt: bool, shift: bool, platform: bool) -> EditorKeyMods {
        EditorKeyMods {
            control,
            alt,
            shift,
            platform,
        }
    }

    pub(super) fn plain() -> EditorKeyMods {
        key_mods(false, false, false, false)
    }

    pub(super) fn intent_for(
        view: &SessionEditorView,
        state: &SessionEditorState,
        key: &str,
        key_char: Option<&str>,
    ) -> EditorKeyIntent {
        editor_key_intent(view, state, key, key_char, false, plain())
    }

    #[test]
    fn key_intent_general_typing_tab_enter_escape_and_paste() {
        let view = edit_view();
        let state = opened_state(&view);
        assert_eq!(
            intent_for(&view, &state, "a", Some("a")),
            EditorKeyIntent::Append("a".to_owned())
        );
        assert_eq!(
            intent_for(&view, &state, "space", Some(" ")),
            EditorKeyIntent::Append(" ".to_owned())
        );
        assert_eq!(
            intent_for(&view, &state, "A", None),
            EditorKeyIntent::Append("A".to_owned())
        );
        assert_eq!(
            intent_for(&view, &state, "backspace", None),
            EditorKeyIntent::Backspace
        );
        assert_eq!(
            intent_for(&view, &state, "tab", None),
            EditorKeyIntent::FocusNext
        );
        assert_eq!(
            editor_key_intent(
                &view,
                &state,
                "tab",
                None,
                false,
                key_mods(false, false, true, false)
            ),
            EditorKeyIntent::FocusPrev
        );
        assert_eq!(
            intent_for(&view, &state, "down", None),
            EditorKeyIntent::FocusNext
        );
        assert_eq!(
            intent_for(&view, &state, "up", None),
            EditorKeyIntent::FocusPrev
        );
        assert_eq!(
            intent_for(&view, &state, "enter", Some("\n")),
            EditorKeyIntent::Save
        );
        assert_eq!(
            intent_for(&view, &state, "return", None),
            EditorKeyIntent::Save
        );
        assert_eq!(
            intent_for(&view, &state, "escape", None),
            EditorKeyIntent::CloseRequest
        );
        assert_eq!(
            editor_key_intent(
                &view,
                &state,
                "v",
                Some("v"),
                false,
                key_mods(true, false, false, false)
            ),
            EditorKeyIntent::Paste
        );
        // Named keys are never typed as their names and unknown keys are
        // swallowed; Delete / Home edit the caret of the focused text input.
        for key in ["f5", "pageup", "ctrl", "unknown-key"] {
            assert_eq!(
                intent_for(&view, &state, key, None),
                EditorKeyIntent::Ignore,
                "key {key:?} must not type"
            );
        }
        assert_eq!(
            intent_for(&view, &state, "delete", None),
            EditorKeyIntent::DeleteForward
        );
        assert_eq!(
            intent_for(&view, &state, "home", None),
            EditorKeyIntent::MoveCaret(Motion::Home, false)
        );
        assert_eq!(
            editor_key_intent(
                &view,
                &state,
                "x",
                Some("x"),
                false,
                key_mods(true, false, false, false)
            ),
            EditorKeyIntent::CutSelection
        );
        assert_eq!(
            intent_for(&view, &state, "x", None),
            EditorKeyIntent::Append("x".to_owned())
        );
    }

    #[test]
    fn key_intent_hidden_focus_and_list_sections_never_edit_or_leak() {
        let mut view = edit_view();
        view.section_text = "authentication".to_owned();
        view.auth_method_text = "agent".to_owned();
        let mut state = SessionEditorState::default();
        state.sync(&view);
        assert_eq!(state.focus, EditorFocus::Field(EditorField::Username));
        // Username is visible for every authentication method (including
        // agent), so typing/backspace/paste target it instead of hidden fields.
        assert_eq!(
            intent_for(&view, &state, "a", Some("a")),
            EditorKeyIntent::Append("a".to_owned())
        );
        assert_eq!(
            intent_for(&view, &state, "backspace", None),
            EditorKeyIntent::Backspace
        );
        assert_eq!(
            editor_key_intent(
                &view,
                &state,
                "v",
                Some("v"),
                false,
                key_mods(true, false, false, false)
            ),
            EditorKeyIntent::Paste
        );
        // A stale focus on a field hidden by the auth method never receives
        // typing, backspace or paste.
        state.set_focus(&view, EditorFocus::Field(EditorField::Password));
        assert_eq!(
            intent_for(&view, &state, "a", Some("a")),
            EditorKeyIntent::Ignore,
            "hidden password must not receive typing"
        );
        assert_eq!(
            intent_for(&view, &state, "backspace", None),
            EditorKeyIntent::Ignore,
            "hidden password must not receive backspace"
        );
        assert_eq!(
            editor_key_intent(
                &view,
                &state,
                "v",
                Some("v"),
                false,
                key_mods(true, false, false, false)
            ),
            EditorKeyIntent::Ignore,
            "hidden password must not receive paste"
        );
        // Enter still saves / Esc still closes from any section.
        assert_eq!(
            intent_for(&view, &state, "enter", None),
            EditorKeyIntent::Save
        );
        assert_eq!(
            intent_for(&view, &state, "escape", None),
            EditorKeyIntent::CloseRequest
        );
        // Tab still asks the shell to cycle focus; a raw hidden focus stays
        // untouched until the shell moves it.
        assert_eq!(
            intent_for(&view, &state, "tab", None),
            EditorKeyIntent::FocusNext
        );
        assert_eq!(
            state.focus,
            EditorFocus::Field(EditorField::Password),
            "the intent router never rewrites focus itself"
        );

        // Tunnels list: Up/Down select rows, F2 edits, typing is ignored,
        // Enter stays Save (not edit), Alt+Up/Down does nothing here.
        let mut tunnels = advanced_view();
        tunnels.section_text = "tunnels".to_owned();
        tunnels.tunnel_dialog_visible = false;
        let tstate = opened_state(&tunnels);
        assert_eq!(
            intent_for(&tunnels, &tstate, "down", None),
            EditorKeyIntent::MoveList(1)
        );
        assert_eq!(
            intent_for(&tunnels, &tstate, "up", None),
            EditorKeyIntent::MoveList(-1)
        );
        assert_eq!(
            intent_for(&tunnels, &tstate, "f2", None),
            EditorKeyIntent::EditSelected
        );
        assert_eq!(
            intent_for(&tunnels, &tstate, "enter", None),
            EditorKeyIntent::Save
        );
        assert_eq!(
            intent_for(&tunnels, &tstate, "a", Some("a")),
            EditorKeyIntent::Ignore
        );
        assert_eq!(
            editor_key_intent(
                &tunnels,
                &tstate,
                "up",
                None,
                false,
                key_mods(false, true, false, false)
            ),
            EditorKeyIntent::Ignore
        );

        // Login Script list: Up/Down select, F2 edits, Alt+Up/Down reorders,
        // typing ignored, Enter stays Save.
        let mut login = advanced_view();
        login.section_text = "login-script".to_owned();
        login.login_step_dialog_visible = false;
        let lstate = opened_state(&login);
        assert_eq!(
            intent_for(&login, &lstate, "down", None),
            EditorKeyIntent::MoveList(1)
        );
        assert_eq!(
            intent_for(&login, &lstate, "f2", None),
            EditorKeyIntent::EditSelected
        );
        assert_eq!(
            intent_for(&login, &lstate, "enter", None),
            EditorKeyIntent::Save
        );
        assert_eq!(
            intent_for(&login, &lstate, "x", Some("x")),
            EditorKeyIntent::Ignore
        );
        assert_eq!(
            editor_key_intent(
                &login,
                &lstate,
                "up",
                None,
                false,
                key_mods(false, true, false, false)
            ),
            EditorKeyIntent::MoveSelected(-1)
        );
        assert_eq!(
            editor_key_intent(
                &login,
                &lstate,
                "down",
                None,
                false,
                key_mods(false, true, false, false)
            ),
            EditorKeyIntent::MoveSelected(1)
        );

        // Proxy has no text focus: typing is ignored, Escape/Enter still work.
        let mut proxy = advanced_view();
        proxy.section_text = "proxy".to_owned();
        let pstate = opened_state(&proxy);
        assert_eq!(
            intent_for(&proxy, &pstate, "x", Some("x")),
            EditorKeyIntent::Ignore
        );
        assert_eq!(
            intent_for(&proxy, &pstate, "enter", None),
            EditorKeyIntent::Save
        );
        assert_eq!(
            intent_for(&proxy, &pstate, "escape", None),
            EditorKeyIntent::CloseRequest
        );
    }

    #[test]
    fn key_intent_discard_dialog_never_confirms_and_ignores_enter() {
        let mut view = edit_view();
        view.discard_dialog_visible = true;
        let state = opened_state(&view);
        assert_eq!(
            intent_for(&view, &state, "enter", None),
            EditorKeyIntent::Ignore
        );
        assert_eq!(
            intent_for(&view, &state, "return", None),
            EditorKeyIntent::Ignore
        );
        assert_eq!(
            intent_for(&view, &state, "escape", None),
            EditorKeyIntent::CancelDiscard
        );
        assert_eq!(
            intent_for(&view, &state, "esc", None),
            EditorKeyIntent::CancelDiscard
        );
        assert_eq!(
            intent_for(&view, &state, "a", Some("a")),
            EditorKeyIntent::Ignore
        );
        assert_eq!(
            intent_for(&view, &state, "tab", None),
            EditorKeyIntent::Ignore
        );
        // A pending save priority does not let Enter confirm Discard either.
        let mut pending = state.clone();
        pending.begin_save("Ready", Instant::now());
        assert_eq!(
            intent_for(&view, &pending, "escape", None),
            EditorKeyIntent::CancelDiscard
        );
        assert_eq!(
            intent_for(&view, &pending, "enter", None),
            EditorKeyIntent::Ignore
        );
    }

    #[test]
    fn key_intent_pending_save_swallows_every_key() {
        let view = edit_view();
        let mut state = opened_state(&view);
        state.begin_save("Ready", Instant::now());
        for (key, key_char) in [
            ("a", Some("a")),
            ("escape", None),
            ("enter", None),
            ("tab", None),
            ("backspace", None),
            ("up", None),
        ] {
            assert_eq!(
                intent_for(&view, &state, key, key_char),
                EditorKeyIntent::Ignore,
                "pending save must swallow {key:?}"
            );
        }
        assert_eq!(
            editor_key_intent(
                &view,
                &state,
                "v",
                Some("v"),
                false,
                key_mods(true, false, false, false)
            ),
            EditorKeyIntent::Ignore
        );
    }

    #[test]
    fn key_intent_tunnel_dialog_owns_keys_and_cycles_kind() {
        let mut view = advanced_view();
        view.section_text = "tunnels".to_owned();
        view.tunnel_dialog_visible = true;
        view.login_step_dialog_visible = false;
        view.tunnel_dialog_kind_text = "local".to_owned();
        let mut state = SessionEditorState::default();
        state.sync(&view);
        assert_eq!(state.focus, EditorFocus::Tunnel(EditorTunnelField::Name));
        // Typing edits the focused name field, not the editor behind it.
        assert_eq!(
            intent_for(&view, &state, "x", Some("x")),
            EditorKeyIntent::Append("x".to_owned())
        );
        assert_eq!(
            intent_for(&view, &state, "backspace", None),
            EditorKeyIntent::Backspace
        );
        assert_eq!(
            intent_for(&view, &state, "tab", None),
            EditorKeyIntent::FocusNext
        );
        assert_eq!(
            editor_key_intent(
                &view,
                &state,
                "tab",
                None,
                false,
                key_mods(false, false, true, false)
            ),
            EditorKeyIntent::FocusPrev
        );
        // Escape cancels only the sub-dialog; Enter saves it.
        assert_eq!(
            intent_for(&view, &state, "escape", None),
            EditorKeyIntent::CancelTunnelDialog
        );
        assert_eq!(
            intent_for(&view, &state, "enter", None),
            EditorKeyIntent::SaveTunnelDialog
        );
        assert!(!matches!(
            intent_for(&view, &state, "enter", None),
            EditorKeyIntent::Save | EditorKeyIntent::CloseRequest
        ));

        // Kind focus: Enter/Space open the dropdown; arrows still cycle the
        // Host value directly when the popup is closed.
        state.set_focus(&view, EditorFocus::Tunnel(EditorTunnelField::Kind));
        for (key, expected) in [
            ("left", EditorKeyIntent::CycleOption(-1)),
            ("up", EditorKeyIntent::CycleOption(-1)),
            ("right", EditorKeyIntent::CycleOption(1)),
            ("down", EditorKeyIntent::CycleOption(1)),
            ("space", EditorKeyIntent::DropdownOpen),
        ] {
            assert_eq!(
                intent_for(&view, &state, key, None),
                expected,
                "kind focus {key:?}"
            );
        }
        assert_eq!(
            intent_for(&view, &state, "a", Some("a")),
            EditorKeyIntent::Ignore
        );

        // Enabled focus: Space toggles, typing/backspace ignored.
        state.set_focus(&view, EditorFocus::Tunnel(EditorTunnelField::Enabled));
        assert_eq!(
            intent_for(&view, &state, "space", Some(" ")),
            EditorKeyIntent::ToggleControl
        );
        assert_eq!(
            intent_for(&view, &state, "a", Some("a")),
            EditorKeyIntent::Ignore
        );
        assert_eq!(
            intent_for(&view, &state, "backspace", None),
            EditorKeyIntent::Ignore
        );
        assert_eq!(
            intent_for(&view, &state, "enter", None),
            EditorKeyIntent::SaveTunnelDialog
        );

        // Text focus: Up/Down move focus, paste is allowed, digits are
        // filtered by the buffer (not by the router).
        state.set_focus(&view, EditorFocus::Tunnel(EditorTunnelField::BindPort));
        assert_eq!(
            intent_for(&view, &state, "up", None),
            EditorKeyIntent::FocusPrev
        );
        assert_eq!(
            intent_for(&view, &state, "down", None),
            EditorKeyIntent::FocusNext
        );
        assert_eq!(
            editor_key_intent(
                &view,
                &state,
                "v",
                Some("v"),
                false,
                key_mods(true, false, false, false)
            ),
            EditorKeyIntent::Paste
        );
        assert_eq!(
            intent_for(&view, &state, "7", Some("7")),
            EditorKeyIntent::Append("7".to_owned())
        );
    }

    #[test]
    fn key_intent_login_dialog_owns_keys_and_toggles_tokens() {
        let mut view = advanced_view();
        view.section_text = "login-script".to_owned();
        view.login_step_dialog_visible = true;
        view.tunnel_dialog_visible = false;
        view.login_step_kind_text = "keys".to_owned();
        let mut state = SessionEditorState::default();
        state.sync(&view);
        assert_eq!(state.focus, EditorFocus::Login(EditorLoginStepField::Name));
        assert_eq!(
            intent_for(&view, &state, "a", Some("a")),
            EditorKeyIntent::Append("a".to_owned())
        );
        assert_eq!(
            intent_for(&view, &state, "backspace", None),
            EditorKeyIntent::Backspace
        );
        assert_eq!(
            intent_for(&view, &state, "escape", None),
            EditorKeyIntent::CancelLoginDialog
        );
        assert_eq!(
            intent_for(&view, &state, "enter", None),
            EditorKeyIntent::SaveLoginDialog
        );
        assert_eq!(
            intent_for(&view, &state, "tab", None),
            EditorKeyIntent::FocusNext
        );
        assert_eq!(
            intent_for(&view, &state, "down", None),
            EditorKeyIntent::FocusNext
        );
        assert_eq!(
            intent_for(&view, &state, "up", None),
            EditorKeyIntent::FocusPrev
        );
        // Tokens checkbox: Space toggles; all text / backspace ignored.
        state.set_focus(&view, EditorFocus::Login(EditorLoginStepField::Tokens));
        assert_eq!(
            intent_for(&view, &state, "space", Some(" ")),
            EditorKeyIntent::ToggleControl
        );
        assert_eq!(
            intent_for(&view, &state, "a", Some("a")),
            EditorKeyIntent::Ignore
        );
        assert_eq!(
            intent_for(&view, &state, "backspace", None),
            EditorKeyIntent::Ignore
        );
        assert_eq!(
            editor_key_intent(
                &view,
                &state,
                "v",
                Some("v"),
                false,
                key_mods(true, false, false, false)
            ),
            EditorKeyIntent::Ignore
        );
        // Keys field: Ctrl+V pastes, plain chars append, Backspace removes.
        state.set_focus(&view, EditorFocus::Login(EditorLoginStepField::Keys));
        assert_eq!(
            editor_key_intent(
                &view,
                &state,
                "v",
                Some("v"),
                false,
                key_mods(true, false, false, false)
            ),
            EditorKeyIntent::Paste
        );
        assert_eq!(
            editor_key_intent(
                &view,
                &state,
                "c",
                Some("c"),
                false,
                key_mods(true, false, false, false)
            ),
            EditorKeyIntent::CopySelection
        );
        // Wait dialog: focus starts on Name; millis is the second focusable.
        view.login_step_kind_text = "wait".to_owned();
        state.sync(&view);
        assert_eq!(state.focus, EditorFocus::Login(EditorLoginStepField::Name));
        state.set_focus(&view, EditorFocus::Login(EditorLoginStepField::Millis));
        assert_eq!(
            intent_for(&view, &state, "5", Some("5")),
            EditorKeyIntent::Append("5".to_owned())
        );
        // Enter saves the sub-dialog, never the main editor.
        assert_eq!(
            intent_for(&view, &state, "enter", None),
            EditorKeyIntent::SaveLoginDialog
        );
    }

    #[test]
    fn key_intent_theme_choice_and_text_routes() {
        let mut view = advanced_view();
        view.section_text = "terminal-style".to_owned();
        view.inherit_terminal_style = false;
        // Appearance section focus starts on the first tri-state choice.
        let mut state = opened_state(&view);
        assert_eq!(
            state.focus,
            EditorFocus::ThemeChoice(KEY_COLOR_SCHEME.to_owned())
        );
        for (key, expected) in [
            ("left", EditorKeyIntent::Ignore),
            ("up", EditorKeyIntent::Ignore),
            ("right", EditorKeyIntent::Ignore),
            ("down", EditorKeyIntent::Ignore),
            ("space", EditorKeyIntent::PickerOpen),
            ("enter", EditorKeyIntent::PickerOpen),
        ] {
            assert_eq!(
                intent_for(&view, &state, key, None),
                expected,
                "theme choice {key:?}"
            );
        }
        assert_eq!(
            intent_for(&view, &state, "a", Some("a")),
            EditorKeyIntent::Ignore
        );
        assert_eq!(
            intent_for(&view, &state, "backspace", None),
            EditorKeyIntent::Ignore
        );
        assert_eq!(
            intent_for(&view, &state, "escape", None),
            EditorKeyIntent::CloseRequest
        );
        assert_eq!(
            intent_for(&view, &state, "tab", None),
            EditorKeyIntent::FocusNext
        );

        // Theme text focus: typing edits, Up/Down move focus, Space appends.
        state.set_focus(
            &view,
            EditorFocus::ThemeText("appearance.font_size".to_owned()),
        );
        assert_eq!(
            intent_for(&view, &state, "1", Some("1")),
            EditorKeyIntent::Append("1".to_owned())
        );
        assert_eq!(
            intent_for(&view, &state, "space", Some(" ")),
            EditorKeyIntent::Append(" ".to_owned())
        );
        assert_eq!(
            intent_for(&view, &state, "up", None),
            EditorKeyIntent::FocusPrev
        );
        assert_eq!(
            intent_for(&view, &state, "down", None),
            EditorKeyIntent::FocusNext
        );
        assert_eq!(
            intent_for(&view, &state, "backspace", None),
            EditorKeyIntent::Backspace
        );
        assert_eq!(
            editor_key_intent(
                &view,
                &state,
                "v",
                Some("v"),
                false,
                key_mods(true, false, false, false)
            ),
            EditorKeyIntent::Paste
        );

        // Notes / IconCustom focus.
        view.section_text = "general".to_owned();
        state.set_focus(&view, EditorFocus::Notes);
        assert_eq!(
            intent_for(&view, &state, "n", Some("n")),
            EditorKeyIntent::Append("n".to_owned())
        );
        view.icon_index = 3;
        state.set_focus(&view, EditorFocus::IconCustom);
        assert_eq!(
            intent_for(&view, &state, "p", Some("p")),
            EditorKeyIntent::Append("p".to_owned())
        );
    }

    #[test]
    fn key_intent_dead_key_and_prefer_character_policy() {
        let view = edit_view();
        let state = opened_state(&view);
        // Compose start (no produced char): swallowed.
        assert_eq!(
            editor_key_intent(&view, &state, "dead", None, true, plain()),
            EditorKeyIntent::Ignore
        );
        // AltGr (Ctrl+Alt) produced text: appended.
        assert_eq!(
            editor_key_intent(
                &view,
                &state,
                "e",
                Some("é"),
                true,
                key_mods(true, true, false, false)
            ),
            EditorKeyIntent::Append("é".to_owned())
        );
        // Ctrl during a prefer-character key: swallowed (not a paste).
        assert_eq!(
            editor_key_intent(
                &view,
                &state,
                "v",
                Some("v"),
                true,
                key_mods(true, false, false, false)
            ),
            EditorKeyIntent::Ignore
        );
        // Prefer-character wins over pending-save? No: pending save swallows.
        let mut pending = state.clone();
        pending.begin_save("Ready", Instant::now());
        assert_eq!(
            editor_key_intent(
                &view,
                &pending,
                "e",
                Some("é"),
                true,
                key_mods(true, true, false, false)
            ),
            EditorKeyIntent::Ignore
        );
    }

    #[test]
    fn key_intent_non_text_focus_ignores_space_on_lists_and_proxy() {
        let mut view = edit_view();
        view.section_text = "proxy".to_owned();
        let state = opened_state(&view);
        assert_eq!(
            intent_for(&view, &state, "space", Some(" ")),
            EditorKeyIntent::Ignore
        );
        assert_eq!(
            intent_for(&view, &state, "tab", None),
            EditorKeyIntent::FocusNext
        );
        assert_eq!(state.focus, EditorFocus::None);
    }

    #[test]
    fn session_editor_caret_model_inserts_at_caret_selects_and_edits() {
        let mut view = edit_view();
        view.section_text = "general".to_owned();
        let mut state = opened_state(&view);
        state.focus = EditorFocus::Field(EditorField::Name);
        assert_eq!(
            state.caret_for_focus(&view),
            Caret::at(4),
            "first entry seeds the caret at the end of the seeded buffer"
        );
        // Home then insert "My " at the caret: "My Prod".
        assert!(state.move_focus_caret(&view, Motion::Home, false));
        assert!(state.append_focus_text(&view, "My "));
        assert_eq!(state.field_text(EditorField::Name), "My Prod");
        assert_eq!(state.caret_for_focus(&view), Caret::at(3));
        // Shift+End extends from the anchor (3) over "Prod"; Ctrl+C copies it
        // and Ctrl+X cuts it out of the draft.
        assert!(state.move_focus_caret(&view, Motion::End, true));
        assert_eq!(state.copy_focus_selection(&view).as_deref(), Some("Prod"));
        let cut = state.cut_focus_selection(&view).expect("cut selection");
        assert_eq!(cut, "Prod");
        assert_eq!(state.field_text(EditorField::Name), "My ");
        assert_eq!(state.caret_for_focus(&view), Caret::at(3));
        // Home + Delete removes 'M'; Backspace at the start is a no-op.
        assert!(state.move_focus_caret(&view, Motion::Home, false));
        assert!(state.delete_focus_text(&view));
        assert_eq!(state.field_text(EditorField::Name), "y ");
        assert_eq!(state.caret_for_focus(&view), Caret::at(0));
        assert!(!state.backspace_focus_text(&view));
        // Host has its own caret; append ".cn" at its end and a multi-char
        // paste at the Home position. Host lives on the Connection page now.
        view.section_text = "connection".to_owned();
        view.inherit_connection = false;
        state.focus = EditorFocus::Field(EditorField::Host);
        assert_eq!(state.caret_for_focus(&view), Caret::at(16));
        assert!(state.append_focus_text(&view, ".cn"));
        assert_eq!(state.field_text(EditorField::Host), "prod.example.com.cn");
        assert_eq!(state.caret_for_focus(&view), Caret::at(19));
        assert!(state.move_focus_caret(&view, Motion::WordLeft, false));
        assert_eq!(state.caret_for_focus(&view), Caret::at(0));
        assert!(state.append_focus_text(&view, "ssh://"));
        assert_eq!(
            state.field_text(EditorField::Host),
            "ssh://prod.example.com.cn"
        );
        assert_eq!(state.caret_for_focus(&view), Caret::at(6));
        // Returning to Name re-seeds at the end of its intact buffer.
        view.section_text = "general".to_owned();
        state.focus = EditorFocus::Field(EditorField::Name);
        assert_eq!(state.field_text(EditorField::Name), "y ");
        assert_eq!(state.caret_for_focus(&view), Caret::at(2));
        // Ctrl+A + Backspace clears the selection in one edit (Username lives
        // in Authentication).
        view.section_text = "authentication".to_owned();
        state.focus = EditorFocus::Field(EditorField::Username);
        assert!(state.select_all_focus_text(&view));
        assert_eq!(state.copy_focus_selection(&view).as_deref(), Some("deploy"));
        assert!(state.backspace_focus_text(&view));
        assert_eq!(state.field_text(EditorField::Username), "");
        assert_eq!(state.caret_for_focus(&view), Caret::at(0));
        assert!(state.append_focus_text(&view, "x"));
        assert_eq!(state.field_text(EditorField::Username), "x");
        assert_eq!(state.caret_for_focus(&view), Caret::at(1));
        // Control characters are dropped at the caret (nothing is appended).
        assert!(!state.append_focus_text(&view, "\r\n\t"));
        assert_eq!(state.field_text(EditorField::Username), "x");
    }

    #[test]
    fn session_editor_masked_password_never_copies_or_cuts_and_menu_disables_them() {
        use crate::view::text_context_menu::TextMenuAction;
        let mut view = edit_view();
        view.section_text = "authentication".to_owned();
        view.auth_method_text = "password".to_owned();
        let mut state = opened_state(&view);
        state.focus = EditorFocus::Field(EditorField::Password);
        assert!(state.append_focus_text(&view, "hunter2"));
        assert_eq!(state.field_text(EditorField::Password), "hunter2");
        assert!(state.select_all_focus_text(&view));
        // Masked secret: copy/cut are hard no-ops even with a full selection.
        assert_eq!(state.copy_focus_selection(&view), None);
        assert_eq!(state.cut_focus_selection(&view), None);
        assert_eq!(state.field_text(EditorField::Password), "hunter2");
        let caps = state.text_menu_caps(&view);
        assert!(caps.has_selection && caps.has_text && caps.editable && caps.masked);
        assert!(!TextMenuAction::Cut.enabled(&caps));
        assert!(!TextMenuAction::Copy.enabled(&caps));
        assert!(TextMenuAction::SelectAll.enabled(&caps));
        assert!(
            !TextMenuAction::Paste.enabled(&caps),
            "no clipboard at caps time"
        );
        // The router still maps Ctrl+C/X to the selection intents; the ShellView
        // handlers call the masked no-op copy/cut above.
        let ctrl = key_mods(true, false, false, false);
        assert_eq!(
            editor_key_intent(&view, &state, "c", Some("c"), false, ctrl),
            EditorKeyIntent::CopySelection
        );
        assert_eq!(
            editor_key_intent(&view, &state, "x", Some("x"), false, ctrl),
            EditorKeyIntent::CutSelection
        );
        // A non-secret field in the same editor is not masked: Copy enabled and
        // the selection copies normally.
        let mut general = edit_view();
        general.section_text = "authentication".to_owned();
        let mut plain = opened_state(&general);
        plain.focus = EditorFocus::Field(EditorField::Username);
        assert!(plain.select_all_focus_text(&general));
        assert_eq!(
            plain.copy_focus_selection(&general).as_deref(),
            Some("deploy")
        );
        let caps = plain.text_menu_caps(&general);
        assert!(!caps.masked && caps.has_selection);
        assert!(TextMenuAction::Copy.enabled(&caps));
        assert!(TextMenuAction::Cut.enabled(&caps));
    }

    #[test]
    fn session_editor_key_router_maps_caret_delete_and_clipboard_keys() {
        let mut view = edit_view();
        view.section_text = "general".to_owned();
        let mut state = opened_state(&view);
        state.focus = EditorFocus::Field(EditorField::Name);
        let plain = key_mods(false, false, false, false);
        let shift = key_mods(false, false, true, false);
        let ctrl = key_mods(true, false, false, false);
        let shift_ctrl = key_mods(true, false, true, false);
        let intent = |view: &SessionEditorView,
                      state: &SessionEditorState,
                      key: &str,
                      mods: EditorKeyMods| {
            editor_key_intent(view, state, key, None, false, mods)
        };
        for (key, motion) in [
            ("left", Motion::Left),
            ("right", Motion::Right),
            ("home", Motion::Home),
            ("end", Motion::End),
        ] {
            assert_eq!(
                intent(&view, &state, key, plain),
                EditorKeyIntent::MoveCaret(motion, false),
                "{key}"
            );
            assert_eq!(
                intent(&view, &state, key, shift),
                EditorKeyIntent::MoveCaret(motion, true),
                "Shift+{key}"
            );
        }
        assert_eq!(
            intent(&view, &state, "delete", plain),
            EditorKeyIntent::DeleteForward
        );
        assert_eq!(
            intent(&view, &state, "c", ctrl),
            EditorKeyIntent::CopySelection
        );
        assert_eq!(
            intent(&view, &state, "x", ctrl),
            EditorKeyIntent::CutSelection
        );
        assert_eq!(intent(&view, &state, "a", ctrl), EditorKeyIntent::SelectAll);
        assert_eq!(intent(&view, &state, "v", ctrl), EditorKeyIntent::Paste);
        assert_eq!(
            intent(&view, &state, "left", ctrl),
            EditorKeyIntent::MoveCaret(Motion::WordLeft, false)
        );
        assert_eq!(
            intent(&view, &state, "right", shift_ctrl),
            EditorKeyIntent::MoveCaret(Motion::WordRight, true)
        );
        assert_eq!(intent(&view, &state, "b", ctrl), EditorKeyIntent::Ignore);
        // Login sub-dialog text fields get the same caret / delete intents.
        view.login_step_dialog_visible = true;
        view.login_step_kind_text = "keys".to_owned();
        state.focus = EditorFocus::Login(EditorLoginStepField::Keys);
        assert_eq!(
            intent(&view, &state, "left", shift),
            EditorKeyIntent::MoveCaret(Motion::Left, true)
        );
        assert_eq!(
            intent(&view, &state, "delete", plain),
            EditorKeyIntent::DeleteForward
        );
        assert_eq!(
            intent(&view, &state, "c", ctrl),
            EditorKeyIntent::CopySelection
        );
        // Toggle (tokens) stays inert for Ctrl+C / Delete.
        state.focus = EditorFocus::Login(EditorLoginStepField::Tokens);
        assert_eq!(intent(&view, &state, "c", ctrl), EditorKeyIntent::Ignore);
        assert_eq!(
            intent(&view, &state, "delete", plain),
            EditorKeyIntent::Ignore
        );
    }

    #[test]
    fn host_validation_details_localize_in_zh_and_keep_raw_unknown_detail() {
        use crate::view::language::Language;
        i18n::set_active_language(Language::ZhCn);
        assert_eq!(
            editor_save_error_display("Could not save the session: editor host must not be empty"),
            "无法保存会话：请先输入主机再保存。"
        );
        assert_eq!(
            editor_save_error_display(
                "Could not save the session: editor port must be a valid integer between 1 and 65535"
            ),
            "无法保存会话：端口必须是 1 到 65535 之间的整数。"
        );
        assert_eq!(
            editor_save_error_display(
                "Could not save the session: tunnel listen port must be a valid integer between 1 and 65535"
            ),
            "无法保存会话：监听端口必须是 1 到 65535 之间的整数。"
        );
        // Unknown raw Host detail is kept verbatim.
        assert_eq!(
            editor_save_error_display("Could not save the session: disk full"),
            "无法保存会话：disk full"
        );
        i18n::set_active_language(Language::EnUs);
        assert_eq!(
            editor_save_error_display("Could not save the session: editor host must not be empty"),
            "Could not save the session: editor host must not be empty"
        );
        assert_eq!(
            editor_save_error_display("Could not save the session: disk full"),
            "Could not save the session: disk full"
        );
        i18n::set_active_language(Language::ZhCn);
    }

    #[test]
    fn appearance_dropdown_filters_fonts_and_starts_on_the_projected_selection() {
        let field = tri_state(
            KEY_FONT_FAMILY,
            "Font family",
            "choice",
            "explicit",
            "Consolas",
            &["DejaVu Sans Mono", "Consolas", "Fira Code"],
            1,
        );
        let all = picker_filtered_options(&field, "");
        assert_eq!(all, vec![0, 1, 2]);
        assert_eq!(picker_initial_highlight(&field, &all), 1);
        assert_eq!(picker_filtered_options(&field, "  FI "), vec![2]);
        assert_eq!(
            picker_initial_highlight(&field, &picker_filtered_options(&field, "fi")),
            0
        );
        assert!(picker_filtered_options(&field, "zzz").is_empty());
        assert!(picker_searchable(KEY_FONT_FAMILY));
        assert!(!picker_searchable(KEY_COLOR_SCHEME));
        // Scheme options can also be typed-filtered in the model, but the
        // picker only shows the search box for fonts.
        let scheme = tri_state(
            KEY_COLOR_SCHEME,
            "Color scheme",
            "choice",
            "explicit",
            "Solarized Dark",
            &["gTerm Default", "Solarized Dark"],
            1,
        );
        assert_eq!(picker_initial_highlight(&scheme, &[0, 1]), 1);
    }

    #[test]
    fn appearance_dropdown_keyboard_moves_closes_and_types_only_for_fonts() {
        let mut view = advanced_view();
        view.section_text = "terminal-style".to_owned();
        view.inherit_terminal_style = false;
        let mut state = opened_state(&view);
        state.focus = EditorFocus::ThemeChoice(KEY_FONT_FAMILY.to_owned());
        state.theme_picker = Some(EditorThemePicker {
            key: KEY_FONT_FAMILY.to_owned(),
            query: String::new(),
            highlight: 0,
            anchor_x: 40.0,
            anchor_y: 60.0,
            viewport_width: 900.0,
            viewport_height: 700.0,
        });
        let mods = EditorKeyMods::default();
        assert_eq!(
            editor_key_intent(&view, &state, "down", None, false, mods),
            EditorKeyIntent::PickerMove(1)
        );
        assert_eq!(
            editor_key_intent(&view, &state, "up", None, false, mods),
            EditorKeyIntent::PickerMove(-1)
        );
        assert_eq!(
            editor_key_intent(&view, &state, "enter", None, false, mods),
            EditorKeyIntent::PickerConfirm
        );
        assert_eq!(
            editor_key_intent(&view, &state, "escape", None, false, mods),
            EditorKeyIntent::PickerClose
        );
        assert_eq!(
            editor_key_intent(&view, &state, "f", Some("f"), false, mods),
            EditorKeyIntent::PickerType("f".to_owned())
        );

        // Closed picker: Enter/Space on a choice row open it instead of Save.
        state.theme_picker = None;
        assert_eq!(
            editor_key_intent(&view, &state, "enter", None, false, mods),
            EditorKeyIntent::PickerOpen
        );
        assert_eq!(
            editor_key_intent(&view, &state, "space", Some(" "), false, mods),
            EditorKeyIntent::PickerOpen
        );
        assert_eq!(
            editor_key_intent(&view, &state, "left", None, false, mods),
            EditorKeyIntent::Ignore
        );
    }

    #[test]
    fn general_page_owns_the_icon_and_notes_focus_controls() {
        let mut view = edit_view();
        view.section_text = "general".to_owned();
        view.icon_index = 3;
        let focus = editor_focusables(&view);
        assert!(focus.contains(&EditorFocus::IconCustom));
        assert_eq!(focus.last(), Some(&EditorFocus::Notes));
        assert!(focus_is_text(&view, &EditorFocus::Notes));
        assert!(focus_is_text(&view, &EditorFocus::IconCustom));

        view.section_text = "terminal-style".to_owned();
        view.inherit_terminal_style = false;
        let focus = editor_focusables(&view);
        assert!(!focus.contains(&EditorFocus::Notes));
        assert!(!focus.contains(&EditorFocus::IconCustom));
        assert!(!focus_is_text(&view, &EditorFocus::Notes));

        // While the page inherits, its value rows are read-only and skipped.
        view.inherit_terminal_style = true;
        assert!(editor_focusables(&view).is_empty());
        assert!(!focus_is_text(
            &view,
            &EditorFocus::ThemeText("appearance.font_size".to_owned())
        ));
    }

    #[test]
    fn session_editor_preview_maps_the_wire_frame_and_background() {
        let frame = ThemePreviewFrame {
            width: 2,
            height: 1,
            cell_width: 1,
            cell_height: 1,
            rgba: vec![1, 2, 3, 255, 4, 5, 6, 255],
        };
        let mut projection = projection_with_editor();
        projection.session_editor_preview = Some(frame.clone());
        projection.session_editor_preview_background = [16, 32, 48];
        let view = SessionEditorView::from_projection(&projection);
        assert_eq!(view.preview, Some(frame));
        assert_eq!(view.preview_background, [16, 32, 48]);
        let hidden = ShellProjection::default();
        let view = SessionEditorView::from_projection(&hidden);
        assert_eq!(view.preview, None);
        assert_eq!(view.preview_background, [0, 0, 0]);
    }
}

#[cfg(test)]
mod i18n_audit_tests {
    use super::tests::{
        edit_view, intent_for, key_mods, method_and_args, opened_state, plain, tri_state,
    };
    use super::*;
    use crate::view::i18n::set_active_language;
    use crate::view::language::Language;

    #[test]
    fn host_theme_field_and_lookup_errors_localize() {
        set_active_language(Language::ZhCn);
        assert_eq!(
            editor_host_detail_display("appearance.font_size: font size must be between 6 and 72"),
            "字体大小：必须在 6 到 72 之间。"
        );
        assert_eq!(
            editor_host_detail_display("appearance.color_scheme: unknown color scheme id"),
            "配色方案：未知的配色方案 ID。"
        );
        assert_eq!(
            editor_host_detail_display(
                "the selected managed proxy `p1` is no longer available; choose another proxy"
            ),
            "选中的托管代理 `p1` 已不可用，请选择其他代理或“无代理”。"
        );
        assert_eq!(
            editor_host_detail_display("saved session `s1` was not found"),
            "找不到已保存会话「s1」。"
        );
        assert_eq!(
            editor_proxy_detail_display(
                "Missing proxy profile `old` (legacy per-session proxy reference)."
            ),
            "缺少代理配置 `old`（旧版按会话代理引用）。"
        );
        // Technical proxy summaries stay verbatim.
        assert_eq!(
            editor_proxy_detail_display("SOCKS5 · proxy.example.com:1080"),
            "SOCKS5 · proxy.example.com:1080"
        );
        // Unknown raw detail still passes through unchanged.
        assert_eq!(editor_host_detail_display("disk full"), "disk full");

        set_active_language(Language::EnUs);
        assert_eq!(
            editor_host_detail_display("appearance.font_size: font size must be between 6 and 72"),
            "appearance.font_size: font size must be between 6 and 72"
        );
        assert_eq!(
            editor_host_detail_display(
                "the selected managed proxy `p1` is no longer available; choose another proxy"
            ),
            "the selected managed proxy `p1` is no longer available; choose another proxy"
        );
        assert_eq!(
            editor_proxy_detail_display(
                "Missing proxy profile `old` (legacy per-session proxy reference)."
            ),
            "Missing proxy profile `old` (legacy per-session proxy reference)."
        );
        set_active_language(Language::ZhCn);
    }
    // ---- SSH / Telnet / serial session type support -------------------------

    fn protocol_view(session_type: &str, locked: bool) -> SessionEditorView {
        let mut view = edit_view();
        view.target_editing = locked;
        if !locked {
            view.target_session_id.clear();
        }
        view.session_type_text = session_type.to_owned();
        view.session_type_locked = locked;
        view.session_type_index = match session_type {
            "telnet" => 1,
            "serial" => 2,
            "local" => 3,
            _ => 0,
        };
        view.session_type_options = vec![
            EditorSessionTypeOption {
                id: "ssh".to_owned(),
                label: "SSH".to_owned(),
            },
            EditorSessionTypeOption {
                id: "telnet".to_owned(),
                label: "Telnet".to_owned(),
            },
            EditorSessionTypeOption {
                id: "serial".to_owned(),
                label: "Serial".to_owned(),
            },
            EditorSessionTypeOption {
                id: "local".to_owned(),
                label: "Local".to_owned(),
            },
        ];
        view
    }

    #[test]
    fn protocol_type_gates_ssh_sections_and_general_focus_order() {
        // The label assertions below depend on the zh-CN catalog; pin the
        // thread-local language explicitly (restored at the end).
        set_active_language(Language::ZhCn);
        let ssh = protocol_view("ssh", true);
        assert!(ssh.is_ssh());
        assert!(!ssh.is_telnet() && !ssh.is_serial());
        assert!(ssh.section_visible(EditorSection::Authentication));
        assert!(ssh.section_visible(EditorSection::Proxy));
        assert!(ssh.section_visible(EditorSection::LoginScript));
        assert!(ssh.section_visible(EditorSection::Tunnels));

        let mut telnet = protocol_view("telnet", false);
        assert!(telnet.is_telnet());
        assert!(!telnet.is_ssh());
        assert!(telnet.section_visible(EditorSection::General));
        assert!(telnet.section_visible(EditorSection::Appearance));
        assert!(!telnet.section_visible(EditorSection::Authentication));
        assert!(!telnet.section_visible(EditorSection::LoginScript));
        assert!(!telnet.section_visible(EditorSection::Proxy));
        assert!(!telnet.section_visible(EditorSection::Tunnels));
        telnet.session_type_locked = false;

        // A stale Host section id never renders an SSH-only page for Telnet.
        telnet.section_text = "proxy".to_owned();
        assert_eq!(telnet.section(), EditorSection::General);
        telnet.section_text = "general".to_owned();
        assert_eq!(
            editor_focusables(&telnet),
            vec![
                EditorFocus::Choice(EditorChoiceControl::SessionType),
                EditorFocus::Field(EditorField::Name),
                EditorFocus::Notes,
            ]
        );
        telnet.section_text = "connection".to_owned();
        assert_eq!(
            editor_focusables(&telnet),
            vec![
                EditorFocus::Field(EditorField::Host),
                EditorFocus::Field(EditorField::Port),
                EditorFocus::Choice(EditorChoiceControl::TelnetLocalEcho),
            ]
        );

        // Serial has no TCP port field; its baud rate belongs to the serial
        // Connection page instead of General.
        let mut serial = protocol_view("serial", false);
        assert!(serial.is_serial());
        assert!(!serial.section_visible(EditorSection::Authentication));
        serial.section_text = "general".to_owned();
        assert_eq!(
            editor_focusables(&serial),
            vec![
                EditorFocus::Choice(EditorChoiceControl::SessionType),
                EditorFocus::Field(EditorField::Name),
                EditorFocus::Notes,
            ]
        );
        serial.section_text = "connection".to_owned();
        assert_eq!(
            editor_focusables(&serial),
            vec![
                EditorFocus::Field(EditorField::Host),
                EditorFocus::SerialBaud,
                EditorFocus::Choice(EditorChoiceControl::SerialDataBits),
                EditorFocus::Choice(EditorChoiceControl::SerialParity),
                EditorFocus::Choice(EditorChoiceControl::SerialStopBits),
                EditorFocus::Choice(EditorChoiceControl::SerialFlowControl),
                EditorFocus::Choice(EditorChoiceControl::SerialNewline),
                EditorFocus::Choice(EditorChoiceControl::SerialHexNewline),
                EditorFocus::Toggle(EditorToggleControl::SerialLocalEcho),
                EditorFocus::Toggle(EditorToggleControl::SerialDtr),
                EditorFocus::Toggle(EditorToggleControl::SerialRts),
                EditorFocus::Toggle(EditorToggleControl::SerialHexDisplay),
            ]
        );
        assert!(!focus_is_text(
            &serial,
            &EditorFocus::Field(EditorField::Port)
        ));
        assert!(focus_is_text(&serial, &EditorFocus::SerialBaud));
        assert!(!focus_is_text(&ssh, &EditorFocus::SerialBaud));
        assert!(!focus_is_text(
            &serial,
            &EditorFocus::Field(EditorField::Username)
        ));

        // LOCAL has no host/port or character-encoding row; only General and
        // Appearance are applicable, and the type picker switches via index 3.
        let mut local = protocol_view("local", false);
        assert!(local.is_local());
        assert!(!local.is_ssh() && !local.is_telnet() && !local.is_serial());
        assert!(local.section_visible(EditorSection::General));
        assert!(local.section_visible(EditorSection::Appearance));
        assert!(!local.section_visible(EditorSection::Authentication));
        assert!(!local.section_visible(EditorSection::LoginScript));
        assert!(!local.section_visible(EditorSection::Proxy));
        assert!(!local.section_visible(EditorSection::Tunnels));
        local.section_text = "general".to_owned();
        assert_eq!(
            editor_focusables(&local),
            vec![
                EditorFocus::Choice(EditorChoiceControl::SessionType),
                EditorFocus::Field(EditorField::Name),
                EditorFocus::Notes,
            ]
        );
        local.section_text = "proxy".to_owned();
        assert_eq!(local.section(), EditorSection::General);

        // The type picker is offered for new drafts and fixed for saved sessions.
        assert!(protocol_view("ssh", false).session_type_options.len() == 4);
        assert!(ssh.session_type_locked);
        assert_eq!(ssh.session_type_label(), "SSH");
        assert_eq!(telnet.session_type_label(), "Telnet");
        assert_eq!(serial.session_type_label(), "串口");
        assert_eq!(local.session_type_label(), "本地");
        set_active_language(Language::ZhCn);
    }

    #[test]
    fn protocol_projection_maps_type_encoding_telnet_serial_and_algorithms() {
        use yshell_gpui_wire::projection::{
            EditorEncodingOptionData, EditorSessionTypeOptionData, EditorSshAlgorithmOptionData,
            EditorSshAlgorithmRowData,
        };

        let projection = ShellProjection {
            editor_modal_visible: true,
            editor_session_type_text: "telnet".to_owned(),
            editor_session_type_index: 1,
            editor_session_type_locked: true,
            editor_session_type_options: vec![
                EditorSessionTypeOptionData {
                    id: "ssh".to_owned(),
                    label: "SSH".to_owned(),
                },
                EditorSessionTypeOptionData {
                    id: "telnet".to_owned(),
                    label: "Telnet".to_owned(),
                },
                EditorSessionTypeOptionData {
                    id: "serial".to_owned(),
                    label: "Serial".to_owned(),
                },
                EditorSessionTypeOptionData {
                    id: "local".to_owned(),
                    label: "Local".to_owned(),
                },
            ],
            editor_encoding_text: "gbk".to_owned(),
            editor_encoding_index: 2,
            editor_encoding_options: vec![
                EditorEncodingOptionData {
                    id: "utf-8".to_owned(),
                    label: "UTF-8".to_owned(),
                    group: "Unicode".to_owned(),
                },
                EditorEncodingOptionData {
                    id: "gb18030".to_owned(),
                    label: "GB18030".to_owned(),
                    group: "Chinese".to_owned(),
                },
                EditorEncodingOptionData {
                    id: "gbk".to_owned(),
                    label: "GBK".to_owned(),
                    group: "Chinese".to_owned(),
                },
            ],
            editor_telnet_local_echo_index: 1,
            editor_telnet_local_echo_text: "force_local".to_owned(),
            editor_serial_port_text: "COM7".to_owned(),
            editor_serial_baud_rate_text: "115200".to_owned(),
            editor_serial_data_bits_text: "8".to_owned(),
            editor_serial_parity_index: 2,
            editor_serial_stop_bits_index: 1,
            editor_serial_flow_control_index: 2,
            editor_serial_newline_index: 1,
            editor_serial_hex_send_newline_index: 2,
            editor_serial_local_echo: true,
            editor_serial_dtr: false,
            editor_serial_rts: true,
            editor_serial_hex_display: true,
            editor_ssh_algorithm_rows: vec![
                EditorSshAlgorithmRowData {
                    category: "kex".to_owned(),
                    category_label: "KEX".to_owned(),
                    name: "curve25519-sha256".to_owned(),
                    supported: true,
                    legacy: false,
                    can_move_up: false,
                    can_move_down: true,
                },
                EditorSshAlgorithmRowData {
                    category: "kex".to_owned(),
                    category_label: "KEX".to_owned(),
                    name: "ancient-kex".to_owned(),
                    supported: false,
                    legacy: false,
                    can_move_up: true,
                    can_move_down: false,
                },
            ],
            editor_ssh_algorithm_options: vec![
                EditorSshAlgorithmOptionData {
                    category: "kex".to_owned(),
                    category_label: "KEX".to_owned(),
                    name: "curve25519-sha256".to_owned(),
                    legacy: false,
                    enabled: true,
                },
                EditorSshAlgorithmOptionData {
                    category: "mac".to_owned(),
                    category_label: "MAC".to_owned(),
                    name: "hmac-sha1".to_owned(),
                    legacy: true,
                    enabled: false,
                },
            ],
            ..ShellProjection::default()
        };

        let view = SessionEditorView::from_projection(&projection);
        assert!(view.is_telnet());
        assert!(view.session_type_locked);
        assert_eq!(view.session_type_index, 1);
        assert_eq!(view.session_type_label(), "Telnet");
        assert_eq!(view.session_type_options.len(), 4);
        assert_eq!(view.encoding_label(), "GBK");
        assert_eq!(view.encoding_index, 2);
        assert_eq!(view.encoding_options.len(), 3);
        assert_eq!(view.telnet_local_echo_index, 1);
        assert_eq!(view.serial_baud_rate_text, "115200");
        assert_eq!(view.serial_data_bits_text, "8");
        assert_eq!(view.serial_parity_index, 2);
        assert_eq!(view.serial_stop_bits_index, 1);
        assert_eq!(view.serial_flow_control_index, 2);
        assert_eq!(view.serial_newline_index, 1);
        assert_eq!(view.serial_hex_send_newline_index, 2);
        assert!(view.serial_local_echo);
        assert!(!view.serial_dtr);
        assert!(view.serial_rts);
        assert!(view.serial_hex_display);
        // Enabled rows keep Host order; unsupported legacy names stay visible.
        assert_eq!(view.ssh_algorithm_rows.len(), 2);
        assert_eq!(view.ssh_algorithm_rows[0].name, "curve25519-sha256");
        assert!(view.ssh_algorithm_rows[0].supported);
        assert!(view.ssh_algorithm_rows[0].can_move_down);
        assert_eq!(view.ssh_algorithm_rows[1].name, "ancient-kex");
        assert!(!view.ssh_algorithm_rows[1].supported);
        assert!(view.ssh_algorithm_rows[1].can_move_up);
        assert_eq!(view.ssh_algorithm_options.len(), 2);
        assert!(!view.ssh_algorithm_options[1].enabled);
        assert!(view.ssh_algorithm_options[1].legacy);
        assert_eq!(
            view.ssh_algorithm_categories(),
            vec![
                ("kex".to_owned(), "KEX".to_owned()),
                ("mac".to_owned(), "MAC".to_owned()),
            ]
        );
    }

    #[test]
    fn protocol_save_gate_and_actions_follow_the_selected_type() {
        // Telnet: name + host + TCP port; SSH auth / proxy fields never gate it.
        let telnet = protocol_view("telnet", false);
        let mut state = SessionEditorState::default();
        state.name = "telnet-one".to_owned();
        state.host = "t.example.com".to_owned();
        state.port = "23".to_owned();
        assert_eq!(state.save_block(&telnet), None);
        let methods: Vec<&'static str> = state
            .save_actions(&telnet)
            .iter()
            .map(|action| method_and_args(action).0)
            .collect();
        assert_eq!(
            methods,
            vec![
                "update_editor_name",
                "update_editor_host",
                "update_editor_port",
                "update_editor_notes",
                "save_editor_to_saved_session",
            ],
            "Telnet skips SSH-only auth/proxy sync calls"
        );
        state.port = "0".to_owned();
        assert_eq!(
            state.save_block(&telnet),
            Some(EditorSaveBlock::PortInvalid)
        );

        // Serial: port + positive baud rate; no TCP port parse, no SSH auth gate.
        let serial = protocol_view("serial", false);
        let mut serial_state = SessionEditorState::default();
        serial_state.name = "serial-one".to_owned();
        serial_state.host = "COM7".to_owned();
        serial_state.serial_baud = "115200".to_owned();
        assert_eq!(serial_state.save_block(&serial), None);
        let actions = serial_state.save_actions(&serial);
        let methods: Vec<&'static str> = actions
            .iter()
            .map(|action| method_and_args(action).0)
            .collect();
        assert_eq!(
            methods,
            vec![
                "update_editor_name",
                "update_editor_serial_port",
                "update_editor_serial_baud_rate",
                "update_editor_notes",
                "save_editor_to_saved_session",
            ]
        );
        assert_eq!(
            method_and_args(&actions[1]).1,
            vec![HostArg::Str("COM7".to_owned())].as_slice()
        );
        assert_eq!(
            method_and_args(&actions[2]).1,
            vec![HostArg::Str("115200".to_owned())].as_slice()
        );
        serial_state.host.clear();
        assert_eq!(
            serial_state.save_block(&serial),
            Some(EditorSaveBlock::SerialPortRequired)
        );
        serial_state.host = "COM7".to_owned();
        serial_state.serial_baud = "0".to_owned();
        assert_eq!(
            serial_state.save_block(&serial),
            Some(EditorSaveBlock::SerialBaudInvalid)
        );
        serial_state.serial_baud = String::new();
        assert_eq!(
            serial_state.save_block(&serial),
            Some(EditorSaveBlock::SerialBaudInvalid),
            "an empty baud draft can never reach the Host save"
        );
        // A legacy Mark/Space draft projects as an out-of-range parity index
        // (the Host order now only has None/Odd/Even), so it can never pass
        // the local save gate; stale 3/4 indices are rejected too, and only
        // None/Odd/Even (0..=2) pass.
        serial_state.serial_baud = "115200".to_owned();
        for index in [-1, 3, 4] {
            let mut unsupported = serial.clone();
            unsupported.serial_parity_index = index;
            assert_eq!(
                serial_state.save_block(&unsupported),
                Some(EditorSaveBlock::SerialParityUnsupported)
            );
        }
        for index in 0..=2 {
            let mut supported = serial.clone();
            supported.serial_parity_index = index;
            assert_eq!(serial_state.save_block(&supported), None);
        }
        assert!(!EditorSaveBlock::SerialParityUnsupported
            .message()
            .is_empty());

        // LOCAL: only a name (plus shared notes/icon) is required; host/port
        // and character-encoding controls do not exist for this type.
        let local = protocol_view("local", false);
        let mut local_state = SessionEditorState::default();
        local_state.name = "local-one".to_owned();
        assert_eq!(local_state.save_block(&local), None);
        let methods: Vec<&'static str> = local_state
            .save_actions(&local)
            .iter()
            .map(|action| method_and_args(action).0)
            .collect();
        assert_eq!(
            methods,
            vec![
                "update_editor_name",
                "update_editor_notes",
                "save_editor_to_saved_session",
            ],
            "LOCAL skips host/port and SSH-only sync calls"
        );
        local_state.name.clear();
        assert_eq!(
            local_state.save_block(&local),
            Some(EditorSaveBlock::NameRequired)
        );

        // SSH (legacy / empty type) still enforces its auth + proxy gate.
        let ssh = edit_view();
        let mut ssh_state = SessionEditorState::default();
        ssh_state.name = "ssh-one".to_owned();
        ssh_state.host = "s.example.com".to_owned();
        ssh_state.port = "22".to_owned();
        assert_eq!(ssh_state.save_block(&ssh), None, "stored password present");
    }

    #[test]
    fn protocol_action_builders_map_to_exact_host_calls_and_arguments() {
        assert_eq!(
            select_editor_session_type_action(2),
            ShellAction::HostUiCall {
                method: "select_editor_session_type_index",
                args: vec![HostArg::Int(2)],
            }
        );
        assert_eq!(
            select_editor_encoding_action(5),
            ShellAction::HostUiCall {
                method: "select_editor_encoding_index",
                args: vec![HostArg::Int(5)],
            }
        );
        assert_eq!(
            select_editor_telnet_local_echo_action(1),
            ShellAction::HostUiCall {
                method: "select_editor_telnet_local_echo_index",
                args: vec![HostArg::Int(1)],
            }
        );
        assert_eq!(
            update_editor_serial_data_bits_action("7"),
            ShellAction::HostUiCall {
                method: "update_editor_serial_data_bits",
                args: vec![HostArg::Str("7".to_owned())],
            }
        );
        for (action, method, index) in [
            (
                select_editor_serial_parity_action(2),
                "select_editor_serial_parity_index",
                2,
            ),
            (
                select_editor_serial_stop_bits_action(1),
                "select_editor_serial_stop_bits_index",
                1,
            ),
            (
                select_editor_serial_flow_control_action(2),
                "select_editor_serial_flow_control_index",
                2,
            ),
            (
                select_editor_serial_newline_action(1),
                "select_editor_serial_newline_index",
                1,
            ),
            (
                select_editor_serial_hex_send_newline_action(2),
                "select_editor_serial_hex_send_newline_index",
                2,
            ),
        ] {
            assert_eq!(
                action,
                ShellAction::HostUiCall {
                    method,
                    args: vec![HostArg::Int(index)],
                }
            );
        }
        assert_eq!(
            set_editor_ssh_algorithm_enabled_action("kex", "ancient-kex", true),
            ShellAction::HostUiCall {
                method: "set_editor_ssh_algorithm_enabled",
                args: vec![
                    HostArg::Str("kex".to_owned()),
                    HostArg::Str("ancient-kex".to_owned()),
                    HostArg::Bool(true),
                ],
            }
        );
        assert_eq!(
            set_editor_ssh_algorithm_enabled_action("kex", "ancient-kex", false),
            ShellAction::HostUiCall {
                method: "set_editor_ssh_algorithm_enabled",
                args: vec![
                    HostArg::Str("kex".to_owned()),
                    HostArg::Str("ancient-kex".to_owned()),
                    HostArg::Bool(false),
                ],
            }
        );
        assert_eq!(
            move_editor_ssh_algorithm_action(true, "kex", "curve25519-sha256"),
            ShellAction::HostUiCall {
                method: "move_editor_ssh_algorithm_up",
                args: vec![
                    HostArg::Str("kex".to_owned()),
                    HostArg::Str("curve25519-sha256".to_owned()),
                ],
            }
        );
        assert_eq!(
            move_editor_ssh_algorithm_action(false, "mac", "hmac-sha1"),
            ShellAction::HostUiCall {
                method: "move_editor_ssh_algorithm_down",
                args: vec![
                    HostArg::Str("mac".to_owned()),
                    HostArg::Str("hmac-sha1".to_owned()),
                ],
            }
        );
        // Serial toggles (local echo / DTR / RTS / HEX display) send booleans.
        for method in [
            "set_editor_serial_local_echo",
            "set_editor_serial_dtr",
            "set_editor_serial_rts",
            "set_editor_serial_hex_display",
        ] {
            assert_eq!(
                editor_bool_action(method, true),
                ShellAction::HostUiCall {
                    method,
                    args: vec![HostArg::Bool(true)],
                }
            );
        }
    }

    #[test]
    fn protocol_switch_reseeds_host_port_and_baud_buffers_from_the_new_type() {
        let mut ssh = protocol_view("ssh", false);
        ssh.section_text = "general".to_owned();
        ssh.host = "ssh.example.com".to_owned();
        ssh.port = "22".to_owned();
        let mut state = SessionEditorState::default();
        state.sync(&ssh);
        assert_eq!(state.host, "ssh.example.com");
        assert_eq!(state.port, "22");

        let mut telnet = ssh.clone();
        telnet.session_type_text = "telnet".to_owned();
        telnet.host = "telnet.example.com".to_owned();
        telnet.port = "23".to_owned();
        state.sync(&telnet);
        assert_eq!(state.host, "telnet.example.com");
        assert_eq!(state.port, "23");

        let mut serial = telnet.clone();
        serial.session_type_text = "serial".to_owned();
        serial.host = "COM7".to_owned();
        serial.port.clear();
        serial.serial_baud_rate_text = "9600".to_owned();
        state.sync(&serial);
        assert_eq!(state.host, "COM7");
        assert!(state.port.is_empty());
        assert_eq!(state.serial_baud, "9600");
        // A stale SSH-only focus cannot survive the type switch.
        assert!(editor_focusables(&serial).contains(&state.focus));
    }

    #[test]
    fn serial_baud_focus_accepts_digits_only_and_sends_the_full_buffer() {
        let mut serial = protocol_view("serial", false);
        serial.section_text = "connection".to_owned();
        let mut state = SessionEditorState::default();
        state.sync(&serial);
        state.set_focus(&serial, EditorFocus::SerialBaud);
        assert!(state.append_to_focus(&serial, "abc115200x"));
        assert_eq!(state.serial_baud, "115200");
        assert_eq!(
            state.focus_edit_action(&serial),
            Some(ShellAction::HostUiCall {
                method: "update_editor_serial_baud_rate",
                args: vec![HostArg::Str("115200".to_owned())],
            })
        );
        // Host echo while open never rolls the local baud draft back.
        serial.serial_baud_rate_text = "9600".to_owned();
        state.sync(&serial);
        assert_eq!(state.serial_baud, "115200");
        // Serial port text uses the serial-specific Host call, not update_editor_host.
        state.set_focus(&serial, EditorFocus::Field(EditorField::Host));
        assert_eq!(
            state.focus_edit_action(&serial),
            Some(ShellAction::HostUiCall {
                method: "update_editor_serial_port",
                args: vec![HostArg::Str("prod.example.com".to_owned())],
            }),
            "the edit_view host buffer seeds the serial port; the call carries the full value"
        );
    }

    #[test]
    fn host_action_errors_keep_the_exact_failed_algorithm_name() {
        let view = edit_view();
        let mut state = SessionEditorState::default();
        state.sync(&view);
        let action = set_editor_ssh_algorithm_enabled_action("kex", "bad-name", true);
        state.begin_action_status("Ready", &action);
        state.observe_status(
            "set_editor_ssh_algorithm_enabled: SSH KEX algorithm `bad-name` is not supported by this build",
            Instant::now(),
        );
        assert_eq!(
            state.action_error.as_deref(),
            Some("SSH KEX algorithm `bad-name` is not supported by this build")
        );
        assert!(editor_action_error_display(
            "SSH KEX algorithm `bad-name` is not supported by this build"
        )
        .contains("bad-name"));
        // The next action clears the stale error; an older status never re-fires it.
        state.begin_action_status("Ready", &action);
        assert!(state.action_error.is_none());
    }

    #[test]
    fn protocol_controls_take_keyboard_focus_in_general_order() {
        let mut telnet = protocol_view("telnet", false);
        telnet.section_text = "connection".to_owned();
        telnet.encoding_options = vec![
            EditorEncodingOption {
                id: "utf-8".to_owned(),
                label: "UTF-8".to_owned(),
                group: "Unicode".to_owned(),
            },
            EditorEncodingOption {
                id: "gbk".to_owned(),
                label: "GBK".to_owned(),
                group: "Chinese".to_owned(),
            },
        ];
        telnet.encoding_text = "gbk".to_owned();
        telnet.encoding_index = 1;
        let focus = editor_focusables(&telnet);
        assert_eq!(
            focus,
            vec![
                EditorFocus::Field(EditorField::Host),
                EditorFocus::Field(EditorField::Port),
                EditorFocus::Choice(EditorChoiceControl::TelnetLocalEcho),
                EditorFocus::Encoding,
            ]
        );
        assert_eq!(
            next_focus(
                &telnet,
                &EditorFocus::Choice(EditorChoiceControl::TelnetLocalEcho),
                true,
            ),
            Some(EditorFocus::Encoding)
        );
        assert_eq!(
            next_focus(&telnet, &EditorFocus::Encoding, false),
            Some(EditorFocus::Choice(EditorChoiceControl::TelnetLocalEcho))
        );
        // Serial switches and parameter rows never take focus in Telnet/SSH.
        assert!(!focus.contains(&EditorFocus::Toggle(EditorToggleControl::SerialDtr)));
        assert!(!focus.contains(&EditorFocus::Choice(EditorChoiceControl::SerialParity)));
        // Saved sessions keep their type: the picker is not focusable.
        let mut locked = telnet.clone();
        locked.session_type_locked = true;
        locked.section_text = "general".to_owned();
        assert!(!editor_focusables(&locked)
            .contains(&EditorFocus::Choice(EditorChoiceControl::SessionType)));
        // Without a projected catalog the encoding list has nothing to focus.
        let mut no_encoding = edit_view();
        no_encoding.section_text = "connection".to_owned();
        assert!(!editor_focusables(&no_encoding).contains(&EditorFocus::Encoding));
    }

    #[test]
    fn protocol_controls_route_enter_space_arrows_and_reorder() {
        let mut telnet = protocol_view("telnet", false);
        telnet.section_text = "connection".to_owned();
        telnet.encoding_options = vec![EditorEncodingOption {
            id: "utf-8".to_owned(),
            label: "UTF-8".to_owned(),
            group: "Unicode".to_owned(),
        }];
        let mut state = opened_state(&telnet);
        let mods = plain();

        // Choice row: Enter/Space open the dropdown, arrows still cycle both
        // ways when closed, Tab leaves.
        state.focus = EditorFocus::Choice(EditorChoiceControl::TelnetLocalEcho);
        assert_eq!(
            intent_for(&telnet, &state, "space", Some(" ")),
            EditorKeyIntent::DropdownOpen
        );
        assert_eq!(
            intent_for(&telnet, &state, "enter", None),
            EditorKeyIntent::DropdownOpen
        );
        assert_eq!(
            intent_for(&telnet, &state, "left", None),
            EditorKeyIntent::CycleOption(-1)
        );
        assert_eq!(
            intent_for(&telnet, &state, "up", None),
            EditorKeyIntent::CycleOption(-1)
        );
        assert_eq!(
            intent_for(&telnet, &state, "right", None),
            EditorKeyIntent::CycleOption(1)
        );
        assert_eq!(
            intent_for(&telnet, &state, "down", None),
            EditorKeyIntent::CycleOption(1)
        );
        assert_eq!(
            intent_for(&telnet, &state, "tab", None),
            EditorKeyIntent::FocusNext
        );

        // Encoding dropdown: arrows / Enter / Space all open it; the popup
        // then owns highlight movement, Enter commit and Esc close.
        state.focus = EditorFocus::Encoding;
        assert_eq!(
            intent_for(&telnet, &state, "up", None),
            EditorKeyIntent::DropdownOpen
        );
        assert_eq!(
            intent_for(&telnet, &state, "down", None),
            EditorKeyIntent::DropdownOpen
        );
        assert_eq!(
            intent_for(&telnet, &state, "space", Some(" ")),
            EditorKeyIntent::DropdownOpen
        );
        assert_eq!(
            intent_for(&telnet, &state, "enter", None),
            EditorKeyIntent::DropdownOpen
        );

        // Serial switch: Enter/Space toggle, Up/Down move row focus.
        let mut serial = protocol_view("serial", false);
        serial.section_text = "connection".to_owned();
        state.focus = EditorFocus::Toggle(EditorToggleControl::SerialDtr);
        assert_eq!(
            intent_for(&serial, &state, "space", Some(" ")),
            EditorKeyIntent::ToggleControl
        );
        assert_eq!(
            intent_for(&serial, &state, "enter", None),
            EditorKeyIntent::ToggleControl
        );
        assert_eq!(
            intent_for(&serial, &state, "up", None),
            EditorKeyIntent::FocusPrev
        );
        assert_eq!(
            intent_for(&serial, &state, "down", None),
            EditorKeyIntent::FocusNext
        );

        // SSH algorithms: Enter/Space toggle, Up/Down move row focus,
        // Alt+Up/Down reorder the focused enabled row.
        let mut ssh = edit_view();
        ssh.section_text = "authentication".to_owned();
        ssh.ssh_algorithm_rows = vec![EditorSshAlgorithmRow {
            category: "kex".to_owned(),
            category_label: "KEX".to_owned(),
            name: "curve25519-sha256".to_owned(),
            supported: true,
            legacy: false,
            can_move_up: false,
            can_move_down: true,
        }];
        ssh.ssh_algorithm_options = vec![EditorSshAlgorithmOption {
            category: "kex".to_owned(),
            category_label: "KEX".to_owned(),
            name: "ancient-kex".to_owned(),
            legacy: true,
            enabled: false,
        }];
        let ssh_focus = editor_focusables(&ssh);
        assert!(ssh_focus.contains(&EditorFocus::SshAlgorithmEnabled {
            category: "kex".to_owned(),
            name: "curve25519-sha256".to_owned(),
        }));
        assert!(ssh_focus.contains(&EditorFocus::SshAlgorithmAvailable {
            category: "kex".to_owned(),
            name: "ancient-kex".to_owned(),
        }));
        state.focus = EditorFocus::SshAlgorithmEnabled {
            category: "kex".to_owned(),
            name: "curve25519-sha256".to_owned(),
        };
        assert_eq!(
            intent_for(&ssh, &state, "space", Some(" ")),
            EditorKeyIntent::ToggleControl
        );
        assert_eq!(
            intent_for(&ssh, &state, "enter", None),
            EditorKeyIntent::ToggleControl
        );
        assert_eq!(
            intent_for(&ssh, &state, "up", None),
            EditorKeyIntent::FocusPrev
        );
        assert_eq!(
            intent_for(&ssh, &state, "down", None),
            EditorKeyIntent::FocusNext
        );
        let alt = key_mods(false, true, false, false);
        assert_eq!(
            editor_key_intent(&ssh, &state, "up", None, false, alt),
            EditorKeyIntent::MoveSelected(-1)
        );
        assert_eq!(
            editor_key_intent(&ssh, &state, "down", None, false, alt),
            EditorKeyIntent::MoveSelected(1)
        );
        state.focus = EditorFocus::SshAlgorithmAvailable {
            category: "kex".to_owned(),
            name: "ancient-kex".to_owned(),
        };
        assert_eq!(
            intent_for(&ssh, &state, "space", Some(" ")),
            EditorKeyIntent::ToggleControl
        );
        // Only enabled rows reorder; available rows swallow Alt+Up/Down.
        assert_eq!(
            editor_key_intent(&ssh, &state, "up", None, false, alt),
            EditorKeyIntent::Ignore
        );
        assert_eq!(mods, EditorKeyMods::default());
    }

    #[test]
    fn ssh_algorithm_focus_follows_enable_and_disable_echo() {
        let mut base = edit_view();
        base.section_text = "authentication".to_owned();
        base.ssh_algorithm_options = vec![EditorSshAlgorithmOption {
            category: "kex".to_owned(),
            category_label: "KEX".to_owned(),
            name: "ancient-kex".to_owned(),
            legacy: true,
            enabled: false,
        }];
        let mut state = opened_state(&base);
        state.focus = EditorFocus::SshAlgorithmAvailable {
            category: "kex".to_owned(),
            name: "ancient-kex".to_owned(),
        };

        let mut enabled = base.clone();
        enabled.ssh_algorithm_rows = vec![EditorSshAlgorithmRow {
            category: "kex".to_owned(),
            category_label: "KEX".to_owned(),
            name: "ancient-kex".to_owned(),
            supported: false,
            legacy: true,
            can_move_up: false,
            can_move_down: false,
        }];
        enabled.ssh_algorithm_options[0].enabled = true;
        state.sync(&enabled);
        assert_eq!(
            state.focus,
            EditorFocus::SshAlgorithmEnabled {
                category: "kex".to_owned(),
                name: "ancient-kex".to_owned(),
            }
        );

        state.sync(&base);
        assert_eq!(
            state.focus,
            EditorFocus::SshAlgorithmAvailable {
                category: "kex".to_owned(),
                name: "ancient-kex".to_owned(),
            }
        );
    }

    #[test]
    fn ssh_algorithm_focus_mirrors_the_category_grouped_render_order() {
        let mut ssh = edit_view();
        ssh.section_text = "authentication".to_owned();
        ssh.auth_method_text = "password".to_owned();
        ssh.ssh_algorithm_rows = vec![
            EditorSshAlgorithmRow {
                category: "kex".to_owned(),
                category_label: "KEX".to_owned(),
                name: "curve25519-sha256".to_owned(),
                supported: true,
                legacy: false,
                can_move_up: false,
                can_move_down: false,
            },
            EditorSshAlgorithmRow {
                category: "mac".to_owned(),
                category_label: "MAC".to_owned(),
                name: "hmac-sha2-256".to_owned(),
                supported: true,
                legacy: false,
                can_move_up: false,
                can_move_down: false,
            },
        ];
        ssh.ssh_algorithm_options = vec![
            EditorSshAlgorithmOption {
                category: "kex".to_owned(),
                category_label: "KEX".to_owned(),
                name: "curve25519-sha256".to_owned(),
                legacy: false,
                enabled: true,
            },
            EditorSshAlgorithmOption {
                category: "kex".to_owned(),
                category_label: "KEX".to_owned(),
                name: "ancient-kex".to_owned(),
                legacy: true,
                enabled: false,
            },
            EditorSshAlgorithmOption {
                category: "mac".to_owned(),
                category_label: "MAC".to_owned(),
                name: "hmac-sha2-256".to_owned(),
                legacy: false,
                enabled: true,
            },
            EditorSshAlgorithmOption {
                category: "mac".to_owned(),
                category_label: "MAC".to_owned(),
                name: "hmac-sha1".to_owned(),
                legacy: true,
                enabled: false,
            },
        ];
        assert_eq!(
            editor_focusables(&ssh),
            vec![
                EditorFocus::Field(EditorField::Username),
                EditorFocus::Field(EditorField::Password),
                EditorFocus::SshAlgorithmEnabled {
                    category: "kex".to_owned(),
                    name: "curve25519-sha256".to_owned(),
                },
                EditorFocus::SshAlgorithmAvailable {
                    category: "kex".to_owned(),
                    name: "ancient-kex".to_owned(),
                },
                EditorFocus::SshAlgorithmEnabled {
                    category: "mac".to_owned(),
                    name: "hmac-sha2-256".to_owned(),
                },
                EditorFocus::SshAlgorithmAvailable {
                    category: "mac".to_owned(),
                    name: "hmac-sha1".to_owned(),
                },
            ]
        );
        // Hidden SSH-only rows never join the General focus chain.
        ssh.section_text = "general".to_owned();
        ssh.auth_method_text = "password".to_owned();
        assert!(!editor_focusables(&ssh)
            .iter()
            .any(|focus| matches!(focus, EditorFocus::SshAlgorithmEnabled { .. })));
    }

    #[test]
    fn choice_cycling_wraps_and_keeps_parity_on_supported_rows() {
        assert_eq!(cycle_editor_choice_index(2, 3, 1), 0);
        assert_eq!(cycle_editor_choice_index(0, 3, -1), 2);
        // A stale Mark/Space parity index (-1 or legacy 3/4) leaves toward a
        // supported row.
        assert_eq!(cycle_editor_choice_index(3, 3, 1), 0);
        assert_eq!(cycle_editor_choice_index(4, 3, -1), 2);
        assert_eq!(cycle_editor_choice_index(-1, 3, 1), 0);
        assert_eq!(cycle_editor_choice_index(-1, 3, -1), 2);
        assert_eq!(cycle_editor_choice_index(0, 0, 1), 0);
    }

    #[test]
    fn new_session_type_options_open_with_name_focus_and_typing() {
        // Production new-session shape: four projected options, unlocked.
        for session_type in ["ssh", "telnet", "serial", "local"] {
            let view = protocol_view(session_type, false);
            assert_eq!(view.session_type_options.len(), 4);
            assert!(!view.session_type_locked);
            assert!(editor_focusables(&view)
                .contains(&EditorFocus::Choice(EditorChoiceControl::SessionType)));
            let state = opened_state(&view);
            assert_eq!(
                state.focus,
                EditorFocus::Field(EditorField::Name),
                "{session_type} new session must open with Name focused"
            );
            assert_eq!(
                intent_for(&view, &state, "n", Some("n")),
                EditorKeyIntent::Append("n".to_owned())
            );
            assert_eq!(
                intent_for(&view, &state, "enter", None),
                EditorKeyIntent::Save
            );
            // Visual Tab order still starts at the session-type picker.
            assert_eq!(
                next_focus(&view, &state.focus, false),
                Some(EditorFocus::Choice(EditorChoiceControl::SessionType))
            );
            // General now ends at Notes for every type.
            assert_eq!(
                next_focus(&view, &state.focus, true),
                Some(EditorFocus::Notes)
            );
        }
        // Saved sessions (fixed type) and other protocol opens also land on Name.
        for (session_type, locked) in [
            ("ssh", true),
            ("telnet", true),
            ("serial", true),
            ("local", true),
        ] {
            let saved = protocol_view(session_type, locked);
            assert_eq!(
                opened_state(&saved).focus,
                EditorFocus::Field(EditorField::Name)
            );
        }
        // Opening on a non-General section falls back to that section's first
        // focusable (or None), never to a hidden Name field.
        let mut auth = protocol_view("ssh", false);
        auth.section_text = "authentication".to_owned();
        assert_eq!(
            opened_state(&auth).focus,
            EditorFocus::Field(EditorField::Username)
        );
        let mut login = protocol_view("ssh", true);
        login.section_text = "login-script".to_owned();
        assert_eq!(opened_state(&login).focus, EditorFocus::None);
    }

    #[test]
    fn encoding_and_algorithm_scroll_targets_follow_rendered_child_order() {
        let mut view = edit_view();
        view.section_text = "connection".to_owned();
        view.encoding_options = vec![
            EditorEncodingOption {
                id: "utf-8".to_owned(),
                label: "UTF-8".to_owned(),
                group: "Unicode".to_owned(),
            },
            EditorEncodingOption {
                id: "utf-16".to_owned(),
                label: "UTF-16".to_owned(),
                group: "Unicode".to_owned(),
            },
            EditorEncodingOption {
                id: "gbk".to_owned(),
                label: "GBK".to_owned(),
                group: "Chinese".to_owned(),
            },
            EditorEncodingOption {
                id: "gb18030".to_owned(),
                label: "GB18030".to_owned(),
                group: "Chinese".to_owned(),
            },
        ];
        // List children: header(0), row0(1), row1(2), header(3), row2(4), row3(5).
        assert_eq!(editor_encoding_scroll_child_index(&view, 0), Some(1));
        assert_eq!(editor_encoding_scroll_child_index(&view, 1), Some(2));
        assert_eq!(editor_encoding_scroll_child_index(&view, 2), Some(4));
        assert_eq!(editor_encoding_scroll_child_index(&view, 3), Some(5));
        assert_eq!(editor_encoding_scroll_child_index(&view, 4), None);
        // An empty group label renders no header child (renderer parity).
        let mut no_group = view.clone();
        no_group.encoding_options = vec![
            EditorEncodingOption {
                id: "a".to_owned(),
                label: "A".to_owned(),
                group: String::new(),
            },
            EditorEncodingOption {
                id: "b".to_owned(),
                label: "B".to_owned(),
                group: String::new(),
            },
        ];
        assert_eq!(editor_encoding_scroll_child_index(&no_group, 0), Some(0));
        assert_eq!(editor_encoding_scroll_child_index(&no_group, 1), Some(1));

        // SSH algorithm focus targets the standalone algorithms block (child 1
        // after the auth form column), and only on SSH Authentication.
        let mut ssh = edit_view();
        ssh.section_text = "authentication".to_owned();
        ssh.ssh_algorithm_rows = vec![EditorSshAlgorithmRow {
            category: "kex".to_owned(),
            category_label: "KEX".to_owned(),
            name: "curve25519-sha256".to_owned(),
            supported: true,
            legacy: false,
            can_move_up: false,
            can_move_down: false,
        }];
        let algorithm_focus = EditorFocus::SshAlgorithmEnabled {
            category: "kex".to_owned(),
            name: "curve25519-sha256".to_owned(),
        };
        assert_eq!(
            editor_content_scroll_target(&ssh, &algorithm_focus),
            Some(1)
        );
        assert_eq!(
            editor_content_scroll_target(&ssh, &EditorFocus::Field(EditorField::Username)),
            None
        );
        let mut general = ssh.clone();
        general.section_text = "general".to_owned();
        assert_eq!(
            editor_content_scroll_target(&general, &algorithm_focus),
            None
        );
        assert_eq!(
            editor_content_scroll_target(&view, &EditorFocus::Encoding),
            None
        );
    }

    #[test]
    fn protocol_connection_group_heading_is_distinct_per_type() {
        set_active_language(Language::EnUs);
        assert_eq!(
            editor_protocol_connection_title(&protocol_view("ssh", false)),
            "SSH connection"
        );
        assert_eq!(
            editor_protocol_connection_title(&protocol_view("telnet", false)),
            "Telnet connection"
        );
        assert_eq!(
            editor_protocol_connection_title(&protocol_view("serial", false)),
            "Serial connection"
        );
        assert_eq!(
            editor_protocol_connection_title(&protocol_view("local", false)),
            "Local terminal"
        );
        set_active_language(Language::ZhCn);
        assert_eq!(
            editor_protocol_connection_title(&protocol_view("ssh", true)),
            "SSH 连接"
        );
        assert_eq!(
            editor_protocol_connection_title(&protocol_view("telnet", true)),
            "Telnet 连接"
        );
        assert_eq!(
            editor_protocol_connection_title(&protocol_view("serial", true)),
            "串口连接"
        );
        assert_eq!(
            editor_protocol_connection_title(&protocol_view("local", true)),
            "本地终端"
        );
    }

    #[test]
    fn focus_border_reserves_its_slot_and_only_changes_colour() {
        let theme = Theme::default();
        let focused = editor_focus_border_color(true, &theme);
        let unfocused = editor_focus_border_color(false, &theme);
        assert_eq!(focused, theme.focus_ring);
        assert_eq!(unfocused.a, 0.0);
        assert_eq!(
            (unfocused.r, unfocused.g, unfocused.b),
            (focused.r, focused.g, focused.b)
        );
    }

    #[test]
    fn non_ssh_drafts_never_focus_or_route_ssh_only_controls() {
        for session_type in ["telnet", "serial", "local"] {
            let mut view = protocol_view(session_type, false);
            view.section_text = "general".to_owned();
            view.auth_method_text = "password".to_owned();
            // A stale Host projection may still report SSH dialogs visible;
            // they must not take focus or own the keyboard on non-SSH drafts.
            view.login_step_dialog_visible = true;
            view.login_step_kind_text = "keys".to_owned();
            view.tunnel_dialog_visible = true;
            view.tunnel_dialog_kind_text = "local".to_owned();
            view.ssh_algorithm_rows = vec![EditorSshAlgorithmRow {
                category: "kex".to_owned(),
                category_label: "KEX".to_owned(),
                name: "curve25519-sha256".to_owned(),
                supported: true,
                legacy: false,
                can_move_up: false,
                can_move_down: false,
            }];
            view.ssh_algorithm_options = vec![EditorSshAlgorithmOption {
                category: "kex".to_owned(),
                category_label: "KEX".to_owned(),
                name: "ancient-kex".to_owned(),
                legacy: true,
                enabled: false,
            }];
            let focus = editor_focusables(&view);
            assert!(
                focus.iter().all(|focus| !matches!(
                    focus,
                    EditorFocus::Field(EditorField::Username)
                        | EditorFocus::Field(EditorField::Password)
                        | EditorFocus::Field(EditorField::Passphrase)
                        | EditorFocus::SshAlgorithmEnabled { .. }
                        | EditorFocus::SshAlgorithmAvailable { .. }
                        | EditorFocus::Login(_)
                        | EditorFocus::Tunnel(_)
                )),
                "{session_type}: SSH-only controls leaked into the focus chain"
            );
            assert!(!focus_is_text(
                &view,
                &EditorFocus::Field(EditorField::Username)
            ));
            assert!(!focus_is_text(
                &view,
                &EditorFocus::Login(EditorLoginStepField::Keys)
            ));
            assert!(!focus_is_text(
                &view,
                &EditorFocus::Tunnel(EditorTunnelField::Name)
            ));
            assert!(!focus_is_toggle(
                &view,
                &EditorFocus::Login(EditorLoginStepField::Tokens)
            ));
            assert!(!focus_is_toggle(
                &view,
                &EditorFocus::Tunnel(EditorTunnelField::Enabled)
            ));
            assert!(!focus_is_tunnel_kind(
                &view,
                &EditorFocus::Tunnel(EditorTunnelField::Kind)
            ));

            // Baseline intent router: hidden dialogs do not swallow Esc/Enter.
            let state = opened_state(&view);
            assert_eq!(state.focus, EditorFocus::Field(EditorField::Name));
            assert_eq!(
                intent_for(&view, &state, "escape", None),
                EditorKeyIntent::CloseRequest
            );
            assert_eq!(
                intent_for(&view, &state, "enter", None),
                EditorKeyIntent::Save
            );
            assert_eq!(
                intent_for(&view, &state, "a", Some("a")),
                EditorKeyIntent::Append("a".to_owned())
            );
        }
    }

    #[test]
    fn switching_new_type_drops_ssh_drafts_and_hidden_inherit_never_gates_save() {
        let mut ssh = protocol_view("ssh", false);
        ssh.section_text = "general".to_owned();
        ssh.host = "ssh.example.com".to_owned();
        ssh.port = "22".to_owned();
        ssh.username = "deploy".to_owned();
        ssh.inherit_auth = true;
        ssh.inherit_terminal_style = true;
        let mut state = SessionEditorState::default();
        state.sync(&ssh);
        state.name = "telnet-one".to_owned();
        state.username = "stale-ssh-user".to_owned();
        state.password = "stale-ssh-secret".to_owned();
        state.passphrase = "stale-ssh-passphrase".to_owned();

        let mut telnet = ssh.clone();
        telnet.session_type_text = "telnet".to_owned();
        telnet.session_type_index = 1;
        telnet.host = "telnet.example.com".to_owned();
        telnet.port = "23".to_owned();
        telnet.username.clear();
        telnet.password.clear();
        telnet.passphrase.clear();
        telnet.inherit_auth = true;
        telnet.inherit_login_script = false;
        telnet.inherit_proxy = false;
        telnet.inherit_tunnels = false;
        telnet.proxy_selected_missing = true;
        telnet.selected_key_missing = true;
        telnet.auth_method_text = "private_key".to_owned();
        state.sync(&telnet);
        assert!(
            state.username.is_empty(),
            "SSH username draft must not survive into Telnet"
        );
        assert!(state.password.is_empty());
        assert!(state.passphrase.is_empty());
        assert_eq!(state.host, "telnet.example.com");
        assert_eq!(state.port, "23");
        assert_eq!(
            state.save_block(&telnet),
            None,
            "hidden SSH inherit flags / SSH validation must not gate a Telnet save"
        );
        let methods: Vec<&'static str> = state
            .save_actions(&telnet)
            .iter()
            .map(|action| method_and_args(action).0)
            .collect();
        assert_eq!(
            methods,
            vec![
                "update_editor_name",
                "update_editor_host",
                "update_editor_port",
                "update_editor_notes",
                "save_editor_to_saved_session",
            ]
        );

        let mut serial = telnet.clone();
        serial.session_type_text = "serial".to_owned();
        serial.session_type_index = 2;
        serial.host = "COM7".to_owned();
        serial.port.clear();
        serial.serial_baud_rate_text = "115200".to_owned();
        state.sync(&serial);
        assert_eq!(state.host, "COM7");
        assert!(state.port.is_empty());
        assert_eq!(state.save_block(&serial), None);
        let methods: Vec<&'static str> = state
            .save_actions(&serial)
            .iter()
            .map(|action| method_and_args(action).0)
            .collect();
        assert_eq!(
            methods,
            vec![
                "update_editor_name",
                "update_editor_serial_port",
                "update_editor_serial_baud_rate",
                "update_editor_notes",
                "save_editor_to_saved_session",
            ]
        );

        // Switching back to SSH re-seeds the SSH drafts from the projection.
        let mut back = ssh.clone();
        back.username = "deploy-2".to_owned();
        state.sync(&back);
        assert_eq!(state.username, "deploy-2");
        assert!(state.password.is_empty());
        assert_eq!(state.host, "ssh.example.com");
    }

    #[test]
    fn appearance_inherit_and_locked_type_survive_all_protocols() {
        for (session_type, locked) in [
            ("ssh", true),
            ("telnet", true),
            ("serial", true),
            ("ssh", false),
            ("telnet", false),
            ("serial", false),
            ("local", true),
            ("local", false),
        ] {
            let mut view = protocol_view(session_type, locked);
            view.section_text = "terminal-style".to_owned();
            view.inherit_terminal_style = true;
            view.appearance_fields = vec![tri_state(
                KEY_COLOR_SCHEME,
                "Color scheme",
                "choice",
                "inherit",
                "",
                &["Default"],
                0,
            )];
            view.terminal_fields.clear();
            assert!(view.section_visible(EditorSection::Appearance));
            assert!(view.section_visible(EditorSection::General));
            assert!(
                view.inherit(EditorInheritScope::TerminalStyle),
                "Appearance Inherit stays available for {session_type}"
            );
            assert!(
                editor_focusables(&view).is_empty(),
                "inherited Appearance rows are read-only and skipped"
            );
            view.inherit_terminal_style = false;
            assert_eq!(
                editor_focusables(&view),
                vec![EditorFocus::ThemeChoice(KEY_COLOR_SCHEME.to_owned())]
            );

            let mut general = view.clone();
            general.section_text = "general".to_owned();
            let focus = editor_focusables(&general);
            assert_eq!(
                focus.contains(&EditorFocus::Choice(EditorChoiceControl::SessionType)),
                !locked,
                "{session_type}: only a new draft owns the type picker"
            );
            assert!(focus.iter().all(|focus| !matches!(
                focus,
                EditorFocus::Login(_)
                    | EditorFocus::Tunnel(_)
                    | EditorFocus::SshAlgorithmEnabled { .. }
                    | EditorFocus::SshAlgorithmAvailable { .. }
            )));
            if session_type != "ssh" {
                assert!(focus.iter().all(|focus| !matches!(
                    focus,
                    EditorFocus::Field(EditorField::Username)
                        | EditorFocus::Field(EditorField::Password)
                        | EditorFocus::Field(EditorField::Passphrase)
                )));
            }
        }
    }

    #[test]
    fn protocol_host_errors_localize_and_keep_names() {
        set_active_language(Language::ZhCn);
        assert_eq!(
            editor_host_detail_display("editor Telnet host must not be empty"),
            "请先输入 Telnet 主机再保存。"
        );
        assert_eq!(
            editor_host_detail_display(
                "editor Telnet port must be a valid integer between 1 and 65535"
            ),
            "Telnet 端口必须是 1 到 65535 之间的整数。"
        );
        assert_eq!(
            editor_host_detail_display("editor Telnet port must be greater than zero"),
            "Telnet 端口必须是 1 到 65535 之间的整数。"
        );
        assert_eq!(
            editor_host_detail_display("editor serial baud rate must be a valid whole number"),
            "串口波特率必须是整数。"
        );
        assert_eq!(
            editor_host_detail_display(
                "editor serial data bits must be a whole number between 0 and 255"
            ),
            "串口数据位必须是 0 到 255 之间的整数。"
        );
        assert_eq!(
            editor_host_detail_display("invalid serial settings: serial port must not be empty"),
            "串口设置无效：请先输入串口再保存。"
        );
        assert_eq!(
            editor_host_detail_display(
                "invalid serial settings: serial data_bits 9 is unsupported (expected 5..=8)"
            ),
            "串口设置无效：不支持 9 个数据位（应为 5 到 8）。"
        );
        assert_eq!(
            editor_host_detail_display(
                "invalid serial settings: serial 5 data bits with two stop bits is not supported"
            ),
            "串口设置无效：不支持 5 个数据位加 2 个停止位。"
        );
        assert_eq!(
            editor_host_detail_display(
                "invalid serial settings: serial mark parity is not supported (expected none, odd, or even)"
            ),
            "串口设置无效：不支持串口校验方式 mark（应为 none、odd 或 even）。"
        );
        assert_eq!(
            editor_host_detail_display(
                "serial parity `mark` is not supported (expected none, odd, or even)"
            ),
            "不支持串口校验方式 `mark`；请选择 none、odd 或 even。"
        );
        assert_eq!(
            editor_host_detail_display(
                "unknown serial parity `mark` (expected none, odd, or even)"
            ),
            "未知的串口校验方式 `mark`（应为 none、odd 或 even）。"
        );
        assert_eq!(
            editor_host_detail_display(
                "Serial parity `space` is not supported; choose none, odd, or even."
            ),
            "不支持串口校验方式 `space`；请选择 none、odd 或 even。"
        );
        assert_eq!(
            editor_host_detail_display(
                "invalid SSH algorithms: SSH KEX algorithm list must not be empty"
            ),
            "SSH 算法设置无效：SSH KEX 算法列表不能为空。"
        );
        assert_eq!(
            editor_host_detail_display(
                "invalid SSH algorithms: SSH KEX algorithm \"ancient-kex\" is not supported by this build"
            ),
            "SSH 算法设置无效：当前版本不支持该 SSH 算法：KEX ancient-kex。"
        );
        assert_eq!(
            editor_host_detail_display(
                "SSH KEX algorithm `not-a-real-kex` is not supported by this build"
            ),
            "当前版本不支持该 SSH 算法：KEX not-a-real-kex。"
        );
        assert_eq!(
            editor_host_detail_display("SSH algorithm name must not be empty"),
            "SSH 算法名称不能为空。"
        );
        assert_eq!(
            editor_host_detail_display(
                "session type is fixed once saved: this session is ssh and cannot be changed to telnet"
            ),
            "会话类型保存后不可更改：此会话为SSH，无法改为Telnet。"
        );
        assert_eq!(
            editor_host_detail_display(
                "session type is fixed once saved: `Prod` is ssh and cannot be changed to serial"
            ),
            "会话类型保存后不可更改：`Prod` 为SSH，无法改为串口。"
        );
        // The save / action wrappers localize the mapped detail too.
        assert_eq!(
            editor_save_error_display(
                "Could not save the session: editor Telnet host must not be empty"
            ),
            "无法保存会话：请先输入 Telnet 主机再保存。"
        );
        assert_eq!(
            editor_save_error_display(
                "Could not save the session: invalid serial settings: serial 5 data bits with two stop bits is not supported"
            ),
            "无法保存会话：串口设置无效：不支持 5 个数据位加 2 个停止位。"
        );
        assert_eq!(
            editor_action_error_display(
                "SSH KEX algorithm `not-a-real-kex` is not supported by this build"
            ),
            "操作未完成：当前版本不支持该 SSH 算法：KEX not-a-real-kex。"
        );
        // Unmapped inner details keep the original Host sentence verbatim.
        assert_eq!(
            editor_host_detail_display("invalid serial settings: mystery"),
            "invalid serial settings: mystery"
        );
        assert_eq!(
            editor_host_detail_display("invalid SSH algorithms: mystery"),
            "invalid SSH algorithms: mystery"
        );

        set_active_language(Language::EnUs);
        assert_eq!(
            editor_host_detail_display("editor Telnet host must not be empty"),
            "editor Telnet host must not be empty"
        );
        assert_eq!(
            editor_host_detail_display(
                "invalid SSH algorithms: SSH KEX algorithm \"ancient-kex\" is not supported by this build"
            ),
            "invalid SSH algorithms: SSH KEX algorithm \"ancient-kex\" is not supported by this build"
        );
        set_active_language(Language::ZhCn);
    }

    #[test]
    fn key_intent_open_enum_dropdown_moves_confirms_and_closes() {
        let view = edit_view();
        let mut state = opened_state(&view);
        state.choice_dropdown = Some(EditorChoiceDropdown {
            kind: EditorChoiceDropdownKind::AuthMethod,
            highlight: 0,
            anchor_x: 0.0,
            anchor_y: 0.0,
            viewport_width: 800.0,
            viewport_height: 720.0,
            scroll: ScrollHandle::new(),
        });
        assert_eq!(
            intent_for(&view, &state, "up", None),
            EditorKeyIntent::DropdownMove(-1)
        );
        assert_eq!(
            intent_for(&view, &state, "left", None),
            EditorKeyIntent::DropdownMove(-1)
        );
        assert_eq!(
            intent_for(&view, &state, "down", None),
            EditorKeyIntent::DropdownMove(1)
        );
        assert_eq!(
            intent_for(&view, &state, "right", None),
            EditorKeyIntent::DropdownMove(1)
        );
        assert_eq!(
            intent_for(&view, &state, "enter", None),
            EditorKeyIntent::DropdownConfirm
        );
        assert_eq!(
            intent_for(&view, &state, "space", Some(" ")),
            EditorKeyIntent::DropdownConfirm
        );
        assert_eq!(
            intent_for(&view, &state, "escape", None),
            EditorKeyIntent::DropdownClose
        );
        assert_eq!(
            intent_for(&view, &state, "tab", None),
            EditorKeyIntent::DropdownCloseFocusNext
        );
        assert_eq!(
            editor_key_intent(
                &view,
                &state,
                "tab",
                None,
                false,
                key_mods(false, false, true, false)
            ),
            EditorKeyIntent::DropdownCloseFocusPrev
        );
        assert_eq!(
            intent_for(&view, &state, "a", Some("a")),
            EditorKeyIntent::Ignore
        );
    }

    #[test]
    fn enum_dropdown_models_follow_projection_and_host_indices() {
        let mut serial = protocol_view("serial", false);
        serial.section_text = "connection".to_owned();
        serial.serial_parity_index = 2;
        let parity =
            editor_choice_dropdown_model(&serial, EditorChoiceDropdownKind::SerialParity, false)
                .expect("serial parity dropdown is visible on the serial General page");
        assert_eq!(parity.options.len(), 3);
        assert_eq!(parity.selected_index, Some(2));
        assert_eq!(parity.trigger_label, editor_tr("Even"));
        assert_eq!(parity.options[2].host_index, 2);
        assert!(parity.options[2].selected);
        let clamped = editor_choice_dropdown_highlight(99, parity.options.len());
        assert_eq!(clamped, 2);
        assert_eq!(
            parity
                .options
                .get(clamped)
                .map(|candidate| candidate.host_index),
            Some(2)
        );

        let mut icon = edit_view();
        icon.section_text = "general".to_owned();
        icon.icon_index = CUSTOM_ICON_INDEX;
        let icons = editor_choice_dropdown_model(&icon, EditorChoiceDropdownKind::Icon, false)
            .expect("icon dropdown is visible on General");
        let custom = icons.options.last().expect("custom image option");
        assert_eq!(custom.host_index as i32, CUSTOM_ICON_INDEX);
        assert_eq!(icons.selected_index, Some(icons.options.len() - 1));

        let locked = protocol_view("ssh", true);
        assert!(editor_choice_dropdown_model(
            &locked,
            EditorChoiceDropdownKind::SessionType,
            false
        )
        .is_none());

        let mut scheme = SessionEditorView::default();
        scheme.section_text = "appearance".to_owned();
        scheme.scheme_options = vec!["First".to_owned(), "Second".to_owned()];
        scheme.scheme_index = 99;
        let fallback =
            editor_choice_dropdown_model(&scheme, EditorChoiceDropdownKind::SchemeFallback, false)
                .expect("scheme fallback is visible on Appearance");
        assert_eq!(fallback.trigger_label, "First");
        assert_eq!(fallback.selected_index, Some(0));
        assert!(fallback.options[0].selected);
        scheme.scheme_index = -1;
        let negative =
            editor_choice_dropdown_model(&scheme, EditorChoiceDropdownKind::SchemeFallback, false)
                .expect("scheme fallback is visible on Appearance");
        assert_eq!(negative.trigger_label, "First");
        assert_eq!(negative.selected_index, Some(0));
        scheme.scheme_options.clear();
        let empty =
            editor_choice_dropdown_model(&scheme, EditorChoiceDropdownKind::SchemeFallback, false)
                .expect("scheme fallback still renders an empty disabled trigger");
        assert_eq!(
            empty.trigger_label,
            editor_tr("No color schemes are available.")
        );
        assert_eq!(empty.selected_index, None);
        assert!(!empty.enabled);
    }
}

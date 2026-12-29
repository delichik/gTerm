//! Settings dialog for the GPUI main shell (Phase 4 v1, extended in Phase 5
//! with the MCP and Advanced sections so all seven historical sections exist).
//!
//! A self-contained in-shell modal: the Host projection is the source of
//! truth for every value; edits call the existing Host `ui_call` methods and
//! the refreshed projection updates the UI. The dialog never writes config
//! files or invents values.
//!
//! ## Host semantics (verified against `yshell-app` runtime + dispatch)
//!
//! * **General** switches and the **MCP** switches / key actions are persisted
//!   immediately by their Host setters (`set_confirm_close_session`,
//!   `set_confirm_quit_app`, `set_debug_logging`, `set_mcp_enabled`,
//!   `set_resident_in_tray`, `set_mcp_listen_lan`, `set_mcp_view_user_connections`,
//!   `set_mcp_control_user_connections`, `set_mcp_auto_approve_control`,
//!   `update_mcp_control_grant_minutes`, `update_mcp_consent_timeout_secs`,
//!   `set_mcp_consent_timeout_allow`, `generate_mcp_api_key`) — they are not
//!   part of the Settings draft, so closing does not undo them. The Host has
//!   no draft/save path for MCP.
//! * **Appearance / Terminal / SFTP / Advanced** edits update Host *drafts*
//!   only (`update_settings_*`, `reset_settings_terminal_defaults`).
//!   `update_settings_appearance_*` is a live App-theme preview. `Save` calls
//!   `save_settings_all`, which validates every draft section, persists one
//!   config write, re-applies terminal limits, re-resolves the appearance of
//!   the already-open terminals (Stage B) and closes the Host-side dialog.
//!   A validation failure keeps the dialog open and projects an inline status.
//! * **Close / Esc / scrim click** call `close_settings_appearance`: the Host
//!   reloads every draft from the persisted config, reverts the App-theme
//!   preview and closes its Settings flag. This mirrors the Slint Cancel path
//!   (× / Esc / Cancel all end in `close_settings_appearance`).
//! * **Appearance → 管理终端样式…** (`SettingsEdit::ManageTerminalStyles`)
//!   dispatches the Host `open_theme_manager` ui_call through the same
//!   Settings dispatch (no Settings value changes, no local theme state). The
//!   Host Theme Manager paints above Settings and the shell key router handles
//!   it before Settings, so Settings stays open underneath and Esc closes the
//!   Theme Manager first. Activating the entry clears its local focus and arms
//!   a short round-trip guard **before** `open_theme_manager` is dispatched:
//!   until the Host projection shows `theme_manager_visible` (or the guard
//!   times out) the Settings key handler is inert, so a quick Esc cannot close
//!   Settings instead of the Theme Manager. Once the Theme Manager is visible
//!   (and again after it closes) the entry focus is clean and Tab re-focuses
//!   it. The entry lives only on the Appearance page, is disabled while
//!   `save_settings_all` is in flight, and is mouse-clickable or focusable
//!   with Tab (Enter / Space activate it).
//!
//! The dialog waits for the Host projection to report the outcome of
//! `save_settings_all` instead of assuming success: only a `saved` SFTP status
//! plus the saved Appearance status closes the dialog; a projected rejection
//! keeps it open and focuses the failing section; no response clears the
//! pending state after [`SAVE_TIMEOUT`] without closing.
//!
//! ## Free-text fields
//!
//! The MCP tab and the numeric fields on Appearance (font size) and Terminal
//! (scrollback limits) use local text drafts; the projection stays
//! authoritative:
//!
//! * **Port** starts from `settings_mcp_port_text`. Typing/paste keeps ASCII
//!   digits only and caps the buffer at five characters; empty, `0`, `>65535`
//!   and non-numeric drafts show an inline Chinese error and emit **no** Host
//!   call. Enter (while focused) or the row's `Apply` button sends
//!   `update_mcp_port([port])` (`HostArg::Str`) and waits for the projection to
//!   echo the canonical value before the field is considered saved. A focused
//!   or dirty draft is never clobbered by a projection refresh; a clean,
//!   unfocused buffer adopts Host changes.
//! * **API key** uses an explicit `Edit key`/`Set key` flow. The stored key is
//!   never copied into the buffer or painted: the input shows one bullet per
//!   typed character and the raw pending value lives only in the local buffer
//!   and the `update_mcp_api_key([text])` payload. `Save key`/Enter trims and
//!   requires a non-empty key (the Host trims too); the explicit `Clear key`
//!   button sends `update_mcp_api_key([""])`, matching `set_mcp_api_key`'s
//!   empty-clears semantics. `Generate key` and `Copy key` are unchanged
//!   (Generate rotates through the Host; Copy reads the projection at click
//!   time). `McpSecret`/pending state redact their `Debug`, and
//!   [`SettingsView`] has a manual `Debug` so the projected key never reaches a
//!   log or panic message.
//! * **Focus/keyboard**: clicking an input or pressing Tab on the MCP tab
//!   focuses it; Tab/Shift+Tab cycle Port/API key; Left/Right/Home/End move the
//!   caret (Shift extends the selection), Ctrl+Left/Right jump by word,
//!   Backspace/Delete edit at the caret, Ctrl+A selects all and Ctrl+C/Ctrl+X
//!   copy/cut the selection, Ctrl+V pastes filtered text at the caret
//!   (replacing any selection); Enter commits the focused field; Up/Down are
//!   consumed while a field is focused so they never switch sections;
//!   Esc/Close/scrim click still close with the existing discard semantics.
//!   With no field focused the existing Up/Down (and now Left/Right) section
//!   navigation stays in effect. The modal handler always consumes the key, so
//!   nothing leaks to the terminal or Quick Connect.
//! * **Approval retention** (`settings_mcp_control_grant_minutes_text`) and
//!   **Approval timeout** (`settings_mcp_consent_timeout_secs_text`) reuse the
//!   same MCP draft model: digits only, validated locally against 1–1440
//!   minutes / 1–3600 seconds. Invalid drafts keep an inline error and send
//!   nothing; Enter commits `update_mcp_control_grant_minutes` /
//!   `update_mcp_consent_timeout_secs` (`HostArg::Str`) and waits for the
//!   projected echo. They persist immediately and never join the Save draft.
//! * **On timeout** (`settings_mcp_consent_timeout_allow`) is a dropdown with
//!   `Deny` / `Allow` (`set_mcp_consent_timeout_allow`, `HostArg::Bool`); the
//!   committed option always comes from the Host projection.
//! * A worker failure (`update_mcp_port: …` / `update_mcp_api_key: …` in
//!   `state.status.status_text`) keeps the draft and shows the Host detail in
//!   the field's inline Chinese error; a call that neither echoes nor reports
//!   an error settles after [`SAVE_TIMEOUT`] as a timeout error, never as a
//!   success. The dialog does not optimistically write the saved value.
//!
//! ## Deliberately out of scope / read-only
//!
//! The custom SFTP editor path stays read-only. Font family is selectable from
//! the Host-projected `settings_appearance_font_options` (system mono presets +
//! bundled DejaVu + the current imported path) through a searchable dropdown
//! (click / Enter / Space, then filter with typing and pick with click / ↑↓ /
//! Enter; dispatched through `update_settings_appearance_font_family`), or a
//! custom `.ttf` / `.otf` file returned by the native `Browse…` open-file dialog
//! (run on GPUI's background executor; the picked path goes through the same
//! Host draft action). The optional single **Backup font** has its own native
//! `Browse…` and `Clear` actions (`update_settings_appearance_backup_font`);
//! cancel leaves the Host draft untouched. Save validates and persists the font
//! paths and re-applies open terminals (Host-owned; the Shell never writes
//! config). Font size and the Terminal scrollback limits are numeric text
//! fields that only send in-range values through the existing Host draft
//! actions; invalid drafts keep an inline error and block Save. Reduce motion
//! is a real toggle persisted immediately by `set_reduce_motion`, projected as
//! `settings_reduce_motion`, and applied to the Settings open fade plus GPUI's
//! `App::set_reduce_motion`. The language dropdown emits `set_ui_language` and
//! waits for the projection. The Security tab shows the
//! master-password status (`已设置` /
//! `未设置`, plus `已锁定` while the session is locked) and offers the real
//! Host actions: `设置主密码…` when no master password is set, or
//! `更改主密码…`, `移除主密码…` and the destructive `重置主密码…` when one is
//! set. Each button sends `open_master_password_dialog([kind])` through the
//! normal Settings dispatch; the Host projection opens the generic
//! master-password dialog in `auth_dialogs.rs`, which paints above Settings and
//! owns the keyboard until the Host closes it. Settings never fakes a master
//! password state and never buffers a master password itself (the masked
//! fields and their validation live in `auth_dialogs.rs`). The manager rows
//! (known hosts / private keys / proxy profiles counts) stay read-only. The
//! Advanced tab shows the Host-projected `settings_debug_log_dir_text` path
//! read-only.
//!
//! The MCP inputs use the shared single-line editing model in
//! [`super::text_edit`] (caret + selection in Unicode scalar values): typing,
//! paste and an IME commit all insert at the caret and replace any selection;
//! the focused field paints the caret at its real buffer position plus a wash
//! over the selection. There is still no inline IME preedit overlay: the
//! composed string arrives on the commit keydown's `key_char` (or through the
//! platform `WM_IME_COMPOSITION` → `replace_text_in_range` path for the
//! terminal; tool windows route committed text through the same key handler).
//!
//! Contract used by `shell.rs`:
//!   * `ShellView.settings_dialog` (this module's state)
//!   * `ShellView::settings_dialog_visible()`
//!   * `ShellView::settings_dialog_overlay(theme, cx)`
//!   * `ShellView::handle_settings_dialog_key(ev, window, cx)`
//!   * `ShellState.settings: SettingsView`, mapped from the wire projection in
//!     `terminal_frame::state_from_projection`.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    anchored, deferred, div, img, point, prelude::*, px, AnyElement, Bounds, ClipboardItem,
    Context, Div, FontWeight, KeyDownEvent, MouseButton, ObjectFit, PathPromptOptions, Pixels,
    Rgba, Role, ScrollHandle, SharedString, Stateful, Toggled, Window,
};
use yshell_gpui_wire::projection::ThemePreviewFrame;
use yshell_gpui_wire::ShellProjection;

use crate::terminal_input::quick_connect_prefer_text;

use super::context_menu_anchor::context_menu_origin;
use super::i18n;
use super::icons;
use super::language;
use super::motion;
use super::shell::ShellView;
use super::state::{HostArg, ShellAction};
use super::text_edit::{self, Caret, Motion};
use super::theme::Theme;

/// Terminal font-size range accepted by the Host (`runtime/theme.rs`:
/// `THEME_FONT_SIZE_MIN..=THEME_FONT_SIZE_MAX`).
const FONT_SIZE_MIN: i32 = 6;
const FONT_SIZE_MAX: i32 = 72;

/// How long `Save` waits for the Host projection to report the outcome before
/// the pending state is cleared (the dialog stays open, nothing is assumed).
const SAVE_TIMEOUT: Duration = Duration::from_secs(6);

/// Exact Host-projected status strings used to classify a save outcome.
/// `runtime/theme.rs` `SettingsAppearanceStatus::display_text` and
/// `runtime/settings.rs` `SettingsSftpStatus::kind_id`.
const APPEARANCE_STATUS_SAVED: &str = "Saved the terminal appearance defaults.";
const APPEARANCE_STATUS_HINT_PREFIX: &str = "Changes apply to terminals opened after saving";
const SFTP_STATUS_SAVED: &str = "saved";
const SFTP_STATUS_CUSTOM_EDITOR_PATH_REQUIRED: &str = "custom-editor-path-required";
const SFTP_STATUS_DOWNLOAD_DIRECTORY_INVALID: &str = "download-directory-invalid";

/// Scrollback ranges accepted by the Host (`runtime/panels.rs`:
/// `SETTINGS_SCROLLBACK_LINES_MIN/MAX` and
/// `SETTINGS_SCROLLBACK_MAX_CELLS_MIN/MAX`).
const SCROLLBACK_LINES_MIN: usize = 100;
const SCROLLBACK_LINES_MAX: usize = 1_000_000;
const SCROLLBACK_MAX_CELLS_MIN: usize = 100_000;
const SCROLLBACK_MAX_CELLS_MAX: usize = 100_000_000;

/// Longest numeric text accepted in a Settings number field (`usize` values up
/// to 100,000,000 fit in nine decimal digits).
const NUMBER_INPUT_MAX_LEN: usize = 9;

/// Shared width/style geometry for Settings dropdown triggers and popups.
const SETTINGS_SELECT_WIDTH: f32 = 240.0;
const SETTINGS_SELECT_ROW_HEIGHT: f32 = 32.0;
const SETTINGS_SELECT_MAX_VISIBLE_ROWS: usize = 8;
const SETTINGS_SELECT_PADDING: f32 = 8.0;

/// Width of the numeric text inputs (same as the existing MCP port input).
const SETTINGS_NUMBER_INPUT_WIDTH: f32 = 150.0;

/// Longest MCP port text (a `u16` has at most five decimal digits).
const MCP_PORT_MAX_LEN: usize = 5;

/// Longest approval-retention / approval-timeout text. The accepted maxima
/// (`1440` / `3600`) are four decimal digits; values outside the range keep
/// their inline error and are never sent.
const MCP_APPROVAL_NUMBER_MAX_LEN: usize = 4;

/// Session approval retention range (minutes) accepted by the Host
/// `update_mcp_control_grant_minutes`.
const MCP_CONTROL_GRANT_MINUTES_MIN: u32 = 1;
const MCP_CONTROL_GRANT_MINUTES_MAX: u32 = 1440;

/// Approval timeout range (seconds) accepted by the Host
/// `update_mcp_consent_timeout_secs`.
const MCP_CONSENT_TIMEOUT_SECS_MIN: u32 = 1;
const MCP_CONSENT_TIMEOUT_SECS_MAX: u32 = 3600;

/// How long an MCP port/API-key commit waits for its Host projection before the
/// pending state is cleared with a timeout error (the draft is kept).
const MCP_COMMIT_TIMEOUT: Duration = Duration::from_secs(6);

/// How long the Settings key handler stays inert after dispatching
/// `open_theme_manager` from the Appearance entry, waiting for the Host
/// projection to flip `theme_manager_visible`. Within this window a quick
/// Esc / Tab / Enter / Space must not reach Settings (Esc belongs to the
/// incoming Theme Manager). If the Host never opens the manager the guard
/// expires and Settings becomes responsive again.
const STYLES_OPEN_GUARD_TIMEOUT: Duration = Duration::from_millis(600);

/// Geometry of the Appearance font-family dropdown (window-space popup).
/// Every option row is 32 px tall; at most 8 rows are visible and the list
/// scrolls for the remaining matches. Width/height feed the viewport clamp.
const FONT_MENU_WIDTH: f32 = 320.0;
const FONT_MENU_ROW_HEIGHT: f32 = 32.0;
const FONT_MENU_MAX_VISIBLE_ROWS: usize = 8;
const FONT_MENU_SEARCH_HEIGHT: f32 = 36.0;
const FONT_MENU_PADDING: f32 = 8.0;
/// Inline terminal preview height on Settings → Appearance (same as Session
/// Editor's Appearance preview box; the Host renders the fixed-size frame).
const SETTINGS_APPEARANCE_PREVIEW_HEIGHT: f32 = 126.0;

// ---------------------------------------------------------------------------
// Local localization
// ---------------------------------------------------------------------------

/// Chinese copy for Settings-only sentences that the shared `view::i18n`
/// catalog does not cover. Strings absent here and from the catalog fall back
/// to the English source via `i18n::t`.
fn settings_tr(en: &'static str) -> &'static str {
    if crate::view::i18n::is_english() {
        return en;
    }
    match en {
        // Section tabs (one-line subtitle under the heading).
        "Confirmation prompts, diagnostics and language." => "确认提示、诊断与语言。",
        "Preview" => "预览",
        "No preview frame from the host." => "主机尚未提供预览。",
        "App theme, accent colour and terminal typography." => "应用主题、强调色与终端排版。",
        "Selection, mouse, paste and scrollback behaviour." => "选择、鼠标、粘贴与回滚缓冲行为。",
        "Master password actions and stored security items." => "主密码操作与已存储的安全项。",
        "Local MCP endpoint and AI permissions. Changes persist immediately." => "本地 MCP 端点与 AI 权限。更改会立即生效。",
        "Debug logging and runtime paths." => "调试日志与运行时路径。",
        "Defaults applied to new SFTP tabs." => "应用于新 SFTP 标签页的默认值。",
        // Dialog chrome / footer.
        "Validated and persisted by the Host." => "由 Host 校验并持久化。",
        "Saving settings…" => "正在保存设置…",
        "Save did not complete. Review the section status and try again." => "保存未完成。请查看分区状态后重试。",
        "Fix the highlighted number before saving." => "请先修正标红的数字后再保存。",
        "Saving…" => "正在保存…",
        // Stepper accessible labels.
        "Decrease {title}" => "减小{title}",
        "Increase {title}" => "增大{title}",
        "Decrease font size" => "减小字号",
        "Increase font size" => "增大字号",
        // Appearance / accent.
        "Accent colour" => "强调色",
        "Accent colour: {name}" => "强调色：{name}",
        "Blue" => "蓝色",
        "Theme mode" => "主题模式",
        "Follow the system appearance, or force the light or dark palette." => "跟随系统外观，或强制使用浅色或深色配色。",
        "Previewed immediately; saved with the rest of Appearance." => "立即预览；随外观其余设置一起保存。",
        "Terminal styles" => "终端样式",
        "Manage terminal styles..." => "管理终端样式…",
        "Open the Host Terminal Styles manager to preview, edit and choose the default terminal theme. Changes there are saved by the Host." => "打开宿主的“终端样式”管理器，预览、编辑并选择默认终端配色。此处的更改由宿主保存。",
        "Terminal font size in logical pixels (6–72). Applied to open terminals on Save." => "终端字号（逻辑像素，6–72）。保存后应用到已打开的终端。",
        "Font family" => "字体",
        "Font family options" => "字体选项",
        "Font family: {name}" => "字体：{name}",
        "Search fonts…" => "搜索字体…",
        "No matching fonts" => "没有匹配的字体",
        "Choose from the Host font options. Applied to the open terminal when you save." => "从 Host 提供的字体选项中选择；保存后应用到已打开的终端。",
        "Choose from the Host font options or browse for a custom .ttf/.otf font file. Applied to the open terminal when you save." => "从 Host 提供的字体选项中选择，或浏览选择自定义 .ttf/.otf 字体文件；保存后应用到已打开的终端。",
        "Optional fallback font file (.ttf/.otf) for glyphs the primary font lacks. Applied to open terminals on Save." => "主字体缺少字形时使用的可选备用字体文件（.ttf/.otf）；保存后应用到已打开的终端。",
        "Browse…" => "浏览…",
        "Browse for a custom font file" => "浏览自定义字体文件",
        "Browse for a backup font file" => "浏览备用字体文件",
        "Clear" => "清除",
        "Clear backup font" => "清除备用字体",
        "Reduce motion" => "减少动画",
        "Turns off non-essential GPUI animations, including the Settings open transition." => "关闭非必要的 GPUI 动画，包括设置界面的打开过渡。",
        "Host default" => "默认字体",
        "Default font" => "默认字体",
        "Read-only in this build; the Host reports {count} font option(s)." => "此版本为只读；Host 报告了 {count} 个字体选项。",
        "Backup font" => "备用字体",
        "The native font file picker is unavailable on this platform. Choose a Host font preset instead; the Browse buttons stay disabled." => {
            "此平台不提供系统字体文件选择器。请改用 Host 字体预设；浏览按钮保持禁用。"
        }
        "That file is not a .ttf or .otf font. Choose a TrueType or OpenType font file." => {
            "该文件不是 .ttf 或 .otf 字体；请选择 TrueType 或 OpenType 字体文件。"
        }
        "Read-only in this build; the Host value is preserved." => "此版本为只读；Host 的值会被保留。",
        "None" => "无",
        "{value} (invalid)" => "{value}（无效）",
        // General.
        "Confirm before closing tabs" => "关闭标签页前确认",
        "Ask before closing a tab that has an active connection." => "关闭带有活动连接的标签页前询问。",
        "Confirm before quitting" => "退出前确认",
        "Ask before quitting the app while sessions are still connected." => "仍有会话连接时，退出应用前询问。",
        "Write process debug logs under the config folder's logs directory." => "将进程调试日志写入配置文件夹下的 logs 目录。",
        "Read-only in this build; the Host language preference is preserved." => "此版本为只读；Host 的语言偏好会被保留。",
        "Confirmation and logging switches are persisted by the Host as soon as they are toggled." => "确认与日志开关一经切换即由 Host 持久化。",
        "Applies to menus, dialogs and the status bar. Saved by the Host immediately." => "应用于菜单、对话框与状态栏。由 Host 立即保存。",
        "Confirmation, logging and language choices are persisted by the Host as soon as they are changed." => "确认、日志与语言选项一经更改即由 Host 持久化。",
        "Change the UI language on the General tab." => "请在“通用”标签页更改界面语言。",
        // Terminal.
        "Auto-copy on select" => "选中时自动复制",
        "Copy selected terminal text to the clipboard when the selection ends." => "选区结束时，将选中的终端文本复制到剪贴板。",
        "What a middle-button click does in the terminal." => "终端中点击鼠标中键时的行为。",
        "What a right-button click does in the terminal." => "终端中点击鼠标右键时的行为。",
        "How pasted text containing line breaks is handled." => "如何处理包含换行的粘贴文本。",
        "How terminal lines wider than the viewport are displayed." => "超出视口宽度的终端行如何显示。",
        "{lines} lines / {cells} cells" => "{lines} 行 / {cells} 个单元格",
        "Reset terminal defaults" => "重置终端默认值",
        "Load the built-in defaults into the form; choose Save to persist them." => "将内置默认值载入表单；选择“保存”以持久化。",
        "Scrollback limit" => "回滚缓冲上限",
        "Edit scrollback limits on the Advanced tab; Reset defaults also restores them." => "可在“高级”标签页编辑回滚缓冲上限；重置默认值也会恢复它们。",
        "Terminal changes are Host drafts until Save; Reset defaults only reloads the form." => "终端更改在保存前只是 Host 草稿；重置默认值仅重新载入表单。",
        // SFTP.
        "Start new SFTP tabs with hidden files visible." => "新 SFTP 标签页默认显示隐藏文件。",
        "Show local directory" => "显示本地目录",
        "Show the local files pane in the SFTP workspace. When hidden, downloads go to the default download directory." => {
            "在 SFTP 工作区显示本地文件面板。隐藏后，下载的文件会保存到默认下载目录。"
        }
        "Default download directory" => "默认下载目录",
        "Where SFTP downloads are saved while the local directory is hidden. Empty uses the system Downloads folder." => {
            "隐藏本地目录时 SFTP 下载的保存位置。留空则使用系统“下载”文件夹。"
        }
        "System Downloads folder" => "系统“下载”文件夹",
        "Browse for a download directory" => "浏览默认下载目录",
        "Clear download directory" => "清除默认下载目录",
        "Choose a valid folder for the default download directory." => {
            "请选择有效的文件夹作为默认下载目录。"
        }
        "Conflict action" => "冲突处理",
        "What to do when a transferred file already exists." => "传输的文件已存在时的处理方式。",
        "Editor opened for remote files. Options are reported by the Host." => "用于打开远程文件的编辑器。选项由 Host 报告。",
        "Editor options" => "编辑器选项",
        "None reported" => "未报告任何选项",
        "The Host did not project any external-editor options." => "Host 未投影任何外部编辑器选项。",
        "Custom editor path" => "自定义编辑器路径",
        "Read-only in this build; the path picker is not available." => "此版本为只读；路径选择器不可用。",
        // Security.
        "Set" => "已设置",
        "Not set" => "未设置",
        "Locked" => "已锁定",
        "No master password is configured." => "尚未配置主密码。",
        "Configured and locked for this session; unlock through the master-password prompt." => "已配置，且本会话已锁定；请通过主密码提示解锁。",
        "Configured and unlocked for this session." => "已配置，且本会话已解锁。",
        "Set master password…" => "设置主密码…",
        "Change master password…" => "更改主密码…",
        "Remove master password…" => "移除主密码…",
        "Reset master password…" => "重置主密码…",
        "Set master password" => "设置主密码",
        "Change master password" => "更改主密码",
        "Remove master password" => "移除主密码",
        "Reset master password (deletes protected data)" => "重置主密码（删除受保护的数据）",
        "Master password changes are validated and persisted by the Host." => "主密码更改由 Host 校验并持久化。",
        "Set a password to encrypt saved sessions and keys." => "设置主密码后，已保存的会话和密钥将被加密。",
        "Remove keeps saved files but stops protecting them with your master password; Reset deletes protected data. Both cannot be undone." => "移除主密码后已保存文件仍会保留，但不再受主密码保护；重置主密码会删除受保护的数据。两者都无法撤销。",
        "Known hosts" => "已知主机",
        "Manager actions are counts only in this build." => "管理器操作在此版本仅显示计数。",
        "Saved host keys in known_hosts." => "known_hosts 中已保存的主机密钥。",
        "Private keys" => "私钥",
        "Managed private keys." => "由本应用管理的私钥。",
        "Proxy profiles" => "代理配置",
        "Saved proxy profiles." => "已保存的代理配置。",
        // MCP.
        "Enable MCP" => "启用 MCP",
        "Host the local MCP endpoint so AI hosts can connect. Off by default." => "托管本地 MCP 端点，供 AI 宿主连接。默认关闭。",
        "Keep running in the tray after closing windows" => "关闭窗口后继续驻留托盘",
        "Close all windows and keep the Host and an enabled MCP endpoint running in the background. Reopen or quit from the tray. MCP does not run when it is disabled." => "关闭所有窗口后 Host 与已启用的 MCP 继续在后台运行；可从托盘打开或退出。未启用 MCP 时不会运行 MCP。",
        "Local = 127.0.0.1; LAN = 0.0.0.0. LAN is less safe without an API key." => "本地 = 127.0.0.1；局域网 = 0.0.0.0。未设置 API 密钥时，局域网安全性较低。",
        "Local MCP listen port (1–65535). Press Enter or Apply to save." => "本地 MCP 监听端口（1–65535）。按 Enter 或“应用”保存。",
        "MCP port" => "MCP 端口",
        "MCP API key" => "MCP API 密钥",
        "Enter a port (1–65535)" => "输入端口（1–65535）",
        "Enter a new API key" => "输入新的 API 密钥",
        "Apply" => "应用",
        "Saving port…" => "正在保存端口…",
        "Saving key…" => "正在保存密钥…",
        "Clearing key…" => "正在清除密钥…",
        "Edit key" => "编辑密钥",
        "Set key" => "设置密钥",
        "Save key" => "保存密钥",
        "Clear key" => "清除密钥",
        // MCP validation, commit errors and timeouts (all shown inline).
        "Enter an MCP port (1–65535)." => "请输入 MCP 端口（1–65535）。",
        "The port may contain digits only, in the range 1–65535." => {
            "端口只能包含数字，范围 1–65535。"
        }
        "The port must be a number between 1 and 65535." => "端口必须是 1–65535 之间的数字。",
        "The key must not be empty; to clear the saved key, click “Clear key”." => {
            "密钥不能为空；如需清除已保存的密钥，请点击“清除密钥”。"
        }
        "Could not save the port" => "端口保存失败",
        "Could not clear the key" => "清除密钥失败",
        "Could not save the key" => "保存密钥失败",
        "Saving the port timed out. Try again." => "保存端口超时，请重试。",
        "Saving the key timed out. Try again." => "保存密钥超时，请重试。",
        "Clearing the key timed out. Try again." => "清除密钥超时，请重试。",
        "The key is never shown in clear text and is kept only in the pending input. Leave it empty to cancel; press Enter or Save key to submit." => "密钥不会以明文显示，仅保存在待提交的输入中。留空不会保存；按 Enter 或“保存密钥”提交。",
        "Generate key" => "生成密钥",
        "Copy key" => "复制密钥",
        "Optional; recommended for LAN. Edit or Generate replaces the stored key immediately." => "可选；建议在局域网中使用。编辑或“生成密钥”会立即替换已存储的密钥。",
        "Optional; recommended for LAN. Edit the key here; enable MCP to generate or copy the stored key." => "可选；建议在局域网中使用。可在此编辑密钥；启用 MCP 后可生成或复制已存储的密钥。",
        "Configured (hidden)" => "已配置（隐藏）",
        "View user connections" => "查看用户连接",
        "AI can see user-created connections, not only tabs it opened itself." => "AI 可以查看用户创建的连接，而不仅是它自己打开的标签页。",
        "Control user connections" => "控制用户连接",
        "AI can operate user-created connections. Control implies View; turning View off also turns Control off." => "AI 可以操作用户创建的连接。控制包含查看；关闭查看也会关闭控制。",
        "Auto-approve control" => "自动批准控制",
        "Skip the control consent dialog. Only applies while MCP is on." => "跳过控制授权对话框。仅在 MCP 开启时适用。",
        "Approval retention" => "会话授权有效期",
        "Approval timeout" => "审批超时",
        "On timeout" => "超时处理",
        "Deny" => "拒绝",
        "Allow" => "允许",
        "1–1440 minutes. Press Enter to save." => "1–1440 分钟，按 Enter 保存。",
        "1–3600 seconds. Press Enter to save." => "1–3600 秒，按 Enter 保存。",
        "What happens if approval times out." => "审批超时后的处理方式。",
        "Saving approval retention…" => "正在保存会话授权有效期…",
        "Saving approval timeout…" => "正在保存审批超时…",
        "Enter approval retention in minutes (1–1440)." => {
            "请输入会话授权有效期（分钟，1–1440）。"
        }
        "Approval retention must be a whole number between 1 and 1440 minutes." => {
            "会话授权有效期必须是 1–1440 之间的整数分钟。"
        }
        "Enter an approval timeout in seconds (1–3600)." => {
            "请输入审批超时时间（秒，1–3600）。"
        }
        "Approval timeout must be a whole number between 1 and 3600 seconds." => {
            "审批超时必须是 1–3600 之间的整数秒。"
        }
        "Could not save approval retention" => "会话授权有效期保存失败",
        "Could not save approval timeout" => "审批超时保存失败",
        "Saving the approval retention timed out. Try again." => {
            "会话授权有效期保存超时，请重试。"
        }
        "Saving the approval timeout timed out. Try again." => {
            "审批超时设置保存超时，请重试。"
        }
        "Could not save the timeout action" => "超时处理保存失败",
        "Saving the timeout action timed out. Try again." => "超时处理保存超时，请重试。",
        "Status" => "状态",
        "Reported by the Host listener; not editable here." => "由 Host 监听器报告；此处不可编辑。",
        "Host config snippet" => "Host 配置片段",
        "Connect your AI host via Streamable HTTP (/mcp) or SSE (/sse)." => "通过 Streamable HTTP（/mcp）或 SSE（/sse）连接你的 AI 宿主。",
        "The Host did not report a config snippet." => "Host 未报告配置片段。",
        "MCP switches, port and key changes persist in the Host immediately. Save persists the other sections and closes this dialog; it does not submit unapplied MCP edits." => "MCP 开关、端口与密钥由 Host 立即持久化；底部“保存”仅持久化其它分区并关闭此对话框，不会提交未应用的 MCP 编辑。",
        "Listening on {detail}" => "正在监听 {detail}",
        "Failed: {detail}" => "失败：{detail}",
        // Host-projected Appearance / SFTP / master-password status sentences.
        "Saved the terminal appearance defaults." => "已保存终端外观默认值。",
        "Changes apply to terminals opened after saving; open terminals keep their theme." => {
            "更改将应用于保存后打开的终端；已打开的终端保留其主题。"
        }
        "Changes apply to terminals opened after saving" => "更改将应用于保存后打开的终端",
        "Defaults apply to new SFTP tabs." => "默认值将应用于新的 SFTP 标签页。",
        "Saved the SFTP defaults." => "已保存 SFTP 默认值。",
        // Advanced.
        "{value} lines" => "{value} 行",
        "{value} cells" => "{value} 个单元格",
        "Max scrollback cells" => "最大回滚缓冲单元格数",
        "Maximum scrollback lines kept per terminal. Bounds 100–1,000,000; step 1,000. Applied after Save." => "每个终端保留的最大回滚缓冲行数。范围 100–1,000,000；步长 1,000。保存后生效。",
        "Memory cap for scrollback per terminal. Bounds 100,000–100,000,000; step 100,000. Applied after Save." => "每个终端回滚缓冲的内存上限。范围 100,000–100,000,000；步长 100,000。保存后生效。",
        "Restore built-in scrollback and terminal interaction defaults; choose Save to persist them." => "恢复内置的回滚缓冲与终端交互默认值；选择“保存”以持久化。",
        "Toggle on the General tab. Debug logs are written under the config folder's logs directory." => "可在“通用”标签页切换。调试日志写入配置文件夹下的 logs 目录。",
        "Read-only in this build; edit the ui.language preference in config.toml." => "此版本为只读；请在 config.toml 中编辑 ui.language 偏好。",
        "Scrollback values are Host drafts until Save; Reset defaults reloads the built-in values and also resets the Terminal tab's interaction options." => "回滚缓冲值在保存前只是 Host 草稿；重置默认值会重新载入内置值，并同时重置“终端”标签页的交互选项。",
        "Debug log folder" => "调试日志文件夹",
        "Absolute path projected by the Host; read-only." => "由 Host 投影的绝对路径；只读。",
        "Not reported" => "未报告",
        "Read-only" => "只读",
        // ------------------------------------------------------------------
        // Simplified user-facing copy (Settings cleanup). The older arms above
        // stay for status strings and compatibility; these cover the controls
        // that are rendered today.
        // ------------------------------------------------------------------
        // General.
        "Show Quick Connect on new pages" => "新页面显示快捷连接",
        "Debug logging" => "调试日志",
        "Write debug logs to the logs folder in the config directory." => {
            "将调试日志写入配置目录下的 logs 文件夹。"
        }
        "Applies immediately." => "更改后立即生效。",
        // Appearance.
        "Font size" => "字体大小",
        "System" => "跟随系统",
        "Light" => "浅色",
        "Dark" => "深色",
        "Follow system" => "跟随系统",
        "Teal" => "青色",
        "Purple" => "紫色",
        "Green" => "绿色",
        "Orange" => "橙色",
        "Magenta" => "品红",
        "Custom" => "自定义",
        "Turns off non-essential interface animations." => "关闭非必要的界面动画。",
        "Preview and edit terminal colour schemes." => "预览并编辑终端配色方案。",
        "No preview available." => "暂无预览。",
        "6–72 px. Applied to open terminals when you save." => {
            "6–72 像素，保存后应用于已打开的终端。"
        }
        "Search presets or browse for a .ttf or .otf file." => {
            "可搜索预设字体，或选择 .ttf / .otf 文件。"
        }
        "Optional fallback for missing glyphs." => "可选，用于补齐缺失字形。",
        "Enter a whole number from 6 to 72." => "请输入 6–72 之间的整数。",
        "Enter a whole number from 100 to 1,000,000." => "请输入 100–1,000,000 之间的整数。",
        "Enter a whole number from 100,000 to 100,000,000." => {
            "请输入 100,000–100,000,000 之间的整数。"
        }
        "File browsing is unavailable on this system. Choose from the font presets instead." => {
            "当前系统不支持浏览字体文件，请从预设字体中选择。"
        }
        "Choose a .ttf or .otf font file." => "请选择 .ttf 或 .otf 字体文件。",
        // Terminal.
        "Middle click" => "鼠标中键",
        "Right click" => "鼠标右键",
        "Paste" => "粘贴",
        "Do nothing" => "无操作",
        "Context menu" => "上下文菜单",
        "Ask" => "询问",
        "Block" => "阻止",
        "Multi-line paste" => "多行粘贴",
        "How pasted text with line breaks is handled." => "包含换行的粘贴内容的处理方式。",
        "Wide lines" => "超宽行",
        "Truncate" => "截断",
        "Wrap" => "自动换行",
        "Maximum scrollback lines" => "最大回滚行数",
        "Maximum scrollback cells" => "最大单元格数",
        "Restore default terminal interactions and scrollback limits." => {
            "恢复终端交互与回滚缓冲的默认值。"
        }
        "Reset defaults" => "恢复默认值",
        // SFTP.
        "When hidden, downloads are saved to the default download directory." => {
            "隐藏后，下载文件保存到默认下载目录。"
        }
        "Leave empty to use the system Downloads folder." => "留空则使用系统“下载”文件夹。",
        "Replace" => "替换",
        "Skip" => "跳过",
        "Stop" => "停止",
        "External editor" => "外部编辑器",
        "No external editors detected." => "未检测到可用的编辑器。",
        // Security.
        "Locked for this session. Verify your master password to unlock." => {
            "已锁定。请验证主密码后解锁。"
        }
        "Set and unlocked for this session." => "已设置，当前会话已解锁。",
        "Removing stops protecting saved data. Resetting deletes protected data. Neither can be undone." => {
            "移除会停止保护已保存的数据；重置会删除受保护的数据，且无法撤销。"
        }
        // MCP.
        "Starts the local MCP endpoint for AI clients." => "启动本地 MCP 端点，供 AI 客户端连接。",
        "Keep MCP running in the background after all windows close. Reopen or quit from the tray." => {
            "关闭全部窗口后，在后台保持 MCP 运行；可从托盘重新打开或退出。"
        }
        "Listen address" => "监听地址",
        "LAN mode is safer with an API key." => "局域网模式建议设置 API 密钥。",
        "Local" => "本地",
        "LAN" => "局域网",
        "Port" => "端口",
        "1–65535. Press Enter or Apply to save." => "1–65535，按 Enter 或点击“应用”保存。",
        "The key is hidden. Press Enter or Save key to submit." => {
            "密钥不会明文显示。按 Enter 或“保存密钥”提交。"
        }
        "Optional; recommended for LAN. Editing or generating replaces the key immediately." => {
            "可选；局域网模式建议设置。编辑或生成会立即替换密钥。"
        }
        "Optional; recommended for LAN. Enable MCP to generate or copy the key." => {
            "可选；局域网模式建议设置。启用 MCP 后可生成或复制密钥。"
        }
        "Let AI view user-created connections." => "允许 AI 查看用户创建的连接。",
        "Let AI use user-created connections. Requires View." => {
            "允许 AI 操作用户创建的连接；需要同时开启查看。"
        }
        "Skip the control approval prompt. Only applies while MCP is enabled." => {
            "跳过控制授权确认。仅在启用 MCP 时生效。"
        }
        "Listening status." => "监听器状态。",
        "MCP configuration" => "MCP 配置",
        "Connect with Streamable HTTP (/mcp) or SSE (/sse)." => {
            "通过 Streamable HTTP（/mcp）或 SSE（/sse）连接。"
        }
        "No configuration available." => "暂无配置。",
        "Changes take effect immediately; Save is not required." => "更改立即生效，无需保存。",
        // Advanced.
        "Toggle on the General tab." => "可在“通用”中切换。",
        // Shared dropdown chrome.
        "Options" => "选项",
        _ => i18n::t(en),
    }
}

// ---------------------------------------------------------------------------
// Tabs
// ---------------------------------------------------------------------------

/// Left-navigation sections of the Settings dialog, in display order (the
/// historical Slint order: General, Appearance, Terminal, Security, MCP,
/// Advanced, SFTP). Plugin management lives in its own Tools window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    General,
    Appearance,
    Terminal,
    Security,
    Mcp,
    Advanced,
    Sftp,
}

impl SettingsTab {
    /// Every tab, in display order (also the keyboard Up/Down cycle order).
    pub const ALL: [SettingsTab; 7] = [
        SettingsTab::General,
        SettingsTab::Appearance,
        SettingsTab::Terminal,
        SettingsTab::Security,
        SettingsTab::Mcp,
        SettingsTab::Advanced,
        SettingsTab::Sftp,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            SettingsTab::General => "General",
            SettingsTab::Appearance => "Appearance",
            SettingsTab::Terminal => "Terminal",
            SettingsTab::Security => "Security",
            SettingsTab::Mcp => "MCP",
            SettingsTab::Advanced => "Advanced",
            SettingsTab::Sftp => "SFTP",
        }
    }

    /// Embedded SVG icon name (see `view::icons` / `assets::ICONS`).
    pub const fn icon(self) -> &'static str {
        match self {
            SettingsTab::General => "settings",
            SettingsTab::Appearance => "eye",
            SettingsTab::Terminal => "terminal",
            SettingsTab::Security => "shield",
            SettingsTab::Mcp => "link",
            SettingsTab::Advanced => "code",
            SettingsTab::Sftp => "folder",
        }
    }

    /// One-line subtitle under the section heading.
    pub const fn description(self) -> &'static str {
        match self {
            SettingsTab::General => "Confirmation prompts, diagnostics and language.",
            SettingsTab::Appearance => "App theme, accent colour and terminal typography.",
            SettingsTab::Terminal => "Selection, mouse, paste and scrollback behaviour.",
            SettingsTab::Security => "Master password actions and stored security items.",
            SettingsTab::Mcp => {
                "Local MCP endpoint and AI permissions. Changes persist immediately."
            }
            SettingsTab::Advanced => "Debug logging and runtime paths.",
            SettingsTab::Sftp => "Defaults applied to new SFTP tabs.",
        }
    }

    /// Next tab, wrapping at the end.
    pub const fn next(self) -> Self {
        match self {
            SettingsTab::General => SettingsTab::Appearance,
            SettingsTab::Appearance => SettingsTab::Terminal,
            SettingsTab::Terminal => SettingsTab::Security,
            SettingsTab::Security => SettingsTab::Mcp,
            SettingsTab::Mcp => SettingsTab::Advanced,
            SettingsTab::Advanced => SettingsTab::Sftp,
            SettingsTab::Sftp => SettingsTab::General,
        }
    }

    /// Previous tab, wrapping at the start.
    pub const fn previous(self) -> Self {
        match self {
            SettingsTab::General => SettingsTab::Sftp,
            SettingsTab::Appearance => SettingsTab::General,
            SettingsTab::Terminal => SettingsTab::Appearance,
            SettingsTab::Security => SettingsTab::Terminal,
            SettingsTab::Mcp => SettingsTab::Security,
            SettingsTab::Advanced => SettingsTab::Mcp,
            SettingsTab::Sftp => SettingsTab::Advanced,
        }
    }
}

// ---------------------------------------------------------------------------
// Host-projected view model
// ---------------------------------------------------------------------------

/// Outcome of a `save_settings_all` request as reported by the Host
/// projection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveOutcome {
    /// The Host has not (yet) reported a settled result.
    Pending,
    /// Every section was validated and persisted.
    Saved,
    /// A section rejected its draft; the payload is the tab to focus, when the
    /// failing section can be identified from the projection.
    Failed(Option<SettingsTab>),
}

/// Host-projected settings values (Phase 4 v1 + Phase 5 MCP/Advanced). Filled
/// from the real Host fields of `ShellProjection`; nothing here is invented by
/// the Shell.
#[derive(Clone, PartialEq, Eq)]
pub struct SettingsView {
    pub loaded: bool,

    // General.
    pub confirm_close_session: bool,
    pub confirm_quit_app: bool,
    /// Host `new_page_quick_connect` (`[ui] new_page_quick_connect`, default
    /// true): new pages show Quick Connect over their local shell when on.
    pub new_page_quick_connect: bool,
    pub debug_logging_enabled: bool,
    /// Absolute debug-log directory projected by the Host
    /// (`settings_debug_log_dir_text`), shown read-only on the Advanced tab.
    pub debug_log_dir_text: String,
    pub language_text: String,

    // Appearance (App theme + terminal typography).
    pub appearance_mode_index: i32,
    pub accent_index: i32,
    pub accent_light_swatches: Vec<[u8; 3]>,
    pub accent_dark_swatches: Vec<[u8; 3]>,
    pub font_family_text: String,
    pub font_options: Vec<String>,
    pub font_index: i32,
    pub font_size_text: String,
    pub backup_font_text: String,
    pub appearance_status_text: String,
    /// Host-rendered terminal preview for the Appearance page
    /// (`settings_appearance_preview`; RGBA8, converted to BGRA only on paint).
    pub preview: Option<ThemePreviewFrame>,
    /// Surface RGB behind the Appearance preview (`settings_appearance_preview_background`).
    pub preview_background: [u8; 3],
    /// Persisted `[ui] reduce_motion` preference (`settings_reduce_motion`),
    /// applied to `gpui::App::set_reduce_motion` by the Shell.
    pub reduce_motion: bool,

    // Terminal interaction + scrollback.
    pub middle_click_index: i32,
    pub right_click_index: i32,
    pub multi_line_paste_index: i32,
    pub auto_copy: bool,
    pub wide_line_mode_index: i32,
    pub scrollback_lines_text: String,
    pub scrollback_max_cells_text: String,

    // SFTP defaults.
    pub sftp_show_hidden: bool,
    pub sftp_show_local_directory: bool,
    pub sftp_download_directory_text: String,
    pub sftp_conflict_index: i32,
    pub sftp_editor_options: Vec<String>,
    pub sftp_editor_index: i32,
    pub sftp_editor_custom_visible: bool,
    pub sftp_editor_path_text: String,
    pub sftp_status_kind_text: String,
    pub sftp_status_text: String,

    // Security (master-password status; real Set/Change/Remove/Reset actions
    // via `open_master_password_dialog`; manager counts remain read-only).
    pub master_password_set: bool,
    pub master_password_locked: bool,
    pub master_password_status_text: String,
    pub known_hosts_count: i32,
    pub private_keys_count: i32,
    pub proxies_count: i32,

    // MCP (every MCP control persists immediately; the projected API key is
    // only ever rendered masked / never copied into the edit buffer).
    /// Windows 常驻托盘（`settings_resident_in_tray`）：关闭最后一个窗口后
    /// Host（含已启用的 MCP）继续驻留托盘；与 `mcp_enabled` 独立。
    pub resident_in_tray: bool,
    pub mcp_enabled: bool,
    pub mcp_port_text: String,
    pub mcp_listen_lan: bool,
    pub mcp_api_key_text: String,
    pub mcp_view_user_connections: bool,
    pub mcp_control_user_connections: bool,
    pub mcp_auto_approve_control: bool,
    /// Host `settings_mcp_control_grant_minutes_text` (minutes, default 60):
    /// lifetime of a session-level control authorization, 1–1440 minutes.
    pub mcp_control_grant_minutes_text: String,
    /// Host `settings_mcp_consent_timeout_secs_text` (seconds, default 60):
    /// how long an approval prompt waits before the timeout action, 1–3600 s.
    pub mcp_consent_timeout_secs_text: String,
    /// Host `settings_mcp_consent_timeout_allow`: `false` denies on timeout,
    /// `true` allows on timeout.
    pub mcp_consent_timeout_allow: bool,
    /// Stable Host status kind id (`disabled` / `starting` / `ready` /
    /// `failed` / `controlling` / `awaiting-consent`), not a sentence.
    pub mcp_status_text: String,
    /// Host status detail (listening `host:port` or failure message).
    pub mcp_boundaries_text: String,
    /// Read-only JSON snippet for MCP hosts.
    pub mcp_host_config_text: String,
}

impl Default for SettingsView {
    fn default() -> Self {
        Self {
            loaded: false,
            confirm_close_session: false,
            confirm_quit_app: false,
            new_page_quick_connect: true,
            debug_logging_enabled: false,
            debug_log_dir_text: String::new(),
            language_text: String::new(),
            appearance_mode_index: 0,
            accent_index: 0,
            accent_light_swatches: Vec::new(),
            accent_dark_swatches: Vec::new(),
            font_family_text: String::new(),
            font_options: Vec::new(),
            font_index: 0,
            font_size_text: String::new(),
            backup_font_text: String::new(),
            appearance_status_text: String::new(),
            preview: None,
            preview_background: [0, 0, 0],
            reduce_motion: false,
            middle_click_index: 0,
            right_click_index: 0,
            multi_line_paste_index: 0,
            auto_copy: false,
            wide_line_mode_index: 0,
            scrollback_lines_text: String::new(),
            scrollback_max_cells_text: String::new(),
            sftp_show_hidden: false,
            sftp_show_local_directory: false,
            sftp_download_directory_text: String::new(),
            sftp_conflict_index: 0,
            sftp_editor_options: Vec::new(),
            sftp_editor_index: 0,
            sftp_editor_custom_visible: false,
            sftp_editor_path_text: String::new(),
            sftp_status_kind_text: String::new(),
            sftp_status_text: String::new(),
            master_password_set: false,
            master_password_locked: false,
            master_password_status_text: String::new(),
            known_hosts_count: 0,
            private_keys_count: 0,
            proxies_count: 0,
            resident_in_tray: false,
            mcp_enabled: false,
            mcp_port_text: String::new(),
            mcp_listen_lan: false,
            mcp_api_key_text: String::new(),
            mcp_view_user_connections: false,
            mcp_control_user_connections: false,
            mcp_auto_approve_control: false,
            mcp_control_grant_minutes_text: String::new(),
            mcp_consent_timeout_secs_text: String::new(),
            mcp_consent_timeout_allow: false,
            mcp_status_text: String::new(),
            mcp_boundaries_text: String::new(),
            mcp_host_config_text: String::new(),
        }
    }
}

impl std::fmt::Debug for SettingsView {
    /// Manual `Debug` so the projected MCP API key can never leak into a log
    /// line or a panic message.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SettingsView")
            .field("loaded", &self.loaded)
            .field("confirm_close_session", &self.confirm_close_session)
            .field("confirm_quit_app", &self.confirm_quit_app)
            .field("new_page_quick_connect", &self.new_page_quick_connect)
            .field("debug_logging_enabled", &self.debug_logging_enabled)
            .field("debug_log_dir_text", &self.debug_log_dir_text)
            .field("language_text", &self.language_text)
            .field("appearance_mode_index", &self.appearance_mode_index)
            .field("accent_index", &self.accent_index)
            .field("accent_light_swatches", &self.accent_light_swatches)
            .field("accent_dark_swatches", &self.accent_dark_swatches)
            .field("font_family_text", &self.font_family_text)
            .field("font_options", &self.font_options)
            .field("font_index", &self.font_index)
            .field("font_size_text", &self.font_size_text)
            .field("backup_font_text", &self.backup_font_text)
            .field("appearance_status_text", &self.appearance_status_text)
            .field(
                "preview",
                &self.preview.as_ref().map(|frame| {
                    (
                        frame.width,
                        frame.height,
                        frame.cell_width,
                        frame.cell_height,
                    )
                }),
            )
            .field("preview_background", &self.preview_background)
            .field("reduce_motion", &self.reduce_motion)
            .field("middle_click_index", &self.middle_click_index)
            .field("right_click_index", &self.right_click_index)
            .field("multi_line_paste_index", &self.multi_line_paste_index)
            .field("auto_copy", &self.auto_copy)
            .field("wide_line_mode_index", &self.wide_line_mode_index)
            .field("scrollback_lines_text", &self.scrollback_lines_text)
            .field("scrollback_max_cells_text", &self.scrollback_max_cells_text)
            .field("sftp_show_hidden", &self.sftp_show_hidden)
            .field("sftp_show_local_directory", &self.sftp_show_local_directory)
            .field(
                "sftp_download_directory_text",
                &self.sftp_download_directory_text,
            )
            .field("sftp_conflict_index", &self.sftp_conflict_index)
            .field("sftp_editor_options", &self.sftp_editor_options)
            .field("sftp_editor_index", &self.sftp_editor_index)
            .field(
                "sftp_editor_custom_visible",
                &self.sftp_editor_custom_visible,
            )
            .field("sftp_editor_path_text", &self.sftp_editor_path_text)
            .field("sftp_status_kind_text", &self.sftp_status_kind_text)
            .field("sftp_status_text", &self.sftp_status_text)
            .field("master_password_set", &self.master_password_set)
            .field("master_password_locked", &self.master_password_locked)
            .field(
                "master_password_status_text",
                &self.master_password_status_text,
            )
            .field("known_hosts_count", &self.known_hosts_count)
            .field("private_keys_count", &self.private_keys_count)
            .field("proxies_count", &self.proxies_count)
            .field("mcp_enabled", &self.mcp_enabled)
            .field("mcp_port_text", &self.mcp_port_text)
            .field("mcp_listen_lan", &self.mcp_listen_lan)
            .field(
                "mcp_api_key_text",
                &RedactedSecret(self.mcp_api_key_text.chars().count()),
            )
            .field("mcp_view_user_connections", &self.mcp_view_user_connections)
            .field(
                "mcp_control_user_connections",
                &self.mcp_control_user_connections,
            )
            .field("mcp_auto_approve_control", &self.mcp_auto_approve_control)
            .field(
                "mcp_control_grant_minutes_text",
                &self.mcp_control_grant_minutes_text,
            )
            .field(
                "mcp_consent_timeout_secs_text",
                &self.mcp_consent_timeout_secs_text,
            )
            .field("mcp_consent_timeout_allow", &self.mcp_consent_timeout_allow)
            .field("mcp_status_text", &self.mcp_status_text)
            .field("mcp_boundaries_text", &self.mcp_boundaries_text)
            .field("mcp_host_config_text", &self.mcp_host_config_text)
            .finish()
    }
}

/// `Debug` helper that prints only the length of a secret, never its text.
struct RedactedSecret(usize);

impl std::fmt::Debug for RedactedSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[redacted; {} chars]", self.0)
    }
}

impl SettingsView {
    /// Map the real Host projection fields into the dialog's view model.
    pub fn from_projection(projection: &ShellProjection) -> Self {
        Self {
            loaded: true,
            confirm_close_session: projection.settings_confirm_close_session,
            confirm_quit_app: projection.settings_confirm_quit_app,
            new_page_quick_connect: projection.new_page_quick_connect,
            debug_logging_enabled: projection.settings_debug_logging_enabled,
            debug_log_dir_text: projection.settings_debug_log_dir_text.clone(),
            language_text: projection.settings_language_text.clone(),
            appearance_mode_index: projection.settings_appearance_mode_index,
            accent_index: projection.settings_appearance_accent_index,
            accent_light_swatches: projection.settings_appearance_accent_light_swatches.clone(),
            accent_dark_swatches: projection.settings_appearance_accent_dark_swatches.clone(),
            font_family_text: projection.settings_appearance_font_family_text.clone(),
            font_options: projection.settings_appearance_font_options.clone(),
            font_index: projection.settings_appearance_font_index,
            font_size_text: projection.settings_appearance_font_size_text.clone(),
            backup_font_text: projection.settings_appearance_backup_font_text.clone(),
            appearance_status_text: projection.settings_appearance_status_text.clone(),
            preview: projection.settings_appearance_preview.clone(),
            preview_background: projection.settings_appearance_preview_background,
            reduce_motion: projection.settings_reduce_motion,
            middle_click_index: projection.settings_terminal_middle_click_index,
            right_click_index: projection.settings_terminal_right_click_index,
            multi_line_paste_index: projection.settings_terminal_multi_line_paste_index,
            auto_copy: projection.settings_terminal_auto_copy,
            wide_line_mode_index: projection.settings_terminal_wide_line_mode_index,
            scrollback_lines_text: projection.settings_scrollback_lines_text.clone(),
            scrollback_max_cells_text: projection.settings_scrollback_max_cells_text.clone(),
            sftp_show_hidden: projection.settings_sftp_show_hidden,
            sftp_show_local_directory: projection.settings_sftp_show_local_directory,
            sftp_download_directory_text: projection.settings_sftp_download_directory_text.clone(),
            sftp_conflict_index: projection.settings_sftp_conflict_index,
            sftp_editor_options: projection.settings_sftp_editor_options.clone(),
            sftp_editor_index: projection.settings_sftp_editor_index,
            sftp_editor_custom_visible: projection.settings_sftp_editor_custom_visible,
            sftp_editor_path_text: projection.settings_sftp_editor_path_text.clone(),
            sftp_status_kind_text: projection.settings_sftp_status_kind_text.clone(),
            sftp_status_text: projection.settings_sftp_status_text.clone(),
            master_password_set: projection.settings_master_password_set,
            master_password_locked: projection.settings_master_password_locked,
            master_password_status_text: projection.settings_master_password_status_text.clone(),
            known_hosts_count: projection.settings_security_known_hosts_count,
            private_keys_count: projection.settings_security_private_keys_count,
            proxies_count: projection.settings_security_proxies_count,
            resident_in_tray: projection.settings_resident_in_tray,
            mcp_enabled: projection.settings_mcp_enabled,
            mcp_port_text: projection.settings_mcp_port_text.clone(),
            mcp_listen_lan: projection.settings_mcp_listen_lan,
            mcp_api_key_text: projection.settings_mcp_api_key_text.clone(),
            mcp_view_user_connections: projection.settings_mcp_view_user_connections,
            mcp_control_user_connections: projection.settings_mcp_control_user_connections,
            mcp_auto_approve_control: projection.settings_mcp_auto_approve_control,
            mcp_control_grant_minutes_text: projection
                .settings_mcp_control_grant_minutes_text
                .clone(),
            mcp_consent_timeout_secs_text: projection
                .settings_mcp_consent_timeout_secs_text
                .clone(),
            mcp_consent_timeout_allow: projection.settings_mcp_consent_timeout_allow,
            mcp_status_text: projection.settings_mcp_status_text.clone(),
            mcp_boundaries_text: projection.settings_mcp_boundaries_text.clone(),
            mcp_host_config_text: projection.settings_mcp_host_config_text.clone(),
        }
    }

    /// Accent swatches for the resolved app theme (light or dark palette).
    pub fn accent_swatches(&self, dark: bool) -> &[[u8; 3]] {
        if dark {
            &self.accent_dark_swatches
        } else {
            &self.accent_light_swatches
        }
    }

    /// Font size as a valid logical-pixel value. `None` when the Host draft is
    /// empty, non-numeric or outside the accepted range; the text input then
    /// shows an inline error and never overwrites the Host draft.
    pub fn font_size(&self) -> Option<i32> {
        let value = self.font_size_text.trim().parse::<i32>().ok()?;
        (FONT_SIZE_MIN..=FONT_SIZE_MAX)
            .contains(&value)
            .then_some(value)
    }

    /// Scrollback line limit as a valid Host value, or `None` when the draft is
    /// empty, non-numeric or outside the accepted range (the text input then
    /// shows an inline error and the raw draft stays local).
    pub fn scrollback_lines(&self) -> Option<usize> {
        parse_scrollback(
            &self.scrollback_lines_text,
            SCROLLBACK_LINES_MIN,
            SCROLLBACK_LINES_MAX,
        )
    }

    /// Scrollback memory cap as a valid Host value (same contract as
    /// [`Self::scrollback_lines`]).
    pub fn scrollback_max_cells(&self) -> Option<usize> {
        parse_scrollback(
            &self.scrollback_max_cells_text,
            SCROLLBACK_MAX_CELLS_MIN,
            SCROLLBACK_MAX_CELLS_MAX,
        )
    }

    /// Whether the projected Appearance status is a validation rejection
    /// (anything that is neither empty, the hint line, nor the saved line).
    pub fn appearance_status_is_error(&self) -> bool {
        let text = self.appearance_status_text.trim();
        !text.is_empty()
            && text != APPEARANCE_STATUS_SAVED
            && !text.starts_with(APPEARANCE_STATUS_HINT_PREFIX)
    }

    /// Whether the projected SFTP status is a validation rejection.
    pub fn sftp_status_is_error(&self) -> bool {
        matches!(
            self.sftp_status_kind_text.trim(),
            SFTP_STATUS_CUSTOM_EDITOR_PATH_REQUIRED | SFTP_STATUS_DOWNLOAD_DIRECTORY_INVALID
        )
    }

    /// Classify the Host projection for an in-flight `save_settings_all`.
    ///
    /// `save_settings_all` validates Appearance, then Terminal, then SFTP. A
    /// rejection leaves the failing section's status set and the dialog open;
    /// only a complete save sets both the Appearance saved line and the SFTP
    /// `saved` kind. A Terminal rejection has no projected status field, so it
    /// surfaces as `Pending` and is handled by the dialog's timeout (the
    /// dialog stays open); the UI only emits scrollback values inside the
    /// Host-accepted ranges, so that path is not reachable through this dialog.
    pub fn save_outcome(&self) -> SaveOutcome {
        if !self.loaded {
            return SaveOutcome::Pending;
        }
        if self.sftp_status_is_error() {
            return SaveOutcome::Failed(Some(SettingsTab::Sftp));
        }
        if self.appearance_status_is_error() {
            return SaveOutcome::Failed(Some(SettingsTab::Appearance));
        }
        if self.sftp_status_kind_text.trim() == SFTP_STATUS_SAVED
            && self.appearance_status_text.trim() == APPEARANCE_STATUS_SAVED
        {
            return SaveOutcome::Saved;
        }
        SaveOutcome::Pending
    }
}

// ---------------------------------------------------------------------------
// Host edit intents (pure mapping, unit-tested)
// ---------------------------------------------------------------------------

/// Real master-password actions offered on the Security tab. Each button opens
/// the corresponding Host-projected sub-dialog through
/// `open_master_password_dialog([kind])`; the dialog itself (masked fields,
/// local validation, submit / cancel / pending guard) lives in
/// `auth_dialogs.rs` and paints above Settings. Settings never writes a master
/// password or fakes its state.
///
/// Which actions are offered mirrors `SecurityState::open_dialog`: `Set` only
/// when no master password is set; `Change` / `Remove` / `Reset` only when one
/// is set. A locked session does not hide them: the Host's dialog requires the
/// Current password, which is the real gate (see
/// [`master_password_actions`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MasterPasswordAction {
    Set,
    Change,
    Remove,
    Reset,
}

impl MasterPasswordAction {
    /// Exact Host kind id sent as the argument of `open_master_password_dialog`.
    pub const fn kind_id(self) -> &'static str {
        match self {
            Self::Set => "set",
            Self::Change => "change",
            Self::Remove => "remove",
            Self::Reset => "reset",
        }
    }

    /// Visible button label (localized through `settings_tr`).
    pub const fn label(self) -> &'static str {
        match self {
            Self::Set => "Set master password…",
            Self::Change => "Change master password…",
            Self::Remove => "Remove master password…",
            Self::Reset => "Reset master password…",
        }
    }

    /// Accessible label (localized through `settings_tr`).
    pub const fn aria_label(self) -> &'static str {
        match self {
            Self::Set => "Set master password",
            Self::Change => "Change master password",
            Self::Remove => "Remove master password",
            Self::Reset => "Reset master password (deletes protected data)",
        }
    }

    /// `true` for the destructive flows (red button; the dialog itself never
    /// confirms them on Enter).
    pub const fn is_destructive(self) -> bool {
        matches!(self, Self::Remove | Self::Reset)
    }

    /// Stable element id for the Security-tab button.
    pub const fn button_id(self) -> &'static str {
        match self {
            Self::Set => "settings-master-set",
            Self::Change => "settings-master-change",
            Self::Remove => "settings-master-remove",
            Self::Reset => "settings-master-reset",
        }
    }
}

/// Which master-password actions the Security tab offers for the projected
/// status. Mirrors `SecurityState::open_dialog` in `runtime/security.rs`: `Set`
/// is only allowed when no master password is set; `Change` / `Remove` /
/// `Reset` only when one is set. `master_password_locked` deliberately does
/// not hide the actions — the Host requires/verifies the Current password in
/// the dialog, so a locked session still has to prove it before changing or
/// removing anything. Counts / list rows are read-only and unaffected.
pub fn master_password_actions(view: &SettingsView) -> Vec<MasterPasswordAction> {
    if view.master_password_set {
        vec![
            MasterPasswordAction::Change,
            MasterPasswordAction::Remove,
            MasterPasswordAction::Reset,
        ]
    } else {
        vec![MasterPasswordAction::Set]
    }
}

/// Every value-changing control of the dialog, independent of rendering.
/// [`SettingsEdit::to_action`] is the single place that names Host methods
/// and argument types; names/kinds mirror
/// `yshell-app/src/host/runtime_dispatch.rs` and `dialog_dispatch.rs`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsEdit {
    ConfirmCloseSession(bool),
    ConfirmQuitApp(bool),
    /// `set_new_page_quick_connect([bool])`: immediate Host persist of
    /// `[ui] new_page_quick_connect`; not part of the Save draft.
    NewPageQuickConnect(bool),
    DebugLogging(bool),
    /// `set_ui_language([value])`: immediate Host persist of the interface
    /// language preference (`system` / `zh-CN` / `en-US`); not part of Save.
    /// `index` is the selected option index from [`language::LANGUAGE_OPTIONS`].
    SetLanguage(i32),
    AppearanceMode(i32),
    AppearanceAccent(i32),
    /// `set_reduce_motion([bool])`: immediate Host persist of `[ui]
    /// reduce_motion`; not part of the Save draft.
    ReduceMotion(bool),
    /// `update_settings_appearance_font_family([family])` with one of the
    /// Host-projected `font_options` labels selected in Settings → Appearance,
    /// or the absolute `.ttf` / `.otf` path picked through the native Browse
    /// button (the Host persists a file path as the primary custom font).
    FontFamily(String),
    /// `update_settings_appearance_backup_font([value])`: the optional single
    /// fallback font file path picked through Browse (`""` clears it). The
    /// Host validates the file exists on Save and applies it to open terminals.
    BackupFont(String),
    /// `open_theme_manager`: opens the Host Theme Manager from the Appearance
    /// page's `管理终端样式…` entry. Purely opens the manager (the Host keeps
    /// the Settings dialog open underneath); Settings changes no value and
    /// buffers no theme state.
    ManageTerminalStyles,
    /// Open the native Keyboard Shortcuts tool window (Shell-local action).
    OpenShortcuts,
    FontSize(String),
    TerminalAutoCopy(bool),
    TerminalMiddleClick(i32),
    TerminalRightClick(i32),
    TerminalMultiLinePaste(i32),
    TerminalWideLineMode(i32),
    TerminalResetDefaults,
    SftpShowHidden(bool),
    /// `update_settings_sftp_show_local_directory([bool])`: show the local
    /// directory pane in the SFTP workspace.
    SftpShowLocalDirectory(bool),
    /// `update_settings_sftp_download_directory([path])`: default download
    /// directory while the local pane is hidden (`""` = system Downloads).
    SftpDownloadDirectory(String),
    SftpConflictAction(i32),
    SftpExternalEditor(i32),
    /// `set_resident_in_tray([bool])`: immediate Host persist of `[ui]
    /// resident_in_tray`; not part of the Save draft. Independent of MCP.
    ResidentInTray(bool),
    McpEnabled(bool),
    McpListenLan(bool),
    McpViewUserConnections(bool),
    McpControlUserConnections(bool),
    McpAutoApproveControl(bool),
    /// `update_mcp_control_grant_minutes([text])` with the locally validated
    /// canonical decimal minutes text (1–1440). Immediate Host persist.
    McpControlGrantMinutes(String),
    /// `update_mcp_consent_timeout_secs([text])` with the locally validated
    /// canonical decimal seconds text (1–3600). Immediate Host persist.
    McpConsentTimeoutSecs(String),
    /// `set_mcp_consent_timeout_allow([bool])`: `false` denies on timeout,
    /// `true` allows on timeout. Immediate Host persist.
    McpConsentTimeoutAllow(bool),
    McpGenerateApiKey,
    /// `update_mcp_port([port])` with the locally validated canonical decimal
    /// text (1–65535).
    McpSetPort(String),
    /// `update_mcp_api_key([key])` with the trimmed, non-empty new key. The
    /// `McpSecret` wrapper keeps the key out of `Debug` output.
    McpSetApiKey(McpSecret),
    /// `update_mcp_api_key([""])`: the Host trims and empty clears the key.
    McpClearApiKey,
    /// `open_master_password_dialog([kind])`: opens the Host-projected master
    /// password sub-dialog (`set` / `change` / `remove` / `reset`). The actual
    /// masked fields and submit live in `auth_dialogs.rs`; no state is changed
    /// optimistically here.
    OpenMasterPasswordDialog(MasterPasswordAction),
    ScrollbackLines(String),
    ScrollbackMaxCells(String),
    SaveAll,
    CloseSettings,
}

impl SettingsEdit {
    /// Host `ui_call` method + typed JSON argument for this edit.
    ///
    /// * bool switches/updates send `HostArg::Bool` (Host `arg_bool`),
    /// * dropdown selectors send `HostArg::Int` (Host `arg_i32`),
    /// * numeric text fields (font size and scrollback limits) send decimal
    ///   text as
    ///   `HostArg::Str` (Host `update_settings_appearance_font_size(&str)`,
    ///   `update_settings_scrollback_lines(&str)`,
    ///   `update_settings_scrollback_max_cells(&str)`),
    /// * MCP switches send `HostArg::Bool` (Host `arg_bool`);
    ///   `generate_mcp_api_key` takes no arguments, `update_mcp_port`,
    ///   `update_mcp_api_key`, `update_mcp_control_grant_minutes` and
    ///   `update_mcp_consent_timeout_secs` take one `HostArg::Str` (the port
    ///   text, new key, canonical minutes or canonical seconds; `""` clears
    ///   the key), and `set_mcp_consent_timeout_allow` takes one
    ///   `HostArg::Bool` (deny on timeout vs allow on timeout),
    /// * Save / Close send no arguments.
    pub fn to_action(&self) -> ShellAction {
        use HostArg::{Bool, Int, Str};
        let (method, args): (&'static str, Vec<HostArg>) = match self {
            SettingsEdit::OpenShortcuts => return ShellAction::OpenShortcuts,
            SettingsEdit::ConfirmCloseSession(value) => {
                ("set_confirm_close_session", vec![Bool(*value)])
            }
            SettingsEdit::ConfirmQuitApp(value) => ("set_confirm_quit_app", vec![Bool(*value)]),
            SettingsEdit::NewPageQuickConnect(value) => {
                ("set_new_page_quick_connect", vec![Bool(*value)])
            }
            SettingsEdit::DebugLogging(value) => ("set_debug_logging", vec![Bool(*value)]),
            SettingsEdit::SetLanguage(index) => (
                "set_ui_language",
                vec![Str(language::preference_value(*index).to_owned())],
            ),
            SettingsEdit::AppearanceMode(index) => (
                "update_settings_appearance_mode",
                vec![Int(i64::from(*index))],
            ),
            SettingsEdit::AppearanceAccent(index) => (
                "update_settings_appearance_accent",
                vec![Int(i64::from(*index))],
            ),
            SettingsEdit::ReduceMotion(value) => ("set_reduce_motion", vec![Bool(*value)]),
            SettingsEdit::FontFamily(family) => (
                "update_settings_appearance_font_family",
                vec![Str(family.clone())],
            ),
            SettingsEdit::BackupFont(path) => (
                "update_settings_appearance_backup_font",
                vec![Str(path.clone())],
            ),
            SettingsEdit::ManageTerminalStyles => ("open_theme_manager", Vec::new()),
            SettingsEdit::FontSize(text) => (
                "update_settings_appearance_font_size",
                vec![Str(text.clone())],
            ),
            SettingsEdit::TerminalAutoCopy(value) => {
                ("update_settings_terminal_auto_copy", vec![Bool(*value)])
            }
            SettingsEdit::TerminalMiddleClick(index) => (
                "update_settings_terminal_middle_click",
                vec![Int(i64::from(*index))],
            ),
            SettingsEdit::TerminalRightClick(index) => (
                "update_settings_terminal_right_click",
                vec![Int(i64::from(*index))],
            ),
            SettingsEdit::TerminalMultiLinePaste(index) => (
                "update_settings_terminal_multi_line_paste",
                vec![Int(i64::from(*index))],
            ),
            SettingsEdit::TerminalWideLineMode(index) => (
                "update_settings_terminal_wide_line_mode",
                vec![Int(i64::from(*index))],
            ),
            SettingsEdit::TerminalResetDefaults => ("reset_settings_terminal_defaults", Vec::new()),
            SettingsEdit::SftpShowHidden(value) => {
                ("update_settings_sftp_show_hidden", vec![Bool(*value)])
            }
            SettingsEdit::SftpShowLocalDirectory(value) => (
                "update_settings_sftp_show_local_directory",
                vec![Bool(*value)],
            ),
            SettingsEdit::SftpDownloadDirectory(path) => (
                "update_settings_sftp_download_directory",
                vec![Str(path.clone())],
            ),
            SettingsEdit::SftpConflictAction(index) => (
                "update_settings_sftp_conflict_action",
                vec![Int(i64::from(*index))],
            ),
            SettingsEdit::SftpExternalEditor(index) => (
                "update_settings_sftp_external_editor",
                vec![Int(i64::from(*index))],
            ),
            SettingsEdit::McpEnabled(value) => ("set_mcp_enabled", vec![Bool(*value)]),
            SettingsEdit::ResidentInTray(value) => ("set_resident_in_tray", vec![Bool(*value)]),
            SettingsEdit::McpListenLan(value) => ("set_mcp_listen_lan", vec![Bool(*value)]),
            SettingsEdit::McpViewUserConnections(value) => {
                ("set_mcp_view_user_connections", vec![Bool(*value)])
            }
            SettingsEdit::McpControlUserConnections(value) => {
                ("set_mcp_control_user_connections", vec![Bool(*value)])
            }
            SettingsEdit::McpAutoApproveControl(value) => {
                ("set_mcp_auto_approve_control", vec![Bool(*value)])
            }
            SettingsEdit::McpControlGrantMinutes(text) => {
                ("update_mcp_control_grant_minutes", vec![Str(text.clone())])
            }
            SettingsEdit::McpConsentTimeoutSecs(text) => {
                ("update_mcp_consent_timeout_secs", vec![Str(text.clone())])
            }
            SettingsEdit::McpConsentTimeoutAllow(value) => {
                ("set_mcp_consent_timeout_allow", vec![Bool(*value)])
            }
            SettingsEdit::McpGenerateApiKey => ("generate_mcp_api_key", Vec::new()),
            SettingsEdit::McpSetPort(text) => ("update_mcp_port", vec![Str(text.clone())]),
            SettingsEdit::McpSetApiKey(key) => {
                ("update_mcp_api_key", vec![Str(key.as_str().to_owned())])
            }
            SettingsEdit::McpClearApiKey => ("update_mcp_api_key", vec![Str(String::new())]),
            SettingsEdit::OpenMasterPasswordDialog(action) => (
                "open_master_password_dialog",
                vec![Str(action.kind_id().to_owned())],
            ),
            SettingsEdit::ScrollbackLines(text) => {
                ("update_settings_scrollback_lines", vec![Str(text.clone())])
            }
            SettingsEdit::ScrollbackMaxCells(text) => (
                "update_settings_scrollback_max_cells",
                vec![Str(text.clone())],
            ),
            SettingsEdit::SaveAll => ("save_settings_all", Vec::new()),
            SettingsEdit::CloseSettings => ("close_settings_appearance", Vec::new()),
        };
        ShellAction::HostUiCall { method, args }
    }
}

/// Stable element id of the Appearance page's `管理终端样式…` entry.
pub const TERMINAL_STYLES_BUTTON_ID: &str = "settings-appearance-terminal-styles";

/// Whether the Appearance page's `管理终端样式…` entry is shown and usable.
///
/// The entry renders only inside `settings_appearance_page` (the
/// Appearance tab), and is disabled while `save_settings_all` is in flight —
/// the same guard that prevents a second save, so the Theme Manager cannot be
/// opened on top of an unresolved save.
#[must_use]
pub fn terminal_styles_entry_enabled(tab: SettingsTab, save_pending: bool) -> bool {
    tab == SettingsTab::Appearance && !save_pending
}

/// The Settings edit dispatched by the `管理终端样式…` entry. Mouse click and
/// the focused Enter / Space key path share it, so both emit exactly
/// `HostUiCall { method: "open_theme_manager", args: [] }`.
#[must_use]
pub fn terminal_styles_manager_edit() -> SettingsEdit {
    SettingsEdit::ManageTerminalStyles
}

// ---------------------------------------------------------------------------
// MCP free-text helpers (pure, unit-tested)
// ---------------------------------------------------------------------------

/// An MCP API key on its way to the Host. `Debug` only reports its length so
/// the secret can never appear in a log, assertion message or `State` dump.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct McpSecret(String);

impl McpSecret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    fn push_str(&mut self, value: &str) {
        self.0.push_str(value);
    }

    /// Raw mutable buffer for the shared [`text_edit`] model edits (the draft
    /// stays inside this redacted wrapper so `Debug` never reveals it).
    fn text_mut(&mut self) -> &mut String {
        &mut self.0
    }

    fn pop(&mut self) -> Option<char> {
        self.0.pop()
    }

    fn clear(&mut self) {
        self.0.clear();
    }
}

impl std::fmt::Debug for McpSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "McpSecret([redacted; {} chars])", self.0.chars().count())
    }
}

/// The editable MCP text fields, in Tab order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpField {
    Port,
    ApiKey,
    GrantMinutes,
    TimeoutSecs,
}

impl McpField {
    pub fn next(self) -> Self {
        match self {
            McpField::Port => McpField::ApiKey,
            McpField::ApiKey => McpField::GrantMinutes,
            McpField::GrantMinutes => McpField::TimeoutSecs,
            McpField::TimeoutSecs => McpField::Port,
        }
    }

    pub fn previous(self) -> Self {
        match self {
            McpField::Port => McpField::TimeoutSecs,
            McpField::ApiKey => McpField::Port,
            McpField::GrantMinutes => McpField::ApiKey,
            McpField::TimeoutSecs => McpField::GrantMinutes,
        }
    }

    /// The accessible label (`settings_tr` localizes it).
    pub fn label(self) -> &'static str {
        match self {
            McpField::Port => "MCP port",
            McpField::ApiKey => "MCP API key",
            McpField::GrantMinutes => "Approval retention",
            McpField::TimeoutSecs => "Approval timeout",
        }
    }
}

/// Local draft/pending/error state of one immediate-persist MCP numeric text
/// field (approval retention or approval timeout). The Host projection remains
/// authoritative; the inline error is kept locally until the next edit or a
/// matching Projection echo.
#[derive(Debug, Clone, Default)]
struct McpNumericDraft {
    text: String,
    caret: Caret,
    dirty: bool,
    error: Option<String>,
    /// Canonical decimal text sent to the Host, awaiting the projection.
    pending: Option<String>,
    /// Raw local draft at commit time; lets the matching echo settle even when
    /// the canonical payload dropped leading zeros ("0090" -> "90").
    pending_draft: Option<String>,
    pending_started: Option<Instant>,
    /// `status_text` observed when the commit was dispatched; an identical old
    /// error must not fail the new attempt.
    status_baseline: String,
}

/// A committed-but-not-yet-projected MCP API-key change.
#[derive(Debug, Clone, PartialEq, Eq)]
enum McpKeyPending {
    Set(McpSecret),
    Clear,
}

/// Keep ASCII digits only (letters, spaces, punctuation, control characters and
/// non-ASCII digits are all dropped). The length cap is applied by
/// [`SettingsDialogState::append_mcp_text`] so pasting into a partly filled
/// buffer keeps exactly the first five digits.
fn filter_mcp_port_input(text: &str) -> String {
    text.chars().filter(|ch| ch.is_ascii_digit()).collect()
}

/// Filter a typed/pasted API-key fragment: drop control characters (newlines,
/// tabs, NUL, ...) so the field is strictly single-line; keep printable text.
fn filter_mcp_api_key_input(text: &str) -> String {
    text.chars().filter(|ch| !ch.is_control()).collect()
}

/// Validate the local port draft and return its canonical decimal text
/// (`"00080"` -> `"80"`). Empty/invalid drafts return the inline Chinese error
/// and never reach the Host.
fn validate_mcp_port(text: &str) -> Result<String, &'static str> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(settings_tr("Enter an MCP port (1–65535)."));
    }
    if !trimmed.chars().all(|ch| ch.is_ascii_digit()) {
        return Err(settings_tr(
            "The port may contain digits only, in the range 1–65535.",
        ));
    }
    match trimmed.parse::<u32>() {
        Ok(port) if (1..=65535).contains(&port) => Ok(port.to_string()),
        _ => Err(settings_tr(
            "The port must be a number between 1 and 65535.",
        )),
    }
}

/// Validate a decimal text against an inclusive Host range and return its
/// canonical decimal form (`"0090"` -> `"90"`). Empty, non-digit and
/// out-of-range drafts return the inline localized error and never reach the
/// Host.
fn validate_mcp_bounded_u32(
    text: &str,
    min: u32,
    max: u32,
    empty_error: &'static str,
    invalid_error: &'static str,
) -> Result<String, &'static str> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(settings_tr(empty_error));
    }
    if !trimmed.chars().all(|ch| ch.is_ascii_digit()) {
        return Err(settings_tr(invalid_error));
    }
    match trimmed.parse::<u32>() {
        Ok(value) if (min..=max).contains(&value) => Ok(value.to_string()),
        _ => Err(settings_tr(invalid_error)),
    }
}

/// Validate the local session-approval retention draft (minutes, 1–1440).
fn validate_mcp_control_grant_minutes(text: &str) -> Result<String, &'static str> {
    validate_mcp_bounded_u32(
        text,
        MCP_CONTROL_GRANT_MINUTES_MIN,
        MCP_CONTROL_GRANT_MINUTES_MAX,
        "Enter approval retention in minutes (1–1440).",
        "Approval retention must be a whole number between 1 and 1440 minutes.",
    )
}

/// Validate the local approval-timeout draft (seconds, 1–3600).
fn validate_mcp_consent_timeout_secs(text: &str) -> Result<String, &'static str> {
    validate_mcp_bounded_u32(
        text,
        MCP_CONSENT_TIMEOUT_SECS_MIN,
        MCP_CONSENT_TIMEOUT_SECS_MAX,
        "Enter an approval timeout in seconds (1–3600).",
        "Approval timeout must be a whole number between 1 and 3600 seconds.",
    )
}

/// Validate the local key draft. The Host trims and stores the key; empty
/// clears it, but clearing is only reachable through the explicit `Clear key`
/// button, never by submitting an empty input by accident.
fn validate_mcp_api_key(text: &str) -> Result<String, &'static str> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(settings_tr(
            "The key must not be empty; to clear the saved key, click “Clear key”.",
        ));
    }
    Ok(trimmed.to_owned())
}

/// Masked presentation for the API-key input buffer: one bullet per typed
/// character. The raw buffer is never passed to the rendering layer.
fn mask_mcp_secret(value: &str) -> String {
    "•".repeat(value.chars().count())
}

/// Extract the detail of a worker error status (`"<method>: <detail>"`).
/// Anything else (a success sentence, another method's error) is not a match.
fn mcp_status_error_detail(status_text: &str, method: &str) -> Option<String> {
    let rest = status_text.trim().strip_prefix(method)?;
    let detail = rest.strip_prefix(':')?.trim();
    Some(detail.to_owned())
}

/// Inline failure sentence for an MCP commit in the active language; the Host
/// detail is kept verbatim after the localized prefix.
fn mcp_commit_error(label_en: &'static str, detail: &str) -> String {
    let label = settings_tr(label_en);
    let detail = detail.trim();
    let english = crate::view::i18n::is_english();
    if detail.is_empty() {
        if english {
            format!("{label}.")
        } else {
            format!("{label}。")
        }
    } else if english {
        format!("{label}: {detail}")
    } else {
        format!("{label}：{detail}")
    }
}

/// Plain key facts the Settings key router needs. Kept independent of a GPUI
/// `KeyDownEvent`/window so the focus and shortcut rules are unit-testable.
#[derive(Debug, Clone, Copy)]
struct SettingsKeyInput<'a> {
    key: &'a str,
    key_char: Option<&'a str>,
    control: bool,
    alt: bool,
    shift: bool,
    platform: bool,
    prefer_character_input: bool,
}

/// Side effect that needs the ShellView (window/clipboard/Host dispatch) after
/// [`route_settings_key`] has applied the local state transition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsKeyAction {
    /// Consumed with no further action.
    None,
    /// Close through `CloseSettings` (discard local drafts, tell the Host).
    Close,
    /// Read the clipboard and append it to the focused field.
    Paste,
    /// Copy the focused field's selection to the clipboard (Ctrl+C).
    CopySelection,
    /// Cut the focused field's selection to the clipboard (Ctrl+X).
    CutSelection,
    /// Commit the focused field (validate + send its Host call).
    CommitFocused,
    /// A numeric text field changed: validate and, when in range, send the
    /// Host draft update for `field`.
    NumberEdited(SettingsNumberField),
    /// Open the dropdown of the focused select control (option list comes
    /// from the current Host projection).
    OpenChoiceMenu,
    /// Dispatch the highlighted option of the open dropdown.
    ChooseMenuOption,
    /// Activate the focused Appearance-page `管理终端样式…` entry
    /// (`open_theme_manager` through the normal Settings dispatch).
    OpenTerminalStyles,
    /// `Enter` / `Space` while the Appearance font-family selector is focused
    /// (or a click on the selector): open the local searchable dropdown. No
    /// Host call; the Host-projected selection is unchanged.
    OpenFontMenu,
    /// `Enter` inside the open font dropdown (or a click on one of its rows):
    /// dispatch the highlighted Host option through the same
    /// `update_settings_appearance_font_family` edit as every other choice.
    FontMenuSelect,
    /// `Enter` / `Space` on any other focused Settings control (toggle,
    /// swatch, numeric field / browse / reset / security / MCP button, footer
    /// Close / Save). The ShellView activates exactly the focused stop; see
    /// `activate_settings_focus`.
    ActivateFocus,
}

/// One keyboard focus stop of the Settings dialog. The variants are the
/// interactive controls of the seven sections in visual Tab order plus the
/// shared footer (`Close` / `Save`). Hidden or disabled controls are left out
/// of the stop list by [`settings_focus_stops`], so Tab never lands on an
/// inert control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsFocus {
    // General
    ConfirmClose,
    ConfirmQuit,
    NewPageQuickConnect,
    DebugLogging,
    Language,
    Shortcuts,
    // Appearance
    AppearanceMode,
    Accent(usize),
    ReduceMotion,
    TerminalStyles,
    FontSize,
    FontFamily,
    FontBrowse,
    BackupFontBrowse,
    BackupFontClear,
    // Terminal
    AutoCopy,
    MiddleClick,
    RightClick,
    MultiLinePaste,
    WideLineMode,
    TerminalReset,
    // SFTP
    SftpShowLocalDirectory,
    SftpDownloadDirectoryBrowse,
    SftpDownloadDirectoryClear,
    SftpShowHidden,
    SftpConflict,
    SftpEditor,
    // Security
    MasterAction(MasterPasswordAction),
    // MCP
    McpEnabled,
    ResidentInTray,
    McpListen,
    McpPort,
    McpPortApply,
    McpApiKey,
    McpSaveKey,
    McpCancelKey,
    McpEditKey,
    McpGenerateKey,
    McpCopyKey,
    McpClearKey,
    McpViewUser,
    McpControlUser,
    McpAutoApprove,
    McpGrantMinutes,
    McpTimeoutSecs,
    McpTimeoutAction,
    // Terminal (moved from Advanced)
    ScrollbackLines,
    ScrollbackMaxCells,
    // Shared footer
    Close,
    Save,
}

/// The enabled / visible focus stops of `dialog.tab` for the latest Host
/// projection, in visual Tab order. Ends with the footer `Close` / `Save`.
fn settings_focus_stops(dialog: &SettingsDialogState, view: &SettingsView) -> Vec<SettingsFocus> {
    use SettingsFocus::*;
    let save_pending = dialog.save_pending;
    let font_busy = dialog.font_browse_in_flight || dialog.backup_browse_in_flight;
    let mut stops: Vec<SettingsFocus> = Vec::new();
    match dialog.tab {
        SettingsTab::General => {
            stops.extend([
                ConfirmClose,
                ConfirmQuit,
                NewPageQuickConnect,
                DebugLogging,
                Language,
                Shortcuts,
            ]);
        }
        SettingsTab::Appearance => {
            stops.push(AppearanceMode);
            let swatches = view
                .accent_swatches(false)
                .len()
                .max(view.accent_swatches(true).len());
            for index in 0..swatches {
                stops.push(Accent(index));
            }
            stops.push(ReduceMotion);
            if terminal_styles_entry_enabled(SettingsTab::Appearance, save_pending) {
                stops.push(TerminalStyles);
            }
            stops.push(FontSize);
            stops.push(FontFamily);
            let browse_enabled = font_picker::AVAILABLE && !font_busy && !save_pending;
            if browse_enabled {
                stops.push(FontBrowse);
                stops.push(BackupFontBrowse);
            }
            if !view.backup_font_text.trim().is_empty() && !save_pending && !font_busy {
                stops.push(BackupFontClear);
            }
        }
        SettingsTab::Terminal => {
            stops.extend([
                AutoCopy,
                MiddleClick,
                RightClick,
                MultiLinePaste,
                WideLineMode,
                ScrollbackLines,
                ScrollbackMaxCells,
                TerminalReset,
            ]);
        }
        SettingsTab::Sftp => {
            stops.push(SftpShowLocalDirectory);
            stops.push(SftpDownloadDirectoryBrowse);
            if !view.sftp_download_directory_text.trim().is_empty() {
                stops.push(SftpDownloadDirectoryClear);
            }
            stops.push(SftpShowHidden);
            stops.push(SftpConflict);
            if !view.sftp_editor_options.is_empty() {
                stops.push(SftpEditor);
            }
        }
        SettingsTab::Security => {
            for action in master_password_actions(view) {
                stops.push(MasterAction(action));
            }
        }
        SettingsTab::Mcp => {
            stops.push(McpEnabled);
            stops.push(ResidentInTray);
            stops.push(McpListen);
            stops.push(McpPort);
            stops.push(McpPortApply);
            let key_pending = dialog.mcp_key_pending.is_some();
            if dialog.mcp_api_key_editing {
                stops.push(McpApiKey);
                if !key_pending {
                    stops.push(McpSaveKey);
                    stops.push(McpCancelKey);
                }
            } else {
                stops.push(McpEditKey);
                if view.mcp_enabled {
                    stops.push(McpGenerateKey);
                    if !view.mcp_api_key_text.trim().is_empty() {
                        stops.push(McpCopyKey);
                    }
                }
                if !view.mcp_api_key_text.trim().is_empty() {
                    stops.push(McpClearKey);
                }
            }
            stops.extend([
                McpViewUser,
                McpControlUser,
                McpAutoApprove,
                McpGrantMinutes,
                McpTimeoutSecs,
                McpTimeoutAction,
            ]);
        }
        SettingsTab::Advanced => {
            // Advanced holds diagnostics only; no editable controls.
        }
    }
    stops.push(Close);
    stops.push(Save);
    stops
}

/// The stop that currently owns the focus ring. Falls back to the legacy
/// per-control focus flags for callers/tests that set those directly.
fn current_settings_focus(dialog: &SettingsDialogState) -> Option<SettingsFocus> {
    if let Some(stop) = dialog.focus {
        return Some(stop);
    }
    if dialog.language_focus {
        return Some(SettingsFocus::Language);
    }
    if dialog.appearance_styles_focus {
        return Some(SettingsFocus::TerminalStyles);
    }
    if dialog.appearance_font_focus {
        return Some(SettingsFocus::FontFamily);
    }
    match dialog.mcp_focus {
        Some(McpField::Port) => Some(SettingsFocus::McpPort),
        Some(McpField::ApiKey) => Some(SettingsFocus::McpApiKey),
        Some(McpField::GrantMinutes) => Some(SettingsFocus::McpGrantMinutes),
        Some(McpField::TimeoutSecs) => Some(SettingsFocus::McpTimeoutSecs),
        None => None,
    }
}

/// Route one key while Settings is open. Applies every state-only transition
/// (focus, paste/typing filtering, Backspace, Tab, section navigation) and
/// returns the action the ShellView must perform. The caller always consumes
/// the key, so nothing leaks to the terminal / Quick Connect / menus behind
/// the modal.
fn route_settings_key(
    dialog: &mut SettingsDialogState,
    input: &SettingsKeyInput<'_>,
) -> SettingsKeyAction {
    let key = input.key;
    // Open Settings dropdown owns the keyboard: Esc closes only the dropdown,
    // arrows move the highlight, Enter / Space dispatch the highlighted option
    // and Tab closes it and moves the focus ring on. The Host-projected value
    // never changes locally.
    if dialog.choice_menu_open.is_some() {
        if input.control || input.alt || input.platform {
            return SettingsKeyAction::None;
        }
        match key {
            "escape" | "esc" => dialog.close_choice_menu(),
            "up" | "arrowup" | "arrow_up" | "left" | "arrowleft" | "arrow_left" => {
                dialog.step_choice_menu_highlight(-1);
            }
            "down" | "arrowdown" | "arrow_down" | "right" | "arrowright" | "arrow_right" => {
                dialog.step_choice_menu_highlight(1);
            }
            "enter" | "return" | "space" => {
                if dialog.choice_menu_highlight_value().is_some() {
                    return SettingsKeyAction::ChooseMenuOption;
                }
            }
            "tab" => {
                dialog.close_choice_menu();
                dialog.focus_step(!input.shift);
            }
            _ => {}
        }
        return SettingsKeyAction::None;
    }
    // Open Appearance font-family dropdown owns the keyboard: Esc closes only
    // the dropdown (not Settings), Up/Down move the highlight, Enter selects
    // the highlighted Host option, printable text filters the font list, and a
    // click anywhere outside is handled by the popup scrim, which also closes
    // only the dropdown. Nothing is optimistically selected here.
    if dialog.tab == SettingsTab::Appearance && dialog.font_menu_open {
        if input.control || input.alt || input.platform {
            return SettingsKeyAction::None;
        }
        match key {
            "escape" | "esc" => dialog.close_font_menu(),
            "up" | "arrowup" | "arrow_up" => dialog.step_font_menu_highlight(-1),
            "down" | "arrowdown" | "arrow_down" => dialog.step_font_menu_highlight(1),
            "enter" | "return" => {
                if dialog.font_menu_highlight.is_some() {
                    return SettingsKeyAction::FontMenuSelect;
                }
            }
            "tab" => {
                dialog.close_font_menu();
                dialog.focus_step(!input.shift);
            }
            "backspace" | "bs" => dialog.backspace_font_menu_query(),
            "space" => dialog.append_font_menu_query(" "),
            _ => {
                if let Some(text) = input.key_char.filter(|text| !text.is_empty()) {
                    dialog.append_font_menu_query(text);
                } else if key.chars().count() == 1 {
                    dialog.append_font_menu_query(key);
                }
            }
        }
        return SettingsKeyAction::None;
    }
    // Esc closes the dialog from anywhere, including while a field is focused
    // (the existing Settings close/discard semantics).
    if matches!(key, "escape" | "esc") {
        return SettingsKeyAction::Close;
    }

    if dialog.mcp_focus.is_some() {
        // Dead keys / compose starts: only AltGr appends its produced
        // character; every other prefer-character key is swallowed. Same rule
        // as Quick Connect / Auth / Logging.
        if let Some(text) = quick_connect_prefer_text(
            input.prefer_character_input,
            input.control,
            input.alt,
            input.key_char,
        ) {
            if let Some(text) = text {
                dialog.append_mcp_text(text);
            }
            return SettingsKeyAction::None;
        }

        if input.control || input.alt || input.platform {
            // Plain Ctrl chords edit the focused buffer: Ctrl+V paste,
            // Ctrl+A select all, Ctrl+C copy selection, Ctrl+X cut selection,
            // Ctrl+←/→ word jumps (Shift extends), Ctrl+Home/End buffer ends.
            // Every other command chord is swallowed while a field is focused
            // so no menu shortcut / terminal shortcut can fire behind it.
            let letter = |target: char| {
                let target = target.to_string();
                key.eq_ignore_ascii_case(&target)
                    || input
                        .key_char
                        .is_some_and(|ch| ch.eq_ignore_ascii_case(&target))
            };
            if input.control && !input.alt && !input.platform {
                if letter('v') {
                    return SettingsKeyAction::Paste;
                }
                if letter('c') {
                    return SettingsKeyAction::CopySelection;
                }
                if letter('x') {
                    return SettingsKeyAction::CutSelection;
                }
                if letter('a') {
                    dialog.select_all_mcp();
                    return SettingsKeyAction::None;
                }
                let motion = match key {
                    "left" | "arrowleft" | "arrow_left" => Some(Motion::WordLeft),
                    "right" | "arrowright" | "arrow_right" => Some(Motion::WordRight),
                    "home" => Some(Motion::Home),
                    "end" => Some(Motion::End),
                    _ => None,
                };
                if let Some(motion) = motion {
                    dialog.move_mcp_caret(motion, input.shift);
                }
            }
            return SettingsKeyAction::None;
        }

        match key {
            "tab" => dialog.focus_step(!input.shift),
            "backspace" | "bs" => {
                dialog.backspace_mcp();
            }
            "delete" | "del" => {
                dialog.delete_mcp();
            }
            "enter" | "return" => return SettingsKeyAction::CommitFocused,
            "left" | "arrowleft" | "arrow_left" => {
                dialog.move_mcp_caret(Motion::Left, input.shift);
            }
            "right" | "arrowright" | "arrow_right" => {
                dialog.move_mcp_caret(Motion::Right, input.shift);
            }
            "home" => {
                dialog.move_mcp_caret(Motion::Home, input.shift);
            }
            "end" => {
                dialog.move_mcp_caret(Motion::End, input.shift);
            }
            // Up/Down are consumed while typing so they never switch sections.
            "up" | "arrowup" | "arrow_up" | "down" | "arrowdown" | "arrow_down" => {}
            "space" => {
                dialog.append_mcp_text(" ");
            }
            _ => {
                if let Some(text) = input.key_char.filter(|text| !text.is_empty()) {
                    dialog.append_mcp_text(text);
                } else if key.chars().count() == 1 {
                    dialog.append_mcp_text(key);
                }
                // Named navigation/media keys are consumed, never typed as
                // their key names.
            }
        }
        return SettingsKeyAction::None;
    }

    if let Some(field) = dialog.number_focus {
        if let Some(text) = quick_connect_prefer_text(
            input.prefer_character_input,
            input.control,
            input.alt,
            input.key_char,
        ) {
            let changed = match text {
                Some(text) => dialog.append_number_text(text),
                None => false,
            };
            return if changed {
                SettingsKeyAction::NumberEdited(field)
            } else {
                SettingsKeyAction::None
            };
        }
        if input.control || input.alt || input.platform {
            let letter = |target: char| {
                let target = target.to_string();
                key.eq_ignore_ascii_case(&target)
                    || input
                        .key_char
                        .is_some_and(|ch| ch.eq_ignore_ascii_case(&target))
            };
            if input.control && !input.alt && !input.platform {
                if letter('v') {
                    return SettingsKeyAction::Paste;
                }
                if letter('c') {
                    return SettingsKeyAction::CopySelection;
                }
                if letter('x') {
                    return SettingsKeyAction::CutSelection;
                }
                if letter('a') {
                    dialog.select_all_number();
                    return SettingsKeyAction::None;
                }
                let motion = match key {
                    "left" | "arrowleft" | "arrow_left" => Some(Motion::WordLeft),
                    "right" | "arrowright" | "arrow_right" => Some(Motion::WordRight),
                    "home" => Some(Motion::Home),
                    "end" => Some(Motion::End),
                    _ => None,
                };
                if let Some(motion) = motion {
                    dialog.move_number_caret(motion, input.shift);
                }
            }
            return SettingsKeyAction::None;
        }
        let changed = match key {
            "tab" => {
                dialog.focus_step(!input.shift);
                false
            }
            "backspace" | "bs" => dialog.backspace_number(),
            "delete" | "del" => dialog.delete_number(),
            "enter" | "return" => false,
            "left" | "arrowleft" | "arrow_left" => {
                dialog.move_number_caret(Motion::Left, input.shift);
                false
            }
            "right" | "arrowright" | "arrow_right" => {
                dialog.move_number_caret(Motion::Right, input.shift);
                false
            }
            "home" => {
                dialog.move_number_caret(Motion::Home, input.shift);
                false
            }
            "end" => {
                dialog.move_number_caret(Motion::End, input.shift);
                false
            }
            // Up/Down are consumed while typing so they never switch sections.
            "up" | "arrowup" | "arrow_up" | "down" | "arrowdown" | "arrow_down" => false,
            // Numeric fields never contain spaces.
            "space" => false,
            _ => {
                if let Some(text) = input.key_char.filter(|text| !text.is_empty()) {
                    dialog.append_number_text(text)
                } else if key.chars().count() == 1 {
                    dialog.append_number_text(key)
                } else {
                    false
                }
            }
        };
        return if changed {
            SettingsKeyAction::NumberEdited(field)
        } else {
            SettingsKeyAction::None
        };
    }

    if dialog.tab == SettingsTab::Appearance && dialog.appearance_font_focus {
        // Font-family selector focused (dropdown closed): Enter / Return /
        // Space open the searchable dropdown (the Shell owns that state);
        // Tab moves on to the Terminal styles entry and Shift+Tab blurs.
        // ←/→/↑/↓ and every other chord are swallowed while the selector is
        // focused, so nothing leaks to a tab switch, the terminal or Quick
        // Connect and the committed value only changes through the dropdown.
        match key {
            "enter" | "return" | "space" => return SettingsKeyAction::OpenFontMenu,
            "tab" => dialog.focus_step(!input.shift),
            _ => {}
        }
        return SettingsKeyAction::None;
    }

    if let Some(stop) = dialog.focus {
        if is_choice_stop(stop) {
            // Dropdown trigger focused (menu closed): Enter / Return / Space
            // open the option list; Tab moves on. Arrows and other keys are
            // swallowed so they never switch sections while a select is focused.
            match key {
                "enter" | "return" | "space" => return SettingsKeyAction::OpenChoiceMenu,
                "tab" => dialog.focus_step(!input.shift),
                _ => {}
            }
            return SettingsKeyAction::None;
        }
    }

    // No text field is focused: keep the existing section navigation
    // (Up/Down, plus Left/Right for horizontal navigation) and let Tab enter
    // the MCP fields when the MCP section is active.
    match key {
        "down" | "arrowdown" | "arrow_down" | "right" | "arrowright" | "arrow_right" => {
            dialog.select_tab(dialog.tab.next());
        }
        "up" | "arrowup" | "arrow_up" | "left" | "arrowleft" | "arrow_left" => {
            dialog.select_tab(dialog.tab.previous());
        }
        "tab" => {
            // Tab / Shift+Tab walk every enabled stop of the active section in
            // visual order (wrap-around); see `settings_focus_stops`. Arrows
            // keep switching sections from a button-like stop.
            dialog.focus_step(!input.shift);
        }
        "enter" | "return" | "space"
            if dialog.tab == SettingsTab::Appearance
                && dialog.appearance_styles_focus
                && terminal_styles_entry_enabled(dialog.tab, dialog.save_pending) =>
        {
            return SettingsKeyAction::OpenTerminalStyles;
        }
        "enter" | "return" | "space" => {
            // Every other focused control (toggle, swatch, browse / reset /
            // security / MCP / footer button) is
            // activated by the ShellView for exactly the focused stop.
            if current_settings_focus(dialog).is_some() {
                return SettingsKeyAction::ActivateFocus;
            }
        }
        _ => {}
    }
    SettingsKeyAction::None
}

/// Theme Manager layering guard for the Settings key path.
///
/// Returns `Some(())` when the key has been consumed by the layer above
/// Settings and Settings must do nothing (the caller still claims the key from
/// GPUI), or `None` when normal [`route_settings_key`] routing may run.
///
/// * `theme_manager_visible == true`: the Host Theme Manager is above Settings
///   and owns every key. The shell root already routes Theme Manager first;
///   this guards the Settings handler itself (defense in depth / direct calls)
///   and drops any local entry focus or opening marker so returning to
///   Settings is clean.
/// * `open_theme_manager` just dispatched from the Appearance entry: until the
///   Host projection flips `theme_manager_visible` (bounded by
///   [`STYLES_OPEN_GUARD_TIMEOUT`]) every key is swallowed. Without this, a
///   quick Esc during the UI/Host sync window would reach
///   `route_settings_key`'s Esc-close branch and close Settings instead of the
///   incoming Theme Manager.
fn settings_key_layer_guard(
    dialog: &mut SettingsDialogState,
    theme_manager_visible: bool,
    now: Instant,
) -> Option<()> {
    if theme_manager_visible {
        dialog.note_theme_manager_visible();
        return Some(());
    }
    if dialog.styles_open_guard_active(now) {
        // Keep the Appearance entry unfocused while the Theme Manager is
        // opening above Settings.
        dialog.appearance_styles_focus = false;
        if dialog.focus == Some(SettingsFocus::TerminalStyles) {
            dialog.focus = None;
        }
        return Some(());
    }
    None
}

// ---------------------------------------------------------------------------
// Local dialog state
// ---------------------------------------------------------------------------

/// The three editable numeric Settings values. They share one text-editing
/// implementation and keep the existing Host draft actions
/// (`update_settings_appearance_font_size`, `update_settings_scrollback_lines`,
/// `update_settings_scrollback_max_cells`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsNumberField {
    FontSize,
    ScrollbackLines,
    ScrollbackMaxCells,
}

impl SettingsNumberField {
    pub const ALL: [Self; 3] = [
        Self::FontSize,
        Self::ScrollbackLines,
        Self::ScrollbackMaxCells,
    ];

    pub const fn index(self) -> usize {
        match self {
            Self::FontSize => 0,
            Self::ScrollbackLines => 1,
            Self::ScrollbackMaxCells => 2,
        }
    }

    /// Accessible label / row title key.
    pub const fn label(self) -> &'static str {
        match self {
            Self::FontSize => "Font size",
            Self::ScrollbackLines => "Maximum scrollback lines",
            Self::ScrollbackMaxCells => "Maximum scrollback cells",
        }
    }

    /// Short placeholder shown while the field is empty.
    pub const fn placeholder(self) -> &'static str {
        match self {
            Self::FontSize => "6–72",
            Self::ScrollbackLines => "100–1,000,000",
            Self::ScrollbackMaxCells => "100,000–100,000,000",
        }
    }

    pub const fn range(self) -> (usize, usize) {
        match self {
            Self::FontSize => (FONT_SIZE_MIN as usize, FONT_SIZE_MAX as usize),
            Self::ScrollbackLines => (SCROLLBACK_LINES_MIN, SCROLLBACK_LINES_MAX),
            Self::ScrollbackMaxCells => (SCROLLBACK_MAX_CELLS_MIN, SCROLLBACK_MAX_CELLS_MAX),
        }
    }

    pub fn valid_text(self, text: &str) -> bool {
        let (min, max) = self.range();
        parse_scrollback(text, min, max).is_some()
    }

    pub fn host_text<'a>(self, view: &'a SettingsView) -> &'a str {
        match self {
            Self::FontSize => &view.font_size_text,
            Self::ScrollbackLines => &view.scrollback_lines_text,
            Self::ScrollbackMaxCells => &view.scrollback_max_cells_text,
        }
    }

    pub const fn focus_stop(self) -> SettingsFocus {
        match self {
            Self::FontSize => SettingsFocus::FontSize,
            Self::ScrollbackLines => SettingsFocus::ScrollbackLines,
            Self::ScrollbackMaxCells => SettingsFocus::ScrollbackMaxCells,
        }
    }

    pub const fn from_focus(stop: SettingsFocus) -> Option<Self> {
        match stop {
            SettingsFocus::FontSize => Some(Self::FontSize),
            SettingsFocus::ScrollbackLines => Some(Self::ScrollbackLines),
            SettingsFocus::ScrollbackMaxCells => Some(Self::ScrollbackMaxCells),
            _ => None,
        }
    }
}

/// Local text + caret/selection state of one numeric field. The value sent to
/// the Host is always the exact in-range decimal text the user typed.
#[derive(Debug, Clone, Default)]
struct SettingsNumberDraft {
    text: String,
    caret: Caret,
    dirty: bool,
}

/// Window-space trigger bounds recorded for each Settings dropdown row.
type SettingsChoiceMenuAnchors = Rc<RefCell<Vec<(SettingsFocus, Bounds<Pixels>)>>>;

/// Local view state for the Settings dialog. The active tab, the pending save
/// bookkeeping and the MCP free-text drafts are Shell-local; every setting
/// value comes from [`SettingsView`].
///
/// `Debug` is derived, but every secret-bearing field uses [`McpSecret`] whose
/// `Debug` prints only the length, so a `State` dump can never reveal an API
/// key. The projected key in [`SettingsView`] is redacted by its manual
/// `Debug`.
#[derive(Debug, Clone)]
pub struct SettingsDialogState {
    pub open: bool,
    /// Active left-navigation section. Reset to General each time the dialog
    /// opens (the overlay notices the fresh open cycle).
    pub tab: SettingsTab,
    /// Focus stop of the active section while Tab traversal is active. `None`
    /// means no ring yet: the next Tab enters the first enabled stop, Shift+Tab
    /// the last. Kept in sync with the legacy per-control focus flags below.
    pub focus: Option<SettingsFocus>,
    /// Enabled / visible stops of `tab` for the latest projection, in visual
    /// Tab order (rebuilt by [`Self::observe_view`]).
    focus_stops: Vec<SettingsFocus>,
    /// `save_settings_all` is in flight; `sync` waits for the Host outcome.
    save_pending: bool,
    /// The last save attempt failed or timed out; shown in the footer.
    save_failed: bool,
    /// When the in-flight save was dispatched (timeout guard).
    save_started: Option<Instant>,
    /// True once the overlay rendered for the current open cycle, so reopening
    /// starts clean without needing a hook in `shell.rs`.
    rendered_open: bool,
    /// Keyboard focus on the Appearance page's `管理终端样式…` entry. Tab
    /// focuses it, Shift+Tab / leaving the tab / closing clears it, and
    /// Enter / Space dispatch `open_theme_manager` while focused. Only one
    /// Settings button has a local keyboard focus; the other buttons keep
    /// their existing mouse-click-only behavior.
    pub appearance_styles_focus: bool,
    /// Keyboard focus on the Appearance page's font-family selector. Tab
    /// reaches it after the `管理终端样式…` entry; while set, ← / → dispatch
    /// `update_settings_appearance_font_family` for the neighbouring
    /// Host-projected option and Enter / Space re-send the selected one.
    pub appearance_font_focus: bool,
    /// A native `GetOpenFileNameW` picker for a custom `.ttf`/`.otf` primary
    /// font file is open on the background executor. Cleared by its foreground
    /// completion (OK or cancel); kept across `sync` resets so a modal picker
    /// cannot be opened twice concurrently.
    pub font_browse_in_flight: bool,
    /// Same guard for the native backup-font file picker.
    pub backup_browse_in_flight: bool,
    /// Local inline error for the last native font pick (for example a file
    /// with an unsupported extension). Cleared on the next valid pick, on
    /// reopen/close, and never persisted: the Host remains the authority on
    /// Save for missing files and Windows Fonts-directory rejection.
    pub font_pick_error: Option<String>,
    /// Appearance font-family dropdown open (local UI state only; the selected
    /// value still comes from the Host projection).
    pub font_menu_open: bool,
    /// Case-insensitive search text typed while the font dropdown is open.
    pub font_menu_query: String,
    /// Highlighted original option index (index into `font_menu_options`).
    /// Keyboard Up/Down move it; Enter dispatches exactly this option.
    pub font_menu_highlight: Option<usize>,
    /// Original option indices matching `font_menu_query`, in Host order.
    font_menu_filtered: Vec<usize>,
    /// Snapshot of the Host-projected font options used for filtering/keyboard
    /// navigation without needing the `SettingsView` in the key router.
    font_menu_options: Vec<String>,
    /// Keeps the keyboard-highlighted font option scrolled into view.
    font_menu_scroll: ScrollHandle,
    /// Window-space bounds of the selector trigger, recorded by its prepaint
    /// listener. Anchors and viewport-clamps the dropdown popup.
    font_menu_anchor: Rc<RefCell<Option<Bounds<Pixels>>>>,
    /// Keyboard focus on the General page's language dropdown. Tab focuses its
    /// trigger; Enter / Space opens the option list; choosing an option
    /// dispatches `set_ui_language`. The committed selection always comes from
    /// the Host-projected `language_index` (no optimistic local selection).
    pub language_focus: bool,
    /// Option index highlighted while `language_focus` is set (0 system /
    /// 1 zh-CN / 2 en-US). Visual focus only; never treated as the committed
    /// value.
    pub language_focus_index: i32,
    /// Host-projected language option index mapped from
    /// `settings_language_text` (0 system / 1 zh-CN / 2 en-US).
    pub language_index: i32,
    /// Open Settings dropdown (one of the select `SettingsFocus` stops), if
    /// any. Opening a dropdown is local UI state; the selected value still
    /// comes only from the Host projection.
    pub choice_menu_open: Option<SettingsFocus>,
    /// Host option index highlighted inside the open dropdown.
    pub choice_menu_highlight: i32,
    /// Localized `(label, Host index)` snapshot of the open dropdown options.
    choice_menu_options: Vec<(String, i32)>,
    /// Keeps the highlighted dropdown option scrolled into view.
    choice_menu_scroll: ScrollHandle,
    /// Last prepainted trigger bounds per dropdown stop, in window space.
    choice_menu_anchors: SettingsChoiceMenuAnchors,
    /// Monotonic fresh-open counter. Keys the GPUI Settings open fade
    /// animation so reopening restarts it; when the Host projects
    /// `settings_reduce_motion = true` the Shell makes GPUI skip the animation
    /// (single static frame) and the overlay is rendered without it.
    pub open_serial: u64,
    /// When the Appearance entry dispatched `open_theme_manager` and the Host
    /// projection has not yet shown the Theme Manager. While set (and younger
    /// than [`STYLES_OPEN_GUARD_TIMEOUT`]) the Settings key handler consumes
    /// every key without acting, so the incoming Theme Manager owns the first
    /// Esc / Tab / Enter / Space. Cleared as soon as `theme_manager_visible`
    /// is projected, after the timeout, or when the dialog resets.
    pub appearance_styles_opening: Option<Instant>,

    // --- Numeric free-text fields (font size / scrollback limits) -----------
    /// Focused numeric text field, if any.
    pub number_focus: Option<SettingsNumberField>,
    /// Local text + caret/selection for each numeric field.
    number_drafts: [SettingsNumberDraft; 3],

    // --- MCP local drafts / focus / pending commits -------------------------
    /// Focused MCP text field, if any. While set, printable keys edit the
    /// field and the section-navigation keys are suppressed.
    pub mcp_focus: Option<McpField>,
    /// Caret + selection state of the MCP port draft (char indices).
    mcp_port_caret: Caret,
    /// Caret + selection state of the masked API-key draft (char indices).
    mcp_key_caret: Caret,
    /// Local MCP port buffer (initialized from `settings_mcp_port_text`).
    pub mcp_port_draft: String,
    /// True once the user changed the port buffer and until the Host echoes a
    /// value matching what was sent. Keeps a projection refresh from clobbering
    /// an edit; a focused buffer is also protected.
    pub mcp_port_dirty: bool,
    /// Inline port error (local validation, Host failure or timeout).
    pub mcp_port_error: Option<String>,
    /// Canonical port text sent to `update_mcp_port`, awaiting the projection.
    mcp_port_pending: Option<String>,
    mcp_port_pending_started: Option<Instant>,
    /// `status_text` observed when the port commit was dispatched; an identical
    /// old error must not fail the new attempt.
    mcp_port_status_baseline: String,
    /// Whether the API-key input row is open. The stored key is never copied
    /// into the buffer; only a newly typed key lives here (masked on screen).
    pub mcp_api_key_editing: bool,
    /// Newly typed key; `McpSecret`'s `Debug` is redacted.
    pub mcp_api_key_draft: McpSecret,
    /// Inline API-key error (local validation, Host failure or timeout).
    pub mcp_key_error: Option<String>,
    mcp_key_pending: Option<McpKeyPending>,
    mcp_key_pending_started: Option<Instant>,
    mcp_key_status_baseline: String,
    /// Local draft / pending / error state of the approval-retention and
    /// approval-timeout fields (both persist immediately on Enter).
    mcp_grant_minutes: McpNumericDraft,
    mcp_consent_timeout_secs: McpNumericDraft,
    /// In-flight `set_mcp_consent_timeout_allow` value and its projection
    /// guard (resolved by a matching echo, an error status or timeout).
    mcp_timeout_action_pending: Option<bool>,
    mcp_timeout_action_pending_started: Option<Instant>,
    mcp_timeout_action_status_baseline: String,
    mcp_timeout_action_error: Option<String>,
}

impl Default for SettingsDialogState {
    fn default() -> Self {
        Self {
            open: false,
            tab: SettingsTab::General,
            focus: None,
            focus_stops: Vec::new(),
            save_pending: false,
            save_failed: false,
            save_started: None,
            rendered_open: false,
            appearance_styles_focus: false,
            appearance_font_focus: false,
            font_browse_in_flight: false,
            backup_browse_in_flight: false,
            font_pick_error: None,
            font_menu_open: false,
            font_menu_query: String::new(),
            font_menu_highlight: None,
            font_menu_filtered: Vec::new(),
            font_menu_options: Vec::new(),
            font_menu_scroll: ScrollHandle::new(),
            font_menu_anchor: Rc::new(RefCell::new(None)),
            language_focus: false,
            language_focus_index: 0,
            language_index: 0,
            choice_menu_open: None,
            choice_menu_highlight: 0,
            choice_menu_options: Vec::new(),
            choice_menu_scroll: ScrollHandle::new(),
            choice_menu_anchors: Rc::new(RefCell::new(Vec::new())),
            open_serial: 0,
            appearance_styles_opening: None,
            number_focus: None,
            number_drafts: [
                SettingsNumberDraft::default(),
                SettingsNumberDraft::default(),
                SettingsNumberDraft::default(),
            ],
            mcp_focus: None,
            mcp_port_caret: Caret::default(),
            mcp_key_caret: Caret::default(),
            mcp_port_draft: String::new(),
            mcp_port_dirty: false,
            mcp_port_error: None,
            mcp_port_pending: None,
            mcp_port_pending_started: None,
            mcp_port_status_baseline: String::new(),
            mcp_api_key_editing: false,
            mcp_api_key_draft: McpSecret::default(),
            mcp_key_error: None,
            mcp_key_pending: None,
            mcp_key_pending_started: None,
            mcp_key_status_baseline: String::new(),
            mcp_grant_minutes: McpNumericDraft::default(),
            mcp_consent_timeout_secs: McpNumericDraft::default(),
            mcp_timeout_action_pending: None,
            mcp_timeout_action_pending_started: None,
            mcp_timeout_action_status_baseline: String::new(),
            mcp_timeout_action_error: None,
        }
    }
}

impl SettingsDialogState {
    /// Apply the latest Host projection to the local dialog state.
    ///
    /// While open: adopt a clean/unfocused MCP port, resolve pending MCP
    /// commits from the projection (or time them out), and act on an in-flight
    /// save: a saved outcome closes the dialog (matching `Save = save and
    /// close`), a projected rejection keeps it open and focuses the failing
    /// section, and a pending outcome waits for the next projection or the
    /// timeout. When the dialog is closed, transient state is cleared so the
    /// next open starts fresh.
    pub fn sync(&mut self, view: &SettingsView) {
        self.sync_at(view, Instant::now());
    }

    /// [`Self::sync`] with an explicit clock (unit tests).
    pub fn sync_at(&mut self, view: &SettingsView, now: Instant) {
        if !self.open {
            self.clear_transient();
            self.rendered_open = false;
            return;
        }
        self.observe_view(view);
        self.sync_language(view);
        if self.rendered_open {
            self.sync_mcp_at(view, now);
        }
        if !self.save_pending {
            return;
        }
        match view.save_outcome() {
            SaveOutcome::Saved => {
                self.clear_transient();
                self.open = false;
                self.rendered_open = false;
            }
            SaveOutcome::Failed(tab) => {
                self.save_pending = false;
                self.save_started = None;
                self.save_failed = true;
                if let Some(tab) = tab {
                    self.select_tab(tab);
                }
            }
            SaveOutcome::Pending => {
                let timed_out = self
                    .save_started
                    .is_some_and(|started| now.saturating_duration_since(started) >= SAVE_TIMEOUT);
                if timed_out {
                    self.save_pending = false;
                    self.save_started = None;
                    self.save_failed = true;
                }
            }
        }
    }

    fn clear_transient(&mut self) {
        self.save_pending = false;
        self.save_failed = false;
        self.save_started = None;
        self.appearance_styles_focus = false;
        self.appearance_font_focus = false;
        self.font_pick_error = None;
        self.language_focus = false;
        self.appearance_styles_opening = None;
        self.focus = None;
        self.focus_stops.clear();
        self.close_font_menu();
        self.close_choice_menu();
        *self.font_menu_anchor.borrow_mut() = None;
        self.reset_number_drafts();
        self.reset_mcp_local();
    }

    /// Open the Appearance font-family dropdown for the Host-projected
    /// `options`, highlighting the currently projected option (or the first
    /// option when the Host index is unset / out of range).
    pub fn open_font_menu(&mut self, options: &[String], selected_index: i32) {
        self.close_choice_menu();
        self.font_menu_options = options.to_vec();
        self.font_menu_open = true;
        self.font_menu_query.clear();
        self.font_menu_filtered = filtered_font_option_indices(&self.font_menu_options, "");
        let selected = usize::try_from(selected_index)
            .ok()
            .filter(|index| *index < options.len());
        self.font_menu_highlight = selected.or_else(|| self.font_menu_filtered.first().copied());
        if let Some(position) = self.font_menu_highlight_position() {
            self.font_menu_scroll.scroll_to_item(position);
        }
    }

    /// Close the font dropdown (Esc / click outside / option chosen / tab
    /// change). Focus remains on the selector stop; no Host value changes.
    pub fn close_font_menu(&mut self) {
        self.font_menu_open = false;
        self.font_menu_query.clear();
        self.font_menu_filtered.clear();
        self.font_menu_highlight = None;
    }

    /// Replace the search text: re-filter the Host options and highlight the
    /// first match.
    pub fn set_font_menu_query(&mut self, query: String) {
        self.font_menu_query = query;
        self.font_menu_filtered =
            filtered_font_option_indices(&self.font_menu_options, &self.font_menu_query);
        self.font_menu_highlight = self.font_menu_filtered.first().copied();
        self.font_menu_scroll.scroll_to_item(0);
    }

    /// Append typed search text (printable keys / Space / IME commit text).
    pub fn append_font_menu_query(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let mut query = self.font_menu_query.clone();
        query.push_str(text);
        self.set_font_menu_query(query);
    }

    /// Remove the last search character (Backspace); no-op when already empty.
    pub fn backspace_font_menu_query(&mut self) {
        let mut query = self.font_menu_query.clone();
        if query.pop().is_some() {
            self.set_font_menu_query(query);
        }
    }

    /// Move the keyboard highlight through the filtered matches (wrapping).
    /// The committed Host selection is never touched.
    pub fn step_font_menu_highlight(&mut self, delta: i32) {
        let count = self.font_menu_filtered.len();
        if count == 0 {
            self.font_menu_highlight = None;
            return;
        }
        let current = self.font_menu_highlight_position().unwrap_or(0);
        let count_i32 = i32::try_from(count).unwrap_or(i32::MAX);
        let next = (i32::try_from(current).unwrap_or(0) + delta).rem_euclid(count_i32) as usize;
        self.font_menu_highlight = self.font_menu_filtered.get(next).copied();
        self.font_menu_scroll.scroll_to_item(next);
    }

    /// Label of the highlighted filtered option (Enter dispatches it through
    /// the normal `update_settings_appearance_font_family` edit).
    #[must_use]
    pub fn font_menu_selected_label(&self) -> Option<String> {
        let index = self.font_menu_highlight?;
        self.font_menu_options.get(index).cloned()
    }

    fn font_menu_highlight_position(&self) -> Option<usize> {
        let highlight = self.font_menu_highlight?;
        self.font_menu_filtered
            .iter()
            .position(|index| *index == highlight)
    }

    /// Keep the open dropdown consistent with the latest projection: option
    /// list, search filter and a still-valid highlight; close it when the user
    /// left the Appearance tab.
    fn sync_font_menu(&mut self, view: &SettingsView) {
        if !self.font_menu_open {
            return;
        }
        if self.tab != SettingsTab::Appearance {
            self.close_font_menu();
            return;
        }
        self.font_menu_options = view.font_options.clone();
        self.font_menu_filtered =
            filtered_font_option_indices(&self.font_menu_options, &self.font_menu_query);
        if self
            .font_menu_highlight
            .is_some_and(|highlight| self.font_menu_filtered.contains(&highlight))
        {
            return;
        }
        self.font_menu_highlight = self.font_menu_filtered.first().copied();
    }

    /// Rebuild the enabled/visible stop list of the active section for the
    /// latest Host projection and drop a stale focus (a control that vanished
    /// or became disabled). Keeps the legacy per-control focus flags in sync
    /// while [`Self::focus`] is set.
    pub fn observe_view(&mut self, view: &SettingsView) {
        self.sync_numbers(view);
        self.sync_font_menu(view);
        self.focus_stops = settings_focus_stops(self, view);
        if let Some(open) = self.choice_menu_open {
            let refreshed = if self.focus_stops.contains(&open) {
                settings_choice_options(open, view)
            } else {
                None
            };
            match refreshed {
                Some(options) if !options.is_empty() => {
                    self.choice_menu_options = options;
                    // Keep the user's keyboard highlight while that Host
                    // option still exists; otherwise converge to the
                    // projected selection (or the first option).
                    if self.choice_menu_highlight_position().is_none() {
                        let projected = choice_selected_index(open, view);
                        self.choice_menu_highlight = if self
                            .choice_menu_options
                            .iter()
                            .any(|(_, index)| *index == projected)
                        {
                            projected
                        } else {
                            self.choice_menu_options[0].1
                        };
                        if open == SettingsFocus::Language {
                            self.language_focus_index = self.choice_menu_highlight;
                        }
                        if let Some(position) = self.choice_menu_highlight_position() {
                            self.choice_menu_scroll.scroll_to_item(position);
                        }
                    }
                }
                _ => self.close_choice_menu(),
            }
        }
        if let Some(stop) = self.focus {
            if self.focus_stops.contains(&stop) {
                self.apply_focus_flags(Some(stop));
            } else {
                self.focus = None;
                self.apply_focus_flags(None);
            }
        }
    }

    /// Mirror the legacy per-control focus flags (`language_focus`,
    /// `appearance_styles_focus`, `appearance_font_focus`, `mcp_focus`) from
    /// the generalized stop.
    fn apply_focus_flags(&mut self, stop: Option<SettingsFocus>) {
        use SettingsFocus as F;
        let was_language = self.language_focus;
        self.language_focus = stop == Some(F::Language);
        if self.language_focus && !was_language {
            self.language_focus_index = self.language_index;
        }
        self.appearance_styles_focus = stop == Some(F::TerminalStyles);
        self.appearance_font_focus = stop == Some(F::FontFamily);
        match stop {
            Some(F::McpPort) => self.mcp_focus = Some(McpField::Port),
            Some(F::McpApiKey) => {
                self.mcp_focus = Some(McpField::ApiKey);
                self.mcp_api_key_editing = true;
            }
            Some(F::McpGrantMinutes) => self.mcp_focus = Some(McpField::GrantMinutes),
            Some(F::McpTimeoutSecs) => self.mcp_focus = Some(McpField::TimeoutSecs),
            _ => self.mcp_focus = None,
        }
        self.number_focus = stop.and_then(SettingsNumberField::from_focus);
    }

    /// Give the focus ring to one stop (or clear it). Keeps the legacy focus
    /// flags in sync; focusing an MCP field places its caret at the end and
    /// focusing the API-key field opens the masked edit row.
    pub fn set_settings_focus(&mut self, stop: Option<SettingsFocus>) {
        if stop == self.focus {
            self.apply_focus_flags(stop);
            return;
        }
        match stop {
            Some(SettingsFocus::McpPort) => {
                self.focus = stop;
                self.number_focus = None;
                self.focus_mcp_field(McpField::Port);
                self.apply_focus_flags(stop);
                return;
            }
            Some(SettingsFocus::McpApiKey) => {
                self.focus = stop;
                self.number_focus = None;
                self.focus_mcp_field(McpField::ApiKey);
                self.apply_focus_flags(stop);
                return;
            }
            Some(focus @ (SettingsFocus::McpGrantMinutes | SettingsFocus::McpTimeoutSecs)) => {
                self.focus = Some(focus);
                self.number_focus = None;
                let field = match focus {
                    SettingsFocus::McpGrantMinutes => McpField::GrantMinutes,
                    _ => McpField::TimeoutSecs,
                };
                self.focus_mcp_field(field);
                self.apply_focus_flags(Some(focus));
                return;
            }
            Some(
                focus @ (SettingsFocus::FontSize
                | SettingsFocus::ScrollbackLines
                | SettingsFocus::ScrollbackMaxCells),
            ) => {
                self.focus = Some(focus);
                if let Some(field) = SettingsNumberField::from_focus(focus) {
                    self.focus_number_field(field);
                    self.apply_focus_flags(Some(focus));
                    return;
                }
            }
            _ => {}
        }
        self.focus = stop;
        self.apply_focus_flags(stop);
    }

    /// Step the focus ring one enabled stop forward/backward with wrap-around.
    /// From no focus, Tab enters the first stop and Shift+Tab the last.
    pub fn focus_step(&mut self, forward: bool) {
        let stops = self.focus_stops.clone();
        if stops.is_empty() {
            self.set_settings_focus(None);
            return;
        }
        let current = current_settings_focus(self);
        let next = match current.and_then(|stop| stops.iter().position(|s| *s == stop)) {
            Some(index) => {
                if forward {
                    stops[(index + 1) % stops.len()]
                } else {
                    stops[(index + stops.len() - 1) % stops.len()]
                }
            }
            None => {
                if forward {
                    stops[0]
                } else {
                    stops[stops.len() - 1]
                }
            }
        };
        self.set_settings_focus(Some(next));
    }

    /// Legacy Tab helper (Appearance): kept for existing callers; moves the
    /// generalized focus ring forward/backward over the current stop list.
    fn appearance_tab_tab(&mut self, shift: bool) {
        self.focus_step(!shift);
    }

    /// Sync the Host-projected language option index. The committed selection
    /// (`language_index`) always follows the projection; the keyboard highlight
    /// only follows it while the control is unfocused.
    pub fn sync_language(&mut self, view: &SettingsView) {
        let projected = language::preference_index(&view.language_text);
        self.language_index = projected;
        if self.choice_menu_open != Some(SettingsFocus::Language) {
            self.language_focus_index = projected;
        }
    }

    /// Tab / Shift+Tab on the General tab: focus the language control at the
    /// currently projected option, or blur it on Shift+Tab.
    pub fn focus_language_tab(&mut self, shift: bool) {
        if shift {
            if self.focus == Some(SettingsFocus::Language) || self.language_focus {
                self.set_settings_focus(None);
            }
        } else {
            self.set_settings_focus(Some(SettingsFocus::Language));
        }
    }

    /// Arm the `open_theme_manager` round-trip guard and clear the Appearance
    /// entry's local keyboard focus. Called by `apply_settings_edit` for
    /// `ManageTerminalStyles` **before** the Host call is dispatched, so the
    /// entry is not focused while the Theme Manager opens above Settings and
    /// cannot consume Esc / Tab / Enter / Space during the UI/Host sync window.
    pub fn begin_terminal_styles_open(&mut self, now: Instant) {
        self.appearance_styles_focus = false;
        self.appearance_font_focus = false;
        self.focus = None;
        self.appearance_styles_opening = Some(now);
    }

    /// Whether the key handler must stay inert while `open_theme_manager` is
    /// in flight. Drops the guard and returns `false` once
    /// [`STYLES_OPEN_GUARD_TIMEOUT`] has elapsed, so a failed open can never
    /// leave Settings unresponsive.
    pub fn styles_open_guard_active(&mut self, now: Instant) -> bool {
        match self.appearance_styles_opening {
            Some(started) => {
                if now.saturating_duration_since(started) >= STYLES_OPEN_GUARD_TIMEOUT {
                    self.appearance_styles_opening = None;
                    false
                } else {
                    true
                }
            }
            None => false,
        }
    }

    /// The Host Theme Manager is visible above Settings: it owns the keyboard.
    /// Drop every local Settings-entry focus / opening marker so returning to
    /// Settings after the Theme Manager closes starts clean (Tab re-focuses the
    /// entry; no stale pending state).
    pub fn note_theme_manager_visible(&mut self) {
        self.appearance_styles_focus = false;
        self.appearance_font_focus = false;
        self.focus = None;
        self.appearance_styles_opening = None;
    }

    /// Start a fresh open cycle when the overlay renders after `open` flipped
    /// to true (the only open hook available to this module). Seeds the MCP
    /// port draft from the Host projection and keeps the key buffer empty.
    pub fn begin_open_cycle(&mut self, view: &SettingsView) {
        self.rendered_open = true;
        self.open_serial = self.open_serial.wrapping_add(1);
        self.tab = SettingsTab::General;
        self.clear_transient();
        self.language_index = language::preference_index(&view.language_text);
        self.language_focus_index = self.language_index;
        self.mcp_port_draft = view.mcp_port_text.trim().to_owned();
        self.mcp_port_caret = Caret::end_of(&self.mcp_port_draft);
        self.seed_mcp_numeric_field(McpField::GrantMinutes, &view.mcp_control_grant_minutes_text);
        self.seed_mcp_numeric_field(McpField::TimeoutSecs, &view.mcp_consent_timeout_secs_text);
        for field in SettingsNumberField::ALL {
            let text = field.host_text(view).trim().to_owned();
            let draft = self.number_draft_mut(field);
            draft.caret = Caret::end_of(&text);
            draft.text = text;
            draft.dirty = false;
        }
    }

    /// Drop every MCP draft, pending marker, error and focus. Called on close,
    /// on reopen and when the dialog's save closes it.
    fn reset_mcp_local(&mut self) {
        self.mcp_focus = None;
        if matches!(
            self.focus,
            Some(SettingsFocus::McpPort)
                | Some(SettingsFocus::McpApiKey)
                | Some(SettingsFocus::McpGrantMinutes)
                | Some(SettingsFocus::McpTimeoutSecs)
        ) {
            self.focus = None;
        }
        self.mcp_port_draft.clear();
        self.mcp_port_dirty = false;
        self.mcp_port_error = None;
        self.mcp_port_pending = None;
        self.mcp_port_pending_started = None;
        self.mcp_port_status_baseline.clear();
        self.mcp_api_key_editing = false;
        self.mcp_api_key_draft.clear();
        self.mcp_key_error = None;
        self.mcp_key_pending = None;
        self.mcp_key_pending_started = None;
        self.mcp_key_status_baseline.clear();
        self.mcp_port_caret = Caret::default();
        self.mcp_key_caret = Caret::default();
        for field in [McpField::GrantMinutes, McpField::TimeoutSecs] {
            if let Some(draft) = self.mcp_numeric_draft_mut(field) {
                *draft = McpNumericDraft::default();
            }
        }
        self.mcp_timeout_action_pending = None;
        self.mcp_timeout_action_pending_started = None;
        self.mcp_timeout_action_status_baseline.clear();
        self.mcp_timeout_action_error = None;
    }

    /// Change the active section from a click or navigation key. Leaving the
    /// section blurs every MCP field and drops an unsubmitted key draft (the
    /// dirty port draft is kept so an edit can be resumed).
    pub fn select_tab(&mut self, tab: SettingsTab) {
        self.close_font_menu();
        self.close_choice_menu();
        if self.tab != tab {
            self.mcp_focus = None;
            self.number_focus = None;
            self.cancel_mcp_key_edit();
            self.appearance_styles_focus = false;
            self.appearance_font_focus = false;
            self.language_focus = false;
            self.focus = None;
            self.focus_stops.clear();
        }
        self.tab = tab;
    }

    /// Focus one MCP field from a click or Tab. Focusing the API-key field
    /// opens the masked edit row (keeping any draft already typed).
    pub fn focus_mcp_field(&mut self, field: McpField) {
        // Entering a field places the caret at the end of its existing draft;
        // switching fields keeps each field's own caret / selection.
        if self.mcp_focus != Some(field) {
            match field {
                McpField::Port => self.mcp_port_caret = Caret::end_of(&self.mcp_port_draft),
                McpField::ApiKey => {
                    self.mcp_key_caret = Caret::end_of(self.mcp_api_key_draft.as_str());
                }
                McpField::GrantMinutes | McpField::TimeoutSecs => {
                    if let Some(draft) = self.mcp_numeric_draft_mut(field) {
                        let caret = Caret::end_of(&draft.text);
                        draft.caret = caret;
                    }
                }
            }
        }
        self.mcp_focus = Some(field);
        self.number_focus = None;
        self.focus = Some(match field {
            McpField::Port => SettingsFocus::McpPort,
            McpField::ApiKey => SettingsFocus::McpApiKey,
            McpField::GrantMinutes => SettingsFocus::McpGrantMinutes,
            McpField::TimeoutSecs => SettingsFocus::McpTimeoutSecs,
        });
        if field == McpField::ApiKey {
            self.mcp_api_key_editing = true;
        }
    }

    /// Clear keyboard focus from the MCP fields without discarding drafts.
    pub fn blur_mcp_fields(&mut self) {
        self.mcp_focus = None;
        if matches!(
            self.focus,
            Some(SettingsFocus::McpPort)
                | Some(SettingsFocus::McpApiKey)
                | Some(SettingsFocus::McpGrantMinutes)
                | Some(SettingsFocus::McpTimeoutSecs)
        ) {
            self.focus = None;
        }
    }

    /// Start (or reopen) the explicit `Edit key` / `Set key` flow. A commit in
    /// flight is not disturbed and no stored key is loaded into the buffer.
    pub fn begin_mcp_key_edit(&mut self) {
        if self.mcp_key_pending.is_some() {
            return;
        }
        self.mcp_api_key_editing = true;
        self.mcp_api_key_draft.clear();
        self.mcp_key_caret = Caret::default();
        self.mcp_key_error = None;
        self.mcp_focus = Some(McpField::ApiKey);
        self.focus = Some(SettingsFocus::McpApiKey);
    }

    /// Cancel the API-key edit flow and drop the typed secret. The stored
    /// (projected) key is untouched and an in-flight commit keeps its own copy.
    pub fn cancel_mcp_key_edit(&mut self) {
        if self.mcp_focus == Some(McpField::ApiKey) {
            self.mcp_focus = None;
        }
        if self.focus == Some(SettingsFocus::McpApiKey) {
            self.focus = None;
        }
        self.mcp_api_key_editing = false;
        self.mcp_api_key_draft.clear();
        self.mcp_key_caret = Caret::default();
        self.mcp_key_error = None;
    }

    /// Tab / Shift+Tab inside the MCP fields: cycle through the text fields
    /// (wrapping). With no field focused, Tab focuses the first field and
    /// Shift+Tab the last.
    pub fn tab_mcp(&mut self, shift: bool) {
        let next = match (self.mcp_focus, shift) {
            (None, false) => McpField::Port,
            (None, true) => McpField::TimeoutSecs,
            (Some(field), false) => field.next(),
            (Some(field), true) => field.previous(),
        };
        self.focus_mcp_field(next);
    }

    /// Current text of a local MCP field (`ApiKey` is the typed secret buffer;
    /// rendering must use [`mask_mcp_secret`] instead of painting it).
    pub fn mcp_text(&self, field: McpField) -> &str {
        match field {
            McpField::Port => &self.mcp_port_draft,
            McpField::ApiKey => self.mcp_api_key_draft.as_str(),
            McpField::GrantMinutes | McpField::TimeoutSecs => self
                .mcp_numeric_draft(field)
                .map_or("", |draft| draft.text.as_str()),
        }
    }

    /// Caret + selection state of a local MCP field (char indices, for
    /// rendering the caret / selection wash and for unit tests).
    #[must_use]
    pub fn mcp_caret(&self, field: McpField) -> Caret {
        match field {
            McpField::Port => self.mcp_port_caret,
            McpField::ApiKey => self.mcp_key_caret,
            McpField::GrantMinutes | McpField::TimeoutSecs => self
                .mcp_numeric_draft(field)
                .map_or_else(Caret::default, |draft| draft.caret),
        }
    }

    fn mcp_numeric_draft(&self, field: McpField) -> Option<&McpNumericDraft> {
        match field {
            McpField::GrantMinutes => Some(&self.mcp_grant_minutes),
            McpField::TimeoutSecs => Some(&self.mcp_consent_timeout_secs),
            McpField::Port | McpField::ApiKey => None,
        }
    }

    fn mcp_numeric_draft_mut(&mut self, field: McpField) -> Option<&mut McpNumericDraft> {
        match field {
            McpField::GrantMinutes => Some(&mut self.mcp_grant_minutes),
            McpField::TimeoutSecs => Some(&mut self.mcp_consent_timeout_secs),
            McpField::Port | McpField::ApiKey => None,
        }
    }

    /// Seed one immediate-persist numeric field from the Host projection on a
    /// fresh open cycle (pending/error markers were already cleared).
    fn seed_mcp_numeric_field(&mut self, field: McpField, host_text: &str) {
        let text = host_text.trim().to_owned();
        if let Some(draft) = self.mcp_numeric_draft_mut(field) {
            draft.caret = Caret::end_of(&text);
            draft.text = text;
            draft.dirty = false;
            draft.error = None;
            draft.pending = None;
            draft.pending_draft = None;
            draft.pending_started = None;
            draft.status_baseline.clear();
        }
    }

    /// Whether edits to the field are frozen while its key commit is in
    /// flight (the API-key draft only).
    fn mcp_edit_frozen(&self, field: McpField) -> bool {
        field == McpField::ApiKey && self.mcp_key_pending.is_some()
    }

    /// Whether a local MCP text field has a commit awaiting the Host
    /// projection.
    fn mcp_text_pending(&self, field: McpField) -> bool {
        match field {
            McpField::Port => self.mcp_port_pending.is_some(),
            McpField::ApiKey => self.mcp_key_pending.is_some(),
            McpField::GrantMinutes | McpField::TimeoutSecs => self
                .mcp_numeric_draft(field)
                .is_some_and(|draft| draft.pending.is_some()),
        }
    }

    /// Right-click context-menu capability snapshot for the shared
    /// non-secret MCP text target (port / approval retention / approval
    /// timeout). The menu target is resolved by the focused field.
    #[must_use]
    pub(crate) fn text_menu_caps_port(&self) -> crate::view::text_context_menu::TextMenuCaps {
        let Some(field) = self.mcp_focus.filter(|field| *field != McpField::ApiKey) else {
            return crate::view::text_context_menu::TextMenuCaps::default();
        };
        crate::view::text_context_menu::TextMenuCaps {
            has_selection: self.mcp_caret(field).has_selection(),
            has_text: !self.mcp_text(field).is_empty(),
            editable: !self.mcp_text_pending(field),
            masked: false,
            paste_available: false,
        }
    }

    /// Right-click context-menu capability snapshot for the masked API-key
    /// field. `masked = true` makes the menu disable Cut/Copy so the secret
    /// plaintext can never be placed on the clipboard from the menu.
    #[must_use]
    pub(crate) fn text_menu_caps_api_key(&self) -> crate::view::text_context_menu::TextMenuCaps {
        let focused = self.mcp_focus == Some(McpField::ApiKey);
        crate::view::text_context_menu::TextMenuCaps {
            has_selection: focused && self.mcp_key_caret.has_selection(),
            has_text: !self.mcp_api_key_draft.as_str().is_empty(),
            editable: focused && self.mcp_api_key_editing && self.mcp_key_pending.is_none(),
            masked: true,
            paste_available: false,
        }
    }

    /// Insert typed / pasted / IME-committed text at the focused caret with
    /// field-specific filtering, replacing any selection. Returns `true` when
    /// the buffer changed.
    pub fn append_mcp_text(&mut self, text: &str) -> bool {
        let Some(field) = self.mcp_focus else {
            return false;
        };
        if self.mcp_edit_frozen(field) {
            return false;
        }
        match field {
            McpField::Port => {
                let filtered = filter_mcp_port_input(text);
                if filtered.is_empty() {
                    return false;
                }
                let len = text_edit::char_len(&self.mcp_port_draft);
                self.mcp_port_caret.clamp(&self.mcp_port_draft);
                let selected = self
                    .mcp_port_caret
                    .selected_range()
                    .map_or(0, |(start, end)| end.saturating_sub(start));
                let remaining = MCP_PORT_MAX_LEN.saturating_sub(len.saturating_sub(selected));
                if remaining == 0 {
                    return false;
                }
                let addition: String = filtered.chars().take(remaining).collect();
                if addition.is_empty() {
                    return false;
                }
                if !text_edit::insert(
                    &mut self.mcp_port_draft,
                    &mut self.mcp_port_caret,
                    &addition,
                ) {
                    return false;
                }
                self.mcp_port_dirty = true;
                self.mcp_port_error = None;
                true
            }
            McpField::ApiKey => {
                let filtered = filter_mcp_api_key_input(text);
                if filtered.is_empty() {
                    return false;
                }
                if !text_edit::insert(
                    self.mcp_api_key_draft.text_mut(),
                    &mut self.mcp_key_caret,
                    &filtered,
                ) {
                    return false;
                }
                self.mcp_key_error = None;
                true
            }
            McpField::GrantMinutes | McpField::TimeoutSecs => {
                let filtered = filter_mcp_port_input(text);
                if filtered.is_empty() {
                    return false;
                }
                let Some(draft) = self.mcp_numeric_draft_mut(field) else {
                    return false;
                };
                let len = text_edit::char_len(&draft.text);
                draft.caret.clamp(&draft.text);
                let selected = draft
                    .caret
                    .selected_range()
                    .map_or(0, |(start, end)| end.saturating_sub(start));
                let remaining =
                    MCP_APPROVAL_NUMBER_MAX_LEN.saturating_sub(len.saturating_sub(selected));
                if remaining == 0 {
                    return false;
                }
                let addition: String = filtered.chars().take(remaining).collect();
                if addition.is_empty() {
                    return false;
                }
                if !text_edit::insert(&mut draft.text, &mut draft.caret, &addition) {
                    return false;
                }
                draft.dirty = true;
                draft.error = None;
                true
            }
        }
    }

    /// Backspace the focused field: remove the selection, or the character
    /// before the caret. Returns `true` when something was removed.
    pub fn backspace_mcp(&mut self) -> bool {
        let Some(field) = self.mcp_focus else {
            return false;
        };
        if self.mcp_edit_frozen(field) {
            return false;
        }
        match field {
            McpField::Port => {
                if !text_edit::backspace(&mut self.mcp_port_draft, &mut self.mcp_port_caret) {
                    return false;
                }
                self.mcp_port_dirty = true;
                self.mcp_port_error = None;
                true
            }
            McpField::ApiKey => {
                if !text_edit::backspace(self.mcp_api_key_draft.text_mut(), &mut self.mcp_key_caret)
                {
                    return false;
                }
                self.mcp_key_error = None;
                true
            }
            McpField::GrantMinutes | McpField::TimeoutSecs => {
                let Some(draft) = self.mcp_numeric_draft_mut(field) else {
                    return false;
                };
                if !text_edit::backspace(&mut draft.text, &mut draft.caret) {
                    return false;
                }
                draft.dirty = true;
                draft.error = None;
                true
            }
        }
    }

    /// Delete forward in the focused field (selection first). Returns `true`
    /// when something was removed.
    pub fn delete_mcp(&mut self) -> bool {
        let Some(field) = self.mcp_focus else {
            return false;
        };
        if self.mcp_edit_frozen(field) {
            return false;
        }
        match field {
            McpField::Port => {
                if !text_edit::delete(&mut self.mcp_port_draft, &mut self.mcp_port_caret) {
                    return false;
                }
                self.mcp_port_dirty = true;
                self.mcp_port_error = None;
                true
            }
            McpField::ApiKey => {
                if !text_edit::delete(self.mcp_api_key_draft.text_mut(), &mut self.mcp_key_caret) {
                    return false;
                }
                self.mcp_key_error = None;
                true
            }
            McpField::GrantMinutes | McpField::TimeoutSecs => {
                let Some(draft) = self.mcp_numeric_draft_mut(field) else {
                    return false;
                };
                if !text_edit::delete(&mut draft.text, &mut draft.caret) {
                    return false;
                }
                draft.dirty = true;
                draft.error = None;
                true
            }
        }
    }

    /// Move the focused field's caret (Left/Right/Home/End/word jumps); with
    /// `extend` (Shift held) the selection anchor is kept. Returns `true` when
    /// the caret or selection changed.
    pub fn move_mcp_caret(&mut self, motion: Motion, extend: bool) -> bool {
        match self.mcp_focus {
            Some(McpField::Port) => text_edit::move_caret(
                &self.mcp_port_draft,
                &mut self.mcp_port_caret,
                motion,
                extend,
            ),
            Some(McpField::ApiKey) => text_edit::move_caret(
                self.mcp_api_key_draft.as_str(),
                &mut self.mcp_key_caret,
                motion,
                extend,
            ),
            Some(field @ (McpField::GrantMinutes | McpField::TimeoutSecs)) => {
                let Some(draft) = self.mcp_numeric_draft_mut(field) else {
                    return false;
                };
                let text = draft.text.clone();
                text_edit::move_caret(&text, &mut draft.caret, motion, extend)
            }
            None => false,
        }
    }

    /// Select all text in the focused field (Ctrl+A).
    pub fn select_all_mcp(&mut self) -> bool {
        match self.mcp_focus {
            Some(McpField::Port) => {
                text_edit::select_all(&self.mcp_port_draft, &mut self.mcp_port_caret)
            }
            Some(McpField::ApiKey) => {
                text_edit::select_all(self.mcp_api_key_draft.as_str(), &mut self.mcp_key_caret)
            }
            Some(field @ (McpField::GrantMinutes | McpField::TimeoutSecs)) => {
                let Some(draft) = self.mcp_numeric_draft_mut(field) else {
                    return false;
                };
                let text = draft.text.clone();
                text_edit::select_all(&text, &mut draft.caret)
            }
            None => false,
        }
    }

    /// Selected text of the focused field (Ctrl+C). The API-key selection is
    /// the raw secret the user explicitly selected (never the stored key).
    #[must_use]
    pub fn copy_mcp_selection(&self) -> Option<String> {
        match self.mcp_focus? {
            McpField::Port => self
                .mcp_port_caret
                .selection(&self.mcp_port_draft)
                .map(str::to_owned),
            McpField::ApiKey => self
                .mcp_key_caret
                .selection(self.mcp_api_key_draft.as_str())
                .map(str::to_owned),
            field @ (McpField::GrantMinutes | McpField::TimeoutSecs) => {
                let draft = self.mcp_numeric_draft(field)?;
                draft.caret.selection(&draft.text).map(str::to_owned)
            }
        }
    }

    /// Cut the focused field's selection (Ctrl+X): returns the removed text.
    pub fn cut_mcp_selection(&mut self) -> Option<String> {
        let field = self.mcp_focus?;
        if self.mcp_edit_frozen(field) {
            return None;
        }
        match field {
            McpField::Port => {
                let cut = text_edit::cut(&mut self.mcp_port_draft, &mut self.mcp_port_caret)?;
                self.mcp_port_dirty = true;
                self.mcp_port_error = None;
                Some(cut)
            }
            McpField::ApiKey => {
                let cut =
                    text_edit::cut(self.mcp_api_key_draft.text_mut(), &mut self.mcp_key_caret)?;
                self.mcp_key_error = None;
                Some(cut)
            }
            McpField::GrantMinutes | McpField::TimeoutSecs => {
                let draft = self.mcp_numeric_draft_mut(field)?;
                let cut = text_edit::cut(&mut draft.text, &mut draft.caret)?;
                draft.dirty = true;
                draft.error = None;
                Some(cut)
            }
        }
    }

    /// Validate and commit the port draft. Returns the Host edit only for a
    /// valid 1–65535 port; empty/invalid drafts keep their inline Chinese error
    /// and emit nothing. The pending marker is resolved by a matching
    /// projection (or a worker error/timeout), never optimistically.
    pub fn commit_mcp_port(&mut self, now: Instant, status_baseline: &str) -> Option<SettingsEdit> {
        match validate_mcp_port(&self.mcp_port_draft) {
            Ok(canonical) => {
                self.mcp_port_error = None;
                self.mcp_port_dirty = true;
                if self.mcp_port_pending.as_deref() == Some(canonical.as_str()) {
                    return None;
                }
                self.mcp_port_pending = Some(canonical.clone());
                self.mcp_port_pending_started = Some(now);
                self.mcp_port_status_baseline = status_baseline.trim().to_owned();
                Some(SettingsEdit::McpSetPort(canonical))
            }
            Err(message) => {
                self.mcp_port_error = Some(message.to_owned());
                None
            }
        }
    }

    /// Validate and commit the approval-retention draft (minutes, 1–1440).
    /// Empty / non-numeric / out-of-range drafts keep their inline error and
    /// emit nothing. A valid canonical decimal is sent via
    /// `update_mcp_control_grant_minutes` and waits for the projection echo.
    pub fn commit_mcp_control_grant_minutes(
        &mut self,
        now: Instant,
        status_baseline: &str,
    ) -> Option<SettingsEdit> {
        self.commit_mcp_numeric_field(
            McpField::GrantMinutes,
            now,
            status_baseline,
            validate_mcp_control_grant_minutes,
        )
    }

    /// Validate and commit the approval-timeout draft (seconds, 1–3600).
    /// Empty / non-numeric / out-of-range drafts keep their inline error and
    /// emit nothing. A valid canonical decimal is sent via
    /// `update_mcp_consent_timeout_secs` and waits for the projection echo.
    pub fn commit_mcp_consent_timeout_secs(
        &mut self,
        now: Instant,
        status_baseline: &str,
    ) -> Option<SettingsEdit> {
        self.commit_mcp_numeric_field(
            McpField::TimeoutSecs,
            now,
            status_baseline,
            validate_mcp_consent_timeout_secs,
        )
    }

    fn commit_mcp_numeric_field(
        &mut self,
        field: McpField,
        now: Instant,
        status_baseline: &str,
        validate: fn(&str) -> Result<String, &'static str>,
    ) -> Option<SettingsEdit> {
        let text = self.mcp_text(field).to_owned();
        match validate(&text) {
            Ok(canonical) => {
                let edit = match field {
                    McpField::GrantMinutes => {
                        SettingsEdit::McpControlGrantMinutes(canonical.clone())
                    }
                    McpField::TimeoutSecs => SettingsEdit::McpConsentTimeoutSecs(canonical.clone()),
                    McpField::Port | McpField::ApiKey => return None,
                };
                let draft = self.mcp_numeric_draft_mut(field)?;
                draft.error = None;
                draft.dirty = true;
                if draft.pending.as_deref() == Some(canonical.as_str()) {
                    return None;
                }
                draft.pending = Some(canonical);
                draft.pending_draft = Some(text.trim().to_owned());
                draft.pending_started = Some(now);
                draft.status_baseline = status_baseline.trim().to_owned();
                Some(edit)
            }
            Err(message) => {
                if let Some(draft) = self.mcp_numeric_draft_mut(field) {
                    draft.error = Some(message.to_owned());
                }
                None
            }
        }
    }

    /// Arm the pending echo guard for `set_mcp_consent_timeout_allow` before
    /// the Host call is dispatched. The dropdown selection itself still comes
    /// only from `settings_mcp_consent_timeout_allow`.
    pub fn begin_mcp_timeout_action_commit(
        &mut self,
        value: bool,
        now: Instant,
        status_baseline: &str,
    ) {
        self.mcp_timeout_action_pending = Some(value);
        self.mcp_timeout_action_pending_started = Some(now);
        self.mcp_timeout_action_status_baseline = status_baseline.trim().to_owned();
        self.mcp_timeout_action_error = None;
    }

    /// Validate and commit the typed API key. Empty input is rejected locally
    /// (never silently clears the stored key); a valid key is trimmed exactly
    /// like the Host's `set_mcp_api_key`.
    pub fn commit_mcp_api_key(
        &mut self,
        now: Instant,
        status_baseline: &str,
    ) -> Option<SettingsEdit> {
        if self.mcp_key_pending.is_some() {
            return None;
        }
        match validate_mcp_api_key(self.mcp_api_key_draft.as_str()) {
            Ok(trimmed) => {
                self.mcp_key_error = None;
                self.mcp_api_key_editing = true;
                self.mcp_key_pending = Some(McpKeyPending::Set(McpSecret::new(trimmed.clone())));
                self.mcp_key_pending_started = Some(now);
                self.mcp_key_status_baseline = status_baseline.trim().to_owned();
                Some(SettingsEdit::McpSetApiKey(McpSecret::new(trimmed)))
            }
            Err(message) => {
                self.mcp_key_error = Some(message.to_owned());
                None
            }
        }
    }

    /// Explicitly clear the stored API key via `update_mcp_api_key([""])`
    /// (the Host trims and empty clears). Any typed draft is discarded first.
    pub fn clear_mcp_api_key(
        &mut self,
        now: Instant,
        status_baseline: &str,
    ) -> Option<SettingsEdit> {
        if self.mcp_key_pending.is_some() {
            return None;
        }
        self.cancel_mcp_key_edit();
        self.mcp_key_pending = Some(McpKeyPending::Clear);
        self.mcp_key_pending_started = Some(now);
        self.mcp_key_status_baseline = status_baseline.trim().to_owned();
        Some(SettingsEdit::McpClearApiKey)
    }

    /// `Generate key` replaces the stored key through the Host; discard any
    /// local edit/pending marker so it cannot race the generated projection.
    pub fn on_mcp_generate_key(&mut self) {
        self.mcp_key_pending = None;
        self.mcp_key_pending_started = None;
        self.mcp_key_error = None;
        self.mcp_api_key_editing = false;
        self.mcp_api_key_draft.clear();
        self.mcp_key_caret = Caret::default();
        if self.mcp_focus == Some(McpField::ApiKey) {
            self.mcp_focus = None;
        }
    }

    /// Resolve an in-flight port/key commit from the worker's failure status
    /// text (`"<method>: <error>"`). An identical stale status (baseline) and
    /// unrelated methods are ignored.
    pub fn observe_status(&mut self, status_text: &str) {
        let trimmed = status_text.trim();
        if self.mcp_port_pending.is_some() && trimmed != self.mcp_port_status_baseline.trim() {
            if let Some(detail) = mcp_status_error_detail(trimmed, "update_mcp_port") {
                self.mcp_port_pending = None;
                self.mcp_port_pending_started = None;
                self.mcp_port_status_baseline = trimmed.to_owned();
                self.mcp_port_error = Some(mcp_commit_error("Could not save the port", &detail));
            }
        }
        if self.mcp_key_pending.is_some() && trimmed != self.mcp_key_status_baseline.trim() {
            if let Some(detail) = mcp_status_error_detail(trimmed, "update_mcp_api_key") {
                let label = match self.mcp_key_pending {
                    Some(McpKeyPending::Clear) => "Could not clear the key",
                    _ => "Could not save the key",
                };
                self.mcp_key_pending = None;
                self.mcp_key_pending_started = None;
                self.mcp_key_status_baseline = trimmed.to_owned();
                self.mcp_key_error = Some(mcp_commit_error(label, &detail));
            }
        }
        self.observe_mcp_numeric_status(
            McpField::GrantMinutes,
            trimmed,
            "update_mcp_control_grant_minutes",
            "Could not save approval retention",
        );
        self.observe_mcp_numeric_status(
            McpField::TimeoutSecs,
            trimmed,
            "update_mcp_consent_timeout_secs",
            "Could not save approval timeout",
        );
        if self.mcp_timeout_action_pending.is_some()
            && trimmed != self.mcp_timeout_action_status_baseline.trim()
        {
            if let Some(detail) = mcp_status_error_detail(trimmed, "set_mcp_consent_timeout_allow")
            {
                self.mcp_timeout_action_pending = None;
                self.mcp_timeout_action_pending_started = None;
                self.mcp_timeout_action_status_baseline = trimmed.to_owned();
                self.mcp_timeout_action_error = Some(mcp_commit_error(
                    "Could not save the timeout action",
                    &detail,
                ));
            }
        }
    }

    fn observe_mcp_numeric_status(
        &mut self,
        field: McpField,
        status_text: &str,
        method: &str,
        error_label: &'static str,
    ) {
        let Some(draft) = self.mcp_numeric_draft_mut(field) else {
            return;
        };
        if draft.pending.is_some() && status_text != draft.status_baseline.trim() {
            if let Some(detail) = mcp_status_error_detail(status_text, method) {
                draft.pending = None;
                draft.pending_draft = None;
                draft.pending_started = None;
                draft.status_baseline = status_text.trim().to_owned();
                draft.error = Some(mcp_commit_error(error_label, &detail));
            }
        }
    }

    /// Projection-driven MCP draft/pending sync. Called from `sync_at`, the
    /// overlay render and the key handler so a timeout is observed even when
    /// no new projection arrives.
    pub fn sync_mcp_at(&mut self, view: &SettingsView, now: Instant) {
        let host_port = view.mcp_port_text.trim().to_owned();

        // --- Port: resolve pending, expire, then adopt when safe -------------
        if let Some(sent) = self.mcp_port_pending.clone() {
            if host_port == sent {
                self.mcp_port_pending = None;
                self.mcp_port_pending_started = None;
                self.mcp_port_error = None;
                if self.mcp_port_draft.trim() == sent {
                    self.mcp_port_dirty = false;
                    self.mcp_port_draft = host_port.clone();
                    self.mcp_port_caret = Caret::end_of(&self.mcp_port_draft);
                }
            } else if self
                .mcp_port_pending_started
                .is_some_and(|started| now.saturating_duration_since(started) >= MCP_COMMIT_TIMEOUT)
            {
                self.mcp_port_pending = None;
                self.mcp_port_pending_started = None;
                self.mcp_port_error =
                    Some(settings_tr("Saving the port timed out. Try again.").to_owned());
            }
        }
        if self.mcp_port_pending.is_none() {
            if self.mcp_focus != Some(McpField::Port) && !self.mcp_port_dirty {
                // Clean and unfocused: the Host is authoritative.
                self.mcp_port_draft = host_port.clone();
                self.mcp_port_caret = Caret::end_of(&self.mcp_port_draft);
            } else if self.mcp_port_dirty && self.mcp_port_draft.trim() == host_port {
                // Late echo after a timeout (or a draft that already equals the
                // Host value): settle without clobbering the buffer.
                self.mcp_port_dirty = false;
                self.mcp_port_draft = host_port.clone();
                self.mcp_port_caret = Caret::end_of(&self.mcp_port_draft);
                if self.mcp_port_error.as_deref()
                    == Some(settings_tr("Saving the port timed out. Try again."))
                {
                    self.mcp_port_error = None;
                }
            }
        }

        // --- API key: only a matching projection resolves a commit ----------
        if let Some(pending) = self.mcp_key_pending.clone() {
            let host_key = view.mcp_api_key_text.trim();
            let resolved = match &pending {
                McpKeyPending::Set(sent) => host_key == sent.as_str(),
                McpKeyPending::Clear => host_key.is_empty(),
            };
            if resolved {
                self.mcp_key_pending = None;
                self.mcp_key_pending_started = None;
                self.mcp_key_error = None;
                self.mcp_api_key_editing = false;
                self.mcp_api_key_draft.clear();
                self.mcp_key_caret = Caret::default();
                if self.mcp_focus == Some(McpField::ApiKey) {
                    self.mcp_focus = None;
                }
            } else if self
                .mcp_key_pending_started
                .is_some_and(|started| now.saturating_duration_since(started) >= MCP_COMMIT_TIMEOUT)
            {
                self.mcp_key_pending = None;
                self.mcp_key_pending_started = None;
                self.mcp_key_error = Some(match pending {
                    McpKeyPending::Set(_) => {
                        settings_tr("Saving the key timed out. Try again.").to_owned()
                    }
                    McpKeyPending::Clear => {
                        settings_tr("Clearing the key timed out. Try again.").to_owned()
                    }
                });
            }
        }

        // --- Approval retention / timeout: echo or error resolves pending ---
        let host_grant = view.mcp_control_grant_minutes_text.trim().to_owned();
        let host_timeout = view.mcp_consent_timeout_secs_text.trim().to_owned();
        self.sync_mcp_numeric_field(McpField::GrantMinutes, &host_grant, now);
        self.sync_mcp_numeric_field(McpField::TimeoutSecs, &host_timeout, now);

        // --- On timeout: the projected bool resolves the pending echo --------
        if let Some(sent) = self.mcp_timeout_action_pending {
            if view.mcp_consent_timeout_allow == sent {
                self.mcp_timeout_action_pending = None;
                self.mcp_timeout_action_pending_started = None;
                self.mcp_timeout_action_error = None;
            } else if self
                .mcp_timeout_action_pending_started
                .is_some_and(|started| now.saturating_duration_since(started) >= MCP_COMMIT_TIMEOUT)
            {
                self.mcp_timeout_action_pending = None;
                self.mcp_timeout_action_pending_started = None;
                self.mcp_timeout_action_error =
                    Some(settings_tr("Saving the timeout action timed out. Try again.").to_owned());
            }
        }
    }

    fn sync_mcp_numeric_field(&mut self, field: McpField, host_text: &str, now: Instant) {
        let timeout_message = match field {
            McpField::GrantMinutes => {
                settings_tr("Saving the approval retention timed out. Try again.")
            }
            McpField::TimeoutSecs => {
                settings_tr("Saving the approval timeout timed out. Try again.")
            }
            McpField::Port | McpField::ApiKey => return,
        };
        let host = host_text.trim().to_owned();
        let focused = self.mcp_focus == Some(field);
        let Some(draft) = self.mcp_numeric_draft_mut(field) else {
            return;
        };
        if let Some(sent) = draft.pending.clone() {
            if host == sent {
                let unchanged = draft.pending_draft.as_deref() == Some(draft.text.trim());
                draft.pending = None;
                draft.pending_draft = None;
                draft.pending_started = None;
                draft.error = None;
                if unchanged || draft.text.trim() == sent {
                    draft.dirty = false;
                    draft.text = host.clone();
                    let caret = Caret::end_of(&draft.text);
                    draft.caret = caret;
                }
            } else if draft
                .pending_started
                .is_some_and(|started| now.saturating_duration_since(started) >= MCP_COMMIT_TIMEOUT)
            {
                draft.pending = None;
                draft.pending_draft = None;
                draft.pending_started = None;
                draft.error = Some(timeout_message.to_owned());
            }
        }
        if draft.pending.is_none() {
            if !focused && !draft.dirty {
                // Clean and unfocused: the Host is authoritative.
                draft.text = host.clone();
                let caret = Caret::end_of(&draft.text);
                draft.caret = caret;
            } else if draft.dirty && draft.text.trim() == host {
                // Late echo after a timeout (or a draft that already equals the
                // Host value): settle without clobbering the buffer.
                draft.dirty = false;
                draft.text = host;
                let caret = Caret::end_of(&draft.text);
                draft.caret = caret;
                if draft.error.as_deref() == Some(timeout_message) {
                    draft.error = None;
                }
            }
        }
    }

    // --- Dropdown select menus ---------------------------------------------

    /// Open the dropdown of `stop` with the localized Host-projected options.
    /// `selected` is the Host-projected option index used for the initial
    /// highlight; the committed value is never changed locally.
    pub fn open_choice_menu(
        &mut self,
        stop: SettingsFocus,
        selected: i32,
        options: &[(String, i32)],
    ) {
        self.close_font_menu();
        self.close_choice_menu();
        if options.is_empty() {
            return;
        }
        self.choice_menu_open = Some(stop);
        self.choice_menu_options = options.to_vec();
        self.choice_menu_highlight = if options.iter().any(|(_, index)| *index == selected) {
            selected
        } else {
            options[0].1
        };
        if stop == SettingsFocus::Language {
            self.language_focus_index = self.choice_menu_highlight;
        }
        if let Some(position) = self.choice_menu_highlight_position() {
            self.choice_menu_scroll.scroll_to_item(position);
        }
    }

    /// Close the open dropdown (Esc / outside click / choice / tab change).
    pub fn close_choice_menu(&mut self) {
        if self.choice_menu_open == Some(SettingsFocus::Language) {
            self.language_focus_index = self.language_index;
        }
        self.choice_menu_open = None;
        self.choice_menu_options.clear();
        self.choice_menu_highlight = 0;
    }

    fn choice_menu_highlight_position(&self) -> Option<usize> {
        let highlight = self.choice_menu_highlight;
        self.choice_menu_options
            .iter()
            .position(|(_, index)| *index == highlight)
    }

    /// Move the dropdown highlight by `delta` (wrap-around). Only local
    /// highlight state changes; the Host-projected value is untouched.
    pub fn step_choice_menu_highlight(&mut self, delta: i32) {
        if self.choice_menu_open.is_none() {
            return;
        }
        let count = self.choice_menu_options.len();
        if count == 0 {
            return;
        }
        let current = self.choice_menu_highlight_position().unwrap_or(0);
        let count_i32 = i32::try_from(count).unwrap_or(i32::MAX);
        let next = (i32::try_from(current).unwrap_or(0) + delta).rem_euclid(count_i32) as usize;
        if let Some((_, index)) = self.choice_menu_options.get(next) {
            self.choice_menu_highlight = *index;
            if self.choice_menu_open == Some(SettingsFocus::Language) {
                self.language_focus_index = *index;
            }
            self.choice_menu_scroll.scroll_to_item(next);
        }
    }

    /// Host option index currently highlighted by the open dropdown.
    #[must_use]
    pub fn choice_menu_highlight_value(&self) -> Option<i32> {
        self.choice_menu_options
            .iter()
            .find(|(_, index)| *index == self.choice_menu_highlight)
            .map(|(_, index)| *index)
    }

    // --- Numeric free-text fields ------------------------------------------

    fn number_draft(&self, field: SettingsNumberField) -> &SettingsNumberDraft {
        &self.number_drafts[field.index()]
    }

    fn number_draft_mut(&mut self, field: SettingsNumberField) -> &mut SettingsNumberDraft {
        &mut self.number_drafts[field.index()]
    }

    /// Local text of a numeric field (for rendering and tests).
    #[must_use]
    pub fn number_text(&self, field: SettingsNumberField) -> &str {
        &self.number_draft(field).text
    }

    /// Caret + selection state of a numeric field.
    #[must_use]
    pub fn number_caret(&self, field: SettingsNumberField) -> Caret {
        self.number_draft(field).caret
    }

    /// Whether the local numeric draft currently satisfies the Host range.
    #[must_use]
    pub fn number_valid(&self, field: SettingsNumberField) -> bool {
        field.valid_text(self.number_text(field))
    }

    /// Focus one numeric field from a click or Tab; entering a different field
    /// places the caret at the end of its current draft.
    pub fn focus_number_field(&mut self, field: SettingsNumberField) {
        if self.number_focus != Some(field) {
            let caret = Caret::end_of(&self.number_drafts[field.index()].text);
            self.number_draft_mut(field).caret = caret;
        }
        self.mcp_focus = None;
        self.number_focus = Some(field);
        self.focus = Some(field.focus_stop());
    }

    /// Clear every numeric local draft (close / reopen).
    fn reset_number_drafts(&mut self) {
        for field in SettingsNumberField::ALL {
            let draft = self.number_draft_mut(field);
            draft.text.clear();
            draft.caret = Caret::default();
            draft.dirty = false;
        }
        if self.number_focus.is_some() {
            self.number_focus = None;
        }
    }

    /// Reset the Terminal scrollback drafts after the Host loaded defaults;
    /// the next projection seed fills both buffers again.
    pub fn reset_terminal_number_drafts(&mut self) {
        for field in [
            SettingsNumberField::ScrollbackLines,
            SettingsNumberField::ScrollbackMaxCells,
        ] {
            self.number_draft_mut(field).dirty = false;
        }
        self.number_focus = None;
        if matches!(
            self.focus,
            Some(SettingsFocus::ScrollbackLines) | Some(SettingsFocus::ScrollbackMaxCells)
        ) {
            self.focus = None;
        }
    }

    /// First numeric draft outside the Host-accepted range (empty or
    /// out-of-range). Save is blocked so an invalid local value is never
    /// silently replaced by an older Host draft.
    #[must_use]
    pub fn invalid_number_field(&self) -> Option<SettingsNumberField> {
        SettingsNumberField::ALL
            .into_iter()
            .find(|field| !field.valid_text(&self.number_draft(*field).text))
    }

    /// Move focus to the first invalid numeric field for the Save guard:
    /// switch to its owning tab (Appearance for font size, Terminal for the
    /// scrollback limits) and focus the field so its inline error is visible.
    pub fn focus_first_invalid_number(&mut self) -> Option<SettingsNumberField> {
        let field = self.invalid_number_field()?;
        let tab = match field {
            SettingsNumberField::FontSize => SettingsTab::Appearance,
            SettingsNumberField::ScrollbackLines | SettingsNumberField::ScrollbackMaxCells => {
                SettingsTab::Terminal
            }
        };
        self.select_tab(tab);
        self.set_settings_focus(Some(field.focus_stop()));
        Some(field)
    }

    /// Adopt Host-projected numeric drafts whenever the local field is clean
    /// and unfocused; a dirty/focused draft survives projection refreshes.
    fn sync_numbers(&mut self, view: &SettingsView) {
        for field in SettingsNumberField::ALL {
            let host = field.host_text(view).trim().to_owned();
            let focused = self.number_focus == Some(field);
            let draft = self.number_draft_mut(field);
            if draft.dirty && field.valid_text(&draft.text) && draft.text.trim() == host {
                draft.dirty = false;
            }
            if !focused && !draft.dirty && draft.text != host {
                draft.text = host;
                draft.caret = Caret::end_of(&draft.text);
            }
        }
    }

    /// Insert typed / pasted / IME-committed digits at the focused numeric
    /// field's caret (replacing a selection), capped at `NUMBER_INPUT_MAX_LEN`.
    pub fn append_number_text(&mut self, text: &str) -> bool {
        let Some(field) = self.number_focus else {
            return false;
        };
        let filtered: String = text.chars().filter(|ch| ch.is_ascii_digit()).collect();
        if filtered.is_empty() {
            return false;
        }
        let draft = self.number_draft_mut(field);
        let len = text_edit::char_len(&draft.text);
        draft.caret.clamp(&draft.text);
        let selected = draft
            .caret
            .selected_range()
            .map_or(0, |(start, end)| end.saturating_sub(start));
        let remaining = NUMBER_INPUT_MAX_LEN.saturating_sub(len.saturating_sub(selected));
        if remaining == 0 {
            return false;
        }
        let addition: String = filtered.chars().take(remaining).collect();
        if addition.is_empty() {
            return false;
        }
        if !text_edit::insert(&mut draft.text, &mut draft.caret, &addition) {
            return false;
        }
        draft.dirty = true;
        true
    }

    /// Backspace in the focused numeric field (selection first).
    pub fn backspace_number(&mut self) -> bool {
        let Some(field) = self.number_focus else {
            return false;
        };
        let draft = self.number_draft_mut(field);
        if !text_edit::backspace(&mut draft.text, &mut draft.caret) {
            return false;
        }
        draft.dirty = true;
        true
    }

    /// Delete forward in the focused numeric field (selection first).
    pub fn delete_number(&mut self) -> bool {
        let Some(field) = self.number_focus else {
            return false;
        };
        let draft = self.number_draft_mut(field);
        if !text_edit::delete(&mut draft.text, &mut draft.caret) {
            return false;
        }
        draft.dirty = true;
        true
    }

    /// Move the focused numeric field's caret (with optional selection extend).
    pub fn move_number_caret(&mut self, motion: Motion, extend: bool) -> bool {
        let Some(field) = self.number_focus else {
            return false;
        };
        let draft = self.number_draft_mut(field);
        text_edit::move_caret(&draft.text, &mut draft.caret, motion, extend)
    }

    /// Select the focused numeric field's whole text (Ctrl+A).
    pub fn select_all_number(&mut self) -> bool {
        let Some(field) = self.number_focus else {
            return false;
        };
        let draft = self.number_draft_mut(field);
        text_edit::select_all(&draft.text, &mut draft.caret)
    }

    /// Selected text of the focused numeric field (Ctrl+C).
    #[must_use]
    pub fn copy_number_selection(&self) -> Option<String> {
        let field = self.number_focus?;
        self.number_draft(field)
            .caret
            .selection(&self.number_draft(field).text)
            .map(str::to_owned)
    }

    /// Cut the focused numeric field's selection (Ctrl+X).
    pub fn cut_number_selection(&mut self) -> Option<String> {
        let field = self.number_focus?;
        let draft = self.number_draft_mut(field);
        let cut = text_edit::cut(&mut draft.text, &mut draft.caret)?;
        draft.dirty = true;
        Some(cut)
    }
}

// ---------------------------------------------------------------------------
// Small pure helpers
// ---------------------------------------------------------------------------

/// Convert a projected sRGB triple into a GPUI colour.
fn rgba_from_rgb(color: [u8; 3]) -> Rgba {
    Rgba {
        r: f32::from(color[0]) / 255.0,
        g: f32::from(color[1]) / 255.0,
        b: f32::from(color[2]) / 255.0,
        a: 1.0,
    }
}

/// Whether a focused Settings row is a select/dropdown control.
fn is_choice_stop(stop: SettingsFocus) -> bool {
    matches!(
        stop,
        SettingsFocus::Language
            | SettingsFocus::AppearanceMode
            | SettingsFocus::MiddleClick
            | SettingsFocus::RightClick
            | SettingsFocus::MultiLinePaste
            | SettingsFocus::WideLineMode
            | SettingsFocus::SftpConflict
            | SettingsFocus::SftpEditor
            | SettingsFocus::McpListen
            | SettingsFocus::McpTimeoutAction
    )
}

/// Localized `(label, Host index)` options for a Settings dropdown. Menu
/// ordering and the numeric Host index come from the projection/Host schema;
/// nothing here changes a setting.
fn settings_choice_options(stop: SettingsFocus, view: &SettingsView) -> Option<Vec<(String, i32)>> {
    let static_options = |options: &[(&'static str, i32)]| -> Vec<(String, i32)> {
        options
            .iter()
            .copied()
            .map(|(label, index)| (settings_tr(label).to_owned(), index))
            .collect()
    };
    let options: Vec<(String, i32)> = match stop {
        SettingsFocus::Language => language::LANGUAGE_OPTIONS
            .iter()
            .copied()
            .map(|(label, index)| (settings_tr(label).to_owned(), index))
            .collect(),
        SettingsFocus::AppearanceMode => {
            static_options(&[("System", 0), ("Light", 1), ("Dark", 2)])
        }
        SettingsFocus::MiddleClick => static_options(&[("Paste", 0), ("Do nothing", 1)]),
        SettingsFocus::RightClick => {
            static_options(&[("Context menu", 0), ("Paste", 1), ("Do nothing", 2)])
        }
        SettingsFocus::MultiLinePaste => static_options(&[("Ask", 0), ("Paste", 1), ("Block", 2)]),
        SettingsFocus::WideLineMode => static_options(&[("Truncate", 0), ("Wrap", 1)]),
        SettingsFocus::SftpConflict => {
            static_options(&[("Ask", 0), ("Replace", 1), ("Skip", 2), ("Stop", 3)])
        }
        SettingsFocus::SftpEditor => view
            .sftp_editor_options
            .iter()
            .enumerate()
            .map(|(index, label)| (label.clone(), i32::try_from(index).unwrap_or(i32::MAX)))
            .collect(),
        SettingsFocus::McpListen => static_options(&[("Local", 0), ("LAN", 1)]),
        SettingsFocus::McpTimeoutAction => static_options(&[("Deny", 0), ("Allow", 1)]),
        _ => return None,
    };
    Some(options)
}

/// Host-projected selected option index of a dropdown stop.
fn choice_selected_index(stop: SettingsFocus, view: &SettingsView) -> i32 {
    match stop {
        SettingsFocus::Language => language::preference_index(&view.language_text),
        SettingsFocus::AppearanceMode => view.appearance_mode_index,
        SettingsFocus::MiddleClick => view.middle_click_index,
        SettingsFocus::RightClick => view.right_click_index,
        SettingsFocus::MultiLinePaste => view.multi_line_paste_index,
        SettingsFocus::WideLineMode => view.wide_line_mode_index,
        SettingsFocus::SftpConflict => view.sftp_conflict_index,
        SettingsFocus::SftpEditor => view.sftp_editor_index,
        SettingsFocus::McpListen => {
            if view.mcp_listen_lan {
                1
            } else {
                0
            }
        }
        SettingsFocus::McpTimeoutAction => i32::from(view.mcp_consent_timeout_allow),
        _ => 0,
    }
}

/// Host edit dispatched when a dropdown option is chosen.
fn choice_menu_edit(stop: SettingsFocus, index: i32) -> Option<SettingsEdit> {
    match stop {
        SettingsFocus::Language => Some(SettingsEdit::SetLanguage(index)),
        SettingsFocus::AppearanceMode => Some(SettingsEdit::AppearanceMode(index)),
        SettingsFocus::MiddleClick => Some(SettingsEdit::TerminalMiddleClick(index)),
        SettingsFocus::RightClick => Some(SettingsEdit::TerminalRightClick(index)),
        SettingsFocus::MultiLinePaste => Some(SettingsEdit::TerminalMultiLinePaste(index)),
        SettingsFocus::WideLineMode => Some(SettingsEdit::TerminalWideLineMode(index)),
        SettingsFocus::SftpConflict => Some(SettingsEdit::SftpConflictAction(index)),
        SettingsFocus::SftpEditor => Some(SettingsEdit::SftpExternalEditor(index)),
        SettingsFocus::McpListen => Some(SettingsEdit::McpListenLan(index == 1)),
        SettingsFocus::McpTimeoutAction => Some(SettingsEdit::McpConsentTimeoutAllow(index == 1)),
        _ => None,
    }
}

/// Validate a numeric draft against the Host-accepted range and return the
/// matching existing Host draft edit; invalid text never reaches the Host.
fn number_field_edit(field: SettingsNumberField, text: &str) -> Option<SettingsEdit> {
    if !field.valid_text(text) {
        return None;
    }
    let text = text.trim().to_owned();
    Some(match field {
        SettingsNumberField::FontSize => SettingsEdit::FontSize(text),
        SettingsNumberField::ScrollbackLines => SettingsEdit::ScrollbackLines(text),
        SettingsNumberField::ScrollbackMaxCells => SettingsEdit::ScrollbackMaxCells(text),
    })
}

/// Concise inline validation message for an empty/out-of-range numeric field.
fn number_field_error(field: SettingsNumberField, text: &str) -> Option<String> {
    if field.valid_text(text) {
        return None;
    }
    let message = match field {
        SettingsNumberField::FontSize => settings_tr("Enter a whole number from 6 to 72."),
        SettingsNumberField::ScrollbackLines => {
            settings_tr("Enter a whole number from 100 to 1,000,000.")
        }
        SettingsNumberField::ScrollbackMaxCells => {
            settings_tr("Enter a whole number from 100,000 to 100,000,000.")
        }
    };
    Some(message.to_owned())
}

/// Indices of the Host font options matching `query` (case-insensitive
/// substring of the full Host label — a custom font's absolute path — or of
/// its short display label). Empty query returns every option in Host order.
fn filtered_font_option_indices(options: &[String], query: &str) -> Vec<usize> {
    let needle = query.trim().to_lowercase();
    options
        .iter()
        .enumerate()
        .filter(|(_, label)| {
            needle.is_empty()
                || label.to_lowercase().contains(&needle)
                || font_chip_display_label(label)
                    .to_lowercase()
                    .contains(&needle)
        })
        .map(|(index, _)| index)
        .collect()
}

/// Display label for an accent swatch index (`APP_ACCENT_IDS` order).
fn accent_label(index: i32) -> &'static str {
    match index {
        0 => "Follow system",
        1 => "Blue",
        2 => "Teal",
        3 => "Purple",
        4 => "Green",
        5 => "Orange",
        6 => "Magenta",
        _ => "Custom",
    }
}

/// Display label for the Host language preference
/// (`system` / `zh-CN` / `en-US`).
#[cfg(test)]
fn language_label(value: &str) -> String {
    match value.trim().to_ascii_lowercase().as_str() {
        "" | "system" => "System default".to_owned(),
        "zh-cn" | "zh" | "zh-hans" => "简体中文 (zh-CN)".to_owned(),
        "en-us" | "en" => "English (en-US)".to_owned(),
        _ => value.trim().to_owned(),
    }
}

/// Localized display form of [`language_label`] for the read-only rows. The
/// language names stay in their own script; only the "system default" fallback
/// is translated.
#[cfg(test)]
fn language_display_label(value: &str) -> String {
    match value.trim().to_ascii_lowercase().as_str() {
        "" | "system" => settings_tr("System default").to_owned(),
        _ => language_label(value),
    }
}

/// Presentation tone for the MCP listener status kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum McpStatusTone {
    Neutral,
    Positive,
    Warning,
    Critical,
}

/// Host MCP status kind (`runtime/mcp.rs::mcp_status_kind`) -> tone.
fn mcp_status_tone(kind: &str) -> McpStatusTone {
    match kind.trim() {
        "ready" => McpStatusTone::Positive,
        "starting" | "controlling" | "awaiting-consent" => McpStatusTone::Warning,
        "failed" => McpStatusTone::Critical,
        _ => McpStatusTone::Neutral,
    }
}

/// Human sentence for the Host MCP status kind + detail, mirroring the Slint
/// `TextFormats.settings-mcp-status` mapping. The projection carries a stable
/// kind id and an optional `host:port` / failure detail, not a sentence.
fn mcp_status_label(kind: &str, detail: &str) -> String {
    let detail = detail.trim();
    match kind.trim() {
        "disabled" => "Off".to_owned(),
        "starting" => "Starting".to_owned(),
        "ready" if detail.is_empty() => "On".to_owned(),
        "ready" => format!("Listening on {detail}"),
        "failed" if detail.is_empty() => "Failed".to_owned(),
        "failed" => format!("Failed: {detail}"),
        "controlling" => "AI is controlling a terminal".to_owned(),
        "awaiting-consent" => "Waiting for approval".to_owned(),
        _ => "Off".to_owned(),
    }
}

/// Localized presentation for the MCP listener status kind + Host detail. The
/// detail (a listen address or failure text) is Host-projected and is kept
/// verbatim inside the Chinese sentence template.
fn mcp_status_display(kind: &str, detail: &str) -> String {
    let detail = detail.trim();
    match kind.trim() {
        "ready" if !detail.is_empty() => {
            settings_tr("Listening on {detail}").replace("{detail}", detail)
        }
        "failed" if !detail.is_empty() => {
            settings_tr("Failed: {detail}").replace("{detail}", detail)
        }
        _ => {
            let label = mcp_status_label(kind, detail);
            let localized = match label.as_str() {
                "Off" => settings_tr("Off"),
                "Starting" => settings_tr("Starting"),
                "On" => settings_tr("On"),
                "Failed" => settings_tr("Failed"),
                "AI is controlling a terminal" => settings_tr("AI is controlling a terminal"),
                "Waiting for approval" => settings_tr("Waiting for approval"),
                _ => settings_tr("Off"),
            };
            localized.to_owned()
        }
    }
}

/// Masked presentation of the MCP API key: the raw key is never rendered.
fn settings_status_display(text: &str) -> String {
    match text.trim() {
        APPEARANCE_STATUS_SAVED => settings_tr(APPEARANCE_STATUS_SAVED).to_owned(),
        "Changes apply to terminals opened after saving; open terminals keep their theme." => {
            settings_tr(
                "Changes apply to terminals opened after saving; open terminals keep their theme.",
            )
            .to_owned()
        }
        "Changes apply to terminals opened after saving" => {
            settings_tr("Changes apply to terminals opened after saving").to_owned()
        }
        "Defaults apply to new SFTP tabs." => {
            settings_tr("Defaults apply to new SFTP tabs.").to_owned()
        }
        "Saved the SFTP defaults." => settings_tr("Saved the SFTP defaults.").to_owned(),
        "Choose the editor executable before saving." => {
            settings_tr("Choose the editor executable before saving.").to_owned()
        }
        "Choose a valid folder for the default download directory." => {
            settings_tr("Choose a valid folder for the default download directory.").to_owned()
        }
        "Set" => settings_tr("Set").to_owned(),
        "Not set" => settings_tr("Not set").to_owned(),
        other => crate::view::language::localize_theme_field_error(other),
    }
}

fn mcp_api_key_label(key: &str) -> &'static str {
    if key.trim().is_empty() {
        "Not set"
    } else {
        "Configured (hidden)"
    }
}

/// Localized Security-card status: Host status text (or `Set` / `Not set` when
/// absent, localized to `已设置` / `未设置`), plus `· 已锁定` while a configured
/// master password is still locked for this session. Unknown Host status text
/// is passed through unchanged (never dropped).
fn security_master_status_label(view: &SettingsView) -> String {
    let master = if view.master_password_status_text.trim().is_empty() {
        if view.master_password_set {
            settings_tr("Set").to_owned()
        } else {
            settings_tr("Not set").to_owned()
        }
    } else {
        settings_status_display(view.master_password_status_text.trim())
    };
    if view.master_password_set && view.master_password_locked {
        format!("{master} · {}", settings_tr("Locked"))
    } else {
        master
    }
}

/// Localized Security-card note under the status (mirrors the previous
/// read-only row wording).
fn security_master_note(view: &SettingsView) -> &'static str {
    if !view.master_password_set {
        settings_tr("No master password is configured.")
    } else if view.master_password_locked {
        settings_tr("Locked for this session. Verify your master password to unlock.")
    } else {
        settings_tr("Set and unlocked for this session.")
    }
}

/// Parse a Host scrollback draft: trimmed decimal integer inside `min..=max`.
fn parse_scrollback(text: &str, min: usize, max: usize) -> Option<usize> {
    let value = text.trim().parse::<usize>().ok()?;
    (min..=max).contains(&value).then_some(value)
}

// ---- Native font-file picker (Windows GetOpenFileNameW) -------------------
//
// Both Settings → Appearance pickers (the custom primary font file and the
// optional backup font file) use the same native open-file dialog, invoked on
// GPUI's background executor like the Session Editor icon picker (the dialog
// runs its own modal loop and must not execute inside a GPUI listener). The
// chosen absolute path goes through the existing Host Appearance draft actions
// (`update_settings_appearance_font_family` / `update_settings_appearance_backup_font`);
// Save validates the file exists, persists it and re-applies open terminals.

/// Whether a picked path names a font file the terminal renderer loads:
/// `.ttf` or `.otf` (case-insensitive); empty names are rejected.
#[must_use]
pub fn font_file_path_supported(path: &str) -> bool {
    let path = path.trim();
    if path.is_empty() {
        return false;
    }
    std::path::Path::new(path)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("ttf") || extension.eq_ignore_ascii_case("otf")
        })
}

/// Outcome of a native font-file pick for the Settings → Appearance draft.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FontPickOutcome {
    /// Cancel, a blank result or a duplicate completion: no draft change and
    /// no error.
    Cancelled,
    /// A renderer-supported `.ttf`/`.otf` path to dispatch through the
    /// existing Host draft action (`update_settings_appearance_font_family` /
    /// `..._backup_font`).
    Draft(String),
    /// A non-empty path whose extension the renderer does not load. The UI
    /// shows a local inline error instead of silently dropping the pick; the
    /// Host also rejects non-`.ttf`/`.otf` paths at Save.
    Unsupported,
}

/// Classifies a native picker result. Cancel/blank is `Cancelled`; a
/// `.ttf`/`.otf` path is `Draft`; anything else is `Unsupported` so the UI can
/// tell the user why the chosen file was not applied.
#[must_use]
pub fn resolve_font_pick(picked: Option<String>) -> FontPickOutcome {
    let Some(path) = picked
        .map(|path| path.trim().to_owned())
        .filter(|path| !path.is_empty())
    else {
        return FontPickOutcome::Cancelled;
    };
    if font_file_path_supported(&path) {
        FontPickOutcome::Draft(path)
    } else {
        FontPickOutcome::Unsupported
    }
}

/// Inline error shown when a picked font file has an unsupported extension.
#[must_use]
pub fn font_pick_unsupported_message() -> &'static str {
    "Choose a .ttf or .otf font file."
}

/// Platform hint for the Appearance page when the native font-file picker is
/// unavailable (non-Windows targets): the Host font presets stay selectable
/// and the Browse buttons are disabled with this explanation. `None` when the
/// native picker exists, so Windows never shows the fallback copy.
#[must_use]
pub fn font_picker_unavailable_hint_for(available: bool) -> Option<&'static str> {
    if available {
        None
    } else {
        Some("File browsing is unavailable on this system. Choose from the font presets instead.")
    }
}

/// [`font_picker_unavailable_hint_for`] for the current target.
#[must_use]
pub fn font_picker_unavailable_hint() -> Option<&'static str> {
    font_picker_unavailable_hint_for(font_picker::AVAILABLE)
}

/// Short visible label for a font-family option. Host options are preset names
/// or the absolute path of a custom font file; a long path is shown by its
/// file name only, keeping the trigger / dropdown row readable (the full path
/// remains the Host value, the selection payload and the row's aria label).
#[must_use]
pub fn font_chip_display_label(label: &str) -> String {
    let trimmed = label.trim();
    if trimmed.len() > 28 && (trimmed.contains('\\') || trimmed.contains('/')) {
        if let Some(name) = trimmed
            .rsplit(['\\', '/'])
            .next()
            .filter(|name| !name.is_empty())
        {
            return name.to_owned();
        }
    }
    trimmed.to_owned()
}

#[cfg(windows)]
mod font_picker {
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST,
        OPENFILENAMEW,
    };

    /// True when the native font-file picker can open on this target.
    pub(super) const AVAILABLE: bool = true;

    /// `lpstrFilter` as (label, globs) NUL-separated UTF-16 pairs ending in a
    /// double NUL. Only renderer-supported font files are offered.
    fn filter_wide() -> Vec<u16> {
        let mut wide: Vec<u16> = Vec::new();
        for part in [
            super::settings_tr("Font files (*.ttf;*.otf)"),
            "*.ttf;*.otf",
        ] {
            wide.extend(part.encode_utf16());
            wide.push(0);
        }
        wide.push(0);
        wide
    }

    /// Show the native open-file dialog, pre-filled with `current` when it is
    /// an existing file path. `title` is the dialog caption. Returns the chosen
    /// path on OK or `None` on cancel / error.
    #[allow(unsafe_code)] // SAFETY contract documented on the Win32 calls below
    pub(super) fn pick(current: &str, title: &str) -> Option<String> {
        let mut file_buffer = vec![0u16; 32768];
        let current = current.trim();
        if !current.is_empty() && std::path::Path::new(current).is_file() {
            let existing: Vec<u16> = current.encode_utf16().collect();
            let existing_len = existing.len().min(file_buffer.len() - 1);
            file_buffer[..existing_len].copy_from_slice(&existing[..existing_len]);
            file_buffer[existing_len] = 0;
        }
        let filter = filter_wide();
        let title: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();

        // SAFETY: `ofn` is a zeroed OPENFILENAMEW whose pointer fields point at
        // live buffers that outlive the call; `lStructSize` and `nMaxFile`
        // describe them. The dialog writes only into `file_buffer` up to its
        // length. `hwndOwner` is null: the dialog is a top-level window created
        // by this worker thread (not the GPUI UI thread and holds no GPUI
        // borrow); it becomes foreground on its own and runs a private modal
        // message loop until it closes. The UI-side in-flight flags guarantee
        // only one such dialog at a time.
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
mod font_picker {
    /// No native picker is wired for this target; Browse stays disabled and
    /// the Host-projected font presets remain selectable.
    pub(super) const AVAILABLE: bool = false;

    pub(super) fn pick(_current: &str, _title: &str) -> Option<String> {
        None
    }
}

// ---------------------------------------------------------------------------
// ShellView integration
// ---------------------------------------------------------------------------

impl ShellView {
    pub(crate) fn settings_dialog_visible(&self) -> bool {
        self.settings_dialog.open
    }

    /// Dispatch a Settings edit to the Host and update local UI bookkeeping.
    ///
    /// `SaveAll` enters the pending state (the Host projection decides whether
    /// the dialog closes); `CloseSettings` closes locally *and* tells the Host
    /// to discard drafts / revert the theme preview; every other edit clears a
    /// previous failure flag and forwards the typed Host call. An MCP commit
    /// keeps its focused field; any other control click blurs the MCP fields.
    fn apply_settings_edit(
        &mut self,
        edit: SettingsEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match &edit {
            SettingsEdit::SaveAll => {
                if self.settings_dialog.save_pending {
                    return;
                }
                if self.settings_dialog.focus_first_invalid_number().is_some() {
                    // An invalid local numeric edit must not silently persist
                    // the previous Host draft; keep the dialog open, switch to
                    // the owning tab and focus the offending field so its
                    // inline error is visible.
                    cx.notify();
                    return;
                }
                self.settings_dialog.save_pending = true;
                self.settings_dialog.save_failed = false;
                self.settings_dialog.save_started = Some(Instant::now());
                // A pending save disables the Appearance styles entry; drop
                // its focus ring with the pending guard.
                self.settings_dialog.appearance_styles_focus = false;
                self.settings_dialog.appearance_font_focus = false;
            }
            SettingsEdit::CloseSettings => {
                self.settings_dialog.open = false;
                self.settings_dialog.rendered_open = false;
                self.settings_dialog.clear_transient();
            }
            SettingsEdit::FontFamily(_) | SettingsEdit::BackupFont(_)
                if self.settings_dialog.save_pending =>
            {
                // The font option is part of the Appearance draft; never race
                // `save_settings_all` with a draft edit (same guard as the
                // Terminal Styles entry and Save).
                return;
            }
            SettingsEdit::FontFamily(_) => {
                // Keep the selector's keyboard focus (a click on the trigger sets
                // it before dispatching); only the MCP fields are blurred.
                self.settings_dialog.save_failed = false;
                self.settings_dialog.font_pick_error = None;
                self.settings_dialog.blur_mcp_fields();
            }
            SettingsEdit::BackupFont(_) => {
                // Backup font is part of the Appearance draft too. A click on
                // its Browse / Clear button moves the local focus off the font
                // selector so arrows return to section navigation.
                self.settings_dialog.save_failed = false;
                self.settings_dialog.font_pick_error = None;
                self.settings_dialog.appearance_font_focus = false;
                self.settings_dialog.appearance_styles_focus = false;
                self.settings_dialog.blur_mcp_fields();
            }
            SettingsEdit::McpGenerateApiKey => {
                self.settings_dialog.on_mcp_generate_key();
                self.settings_dialog.save_failed = false;
            }
            SettingsEdit::McpSetPort(_)
            | SettingsEdit::McpSetApiKey(_)
            | SettingsEdit::McpClearApiKey
            | SettingsEdit::McpControlGrantMinutes(_)
            | SettingsEdit::McpConsentTimeoutSecs(_) => {
                self.settings_dialog.save_failed = false;
            }
            SettingsEdit::McpConsentTimeoutAllow(value) => {
                let baseline = self.state().status.status_text.clone();
                self.settings_dialog.begin_mcp_timeout_action_commit(
                    *value,
                    Instant::now(),
                    &baseline,
                );
                self.settings_dialog.save_failed = false;
            }
            SettingsEdit::ManageTerminalStyles => {
                // The entry is disabled while a save is in flight; guard the
                // keyboard/click path even if a stale handler fires.
                if self.settings_dialog.save_pending {
                    return;
                }
                self.settings_dialog.save_failed = false;
                // Harden the keyboard layering BEFORE dispatching
                // open_theme_manager: clear the Appearance entry's local
                // focus (so nothing in Settings looks focused above the Theme
                // Manager) and arm the short round-trip guard (so a quick Esc
                // during the UI/Host sync window cannot close Settings instead
                // of the incoming Theme Manager).
                self.settings_dialog
                    .begin_terminal_styles_open(Instant::now());
            }
            SettingsEdit::TerminalResetDefaults => {
                // The Host loads built-in defaults into its drafts; drop the
                // local Terminal numeric edits so the fresh projection can
                // seed the fields on the next frame.
                self.settings_dialog.reset_terminal_number_drafts();
                self.settings_dialog.save_failed = false;
                self.settings_dialog.blur_mcp_fields();
                self.settings_dialog.appearance_font_focus = false;
            }
            _ => {
                self.settings_dialog.save_failed = false;
                self.settings_dialog.blur_mcp_fields();
                // Clicking any other control drops the font selector's local
                // focus so arrow keys return to section navigation.
                self.settings_dialog.appearance_font_focus = false;
            }
        }
        self.dispatch(edit.to_action(), window, cx);
        cx.notify();
    }

    /// Validate a changed numeric draft and dispatch its existing Host draft
    /// action only when it is inside the accepted range. Invalid text stays
    /// local with an inline error and is never sent to the Host.
    fn apply_number_field_edit(
        &mut self,
        field: SettingsNumberField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = self.settings_dialog.number_text(field).to_owned();
        if let Some(edit) = number_field_edit(field, &text) {
            self.apply_settings_edit(edit, window, cx);
        } else {
            cx.notify();
        }
    }

    /// Custom primary font file **Browse**: open the native `.ttf`/`.otf`
    /// picker on GPUI's background executor (pre-filled with the current path
    /// when it is an existing file) and feed the chosen path to the Host
    /// through the same `update_settings_appearance_font_family` draft action
    /// as a preset option. Cancel changes nothing; the completion only applies
    /// while Settings is still open on Appearance with no save pending.
    fn settings_browse_font_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let busy = self.settings_dialog.save_pending
            || self.settings_dialog.font_browse_in_flight
            || self.settings_dialog.backup_browse_in_flight;
        if !font_picker::AVAILABLE || busy || !self.settings_dialog.open {
            return;
        }
        let current = self.state().settings.font_family_text.trim().to_owned();
        let title = settings_tr("Browse for a custom font file");
        self.settings_dialog.font_browse_in_flight = true;
        self.settings_dialog.appearance_font_focus = false;
        self.settings_dialog.appearance_styles_focus = false;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let picked = cx
                .background_executor()
                .spawn(async move { font_picker::pick(&current, title) })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.settings_font_pick_finished(picked, window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Foreground completion of the custom-font picker: clear the guard, then
    /// dispatch a supported picked path through `FontFamily` (existing Host
    /// draft action) only while the same Settings → Appearance draft is open.
    /// Cancel or a closed/re-targeted dialog leaves everything untouched; a
    /// picked file with an unsupported extension shows the local inline error
    /// (and dispatches nothing) rather than being silently ignored.
    fn settings_font_pick_finished(
        &mut self,
        picked: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings_dialog.font_browse_in_flight = false;
        match resolve_font_pick(picked) {
            FontPickOutcome::Cancelled => {}
            FontPickOutcome::Unsupported => {
                self.settings_dialog.font_pick_error =
                    Some(settings_tr(font_pick_unsupported_message()).to_owned());
            }
            FontPickOutcome::Draft(path) => {
                self.settings_dialog.font_pick_error = None;
                if self.settings_dialog.open
                    && self.settings_dialog.tab == SettingsTab::Appearance
                    && !self.settings_dialog.save_pending
                {
                    self.apply_settings_edit(SettingsEdit::FontFamily(path), window, cx);
                    return;
                }
            }
        }
        cx.notify();
    }

    /// Backup font **Browse**: same native `.ttf`/`.otf` picker (pre-filled
    /// with the current backup file when it exists) feeding
    /// `update_settings_appearance_backup_font` with the chosen path. Cancel
    /// changes nothing; an unsupported extension shows the local inline error.
    fn settings_browse_backup_font(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let busy = self.settings_dialog.save_pending
            || self.settings_dialog.font_browse_in_flight
            || self.settings_dialog.backup_browse_in_flight;
        if !font_picker::AVAILABLE || busy || !self.settings_dialog.open {
            return;
        }
        let current = self.state().settings.backup_font_text.trim().to_owned();
        let title = settings_tr("Browse for a backup font file");
        self.settings_dialog.backup_browse_in_flight = true;
        self.settings_dialog.appearance_font_focus = false;
        self.settings_dialog.appearance_styles_focus = false;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let picked = cx
                .background_executor()
                .spawn(async move { font_picker::pick(&current, title) })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.settings_backup_font_pick_finished(picked, window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Foreground completion of the backup-font picker: clear the guard and
    /// dispatch a supported picked path through `BackupFont` only while the
    /// same Settings → Appearance draft is open; cancel / closed dialog leave
    /// the draft untouched, an unsupported extension shows the inline error.
    fn settings_backup_font_pick_finished(
        &mut self,
        picked: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings_dialog.backup_browse_in_flight = false;
        match resolve_font_pick(picked) {
            FontPickOutcome::Cancelled => {}
            FontPickOutcome::Unsupported => {
                self.settings_dialog.font_pick_error =
                    Some(settings_tr(font_pick_unsupported_message()).to_owned());
            }
            FontPickOutcome::Draft(path) => {
                self.settings_dialog.font_pick_error = None;
                if self.settings_dialog.open
                    && self.settings_dialog.tab == SettingsTab::Appearance
                    && !self.settings_dialog.save_pending
                {
                    self.apply_settings_edit(SettingsEdit::BackupFont(path), window, cx);
                    return;
                }
            }
        }
        cx.notify();
    }

    /// Backup font **Clear**: `update_settings_appearance_backup_font([""])`
    /// (the Host normalizes an empty value to no backup font on Save).
    fn settings_clear_backup_font(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let busy = self.settings_dialog.save_pending
            || self.settings_dialog.font_browse_in_flight
            || self.settings_dialog.backup_browse_in_flight;
        if busy || !self.settings_dialog.open {
            return;
        }
        self.apply_settings_edit(SettingsEdit::BackupFont(String::new()), window, cx);
    }

    /// SFTP default download directory **Browse**: open the native folder
    /// picker (GPUI `prompt_for_paths` with `directories: true`) and feed the
    /// chosen folder to the Host draft through
    /// `update_settings_sftp_download_directory`. Cancel changes nothing.
    fn settings_browse_download_dir(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_dialog.save_pending || !self.settings_dialog.open {
            return;
        }
        let receiver = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = match receiver.await {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                _ => None,
            }
            .map(|path| path.display().to_string());
            this.update_in(cx, |this, window, cx| {
                this.settings_download_dir_pick_finished(picked, window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Foreground completion of the default-download-directory picker: dispatch
    /// the picked folder only while the same Settings → SFTP draft is open.
    fn settings_download_dir_pick_finished(
        &mut self,
        picked: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(path) = picked {
            if self.settings_dialog.open
                && self.settings_dialog.tab == SettingsTab::Sftp
                && !self.settings_dialog.save_pending
            {
                self.apply_settings_edit(SettingsEdit::SftpDownloadDirectory(path), window, cx);
                return;
            }
        }
        cx.notify();
    }

    /// Validate + commit the focused MCP text field (Enter inside a field).
    fn commit_focused_mcp_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        let baseline = self.state().status.status_text.clone();
        let edit = match self.settings_dialog.mcp_focus {
            Some(McpField::Port) => self.settings_dialog.commit_mcp_port(now, &baseline),
            Some(McpField::ApiKey) => self.settings_dialog.commit_mcp_api_key(now, &baseline),
            Some(McpField::GrantMinutes) => self
                .settings_dialog
                .commit_mcp_control_grant_minutes(now, &baseline),
            Some(McpField::TimeoutSecs) => self
                .settings_dialog
                .commit_mcp_consent_timeout_secs(now, &baseline),
            None => None,
        };
        match edit {
            Some(edit) => self.apply_settings_edit(edit, window, cx),
            None => cx.notify(),
        }
    }

    /// `Apply` on the MCP port row: focus the port field and commit its draft.
    fn commit_mcp_port_from_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_dialog.focus_mcp_field(McpField::Port);
        let now = Instant::now();
        let baseline = self.state().status.status_text.clone();
        match self.settings_dialog.commit_mcp_port(now, &baseline) {
            Some(edit) => self.apply_settings_edit(edit, window, cx),
            None => cx.notify(),
        }
    }

    /// `Save key` on the MCP API-key row: keep the field focused and commit.
    fn commit_mcp_api_key_from_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_dialog.focus_mcp_field(McpField::ApiKey);
        let now = Instant::now();
        let baseline = self.state().status.status_text.clone();
        match self.settings_dialog.commit_mcp_api_key(now, &baseline) {
            Some(edit) => self.apply_settings_edit(edit, window, cx),
            None => cx.notify(),
        }
    }

    /// `Clear key` on the MCP API-key row: explicit `update_mcp_api_key([""])`.
    fn clear_mcp_api_key_from_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        let baseline = self.state().status.status_text.clone();
        match self.settings_dialog.clear_mcp_api_key(now, &baseline) {
            Some(edit) => self.apply_settings_edit(edit, window, cx),
            None => cx.notify(),
        }
    }

    pub(crate) fn settings_dialog_overlay(
        &mut self,
        theme: &Theme,
        viewport: (f32, f32),
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        if !self.settings_dialog.open {
            return None;
        }
        // Theme Manager layering: while the Host Theme Manager is visible, or
        // while open_theme_manager is still in flight from this dialog, drop
        // the Settings entry's local focus so it never renders focused behind
        // / above the Theme Manager. Expire the opening guard once the budget
        // has elapsed (failed open → Settings becomes responsive again).
        if self.theme_manager_visible() {
            self.settings_dialog.note_theme_manager_visible();
        } else {
            let _ = self
                .settings_dialog
                .styles_open_guard_active(Instant::now());
        }
        let view = self.state().settings.clone();
        let status_text = self.state().status.status_text.clone();
        // B5: keep the projected language selection and keyboard highlight in
        // step with the latest Host projection even between key presses.
        self.settings_dialog.sync_language(&view);
        if !self.settings_dialog.rendered_open {
            self.settings_dialog.begin_open_cycle(&view);
        } else {
            // Keep MCP pending markers/timeouts and worker-error surfacing in
            // step with the latest projection even between key presses.
            self.settings_dialog.sync_mcp_at(&view, Instant::now());
            self.settings_dialog.observe_status(&status_text);
        }
        // Rebuild the active section's enabled stop list for this projection
        // and drop a focus that vanished / became disabled.
        self.settings_dialog.observe_view(&view);

        let active = self.settings_dialog.tab;
        let focus = self.settings_dialog.focus;
        let save_pending = self.settings_dialog.save_pending;
        let save_failed = self.settings_dialog.save_failed;
        let invalid_number = self.settings_dialog.invalid_number_field();
        let open_serial = self.settings_dialog.open_serial;

        // --- Left navigation -------------------------------------------------
        let mut nav = div()
            .id("settings-nav")
            .flex()
            .flex_col()
            .flex_none()
            .w(px(188.0))
            .h_full()
            .bg(theme.window_bg)
            .border_r_1()
            .border_color(theme.border)
            .p_3()
            .gap_1()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .px_2()
                    .pt_1()
                    .pb_3()
                    .child(icons::icon(
                        "settings",
                        icons::ICON_MD,
                        theme.text_secondary,
                    ))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .child(settings_tr("Settings")),
                    ),
            );

        for tab in SettingsTab::ALL {
            let selected = tab == active;
            let icon_color = if selected {
                theme.accent
            } else {
                theme.text_secondary
            };
            let item = div()
                .id(SharedString::from(format!(
                    "settings-nav-{}",
                    tab.label().to_ascii_lowercase()
                )))
                .role(Role::ListItem)
                .aria_label(settings_tr(tab.label()))
                .aria_selected(selected)
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .flex_none()
                .h(px(30.0))
                .px_2()
                .rounded_md()
                .cursor_pointer()
                .text_size(px(13.0))
                .text_color(if selected {
                    theme.text_primary
                } else {
                    theme.text_secondary
                })
                .when(selected, |el| el.bg(theme.accent_soft))
                .hover(|style| {
                    style
                        .bg(if selected {
                            theme.accent_soft
                        } else {
                            theme.hover_bg
                        })
                        .text_color(theme.text_primary)
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _ev, _window, cx| {
                        cx.stop_propagation();
                        this.settings_dialog.select_tab(tab);
                        cx.notify();
                    }),
                )
                .child(icons::icon(tab.icon(), icons::ICON_SM, icon_color))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(settings_tr(tab.label())),
                );
            nav = nav.child(item);
        }
        nav = nav.child(div().flex_1());

        // --- Right content ---------------------------------------------------
        let header = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .px_5()
            .pt_4()
            .pb_3()
            .child(
                div()
                    .text_size(px(16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child(settings_tr(active.label())),
            );

        let page = match active {
            SettingsTab::General => {
                Self::settings_general_page(theme, &view, &self.settings_dialog, cx)
            }
            SettingsTab::Appearance => {
                Self::settings_appearance_page(theme, &view, &self.settings_dialog, cx)
            }
            SettingsTab::Terminal => {
                Self::settings_terminal_page(theme, &view, &self.settings_dialog, cx)
            }
            SettingsTab::Security => Self::settings_security_page(theme, &view, focus, cx),
            SettingsTab::Mcp => Self::settings_mcp_page(theme, &view, &self.settings_dialog, cx),
            SettingsTab::Advanced => Self::settings_advanced_page(theme, &view),
            SettingsTab::Sftp => Self::settings_sftp_page(theme, &view, &self.settings_dialog, cx),
        };
        let body = div()
            .id("settings-body")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .px_5()
            .pb_4()
            .overflow_y_scroll()
            .child(page);

        // --- Footer ----------------------------------------------------------
        let mut footer_left = div().flex().flex_row().items_center().flex_1().min_w_0();
        if save_pending {
            footer_left = footer_left.child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(settings_tr("Saving settings…")),
            );
        } else if invalid_number.is_some() {
            footer_left = footer_left.child(
                div()
                    .text_xs()
                    .text_color(theme.critical)
                    .child(settings_tr("Fix the highlighted number before saving.")),
            );
        } else if save_failed {
            footer_left = footer_left.child(div().text_xs().text_color(theme.critical).child(
                settings_tr("Save did not complete. Review the section status and try again."),
            ));
        }
        let save_label = if save_pending {
            settings_tr("Saving…")
        } else {
            settings_tr("Save")
        };
        let footer = div()
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .px_5()
            .py_3()
            .border_t_1()
            .border_color(theme.border)
            .child(footer_left)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .flex_none()
                    .child(settings_button(
                        SharedString::from("settings-close-button"),
                        settings_tr("Close"),
                        false,
                        Some(SettingsFocus::Close),
                        focus,
                        theme,
                        cx,
                        |this, window, cx| {
                            this.apply_settings_edit(SettingsEdit::CloseSettings, window, cx);
                        },
                    ))
                    .child(settings_button(
                        SharedString::from("settings-save-button"),
                        save_label,
                        true,
                        Some(SettingsFocus::Save),
                        focus,
                        theme,
                        cx,
                        |this, window, cx| {
                            this.apply_settings_edit(SettingsEdit::SaveAll, window, cx);
                        },
                    )),
            );

        let content = div()
            .id("settings-content")
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .child(header)
            .child(body)
            .child(footer);

        // --- Card + scrim ----------------------------------------------------
        // Stage E / E6 (task-86): the native Settings window is a full-page
        // tool window — the content fills the fixed-size client area (native
        // titlebar only, no scrim, no rounded/bordered card, no shadow). The
        // in-shell fallback keeps the historical centred 760x600 card.
        let embedded = self.tool_kind.is_some();
        let card = div()
            .id("settings-card")
            .role(Role::Dialog)
            .aria_label(settings_tr("Settings"))
            .occlude()
            .flex()
            .flex_row()
            .overflow_hidden()
            .when(embedded, |el| el.size_full().bg(theme.window_bg))
            .when(!embedded, |el| {
                el.w(px(760.0))
                    .h(px(600.0))
                    .max_w_full()
                    .max_h_full()
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.overlay_bg)
                    .shadow_lg()
            })
            // Clicks inside the card (including the nav and rows) must not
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
            .child(content);

        // Settings open transition (Stage B / B4 → Stage E / task-88): the
        // dialog card enters through the shared motion helper — 160 ms
        // ease-out-quint fade + an 8 px rise into place. `open_serial` changes
        // on every fresh open cycle, so closing and reopening Settings replays
        // the enter. Under `[ui] reduce_motion` (Host-projected
        // `settings_reduce_motion`) the helper returns the card untouched: it
        // mounts fully opaque at rest and schedules no animation frames. The
        // Shell also mirrors the preference into GPUI's global
        // `App::set_reduce_motion` so built-in animations render static.
        let card = motion::enter(
            card,
            ("settings-open", open_serial),
            view.reduce_motion,
            motion::EnterKind::Dialog,
        );

        let root = div().id("settings-scrim").occlude().flex().flex_col();
        let root = if embedded {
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
                    cx.listener(|this, _ev, window, cx| {
                        cx.stop_propagation();
                        this.apply_settings_edit(SettingsEdit::CloseSettings, window, cx);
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
        };
        let mut root = root;
        if self.settings_dialog.font_menu_open && active == SettingsTab::Appearance {
            // Font dropdown is painted in window coordinates above the whole
            // dialog (deferred + anchored), viewport-clamped; its full-window
            // transparent scrim closes only the dropdown on an outside click.
            for layer in self.settings_font_menu_layers(&view, theme, viewport, cx) {
                root = root.child(layer);
            }
        }
        if self.settings_dialog.choice_menu_open.is_some() {
            for layer in self.settings_choice_menu_layers(&view, theme, viewport, cx) {
                root = root.child(layer);
            }
        }
        Some(root)
    }

    /// Modal keyboard contract.
    ///
    /// * Esc always closes (the existing Settings close / discard semantics).
    /// * While an MCP text field is focused: printable text / Space / Ctrl+V
    ///   edit the field, Backspace deletes, Tab / Shift+Tab cycle the two
    ///   fields, Enter commits the focused field, arrows are swallowed (they
    ///   never switch sections), and every other chord is swallowed.
    /// * With no field focused: Up/Down (and Left/Right) move between sections;
    ///   on the MCP tab, Tab focuses the port field (Shift+Tab the API key).
    /// * Every key is consumed so nothing leaks to the terminal, Quick Connect
    ///   or a menu behind the dialog.
    pub(crate) fn handle_settings_dialog_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.settings_dialog.open {
            return false;
        }
        // Theme Manager layering guard (see `settings_key_layer_guard`): while
        // the Host Theme Manager is visible it owns the keyboard; while
        // `open_theme_manager` is in flight from this dialog, swallow every
        // key until the projection flips visible or the guard times out. This
        // is the module-level defense behind the shell's Theme-Manager-first
        // routing; it prevents a quick first Esc from closing Settings instead
        // of the Theme Manager and clears stale entry focus.
        let theme_manager_visible = self.theme_manager_visible();
        if settings_key_layer_guard(
            &mut self.settings_dialog,
            theme_manager_visible,
            Instant::now(),
        )
        .is_some()
        {
            return true;
        }
        // Resolve pending MCP commits from the freshest projection / worker
        // error before acting on the key (e.g. a retry after a failure).
        let view = self.state().settings.clone();
        let status_text = self.state().status.status_text.clone();
        self.settings_dialog.sync_mcp_at(&view, Instant::now());
        self.settings_dialog.observe_status(&status_text);
        self.settings_dialog.observe_view(&view);

        let keystroke = &ev.keystroke;
        let modifiers = keystroke.modifiers;
        let input = SettingsKeyInput {
            key: keystroke.key.as_str(),
            key_char: keystroke.key_char.as_deref(),
            control: modifiers.control,
            alt: modifiers.alt,
            shift: modifiers.shift,
            platform: modifiers.platform,
            prefer_character_input: ev.prefer_character_input,
        };
        match route_settings_key(&mut self.settings_dialog, &input) {
            SettingsKeyAction::Close => {
                self.apply_settings_edit(SettingsEdit::CloseSettings, window, cx);
            }
            SettingsKeyAction::CommitFocused => {
                self.commit_focused_mcp_field(window, cx);
            }
            SettingsKeyAction::Paste => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    if let Some(field) = self.settings_dialog.number_focus {
                        if self.settings_dialog.append_number_text(&text) {
                            self.apply_number_field_edit(field, window, cx);
                        } else {
                            cx.notify();
                        }
                    } else if self.settings_dialog.append_mcp_text(&text) {
                        cx.notify();
                    }
                }
            }
            SettingsKeyAction::CopySelection => {
                let copied = if self.settings_dialog.number_focus.is_some() {
                    self.settings_dialog.copy_number_selection()
                } else {
                    self.settings_dialog.copy_mcp_selection()
                };
                if let Some(text) = copied {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
                cx.notify();
            }
            SettingsKeyAction::CutSelection => {
                if let Some(field) = self.settings_dialog.number_focus {
                    if let Some(text) = self.settings_dialog.cut_number_selection() {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        self.apply_number_field_edit(field, window, cx);
                    } else {
                        cx.notify();
                    }
                } else if let Some(text) = self.settings_dialog.cut_mcp_selection() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    cx.notify();
                }
            }
            SettingsKeyAction::NumberEdited(field) => {
                self.apply_number_field_edit(field, window, cx);
            }
            SettingsKeyAction::OpenChoiceMenu => {
                let view = self.state().settings.clone();
                if let Some(stop) = self.settings_dialog.focus {
                    if let Some(options) = settings_choice_options(stop, &view) {
                        let selected = choice_selected_index(stop, &view);
                        self.settings_dialog
                            .open_choice_menu(stop, selected, &options);
                    }
                }
                cx.notify();
            }
            SettingsKeyAction::ChooseMenuOption => {
                if let Some(stop) = self.settings_dialog.choice_menu_open {
                    if let Some(index) = self.settings_dialog.choice_menu_highlight_value() {
                        self.settings_dialog.close_choice_menu();
                        self.settings_dialog.set_settings_focus(Some(stop));
                        if let Some(edit) = choice_menu_edit(stop, index) {
                            self.apply_settings_edit(edit, window, cx);
                        } else {
                            cx.notify();
                        }
                    } else {
                        cx.notify();
                    }
                } else {
                    cx.notify();
                }
            }
            SettingsKeyAction::OpenTerminalStyles => {
                // Enter / Space on the focused Appearance-page entry goes
                // through the same Settings dispatch as the mouse click:
                // `open_theme_manager` (Host Theme Manager opens above
                // Settings; Settings stays open underneath).
                self.apply_settings_edit(terminal_styles_manager_edit(), window, cx);
            }
            SettingsKeyAction::OpenFontMenu => {
                // Enter / Space (or a click) on the focused font-family
                // selector opens the searchable dropdown; opening it is local
                // and never changes the Host-projected selection.
                let view = self.state().settings.clone();
                if !view.font_options.is_empty() && !self.settings_dialog.save_pending {
                    self.settings_dialog
                        .open_font_menu(&view.font_options, view.font_index);
                    cx.notify();
                } else {
                    cx.notify();
                }
            }
            SettingsKeyAction::FontMenuSelect => {
                // Enter inside the dropdown (or a click on one of its rows):
                // dispatch the highlighted Host option through the normal
                // `update_settings_appearance_font_family` edit; the next
                // projection moves the selected row. Never optimistically
                // change the host-projected value.
                if let Some(label) = self.settings_dialog.font_menu_selected_label() {
                    self.settings_dialog.close_font_menu();
                    self.settings_dialog
                        .set_settings_focus(Some(SettingsFocus::FontFamily));
                    self.apply_settings_edit(SettingsEdit::FontFamily(label), window, cx);
                } else {
                    cx.notify();
                }
            }
            SettingsKeyAction::ActivateFocus => {
                self.activate_settings_focus(window, cx);
            }
            SettingsKeyAction::None => {
                cx.notify();
            }
        }
        true
    }

    /// Enter / Space on a focused non-field Settings control: activate exactly
    /// the focused stop through the same Settings edit / handler a mouse click
    /// uses. A click on `Close` / `Save` or a toggle never activates anything
    /// else; `Enter` inside the MCP text fields keeps its existing commit path.
    fn activate_settings_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(stop) = self.settings_dialog.focus else {
            cx.notify();
            return;
        };
        let view = self.state().settings.clone();
        use SettingsFocus as F;
        match stop {
            F::ConfirmClose => self.apply_settings_edit(
                SettingsEdit::ConfirmCloseSession(!view.confirm_close_session),
                window,
                cx,
            ),
            F::ConfirmQuit => self.apply_settings_edit(
                SettingsEdit::ConfirmQuitApp(!view.confirm_quit_app),
                window,
                cx,
            ),
            F::NewPageQuickConnect => self.apply_settings_edit(
                SettingsEdit::NewPageQuickConnect(!view.new_page_quick_connect),
                window,
                cx,
            ),
            F::DebugLogging => self.apply_settings_edit(
                SettingsEdit::DebugLogging(!view.debug_logging_enabled),
                window,
                cx,
            ),
            F::Language
            | F::AppearanceMode
            | F::MiddleClick
            | F::RightClick
            | F::MultiLinePaste
            | F::WideLineMode
            | F::SftpConflict
            | F::SftpEditor
            | F::McpListen
            | F::McpTimeoutAction => {
                if let Some(options) = settings_choice_options(stop, &view) {
                    let selected = choice_selected_index(stop, &view);
                    self.settings_dialog
                        .open_choice_menu(stop, selected, &options);
                }
                cx.notify();
            }
            F::Accent(index) => {
                self.apply_settings_edit(SettingsEdit::AppearanceAccent(index as i32), window, cx)
            }
            F::ReduceMotion => self.apply_settings_edit(
                SettingsEdit::ReduceMotion(!view.reduce_motion),
                window,
                cx,
            ),
            F::TerminalStyles => {
                self.apply_settings_edit(terminal_styles_manager_edit(), window, cx);
            }
            F::Shortcuts => {
                self.apply_settings_edit(SettingsEdit::OpenShortcuts, window, cx);
            }
            F::FontSize | F::ScrollbackLines | F::ScrollbackMaxCells => {
                if let Some(field) = SettingsNumberField::from_focus(stop) {
                    self.settings_dialog.focus_number_field(field);
                }
                cx.notify();
            }
            F::FontFamily => {
                if view.font_options.is_empty() || self.settings_dialog.save_pending {
                    cx.notify();
                } else {
                    self.settings_dialog
                        .open_font_menu(&view.font_options, view.font_index);
                    cx.notify();
                }
            }
            F::FontBrowse => self.settings_browse_font_file(window, cx),
            F::BackupFontBrowse => self.settings_browse_backup_font(window, cx),
            F::BackupFontClear => self.settings_clear_backup_font(window, cx),
            F::AutoCopy => self.apply_settings_edit(
                SettingsEdit::TerminalAutoCopy(!view.auto_copy),
                window,
                cx,
            ),
            F::TerminalReset => {
                self.apply_settings_edit(SettingsEdit::TerminalResetDefaults, window, cx);
            }
            F::SftpShowLocalDirectory => self.apply_settings_edit(
                SettingsEdit::SftpShowLocalDirectory(!view.sftp_show_local_directory),
                window,
                cx,
            ),
            F::SftpDownloadDirectoryBrowse => self.settings_browse_download_dir(window, cx),
            F::SftpDownloadDirectoryClear => self.apply_settings_edit(
                SettingsEdit::SftpDownloadDirectory(String::new()),
                window,
                cx,
            ),
            F::SftpShowHidden => self.apply_settings_edit(
                SettingsEdit::SftpShowHidden(!view.sftp_show_hidden),
                window,
                cx,
            ),
            F::MasterAction(action) => {
                self.apply_settings_edit(SettingsEdit::OpenMasterPasswordDialog(action), window, cx)
            }
            F::McpEnabled => {
                self.apply_settings_edit(SettingsEdit::McpEnabled(!view.mcp_enabled), window, cx)
            }
            F::ResidentInTray => self.apply_settings_edit(
                SettingsEdit::ResidentInTray(!view.resident_in_tray),
                window,
                cx,
            ),
            F::McpPort => {
                self.settings_dialog.focus_mcp_field(McpField::Port);
                cx.notify();
            }
            F::McpPortApply => self.commit_mcp_port_from_field(window, cx),
            F::McpApiKey => {
                self.settings_dialog.focus_mcp_field(McpField::ApiKey);
                cx.notify();
            }
            F::McpSaveKey => self.commit_mcp_api_key_from_field(window, cx),
            F::McpCancelKey => {
                self.settings_dialog.cancel_mcp_key_edit();
                cx.notify();
            }
            F::McpEditKey => {
                self.settings_dialog.begin_mcp_key_edit();
                cx.notify();
            }
            F::McpGenerateKey => {
                self.apply_settings_edit(SettingsEdit::McpGenerateApiKey, window, cx);
            }
            F::McpCopyKey => {
                let key = view.mcp_api_key_text.trim().to_owned();
                if !key.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(key));
                }
                cx.notify();
            }
            F::McpClearKey => self.clear_mcp_api_key_from_field(window, cx),
            F::McpViewUser => self.apply_settings_edit(
                SettingsEdit::McpViewUserConnections(!view.mcp_view_user_connections),
                window,
                cx,
            ),
            F::McpControlUser => self.apply_settings_edit(
                SettingsEdit::McpControlUserConnections(!view.mcp_control_user_connections),
                window,
                cx,
            ),
            F::McpAutoApprove => self.apply_settings_edit(
                SettingsEdit::McpAutoApproveControl(!view.mcp_auto_approve_control),
                window,
                cx,
            ),
            F::McpGrantMinutes => {
                self.settings_dialog.focus_mcp_field(McpField::GrantMinutes);
                cx.notify();
            }
            F::McpTimeoutSecs => {
                self.settings_dialog.focus_mcp_field(McpField::TimeoutSecs);
                cx.notify();
            }
            F::Close => {
                self.apply_settings_edit(SettingsEdit::CloseSettings, window, cx);
            }
            F::Save => {
                self.apply_settings_edit(SettingsEdit::SaveAll, window, cx);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Shared visual helpers (local to the Settings dialog; v2 neutral tokens)
// ---------------------------------------------------------------------------

fn settings_group(theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w_full()
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .bg(theme.surface_bg)
        .overflow_hidden()
}

fn settings_divider(theme: &Theme) -> Div {
    div().flex_none().h(px(1.0)).w_full().bg(theme.border)
}

fn switch_control(theme: &Theme, on: bool) -> Div {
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

/// Shared row shell for every Settings choice control: the Settings config
/// item layout (label + description left, control right) with the unified row
/// focus border.
fn settings_choice_layout(
    title: &'static str,
    description: &'static str,
    control: impl IntoElement,
    focused: bool,
    theme: &Theme,
) -> Div {
    let mut label = div().flex().flex_col().gap_0p5().flex_1().min_w_0().child(
        div()
            .text_size(px(13.0))
            .text_color(theme.text_primary)
            .child(settings_tr(title)),
    );
    if !description.is_empty() {
        label = label.child(
            div()
                .text_xs()
                .text_color(theme.text_muted)
                .child(settings_tr(description)),
        );
    }
    let mut row = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_4()
        .flex_none()
        .px_3()
        .py_2p5()
        .child(label)
        .child(control);
    if focused {
        row = row.border_1().border_color(theme.focus_ring);
    }
    row
}

/// Read-only key/value row (no hover, no click, no Host call).
fn settings_readonly_row(title: &'static str, value: &str, note: &str, theme: &Theme) -> Div {
    let mut label = div().flex().flex_col().gap_0p5().flex_1().min_w_0().child(
        div()
            .text_size(px(13.0))
            .text_color(theme.text_primary)
            .child(settings_tr(title)),
    );
    if !note.trim().is_empty() {
        label = label.child(
            div()
                .text_xs()
                .text_color(theme.text_muted)
                .child(SharedString::from(note.to_owned())),
        );
    }
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_4()
        .flex_none()
        .px_3()
        .py_2p5()
        .child(label)
        .child(
            div()
                .flex_none()
                .max_w(px(280.0))
                .truncate()
                .text_size(px(13.0))
                .text_color(theme.text_secondary)
                .child(SharedString::from(value.to_owned())),
        )
}

/// Visual tone of a Settings action button (v2 tokens).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsButtonTone {
    /// Accent fill for the primary action.
    Primary,
    /// Neutral control surface.
    Secondary,
    /// Critical wash + critical text for destructive actions whose real
    /// confirmation happens in the Host-projected dialog.
    Danger,
}

/// Modal footer button (primary = accent fill; secondary = neutral control).
/// The accessible label defaults to the visible label; destructive Security
/// actions use [`settings_button_toned`] with an explicit aria label.
fn settings_button(
    id: SharedString,
    label: &'static str,
    primary: bool,
    stop: Option<SettingsFocus>,
    focus: Option<SettingsFocus>,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    settings_button_toned(
        id,
        label,
        label,
        if primary {
            SettingsButtonTone::Primary
        } else {
            SettingsButtonTone::Secondary
        },
        stop,
        focus,
        theme,
        cx,
        on_click,
    )
}

/// Settings action button with an explicit tone and accessibility label (both
/// labels localized through `settings_tr`). Clicks stop propagation so they
/// never reach the card/scrim close handlers.
fn settings_button_toned(
    id: SharedString,
    label: &'static str,
    aria_label: &'static str,
    tone: SettingsButtonTone,
    stop: Option<SettingsFocus>,
    focus: Option<SettingsFocus>,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let label = settings_tr(label);
    let aria_label = settings_tr(aria_label);
    let focused = match stop {
        Some(stop) => focus == Some(stop),
        None => false,
    };
    let base = div()
        .id(id)
        .role(Role::Button)
        .aria_label(aria_label)
        .h(px(28.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .px_3()
        .rounded_md()
        .cursor_pointer()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _ev, window, cx| {
                cx.stop_propagation();
                if let Some(stop) = stop {
                    this.settings_dialog.set_settings_focus(Some(stop));
                }
                on_click(this, window, cx);
            }),
        )
        .child(label);
    let toned = match tone {
        SettingsButtonTone::Primary => base
            .bg(theme.accent)
            .text_color(theme.accent_text)
            .hover(|style| style.bg(theme.accent_hover)),
        SettingsButtonTone::Secondary => base
            .bg(theme.control_bg)
            .text_color(theme.text_secondary)
            .hover(|style| {
                style
                    .bg(theme.control_hover_bg)
                    .text_color(theme.text_primary)
            }),
        SettingsButtonTone::Danger => base
            .bg(theme.critical.opacity(0.12))
            .border_1()
            .border_color(theme.critical.opacity(0.45))
            .text_color(theme.critical)
            .hover(|style| style.bg(theme.critical.opacity(0.2))),
    };
    if focused {
        toned.border_1().border_color(theme.focus_ring)
    } else {
        toned
    }
}

/// Compact secondary action button for inline Appearance rows (Browse… / Clear).
/// Renders disabled (no handler, muted, `cursor_not_allowed`) when `enabled` is
/// false or when no native file picker exists on this target. Clicks stop
/// propagation so they never reach the card/scrim close handlers.
fn settings_small_button(
    id: SharedString,
    label: &'static str,
    aria_label: &'static str,
    enabled: bool,
    stop: SettingsFocus,
    focus: Option<SettingsFocus>,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let text = settings_tr(label);
    let focused = focus == Some(stop);
    let base = div()
        .id(id)
        .role(Role::Button)
        .aria_label(settings_tr(aria_label))
        .h(px(26.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .px_2p5()
        .rounded_md()
        .border_1()
        .border_color(if focused {
            theme.focus_ring
        } else {
            theme.border
        })
        .bg(theme.control_bg)
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .child(text);
    if enabled {
        base.cursor_pointer()
            .text_color(theme.text_secondary)
            .hover(|style| {
                style
                    .bg(theme.control_hover_bg)
                    .text_color(theme.text_primary)
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, window, cx| {
                    cx.stop_propagation();
                    this.settings_dialog.set_settings_focus(Some(stop));
                    on_click(this, window, cx);
                }),
            )
    } else {
        base.text_color(theme.text_secondary)
            .opacity(0.5)
            .cursor_not_allowed()
    }
}

/// One single-line Settings text input (MCP port / API key). The dialog's key
/// handler routes typing to `settings_dialog.mcp_focus`, so the focused field
/// shows the accent border, the caret at its real buffer position and a wash
/// over its selection; a click focuses it.
///
/// `display` must already be masked for the API-key field: the raw key buffer
/// never reaches this helper, and `aria_value` only ever receives `display`.
/// `caret` positions are char indices into the raw draft; the masked display
/// has one bullet per draft character, so they map 1:1.
fn settings_input_field(
    id: &'static str,
    field: McpField,
    display: &str,
    caret: Caret,
    placeholder: &'static str,
    active: bool,
    width: f32,
    theme: &Theme,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let mut el = div()
        .id(id)
        .role(Role::TextInput)
        .aria_label(settings_tr(field.label()))
        .aria_placeholder(settings_tr(placeholder));
    if !display.is_empty() {
        el = el.aria_value(SharedString::from(display.to_owned()));
    }
    let mut el = el
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .flex_none()
        .w(px(width))
        .min_h(px(30.0))
        .px_2p5()
        .py_1()
        .rounded_md()
        .bg(theme.input_bg)
        .border_1()
        .border_color(if active {
            theme.focus_ring
        } else {
            theme.input_border
        })
        .cursor_text()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _ev, _window, cx| {
                cx.stop_propagation();
                this.settings_dialog.focus_mcp_field(field);
                cx.notify();
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, ev: &gpui::MouseDownEvent, _window, cx| {
                cx.stop_propagation();
                this.settings_dialog.focus_mcp_field(field);
                let target = match field {
                    McpField::Port | McpField::GrantMinutes | McpField::TimeoutSecs => {
                        crate::view::text_context_menu::TextMenuTarget::SettingsMcpPort
                    }
                    McpField::ApiKey => {
                        crate::view::text_context_menu::TextMenuTarget::SettingsMcpApiKey
                    }
                };
                this.open_text_context_menu(
                    target,
                    ev.position.x.as_f32(),
                    ev.position.y.as_f32(),
                    cx,
                );
            }),
        );
    // Stage F / task-4: the focused row is painted by the shared preedit-aware
    // helper (same text / selection / caret row; composing text underlined at
    // the caret). A focused empty field keeps this row while a preedit paints.
    let painting_preedit = super::ime_preedit::is_painting();
    if display.is_empty() && !(active && painting_preedit) {
        el = el.child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_sm()
                .text_color(theme.text_muted)
                .child(settings_tr(placeholder)),
        );
        if active {
            el = el.child(div().flex_none().w(px(1.0)).h(px(16.0)).bg(theme.accent));
        }
    } else if active {
        el = el.child(super::ime_preedit::field_row(
            display,
            caret,
            14.0,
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
                .text_sm()
                .text_color(theme.text_primary)
                .child(SharedString::from(display.to_owned())),
        );
    }
    el
}

/// Inline red validation / Host-error sentence under an MCP input row.
fn settings_inline_error(text: &str, theme: &Theme) -> Div {
    div()
        .flex_none()
        .text_xs()
        .text_color(theme.critical)
        .child(SharedString::from(text.to_owned()))
}

// ---------------------------------------------------------------------------
// Page + row builders
// ---------------------------------------------------------------------------

impl ShellView {
    /// Whole-row switch: the row is the hit target and announces
    /// `Role::Switch` + `aria_toggled`.
    fn settings_toggle_row(
        id: &'static str,
        title: &'static str,
        description: &'static str,
        on: bool,
        stop: SettingsFocus,
        focus: Option<SettingsFocus>,
        theme: &Theme,
        cx: &mut Context<ShellView>,
        on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
    ) -> Stateful<Div> {
        let mut row = div()
            .id(id)
            .role(Role::Switch)
            .aria_label(settings_tr(title))
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_4()
            .flex_none()
            .px_3()
            .py_2p5()
            .cursor_pointer()
            .hover(|style| style.bg(theme.hover_bg))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, window, cx| {
                    cx.stop_propagation();
                    this.settings_dialog.set_settings_focus(Some(stop));
                    on_click(this, window, cx);
                }),
            );
        if focus == Some(stop) {
            row = row.border_1().border_color(theme.focus_ring);
        }
        row.child({
            let mut label = div().flex().flex_col().gap_0p5().flex_1().min_w_0().child(
                div()
                    .text_size(px(13.0))
                    .text_color(theme.text_primary)
                    .child(settings_tr(title)),
            );
            if !description.is_empty() {
                label = label.child(
                    div()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child(settings_tr(description)),
                );
            }
            label
        })
        .child(switch_control(theme, on))
    }

    /// Row with a title/description on the left and a dropdown select on the
    /// right. The trigger shows only the Host-projected selected option; its
    /// floating option list is painted by the overlay from
    /// `choice_menu_*` state. Mouse selection and keyboard selection dispatch
    /// through `choice_menu_edit` and never change the selected value locally.
    fn settings_choice_row(
        id: &'static str,
        title: &'static str,
        description: &'static str,
        stop: SettingsFocus,
        dialog: &SettingsDialogState,
        view: &SettingsView,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Div {
        let options = settings_choice_options(stop, view).unwrap_or_default();
        let selected = choice_selected_index(stop, view);
        let focused = dialog.focus == Some(stop);
        let menu_open = dialog.choice_menu_open == Some(stop);
        let selected_label = options
            .iter()
            .find(|(_, index)| *index == selected)
            .map(|(label, _)| label.clone())
            .unwrap_or_else(|| settings_tr("Not set").to_owned());
        let options_for_click = options.clone();
        let trigger = div()
            .id(SharedString::from(format!("{id}-trigger")))
            .role(Role::ComboBox)
            .aria_label(SharedString::from(settings_tr(title)))
            .aria_value(SharedString::from(selected_label.clone()))
            .aria_expanded(menu_open)
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_2()
            .w_full()
            .min_w_0()
            .h(px(30.0))
            .px_2p5()
            .rounded_md()
            .border_1()
            .border_color(if focused || menu_open {
                theme.focus_ring
            } else {
                theme.input_border
            })
            .bg(theme.input_bg)
            .cursor_pointer()
            .hover(|style| style.border_color(theme.focus_ring))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, _window, cx| {
                    cx.stop_propagation();
                    this.settings_dialog.set_settings_focus(Some(stop));
                    if this.settings_dialog.choice_menu_open == Some(stop) {
                        this.settings_dialog.close_choice_menu();
                    } else {
                        this.settings_dialog
                            .open_choice_menu(stop, selected, &options_for_click);
                    }
                    cx.notify();
                }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(13.0))
                    .text_color(theme.text_primary)
                    .child(SharedString::from(selected_label)),
            )
            .child(icons::icon(
                "chevron-down",
                icons::ICON_SM,
                theme.text_secondary,
            ));
        let anchors = dialog.choice_menu_anchors.clone();
        let trigger_probe = div()
            .flex_none()
            .w(px(SETTINGS_SELECT_WIDTH))
            .on_children_prepainted(move |children, _window, _cx| {
                if let Some(bounds) = children.first() {
                    let mut anchors = anchors.borrow_mut();
                    if let Some(entry) = anchors.iter_mut().find(|(row, _)| *row == stop) {
                        entry.1 = *bounds;
                    } else {
                        anchors.push((stop, *bounds));
                    }
                }
            })
            .child(trigger);
        settings_choice_layout(title, description, trigger_probe, focused, theme)
    }

    /// Row with a secondary action button on the right (e.g. Reset defaults).
    fn settings_action_row(
        id: &'static str,
        title: &'static str,
        description: &'static str,
        button_label: &'static str,
        stop: SettingsFocus,
        focus: Option<SettingsFocus>,
        theme: &Theme,
        cx: &mut Context<ShellView>,
        on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
    ) -> Div {
        let mut row = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_4()
            .flex_none()
            .px_3()
            .py_2p5();
        let mut label = div().flex().flex_col().gap_0p5().flex_1().min_w_0().child(
            div()
                .text_size(px(13.0))
                .text_color(theme.text_primary)
                .child(settings_tr(title)),
        );
        if !description.is_empty() {
            label = label.child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(settings_tr(description)),
            );
        }
        row = row.child(label).child(settings_button(
            SharedString::from(format!("{id}-button")),
            settings_tr(button_label),
            false,
            Some(stop),
            focus,
            theme,
            cx,
            on_click,
        ));
        row
    }

    /// Terminal font-family selector for Settings → Appearance.
    ///
    /// The row keeps the Settings config-item layout: label + description on
    /// the left, a full-width dropdown trigger on the right (current font name
    /// + chevron), with **Browse…** preserved underneath. Click / `Enter` /
    /// `Space` open a searchable floating option list (handled by
    /// `route_settings_key`, painted by the overlay from `font_menu_*` state):
    /// each option row is 32 px high, the current Host-projected option
    /// (`settings_appearance_font_index`) is accent-highlighted, and the list
    /// scrolls. Picking an option dispatches
    /// `update_settings_appearance_font_family([label])`; the highlight is
    /// never advanced locally — the Host projection moves it. The adjacent
    /// **Browse…** button opens the native `.ttf`/`.otf` picker and dispatches
    /// the chosen path through the same Host draft action. Values are
    /// persisted by `Save` together with the rest of Appearance.
    fn settings_font_family_row(
        theme: &Theme,
        view: &SettingsView,
        font_focused: bool,
        font_menu_open: bool,
        font_anchor: Rc<RefCell<Option<Bounds<Pixels>>>>,
        browse_enabled: bool,
        focus: Option<SettingsFocus>,
        cx: &mut Context<ShellView>,
    ) -> Div {
        let row = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_4()
            .flex_none()
            .px_3()
            .py_2p5()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(theme.text_primary)
                            .child(settings_tr("Font family")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .whitespace_normal()
                            .child(settings_tr(
                                "Search presets or browse for a .ttf or .otf file.",
                            )),
                    ),
            );

        let browse = settings_small_button(
            SharedString::from("settings-font-browse"),
            "Browse…",
            "Browse for a custom font file",
            browse_enabled,
            SettingsFocus::FontBrowse,
            focus,
            theme,
            cx,
            |this, window, cx| this.settings_browse_font_file(window, cx),
        );

        if view.font_options.is_empty() {
            let family = if view.font_family_text.trim().is_empty() {
                settings_tr("Default font").to_owned()
            } else {
                view.font_family_text.trim().to_owned()
            };
            return row.child(
                div()
                    .flex()
                    .flex_col()
                    .items_end()
                    .gap_1()
                    .flex_none()
                    .child(
                        div()
                            .id("settings-font-family-current")
                            .max_w(px(280.0))
                            .truncate()
                            .text_size(px(13.0))
                            .text_color(theme.text_secondary)
                            .child(SharedString::from(family)),
                    )
                    .child(browse),
            );
        }

        // Current value: the Host-projected selected option wins; fall back to
        // the raw Host family text when the projected index is unset. A custom
        // file path is shown by its file name only (the full path stays the
        // Host value and is used for search/selection).
        let raw_family = usize::try_from(view.font_index)
            .ok()
            .and_then(|index| view.font_options.get(index))
            .cloned()
            .unwrap_or_else(|| view.font_family_text.trim().to_owned());
        let current_display = if raw_family.is_empty() {
            settings_tr("Default font").to_owned()
        } else {
            font_chip_display_label(&raw_family)
        };
        let aria_label = settings_tr("Font family: {name}")
            .replace("{name}", &current_display)
            .to_owned();
        let options_for_open = view.font_options.clone();
        let selected_index = view.font_index;
        let current_for_trigger = current_display.clone();
        let trigger = div()
            .id("settings-font-family-trigger")
            .role(Role::ComboBox)
            .aria_label(SharedString::from(aria_label))
            .aria_value(SharedString::from(current_display))
            .aria_expanded(font_menu_open)
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_2()
            .w_full()
            .min_w_0()
            .h(px(30.0))
            .px_2p5()
            .rounded_md()
            .border_1()
            .border_color(if font_focused || font_menu_open {
                theme.focus_ring
            } else {
                theme.input_border
            })
            .bg(theme.input_bg)
            .cursor_pointer()
            .hover(|style| style.border_color(theme.focus_ring))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, _window, cx| {
                    cx.stop_propagation();
                    this.settings_dialog
                        .set_settings_focus(Some(SettingsFocus::FontFamily));
                    if !this.settings_dialog.font_menu_open && !this.settings_dialog.save_pending {
                        this.settings_dialog
                            .open_font_menu(&options_for_open, selected_index);
                    }
                    cx.notify();
                }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(13.0))
                    .text_color(theme.text_primary)
                    .child(SharedString::from(current_for_trigger)),
            )
            .child(icons::icon(
                "chevron-down",
                icons::ICON_SM,
                theme.text_secondary,
            ));
        // Record the trigger's window-space bounds during prepaint; the popup
        // anchors just below it and is clamped into the viewport.
        let anchor = font_anchor;
        let trigger_probe = div()
            .flex_none()
            .w_full()
            .on_children_prepainted(move |children, _window, _cx| {
                if let Some(bounds) = children.first() {
                    *anchor.borrow_mut() = Some(*bounds);
                }
            })
            .child(trigger);
        row.child(
            div()
                .flex()
                .flex_col()
                .items_end()
                .gap_1()
                .flex_none()
                .w(px(FONT_MENU_WIDTH))
                .child(trigger_probe)
                .child(browse),
        )
    }

    /// Paint the open Appearance font-family dropdown: a full-window
    /// transparent click-catcher plus the popup card, both `deferred` +
    /// `anchored` in window coordinates (`with_priority` above the dialog) so
    /// the tool-window root inset / body scroll clip cannot shift or cut them.
    fn settings_font_menu_layers(
        &self,
        view: &SettingsView,
        theme: &Theme,
        viewport: (f32, f32),
        cx: &mut Context<ShellView>,
    ) -> Vec<AnyElement> {
        let dialog = &self.settings_dialog;
        let filtered = &dialog.font_menu_filtered;
        let visible_rows = filtered.len().clamp(1, FONT_MENU_MAX_VISIBLE_ROWS);
        let list_height = visible_rows as f32 * FONT_MENU_ROW_HEIGHT;
        let popup_height = FONT_MENU_SEARCH_HEIGHT + list_height + FONT_MENU_PADDING * 2.0;
        let width = FONT_MENU_WIDTH;
        let (x, y) = match *dialog.font_menu_anchor.borrow() {
            Some(anchor) => {
                let below = anchor.bottom().as_f32() + 4.0;
                let above = anchor.origin.y.as_f32() - popup_height - 4.0;
                let preferred_y = if below + popup_height <= viewport.1 - 8.0 || above < 8.0 {
                    below
                } else {
                    above
                };
                let preferred_x = anchor.right().as_f32() - width;
                context_menu_origin((preferred_x, preferred_y), (width, popup_height), viewport)
            }
            None => context_menu_origin(
                ((viewport.0 - width - 8.0).max(8.0), 96.0),
                (width, popup_height),
                viewport,
            ),
        };

        // Transparent full-window layer behind the popup: any outside click
        // closes only the dropdown (never Settings or a control behind it) and
        // is swallowed so nothing leaks to the dialog underneath.
        let scrim = div()
            .id("settings-font-menu-scrim")
            .occlude()
            .w(px(viewport.0.max(1.0)))
            .h(px(viewport.1.max(1.0)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, _window, cx| {
                    cx.stop_propagation();
                    this.settings_dialog.close_font_menu();
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _ev, _window, cx| {
                    cx.stop_propagation();
                    this.settings_dialog.close_font_menu();
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|this, _ev, _window, cx| {
                    cx.stop_propagation();
                    this.settings_dialog.close_font_menu();
                    cx.notify();
                }),
            );
        let scrim_layer = deferred(anchored().position(point(px(0.0), px(0.0))).child(scrim))
            .with_priority(10)
            .into_any_element();

        let query = dialog.font_menu_query.clone();
        let query_text = if query.is_empty() {
            settings_tr("Search fonts…").to_owned()
        } else {
            query.clone()
        };
        let query_color = if query.is_empty() {
            theme.text_muted
        } else {
            theme.text_primary
        };
        let search = div()
            .id("settings-font-menu-search")
            .role(Role::SearchInput)
            .aria_label(settings_tr("Search fonts…"))
            .aria_placeholder(settings_tr("Search fonts…"))
            .when(!query.is_empty(), |el| {
                el.aria_value(SharedString::from(query.clone()))
            })
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .flex_none()
            .h(px(FONT_MENU_SEARCH_HEIGHT))
            .px_3()
            .child(icons::icon("search", icons::ICON_SM, theme.text_muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(13.0))
                    .text_color(query_color)
                    .child(SharedString::from(query_text)),
            );

        let mut list = div()
            .id("settings-font-menu-list")
            .role(Role::ListBox)
            .aria_label(settings_tr("Font family options"))
            .flex()
            .flex_col()
            .w_full()
            .flex_none()
            .h(px(list_height))
            .overflow_y_scroll()
            .track_scroll(&dialog.font_menu_scroll);
        if filtered.is_empty() {
            list = list.child(
                div()
                    .id("settings-font-menu-empty")
                    .role(Role::Label)
                    .flex()
                    .items_center()
                    .justify_center()
                    .w_full()
                    .h(px(FONT_MENU_ROW_HEIGHT))
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(settings_tr("No matching fonts")),
            );
        } else {
            for &option_index in filtered {
                let Some(label) = view.font_options.get(option_index).cloned() else {
                    continue;
                };
                let selected = i32::try_from(option_index)
                    .map(|index| index == view.font_index)
                    .unwrap_or(false);
                let highlighted = dialog.font_menu_highlight == Some(option_index);
                let display_label = font_chip_display_label(&label);
                let label_for_click = label.clone();
                let option = div()
                    .id(SharedString::from(format!(
                        "settings-font-option-{option_index}"
                    )))
                    .role(Role::ListBoxOption)
                    .aria_label(SharedString::from(label.clone()))
                    .aria_selected(selected)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .w_full()
                    .h(px(FONT_MENU_ROW_HEIGHT))
                    .flex_none()
                    .px_3()
                    .cursor_pointer()
                    .text_size(px(13.0))
                    .text_color(if selected {
                        theme.text_primary
                    } else {
                        theme.text_secondary
                    })
                    .when(selected, |el| {
                        el.bg(theme.accent_soft).font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(highlighted && !selected, |el| {
                        el.bg(theme.menu_hover_bg).text_color(theme.text_primary)
                    })
                    .when(highlighted, |el| {
                        el.border_1().border_color(theme.focus_ring)
                    })
                    .hover(|style| style.bg(theme.menu_hover_bg).text_color(theme.text_primary))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _ev, window, cx| {
                            cx.stop_propagation();
                            this.settings_dialog.close_font_menu();
                            this.settings_dialog
                                .set_settings_focus(Some(SettingsFocus::FontFamily));
                            this.apply_settings_edit(
                                SettingsEdit::FontFamily(label_for_click.clone()),
                                window,
                                cx,
                            );
                        }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(SharedString::from(display_label)),
                    )
                    .when(selected, |el| {
                        el.child(icons::icon("check", icons::ICON_SM, theme.accent))
                    });
                list = list.child(option);
            }
        }

        let popup = div()
            .id("settings-font-menu")
            .occlude()
            .flex()
            .flex_col()
            .w(px(width))
            .h(px(popup_height))
            .pt(px(FONT_MENU_PADDING))
            .pb(px(FONT_MENU_PADDING))
            .rounded_md()
            .border_1()
            .border_color(theme.menu_border)
            .bg(theme.menu_bg)
            .shadow_lg()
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
            .child(search)
            .child(list);
        let popup_layer = deferred(anchored().position(point(px(x), px(y))).child(popup))
            .with_priority(11)
            .into_any_element();

        vec![scrim_layer, popup_layer]
    }

    /// Paint the open Settings dropdown: a full-window transparent click
    /// catcher plus the option list card in window coordinates (deferred +
    /// anchored above the dialog, viewport-clamped). The selected option comes
    /// from the latest Host projection; clicking an option dispatches the
    /// same edit as the keyboard path.
    fn settings_choice_menu_layers(
        &self,
        view: &SettingsView,
        theme: &Theme,
        viewport: (f32, f32),
        cx: &mut Context<ShellView>,
    ) -> Vec<AnyElement> {
        let dialog = &self.settings_dialog;
        let Some(stop) = dialog.choice_menu_open else {
            return Vec::new();
        };
        let options = &dialog.choice_menu_options;
        if options.is_empty() {
            return Vec::new();
        }
        let visible_rows = options.len().clamp(1, SETTINGS_SELECT_MAX_VISIBLE_ROWS);
        let list_height = visible_rows as f32 * SETTINGS_SELECT_ROW_HEIGHT;
        let popup_height = list_height + SETTINGS_SELECT_PADDING * 2.0;
        let width = SETTINGS_SELECT_WIDTH;
        let anchor = dialog
            .choice_menu_anchors
            .borrow()
            .iter()
            .find(|(row, _)| *row == stop)
            .map(|(_, bounds)| *bounds);
        let (x, y) = match anchor {
            Some(anchor) => {
                let below = anchor.bottom().as_f32() + 4.0;
                let above = anchor.origin.y.as_f32() - popup_height - 4.0;
                let preferred_y = if below + popup_height <= viewport.1 - 8.0 || above < 8.0 {
                    below
                } else {
                    above
                };
                let preferred_x = anchor.right().as_f32() - width;
                context_menu_origin((preferred_x, preferred_y), (width, popup_height), viewport)
            }
            None => context_menu_origin(
                ((viewport.0 - width - 8.0).max(8.0), 96.0),
                (width, popup_height),
                viewport,
            ),
        };

        let scrim = div()
            .id("settings-choice-menu-scrim")
            .occlude()
            .w(px(viewport.0.max(1.0)))
            .h(px(viewport.1.max(1.0)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, _window, cx| {
                    cx.stop_propagation();
                    this.settings_dialog.close_choice_menu();
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _ev, _window, cx| {
                    cx.stop_propagation();
                    this.settings_dialog.close_choice_menu();
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|this, _ev, _window, cx| {
                    cx.stop_propagation();
                    this.settings_dialog.close_choice_menu();
                    cx.notify();
                }),
            );
        let scrim_layer = deferred(anchored().position(point(px(0.0), px(0.0))).child(scrim))
            .with_priority(10)
            .into_any_element();

        let selected = choice_selected_index(stop, view);
        let mut list = div()
            .id("settings-choice-menu-list")
            .role(Role::ListBox)
            .aria_label(settings_tr("Options"))
            .flex()
            .flex_col()
            .w_full()
            .flex_none()
            .h(px(list_height))
            .overflow_y_scroll()
            .track_scroll(&dialog.choice_menu_scroll);
        for (position, (label, index)) in options.iter().enumerate() {
            let option_index = *index;
            let is_selected = option_index == selected;
            let highlighted = option_index == dialog.choice_menu_highlight;
            let label_text = label.clone();
            let option = div()
                .id(SharedString::from(format!(
                    "settings-choice-option-{position}"
                )))
                .role(Role::ListBoxOption)
                .aria_label(SharedString::from(label.clone()))
                .aria_selected(is_selected)
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_2()
                .w_full()
                .h(px(SETTINGS_SELECT_ROW_HEIGHT))
                .flex_none()
                .px_3()
                .cursor_pointer()
                .text_size(px(13.0))
                .text_color(if is_selected {
                    theme.text_primary
                } else {
                    theme.text_secondary
                })
                .when(is_selected, |el| {
                    el.bg(theme.accent_soft).font_weight(FontWeight::SEMIBOLD)
                })
                .when(highlighted && !is_selected, |el| {
                    el.bg(theme.menu_hover_bg).text_color(theme.text_primary)
                })
                .when(highlighted, |el| {
                    el.border_1().border_color(theme.focus_ring)
                })
                .hover(|style| style.bg(theme.menu_hover_bg).text_color(theme.text_primary))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _ev, window, cx| {
                        cx.stop_propagation();
                        this.settings_dialog.close_choice_menu();
                        this.settings_dialog.set_settings_focus(Some(stop));
                        if let Some(edit) = choice_menu_edit(stop, option_index) {
                            this.apply_settings_edit(edit, window, cx);
                        } else {
                            cx.notify();
                        }
                    }),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(SharedString::from(label_text)),
                )
                .when(is_selected, |el| {
                    el.child(icons::icon("check", icons::ICON_SM, theme.accent))
                });
            list = list.child(option);
        }

        let popup = div()
            .id("settings-choice-menu")
            .occlude()
            .flex()
            .flex_col()
            .w(px(width))
            .h(px(popup_height))
            .py(px(SETTINGS_SELECT_PADDING))
            .rounded_md()
            .border_1()
            .border_color(theme.menu_border)
            .bg(theme.menu_bg)
            .shadow_lg()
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
            .child(list);
        let popup_layer = deferred(anchored().position(point(px(x), px(y))).child(popup))
            .with_priority(11)
            .into_any_element();

        vec![scrim_layer, popup_layer]
    }

    /// One numeric Settings text input (font size / scrollback limits). Styled
    /// exactly like the existing MCP inputs; the dialog key handler routes
    /// typing, paste, selection, caret motions and clipboard chords to
    /// `settings_dialog.number_focus`.
    fn settings_number_input_field(
        id: SharedString,
        field: SettingsNumberField,
        display: &str,
        caret: Caret,
        active: bool,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Stateful<Div> {
        let placeholder = settings_tr(field.placeholder());
        let mut el = div()
            .id(id)
            .role(Role::TextInput)
            .aria_label(settings_tr(field.label()))
            .aria_placeholder(placeholder);
        if !display.is_empty() {
            el = el.aria_value(SharedString::from(display.to_owned()));
        }
        let mut el = el
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .flex_none()
            .w(px(SETTINGS_NUMBER_INPUT_WIDTH))
            .min_h(px(30.0))
            .px_2p5()
            .py_1()
            .rounded_md()
            .bg(theme.input_bg)
            .border_1()
            .border_color(if active {
                theme.focus_ring
            } else {
                theme.input_border
            })
            .cursor_text()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, _window, cx| {
                    cx.stop_propagation();
                    this.settings_dialog
                        .set_settings_focus(Some(field.focus_stop()));
                    cx.notify();
                }),
            );
        let painting_preedit = super::ime_preedit::is_painting();
        if display.is_empty() && !(active && painting_preedit) {
            el = el.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .text_color(theme.text_muted)
                    .child(placeholder),
            );
            if active {
                el = el.child(div().flex_none().w(px(1.0)).h(px(16.0)).bg(theme.accent));
            }
        } else if active {
            el = el.child(super::ime_preedit::field_row(
                display,
                caret,
                14.0,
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
                    .text_sm()
                    .text_color(theme.text_primary)
                    .child(SharedString::from(display.to_owned())),
            );
        }
        el
    }

    /// Numeric Settings row: label / concise range hint left, real text input
    /// right, with inline validation under the input when empty or out of
    /// range. Only in-range text is sent through the existing Host draft edit.
    fn settings_number_row(
        id: &'static str,
        title: &'static str,
        description: &'static str,
        field: SettingsNumberField,
        dialog: &SettingsDialogState,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Div {
        let draft = dialog.number_draft(field);
        let active = dialog.number_focus == Some(field);
        let error = number_field_error(field, &draft.text);
        let mut control = div()
            .flex()
            .flex_col()
            .items_end()
            .gap_1()
            .flex_none()
            .child(Self::settings_number_input_field(
                SharedString::from(format!("{id}-input")),
                field,
                &draft.text,
                draft.caret,
                active,
                theme,
                cx,
            ));
        if let Some(error) = error {
            control = control.child(settings_inline_error(&error, theme));
        }
        settings_choice_layout(
            title,
            description,
            control,
            dialog.focus == Some(field.focus_stop()),
            theme,
        )
    }

    // --- General ------------------------------------------------------------

    fn settings_general_page(
        theme: &Theme,
        view: &SettingsView,
        dialog: &SettingsDialogState,
        cx: &mut Context<ShellView>,
    ) -> Div {
        let focus = dialog.focus;
        let confirm_close = view.confirm_close_session;
        let confirm_quit = view.confirm_quit_app;
        let new_page_quick_connect = view.new_page_quick_connect;
        let debug_logging = view.debug_logging_enabled;

        let mut group = settings_group(theme);
        group = group.child(Self::settings_toggle_row(
            "settings-confirm-close",
            "Confirm before closing tabs",
            "",
            confirm_close,
            SettingsFocus::ConfirmClose,
            focus,
            theme,
            cx,
            move |this, window, cx| {
                this.apply_settings_edit(
                    SettingsEdit::ConfirmCloseSession(!confirm_close),
                    window,
                    cx,
                );
            },
        ));
        group = group.child(settings_divider(theme));
        group = group.child(Self::settings_toggle_row(
            "settings-confirm-quit",
            "Confirm before quitting",
            "",
            confirm_quit,
            SettingsFocus::ConfirmQuit,
            focus,
            theme,
            cx,
            move |this, window, cx| {
                this.apply_settings_edit(SettingsEdit::ConfirmQuitApp(!confirm_quit), window, cx);
            },
        ));
        group = group.child(settings_divider(theme));
        group = group.child(Self::settings_toggle_row(
            "settings-new-page-quick-connect",
            "Show Quick Connect on new pages",
            "",
            new_page_quick_connect,
            SettingsFocus::NewPageQuickConnect,
            focus,
            theme,
            cx,
            move |this, window, cx| {
                this.apply_settings_edit(
                    SettingsEdit::NewPageQuickConnect(!new_page_quick_connect),
                    window,
                    cx,
                );
            },
        ));
        group = group.child(settings_divider(theme));
        group = group.child(Self::settings_toggle_row(
            "settings-debug-logging",
            "Debug logging",
            "Write debug logs to the logs folder in the config directory.",
            debug_logging,
            SettingsFocus::DebugLogging,
            focus,
            theme,
            cx,
            move |this, window, cx| {
                this.apply_settings_edit(SettingsEdit::DebugLogging(!debug_logging), window, cx);
            },
        ));
        group = group.child(settings_divider(theme));
        // Real Host-backed language dropdown. Choosing an option emits
        // `set_ui_language`; the trigger follows `settings_language_text`
        // only, so nothing changes until the Host projection echoes back.
        group = group.child(Self::settings_choice_row(
            "settings-language",
            "Language",
            "Applies immediately.",
            SettingsFocus::Language,
            dialog,
            view,
            theme,
            cx,
        ));
        group = group.child(settings_divider(theme));
        group = group.child(Self::settings_action_row(
            "settings-keyboard-shortcuts",
            "Keyboard Shortcuts",
            "",
            "Open",
            SettingsFocus::Shortcuts,
            focus,
            theme,
            cx,
            move |this, window, cx| {
                this.apply_settings_edit(SettingsEdit::OpenShortcuts, window, cx);
            },
        ));

        div()
            .flex()
            .flex_col()
            .gap_3()
            .w_full()
            .flex_none()
            .child(group)
    }

    // --- Appearance ---------------------------------------------------------

    fn settings_appearance_page(
        theme: &Theme,
        view: &SettingsView,
        dialog: &SettingsDialogState,
        cx: &mut Context<ShellView>,
    ) -> Div {
        let styles_focused = dialog.appearance_styles_focus;
        let font_focused = dialog.appearance_font_focus;
        let font_menu_open = dialog.font_menu_open;
        let font_anchor = dialog.font_menu_anchor.clone();
        let font_browse_busy = dialog.font_browse_in_flight || dialog.backup_browse_in_flight;
        let save_pending = dialog.save_pending;
        let font_pick_error = dialog.font_pick_error.as_deref();
        let focus = dialog.focus;
        let font_browse_enabled = font_picker::AVAILABLE && !font_browse_busy && !save_pending;
        let accent = view.accent_index;
        let swatches: Vec<[u8; 3]> = view.accent_swatches(theme.dark).to_vec();
        let light_first = view
            .accent_light_swatches
            .first()
            .copied()
            .unwrap_or([0xff, 0xff, 0xff]);
        let dark_first = view
            .accent_dark_swatches
            .first()
            .copied()
            .unwrap_or([0x20, 0x20, 0x20]);

        let mut page = div().flex().flex_col().gap_4().w_full().flex_none();

        // Theme mode dropdown: System / Light / Dark -> Host indexes 0 / 1 / 2.
        page = page.child(settings_group(theme).child(Self::settings_choice_row(
            "settings-appearance-mode",
            "Theme mode",
            "",
            SettingsFocus::AppearanceMode,
            dialog,
            view,
            theme,
            cx,
        )));

        // Accent swatches: index 0 is Follow system (split light/dark
        // placeholder from the Host swatches); 1..=6 are the presets.
        let mut accent_row = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_4()
            .flex_none()
            .px_3()
            .py_2p5()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(theme.text_primary)
                            .child(settings_tr("Accent colour")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child(settings_tr("Applies immediately.")),
                    ),
            );
        if swatches.is_empty() {
            accent_row = accent_row.child(
                div()
                    .flex_none()
                    .text_size(px(13.0))
                    .text_color(theme.text_secondary)
                    .child(settings_tr(accent_label(accent))),
            );
        } else {
            let mut swatch_row = div().flex().flex_row().items_center().gap_2().flex_none();
            for (index, rgb) in swatches.iter().enumerate() {
                let index_i = i32::try_from(index).unwrap_or(i32::MAX);
                let selected = index_i == accent;
                let swatch_focused = focus == Some(SettingsFocus::Accent(index));
                let mut swatch = div()
                    .id(SharedString::from(format!("settings-accent-{index}")))
                    .role(Role::ListItem)
                    .aria_label(SharedString::from(
                        settings_tr("Accent colour: {name}")
                            .replace("{name}", settings_tr(accent_label(index_i))),
                    ))
                    .aria_selected(selected)
                    .size(px(26.0))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .border_2()
                    .border_color(if swatch_focused {
                        theme.focus_ring
                    } else if selected {
                        theme.text_primary
                    } else {
                        theme.border
                    })
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _ev, window, cx| {
                            cx.stop_propagation();
                            this.settings_dialog
                                .set_settings_focus(Some(SettingsFocus::Accent(index)));
                            this.apply_settings_edit(
                                SettingsEdit::AppearanceAccent(index_i),
                                window,
                                cx,
                            );
                        }),
                    );
                if index == 0 {
                    // Follow system: half light / half dark placeholder, like
                    // the Slint swatch gradient.
                    swatch = swatch.child(
                        div()
                            .size(px(18.0))
                            .rounded_full()
                            .overflow_hidden()
                            .flex()
                            .flex_row()
                            .child(div().w(px(9.0)).h_full().bg(rgba_from_rgb(light_first)))
                            .child(div().w(px(9.0)).h_full().bg(rgba_from_rgb(dark_first))),
                    );
                } else {
                    swatch =
                        swatch.child(div().size(px(18.0)).rounded_full().bg(rgba_from_rgb(*rgb)));
                }
                swatch_row = swatch_row.child(swatch);
            }
            accent_row = accent_row.child(
                div()
                    .flex()
                    .flex_col()
                    .items_end()
                    .gap_1()
                    .flex_none()
                    .child(swatch_row)
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .child(settings_tr(accent_label(accent))),
                    ),
            );
        }
        page = page.child(settings_group(theme).child(accent_row));

        // Reduce motion: persisted immediately by the Host
        // (`set_reduce_motion([bool])`, `[ui] reduce_motion`), projected back
        // as `settings_reduce_motion`, and applied by the Shell both to the
        // Settings open fade below and to GPUI's global
        // `App::set_reduce_motion` (any built-in animation renders static).
        let reduce_motion = view.reduce_motion;
        page = page.child(settings_group(theme).child(Self::settings_toggle_row(
            "settings-reduce-motion",
            "Reduce motion",
            "Turns off non-essential interface animations.",
            reduce_motion,
            SettingsFocus::ReduceMotion,
            focus,
            theme,
            cx,
            move |this, window, cx| {
                this.apply_settings_edit(SettingsEdit::ReduceMotion(!reduce_motion), window, cx);
            },
        )));

        // Terminal Styles manager entry: opens the Host Theme Manager
        // (`open_theme_manager`) through the normal Settings dispatch. The
        // Appearance page is the only place this entry renders; the Host opens
        // its Theme Manager above Settings and the shell key router handles it
        // before Settings, so Settings stays open underneath and Esc closes
        // the Theme Manager first. Tab focuses the button (Enter / Space
        // activate it); a pending save disables it like the Save guard.
        let styles_enabled = terminal_styles_entry_enabled(SettingsTab::Appearance, save_pending);
        let styles_label = settings_tr("Manage terminal styles...");
        let mut styles_button = if styles_enabled {
            settings_button(
                SharedString::from(TERMINAL_STYLES_BUTTON_ID),
                "Manage terminal styles...",
                false,
                Some(SettingsFocus::TerminalStyles),
                focus,
                theme,
                cx,
                |this, window, cx| {
                    this.apply_settings_edit(terminal_styles_manager_edit(), window, cx);
                },
            )
        } else {
            div()
                .id(TERMINAL_STYLES_BUTTON_ID)
                .role(Role::Button)
                .aria_label(styles_label)
                .h(px(28.0))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .px_3()
                .rounded_md()
                .bg(theme.control_bg)
                .text_color(theme.text_secondary)
                .opacity(0.5)
                .cursor_not_allowed()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .child(styles_label)
        };
        if styles_focused && styles_enabled {
            styles_button = styles_button.border_1().border_color(theme.focus_ring);
        }
        let styles_row = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_4()
            .flex_none()
            .px_3()
            .py_2p5()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(theme.text_primary)
                            .child(settings_tr("Terminal styles")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .whitespace_normal()
                            .child(settings_tr("Preview and edit terminal colour schemes.")),
                    ),
            )
            .child(styles_button);
        page = page.child(
            settings_group(theme)
                .child(styles_row)
                .child(settings_divider(theme))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .flex_none()
                        .w_full()
                        .px_3()
                        .py_2p5()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_primary)
                                .child(settings_tr("Preview")),
                        )
                        .child(Self::settings_appearance_preview_box(view, theme)),
                ),
        );

        // Font size: real numeric text input backed by the Host draft action.
        let font_row = Self::settings_number_row(
            "settings-font-size",
            "Font size",
            "6–72 px. Applied to open terminals when you save.",
            SettingsNumberField::FontSize,
            dialog,
            theme,
            cx,
        );

        // Backup value: like a custom primary font option, a long absolute path
        // is shown by its file name only so the row layout stays readable. The
        // full path remains the Host value and is announced through the aria
        // label (and is what Save persists).
        let backup_path = view.backup_font_text.trim().to_owned();
        let backup_value = if backup_path.is_empty() {
            settings_tr("None").to_owned()
        } else {
            font_chip_display_label(&backup_path)
        };
        let backup_has_value = !backup_path.is_empty();
        let backup_aria = if backup_path.is_empty() {
            settings_tr("Backup font").to_owned()
        } else {
            format!("{}: {backup_path}", settings_tr("Backup font"))
        };
        let backup_browse = settings_small_button(
            SharedString::from("settings-backup-font-browse"),
            "Browse…",
            "Browse for a backup font file",
            font_browse_enabled,
            SettingsFocus::BackupFontBrowse,
            focus,
            theme,
            cx,
            |this, window, cx| this.settings_browse_backup_font(window, cx),
        );
        let backup_clear = settings_small_button(
            SharedString::from("settings-backup-font-clear"),
            "Clear",
            "Clear backup font",
            backup_has_value && !save_pending && !font_browse_busy,
            SettingsFocus::BackupFontClear,
            focus,
            theme,
            cx,
            |this, window, cx| this.settings_clear_backup_font(window, cx),
        );
        let backup_row = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_4()
            .flex_none()
            .px_3()
            .py_2p5()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(theme.text_primary)
                            .child(settings_tr("Backup font")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .whitespace_normal()
                            .child(settings_tr("Optional fallback for missing glyphs.")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_end()
                    .gap_1()
                    .flex_none()
                    .child(
                        div()
                            .id("settings-backup-font-value")
                            .aria_label(SharedString::from(backup_aria))
                            .max_w(px(280.0))
                            .truncate()
                            .text_size(px(13.0))
                            .text_color(theme.text_secondary)
                            .child(SharedString::from(backup_value)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .flex_none()
                            .child(backup_browse)
                            .child(backup_clear),
                    ),
            );
        let mut type_group = settings_group(theme);
        type_group = type_group.child(font_row);
        type_group = type_group.child(settings_divider(theme));
        type_group = type_group.child(Self::settings_font_family_row(
            theme,
            view,
            font_focused,
            font_menu_open,
            font_anchor,
            font_browse_enabled,
            focus,
            cx,
        ));
        type_group = type_group.child(settings_divider(theme));
        type_group = type_group.child(backup_row);
        if let Some(hint) = font_picker_unavailable_hint() {
            // Non-Windows fallback: no native file picker, Browse disabled;
            // say so instead of offering a dead button without explanation.
            type_group = type_group.child(settings_divider(theme));
            type_group = type_group.child(
                div()
                    .px_3()
                    .py_2()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .whitespace_normal()
                    .child(settings_tr(hint)),
            );
        }
        page = page.child(type_group);

        if let Some(error) = font_pick_error.filter(|error| !error.trim().is_empty()) {
            page = page.child(
                div()
                    .px_1()
                    .text_xs()
                    .text_color(theme.critical)
                    .whitespace_normal()
                    .child(SharedString::from(error.to_owned())),
            );
        }
        if !view.appearance_status_text.trim().is_empty() {
            let color = if view.appearance_status_is_error() {
                theme.critical
            } else {
                theme.text_muted
            };
            page = page.child(
                div()
                    .px_1()
                    .text_xs()
                    .text_color(color)
                    .child(SharedString::from(settings_status_display(
                        &view.appearance_status_text,
                    ))),
            );
        }
        page
    }

    /// Inline terminal preview on Settings → Appearance, painted from the
    /// Host-rendered `settings_appearance_preview` frame (RGBA8 → BGRA8 img)
    /// over `settings_appearance_preview_background`. Without a frame the box
    /// falls back to the Host surface colour plus a short notice; nothing is
    /// drawn locally.
    fn settings_appearance_preview_box(view: &SettingsView, theme: &Theme) -> Stateful<Div> {
        let surface = super::theme_manager_dialog::rgb_color(view.preview_background);
        let preview = div()
            .id("settings-appearance-preview")
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .w_full()
            .h(px(SETTINGS_APPEARANCE_PREVIEW_HEIGHT))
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
                    .child(settings_tr("No preview available.")),
            ),
        }
    }

    // --- Terminal -----------------------------------------------------------

    fn settings_terminal_page(
        theme: &Theme,
        view: &SettingsView,
        dialog: &SettingsDialogState,
        cx: &mut Context<ShellView>,
    ) -> Div {
        let focus = dialog.focus;
        let auto_copy = view.auto_copy;

        let mut group = settings_group(theme);
        group = group.child(Self::settings_toggle_row(
            "settings-terminal-auto-copy",
            "Auto-copy on select",
            "",
            auto_copy,
            SettingsFocus::AutoCopy,
            focus,
            theme,
            cx,
            move |this, window, cx| {
                this.apply_settings_edit(SettingsEdit::TerminalAutoCopy(!auto_copy), window, cx);
            },
        ));
        group = group.child(settings_divider(theme));
        // Index meanings are the Host's `runtime/settings.rs` helpers:
        // middle click 0 Paste / 1 Do nothing; right click 0 Context menu /
        // 1 Paste / 2 Do nothing; multi-line paste 0 Ask / 1 Paste / 2 Block;
        // wide-line mode 0 Truncate / 1 Wrap.
        group = group.child(Self::settings_choice_row(
            "settings-terminal-middle-click",
            "Middle click",
            "",
            SettingsFocus::MiddleClick,
            dialog,
            view,
            theme,
            cx,
        ));
        group = group.child(settings_divider(theme));
        group = group.child(Self::settings_choice_row(
            "settings-terminal-right-click",
            "Right click",
            "",
            SettingsFocus::RightClick,
            dialog,
            view,
            theme,
            cx,
        ));
        group = group.child(settings_divider(theme));
        group = group.child(Self::settings_choice_row(
            "settings-terminal-multi-line-paste",
            "Multi-line paste",
            "How pasted text with line breaks is handled.",
            SettingsFocus::MultiLinePaste,
            dialog,
            view,
            theme,
            cx,
        ));
        group = group.child(settings_divider(theme));
        group = group.child(Self::settings_choice_row(
            "settings-terminal-wide-line-mode",
            "Wide lines",
            "",
            SettingsFocus::WideLineMode,
            dialog,
            view,
            theme,
            cx,
        ));
        group = group.child(settings_divider(theme));
        group = group.child(Self::settings_number_row(
            "settings-terminal-scrollback-lines",
            "Maximum scrollback lines",
            "100–1,000,000",
            SettingsNumberField::ScrollbackLines,
            dialog,
            theme,
            cx,
        ));
        group = group.child(settings_divider(theme));
        group = group.child(Self::settings_number_row(
            "settings-terminal-scrollback-cells",
            "Maximum scrollback cells",
            "100,000–100,000,000",
            SettingsNumberField::ScrollbackMaxCells,
            dialog,
            theme,
            cx,
        ));
        group = group.child(settings_divider(theme));
        group = group.child(Self::settings_action_row(
            "settings-terminal-reset",
            "Reset terminal defaults",
            "Restore default terminal interactions and scrollback limits.",
            "Reset defaults",
            SettingsFocus::TerminalReset,
            focus,
            theme,
            cx,
            |this, window, cx| {
                this.apply_settings_edit(SettingsEdit::TerminalResetDefaults, window, cx);
            },
        ));

        div()
            .flex()
            .flex_col()
            .gap_4()
            .w_full()
            .flex_none()
            .child(group)
    }

    // --- SFTP ---------------------------------------------------------------

    fn settings_sftp_page(
        theme: &Theme,
        view: &SettingsView,
        dialog: &SettingsDialogState,
        cx: &mut Context<ShellView>,
    ) -> Div {
        let focus = dialog.focus;
        let show_hidden = view.sftp_show_hidden;
        let show_local = view.sftp_show_local_directory;
        let download_dir = view.sftp_download_directory_text.trim().to_owned();
        let download_dir_label = if download_dir.is_empty() {
            settings_tr("System Downloads folder").to_owned()
        } else {
            download_dir.clone()
        };

        let mut page = div().flex().flex_col().gap_4().w_full().flex_none();

        let mut group = settings_group(theme);
        group = group.child(Self::settings_toggle_row(
            "settings-sftp-show-local-directory",
            "Show local directory",
            "When hidden, downloads are saved to the default download directory.",
            show_local,
            SettingsFocus::SftpShowLocalDirectory,
            focus,
            theme,
            cx,
            move |this, window, cx| {
                this.apply_settings_edit(
                    SettingsEdit::SftpShowLocalDirectory(!show_local),
                    window,
                    cx,
                );
            },
        ));
        group = group.child(settings_divider(theme));
        // Default download directory: read-only Host draft value + native folder
        // picker (GPUI `prompt_for_paths`, directories only) + Clear. The Host
        // validates and persists it on Save; empty means the system Downloads
        // folder. Shown regardless of the toggle so it can be prepared first.
        let download_dir_row = div()
            .id("settings-sftp-download-directory")
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_4()
            .flex_none()
            .px_3()
            .py_2p5()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(theme.text_primary)
                            .child(settings_tr("Default download directory")),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_muted)
                            .whitespace_normal()
                            .child(settings_tr(
                                "Leave empty to use the system Downloads folder.",
                            )),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    .flex_none()
                    .child(
                        div()
                            .id("settings-sftp-download-directory-current")
                            .max_w(px(240.0))
                            .truncate()
                            .text_size(px(13.0))
                            .text_color(if download_dir.is_empty() {
                                theme.text_muted
                            } else {
                                theme.text_secondary
                            })
                            .child(SharedString::from(download_dir_label)),
                    )
                    .child(settings_small_button(
                        SharedString::from("settings-sftp-download-directory-browse"),
                        "Browse…",
                        "Browse for a download directory",
                        true,
                        SettingsFocus::SftpDownloadDirectoryBrowse,
                        focus,
                        theme,
                        cx,
                        |this, window, cx| this.settings_browse_download_dir(window, cx),
                    ))
                    .when(!download_dir.is_empty(), |el| {
                        el.child(settings_small_button(
                            SharedString::from("settings-sftp-download-directory-clear"),
                            "Clear",
                            "Clear download directory",
                            true,
                            SettingsFocus::SftpDownloadDirectoryClear,
                            focus,
                            theme,
                            cx,
                            |this, window, cx| {
                                this.apply_settings_edit(
                                    SettingsEdit::SftpDownloadDirectory(String::new()),
                                    window,
                                    cx,
                                );
                            },
                        ))
                    }),
            );
        group = group.child(download_dir_row);
        group = group.child(settings_divider(theme));
        group = group.child(Self::settings_toggle_row(
            "settings-sftp-show-hidden",
            "Show hidden files",
            "",
            show_hidden,
            SettingsFocus::SftpShowHidden,
            focus,
            theme,
            cx,
            move |this, window, cx| {
                this.apply_settings_edit(SettingsEdit::SftpShowHidden(!show_hidden), window, cx);
            },
        ));
        group = group.child(settings_divider(theme));
        // Conflict index: 0 Ask / 1 Replace / 2 Skip / 3 Stop
        // (`SettingsSftpDraft::conflict_index` in runtime/settings.rs).
        group = group.child(Self::settings_choice_row(
            "settings-sftp-conflict",
            "Conflict action",
            "",
            SettingsFocus::SftpConflict,
            dialog,
            view,
            theme,
            cx,
        ));
        page = page.child(group);

        // External editor: options come from the Host projection; the selected
        // index is sent straight back (never guessed from the label).
        let mut editor_group = settings_group(theme);
        let options = view.sftp_editor_options.clone();
        if options.is_empty() {
            // Same label/description header, then the honest empty state.
            editor_group = editor_group.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .flex_none()
                    .px_3()
                    .py_2p5()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(theme.text_primary)
                            .child(settings_tr("External editor")),
                    ),
            );
            editor_group =
                editor_group
                    .child(settings_divider(theme))
                    .child(settings_readonly_row(
                        "Editor options",
                        settings_tr("None"),
                        settings_tr("No external editors detected."),
                        theme,
                    ));
        } else {
            // External editor dropdown, options supplied by the Host
            // projection; choosing sends the selected index back.
            editor_group = editor_group.child(Self::settings_choice_row(
                "settings-sftp-editor",
                "External editor",
                "",
                SettingsFocus::SftpEditor,
                dialog,
                view,
                theme,
                cx,
            ));
        }
        if view.sftp_editor_custom_visible {
            let path = if view.sftp_editor_path_text.trim().is_empty() {
                settings_tr("Not set").to_owned()
            } else {
                view.sftp_editor_path_text.trim().to_owned()
            };
            editor_group =
                editor_group
                    .child(settings_divider(theme))
                    .child(settings_readonly_row(
                        "Custom editor path",
                        &path,
                        "",
                        theme,
                    ));
        }
        page = page.child(editor_group);

        if !view.sftp_status_text.trim().is_empty() {
            let color = if view.sftp_status_is_error() {
                theme.critical
            } else if view.sftp_status_kind_text.trim() == SFTP_STATUS_SAVED {
                theme.success
            } else {
                theme.text_muted
            };
            page = page.child(
                div()
                    .px_1()
                    .text_xs()
                    .text_color(color)
                    .child(SharedString::from(settings_status_display(
                        &view.sftp_status_text,
                    ))),
            );
        }
        page
    }

    // --- Security (master-password actions + read-only managers) -----------

    /// Security tab: status (`已设置` / `已锁定` / `未设置`) + real Host actions
    /// + read-only manager counts.
    ///
    /// The action buttons only send `open_master_password_dialog([kind])`
    /// through [`SettingsEdit::OpenMasterPasswordDialog`]; the Host projection
    /// opens the masked dialog in `auth_dialogs.rs` (which paints above this
    /// overlay and owns every key). Nothing here is changed optimistically and
    /// no master-password value is buffered in Settings. Which actions are
    /// shown is decided by [`master_password_actions`] (mirroring the Host's
    /// Set-when-unset / Change-Remove-Reset-when-set gate). `重置主密码…` is
    /// styled as the destructive action and is placed at the right end; the
    /// Host-projected reset confirmation still requires its explicit red
    /// button (Enter never confirms).
    fn settings_security_page(
        theme: &Theme,
        view: &SettingsView,
        focus: Option<SettingsFocus>,
        cx: &mut Context<ShellView>,
    ) -> Div {
        let master = security_master_status_label(view);
        let master_note = security_master_note(view);

        let mut status_group = settings_group(theme);
        status_group = status_group.child(settings_readonly_row(
            "Master password",
            &master,
            master_note,
            theme,
        ));
        status_group = status_group.child(settings_divider(theme));

        let mut action_row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .w_full()
            .px_3()
            .py_2p5();
        for action in master_password_actions(view) {
            if action == MasterPasswordAction::Reset {
                // Push the destructive action to the right (Slint `.grow`
                // spacer idiom), away from Change / Remove.
                action_row = action_row.child(div().flex_1());
            }
            let tone = if action.is_destructive() {
                // Remove (stops master-password protection) and Reset (deletes
                // protected data) are destructive: critical wash + text. Both
                // still need their explicit dialog confirmation.
                SettingsButtonTone::Danger
            } else if action == MasterPasswordAction::Set {
                SettingsButtonTone::Primary
            } else {
                SettingsButtonTone::Secondary
            };
            action_row = action_row.child(settings_button_toned(
                SharedString::from(action.button_id()),
                action.label(),
                action.aria_label(),
                tone,
                Some(SettingsFocus::MasterAction(action)),
                focus,
                theme,
                cx,
                move |this, window, cx| {
                    this.settings_dialog
                        .set_settings_focus(Some(SettingsFocus::MasterAction(action)));
                    this.apply_settings_edit(
                        SettingsEdit::OpenMasterPasswordDialog(action),
                        window,
                        cx,
                    );
                },
            ));
        }
        status_group = status_group.child(action_row);
        status_group = status_group.child(settings_divider(theme));
        let caption = if view.master_password_set {
            settings_tr(
                "Removing stops protecting saved data. Resetting deletes protected data. Neither can be undone.",
            )
        } else {
            settings_tr("Set a password to encrypt saved sessions and keys.")
        };
        status_group = status_group.child(
            div()
                .px_3()
                .py_2p5()
                .text_xs()
                .text_color(theme.text_muted)
                .child(caption),
        );

        // Managers: read-only counts. No manager action is wired in this pass.
        let mut items_group = settings_group(theme);
        items_group = items_group.child(settings_readonly_row(
            "Known hosts",
            &view.known_hosts_count.to_string(),
            "",
            theme,
        ));
        items_group = items_group.child(settings_divider(theme));
        items_group = items_group.child(settings_readonly_row(
            "Private keys",
            &view.private_keys_count.to_string(),
            "",
            theme,
        ));
        items_group = items_group.child(settings_divider(theme));
        items_group = items_group.child(settings_readonly_row(
            "Proxy profiles",
            &view.proxies_count.to_string(),
            "",
            theme,
        ));

        div()
            .flex()
            .flex_col()
            .gap_4()
            .w_full()
            .flex_none()
            .child(status_group)
            .child(items_group)
    }

    // --- MCP ----------------------------------------------------------------

    /// One immediate-persist MCP numeric row (approval retention / approval
    /// timeout): label + concise hint left, real editable text input right,
    /// inline error or saving status below. Enter commits the draft through
    /// the focused MCP field path; the projected value stays authoritative.
    fn settings_mcp_numeric_row(
        id: &'static str,
        field: McpField,
        title: &'static str,
        description: &'static str,
        placeholder: &'static str,
        saving_label: &'static str,
        dialog: &SettingsDialogState,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Div {
        let draft = dialog.mcp_text(field).to_owned();
        let caret = dialog.mcp_caret(field);
        let active = dialog.mcp_focus == Some(field);
        let error = dialog
            .mcp_numeric_draft(field)
            .and_then(|d| d.error.clone());
        let pending = dialog
            .mcp_numeric_draft(field)
            .is_some_and(|d| d.pending.is_some());
        let mut row = div()
            .flex()
            .flex_col()
            .gap_1()
            .flex_none()
            .px_3()
            .py_2p5()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .text_color(theme.text_primary)
                                    .child(settings_tr(title)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.text_muted)
                                    .child(settings_tr(description)),
                            ),
                    )
                    .child(settings_input_field(
                        id,
                        field,
                        &draft,
                        caret,
                        placeholder,
                        active,
                        SETTINGS_NUMBER_INPUT_WIDTH,
                        theme,
                        cx,
                    )),
            );
        if let Some(error) = error.as_deref() {
            row = row.child(settings_inline_error(error, theme));
        } else if pending {
            row = row.child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(settings_tr(saving_label)),
            );
        }
        row
    }

    /// MCP endpoint settings. Every control here persists immediately through
    /// its own Host setter (there is no MCP draft and `save_settings_all` does
    /// not touch MCP); the projection is the source of truth for every saved
    /// value.
    ///
    /// Port and API key are local free-text drafts (see the module docs): the
    /// port is filtered to five ASCII digits and validated 1–65535 locally, the
    /// key has an explicit masked edit flow and is never painted or copied from
    /// the projection into the buffer. Both wait for the Host projection
    /// before they are considered saved.
    fn settings_mcp_page(
        theme: &Theme,
        view: &SettingsView,
        dialog: &SettingsDialogState,
        cx: &mut Context<ShellView>,
    ) -> Div {
        let focus = dialog.focus;
        let enabled = view.mcp_enabled;
        let view_user = view.mcp_view_user_connections;
        let control_user = view.mcp_control_user_connections;
        let auto_approve = view.mcp_auto_approve_control;
        let port_draft = dialog.mcp_port_draft.clone();
        let port_caret = dialog.mcp_port_caret;
        let port_active = dialog.mcp_focus == Some(McpField::Port);
        let port_pending = dialog.mcp_port_pending.is_some();
        let port_error = dialog.mcp_port_error.clone();
        let key_active = dialog.mcp_focus == Some(McpField::ApiKey);
        let key_editing = dialog.mcp_api_key_editing;
        let key_pending = dialog.mcp_key_pending.is_some();
        let key_clearing = matches!(dialog.mcp_key_pending, Some(McpKeyPending::Clear));
        let key_error = dialog.mcp_key_error.clone();
        let timeout_action_pending = dialog.mcp_timeout_action_pending.is_some();
        let timeout_action_error = dialog.mcp_timeout_action_error.clone();

        let mut page = div().flex().flex_col().gap_4().w_full().flex_none();

        // --- Server: Enable / Listen / Port / API key -----------------------
        let mut server = settings_group(theme);
        server = server.child(Self::settings_toggle_row(
            "settings-mcp-enabled",
            "Enable MCP",
            "Starts the local MCP endpoint for AI clients.",
            enabled,
            SettingsFocus::McpEnabled,
            focus,
            theme,
            cx,
            move |this, window, cx| {
                this.apply_settings_edit(SettingsEdit::McpEnabled(!enabled), window, cx);
            },
        ));
        let resident = view.resident_in_tray;
        server = server.child(Self::settings_toggle_row(
            "settings-resident-in-tray",
            "Keep running in the tray after closing windows",
            "Keep MCP running in the background after all windows close. Reopen or quit from the tray.",
            resident,
            SettingsFocus::ResidentInTray,
            focus,
            theme,
            cx,
            move |this, window, cx| {
                this.apply_settings_edit(SettingsEdit::ResidentInTray(!resident), window, cx);
            },
        ));
        server = server.child(settings_divider(theme));
        server = server.child(Self::settings_choice_row(
            "settings-mcp-listen",
            "Listen address",
            "LAN mode is safer with an API key.",
            SettingsFocus::McpListen,
            dialog,
            view,
            theme,
            cx,
        ));
        server = server.child(settings_divider(theme));

        // --- Port input row --------------------------------------------------
        let mut port_row = div()
            .flex()
            .flex_col()
            .gap_1()
            .flex_none()
            .px_3()
            .py_2p5()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .text_color(theme.text_primary)
                                    .child(settings_tr("Port")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.text_muted)
                                    .child(settings_tr("1–65535. Press Enter or Apply to save.")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .flex_none()
                            .child(settings_input_field(
                                "settings-mcp-port-input",
                                McpField::Port,
                                &port_draft,
                                port_caret,
                                "Enter a port (1–65535)",
                                port_active,
                                150.0,
                                theme,
                                cx,
                            ))
                            .child(settings_button(
                                SharedString::from("settings-mcp-port-apply"),
                                "Apply",
                                false,
                                Some(SettingsFocus::McpPortApply),
                                focus,
                                theme,
                                cx,
                                |this, window, cx| {
                                    this.commit_mcp_port_from_field(window, cx);
                                },
                            )),
                    ),
            );
        if let Some(error) = port_error.as_deref() {
            port_row = port_row.child(settings_inline_error(error, theme));
        } else if port_pending {
            port_row = port_row.child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(settings_tr("Saving port…")),
            );
        }
        server = server.child(port_row);
        server = server.child(settings_divider(theme));

        // --- API key row: masked edit flow + Generate / Copy / Clear ---------
        // The raw stored key is never rendered or copied into the buffer; Copy
        // reads it from the current projection at click time. Like the Slint
        // Settings window, Generate/Copy are only offered while MCP is enabled
        // (rotating the key re-binds the listener). Editing and clearing are
        // explicit Host calls and work regardless of the Enable switch.
        let api_key_set = !view.mcp_api_key_text.trim().is_empty();
        let key_label = settings_tr(mcp_api_key_label(&view.mcp_api_key_text)).to_owned();
        let key_note = if key_editing {
            settings_tr("The key is hidden. Press Enter or Save key to submit.")
        } else if enabled {
            settings_tr(
                "Optional; recommended for LAN. Editing or generating replaces the key immediately.",
            )
        } else {
            settings_tr("Optional; recommended for LAN. Enable MCP to generate or copy the key.")
        };
        let mut key_right = div().flex().flex_col().items_end().gap_1().flex_none();
        if key_editing {
            // One bullet per typed character; the raw buffer never reaches the
            // element tree (not in the painted text, not in aria_value).
            let masked = mask_mcp_secret(dialog.mcp_api_key_draft.as_str());
            let key_caret = dialog.mcp_key_caret;
            key_right = key_right.child(settings_input_field(
                "settings-mcp-api-key-input",
                McpField::ApiKey,
                &masked,
                key_caret,
                "Enter a new API key",
                key_active,
                240.0,
                theme,
                cx,
            ));
            if key_pending {
                key_right = key_right.child(
                    div()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child(settings_tr("Saving key…")),
                );
            } else {
                key_right = key_right.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .flex_none()
                        .child(settings_button(
                            SharedString::from("settings-mcp-save-key"),
                            "Save key",
                            true,
                            Some(SettingsFocus::McpSaveKey),
                            focus,
                            theme,
                            cx,
                            |this, window, cx| {
                                this.commit_mcp_api_key_from_field(window, cx);
                            },
                        ))
                        .child(settings_button(
                            SharedString::from("settings-mcp-cancel-key"),
                            "Cancel",
                            false,
                            Some(SettingsFocus::McpCancelKey),
                            focus,
                            theme,
                            cx,
                            |this, _window, cx| {
                                this.settings_dialog.cancel_mcp_key_edit();
                                cx.notify();
                            },
                        )),
                );
            }
        } else {
            key_right = key_right.child(
                div()
                    .text_size(px(13.0))
                    .text_color(theme.text_secondary)
                    .child(SharedString::from(key_label)),
            );
            if key_pending {
                let busy = if key_clearing {
                    "Clearing key…"
                } else {
                    "Saving key…"
                };
                key_right = key_right.child(
                    div()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child(settings_tr(busy)),
                );
            }
            let mut key_controls = div().flex().flex_row().items_center().gap_2().flex_none();
            key_controls = key_controls.child(settings_button(
                SharedString::from("settings-mcp-edit-key"),
                if api_key_set { "Edit key" } else { "Set key" },
                false,
                Some(SettingsFocus::McpEditKey),
                focus,
                theme,
                cx,
                |this, _window, cx| {
                    this.settings_dialog.begin_mcp_key_edit();
                    cx.notify();
                },
            ));
            if enabled {
                key_controls = key_controls.child(settings_button(
                    SharedString::from("settings-mcp-generate-key"),
                    "Generate key",
                    false,
                    Some(SettingsFocus::McpGenerateKey),
                    focus,
                    theme,
                    cx,
                    |this, window, cx| {
                        this.apply_settings_edit(SettingsEdit::McpGenerateApiKey, window, cx);
                    },
                ));
                if api_key_set {
                    key_controls = key_controls.child(settings_button(
                        SharedString::from("settings-mcp-copy-key"),
                        "Copy key",
                        false,
                        Some(SettingsFocus::McpCopyKey),
                        focus,
                        theme,
                        cx,
                        |this, _window, cx| {
                            let key = this.state().settings.mcp_api_key_text.trim().to_owned();
                            if !key.is_empty() {
                                cx.write_to_clipboard(ClipboardItem::new_string(key));
                            }
                        },
                    ));
                }
            }
            if api_key_set {
                key_controls = key_controls.child(settings_button(
                    SharedString::from("settings-mcp-clear-key"),
                    "Clear key",
                    false,
                    Some(SettingsFocus::McpClearKey),
                    focus,
                    theme,
                    cx,
                    |this, window, cx| {
                        this.clear_mcp_api_key_from_field(window, cx);
                    },
                ));
            }
            key_right = key_right.child(key_controls);
        }

        let mut key_row = div()
            .flex()
            .flex_col()
            .gap_1()
            .flex_none()
            .px_3()
            .py_2p5()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .text_color(theme.text_primary)
                                    .child(settings_tr("API key")),
                            )
                            .child(div().text_xs().text_color(theme.text_muted).child(key_note)),
                    )
                    .child(key_right),
            );
        if let Some(error) = key_error.as_deref() {
            key_row = key_row.child(settings_inline_error(error, theme));
        }
        server = server.child(key_row);
        page = page.child(server);

        // --- Permissions ----------------------------------------------------
        let mut permissions = settings_group(theme);
        permissions = permissions.child(Self::settings_toggle_row(
            "settings-mcp-view-user",
            "View user connections",
            "Let AI view user-created connections.",
            view_user,
            SettingsFocus::McpViewUser,
            focus,
            theme,
            cx,
            move |this, window, cx| {
                this.apply_settings_edit(
                    SettingsEdit::McpViewUserConnections(!view_user),
                    window,
                    cx,
                );
            },
        ));
        permissions = permissions.child(settings_divider(theme));
        permissions = permissions.child(Self::settings_toggle_row(
            "settings-mcp-control-user",
            "Control user connections",
            "Let AI use user-created connections. Requires View.",
            control_user,
            SettingsFocus::McpControlUser,
            focus,
            theme,
            cx,
            move |this, window, cx| {
                this.apply_settings_edit(
                    SettingsEdit::McpControlUserConnections(!control_user),
                    window,
                    cx,
                );
            },
        ));
        permissions = permissions.child(settings_divider(theme));
        permissions = permissions.child(Self::settings_toggle_row(
            "settings-mcp-auto-approve",
            "Auto-approve control",
            "Skip the control approval prompt. Only applies while MCP is enabled.",
            auto_approve,
            SettingsFocus::McpAutoApprove,
            focus,
            theme,
            cx,
            move |this, window, cx| {
                this.apply_settings_edit(
                    SettingsEdit::McpAutoApproveControl(!auto_approve),
                    window,
                    cx,
                );
            },
        ));
        permissions = permissions.child(settings_divider(theme));
        permissions = permissions.child(Self::settings_mcp_numeric_row(
            "settings-mcp-grant-minutes-input",
            McpField::GrantMinutes,
            "Approval retention",
            "1–1440 minutes. Press Enter to save.",
            "1–1440",
            "Saving approval retention…",
            dialog,
            theme,
            cx,
        ));
        permissions = permissions.child(settings_divider(theme));
        permissions = permissions.child(Self::settings_mcp_numeric_row(
            "settings-mcp-timeout-secs-input",
            McpField::TimeoutSecs,
            "Approval timeout",
            "1–3600 seconds. Press Enter to save.",
            "1–3600",
            "Saving approval timeout…",
            dialog,
            theme,
            cx,
        ));
        permissions = permissions.child(settings_divider(theme));
        let mut timeout_action_row =
            div()
                .flex()
                .flex_col()
                .flex_none()
                .child(Self::settings_choice_row(
                    "settings-mcp-timeout-action",
                    "On timeout",
                    "What happens if approval times out.",
                    SettingsFocus::McpTimeoutAction,
                    dialog,
                    view,
                    theme,
                    cx,
                ));
        if let Some(error) = timeout_action_error.as_deref() {
            timeout_action_row = timeout_action_row.child(
                div()
                    .px_3()
                    .pb_2p5()
                    .child(settings_inline_error(error, theme)),
            );
        } else if timeout_action_pending {
            timeout_action_row = timeout_action_row.child(
                div()
                    .px_3()
                    .pb_2p5()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(settings_tr("Saving…")),
            );
        }
        permissions = permissions.child(timeout_action_row);
        page = page.child(permissions);

        // --- Status + host config snippet (read-only) -----------------------
        let status_label = mcp_status_display(&view.mcp_status_text, &view.mcp_boundaries_text);
        let status_color = match mcp_status_tone(&view.mcp_status_text) {
            McpStatusTone::Positive => theme.success,
            McpStatusTone::Warning => theme.caution,
            McpStatusTone::Critical => theme.critical,
            McpStatusTone::Neutral => theme.text_muted,
        };
        let mut status_group = settings_group(theme);
        status_group = status_group.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_4()
                .flex_none()
                .px_3()
                .py_2p5()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_0p5()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(13.0))
                                .text_color(theme.text_primary)
                                .child(settings_tr("Status")),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.text_muted)
                                .child(settings_tr("Listening status.")),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .max_w(px(300.0))
                        .truncate()
                        .text_size(px(13.0))
                        .text_color(status_color)
                        .child(SharedString::from(status_label)),
                ),
        );
        status_group = status_group.child(settings_divider(theme));

        // Host config snippet: read-only monospace block; the dialog body
        // scrolls when the page is taller than the card.
        let snippet = view.mcp_host_config_text.trim_end().to_owned();
        let mut snippet_block = div()
            .flex()
            .flex_col()
            .gap_0p5()
            .flex_none()
            .px_3()
            .py_2p5()
            .child(
                div()
                    .text_size(px(13.0))
                    .text_color(theme.text_primary)
                    .child(settings_tr("MCP configuration")),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(settings_tr(
                        "Connect with Streamable HTTP (/mcp) or SSE (/sse).",
                    )),
            );
        if snippet.is_empty() {
            snippet_block = snippet_block.child(
                div()
                    .mt_1()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(settings_tr("No configuration available.")),
            );
        } else {
            let mut code = div()
                .flex()
                .flex_col()
                .gap_0p5()
                .flex_none()
                .w_full()
                .mt_1()
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(theme.border)
                .bg(theme.input_bg);
            for line in snippet.lines() {
                code = code.child(
                    div()
                        .flex_none()
                        .text_xs()
                        .font_family("Consolas")
                        .text_color(theme.text_secondary)
                        .child(SharedString::from(line.to_owned())),
                );
            }
            snippet_block = snippet_block.child(code);
        }
        status_group = status_group.child(snippet_block);
        page = page.child(status_group);

        page.child(
            div()
                .px_1()
                .text_xs()
                .text_color(theme.text_muted)
                .child(settings_tr(
                    "Changes take effect immediately; Save is not required.",
                )),
        )
    }

    // --- Advanced -----------------------------------------------------------

    /// Read-only diagnostics and runtime paths. Terminal settings (including
    /// scrollback limits and reset) now live on the Terminal tab.
    fn settings_advanced_page(theme: &Theme, view: &SettingsView) -> Div {
        // Read-only diagnostics. The debug-logging state and the absolute log
        // directory path both come straight from the Host projection
        // (`settings_debug_logging_enabled` / `settings_debug_log_dir_text`).
        let debug_log_dir = view.debug_log_dir_text.trim().to_owned();
        let debug_log_dir_display = if debug_log_dir.is_empty() {
            settings_tr("Not reported").to_owned()
        } else {
            debug_log_dir
        };
        let mut diagnostics = settings_group(theme);
        diagnostics = diagnostics.child(settings_readonly_row(
            "Debug logging",
            if view.debug_logging_enabled {
                settings_tr("On")
            } else {
                settings_tr("Off")
            },
            settings_tr("Toggle on the General tab."),
            theme,
        ));
        diagnostics = diagnostics.child(settings_divider(theme));
        // The absolute path gets its own full-width read-only block (the
        // generic read-only row truncates long values at 280 px).
        diagnostics = diagnostics.child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .flex_none()
                .px_3()
                .py_2p5()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_4()
                        .child(
                            div()
                                .text_size(px(13.0))
                                .text_color(theme.text_primary)
                                .child(settings_tr("Debug log folder")),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_xs()
                                .text_color(theme.text_muted)
                                .child(settings_tr("Read-only")),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .flex_none()
                        .w_full()
                        .min_h(px(28.0))
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .border_1()
                        .border_color(theme.border)
                        .bg(theme.input_bg)
                        .font_family("Consolas")
                        .text_xs()
                        .text_color(theme.text_secondary)
                        .child(SharedString::from(debug_log_dir_display)),
                ),
        );
        div()
            .flex()
            .flex_col()
            .gap_4()
            .w_full()
            .flex_none()
            .child(diagnostics)
    }
}

// ---------------------------------------------------------------------------
// Tests (pure logic only: no GPUI window or Host process required)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn mcp_view(port: &str, key: &str) -> SettingsView {
        SettingsView {
            loaded: true,
            mcp_enabled: true,
            mcp_port_text: port.to_owned(),
            mcp_api_key_text: key.to_owned(),
            ..SettingsView::default()
        }
    }

    /// Open the dialog on the MCP tab with the given projected port/key.
    fn open_mcp_dialog(port: &str, key: &str) -> (SettingsDialogState, SettingsView) {
        let view = mcp_view(port, key);
        let mut dialog = SettingsDialogState::default();
        dialog.open = true;
        dialog.begin_open_cycle(&view);
        dialog.select_tab(SettingsTab::Mcp);
        dialog.observe_view(&view);
        (dialog, view)
    }

    /// Open the dialog on the MCP tab with projected approval retention /
    /// timeout / on-timeout values.
    fn open_mcp_approval_dialog(
        grant_minutes: &str,
        timeout_secs: &str,
        allow: bool,
    ) -> (SettingsDialogState, SettingsView) {
        let mut view = mcp_view("18765", "stored-fake-key");
        view.mcp_control_grant_minutes_text = grant_minutes.to_owned();
        view.mcp_consent_timeout_secs_text = timeout_secs.to_owned();
        view.mcp_consent_timeout_allow = allow;
        let mut dialog = SettingsDialogState::default();
        dialog.open = true;
        dialog.begin_open_cycle(&view);
        dialog.select_tab(SettingsTab::Mcp);
        dialog.observe_view(&view);
        (dialog, view)
    }

    /// Replace the port draft through the same append/backspace path the key
    /// handler uses (so filtering, dirty tracking and errors are exercised).
    fn replace_port(dialog: &mut SettingsDialogState, port: &str) {
        dialog.focus_mcp_field(McpField::Port);
        while dialog.backspace_mcp() {}
        for ch in port.chars() {
            let text = ch.to_string();
            dialog.append_mcp_text(&text);
        }
    }

    fn plain_key<'a>(key: &'a str, key_char: Option<&'a str>) -> SettingsKeyInput<'a> {
        SettingsKeyInput {
            key,
            key_char,
            control: false,
            alt: false,
            shift: false,
            platform: false,
            prefer_character_input: false,
        }
    }

    fn projection_with_settings() -> ShellProjection {
        let mut p = ShellProjection::default();
        p.settings_confirm_close_session = true;
        p.settings_confirm_quit_app = false;
        p.new_page_quick_connect = false;
        p.settings_debug_logging_enabled = true;
        p.settings_debug_log_dir_text =
            "C:\\Users\\tester\\AppData\\Roaming\\yshell\\logs".to_owned();
        p.settings_language_text = "zh-CN".to_owned();
        p.settings_reduce_motion = true;
        p.settings_appearance_mode_index = 2;
        p.settings_appearance_accent_index = 3;
        p.settings_appearance_active_accent_light = [1, 2, 3];
        p.settings_appearance_active_accent_dark = [4, 5, 6];
        p.settings_appearance_accent_light_swatches =
            vec![[255, 255, 255], [37, 99, 235], [13, 148, 136]];
        p.settings_appearance_accent_dark_swatches =
            vec![[32, 32, 32], [137, 180, 250], [45, 212, 191]];
        p.settings_appearance_font_family_text = "JetBrains Mono".to_owned();
        p.settings_appearance_font_options =
            vec!["JetBrains Mono".to_owned(), "DejaVu Sans Mono".to_owned()];
        p.settings_appearance_font_index = 0;
        p.settings_appearance_font_size_text = "14".to_owned();
        p.settings_appearance_backup_font_text = "C:\\fonts\\fallback.ttf".to_owned();
        p.settings_appearance_status_text = APPEARANCE_STATUS_SAVED.to_owned();
        p.settings_appearance_preview = Some(ThemePreviewFrame {
            width: 2,
            height: 1,
            cell_width: 8,
            cell_height: 16,
            rgba: vec![1, 2, 3, 255, 4, 5, 6, 255],
        });
        p.settings_appearance_preview_background = [0x10, 0x20, 0x30];
        p.settings_terminal_middle_click_index = 1;
        p.settings_terminal_right_click_index = 2;
        p.settings_terminal_multi_line_paste_index = 1;
        p.settings_terminal_auto_copy = true;
        p.settings_terminal_wide_line_mode_index = 1;
        p.settings_scrollback_lines_text = "10000".to_owned();
        p.settings_scrollback_max_cells_text = "2000000".to_owned();
        p.settings_sftp_show_hidden = true;
        p.settings_sftp_show_local_directory = false;
        p.settings_sftp_download_directory_text = "D:\\Downloads\\yshell".to_owned();
        p.settings_sftp_conflict_index = 2;
        p.settings_sftp_editor_options = vec![
            "System default".to_owned(),
            "Visual Studio Code".to_owned(),
            "Custom".to_owned(),
        ];
        p.settings_sftp_editor_index = 1;
        p.settings_sftp_editor_custom_visible = true;
        p.settings_sftp_editor_path_text = "C:\\tools\\code.exe".to_owned();
        p.settings_sftp_status_kind_text = SFTP_STATUS_SAVED.to_owned();
        p.settings_sftp_status_text = "Saved the SFTP defaults.".to_owned();
        p.settings_master_password_set = true;
        p.settings_master_password_locked = true;
        p.settings_master_password_status_text = "Set".to_owned();
        p.settings_security_known_hosts_count = 3;
        p.settings_security_private_keys_count = 2;
        p.settings_security_proxies_count = 1;
        p.settings_resident_in_tray = true;
        p.settings_mcp_enabled = true;
        p.settings_mcp_port_text = "18765".to_owned();
        p.settings_mcp_listen_lan = true;
        p.settings_mcp_api_key_text = "ys_mcp_secret-test-key".to_owned();
        p.settings_mcp_view_user_connections = true;
        p.settings_mcp_control_user_connections = true;
        p.settings_mcp_auto_approve_control = true;
        p.settings_mcp_control_grant_minutes_text = "30".to_owned();
        p.settings_mcp_consent_timeout_secs_text = "90".to_owned();
        p.settings_mcp_consent_timeout_allow = true;
        p.settings_mcp_status_text = "ready".to_owned();
        p.settings_mcp_boundaries_text = "0.0.0.0:18765".to_owned();
        p.settings_mcp_host_config_text =
            "{\n  \"mcpServers\": {\n    \"gterm\": {\n      \"url\": \"http://0.0.0.0:18765/mcp\"\n    }\n  }\n}"
                .to_owned();
        p
    }

    /// A projection that reports a completed `save_settings_all`.
    fn settled_view() -> SettingsView {
        SettingsView {
            loaded: true,
            sftp_status_kind_text: SFTP_STATUS_SAVED.to_owned(),
            appearance_status_text: APPEARANCE_STATUS_SAVED.to_owned(),
            ..SettingsView::default()
        }
    }

    fn pending_save_dialog() -> SettingsDialogState {
        SettingsDialogState {
            open: true,
            save_pending: true,
            save_started: Some(Instant::now()),
            ..SettingsDialogState::default()
        }
    }

    #[test]
    fn settings_tabs_follow_the_historical_section_order() {
        assert_eq!(
            SettingsTab::ALL.map(SettingsTab::label),
            [
                "General",
                "Appearance",
                "Terminal",
                "Security",
                "MCP",
                "Advanced",
                "SFTP"
            ]
        );
        assert_eq!(SettingsTab::ALL.len(), 7);
        assert_eq!(SettingsTab::default(), SettingsTab::General);
        let count = SettingsTab::ALL.len();
        for (index, tab) in SettingsTab::ALL.iter().enumerate() {
            assert_eq!(tab.next(), SettingsTab::ALL[(index + 1) % count]);
            assert_eq!(
                tab.previous(),
                SettingsTab::ALL[(index + count - 1) % count]
            );
            assert!(!tab.description().is_empty());
        }
        // The new sections sit between Security and SFTP in the cycle.
        assert_eq!(SettingsTab::Security.next(), SettingsTab::Mcp);
        assert_eq!(SettingsTab::Mcp.next(), SettingsTab::Advanced);
        assert_eq!(SettingsTab::Advanced.next(), SettingsTab::Sftp);
        assert_eq!(SettingsTab::Sftp.next(), SettingsTab::General);
        assert_eq!(SettingsTab::General.previous(), SettingsTab::Sftp);
        assert_eq!(SettingsTab::Sftp.previous(), SettingsTab::Advanced);
        assert_eq!(SettingsTab::Mcp.previous(), SettingsTab::Security);
    }

    #[test]
    fn every_tab_icon_is_an_embedded_asset() {
        for tab in SettingsTab::ALL {
            assert!(
                crate::assets::icon_asset_path(tab.icon()).is_some(),
                "tab {} uses an icon that is not embedded: {}",
                tab.label(),
                tab.icon()
            );
        }
    }

    #[test]
    fn from_projection_maps_every_settings_field() {
        let view = SettingsView::from_projection(&projection_with_settings());
        assert!(view.loaded);
        // General.
        assert!(view.confirm_close_session);
        assert!(!view.confirm_quit_app);
        assert!(!view.new_page_quick_connect);
        assert!(view.debug_logging_enabled);
        assert_eq!(
            view.debug_log_dir_text,
            "C:\\Users\\tester\\AppData\\Roaming\\yshell\\logs"
        );
        assert_eq!(view.language_text, "zh-CN");
        // Appearance.
        assert_eq!(view.appearance_mode_index, 2);
        assert_eq!(view.accent_index, 3);
        assert_eq!(view.accent_light_swatches[1], [37, 99, 235]);
        assert_eq!(view.accent_dark_swatches[2], [45, 212, 191]);
        assert_eq!(view.font_family_text, "JetBrains Mono");
        assert_eq!(view.font_options.len(), 2);
        assert_eq!(view.font_index, 0);
        assert_eq!(view.font_size_text, "14");
        assert_eq!(view.backup_font_text, "C:\\fonts\\fallback.ttf");
        assert_eq!(view.appearance_status_text, APPEARANCE_STATUS_SAVED);
        assert_eq!(
            view.preview,
            Some(ThemePreviewFrame {
                width: 2,
                height: 1,
                cell_width: 8,
                cell_height: 16,
                rgba: vec![1, 2, 3, 255, 4, 5, 6, 255],
            })
        );
        assert_eq!(view.preview_background, [0x10, 0x20, 0x30]);
        assert!(view.reduce_motion);
        // Terminal.
        assert_eq!(view.middle_click_index, 1);
        assert_eq!(view.right_click_index, 2);
        assert_eq!(view.multi_line_paste_index, 1);
        assert!(view.auto_copy);
        assert_eq!(view.wide_line_mode_index, 1);
        assert_eq!(view.scrollback_lines_text, "10000");
        assert_eq!(view.scrollback_max_cells_text, "2000000");
        // SFTP.
        assert!(view.sftp_show_hidden);
        assert!(!view.sftp_show_local_directory);
        assert_eq!(view.sftp_download_directory_text, "D:\\Downloads\\yshell");
        assert_eq!(view.sftp_conflict_index, 2);
        assert_eq!(view.sftp_editor_options.len(), 3);
        assert_eq!(view.sftp_editor_index, 1);
        assert!(view.sftp_editor_custom_visible);
        assert_eq!(view.sftp_editor_path_text, "C:\\tools\\code.exe");
        assert_eq!(view.sftp_status_kind_text, SFTP_STATUS_SAVED);
        assert_eq!(view.sftp_status_text, "Saved the SFTP defaults.");
        // Security.
        assert!(view.master_password_set);
        assert!(view.master_password_locked);
        assert_eq!(view.master_password_status_text, "Set");
        assert_eq!(view.known_hosts_count, 3);
        assert_eq!(view.private_keys_count, 2);
        assert_eq!(view.proxies_count, 1);
        // 常驻托盘（Windows），与 MCP 开关独立。
        assert!(view.resident_in_tray);
        // MCP.
        assert!(view.mcp_enabled);
        assert_eq!(view.mcp_port_text, "18765");
        assert!(view.mcp_listen_lan);
        assert_eq!(view.mcp_api_key_text, "ys_mcp_secret-test-key");
        assert!(view.mcp_view_user_connections);
        assert!(view.mcp_control_user_connections);
        assert!(view.mcp_auto_approve_control);
        assert_eq!(view.mcp_control_grant_minutes_text, "30");
        assert_eq!(view.mcp_consent_timeout_secs_text, "90");
        assert!(view.mcp_consent_timeout_allow);
        assert_eq!(view.mcp_status_text, "ready");
        assert_eq!(view.mcp_boundaries_text, "0.0.0.0:18765");
        assert!(view.mcp_host_config_text.contains("\"mcpServers\""));
        assert!(view
            .mcp_host_config_text
            .contains("http://0.0.0.0:18765/mcp"));
        // Advanced drafts.
        assert_eq!(view.scrollback_lines(), Some(10_000));
        assert_eq!(view.scrollback_max_cells(), Some(2_000_000));
    }

    #[test]
    fn resident_in_tray_is_independent_of_mcp_and_dispatches_set_resident_in_tray() {
        // 常驻开启、MCP 关闭：两个开关各自映射，互不推导。
        let mut projection = ShellProjection::default();
        projection.settings_resident_in_tray = true;
        projection.settings_mcp_enabled = false;
        let view = SettingsView::from_projection(&projection);
        assert!(view.resident_in_tray);
        assert!(!view.mcp_enabled);

        // 旧 Host 投影缺字段：常驻与 MCP 都是关闭（serde default）。
        let empty = SettingsView::from_projection(&ShellProjection::default());
        assert!(!empty.resident_in_tray);
        assert!(!empty.mcp_enabled);

        // 开关直接立即发 Host UiCall，不属于 Save draft。
        assert_eq!(
            SettingsEdit::ResidentInTray(true).to_action(),
            ShellAction::HostUiCall {
                method: "set_resident_in_tray",
                args: vec![HostArg::Bool(true)],
            }
        );
        assert_eq!(
            SettingsEdit::ResidentInTray(false).to_action(),
            ShellAction::HostUiCall {
                method: "set_resident_in_tray",
                args: vec![HostArg::Bool(false)],
            }
        );
    }

    #[test]
    fn new_page_quick_connect_defaults_on_and_dispatches_set_new_page_quick_connect() {
        // GPUI initial default is on, and the JSON projection default is on.
        assert!(SettingsView::default().new_page_quick_connect);
        let default_projection =
            ShellProjection::from_value(serde_json::json!({})).expect("empty projection");
        assert!(default_projection.new_page_quick_connect);
        assert!(SettingsView::from_projection(&default_projection).new_page_quick_connect);

        // A projected false turns only this switch off.
        let mut projection = ShellProjection::from_value(serde_json::json!({
            "new_page_quick_connect": false
        }))
        .expect("projection");
        assert!(!projection.new_page_quick_connect);
        let view = SettingsView::from_projection(&projection);
        assert!(!view.new_page_quick_connect);
        assert!(!view.confirm_close_session && !view.mcp_enabled);
        projection.new_page_quick_connect = true;
        assert!(SettingsView::from_projection(&projection).new_page_quick_connect);

        // Clicking / Enter on the toggle emits a JSON bool setter immediately
        // (not part of the Save draft, mirroring resident_in_tray).
        assert_eq!(
            SettingsEdit::NewPageQuickConnect(true).to_action(),
            ShellAction::HostUiCall {
                method: "set_new_page_quick_connect",
                args: vec![HostArg::Bool(true)],
            }
        );
        assert_eq!(
            SettingsEdit::NewPageQuickConnect(false).to_action(),
            ShellAction::HostUiCall {
                method: "set_new_page_quick_connect",
                args: vec![HostArg::Bool(false)],
            }
        );
        // The setter is not the draft Save action.
        assert_ne!(
            SettingsEdit::NewPageQuickConnect(true),
            SettingsEdit::SaveAll
        );
    }

    #[test]
    fn default_view_is_not_loaded_and_carries_no_values() {
        let view = SettingsView::default();
        assert!(!view.loaded);
        assert_eq!(view.save_outcome(), SaveOutcome::Pending);
        assert!(!view.appearance_status_is_error());
        assert!(!view.sftp_status_is_error());
    }

    #[test]
    fn sftp_download_directory_status_and_clear_stop_follow_the_projection() {
        i18n::set_active_language(crate::view::language::Language::ZhCn);
        // An invalid download directory is an SFTP validation rejection.
        let mut view = settled_view();
        view.sftp_status_kind_text = SFTP_STATUS_DOWNLOAD_DIRECTORY_INVALID.to_owned();
        view.sftp_status_text =
            "Choose a valid folder for the default download directory.".to_owned();
        assert!(view.sftp_status_is_error());
        assert_eq!(
            view.save_outcome(),
            SaveOutcome::Failed(Some(SettingsTab::Sftp))
        );
        assert_eq!(
            settings_status_display(&view.sftp_status_text),
            "请选择有效的文件夹作为默认下载目录。"
        );

        // With a configured directory the Clear button is a focus stop; an
        // empty value (system Downloads fallback) hides it.
        let mut with_dir = focus_chain_view();
        with_dir.sftp_download_directory_text = "D:\\Downloads\\yshell".to_owned();
        let stops = stops_for(SettingsTab::Sftp, &with_dir, false);
        assert!(stops.contains(&SettingsFocus::SftpDownloadDirectoryClear));
        assert!(
            stops
                .iter()
                .position(|stop| *stop == SettingsFocus::SftpDownloadDirectoryBrowse)
                < stops
                    .iter()
                    .position(|stop| *stop == SettingsFocus::SftpDownloadDirectoryClear)
        );
        let empty = focus_chain_view();
        assert!(!stops_for(SettingsTab::Sftp, &empty, false)
            .contains(&SettingsFocus::SftpDownloadDirectoryClear));
    }

    #[test]
    fn accent_swatches_follow_the_active_palette() {
        let view = SettingsView::from_projection(&projection_with_settings());
        assert_eq!(view.accent_swatches(false)[0], [255, 255, 255]);
        assert_eq!(view.accent_swatches(true)[0], [32, 32, 32]);
        assert_eq!(view.accent_swatches(false).len(), 3);
        assert_eq!(view.accent_swatches(true).len(), 3);
    }

    #[test]
    fn font_size_only_accepts_in_range_numeric_text() {
        let mut view = SettingsView::default();
        view.font_size_text = "14".to_owned();
        assert_eq!(view.font_size(), Some(14));
        view.font_size_text = " 72 ".to_owned();
        assert_eq!(view.font_size(), Some(72));
        view.font_size_text = "6".to_owned();
        assert_eq!(view.font_size(), Some(6));
        for invalid in ["", "5", "73", "14.5", "abc", "-1", "14px"] {
            view.font_size_text = invalid.to_owned();
            assert_eq!(view.font_size(), None, "`{invalid}` must not be stepped");
        }
    }

    #[test]
    fn number_fields_validate_ranges_and_map_to_existing_host_drafts() {
        use SettingsNumberField as N;
        let cases = [
            (N::FontSize, "6", "72", "5", "73"),
            (N::ScrollbackLines, "100", "1000000", "99", "1000001"),
            (
                N::ScrollbackMaxCells,
                "100000",
                "100000000",
                "99999",
                "100000001",
            ),
        ];
        for (field, min, max, low, high) in cases {
            assert!(field.valid_text(min), "{field:?} accepts its minimum");
            assert!(field.valid_text(max), "{field:?} accepts its maximum");
            assert!(!field.valid_text(low), "{field:?} rejects {low}");
            assert!(!field.valid_text(high), "{field:?} rejects {high}");
            assert!(!field.valid_text(""), "{field:?} rejects an empty draft");
            assert!(!field.valid_text("abc"));
            assert!(number_field_error(field, min).is_none());
            assert!(number_field_error(field, low).is_some());
            assert!(number_field_edit(field, low).is_none());
        }
        assert_eq!(
            number_field_edit(N::FontSize, "15"),
            Some(SettingsEdit::FontSize("15".to_owned()))
        );
        assert_eq!(
            number_field_edit(N::ScrollbackLines, "11000"),
            Some(SettingsEdit::ScrollbackLines("11000".to_owned()))
        );
        assert_eq!(
            number_field_edit(N::ScrollbackMaxCells, "2100000"),
            Some(SettingsEdit::ScrollbackMaxCells("2100000".to_owned()))
        );
        assert!(number_field_edit(N::FontSize, "73").is_none());
        assert!(number_field_edit(N::ScrollbackLines, "").is_none());
    }

    #[test]
    fn scrollback_drafts_only_accept_in_range_integers() {
        let mut view = SettingsView::default();
        view.scrollback_lines_text = "10000".to_owned();
        assert_eq!(view.scrollback_lines(), Some(10_000));
        view.scrollback_lines_text = " 100 ".to_owned();
        assert_eq!(view.scrollback_lines(), Some(100));
        view.scrollback_lines_text = "1000000".to_owned();
        assert_eq!(view.scrollback_lines(), Some(1_000_000));
        for invalid in ["", "99", "1000001", "10000.5", "abc", "-100", "10_000"] {
            view.scrollback_lines_text = invalid.to_owned();
            assert_eq!(
                view.scrollback_lines(),
                None,
                "`{invalid}` must not be stepped"
            );
        }
        view.scrollback_max_cells_text = "2000000".to_owned();
        assert_eq!(view.scrollback_max_cells(), Some(2_000_000));
        view.scrollback_max_cells_text = "100000".to_owned();
        assert_eq!(view.scrollback_max_cells(), Some(100_000));
        view.scrollback_max_cells_text = "100000000".to_owned();
        assert_eq!(view.scrollback_max_cells(), Some(100_000_000));
        for invalid in ["", "99999", "100000001", "2.5", "lots", "-1"] {
            view.scrollback_max_cells_text = invalid.to_owned();
            assert_eq!(
                view.scrollback_max_cells(),
                None,
                "`{invalid}` must not be stepped"
            );
        }
    }

    #[test]
    fn number_fields_support_text_editing_selection_and_projection_sync() {
        use SettingsNumberField as N;
        let mut view = SettingsView {
            loaded: true,
            font_size_text: "14".to_owned(),
            scrollback_lines_text: "10000".to_owned(),
            scrollback_max_cells_text: "2000000".to_owned(),
            ..SettingsView::default()
        };
        let mut dialog = SettingsDialogState::default();
        dialog.open = true;
        dialog.begin_open_cycle(&view);
        dialog.observe_view(&view);
        dialog.set_settings_focus(Some(SettingsFocus::FontSize));
        assert_eq!(dialog.number_focus, Some(N::FontSize));
        assert_eq!(dialog.number_text(N::FontSize), "14");
        assert_eq!(dialog.number_caret(N::FontSize), Caret::at(2));

        // Ctrl+A selection is replaced by the next typed digits.
        assert!(dialog.select_all_number());
        assert!(dialog.append_number_text("72"));
        assert_eq!(dialog.number_text(N::FontSize), "72");
        assert!(dialog.number_valid(N::FontSize));

        // Caret in the middle: insert makes "172" (out of range locally, so
        // it stays local and never reaches the Host draft); Backspace at the
        // caret restores the valid "72".
        assert!(dialog.move_number_caret(Motion::Home, false));
        assert!(dialog.append_number_text("1"));
        assert_eq!(dialog.number_text(N::FontSize), "172");
        assert_eq!(
            dialog.invalid_number_field(),
            Some(N::FontSize),
            "an invalid edit blocks Save instead of persisting the old draft"
        );
        assert!(number_field_edit(N::FontSize, "172").is_none());
        assert!(dialog.backspace_number());
        assert_eq!(dialog.number_text(N::FontSize), "72");
        assert!(dialog.invalid_number_field().is_none());

        // A dirty/focused draft survives projection refreshes; the projection
        // only clears the dirty marker once it echoes the same text.
        assert!(dialog.select_all_number());
        assert!(dialog.append_number_text("20"));
        view.font_size_text = "16".to_owned();
        dialog.observe_view(&view);
        assert_eq!(dialog.number_text(N::FontSize), "20");
        view.font_size_text = "20".to_owned();
        dialog.observe_view(&view);
        assert_eq!(dialog.number_draft(N::FontSize).text.as_str(), "20");
        assert!(!dialog.number_draft(N::FontSize).dirty);

        // A clean, unfocused field adopts the Host projection.
        view.font_size_text = "18".to_owned();
        dialog.set_settings_focus(Some(SettingsFocus::Close));
        dialog.observe_view(&view);
        assert_eq!(dialog.number_text(N::FontSize), "18");

        // Scrollback text fields filter to ASCII digits and cap at 9 digits;
        // Reset defaults clears their local edits so the next projection wins.
        dialog.set_settings_focus(Some(SettingsFocus::ScrollbackLines));
        assert_eq!(dialog.number_text(N::ScrollbackLines), "10000");
        assert!(!dialog.append_number_text("abc"));
        assert!(dialog.select_all_number());
        assert!(dialog.append_number_text("25000x"));
        assert_eq!(dialog.number_text(N::ScrollbackLines), "25000");
        assert!(dialog.select_all_number());
        assert!(dialog.append_number_text("1234567890"));
        assert_eq!(dialog.number_text(N::ScrollbackLines).chars().count(), 9);
        dialog.reset_terminal_number_drafts();
        dialog.observe_view(&view);
        assert_eq!(dialog.number_text(N::ScrollbackLines), "10000");
        assert_eq!(dialog.number_text(N::ScrollbackMaxCells), "2000000");
        assert!(dialog.invalid_number_field().is_none());
    }

    #[test]
    fn save_guard_switches_tabs_to_show_invalid_number_fields() {
        use SettingsNumberField as N;
        let view = SettingsView {
            loaded: true,
            font_size_text: "14".to_owned(),
            scrollback_lines_text: "10000".to_owned(),
            scrollback_max_cells_text: "2000000".to_owned(),
            ..SettingsView::default()
        };

        // Invalid font size typed on Appearance, then the user moves to
        // another tab. Save must switch back to Appearance and focus the field.
        let mut dialog = SettingsDialogState::default();
        dialog.open = true;
        dialog.begin_open_cycle(&view);
        dialog.select_tab(SettingsTab::Appearance);
        dialog.observe_view(&view);
        dialog.set_settings_focus(Some(SettingsFocus::FontSize));
        assert!(dialog.select_all_number());
        assert!(dialog.append_number_text("99"));
        dialog.select_tab(SettingsTab::General);
        assert_eq!(dialog.tab, SettingsTab::General);
        assert_eq!(dialog.invalid_number_field(), Some(N::FontSize));
        assert_eq!(dialog.focus_first_invalid_number(), Some(N::FontSize));
        assert_eq!(dialog.tab, SettingsTab::Appearance);
        assert_eq!(dialog.focus, Some(SettingsFocus::FontSize));
        assert_eq!(dialog.number_focus, Some(N::FontSize));
        dialog.observe_view(&view);
        assert_eq!(dialog.tab, SettingsTab::Appearance);
        assert_eq!(dialog.focus, Some(SettingsFocus::FontSize));
        assert_eq!(dialog.number_focus, Some(N::FontSize));
        assert_eq!(
            dialog.invalid_number_field(),
            Some(N::FontSize),
            "the invalid draft survives the next projection frame"
        );

        // Invalid scrollback lines while on another tab switch to Terminal.
        let mut terminal = SettingsDialogState::default();
        terminal.open = true;
        terminal.begin_open_cycle(&view);
        terminal.select_tab(SettingsTab::Terminal);
        terminal.observe_view(&view);
        terminal.set_settings_focus(Some(SettingsFocus::ScrollbackLines));
        assert!(terminal.select_all_number());
        assert!(terminal.append_number_text("99"));
        terminal.select_tab(SettingsTab::General);
        assert_eq!(terminal.invalid_number_field(), Some(N::ScrollbackLines));
        assert_eq!(
            terminal.focus_first_invalid_number(),
            Some(N::ScrollbackLines)
        );
        assert_eq!(terminal.tab, SettingsTab::Terminal);
        assert_eq!(terminal.focus, Some(SettingsFocus::ScrollbackLines));
        assert_eq!(terminal.number_focus, Some(N::ScrollbackLines));
        terminal.observe_view(&view);
        assert_eq!(terminal.tab, SettingsTab::Terminal);
        assert_eq!(terminal.focus, Some(SettingsFocus::ScrollbackLines));

        // All-valid drafts do not move the tab or focus.
        let mut clean = SettingsDialogState::default();
        clean.open = true;
        clean.begin_open_cycle(&view);
        clean.select_tab(SettingsTab::General);
        assert_eq!(clean.focus_first_invalid_number(), None);
        assert_eq!(clean.tab, SettingsTab::General);
        assert_eq!(clean.focus, None);
    }

    #[test]
    fn sync_numbers_never_clears_dirty_invalid_drafts_for_matching_host_text() {
        use SettingsNumberField as N;
        let mut view = SettingsView {
            loaded: true,
            font_size_text: "14".to_owned(),
            scrollback_lines_text: "10000".to_owned(),
            scrollback_max_cells_text: "2000000".to_owned(),
            ..SettingsView::default()
        };
        let mut dialog = SettingsDialogState::default();
        dialog.open = true;
        dialog.begin_open_cycle(&view);
        dialog.select_tab(SettingsTab::Appearance);
        dialog.observe_view(&view);
        dialog.set_settings_focus(Some(SettingsFocus::FontSize));
        assert!(dialog.select_all_number());
        assert!(dialog.append_number_text("99"));
        assert!(dialog.number_draft(N::FontSize).dirty);

        // Even if a projection reports the same invalid text, the local dirty
        // marker must stay set so Save remains blocked (not silently persisting
        // an older Host draft).
        view.font_size_text = "99".to_owned();
        dialog.observe_view(&view);
        assert!(
            dialog.number_draft(N::FontSize).dirty,
            "an invalid Host echo must not clear the dirty marker"
        );
        assert_eq!(dialog.invalid_number_field(), Some(N::FontSize));

        // A valid draft equal to the Host echo still settles normally.
        view.font_size_text = "20".to_owned();
        assert!(dialog.select_all_number());
        assert!(dialog.append_number_text("20"));
        dialog.observe_view(&view);
        assert!(!dialog.number_draft(N::FontSize).dirty);
        assert!(dialog.invalid_number_field().is_none());

        // A Host projection that is itself invalid is also never allowed to
        // pass the Save guard, even before the user edits the field.
        let mut invalid_host = view.clone();
        invalid_host.font_size_text = "99".to_owned();
        let mut blocked = SettingsDialogState::default();
        blocked.open = true;
        blocked.begin_open_cycle(&invalid_host);
        assert_eq!(blocked.invalid_number_field(), Some(N::FontSize));
    }

    #[test]
    fn choice_menu_options_refresh_from_projection_and_close_when_empty() {
        let mut view = SettingsView {
            loaded: true,
            sftp_editor_options: vec!["first".to_owned(), "second".to_owned()],
            sftp_editor_index: 1,
            ..SettingsView::default()
        };
        let mut dialog = SettingsDialogState::default();
        dialog.open = true;
        dialog.begin_open_cycle(&view);
        dialog.select_tab(SettingsTab::Sftp);
        dialog.observe_view(&view);
        dialog.set_settings_focus(Some(SettingsFocus::SftpEditor));
        let options = settings_choice_options(SettingsFocus::SftpEditor, &view)
            .expect("external editor options");
        dialog.open_choice_menu(
            SettingsFocus::SftpEditor,
            choice_selected_index(SettingsFocus::SftpEditor, &view),
            &options,
        );
        assert_eq!(dialog.choice_menu_highlight, 1);

        // Projection replaces the option list with a single entry: the menu
        // refreshes its labels and converges the vanished highlight to the
        // projected selection.
        view.sftp_editor_options = vec!["only".to_owned()];
        view.sftp_editor_index = 0;
        dialog.observe_view(&view);
        assert_eq!(dialog.choice_menu_open, Some(SettingsFocus::SftpEditor));
        assert_eq!(dialog.choice_menu_options, vec![("only".to_owned(), 0)]);
        assert_eq!(dialog.choice_menu_highlight, 0);
        assert_eq!(dialog.choice_menu_highlight_value(), Some(0));

        // Empty options remove the stop and close the menu.
        view.sftp_editor_options.clear();
        dialog.observe_view(&view);
        assert_eq!(dialog.choice_menu_open, None);
        assert!(dialog.choice_menu_options.is_empty());
    }

    #[test]
    fn settings_dropdowns_follow_projection_and_use_keyboard_menu_actions() {
        let view = SettingsView {
            loaded: true,
            middle_click_index: 1,
            right_click_index: 2,
            multi_line_paste_index: 1,
            wide_line_mode_index: 1,
            sftp_conflict_index: 2,
            sftp_editor_options: vec!["first".to_owned(), "second".to_owned()],
            sftp_editor_index: 1,
            mcp_listen_lan: true,
            ..SettingsView::default()
        };
        let mut dialog = SettingsDialogState::default();
        dialog.open = true;
        dialog.begin_open_cycle(&view);
        dialog.select_tab(SettingsTab::Terminal);
        dialog.observe_view(&view);
        dialog.set_settings_focus(Some(SettingsFocus::MiddleClick));
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("enter", None)),
            SettingsKeyAction::OpenChoiceMenu
        );
        let options = settings_choice_options(SettingsFocus::MiddleClick, &view)
            .expect("middle click options");
        assert_eq!(
            options.iter().map(|(_, index)| *index).collect::<Vec<_>>(),
            vec![0, 1]
        );
        dialog.open_choice_menu(
            SettingsFocus::MiddleClick,
            choice_selected_index(SettingsFocus::MiddleClick, &view),
            &options,
        );
        assert_eq!(dialog.choice_menu_open, Some(SettingsFocus::MiddleClick));
        assert_eq!(dialog.choice_menu_highlight, 1);
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("down", None)),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.choice_menu_highlight, 0, "highlight wraps");
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("space", Some(" "))),
            SettingsKeyAction::ChooseMenuOption
        );
        assert_eq!(dialog.choice_menu_highlight_value(), Some(0));
        // Routing never changes the Host-projected selection by itself.
        assert_eq!(choice_selected_index(SettingsFocus::MiddleClick, &view), 1);
        dialog.close_choice_menu();
        assert_eq!(dialog.choice_menu_open, None);
        assert_eq!(dialog.focus, Some(SettingsFocus::MiddleClick));
        assert_eq!(
            choice_menu_edit(SettingsFocus::MiddleClick, 0),
            Some(SettingsEdit::TerminalMiddleClick(0))
        );
        let editor_options = settings_choice_options(SettingsFocus::SftpEditor, &view)
            .expect("external editor options");
        assert_eq!(
            editor_options
                .iter()
                .map(|(_, index)| *index)
                .collect::<Vec<_>>(),
            vec![0, 1]
        );
        assert_eq!(
            choice_menu_edit(SettingsFocus::SftpEditor, 1),
            Some(SettingsEdit::SftpExternalEditor(1))
        );
        assert_eq!(
            choice_menu_edit(SettingsFocus::McpListen, 1),
            Some(SettingsEdit::McpListenLan(true))
        );
        assert!(settings_choice_options(SettingsFocus::FontSize, &view).is_none());
    }

    #[test]
    fn mcp_status_kind_maps_to_the_slint_sentence_and_tone() {
        assert_eq!(mcp_status_label("disabled", ""), "Off");
        assert_eq!(mcp_status_label("starting", ""), "Starting");
        assert_eq!(mcp_status_label("ready", ""), "On");
        assert_eq!(
            mcp_status_label("ready", "127.0.0.1:18765"),
            "Listening on 127.0.0.1:18765"
        );
        assert_eq!(mcp_status_label("failed", ""), "Failed");
        assert_eq!(
            mcp_status_label("failed", "address in use"),
            "Failed: address in use"
        );
        assert_eq!(
            mcp_status_label("controlling", ""),
            "AI is controlling a terminal"
        );
        assert_eq!(
            mcp_status_label("awaiting-consent", ""),
            "Waiting for approval"
        );
        assert_eq!(mcp_status_label("", ""), "Off");
        assert_eq!(mcp_status_label("something-new", "detail"), "Off");

        assert_eq!(mcp_status_tone("ready"), McpStatusTone::Positive);
        assert_eq!(mcp_status_tone("starting"), McpStatusTone::Warning);
        assert_eq!(mcp_status_tone("controlling"), McpStatusTone::Warning);
        assert_eq!(mcp_status_tone("awaiting-consent"), McpStatusTone::Warning);
        assert_eq!(mcp_status_tone("failed"), McpStatusTone::Critical);
        assert_eq!(mcp_status_tone("disabled"), McpStatusTone::Neutral);
        assert_eq!(mcp_status_tone("something-new"), McpStatusTone::Neutral);
    }

    #[test]
    fn mcp_api_key_is_only_ever_presented_masked() {
        assert_eq!(mcp_api_key_label(""), "Not set");
        assert_eq!(mcp_api_key_label("   "), "Not set");
        assert_eq!(
            mcp_api_key_label("ys_mcp_secret-test-key"),
            "Configured (hidden)"
        );
        // The raw key must never leak into the presentation label.
        assert!(!mcp_api_key_label("ys_mcp_secret-test-key").contains("ys_mcp"));
    }

    #[test]
    fn save_outcome_requires_both_sections_to_report_saved() {
        assert_eq!(settled_view().save_outcome(), SaveOutcome::Saved);

        // SFTP not settled yet.
        let mut view = settled_view();
        view.sftp_status_kind_text = "hint".to_owned();
        assert_eq!(view.save_outcome(), SaveOutcome::Pending);

        // Appearance still showing its hint line.
        let mut view = settled_view();
        view.appearance_status_text =
            "Changes apply to terminals opened after saving; open terminals keep their theme."
                .to_owned();
        assert_eq!(view.save_outcome(), SaveOutcome::Pending);

        // A projection that never loaded settings cannot settle a save.
        let mut view = settled_view();
        view.loaded = false;
        assert_eq!(view.save_outcome(), SaveOutcome::Pending);
    }

    #[test]
    fn save_outcome_surfaces_validation_failures_with_their_section() {
        // Appearance rejection: the Host formats `{field}: {message}`.
        let mut view = settled_view();
        view.appearance_status_text = "font size: font size must be between 6 and 72".to_owned();
        assert!(view.appearance_status_is_error());
        assert!(!view.sftp_status_is_error());
        assert_eq!(
            view.save_outcome(),
            SaveOutcome::Failed(Some(SettingsTab::Appearance))
        );

        // SFTP rejection: Custom editor selected without a path.
        let mut view = settled_view();
        view.sftp_status_kind_text = SFTP_STATUS_CUSTOM_EDITOR_PATH_REQUIRED.to_owned();
        view.sftp_status_text = "Choose the editor executable before saving.".to_owned();
        assert!(view.sftp_status_is_error());
        assert!(!view.appearance_status_is_error());
        assert_eq!(
            view.save_outcome(),
            SaveOutcome::Failed(Some(SettingsTab::Sftp))
        );

        // SFTP is checked first: it is the earlier validator in save order
        // after Appearance; both set means the SFTP status wins.
        let mut view = settled_view();
        view.sftp_status_kind_text = SFTP_STATUS_CUSTOM_EDITOR_PATH_REQUIRED.to_owned();
        view.appearance_status_text = "font size: out of range".to_owned();
        assert_eq!(
            view.save_outcome(),
            SaveOutcome::Failed(Some(SettingsTab::Sftp))
        );
    }

    #[test]
    fn sync_closes_the_dialog_only_after_the_host_reports_a_saved_outcome() {
        let mut dialog = pending_save_dialog();
        let pending = SettingsView {
            loaded: true,
            ..SettingsView::default()
        };
        dialog.sync(&pending);
        assert!(
            dialog.open,
            "a pending projection must keep the dialog open"
        );
        assert!(dialog.save_pending);
        assert!(!dialog.save_failed);

        dialog.sync(&settled_view());
        assert!(!dialog.open, "the saved projection closes the dialog");
        assert!(!dialog.save_pending);
        assert!(!dialog.save_failed);
        assert!(dialog.save_started.is_none());
    }

    #[test]
    fn sync_keeps_the_dialog_open_and_focuses_the_failing_section() {
        let mut dialog = pending_save_dialog();
        dialog.tab = SettingsTab::General;
        let mut failed = settled_view();
        failed.appearance_status_text = "font family: unknown font".to_owned();
        dialog.sync(&failed);
        assert!(dialog.open, "a rejected save must keep the dialog open");
        assert!(!dialog.save_pending);
        assert!(dialog.save_failed);
        assert_eq!(dialog.tab, SettingsTab::Appearance);

        let mut dialog = pending_save_dialog();
        dialog.tab = SettingsTab::General;
        let mut failed = settled_view();
        failed.sftp_status_kind_text = SFTP_STATUS_CUSTOM_EDITOR_PATH_REQUIRED.to_owned();
        dialog.sync(&failed);
        assert!(dialog.open);
        assert!(dialog.save_failed);
        assert_eq!(dialog.tab, SettingsTab::Sftp);
    }

    #[test]
    fn sync_times_out_a_pending_save_without_closing() {
        let mut dialog = SettingsDialogState {
            open: true,
            save_pending: true,
            save_started: Some(Instant::now() - SAVE_TIMEOUT - Duration::from_millis(10)),
            ..SettingsDialogState::default()
        };
        dialog.sync(&SettingsView {
            loaded: true,
            ..SettingsView::default()
        });
        assert!(
            dialog.open,
            "a timeout must never be treated as a successful save"
        );
        assert!(!dialog.save_pending);
        assert!(dialog.save_failed);
    }

    #[test]
    fn sync_clears_transient_state_once_closed() {
        let mut dialog = SettingsDialogState {
            open: false,
            save_pending: true,
            save_failed: true,
            save_started: Some(Instant::now()),
            rendered_open: true,
            ..SettingsDialogState::default()
        };
        dialog.sync(&settled_view());
        assert!(!dialog.open);
        assert!(!dialog.save_pending);
        assert!(!dialog.save_failed);
        assert!(dialog.save_started.is_none());
        assert!(!dialog.rendered_open);
    }

    #[test]
    fn begin_open_cycle_starts_on_general_and_clears_stale_save_state() {
        let mut dialog = SettingsDialogState {
            open: true,
            tab: SettingsTab::Sftp,
            save_pending: true,
            save_failed: true,
            save_started: Some(Instant::now()),
            rendered_open: false,
            ..SettingsDialogState::default()
        };
        dialog.begin_open_cycle(&SettingsView::default());
        assert!(dialog.rendered_open);
        assert_eq!(dialog.tab, SettingsTab::General);
        assert!(!dialog.save_pending);
        assert!(!dialog.save_failed);
        assert!(dialog.save_started.is_none());
    }

    #[test]
    fn settings_edits_map_to_the_exact_host_methods_and_argument_types() {
        use HostArg::{Bool, Int, Str};
        let cases: Vec<(SettingsEdit, &'static str, Vec<HostArg>)> = vec![
            (
                SettingsEdit::ConfirmCloseSession(true),
                "set_confirm_close_session",
                vec![Bool(true)],
            ),
            (
                SettingsEdit::ConfirmQuitApp(false),
                "set_confirm_quit_app",
                vec![Bool(false)],
            ),
            (
                SettingsEdit::DebugLogging(true),
                "set_debug_logging",
                vec![Bool(true)],
            ),
            (
                SettingsEdit::AppearanceMode(2),
                "update_settings_appearance_mode",
                vec![Int(2)],
            ),
            (
                SettingsEdit::AppearanceAccent(5),
                "update_settings_appearance_accent",
                vec![Int(5)],
            ),
            (
                SettingsEdit::ReduceMotion(true),
                "set_reduce_motion",
                vec![Bool(true)],
            ),
            (
                SettingsEdit::ReduceMotion(false),
                "set_reduce_motion",
                vec![Bool(false)],
            ),
            (
                SettingsEdit::FontFamily("Consolas".to_owned()),
                "update_settings_appearance_font_family",
                vec![Str("Consolas".to_owned())],
            ),
            (
                SettingsEdit::ManageTerminalStyles,
                "open_theme_manager",
                vec![],
            ),
            (
                SettingsEdit::FontSize("15".to_owned()),
                "update_settings_appearance_font_size",
                vec![Str("15".to_owned())],
            ),
            (
                SettingsEdit::TerminalAutoCopy(true),
                "update_settings_terminal_auto_copy",
                vec![Bool(true)],
            ),
            (
                SettingsEdit::TerminalMiddleClick(1),
                "update_settings_terminal_middle_click",
                vec![Int(1)],
            ),
            (
                SettingsEdit::TerminalRightClick(2),
                "update_settings_terminal_right_click",
                vec![Int(2)],
            ),
            (
                SettingsEdit::TerminalMultiLinePaste(1),
                "update_settings_terminal_multi_line_paste",
                vec![Int(1)],
            ),
            (
                SettingsEdit::TerminalWideLineMode(1),
                "update_settings_terminal_wide_line_mode",
                vec![Int(1)],
            ),
            (
                SettingsEdit::TerminalResetDefaults,
                "reset_settings_terminal_defaults",
                vec![],
            ),
            (
                SettingsEdit::SftpShowHidden(false),
                "update_settings_sftp_show_hidden",
                vec![Bool(false)],
            ),
            (
                SettingsEdit::SftpShowLocalDirectory(false),
                "update_settings_sftp_show_local_directory",
                vec![Bool(false)],
            ),
            (
                SettingsEdit::SftpDownloadDirectory("D:\\Downloads\\yshell".to_owned()),
                "update_settings_sftp_download_directory",
                vec![Str("D:\\Downloads\\yshell".to_owned())],
            ),
            (
                SettingsEdit::SftpConflictAction(3),
                "update_settings_sftp_conflict_action",
                vec![Int(3)],
            ),
            (
                SettingsEdit::SftpExternalEditor(2),
                "update_settings_sftp_external_editor",
                vec![Int(2)],
            ),
            (
                SettingsEdit::McpEnabled(true),
                "set_mcp_enabled",
                vec![Bool(true)],
            ),
            (
                SettingsEdit::ResidentInTray(true),
                "set_resident_in_tray",
                vec![Bool(true)],
            ),
            (
                SettingsEdit::McpListenLan(true),
                "set_mcp_listen_lan",
                vec![Bool(true)],
            ),
            (
                SettingsEdit::McpViewUserConnections(false),
                "set_mcp_view_user_connections",
                vec![Bool(false)],
            ),
            (
                SettingsEdit::McpControlUserConnections(true),
                "set_mcp_control_user_connections",
                vec![Bool(true)],
            ),
            (
                SettingsEdit::McpAutoApproveControl(true),
                "set_mcp_auto_approve_control",
                vec![Bool(true)],
            ),
            (
                SettingsEdit::McpControlGrantMinutes("30".to_owned()),
                "update_mcp_control_grant_minutes",
                vec![Str("30".to_owned())],
            ),
            (
                SettingsEdit::McpConsentTimeoutSecs("90".to_owned()),
                "update_mcp_consent_timeout_secs",
                vec![Str("90".to_owned())],
            ),
            (
                SettingsEdit::McpConsentTimeoutAllow(true),
                "set_mcp_consent_timeout_allow",
                vec![Bool(true)],
            ),
            (
                SettingsEdit::McpGenerateApiKey,
                "generate_mcp_api_key",
                vec![],
            ),
            (
                SettingsEdit::McpSetPort("8080".to_owned()),
                "update_mcp_port",
                vec![Str("8080".to_owned())],
            ),
            (
                SettingsEdit::McpSetApiKey(McpSecret::new("fake-unit-test-key")),
                "update_mcp_api_key",
                vec![Str("fake-unit-test-key".to_owned())],
            ),
            (
                SettingsEdit::McpClearApiKey,
                "update_mcp_api_key",
                vec![Str(String::new())],
            ),
            (
                SettingsEdit::ScrollbackLines("11000".to_owned()),
                "update_settings_scrollback_lines",
                vec![Str("11000".to_owned())],
            ),
            (
                SettingsEdit::ScrollbackMaxCells("2100000".to_owned()),
                "update_settings_scrollback_max_cells",
                vec![Str("2100000".to_owned())],
            ),
            (SettingsEdit::SaveAll, "save_settings_all", vec![]),
            (
                SettingsEdit::CloseSettings,
                "close_settings_appearance",
                vec![],
            ),
        ];
        for (edit, method, args) in cases {
            match edit.to_action() {
                ShellAction::HostUiCall {
                    method: actual_method,
                    args: actual_args,
                } => {
                    assert_eq!(actual_method, method, "wrong Host method for {edit:?}");
                    assert_eq!(actual_args, args, "wrong Host arguments for {edit:?}");
                }
                other => panic!("{edit:?} must map to HostUiCall, got {other:?}"),
            }
        }
    }

    #[test]
    fn mcp_port_input_keeps_only_five_ascii_digits() {
        // Filter helper: letters, spaces, punctuation, control and full-width
        // digits are not port digits.
        assert_eq!(filter_mcp_port_input("1a2 b3-4５6\n"), "12346");
        assert_eq!(filter_mcp_port_input("abc"), "");

        let (mut dialog, _view) = open_mcp_dialog("", "");
        // Not focused: nothing is appended.
        assert!(!dialog.append_mcp_text("123"));
        dialog.focus_mcp_field(McpField::Port);
        assert!(dialog.append_mcp_text("a1b2c3"));
        assert_eq!(dialog.mcp_text(McpField::Port), "123");
        assert!(dialog.mcp_port_dirty);
        // Control chars and non-ASCII digits are dropped.
        assert!(!dialog.append_mcp_text("\u{0000}\t\n４"));
        assert_eq!(dialog.mcp_text(McpField::Port), "123");
        // The buffer caps at five digits; a later paste adds only what fits.
        assert!(dialog.append_mcp_text("456789"));
        assert_eq!(dialog.mcp_text(McpField::Port), "12345");
        assert!(!dialog.append_mcp_text("6"));
        assert_eq!(dialog.mcp_text(McpField::Port), "12345");
        assert!(!dialog.append_mcp_text("abc"));

        // Pasting into a partially filled buffer keeps the first free digits.
        dialog.mcp_port_draft.clear();
        dialog.focus_mcp_field(McpField::Port);
        assert!(dialog.append_mcp_text("12"));
        assert!(dialog.append_mcp_text("abc34567"));
        assert_eq!(dialog.mcp_text(McpField::Port), "12345");
        // Backspace removes one character and marks the draft dirty.
        dialog.mcp_port_dirty = false;
        assert!(dialog.backspace_mcp());
        assert_eq!(dialog.mcp_text(McpField::Port), "1234");
        assert!(dialog.mcp_port_dirty);
    }

    #[test]
    fn mcp_port_validation_enforces_1_to_65535_without_host_calls() {
        assert_eq!(validate_mcp_port("1"), Ok("1".to_owned()));
        assert_eq!(validate_mcp_port("65535"), Ok("65535".to_owned()));
        assert_eq!(validate_mcp_port(" 8080 "), Ok("8080".to_owned()));
        // Leading zeros are canonicalized for the Host payload.
        assert_eq!(validate_mcp_port("00080"), Ok("80".to_owned()));
        assert_eq!(validate_mcp_port("08080"), Ok("8080".to_owned()));
        for invalid in [
            "",
            "   ",
            "0",
            "00000",
            "65536",
            "99999",
            "12a",
            "-1",
            "+80",
            "80.80",
            "１２３",
        ] {
            assert!(
                validate_mcp_port(invalid).is_err(),
                "`{invalid}` must not be accepted"
            );
        }
        assert_eq!(validate_mcp_port(""), Err("请输入 MCP 端口（1–65535）。"));
        assert_eq!(
            validate_mcp_port("65536"),
            Err("端口必须是 1–65535 之间的数字。")
        );

        // Empty draft: inline Chinese error, no pending marker (no Host call).
        let (mut dialog, _view) = open_mcp_dialog("", "");
        dialog.focus_mcp_field(McpField::Port);
        assert_eq!(dialog.commit_mcp_port(Instant::now(), ""), None);
        assert_eq!(
            dialog.mcp_port_error.as_deref(),
            Some("请输入 MCP 端口（1–65535）。")
        );
        assert!(dialog.mcp_port_pending.is_none());

        // Zero and out-of-range values are rejected the same way.
        assert!(dialog.append_mcp_text("0"));
        assert_eq!(dialog.commit_mcp_port(Instant::now(), ""), None);
        assert_eq!(
            dialog.mcp_port_error.as_deref(),
            Some("端口必须是 1–65535 之间的数字。")
        );
        assert!(dialog.mcp_port_pending.is_none());
        assert!(dialog.backspace_mcp());
        assert!(dialog.append_mcp_text("65536"));
        assert_eq!(dialog.commit_mcp_port(Instant::now(), ""), None);
        assert_eq!(
            dialog.mcp_port_error.as_deref(),
            Some("端口必须是 1–65535 之间的数字。")
        );
        assert!(dialog.mcp_port_pending.is_none());
    }

    #[test]
    fn mcp_port_commit_maps_to_update_mcp_port_and_waits_for_projection() {
        let (mut dialog, mut view) = open_mcp_dialog("18765", "");
        replace_port(&mut dialog, "8080");
        let edit = dialog
            .commit_mcp_port(Instant::now(), "Ready")
            .expect("8080 is a valid port");
        assert_eq!(edit, SettingsEdit::McpSetPort("8080".to_owned()));
        match edit.to_action() {
            ShellAction::HostUiCall { method, args } => {
                assert_eq!(method, "update_mcp_port");
                assert_eq!(args, vec![HostArg::Str("8080".to_owned())]);
            }
            other => panic!("port commit must map to HostUiCall, got {other:?}"),
        }
        assert_eq!(dialog.mcp_port_pending.as_deref(), Some("8080"));
        assert!(dialog.mcp_port_dirty);
        // Pressing Enter again while the same value is in flight is a no-op.
        assert_eq!(dialog.commit_mcp_port(Instant::now(), "Ready"), None);

        // The stale projection still shows the old port: nothing is claimed.
        dialog.sync_mcp_at(&view, Instant::now());
        assert_eq!(dialog.mcp_port_pending.as_deref(), Some("8080"));
        assert_eq!(dialog.mcp_text(McpField::Port), "8080");
        assert!(dialog.mcp_port_error.is_none());

        // Only the matching Host echo settles the commit and clears the draft.
        view.mcp_port_text = "8080".to_owned();
        dialog.sync_mcp_at(&view, Instant::now());
        assert!(dialog.mcp_port_pending.is_none());
        assert!(!dialog.mcp_port_dirty);
        assert_eq!(dialog.mcp_text(McpField::Port), "8080");
        assert!(dialog.mcp_port_error.is_none());

        // Leading zeros are canonicalized in the Host payload.
        let (mut dialog, _view) = open_mcp_dialog("", "");
        replace_port(&mut dialog, "00080");
        assert_eq!(
            dialog.commit_mcp_port(Instant::now(), ""),
            Some(SettingsEdit::McpSetPort("80".to_owned()))
        );
    }

    #[test]
    fn mcp_port_draft_survives_refresh_while_focused_or_dirty() {
        let (mut dialog, mut view) = open_mcp_dialog("18765", "");

        // Clean + unfocused: the Host value is adopted.
        view.mcp_port_text = "8081".to_owned();
        dialog.sync_mcp_at(&view, Instant::now());
        assert_eq!(dialog.mcp_text(McpField::Port), "8081");

        // Focused (even clean): a refresh must not clobber the buffer.
        dialog.focus_mcp_field(McpField::Port);
        view.mcp_port_text = "8082".to_owned();
        dialog.sync_mcp_at(&view, Instant::now());
        assert_eq!(dialog.mcp_text(McpField::Port), "8081");

        // Unfocused + clean again: adopt the latest Host value.
        dialog.blur_mcp_fields();
        dialog.sync_mcp_at(&view, Instant::now());
        assert_eq!(dialog.mcp_text(McpField::Port), "8082");

        // Unfocused but dirty: keep the user's edit across refreshes.
        dialog.focus_mcp_field(McpField::Port);
        assert!(dialog.backspace_mcp());
        dialog.blur_mcp_fields();
        view.mcp_port_text = "9999".to_owned();
        dialog.sync_mcp_at(&view, Instant::now());
        assert_eq!(dialog.mcp_text(McpField::Port), "808");
        assert!(dialog.mcp_port_dirty);

        // Committing the retained draft resolves against the matching echo.
        assert_eq!(
            dialog.commit_mcp_port(Instant::now(), ""),
            Some(SettingsEdit::McpSetPort("808".to_owned()))
        );
        view.mcp_port_text = "808".to_owned();
        dialog.sync_mcp_at(&view, Instant::now());
        assert!(!dialog.mcp_port_dirty);
        assert_eq!(dialog.mcp_text(McpField::Port), "808");
    }

    #[test]
    fn mcp_port_edit_while_pending_keeps_the_newer_draft() {
        let (mut dialog, mut view) = open_mcp_dialog("18765", "");
        replace_port(&mut dialog, "808");
        assert!(dialog.commit_mcp_port(Instant::now(), "").is_some());
        // Typing is still allowed for the port while the echo is in flight.
        assert!(dialog.append_mcp_text("9"));
        assert_eq!(dialog.mcp_text(McpField::Port), "8089");
        // The echo for the older sent value resolves the pending marker but
        // must not overwrite the newer draft.
        view.mcp_port_text = "808".to_owned();
        dialog.sync_mcp_at(&view, Instant::now());
        assert!(dialog.mcp_port_pending.is_none());
        assert_eq!(dialog.mcp_text(McpField::Port), "8089");
        assert!(dialog.mcp_port_dirty);
        // The newer draft can then be committed on its own.
        assert_eq!(
            dialog.commit_mcp_port(Instant::now(), ""),
            Some(SettingsEdit::McpSetPort("8089".to_owned()))
        );
        view.mcp_port_text = "8089".to_owned();
        dialog.sync_mcp_at(&view, Instant::now());
        assert!(!dialog.mcp_port_dirty);
        assert_eq!(dialog.mcp_text(McpField::Port), "8089");
    }

    #[test]
    fn mcp_api_key_edit_filters_requires_non_empty_and_masks() {
        assert_eq!(
            validate_mcp_api_key("  fake-key  "),
            Ok("fake-key".to_owned())
        );
        assert_eq!(
            validate_mcp_api_key("   "),
            Err("密钥不能为空；如需清除已保存的密钥，请点击“清除密钥”。")
        );
        assert_eq!(filter_mcp_api_key_input("a\nb\tc\rd\u{0000}"), "abcd");

        // Empty / whitespace-only drafts: inline error, no Host call.
        let (mut dialog, view) = open_mcp_dialog("18765", "");
        dialog.select_tab(SettingsTab::Mcp);
        dialog.begin_mcp_key_edit();
        assert!(dialog.mcp_api_key_editing);
        assert_eq!(dialog.mcp_focus, Some(McpField::ApiKey));
        assert!(!dialog.append_mcp_text("\n\t\u{0000}"));
        assert_eq!(dialog.commit_mcp_api_key(Instant::now(), ""), None);
        assert_eq!(
            dialog.mcp_key_error.as_deref(),
            Some("密钥不能为空；如需清除已保存的密钥，请点击“清除密钥”。")
        );
        assert!(dialog.mcp_key_pending.is_none());
        assert!(dialog.append_mcp_text("   "));
        assert_eq!(dialog.commit_mcp_api_key(Instant::now(), ""), None);
        assert!(dialog.mcp_key_pending.is_none());

        // A non-empty key is trimmed, sent as HostArg::Str and masked on screen.
        dialog.mcp_api_key_draft.clear();
        dialog.mcp_key_error = None;
        assert!(dialog.append_mcp_text("  fake-key-1\n"));
        assert_eq!(dialog.mcp_text(McpField::ApiKey), "  fake-key-1");
        let masked = mask_mcp_secret(dialog.mcp_text(McpField::ApiKey));
        assert_eq!(masked.chars().count(), "  fake-key-1".chars().count());
        assert!(masked.chars().all(|ch| ch == '•'));
        assert!(!masked.contains("fake-key"));
        let edit = dialog
            .commit_mcp_api_key(Instant::now(), "Ready")
            .expect("non-empty key");
        match edit.to_action() {
            ShellAction::HostUiCall { method, args } => {
                assert_eq!(method, "update_mcp_api_key");
                assert_eq!(args, vec![HostArg::Str("fake-key-1".to_owned())]);
            }
            other => panic!("key commit must map to HostUiCall, got {other:?}"),
        }
        assert!(dialog.mcp_key_pending.is_some());
        assert_eq!(dialog.mcp_key_error, None);
        // Edits/backspace are frozen while the key echo is in flight.
        assert!(!dialog.append_mcp_text("x"));
        assert!(!dialog.backspace_mcp());
        assert_eq!(dialog.mcp_text(McpField::ApiKey), "  fake-key-1");
        // A duplicate commit while pending emits nothing.
        assert_eq!(dialog.commit_mcp_api_key(Instant::now(), "Ready"), None);

        // Old (empty) projection: still pending, still editing.
        dialog.sync_mcp_at(&view, Instant::now());
        assert!(dialog.mcp_key_pending.is_some());
        assert!(dialog.mcp_api_key_editing);
        // Matching projection settles the commit, drops the secret buffer and
        // closes the edit row; the stored projection now reports "configured".
        let mut host_view = view;
        host_view.mcp_api_key_text = "fake-key-1".to_owned();
        dialog.sync_mcp_at(&host_view, Instant::now());
        assert!(dialog.mcp_key_pending.is_none());
        assert!(!dialog.mcp_api_key_editing);
        assert!(dialog.mcp_api_key_draft.as_str().is_empty());
        assert_eq!(dialog.mcp_focus, None);
        assert!(dialog.mcp_key_error.is_none());
    }

    #[test]
    fn mcp_api_key_clear_and_generate_use_the_host_semantics() {
        let (mut dialog, mut view) = open_mcp_dialog("18765", "stored-fake-key");
        let edit = dialog
            .clear_mcp_api_key(Instant::now(), "")
            .expect("explicit clear is enabled while a key is stored");
        assert_eq!(edit, SettingsEdit::McpClearApiKey);
        match edit.to_action() {
            ShellAction::HostUiCall { method, args } => {
                assert_eq!(method, "update_mcp_api_key");
                assert_eq!(args, vec![HostArg::Str(String::new())]);
            }
            other => panic!("clear must map to HostUiCall, got {other:?}"),
        }
        assert!(!dialog.mcp_api_key_editing);
        assert_eq!(dialog.mcp_focus, None);
        assert!(dialog.mcp_key_pending.is_some());

        // Old non-empty projection does not clear the pending marker.
        dialog.sync_mcp_at(&view, Instant::now());
        assert!(dialog.mcp_key_pending.is_some());
        view.mcp_api_key_text.clear();
        dialog.sync_mcp_at(&view, Instant::now());
        assert!(dialog.mcp_key_pending.is_none());
        assert!(dialog.mcp_key_error.is_none());

        // Generate replaces the stored key through the Host: any local edit is
        // dropped so it cannot race the generated projection.
        let (mut dialog, _view) = open_mcp_dialog("18765", "stored-fake-key");
        dialog.begin_mcp_key_edit();
        assert!(dialog.append_mcp_text("pending-fake"));
        assert!(dialog.commit_mcp_api_key(Instant::now(), "").is_some());
        dialog.on_mcp_generate_key();
        assert!(!dialog.mcp_api_key_editing);
        assert!(dialog.mcp_api_key_draft.as_str().is_empty());
        assert!(dialog.mcp_key_pending.is_none());
        assert!(dialog.mcp_key_error.is_none());
        assert_eq!(dialog.mcp_focus, None);
    }

    #[test]
    fn mcp_host_error_status_text_is_surfaced_while_draft_is_kept() {
        let (mut dialog, _view) = open_mcp_dialog("18765", "");
        replace_port(&mut dialog, "8080");
        assert!(dialog.commit_mcp_port(Instant::now(), "Ready").is_some());
        // Baseline / unrelated methods are ignored.
        dialog.observe_status("Ready");
        assert!(dialog.mcp_port_pending.is_some());
        dialog.observe_status("update_mcp_api_key: unrelated");
        assert!(dialog.mcp_port_pending.is_some());
        assert!(dialog.mcp_port_error.is_none());

        // Worker error for the matching method: keep the draft, show detail.
        dialog.observe_status("update_mcp_port: disk full or read-only config");
        assert!(dialog.mcp_port_pending.is_none());
        assert_eq!(
            dialog.mcp_port_error.as_deref(),
            Some("端口保存失败：disk full or read-only config")
        );
        assert_eq!(dialog.mcp_text(McpField::Port), "8080");
        assert!(dialog.mcp_port_dirty);
        // Re-committing the kept draft clears the error and sends again.
        assert!(dialog
            .commit_mcp_port(
                Instant::now(),
                "update_mcp_port: disk full or read-only config"
            )
            .is_some());
        assert!(dialog.mcp_port_error.is_none());
        // The identical stale status text does not fail the retry.
        dialog.observe_status("update_mcp_port: disk full or read-only config");
        assert!(dialog.mcp_port_pending.is_some());
        assert!(dialog.mcp_port_error.is_none());

        // API-key errors are attributed to the key row and keep the masked draft.
        let (mut dialog, _view) = open_mcp_dialog("18765", "");
        dialog.begin_mcp_key_edit();
        assert!(dialog.append_mcp_text("fake-key"));
        assert!(dialog.commit_mcp_api_key(Instant::now(), "Ready").is_some());
        dialog.observe_status("update_mcp_port: not my call");
        assert!(dialog.mcp_key_pending.is_some());
        assert!(dialog.mcp_key_error.is_none());
        dialog.observe_status("update_mcp_api_key: permission denied");
        assert!(dialog.mcp_key_pending.is_none());
        assert_eq!(
            dialog.mcp_key_error.as_deref(),
            Some("保存密钥失败：permission denied")
        );
        assert!(dialog.mcp_api_key_editing);
        assert_eq!(dialog.mcp_text(McpField::ApiKey), "fake-key");
        assert!(dialog.mcp_focus == Some(McpField::ApiKey));
        // Editing again clears the error.
        assert!(dialog.append_mcp_text("2"));
        assert!(dialog.mcp_key_error.is_none());

        // Clearing uses a distinct error prefix.
        let (mut dialog, _view) = open_mcp_dialog("18765", "stored-fake-key");
        assert!(dialog.clear_mcp_api_key(Instant::now(), "").is_some());
        dialog.observe_status("update_mcp_api_key: could not write config");
        assert_eq!(
            dialog.mcp_key_error.as_deref(),
            Some("清除密钥失败：could not write config")
        );
    }

    #[test]
    fn mcp_commit_times_out_without_claiming_success_and_settles_on_late_echo() {
        let now = Instant::now();
        let (mut dialog, mut view) = open_mcp_dialog("18765", "");
        replace_port(&mut dialog, "8080");
        assert!(dialog.commit_mcp_port(now, "").is_some());
        // Still the old projection one millisecond before the deadline.
        dialog.sync_mcp_at(&view, now + MCP_COMMIT_TIMEOUT - Duration::from_millis(1));
        assert!(dialog.mcp_port_pending.is_some());
        assert!(dialog.mcp_port_error.is_none());
        // Deadline passes: timeout error, draft kept, no fake save.
        dialog.sync_mcp_at(&view, now + MCP_COMMIT_TIMEOUT + Duration::from_millis(1));
        assert!(dialog.mcp_port_pending.is_none());
        assert_eq!(
            dialog.mcp_port_error.as_deref(),
            Some("保存端口超时，请重试。")
        );
        assert_eq!(dialog.mcp_text(McpField::Port), "8080");
        assert!(dialog.mcp_port_dirty);
        // A late matching echo still settles the kept draft and clears the
        // timeout error.
        view.mcp_port_text = "8080".to_owned();
        dialog.sync_mcp_at(&view, now + MCP_COMMIT_TIMEOUT + Duration::from_secs(1));
        assert!(!dialog.mcp_port_dirty);
        assert!(dialog.mcp_port_error.is_none());

        // API key: timeout keeps the masked edit row open so it can be retried.
        let (mut dialog, view) = open_mcp_dialog("18765", "");
        dialog.begin_mcp_key_edit();
        assert!(dialog.append_mcp_text("fake-key"));
        assert!(dialog.commit_mcp_api_key(now, "").is_some());
        dialog.sync_mcp_at(&view, now + MCP_COMMIT_TIMEOUT + Duration::from_millis(1));
        assert!(dialog.mcp_key_pending.is_none());
        assert_eq!(
            dialog.mcp_key_error.as_deref(),
            Some("保存密钥超时，请重试。")
        );
        assert!(dialog.mcp_api_key_editing);
        assert_eq!(dialog.mcp_text(McpField::ApiKey), "fake-key");
        // Retrying from the kept draft works once the error is cleared.
        assert!(dialog
            .commit_mcp_api_key(now + Duration::from_secs(7), "")
            .is_some());
        assert!(dialog.mcp_key_error.is_none());

        // Clear timeout has its own wording.
        let (mut dialog, view) = open_mcp_dialog("18765", "stored-fake-key");
        assert!(dialog.clear_mcp_api_key(now, "").is_some());
        dialog.sync_mcp_at(&view, now + MCP_COMMIT_TIMEOUT + Duration::from_millis(1));
        assert_eq!(
            dialog.mcp_key_error.as_deref(),
            Some("清除密钥超时，请重试。")
        );
    }

    #[test]
    fn mcp_approval_numeric_fields_filter_validate_and_edit_like_the_port() {
        let grant_empty = settings_tr("Enter approval retention in minutes (1–1440).");
        let grant_invalid =
            settings_tr("Approval retention must be a whole number between 1 and 1440 minutes.");
        let timeout_empty = settings_tr("Enter an approval timeout in seconds (1–3600).");
        let timeout_invalid =
            settings_tr("Approval timeout must be a whole number between 1 and 3600 seconds.");

        // Validators accept only whole numbers in range and canonicalize the
        // decimal text sent to the Host.
        assert_eq!(
            validate_mcp_control_grant_minutes("60"),
            Ok("60".to_owned())
        );
        assert_eq!(
            validate_mcp_control_grant_minutes(" 0090 "),
            Ok("90".to_owned())
        );
        assert_eq!(validate_mcp_control_grant_minutes("1"), Ok("1".to_owned()));
        assert_eq!(
            validate_mcp_control_grant_minutes("1440"),
            Ok("1440".to_owned())
        );
        assert_eq!(validate_mcp_control_grant_minutes(""), Err(grant_empty));
        assert_eq!(validate_mcp_control_grant_minutes("0"), Err(grant_invalid));
        assert_eq!(
            validate_mcp_control_grant_minutes("1441"),
            Err(grant_invalid)
        );
        assert_eq!(
            validate_mcp_control_grant_minutes("abc"),
            Err(grant_invalid)
        );
        assert_eq!(validate_mcp_consent_timeout_secs("60"), Ok("60".to_owned()));
        assert_eq!(
            validate_mcp_consent_timeout_secs(" 0030 "),
            Ok("30".to_owned())
        );
        assert_eq!(
            validate_mcp_consent_timeout_secs("3600"),
            Ok("3600".to_owned())
        );
        assert_eq!(validate_mcp_consent_timeout_secs(""), Err(timeout_empty));
        assert_eq!(validate_mcp_consent_timeout_secs("0"), Err(timeout_invalid));
        assert_eq!(
            validate_mcp_consent_timeout_secs("3601"),
            Err(timeout_invalid)
        );
        assert_eq!(
            validate_mcp_consent_timeout_secs("1.5"),
            Err(timeout_invalid)
        );

        let (mut dialog, mut view) = open_mcp_approval_dialog("60", "60", false);
        assert_eq!(dialog.mcp_text(McpField::GrantMinutes), "60");
        assert_eq!(dialog.mcp_text(McpField::TimeoutSecs), "60");
        assert_eq!(dialog.mcp_caret(McpField::GrantMinutes), Caret::at(2));
        assert_eq!(dialog.mcp_caret(McpField::TimeoutSecs), Caret::at(2));

        // Clean and unfocused: the Host projection is adopted.
        view.mcp_control_grant_minutes_text = "90".to_owned();
        dialog.sync_mcp_at(&view, Instant::now());
        assert_eq!(dialog.mcp_text(McpField::GrantMinutes), "90");

        // Focus the retention field: digits only, selection replaces text and
        // the buffer caps at four characters.
        dialog.focus_mcp_field(McpField::GrantMinutes);
        assert_eq!(dialog.mcp_focus, Some(McpField::GrantMinutes));
        assert_eq!(dialog.focus, Some(SettingsFocus::McpGrantMinutes));
        assert!(dialog.select_all_mcp());
        assert!(dialog.append_mcp_text("a0b0c9d0e"));
        assert_eq!(dialog.mcp_text(McpField::GrantMinutes), "0090");
        assert!(dialog
            .mcp_numeric_draft(McpField::GrantMinutes)
            .is_some_and(|draft| draft.dirty));
        assert!(!dialog.append_mcp_text("9"));
        assert!(!dialog.append_mcp_text("abc４"));

        // Focused and dirty survives a projection refresh.
        view.mcp_control_grant_minutes_text = "120".to_owned();
        dialog.sync_mcp_at(&view, Instant::now());
        assert_eq!(dialog.mcp_text(McpField::GrantMinutes), "0090");
        assert!(!dialog.mcp_text_pending(McpField::GrantMinutes));

        // The non-secret right-click target follows the focused approval field.
        assert!(dialog.select_all_mcp());
        let caps = dialog.text_menu_caps_port();
        assert!(caps.has_text);
        assert!(caps.has_selection);
        assert!(caps.editable);
        assert!(!caps.masked);

        // Caret, selection, copy and cut use the shared text-edit model.
        assert!(dialog.cut_mcp_selection().is_some());
        assert_eq!(dialog.mcp_text(McpField::GrantMinutes), "");
        assert!(dialog.append_mcp_text("456"));
        assert!(dialog.move_mcp_caret(Motion::Home, false));
        assert_eq!(dialog.mcp_caret(McpField::GrantMinutes), Caret::at(0));
        assert!(dialog.move_mcp_caret(Motion::Right, true));
        assert!(dialog.mcp_caret(McpField::GrantMinutes).has_selection());
        assert_eq!(dialog.copy_mcp_selection().as_deref(), Some("4"));
        assert_eq!(dialog.cut_mcp_selection().as_deref(), Some("4"));
        assert_eq!(dialog.mcp_text(McpField::GrantMinutes), "56");
        assert!(!dialog.backspace_mcp());
        assert!(dialog.delete_mcp());
        assert_eq!(dialog.mcp_text(McpField::GrantMinutes), "6");

        // The approval-timeout field shares the same editing model.
        dialog.focus_mcp_field(McpField::TimeoutSecs);
        assert_eq!(dialog.mcp_focus, Some(McpField::TimeoutSecs));
        assert_eq!(dialog.focus, Some(SettingsFocus::McpTimeoutSecs));
        assert!(dialog.select_all_mcp());
        assert!(dialog.backspace_mcp());
        assert_eq!(dialog.mcp_text(McpField::TimeoutSecs), "");
        assert!(dialog.append_mcp_text("360"));
        assert_eq!(dialog.mcp_text(McpField::TimeoutSecs), "360");
        assert!(dialog.append_mcp_text("01"));
        assert_eq!(dialog.mcp_text(McpField::TimeoutSecs), "3600");
        assert!(!dialog.append_mcp_text("1"));
        assert!(dialog.move_mcp_caret(Motion::Home, false));
        assert!(dialog.delete_mcp());
        assert_eq!(dialog.mcp_text(McpField::TimeoutSecs), "600");
        assert!(dialog.move_mcp_caret(Motion::End, false));
        assert!(dialog.backspace_mcp());
        assert_eq!(dialog.mcp_text(McpField::TimeoutSecs), "60");
    }

    #[test]
    fn mcp_approval_numeric_commit_waits_for_projection_and_surfaces_errors_and_timeouts() {
        let now = Instant::now();
        let grant_empty = settings_tr("Enter approval retention in minutes (1–1440).");
        let grant_invalid =
            settings_tr("Approval retention must be a whole number between 1 and 1440 minutes.");
        let timeout_empty = settings_tr("Enter an approval timeout in seconds (1–3600).");
        let timeout_invalid =
            settings_tr("Approval timeout must be a whole number between 1 and 3600 seconds.");
        let (mut dialog, mut view) = open_mcp_approval_dialog("60", "60", false);

        // --- Approval retention -------------------------------------------
        dialog.focus_mcp_field(McpField::GrantMinutes);
        assert!(dialog.select_all_mcp());
        assert!(dialog.backspace_mcp());
        assert_eq!(dialog.commit_mcp_control_grant_minutes(now, "Ready"), None);
        assert_eq!(
            dialog
                .mcp_numeric_draft(McpField::GrantMinutes)
                .and_then(|draft| draft.error.as_deref()),
            Some(grant_empty)
        );
        assert!(!dialog.mcp_text_pending(McpField::GrantMinutes));

        assert!(dialog.append_mcp_text("1441"));
        assert_eq!(dialog.commit_mcp_control_grant_minutes(now, "Ready"), None);
        assert_eq!(
            dialog
                .mcp_numeric_draft(McpField::GrantMinutes)
                .and_then(|draft| draft.error.as_deref()),
            Some(grant_invalid)
        );
        assert!(!dialog.mcp_text_pending(McpField::GrantMinutes));

        // Valid draft: canonical decimal payload, pending until the echo.
        assert!(dialog.select_all_mcp());
        assert!(dialog.backspace_mcp());
        assert!(dialog.append_mcp_text("0090"));
        let edit = dialog
            .commit_mcp_control_grant_minutes(now, "Ready")
            .expect("90 minutes is in range");
        assert_eq!(edit, SettingsEdit::McpControlGrantMinutes("90".to_owned()));
        match edit.to_action() {
            ShellAction::HostUiCall { method, args } => {
                assert_eq!(method, "update_mcp_control_grant_minutes");
                assert_eq!(args, vec![HostArg::Str("90".to_owned())]);
            }
            other => panic!("retention commit must map to HostUiCall, got {other:?}"),
        }
        assert!(dialog.mcp_text_pending(McpField::GrantMinutes));
        assert!(dialog
            .mcp_numeric_draft(McpField::GrantMinutes)
            .is_some_and(|draft| draft.error.is_none()));
        // A duplicate commit of the same canonical text emits nothing.
        assert_eq!(dialog.commit_mcp_control_grant_minutes(now, "Ready"), None);
        // Old projection: still pending, no fake save and the draft is kept.
        dialog.sync_mcp_at(&view, now);
        assert!(dialog.mcp_text_pending(McpField::GrantMinutes));
        assert_eq!(dialog.mcp_text(McpField::GrantMinutes), "0090");

        // Worker error: pending cleared, draft kept, localized Host detail.
        dialog.observe_status("update_mcp_control_grant_minutes: disk full");
        assert!(!dialog.mcp_text_pending(McpField::GrantMinutes));
        let grant_error = mcp_commit_error("Could not save approval retention", "disk full");
        assert_eq!(
            dialog
                .mcp_numeric_draft(McpField::GrantMinutes)
                .and_then(|draft| draft.error.as_deref()),
            Some(grant_error.as_str())
        );
        assert_eq!(dialog.mcp_text(McpField::GrantMinutes), "0090");
        assert!(dialog
            .mcp_numeric_draft(McpField::GrantMinutes)
            .is_some_and(|draft| draft.dirty));

        // Retrying waits for the matching projection echo.
        let edit = dialog
            .commit_mcp_control_grant_minutes(
                now + Duration::from_secs(1),
                "update_mcp_control_grant_minutes: disk full",
            )
            .expect("retry with a valid draft");
        assert_eq!(edit, SettingsEdit::McpControlGrantMinutes("90".to_owned()));
        assert!(dialog.mcp_text_pending(McpField::GrantMinutes));
        assert!(dialog
            .mcp_numeric_draft(McpField::GrantMinutes)
            .is_some_and(|draft| draft.error.is_none()));
        view.mcp_control_grant_minutes_text = "90".to_owned();
        dialog.sync_mcp_at(&view, now + Duration::from_secs(2));
        assert!(!dialog.mcp_text_pending(McpField::GrantMinutes));
        assert!(!dialog
            .mcp_numeric_draft(McpField::GrantMinutes)
            .is_some_and(|draft| draft.dirty));
        assert_eq!(dialog.mcp_text(McpField::GrantMinutes), "90");
        assert!(dialog
            .mcp_numeric_draft(McpField::GrantMinutes)
            .is_some_and(|draft| draft.error.is_none()));

        // Commit timeout: timeout error, kept draft, no fake success; a late
        // matching echo still settles and clears the timeout error.
        assert!(dialog.select_all_mcp());
        assert!(dialog.backspace_mcp());
        assert!(dialog.append_mcp_text("30"));
        assert_eq!(
            dialog.commit_mcp_control_grant_minutes(now, ""),
            Some(SettingsEdit::McpControlGrantMinutes("30".to_owned()))
        );
        dialog.sync_mcp_at(&view, now + MCP_COMMIT_TIMEOUT + Duration::from_millis(1));
        assert!(!dialog.mcp_text_pending(McpField::GrantMinutes));
        assert_eq!(
            dialog
                .mcp_numeric_draft(McpField::GrantMinutes)
                .and_then(|draft| draft.error.as_deref()),
            Some(settings_tr(
                "Saving the approval retention timed out. Try again."
            ))
        );
        assert_eq!(dialog.mcp_text(McpField::GrantMinutes), "30");
        view.mcp_control_grant_minutes_text = "30".to_owned();
        dialog.sync_mcp_at(&view, now + MCP_COMMIT_TIMEOUT + Duration::from_secs(1));
        assert!(!dialog
            .mcp_numeric_draft(McpField::GrantMinutes)
            .is_some_and(|draft| draft.dirty));
        assert!(dialog
            .mcp_numeric_draft(McpField::GrantMinutes)
            .is_some_and(|draft| draft.error.is_none()));
        assert_eq!(dialog.mcp_text(McpField::GrantMinutes), "30");

        // --- Approval timeout ---------------------------------------------
        dialog.focus_mcp_field(McpField::TimeoutSecs);
        assert_eq!(dialog.focus, Some(SettingsFocus::McpTimeoutSecs));
        assert!(dialog.select_all_mcp());
        assert!(dialog.backspace_mcp());
        assert_eq!(dialog.commit_mcp_consent_timeout_secs(now, "Ready"), None);
        assert_eq!(
            dialog
                .mcp_numeric_draft(McpField::TimeoutSecs)
                .and_then(|draft| draft.error.as_deref()),
            Some(timeout_empty)
        );
        assert!(dialog.append_mcp_text("3601"));
        assert_eq!(dialog.commit_mcp_consent_timeout_secs(now, "Ready"), None);
        assert_eq!(
            dialog
                .mcp_numeric_draft(McpField::TimeoutSecs)
                .and_then(|draft| draft.error.as_deref()),
            Some(timeout_invalid)
        );
        assert!(!dialog.mcp_text_pending(McpField::TimeoutSecs));

        assert!(dialog.select_all_mcp());
        assert!(dialog.backspace_mcp());
        assert!(dialog.append_mcp_text("3600"));
        let edit = dialog
            .commit_mcp_consent_timeout_secs(now, "Ready")
            .expect("3600 seconds is in range");
        assert_eq!(edit, SettingsEdit::McpConsentTimeoutSecs("3600".to_owned()));
        match edit.to_action() {
            ShellAction::HostUiCall { method, args } => {
                assert_eq!(method, "update_mcp_consent_timeout_secs");
                assert_eq!(args, vec![HostArg::Str("3600".to_owned())]);
            }
            other => panic!("timeout commit must map to HostUiCall, got {other:?}"),
        }
        assert!(dialog.mcp_text_pending(McpField::TimeoutSecs));
        dialog.sync_mcp_at(&view, now + MCP_COMMIT_TIMEOUT + Duration::from_millis(1));
        assert!(!dialog.mcp_text_pending(McpField::TimeoutSecs));
        assert_eq!(
            dialog
                .mcp_numeric_draft(McpField::TimeoutSecs)
                .and_then(|draft| draft.error.as_deref()),
            Some(settings_tr(
                "Saving the approval timeout timed out. Try again."
            ))
        );
        assert_eq!(dialog.mcp_text(McpField::TimeoutSecs), "3600");
        view.mcp_consent_timeout_secs_text = "3600".to_owned();
        dialog.sync_mcp_at(&view, now + MCP_COMMIT_TIMEOUT + Duration::from_secs(1));
        assert!(!dialog
            .mcp_numeric_draft(McpField::TimeoutSecs)
            .is_some_and(|draft| draft.dirty));
        assert!(dialog
            .mcp_numeric_draft(McpField::TimeoutSecs)
            .is_some_and(|draft| draft.error.is_none()));
        assert_eq!(dialog.mcp_text(McpField::TimeoutSecs), "3600");
    }

    #[test]
    fn mcp_timeout_action_choice_maps_to_host_bool_and_waits_for_projection() {
        let now = Instant::now();
        let (mut dialog, mut view) = open_mcp_approval_dialog("60", "60", false);

        assert!(is_choice_stop(SettingsFocus::McpTimeoutAction));
        let options = settings_choice_options(SettingsFocus::McpTimeoutAction, &view)
            .expect("Deny / Allow options");
        assert_eq!(
            options.iter().map(|(_, index)| *index).collect::<Vec<_>>(),
            vec![0, 1]
        );
        assert_eq!(options[0].0.as_str(), settings_tr("Deny"));
        assert_eq!(options[1].0.as_str(), settings_tr("Allow"));
        assert_eq!(
            choice_selected_index(SettingsFocus::McpTimeoutAction, &view),
            0
        );
        assert_eq!(
            choice_menu_edit(SettingsFocus::McpTimeoutAction, 0),
            Some(SettingsEdit::McpConsentTimeoutAllow(false))
        );
        assert_eq!(
            choice_menu_edit(SettingsFocus::McpTimeoutAction, 1),
            Some(SettingsEdit::McpConsentTimeoutAllow(true))
        );
        match SettingsEdit::McpConsentTimeoutAllow(true).to_action() {
            ShellAction::HostUiCall { method, args } => {
                assert_eq!(method, "set_mcp_consent_timeout_allow");
                assert_eq!(args, vec![HostArg::Bool(true)]);
            }
            other => panic!("on-timeout choice must map to HostUiCall, got {other:?}"),
        }
        view.mcp_consent_timeout_allow = true;
        assert_eq!(
            choice_selected_index(SettingsFocus::McpTimeoutAction, &view),
            1
        );

        // Focus + keyboard: Enter opens the dropdown, Down moves the
        // highlight, Space/Enter chooses; the highlighted option maps to the
        // Host bool edit.
        view.mcp_consent_timeout_allow = false;
        dialog.set_settings_focus(Some(SettingsFocus::McpTimeoutAction));
        assert_eq!(dialog.focus, Some(SettingsFocus::McpTimeoutAction));
        assert_eq!(dialog.mcp_focus, None);
        dialog.observe_view(&view);
        assert!(dialog
            .focus_stops
            .contains(&SettingsFocus::McpTimeoutAction));
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("enter", None)),
            SettingsKeyAction::OpenChoiceMenu
        );
        let options = settings_choice_options(SettingsFocus::McpTimeoutAction, &view)
            .expect("Deny / Allow options");
        dialog.open_choice_menu(
            SettingsFocus::McpTimeoutAction,
            choice_selected_index(SettingsFocus::McpTimeoutAction, &view),
            &options,
        );
        assert_eq!(
            dialog.choice_menu_open,
            Some(SettingsFocus::McpTimeoutAction)
        );
        assert_eq!(dialog.choice_menu_highlight, 0);
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("down", None)),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.choice_menu_highlight, 1);
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("space", None)),
            SettingsKeyAction::ChooseMenuOption
        );
        assert_eq!(dialog.choice_menu_highlight_value(), Some(1));
        let selected = dialog.choice_menu_highlight_value().expect("highlight");
        dialog.close_choice_menu();
        assert_eq!(
            choice_menu_edit(SettingsFocus::McpTimeoutAction, selected),
            Some(SettingsEdit::McpConsentTimeoutAllow(true))
        );

        // The Host echo guard resolves only on the matching projected bool.
        dialog.begin_mcp_timeout_action_commit(true, now, "Ready");
        assert!(dialog.mcp_timeout_action_pending.is_some());
        dialog.sync_mcp_at(&view, now);
        assert!(dialog.mcp_timeout_action_pending.is_some());
        view.mcp_consent_timeout_allow = true;
        dialog.sync_mcp_at(&view, now + Duration::from_secs(1));
        assert!(dialog.mcp_timeout_action_pending.is_none());
        assert!(dialog.mcp_timeout_action_error.is_none());

        // Worker failure keeps the projected selection and shows the detail.
        dialog.begin_mcp_timeout_action_commit(false, now, "Ready");
        dialog.observe_status("set_mcp_consent_timeout_allow: permission denied");
        assert!(dialog.mcp_timeout_action_pending.is_none());
        let action_error =
            mcp_commit_error("Could not save the timeout action", "permission denied");
        assert_eq!(
            dialog.mcp_timeout_action_error.as_deref(),
            Some(action_error.as_str())
        );
        assert_eq!(
            choice_selected_index(SettingsFocus::McpTimeoutAction, &view),
            1
        );

        // No matching projection before the deadline: pending times out.
        dialog.begin_mcp_timeout_action_commit(false, now, "");
        dialog.sync_mcp_at(&view, now + MCP_COMMIT_TIMEOUT + Duration::from_millis(1));
        assert!(dialog.mcp_timeout_action_pending.is_none());
        assert_eq!(
            dialog.mcp_timeout_action_error.as_deref(),
            Some(settings_tr(
                "Saving the timeout action timed out. Try again."
            ))
        );
    }

    #[test]
    fn settings_key_routing_focuses_fields_and_never_switches_tabs_while_typing() {
        let (mut dialog, view) = open_mcp_dialog("", "");
        assert_eq!(dialog.tab, SettingsTab::Mcp);
        assert_eq!(dialog.mcp_focus, None);

        // No focus: arrows navigate sections; Left/Right also work.
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("right", None)),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.tab, SettingsTab::Advanced);
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("left", None)),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.tab, SettingsTab::Mcp);
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("down", None)),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.tab, SettingsTab::Advanced);
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("up", None)),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.tab, SettingsTab::Mcp);

        // Tab walks the MCP section in visual order: Enable → Resident in tray
        // → Listen → Port → Apply → Edit key → Generate key → View user →
        // Control user → Auto-approve → Approval retention → Approval timeout
        // → On timeout → Close → Save → Enable.
        dialog.observe_view(&view);
        let mut forward = Vec::new();
        for _ in 0..15 {
            assert_eq!(
                route_settings_key(&mut dialog, &plain_key("tab", None)),
                SettingsKeyAction::None
            );
            forward.push(dialog.focus);
        }
        assert_eq!(
            forward,
            vec![
                Some(SettingsFocus::McpEnabled),
                Some(SettingsFocus::ResidentInTray),
                Some(SettingsFocus::McpListen),
                Some(SettingsFocus::McpPort),
                Some(SettingsFocus::McpPortApply),
                Some(SettingsFocus::McpEditKey),
                Some(SettingsFocus::McpGenerateKey),
                Some(SettingsFocus::McpViewUser),
                Some(SettingsFocus::McpControlUser),
                Some(SettingsFocus::McpAutoApprove),
                Some(SettingsFocus::McpGrantMinutes),
                Some(SettingsFocus::McpTimeoutSecs),
                Some(SettingsFocus::McpTimeoutAction),
                Some(SettingsFocus::Close),
                Some(SettingsFocus::Save),
            ]
        );
        assert_eq!(dialog.mcp_focus, None);
        // One more Tab wraps back to the first stop (Enable).
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("tab", None)),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.focus, Some(SettingsFocus::McpEnabled));
        // Shift+Tab walks backwards: Enable → Save → Close → On timeout →
        // Approval timeout → Approval retention → Auto-approve.
        let mut shift_tab = plain_key("tab", None);
        shift_tab.shift = true;
        for expected in [
            SettingsFocus::Save,
            SettingsFocus::Close,
            SettingsFocus::McpTimeoutAction,
            SettingsFocus::McpTimeoutSecs,
            SettingsFocus::McpGrantMinutes,
            SettingsFocus::McpAutoApprove,
        ] {
            assert_eq!(
                route_settings_key(&mut dialog, &shift_tab),
                SettingsKeyAction::None
            );
            assert_eq!(dialog.focus, Some(expected));
        }
        // Put the ring back on the Port field for the typing checks below.
        dialog.set_settings_focus(Some(SettingsFocus::McpPort));
        assert_eq!(dialog.mcp_focus, Some(McpField::Port));
        assert!(!dialog.mcp_api_key_editing);

        // Focused port: printable digits edit; arrows do NOT switch sections;
        // Backspace edits; Enter asks for a commit; Esc still closes.
        for ch in ["8", "0", "8", "0"] {
            assert_eq!(
                route_settings_key(&mut dialog, &plain_key(ch, Some(ch))),
                SettingsKeyAction::None
            );
        }
        assert_eq!(dialog.mcp_text(McpField::Port), "8080");
        assert_eq!(dialog.tab, SettingsTab::Mcp);
        for arrow in [
            "up",
            "down",
            "left",
            "right",
            "arrowup",
            "arrowdown",
            "arrowleft",
            "arrowright",
        ] {
            assert_eq!(
                route_settings_key(&mut dialog, &plain_key(arrow, None)),
                SettingsKeyAction::None
            );
            assert_eq!(dialog.tab, SettingsTab::Mcp, "`{arrow}` moved the tab");
        }
        // Letters are consumed and filtered out without touching the tab.
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("a", Some("a"))),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.mcp_text(McpField::Port), "8080");
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("enter", None)),
            SettingsKeyAction::CommitFocused
        );
        assert_eq!(dialog.tab, SettingsTab::Mcp);
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("escape", None)),
            SettingsKeyAction::Close
        );
        assert_eq!(dialog.tab, SettingsTab::Mcp);

        // Backspace removes the last digit; Ctrl+V asks the handler to paste
        // (it must not be treated as a printable "v").
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("backspace", None)),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.mcp_text(McpField::Port), "808");
        let mut ctrl_v = plain_key("v", None);
        ctrl_v.control = true;
        assert_eq!(
            route_settings_key(&mut dialog, &ctrl_v),
            SettingsKeyAction::Paste
        );
        assert_eq!(dialog.mcp_text(McpField::Port), "808");
        // Ctrl+C asks the handler to copy the field selection (nothing is
        // selected here, so nothing is copied and the buffer stays intact);
        // every other command chord is swallowed.
        let mut ctrl_c = plain_key("c", None);
        ctrl_c.control = true;
        assert_eq!(
            route_settings_key(&mut dialog, &ctrl_c),
            SettingsKeyAction::CopySelection
        );
        assert_eq!(dialog.copy_mcp_selection(), None);
        assert_eq!(dialog.mcp_text(McpField::Port), "808");
        let mut ctrl_b = plain_key("b", None);
        ctrl_b.control = true;
        assert_eq!(
            route_settings_key(&mut dialog, &ctrl_b),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.mcp_text(McpField::Port), "808");

        // Shift+Tab from no focus goes straight to the last stop (Save).
        let (mut dialog, _view) = open_mcp_dialog("18765", "stored-fake-key");
        let mut shift_tab = plain_key("tab", None);
        shift_tab.shift = true;
        assert_eq!(
            route_settings_key(&mut dialog, &shift_tab),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.focus, Some(SettingsFocus::Save));
        assert_eq!(dialog.mcp_focus, None);
        // Open the masked key edit row for the dead-key / AltGr checks.
        dialog.focus_mcp_field(McpField::ApiKey);
        assert_eq!(dialog.mcp_focus, Some(McpField::ApiKey));
        assert!(dialog.mcp_api_key_editing);

        // Dead keys are swallowed; AltGr appends its produced character.
        let mut dead = plain_key("'", Some("'"));
        dead.prefer_character_input = true;
        assert_eq!(
            route_settings_key(&mut dialog, &dead),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.mcp_text(McpField::ApiKey), "");
        let mut altgr = plain_key("e", Some("é"));
        altgr.control = true;
        altgr.alt = true;
        altgr.prefer_character_input = true;
        assert_eq!(
            route_settings_key(&mut dialog, &altgr),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.mcp_text(McpField::ApiKey), "é");

        // On the General tab, Enter with no focused control still does nothing;
        // Tab reaches the language dropdown, Enter asks to open its option list
        // without changing sections, and Esc still closes from anywhere.
        let (mut dialog, view) = open_mcp_dialog("", "");
        dialog.select_tab(SettingsTab::General);
        dialog.observe_view(&view);
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("enter", None)),
            SettingsKeyAction::None
        );
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("tab", None)),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.tab, SettingsTab::General);
        // Tab enters the first visual stop (Confirm before closing tabs), not
        // the language control; four more Tabs reach the language control.
        assert_eq!(dialog.focus, Some(SettingsFocus::ConfirmClose));
        assert!(!dialog.language_focus);
        assert!(!dialog.appearance_styles_focus);
        for expected in [
            SettingsFocus::ConfirmQuit,
            SettingsFocus::NewPageQuickConnect,
            SettingsFocus::DebugLogging,
            SettingsFocus::Language,
        ] {
            assert_eq!(
                route_settings_key(&mut dialog, &plain_key("tab", None)),
                SettingsKeyAction::None
            );
            assert_eq!(dialog.focus, Some(expected));
        }
        assert!(dialog.language_focus);
        assert!(!dialog.appearance_styles_focus);
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("enter", None)),
            SettingsKeyAction::OpenChoiceMenu
        );
        assert_eq!(dialog.tab, SettingsTab::General);
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("escape", None)),
            SettingsKeyAction::Close
        );
    }

    #[test]
    fn leaving_or_closing_the_mcp_tab_drops_unsubmitted_key_drafts() {
        let (mut dialog, view) = open_mcp_dialog("18765", "stored-fake-key");
        replace_port(&mut dialog, "8080");
        // Switching section cancels the key edit and clears the secret buffer,
        // while a dirty port draft is kept for when the user returns.
        dialog.begin_mcp_key_edit();
        assert_eq!(dialog.mcp_focus, Some(McpField::ApiKey));
        assert!(dialog.append_mcp_text("typed-fake"));
        dialog.select_tab(SettingsTab::Advanced);
        assert_eq!(dialog.tab, SettingsTab::Advanced);
        assert_eq!(dialog.mcp_focus, None);
        assert!(!dialog.mcp_api_key_editing);
        assert!(dialog.mcp_api_key_draft.as_str().is_empty());
        assert_eq!(dialog.mcp_text(McpField::Port), "8080");
        assert!(dialog.mcp_port_dirty);
        // Returning keeps the dirty port draft; Cancel drops only the key.
        dialog.select_tab(SettingsTab::Mcp);
        dialog.begin_mcp_key_edit();
        assert!(dialog.append_mcp_text("another-fake"));
        dialog.cancel_mcp_key_edit();
        assert!(!dialog.mcp_api_key_editing);
        assert!(dialog.mcp_api_key_draft.as_str().is_empty());
        assert_eq!(dialog.mcp_focus, None);
        assert_eq!(dialog.mcp_text(McpField::Port), "8080");
        // Closing (`open == false`, as set by CloseSettings) clears every local
        // MCP draft/error on the next sync.
        dialog.open = false;
        dialog.sync(&view);
        assert_eq!(dialog.mcp_text(McpField::Port), "");
        assert!(!dialog.mcp_port_dirty);
        assert!(dialog.mcp_port_error.is_none());
        assert!(dialog.mcp_key_error.is_none());
        assert!(dialog.mcp_port_pending.is_none());
        assert!(dialog.mcp_key_pending.is_none());
    }

    #[test]
    fn mcp_secret_is_never_rendered_or_debugged_in_clear_text() {
        let fake = "fake-unit-test-key-not-real";

        // Masked display: bullets only, same character count, never the key.
        let masked = mask_mcp_secret(fake);
        assert_eq!(masked.chars().count(), fake.chars().count());
        assert!(masked.chars().all(|ch| ch == '•'));
        assert!(!masked.contains(fake));
        assert!(!masked.contains("fake"));

        // SettingsView Debug redacts the projected key.
        let mut view = SettingsView::default();
        view.mcp_api_key_text = fake.to_owned();
        let view_debug = format!("{view:?}");
        assert!(!view_debug.contains(fake), "SettingsView Debug leaked key");
        assert!(view_debug.contains("redacted"));

        // Secret wrapper, pending marker, state and edit payload Debug never
        // print the raw key.
        let secret = McpSecret::new(fake);
        assert!(!format!("{secret:?}").contains(fake));
        assert!(format!("{secret:?}").contains("redacted"));
        let pending = McpKeyPending::Set(McpSecret::new(fake));
        assert!(!format!("{pending:?}").contains(fake));

        let (mut dialog, _view) = open_mcp_dialog("18765", fake);
        dialog.begin_mcp_key_edit();
        assert!(dialog.append_mcp_text(fake));
        let edit = dialog
            .commit_mcp_api_key(Instant::now(), "")
            .expect("fake key is a valid non-empty draft");
        let state_debug = format!("{dialog:?}");
        assert!(!state_debug.contains(fake), "state Debug leaked the key");
        assert!(state_debug.contains("redacted"));
        let edit_debug = format!("{edit:?}");
        assert!(!edit_debug.contains(fake), "edit Debug leaked the key");
        // The Host payload is the only place the clear key is handed off.
        match edit.to_action() {
            ShellAction::HostUiCall { method, args } => {
                assert_eq!(method, "update_mcp_api_key");
                assert_eq!(args, vec![HostArg::Str(fake.to_owned())]);
            }
            other => panic!("key commit must map to HostUiCall, got {other:?}"),
        }
        // The displayed key status remains the masked label.
        assert_eq!(mcp_api_key_label(fake), "Configured (hidden)");
        assert!(!settings_tr(mcp_api_key_label(fake)).contains(fake));
        assert!(!mcp_status_label("ready", "127.0.0.1:18765").contains(fake));
    }

    #[test]
    fn debug_log_dir_is_projected_into_the_view_and_localized() {
        let mut projection = ShellProjection::default();
        projection.settings_debug_log_dir_text = "D:\\logs\\yshell".to_owned();
        let view = SettingsView::from_projection(&projection);
        assert_eq!(view.debug_log_dir_text, "D:\\logs\\yshell");
        assert_eq!(SettingsView::default().debug_log_dir_text, "");

        assert_eq!(settings_tr("Debug log folder"), "调试日志文件夹");
        assert_eq!(
            settings_tr("Absolute path projected by the Host; read-only."),
            "由 Host 投影的绝对路径；只读。"
        );
        assert_eq!(settings_tr("Not reported"), "未报告");
    }

    #[test]
    fn accent_and_language_labels_cover_the_projected_values() {
        assert_eq!(accent_label(0), "Follow system");
        assert_eq!(accent_label(1), "Blue");
        assert_eq!(accent_label(6), "Magenta");
        assert_eq!(accent_label(99), "Custom");
        assert_eq!(language_label("system"), "System default");
        assert_eq!(language_label(""), "System default");
        assert_eq!(language_label("zh-CN"), "简体中文 (zh-CN)");
        assert_eq!(language_label("en-US"), "English (en-US)");
        assert_eq!(language_label("fr-FR"), "fr-FR");
    }

    // Localization of the rendered Settings copy. The English label/model
    // helpers above stay untouched for the model tests; these assertions cover
    // the `settings_tr` layer and the localized display helpers.
    #[test]
    fn settings_copy_is_chinese_primary_and_keeps_dynamic_host_detail() {
        // Catalog-backed labels go through `i18n::t`; GPUI-only copy is local.
        assert_eq!(settings_tr(SettingsTab::General.label()), "通用");
        assert_eq!(
            settings_tr(SettingsTab::Mcp.description()),
            "本地 MCP 端点与 AI 权限。更改会立即生效。"
        );
        assert_eq!(
            settings_tr(SettingsTab::Advanced.description()),
            "调试日志与运行时路径。"
        );
        assert_eq!(settings_tr("Theme mode"), "主题模式");
        assert_eq!(settings_tr("Save"), "保存");
        assert_eq!(settings_tr("Set"), "已设置");
        assert_eq!(
            settings_tr("A GPUI-only sentence not in the catalog."),
            "A GPUI-only sentence not in the catalog."
        );

        // Accent/language/API-key presentation.
        assert_eq!(settings_tr(accent_label(1)), "蓝色");
        assert_eq!(settings_tr(accent_label(99)), "自定义");
        assert_eq!(language_display_label("system"), "系统默认");
        assert_eq!(language_display_label(""), "系统默认");
        assert_eq!(language_display_label("zh-CN"), "简体中文 (zh-CN)");
        assert_eq!(language_display_label("fr-FR"), "fr-FR");
        assert_eq!(settings_tr(mcp_api_key_label("")), "未设置");
        assert_eq!(settings_tr(mcp_api_key_label("secret")), "已配置（隐藏）");

        // MCP free-text controls and the projected debug-log folder.
        assert_eq!(settings_tr("Edit key"), "编辑密钥");
        assert_eq!(settings_tr("Set key"), "设置密钥");
        assert_eq!(settings_tr("Save key"), "保存密钥");
        assert_eq!(settings_tr("Clear key"), "清除密钥");
        assert_eq!(settings_tr("Apply"), "应用");
        assert_eq!(settings_tr("Saving port…"), "正在保存端口…");
        assert_eq!(settings_tr("Saving key…"), "正在保存密钥…");
        assert_eq!(settings_tr("Clearing key…"), "正在清除密钥…");
        assert_eq!(settings_tr("MCP port"), "MCP 端口");
        assert_eq!(settings_tr("MCP API key"), "MCP API 密钥");
        assert_eq!(settings_tr("Approval retention"), "会话授权有效期");
        assert_eq!(settings_tr("Approval timeout"), "审批超时");
        assert_eq!(settings_tr("On timeout"), "超时处理");
        assert_eq!(settings_tr("Deny"), "拒绝");
        assert_eq!(settings_tr("Allow"), "允许");
        assert_eq!(
            settings_tr("1–1440 minutes. Press Enter to save."),
            "1–1440 分钟，按 Enter 保存。"
        );
        assert_eq!(
            settings_tr("1–3600 seconds. Press Enter to save."),
            "1–3600 秒，按 Enter 保存。"
        );
        assert_eq!(
            settings_tr("Saving approval retention…"),
            "正在保存会话授权有效期…"
        );
        assert_eq!(settings_tr("Saving approval timeout…"), "正在保存审批超时…");
        assert_eq!(
            settings_tr("Could not save approval retention"),
            "会话授权有效期保存失败"
        );
        assert_eq!(
            settings_tr("Could not save approval timeout"),
            "审批超时保存失败"
        );
        assert_eq!(
            settings_tr("Saving the approval retention timed out. Try again."),
            "会话授权有效期保存超时，请重试。"
        );
        assert_eq!(
            settings_tr("Saving the approval timeout timed out. Try again."),
            "审批超时设置保存超时，请重试。"
        );
        assert_eq!(
            settings_tr("Could not save the timeout action"),
            "超时处理保存失败"
        );
        assert_eq!(
            settings_tr("Saving the timeout action timed out. Try again."),
            "超时处理保存超时，请重试。"
        );
        assert_eq!(
            settings_tr("Enter approval retention in minutes (1–1440)."),
            "请输入会话授权有效期（分钟，1–1440）。"
        );
        assert_eq!(
            settings_tr("Approval retention must be a whole number between 1 and 1440 minutes."),
            "会话授权有效期必须是 1–1440 之间的整数分钟。"
        );
        assert_eq!(
            settings_tr("Enter an approval timeout in seconds (1–3600)."),
            "请输入审批超时时间（秒，1–3600）。"
        );
        assert_eq!(
            settings_tr("Approval timeout must be a whole number between 1 and 3600 seconds."),
            "审批超时必须是 1–3600 之间的整数秒。"
        );
        assert_eq!(
            settings_tr("Local MCP listen port (1–65535). Press Enter or Apply to save."),
            "本地 MCP 监听端口（1–65535）。按 Enter 或“应用”保存。"
        );
        assert_eq!(settings_tr("Debug log folder"), "调试日志文件夹");
        assert_eq!(settings_tr("Read-only"), "只读");
        assert_eq!(settings_tr("Not reported"), "未报告");
        assert!(validate_mcp_port("0").unwrap_err().contains("1–65535"));
        assert!(validate_mcp_api_key("").unwrap_err().contains("清除密钥"));

        // MCP status sentences keep the Host detail verbatim.
        assert_eq!(mcp_status_display("disabled", ""), "关");
        assert_eq!(mcp_status_display("starting", ""), "正在启动");
        assert_eq!(mcp_status_display("ready", ""), "开");
        assert_eq!(
            mcp_status_display("ready", "127.0.0.1:18765"),
            "正在监听 127.0.0.1:18765"
        );
        assert_eq!(mcp_status_display("failed", ""), "失败");
        assert_eq!(
            mcp_status_display("failed", "address in use"),
            "失败：address in use"
        );
        assert_eq!(mcp_status_display("controlling", ""), "AI 正在控制终端");
        assert_eq!(mcp_status_display("awaiting-consent", ""), "等待批准");
        assert_eq!(mcp_status_display("something-new", "detail"), "关");
    }

    // -----------------------------------------------------------------------
    // Phase 13: Security-tab master-password actions (real Host dispatch)
    // -----------------------------------------------------------------------

    // -----------------------------------------------------------------------
    // Phase 15 follow-up: Appearance "管理终端样式…" → Host open_theme_manager
    // -----------------------------------------------------------------------

    #[test]
    fn appearance_terminal_styles_entry_is_only_on_appearance_and_opens_host_theme_manager() {
        // The `管理终端样式…` entry is rendered only by the Appearance page:
        // the descriptor is enabled for Appearance and nowhere else, and a
        // pending `save_settings_all` disables it on every tab (same pending
        // guard as Save, so the Theme Manager cannot open over an unresolved
        // save).
        for tab in SettingsTab::ALL {
            assert_eq!(
                terminal_styles_entry_enabled(tab, false),
                tab == SettingsTab::Appearance,
                "entry presence/enablement for {tab:?}"
            );
            assert!(
                !terminal_styles_entry_enabled(tab, true),
                "pending save disables the entry on {tab:?}"
            );
        }
        assert!(terminal_styles_entry_enabled(
            SettingsTab::Appearance,
            false
        ));
        assert_eq!(
            TERMINAL_STYLES_BUTTON_ID,
            "settings-appearance-terminal-styles"
        );
        // Localized visible label and hint (the label is the exact button text).
        assert_eq!(settings_tr("Manage terminal styles..."), "管理终端样式…");
        assert_eq!(settings_tr("Terminal styles"), "终端样式");
        assert!(
            !settings_tr("Open the Host Terminal Styles manager to preview, edit and choose the default terminal theme. Changes there are saved by the Host.").is_ascii()
        );

        // Both activation paths — mouse click and the focused Enter / Space
        // key path — share `terminal_styles_manager_edit()` and map to exactly
        // one Host call: `open_theme_manager` with no arguments. Settings
        // writes no value and buffers no theme state; the Host opens its Theme
        // Manager above Settings. (`open_settings_terminal_styles_manager` is the
        // Host's alias for the same action; the GPUI call uses the canonical
        // `open_theme_manager` name.)
        let edit = terminal_styles_manager_edit();
        assert_eq!(edit, SettingsEdit::ManageTerminalStyles);
        assert_eq!(
            edit.to_action(),
            ShellAction::HostUiCall {
                method: "open_theme_manager",
                args: Vec::new(),
            }
        );
        assert_ne!(edit.to_action(), SettingsEdit::SaveAll.to_action());
        assert_ne!(edit.to_action(), SettingsEdit::CloseSettings.to_action());
        assert_ne!(
            edit.to_action(),
            SettingsEdit::AppearanceMode(0).to_action()
        );
        assert!(!format!("{edit:?}").is_empty());

        // Keyboard: Tab walks every enabled Appearance stop in visual order
        // (Theme mode → Reduce motion → Terminal styles → Font size → Font family → Browse
        // → backup Browse → Close → Save); the Terminal styles entry is reached
        // with Tabs and Enter / Return / Space activate it only while it owns
        // the ring. Esc still closes Settings; arrows move sections and drop
        // the ring; other tabs never focus the entry.
        let (mut dialog, view) = open_mcp_dialog("", "");
        dialog.select_tab(SettingsTab::Appearance);
        dialog.observe_view(&view);
        assert_eq!(dialog.tab, SettingsTab::Appearance);
        assert!(!dialog.appearance_styles_focus);
        // Not focused: Enter / Space do nothing (no activation without focus).
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("enter", None)),
            SettingsKeyAction::None
        );
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("space", Some(" "))),
            SettingsKeyAction::None
        );
        for expected in [SettingsFocus::AppearanceMode, SettingsFocus::ReduceMotion] {
            assert_eq!(
                route_settings_key(&mut dialog, &plain_key("tab", None)),
                SettingsKeyAction::None
            );
            assert_eq!(dialog.focus, Some(expected));
            assert!(!dialog.appearance_styles_focus);
        }
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("tab", None)),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.focus, Some(SettingsFocus::TerminalStyles));
        assert!(dialog.appearance_styles_focus);
        // Enter / Return / Space activate while focused.
        for (key, ch) in [("enter", None), ("return", None), ("space", Some(" "))] {
            assert_eq!(
                route_settings_key(&mut dialog, &plain_key(key, ch)),
                SettingsKeyAction::OpenTerminalStyles,
                "{key} activates the focused Theme Manager entry"
            );
        }
        // Esc keeps its existing priority: close Settings.
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("escape", None)),
            SettingsKeyAction::Close
        );
        // The next Tab moves the ring on to the font-size input, then to the
        // font-family selector; Shift+Tab walks back the same way.
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("tab", None)),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.focus, Some(SettingsFocus::FontSize));
        assert!(!dialog.appearance_styles_focus);
        assert!(!dialog.appearance_font_focus);
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("tab", None)),
            SettingsKeyAction::None
        );
        assert!(!dialog.appearance_styles_focus);
        assert!(dialog.appearance_font_focus);
        assert_eq!(dialog.focus, Some(SettingsFocus::FontFamily));
        let mut shift_tab = plain_key("tab", None);
        shift_tab.shift = true;
        assert_eq!(
            route_settings_key(&mut dialog, &shift_tab),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.focus, Some(SettingsFocus::FontSize));
        assert!(!dialog.appearance_styles_focus);
        assert!(!dialog.appearance_font_focus);
        assert_eq!(
            route_settings_key(&mut dialog, &shift_tab),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.focus, Some(SettingsFocus::TerminalStyles));
        assert!(dialog.appearance_styles_focus);
        assert!(!dialog.appearance_font_focus);
        // Enter on the focused Terminal styles entry opens the manager.
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("enter", None)),
            SettingsKeyAction::OpenTerminalStyles
        );
        // Tab moves forward through Font size to the font selector again;
        // Shift+Tab walks back to the entry; arrow navigation away from
        // Appearance then clears the ring.
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("tab", None)),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.focus, Some(SettingsFocus::FontSize));
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("tab", None)),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.focus, Some(SettingsFocus::FontFamily));
        assert_eq!(
            route_settings_key(&mut dialog, &shift_tab),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.focus, Some(SettingsFocus::FontSize));
        assert_eq!(
            route_settings_key(&mut dialog, &shift_tab),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.focus, Some(SettingsFocus::TerminalStyles));
        assert!(dialog.appearance_styles_focus);
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("down", None)),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.tab, SettingsTab::Terminal);
        assert!(!dialog.appearance_styles_focus);
        assert!(!dialog.appearance_font_focus);
        assert_eq!(dialog.focus, None);
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("enter", None)),
            SettingsKeyAction::None
        );
        // Other tabs: Tab never focuses this entry and Enter never activates it.
        for tab in [
            SettingsTab::General,
            SettingsTab::Terminal,
            SettingsTab::Security,
            SettingsTab::Mcp,
            SettingsTab::Advanced,
            SettingsTab::Sftp,
        ] {
            dialog.select_tab(tab);
            dialog.observe_view(&view);
            assert!(!dialog.appearance_styles_focus, "{tab:?}");
            assert_eq!(
                route_settings_key(&mut dialog, &plain_key("tab", None)),
                SettingsKeyAction::None,
                "Tab on {tab:?} must not focus the Appearance entry"
            );
            assert!(!dialog.appearance_styles_focus, "{tab:?}");
            assert!(
                dialog.focus.is_some(),
                "Tab on {tab:?} must enter its first enabled stop"
            );
            let enter_action = route_settings_key(&mut dialog, &plain_key("enter", None));
            // Enter activates only the focused control of that section — it
            // never dispatches `open_theme_manager` from another tab.
            assert_eq!(
                enter_action,
                SettingsKeyAction::ActivateFocus,
                "Enter on {tab:?} only activates its focused stop"
            );
            assert!(!dialog.language_focus, "{tab:?}");
            assert!(!dialog.appearance_styles_focus, "{tab:?}");
        }

        // A pending save disables the entry: Tab does not focus it and
        // Enter / Space never dispatch open_theme_manager while saving.
        let mut pending = SettingsDialogState {
            open: true,
            tab: SettingsTab::Appearance,
            save_pending: true,
            ..SettingsDialogState::default()
        };
        assert!(!terminal_styles_entry_enabled(
            pending.tab,
            pending.save_pending
        ));
        assert_eq!(
            route_settings_key(&mut pending, &plain_key("tab", None)),
            SettingsKeyAction::None
        );
        assert!(!pending.appearance_styles_focus);
        assert!(!pending.appearance_font_focus);
        assert_eq!(
            route_settings_key(&mut pending, &plain_key("enter", None)),
            SettingsKeyAction::None
        );
        assert_eq!(
            route_settings_key(&mut pending, &plain_key("space", Some(" "))),
            SettingsKeyAction::None
        );
        // A pending save clears any existing focus flag and the ordinary
        // close / saved outcome clears it with every other transient flag.
        let mut dialog = SettingsDialogState {
            open: true,
            tab: SettingsTab::Appearance,
            appearance_styles_focus: true,
            save_pending: true,
            ..SettingsDialogState::default()
        };
        dialog.sync_at(&settled_view(), Instant::now());
        assert!(!dialog.open);
        assert!(!dialog.appearance_styles_focus);
        // Switching tabs drops the focus; reopening starts on General with the
        // entry unfocused (begin_open_cycle → clear_transient).
        let mut dialog = SettingsDialogState {
            open: true,
            tab: SettingsTab::Appearance,
            appearance_styles_focus: true,
            ..SettingsDialogState::default()
        };
        dialog.select_tab(SettingsTab::Terminal);
        assert!(!dialog.appearance_styles_focus);
        dialog.select_tab(SettingsTab::Appearance);
        assert!(!dialog.appearance_styles_focus);
        dialog.appearance_styles_focus = true;
        dialog.begin_open_cycle(&settled_view());
        assert_eq!(dialog.tab, SettingsTab::General);
        assert!(!dialog.appearance_styles_focus);
    }

    #[test]
    fn appearance_styles_open_clears_focus_and_guard_protects_esc_race_across_reopen() {
        let t0 = Instant::now();
        let (mut dialog, view) = open_mcp_dialog("", "");
        dialog.select_tab(SettingsTab::Appearance);
        dialog.observe_view(&view);

        // Focus + activate via the keyboard: Tab walks Theme mode → Reduce
        // motion → Terminal styles, then Enter opens the Theme Manager.
        for expected in [
            SettingsFocus::AppearanceMode,
            SettingsFocus::ReduceMotion,
            SettingsFocus::TerminalStyles,
        ] {
            assert_eq!(
                route_settings_key(&mut dialog, &plain_key("tab", None)),
                SettingsKeyAction::None
            );
            assert_eq!(dialog.focus, Some(expected));
        }
        assert!(dialog.appearance_styles_focus);
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("enter", None)),
            SettingsKeyAction::OpenTerminalStyles
        );
        // `apply_settings_edit(ManageTerminalStyles)` calls this BEFORE
        // dispatching open_theme_manager: local focus is cleared and the
        // round-trip guard is armed at the same tick.
        dialog.begin_terminal_styles_open(t0);
        assert!(
            !dialog.appearance_styles_focus,
            "Settings entry must not stay focused above the Theme Manager"
        );
        assert_eq!(dialog.appearance_styles_opening, Some(t0));
        assert!(dialog.styles_open_guard_active(t0));
        // The exact Host payload is unchanged: open_theme_manager, no args.
        assert_eq!(
            terminal_styles_manager_edit().to_action(),
            ShellAction::HostUiCall {
                method: "open_theme_manager",
                args: Vec::new(),
            }
        );

        // UI/Host sync window: the Theme Manager projection is not applied yet
        // (`theme_manager_visible == false`). A quick Esc must NOT close
        // Settings; Tab / Enter / Space / arrows are swallowed too, never
        // changing tab or re-focusing the entry.
        for key in [
            "escape", "esc", "tab", "enter", "return", "space", "down", "up", "left", "right", "a",
        ] {
            assert_eq!(
                settings_key_layer_guard(&mut dialog, false, t0 + Duration::from_millis(25)),
                Some(()),
                "guard swallows {key}"
            );
            assert!(dialog.open, "Settings stays open for {key}");
            assert_eq!(dialog.tab, SettingsTab::Appearance, "{key}");
            assert!(!dialog.appearance_styles_focus, "{key}");
            assert_eq!(dialog.appearance_styles_opening, Some(t0), "{key}");
        }
        // Just before the budget the guard is still active.
        assert_eq!(
            settings_key_layer_guard(
                &mut dialog,
                false,
                t0 + STYLES_OPEN_GUARD_TIMEOUT - Duration::from_millis(1)
            ),
            Some(())
        );
        assert_eq!(dialog.appearance_styles_opening, Some(t0));

        // The Host projection applies: Theme Manager is visible and owns every
        // key. The Settings path is inert and clears even a stale local focus /
        // opening marker so returning to Settings starts clean.
        dialog.appearance_styles_focus = true; // simulate stale state
        for key in ["escape", "tab", "enter", "space"] {
            assert_eq!(
                settings_key_layer_guard(&mut dialog, true, t0 + Duration::from_millis(50)),
                Some(()),
                "Theme Manager layer consumes {key}"
            );
            assert!(
                dialog.open,
                "Settings stays open under Theme Manager ({key})"
            );
            assert_eq!(dialog.tab, SettingsTab::Appearance);
            assert!(
                !dialog.appearance_styles_focus,
                "stale focus cleared for {key}"
            );
            assert_eq!(dialog.appearance_styles_opening, None, "{key}");
        }

        // Theme Manager closes (projection visible=false); Settings underneath
        // is still open on Appearance and clean. Tab re-focuses the entry and
        // Space emits OpenTerminalStyles again — the second keyboard flow.
        assert_eq!(
            settings_key_layer_guard(&mut dialog, false, t0 + Duration::from_millis(80)),
            None
        );
        for _ in 0..3 {
            assert_eq!(
                route_settings_key(&mut dialog, &plain_key("tab", None)),
                SettingsKeyAction::None
            );
        }
        assert!(dialog.appearance_styles_focus);
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("space", Some(" "))),
            SettingsKeyAction::OpenTerminalStyles
        );
        // Re-opening clears focus + arms a fresh guard BEFORE dispatch.
        let t1 = t0 + Duration::from_millis(100);
        dialog.begin_terminal_styles_open(t1);
        assert!(!dialog.appearance_styles_focus);
        assert_eq!(dialog.appearance_styles_opening, Some(t1));
        assert!(dialog.styles_open_guard_active(t1 + Duration::from_millis(50)));
        // ... and the same Esc-race guard protects the second open.
        assert_eq!(
            settings_key_layer_guard(&mut dialog, false, t1 + Duration::from_millis(60)),
            Some(())
        );
        assert!(dialog.open);
        assert!(!dialog.appearance_styles_focus);
        assert_eq!(dialog.appearance_styles_opening, Some(t1));
        // Once the Theme Manager projects visible again, the guard is dropped.
        assert_eq!(
            settings_key_layer_guard(&mut dialog, true, t1 + Duration::from_millis(70)),
            Some(())
        );
        assert_eq!(dialog.appearance_styles_opening, None);
        assert!(!dialog.appearance_styles_focus);

        // If the Host never opens the Theme Manager (failed call), the guard
        // expires after the budget and Settings becomes responsive again.
        let mut failed = SettingsDialogState {
            open: true,
            tab: SettingsTab::Appearance,
            appearance_styles_focus: true,
            appearance_styles_opening: Some(t0),
            ..SettingsDialogState::default()
        };
        failed.observe_view(&settled_view());
        assert_eq!(
            settings_key_layer_guard(
                &mut failed,
                false,
                t0 + STYLES_OPEN_GUARD_TIMEOUT - Duration::from_millis(1)
            ),
            Some(())
        );
        assert!(!failed.appearance_styles_focus);
        assert_eq!(failed.appearance_styles_opening, Some(t0));
        assert_eq!(
            settings_key_layer_guard(&mut failed, false, t0 + STYLES_OPEN_GUARD_TIMEOUT),
            None,
            "guard expires at the budget"
        );
        assert_eq!(failed.appearance_styles_opening, None);
        assert!(failed.open);
        // Esc now behaves as the normal Settings close (Theme Manager absent).
        assert_eq!(
            route_settings_key(&mut failed, &plain_key("escape", None)),
            SettingsKeyAction::Close
        );
        // A fresh Tab after expiry moves the ring to the next enabled stop.
        assert_eq!(
            route_settings_key(&mut failed, &plain_key("tab", None)),
            SettingsKeyAction::None
        );
        assert!(failed.focus.is_some());

        // Transient resets (close/reopen/saved outcome) clear both markers, and
        // a fresh open cycle starts on General with nothing stale.
        let mut reset = SettingsDialogState {
            open: true,
            tab: SettingsTab::Appearance,
            appearance_styles_focus: true,
            appearance_styles_opening: Some(t0),
            ..SettingsDialogState::default()
        };
        reset.clear_transient();
        assert!(!reset.appearance_styles_focus);
        assert_eq!(reset.appearance_styles_opening, None);
        let mut reopened = SettingsDialogState {
            open: true,
            tab: SettingsTab::Appearance,
            appearance_styles_focus: true,
            appearance_styles_opening: Some(t0),
            rendered_open: false,
            ..SettingsDialogState::default()
        };
        reopened.begin_open_cycle(&settled_view());
        assert_eq!(reopened.tab, SettingsTab::General);
        assert!(!reopened.appearance_styles_focus);
        assert_eq!(reopened.appearance_styles_opening, None);
    }

    #[test]
    fn security_tab_exposes_real_master_password_actions_via_host_open_calls() {
        use HostArg::Str;
        use MasterPasswordAction::{Change, Remove, Reset, Set};

        // Host gate (`SecurityState::open_dialog`): Set only when no master
        // password is set; Change / Remove / Reset only when one is set.
        let unset = SettingsView::default();
        assert!(!unset.master_password_set);
        assert_eq!(master_password_actions(&unset), vec![Set]);

        let set = SettingsView {
            loaded: true,
            master_password_set: true,
            master_password_status_text: "Set".to_owned(),
            ..SettingsView::default()
        };
        assert_eq!(master_password_actions(&set), vec![Change, Remove, Reset]);

        // A locked session still offers the actions: the Host-projected dialog
        // requires and verifies the Current master password before changing or
        // removing anything — that dialog is the real gate, not a hidden button.
        let locked = SettingsView {
            master_password_locked: true,
            ..set.clone()
        };
        assert_eq!(
            master_password_actions(&locked),
            vec![Change, Remove, Reset]
        );
        assert!(!master_password_actions(&locked).contains(&Set));
        assert!(!master_password_actions(&unset).contains(&Change));

        // Each action maps to `open_master_password_dialog([kind])` with the
        // exact Host kind id as the single string argument — nothing else is
        // sent, and no master-password value / state is written by Settings.
        let cases = [
            (Set, "set", "Set master password…", "设置主密码…", false),
            (
                Change,
                "change",
                "Change master password…",
                "更改主密码…",
                false,
            ),
            (
                Remove,
                "remove",
                "Remove master password…",
                "移除主密码…",
                true,
            ),
            (
                Reset,
                "reset",
                "Reset master password…",
                "重置主密码…",
                true,
            ),
        ];
        for (action, kind, label, zh, destructive) in cases {
            assert_eq!(action.kind_id(), kind);
            assert_eq!(action.label(), label);
            assert_eq!(settings_tr(action.label()), zh);
            assert_eq!(action.is_destructive(), destructive, "kind {kind}");
            // Accessible labels are non-empty, localized and distinct from the
            // recorded UTF-8 master password body (no secret payload exists here).
            assert!(!action.aria_label().is_empty());
            assert!(!settings_tr(action.aria_label()).is_ascii(), "aria {kind}");
            assert_eq!(
                action.button_id(),
                format!("settings-master-{kind}").as_str(),
                "stable button id for {kind}"
            );

            let edit = SettingsEdit::OpenMasterPasswordDialog(action);
            match edit.to_action() {
                ShellAction::HostUiCall { method, args } => {
                    assert_eq!(method, "open_master_password_dialog", "kind {kind}");
                    assert_eq!(args, vec![Str(kind.to_owned())], "kind {kind}");
                }
                other => panic!("{edit:?} must map to HostUiCall, got {other:?}"),
            }
            // None of these actions is a Settings save/close or a direct
            // password mutation: Settings only opens the Host dialog.
            assert_ne!(
                edit.to_action(),
                SettingsEdit::SaveAll.to_action(),
                "kind {kind}"
            );
            assert_ne!(
                edit.to_action(),
                SettingsEdit::CloseSettings.to_action(),
                "kind {kind}"
            );
            // No secret is carried in the action's Debug representation.
            let debug = format!("{edit:?}");
            assert!(!debug.contains("secret"), "{debug}");
            assert!(!debug.contains("password="), "{debug}");
            assert!(!debug.is_empty());
        }

        // Button ids are all distinct so each action has its own click target
        // and accessibility node.
        let mut ids: Vec<&'static str> = cases
            .iter()
            .map(|(action, ..)| action.button_id())
            .collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 4, "distinct Security button ids: {ids:?}");

        // Settings' Security page never buffers a master password: the dialog
        // state has no master-password field, and the existing MCP secret
        // redaction still holds for a state built from a Security projection.
        let mut projection = projection_with_settings();
        projection.settings_master_password_set = true;
        projection.settings_master_password_locked = false;
        projection.settings_master_password_status_text = "Set".to_owned();
        let view = SettingsView::from_projection(&projection);
        assert_eq!(master_password_actions(&view), vec![Change, Remove, Reset]);
        let debug_view = format!("{view:?}");
        assert!(!debug_view.contains("password="), "{debug_view}");
        assert!(debug_view.contains("master_password_set"));
        let debug_dialog = format!("{:?}", SettingsDialogState::default());
        assert!(!debug_dialog.contains("master_dialog"), "{debug_dialog}");
    }

    #[test]
    fn security_status_labels_cover_unset_set_locked_and_host_text() {
        // Default (not yet loaded / no master password): unset status + note.
        let mut view = SettingsView::default();
        assert!(!view.loaded);
        assert_eq!(security_master_status_label(&view), "未设置");
        assert_eq!(security_master_note(&view), "尚未配置主密码。");

        // Set + unlocked.
        view.master_password_set = true;
        assert_eq!(security_master_status_label(&view), "已设置");
        assert_eq!(security_master_note(&view), "已设置，当前会话已解锁。");

        // Set + locked: `已设置 · 已锁定` and the locked note.
        view.master_password_locked = true;
        assert_eq!(security_master_status_label(&view), "已设置 · 已锁定");
        assert_eq!(security_master_note(&view), "已锁定。请验证主密码后解锁。");

        // A projected Host status text (`Set` / `Not set`) is localized and
        // kept alongside the locked badge; unknown Host text passes through.
        view.master_password_status_text = "Set".to_owned();
        assert_eq!(security_master_status_label(&view), "已设置 · 已锁定");
        view.master_password_status_text = "Not set".to_owned();
        assert_eq!(security_master_status_label(&view), "未设置 · 已锁定");
        view.master_password_status_text = "Custom Host status".to_owned();
        assert_eq!(
            security_master_status_label(&view),
            "Custom Host status · 已锁定"
        );

        // Without the set flag the Host text is still shown, but no locked
        // suffix is invented for an unset password.
        view.master_password_set = false;
        view.master_password_locked = false;
        view.master_password_status_text.clear();
        assert_eq!(security_master_status_label(&view), "未设置");
        view.master_password_status_text = "Not set".to_owned();
        assert_eq!(security_master_status_label(&view), "未设置");

        // Chinese labels of the Security card (buttons, status, notes, caption).
        assert_eq!(settings_tr("Set master password…"), "设置主密码…");
        assert_eq!(settings_tr("Change master password…"), "更改主密码…");
        assert_eq!(settings_tr("Remove master password…"), "移除主密码…");
        assert_eq!(settings_tr("Reset master password…"), "重置主密码…");
        assert_eq!(settings_tr("Set master password"), "设置主密码");
        assert_eq!(settings_tr("Change master password"), "更改主密码");
        assert_eq!(settings_tr("Remove master password"), "移除主密码");
        assert_eq!(
            settings_tr("Reset master password (deletes protected data)"),
            "重置主密码（删除受保护的数据）"
        );
        assert_eq!(settings_tr("Locked"), "已锁定");
        assert_eq!(settings_tr("Not set"), "未设置");
        assert_eq!(settings_tr("Known hosts"), "已知主机");
        assert_eq!(
            settings_tr("Set a password to encrypt saved sessions and keys."),
            "设置主密码后，已保存的会话和密钥将被加密。"
        );
        let caption = settings_tr(
            "Remove keeps saved files but stops protecting them with your master password; Reset deletes protected data. Both cannot be undone.",
        );
        assert!(caption.contains("仍会保留"), "{caption}");
        assert!(
            caption.contains("重置主密码会删除受保护的数据"),
            "{caption}"
        );
        assert!(caption.contains("无法撤销"), "{caption}");
        assert_eq!(
            settings_tr("Master password changes are validated and persisted by the Host."),
            "主密码更改由 Host 校验并持久化。"
        );
        assert_eq!(
            settings_tr("Manager actions are counts only in this build."),
            "管理器操作在此版本仅显示计数。"
        );
        // The Security tab no longer describes the master-password part as
        // read-only (manager rows keep their own read-only note).
        assert_eq!(
            SettingsTab::Security.description(),
            "Master password actions and stored security items."
        );
        assert_eq!(
            settings_tr(SettingsTab::Security.description()),
            "主密码操作与已存储的安全项。"
        );
        assert!(!settings_tr(SettingsTab::Security.description()).contains("只读"));
    }

    // -----------------------------------------------------------------------
    // Stage F / task-11: full Settings Tab focus chains
    // -----------------------------------------------------------------------

    fn focus_chain_view() -> SettingsView {
        SettingsView {
            loaded: true,
            accent_light_swatches: vec![[0, 0, 0], [1, 1, 1], [2, 2, 2]],
            accent_dark_swatches: vec![[9, 9, 9], [8, 8, 8], [7, 7, 7]],
            font_options: vec!["Consolas".to_owned(), "Cascadia Mono".to_owned()],
            font_size_text: "14".to_owned(),
            backup_font_text: r"C:\Fonts\fallback.otf".to_owned(),
            scrollback_lines_text: "100000".to_owned(),
            scrollback_max_cells_text: "1000000".to_owned(),
            sftp_editor_options: vec!["notepad".to_owned(), "code".to_owned()],
            master_password_set: true,
            mcp_enabled: true,
            mcp_api_key_text: "stored-fake-key".to_owned(),
            mcp_port_text: "18765".to_owned(),
            ..SettingsView::default()
        }
    }

    fn stops_for(tab: SettingsTab, view: &SettingsView, pending: bool) -> Vec<SettingsFocus> {
        let mut dialog = SettingsDialogState::default();
        dialog.open = true;
        dialog.begin_open_cycle(view);
        dialog.select_tab(tab);
        dialog.save_pending = pending;
        dialog.observe_view(view);
        settings_focus_stops(&dialog, view)
    }

    #[test]
    fn settings_focus_chain_covers_general_terminal_terminal_style_and_footer_stops() {
        use SettingsFocus::*;
        let view = focus_chain_view();
        assert_eq!(
            stops_for(SettingsTab::General, &view, false),
            vec![
                ConfirmClose,
                ConfirmQuit,
                NewPageQuickConnect,
                DebugLogging,
                Language,
                Shortcuts,
                Close,
                Save
            ]
        );
        assert_eq!(
            stops_for(SettingsTab::Terminal, &view, false),
            vec![
                AutoCopy,
                MiddleClick,
                RightClick,
                MultiLinePaste,
                WideLineMode,
                ScrollbackLines,
                ScrollbackMaxCells,
                TerminalReset,
                Close,
                Save
            ]
        );
        assert_eq!(
            stops_for(SettingsTab::Sftp, &view, false),
            vec![
                SftpShowLocalDirectory,
                SftpDownloadDirectoryBrowse,
                SftpShowHidden,
                SftpConflict,
                SftpEditor,
                Close,
                Save
            ]
        );
        assert_eq!(
            stops_for(SettingsTab::Security, &view, false),
            vec![
                MasterAction(MasterPasswordAction::Change),
                MasterAction(MasterPasswordAction::Remove),
                MasterAction(MasterPasswordAction::Reset),
                Close,
                Save
            ]
        );
        let mut unset = focus_chain_view();
        unset.master_password_set = false;
        assert_eq!(
            stops_for(SettingsTab::Security, &unset, false),
            vec![MasterAction(MasterPasswordAction::Set), Close, Save]
        );
        assert_eq!(
            stops_for(SettingsTab::Advanced, &view, false),
            vec![Close, Save]
        );
        // Invalid scrollback drafts still keep their text inputs focusable.
        let mut invalid = focus_chain_view();
        invalid.scrollback_lines_text = "5".to_owned();
        invalid.scrollback_max_cells_text = "abc".to_owned();
        assert_eq!(
            stops_for(SettingsTab::Terminal, &invalid, false),
            vec![
                AutoCopy,
                MiddleClick,
                RightClick,
                MultiLinePaste,
                WideLineMode,
                ScrollbackLines,
                ScrollbackMaxCells,
                TerminalReset,
                Close,
                Save
            ]
        );
    }

    #[test]
    fn settings_focus_chain_covers_appearance_including_swatches_and_skips_disabled() {
        use SettingsFocus::*;
        let view = focus_chain_view();
        let mut expected = vec![AppearanceMode];
        for index in 0..3 {
            expected.push(Accent(index));
        }
        expected.extend([ReduceMotion, TerminalStyles, FontSize, FontFamily]);
        if font_picker::AVAILABLE {
            expected.extend([FontBrowse, BackupFontBrowse, BackupFontClear]);
        }
        expected.extend([Close, Save]);
        assert_eq!(stops_for(SettingsTab::Appearance, &view, false), expected);

        // A pending save disables Terminal styles / Browse / Clear (and keeps
        // the font size input and font family selector).
        let mut pending = vec![AppearanceMode];
        for index in 0..3 {
            pending.push(Accent(index));
        }
        pending.extend([ReduceMotion, FontSize, FontFamily, Close, Save]);
        assert_eq!(stops_for(SettingsTab::Appearance, &view, true), pending);
        // Without a backup font the Clear button is not a stop.
        let mut no_backup = focus_chain_view();
        no_backup.backup_font_text.clear();
        assert!(!stops_for(SettingsTab::Appearance, &no_backup, false).contains(&BackupFontClear));
        // An invalid font size keeps its editable text input focusable.
        let mut invalid = focus_chain_view();
        invalid.font_size_text = "999".to_owned();
        let stops = stops_for(SettingsTab::Appearance, &invalid, false);
        assert!(stops.contains(&FontSize));
        // No swatches means no Accent stops.
        let mut no_swatches = focus_chain_view();
        no_swatches.accent_light_swatches.clear();
        no_swatches.accent_dark_swatches.clear();
        assert!(!stops_for(SettingsTab::Appearance, &no_swatches, false)
            .iter()
            .any(|stop| matches!(stop, Accent(_))));
    }

    #[test]
    fn settings_focus_chain_covers_mcp_controls_key_edit_row_and_skips_disabled_buttons() {
        use SettingsFocus::*;
        let view = focus_chain_view();
        assert_eq!(
            stops_for(SettingsTab::Mcp, &view, false),
            vec![
                McpEnabled,
                ResidentInTray,
                McpListen,
                McpPort,
                McpPortApply,
                McpEditKey,
                McpGenerateKey,
                McpCopyKey,
                McpClearKey,
                McpViewUser,
                McpControlUser,
                McpAutoApprove,
                McpGrantMinutes,
                McpTimeoutSecs,
                McpTimeoutAction,
                Close,
                Save
            ]
        );
        // MCP disabled: Generate / Copy are not rendered and therefore not stops.
        let mut disabled = focus_chain_view();
        disabled.mcp_enabled = false;
        assert_eq!(
            stops_for(SettingsTab::Mcp, &disabled, false),
            vec![
                McpEnabled,
                ResidentInTray,
                McpListen,
                McpPort,
                McpPortApply,
                McpEditKey,
                McpClearKey,
                McpViewUser,
                McpControlUser,
                McpAutoApprove,
                McpGrantMinutes,
                McpTimeoutSecs,
                McpTimeoutAction,
                Close,
                Save
            ]
        );
        // No stored key: Edit key only (no Copy / Clear).
        let mut keyless = focus_chain_view();
        keyless.mcp_api_key_text.clear();
        let stops = stops_for(SettingsTab::Mcp, &keyless, false);
        assert!(stops.contains(&McpEditKey));
        assert!(!stops.contains(&McpCopyKey));
        assert!(!stops.contains(&McpClearKey));

        // While the masked key edit row is open the stops are the API-key field
        // plus Save key / Cancel (Edit / Generate / Copy / Clear are hidden).
        let mut dialog = SettingsDialogState::default();
        dialog.open = true;
        dialog.begin_open_cycle(&view);
        dialog.select_tab(SettingsTab::Mcp);
        dialog.begin_mcp_key_edit();
        dialog.observe_view(&view);
        let stops = settings_focus_stops(&dialog, &view);
        assert_eq!(
            &stops[..6],
            &[
                McpEnabled,
                ResidentInTray,
                McpListen,
                McpPort,
                McpPortApply,
                McpApiKey
            ]
        );
        assert!(stops.contains(&McpSaveKey));
        assert!(stops.contains(&McpCancelKey));
        assert!(!stops.contains(&McpEditKey));
        assert!(!stops.contains(&McpGenerateKey));
        assert!(!stops.contains(&McpCopyKey));
        assert!(!stops.contains(&McpClearKey));
        // While the key commit is pending Save key / Cancel disappear too.
        dialog.mcp_key_pending = Some(McpKeyPending::Set(McpSecret::default()));
        dialog.observe_view(&view);
        let pending = settings_focus_stops(&dialog, &view);
        assert!(pending.contains(&McpApiKey));
        assert!(!pending.contains(&McpSaveKey));
        assert!(!pending.contains(&McpCancelKey));
    }

    #[test]
    fn settings_tab_steps_with_wrap_and_drops_a_focus_that_vanished() {
        use SettingsFocus::*;
        let view = focus_chain_view();
        let mut dialog = SettingsDialogState::default();
        dialog.open = true;
        dialog.begin_open_cycle(&view);
        dialog.observe_view(&view);
        assert_eq!(dialog.tab, SettingsTab::General);
        assert_eq!(dialog.focus, None);
        // Forward walks General → … → Save → first (ConfirmClose) and wraps.
        let mut seen = Vec::new();
        for _ in 0..8 {
            dialog.focus_step(true);
            seen.push(dialog.focus);
        }
        assert_eq!(
            seen,
            vec![
                Some(ConfirmClose),
                Some(ConfirmQuit),
                Some(NewPageQuickConnect),
                Some(DebugLogging),
                Some(Language),
                Some(Shortcuts),
                Some(Close),
                Some(Save)
            ]
        );
        dialog.focus_step(true);
        assert_eq!(dialog.focus, Some(ConfirmClose));
        // Backward from no focus starts at the last stop (Save).
        dialog.set_settings_focus(None);
        dialog.focus_step(false);
        assert_eq!(dialog.focus, Some(Save));
        // Enter / Space on a toggle-like stop ask for ActivateFocus (only the
        // focused stop), never section navigation.
        dialog.set_settings_focus(Some(ConfirmClose));
        for key in ["enter", "return", "space"] {
            assert_eq!(
                route_settings_key(&mut dialog, &plain_key(key, Some(" "))),
                SettingsKeyAction::ActivateFocus,
                "{key} activates the focused toggle"
            );
        }
        assert_eq!(dialog.tab, SettingsTab::General);
        // Up/Down still switch sections from a toggle-like stop and clear the
        // ring (`select_tab`).
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("down", None)),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.tab, SettingsTab::Appearance);
        assert_eq!(dialog.focus, None);

        // Appearance: focusing a stop whose control becomes disabled drops the
        // ring on the next projection; a still-enabled stop keeps it.
        dialog.select_tab(SettingsTab::Appearance);
        dialog.observe_view(&view);
        dialog.set_settings_focus(Some(BackupFontClear));
        assert_eq!(dialog.focus, Some(BackupFontClear));
        let mut cleared = focus_chain_view();
        cleared.backup_font_text.clear();
        dialog.observe_view(&cleared);
        assert_eq!(dialog.focus, None);
        dialog.set_settings_focus(Some(ReduceMotion));
        dialog.observe_view(&view);
        assert_eq!(dialog.focus, Some(ReduceMotion));

        // MCP Port keeps the existing Enter = commit semantics; moving the
        // ring to Apply makes Enter a focused-button activation instead.
        dialog.select_tab(SettingsTab::Mcp);
        dialog.observe_view(&view);
        dialog.set_settings_focus(Some(McpPort));
        assert_eq!(dialog.mcp_focus, Some(McpField::Port));
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("enter", None)),
            SettingsKeyAction::CommitFocused
        );
        dialog.focus_step(true);
        assert_eq!(dialog.focus, Some(McpPortApply));
        assert_eq!(dialog.mcp_focus, None);
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("space", Some(" "))),
            SettingsKeyAction::ActivateFocus
        );
        // Language / Font family keep their dedicated actions.
        dialog.select_tab(SettingsTab::General);
        dialog.observe_view(&view);
        dialog.set_settings_focus(Some(Language));
        assert!(dialog.language_focus);
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("enter", None)),
            SettingsKeyAction::OpenChoiceMenu
        );
        dialog.select_tab(SettingsTab::Appearance);
        dialog.observe_view(&view);
        dialog.set_settings_focus(Some(FontFamily));
        assert!(dialog.appearance_font_focus);
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("space", Some(" "))),
            SettingsKeyAction::OpenFontMenu
        );
        // Section changes clear both the generalized ring and legacy flags.
        dialog.select_tab(SettingsTab::Terminal);
        assert_eq!(dialog.focus, None);
        assert!(!dialog.appearance_font_focus);
        assert!(!dialog.language_focus);
    }
}

#[cfg(test)]
mod appearance_font_reduce_motion_tests {
    use super::*;

    fn open_mcp_dialog(_port: &str, _key: &str) -> (SettingsDialogState, SettingsView) {
        let view = SettingsView {
            loaded: true,
            ..SettingsView::default()
        };
        let mut dialog = SettingsDialogState::default();
        dialog.open = true;
        dialog.begin_open_cycle(&view);
        (dialog, view)
    }

    fn plain_key<'a>(key: &'a str, key_char: Option<&'a str>) -> SettingsKeyInput<'a> {
        SettingsKeyInput {
            key,
            key_char,
            control: false,
            alt: false,
            shift: false,
            platform: false,
            prefer_character_input: false,
        }
    }

    fn settled_view() -> SettingsView {
        SettingsView {
            loaded: true,
            sftp_status_kind_text: SFTP_STATUS_SAVED.to_owned(),
            appearance_status_text: APPEARANCE_STATUS_SAVED.to_owned(),
            ..SettingsView::default()
        }
    }

    #[test]
    fn font_family_dropdown_filters_and_highlights_host_options() {
        let options = vec![
            "Cascadia Mono".to_owned(),
            "Consolas".to_owned(),
            "DejaVu Sans Mono".to_owned(),
        ];
        // Empty query keeps every Host option in order; the projected index is
        // the initial highlight, falling back to the first option when unset /
        // out of range. This is highlight state only, never a selection.
        let mut dialog = SettingsDialogState::default();
        dialog.open = true;
        dialog.tab = SettingsTab::Appearance;
        dialog.open_font_menu(&options, 1);
        assert!(dialog.font_menu_open);
        assert_eq!(dialog.font_menu_filtered, vec![0, 1, 2]);
        assert_eq!(dialog.font_menu_highlight, Some(1));
        assert_eq!(
            dialog.font_menu_selected_label().as_deref(),
            Some("Consolas")
        );
        dialog.open_font_menu(&options, -1);
        assert_eq!(dialog.font_menu_highlight, Some(0));
        dialog.open_font_menu(&options, 99);
        assert_eq!(dialog.font_menu_highlight, Some(0));

        // Case-insensitive substring search over the display/full label.
        dialog.set_font_menu_query("mono".to_owned());
        assert_eq!(dialog.font_menu_filtered, vec![0, 2]);
        assert_eq!(dialog.font_menu_highlight, Some(0));
        dialog.step_font_menu_highlight(1);
        assert_eq!(dialog.font_menu_highlight, Some(2));
        dialog.step_font_menu_highlight(1);
        assert_eq!(dialog.font_menu_highlight, Some(0), "highlight wraps");
        dialog.append_font_menu_query(" ");
        assert_eq!(dialog.font_menu_query, "mono ");
        dialog.set_font_menu_query("cons".to_owned());
        assert_eq!(dialog.font_menu_filtered, vec![1]);
        assert_eq!(
            dialog.font_menu_selected_label().as_deref(),
            Some("Consolas")
        );
        dialog.set_font_menu_query("nothing".to_owned());
        assert!(dialog.font_menu_filtered.is_empty());
        assert_eq!(dialog.font_menu_highlight, None);
        assert_eq!(dialog.font_menu_selected_label(), None);
        dialog.backspace_font_menu_query();
        assert_eq!(dialog.font_menu_query, "nothin");
        dialog.close_font_menu();
        assert!(!dialog.font_menu_open);
        assert!(dialog.font_menu_query.is_empty());
        assert_eq!(dialog.font_menu_highlight, None);

        // A custom font's absolute path stays the Host value but displays and
        // searches by its file name.
        let custom = vec!["C:\\Users\\me\\Fonts\\My Mono.otf".to_owned()];
        dialog.open_font_menu(&custom, 0);
        dialog.set_font_menu_query("my mono".to_owned());
        assert_eq!(dialog.font_menu_filtered, vec![0]);
        dialog.set_font_menu_query("users".to_owned());
        assert_eq!(
            dialog.font_menu_filtered,
            vec![0],
            "search also matches the full Host path"
        );
    }

    #[test]
    fn font_family_dropdown_keyboard_owns_escape_arrows_text_and_enter() {
        let options = vec![
            "Cascadia Mono".to_owned(),
            "Consolas".to_owned(),
            "DejaVu Sans Mono".to_owned(),
        ];
        let mut dialog = SettingsDialogState::default();
        dialog.open = true;
        dialog.tab = SettingsTab::Appearance;
        dialog.observe_view(&SettingsView {
            loaded: true,
            font_options: options.clone(),
            font_index: 1,
            ..SettingsView::default()
        });
        dialog.set_settings_focus(Some(SettingsFocus::FontFamily));
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("enter", None)),
            SettingsKeyAction::OpenFontMenu
        );
        dialog.open_font_menu(&options, 1);
        // Up/Down only move the dropdown highlight (no tab switch, no local
        // selection, focus stays on the selector stop).
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("down", None)),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.font_menu_highlight, Some(2));
        assert_eq!(dialog.tab, SettingsTab::Appearance);
        assert!(dialog.appearance_font_focus);
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("up", None)),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.font_menu_highlight, Some(1));
        // Typing filters the list; Backspace removes one search character.
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("c", Some("c"))),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.font_menu_query, "c");
        assert_eq!(dialog.font_menu_filtered, vec![0, 1]);
        assert_eq!(dialog.font_menu_highlight, Some(0));
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("backspace", None)),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.font_menu_query, "");
        assert_eq!(dialog.font_menu_filtered, vec![0, 1, 2]);
        // Enter dispatches the highlighted option; the Shell waits for the Host
        // projection to move the selected value.
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("enter", None)),
            SettingsKeyAction::FontMenuSelect
        );
        assert_eq!(
            dialog.font_menu_selected_label().as_deref(),
            Some("Cascadia Mono")
        );
        // Esc closes only the dropdown; Settings stays open and the selector
        // keeps its focus (a second Esc closes Settings).
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("escape", None)),
            SettingsKeyAction::None
        );
        assert!(!dialog.font_menu_open);
        assert!(dialog.open);
        assert_eq!(dialog.focus, Some(SettingsFocus::FontFamily));
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("escape", None)),
            SettingsKeyAction::Close
        );
        // With the dropdown open, Tab closes it and moves the focus ring on.
        dialog.open_font_menu(&options, 1);
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("tab", None)),
            SettingsKeyAction::None
        );
        assert!(!dialog.font_menu_open);
        assert_eq!(dialog.focus, Some(SettingsFocus::FontBrowse));
    }

    #[test]
    fn appearance_font_selector_is_keyboard_reachable_and_arrows_do_not_switch_tabs() {
        let (mut dialog, view) = open_mcp_dialog("", "");
        dialog.select_tab(SettingsTab::Appearance);
        dialog.observe_view(&view);
        // Tab walks Theme mode → Reduce motion → Terminal styles → Font size →
        // Font family: the fifth stop is the font-family selector.
        for expected in [
            SettingsFocus::AppearanceMode,
            SettingsFocus::ReduceMotion,
            SettingsFocus::TerminalStyles,
            SettingsFocus::FontSize,
        ] {
            assert_eq!(
                route_settings_key(&mut dialog, &plain_key("tab", None)),
                SettingsKeyAction::None
            );
            assert_eq!(dialog.focus, Some(expected));
            assert!(!dialog.appearance_font_focus);
        }
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("tab", None)),
            SettingsKeyAction::None
        );
        assert!(!dialog.appearance_styles_focus);
        assert!(dialog.appearance_font_focus);

        // ← / → are swallowed while the closed selector is focused: they never
        // step a Host option any more and never switch Settings sections.
        for key in [
            "left",
            "arrowleft",
            "arrow_left",
            "right",
            "arrowright",
            "arrow_right",
        ] {
            assert_eq!(
                route_settings_key(&mut dialog, &plain_key(key, None)),
                SettingsKeyAction::None,
                "{key} is consumed by the focused selector"
            );
            assert_eq!(dialog.tab, SettingsTab::Appearance, "{key} moved the tab");
            assert!(
                dialog.appearance_font_focus,
                "{key} dropped the selector focus"
            );
        }
        // Enter / Return / Space open the searchable dropdown; no Host value
        // changes until the user picks an option.
        for (key, ch) in [("enter", None), ("return", None), ("space", Some(" "))] {
            assert_eq!(
                route_settings_key(&mut dialog, &plain_key(key, ch)),
                SettingsKeyAction::OpenFontMenu,
                "{key} opens the font-family dropdown"
            );
            assert!(
                !dialog.font_menu_open,
                "{key} only routes; Shell opens the menu"
            );
        }
        // Up / Down / printable keys / command chords are swallowed while the
        // selector is focused: no tab switch, no typing leak, focus stays.
        for (key, ch) in [
            ("up", None),
            ("down", None),
            ("a", Some("a")),
            ("escape-not-a-key", None),
        ] {
            assert_eq!(
                route_settings_key(&mut dialog, &plain_key(key, ch)),
                SettingsKeyAction::None,
                "{key} is consumed by the focused selector"
            );
            assert_eq!(dialog.tab, SettingsTab::Appearance);
            assert!(dialog.appearance_font_focus);
        }
        // Esc still closes Settings (existing priority).
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("escape", None)),
            SettingsKeyAction::Close
        );
        // Tab from the selector moves on to the font Browse button; Shift+Tab
        // walks back to the selector, then to the Terminal styles entry.
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("tab", None)),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.focus, Some(SettingsFocus::FontBrowse));
        assert!(!dialog.appearance_font_focus);
        let mut shift_tab = plain_key("tab", None);
        shift_tab.shift = true;
        assert_eq!(
            route_settings_key(&mut dialog, &shift_tab),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.focus, Some(SettingsFocus::FontFamily));
        assert!(dialog.appearance_font_focus);
        assert_eq!(
            route_settings_key(&mut dialog, &shift_tab),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.focus, Some(SettingsFocus::FontSize));
        assert!(!dialog.appearance_styles_focus);
        assert!(!dialog.appearance_font_focus);
        assert_eq!(
            route_settings_key(&mut dialog, &shift_tab),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.focus, Some(SettingsFocus::TerminalStyles));
        assert!(dialog.appearance_styles_focus);
        assert!(!dialog.appearance_font_focus);
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("tab", None)),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.focus, Some(SettingsFocus::FontSize));
        assert!(!dialog.appearance_font_focus);
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("tab", None)),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.focus, Some(SettingsFocus::FontFamily));
        assert!(dialog.appearance_font_focus);
        // Up / Down are swallowed while the selector is focused, so they do
        // not leave the tab; Shift+Tab moves the ring back to the Terminal
        // styles entry, and only then does Down resume section navigation
        // (select_tab clears any selector focus).
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("down", None)),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.tab, SettingsTab::Appearance);
        assert!(dialog.appearance_font_focus);
        assert_eq!(
            route_settings_key(&mut dialog, &shift_tab),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.focus, Some(SettingsFocus::FontSize));
        assert!(!dialog.appearance_font_focus);
        assert_eq!(
            route_settings_key(&mut dialog, &shift_tab),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.focus, Some(SettingsFocus::TerminalStyles));
        assert!(!dialog.appearance_font_focus);
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("down", None)),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.tab, SettingsTab::Terminal);
        assert!(!dialog.appearance_font_focus);
        // Other tabs never reach the Appearance font selector via Tab.
        for tab in [
            SettingsTab::General,
            SettingsTab::Terminal,
            SettingsTab::Security,
            SettingsTab::Mcp,
            SettingsTab::Advanced,
            SettingsTab::Sftp,
        ] {
            dialog.select_tab(tab);
            dialog.observe_view(&view);
            let _ = route_settings_key(&mut dialog, &plain_key("tab", None));
            assert!(!dialog.appearance_font_focus, "{tab:?}");
        }
    }

    #[test]
    fn appearance_font_selector_cannot_race_a_pending_save() {
        let mut dialog = SettingsDialogState {
            open: true,
            tab: SettingsTab::Appearance,
            save_pending: true,
            ..SettingsDialogState::default()
        };
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("tab", None)),
            SettingsKeyAction::None
        );
        assert!(!dialog.appearance_styles_focus);
        assert!(!dialog.appearance_font_focus);
        // Even with stale focus flags a pending save stops Tab from focusing
        // either control and Enter / arrows do nothing.
        dialog.appearance_font_focus = true;
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("right", None)),
            SettingsKeyAction::None,
            "the closed selector no longer steps a Host option"
        );
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("enter", None)),
            SettingsKeyAction::OpenFontMenu,
            "routing itself is pure; the Shell handler guards opening while saving"
        );
        assert!(!dialog.font_menu_open);
        dialog.appearance_font_focus = false;
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("enter", None)),
            SettingsKeyAction::None
        );
    }

    #[test]
    fn reduce_motion_edit_uses_host_setter_and_appearance_copy_is_localized() {
        let edit = SettingsEdit::ReduceMotion(true);
        assert_eq!(
            edit.to_action(),
            ShellAction::HostUiCall {
                method: "set_reduce_motion",
                args: vec![HostArg::Bool(true)],
            }
        );
        assert_eq!(
            SettingsEdit::ReduceMotion(false).to_action(),
            ShellAction::HostUiCall {
                method: "set_reduce_motion",
                args: vec![HostArg::Bool(false)],
            }
        );
        // The font-family edit is the Host's raw-family draft update; only the
        // projected options are ever sent so validation passes on Save.
        assert_eq!(
            SettingsEdit::FontFamily("Consolas".to_owned()).to_action(),
            ShellAction::HostUiCall {
                method: "update_settings_appearance_font_family",
                args: vec![HostArg::Str("Consolas".to_owned())],
            }
        );
        // Localized visible copy for the new Appearance controls.
        assert_eq!(settings_tr("Reduce motion"), "减少动画");
        assert_eq!(settings_tr("Font family"), "字体");
        assert!(!settings_tr("Reduce motion").is_ascii());
        assert!(!settings_tr(
            "Turns off non-essential GPUI animations, including the Settings open transition."
        )
        .is_ascii());
        assert!(!settings_tr(
            "Choose from the Host font options. Applied to the open terminal when you save."
        )
        .is_ascii());
        assert!(!settings_tr(
            "Terminal font size in logical pixels (6–72). Applied to open terminals on Save."
        )
        .is_ascii());
    }

    #[test]
    fn settings_open_serial_restarts_animation_and_clears_selector_focus() {
        let view = settled_view();
        let mut dialog = SettingsDialogState::default();
        dialog.open = true;
        dialog.begin_open_cycle(&view);
        dialog.observe_view(&view);
        let first = dialog.open_serial;
        assert_eq!(first, 1);
        dialog.appearance_font_focus = true;
        dialog.appearance_styles_focus = true;
        // Close → reopen: transient state and focus flags reset, serial moves so
        // the GPUI `with_animation` id is fresh and the fade restarts.
        dialog.begin_open_cycle(&view);
        assert_eq!(dialog.open_serial, first + 1);
        assert_eq!(dialog.tab, SettingsTab::General);
        assert!(!dialog.appearance_font_focus);
        assert!(!dialog.appearance_styles_focus);
        // Reducing motion is projected and mapped (from_projection test covers
        // the true mapping); the GPUI Shell consults this bool to skip the fade
        // and drives `App::set_reduce_motion`.
        let mut projection = ShellProjection::default();
        assert!(!SettingsView::from_projection(&projection).reduce_motion);
        projection.settings_reduce_motion = true;
        assert!(SettingsView::from_projection(&projection).reduce_motion);
        // New fields never leak into Debug output in surprising ways.
        let debug = format!("{:?}", SettingsView::from_projection(&projection));
        assert!(debug.contains("reduce_motion: true"), "{debug}");
        assert!(debug.contains("font_index: 0"), "{debug}");
    }

    #[test]
    fn language_edit_maps_to_set_ui_language_with_the_host_value() {
        for (index, value) in [
            (language::SYSTEM_OPTION_INDEX, "system"),
            (language::ZH_CN_OPTION_INDEX, "zh-CN"),
            (language::EN_US_OPTION_INDEX, "en-US"),
            (9, "system"),
            (-1, "system"),
        ] {
            let edit = SettingsEdit::SetLanguage(index);
            match edit.to_action() {
                ShellAction::HostUiCall { method, args } => {
                    assert_eq!(method, "set_ui_language");
                    assert_eq!(args, vec![HostArg::Str(value.to_owned())]);
                }
                other => panic!("language edit must be a HostUiCall, got {other:?}"),
            }
        }
        assert_ne!(SettingsEdit::SetLanguage(1), SettingsEdit::CloseSettings);
        assert_ne!(SettingsEdit::SetLanguage(1), SettingsEdit::SaveAll);
    }

    #[test]
    fn language_control_follows_the_host_projection_and_never_selects_optimistically() {
        let mut view = settled_view();
        view.language_text = "zh-CN".to_owned();
        let mut dialog = SettingsDialogState::default();
        dialog.open = true;
        dialog.begin_open_cycle(&view);
        dialog.observe_view(&view);
        // Selected option comes from the projection (`zh-CN` -> index 1).
        assert_eq!(dialog.tab, SettingsTab::General);
        assert_eq!(dialog.language_index, 1);
        assert_eq!(dialog.language_focus_index, 1);
        assert!(!dialog.language_focus);

        // Tab walks the General stops in visual order: Confirm close tabs →
        // Confirm quit → New page Quick Connect → Debug logging → Language;
        // arrows move only the language highlight.
        for expected in [
            SettingsFocus::ConfirmClose,
            SettingsFocus::ConfirmQuit,
            SettingsFocus::NewPageQuickConnect,
            SettingsFocus::DebugLogging,
            SettingsFocus::Language,
        ] {
            assert_eq!(
                route_settings_key(&mut dialog, &plain_key("tab", None)),
                SettingsKeyAction::None
            );
            assert_eq!(dialog.focus, Some(expected));
        }
        assert!(dialog.language_focus);
        assert_eq!(dialog.choice_menu_open, None);
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("enter", None)),
            SettingsKeyAction::OpenChoiceMenu
        );
        assert_eq!(
            dialog.choice_menu_open, None,
            "routing only; the Shell opens it"
        );
        let options = settings_choice_options(SettingsFocus::Language, &view)
            .expect("language options come from the Host projection");
        let selected = dialog.language_index;
        dialog.open_choice_menu(SettingsFocus::Language, selected, &options);
        assert_eq!(dialog.choice_menu_open, Some(SettingsFocus::Language));
        assert_eq!(dialog.choice_menu_highlight, 1);
        assert_eq!(dialog.language_focus_index, 1);
        // Arrow keys move only the open dropdown's highlight, never a tab.
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("right", None)),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.choice_menu_highlight, 2);
        assert_eq!(dialog.language_focus_index, 2);
        assert_eq!(
            dialog.language_index, 1,
            "highlight never becomes the selected language"
        );
        assert_eq!(
            dialog.tab,
            SettingsTab::General,
            "dropdown arrows do not switch sections"
        );
        // Enter asks the Shell to dispatch the highlighted option (en-US).
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("enter", None)),
            SettingsKeyAction::ChooseMenuOption
        );
        assert_eq!(dialog.choice_menu_highlight_value(), Some(2));
        assert_eq!(
            dialog.language_index, 1,
            "selected option still comes from the projection until the Host echoes"
        );
        // The Handler closes the dropdown and waits for the projection.
        dialog.close_choice_menu();
        assert_eq!(dialog.language_focus_index, 1);
        assert_eq!(dialog.choice_menu_open, None);
        // ... a projection with the old preference leaves the selection unchanged.
        dialog.sync_at(&view, Instant::now());
        assert_eq!(dialog.language_index, 1);
        assert_eq!(dialog.language_focus_index, 1);
        // ... the echoed projection (`en-US`) moves the committed selection; the
        // closed dropdown follows the projection again.
        view.language_text = "en-US".to_owned();
        dialog.sync_at(&view, Instant::now());
        assert_eq!(dialog.language_index, 2);
        assert_eq!(dialog.language_focus_index, 2);
        // Space opens the dropdown again from the focused trigger.
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("space", Some(" "))),
            SettingsKeyAction::OpenChoiceMenu
        );
        let selected = dialog.language_index;
        dialog.open_choice_menu(SettingsFocus::Language, selected, &options);
        // Right/Down wrap and Left/Up wrap over the three offered options.
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("right", None)),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.choice_menu_highlight, 0);
        assert_eq!(dialog.language_focus_index, 0);
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("left", None)),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.choice_menu_highlight, 2);
        assert_eq!(dialog.language_focus_index, 2);
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("down", None)),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.choice_menu_highlight, 0);
        assert_eq!(dialog.language_focus_index, 0);
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("up", None)),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.choice_menu_highlight, 2);
        assert_eq!(dialog.tab, SettingsTab::General);
        // Esc closes only the dropdown; the next Esc closes Settings.
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("escape", None)),
            SettingsKeyAction::None
        );
        assert_eq!(dialog.choice_menu_open, None);
        assert!(dialog.open);
        assert_eq!(dialog.focus, Some(SettingsFocus::Language));
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("escape", None)),
            SettingsKeyAction::Close
        );
        // Shift+Tab moves the ring back to Debug logging (not a blur); Enter
        // then activates only that focused toggle.
        let mut shift = plain_key("tab", None);
        shift.shift = true;
        assert_eq!(
            route_settings_key(&mut dialog, &shift),
            SettingsKeyAction::None
        );
        assert!(!dialog.language_focus);
        assert_eq!(dialog.focus, Some(SettingsFocus::DebugLogging));
        assert_eq!(
            route_settings_key(&mut dialog, &plain_key("enter", None)),
            SettingsKeyAction::ActivateFocus
        );
        // While blurred, a projection change moves the highlight too.
        view.language_text = "system".to_owned();
        dialog.sync_at(&view, Instant::now());
        assert_eq!(dialog.language_index, 0);
        assert_eq!(dialog.language_focus_index, 0);
        // Leaving the tab clears the focus; reopening starts from General with
        // the projected selection.
        dialog.focus_language_tab(false);
        dialog.select_tab(SettingsTab::Terminal);
        assert!(!dialog.language_focus);
        assert_eq!(dialog.tab, SettingsTab::Terminal);
        dialog.begin_open_cycle(&view);
        assert_eq!(dialog.tab, SettingsTab::General);
        assert_eq!(dialog.language_index, 0);
        assert_eq!(dialog.language_focus_index, 0);
        assert!(!dialog.language_focus);
        // Closed dialogs clear the highlight and adopt the fresh projection on
        // the next open (persisted preference re-projected by the Host).
        dialog.focus_language_tab(false);
        dialog.open = false;
        dialog.sync(&view);
        assert!(!dialog.language_focus);
        view.language_text = "en-US".to_owned();
        dialog.open = true;
        dialog.begin_open_cycle(&view);
        assert_eq!(dialog.language_index, 2);
        assert_eq!(dialog.language_focus_index, 2);
    }

    // ---- S5: custom font / backup font pickers ------------------------------

    #[test]
    fn font_browse_and_backup_edits_use_the_existing_host_draft_actions() {
        let custom = "C:\\Fonts\\My Mono.ttf".to_owned();
        assert_eq!(
            SettingsEdit::FontFamily(custom.clone()).to_action(),
            ShellAction::HostUiCall {
                method: "update_settings_appearance_font_family",
                args: vec![HostArg::Str(custom)],
            }
        );
        let backup = "C:\\Fonts\\Fallback.otf".to_owned();
        assert_eq!(
            SettingsEdit::BackupFont(backup.clone()).to_action(),
            ShellAction::HostUiCall {
                method: "update_settings_appearance_backup_font",
                args: vec![HostArg::Str(backup)],
            }
        );
        // Clear sends the empty string through the same draft action; the Host
        // normalizes empty to "no backup font" and Save persists the clear.
        assert_eq!(
            SettingsEdit::BackupFont(String::new()).to_action(),
            ShellAction::HostUiCall {
                method: "update_settings_appearance_backup_font",
                args: vec![HostArg::Str(String::new())],
            }
        );
    }

    #[test]
    fn font_file_pick_accepts_only_ttf_and_otf_paths() {
        for valid in [
            "C:\\Fonts\\My Mono.ttf",
            "C:/Users/me/AppData/Local/Microsoft/Windows/Fonts/CascadiaMono.OTF",
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
            "  C:\\Fonts\\Custom.Otf  ",
        ] {
            assert!(font_file_path_supported(valid), "must accept {valid:?}");
        }
        for invalid in [
            "",
            "   ",
            "Consolas",
            "C:\\Fonts\\font.ttc",
            "C:\\Fonts\\font.woff2",
            "C:\\Fonts\\font.ttf.exe",
            "C:\\Fonts\\font.ttf\\readme",
            "C:\\Fonts\\readme",
        ] {
            assert!(
                !font_file_path_supported(invalid),
                "must reject {invalid:?}"
            );
        }
    }

    #[test]
    fn custom_font_chip_shows_the_file_name_while_presets_stay_intact() {
        assert_eq!(
            font_chip_display_label(
                r"C:\Users\me\AppData\Local\Temp\theme19-s5-e2e\fonts\theme19-custom-mono.ttf"
            ),
            "theme19-custom-mono.ttf"
        );
        assert_eq!(
            font_chip_display_label("/usr/share/fonts/truetype/custom/very-long-font-name.otf"),
            "very-long-font-name.otf"
        );
        assert_eq!(font_chip_display_label("Consolas"), "Consolas");
        assert_eq!(
            font_chip_display_label("DejaVu Sans Mono"),
            "DejaVu Sans Mono"
        );
        assert_eq!(
            font_chip_display_label("  DejaVu Sans Mono  "),
            "DejaVu Sans Mono"
        );
    }

    #[test]
    fn font_picker_in_flight_guards_survive_projection_sync_until_completion() {
        let view = SettingsView {
            loaded: true,
            ..SettingsView::default()
        };
        let mut dialog = SettingsDialogState::default();
        dialog.open = true;
        dialog.begin_open_cycle(&view);
        assert!(!dialog.font_browse_in_flight);
        assert!(!dialog.backup_browse_in_flight);

        // A picker starts on the background executor.
        dialog.font_browse_in_flight = true;
        dialog.backup_browse_in_flight = true;
        // Projection refreshes while the native dialog is open must not clear
        // the guards (that would allow a second modal picker to start).
        dialog.sync(&view);
        assert!(dialog.font_browse_in_flight);
        assert!(dialog.backup_browse_in_flight);
        // Closing Settings while the picker is open also keeps the guard until
        // the foreground completion runs and clears it.
        dialog.open = false;
        dialog.sync(&view);
        assert!(dialog.font_browse_in_flight);
        assert!(dialog.backup_browse_in_flight);
        dialog.font_browse_in_flight = false;
        dialog.backup_browse_in_flight = false;
        assert!(!dialog.font_browse_in_flight);
        assert!(!dialog.backup_browse_in_flight);
        // A fresh open re-enables both browsers.
        dialog.open = true;
        dialog.begin_open_cycle(&view);
        assert!(!dialog.font_browse_in_flight);
        assert!(!dialog.backup_browse_in_flight);
    }

    #[test]
    fn resolve_font_pick_classifies_cancel_supported_and_unsupported() {
        assert_eq!(resolve_font_pick(None), FontPickOutcome::Cancelled);
        assert_eq!(
            resolve_font_pick(Some("   ".to_owned())),
            FontPickOutcome::Cancelled
        );
        assert_eq!(
            resolve_font_pick(Some("  C:\\Fonts\\My Mono.ttf  ".to_owned())),
            FontPickOutcome::Draft("C:\\Fonts\\My Mono.ttf".to_owned())
        );
        assert_eq!(
            resolve_font_pick(Some("/usr/share/fonts/x/My.OTF".to_owned())),
            FontPickOutcome::Draft("/usr/share/fonts/x/My.OTF".to_owned())
        );
        for unsupported in [
            "C:\\Fonts\\font.ttc",
            "C:\\Fonts\\font.woff2",
            "C:\\Fonts\\font.ttf.exe",
            "C:\\Fonts\\readme",
        ] {
            assert_eq!(
                resolve_font_pick(Some(unsupported.to_owned())),
                FontPickOutcome::Unsupported,
                "must flag {unsupported:?} instead of silently dropping it"
            );
        }
    }

    #[test]
    fn native_picker_fallback_hint_is_absent_on_windows_and_localized_when_needed() {
        use crate::view::i18n;
        use crate::view::language::Language;
        assert_eq!(font_picker_unavailable_hint_for(true), None);
        let hint = font_picker_unavailable_hint_for(false).expect("fallback hint");
        assert!(
            hint.contains("unavailable on this system") && hint.contains("font presets"),
            "{hint}"
        );
        i18n::set_active_language(Language::EnUs);
        assert_eq!(
            settings_tr(font_pick_unsupported_message()),
            font_pick_unsupported_message()
        );
        assert_eq!(settings_tr(hint), hint);
        // On Windows the native picker exists, so the production helper is
        // None; on every other target it is the fallback hint.
        #[cfg(windows)]
        assert_eq!(font_picker_unavailable_hint(), None);
        #[cfg(not(windows))]
        assert_eq!(font_picker_unavailable_hint(), Some(hint));
        i18n::set_active_language(Language::ZhCn);
        let zh_hint = settings_tr(hint);
        assert!(
            zh_hint
                .chars()
                .any(|ch| ('\u{4e00}'..='\u{9fff}').contains(&ch)),
            "zh-CN fallback hint must be localized: {zh_hint}"
        );
        assert!(
            !zh_hint.contains("unavailable") && !zh_hint.contains("Browse"),
            "zh-CN fallback hint leaked English: {zh_hint}"
        );
        assert_ne!(
            settings_tr(font_pick_unsupported_message()),
            font_pick_unsupported_message()
        );
        i18n::set_active_language(Language::ZhCn);
    }

    #[test]
    fn font_pick_error_is_local_state_and_clears_on_reopen_and_close() {
        let view = SettingsView {
            loaded: true,
            ..SettingsView::default()
        };
        let mut dialog = SettingsDialogState::default();
        dialog.open = true;
        dialog.begin_open_cycle(&view);
        assert!(dialog.font_pick_error.is_none());
        dialog.font_pick_error = Some("picked a .ttc".to_owned());
        // A projection refresh while open must not silently drop the inline
        // picker feedback.
        dialog.sync(&view);
        assert_eq!(dialog.font_pick_error.as_deref(), Some("picked a .ttc"));
        dialog.open = false;
        dialog.sync(&view);
        assert!(dialog.font_pick_error.is_none());
        dialog.open = true;
        dialog.begin_open_cycle(&view);
        assert!(dialog.font_pick_error.is_none());
        // A local pick error never masquerades as a Host appearance status.
        assert!(!view.appearance_status_is_error());
        assert!(view.appearance_status_text.trim().is_empty());
    }

    #[test]
    fn backup_font_long_path_chip_keeps_only_the_file_name_visible() {
        let backup = r"C:\Users\someone with a long name\AppData\Local\Temp\theme20-s5-e2e\fonts with spaces and many characters\theme20-backup-mono.ttf";
        assert_eq!(font_chip_display_label(backup), "theme20-backup-mono.ttf");
        // The full path stays in the aria label (and in the Host value/Save).
        let aria = format!("Backup font: {backup}");
        assert!(aria.contains("fonts with spaces and many characters"));
        assert!(aria.ends_with("theme20-backup-mono.ttf"));
    }

    #[test]
    fn settings_language_copy_switches_live_and_restores_zh_cn() {
        use crate::view::i18n;
        use crate::view::language::Language;
        // zh-CN primary: the new General copy is localized and the two language
        // names stay in their own script.
        i18n::set_active_language(Language::ZhCn);
        assert_eq!(settings_tr("Language"), "语言");
        assert_eq!(settings_tr("System default"), "系统默认");
        assert_eq!(settings_tr("简体中文 (zh-CN)"), "简体中文 (zh-CN)");
        assert_eq!(settings_tr("English (en-US)"), "English (en-US)");
        assert_eq!(
            settings_tr(
                "Applies to menus, dialogs and the status bar. Saved by the Host immediately."
            ),
            "应用于菜单、对话框与状态栏。由 Host 立即保存。"
        );
        assert_eq!(
            settings_tr("Change the UI language on the General tab."),
            "请在“通用”标签页更改界面语言。"
        );
        // en-US: every Settings label falls through to its English msgid.
        i18n::set_active_language(Language::EnUs);
        assert_eq!(settings_tr("Language"), "Language");
        assert_eq!(settings_tr("System default"), "System default");
        assert_eq!(settings_tr("General"), "General");
        assert_eq!(
            settings_tr("Confirm before closing tabs"),
            "Confirm before closing tabs"
        );
        assert_eq!(
            settings_tr(
                "Applies to menus, dialogs and the status bar. Saved by the Host immediately."
            ),
            "Applies to menus, dialogs and the status bar. Saved by the Host immediately."
        );
        assert_eq!(
            settings_tr("Change the UI language on the General tab."),
            "Change the UI language on the General tab."
        );
        // Restore for anything else on this thread.
        i18n::set_active_language(Language::ZhCn);
        assert_eq!(settings_tr("Language"), "语言");
    }

    #[test]
    fn mcp_errors_timeouts_and_status_copy_switch_between_zh_and_en() {
        use crate::view::language::Language;

        i18n::set_active_language(Language::ZhCn);
        assert_eq!(validate_mcp_port(""), Err("请输入 MCP 端口（1–65535）。"));
        assert_eq!(
            validate_mcp_port("abc"),
            Err("端口只能包含数字，范围 1–65535。")
        );
        assert_eq!(
            validate_mcp_port("0"),
            Err("端口必须是 1–65535 之间的数字。")
        );
        assert_eq!(
            validate_mcp_api_key("  "),
            Err("密钥不能为空；如需清除已保存的密钥，请点击“清除密钥”。")
        );
        assert_eq!(
            mcp_commit_error("Could not save the port", "disk full"),
            "端口保存失败：disk full"
        );
        assert_eq!(
            mcp_commit_error("Could not clear the key", ""),
            "清除密钥失败。"
        );
        assert_eq!(
            settings_status_display(APPEARANCE_STATUS_SAVED),
            "已保存终端外观默认值。"
        );
        assert_eq!(
            settings_status_display(
                "Changes apply to terminals opened after saving; open terminals keep their theme."
            ),
            "更改将应用于保存后打开的终端；已打开的终端保留其主题。"
        );
        assert_eq!(
            settings_status_display("Defaults apply to new SFTP tabs."),
            "默认值将应用于新的 SFTP 标签页。"
        );
        assert_eq!(
            settings_status_display("Saved the SFTP defaults."),
            "已保存 SFTP 默认值。"
        );
        assert_eq!(settings_status_display("Set"), "已设置");
        assert_eq!(settings_status_display("Not set"), "未设置");
        assert_eq!(
            settings_status_display("font size: out of range"),
            "font size: out of range",
            "raw Host detail stays verbatim"
        );
        for (key, zh) in [
            (
                "Saving the port timed out. Try again.",
                "保存端口超时，请重试。",
            ),
            (
                "Saving the key timed out. Try again.",
                "保存密钥超时，请重试。",
            ),
            (
                "Clearing the key timed out. Try again.",
                "清除密钥超时，请重试。",
            ),
            ("Could not clear the key", "清除密钥失败"),
            ("Could not save the key", "保存密钥失败"),
            (
                "Saving the approval retention timed out. Try again.",
                "会话授权有效期保存超时，请重试。",
            ),
            (
                "Saving the approval timeout timed out. Try again.",
                "审批超时设置保存超时，请重试。",
            ),
            (
                "Could not save approval retention",
                "会话授权有效期保存失败",
            ),
            ("Could not save approval timeout", "审批超时保存失败"),
            ("Could not save the timeout action", "超时处理保存失败"),
            (
                "Saving the timeout action timed out. Try again.",
                "超时处理保存超时，请重试。",
            ),
            ("Approval retention", "会话授权有效期"),
            ("Approval timeout", "审批超时"),
            ("On timeout", "超时处理"),
            ("Deny", "拒绝"),
            ("Allow", "允许"),
        ] {
            assert_eq!(settings_tr(key), zh, "zh-CN timeout/error key {key}");
        }

        i18n::set_active_language(Language::EnUs);
        assert_eq!(validate_mcp_port(""), Err("Enter an MCP port (1–65535)."));
        assert_eq!(
            validate_mcp_port("abc"),
            Err("The port may contain digits only, in the range 1–65535.")
        );
        assert_eq!(
            validate_mcp_port("0"),
            Err("The port must be a number between 1 and 65535.")
        );
        assert_eq!(
            validate_mcp_api_key("  "),
            Err("The key must not be empty; to clear the saved key, click “Clear key”.")
        );
        assert_eq!(
            validate_mcp_control_grant_minutes(""),
            Err("Enter approval retention in minutes (1–1440).")
        );
        assert_eq!(
            validate_mcp_control_grant_minutes("1441"),
            Err("Approval retention must be a whole number between 1 and 1440 minutes.")
        );
        assert_eq!(
            validate_mcp_consent_timeout_secs(""),
            Err("Enter an approval timeout in seconds (1–3600).")
        );
        assert_eq!(
            validate_mcp_consent_timeout_secs("3601"),
            Err("Approval timeout must be a whole number between 1 and 3600 seconds.")
        );
        assert_eq!(
            mcp_commit_error("Could not save the port", "disk full"),
            "Could not save the port: disk full"
        );
        assert_eq!(
            mcp_commit_error("Could not save the key", "  "),
            "Could not save the key."
        );
        assert_eq!(
            mcp_commit_error("Could not clear the key", ""),
            "Could not clear the key."
        );
        assert_eq!(
            settings_status_display(APPEARANCE_STATUS_SAVED),
            APPEARANCE_STATUS_SAVED
        );
        assert_eq!(
            settings_status_display("Defaults apply to new SFTP tabs."),
            "Defaults apply to new SFTP tabs."
        );
        assert_eq!(
            settings_status_display("Saved the SFTP defaults."),
            "Saved the SFTP defaults."
        );
        assert_eq!(settings_status_display("Set"), "Set");
        assert_eq!(settings_status_display("Not set"), "Not set");
        for key in [
            "Saving the port timed out. Try again.",
            "Saving the key timed out. Try again.",
            "Clearing the key timed out. Try again.",
            "Could not save the port",
            "Could not clear the key",
            "Could not save the key",
            "Saving the approval retention timed out. Try again.",
            "Saving the approval timeout timed out. Try again.",
            "Could not save approval retention",
            "Could not save approval timeout",
            "Could not save the timeout action",
            "Saving the timeout action timed out. Try again.",
            "Approval retention",
            "Approval timeout",
            "On timeout",
            "Deny",
            "Allow",
        ] {
            assert_eq!(settings_tr(key), key, "en-US key {key} must pass through");
        }
        i18n::set_active_language(Language::ZhCn);
    }

    fn key_input<'a>(
        key: &'a str,
        key_char: Option<&'a str>,
        control: bool,
        shift: bool,
        alt: bool,
        prefer: bool,
    ) -> SettingsKeyInput<'a> {
        SettingsKeyInput {
            key,
            key_char,
            control,
            alt,
            shift,
            platform: false,
            prefer_character_input: prefer,
        }
    }

    /// Open Settings on the MCP tab with the given projected port/key (this
    /// test module's own `open_mcp_dialog` stub ignores its arguments).
    fn mcp_dialog(port: &str, key: &str) -> (SettingsDialogState, SettingsView) {
        let view = SettingsView {
            loaded: true,
            mcp_enabled: true,
            mcp_port_text: port.to_owned(),
            mcp_api_key_text: key.to_owned(),
            ..SettingsView::default()
        };
        let mut dialog = SettingsDialogState::default();
        dialog.open = true;
        dialog.begin_open_cycle(&view);
        dialog.select_tab(SettingsTab::Mcp);
        (dialog, view)
    }

    #[test]
    fn mcp_caret_edits_in_the_middle_and_replaces_selection() {
        let (mut dialog, _view) = mcp_dialog("1876", "");
        dialog.focus_mcp_field(McpField::Port);
        // Focusing places the caret at the end of the existing draft.
        assert_eq!(dialog.mcp_caret(McpField::Port), Caret::at(4));
        assert!(dialog.move_mcp_caret(Motion::Left, false));
        assert!(dialog.move_mcp_caret(Motion::Left, false));
        assert_eq!(dialog.mcp_caret(McpField::Port), Caret::at(2));
        // Insert in the middle: "18" + "9" + "76".
        assert!(dialog.append_mcp_text("9"));
        assert_eq!(dialog.mcp_text(McpField::Port), "18976");
        assert_eq!(dialog.mcp_caret(McpField::Port), Caret::at(3));
        // Home then Shift+End selects the whole buffer; typing replaces it.
        assert!(dialog.move_mcp_caret(Motion::Home, false));
        assert!(dialog.move_mcp_caret(Motion::End, true));
        assert_eq!(
            dialog.mcp_caret(McpField::Port).selection("18976"),
            Some("18976")
        );
        assert!(dialog.append_mcp_text("7"));
        assert_eq!(dialog.mcp_text(McpField::Port), "7");
        assert_eq!(dialog.mcp_caret(McpField::Port), Caret::at(1));
        assert!(!dialog.mcp_caret(McpField::Port).has_selection());
        // Delete at the end is a no-op; Home then Delete drops the "7".
        assert!(!dialog.delete_mcp());
        assert!(dialog.move_mcp_caret(Motion::Home, false));
        assert!(dialog.delete_mcp());
        assert_eq!(dialog.mcp_text(McpField::Port), "");
        assert!(!dialog.backspace_mcp());
    }

    #[test]
    fn mcp_port_cap_counts_the_replaced_selection() {
        let (mut dialog, _view) = mcp_dialog("12345", "");
        dialog.focus_mcp_field(McpField::Port);
        assert!(dialog.move_mcp_caret(Motion::Home, false));
        assert!(dialog.move_mcp_caret(Motion::Right, true));
        assert!(dialog.move_mcp_caret(Motion::Right, true));
        assert_eq!(
            dialog.mcp_caret(McpField::Port).selection("12345"),
            Some("12")
        );
        // "12345" is full, but replacing the selected "12" frees two slots.
        assert!(dialog.append_mcp_text("987"));
        // Two slots freed by the replaced "12"; the "7" spills past the cap.
        assert_eq!(dialog.mcp_text(McpField::Port), "98345");
        assert_eq!(dialog.mcp_caret(McpField::Port), Caret::at(2));
    }

    #[test]
    fn mcp_route_caret_selection_delete_select_all_copy_cut() {
        let (mut dialog, _view) = mcp_dialog("1876", "");
        dialog.focus_mcp_field(McpField::Port);
        let k = key_input("left", None, false, false, false, false);
        assert_eq!(route_settings_key(&mut dialog, &k), SettingsKeyAction::None);
        assert_eq!(dialog.mcp_caret(McpField::Port), Caret::at(3));
        let k = key_input("left", None, false, true, false, false);
        route_settings_key(&mut dialog, &k);
        assert_eq!(
            dialog.mcp_caret(McpField::Port),
            Caret { pos: 2, anchor: 3 }
        );
        // Shift+Home extends to the start; then Right collapses to the end.
        let k = key_input("home", None, false, true, false, false);
        route_settings_key(&mut dialog, &k);
        assert_eq!(
            dialog.mcp_caret(McpField::Port).selection("1876"),
            Some("187")
        );
        let k = key_input("right", None, false, false, false, false);
        route_settings_key(&mut dialog, &k);
        assert_eq!(dialog.mcp_caret(McpField::Port), Caret::at(3));
        // End + Delete no-op; Home + Delete removes the first char.
        let k = key_input("end", None, false, false, false, false);
        route_settings_key(&mut dialog, &k);
        assert_eq!(dialog.mcp_caret(McpField::Port), Caret::at(4));
        let k = key_input("delete", None, false, false, false, false);
        route_settings_key(&mut dialog, &k);
        assert_eq!(dialog.mcp_text(McpField::Port), "1876");
        let k = key_input("home", None, false, false, false, false);
        route_settings_key(&mut dialog, &k);
        let k = key_input("delete", None, false, false, false, false);
        route_settings_key(&mut dialog, &k);
        assert_eq!(dialog.mcp_text(McpField::Port), "876");
        assert_eq!(dialog.mcp_caret(McpField::Port), Caret::at(0));
        // Ctrl+A selects all; Ctrl+C returns only the selection; Ctrl+X cuts.
        let k = key_input("a", None, true, false, false, false);
        route_settings_key(&mut dialog, &k);
        assert_eq!(
            dialog.mcp_caret(McpField::Port).selection("876"),
            Some("876")
        );
        let k = key_input("c", None, true, false, false, false);
        assert_eq!(
            route_settings_key(&mut dialog, &k),
            SettingsKeyAction::CopySelection
        );
        assert_eq!(dialog.copy_mcp_selection().as_deref(), Some("876"));
        let k = key_input("x", None, true, false, false, false);
        assert_eq!(
            route_settings_key(&mut dialog, &k),
            SettingsKeyAction::CutSelection
        );
        assert_eq!(dialog.cut_mcp_selection().as_deref(), Some("876"));
        assert_eq!(dialog.mcp_text(McpField::Port), "");
        // Ctrl+V still maps to the paste action (which reads the clipboard).
        let k = key_input("v", None, true, false, false, false);
        assert_eq!(
            route_settings_key(&mut dialog, &k),
            SettingsKeyAction::Paste
        );
    }

    #[test]
    fn mcp_ime_commit_and_dead_altgr_keys_insert_at_the_caret() {
        let (mut dialog, _view) = mcp_dialog("1876", "stored");
        dialog.focus_mcp_field(McpField::ApiKey);
        assert_eq!(dialog.mcp_caret(McpField::ApiKey), Caret::at(0));
        // Multi-character IME commit is one insert, at the caret.
        assert!(dialog.append_mcp_text("你好"));
        assert_eq!(dialog.mcp_text(McpField::ApiKey), "你好");
        assert_eq!(dialog.mcp_caret(McpField::ApiKey), Caret::at(2));
        assert!(dialog.append_mcp_text("ab"));
        assert_eq!(dialog.mcp_text(McpField::ApiKey), "你好ab");
        assert!(dialog.append_mcp_text(" cd"));
        assert_eq!(dialog.mcp_text(McpField::ApiKey), "你好ab cd");
        // Ctrl+Left word jump lands on the start of "cd", then insert there.
        assert!(dialog.move_mcp_caret(Motion::WordLeft, false));
        assert_eq!(dialog.mcp_caret(McpField::ApiKey), Caret::at(5));
        assert!(dialog.append_mcp_text("X"));
        assert_eq!(dialog.mcp_text(McpField::ApiKey), "你好ab Xcd");
        // Dead-key start (prefer_character_input, accent in key_char): swallowed,
        // no stray accent.
        let k = key_input("'", Some("'"), false, false, false, true);
        assert_eq!(route_settings_key(&mut dialog, &k), SettingsKeyAction::None);
        assert_eq!(dialog.mcp_text(McpField::ApiKey), "你好ab Xcd");
        // AltGr (Ctrl+Alt + prefer) appends its produced character at the caret.
        let k = key_input("e", Some("é"), true, false, true, true);
        assert_eq!(route_settings_key(&mut dialog, &k), SettingsKeyAction::None);
        assert_eq!(dialog.mcp_text(McpField::ApiKey), "你好ab Xécd");
        // The masked display has one bullet per draft character, so the caret
        // and selection char indices map 1:1.
        let masked = mask_mcp_secret(dialog.mcp_text(McpField::ApiKey));
        assert_eq!(
            masked.chars().count(),
            dialog.mcp_text(McpField::ApiKey).chars().count()
        );
        assert_eq!(dialog.mcp_caret(McpField::ApiKey), Caret::at(7));
        // Port filters IME / AltGr non-digits; digits still insert at the caret.
        dialog.focus_mcp_field(McpField::Port);
        assert!(!dialog.append_mcp_text("你好é"));
        assert_eq!(dialog.mcp_text(McpField::Port), "1876");
        assert!(dialog.move_mcp_caret(Motion::Home, false));
        assert!(dialog.append_mcp_text("5"));
        assert_eq!(dialog.mcp_text(McpField::Port), "51876");
    }
}

#[cfg(test)]
mod i18n_audit_tests {
    use super::*;
    use crate::view::i18n::set_active_language;
    use crate::view::language::Language;

    #[test]
    fn host_settings_rejections_localize_and_keep_raw_details() {
        set_active_language(Language::ZhCn);
        assert_eq!(
            settings_status_display("Choose the editor executable before saving."),
            "保存前请选择编辑器可执行文件。"
        );
        assert_eq!(
            settings_status_display("appearance.font_size: font size must be between 6 and 72"),
            "字体大小：必须在 6 到 72 之间。"
        );
        assert_eq!(
            settings_status_display("appearance.color_scheme: unknown color scheme id"),
            "配色方案：未知的配色方案 ID。"
        );
        assert_eq!(
            settings_status_display(
                "appearance.font_family: font file `C:\\fonts\\bad.txt` must be a .ttf or .otf file"
            ),
            "字体：字体文件 `C:\\fonts\\bad.txt` 必须是 .ttf 或 .otf 文件。"
        );
        assert_eq!(
            settings_status_display(
                "appearance.backup_font: font file `C:\\missing.ttf` was not found"
            ),
            "备用字体：找不到字体文件 `C:\\missing.ttf`。"
        );
        // Unknown raw Host detail still passes through unchanged.
        assert_eq!(
            settings_status_display("font size: out of range"),
            "font size: out of range"
        );

        set_active_language(Language::EnUs);
        assert_eq!(
            settings_status_display("Choose the editor executable before saving."),
            "Choose the editor executable before saving."
        );
        assert_eq!(
            settings_status_display("appearance.font_size: font size must be between 6 and 72"),
            "appearance.font_size: font size must be between 6 and 72"
        );
        set_active_language(Language::ZhCn);
    }
}

//! Host-driven **Folder Editor** modal (N5 Phase 12): per-folder defaults for
//! Appearance (theme reference + fonts), Terminal (scrollback limits) and
//! Logging (enabled / format / directory).
//! Editing an existing folder also links to the Session Editor's
//! folder-defaults mode for the connection types with type-specific fields
//! (SSH / Telnet / Serial).
//!
//! The same surface hosts **New Folder** (`folder_editor_is_new`): an editable
//! folder-name input plus the same three default groups — no session-only
//! fields (host / port / authentication). `Save` sends `save_new_folder_editor`
//! (the Host validates the name, creates the folder with only the explicit
//! overrides and closes the editor); `Cancel` / Esc / × send
//! `close_folder_editor` and create nothing.
//!
//! ## Host ownership
//!
//! Everything shown here is a 1:1 mirror of the wire projection's
//! `folder_editor_*` fields (`folder_editor_visible`, name/path, status
//! templates, and three [`TriStateFieldData`](yshell_gpui_wire::TriStateFieldData)
//! slices). The Host projects those slices even while the modal is hidden, so
//! **every** consumer gates on `folder_editor_visible`:
//!
//! * rendering ([`ShellView::folder_editor_overlay`]),
//! * the root key handler (`ShellView::on_key_down` → `handle_folder_editor_key`),
//! * terminal platform text input / IME / paste ownership
//!   (`terminal_content_owns_keyboard`) and terminal wheel scrolling.
//!
//! The view never edits a row value locally and never closes the modal on its
//! own after Save: each control dispatches one `ui_call` from the Host's
//! `dialog_dispatch.rs` / `runtime_dispatch.rs` table and the next projection
//! is authoritative:
//!
//! * tri-state state: `apply_folder_editor_field_action([key, action])` with
//!   `action` = `"inherit"` / `"explicit"` / `"reset"` (Host maps anything else
//!   to Reset). For `choice` rows an Inherit → Explicit flip goes through
//!   `folder_editor_field_selected([key, selected])` instead: the inherited
//!   value of `appearance.color_scheme` is a *display name*, not the stable
//!   scheme id, so the generic `"explicit"` action would persist a display
//!   label and fail Host validation (`unknown-scheme`). This mirrors the
//!   Host-tested Session Editor tri-state semantics.
//! * text / number edits: `update_folder_editor_field([key, full_value])` on
//!   every edit (full value, never per-key deltas). Editing sets the field
//!   explicit on the Host.
//! * boolean logging row: `folder_editor_field_toggled([key])`; choice rows
//!   (scheme / font / log format): `folder_editor_field_selected([key, index])`
//!   with the Host-projected option index (a JSON integer).
//! * `reset_all_folder_editor`, `save_folder_editor`, `close_folder_editor`.
//! * session-type entries (edit mode only): `open_folder_defaults_editor([session_type])`
//!   with `"ssh"` / `"telnet"` / `"serial"` opens the Session Editor in
//!   folder-defaults mode on the Host's current folder for that type.
//! * new-folder mode: `update_new_folder_editor_name` on every name edit and
//!   `save_new_folder_editor` on Save (Reset All is hidden; Cancel creates
//!   nothing).
//!
//! ## Save / pending / errors
//!
//! `Save` marks a pending save, dispatches `save_folder_editor` and only
//! clears the pending state when the Host answers:
//!
//! * success: the projection reports `folder_editor_visible == false`; the
//!   next `sync` clears every local buffer.
//! * Host validation failure: `save_folder_editor` returns `Ok(projection)`
//!   with a fresh `folder_editor_status_*` error template while the modal
//!   stays visible; `sync` resolves the pending state from the changed
//!   projection status and the footer renders the Host status text.
//! * transport / persistence failure: the worker emits
//!   `HostEvent::Error("save_folder_editor: <detail>")` → `status.status_text`;
//!   `observe_status` captures it as an inline footer error. If neither
//!   arrives within [`FOLDER_SAVE_TIMEOUT`], the pending state fails closed
//!   with a generic inline message. Nothing is ever assumed saved.
//!
//! While the save is pending every control, Close / Esc / × / backdrop and
//! keyboard input are ignored (the modal stays open until the Host closes it).
//!
//! ## Keyboard / focus order
//!
//! Modal stack (rendering + root key priority): **auth dialogs > Folder Editor
//! > Session Editor > Find > Logging > SFTP sub-dialogs > close-tabs
//! confirmation > Settings > local prompts > About > popup > Quick Connect >
//! docks > terminal**. The Folder Editor is a Host modal like the Session
//! Editor; it paints above the Session Editor / Find / Logging / SFTP
//! sub-dialog overlays (directly below the auth dialogs) and claims every
//! keydown while visible, so nothing leaks to the terminal, Quick Connect or
//! the menus behind it.
//!
//! Like the Session Editor's own text fields, the Folder Editor text rows are
//! rendered in-window and receive typing / Ctrl+V through this key handler
//! (there is no inline IME preedit pipeline for local modal fields); the
//! terminal's IME / platform text-input ownership is gated off while the
//! modal is visible.
//!
//! Keyboard map (pure router: [`folder_key_intent`]):
//!
//! * Tab / Shift+Tab: next / previous focusable (all field rows, then Reset
//!   All, Close, Save; wrapping). In edit mode the SSH / Telnet / Serial
//!   session-defaults entries follow the field rows. In new-folder mode the name input is the
//!   first stop, Reset All is hidden, and the buttons read Cancel / Create.
//!   While a choice dropdown is open, Tab closes it and moves focus on.
//! * Up / Down: previous / next focus on field rows; a choice row
//!   (scheme, font, log format) opens its dropdown on Enter / Space, and the
//!   open list moves its highlight with Up / Down and commits with Enter.
//! * Space: on the logging toggle row flips logging through
//!   `folder_editor_field_toggled`; on an explicit text row types a space; on
//!   a focused button activates it; on a focused choice row opens its list.
//! * Enter: Save from any row / Save button; Close from the Close button;
//!   on a Session defaults entry opens that type's Session Editor defaults;
//!   deliberately ignored on the focused Reset All button (Enter never
//!   triggers the bulk reset; Reset All is click or Space-only, and is not a
//!   data wipe — it clears the folder draft overrides, Save still persists).
//! * Esc: close (`close_folder_editor`), ignored while a save is pending.
//! * Ctrl+V: paste into the focused explicit text row (newlines / control
//!   characters filtered, numbers keep digits only).
//! * printable text / Backspace: explicit text rows only. Dead keys and
//!   compose starts are swallowed (`quick_connect_prefer_text`), never typed
//!   literally.
//!
//! ## Module map
//!
//! * view model + pure action/focus/key/status rules: this file's top half;
//! * local buffers, pending save and `sync`: [`FolderEditorState`];
//! * `ShellView` overlay/key handlers + visual helpers: bottom half;
//! * projection → `ShellState`: `terminal_frame::state_from_projection`;
//! * menu entry: `menu::build_sessions_context_menu` (`Edit Folder Defaults…`).
//!
//! The visual idioms (28 px buttons, focus ring, accent-soft selected
//! dropdown rows, surface/input tokens, palette swatches) mirror the Settings
//! field controls and the existing v2 `session_editor.rs` without editing or
//! duplicating those modules.

use std::time::{Duration, Instant};

use std::rc::Rc;

use gpui::{
    anchored, deferred, div, prelude::*, px, AnyElement, ClipboardItem, Context, Div, FontWeight,
    KeyDownEvent, MouseButton, Rgba, Role, ScrollEvent, ScrollHandle, SharedString, Stateful,
    Window,
};
use yshell_gpui_wire::{ShellProjection, TriStateFieldData};

use super::accessibility;
use super::context_menu_anchor::context_menu_origin;
use super::i18n;
use super::icons;
use super::shell::ShellView;
use super::state::{HostArg, ShellAction};
use super::text_edit::{self, Caret, Motion};
use super::theme::Theme;
use crate::terminal_input::quick_connect_prefer_text;

/// Stable field keys projected by the Host (see `runtime/theme.rs`).
pub const KEY_COLOR_SCHEME: &str = "appearance.color_scheme";
pub const KEY_FONT_FAMILY: &str = "appearance.font_family";
pub const KEY_FONT_SIZE: &str = "appearance.font_size";
pub const KEY_BACKUP_FONT: &str = "appearance.backup_font";
pub const KEY_SCROLLBACK_LINES: &str = "terminal.scrollback_lines";
pub const KEY_SCROLLBACK_MAX_CELLS: &str = "terminal.scrollback_max_cells";
pub const KEY_LOGGING_ENABLED: &str = "logging.enabled";
pub const KEY_LOGGING_FORMAT: &str = "logging.format";
pub const KEY_LOGGING_DIRECTORY: &str = "logging.directory";

/// How long a pending `save_folder_editor` waits for the Host projection to
/// close the modal (or for a fresh status / worker error) before failing
/// closed with an inline message. Same budget as the Session Editor.
pub const FOLDER_SAVE_TIMEOUT: Duration = Duration::from_secs(6);

/// Generic inline failure text when the Host rejected the save but no detail
/// reached the view.
pub const FOLDER_SAVE_TIMEOUT_MESSAGE: &str =
    "Save did not complete. Check the fields and try again.";

/// Prefix of the worker's `HostEvent::Error` text for a rejected
/// `save_folder_editor` call: `format!("{method}: {error}")`.
const FOLDER_SAVE_ERROR_PREFIX: &str = "save_folder_editor";
const FOLDER_CREATE_ERROR_PREFIX: &str = "save_new_folder_editor";
const FOLDER_SAVE_ERROR_EN: &str = "Could not save the folder defaults";
const FOLDER_CREATE_ERROR_EN: &str = "Could not create the folder";

/// Choice dropdown picker geometry (logical pixels), matching the Settings
/// field dropdown (32 px option rows, 8 px padding).
const FOLDER_THEME_PICKER_WIDTH: f32 = 320.0;
const FOLDER_THEME_PICKER_ROW_HEIGHT: f32 = 32.0;
const FOLDER_THEME_PICKER_MAX_ROWS: usize = 8;
const FOLDER_THEME_PICKER_SEARCH_HEIGHT: f32 = 36.0;
const FOLDER_THEME_PICKER_PADDING: f32 = 8.0;

/// Localized Chinese for Folder Editor strings the shared `i18n` catalog does
/// not cover. Catalog-backed strings fall through to `i18n::t` (and unknown
/// strings fall back to English).
fn folder_tr(en: &'static str) -> &'static str {
    if crate::view::i18n::is_english() {
        return en;
    }
    match en {
        "Edit Folder Defaults" => "编辑文件夹",
        "Close Folder Defaults" => "关闭文件夹默认值",
        "Saving…" => "正在保存…",
        "Save did not complete. Check the fields and try again." => {
            "保存未完成。请检查字段后重试。"
        }
        "Could not save the folder defaults: {0}" => "无法保存文件夹默认值：{0}",
        "Editing `{0}`." => "正在编辑 `{0}`。",
        "Saved defaults for `{0}`." => "已保存 `{0}` 的默认值。",
        "Overrides cleared." => "已清除覆盖项。",
        "Value" => "值",
        "No options." => "无选项。",
        "No settings." => "没有设置项。",
        // New-folder mode (the Folder Editor creates the folder on Save).
        "Folder name" => "文件夹名称",
        "Folder name must not be empty." => "请输入文件夹名称。",
        "This name is reserved. Choose another." => "该名称不可用，请换一个。",
        "A folder name cannot contain / \\ : * ? \" < > |." => {
            "文件夹名称不能包含 / \\ : * ? \" < > |。"
        }
        "A folder name cannot contain control characters." => "文件夹名称不能包含控制字符。",
        "A folder with this name already exists here." => "此位置已有同名文件夹。",
        "Could not create the folder: {0}" => "无法创建文件夹：{0}",
        "Created folder `{0}`." => "已创建文件夹 `{0}`。",
        "New Folder — {0}" => "新建文件夹 — {0}",
        "Inherit from parent" => "从父级继承",
        "Search fonts" => "搜索字体",
        "No matches." => "没有匹配项。",
        "Unknown color scheme." => "未知配色方案。",
        "Session logging value is invalid." => "会话日志值无效。",
        "Logging format is invalid." => "日志格式无效。",
        // Session defaults (folder -> Session Editor folder-defaults mode).
        "Session defaults" => "会话默认值",
        "Defaults inherited by sessions in this folder." => "文件夹下的会话默认继承这些值。",
        "Local sessions use the shared defaults." => "本地会话使用上面的共享默认值。",
        _ => i18n::t(en),
    }
}

/// `folder_tr` for `{0}` / `{1}` template sentences.
fn folder_fmt(en: &'static str, args: &[&str]) -> String {
    let mut text = folder_tr(en).to_owned();
    for (index, value) in args.iter().enumerate() {
        text = text.replace(&format!("{{{index}}}"), value);
    }
    text
}

// ---------------------------------------------------------------------------
// View model (pure mirror of the wire projection)
// ---------------------------------------------------------------------------

/// One tri-state override row shared by the three Folder Editor groups
/// (`TriStateFieldData` on the wire).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FolderTriStateField {
    pub key: String,
    pub label: String,
    /// Host hint mirrored from the projection; the editor no longer renders
    /// per-row explanations.
    #[cfg_attr(not(test), allow(dead_code))]
    pub hint: String,
    /// `text` | `number` | `hex` | `toggle` | `choice`.
    pub kind: String,
    /// `inherit` | `explicit`.
    pub state: String,
    /// Draft / resolved value as Host text.
    pub value: String,
    /// `builtin` | `global` | `folder` | `scheme` | `local-folder` | `local-session`.
    #[cfg_attr(not(test), allow(dead_code))]
    pub source_kind: String,
    #[cfg_attr(not(test), allow(dead_code))]
    pub source_param: String,
    /// Choice labels (`kind == "choice"`); empty otherwise.
    pub options: Vec<String>,
    /// Selected choice index; `-1` when unused.
    pub selected: i32,
    /// Palette role swatches (`[r, g, b]`) for the color-scheme row.
    pub swatches: Vec<[u8; 3]>,
}

impl FolderTriStateField {
    pub fn is_explicit(&self) -> bool {
        self.state == "explicit"
    }

    pub fn is_choice(&self) -> bool {
        self.kind == "choice"
    }

    pub fn is_toggle(&self) -> bool {
        self.kind == "toggle"
    }

    /// Only explicit `text` / `number` rows accept keyboard input. Choice,
    /// toggle and `hex` rows are driven by the controls instead (the Slint
    /// Folder Editor never allows free text on hex rows either).
    pub fn accepts_text(&self) -> bool {
        matches!(self.kind.as_str(), "text" | "number")
    }

    pub fn selected_option_label(&self) -> Option<&str> {
        usize::try_from(self.selected)
            .ok()
            .and_then(|index| self.options.get(index))
            .map(String::as_str)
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

    /// `Inherit` / `Explicit` label (localized by the renderer).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn state_label(&self) -> &'static str {
        if self.is_explicit() {
            "Explicit"
        } else {
            "Inherit"
        }
    }
}

fn folder_field_from_wire(row: &TriStateFieldData) -> FolderTriStateField {
    FolderTriStateField {
        key: row.key.clone(),
        label: row.label.clone(),
        hint: row.hint.clone(),
        kind: row.kind.clone(),
        state: row.state.clone(),
        value: row.value.clone(),
        source_kind: row.source_kind.clone(),
        source_param: row.source_param.clone(),
        options: row.options.clone(),
        selected: row.selected,
        swatches: row.swatches.clone(),
    }
}

/// Projection mirror of the Host Folder Editor (`folder_editor_*`).
///
/// The three row slices are copied verbatim in Host order; missing fields and
/// slices decode as empty / defaults. Visibility is Host-owned: callers gate
/// on `visible`, because the Host projects rows even while it is false.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FolderEditorView {
    pub visible: bool,
    /// New-folder mode: `name_text` is the editable name draft and `path_text`
    /// is the parent folder path. Save creates the folder (Host
    /// `save_new_folder_editor`) instead of saving defaults for an existing
    /// folder.
    pub is_new: bool,
    pub name_text: String,
    pub path_text: String,
    pub status_text: String,
    pub status_kind_text: String,
    pub status_param_1_text: String,
    pub status_param_2_text: String,
    pub appearance_fields: Vec<FolderTriStateField>,
    pub terminal_fields: Vec<FolderTriStateField>,
    pub logging_fields: Vec<FolderTriStateField>,
    /// Host page-level Inherit switches (one per section). `true` = the whole
    /// section follows the parent chain; `false` = every field is an explicit
    /// folder override.
    pub inherit_appearance: bool,
    pub inherit_terminal: bool,
    pub inherit_logging: bool,
}

impl FolderEditorView {
    /// Dialog title for the current mode.
    pub fn title(&self) -> &'static str {
        if self.is_new {
            "New Folder"
        } else {
            "Edit Folder Defaults"
        }
    }

    pub fn from_projection(projection: &ShellProjection) -> Self {
        Self {
            visible: projection.folder_editor_visible,
            is_new: projection.folder_editor_is_new,
            name_text: projection.folder_editor_name_text.clone(),
            path_text: projection.folder_editor_path_text.clone(),
            status_text: projection.folder_editor_status_text.clone(),
            status_kind_text: projection.folder_editor_status_kind_text.clone(),
            status_param_1_text: projection.folder_editor_status_param_1_text.clone(),
            status_param_2_text: projection.folder_editor_status_param_2_text.clone(),
            appearance_fields: projection
                .folder_editor_appearance_fields
                .iter()
                .map(folder_field_from_wire)
                .collect(),
            terminal_fields: projection
                .folder_editor_terminal_fields
                .iter()
                .map(folder_field_from_wire)
                .collect(),
            logging_fields: projection
                .folder_editor_logging_fields
                .iter()
                .map(folder_field_from_wire)
                .collect(),
            inherit_appearance: projection.folder_editor_inherit_appearance,
            inherit_terminal: projection.folder_editor_inherit_terminal,
            inherit_logging: projection.folder_editor_inherit_logging,
        }
    }

    /// Page-level Inherit switch state for one section (`appearance` /
    /// `terminal` / `logging`).
    pub fn inherit(&self, section: &str) -> bool {
        match section {
            "appearance" => self.inherit_appearance,
            "terminal" => self.inherit_terminal,
            "logging" => self.inherit_logging,
            _ => true,
        }
    }

    /// All rows in Host group order: Appearance, Terminal, Logging.
    pub fn all_fields(&self) -> impl Iterator<Item = &FolderTriStateField> {
        self.appearance_fields
            .iter()
            .chain(self.terminal_fields.iter())
            .chain(self.logging_fields.iter())
    }

    pub fn field(&self, key: &str) -> Option<&FolderTriStateField> {
        self.all_fields().find(|field| field.key == key)
    }
}

// ---------------------------------------------------------------------------
// Localized labels / hints / sources / status
// ---------------------------------------------------------------------------

fn folder_label_for_key(key: &str) -> Option<&'static str> {
    match key {
        KEY_COLOR_SCHEME => Some("Color scheme"),
        "appearance.foreground" => Some("Foreground"),
        "appearance.background" => Some("Background"),
        "appearance.cursor" => Some("Cursor"),
        "appearance.selection" => Some("Selection"),
        KEY_FONT_FAMILY => Some("Font family"),
        KEY_FONT_SIZE => Some("Font size"),
        KEY_BACKUP_FONT => Some("Fallback font"),
        KEY_SCROLLBACK_LINES => Some("Scrollback lines"),
        KEY_SCROLLBACK_MAX_CELLS => Some("Scrollback memory cap"),
        KEY_LOGGING_ENABLED => Some("Session logging"),
        KEY_LOGGING_FORMAT => Some("Format"),
        KEY_LOGGING_DIRECTORY => Some("Directory"),
        _ => None,
    }
}

/// Localized row label by stable key, falling back to the Host label / key.
pub fn folder_field_label(field: &FolderTriStateField) -> String {
    if let Some(en) = folder_label_for_key(&field.key) {
        return folder_tr(en).to_owned();
    }
    let label = field.label.trim();
    if label.is_empty() {
        field.key.clone()
    } else {
        label.to_owned()
    }
}

/// Localized field name for status templates; unknown keys stay verbatim.
pub fn folder_field_name(key: &str) -> String {
    match folder_label_for_key(key) {
        Some(en) => folder_tr(en).to_owned(),
        None => key.to_owned(),
    }
}

/// Resolved value shown for an inherited row (and for non-editable explicit
/// rows). Toggle values are localized; an empty value renders as an em dash.
pub fn folder_value_display(field: &FolderTriStateField) -> String {
    if field.is_toggle() {
        return match field.value.trim() {
            "on" => folder_tr("Enabled").to_owned(),
            "off" => folder_tr("Disabled").to_owned(),
            "" => "—".to_owned(),
            other => other.to_owned(),
        };
    }
    let value = if field.is_choice() && field.is_explicit() {
        field.display_value()
    } else {
        field.value.clone()
    };
    let value = if field.key == KEY_LOGGING_FORMAT {
        folder_option_label(&field.key, &value)
    } else {
        value
    };
    if value.trim().is_empty() {
        "—".to_owned()
    } else {
        value
    }
}

/// User-facing label of one Host-projected choice option. Logging formats use
/// the same friendly labels as the row value; other choices keep the Host
/// label verbatim.
fn folder_option_label(key: &str, label: &str) -> String {
    if key == KEY_LOGGING_FORMAT {
        match label.trim() {
            "raw" => return i18n::t("raw").to_owned(),
            "sanitized" => return i18n::t("sanitized").to_owned(),
            _ => {}
        }
    }
    label.to_owned()
}

/// Host status kinds that represent field validation errors (rendered in the
/// critical colour). Everything else is neutral informational status.
pub fn folder_status_is_error(kind: &str) -> bool {
    matches!(
        kind,
        "folder-defaults-unknown-scheme"
            | "folder-defaults-not-number"
            | "folder-defaults-out-of-range"
            | "folder-defaults-invalid-field"
            | "folder-defaults-logging-toggle-invalid"
            | "folder-defaults-logging-format-invalid"
            | "folder-defaults-new-name-required"
            | "folder-defaults-new-name-invalid"
    )
}

/// Render the Host inline status from its stable template kind + parameters,
/// mirroring Slint `TextFormats.status-message` for the folder-defaults kinds.
/// Unknown kinds fall back to `folder_editor_status_text` verbatim (English
/// Host fallback or a worker message); empty kind + empty text yields "".
pub fn folder_status_display(view: &FolderEditorView) -> String {
    let kind = view.status_kind_text.trim();
    let p1 = view.status_param_1_text.as_str();
    let p2 = view.status_param_2_text.as_str();
    match kind {
        "folder-defaults-editing" | "folder-defaults-opened" => folder_fmt("Editing `{0}`.", &[p1]),
        "folder-defaults-reset" => folder_tr("Overrides cleared.").to_owned(),
        "folder-defaults-unknown-scheme" => folder_tr("Unknown color scheme.").to_owned(),
        "folder-defaults-not-number" => {
            folder_fmt("{0} must be a whole number.", &[&folder_field_name(p1)])
        }
        "folder-defaults-out-of-range" => {
            folder_fmt("{0} must be between {1}.", &[&folder_field_name(p1), p2])
        }
        "folder-defaults-invalid-field" => {
            if p2.starts_with("font file `") {
                let combined = format!("{p1}: {p2}");
                let localized = crate::view::language::localize_theme_field_error(&combined);
                if localized != combined {
                    localized
                } else {
                    folder_fmt("{0}: {1}", &[&folder_field_name(p1), p2])
                }
            } else {
                // Raw Host detail for the generic numeric-field rejections is
                // kept verbatim for compatibility with the existing tests.
                folder_fmt("{0}: {1}", &[&folder_field_name(p1), p2])
            }
        }
        "folder-defaults-logging-toggle-invalid" => {
            folder_tr("Session logging value is invalid.").to_owned()
        }
        "folder-defaults-logging-format-invalid" => {
            folder_tr("Logging format is invalid.").to_owned()
        }
        "folder-defaults-saved-detail" | "folder-defaults-saved" => {
            folder_fmt("Saved defaults for `{0}`.", &[p1])
        }
        "folder-defaults-created" => folder_fmt("Created folder `{0}`.", &[p1]),
        "folder-defaults-new-name-required" => {
            folder_tr("Folder name must not be empty.").to_owned()
        }
        "folder-defaults-new-name-invalid" => match p1 {
            "reserved" => folder_tr("This name is reserved. Choose another.").to_owned(),
            "forbidden" => {
                folder_tr("A folder name cannot contain / \\ : * ? \" < > |.").to_owned()
            }
            "control" => folder_tr("A folder name cannot contain control characters.").to_owned(),
            "collision" => folder_tr("A folder with this name already exists here.").to_owned(),
            _ => view.status_text.clone(),
        },
        _ => view.status_text.clone(),
    }
}

/// Localized dialog title / aria label (Host folder name kept verbatim).
pub fn folder_dialog_label(view: &FolderEditorView) -> String {
    if view.is_new {
        let path = view.path_text.trim();
        return if path.is_empty() {
            folder_tr("New Folder").to_owned()
        } else {
            folder_fmt("New Folder — {0}", &[path])
        };
    }
    let name = view.name_text.trim();
    if name.is_empty() {
        folder_tr("Folder Defaults").to_owned()
    } else {
        folder_fmt("Folder Defaults — {0}", &[name])
    }
}

// ---------------------------------------------------------------------------
// Host actions (exact method names + JSON argument types)
// ---------------------------------------------------------------------------

/// Page section (`appearance` / `terminal` / `logging`) a field key belongs to.
fn folder_editor_section_of(key: &str) -> &'static str {
    match key {
        KEY_COLOR_SCHEME | KEY_FONT_FAMILY | KEY_FONT_SIZE | KEY_BACKUP_FONT => "appearance",
        KEY_SCROLLBACK_LINES | KEY_SCROLLBACK_MAX_CELLS => "terminal",
        KEY_LOGGING_ENABLED | KEY_LOGGING_FORMAT | KEY_LOGGING_DIRECTORY => "logging",
        _ => "",
    }
}

fn folder_ui_call(method: &'static str, args: Vec<HostArg>) -> ShellAction {
    ShellAction::HostUiCall { method, args }
}

fn folder_action(method: &'static str) -> ShellAction {
    folder_ui_call(method, Vec::new())
}

/// Host `set_folder_editor_inherit([section, inherit])` for one whole-section
/// Inherit switch (`appearance` / `terminal` / `logging`).
fn folder_inherit_action(section: &'static str, inherit: bool) -> ShellAction {
    folder_ui_call(
        "set_folder_editor_inherit",
        vec![HostArg::Str(section.to_owned()), HostArg::Bool(inherit)],
    )
}

fn folder_str_action(method: &'static str, key: &str) -> ShellAction {
    folder_ui_call(method, vec![HostArg::Str(key.to_owned())])
}

/// `apply_folder_editor_field_action([key, action])`; `action` is one of
/// `"inherit"`, `"explicit"`, `"reset"` (Host maps unknown strings to Reset).
fn folder_field_action(key: &str, action: &str) -> ShellAction {
    folder_ui_call(
        "apply_folder_editor_field_action",
        vec![
            HostArg::Str(key.to_owned()),
            HostArg::Str(action.to_owned()),
        ],
    )
}

/// `update_folder_editor_field([key, full_value])` — full value, never deltas.
fn folder_text_action(key: &str, value: &str) -> ShellAction {
    folder_ui_call(
        "update_folder_editor_field",
        vec![HostArg::Str(key.to_owned()), HostArg::Str(value.to_owned())],
    )
}

/// `folder_editor_field_toggled([key])` — Host flips logging on/off and marks
/// the row explicit.
fn folder_toggle_action(key: &str) -> ShellAction {
    folder_str_action("folder_editor_field_toggled", key)
}

/// `folder_editor_field_selected([key, index])` — a JSON integer index into
/// the row's Host-projected `options` (scheme id, font preset, log format).
fn folder_select_action(key: &str, index: i32) -> ShellAction {
    folder_ui_call(
        "folder_editor_field_selected",
        vec![HostArg::Str(key.to_owned()), HostArg::Int(i64::from(index))],
    )
}

/// `reset_all_folder_editor` — clears every override in the Host draft; the
/// reset only becomes persistent when Save is pressed afterwards.
pub fn folder_reset_all_action() -> ShellAction {
    folder_action("reset_all_folder_editor")
}

/// `save_folder_editor` — validates + persists the folder defaults. The Host
/// closes the modal (`visible = false`) only on success.
pub fn folder_save_action() -> ShellAction {
    folder_action("save_folder_editor")
}

/// `close_folder_editor` — cancel / Esc / × / backdrop.
pub fn folder_close_action() -> ShellAction {
    folder_action("close_folder_editor")
}

/// `save_new_folder_editor` — validates the name + overrides, creates the
/// folder (with its `.folder.toml` overrides) and closes the editor. The Host
/// keeps the modal open on failure.
pub fn folder_new_save_action() -> ShellAction {
    folder_action("save_new_folder_editor")
}

/// The Save call for the current mode: `save_new_folder_editor` while creating
/// a folder, `save_folder_editor` while editing an existing folder's defaults.
pub fn folder_submit_action(view: &FolderEditorView) -> ShellAction {
    if view.is_new {
        folder_new_save_action()
    } else {
        folder_save_action()
    }
}

/// One entry in the Folder Editor's "Session defaults" group: opens the
/// Session Editor in folder-defaults mode for one connection type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FolderSessionDefaultsEntry {
    /// `open_folder_defaults_editor` session-type argument (`ssh` / `telnet` /
    /// `serial`).
    pub session_type: &'static str,
    /// Button label (English key; localized through [`folder_tr`] at render).
    pub label: &'static str,
    /// Stable GPUI element id.
    pub id: &'static str,
}

/// SSH / Telnet / Serial: the connection types with type-specific fields
/// (connection page, SSH authentication / login script / proxy / tunnels,
/// serial port settings). Local only has the shared Appearance / Terminal /
/// Logging defaults, so it has no entry.
pub const FOLDER_SESSION_DEFAULTS_ENTRIES: [FolderSessionDefaultsEntry; 3] = [
    FolderSessionDefaultsEntry {
        session_type: "ssh",
        label: "SSH",
        id: "folder-editor-defaults-ssh",
    },
    FolderSessionDefaultsEntry {
        session_type: "telnet",
        label: "Telnet",
        id: "folder-editor-defaults-telnet",
    },
    FolderSessionDefaultsEntry {
        session_type: "serial",
        label: "Serial",
        id: "folder-editor-defaults-serial",
    },
];

/// Entries offered in the "Session defaults" group: existing-folder edit
/// mode only. New-folder mode creates the folder from scratch and shows none.
pub fn folder_session_defaults_entries(
    view: &FolderEditorView,
) -> &'static [FolderSessionDefaultsEntry] {
    if view.is_new {
        &[]
    } else {
        &FOLDER_SESSION_DEFAULTS_ENTRIES
    }
}

/// `open_folder_defaults_editor([session_type])` — opens the Session Editor
/// in folder-defaults mode on the Host's current folder for that type.
pub fn folder_session_defaults_action(entry: &FolderSessionDefaultsEntry) -> ShellAction {
    folder_str_action("open_folder_defaults_editor", entry.session_type)
}

/// `update_new_folder_editor_name([full_name])` — full name draft value (never
/// deltas); ignored by the Host in edit mode.
fn folder_name_action(name: &str) -> ShellAction {
    folder_ui_call(
        "update_new_folder_editor_name",
        vec![HostArg::Str(name.to_owned())],
    )
}

/// A tri-state target of one row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderFieldState {
    Inherit,
    Explicit,
    Reset,
}

/// The index passed to `folder_editor_field_selected` when flipping a choice
/// row to Explicit: the Host-projected selection when valid, else the first
/// option. `None` when the Host offered no options at all.
fn choice_selected_index(field: &FolderTriStateField) -> Option<i32> {
    let len = i32::try_from(field.options.len()).ok()?;
    if len <= 0 {
        return None;
    }
    if field.selected >= 0 && field.selected < len {
        Some(field.selected)
    } else {
        Some(0)
    }
}

/// Map one tri-state target to the exact Host call, or `None` when it would
/// be a no-op (already in that state / Reset on an inherited row / no choices).
pub fn folder_field_state_action(
    field: &FolderTriStateField,
    target: FolderFieldState,
) -> Option<ShellAction> {
    match target {
        FolderFieldState::Inherit => field
            .is_explicit()
            .then(|| folder_field_action(&field.key, "inherit")),
        FolderFieldState::Reset => field
            .is_explicit()
            .then(|| folder_field_action(&field.key, "reset")),
        FolderFieldState::Explicit => {
            if field.is_explicit() {
                return None;
            }
            if field.is_choice() {
                // Never send an inherited display label as a choice value:
                // select the Host-projected option by index instead.
                choice_selected_index(field).map(|index| folder_select_action(&field.key, index))
            } else {
                Some(folder_field_action(&field.key, "explicit"))
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Focus + pure keyboard router
// ---------------------------------------------------------------------------

/// One keyboard-focusable target of the Folder Editor.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum FolderFocus {
    #[default]
    None,
    /// The new-folder name input (new-folder mode only; first Tab stop).
    Name,
    /// A tri-state row, keyed by `field.key`.
    Row(String),
    /// One "Session defaults" entry (SSH / Telnet / Serial), keyed by the
    /// Host session type. Edit mode only.
    SessionDefaults(String),
    ResetAll,
    Close,
    Save,
}

/// Tab order: in new-folder mode the name input first, then every field row in
/// Host group order, then Close and Save (Reset All is hidden while creating);
/// in edit mode every field row, then the Session defaults entries (SSH /
/// Telnet / Serial), then Reset All, Close and Save.
pub fn folder_focusables(view: &FolderEditorView) -> Vec<FolderFocus> {
    let mut focusables: Vec<FolderFocus> = Vec::new();
    if view.is_new {
        focusables.push(FolderFocus::Name);
    }
    focusables.extend(
        view.all_fields()
            .map(|field| FolderFocus::Row(field.key.clone())),
    );
    focusables.extend(
        folder_session_defaults_entries(view)
            .iter()
            .map(|entry| FolderFocus::SessionDefaults(entry.session_type.to_owned())),
    );
    if !view.is_new {
        focusables.push(FolderFocus::ResetAll);
    }
    focusables.push(FolderFocus::Close);
    focusables.push(FolderFocus::Save);
    focusables
}

/// Next / previous focusable (wrapping). `None` starts at the first row (or
/// Reset All when the Host reported no rows); backward from `None` lands on
/// Save.
pub fn folder_next_focus(
    view: &FolderEditorView,
    current: &FolderFocus,
    forward: bool,
) -> Option<FolderFocus> {
    let focusables = folder_focusables(view);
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

fn folder_initial_focus(view: &FolderEditorView) -> FolderFocus {
    folder_next_focus(view, &FolderFocus::None, true).unwrap_or(FolderFocus::None)
}

/// Whether the focused row is an editable text / number input (its section is
/// Custom, not Inheriting).
pub fn folder_focus_is_text(view: &FolderEditorView, focus: &FolderFocus) -> bool {
    match focus {
        FolderFocus::Name => view.is_new,
        FolderFocus::Row(key) => view.field(key).is_some_and(|field| {
            field.accepts_text() && !view.inherit(folder_editor_section_of(key))
        }),
        _ => false,
    }
}

/// One keyboard / modifier snapshot for the pure key-intent router.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FolderKeyMods {
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    pub platform: bool,
}

/// Pure intent produced by [`folder_key_intent`]. Every key is consumed by the
/// caller while the modal is visible, including `Ignore`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderKeyIntent {
    Ignore,
    CloseRequest,
    Save,
    ResetAll,
    FocusNext,
    FocusPrev,
    /// Space on a focused logging toggle row: flip logging through the Host.
    ToggleRow,
    Append(String),
    Backspace,
    /// Delete forward in the focused explicit text / number row.
    DeleteForward,
    /// Move the caret of the focused text / number row; `true` = keep the
    /// selection anchor (Shift held).
    MoveCaret(Motion, bool),
    /// Ctrl+A on the focused text / number row.
    SelectAll,
    /// Ctrl+C: copy the focused row's selection.
    CopySelection,
    /// Ctrl+X: cut the focused row's selection.
    CutSelection,
    Paste,
    /// Open choice dropdown: move the highlighted row.
    PickerMove(i32),
    /// Choice dropdown: commit the highlighted row.
    PickerConfirm,
    /// Choice dropdown: close without choosing.
    PickerClose,
    /// Font picker: append search text.
    PickerType(String),
    /// Font picker: remove the last search character.
    PickerBackspace,
    /// Focused choice row: open its dropdown picker.
    PickerOpen,
    /// Space / Enter on a focused Session defaults entry: open the Session
    /// Editor in folder-defaults mode for that session type.
    OpenSessionDefaults(String),
}

fn escape_key(lower: &str) -> bool {
    matches!(lower, "escape" | "esc")
}

fn is_space_key(key: &str, key_char: Option<&str>) -> bool {
    key == "space" || key == " " || key_char == Some(" ")
}

/// Extract typed text for a non-modifier key. Named navigation keys are never
/// typed as their key names.
fn printable_key_text(key: &str, key_char: Option<&str>) -> Option<String> {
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
    None
}

/// Pure keyboard router for the Folder Editor (unit-tested without a GPUI
/// window). The caller consumes every keydown while the modal is visible.
///
/// Priority: pending save (swallow everything) > dead-key / compose policy >
/// modifier chords (only Ctrl+V on an editable text row) > Escape > Tab >
/// Enter > focused control.
pub fn folder_key_intent(
    view: &FolderEditorView,
    state: &FolderEditorState,
    key: &str,
    key_char: Option<&str>,
    prefer_character: bool,
    mods: FolderKeyMods,
) -> FolderKeyIntent {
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
    let is_v = lower == "v" || key_char.is_some_and(|ch| ch.eq_ignore_ascii_case("v"));
    let is_a = lower == "a" || key_char.is_some_and(|ch| ch.eq_ignore_ascii_case("a"));
    let is_c = lower == "c" || key_char.is_some_and(|ch| ch.eq_ignore_ascii_case("c"));
    let is_x = lower == "x" || key_char.is_some_and(|ch| ch.eq_ignore_ascii_case("x"));

    // 1. While a save is in flight every key is swallowed (including Esc and
    //    Enter) so no close request can race the Host's save.
    if state.save_pending {
        return FolderKeyIntent::Ignore;
    }

    // 1b. An open choice dropdown picker owns the keyboard: Up/Down move the
    //     highlighted row, Enter commits, Esc / outside clicks close, Tab
    //     closes and moves focus on; font pickers also accept printable search
    //     text.
    if let Some(picker) = state.theme_picker.as_ref() {
        if is_escape {
            return FolderKeyIntent::PickerClose;
        }
        if is_tab {
            return if mods.shift {
                FolderKeyIntent::FocusPrev
            } else {
                FolderKeyIntent::FocusNext
            };
        }
        if is_enter {
            return FolderKeyIntent::PickerConfirm;
        }
        if is_up {
            return FolderKeyIntent::PickerMove(-1);
        }
        if is_down {
            return FolderKeyIntent::PickerMove(1);
        }
        if is_backspace && folder_picker_searchable(&picker.key) {
            return FolderKeyIntent::PickerBackspace;
        }
        if mods.control || mods.alt || mods.platform {
            return FolderKeyIntent::Ignore;
        }
        if folder_picker_searchable(&picker.key) {
            if let Some(text) = printable_key_text(key, key_char) {
                return FolderKeyIntent::PickerType(text);
            }
        }
        return FolderKeyIntent::Ignore;
    }

    // 2. Dead keys / compose starts follow the auth dialogs / Quick Connect.
    if prefer_character {
        return match quick_connect_prefer_text(true, mods.control, mods.alt, key_char) {
            Some(Some(text)) => FolderKeyIntent::Append(text.to_owned()),
            _ => FolderKeyIntent::Ignore,
        };
    }

    // 3. Modifier chords: on an editable text row Ctrl+V / Ctrl+A / Ctrl+C /
    //    Ctrl+X and Ctrl+←/→/Home/End edit the caret / selection; every other
    //    chord (including Ctrl+Q) is swallowed by the modal.
    if mods.control || mods.alt || mods.platform {
        if mods.control && !mods.alt && !mods.platform && folder_focus_is_text(view, &state.focus) {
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
                return FolderKeyIntent::MoveCaret(motion, mods.shift);
            }
            if is_v {
                return FolderKeyIntent::Paste;
            }
            if is_a {
                return FolderKeyIntent::SelectAll;
            }
            if is_c {
                return FolderKeyIntent::CopySelection;
            }
            if is_x {
                return FolderKeyIntent::CutSelection;
            }
        }
        return FolderKeyIntent::Ignore;
    }

    // 4. Global modal keys.
    if is_escape {
        return FolderKeyIntent::CloseRequest;
    }
    if is_tab {
        return if mods.shift {
            FolderKeyIntent::FocusPrev
        } else {
            FolderKeyIntent::FocusNext
        };
    }
    if is_enter {
        if let FolderFocus::Row(field_key) = &state.focus {
            if view.field(field_key).is_some_and(|field| {
                field.is_choice() && !view.inherit(folder_editor_section_of(field_key))
            }) {
                return FolderKeyIntent::PickerOpen;
            }
        }
        return match &state.focus {
            // Enter must never trigger the bulk reset; use Space or a click.
            FolderFocus::ResetAll => FolderKeyIntent::Ignore,
            FolderFocus::Close => FolderKeyIntent::CloseRequest,
            FolderFocus::SessionDefaults(session_type) => {
                if view.is_new {
                    FolderKeyIntent::Ignore
                } else {
                    FolderKeyIntent::OpenSessionDefaults(session_type.clone())
                }
            }
            FolderFocus::Save | FolderFocus::Name | FolderFocus::Row(_) | FolderFocus::None => {
                FolderKeyIntent::Save
            }
        };
    }

    // 5. Focused control.
    match &state.focus {
        FolderFocus::Name => {
            if !view.is_new {
                return FolderKeyIntent::Ignore;
            }
            if is_up {
                return FolderKeyIntent::FocusPrev;
            }
            if is_down {
                return FolderKeyIntent::FocusNext;
            }
            if is_backspace {
                return FolderKeyIntent::Backspace;
            }
            if is_delete {
                return FolderKeyIntent::DeleteForward;
            }
            if is_left {
                return FolderKeyIntent::MoveCaret(Motion::Left, mods.shift);
            }
            if is_right {
                return FolderKeyIntent::MoveCaret(Motion::Right, mods.shift);
            }
            if is_home {
                return FolderKeyIntent::MoveCaret(Motion::Home, mods.shift);
            }
            if is_end {
                return FolderKeyIntent::MoveCaret(Motion::End, mods.shift);
            }
            if let Some(text) = printable_key_text(key, key_char) {
                return FolderKeyIntent::Append(text);
            }
            FolderKeyIntent::Ignore
        }
        FolderFocus::Row(field_key) => {
            let Some(field) = view.field(field_key) else {
                return FolderKeyIntent::Ignore;
            };
            let editable = !view.inherit(folder_editor_section_of(field_key));
            if field.is_choice() {
                if !editable {
                    if is_up {
                        return FolderKeyIntent::FocusPrev;
                    }
                    if is_down {
                        return FolderKeyIntent::FocusNext;
                    }
                    return FolderKeyIntent::Ignore;
                }
                if is_space_key(key, key_char) {
                    return FolderKeyIntent::PickerOpen;
                }
                if is_up {
                    return FolderKeyIntent::FocusPrev;
                }
                if is_down {
                    return FolderKeyIntent::FocusNext;
                }
                return FolderKeyIntent::Ignore;
            }
            if field.is_toggle() {
                if editable && is_space_key(key, key_char) {
                    return FolderKeyIntent::ToggleRow;
                }
                if is_up {
                    return FolderKeyIntent::FocusPrev;
                }
                if is_down {
                    return FolderKeyIntent::FocusNext;
                }
                return FolderKeyIntent::Ignore;
            }
            if is_up {
                return FolderKeyIntent::FocusPrev;
            }
            if is_down {
                return FolderKeyIntent::FocusNext;
            }
            if folder_focus_is_text(view, &state.focus) {
                if is_backspace {
                    return FolderKeyIntent::Backspace;
                }
                if is_delete {
                    return FolderKeyIntent::DeleteForward;
                }
                if is_left {
                    return FolderKeyIntent::MoveCaret(Motion::Left, mods.shift);
                }
                if is_right {
                    return FolderKeyIntent::MoveCaret(Motion::Right, mods.shift);
                }
                if is_home {
                    return FolderKeyIntent::MoveCaret(Motion::Home, mods.shift);
                }
                if is_end {
                    return FolderKeyIntent::MoveCaret(Motion::End, mods.shift);
                }
                if let Some(text) = printable_key_text(key, key_char) {
                    return FolderKeyIntent::Append(text);
                }
            }
            FolderKeyIntent::Ignore
        }
        FolderFocus::ResetAll => {
            if is_space_key(key, key_char) {
                FolderKeyIntent::ResetAll
            } else {
                FolderKeyIntent::Ignore
            }
        }
        FolderFocus::SessionDefaults(session_type) => {
            if !view.is_new && is_space_key(key, key_char) {
                FolderKeyIntent::OpenSessionDefaults(session_type.clone())
            } else {
                FolderKeyIntent::Ignore
            }
        }
        FolderFocus::Close => {
            if is_space_key(key, key_char) {
                FolderKeyIntent::CloseRequest
            } else {
                FolderKeyIntent::Ignore
            }
        }
        FolderFocus::Save => {
            if is_space_key(key, key_char) {
                FolderKeyIntent::Save
            } else {
                FolderKeyIntent::Ignore
            }
        }
        FolderFocus::None => {
            if is_up {
                FolderKeyIntent::FocusPrev
            } else if is_down {
                FolderKeyIntent::FocusNext
            } else {
                FolderKeyIntent::Ignore
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Local input state (text draft, focus, save pending / failure)
// ---------------------------------------------------------------------------

/// Local draft of the focused explicit text / number input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderTextDraft {
    pub key: String,
    pub value: String,
}

/// Open Folder Editor dropdown picker for a choice row (color scheme, font
/// family, logging format). Local UI state only: the Host projection stays
/// authoritative for the current selection and option list.
#[derive(Debug, Clone)]
pub struct FolderThemePicker {
    pub key: String,
    pub query: String,
    pub highlight: usize,
    /// Host-projected selection when the picker last reconciled; a moved
    /// selection re-anchors the highlight on the new selected option.
    pub selected: i32,
    pub anchor_x: f32,
    pub anchor_y: f32,
    pub viewport_width: f32,
    pub viewport_height: f32,
    /// Keeps the keyboard-highlighted option scrolled into view inside the
    /// capped-height option list.
    pub scroll: ScrollHandle,
}

/// Only font-family pickers show a search box.
fn folder_picker_searchable(key: &str) -> bool {
    key == KEY_FONT_FAMILY
}

fn folder_picker_filtered_options(field: &FolderTriStateField, query: &str) -> Vec<usize> {
    let needle = query.trim().to_lowercase();
    field
        .options
        .iter()
        .enumerate()
        .filter(|(_, label)| needle.is_empty() || label.to_lowercase().contains(&needle))
        .map(|(index, _)| index)
        .collect()
}

fn folder_picker_initial_highlight(field: &FolderTriStateField, filtered: &[usize]) -> usize {
    filtered
        .iter()
        .position(|index| i32::try_from(*index).ok() == Some(field.selected))
        .unwrap_or(0)
}

/// Reconcile an open picker with a changed Host-projected option list. A
/// still-valid highlight position is kept; an out-of-range highlight is
/// re-anchored on the Host-selected option (or the first match). A stale font
/// search that no longer matches any option is cleared and re-anchored so the
/// open list stays usable. Returns `false` when there is nothing to show and
/// the picker should close.
fn folder_picker_reconcile(picker: &mut FolderThemePicker, field: &FolderTriStateField) -> bool {
    if field.options.is_empty() {
        return false;
    }
    let selected_changed = picker.selected != field.selected;
    picker.selected = field.selected;
    let mut filtered = folder_picker_filtered_options(field, &picker.query);
    if filtered.is_empty() {
        if picker.query.is_empty() {
            return false;
        }
        picker.query.clear();
        filtered = folder_picker_filtered_options(field, "");
        if filtered.is_empty() {
            return false;
        }
        picker.highlight = folder_picker_initial_highlight(field, &filtered);
    } else if selected_changed || picker.highlight >= filtered.len() {
        picker.highlight = folder_picker_initial_highlight(field, &filtered);
    }
    picker.scroll.scroll_to_item(picker.highlight);
    true
}

/// Local state for the Host-driven Folder Editor modal. Host rows are always
/// read from the projection; this only keeps the focused text draft (so a
/// late echo of an older prefix cannot roll back typing), the focus target
/// and the save pending / error bookkeeping.
#[derive(Debug, Clone, Default)]
pub struct FolderEditorState {
    pub focus: FolderFocus,
    /// Local new-folder name draft (new-folder mode). Host
    /// `folder_editor_name_text` echoes never overwrite it while the editor
    /// stays open on the same target.
    pub name_draft: String,
    /// Caret + selection of the name draft (char indices into `name_draft`).
    pub name_caret: Caret,
    pub text_draft: Option<FolderTextDraft>,
    /// Caret + selection of the focused text / number draft (char indices
    /// into `text_draft.value`).
    pub text_caret: Caret,
    /// Open choice row dropdown picker.
    pub theme_picker: Option<FolderThemePicker>,
    /// A `save_folder_editor` call is in flight: controls, Close and every
    /// key are ignored until the Host projection answers (or timeout).
    pub save_pending: bool,
    /// When the pending save was dispatched (timeout anchor).
    pub save_started: Option<Instant>,
    /// `state.status.status_text` observed when Save was dispatched; only a
    /// fresh status text can be a worker failure for this call.
    pub save_status_baseline: String,
    /// Signature of the projected `folder_editor_status_*` when Save was
    /// dispatched: a changed projection status resolves the pending state
    /// (e.g. Host validation error) and lets the footer show the Host text.
    pub projection_status_baseline: String,
    /// Inline failure text for the last save attempt (cleared on the next
    /// edit / control action, the next save attempt or when the modal closes).
    pub save_error: Option<String>,
    /// Host save call the pending state belongs to: `save_folder_editor` or
    /// `save_new_folder_editor` (empty before the first save).
    save_prefix: &'static str,
    /// Whether the previous `sync` saw the modal open.
    rendered_open: bool,
    /// `(is_new, name_text, path_text)` the focus / draft were initialized
    /// for. In new-folder mode `name_text` is excluded so the Host's name
    /// echoes never re-target (and re-initialize) the open editor.
    rendered_target: Option<(bool, String, String)>,
}

fn folder_view_status_signature(view: &FolderEditorView) -> String {
    format!(
        "{}\u{1f}{}\u{1f}{}\u{1f}{}",
        view.status_kind_text, view.status_param_1_text, view.status_param_2_text, view.status_text
    )
}

fn filter_single_line_input(text: &str) -> String {
    text.chars().filter(|ch| !ch.is_control()).collect()
}

/// Maximum characters accepted in the new-folder name input (same budget as
/// the old folder-name prompt).
const FOLDER_NAME_MAX_CHARS: usize = 120;

/// Filter text for a tri-state input: `number` keeps ASCII digits only;
/// text keeps single-line printable characters (spaces and non-ASCII kept).
fn filter_folder_input(kind: &str, text: &str) -> String {
    match kind {
        "number" => text.chars().filter(|ch| ch.is_ascii_digit()).collect(),
        _ => filter_single_line_input(text),
    }
}

const FOLDER_NUMBER_MAX_CHARS: usize = 9;

/// Extract the worker failure detail from `<prefix>: <error>` (only a fresh
/// status text with that exact prefix is a failure for the save call).
fn save_error_from_status_for(status_text: &str, prefix: &str) -> Option<String> {
    let rest = status_text.trim().strip_prefix(prefix)?;
    let detail = rest.strip_prefix(':')?.trim();
    if detail.is_empty() {
        Some(FOLDER_SAVE_TIMEOUT_MESSAGE.to_owned())
    } else {
        let label = if prefix == FOLDER_CREATE_ERROR_PREFIX {
            FOLDER_CREATE_ERROR_EN
        } else {
            FOLDER_SAVE_ERROR_EN
        };
        Some(format!("{label}: {detail}"))
    }
}

/// Localized inline save-failure text for the footer. The stored
/// `save_error` keeps its English form (unit-tested); the Host failure detail
/// after the colon stays verbatim.
fn folder_save_error_display(error: &str) -> String {
    if let Some(detail) = error.strip_prefix("Could not create the folder: ") {
        folder_fmt("Could not create the folder: {0}", &[detail])
    } else if let Some(detail) = error.strip_prefix("Could not save the folder defaults: ") {
        folder_fmt("Could not save the folder defaults: {0}", &[detail])
    } else if error == FOLDER_SAVE_TIMEOUT_MESSAGE {
        folder_tr(FOLDER_SAVE_TIMEOUT_MESSAGE).to_owned()
    } else {
        error.to_owned()
    }
}

impl FolderEditorState {
    /// Synchronize local state with the Host projection.
    ///
    /// * `visible == false`: clear every local buffer / pending / error.
    /// * Opening or a changed folder target: initialize the focus to the first
    ///   row (or Reset All when there are no rows), clear drafts / pending.
    /// * Still open on the same folder: keep the local text draft while its
    ///   row stays an explicit text row; Host state (rows, value echoes,
    ///   status) is always read from the projection on render. A changed
    ///   projected status resolves a pending save (Host validation error or
    ///   other answer while still visible); success closes the modal above.
    pub fn sync(&mut self, view: &FolderEditorView) {
        if !view.visible {
            *self = Self::default();
            return;
        }
        let target = if view.is_new {
            // The Host echoes the name draft back as `name_text`; keep the
            // target independent of it so typing never re-initializes focus.
            (true, String::new(), view.path_text.clone())
        } else {
            (false, view.name_text.clone(), view.path_text.clone())
        };
        if !self.rendered_open || self.rendered_target.as_ref() != Some(&target) {
            self.focus = folder_initial_focus(view);
            self.name_draft = view.name_text.clone();
            self.name_caret = Caret::end_of(&self.name_draft);
            self.text_draft = None;
            self.text_caret = Caret::default();
            self.theme_picker = None;
            self.save_pending = false;
            self.save_started = None;
            self.save_status_baseline.clear();
            self.projection_status_baseline.clear();
            self.save_error = None;
            self.rendered_open = true;
            self.rendered_target = Some(target);
            return;
        }
        if self.save_pending
            && folder_view_status_signature(view) != self.projection_status_baseline
        {
            // The Host answered the pending save while keeping the modal open
            // (validation error): release the pending guard so the footer can
            // show the Host status and the user can fix the field.
            self.save_pending = false;
            self.save_started = None;
        }
        if let Some(draft) = &self.text_draft {
            let still_editable = view.field(&draft.key).is_some_and(|field| {
                field.accepts_text() && !view.inherit(folder_editor_section_of(&draft.key))
            });
            if !still_editable {
                self.text_draft = None;
                self.text_caret = Caret::default();
            }
        }
        if let Some(mut picker) = self.theme_picker.take() {
            let keep = !self.save_pending
                && view.field(&picker.key).is_some_and(|field| {
                    field.is_choice()
                        && !field.options.is_empty()
                        && !view.inherit(folder_editor_section_of(&picker.key))
                });
            if keep {
                if let Some(field) = view.field(&picker.key) {
                    if folder_picker_reconcile(&mut picker, field) {
                        self.theme_picker = Some(picker);
                    }
                }
            }
        }
        self.normalize_focus(view);
    }

    /// Keep the focus on a row that still exists; an empty focus (or a row
    /// hidden by a new projection) returns to the first focusable control.
    fn normalize_focus(&mut self, view: &FolderEditorView) {
        match &self.focus {
            FolderFocus::None => self.focus = folder_initial_focus(view),
            FolderFocus::Name if !view.is_new => {
                self.focus = folder_initial_focus(view);
            }
            FolderFocus::ResetAll if view.is_new => {
                self.focus = folder_initial_focus(view);
            }
            FolderFocus::SessionDefaults(session_type)
                if view.is_new
                    || !folder_session_defaults_entries(view)
                        .iter()
                        .any(|entry| entry.session_type == session_type) =>
            {
                self.focus = folder_initial_focus(view);
            }
            FolderFocus::Row(key) if view.field(key).is_none() => {
                self.focus = folder_initial_focus(view);
            }
            _ => {}
        }
    }

    /// Mark a `save_folder_editor` call as in flight.
    pub fn begin_save(&mut self, view: &FolderEditorView, status_text: &str, now: Instant) {
        self.save_pending = true;
        self.save_started = Some(now);
        self.save_prefix = if view.is_new {
            FOLDER_CREATE_ERROR_PREFIX
        } else {
            FOLDER_SAVE_ERROR_PREFIX
        };
        self.save_status_baseline = status_text.to_owned();
        self.projection_status_baseline = folder_view_status_signature(view);
        self.save_error = None;
    }

    /// Resolve a pending save from the current worker status text and the
    /// clock:
    ///
    /// * a fresh `save_folder_editor: <error>` status text fails it at once;
    /// * otherwise it is held until [`FOLDER_SAVE_TIMEOUT`], then fails closed
    ///   with the generic inline message;
    /// * success / Host validation errors arrive through the projection and
    ///   are handled by [`Self::sync`] (modal closed or status changed).
    pub fn observe_status(&mut self, status_text: &str, now: Instant) {
        if !self.save_pending {
            return;
        }
        let fresh_status = status_text.trim() != self.save_status_baseline.trim();
        let failure = if fresh_status {
            let prefix = if self.save_prefix.is_empty() {
                FOLDER_SAVE_ERROR_PREFIX
            } else {
                self.save_prefix
            };
            save_error_from_status_for(status_text, prefix)
        } else {
            None
        };
        let failure = failure.or_else(|| {
            let expired = self.save_started.is_none_or(|started| {
                now.saturating_duration_since(started) >= FOLDER_SAVE_TIMEOUT
            });
            expired.then(|| FOLDER_SAVE_TIMEOUT_MESSAGE.to_owned())
        });
        if let Some(message) = failure {
            self.save_pending = false;
            self.save_started = None;
            self.save_error = Some(message);
        }
    }

    /// Displayed value of a text / number row: the focused local draft when
    /// present, otherwise the Host-projected value.
    pub fn text_value<'a>(&'a self, view: &'a FolderEditorView, key: &str) -> &'a str {
        if let Some(draft) = &self.text_draft {
            if draft.key == key {
                return &draft.value;
            }
        }
        view.field(key)
            .map(|field| field.value.as_str())
            .unwrap_or("")
    }

    /// Caret used to paint row `key`: the live caret when the focused draft
    /// belongs to it, otherwise a collapsed caret at the end of the displayed
    /// value.
    #[must_use]
    pub fn text_caret_for(&self, view: &FolderEditorView, key: &str) -> Caret {
        if self
            .text_draft
            .as_ref()
            .is_some_and(|draft| draft.key == key)
        {
            let mut caret = self.text_caret;
            caret.clamp(self.text_value(view, key));
            caret
        } else {
            Caret::end_of(self.text_value(view, key))
        }
    }

    /// Displayed new-folder name draft (new-folder mode).
    #[must_use]
    pub fn name_value(&self) -> &str {
        self.name_draft.as_str()
    }

    /// Caret used to paint the new-folder name input.
    #[must_use]
    pub fn name_caret_for(&self) -> Caret {
        let mut caret = self.name_caret;
        caret.clamp(&self.name_draft);
        caret
    }

    /// Insert typed / pasted text into the new-folder name draft.
    fn append_name_text(&mut self, view: &FolderEditorView, text: &str) -> bool {
        if !view.is_new {
            return false;
        }
        let filtered = filter_single_line_input(text);
        if filtered.is_empty() {
            return false;
        }
        let mut caret = self.name_caret;
        caret.clamp(&self.name_draft);
        let len = self.name_draft.chars().count();
        let selected = caret
            .selected_range()
            .map_or(0, |(start, end)| end.saturating_sub(start));
        let room = FOLDER_NAME_MAX_CHARS.saturating_sub(len.saturating_sub(selected));
        let addition: String = filtered.chars().take(room).collect();
        if addition.is_empty() {
            return false;
        }
        if !text_edit::insert(&mut self.name_draft, &mut caret, &addition) {
            return false;
        }
        self.name_caret = caret;
        true
    }

    /// Create the local draft for the focused explicit text row if it is not
    /// already there; a new draft starts with the caret at the end of the Host
    /// value.
    fn ensure_text_draft(&mut self, field: &FolderTriStateField, key: &str) {
        if !self
            .text_draft
            .as_ref()
            .is_some_and(|draft| draft.key == key)
        {
            self.text_draft = Some(FolderTextDraft {
                key: key.to_owned(),
                value: field.value.clone(),
            });
            self.text_caret = Caret::end_of(&field.value);
        }
    }

    /// Insert typed / pasted / IME-committed text at the focused explicit text
    /// row's caret, replacing any selection. Returns `true` when the draft
    /// changed (the caller then dispatches the full value).
    pub fn append_to_focus(&mut self, view: &FolderEditorView, text: &str) -> bool {
        if matches!(self.focus, FolderFocus::Name) {
            return self.append_name_text(view, text);
        }
        let FolderFocus::Row(key) = self.focus.clone() else {
            return false;
        };
        let Some(field) = view.field(&key) else {
            return false;
        };
        if !field.accepts_text() || !field.is_explicit() {
            return false;
        }
        let kind = field.kind.clone();
        let filtered = filter_folder_input(&kind, text);
        if filtered.is_empty() {
            return false;
        }
        self.ensure_text_draft(field, &key);
        let draft = self
            .text_draft
            .as_mut()
            .expect("text draft initialized above");
        let mut caret = self.text_caret;
        caret.clamp(&draft.value);
        let len = draft.value.chars().count();
        let selected = caret
            .selected_range()
            .map_or(0, |(start, end)| end.saturating_sub(start));
        let addition: String = match kind.as_str() {
            "number" => {
                let room = FOLDER_NUMBER_MAX_CHARS.saturating_sub(len.saturating_sub(selected));
                filtered.chars().take(room).collect()
            }
            _ => filtered,
        };
        if addition.is_empty() {
            return false;
        }
        if !text_edit::insert(&mut draft.value, &mut caret, &addition) {
            return false;
        }
        self.text_caret = caret;
        true
    }

    /// Backspace the focused explicit text row (selection first, else the
    /// character before the caret). Returns `true` when the draft changed.
    pub fn backspace_focus(&mut self, view: &FolderEditorView) -> bool {
        if matches!(self.focus, FolderFocus::Name) {
            if !view.is_new {
                return false;
            }
            let mut caret = self.name_caret;
            caret.clamp(&self.name_draft);
            if !text_edit::backspace(&mut self.name_draft, &mut caret) {
                return false;
            }
            self.name_caret = caret;
            return true;
        }
        let FolderFocus::Row(key) = self.focus.clone() else {
            return false;
        };
        let Some(field) = view.field(&key) else {
            return false;
        };
        if !field.accepts_text() || !field.is_explicit() {
            return false;
        }
        let field = field.clone();
        self.ensure_text_draft(&field, &key);
        let draft = self
            .text_draft
            .as_mut()
            .expect("text draft initialized above");
        let mut caret = self.text_caret;
        caret.clamp(&draft.value);
        if !text_edit::backspace(&mut draft.value, &mut caret) {
            return false;
        }
        self.text_caret = caret;
        true
    }

    /// Delete forward in the focused explicit text row (selection first).
    pub fn delete_focus(&mut self, view: &FolderEditorView) -> bool {
        if matches!(self.focus, FolderFocus::Name) {
            if !view.is_new {
                return false;
            }
            let mut caret = self.name_caret;
            caret.clamp(&self.name_draft);
            if !text_edit::delete(&mut self.name_draft, &mut caret) {
                return false;
            }
            self.name_caret = caret;
            return true;
        }
        let FolderFocus::Row(key) = self.focus.clone() else {
            return false;
        };
        let Some(field) = view.field(&key) else {
            return false;
        };
        if !field.accepts_text() || !field.is_explicit() {
            return false;
        }
        let field = field.clone();
        self.ensure_text_draft(&field, &key);
        let draft = self
            .text_draft
            .as_mut()
            .expect("text draft initialized above");
        let mut caret = self.text_caret;
        caret.clamp(&draft.value);
        if !text_edit::delete(&mut draft.value, &mut caret) {
            return false;
        }
        self.text_caret = caret;
        true
    }

    /// Move the focused text row's caret (Left / Right / Home / End / word
    /// jumps); with `extend` (Shift held) the selection anchor is kept. Local
    /// only: the draft text does not change.
    pub fn move_focus_caret(
        &mut self,
        view: &FolderEditorView,
        motion: Motion,
        extend: bool,
    ) -> bool {
        if matches!(self.focus, FolderFocus::Name) {
            if !view.is_new {
                return false;
            }
            let mut caret = self.name_caret;
            caret.clamp(&self.name_draft);
            if text_edit::move_caret(&self.name_draft, &mut caret, motion, extend) {
                self.name_caret = caret;
                return true;
            }
            return false;
        }
        let FolderFocus::Row(key) = self.focus.clone() else {
            return false;
        };
        let Some(field) = view.field(&key) else {
            return false;
        };
        if !field.accepts_text() || !field.is_explicit() {
            return false;
        }
        let field = field.clone();
        self.ensure_text_draft(&field, &key);
        let draft = self
            .text_draft
            .as_mut()
            .expect("text draft initialized above");
        let mut caret = self.text_caret;
        caret.clamp(&draft.value);
        if text_edit::move_caret(&draft.value, &mut caret, motion, extend) {
            self.text_caret = caret;
            true
        } else {
            false
        }
    }

    /// Select all of the focused text row (Ctrl+A). Local only.
    pub fn select_all_focus(&mut self, view: &FolderEditorView) -> bool {
        if matches!(self.focus, FolderFocus::Name) {
            if !view.is_new {
                return false;
            }
            let mut caret = self.name_caret;
            caret.clamp(&self.name_draft);
            if text_edit::select_all(&self.name_draft, &mut caret) {
                self.name_caret = caret;
                return true;
            }
            return false;
        }
        let FolderFocus::Row(key) = self.focus.clone() else {
            return false;
        };
        let Some(field) = view.field(&key) else {
            return false;
        };
        if !field.accepts_text() || !field.is_explicit() {
            return false;
        }
        let field = field.clone();
        self.ensure_text_draft(&field, &key);
        let draft = self
            .text_draft
            .as_mut()
            .expect("text draft initialized above");
        let mut caret = self.text_caret;
        caret.clamp(&draft.value);
        if text_edit::select_all(&draft.value, &mut caret) {
            self.text_caret = caret;
            true
        } else {
            false
        }
    }

    /// Selected text of the focused draft (Ctrl+C), if any.
    #[must_use]
    pub fn copy_focus_selection(&self, _view: &FolderEditorView) -> Option<String> {
        if matches!(self.focus, FolderFocus::Name) {
            let mut caret = self.name_caret;
            caret.clamp(&self.name_draft);
            return caret.selection(&self.name_draft).map(str::to_owned);
        }
        let FolderFocus::Row(key) = &self.focus else {
            return None;
        };
        let draft = self.text_draft.as_ref().filter(|draft| &draft.key == key)?;
        let mut caret = self.text_caret;
        caret.clamp(&draft.value);
        caret.selection(&draft.value).map(str::to_owned)
    }

    /// Cut the focused draft's selection (Ctrl+X): returns the removed text.
    pub fn cut_focus_selection(&mut self, view: &FolderEditorView) -> Option<String> {
        if matches!(self.focus, FolderFocus::Name) {
            if !view.is_new {
                return None;
            }
            let mut caret = self.name_caret;
            caret.clamp(&self.name_draft);
            let cut = text_edit::cut(&mut self.name_draft, &mut caret)?;
            self.name_caret = caret;
            return Some(cut);
        }
        let FolderFocus::Row(key) = self.focus.clone() else {
            return None;
        };
        let field = view.field(&key)?;
        if !field.accepts_text() || !field.is_explicit() {
            return None;
        }
        let field = field.clone();
        self.ensure_text_draft(&field, &key);
        let draft = self
            .text_draft
            .as_mut()
            .expect("text draft initialized above");
        let mut caret = self.text_caret;
        caret.clamp(&draft.value);
        let cut = text_edit::cut(&mut draft.value, &mut caret)?;
        self.text_caret = caret;
        Some(cut)
    }

    /// The `update_folder_editor_field` call for the current draft, when the
    /// focused row has one.
    pub fn focus_edit_action(&self, view: &FolderEditorView) -> Option<ShellAction> {
        if matches!(self.focus, FolderFocus::Name) {
            return view.is_new.then(|| folder_name_action(&self.name_draft));
        }
        let FolderFocus::Row(key) = &self.focus else {
            return None;
        };
        let draft = self.text_draft.as_ref()?;
        if &draft.key != key {
            return None;
        }
        let field = view.field(key)?;
        (field.accepts_text() && field.is_explicit()).then(|| folder_text_action(key, &draft.value))
    }
}

impl FolderEditorState {
    /// Right-click context-menu capability snapshot for the focused explicit
    /// text / number row.
    #[must_use]
    pub(crate) fn text_menu_caps(
        &self,
        view: &FolderEditorView,
    ) -> crate::view::text_context_menu::TextMenuCaps {
        if matches!(self.focus, FolderFocus::Name) {
            if !view.is_new {
                return crate::view::text_context_menu::TextMenuCaps::default();
            }
            return crate::view::text_context_menu::TextMenuCaps {
                has_selection: self.name_caret_for().has_selection(),
                has_text: !self.name_draft.is_empty(),
                editable: !self.save_pending,
                masked: false,
                paste_available: false,
            };
        }
        let FolderFocus::Row(key) = &self.focus else {
            return crate::view::text_context_menu::TextMenuCaps::default();
        };
        let Some(field) = view.field(key) else {
            return crate::view::text_context_menu::TextMenuCaps::default();
        };
        if !field.accepts_text() || !field.is_explicit() {
            return crate::view::text_context_menu::TextMenuCaps::default();
        }
        crate::view::text_context_menu::TextMenuCaps {
            has_selection: self.text_caret_for(view, key).has_selection(),
            has_text: !self.text_value(view, key).is_empty(),
            editable: !self.save_pending,
            masked: false,
            paste_available: false,
        }
    }
}

// ---------------------------------------------------------------------------
// Visual helpers (v2 Theme; same idiom as the Session Editor / Settings cards)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FolderButtonKind {
    Primary,
    Secondary,
}

/// One dialog button in the shell's v2 idiom: 28 px tall, 4 px radius, accent
/// fill for the primary action and neutral `control_bg` for secondary.
/// Disabled buttons have no hover / click handler and a dimmed fill.
fn folder_button(
    id: &'static str,
    label: &'static str,
    kind: FolderButtonKind,
    enabled: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let label = folder_tr(label);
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
        .text_size(px(13.0));
    button = match kind {
        FolderButtonKind::Primary => button
            .bg(theme.accent)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme.accent_text),
        FolderButtonKind::Secondary => button
            .bg(theme.control_bg)
            .border_1()
            .border_color(theme.border)
            .text_color(theme.text_secondary),
    };
    if enabled {
        button = button
            .cursor_pointer()
            .hover(move |style| match kind {
                FolderButtonKind::Primary => style.bg(theme.accent_hover),
                FolderButtonKind::Secondary => style
                    .bg(theme.control_hover_bg)
                    .text_color(theme.text_primary),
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

/// Switch-like toggle pill for the explicit `logging.enabled` row (Enabled /
/// Disabled). Clicking flips logging through the Host; the checked state is
/// rendered from the Host projection only.
#[allow(clippy::too_many_arguments)]
fn folder_toggle_pill(
    id: SharedString,
    _label: &'static str,
    aria_label: SharedString,
    checked: bool,
    enabled: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let mut el = div()
        .id(id)
        .role(Role::Switch)
        .aria_label(aria_label)
        // E4c: CheckBox maps to UIA Toggle when `aria-toggled` is present;
        // `aria-selected` on a CheckBox exposed no usable UIA pattern.
        .aria_toggled(if checked {
            gpui::Toggled::True
        } else {
            gpui::Toggled::False
        })
        .flex()
        .items_center()
        .justify_center()
        .flex_none()
        .size(px(44.0))
        .h(px(28.0))
        .rounded(px(super::settings_style::FORM_RADIUS))
        .child(super::settings_style::switch_control(theme, checked));
    if enabled {
        el = el
            .cursor_pointer()
            .hover(move |style| style.bg(theme.hover_bg))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
            )
            .on_click(cx.listener(move |this, _ev, window, cx| {
                cx.stop_propagation();
                on_click(this, window, cx);
            }));
    } else {
        el = el.cursor_not_allowed();
    }
    el
}

/// Focus callback for [`folder_input`]: sets the row's keyboard focus.
type FolderFocusCallback = Rc<dyn Fn(&mut ShellView, &mut Window, &mut Context<ShellView>)>;

/// One explicit text / number input row. The value is the local draft when
/// present, otherwise the Host value; clicking focuses the row.
fn folder_input(
    id: SharedString,
    aria_label: SharedString,
    placeholder: SharedString,
    value: &str,
    caret: Caret,
    active: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_focus: FolderFocusCallback,
) -> Stateful<Div> {
    let mut el = div()
        .id(id)
        .role(Role::TextInput)
        .aria_label(aria_label)
        .aria_placeholder(placeholder.clone());
    if !value.is_empty() {
        el = el.aria_value(SharedString::from(value.to_owned()));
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
            cx.listener({
                let on_focus = on_focus.clone();
                move |this, _ev, window, cx| {
                    cx.stop_propagation();
                    on_focus(this, window, cx);
                }
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                cx.stop_propagation();
                on_focus(this, window, cx);
                this.open_text_context_menu(
                    crate::view::text_context_menu::TextMenuTarget::FolderEditor,
                    ev.position.x.as_f32(),
                    ev.position.y.as_f32(),
                    cx,
                );
            }),
        );
    // Stage F / task-4: a focused empty field keeps its caret row while an
    // inline IME preedit is painted, so composing text is visible.
    let painting_preedit = super::ime_preedit::is_painting();
    if value.is_empty() && !(active && painting_preedit) {
        if active {
            el = el.child(div().flex_none().w(px(1.0)).h(px(16.0)).bg(theme.accent));
        }
        el = el.child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(13.0))
                .text_color(theme.text_muted)
                .child(placeholder),
        );
    } else if active {
        el = el.child(text_edit::line_with_caret(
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
    } else {
        el = el.child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(13.0))
                .text_color(theme.text_primary)
                .child(SharedString::from(value.to_owned())),
        );
    }
    el
}

// ---------------------------------------------------------------------------
// ShellView integration
// ---------------------------------------------------------------------------

impl ShellView {
    /// The Host owns `folder_editor_visible`; rows are projected even while
    /// hidden, so every render / key / input gate checks this flag.
    pub(crate) fn folder_editor_visible(&self) -> bool {
        self.state().folder_editor.visible
    }

    /// Resolve a pending save from the latest worker status text and clock
    /// (also called from `set_state`, render and the key handler).
    pub(crate) fn observe_folder_editor_status(&mut self) {
        let status_text = self.state().status.status_text.clone();
        self.folder_editor
            .observe_status(&status_text, Instant::now());
    }

    fn folder_editor_focus_row(&mut self, key: &str, cx: &mut Context<Self>) {
        if self.folder_editor.save_pending {
            return;
        }
        let focus = FolderFocus::Row(key.to_owned());
        if self.folder_editor.focus != focus {
            self.folder_editor.focus = focus;
            cx.notify();
        }
    }

    /// Focus the new-folder name input (new-folder mode only).
    fn folder_editor_focus_name(&mut self, cx: &mut Context<Self>) {
        if self.folder_editor.save_pending || !self.state().folder_editor.is_new {
            return;
        }
        if self.folder_editor.focus != FolderFocus::Name {
            self.folder_editor.focus = FolderFocus::Name;
            cx.notify();
        }
    }

    /// Dispatch one Folder Editor Host action, clearing a stale inline save
    /// error first and ignoring everything while a save is pending.
    fn folder_editor_emit(
        &mut self,
        action: ShellAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.folder_editor.save_pending {
            return;
        }
        self.folder_editor.save_error = None;
        self.dispatch(action, window, cx);
        cx.notify();
    }

    /// Page-level Inherit switch click -> `set_folder_editor_inherit`. The Host
    /// owns the flag and the whole section's override/inherit semantics.
    fn folder_editor_set_inherit(
        &mut self,
        section: &'static str,
        inherit: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.folder_editor_emit(folder_inherit_action(section, inherit), window, cx);
    }

    /// Open the choice dropdown picker for the focused row.
    /// Trigger clicks pass the window-space point below the wide selector;
    /// keyboard open uses a viewport-centred fallback. Highlight starts on the
    /// Host-projected selected option (never an optimistic selection).
    fn folder_editor_open_theme_picker(
        &mut self,
        anchor: Option<(f32, f32)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.state().folder_editor.clone();
        let FolderFocus::Row(key) = self.folder_editor.focus.clone() else {
            return;
        };
        if self.folder_editor.save_pending
            || !view.visible
            || view.inherit(folder_editor_section_of(&key))
        {
            return;
        }
        let Some(field) = view.field(&key) else {
            return;
        };
        if !field.is_choice() || field.options.is_empty() {
            return;
        }
        let filtered = folder_picker_filtered_options(field, "");
        let highlight = folder_picker_initial_highlight(field, &filtered);
        let scroll = ScrollHandle::new();
        scroll.scroll_to_item(highlight);
        let viewport = window.viewport_size();
        let viewport_width = viewport.width.as_f32();
        let viewport_height = viewport.height.as_f32();
        let (anchor_x, anchor_y) = anchor.unwrap_or_else(|| {
            (
                viewport_width / 2.0 - FOLDER_THEME_PICKER_WIDTH / 2.0,
                viewport_height * 0.28,
            )
        });
        self.folder_editor.theme_picker = Some(FolderThemePicker {
            key,
            query: String::new(),
            highlight,
            selected: field.selected,
            anchor_x,
            anchor_y,
            viewport_width,
            viewport_height,
            scroll,
        });
        cx.notify();
    }

    /// Commit option `option_index` (Host order) of the open picker through
    /// `folder_editor_field_selected([key, index])`, then close the popup.
    fn folder_editor_pick_theme_option(
        &mut self,
        option_index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(picker) = self.folder_editor.theme_picker.clone() else {
            return;
        };
        let Ok(option_index) = i32::try_from(option_index) else {
            return;
        };
        self.folder_editor.theme_picker = None;
        self.folder_editor_emit(folder_select_action(&picker.key, option_index), window, cx);
        cx.notify();
    }

    /// Deferred window-anchored dropdown popup for the open Folder Editor
    /// picker: Host options only (32px rows, hover highlight, current row
    /// marked selected, empty state, font search box), clamped into viewport.
    fn folder_editor_theme_picker(
        &self,
        view: &FolderEditorView,
        picker: &FolderThemePicker,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> AnyElement {
        let Some(field) = view.field(&picker.key) else {
            return div().into_any_element();
        };
        let filtered = folder_picker_filtered_options(field, &picker.query);
        let searchable = folder_picker_searchable(&picker.key);
        let rows_height = (filtered.len().min(FOLDER_THEME_PICKER_MAX_ROWS) as f32)
            * FOLDER_THEME_PICKER_ROW_HEIGHT;
        let body_height = if filtered.is_empty() {
            34.0
        } else {
            rows_height
        };
        let total_height = body_height
            + if searchable {
                FOLDER_THEME_PICKER_SEARCH_HEIGHT
            } else {
                0.0
            }
            + FOLDER_THEME_PICKER_PADDING * 2.0;
        let (x, y) = context_menu_origin(
            (picker.anchor_x, picker.anchor_y),
            (FOLDER_THEME_PICKER_WIDTH, total_height),
            (picker.viewport_width, picker.viewport_height),
        );
        let mut card = div()
            .id("folder-editor-theme-picker")
            .role(Role::Menu)
            .aria_label(SharedString::from(folder_field_label(field)))
            .occlude()
            .flex()
            .flex_col()
            .w(px(FOLDER_THEME_PICKER_WIDTH))
            .max_h(px(total_height + 2.0))
            .p(px(FOLDER_THEME_PICKER_PADDING))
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
                .id("folder-editor-theme-picker-search")
                .role(Role::TextInput)
                .aria_label(SharedString::from(folder_tr("Search fonts")))
                .flex()
                .flex_row()
                .items_center()
                .w_full()
                .flex_none()
                .h(px(30.0))
                .px_2()
                .rounded_md()
                .border_1()
                .border_color(theme.focus_ring)
                .bg(theme.input_bg)
                .text_size(px(13.0));
            if query.is_empty() {
                search = search.child(
                    div()
                        .text_color(theme.text_muted)
                        .child(folder_tr("Search fonts")),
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
        let mut list = div()
            .id("folder-editor-theme-picker-list")
            .flex()
            .flex_col()
            .w_full()
            .flex_none()
            .max_h(px(body_height))
            .overflow_y_scroll()
            .track_scroll(&picker.scroll)
            .on_scroll(cx.listener(|_this, _ev: &ScrollEvent, _window, cx| {
                cx.stop_propagation();
            }));
        if filtered.is_empty() {
            list = list.child(
                div()
                    .flex()
                    .items_center()
                    .h(px(34.0))
                    .px_2()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(folder_tr("No matches.")),
            );
        } else {
            for (position, option_index) in filtered.iter().enumerate() {
                let Some(option_label) = field.options.get(*option_index) else {
                    continue;
                };
                let selected = i32::try_from(*option_index).ok() == Some(field.selected);
                let highlighted = picker.highlight == position;
                let label = SharedString::from(folder_option_label(&picker.key, option_label));
                let host_index = *option_index;
                let mut row = div()
                    .id(SharedString::from(format!(
                        "folder-editor-theme-picker-option-{host_index}"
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
                    .h(px(FOLDER_THEME_PICKER_ROW_HEIGHT))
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
                            this.folder_editor_pick_theme_option(host_index, window, cx);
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

    /// Apply one tri-state target (Inherit / Explicit / Reset) to a row.
    #[cfg_attr(not(test), allow(dead_code))]
    fn folder_editor_set_field_state(
        &mut self,
        key: &str,
        target: FolderFieldState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.folder_editor.save_pending {
            return;
        }
        let view = self.state().folder_editor.clone();
        let Some(field) = view.field(key).cloned() else {
            return;
        };
        // The row's value is replaced by the Host's resolved value on a state
        // flip; drop a focused local draft so the next render shows it.
        if self
            .folder_editor
            .text_draft
            .as_ref()
            .is_some_and(|draft| draft.key == key)
        {
            self.folder_editor.text_draft = None;
            self.folder_editor.text_caret = Caret::default();
        }
        self.folder_editor.focus = FolderFocus::Row(key.to_owned());
        match folder_field_state_action(&field, target) {
            Some(action) => self.folder_editor_emit(action, window, cx),
            None => cx.notify(),
        }
    }

    /// Space on the logging toggle row flips logging through
    /// `folder_editor_field_toggled`.
    fn folder_editor_toggle_control(
        &mut self,
        key: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.folder_editor.save_pending {
            return;
        }
        let view = self.state().folder_editor.clone();
        let Some(field) = view.field(key).cloned() else {
            return;
        };
        if field.is_toggle() {
            self.folder_editor.focus = FolderFocus::Row(key.to_owned());
            self.folder_editor_emit(folder_toggle_action(key), window, cx);
        } else {
            self.folder_editor.focus = FolderFocus::Row(key.to_owned());
            cx.notify();
        }
    }

    fn folder_editor_focus_edit(
        &mut self,
        view: &FolderEditorView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.folder_editor.save_error = None;
        if let Some(action) = self.folder_editor.focus_edit_action(view) {
            self.dispatch(action, window, cx);
        }
        cx.notify();
    }

    fn folder_editor_append_text(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.folder_editor.save_pending {
            return;
        }
        let view = self.state().folder_editor.clone();
        if self.folder_editor.append_to_focus(&view, text) {
            self.folder_editor_focus_edit(&view, window, cx);
        }
    }

    fn folder_editor_backspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.folder_editor.save_pending {
            return;
        }
        let view = self.state().folder_editor.clone();
        if self.folder_editor.backspace_focus(&view) {
            self.folder_editor_focus_edit(&view, window, cx);
        }
    }

    /// Delete forward in the focused text row and dispatch the full value.
    fn folder_editor_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.folder_editor.save_pending {
            return;
        }
        let view = self.state().folder_editor.clone();
        if self.folder_editor.delete_focus(&view) {
            self.folder_editor_focus_edit(&view, window, cx);
        }
    }

    /// Move the focused text row's caret (local only; no Host call).
    fn folder_editor_move_caret(&mut self, motion: Motion, extend: bool, cx: &mut Context<Self>) {
        if self.folder_editor.save_pending {
            return;
        }
        let view = self.state().folder_editor.clone();
        if self.folder_editor.move_focus_caret(&view, motion, extend) {
            cx.notify();
        }
    }

    /// Ctrl+A: select the focused text row's whole value (local only).
    fn folder_editor_select_all(&mut self, cx: &mut Context<Self>) {
        if self.folder_editor.save_pending {
            return;
        }
        let view = self.state().folder_editor.clone();
        if self.folder_editor.select_all_focus(&view) {
            cx.notify();
        }
    }

    /// Ctrl+C: copy the focused text row's selection to the clipboard.
    fn folder_editor_copy(&mut self, cx: &mut Context<Self>) {
        let view = self.state().folder_editor.clone();
        if let Some(text) = self.folder_editor.copy_focus_selection(&view) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    /// Ctrl+X: cut the focused text row's selection and dispatch the value.
    fn folder_editor_cut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.folder_editor.save_pending {
            return;
        }
        let view = self.state().folder_editor.clone();
        if let Some(text) = self.folder_editor.cut_focus_selection(&view) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.folder_editor_focus_edit(&view, window, cx);
        }
    }

    /// Reset All: clear the focused draft and ask the Host to drop every
    /// override from its draft (`reset_all_folder_editor`). No confirmation is
    /// required: only the draft is cleared and Save still persists the reset.
    fn folder_editor_reset_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.folder_editor.save_pending {
            return;
        }
        self.folder_editor.text_draft = None;
        self.folder_editor.text_caret = Caret::default();
        self.folder_editor_emit(folder_reset_all_action(), window, cx);
    }

    /// Save button / Enter: mark the pending guard, then dispatch
    /// `save_folder_editor`. The modal closes only when the Host projection
    /// reports `folder_editor_visible == false`; validation errors, worker
    /// errors and timeouts keep it open with an inline message and no field
    /// is patched optimistically.
    fn folder_editor_submit_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.folder_editor.save_pending {
            return;
        }
        let view = self.state().folder_editor.clone();
        let status_text = self.state().status.status_text.clone();
        self.folder_editor
            .begin_save(&view, &status_text, Instant::now());
        self.dispatch(folder_submit_action(&view), window, cx);
        cx.notify();
    }

    /// Esc / × / backdrop / Close. Ignored while a save is in flight so a
    /// close request cannot race the Host's save.
    fn folder_editor_request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.folder_editor.save_pending {
            return;
        }
        self.folder_editor.save_error = None;
        self.folder_editor.text_draft = None;
        self.folder_editor.text_caret = Caret::default();
        self.dispatch(folder_close_action(), window, cx);
        cx.notify();
    }

    /// Session defaults entry (SSH / Telnet / Serial): open the Session Editor
    /// in folder-defaults mode on the current folder for that type
    /// (`open_folder_defaults_editor([session_type])`). Edit mode only.
    fn folder_editor_open_session_defaults(
        &mut self,
        session_type: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.state().folder_editor.is_new {
            return;
        }
        self.folder_editor_emit(
            folder_str_action("open_folder_defaults_editor", session_type),
            window,
            cx,
        );
    }

    /// Execute one pure key intent. The caller already consumed the key.
    fn folder_editor_apply_intent(
        &mut self,
        intent: FolderKeyIntent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match intent {
            FolderKeyIntent::Ignore => {}
            FolderKeyIntent::PickerOpen => self.folder_editor_open_theme_picker(None, window, cx),
            FolderKeyIntent::PickerMove(delta) => {
                let view = self.state().folder_editor.clone();
                if let Some(picker) = self.folder_editor.theme_picker.as_mut() {
                    if let Some(field) = view.field(&picker.key) {
                        let filtered = folder_picker_filtered_options(field, &picker.query);
                        let len = filtered.len();
                        if len == 0 {
                            picker.highlight = 0;
                        } else {
                            let current = i32::try_from(picker.highlight.min(len - 1)).unwrap_or(0);
                            picker.highlight = (current + delta)
                                .rem_euclid(i32::try_from(len).unwrap_or(1))
                                as usize;
                        }
                        picker.scroll.scroll_to_item(picker.highlight);
                        cx.notify();
                    }
                }
            }
            FolderKeyIntent::PickerConfirm => {
                let view = self.state().folder_editor.clone();
                let Some(picker) = self.folder_editor.theme_picker.clone() else {
                    return;
                };
                let Some(field) = view.field(&picker.key) else {
                    return;
                };
                let filtered = folder_picker_filtered_options(field, &picker.query);
                let Some(option_index) = filtered.get(picker.highlight).copied() else {
                    return;
                };
                let Ok(option_index) = i32::try_from(option_index) else {
                    return;
                };
                self.folder_editor.theme_picker = None;
                self.folder_editor_emit(
                    folder_select_action(&picker.key, option_index),
                    window,
                    cx,
                );
                cx.notify();
            }
            FolderKeyIntent::PickerClose => {
                self.folder_editor.theme_picker = None;
                cx.notify();
            }
            FolderKeyIntent::PickerType(text) => {
                if let Some(picker) = self.folder_editor.theme_picker.as_mut() {
                    picker.query.push_str(&text);
                    picker.highlight = 0;
                    picker.scroll.scroll_to_item(0);
                    cx.notify();
                }
            }
            FolderKeyIntent::PickerBackspace => {
                if let Some(picker) = self.folder_editor.theme_picker.as_mut() {
                    picker.query.pop();
                    picker.highlight = 0;
                    picker.scroll.scroll_to_item(0);
                    cx.notify();
                }
            }
            FolderKeyIntent::CloseRequest => self.folder_editor_request_close(window, cx),
            FolderKeyIntent::Save => self.folder_editor_submit_save(window, cx),
            FolderKeyIntent::ResetAll => self.folder_editor_reset_all(window, cx),
            FolderKeyIntent::OpenSessionDefaults(session_type) => {
                self.folder_editor_open_session_defaults(&session_type, window, cx);
            }
            FolderKeyIntent::FocusNext | FolderKeyIntent::FocusPrev => {
                if self.folder_editor.save_pending {
                    return;
                }
                let mut changed = self.folder_editor.theme_picker.take().is_some();
                let view = self.state().folder_editor.clone();
                let forward = matches!(intent, FolderKeyIntent::FocusNext);
                if let Some(next) = folder_next_focus(&view, &self.folder_editor.focus, forward) {
                    if self.folder_editor.focus != next {
                        self.folder_editor.focus = next;
                        changed = true;
                    }
                }
                if changed {
                    cx.notify();
                }
            }
            FolderKeyIntent::ToggleRow => {
                if let FolderFocus::Row(key) = self.folder_editor.focus.clone() {
                    self.folder_editor_toggle_control(&key, window, cx);
                }
            }
            FolderKeyIntent::Append(text) => self.folder_editor_append_text(&text, window, cx),
            FolderKeyIntent::Backspace => self.folder_editor_backspace(window, cx),
            FolderKeyIntent::DeleteForward => self.folder_editor_delete(window, cx),
            FolderKeyIntent::MoveCaret(motion, extend) => {
                self.folder_editor_move_caret(motion, extend, cx)
            }
            FolderKeyIntent::SelectAll => self.folder_editor_select_all(cx),
            FolderKeyIntent::CopySelection => self.folder_editor_copy(cx),
            FolderKeyIntent::CutSelection => self.folder_editor_cut(window, cx),
            FolderKeyIntent::Paste => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.folder_editor_append_text(&text, window, cx);
                }
            }
        }
    }

    /// Keyboard routing while the Folder Editor is visible. Returns `true`
    /// (and the caller stops propagation) for every key while visible — every
    /// intent including `Ignore` is consumed, so nothing leaks behind the
    /// modal.
    pub(crate) fn handle_folder_editor_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.state().folder_editor.visible {
            return false;
        }
        self.observe_folder_editor_status();
        let view = self.state().folder_editor.clone();
        let keystroke = &ev.keystroke;
        let modifiers = keystroke.modifiers;
        let mods = FolderKeyMods {
            control: modifiers.control,
            alt: modifiers.alt,
            shift: modifiers.shift,
            platform: modifiers.platform,
        };
        let intent = folder_key_intent(
            &view,
            &self.folder_editor,
            &keystroke.key,
            keystroke.key_char.as_deref(),
            ev.prefer_character_input,
            mods,
        );
        self.folder_editor_apply_intent(intent, window, cx);
        true
    }
}

// ---------------------------------------------------------------------------
// Overlay rendering
// ---------------------------------------------------------------------------

fn folder_scrim(card: Stateful<Div>, theme: &Theme, cx: &mut Context<ShellView>) -> Stateful<Div> {
    div()
        .id("folder-editor-scrim")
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
            cx.listener(|this, _ev, window, cx| {
                cx.stop_propagation();
                this.folder_editor_request_close(window, cx);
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

/// Transparent full-window click-catcher behind the open choice dropdown
/// picker. Any click outside the popup closes it without touching the editor
/// behind; wheel scrolling is swallowed. Deferred + anchored in window
/// coordinates so the tool-window root inset / clip cannot shift it.
fn folder_editor_theme_picker_scrim(
    picker: &FolderThemePicker,
    cx: &mut Context<ShellView>,
) -> AnyElement {
    let scrim = div()
        .id("folder-editor-theme-picker-scrim")
        .w(px(picker.viewport_width.max(1.0)))
        .h(px(picker.viewport_height.max(1.0)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _ev, _window, cx| {
                cx.stop_propagation();
                if this.folder_editor.theme_picker.is_some() {
                    this.folder_editor.theme_picker = None;
                    cx.notify();
                }
            }),
        )
        .on_mouse_down(
            MouseButton::Middle,
            cx.listener(|this, _ev, _window, cx| {
                cx.stop_propagation();
                if this.folder_editor.theme_picker.is_some() {
                    this.folder_editor.theme_picker = None;
                    cx.notify();
                }
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, _ev, _window, cx| {
                cx.stop_propagation();
                if this.folder_editor.theme_picker.is_some() {
                    this.folder_editor.theme_picker = None;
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

impl ShellView {
    /// Folder Editor overlay: full-window scrim + centered card with header
    /// (title + folder name/path + ×), scrollable three-group body and a
    /// footer with inline status / save error, Reset All, Close and Save.
    /// Painted above the Session Editor, below the auth dialogs, and only
    /// while the Host projects `folder_editor_visible == true`.
    pub(crate) fn folder_editor_overlay(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        if !self.state().folder_editor.visible {
            return None;
        }
        // Resolve a pending save / worker error from the latest status before
        // rendering (never assumes success).
        self.observe_folder_editor_status();

        let view = self.state().folder_editor.clone();
        let header = self.folder_editor_header(&view, theme, cx);
        let native_header =
            (self.tool_kind.is_some()).then(|| self.folder_editor_page_header(&view, theme));
        let footer = self.folder_editor_footer(&view, theme, cx);
        let aria_label = folder_dialog_label(&view);

        let mut body = super::settings_style::form_content_body("folder-editor-body");
        if view.is_new {
            // The native tool window has no in-card header (OS titlebar only),
            // so the page header + name input live at the top of the body.
            body = body.child(self.folder_editor_new_name_block(&view, theme, false, cx));
        }
        if !view.is_new {
            // Connection defaults first: links into the Session Editor's
            // folder-defaults mode for the types with type-specific fields.
            body = body.child(self.folder_editor_session_defaults(&view, theme, cx));
        }
        body = body.child(self.folder_editor_group(
            &view,
            "appearance",
            "Appearance",
            &view.appearance_fields,
            theme,
            cx,
        ));
        body = body.child(self.folder_editor_group(
            &view,
            "terminal",
            "Terminal",
            &view.terminal_fields,
            theme,
            cx,
        ));
        body = body.child(self.folder_editor_group(
            &view,
            "logging",
            "Logging",
            &view.logging_fields,
            theme,
            cx,
        ));

        let mut card = div()
            .id("folder-editor-card")
            .role(Role::Dialog)
            .aria_label(aria_label)
            .occlude()
            .flex()
            .flex_col()
            .max_w_full()
            .max_h_full()
            .overflow_hidden()
            // Task-86 follow-up: the native Folder Editor window is a
            // full-page surface (OS titlebar only — no scrim moat, fixed
            // 760×640 card, inner header/× or rounded shadow frame).
            .when(self.tool_kind.is_some(), |el| {
                el.size_full().bg(theme.window_bg)
            })
            .when(self.tool_kind.is_none(), |el| {
                el.w(px(760.0))
                    .h(px(640.0))
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.overlay_bg)
                    .shadow_lg()
            })
            // Clicks inside the card (fields, dropdowns, buttons) must never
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
            );
        if let Some(page_header) = native_header {
            card = card.child(page_header);
        }
        if self.tool_kind.is_none() {
            card = card.child(header);
        }
        card = card.child(body).child(footer);

        let picker = self.folder_editor.theme_picker.clone();
        if self.tool_kind.is_some() {
            let mut layer = div()
                .id("folder-editor-layer")
                .occlude()
                .flex()
                .flex_col()
                .size_full()
                .bg(theme.window_bg)
                .child(card);
            if let Some(picker) = picker {
                layer = layer
                    .child(folder_editor_theme_picker_scrim(&picker, cx))
                    .child(self.folder_editor_theme_picker(&view, &picker, theme, cx));
            }
            return Some(layer);
        }
        let mut layer = div()
            .id("folder-editor-layer")
            .occlude()
            .absolute()
            .inset_0()
            .child(folder_scrim(card, theme, cx));
        if let Some(picker) = picker {
            layer = layer
                .child(folder_editor_theme_picker_scrim(&picker, cx))
                .child(self.folder_editor_theme_picker(&view, &picker, theme, cx));
        }
        Some(layer)
    }

    /// Header: `编辑文件夹` title, folder name/path meta line and the close ×.
    fn folder_editor_header(
        &self,
        view: &FolderEditorView,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Div {
        let pending = self.folder_editor.save_pending;
        let title = folder_tr(view.title());
        // In new-folder mode `name_text` is the editable draft (shown in the
        // body input, not as header meta); the meta line only shows the parent
        // path.
        let name = if view.is_new {
            ""
        } else {
            view.name_text.trim()
        };
        let path = view.path_text.trim();
        let has_meta = !name.is_empty() || !path.is_empty();

        let mut meta = div().flex().flex_row().items_center().gap_2().min_w_0();
        if has_meta {
            meta = meta.child(div().flex_none().child(icons::icon(
                "folder",
                13.0,
                theme.text_muted,
            )));
            if !name.is_empty() {
                meta = meta.child(
                    div()
                        .flex_none()
                        .max_w(px(220.0))
                        .truncate()
                        .text_xs()
                        .text_color(theme.text_secondary)
                        .child(SharedString::from(name.to_owned())),
                );
            }
            if !path.is_empty() && path != name {
                meta = meta.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child(SharedString::from(path.to_owned())),
                );
            }
        }

        let mut close = div()
            .id("folder-editor-close")
            .role(Role::Button)
            .aria_label(folder_tr(if view.is_new {
                "Cancel"
            } else {
                "Close Folder Defaults"
            }))
            .size(px(24.0))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_sm()
            .text_color(theme.text_muted)
            .child("×");
        if pending {
            close = close.opacity(0.35).cursor_not_allowed();
        } else {
            close = close
                .cursor_pointer()
                .hover(move |style| style.bg(theme.hover_bg).text_color(theme.text_primary))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
                )
                .on_click(cx.listener(|this, _ev, window, cx| {
                    cx.stop_propagation();
                    this.folder_editor_request_close(window, cx);
                }));
        }

        div()
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .w_full()
            .px(px(super::settings_style::FORM_PAGE_PAD_X))
            .pt(px(24.0))
            .pb_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(22.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.text_primary)
                            .child(title),
                    )
                    .when(has_meta, |el| el.child(meta)),
            )
            .child(close)
    }

    /// Native-window page header: same 22 px title + one-line description /
    /// folder path inset as Settings and Session Editor. The embedded overlay
    /// keeps `folder_editor_header` (which also carries its close button).
    fn folder_editor_page_header(&self, view: &FolderEditorView, theme: &Theme) -> Div {
        let title = folder_tr(view.title());
        let description = if view.is_new {
            folder_tr("Create a folder for saved sessions.").to_owned()
        } else if !view.path_text.trim().is_empty() {
            view.path_text.trim().to_owned()
        } else {
            folder_tr("Defaults inherited by sessions in this folder.").to_owned()
        };
        super::settings_style::form_page_header(title, description, theme)
    }

    /// New-folder mode: optional title block (native tool window only) + the
    /// editable folder-name input.
    fn folder_editor_new_name_block(
        &self,
        view: &FolderEditorView,
        theme: &Theme,
        show_heading: bool,
        cx: &mut Context<ShellView>,
    ) -> Div {
        let focused = self.folder_editor.focus == FolderFocus::Name;
        let value = self.folder_editor.name_value();
        let caret = self.folder_editor.name_caret_for();
        let label = SharedString::from(folder_tr("Folder name"));
        let input = folder_input(
            SharedString::from("folder-editor-new-name"),
            label.clone(),
            label.clone(),
            value,
            caret,
            focused,
            theme,
            cx,
            Rc::new(|this, _window, cx| this.folder_editor_focus_name(cx)),
        );
        let mut col = div().flex().flex_col().gap_2().w_full().flex_none();
        if show_heading {
            col = col.child(
                div()
                    .w_full()
                    .text_size(px(16.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child(folder_tr(view.title())),
            );
        }
        col.child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .w_full()
                .flex_none()
                .child(
                    div()
                        .w_full()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_secondary)
                        .child(label),
                )
                .child(input),
        )
    }

    /// "Session defaults" group (edit mode only): heading + one-line hint and
    /// one entry per connection type with type-specific fields (SSH / Telnet /
    /// Serial). Each entry opens the Session Editor in folder-defaults mode on
    /// the current folder for that type.
    fn folder_editor_session_defaults(
        &self,
        view: &FolderEditorView,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Div {
        let pending = self.folder_editor.save_pending;
        let mut row = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .w_full()
            .flex_none()
            .px(px(16.0))
            .py_2p5();
        for entry in folder_session_defaults_entries(view) {
            let entry = *entry;
            row = row.child(folder_button(
                entry.id,
                entry.label,
                FolderButtonKind::Secondary,
                !pending,
                theme,
                cx,
                move |this, window, cx| {
                    this.folder_editor_open_session_defaults(entry.session_type, window, cx);
                },
            ));
        }
        row = row.child(
            div()
                .flex_1()
                .min_w_0()
                .text_xs()
                .text_color(theme.text_muted)
                .child(folder_tr("Local sessions use the shared defaults.")),
        );
        super::settings_style::form_section(
            folder_tr("Session defaults"),
            folder_tr("Defaults inherited by sessions in this folder."),
            super::settings_style::group(theme).child(row),
            theme,
        )
    }

    /// One group (Appearance / Terminal / Logging): heading, one page-level
    /// Inherit switch (Settings-style toggle row) and one Settings-style value
    /// row per Host-projected field.
    fn folder_editor_group(
        &self,
        view: &FolderEditorView,
        section: &'static str,
        title: &'static str,
        fields: &[FolderTriStateField],
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Div {
        let pending = self.folder_editor.save_pending;
        let inherit = view.inherit(section);
        let toggle = super::settings_style::toggle_row(
            SharedString::from(format!("folder-editor-inherit-{section}")),
            SharedString::from(folder_tr("Inherit from parent")),
            folder_tr("Inherit from parent"),
            "",
            inherit,
            false,
            !pending,
            theme,
            cx,
            Rc::new(move |this, window, cx| {
                this.folder_editor_set_inherit(section, !inherit, window, cx)
            }),
        );
        let mut card = super::settings_style::group(theme).child(toggle);
        if fields.is_empty() {
            card = card.child(super::settings_style::divider(theme)).child(
                div()
                    .w_full()
                    .flex_none()
                    .px(px(16.0))
                    .py_2p5()
                    .text_size(px(12.0))
                    .text_color(theme.text_muted)
                    .child(folder_tr("No settings.")),
            );
        } else {
            for field in fields {
                card = card
                    .child(super::settings_style::divider(theme))
                    .child(self.folder_editor_row(view, field, theme, cx));
            }
        }
        super::settings_style::form_section(folder_tr(title), "", card, theme)
    }

    /// One Settings-style value row: label (+ palette swatches) on the left,
    /// concrete value control on the right. Inherit is per page (Appearance /
    /// Terminal / Logging), so there is no per-field Inherit/Explicit/Reset
    /// control: while the section inherits the row is read-only and shows the
    /// effective value; while Custom the control is editable.
    fn folder_editor_row(
        &self,
        view: &FolderEditorView,
        field: &FolderTriStateField,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Stateful<Div> {
        let pending = self.folder_editor.save_pending;
        let key = field.key.clone();
        let section = folder_editor_section_of(&key);
        let explicit = !view.inherit(section);
        let focused = self.folder_editor.focus == FolderFocus::Row(key.clone());
        let row_label = SharedString::from(folder_field_label(field));
        let header = div().flex().flex_col().gap_0p5().flex_1().min_w_0().child(
            div()
                .text_size(px(13.0))
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.text_primary)
                .truncate()
                .child(row_label.clone()),
        );

        let value_el: Div = if !explicit {
            // Inherited: the Host-resolved value is read-only.
            let display = folder_value_display(field);
            let empty = display == "—";
            div()
                .w_full()
                .flex_none()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(13.0))
                        .text_color(if empty {
                            theme.text_muted
                        } else {
                            theme.text_primary
                        })
                        .child(SharedString::from(display)),
                )
        } else if field.is_choice() {
            // Every choice row (scheme / font family / logging format) uses
            // the dropdown trigger opening the scrollable (searchable for
            // fonts) picker popup.
            let enabled = !pending && !field.options.is_empty();
            let current_label = if field.options.is_empty() {
                folder_tr("No options.").to_owned()
            } else {
                folder_value_display(field)
            };
            let picker_open = self
                .folder_editor
                .theme_picker
                .as_ref()
                .is_some_and(|picker| picker.key == key);
            let focus_key = key.clone();
            let mut trigger = div()
                .id(SharedString::from(format!("folder-editor-{key}-value")))
                .role(Role::ComboBox)
                .aria_label(row_label.clone())
                .aria_value(SharedString::from(current_label.clone()))
                .aria_expanded(picker_open)
                .aria_disabled(!enabled)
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
                .border_color(if (focused || picker_open) && enabled {
                    theme.focus_ring
                } else {
                    theme.input_border
                })
                .bg(theme.input_bg)
                .text_size(px(13.0))
                .text_color(if field.options.is_empty() {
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
                        cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
                    )
                    .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, window, cx| {
                        cx.stop_propagation();
                        this.folder_editor.focus = FolderFocus::Row(focus_key.clone());
                        this.folder_editor_open_theme_picker(
                            Some((
                                ev.position().x.as_f32() - 140.0,
                                ev.position().y.as_f32() + 22.0,
                            )),
                            window,
                            cx,
                        );
                    }));
            } else {
                trigger = trigger.opacity(0.5).cursor_not_allowed();
            }
            div().w_full().flex_none().child(trigger)
        } else if field.is_toggle() {
            let checked = field.value.trim() == "on";
            let toggle_key = key.clone();
            let pill = folder_toggle_pill(
                SharedString::from(format!("folder-editor-{key}-toggle")),
                if checked { "Enabled" } else { "Disabled" },
                row_label.clone(),
                checked,
                !pending,
                theme,
                cx,
                move |this, window, cx| this.folder_editor_toggle_control(&toggle_key, window, cx),
            );
            div()
                .w_full()
                .flex_none()
                .flex()
                .flex_row()
                .items_center()
                .child(pill)
        } else if field.accepts_text() {
            let focus_key = key.clone();
            let value = self.folder_editor.text_value(view, &key);
            let caret = self.folder_editor.text_caret_for(view, &key);
            let input = folder_input(
                SharedString::from(format!("folder-editor-{key}")),
                row_label.clone(),
                SharedString::from(folder_tr("Value")),
                value,
                caret,
                focused,
                theme,
                cx,
                Rc::new(move |this, _window, cx| this.folder_editor_focus_row(&focus_key, cx)),
            );
            div().w_full().flex_none().child(input)
        } else {
            // `hex` or an unknown Host kind: explicit value is read-only.
            let display = folder_value_display(field);
            div()
                .w_full()
                .flex_none()
                .text_size(px(13.0))
                .text_color(theme.text_secondary)
                .child(SharedString::from(display))
        };

        let mut left = header;
        if !field.swatches.is_empty() {
            let mut swatches = div().flex().flex_row().items_center().gap_1().flex_none();
            for rgb in field.swatches.iter().take(8) {
                swatches = swatches.child(
                    div()
                        .size(px(11.0))
                        .rounded(px(2.0))
                        .border_1()
                        .border_color(theme.border)
                        .bg(gpui::Rgba {
                            r: rgb[0] as f32 / 255.0,
                            g: rgb[1] as f32 / 255.0,
                            b: rgb[2] as f32 / 255.0,
                            a: 1.0,
                        }),
                );
            }
            left = left.child(div().w_full().flex_none().pt_0p5().child(swatches));
        }
        let mut row = div()
            .id(SharedString::from(format!("folder-editor-row-{key}")))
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
        if focused {
            row = row.bg(theme.accent.opacity(0.06));
        }
        row
    }

    /// Footer: inline pending / save error / Host status on the left; Reset
    /// All, Close and Save on the right. Save and Close are disabled (no
    /// handler, dimmed) while a save is in flight.
    fn folder_editor_footer(
        &self,
        view: &FolderEditorView,
        theme: &Theme,
        cx: &mut Context<ShellView>,
    ) -> Div {
        let pending = self.folder_editor.save_pending;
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
                    .child(folder_tr("Saving…")),
            );
        } else if let Some(error) = &self.folder_editor.save_error {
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
                        .child(SharedString::from(folder_save_error_display(error))),
                );
        } else {
            let display = folder_status_display(view);
            if !display.is_empty() {
                let is_error = folder_status_is_error(view.status_kind_text.trim());
                if is_error {
                    left = left.child(div().flex_none().child(icons::icon(
                        "warning",
                        14.0,
                        theme.critical,
                    )));
                }
                left = left.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_xs()
                        .text_color(if is_error {
                            theme.critical
                        } else {
                            theme.text_muted
                        })
                        .child(SharedString::from(display)),
                );
            }
        }

        // Reset All only makes sense for an existing folder's stored
        // overrides; a new folder already starts fully inherited.
        let reset = (!view.is_new).then(|| {
            folder_button(
                "folder-editor-reset-all",
                "Reset All",
                FolderButtonKind::Secondary,
                !pending,
                theme,
                cx,
                |this, window, cx| this.folder_editor_reset_all(window, cx),
            )
        });
        let close = folder_button(
            "folder-editor-cancel",
            if view.is_new { "Cancel" } else { "Close" },
            FolderButtonKind::Secondary,
            !pending,
            theme,
            cx,
            |this, window, cx| this.folder_editor_request_close(window, cx),
        );
        let save = folder_button(
            "folder-editor-save",
            if pending {
                "Saving…"
            } else if view.is_new {
                "Create"
            } else {
                "Save"
            },
            FolderButtonKind::Primary,
            !pending,
            theme,
            cx,
            |this, window, cx| this.folder_editor_submit_save(window, cx),
        );

        let mut actions = div().flex().flex_row().items_center().gap_2().flex_none();
        if let Some(reset) = reset {
            actions = actions.child(reset);
        }
        actions = actions.child(close).child(save);

        super::settings_style::form_footer(theme)
            .child(left)
            .child(actions)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn assert_call(action: &ShellAction, method: &'static str, expected: Vec<HostArg>) {
        match action {
            ShellAction::HostUiCall {
                method: actual,
                args,
            } => {
                assert_eq!(*actual, method);
                assert_eq!(args, &expected);
            }
            other => panic!("unexpected non-Host action: {other:?}"),
        }
    }

    fn row(key: &str, kind: &str, state: &str, value: &str) -> FolderTriStateField {
        FolderTriStateField {
            key: key.to_owned(),
            kind: kind.to_owned(),
            state: state.to_owned(),
            value: value.to_owned(),
            source_kind: "local-folder".to_owned(),
            selected: -1,
            ..FolderTriStateField::default()
        }
    }

    fn with_options(
        mut field: FolderTriStateField,
        options: &[&str],
        selected: i32,
    ) -> FolderTriStateField {
        field.options = options.iter().map(|option| (*option).to_owned()).collect();
        field.selected = selected;
        field
    }

    fn with_source(mut field: FolderTriStateField, kind: &str, param: &str) -> FolderTriStateField {
        field.source_kind = kind.to_owned();
        field.source_param = param.to_owned();
        field
    }

    fn with_swatches(mut field: FolderTriStateField, swatches: &[[u8; 3]]) -> FolderTriStateField {
        field.swatches = swatches.to_vec();
        field
    }

    fn field_mut<'a>(view: &'a mut FolderEditorView, key: &str) -> &'a mut FolderTriStateField {
        for field in view
            .appearance_fields
            .iter_mut()
            .chain(view.terminal_fields.iter_mut())
            .chain(view.logging_fields.iter_mut())
        {
            if field.key == key {
                return field;
            }
        }
        panic!("missing test field `{key}`");
    }

    /// Open Folder Editor view with the same shape the Host projects:
    /// Appearance (scheme + font choices, font size / fallback text),
    /// Terminal (scrollback rows), Logging (toggle, format choice, directory).
    fn open_view() -> FolderEditorView {
        FolderEditorView {
            visible: true,
            is_new: false,
            name_text: "Prod".to_owned(),
            path_text: "Root / Prod".to_owned(),
            status_text:
                "Editing defaults for `Prod`. Changes apply to terminals opened afterwards."
                    .to_owned(),
            status_kind_text: "folder-defaults-editing".to_owned(),
            status_param_1_text: "Prod".to_owned(),
            status_param_2_text: String::new(),
            appearance_fields: vec![
                with_swatches(
                    with_source(
                        with_options(
                            row(KEY_COLOR_SCHEME, "choice", "inherit", "gTerm Default"),
                            &["gTerm Default", "Solarized"],
                            0,
                        ),
                        "builtin",
                        "",
                    ),
                    &[[10, 20, 30], [200, 100, 50]],
                ),
                with_source(
                    with_options(
                        row(KEY_FONT_FAMILY, "choice", "inherit", "DejaVu Sans Mono"),
                        &["DejaVu Sans Mono", "Consolas"],
                        0,
                    ),
                    "builtin",
                    "",
                ),
                row(KEY_FONT_SIZE, "number", "explicit", "14"),
                row(KEY_BACKUP_FONT, "text", "explicit", ""),
            ],
            terminal_fields: vec![
                row(KEY_SCROLLBACK_LINES, "number", "explicit", "5000"),
                with_source(
                    row(KEY_SCROLLBACK_MAX_CELLS, "number", "inherit", "2000000"),
                    "global",
                    "",
                ),
            ],
            logging_fields: vec![
                with_source(
                    row(KEY_LOGGING_ENABLED, "toggle", "inherit", "off"),
                    "global",
                    "",
                ),
                with_source(
                    with_options(
                        row(KEY_LOGGING_FORMAT, "choice", "inherit", "raw"),
                        &["raw", "sanitized"],
                        0,
                    ),
                    "builtin",
                    "",
                ),
                row(KEY_LOGGING_DIRECTORY, "text", "explicit", "C:\\logs"),
            ],
            inherit_appearance: false,
            inherit_terminal: false,
            inherit_logging: false,
        }
    }

    fn intent(
        view: &FolderEditorView,
        state: &FolderEditorState,
        key: &str,
        key_char: Option<&str>,
    ) -> FolderKeyIntent {
        folder_key_intent(view, state, key, key_char, false, FolderKeyMods::default())
    }

    fn status_view(kind: &str, param_1: &str, param_2: &str, fallback: &str) -> FolderEditorView {
        let mut view = open_view();
        view.status_kind_text = kind.to_owned();
        view.status_param_1_text = param_1.to_owned();
        view.status_param_2_text = param_2.to_owned();
        view.status_text = fallback.to_owned();
        view
    }

    #[test]
    fn projection_maps_every_folder_editor_field_and_stays_empty_when_absent() {
        let empty = FolderEditorView::from_projection(&ShellProjection::default());
        assert!(!empty.visible);
        assert!(!empty.is_new);
        assert!(empty.name_text.is_empty());
        assert!(empty.path_text.is_empty());
        assert!(empty.status_text.is_empty());
        assert!(empty.status_kind_text.is_empty());
        assert!(empty.appearance_fields.is_empty());
        assert!(empty.terminal_fields.is_empty());
        assert!(empty.logging_fields.is_empty());
        assert_eq!(empty.all_fields().count(), 0);

        let projection = ShellProjection::from_value(serde_json::json!({
            "folder_editor_visible": true,
            "folder_editor_is_new": true,
            "folder_editor_name_text": "Prod",
            "folder_editor_path_text": "Root / Prod",
            "folder_editor_status_text": "Editing defaults for `Prod`.",
            "folder_editor_status_kind_text": "folder-defaults-editing",
            "folder_editor_status_param_1_text": "Prod",
            "folder_editor_status_param_2_text": "extra",
            "folder_editor_appearance_fields": [{
                "key": "appearance.color_scheme",
                "label": "Color scheme",
                "hint": "Named theme (built-in or user)",
                "kind": "choice",
                "state": "inherit",
                "value": "gTerm Default",
                "source_kind": "builtin",
                "source_param": "",
                "options": ["gTerm Default", "Solarized"],
                "selected": 0,
                "swatches": [[1, 2, 3], [4, 5, 6]]
            }],
            "folder_editor_terminal_fields": [
                {"key": "terminal.scrollback_lines", "kind": "number", "state": "explicit", "value": "5000"},
                {"key": "terminal.scrollback_max_cells", "kind": "number", "state": "inherit", "value": "2000000", "source_kind": "global"}
            ],
            "folder_editor_logging_fields": [
                {"key": "logging.enabled", "kind": "toggle", "state": "inherit", "value": "off"},
                {"key": "logging.format", "kind": "choice", "state": "inherit", "value": "raw", "options": ["raw", "sanitized"], "selected": 0}
            ],
            "unrelated_host_field": 42
        }))
        .expect("folder editor projection decodes");
        let view = FolderEditorView::from_projection(&projection);
        assert!(view.visible);
        assert!(view.is_new);
        assert_eq!(view.name_text, "Prod");
        assert_eq!(view.path_text, "Root / Prod");
        assert_eq!(view.status_text, "Editing defaults for `Prod`.");
        assert_eq!(view.status_kind_text, "folder-defaults-editing");
        assert_eq!(view.status_param_1_text, "Prod");
        assert_eq!(view.status_param_2_text, "extra");
        assert_eq!(view.appearance_fields.len(), 1);
        assert_eq!(view.terminal_fields.len(), 2);
        assert_eq!(view.logging_fields.len(), 2);
        let scheme = view.field(KEY_COLOR_SCHEME).unwrap();
        assert_eq!(scheme.label, "Color scheme");
        assert_eq!(scheme.hint, "Named theme (built-in or user)");
        assert!(scheme.is_choice());
        assert!(!scheme.is_explicit());
        assert_eq!(scheme.value, "gTerm Default");
        assert_eq!(scheme.options, ["gTerm Default", "Solarized"]);
        assert_eq!(scheme.selected, 0);
        assert_eq!(scheme.swatches, [[1, 2, 3], [4, 5, 6]]);
        assert_eq!(scheme.source_kind, "builtin");
        assert_eq!(scheme.source_param, "");
        assert_eq!(
            view.all_fields()
                .map(|row| row.key.as_str())
                .collect::<Vec<_>>(),
            [
                KEY_COLOR_SCHEME,
                KEY_SCROLLBACK_LINES,
                KEY_SCROLLBACK_MAX_CELLS,
                KEY_LOGGING_ENABLED,
                KEY_LOGGING_FORMAT,
            ]
        );
        // Row slices are tolerant: a projection with only one slice leaves
        // the others empty rather than reusing stale rows.
        let partial = ShellProjection::from_value(serde_json::json!({
            "folder_editor_visible": true,
            "folder_editor_terminal_fields": [{"key": "terminal.scrollback_lines", "kind": "number", "state": "inherit", "value": "1000"}]
        }))
        .unwrap();
        let partial = FolderEditorView::from_projection(&partial);
        assert!(!partial.is_new);
        assert!(partial.appearance_fields.is_empty());
        assert_eq!(partial.terminal_fields.len(), 1);
        assert!(partial.logging_fields.is_empty());
    }

    #[test]
    fn field_classification_and_display_values_follow_the_wire_shape() {
        let view = open_view();
        let scheme = view.field(KEY_COLOR_SCHEME).unwrap();
        assert!(scheme.is_choice());
        assert!(!scheme.is_toggle());
        assert!(!scheme.is_explicit());
        assert!(!scheme.accepts_text());
        assert_eq!(scheme.state_label(), "Inherit");
        assert_eq!(scheme.display_value(), "gTerm Default");
        assert_eq!(scheme.selected_option_label(), Some("gTerm Default"));
        let mut invalid = scheme.clone();
        invalid.selected = 99;
        assert_eq!(invalid.selected_option_label(), None);
        assert_eq!(invalid.display_value(), "gTerm Default");

        let size = view.field(KEY_FONT_SIZE).unwrap();
        assert!(size.accepts_text());
        assert!(size.is_explicit());
        assert_eq!(size.state_label(), "Explicit");
        assert_eq!(size.display_value(), "14");
        let toggle = view.field(KEY_LOGGING_ENABLED).unwrap();
        assert!(toggle.is_toggle());
        assert!(!toggle.is_choice());
        assert!(!toggle.accepts_text());
        // `hex` stays read-only in the Folder Editor (no Host row uses it
        // today, but the Slint reference treats it as non-text).
        let hex = row("custom.color", "hex", "explicit", "#ff00aa");
        assert!(!hex.accepts_text());
        assert!(!hex.is_choice());
        assert!(!hex.is_toggle());
        assert_eq!(folder_value_display(&hex), "#ff00aa");

        assert_eq!(
            folder_value_display(view.field(KEY_COLOR_SCHEME).unwrap()),
            "gTerm Default"
        );
        assert_eq!(
            folder_value_display(view.field(KEY_LOGGING_ENABLED).unwrap()),
            "已禁用"
        );
        let mut on = view.field(KEY_LOGGING_ENABLED).unwrap().clone();
        on.value = "on".to_owned();
        assert_eq!(folder_value_display(&on), "已启用");
        assert_eq!(
            folder_value_display(view.field(KEY_BACKUP_FONT).unwrap()),
            "—"
        );
    }

    #[test]
    fn labels_and_field_names_localize_with_host_fallbacks() {
        let view = open_view();
        assert_eq!(
            folder_field_label(view.field(KEY_SCROLLBACK_LINES).unwrap()),
            "回滚缓冲行数"
        );
        assert_eq!(
            folder_field_label(view.field(KEY_LOGGING_ENABLED).unwrap()),
            "会话日志"
        );
        let mut custom = row("x.custom", "text", "inherit", "");
        custom.label = "Custom label".to_owned();
        assert_eq!(folder_field_label(&custom), "Custom label");
        custom.label.clear();
        assert_eq!(folder_field_label(&custom), "x.custom");
        assert_eq!(
            folder_field_name(KEY_SCROLLBACK_MAX_CELLS),
            "回滚缓冲内存上限"
        );
        assert_eq!(folder_field_name("x.custom"), "x.custom");
    }

    #[test]
    fn status_display_localizes_every_folder_defaults_kind_and_falls_back() {
        let editing = status_view("folder-defaults-editing", "Prod", "", "fallback");
        assert_eq!(folder_status_display(&editing), "正在编辑 `Prod`。");
        let reset = status_view("folder-defaults-reset", "", "", "fallback");
        assert_eq!(folder_status_display(&reset), "已清除覆盖项。");
        let unknown_scheme =
            status_view("folder-defaults-unknown-scheme", "ghost", "msg", "fallback");
        assert_eq!(folder_status_display(&unknown_scheme), "未知配色方案。");
        let not_number = status_view(
            "folder-defaults-not-number",
            KEY_SCROLLBACK_LINES,
            "msg",
            "fallback",
        );
        assert_eq!(
            folder_status_display(&not_number),
            "回滚缓冲行数 必须为整数。"
        );
        let out_of_range = status_view(
            "folder-defaults-out-of-range",
            KEY_SCROLLBACK_MAX_CELLS,
            "0 and 5000000",
            "fallback",
        );
        let display = folder_status_display(&out_of_range);
        assert!(display.contains("回滚缓冲内存上限"), "{display}");
        assert!(display.contains("0 and 5000000"), "{display}");
        let invalid = status_view(
            "folder-defaults-invalid-field",
            KEY_SCROLLBACK_LINES,
            "value must be a number",
            "fallback",
        );
        assert_eq!(
            folder_status_display(&invalid),
            "回滚缓冲行数：value must be a number"
        );
        let toggle = status_view(
            "folder-defaults-logging-toggle-invalid",
            "maybe",
            "",
            "fallback",
        );
        assert_eq!(folder_status_display(&toggle), "会话日志值无效。");
        let format = status_view("folder-defaults-logging-format-invalid", "", "", "fallback");
        assert_eq!(folder_status_display(&format), "日志格式无效。");
        let saved_detail = status_view("folder-defaults-saved-detail", "Prod", "", "fallback");
        assert_eq!(
            folder_status_display(&saved_detail),
            "已保存 `Prod` 的默认值。"
        );
        let saved = status_view("folder-defaults-saved", "Prod", "", "fallback");
        assert_eq!(folder_status_display(&saved), "已保存 `Prod` 的默认值。");
        let opened = status_view("folder-defaults-opened", "Prod", "", "fallback");
        assert_eq!(folder_status_display(&opened), "正在编辑 `Prod`。");
        // Unknown / empty kinds fall back to the Host English status text.
        let unknown = status_view("folder-defaults-other", "x", "y", "Host fallback text");
        assert_eq!(folder_status_display(&unknown), "Host fallback text");
        let empty = status_view("", "", "", "");
        assert_eq!(folder_status_display(&empty), "");
        let only_text = status_view("", "", "", "worker detail");
        assert_eq!(folder_status_display(&only_text), "worker detail");

        for kind in [
            "folder-defaults-unknown-scheme",
            "folder-defaults-not-number",
            "folder-defaults-out-of-range",
            "folder-defaults-invalid-field",
            "folder-defaults-logging-toggle-invalid",
            "folder-defaults-logging-format-invalid",
        ] {
            assert!(folder_status_is_error(kind), "{kind} is an error");
        }
        for kind in [
            "folder-defaults-editing",
            "folder-defaults-reset",
            "folder-defaults-saved",
            "folder-defaults-opened",
            "folder-defaults-saved-detail",
            "",
        ] {
            assert!(!folder_status_is_error(kind), "{kind} is not an error");
        }
    }

    #[test]
    fn action_payloads_use_exact_host_methods_and_argument_types() {
        assert_call(
            &folder_toggle_action(KEY_LOGGING_ENABLED),
            "folder_editor_field_toggled",
            vec![HostArg::Str(KEY_LOGGING_ENABLED.to_owned())],
        );
        assert_call(
            &folder_text_action(KEY_FONT_SIZE, "16"),
            "update_folder_editor_field",
            vec![
                HostArg::Str(KEY_FONT_SIZE.to_owned()),
                HostArg::Str("16".to_owned()),
            ],
        );
        assert_call(
            &folder_text_action(KEY_LOGGING_DIRECTORY, ""),
            "update_folder_editor_field",
            vec![
                HostArg::Str(KEY_LOGGING_DIRECTORY.to_owned()),
                HostArg::Str(String::new()),
            ],
        );
        assert_call(
            &folder_reset_all_action(),
            "reset_all_folder_editor",
            vec![],
        );
        assert_call(&folder_save_action(), "save_folder_editor", vec![]);
        assert_call(&folder_close_action(), "close_folder_editor", vec![]);
        // The index of a select call is a JSON integer, not a string.
        assert_call(
            &folder_select_action(KEY_LOGGING_FORMAT, 1),
            "folder_editor_field_selected",
            vec![HostArg::Str(KEY_LOGGING_FORMAT.to_owned()), HostArg::Int(1)],
        );
    }

    #[test]
    fn tri_state_actions_follow_host_semantics_and_never_send_display_names_as_ids() {
        let view = open_view();
        let scheme = view.field(KEY_COLOR_SCHEME).unwrap();
        // Inherited choice row -> Explicit must select the Host-projected
        // option index, never send the inherited display name as an id.
        assert_call(
            &folder_field_state_action(scheme, FolderFieldState::Explicit).unwrap(),
            "folder_editor_field_selected",
            vec![HostArg::Str(KEY_COLOR_SCHEME.to_owned()), HostArg::Int(0)],
        );
        assert!(folder_field_state_action(scheme, FolderFieldState::Inherit).is_none());
        assert!(folder_field_state_action(scheme, FolderFieldState::Reset).is_none());

        let mut explicit_scheme = scheme.clone();
        explicit_scheme.state = "explicit".to_owned();
        explicit_scheme.selected = 1;
        assert_call(
            &folder_field_state_action(&explicit_scheme, FolderFieldState::Inherit).unwrap(),
            "apply_folder_editor_field_action",
            vec![
                HostArg::Str(KEY_COLOR_SCHEME.to_owned()),
                HostArg::Str("inherit".to_owned()),
            ],
        );
        assert_call(
            &folder_field_state_action(&explicit_scheme, FolderFieldState::Reset).unwrap(),
            "apply_folder_editor_field_action",
            vec![
                HostArg::Str(KEY_COLOR_SCHEME.to_owned()),
                HostArg::Str("reset".to_owned()),
            ],
        );
        assert!(folder_field_state_action(&explicit_scheme, FolderFieldState::Explicit).is_none());

        // Invalid / missing selection falls back to the first option; no
        // options at all is a no-op rather than a generic explicit write.
        let mut invalid_selection = scheme.clone();
        invalid_selection.selected = -1;
        assert_call(
            &folder_field_state_action(&invalid_selection, FolderFieldState::Explicit).unwrap(),
            "folder_editor_field_selected",
            vec![HostArg::Str(KEY_COLOR_SCHEME.to_owned()), HostArg::Int(0)],
        );
        let mut no_options = scheme.clone();
        no_options.options.clear();
        no_options.selected = -1;
        assert!(folder_field_state_action(&no_options, FolderFieldState::Explicit).is_none());
        let mut format_selected = view.field(KEY_LOGGING_FORMAT).unwrap().clone();
        format_selected.selected = 1;
        assert_call(
            &folder_field_state_action(&format_selected, FolderFieldState::Explicit).unwrap(),
            "folder_editor_field_selected",
            vec![HostArg::Str(KEY_LOGGING_FORMAT.to_owned()), HostArg::Int(1)],
        );

        // Toggle / text rows use the generic action ids.
        let toggle = view.field(KEY_LOGGING_ENABLED).unwrap();
        assert_call(
            &folder_field_state_action(toggle, FolderFieldState::Explicit).unwrap(),
            "apply_folder_editor_field_action",
            vec![
                HostArg::Str(KEY_LOGGING_ENABLED.to_owned()),
                HostArg::Str("explicit".to_owned()),
            ],
        );
        let number = view.field(KEY_SCROLLBACK_MAX_CELLS).unwrap();
        assert_call(
            &folder_field_state_action(number, FolderFieldState::Explicit).unwrap(),
            "apply_folder_editor_field_action",
            vec![
                HostArg::Str(KEY_SCROLLBACK_MAX_CELLS.to_owned()),
                HostArg::Str("explicit".to_owned()),
            ],
        );
        let size = view.field(KEY_FONT_SIZE).unwrap();
        assert_call(
            &folder_field_state_action(size, FolderFieldState::Inherit).unwrap(),
            "apply_folder_editor_field_action",
            vec![
                HostArg::Str(KEY_FONT_SIZE.to_owned()),
                HostArg::Str("inherit".to_owned()),
            ],
        );
        assert_call(
            &folder_field_state_action(size, FolderFieldState::Reset).unwrap(),
            "apply_folder_editor_field_action",
            vec![
                HostArg::Str(KEY_FONT_SIZE.to_owned()),
                HostArg::Str("reset".to_owned()),
            ],
        );
        assert!(folder_field_state_action(size, FolderFieldState::Explicit).is_none());
    }

    #[test]
    fn focusables_walk_rows_then_buttons_and_tab_wraps() {
        let view = open_view();
        let focusables = folder_focusables(&view);
        assert_eq!(
            focusables,
            vec![
                FolderFocus::Row(KEY_COLOR_SCHEME.to_owned()),
                FolderFocus::Row(KEY_FONT_FAMILY.to_owned()),
                FolderFocus::Row(KEY_FONT_SIZE.to_owned()),
                FolderFocus::Row(KEY_BACKUP_FONT.to_owned()),
                FolderFocus::Row(KEY_SCROLLBACK_LINES.to_owned()),
                FolderFocus::Row(KEY_SCROLLBACK_MAX_CELLS.to_owned()),
                FolderFocus::Row(KEY_LOGGING_ENABLED.to_owned()),
                FolderFocus::Row(KEY_LOGGING_FORMAT.to_owned()),
                FolderFocus::Row(KEY_LOGGING_DIRECTORY.to_owned()),
                FolderFocus::SessionDefaults("ssh".to_owned()),
                FolderFocus::SessionDefaults("telnet".to_owned()),
                FolderFocus::SessionDefaults("serial".to_owned()),
                FolderFocus::ResetAll,
                FolderFocus::Close,
                FolderFocus::Save,
            ]
        );
        // Opening starts on the first row; tab wraps rows → buttons → rows.
        assert_eq!(
            folder_next_focus(&view, &FolderFocus::None, true),
            Some(FolderFocus::Row(KEY_COLOR_SCHEME.to_owned()))
        );
        assert_eq!(
            folder_next_focus(&view, &FolderFocus::None, false),
            Some(FolderFocus::Save)
        );
        assert_eq!(
            folder_next_focus(&view, &FolderFocus::Save, true),
            Some(FolderFocus::Row(KEY_COLOR_SCHEME.to_owned()))
        );
        assert_eq!(
            folder_next_focus(&view, &FolderFocus::ResetAll, false),
            Some(FolderFocus::SessionDefaults("serial".to_owned()))
        );
        assert_eq!(
            folder_next_focus(
                &view,
                &FolderFocus::SessionDefaults("ssh".to_owned()),
                false
            ),
            Some(FolderFocus::Row(KEY_LOGGING_DIRECTORY.to_owned()))
        );
        assert_eq!(
            folder_next_focus(
                &view,
                &FolderFocus::SessionDefaults("serial".to_owned()),
                true
            ),
            Some(FolderFocus::ResetAll)
        );
        assert_eq!(
            folder_next_focus(&view, &FolderFocus::ResetAll, true),
            Some(FolderFocus::Close)
        );
        assert_eq!(
            folder_next_focus(&view, &FolderFocus::Close, true),
            Some(FolderFocus::Save)
        );

        // An empty projection still exposes the three buttons (plus the
        // Session defaults entries in edit mode).
        let empty = FolderEditorView {
            visible: true,
            ..FolderEditorView::default()
        };
        assert_eq!(
            folder_focusables(&empty),
            vec![
                FolderFocus::SessionDefaults("ssh".to_owned()),
                FolderFocus::SessionDefaults("telnet".to_owned()),
                FolderFocus::SessionDefaults("serial".to_owned()),
                FolderFocus::ResetAll,
                FolderFocus::Close,
                FolderFocus::Save,
            ]
        );
        assert_eq!(
            folder_next_focus(&empty, &FolderFocus::None, true),
            Some(FolderFocus::SessionDefaults("ssh".to_owned()))
        );

        // Only explicit text / number rows are editable text targets.
        assert!(folder_focus_is_text(
            &view,
            &FolderFocus::Row(KEY_FONT_SIZE.to_owned())
        ));
        assert!(folder_focus_is_text(
            &view,
            &FolderFocus::Row(KEY_BACKUP_FONT.to_owned())
        ));
        assert!(!folder_focus_is_text(
            &view,
            &FolderFocus::Row(KEY_COLOR_SCHEME.to_owned())
        ));
        assert!(!folder_focus_is_text(
            &view,
            &FolderFocus::Row(KEY_LOGGING_ENABLED.to_owned())
        ));
        assert!(!folder_focus_is_text(&view, &FolderFocus::Save));
        assert!(!folder_focus_is_text(
            &view,
            &FolderFocus::SessionDefaults("ssh".to_owned())
        ));
        let mut inherited = view.clone();
        inherited.inherit_appearance = true;
        field_mut(&mut inherited, KEY_FONT_SIZE).state = "inherit".to_owned();
        assert!(!folder_focus_is_text(
            &inherited,
            &FolderFocus::Row(KEY_FONT_SIZE.to_owned())
        ));
    }

    #[test]
    fn key_intent_covers_tab_arrows_space_typing_paste_and_pending() {
        let view = open_view();
        let mut state = FolderEditorState::default();
        state.sync(&view);
        assert_eq!(state.focus, FolderFocus::Row(KEY_COLOR_SCHEME.to_owned()));

        // Choice rows use the dropdown picker: arrows navigate the rows,
        // Space / Enter open the picker, Left / Right do nothing.
        assert_eq!(intent(&view, &state, "left", None), FolderKeyIntent::Ignore);
        assert_eq!(
            intent(&view, &state, "arrowup", None),
            FolderKeyIntent::FocusPrev
        );
        assert_eq!(
            intent(&view, &state, "right", None),
            FolderKeyIntent::Ignore
        );
        assert_eq!(
            intent(&view, &state, "arrowdown", None),
            FolderKeyIntent::FocusNext
        );
        assert_eq!(
            intent(&view, &state, "space", Some(" ")),
            FolderKeyIntent::PickerOpen
        );
        assert_eq!(
            intent(&view, &state, "enter", None),
            FolderKeyIntent::PickerOpen
        );
        assert_eq!(
            intent(&view, &state, "escape", None),
            FolderKeyIntent::CloseRequest
        );
        assert_eq!(
            intent(&view, &state, "tab", None),
            FolderKeyIntent::FocusNext
        );
        assert_eq!(
            folder_key_intent(
                &view,
                &state,
                "tab",
                None,
                false,
                FolderKeyMods {
                    shift: true,
                    ..FolderKeyMods::default()
                }
            ),
            FolderKeyIntent::FocusPrev
        );
        assert_eq!(
            intent(&view, &state, "a", Some("a")),
            FolderKeyIntent::Ignore
        );
        // Ctrl+V only pastes into an editable text row; Ctrl+Q etc. are
        // swallowed, not forwarded to the app / terminal.
        assert_eq!(
            folder_key_intent(
                &view,
                &state,
                "v",
                None,
                false,
                FolderKeyMods {
                    control: true,
                    ..FolderKeyMods::default()
                }
            ),
            FolderKeyIntent::Ignore
        );
        assert_eq!(
            folder_key_intent(
                &view,
                &state,
                "q",
                None,
                false,
                FolderKeyMods {
                    control: true,
                    ..FolderKeyMods::default()
                }
            ),
            FolderKeyIntent::Ignore
        );

        // Logging format uses the same choice dropdown as scheme / font:
        // Left / Right do nothing, Up / Down move focus and Space / Enter open
        // the picker.
        state.focus = FolderFocus::Row(KEY_LOGGING_FORMAT.to_owned());
        assert_eq!(intent(&view, &state, "left", None), FolderKeyIntent::Ignore);
        assert_eq!(
            intent(&view, &state, "arrowup", None),
            FolderKeyIntent::FocusPrev
        );
        assert_eq!(
            intent(&view, &state, "right", None),
            FolderKeyIntent::Ignore
        );
        assert_eq!(
            intent(&view, &state, "arrowdown", None),
            FolderKeyIntent::FocusNext
        );
        assert_eq!(
            intent(&view, &state, "space", Some(" ")),
            FolderKeyIntent::PickerOpen
        );
        assert_eq!(
            intent(&view, &state, "enter", None),
            FolderKeyIntent::PickerOpen
        );

        // Explicit number row: typing, space, backspace, arrows and paste.
        state.focus = FolderFocus::Row(KEY_FONT_SIZE.to_owned());
        assert_eq!(
            intent(&view, &state, "7", Some("7")),
            FolderKeyIntent::Append("7".to_owned())
        );
        assert_eq!(
            intent(&view, &state, "space", Some(" ")),
            FolderKeyIntent::Append(" ".to_owned())
        );
        assert_eq!(
            intent(&view, &state, "backspace", None),
            FolderKeyIntent::Backspace
        );
        assert_eq!(
            intent(&view, &state, "up", None),
            FolderKeyIntent::FocusPrev
        );
        assert_eq!(
            intent(&view, &state, "down", None),
            FolderKeyIntent::FocusNext
        );
        assert_eq!(
            folder_key_intent(
                &view,
                &state,
                "v",
                None,
                false,
                FolderKeyMods {
                    control: true,
                    ..FolderKeyMods::default()
                }
            ),
            FolderKeyIntent::Paste
        );
        assert_eq!(
            folder_key_intent(
                &view,
                &state,
                "c",
                None,
                false,
                FolderKeyMods {
                    control: true,
                    ..FolderKeyMods::default()
                }
            ),
            FolderKeyIntent::CopySelection
        );
        // Other command chords stay swallowed on a text row.
        assert_eq!(
            folder_key_intent(
                &view,
                &state,
                "b",
                None,
                false,
                FolderKeyMods {
                    control: true,
                    ..FolderKeyMods::default()
                }
            ),
            FolderKeyIntent::Ignore
        );

        // Toggle row: Space flips logging, arrows move focus, text is ignored.
        state.focus = FolderFocus::Row(KEY_LOGGING_ENABLED.to_owned());
        assert_eq!(
            intent(&view, &state, "space", Some(" ")),
            FolderKeyIntent::ToggleRow
        );
        assert_eq!(
            intent(&view, &state, "up", None),
            FolderKeyIntent::FocusPrev
        );
        assert_eq!(
            intent(&view, &state, "down", None),
            FolderKeyIntent::FocusNext
        );
        assert_eq!(
            intent(&view, &state, "x", Some("x")),
            FolderKeyIntent::Ignore
        );

        // Inherited text row is read-only: no typing / space / backspace.
        let mut inherited = view.clone();
        inherited.inherit_appearance = true;
        field_mut(&mut inherited, KEY_BACKUP_FONT).state = "inherit".to_owned();
        state.focus = FolderFocus::Row(KEY_BACKUP_FONT.to_owned());
        assert_eq!(
            intent(&inherited, &state, "a", Some("a")),
            FolderKeyIntent::Ignore
        );
        assert_eq!(
            intent(&inherited, &state, "space", Some(" ")),
            FolderKeyIntent::Ignore
        );
        assert_eq!(
            intent(&inherited, &state, "backspace", None),
            FolderKeyIntent::Ignore
        );
        assert_eq!(
            intent(&inherited, &state, "up", None),
            FolderKeyIntent::FocusPrev
        );
        assert_eq!(
            intent(&inherited, &state, "down", None),
            FolderKeyIntent::FocusNext
        );

        // While a save is pending every key is swallowed (including Esc).
        state.save_pending = true;
        for (key, key_char) in [
            ("escape", None),
            ("enter", None),
            ("tab", None),
            ("space", Some(" ")),
            ("a", Some("a")),
            ("backspace", None),
        ] {
            assert_eq!(
                intent(&view, &state, key, key_char),
                FolderKeyIntent::Ignore,
                "pending save must swallow `{key}`"
            );
        }
    }

    #[test]
    fn key_intent_buttons_never_trigger_reset_on_enter() {
        let view = open_view();
        let mut state = FolderEditorState::default();
        state.sync(&view);
        state.focus = FolderFocus::ResetAll;
        assert_eq!(
            intent(&view, &state, "enter", None),
            FolderKeyIntent::Ignore
        );
        assert_eq!(
            intent(&view, &state, "space", Some(" ")),
            FolderKeyIntent::ResetAll
        );
        assert_eq!(
            intent(&view, &state, "escape", None),
            FolderKeyIntent::CloseRequest
        );
        assert_eq!(
            intent(&view, &state, "tab", None),
            FolderKeyIntent::FocusNext
        );
        state.focus = FolderFocus::Close;
        assert_eq!(
            intent(&view, &state, "enter", None),
            FolderKeyIntent::CloseRequest
        );
        assert_eq!(
            intent(&view, &state, "space", Some(" ")),
            FolderKeyIntent::CloseRequest
        );
        state.focus = FolderFocus::Save;
        assert_eq!(intent(&view, &state, "enter", None), FolderKeyIntent::Save);
        assert_eq!(
            intent(&view, &state, "space", Some(" ")),
            FolderKeyIntent::Save
        );
    }

    #[test]
    fn key_intent_dead_keys_and_altgr_follow_the_shared_policy() {
        let view = open_view();
        let mut state = FolderEditorState::default();
        state.sync(&view);
        state.focus = FolderFocus::Row(KEY_BACKUP_FONT.to_owned());
        // Dead key / compose start: swallowed, never typed literally.
        assert_eq!(
            folder_key_intent(
                &view,
                &state,
                "^",
                Some("^"),
                true,
                FolderKeyMods::default()
            ),
            FolderKeyIntent::Ignore
        );
        assert_eq!(
            folder_key_intent(
                &view,
                &state,
                "e",
                Some("é"),
                true,
                FolderKeyMods::default()
            ),
            FolderKeyIntent::Ignore
        );
        // AltGr (Ctrl+Alt) prefers the produced character.
        assert_eq!(
            folder_key_intent(
                &view,
                &state,
                "^",
                Some("^"),
                true,
                FolderKeyMods {
                    control: true,
                    alt: true,
                    ..FolderKeyMods::default()
                }
            ),
            FolderKeyIntent::Append("^".to_owned())
        );
    }

    #[test]
    fn append_and_backspace_only_edit_explicit_text_rows_with_full_value_actions() {
        let view = open_view();
        let mut state = FolderEditorState::default();
        state.sync(&view);

        // Explicit number row: digits only, capped at 9 chars, full value
        // sent through `update_folder_editor_field`.
        state.focus = FolderFocus::Row(KEY_FONT_SIZE.to_owned());
        assert_eq!(state.text_value(&view, KEY_FONT_SIZE), "14");
        assert!(state.append_to_focus(&view, "0"));
        assert_eq!(state.text_value(&view, KEY_FONT_SIZE), "140");
        assert!(!state.append_to_focus(&view, "abc xyz"));
        assert_eq!(state.text_value(&view, KEY_FONT_SIZE), "140");
        assert!(state.append_to_focus(&view, "123456789"));
        assert_eq!(state.text_value(&view, KEY_FONT_SIZE), "140123456");
        assert!(!state.append_to_focus(&view, "9"));
        let action = state.focus_edit_action(&view).expect("draft update action");
        assert_call(
            &action,
            "update_folder_editor_field",
            vec![
                HostArg::Str(KEY_FONT_SIZE.to_owned()),
                HostArg::Str("140123456".to_owned()),
            ],
        );
        assert!(state.backspace_focus(&view));
        assert_eq!(state.text_value(&view, KEY_FONT_SIZE), "14012345");
        let action = state.focus_edit_action(&view).expect("draft update action");
        assert_call(
            &action,
            "update_folder_editor_field",
            vec![
                HostArg::Str(KEY_FONT_SIZE.to_owned()),
                HostArg::Str("14012345".to_owned()),
            ],
        );

        // Explicit text row: spaces kept, control characters filtered.
        state.focus = FolderFocus::Row(KEY_LOGGING_DIRECTORY.to_owned());
        assert!(state.append_to_focus(&view, " /new\nline\t"));
        assert_eq!(
            state.text_value(&view, KEY_LOGGING_DIRECTORY),
            "C:\\logs /newline"
        );

        // Inherited row is read-only.
        let mut inherited = view.clone();
        field_mut(&mut inherited, KEY_SCROLLBACK_MAX_CELLS).state = "inherit".to_owned();
        state.focus = FolderFocus::Row(KEY_SCROLLBACK_MAX_CELLS.to_owned());
        assert!(!state.append_to_focus(&inherited, "5"));
        assert!(state.focus_edit_action(&inherited).is_none());
        assert!(!state.backspace_focus(&inherited));
        assert_eq!(
            state.text_value(&inherited, KEY_SCROLLBACK_MAX_CELLS),
            "2000000"
        );

        // Choice / toggle / button rows never accept text edits.
        for focus in [
            FolderFocus::Row(KEY_COLOR_SCHEME.to_owned()),
            FolderFocus::Row(KEY_LOGGING_ENABLED.to_owned()),
            FolderFocus::ResetAll,
            FolderFocus::Save,
            FolderFocus::None,
        ] {
            state.focus = focus;
            assert!(!state.append_to_focus(&view, "x"));
            assert!(!state.backspace_focus(&view));
            assert!(state.focus_edit_action(&view).is_none());
        }

        // Backspace on an empty explicit field initializes an empty draft and
        // reports no change (nothing to send).
        state.focus = FolderFocus::Row(KEY_BACKUP_FONT.to_owned());
        state.text_draft = None;
        assert!(!state.backspace_focus(&view));
        assert_eq!(state.text_value(&view, KEY_BACKUP_FONT), "");
        assert!(state.focus_edit_action(&view).is_some());
    }

    #[test]
    fn sync_initializes_focus_keeps_draft_while_open_and_clears_on_close() {
        let view = open_view();
        let mut state = FolderEditorState::default();
        state.sync(&view);
        assert_eq!(state.focus, FolderFocus::Row(KEY_COLOR_SCHEME.to_owned()));
        assert!(state.text_draft.is_none());
        assert!(!state.save_pending);

        // Typing into an explicit text row keeps the local draft while open:
        // a late echo of an older Host value must not roll back the input.
        state.focus = FolderFocus::Row(KEY_FONT_SIZE.to_owned());
        assert!(state.append_to_focus(&view, "5"));
        let mut stale_echo = view.clone();
        field_mut(&mut stale_echo, KEY_FONT_SIZE).value = "14".to_owned();
        state.sync(&stale_echo);
        assert_eq!(state.text_value(&stale_echo, KEY_FONT_SIZE), "145");
        assert_eq!(state.focus, FolderFocus::Row(KEY_FONT_SIZE.to_owned()));
        // Host echoes the new value: still the same local draft.
        let mut echo = view.clone();
        field_mut(&mut echo, KEY_FONT_SIZE).value = "145".to_owned();
        state.sync(&echo);
        assert_eq!(state.text_value(&echo, KEY_FONT_SIZE), "145");

        // Host flips the row to Inherit (e.g. a reset): the draft is dropped
        // and the Host-resolved value is shown again.
        let mut reset = view.clone();
        reset.inherit_appearance = true;
        field_mut(&mut reset, KEY_FONT_SIZE).state = "inherit".to_owned();
        field_mut(&mut reset, KEY_FONT_SIZE).value = "12".to_owned();
        state.sync(&reset);
        assert!(state.text_draft.is_none());
        assert_eq!(state.text_value(&reset, KEY_FONT_SIZE), "12");
        assert_eq!(state.focus, FolderFocus::Row(KEY_FONT_SIZE.to_owned()));

        // A focused row hidden by a new projection returns focus to the first
        // focusable control instead of editing an invisible row.
        state.focus = FolderFocus::Row(KEY_LOGGING_DIRECTORY.to_owned());
        let mut cleared = view.clone();
        cleared.logging_fields.clear();
        state.sync(&cleared);
        assert_eq!(state.focus, FolderFocus::Row(KEY_COLOR_SCHEME.to_owned()));

        // Retargeting the modal to another folder reinitializes focus / draft
        // and drops transient pending / error state.
        state.focus = FolderFocus::Row(KEY_FONT_SIZE.to_owned());
        assert!(state.append_to_focus(&view, "9"));
        state.save_pending = true;
        state.save_error = Some("old".to_owned());
        let mut other = view.clone();
        other.name_text = "Ops".to_owned();
        other.path_text = "Root / Ops".to_owned();
        state.sync(&other);
        assert_eq!(state.focus, FolderFocus::Row(KEY_COLOR_SCHEME.to_owned()));
        assert!(state.text_draft.is_none());
        assert!(!state.save_pending);
        assert!(state.save_error.is_none());

        // Closing clears every local buffer / transient flag.
        state.focus = FolderFocus::Row(KEY_FONT_SIZE.to_owned());
        assert!(state.append_to_focus(&other, "1"));
        state.save_error = Some("failed".to_owned());
        let closed = FolderEditorView {
            visible: false,
            ..view.clone()
        };
        state.sync(&closed);
        assert_eq!(state.focus, FolderFocus::None);
        assert!(state.text_draft.is_none());
        assert!(state.save_error.is_none());
        assert!(!state.save_pending);
        assert_eq!(state.text_value(&view, KEY_FONT_SIZE), "14");
        // Reopening after close starts fresh on the first row.
        state.sync(&view);
        assert_eq!(state.focus, FolderFocus::Row(KEY_COLOR_SCHEME.to_owned()));
        assert!(state.text_draft.is_none());
    }

    #[test]
    fn open_picker_reconciles_highlight_with_changed_projection_options() {
        let view = open_view();
        let mut state = FolderEditorState::default();
        state.sync(&view);
        let open_picker =
            |key: &str, query: &str, highlight: usize, selected: i32| FolderThemePicker {
                key: key.to_owned(),
                query: query.to_owned(),
                highlight,
                selected,
                anchor_x: 0.0,
                anchor_y: 0.0,
                viewport_width: 900.0,
                viewport_height: 700.0,
                scroll: ScrollHandle::new(),
            };

        // A still-valid local highlight survives an unchanged projection.
        state.theme_picker = Some(open_picker(KEY_LOGGING_FORMAT, "", 1, 0));
        state.sync(&view);
        assert_eq!(
            state.theme_picker.as_ref().map(|picker| picker.highlight),
            Some(1)
        );

        // When the Host shrinks the option list, an out-of-range highlight is
        // re-anchored on the Host-selected option instead of leaving Enter a
        // no-op.
        let mut shrunk = view.clone();
        let format = field_mut(&mut shrunk, KEY_LOGGING_FORMAT);
        format.options = vec!["raw".to_owned()];
        format.selected = 0;
        state.sync(&shrunk);
        let picker = state.theme_picker.as_ref().expect("picker stays open");
        assert_eq!(picker.key, KEY_LOGGING_FORMAT);
        assert_eq!(picker.highlight, 0);
        assert!(picker.query.is_empty());

        // Empty Host options close the local picker instead of leaving an
        // unusable popup open.
        let mut empty = shrunk.clone();
        field_mut(&mut empty, KEY_LOGGING_FORMAT).options.clear();
        state.sync(&empty);
        assert!(state.theme_picker.is_none());

        // A moved Host selection re-anchors the highlight on the newly
        // selected option even though the old highlight position is in range.
        state.theme_picker = Some(open_picker(KEY_LOGGING_FORMAT, "", 0, 0));
        let mut moved_selection = view.clone();
        field_mut(&mut moved_selection, KEY_LOGGING_FORMAT).selected = 1;
        state.sync(&moved_selection);
        let picker = state.theme_picker.as_ref().expect("picker stays open");
        assert_eq!(picker.highlight, 1);
        assert_eq!(picker.selected, 1);

        // Font search: a changed option list that no longer matches the local
        // query clears the stale filter and re-anchors on the Host-selected
        // row so the open list is usable again.
        state.theme_picker = Some(open_picker(KEY_FONT_FAMILY, "cons", 0, 0));
        let mut changed_fonts = view.clone();
        let font = field_mut(&mut changed_fonts, KEY_FONT_FAMILY);
        font.options = vec!["DejaVu Sans Mono".to_owned(), "Menlo".to_owned()];
        font.selected = 0;
        state.sync(&changed_fonts);
        let picker = state.theme_picker.as_ref().expect("picker stays open");
        assert_eq!(picker.key, KEY_FONT_FAMILY);
        assert!(picker.query.is_empty());
        assert_eq!(picker.highlight, 0);
    }

    #[test]
    fn save_pending_resolves_from_projection_status_worker_error_and_timeout() {
        let view = open_view();
        let baseline = "Ready";
        let t0 = Instant::now();
        let mut state = FolderEditorState::default();
        state.sync(&view);
        state.begin_save(&view, baseline, t0);
        assert!(state.save_pending);
        assert!(state.save_error.is_none());

        // An unrelated fresh status text is not this call's failure, and the
        // stale baseline text never fails it either.
        state.observe_status(
            "Opened folder defaults for `Prod`.",
            t0 + Duration::from_millis(500),
        );
        assert!(state.save_pending);
        state.observe_status(baseline, t0 + Duration::from_millis(1000));
        assert!(state.save_pending);
        state.observe_status("save_other_call: boom", t0 + Duration::from_millis(1200));
        assert!(state.save_pending);
        // Timeout fails closed with the generic message; modal stays open
        // because the projection still reports visible.
        state.observe_status(baseline, t0 + FOLDER_SAVE_TIMEOUT);
        assert!(!state.save_pending);
        assert_eq!(
            state.save_error.as_deref(),
            Some(FOLDER_SAVE_TIMEOUT_MESSAGE)
        );

        // Fresh worker error (`save_folder_editor: <detail>`) fails at once.
        state.begin_save(&view, baseline, t0);
        assert!(state.save_error.is_none());
        state.observe_status(
            "save_folder_editor: disk full",
            t0 + Duration::from_millis(100),
        );
        assert!(!state.save_pending);
        assert_eq!(
            state.save_error.as_deref(),
            Some("Could not save the folder defaults: disk full")
        );
        // Prefix without detail falls back to the generic message.
        state.begin_save(&view, baseline, t0);
        state.observe_status("save_folder_editor:", t0 + Duration::from_millis(50));
        assert!(!state.save_pending);
        assert_eq!(
            state.save_error.as_deref(),
            Some(FOLDER_SAVE_TIMEOUT_MESSAGE)
        );

        // Host validation error: the projection stays visible but changes
        // `folder_editor_status_*`; the next sync releases the pending guard
        // with no transport error, and the footer renders the Host template.
        state.begin_save(&view, baseline, t0);
        let mut invalid = view.clone();
        invalid.status_kind_text = "folder-defaults-not-number".to_owned();
        invalid.status_param_1_text = KEY_SCROLLBACK_LINES.to_owned();
        invalid.status_text = "terminal.scrollback_lines: value must be a number".to_owned();
        state.sync(&invalid);
        assert!(!state.save_pending);
        assert!(state.save_error.is_none());
        assert_eq!(folder_status_display(&invalid), "回滚缓冲行数 必须为整数。");
        assert!(folder_status_is_error(invalid.status_kind_text.trim()));

        // A projection that changed before the save (baseline signature) does
        // not release the pending guard.
        state.begin_save(&invalid, baseline, t0);
        state.sync(&invalid);
        assert!(state.save_pending);
        // Success: Host closes the modal; the next sync clears pending + error.
        let closed = FolderEditorView {
            visible: false,
            ..view.clone()
        };
        state.sync(&closed);
        assert!(!state.save_pending);
        assert!(state.save_error.is_none());
        assert_eq!(state.focus, FolderFocus::None);
        assert!(state.text_draft.is_none());
    }

    #[test]
    fn save_error_display_localizes_prefix_and_timeout_but_keeps_host_detail() {
        assert_eq!(
            folder_save_error_display("Could not save the folder defaults: disk full"),
            "无法保存文件夹默认值：disk full"
        );
        assert_eq!(
            folder_save_error_display(FOLDER_SAVE_TIMEOUT_MESSAGE),
            "保存未完成。请检查字段后重试。"
        );
        // Unrelated worker text is shown verbatim (no invented translation).
        assert_eq!(folder_save_error_display("weird failure"), "weird failure");
    }

    #[test]
    fn dialog_label_title_and_local_tr_fallbacks_keep_host_data() {
        let view = open_view();
        assert_eq!(folder_dialog_label(&view), "文件夹默认值 — Prod");
        assert_eq!(folder_tr("Edit Folder Defaults"), "编辑文件夹");
        assert_eq!(folder_tr("Close Folder Defaults"), "关闭文件夹默认值");
        assert_eq!(folder_tr("Saving…"), "正在保存…");
        assert_eq!(folder_tr("Editing `{0}`."), "正在编辑 `{0}`。");
        assert_eq!(folder_tr("Overrides cleared."), "已清除覆盖项。");
        assert_eq!(folder_tr("No options."), "无选项。");
        assert_eq!(folder_tr("No settings."), "没有设置项。");
        assert_eq!(folder_tr("Session defaults"), "会话默认值");
        assert_eq!(
            folder_tr("Defaults inherited by sessions in this folder."),
            "文件夹下的会话默认继承这些值。"
        );
        assert_eq!(folder_tr("SSH"), "SSH");
        assert_eq!(folder_tr("Telnet"), "Telnet");
        assert_eq!(folder_tr("Serial"), "串口");
        // Catalog-backed strings still resolve through `i18n::t`.
        assert_eq!(folder_tr("Reset All"), "全部重置");
        assert_eq!(folder_tr("Save"), "保存");
        assert_eq!(folder_tr("Close"), "关闭");
        assert_eq!(folder_tr("Appearance"), "外观");
        assert_eq!(folder_tr("Terminal"), "终端");
        assert_eq!(folder_tr("Logging"), "日志");
        // Unknown strings stay verbatim; no translation is invented.
        assert_eq!(
            folder_tr("a GPUI-only folder string"),
            "a GPUI-only folder string"
        );
        let mut unnamed = view.clone();
        unnamed.name_text.clear();
        unnamed.path_text.clear();
        assert_eq!(folder_dialog_label(&unnamed), "文件夹默认值");
        let named = folder_fmt("Folder Defaults — {0}", &["Ops"]);
        assert_eq!(named, "文件夹默认值 — Ops");
    }

    /// New-folder mode view: empty name draft, all rows inherited, parent path
    /// shown as the folder path.
    fn new_view() -> FolderEditorView {
        let mut view = open_view();
        view.is_new = true;
        view.name_text.clear();
        view.path_text = "Root / Prod".to_owned();
        view.status_text.clear();
        view.status_kind_text.clear();
        view.status_param_1_text.clear();
        view.status_param_2_text.clear();
        for field in view
            .appearance_fields
            .iter_mut()
            .chain(view.terminal_fields.iter_mut())
            .chain(view.logging_fields.iter_mut())
        {
            field.state = "inherit".to_owned();
        }
        view
    }

    #[test]
    fn new_folder_mode_tabs_name_first_and_hides_reset_all() {
        let view = new_view();
        let focusables = folder_focusables(&view);
        assert_eq!(focusables[0], FolderFocus::Name);
        assert!(!focusables.contains(&FolderFocus::ResetAll));
        assert!(!focusables
            .iter()
            .any(|focus| matches!(focus, FolderFocus::SessionDefaults(_))));
        assert!(folder_session_defaults_entries(&view).is_empty());
        assert_eq!(focusables.last(), Some(&FolderFocus::Save));
        assert!(folder_focus_is_text(&view, &FolderFocus::Name));
        assert!(!folder_focus_is_text(&open_view(), &FolderFocus::Name));
        // Shift+Tab from the name input wraps to Save; Tab leaves Name for the
        // first tri-state row; a stale ResetAll focus normalizes to Name.
        assert_eq!(
            folder_next_focus(&view, &FolderFocus::Name, false),
            Some(FolderFocus::Save)
        );
        assert_eq!(
            folder_next_focus(&view, &FolderFocus::Name, true),
            Some(FolderFocus::Row(KEY_COLOR_SCHEME.to_owned()))
        );
        let mut state = FolderEditorState::default();
        state.focus = FolderFocus::ResetAll;
        state.sync(&view);
        assert_eq!(state.focus, FolderFocus::Name);
        assert!(state.name_draft.is_empty());
        // Edit-mode view never focuses a name input.
        let edit = open_view();
        assert!(!folder_focusables(&edit).contains(&FolderFocus::Name));
    }

    #[test]
    fn session_defaults_entries_are_edit_mode_only_and_open_the_host_editor() {
        let edit = open_view();
        let entries = folder_session_defaults_entries(&edit);
        assert_eq!(
            entries
                .iter()
                .map(|entry| entry.session_type)
                .collect::<Vec<_>>(),
            vec!["ssh", "telnet", "serial"]
        );
        assert_eq!(
            entries.iter().map(|entry| entry.label).collect::<Vec<_>>(),
            vec!["SSH", "Telnet", "Serial"]
        );
        let mut ids = entries.iter().map(|entry| entry.id).collect::<Vec<_>>();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 3);
        // New-folder mode creates an empty folder: no session-type entries.
        assert!(folder_session_defaults_entries(&new_view()).is_empty());
        let mut calls = Vec::new();
        for (entry, session_type) in entries.iter().zip(["ssh", "telnet", "serial"]) {
            let action = folder_session_defaults_action(entry);
            assert_call(
                &action,
                "open_folder_defaults_editor",
                vec![HostArg::Str(session_type.to_owned())],
            );
            calls.push(session_type);
        }
        assert_eq!(calls, vec!["ssh", "telnet", "serial"]);
        // Tab order: field rows -> SSH / Telnet / Serial -> Reset All -> Close / Save.
        let focusables = folder_focusables(&edit);
        let ssh = focusables
            .iter()
            .position(|focus| focus == &FolderFocus::SessionDefaults("ssh".to_owned()))
            .expect("ssh entry focus");
        assert_eq!(
            focusables[ssh - 1],
            FolderFocus::Row(KEY_LOGGING_DIRECTORY.to_owned())
        );
        assert_eq!(focusables[ssh + 3], FolderFocus::ResetAll);
        // Space / Enter on a focused entry opens that type's Session Editor
        // defaults instead of saving; in new-folder mode the entry is inert.
        let mut state = FolderEditorState::default();
        state.focus = FolderFocus::SessionDefaults("telnet".to_owned());
        assert_eq!(
            intent(&edit, &state, "space", Some(" ")),
            FolderKeyIntent::OpenSessionDefaults("telnet".to_owned())
        );
        assert_eq!(
            intent(&edit, &state, "enter", None),
            FolderKeyIntent::OpenSessionDefaults("telnet".to_owned())
        );
        assert_eq!(intent(&edit, &state, "up", None), FolderKeyIntent::Ignore);
        let new = new_view();
        assert_eq!(intent(&new, &state, "enter", None), FolderKeyIntent::Ignore);
        assert_eq!(
            intent(&new, &state, "space", Some(" ")),
            FolderKeyIntent::Ignore
        );
        // A hidden entries focus normalizes back to the first focusable (the
        // name input in new-folder mode).
        let mut state = FolderEditorState::default();
        state.sync(&new);
        assert_eq!(state.focus, FolderFocus::Name);
        state.focus = FolderFocus::SessionDefaults("ssh".to_owned());
        state.sync(&new);
        assert_eq!(state.focus, FolderFocus::Name);
    }

    #[test]
    fn new_folder_name_input_edits_locally_and_dispatches_full_value() {
        let view = new_view();
        let mut state = FolderEditorState::default();
        state.sync(&view);
        assert_eq!(state.focus, FolderFocus::Name);
        assert_eq!(state.name_value(), "");
        assert_eq!(state.name_caret_for(), Caret::at(0));
        assert!(state.append_to_focus(&view, "Lab"));
        assert_eq!(state.name_value(), "Lab");
        // A late Host echo of an older prefix must not roll back typing.
        let mut stale = view.clone();
        stale.name_text = "L".to_owned();
        state.sync(&stale);
        assert_eq!(state.name_value(), "Lab");
        assert_eq!(state.focus, FolderFocus::Name);
        // The Host echo of the new value is still the same local draft.
        let mut echo = view.clone();
        echo.name_text = "Lab".to_owned();
        state.sync(&echo);
        assert_eq!(state.name_value(), "Lab");
        match state.focus_edit_action(&echo) {
            Some(ShellAction::HostUiCall { method, args }) => {
                assert_eq!(method, "update_new_folder_editor_name");
                assert_eq!(args, vec![HostArg::Str("Lab".to_owned())]);
            }
            other => panic!("unexpected action: {other:?}"),
        }
        // Backspace, caret movement, selection, copy/cut work on the name.
        assert!(state.backspace_focus(&echo));
        assert_eq!(state.name_value(), "La");
        assert!(state.move_focus_caret(&echo, Motion::Home, false));
        assert!(state.append_to_focus(&echo, "X"));
        assert_eq!(state.name_value(), "XLa");
        assert!(state.select_all_focus(&echo));
        assert_eq!(state.copy_focus_selection(&echo).as_deref(), Some("XLa"));
        let cut = state.cut_focus_selection(&echo).expect("cut name");
        assert_eq!(cut, "XLa");
        assert_eq!(state.name_value(), "");
        // Control characters and newlines are filtered out of the name.
        assert!(!state.append_to_focus(&echo, "\r\n\t"));
        assert_eq!(state.name_value(), "");
        let caps = state.text_menu_caps(&echo);
        assert!(caps.editable && !caps.masked);
        // The name input never edits an edit-mode view.
        let edit = open_view();
        state.focus = FolderFocus::Name;
        assert!(!state.append_to_focus(&edit, "x"));
        assert_eq!(state.focus_edit_action(&edit), None);
        assert!(!folder_focus_is_text(&edit, &FolderFocus::Name));
    }

    #[test]
    fn new_folder_mode_saves_with_save_new_folder_editor_and_reports_errors() {
        let view = new_view();
        let mut state = FolderEditorState::default();
        state.sync(&view);
        assert_call(
            &folder_submit_action(&view),
            "save_new_folder_editor",
            vec![],
        );
        assert_call(
            &folder_submit_action(&open_view()),
            "save_folder_editor",
            vec![],
        );
        // Enter on the name input submits Save; typing appends to the name;
        // Tab moves on; Esc closes (cancels, nothing created).
        assert_eq!(intent(&view, &state, "enter", None), FolderKeyIntent::Save);
        assert_eq!(
            intent(&view, &state, "a", Some("a")),
            FolderKeyIntent::Append("a".to_owned())
        );
        assert_eq!(
            intent(&view, &state, "tab", None),
            FolderKeyIntent::FocusNext
        );
        assert_eq!(
            intent(&view, &state, "escape", None),
            FolderKeyIntent::CloseRequest
        );
        let t0 = Instant::now();
        state.begin_save(&view, "Ready", t0);
        state.observe_status(
            "save_new_folder_editor: disk full",
            t0 + Duration::from_millis(100),
        );
        assert!(!state.save_pending);
        assert_eq!(
            state.save_error.as_deref(),
            Some("Could not create the folder: disk full")
        );
        assert_eq!(
            folder_save_error_display("Could not create the folder: disk full"),
            "无法创建文件夹：disk full"
        );
        // A Host name error keeps the modal open (status changed while visible).
        state.begin_save(&view, "Ready", t0);
        let mut rejected = view.clone();
        rejected.status_kind_text = "folder-defaults-new-name-required".to_owned();
        state.sync(&rejected);
        assert!(!state.save_pending);
        assert!(state.save_error.is_none());
        assert_eq!(folder_status_display(&rejected), "请输入文件夹名称。");
        assert!(folder_status_is_error("folder-defaults-new-name-required"));
        assert!(folder_status_is_error("folder-defaults-new-name-invalid"));
    }

    #[test]
    fn new_folder_mode_labels_statuses_and_title_localize() {
        let view = new_view();
        assert_eq!(view.title(), "New Folder");
        assert_eq!(folder_tr(view.title()), "新建文件夹");
        assert_eq!(folder_dialog_label(&view), "新建文件夹 — Root / Prod");
        let mut root = view.clone();
        root.path_text.clear();
        assert_eq!(folder_dialog_label(&root), "新建文件夹");
        assert_eq!(open_view().title(), "Edit Folder Defaults");
        assert_eq!(
            folder_status_display(&status_view(
                "folder-defaults-new-name-required",
                "",
                "",
                "x"
            )),
            "请输入文件夹名称。"
        );
        for (reason, expected) in [
            ("reserved", "该名称不可用，请换一个。"),
            ("forbidden", "文件夹名称不能包含 / \\ : * ? \" < > |。"),
            ("control", "文件夹名称不能包含控制字符。"),
            ("collision", "此位置已有同名文件夹。"),
        ] {
            assert_eq!(
                folder_status_display(&status_view(
                    "folder-defaults-new-name-invalid",
                    reason,
                    "",
                    "fallback"
                )),
                expected
            );
        }
        assert_eq!(
            folder_status_display(&status_view(
                "folder-defaults-new-name-invalid",
                "other",
                "",
                "Host fallback"
            )),
            "Host fallback"
        );
        assert_eq!(folder_tr("Folder name"), "文件夹名称");
    }
}

/// Stage E / E10c: shared single-line [`text_edit`] caret / selection model in
/// the Folder Editor explicit text / number rows.
#[cfg(test)]
mod text_edit_model_tests {
    use super::*;

    fn text_row(key: &str, kind: &str, value: &str) -> FolderTriStateField {
        FolderTriStateField {
            key: key.to_owned(),
            label: key.to_owned(),
            kind: kind.to_owned(),
            state: "explicit".to_owned(),
            value: value.to_owned(),
            ..FolderTriStateField::default()
        }
    }

    /// Two explicit rows: a number (`font_size` = "14") and a text directory.
    fn local_view() -> FolderEditorView {
        FolderEditorView {
            visible: true,
            name_text: "Prod".to_owned(),
            path_text: "Root / Prod".to_owned(),
            terminal_fields: vec![
                text_row(KEY_FONT_SIZE, "number", "14"),
                text_row(KEY_LOGGING_DIRECTORY, "text", "C:\\logs"),
            ],
            ..FolderEditorView::default()
        }
    }

    fn plain_mods() -> FolderKeyMods {
        FolderKeyMods::default()
    }

    #[test]
    fn folder_number_row_edits_at_caret_counts_cap_and_replaces_selection() {
        let view = local_view();
        let mut state = FolderEditorState::default();
        state.focus = FolderFocus::Row(KEY_FONT_SIZE.to_owned());
        assert_eq!(state.text_value(&view, KEY_FONT_SIZE), "14");
        assert_eq!(state.text_caret_for(&view, KEY_FONT_SIZE), Caret::at(2));
        // Home then insert a digit at the caret: "1" + "14" = "114".
        assert!(state.move_focus_caret(&view, Motion::Home, false));
        assert!(state.append_to_focus(&view, "1"));
        assert_eq!(state.text_value(&view, KEY_FONT_SIZE), "114");
        assert_eq!(state.text_caret_for(&view, KEY_FONT_SIZE), Caret::at(1));
        // The 9-digit number cap applies to the inserted text: 8 more fit.
        assert!(state.append_to_focus(&view, "23456789"));
        assert_eq!(state.text_value(&view, KEY_FONT_SIZE), "123456714");
        assert!(!state.append_to_focus(&view, "0"));
        // Ctrl+A + Shift-free Home then Shift+End selects all; Ctrl+C copies
        // the selection and Ctrl+X cuts it out of the draft.
        assert!(state.select_all_focus(&view));
        assert_eq!(
            state
                .text_caret_for(&view, KEY_FONT_SIZE)
                .selection("123456714"),
            Some("123456714")
        );
        assert_eq!(
            state.copy_focus_selection(&view).as_deref(),
            Some("123456714")
        );
        let cut = state.cut_focus_selection(&view).expect("cut selection");
        assert_eq!(cut, "123456714");
        assert_eq!(state.text_value(&view, KEY_FONT_SIZE), "");
        assert_eq!(state.text_caret_for(&view, KEY_FONT_SIZE), Caret::at(0));
        assert!(state.append_to_focus(&view, "7"));
        assert_eq!(state.text_value(&view, KEY_FONT_SIZE), "7");
        // Delete at the end is a no-op; Home + Delete removes it.
        assert!(!state.delete_focus(&view));
        assert!(state.move_focus_caret(&view, Motion::Home, false));
        assert!(state.delete_focus(&view));
        assert_eq!(state.text_value(&view, KEY_FONT_SIZE), "");
        assert!(!state.backspace_focus(&view));
        // Replacing a selected digit frees one slot for the number cap.
        state.text_draft = None;
        assert!(state.select_all_focus(&view));
        let mut capped = FolderEditorState::default();
        capped.focus = FolderFocus::Row(KEY_FONT_SIZE.to_owned());
        capped.text_draft = Some(FolderTextDraft {
            key: KEY_FONT_SIZE.to_owned(),
            value: "14".to_owned(),
        });
        capped.text_caret = Caret::at(0);
        assert!(capped.move_focus_caret(&view, Motion::Right, true));
        assert_eq!(capped.copy_focus_selection(&view).as_deref(), Some("1"));
        assert!(capped.append_to_focus(&view, "123456789"));
        assert_eq!(capped.text_value(&view, KEY_FONT_SIZE), "123456784");
    }

    #[test]
    fn folder_text_row_caret_ime_commit_and_control_filters() {
        let view = local_view();
        let mut state = FolderEditorState::default();
        state.focus = FolderFocus::Row(KEY_LOGGING_DIRECTORY.to_owned());
        assert_eq!(state.text_value(&view, KEY_LOGGING_DIRECTORY), "C:\\logs");
        assert_eq!(
            state.text_caret_for(&view, KEY_LOGGING_DIRECTORY),
            Caret::at(7)
        );
        // Ctrl+Left word jump lands at the start of the path (the backslash is
        // not whitespace), then a multi-char IME commit inserts there.
        assert!(state.move_focus_caret(&view, Motion::WordLeft, false));
        assert_eq!(
            state.text_caret_for(&view, KEY_LOGGING_DIRECTORY),
            Caret::at(0)
        );
        assert!(state.append_to_focus(&view, "我的"));
        assert_eq!(
            state.text_value(&view, KEY_LOGGING_DIRECTORY),
            "我的C:\\logs"
        );
        // Control characters are still filtered at the caret.
        assert!(!state.append_to_focus(&view, "\r\n\t"));
        assert_eq!(
            state.text_value(&view, KEY_LOGGING_DIRECTORY),
            "我的C:\\logs"
        );
        // Ctrl+A then a multi-char "paste"/IME replaces the whole selection.
        assert!(state.select_all_focus(&view));
        assert!(state.append_to_focus(&view, "D:\\新的"));
        assert_eq!(state.text_value(&view, KEY_LOGGING_DIRECTORY), "D:\\新的");
        assert_eq!(
            state.text_caret_for(&view, KEY_LOGGING_DIRECTORY),
            Caret::at(5)
        );
        // Backspace removes the last scalar ("的" is one caret step).
        assert!(state.backspace_focus(&view));
        assert_eq!(state.text_value(&view, KEY_LOGGING_DIRECTORY), "D:\\新");
        // Enter/choice rows are untouched: a non-text row has no editable draft.
        state.focus = FolderFocus::Row(KEY_COLOR_SCHEME.to_owned());
        assert!(!state.append_to_focus(&view, "x"));
        assert!(!state.move_focus_caret(&view, Motion::Left, false));
        assert!(state.copy_focus_selection(&view).is_none());
    }

    #[test]
    fn folder_key_router_maps_caret_delete_and_clipboard_keys() {
        let view = local_view();
        let mut state = FolderEditorState::default();
        state.focus = FolderFocus::Row(KEY_FONT_SIZE.to_owned());
        let shift = FolderKeyMods {
            shift: true,
            ..plain_mods()
        };
        let ctrl = FolderKeyMods {
            control: true,
            ..plain_mods()
        };
        let intent = |key: &str, mods: FolderKeyMods| {
            folder_key_intent(&view, &state, key, None, false, mods)
        };
        for (key, motion) in [
            ("left", Motion::Left),
            ("right", Motion::Right),
            ("home", Motion::Home),
            ("end", Motion::End),
        ] {
            assert_eq!(
                intent(key, plain_mods()),
                FolderKeyIntent::MoveCaret(motion, false),
                "{key}"
            );
            assert_eq!(
                intent(key, shift),
                FolderKeyIntent::MoveCaret(motion, true),
                "Shift+{key}"
            );
        }
        assert_eq!(
            intent("delete", plain_mods()),
            FolderKeyIntent::DeleteForward
        );
        assert_eq!(
            intent("backspace", plain_mods()),
            FolderKeyIntent::Backspace
        );
        assert_eq!(intent("up", plain_mods()), FolderKeyIntent::FocusPrev);
        assert_eq!(intent("down", plain_mods()), FolderKeyIntent::FocusNext);
        assert_eq!(intent("c", ctrl), FolderKeyIntent::CopySelection);
        assert_eq!(intent("x", ctrl), FolderKeyIntent::CutSelection);
        assert_eq!(intent("a", ctrl), FolderKeyIntent::SelectAll);
        assert_eq!(intent("v", ctrl), FolderKeyIntent::Paste);
        assert_eq!(
            intent(
                "left",
                FolderKeyMods {
                    control: true,
                    shift: true,
                    ..plain_mods()
                }
            ),
            FolderKeyIntent::MoveCaret(Motion::WordLeft, true)
        );
        assert_eq!(
            intent("right", ctrl),
            FolderKeyIntent::MoveCaret(Motion::WordRight, false)
        );
        assert_eq!(intent("b", ctrl), FolderKeyIntent::Ignore);
        // Choice rows use their dropdown controls: clipboard is inert.
        let mut choice_view = view.clone();
        choice_view.terminal_fields.push(FolderTriStateField {
            key: KEY_COLOR_SCHEME.to_owned(),
            kind: "choice".to_owned(),
            state: "explicit".to_owned(),
            value: "gTerm Default".to_owned(),
            options: vec!["gTerm Default".to_owned(), "Solarized".to_owned()],
            selected: 0,
            ..FolderTriStateField::default()
        });
        choice_view.logging_fields.push(FolderTriStateField {
            key: KEY_LOGGING_FORMAT.to_owned(),
            kind: "choice".to_owned(),
            state: "explicit".to_owned(),
            value: "raw".to_owned(),
            options: vec!["raw".to_owned(), "sanitized".to_owned()],
            selected: 0,
            ..FolderTriStateField::default()
        });
        state.focus = FolderFocus::Row(KEY_COLOR_SCHEME.to_owned());
        let choice_intent = |key: &str, mods: FolderKeyMods| {
            folder_key_intent(&choice_view, &state, key, None, false, mods)
        };
        // Choice rows (scheme / font / logging format) open the dropdown
        // picker instead of cycling.
        assert_eq!(choice_intent("left", plain_mods()), FolderKeyIntent::Ignore);
        assert_eq!(
            choice_intent("right", plain_mods()),
            FolderKeyIntent::Ignore
        );
        assert_eq!(
            choice_intent("space", plain_mods()),
            FolderKeyIntent::PickerOpen
        );
        assert_eq!(
            choice_intent("enter", plain_mods()),
            FolderKeyIntent::PickerOpen
        );
        assert_eq!(choice_intent("c", ctrl), FolderKeyIntent::Ignore);
        assert_eq!(
            choice_intent("delete", plain_mods()),
            FolderKeyIntent::Ignore
        );
        // Logging format uses the same dropdown: Space / Enter open it and
        // Left / Right do nothing.
        state.focus = FolderFocus::Row(KEY_LOGGING_FORMAT.to_owned());
        assert_eq!(
            folder_key_intent(&choice_view, &state, "left", None, false, plain_mods()),
            FolderKeyIntent::Ignore
        );
        assert_eq!(
            folder_key_intent(&choice_view, &state, "right", None, false, plain_mods()),
            FolderKeyIntent::Ignore
        );
        assert_eq!(
            folder_key_intent(&choice_view, &state, "space", None, false, plain_mods()),
            FolderKeyIntent::PickerOpen
        );
        assert_eq!(
            folder_key_intent(&choice_view, &state, "enter", None, false, plain_mods()),
            FolderKeyIntent::PickerOpen
        );
    }

    #[test]
    fn choice_picker_filters_fonts_and_owns_the_keyboard() {
        let view = FolderEditorView {
            appearance_fields: vec![FolderTriStateField {
                key: KEY_FONT_FAMILY.to_owned(),
                kind: "choice".to_owned(),
                state: "explicit".to_owned(),
                value: "DejaVu Sans Mono".to_owned(),
                options: vec!["DejaVu Sans Mono".to_owned(), "Consolas".to_owned()],
                selected: 0,
                ..FolderTriStateField::default()
            }],
            ..FolderEditorView::default()
        };
        let field = view.field(KEY_FONT_FAMILY).expect("font row").clone();
        let all = folder_picker_filtered_options(&field, "");
        assert_eq!(all, vec![0, 1]);
        let filtered = folder_picker_filtered_options(&field, "cons");
        assert_eq!(filtered, vec![1]);
        assert_eq!(folder_picker_initial_highlight(&field, &filtered), 0);
        assert!(folder_picker_searchable(KEY_FONT_FAMILY));
        assert!(!folder_picker_searchable(KEY_COLOR_SCHEME));
        assert!(!folder_picker_searchable(KEY_LOGGING_FORMAT));
        let format = FolderTriStateField {
            key: KEY_LOGGING_FORMAT.to_owned(),
            kind: "choice".to_owned(),
            state: "explicit".to_owned(),
            value: "raw".to_owned(),
            options: vec!["raw".to_owned(), "sanitized".to_owned()],
            selected: 0,
            ..FolderTriStateField::default()
        };
        let format_options = folder_picker_filtered_options(&format, "");
        assert_eq!(format_options, vec![0, 1]);
        assert_eq!(folder_picker_initial_highlight(&format, &format_options), 0);

        let mut state = FolderEditorState::default();
        state.theme_picker = Some(FolderThemePicker {
            key: KEY_FONT_FAMILY.to_owned(),
            query: String::new(),
            highlight: 0,
            selected: 0,
            anchor_x: 40.0,
            anchor_y: 60.0,
            viewport_width: 900.0,
            viewport_height: 700.0,
            scroll: ScrollHandle::new(),
        });
        let mods = plain_mods();
        let with_picker = |key: &str, key_char: Option<&str>| {
            folder_key_intent(&view, &state, key, key_char, false, mods)
        };
        assert_eq!(with_picker("down", None), FolderKeyIntent::PickerMove(1));
        assert_eq!(with_picker("up", None), FolderKeyIntent::PickerMove(-1));
        assert_eq!(with_picker("tab", None), FolderKeyIntent::FocusNext);
        assert_eq!(
            folder_key_intent(
                &view,
                &state,
                "tab",
                None,
                false,
                FolderKeyMods {
                    shift: true,
                    ..mods
                }
            ),
            FolderKeyIntent::FocusPrev
        );
        assert_eq!(with_picker("enter", None), FolderKeyIntent::PickerConfirm);
        assert_eq!(with_picker("escape", None), FolderKeyIntent::PickerClose);
        assert_eq!(
            with_picker("f", Some("f")),
            FolderKeyIntent::PickerType("f".to_owned())
        );
        assert_eq!(
            with_picker("backspace", None),
            FolderKeyIntent::PickerBackspace
        );
        state.theme_picker = None;
        state.focus = FolderFocus::Row(KEY_FONT_FAMILY.to_owned());
        assert_eq!(
            folder_key_intent(&view, &state, "enter", None, false, mods),
            FolderKeyIntent::PickerOpen
        );
        assert_eq!(
            folder_key_intent(&view, &state, "space", Some(" "), false, mods),
            FolderKeyIntent::PickerOpen
        );

        // Non-searchable pickers (scheme / logging format) ignore Backspace
        // and printable text; Backspace only edits the font search query.
        state.theme_picker = Some(FolderThemePicker {
            key: KEY_LOGGING_FORMAT.to_owned(),
            query: String::new(),
            highlight: 1,
            selected: 0,
            anchor_x: 40.0,
            anchor_y: 60.0,
            viewport_width: 900.0,
            viewport_height: 700.0,
            scroll: ScrollHandle::new(),
        });
        assert_eq!(
            folder_key_intent(&view, &state, "backspace", None, false, mods),
            FolderKeyIntent::Ignore
        );
        assert_eq!(
            folder_key_intent(&view, &state, "r", Some("r"), false, mods),
            FolderKeyIntent::Ignore
        );
        assert_eq!(
            state.theme_picker.as_ref().map(|picker| picker.highlight),
            Some(1)
        );
    }
}

#[cfg(test)]
mod i18n_audit_tests {
    use super::*;
    use crate::view::i18n::set_active_language;
    use crate::view::language::Language;

    fn logging_format_field(state: &str, value: &str, selected: i32) -> FolderTriStateField {
        FolderTriStateField {
            key: KEY_LOGGING_FORMAT.to_owned(),
            kind: "choice".to_owned(),
            state: state.to_owned(),
            value: value.to_owned(),
            options: vec!["raw".to_owned(), "sanitized".to_owned()],
            selected,
            ..FolderTriStateField::default()
        }
    }

    #[test]
    fn logging_format_choice_value_localizes_raw_and_sanitized() {
        set_active_language(Language::ZhCn);
        assert_eq!(
            folder_value_display(&logging_format_field("inherit", "raw", 0)),
            "原始格式"
        );
        assert_eq!(
            folder_value_display(&logging_format_field("inherit", "sanitized", 1)),
            "净化文本"
        );
        assert_eq!(
            folder_value_display(&logging_format_field("explicit", "raw", 1)),
            "净化文本"
        );
        assert_eq!(
            folder_value_display(&logging_format_field("inherit", "future", 0)),
            "future"
        );
        assert_eq!(folder_option_label(KEY_LOGGING_FORMAT, "raw"), "原始格式");
        assert_eq!(
            folder_option_label(KEY_LOGGING_FORMAT, "sanitized"),
            "净化文本"
        );
        assert_eq!(folder_option_label(KEY_LOGGING_FORMAT, "future"), "future");
        assert_eq!(folder_option_label(KEY_COLOR_SCHEME, "raw"), "raw");

        set_active_language(Language::EnUs);
        assert_eq!(
            folder_value_display(&logging_format_field("inherit", "raw", 0)),
            "raw"
        );
        assert_eq!(
            folder_value_display(&logging_format_field("inherit", "sanitized", 1)),
            "sanitized"
        );
        assert_eq!(folder_option_label(KEY_LOGGING_FORMAT, "raw"), "raw");
        set_active_language(Language::ZhCn);
    }

    #[test]
    fn folder_font_field_error_localizes_the_host_message() {
        set_active_language(Language::ZhCn);
        let view = FolderEditorView {
            status_kind_text: "folder-defaults-invalid-field".to_owned(),
            status_param_1_text: "appearance.font_family".to_owned(),
            status_param_2_text: "font file `C:\\fonts\\bad.txt` must be a .ttf or .otf file"
                .to_owned(),
            ..FolderEditorView::default()
        };
        assert_eq!(
            folder_status_display(&view),
            "字体：字体文件 `C:\\fonts\\bad.txt` 必须是 .ttf 或 .otf 文件。"
        );
        set_active_language(Language::EnUs);
        assert!(
            folder_status_display(&view).contains("must be a .ttf or .otf file"),
            "en-US keeps the Host sentence"
        );
        set_active_language(Language::ZhCn);
    }
}

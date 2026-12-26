//! Host-driven **Terminal Styles** manager modal (Phase 14 / TERM-1).
//!
//! A GPUI-native v2 in-shell card that replaces the Slint
//! `theme_manager_window` tool window and its Theme Editor pages. Everything
//! shown is a 1:1 mirror of the wire projection's `theme_manager_*` /
//! `theme_editor_*` fields (`yshell_gpui_wire::projection::ThemeManagerRowData`
//! / `ThemePreviewFrame`); the GPUI shell never owns theme state.
//!
//! ## Host ownership
//!
//! * Visibility is Host-owned: `theme_manager_visible` gates rendering, the
//!   root key handler and the terminal IME / paste / scroll gates. The Host
//!   projects rows / preview / remove confirmation / editor draft even while
//!   hidden, so every gate checks the projected flags.
//! * The view never patches rows, selection, the preview, the pending delete
//!   or the editor draft optimistically. Every control dispatches one
//!   `ui_call` from the Host's theme block
//!   (`crates/yshell-app/src/host/runtime_dispatch.rs` /
//!   `dialog_dispatch.rs`):
//!   `open_theme_manager`, `close_theme_manager`,
//!   `select_theme_manager_row([index])` (JSON integer),
//!   `apply_theme_manager_selection`,
//!   `clone_color_theme([id])`, `open_theme_editor([id])`,
//!   `request_delete_color_theme([id])`, `cancel_delete_color_theme`,
//!   `confirm_delete_color_theme`, `close_theme_editor`,
//!   `update_theme_editor_name([text])`,
//!   `update_theme_editor_role_color([role, hex])` with the exact Host role
//!   ids `foreground` / `background` / `cursor` / `selection`,
//!   `update_theme_editor_ansi_color([index, hex])` (JSON integer + string),
//!   `save_theme_editor`.
//! * Row click only selects the **preview** target; the global default changes
//!   exclusively through `apply_theme_manager_selection`. Built-in rows are
//!   immutable: Edit / Delete are disabled, Clone stays available. Delete
//!   confirmation and the editor are both Host-projected
//!   (`theme_manager_remove_confirm_visible`, `theme_editor_open`); a local
//!   action never assumes either opened, closed, saved or deleted.
//!
//! ## Delete confirmation
//!
//! The Host-projected remove confirmation is a destructive alert card over the
//! manager. Enter / Space / Tab / printable keys **never** confirm it: the
//! key router has no confirm intent and only an explicit left click on the red
//! `删除` button dispatches `confirm_delete_color_theme`. Esc / × / Cancel /
//! backdrop dispatch `cancel_delete_color_theme`; while the confirm call is
//! pending every key is swallowed so no double-submit or close can race it.
//!
//! ## Editor overlay
//!
//! When `theme_editor_open` is true the editor card replaces the manager
//! layer: name + 4 role colors (`foreground`, `background`, `cursor`,
//! `selection`) + 16 ANSI colors (`index` 0..=15), each a focused single-line
//! hex input with a color chip preview. Every edit dispatches the **full**
//! value immediately to the Host draft; a per-field echo guard keeps local
//! text authoritative until the matching Host echo arrives, so a late prefix
//! echo cannot roll back typing. `保存` dispatches `save_theme_editor` (save
//! and close); `取消` / × / Esc dispatch `close_theme_editor` (discard the
//! Host draft). Saving **never** changes the global default theme: the default
//! changes only through the manager footer `应用为默认`
//! (`apply_theme_manager_selection`) after saving. A built-in editor (opened
//! defensively) is read-only: only Close is reachable and Enter / typing never
//! save.
//!
//! ## Pending calls
//!
//! Applying the default, cloning, confirming a delete and saving set a pending
//! state with a [`THEME_MANAGER_TIMEOUT`] budget (6 s). A pending call ignores
//! every key, button and close path. It resolves only from the Host projection
//! (`selected row becomes current`, `editor opens` for Clone, `row disappears`
//! for Delete, `editor closes` for Save), the worker failure status
//! (`"<method>: <detail>"`; plain `fail_status` text for Clone), or the
//! timeout, which fails closed with an inline Chinese error. Nothing is
//! assumed saved or removed.
//!
//! ## Keyboard / modal priority
//!
//! Layering inside the manager: **delete confirm > editor > manager**. The
//! shell root handler puts the stack above Folder Editor / Session Editor /
//! Find / Logging / SFTP sub-dialogs / close-tabs / Settings / prompts / popup
//! / Quick Connect / docks / terminal and below Auth > Known Hosts > Proxies.
//! While any layer is visible every key is consumed.
//!
//! * Manager: Tab / Shift+Tab cycle focus over the list, the toolbar New
//!   button, Apply as Default and Close; Up / Down move the Host-owned
//!   selection (wrapping) via `select_theme_manager_row`; Enter / Space
//!   activate the focused button; Esc / backdrop close. Row-level actions
//!   (Edit / Duplicate / Delete) live in a right-click context menu; the menu
//!   only fades in (opacity), selects the row first through the Host, and is
//!   dismissed by Esc or a click outside.
//! * Delete confirm: Esc cancels; every other key does nothing.
//! * Editor: Tab / Shift+Tab cycle Name → 4 roles → 16 ANSI → Save → Close;
//!   typing / Space / Backspace / Ctrl+V edit the focused single-line field;
//!   Enter in a text field or on Save saves; Enter / Space on Close cancels;
//!   Esc cancels the editor only. Saving never changes the default theme; use
//!   the manager's `应用为默认` after saving.
//!
//! The editor card keeps the Host-rendered live preview fixed at the top,
//! above the scrollable name / role / ANSI fields. The Host renders
//! `theme_manager_preview` from the editor draft while the editor is open, so
//! color edits (hex or native picker) show up in that box immediately.
//!
//! ## Preview
//!
//! `theme_manager_preview` is converted from Host RGBA8 to GPUI BGRA8 exactly
//! like `terminal_frame.rs` does for the live terminal and is painted with
//! `img(...)` fitted inside a fixed 500×150 box over
//! `theme_manager_preview_background`. No terminal text is invented: a
//! missing or malformed frame falls back to the Host-provided surface
//! background plus the Host-provided row swatches. The manager's right panel
//! and the editor card share that paint box (`theme_preview_box`).
//!
//! ## Localization
//!
//! Labels and inline status templates are localized locally by
//! [`theme_manager_tr`] (the shared `i18n.rs` catalog is not modified for this
//! modal). Host error details pass through verbatim after a Chinese prefix.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    anchored, deferred, div, img, prelude::*, px, AnyElement, ClipboardItem, Context, Div,
    FontWeight, KeyDownEvent, MouseButton, ObjectFit, RenderImage, Rgba, Role, ScrollHandle,
    SharedString, Stateful, Window,
};
use image::{Frame, ImageBuffer, Rgba as ImageRgba};
use yshell_gpui_wire::projection::{ThemeManagerRowData, ThemePreviewFrame};
use yshell_gpui_wire::ShellProjection;

use super::accessibility;
use super::context_menu_anchor::context_menu_origin;
use super::icons;
use super::shell::ShellView;
use super::state::{HostArg, ShellAction};
use super::text_edit::{self, Caret, Motion};
use super::theme::Theme;
use crate::terminal_input::quick_connect_prefer_text;

/// How long a Terminal Styles Host call may stay in flight before the pending
/// guard is released and an inline failure is shown. Same budget as the other
/// GPUI modals.
pub const THEME_MANAGER_TIMEOUT: Duration = Duration::from_secs(6);

/// Logical width of the fixed terminal-preview paint box (the right panel is
/// ~500 px wide inside the 960 px manager card).
pub const THEME_PREVIEW_BOX_WIDTH: f32 = 500.0;
/// Logical height of the fixed terminal-preview paint box.
pub const THEME_PREVIEW_BOX_HEIGHT: f32 = 150.0;

// ---------------------------------------------------------------------------
// Localization helpers (no edits to i18n.rs)
// ---------------------------------------------------------------------------

/// Localized Chinese for Terminal Styles strings; unknown keys pass through
/// pristine (useful for Host text fallbacks).
fn theme_manager_tr(en: &'static str) -> &'static str {
    if crate::view::i18n::is_english() {
        return en;
    }
    match en {
        // Titles / close labels.
        "Terminal Styles" => "终端样式",
        "Close Terminal Styles" => "关闭终端样式",
        "Close" => "关闭",
        "Back" => "返回",
        "Cancel" => "取消",
        "Edit Terminal Style" => "编辑终端样式",
        "Delete Terminal Style" => "删除终端样式",
        "Style ID" => "样式 ID",
        // Toolbar / buttons.
        "Apply as Default" => "应用为默认",
        "New style" => "新建样式",
        "Edit" => "编辑",
        "Duplicate" => "复制为自定义",
        "Edit..." => "编辑…",
        "Clone as Custom" => "复制为自定义",
        "Delete..." => "删除…",
        "Delete" => "删除",
        "Save" => "保存",
        // Badges / summary.
        "Built-in" => "内置",
        "Custom" => "自定义",
        "Default" => "默认",
        "Current default" => "当前默认",
        // Manager copy.
        "No themes available." => "还没有自定义主题",
        "No palette swatches" => "无可显示色板",
        "No preview frame from the host." => "宿主尚未提供预览帧。",
        "No style selected" => "尚未选择主题",
        "Read-only" => "只读",
        "Role colors" => "角色颜色",
        "Accent colors" => "强调色",
        "Preview" => "预览",
        "No palette swatches for this style." => "此样式没有可显示的色板。",
        "Built-in styles are read-only. Clone this style to make a custom copy." => {
            "内置样式只读；请先复制为自定义样式再编辑。"
        }
        "Select a custom style to edit its colors, or clone a built-in style to make a custom copy." => {
            "选择自定义样式可编辑其颜色；内置样式可先复制为自定义样式。"
        }
        // Editor copy.
        "Name" => "名称",
        "Theme name" => "样式名称",
        "Color hex" => "#rrggbb",
        "ANSI colors" => "ANSI 颜色（16 色）",
        "Hex colors like #1e1e2e. Invalid values are rejected by the host when saving." => {
            "十六进制颜色，如 #1e1e2e。无效值会在保存时被宿主拒绝。"
        }
        "Click a color swatch to pick a color, or type hex like #1e1e2e. Invalid values are rejected by the host when saving." => {
            "点击色块选择颜色，或输入十六进制值（如 #1e1e2e）。无效值会在保存时被宿主拒绝。"
        }
        "The native color picker is unavailable on this platform. Type a hex color like #1e1e2e in the field; the swatch is a preview only. Invalid values are rejected by the host when saving." => {
            "此平台不提供系统颜色选择器。请在输入框中填写十六进制颜色（如 #1e1e2e）；色块仅作预览。无效值会在保存时被宿主拒绝。"
        }
        "Pick color..." => "选择颜色…",
        "Pick a color from the native picker; cancel leaves the draft unchanged." => {
            "通过系统颜色选择器选择颜色；取消不会修改草稿。"
        }
        "Changes update the host draft immediately; Save persists the theme." => {
            "修改会立即写入宿主草稿；点击“保存”后才会持久化。"
        }
        // Inline pending failures.
        "Applying the default theme did not complete. Try again." => {
            "应用默认样式未完成，请重试。"
        }
        "Cloning the style did not complete. Try again." => "复制样式未完成，请重试。",
        "Deleting the style did not complete. Try again." => "删除样式未完成，请重试。",
        "Saving the style did not complete. Try again." => "保存样式未完成，请重试。",
        // Role labels, color naming, dynamic delete prompt and error prefixes.
        "Foreground" => "前景",
        "Background" => "背景",
        "Cursor" => "光标",
        "Selection" => "选区",
        "Color" => "颜色",
        "This style" => "此样式",
        "{role} color" => "{role} 颜色",
        "ANSI {index} color" => "ANSI {index} 颜色",
        "Delete custom style “{name}”? This cannot be undone." => {
            "删除自定义样式“{name}”？此操作无法撤销。"
        }
        "This style is referenced by {references} saved session(s), folder(s) or config scope(s); deleting it switches those references to the default style." => {
            "有 {references} 个已保存的会话、文件夹或配置正在引用它，删除后这些引用将改为默认样式。"
        }
        "No saved sessions or folders reference it." => "当前没有已保存的会话或文件夹引用它。",
        "Could not apply the default style: " => "无法应用默认样式：",
        "Could not clone the style: " => "复制样式失败：",
        "Could not delete the style: " => "删除样式失败：",
        "Could not save the style: " => "保存样式失败：",
        other => other,
    }
}

/// `当前默认：<name>` footer / preview line. A blank Host name shows a dash
/// instead of an invented theme name.
#[must_use]
pub fn theme_manager_default_line(default_name: &str) -> String {
    let name = default_name.trim();
    if name.is_empty() {
        format!("{}：—", theme_manager_tr("Current default"))
    } else {
        format!("{}：{name}", theme_manager_tr("Current default"))
    }
}

/// `内置 N · 自定义 M` summary line from the Host-projected counts.
#[must_use]
pub fn theme_manager_counts_line(view: &ThemeManagerView) -> String {
    format!(
        "{} {} · {} {}",
        theme_manager_tr("Built-in"),
        view.builtin_count.max(0),
        theme_manager_tr("Custom"),
        view.user_count.max(0)
    )
}

// ---------------------------------------------------------------------------
// Color helpers
// ---------------------------------------------------------------------------

/// Parse `#rrggbb` / `rrggbb` (trimmed, case-insensitive) exactly like the
/// Host's `TerminalColor::from_hex`; anything else is `None`.
#[must_use]
pub fn theme_hex_rgb(text: &str) -> Option<[u8; 3]> {
    let text = text.trim();
    let digits = text.strip_prefix('#').unwrap_or(text);
    if digits.len() != 6 || !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let channel = |start: usize| u8::from_str_radix(&digits[start..start + 2], 16).ok();
    Some([channel(0)?, channel(2)?, channel(4)?])
}

/// Host `[r, g, b]` → opaque GPUI color.
#[must_use]
pub fn rgb_color(rgb: [u8; 3]) -> Rgba {
    Rgba {
        r: f32::from(rgb[0]) / 255.0,
        g: f32::from(rgb[1]) / 255.0,
        b: f32::from(rgb[2]) / 255.0,
        a: 1.0,
    }
}

/// Win32 `COLORREF` (0x00BBGGRR) from an RGB triple. `ChooseColorW` uses this
/// byte order, the reverse of the `#RRGGBB` hex strings the Host draft stores.
#[must_use]
pub fn theme_rgb_to_colorref(rgb: [u8; 3]) -> u32 {
    u32::from(rgb[0]) | (u32::from(rgb[1]) << 8) | (u32::from(rgb[2]) << 16)
}

/// RGB triple from the low 24 bits of a `COLORREF` returned by `ChooseColorW`.
#[must_use]
pub fn theme_colorref_to_rgb(colorref: u32) -> [u8; 3] {
    [
        (colorref & 0xff) as u8,
        ((colorref >> 8) & 0xff) as u8,
        ((colorref >> 16) & 0xff) as u8,
    ]
}

/// Canonical lowercase `#rrggbb` hex string for a picked color.
#[must_use]
pub fn theme_rgb_to_hex(rgb: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2])
}

// ---- Native color picker (Windows ChooseColorW) ----------------------------
//
// The GPUI Shell process owns the dialog. `ChooseColorW` runs its own modal
// message loop on the calling thread, so — like the Session Editor icon
// picker — it is invoked on GPUI's background executor and never inside a
// click listener (where GPUI holds a mutable App borrow and the nested loop
// would re-enter it). No Host round trip is needed: OK converts the returned
// COLORREF to `#rrggbb` and feeds the existing Host draft action
// (`update_theme_editor_role_color` / `update_theme_editor_ansi_color`);
// cancel returns `None` and changes nothing.
#[cfg(windows)]
mod color_picker {
    use windows_sys::Win32::UI::Controls::Dialogs::{
        ChooseColorW, CC_ANYCOLOR, CC_FULLOPEN, CC_RGBINIT, CHOOSECOLORW,
    };

    /// True when the native color dialog can be shown on this target.
    pub(super) const AVAILABLE: bool = true;

    /// Process-wide custom color palette shared by every `ChooseColorW` call.
    /// The Win32 dialog has no persistent palette unless the caller passes a
    /// stable 16-entry `lpCustColors` array; keeping it here (rather than as a
    /// stack local) preserves user-defined custom colors across editor opens
    /// and between role/ANSI swatches for the lifetime of the Shell process.
    /// It is not written to disk, and the dialog stays ownerless on this
    /// worker thread (no GPUI window handle can be passed across threads), so
    /// this palette is in-process only.
    static CUSTOM_COLORS: std::sync::Mutex<[u32; 16]> = std::sync::Mutex::new([0u32; 16]);

    /// Show the native color dialog seeded with `seed` (when the draft is a
    /// valid hex color). Returns the chosen RGB triple on OK; `None` on cancel
    /// or when the dialog cannot open. User-defined custom colors survive
    /// across calls through [`CUSTOM_COLORS`], even when the dialog is cancelled.
    #[allow(unsafe_code)] // SAFETY contract documented on the Win32 call below
    pub(super) fn pick(seed: Option<[u8; 3]>) -> Option<[u8; 3]> {
        let mut palette_guard = CUSTOM_COLORS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut custom_colors = *palette_guard;
        // SAFETY: `cc` is a zeroed CHOOSECOLORW; every pointer field either
        // stays null or points at `custom_colors`, which is a live 16-entry
        // COLORREF array that outlives the call. `lStructSize` describes the
        // struct. `hwndOwner` is null for the same reason as the icon picker:
        // the dialog is a top-level window on this worker thread, which holds
        // no GPUI borrow; the UI-side `color_pick_in_flight` flag guarantees
        // only one such dialog at a time.
        let mut cc: CHOOSECOLORW = unsafe { std::mem::zeroed() };
        cc.lStructSize = std::mem::size_of::<CHOOSECOLORW>() as u32;
        cc.lpCustColors = custom_colors.as_mut_ptr();
        cc.Flags = CC_FULLOPEN | CC_ANYCOLOR;
        if let Some(rgb) = seed {
            cc.rgbResult = super::theme_rgb_to_colorref(rgb);
            cc.Flags |= CC_RGBINIT;
        }
        let picked = unsafe { ChooseColorW(&mut cc) };
        // Remember the dialog's custom-color palette for the next open, even
        // when the user cancels; no theme value changes on cancel.
        *palette_guard = custom_colors;
        if picked == 0 {
            // Cancel (CommDlgExtendedError 0) or a dialog failure: no change.
            return None;
        }
        Some(super::theme_colorref_to_rgb(cc.rgbResult & 0x00ff_ffff))
    }
}

#[cfg(not(windows))]
mod color_picker {
    /// No native color dialog is wired for this target; the color chips stay a
    /// read-only preview and typing the hex field remains the edit path.
    pub(super) const AVAILABLE: bool = false;

    pub(super) fn pick(_seed: Option<[u8; 3]>) -> Option<[u8; 3]> {
        None
    }
}

/// Copy under the editor's Role colors heading. With the native picker
/// available the swatches are clickable; on targets without one (non-Windows)
/// the swatch stays a plain preview and typing the hex field is the only edit
/// path, so the hint must say that honestly instead of inviting a dead click.
#[must_use]
pub fn theme_editor_color_hint(native_picker_available: bool) -> &'static str {
    if native_picker_available {
        "Click a color swatch to pick a color, or type hex like #1e1e2e. Invalid values are rejected by the host when saving."
    } else {
        "The native color picker is unavailable on this platform. Type a hex color like #1e1e2e in the field; the swatch is a preview only. Invalid values are rejected by the host when saving."
    }
}

/// First four rows of the Host swatch strip: foreground, background, cursor,
/// selection.
#[must_use]
pub fn theme_row_role_swatches(swatches: &[[u8; 3]]) -> &[[u8; 3]] {
    &swatches[..swatches.len().min(4)]
}

/// Accent chips after the four role colors (at most eight, never more than the
/// Host actually sent). The current Host sends four (ANSI 1, 2, 4, 3); the
/// strip renders up to eight without inventing colors.
#[must_use]
pub fn theme_row_accent_swatches(swatches: &[[u8; 3]]) -> &[[u8; 3]] {
    let start = swatches.len().min(4);
    let end = swatches.len().min(4 + 8);
    &swatches[start..end]
}

// ---------------------------------------------------------------------------
// Preview frame conversion (Host RGBA8 -> GPUI BGRA8 RenderImage)
// ---------------------------------------------------------------------------

/// Host RGBA bytes → GPUI BGRA bytes. Validates exact frame dimensions and
/// buffer length; returns `None` for an empty or malformed frame so the view
/// can fall back to the Host surface background.
#[must_use]
pub fn theme_preview_bgra(frame: &ThemePreviewFrame) -> Option<Vec<u8>> {
    let width = usize::try_from(frame.width).ok()?;
    let height = usize::try_from(frame.height).ok()?;
    let expected = width.checked_mul(height)?.checked_mul(4)?;
    if expected == 0 || frame.rgba.len() != expected {
        return None;
    }
    // yshell-terminal emits opaque RGBA8; GPUI's RenderImage is BGRA8.
    let mut pixels = frame.rgba.clone();
    for pixel in pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Some(pixels)
}

/// Build the GPUI image for the Host preview frame.
#[must_use]
pub fn theme_preview_image(frame: &ThemePreviewFrame) -> Option<Arc<RenderImage>> {
    let pixels = theme_preview_bgra(frame)?;
    let buffer = ImageBuffer::<ImageRgba<u8>, _>::from_raw(frame.width, frame.height, pixels)?;
    Some(Arc::new(RenderImage::new([Frame::new(buffer)])))
}

/// Preserve the frame aspect ratio while fitting it inside `max_width ×
/// max_height` logical pixels. `None` for a zero-sized frame or box.
#[must_use]
pub fn theme_preview_fit(
    frame: &ThemePreviewFrame,
    max_width: f32,
    max_height: f32,
) -> Option<(f32, f32)> {
    if frame.width == 0 || frame.height == 0 || max_width <= 0.0 || max_height <= 0.0 {
        return None;
    }
    let width = frame.width as f32;
    let height = frame.height as f32;
    let scale = (max_width / width).min(max_height / height);
    if !scale.is_finite() || scale <= 0.0 {
        return None;
    }
    // Clamp after scaling so float rounding never pushes a fitted dimension a
    // hair past the fixed box.
    Some((
        (width * scale).min(max_width).max(1.0),
        (height * scale).min(max_height).max(1.0),
    ))
}

/// Host preview frame painted by the manager panel and by the editor card.
///
/// Both layers paint the same Host-rendered `theme_manager_preview`: the Host
/// builds that frame from the editor draft while the editor is open, so the
/// editor gets live draft colors without a second renderer. `None` while the
/// manager is hidden or the Host has not projected a frame yet.
#[must_use]
pub fn theme_preview_frame(view: &ThemeManagerView) -> Option<&ThemePreviewFrame> {
    if !view.visible {
        return None;
    }
    view.preview.as_ref()
}

// ---------------------------------------------------------------------------
// Projection mirror
// ---------------------------------------------------------------------------

/// Projection mirror of the Host Theme Manager (`theme_manager_*`) and Theme
/// Editor (`theme_editor_*`). Every field defaults tolerantly; consumers gate
/// on `visible`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeManagerView {
    /// `theme_manager_visible`.
    pub visible: bool,
    /// `theme_manager_rows` (built-ins sorted by id, then user themes).
    pub rows: Vec<ThemeManagerRowData>,
    /// `theme_manager_selected_index` (`-1` when none).
    pub selected_index: i32,
    /// `theme_manager_default_name_text`.
    pub default_name_text: String,
    /// `theme_manager_selected_is_default`.
    pub selected_is_default: bool,
    /// `theme_manager_builtin_count`.
    pub builtin_count: i32,
    /// `theme_manager_user_count`.
    pub user_count: i32,
    /// `theme_manager_preview` (Host RGBA8 frame; `None` while closed).
    pub preview: Option<ThemePreviewFrame>,
    /// `theme_manager_preview_background`.
    pub preview_background: [u8; 3],
    /// `theme_manager_remove_confirm_visible`.
    pub remove_confirm_visible: bool,
    /// `theme_manager_remove_name_text`.
    pub remove_name_text: String,
    /// `theme_manager_remove_reference_count`.
    pub remove_reference_count: i32,
    /// `theme_editor_open`.
    pub editor_open: bool,
    /// `theme_editor_builtin`.
    pub editor_builtin: bool,
    /// `theme_editor_id`.
    pub editor_id: String,
    /// `theme_editor_name`.
    pub editor_name: String,
    /// `theme_editor_foreground`.
    pub editor_foreground: String,
    /// `theme_editor_background`.
    pub editor_background: String,
    /// `theme_editor_cursor`.
    pub editor_cursor: String,
    /// `theme_editor_selection`.
    pub editor_selection: String,
    /// `theme_editor_ansi` (index 0..=15 while open; empty when closed).
    pub editor_ansi: Vec<String>,
}

impl Default for ThemeManagerView {
    fn default() -> Self {
        Self {
            visible: false,
            rows: Vec::new(),
            // `-1` = no selected row, matching the Host projection's sentinel.
            selected_index: -1,
            default_name_text: String::new(),
            selected_is_default: false,
            builtin_count: 0,
            user_count: 0,
            preview: None,
            preview_background: [0, 0, 0],
            remove_confirm_visible: false,
            remove_name_text: String::new(),
            remove_reference_count: 0,
            editor_open: false,
            editor_builtin: false,
            editor_id: String::new(),
            editor_name: String::new(),
            editor_foreground: String::new(),
            editor_background: String::new(),
            editor_cursor: String::new(),
            editor_selection: String::new(),
            editor_ansi: Vec::new(),
        }
    }
}

impl ThemeManagerView {
    /// Map the real Host projection fields into the Terminal Styles view model.
    /// Every field is copied verbatim from `ShellProjection`.
    #[must_use]
    pub fn from_projection(projection: &ShellProjection) -> Self {
        Self {
            visible: projection.theme_manager_visible,
            rows: projection.theme_manager_rows.clone(),
            // With no rows there is no selection even when a tolerant/absent
            // wire field decodes to `0`: normalise to the Host `-1` sentinel.
            selected_index: if projection.theme_manager_rows.is_empty() {
                -1
            } else {
                projection.theme_manager_selected_index
            },
            default_name_text: projection.theme_manager_default_name_text.clone(),
            selected_is_default: projection.theme_manager_selected_is_default,
            builtin_count: projection.theme_manager_builtin_count,
            user_count: projection.theme_manager_user_count,
            preview: projection.theme_manager_preview.clone(),
            preview_background: projection.theme_manager_preview_background,
            remove_confirm_visible: projection.theme_manager_remove_confirm_visible,
            remove_name_text: projection.theme_manager_remove_name_text.clone(),
            remove_reference_count: projection.theme_manager_remove_reference_count,
            editor_open: projection.theme_editor_open,
            editor_builtin: projection.theme_editor_builtin,
            editor_id: projection.theme_editor_id.clone(),
            editor_name: projection.theme_editor_name.clone(),
            editor_foreground: projection.theme_editor_foreground.clone(),
            editor_background: projection.theme_editor_background.clone(),
            editor_cursor: projection.theme_editor_cursor.clone(),
            editor_selection: projection.theme_editor_selection.clone(),
            editor_ansi: projection.theme_editor_ansi.clone(),
        }
    }

    /// Index of the Host-selected row, resolved against the projected rows.
    /// Falls back to the first row marked `selected` when the projected index
    /// is missing or stale.
    #[must_use]
    pub fn selected_row_index(&self) -> Option<usize> {
        usize::try_from(self.selected_index)
            .ok()
            .filter(|index| *index < self.rows.len())
            .or_else(|| self.rows.iter().position(|row| row.selected))
    }

    /// The Host-selected row, if the selection points at a real row.
    #[must_use]
    pub fn selected_row_ref(&self) -> Option<&ThemeManagerRowData> {
        self.selected_row_index()
            .and_then(|index| self.rows.get(index))
    }

    /// Whether a manager row is highlighted: the row's own Host flag or the
    /// Host-selected index (the same tolerant rule the Slint list used).
    #[must_use]
    pub fn row_is_selected(&self, index: usize, row: &ThemeManagerRowData) -> bool {
        row.selected || self.selected_index == i32::try_from(index).unwrap_or(i32::MAX)
    }

    /// Whether the selected theme can be applied as default.
    #[must_use]
    pub fn selected_is_current_default(&self) -> bool {
        self.selected_is_default || self.selected_row_ref().is_some_and(|row| row.current)
    }
}

// ---------------------------------------------------------------------------
// Layers and row / delete helpers
// ---------------------------------------------------------------------------

/// Local layer chosen from the Host-projected flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeManagerLayer {
    /// The manager card only.
    Manager,
    /// The Host-projected editor overlay (`theme_editor_open`).
    Editor,
    /// The Host-projected destructive confirmation
    /// (`theme_manager_remove_confirm_visible`); wins over the editor.
    DeleteConfirm,
}

/// Topmost active layer; confirm > editor > manager.
#[must_use]
pub fn theme_manager_active_layer(view: &ThemeManagerView) -> ThemeManagerLayer {
    if view.remove_confirm_visible {
        ThemeManagerLayer::DeleteConfirm
    } else if view.editor_open {
        ThemeManagerLayer::Editor
    } else {
        ThemeManagerLayer::Manager
    }
}

/// Whether a nested sub-layer (editor / delete confirmation) must fill the
/// native tool window full-bleed: normal-flow `.size_full()` root, no scrim
/// frame, no rounded card / shadow, and a compact visible sub-layer title row
/// (`编辑终端样式` / `删除终端样式` + `返回`). The native top-level manager
/// itself still relies on the OS titlebar only.
#[must_use]
pub fn theme_manager_subdialog_full_bleed(native_tool_window: bool) -> bool {
    native_tool_window
}

/// Row index that the Terminal Styles list should scroll into view.
///
/// Only the manager layer paints the row list: the editor and delete
/// confirmation layers replace it, so they yield `None` (and the next manager
/// render scrolls the current Host selection back into view — covering clone →
/// save, apply, delete, cancel and close → reopen). The target is always the
/// Host-selected row, resolved tolerantly (`selected_index` then the row's
/// `selected` flag) and bounded by the projected rows.
#[must_use]
pub fn theme_manager_scroll_target(view: &ThemeManagerView) -> Option<usize> {
    if !view.visible || theme_manager_active_layer(view) != ThemeManagerLayer::Manager {
        return None;
    }
    let index = view.selected_row_index()?;
    (index < view.rows.len()).then_some(index)
}

/// Next row index for an Up / Down move over the Host rows (wrapping). Starts
/// from the Host selection, falls back to the `selected` flag, then to the
/// first / last row depending on direction. `None` when no rows exist.
#[must_use]
pub fn theme_manager_next_selection(view: &ThemeManagerView, delta: isize) -> Option<i32> {
    let len = view.rows.len();
    if len == 0 {
        return None;
    }
    let current = view.selected_row_index();
    let next = match current {
        Some(position) => ((position as isize + delta).rem_euclid(len as isize)) as usize,
        None if delta >= 0 => 0,
        None => len - 1,
    };
    Some(i32::try_from(next).unwrap_or(i32::MAX))
}

/// Host id of the user theme targeted by the projected delete confirmation.
/// Prefers the selected non-built-in row; falls back to a matching user row
/// by `remove_name_text` when the selection is stale. `None` for a built-in or
/// an unresolvable target (the red button stays disabled).
#[must_use]
pub fn theme_manager_delete_target(view: &ThemeManagerView) -> Option<String> {
    if let Some(row) = view
        .selected_row_ref()
        .filter(|row| !row.builtin && !row.id.is_empty())
    {
        return Some(row.id.clone());
    }
    let name = view.remove_name_text.trim();
    if !name.is_empty() {
        if let Some(row) = view
            .rows
            .iter()
            .find(|row| !row.builtin && !row.id.is_empty() && row.name == name)
        {
            return Some(row.id.clone());
        }
    }
    None
}

/// Whether the red confirm button may dispatch `confirm_delete_color_theme`.
#[must_use]
pub fn theme_manager_commit_enabled(view: &ThemeManagerView, pending: bool) -> bool {
    view.visible
        && view.remove_confirm_visible
        && !pending
        && theme_manager_delete_target(view).is_some()
}

/// Copy of the destructive confirmation. Uses the Host-projected theme name
/// and the number of saved sessions / folders / config scopes referencing it
/// (the Host retargets those references to the default theme on delete).
#[must_use]
pub fn theme_manager_remove_message(view: &ThemeManagerView) -> String {
    let selected_name = view
        .selected_row_ref()
        .map(|row| row.name.trim())
        .filter(|name| !name.is_empty());
    let projected = view.remove_name_text.trim();
    let name = if projected.is_empty() {
        selected_name.unwrap_or_else(|| theme_manager_tr("This style"))
    } else {
        projected
    };
    let mut message = theme_manager_tr("Delete custom style “{name}”? This cannot be undone.")
        .replace("{name}", name);
    let references = view.remove_reference_count.max(0);
    if references > 0 {
        message.push_str(
            &theme_manager_tr(
                "This style is referenced by {references} saved session(s), folder(s) or config scope(s); deleting it switches those references to the default style.",
            )
            .replace("{references}", &references.to_string()),
        );
    } else {
        message.push_str(theme_manager_tr(
            "No saved sessions or folders reference it.",
        ));
    }
    message
}

// ---------------------------------------------------------------------------
// Host action builders (exact Host ui_call method names / argument types)
// ---------------------------------------------------------------------------

fn theme_manager_call(method: &'static str, args: Vec<HostArg>) -> ShellAction {
    ShellAction::HostUiCall { method, args }
}

/// `open_theme_manager` — Tools → 终端样式… (used by the menu in stage 2).
pub fn theme_manager_open_action() -> ShellAction {
    theme_manager_call("open_theme_manager", Vec::new())
}

/// `close_theme_manager`.
pub fn theme_manager_close_action() -> ShellAction {
    theme_manager_call("close_theme_manager", Vec::new())
}

/// `select_theme_manager_row([index])` — argument is a JSON integer.
pub fn theme_manager_select_row_action(index: i32) -> ShellAction {
    theme_manager_call(
        "select_theme_manager_row",
        vec![HostArg::Int(i64::from(index))],
    )
}

/// `apply_theme_manager_selection`.
pub fn theme_manager_apply_default_action() -> ShellAction {
    theme_manager_call("apply_theme_manager_selection", Vec::new())
}

/// `clone_color_theme([id])`.
pub fn theme_manager_clone_action(id: &str) -> ShellAction {
    theme_manager_call("clone_color_theme", vec![HostArg::Str(id.to_owned())])
}

/// `open_theme_editor([id])`.
pub fn theme_manager_open_editor_action(id: &str) -> ShellAction {
    theme_manager_call("open_theme_editor", vec![HostArg::Str(id.to_owned())])
}

/// `request_delete_color_theme([id])` — asks the Host to project the
/// destructive confirmation; does not delete anything.
pub fn theme_manager_request_delete_action(id: &str) -> ShellAction {
    theme_manager_call(
        "request_delete_color_theme",
        vec![HostArg::Str(id.to_owned())],
    )
}

/// `confirm_delete_color_theme` — only dispatched by the red confirm button.
pub fn theme_manager_confirm_delete_action() -> ShellAction {
    theme_manager_call("confirm_delete_color_theme", Vec::new())
}

/// `cancel_delete_color_theme`.
pub fn theme_manager_cancel_delete_action() -> ShellAction {
    theme_manager_call("cancel_delete_color_theme", Vec::new())
}

/// `close_theme_editor` (discard the Host draft; manager stays open).
pub fn theme_manager_close_editor_action() -> ShellAction {
    theme_manager_call("close_theme_editor", Vec::new())
}

/// `update_theme_editor_name([text])`.
pub fn theme_manager_update_name_action(name: &str) -> ShellAction {
    theme_manager_call(
        "update_theme_editor_name",
        vec![HostArg::Str(name.to_owned())],
    )
}

/// `update_theme_editor_role_color([role, hex])` with the exact Host role id.
pub fn theme_manager_update_role_action(role: &str, hex: &str) -> ShellAction {
    theme_manager_call(
        "update_theme_editor_role_color",
        vec![HostArg::Str(role.to_owned()), HostArg::Str(hex.to_owned())],
    )
}

/// `update_theme_editor_ansi_color([index, hex])` — index is a JSON integer.
pub fn theme_manager_update_ansi_action(index: i32, hex: &str) -> ShellAction {
    theme_manager_call(
        "update_theme_editor_ansi_color",
        vec![HostArg::Int(i64::from(index)), HostArg::Str(hex.to_owned())],
    )
}

/// `save_theme_editor` (save and close).
pub fn theme_manager_save_editor_action() -> ShellAction {
    theme_manager_call("save_theme_editor", Vec::new())
}

// ---------------------------------------------------------------------------
// Focus model
// ---------------------------------------------------------------------------

/// Global / creation buttons that stay in the manager chrome. Row-level
/// actions (Edit / Duplicate / Delete) are only offered by the row context
/// menu, never by a toolbar button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeManagerToolbarButton {
    New,
    ApplyDefault,
    Close,
}

/// Keyboard focus target inside the manager card (list + visible buttons).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeManagerFocus {
    List,
    New,
    ApplyDefault,
    Close,
}

/// Tab order over the list and the visible manager buttons. The row context
/// menu is a pointer-only local menu and is not part of the Tab ring.
pub const THEME_MANAGER_FOCUS_ORDER: [ThemeManagerFocus; 4] = [
    ThemeManagerFocus::List,
    ThemeManagerFocus::New,
    ThemeManagerFocus::ApplyDefault,
    ThemeManagerFocus::Close,
];

impl ThemeManagerFocus {
    /// Toolbar button corresponding to a focus target (`None` for the list).
    #[must_use]
    pub fn toolbar_button(self) -> Option<ThemeManagerToolbarButton> {
        match self {
            ThemeManagerFocus::List => None,
            ThemeManagerFocus::New => Some(ThemeManagerToolbarButton::New),
            ThemeManagerFocus::ApplyDefault => Some(ThemeManagerToolbarButton::ApplyDefault),
            ThemeManagerFocus::Close => Some(ThemeManagerToolbarButton::Close),
        }
    }

    #[must_use]
    pub fn from_button(button: ThemeManagerToolbarButton) -> Self {
        match button {
            ThemeManagerToolbarButton::New => ThemeManagerFocus::New,
            ThemeManagerToolbarButton::ApplyDefault => ThemeManagerFocus::ApplyDefault,
            ThemeManagerToolbarButton::Close => ThemeManagerFocus::Close,
        }
    }
}

/// Cycle manager focus across [`THEME_MANAGER_FOCUS_ORDER`] (wrapping).
#[must_use]
pub fn theme_manager_next_focus(current: ThemeManagerFocus, forward: bool) -> ThemeManagerFocus {
    let index = THEME_MANAGER_FOCUS_ORDER
        .iter()
        .position(|candidate| *candidate == current)
        .unwrap_or(0) as isize;
    let len = THEME_MANAGER_FOCUS_ORDER.len() as isize;
    let delta = if forward { 1 } else { -1 };
    THEME_MANAGER_FOCUS_ORDER[((index + delta).rem_euclid(len)) as usize]
}

/// Enablement of one manager chrome button from the Host-projected state and
/// the local pending guard. A pending call or a non-manager layer disables
/// every manager button. New / Duplicate need a selected row; only a selected
/// non-default theme can be applied as default.
#[must_use]
pub fn theme_manager_toolbar_enabled(
    view: &ThemeManagerView,
    pending: bool,
    button: ThemeManagerToolbarButton,
) -> bool {
    if pending || !view.visible || view.editor_open || view.remove_confirm_visible {
        return false;
    }
    let selected = view.selected_row_ref();
    match button {
        ThemeManagerToolbarButton::New => selected.is_some(),
        ThemeManagerToolbarButton::ApplyDefault => {
            selected.is_some() && !view.selected_is_current_default()
        }
        ThemeManagerToolbarButton::Close => true,
    }
}

/// Actions offered by the per-row right-click menu (the old Slint
/// `theme_manager.slint` menu: Clone / Edit / Delete).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeManagerRowMenuAction {
    Edit,
    Duplicate,
    Delete,
}

/// Local row context-menu state: the right-clicked row id, the anchor point
/// in window space and the window viewport captured when the menu opened
/// (used to clamp the card inside the window). The menu is pointer-only;
/// Esc / an outside click dismisses it without touching the Host.
#[derive(Debug, Clone, PartialEq)]
pub struct ThemeManagerRowMenu {
    pub row_id: String,
    pub anchor_x: f32,
    pub anchor_y: f32,
    pub viewport_width: f32,
    pub viewport_height: f32,
}

/// Estimated size `(width, height)` of the row-menu card: 200 px wide, three
/// 28 px items, one hairline separator (`my_1`), `gap_1` between the four
/// children and `p_1` padding. Used only to keep the card inside the viewport.
const THEME_MANAGER_ROW_MENU_SIZE: (f32, f32) = (200.0, 113.0);

/// Whether one row-menu action is currently allowed for `row_id`. Built-in
/// rows cannot be edited or deleted; Duplicate stays available for them.
#[must_use]
pub fn theme_manager_row_menu_enabled(
    view: &ThemeManagerView,
    pending: bool,
    row_id: &str,
    action: ThemeManagerRowMenuAction,
) -> bool {
    if pending || !view.visible || theme_manager_active_layer(view) != ThemeManagerLayer::Manager {
        return false;
    }
    let Some(row) = view
        .rows
        .iter()
        .find(|row| row.id == row_id && !row.id.is_empty())
    else {
        return false;
    };
    match action {
        ThemeManagerRowMenuAction::Edit | ThemeManagerRowMenuAction::Delete => !row.builtin,
        ThemeManagerRowMenuAction::Duplicate => true,
    }
}

/// The four editable role colors, in Host order. `host_id` strings are the
/// exact ids accepted by `update_theme_editor_role_color`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeEditorRole {
    Foreground,
    Background,
    Cursor,
    Selection,
}

impl ThemeEditorRole {
    /// Canonical Host order (foreground, background, cursor, selection).
    pub const ALL: [ThemeEditorRole; 4] = [
        ThemeEditorRole::Foreground,
        ThemeEditorRole::Background,
        ThemeEditorRole::Cursor,
        ThemeEditorRole::Selection,
    ];

    /// Exact Host role id for `update_theme_editor_role_color`.
    #[must_use]
    pub fn host_id(self) -> &'static str {
        match self {
            ThemeEditorRole::Foreground => "foreground",
            ThemeEditorRole::Background => "background",
            ThemeEditorRole::Cursor => "cursor",
            ThemeEditorRole::Selection => "selection",
        }
    }

    /// Localized role label.
    #[must_use]
    pub fn label(self) -> &'static str {
        theme_manager_tr(match self {
            ThemeEditorRole::Foreground => "Foreground",
            ThemeEditorRole::Background => "Background",
            ThemeEditorRole::Cursor => "Cursor",
            ThemeEditorRole::Selection => "Selection",
        })
    }
}

/// One editable theme-editor text field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThemeEditorField {
    Name,
    Role(ThemeEditorRole),
    Ansi(u8),
}

impl ThemeEditorField {
    /// Stable id suffix for the clickable color chip of this field, or `None`
    /// for the text-only theme name.
    #[must_use]
    pub fn color_key(&self) -> Option<String> {
        match self {
            ThemeEditorField::Name => None,
            ThemeEditorField::Role(role) => Some(format!("role-{}", role.host_id())),
            ThemeEditorField::Ansi(index) => Some(format!("ansi-{index}")),
        }
    }
}

/// Keyboard focus target inside the editor card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeEditorFocus {
    Name,
    Role(ThemeEditorRole),
    Ansi(u8),
    Save,
    Close,
}

impl ThemeEditorFocus {
    /// The text field edited when this focus target is active, if any.
    #[must_use]
    pub fn text_field(self) -> Option<ThemeEditorField> {
        match self {
            ThemeEditorFocus::Name => Some(ThemeEditorField::Name),
            ThemeEditorFocus::Role(role) => Some(ThemeEditorField::Role(role)),
            ThemeEditorFocus::Ansi(index) => Some(ThemeEditorField::Ansi(index)),
            ThemeEditorFocus::Save | ThemeEditorFocus::Close => None,
        }
    }

    /// Focus target for a text field.
    #[must_use]
    pub fn from_text_field(field: ThemeEditorField) -> Self {
        match field {
            ThemeEditorField::Name => ThemeEditorFocus::Name,
            ThemeEditorField::Role(role) => ThemeEditorFocus::Role(role),
            ThemeEditorField::Ansi(index) => ThemeEditorFocus::Ansi(index),
        }
    }
}

/// Tab order of the editor card. For a built-in (read-only) editor only Close
/// is reachable; otherwise Name → 4 roles → 16 ANSI → Save → Close (23 stops,
/// wrapping).
#[must_use]
pub fn theme_editor_focus_order(view: &ThemeManagerView) -> Vec<ThemeEditorFocus> {
    if view.editor_builtin {
        return vec![ThemeEditorFocus::Close];
    }
    let mut order = Vec::with_capacity(23);
    order.push(ThemeEditorFocus::Name);
    for role in ThemeEditorRole::ALL {
        order.push(ThemeEditorFocus::Role(role));
    }
    for index in 0u8..16 {
        order.push(ThemeEditorFocus::Ansi(index));
    }
    order.push(ThemeEditorFocus::Save);
    order.push(ThemeEditorFocus::Close);
    order
}

/// Cycle editor focus; a built-in editor stays on Close.
#[must_use]
pub fn theme_editor_next_focus(
    view: &ThemeManagerView,
    current: ThemeEditorFocus,
    forward: bool,
) -> ThemeEditorFocus {
    let order = theme_editor_focus_order(view);
    if order.len() == 1 {
        return order[0];
    }
    let index = order
        .iter()
        .position(|candidate| *candidate == current)
        .unwrap_or(0) as isize;
    let len = order.len() as isize;
    let delta = if forward { 1 } else { -1 };
    order[((index + delta).rem_euclid(len)) as usize]
}

/// Initial focus when the editor opens: the name field for an editable theme,
/// Close for a read-only built-in editor.
#[must_use]
pub fn theme_editor_initial_focus(view: &ThemeManagerView) -> ThemeEditorFocus {
    if view.editor_builtin {
        ThemeEditorFocus::Close
    } else {
        ThemeEditorFocus::Name
    }
}

/// Whether Save may dispatch. A built-in editor, a pending call or a projected
/// remove confirmation disables it.
#[must_use]
pub fn theme_manager_editor_save_enabled(view: &ThemeManagerView, pending: bool) -> bool {
    view.visible
        && view.editor_open
        && !view.editor_builtin
        && !pending
        && !view.remove_confirm_visible
}

/// Host-projected value of one editor field. Out-of-range ANSI indices read as
/// an empty string so all 16 inputs stay rendered.
#[must_use]
pub fn theme_editor_field_value<'a>(
    view: &'a ThemeManagerView,
    field: &ThemeEditorField,
) -> &'a str {
    match field {
        ThemeEditorField::Name => &view.editor_name,
        ThemeEditorField::Role(role) => match role {
            ThemeEditorRole::Foreground => &view.editor_foreground,
            ThemeEditorRole::Background => &view.editor_background,
            ThemeEditorRole::Cursor => &view.editor_cursor,
            ThemeEditorRole::Selection => &view.editor_selection,
        },
        ThemeEditorField::Ansi(index) => view
            .editor_ansi
            .get(usize::from(*index))
            .map(String::as_str)
            .unwrap_or(""),
    }
}

/// The full-value `ui_call` for one edited field.
#[must_use]
pub fn theme_editor_field_update_action(field: &ThemeEditorField, value: &str) -> ShellAction {
    match field {
        ThemeEditorField::Name => theme_manager_update_name_action(value),
        ThemeEditorField::Role(role) => theme_manager_update_role_action(role.host_id(), value),
        ThemeEditorField::Ansi(index) => theme_manager_update_ansi_action(i32::from(*index), value),
    }
}

// ---------------------------------------------------------------------------
// Local state: focus, pending calls, inline errors, editor echo buffers
// ---------------------------------------------------------------------------

/// Host calls that can be in flight from the Terminal Styles modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeManagerPending {
    ApplyDefault,
    Clone,
    Delete,
    Save,
}

impl ThemeManagerPending {
    /// Exact Host UI-call method whose worker error status resolves this
    /// pending call (`"<method>: <detail>"`).
    #[must_use]
    pub fn host_method(self) -> &'static str {
        match self {
            ThemeManagerPending::ApplyDefault => "apply_theme_manager_selection",
            ThemeManagerPending::Clone => "clone_color_theme",
            ThemeManagerPending::Delete => "confirm_delete_color_theme",
            ThemeManagerPending::Save => "save_theme_editor",
        }
    }

    /// Inline failure shown when the call did not resolve within
    /// [`THEME_MANAGER_TIMEOUT`] (English template, localized by
    /// [`theme_manager_tr`]).
    #[must_use]
    pub fn timeout_message(self) -> &'static str {
        match self {
            ThemeManagerPending::ApplyDefault => {
                "Applying the default theme did not complete. Try again."
            }
            ThemeManagerPending::Clone => "Cloning the style did not complete. Try again.",
            ThemeManagerPending::Delete => "Deleting the style did not complete. Try again.",
            ThemeManagerPending::Save => "Saving the style did not complete. Try again.",
        }
    }

    /// Inline failure with a worker-error detail appended verbatim.
    #[must_use]
    pub fn error_message(self, detail: &str) -> String {
        let detail = detail.trim();
        if detail.is_empty() {
            return theme_manager_tr(self.timeout_message()).to_owned();
        }
        let prefix = theme_manager_tr(match self {
            ThemeManagerPending::ApplyDefault => "Could not apply the default style: ",
            ThemeManagerPending::Clone => "Could not clone the style: ",
            ThemeManagerPending::Delete => "Could not delete the style: ",
            ThemeManagerPending::Save => "Could not save the style: ",
        });
        format!("{prefix}{detail}")
    }
}

/// One local editor text draft. While `pending_echo` is true the local value
/// is authoritative over a late Host projection that has not caught up yet;
/// the draft is dropped once the Host value equals it (or the editor closes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThemeEditorDraft {
    pub field: ThemeEditorField,
    pub value: String,
    pub pending_echo: bool,
}

/// Local scroll state for the Terminal Styles list, kept beside (not inside)
/// [`ThemeManagerState`] because GPUI's [`ScrollHandle`] is shared with the
/// rendered element tree rather than being a comparable value snapshot.
#[derive(Default)]
pub struct ThemeManagerScrollState {
    handle: ScrollHandle,
    seen: Option<(usize, String)>,
}

impl ThemeManagerScrollState {
    /// Handle passed to the row list's `.track_scroll(...)`.
    #[must_use]
    pub fn handle(&self) -> &ScrollHandle {
        &self.handle
    }

    /// Observe a projection and request a scroll when the manager layer
    /// (re)appears or its Host-selected row changes. Returns the row index when
    /// a request was queued, else `None`.
    ///
    /// Editor / delete-confirmation layers replace the list, so they reset the
    /// remembered selection; returning to the manager layer then scrolls the
    /// current Host selection into view (clone → save, apply, delete, cancel,
    /// close → reopen). `ScrollHandle::scroll_to_item` scrolls only the minimal
    /// distance needed, so a selected row already on screen does not move the
    /// user's manual scroll position.
    pub fn observe(&mut self, view: &ThemeManagerView) -> Option<usize> {
        let key = theme_manager_scroll_target(view)
            .and_then(|index| view.rows.get(index).map(|row| (index, row.id.clone())));
        if key.is_none() {
            self.seen = None;
            return None;
        }
        if key == self.seen {
            return None;
        }
        let (index, _) = key.clone()?;
        self.seen = key;
        self.handle.scroll_to_item(index);
        Some(index)
    }
}

/// Local state for the Terminal Styles modal: focus, pending Host call guard,
/// inline error and the editor's echo-guarded text drafts. Row / selection /
/// editor / confirmation facts stay Host-owned in [`ThemeManagerView`].
#[derive(Debug, Clone, PartialEq)]
pub struct ThemeManagerState {
    /// Whether the previous `sync` saw the manager open (local state seeded).
    pub rendered_open: bool,
    /// Keyboard focus inside the manager card.
    pub focus: ThemeManagerFocus,
    /// Host call currently in flight, if any.
    pub pending: Option<ThemeManagerPending>,
    /// When the in-flight call was dispatched (timeout anchor).
    pub pending_started: Option<Instant>,
    /// Host id the in-flight call targets (row / theme being applied, cloned,
    /// deleted or saved).
    pub pending_target: String,
    /// Worker status text when the call started (baseline for Clone's plain
    /// failure status).
    pub pending_status_baseline: String,
    /// Inline failure (worker error / timeout), shown in the active layer.
    pub inline_error: Option<String>,
    /// Right-click context menu for one theme row (Edit / Duplicate / Delete),
    /// if open. Local pointer-only state; never Host-projected.
    pub row_menu: Option<ThemeManagerRowMenu>,
    /// Snapshot of the row menu that just closed, kept only for the
    /// `CLOSE_MS` opacity fade-out. `row_menu` is already `None`; the ghost is
    /// non-interactive and never receives input.
    pub row_menu_closing: Option<ThemeManagerRowMenu>,
    /// Monotonic id for each row-menu fade-out (fresh animation key and
    /// stale-timer guard).
    pub row_menu_close_serial: u64,
    /// Whether the previous sync saw the editor open.
    pub rendered_editor_open: bool,
    /// Editor id the drafts belong to.
    pub rendered_editor_id: String,
    /// Keyboard focus inside the editor card.
    pub editor_focus: ThemeEditorFocus,
    /// Echo-guarded local drafts, keyed by field.
    pub editor_drafts: Vec<ThemeEditorDraft>,
    /// Caret + selection of the focused editor field (char indices into the
    /// displayed value).
    pub editor_caret: Caret,
    /// Field `editor_caret` belongs to; switching fields re-seeds at the end.
    editor_caret_field: Option<ThemeEditorField>,
    /// True while the native color picker (`ChooseColorW`) is open on the
    /// background executor. Only one color dialog may be in flight at a time;
    /// cleared by the foreground completion regardless of how it closed.
    pub color_pick_in_flight: bool,
}

impl Default for ThemeManagerState {
    fn default() -> Self {
        Self {
            rendered_open: false,
            focus: ThemeManagerFocus::List,
            pending: None,
            pending_started: None,
            pending_target: String::new(),
            pending_status_baseline: String::new(),
            inline_error: None,
            row_menu: None,
            row_menu_closing: None,
            row_menu_close_serial: 0,
            rendered_editor_open: false,
            rendered_editor_id: String::new(),
            editor_focus: ThemeEditorFocus::Name,
            editor_drafts: Vec::new(),
            editor_caret: Caret::default(),
            editor_caret_field: None,
            color_pick_in_flight: false,
        }
    }
}

impl ThemeManagerState {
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
    pub fn open_row_menu(&mut self, menu: ThemeManagerRowMenu) {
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

    /// Synchronize local state with the Host projection using the default
    /// clock. An empty worker status is assumed (tests / paint-only callers
    /// that do not need status-based failure resolution).
    pub fn sync(&mut self, view: &ThemeManagerView) {
        self.sync_at(view, "", Instant::now());
    }

    /// Synchronize local state with the Host projection, the latest worker
    /// status text and an explicit clock.
    ///
    /// * `visible == false`: clear every local buffer / pending / error.
    /// * Fresh open: seed focus and clear every transient flag.
    /// * Pending calls resolve from the projection first, then from the worker
    ///   status text, then from the timeout.
    /// * Editor drafts follow the Host field values with the echo guard.
    pub fn sync_at(&mut self, view: &ThemeManagerView, status_text: &str, now: Instant) {
        if !view.visible {
            let color_pick_in_flight = self.color_pick_in_flight;
            *self = Self::default();
            self.color_pick_in_flight = color_pick_in_flight;
            return;
        }
        if !self.rendered_open {
            // Fresh open: drop every transient flag from a previous session.
            let color_pick_in_flight = self.color_pick_in_flight;
            *self = Self::default();
            self.rendered_open = true;
            self.color_pick_in_flight = color_pick_in_flight;
        }
        self.resolve_pending_from_view(view);
        self.sync_editor(view);
        // The row menu only lives over the manager layer: a pending call, the
        // Host-projected editor or the delete confirmation dismisses it.
        if self.pending.is_some() || theme_manager_active_layer(view) != ThemeManagerLayer::Manager
        {
            self.close_row_menu();
        }
        if self.pending.is_some() {
            self.observe_status_text(status_text);
        }
        if self.pending.is_some() {
            self.observe_timeout(now);
        }
    }

    /// Clear the pending call fields.
    fn clear_pending(&mut self) {
        self.pending = None;
        self.pending_started = None;
        self.pending_target.clear();
        self.pending_status_baseline.clear();
    }

    /// Resolve the in-flight call from the Host projection only. Nothing is
    /// ever assumed changed: each variant waits for its concrete Host signal.
    fn resolve_pending_from_view(&mut self, view: &ThemeManagerView) {
        let Some(pending) = self.pending else {
            return;
        };
        let target = self.pending_target.as_str();
        let resolved = match pending {
            ThemeManagerPending::ApplyDefault => {
                !target.is_empty()
                    && (view.rows.iter().any(|row| row.id == target && row.current)
                        || (view.selected_is_default
                            && view.selected_row_ref().is_some_and(|row| row.id == target)))
            }
            ThemeManagerPending::Clone => view.editor_open,
            ThemeManagerPending::Delete => {
                !target.is_empty() && !view.rows.iter().any(|row| row.id == target)
            }
            ThemeManagerPending::Save => !view.editor_open,
        };
        if resolved {
            self.clear_pending();
            self.inline_error = None;
        }
    }

    /// Resolve an in-flight call from the worker failure status.
    ///
    /// * `"<method>: <detail>"` (worker `UiCall` error) resolves any pending
    ///   call with the localized prefix + detail.
    /// * Clone also fails from a **changed non-empty plain status** because
    ///   its Host implementation reports errors through `fail_status` (which
    ///   writes plain error text into `status_text`). Success for Clone opens
    ///   the editor in the same projection and is resolved by
    ///   [`Self::resolve_pending_from_view`] before this runs.
    fn observe_status_text(&mut self, status_text: &str) {
        let Some(pending) = self.pending else {
            return;
        };
        let trimmed = status_text.trim();
        let mut failure: Option<String> = None;
        if let Some(rest) = trimmed.strip_prefix(pending.host_method()) {
            if let Some(detail) = rest.strip_prefix(':') {
                failure = Some(pending.error_message(detail.trim()));
            }
        }
        if failure.is_none()
            && matches!(pending, ThemeManagerPending::Clone)
            && !trimmed.is_empty()
            && trimmed != self.pending_status_baseline.trim()
        {
            failure = Some(pending.error_message(trimmed));
        }
        if let Some(message) = failure {
            self.clear_pending();
            self.inline_error = Some(message);
        }
    }

    /// Drop an in-flight call that has not resolved within
    /// [`THEME_MANAGER_TIMEOUT`]; the active layer stays open with an inline
    /// failure and nothing is assumed changed.
    pub fn observe_timeout(&mut self, now: Instant) {
        let Some(pending) = self.pending else {
            return;
        };
        let expired = self
            .pending_started
            .is_some_and(|started| now.saturating_duration_since(started) >= THEME_MANAGER_TIMEOUT);
        if expired {
            self.clear_pending();
            self.inline_error = Some(theme_manager_tr(pending.timeout_message()).to_owned());
        }
    }

    // ---- Editor: open / close transitions and echo-guarded drafts ---------

    /// Follow the Host editor open/close transition and sync local drafts.
    fn sync_editor(&mut self, view: &ThemeManagerView) {
        if view.editor_open {
            let editor_changed =
                !self.rendered_editor_open || self.rendered_editor_id != view.editor_id;
            if editor_changed {
                self.rendered_editor_open = true;
                self.rendered_editor_id = view.editor_id.clone();
                self.editor_drafts.clear();
                self.editor_caret = Caret::default();
                self.editor_caret_field = None;
                self.editor_focus = theme_editor_initial_focus(view);
                self.inline_error = None;
            } else {
                self.editor_drafts.retain(|draft| {
                    let host = theme_editor_field_value(view, &draft.field);
                    if host == draft.value {
                        // Echo arrived: the Host caught up with the draft.
                        false
                    } else {
                        // Keep local text while its echo is outstanding; drop
                        // stale drafts if the Host moved independently.
                        draft.pending_echo
                    }
                });
                if view.editor_builtin {
                    // A read-only editor has exactly one focus target.
                    self.editor_focus = ThemeEditorFocus::Close;
                }
            }
        } else if self.rendered_editor_open {
            self.rendered_editor_open = false;
            self.rendered_editor_id.clear();
            self.editor_drafts.clear();
            self.editor_caret = Caret::default();
            self.editor_caret_field = None;
            self.editor_focus = ThemeEditorFocus::Name;
        }
    }

    /// Whether the focused editor text may be edited right now: editable
    /// (non-built-in) open editor in the editor layer with no pending call.
    #[must_use]
    pub fn editor_editable(&self, view: &ThemeManagerView) -> bool {
        view.visible
            && view.editor_open
            && !view.editor_builtin
            && self.pending.is_none()
            && !view.remove_confirm_visible
    }

    /// Displayed / authoritative value of one editor field: the local draft
    /// while its echo is outstanding, else the Host-projected value.
    #[must_use]
    pub fn editor_value<'a>(
        &'a self,
        view: &'a ThemeManagerView,
        field: &ThemeEditorField,
    ) -> &'a str {
        if let Some(draft) = self
            .editor_drafts
            .iter()
            .find(|draft| &draft.field == field)
        {
            return draft.value.as_str();
        }
        theme_editor_field_value(view, field)
    }

    fn store_editor_draft(&mut self, field: ThemeEditorField, value: String) {
        if let Some(draft) = self
            .editor_drafts
            .iter_mut()
            .find(|draft| draft.field == field)
        {
            draft.value = value;
            draft.pending_echo = true;
        } else {
            self.editor_drafts.push(ThemeEditorDraft {
                field,
                value,
                pending_echo: true,
            });
        }
    }

    /// Append typed / pasted single-line text to one editor field (starting
    /// from the Host value or the outstanding draft). Returns `true` when the
    /// value changed; the caller dispatches the full-value update call.
    ///
    /// Text is inserted at the field's caret (seeded at the end when the field
    /// is first entered) and replaces any selection.
    pub fn editor_append(
        &mut self,
        view: &ThemeManagerView,
        field: ThemeEditorField,
        text: &str,
    ) -> bool {
        if !self.editor_editable(view) {
            return false;
        }
        let filtered: String = text.chars().filter(|ch| !ch.is_control()).collect();
        if filtered.is_empty() {
            return false;
        }
        self.seed_editor_caret(view, &field);
        let mut value = self.editor_value(view, &field).to_owned();
        let mut caret = self.editor_caret;
        if !text_edit::insert(&mut value, &mut caret, &filtered) {
            return false;
        }
        self.editor_caret = caret;
        self.store_editor_draft(field, value);
        self.inline_error = None;
        true
    }

    /// Make the caret belong to `field`: the first edit / paint after entering
    /// a field seeds a collapsed caret at the end of its displayed value.
    fn seed_editor_caret(&mut self, view: &ThemeManagerView, field: &ThemeEditorField) {
        if self.editor_caret_field.as_ref() != Some(field) {
            self.editor_caret = Caret::end_of(self.editor_value(view, field));
            self.editor_caret_field = Some(field.clone());
        }
    }

    /// Caret used to paint `field`: the live caret when it belongs to that
    /// field, otherwise a collapsed caret at the end of the displayed value.
    #[must_use]
    pub fn editor_caret_for(&self, view: &ThemeManagerView, field: &ThemeEditorField) -> Caret {
        if self.editor_caret_field.as_ref() == Some(field) {
            let mut caret = self.editor_caret;
            caret.clamp(self.editor_value(view, field));
            caret
        } else {
            Caret::end_of(self.editor_value(view, field))
        }
    }

    /// Clear the field/caret association so the next entered / edited field
    /// starts with the caret at the end of its value.
    pub fn reset_editor_caret(&mut self) {
        self.editor_caret_field = None;
    }

    /// Replace one editor field with a picked color (native color dialog),
    /// storing the echo-guarded draft exactly like a typed value. Returns
    /// `true` when the field accepted the value; the caller dispatches the
    /// same full-value Host action (`update_theme_editor_role_color` /
    /// `update_theme_editor_ansi_color`) as typing would.
    pub fn editor_set_value(
        &mut self,
        view: &ThemeManagerView,
        field: ThemeEditorField,
        value: &str,
    ) -> bool {
        if !self.editor_editable(view) {
            return false;
        }
        let value = value.trim();
        if value.is_empty() {
            return false;
        }
        let caret = Caret::end_of(value);
        self.store_editor_draft(field.clone(), value.to_owned());
        self.editor_caret_field = Some(field);
        self.editor_caret = caret;
        self.inline_error = None;
        true
    }

    /// Backspace one editor field. Returns `true` when the value changed.
    pub fn editor_backspace(&mut self, view: &ThemeManagerView, field: ThemeEditorField) -> bool {
        if !self.editor_editable(view) {
            return false;
        }
        self.seed_editor_caret(view, &field);
        let mut value = self.editor_value(view, &field).to_owned();
        let mut caret = self.editor_caret;
        if !text_edit::backspace(&mut value, &mut caret) {
            return false;
        }
        self.editor_caret = caret;
        self.store_editor_draft(field, value);
        self.inline_error = None;
        true
    }

    /// Delete forward in one editor field. Returns `true` when the value
    /// changed.
    pub fn editor_delete(&mut self, view: &ThemeManagerView, field: ThemeEditorField) -> bool {
        if !self.editor_editable(view) {
            return false;
        }
        self.seed_editor_caret(view, &field);
        let mut value = self.editor_value(view, &field).to_owned();
        let mut caret = self.editor_caret;
        if !text_edit::delete(&mut value, &mut caret) {
            return false;
        }
        self.editor_caret = caret;
        self.store_editor_draft(field, value);
        self.inline_error = None;
        true
    }

    /// Move the caret of one editor field (Left / Right / Home / End / word
    /// jumps); with `extend` (Shift held) the selection anchor is kept. Local
    /// only: the buffer text does not change, so no Host call is dispatched.
    pub fn editor_move_caret(
        &mut self,
        view: &ThemeManagerView,
        field: &ThemeEditorField,
        motion: Motion,
        extend: bool,
    ) -> bool {
        if !self.editor_editable(view) {
            return false;
        }
        self.seed_editor_caret(view, field);
        let value = self.editor_value(view, field).to_owned();
        text_edit::move_caret(&value, &mut self.editor_caret, motion, extend)
    }

    /// Select all text of one editor field (Ctrl+A). Local only.
    pub fn editor_select_all(&mut self, view: &ThemeManagerView, field: &ThemeEditorField) -> bool {
        if !self.editor_editable(view) {
            return false;
        }
        self.seed_editor_caret(view, field);
        let value = self.editor_value(view, field).to_owned();
        text_edit::select_all(&value, &mut self.editor_caret)
    }

    /// Selected text of one editor field (Ctrl+C), if any. Never reads a
    /// secret: editor fields are the visible theme name / hex values.
    #[must_use]
    pub fn editor_copy_selection(
        &self,
        view: &ThemeManagerView,
        field: &ThemeEditorField,
    ) -> Option<String> {
        let value = self.editor_value(view, field);
        let caret = self.editor_caret_for(view, field);
        caret.selection(value).map(str::to_owned)
    }

    /// Cut the selection of one editor field (Ctrl+X): returns the removed
    /// text and stores the echo-guarded draft like backspace does.
    pub fn editor_cut_selection(
        &mut self,
        view: &ThemeManagerView,
        field: ThemeEditorField,
    ) -> Option<String> {
        if !self.editor_editable(view) {
            return None;
        }
        self.seed_editor_caret(view, &field);
        let mut value = self.editor_value(view, &field).to_owned();
        let mut caret = self.editor_caret;
        let cut = text_edit::cut(&mut value, &mut caret)?;
        self.editor_caret = caret;
        self.store_editor_draft(field, value);
        self.inline_error = None;
        Some(cut)
    }

    /// The full-value update `ui_call` for the current value of `field`.
    #[must_use]
    pub fn editor_field_action(
        &self,
        view: &ThemeManagerView,
        field: &ThemeEditorField,
    ) -> ShellAction {
        theme_editor_field_update_action(field, self.editor_value(view, field))
    }

    // ---- Pending call guards ----------------------------------------------

    /// Start `apply_theme_manager_selection`. Requires a visible manager in
    /// the manager layer, a selected non-default row and no in-flight call.
    pub fn begin_apply(
        &mut self,
        view: &ThemeManagerView,
        status_text: &str,
        now: Instant,
    ) -> bool {
        if self.pending.is_some()
            || !view.visible
            || view.editor_open
            || view.remove_confirm_visible
        {
            return false;
        }
        let Some(row) = view.selected_row_ref() else {
            return false;
        };
        if row.current || view.selected_is_default || row.id.is_empty() {
            return false;
        }
        self.start_pending(
            ThemeManagerPending::ApplyDefault,
            row.id.clone(),
            status_text,
            now,
        );
        true
    }

    /// Start `clone_color_theme([id])`. Requires a selected row, a closed
    /// editor and no in-flight call.
    pub fn begin_clone(
        &mut self,
        view: &ThemeManagerView,
        status_text: &str,
        now: Instant,
    ) -> bool {
        if self.pending.is_some()
            || !view.visible
            || view.editor_open
            || view.remove_confirm_visible
        {
            return false;
        }
        let Some(row) = view.selected_row_ref() else {
            return false;
        };
        if row.id.is_empty() {
            return false;
        }
        self.start_pending(ThemeManagerPending::Clone, row.id.clone(), status_text, now);
        true
    }

    /// Start `confirm_delete_color_theme` from the projected confirmation.
    /// Requires `theme_manager_remove_confirm_visible` and a resolvable
    /// non-built-in target; Enter / Space never reach this from the router.
    pub fn begin_delete(
        &mut self,
        view: &ThemeManagerView,
        status_text: &str,
        now: Instant,
    ) -> bool {
        if self.pending.is_some() || !view.visible || !view.remove_confirm_visible {
            return false;
        }
        let Some(target) = theme_manager_delete_target(view) else {
            return false;
        };
        self.start_pending(ThemeManagerPending::Delete, target, status_text, now);
        true
    }

    /// Start `save_theme_editor` (save and close; never changes the global
    /// default theme). Requires an open, editable editor and no in-flight
    /// call.
    pub fn begin_save(&mut self, view: &ThemeManagerView, status_text: &str, now: Instant) -> bool {
        if self.pending.is_some()
            || !view.visible
            || !view.editor_open
            || view.editor_builtin
            || view.remove_confirm_visible
        {
            return false;
        }
        self.start_pending(
            ThemeManagerPending::Save,
            view.editor_id.clone(),
            status_text,
            now,
        );
        true
    }

    fn start_pending(
        &mut self,
        pending: ThemeManagerPending,
        target: String,
        status_text: &str,
        now: Instant,
    ) {
        self.pending = Some(pending);
        self.pending_started = Some(now);
        self.pending_target = target;
        self.pending_status_baseline = status_text.to_owned();
        self.inline_error = None;
    }
}

impl ThemeManagerState {
    /// Right-click context-menu capability snapshot for the focused editor
    /// text field (theme name / role hex / ANSI hex).
    #[must_use]
    pub(crate) fn text_menu_caps(
        &self,
        view: &ThemeManagerView,
    ) -> crate::view::text_context_menu::TextMenuCaps {
        let Some(field) = self.editor_focus.text_field() else {
            return crate::view::text_context_menu::TextMenuCaps::default();
        };
        crate::view::text_context_menu::TextMenuCaps {
            has_selection: self.editor_caret_for(view, &field).has_selection(),
            has_text: !self.editor_value(view, &field).is_empty(),
            editable: self.editor_editable(view),
            masked: false,
            paste_available: false,
        }
    }
}

// ---------------------------------------------------------------------------
// Keyboard router (pure)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemeManagerKeyMods {
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
    pub platform: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThemeManagerKeyIntent {
    /// Swallow the key, do nothing.
    Ignore,
    /// Esc while the local row context menu is open: dismiss only the menu.
    DismissRowMenu,
    /// Esc / × / backdrop in the manager: `close_theme_manager`.
    CloseManager,
    /// Esc in the destructive confirmation: `cancel_delete_color_theme`.
    /// There is deliberately **no** confirm intent: only the red button click
    /// dispatches `confirm_delete_color_theme`.
    CancelConfirm,
    /// Esc / cancel in the editor: `close_theme_editor` (manager stays open).
    CancelEditor,
    /// Enter / Space on Save, or Enter in a text field: `save_theme_editor`.
    SaveEditor,
    AppendText(String),
    Backspace,
    /// Delete forward in the focused editor field (selection first).
    DeleteForward,
    /// Move the editor caret; `true` = keep the selection anchor (Shift held).
    MoveCaret(Motion, bool),
    /// Ctrl+A in the focused editor field.
    SelectAll,
    /// Ctrl+C: copy the focused editor field's selection.
    CopySelection,
    /// Ctrl+X: cut the focused editor field's selection.
    CutSelection,
    /// Ctrl+V into the focused editor field.
    Paste,
    FocusNext,
    FocusPrev,
    /// Move the Host selection by `delta` rows (Up = -1, Down = +1).
    MoveSelection(isize),
    /// Enter / Space on the focused manager toolbar button.
    ActivateFocus,
}

/// Pure key router: maps a keydown plus the current view / local state to one
/// intent. Every key in every Terminal Styles layer yields an intent (never
/// leaks). Pending calls and the destructive confirmation deliberately produce
/// only safe intents: Enter / Space never confirm a delete.
#[must_use]
pub fn theme_manager_key_intent(
    view: &ThemeManagerView,
    state: &ThemeManagerState,
    key: &str,
    key_char: Option<&str>,
    prefer_character_input: bool,
    mods: ThemeManagerKeyMods,
) -> ThemeManagerKeyIntent {
    if state.pending.is_some() {
        return ThemeManagerKeyIntent::Ignore;
    }
    // Row context menu: only Esc dismisses it; it owns the keyboard while open
    // so no key leaks to the manager behind it.
    if state.row_menu.is_some() {
        return match key {
            "escape" | "esc" => ThemeManagerKeyIntent::DismissRowMenu,
            _ => ThemeManagerKeyIntent::Ignore,
        };
    }
    let layer = theme_manager_active_layer(view);

    if layer == ThemeManagerLayer::DeleteConfirm {
        // Destructive confirmation: Esc cancels. Enter / Space / Tab /
        // printable keys do nothing — only a left click on the red button
        // can dispatch `confirm_delete_color_theme`.
        return if !mods.control && !mods.alt && !mods.platform && matches!(key, "escape" | "esc") {
            ThemeManagerKeyIntent::CancelConfirm
        } else {
            ThemeManagerKeyIntent::Ignore
        };
    }

    if layer == ThemeManagerLayer::Manager {
        if mods.control || mods.alt || mods.platform {
            return ThemeManagerKeyIntent::Ignore;
        }
        return match key {
            "escape" | "esc" => ThemeManagerKeyIntent::CloseManager,
            "tab" => {
                if mods.shift {
                    ThemeManagerKeyIntent::FocusPrev
                } else {
                    ThemeManagerKeyIntent::FocusNext
                }
            }
            "down" | "arrowdown" | "arrow_down" => ThemeManagerKeyIntent::MoveSelection(1),
            "up" | "arrowup" | "arrow_up" => ThemeManagerKeyIntent::MoveSelection(-1),
            "enter" | "return" | "space" => ThemeManagerKeyIntent::ActivateFocus,
            _ => ThemeManagerKeyIntent::Ignore,
        };
    }

    // ---- Editor layer ------------------------------------------------------
    let text_field = state.editor_focus.text_field();
    let can_type = !view.editor_builtin && text_field.is_some();

    // Dead keys / compose starts follow the other GPUI modals: only AltGr
    // (Ctrl+Alt) appends its produced character; compose starts are swallowed.
    if let Some(text) =
        quick_connect_prefer_text(prefer_character_input, mods.control, mods.alt, key_char)
    {
        return match (can_type, text) {
            (true, Some(text)) => ThemeManagerKeyIntent::AppendText(text.to_owned()),
            _ => ThemeManagerKeyIntent::Ignore,
        };
    }

    if mods.control || mods.alt || mods.platform {
        if mods.control && !mods.alt && !mods.platform {
            let letter = |target: char| {
                let target = target.to_string();
                key.eq_ignore_ascii_case(&target)
                    || key_char.is_some_and(|ch| ch.eq_ignore_ascii_case(&target))
            };
            let motion = match key {
                "left" | "arrowleft" | "arrow_left" => Some(Motion::WordLeft),
                "right" | "arrowright" | "arrow_right" => Some(Motion::WordRight),
                "home" => Some(Motion::Home),
                "end" => Some(Motion::End),
                _ => None,
            };
            if let Some(motion) = motion {
                return if can_type {
                    ThemeManagerKeyIntent::MoveCaret(motion, mods.shift)
                } else {
                    ThemeManagerKeyIntent::Ignore
                };
            }
            if can_type {
                if letter('v') {
                    return ThemeManagerKeyIntent::Paste;
                }
                if letter('a') {
                    return ThemeManagerKeyIntent::SelectAll;
                }
                if letter('c') {
                    return ThemeManagerKeyIntent::CopySelection;
                }
                if letter('x') {
                    return ThemeManagerKeyIntent::CutSelection;
                }
            }
        }
        return ThemeManagerKeyIntent::Ignore;
    }

    let save_enabled = theme_manager_editor_save_enabled(view, false);

    match key {
        "escape" | "esc" => ThemeManagerKeyIntent::CancelEditor,
        "tab" => {
            if mods.shift {
                ThemeManagerKeyIntent::FocusPrev
            } else {
                ThemeManagerKeyIntent::FocusNext
            }
        }
        "backspace" | "bs" => {
            if can_type {
                ThemeManagerKeyIntent::Backspace
            } else {
                ThemeManagerKeyIntent::Ignore
            }
        }
        "delete" | "del" => {
            if can_type {
                ThemeManagerKeyIntent::DeleteForward
            } else {
                ThemeManagerKeyIntent::Ignore
            }
        }
        "left" | "arrowleft" | "arrow_left" | "right" | "arrowright" | "arrow_right" | "home"
        | "end" => {
            if can_type {
                let motion = match key {
                    "left" | "arrowleft" | "arrow_left" => Motion::Left,
                    "right" | "arrowright" | "arrow_right" => Motion::Right,
                    "home" => Motion::Home,
                    _ => Motion::End,
                };
                ThemeManagerKeyIntent::MoveCaret(motion, mods.shift)
            } else {
                ThemeManagerKeyIntent::Ignore
            }
        }
        "enter" | "return" => match state.editor_focus {
            ThemeEditorFocus::Close => ThemeManagerKeyIntent::CancelEditor,
            ThemeEditorFocus::Save => {
                if save_enabled {
                    ThemeManagerKeyIntent::SaveEditor
                } else {
                    ThemeManagerKeyIntent::Ignore
                }
            }
            // Enter in an editable text field submits the non-destructive save.
            _ => {
                if can_type {
                    ThemeManagerKeyIntent::SaveEditor
                } else {
                    ThemeManagerKeyIntent::Ignore
                }
            }
        },
        "space" => {
            if can_type {
                ThemeManagerKeyIntent::AppendText(" ".to_owned())
            } else {
                match state.editor_focus {
                    ThemeEditorFocus::Close => ThemeManagerKeyIntent::CancelEditor,
                    ThemeEditorFocus::Save => {
                        if save_enabled {
                            ThemeManagerKeyIntent::SaveEditor
                        } else {
                            ThemeManagerKeyIntent::Ignore
                        }
                    }
                    _ => ThemeManagerKeyIntent::Ignore,
                }
            }
        }
        _ => {
            if can_type {
                if let Some(text) = key_char.filter(|text| !text.is_empty()) {
                    ThemeManagerKeyIntent::AppendText(text.to_owned())
                } else if key.chars().count() == 1 {
                    ThemeManagerKeyIntent::AppendText(key.to_owned())
                } else {
                    ThemeManagerKeyIntent::Ignore
                }
            } else {
                ThemeManagerKeyIntent::Ignore
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Visual helpers (v2 Theme; same idiom as the other GPUI modal cards)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ThemeManagerButtonKind {
    Primary,
    Secondary,
    Critical,
}

fn theme_manager_close_button(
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
fn theme_manager_button(
    id: &'static str,
    label: &'static str,
    kind: ThemeManagerButtonKind,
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
        ThemeManagerButtonKind::Primary => button
            .bg(theme.accent)
            .text_color(theme.accent_text)
            .font_weight(FontWeight::SEMIBOLD)
            .border_color(if focused {
                theme.focus_ring
            } else {
                theme.accent
            }),
        ThemeManagerButtonKind::Secondary => button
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
        ThemeManagerButtonKind::Critical => button
            .bg(theme.critical)
            .text_color(theme.accent_text)
            .font_weight(FontWeight::SEMIBOLD)
            .border_color(if focused {
                theme.focus_ring
            } else {
                theme.critical
            }),
    };
    if enabled {
        button = button
            .cursor_pointer()
            .hover(move |style| match kind {
                ThemeManagerButtonKind::Primary => style.bg(theme.accent_hover),
                ThemeManagerButtonKind::Secondary => style
                    .bg(theme.control_hover_bg)
                    .text_color(theme.text_primary),
                ThemeManagerButtonKind::Critical => style.opacity(0.9),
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

/// Icon-only chrome button for global / creation actions (the toolbar `+`
/// New button). The localized label doubles as the accessible name and the
/// delayed hover tooltip; there is never a visible text label.
#[allow(clippy::too_many_arguments)]
fn theme_manager_toolbar_icon_button(
    id: &'static str,
    icon_name: &'static str,
    label: &'static str,
    accent: bool,
    enabled: bool,
    focused: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let icon_color = if accent {
        theme.accent_text
    } else if enabled {
        theme.text_secondary
    } else {
        theme.text_muted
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
        .border_1()
        .border_color(if focused {
            theme.focus_ring
        } else if accent {
            theme.accent
        } else {
            theme.border
        })
        .bg(if accent {
            if enabled {
                theme.accent
            } else {
                theme.accent_soft
            }
        } else if focused && enabled {
            theme.accent_soft
        } else {
            theme.control_bg
        })
        .text_color(icon_color);
    if enabled {
        button = button
            .cursor_pointer()
            .hover(move |style| {
                if accent {
                    style.bg(theme.accent_hover)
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
                    on_click(this, window, cx);
                }),
            );
    } else {
        button = button.opacity(0.45).cursor_not_allowed();
    }
    let button = button.child(icons::icon(icon_name, icons::ICON_MD, icon_color));
    accessibility::with_tooltip(button, SharedString::from(label), theme)
}

/// One leading-icon item of the floating row context menu.
#[allow(clippy::too_many_arguments)]
/// Visual body of one row-menu entry. It carries no role / a11y node, no
/// hover style, no cursor and no listeners, so the non-interactive fade-out
/// ghost can reuse it without becoming hit-testable.
fn theme_manager_menu_item_visual(
    id: &'static str,
    icon_name: &'static str,
    label: &'static str,
    danger: bool,
    enabled: bool,
    theme: &Theme,
) -> Stateful<Div> {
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
    let item = div()
        .id(id)
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .w_full()
        .h(px(28.0))
        .px_2()
        .rounded_sm()
        .text_xs()
        .text_color(label_color)
        .child(icons::icon(icon_name, icons::ICON_SM, icon_color))
        .child(div().flex_1().min_w_0().whitespace_normal().child(label));
    if enabled {
        item
    } else {
        item.opacity(0.45)
    }
}

fn theme_manager_menu_item(
    id: &'static str,
    icon_name: &'static str,
    label: &'static str,
    danger: bool,
    enabled: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let item = theme_manager_menu_item_visual(id, icon_name, label, danger, enabled, theme)
        .role(Role::MenuItem)
        .aria_label(label)
        .aria_disabled(!enabled);
    if enabled {
        item.cursor_pointer()
            .hover(move |style| style.bg(theme.hover_bg))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, window, cx| {
                    cx.stop_propagation();
                    on_click(this, window, cx);
                }),
            )
    } else {
        item.cursor_not_allowed()
    }
}

fn theme_manager_error_line(text: &str, theme: &Theme) -> Div {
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

fn theme_manager_scrim(
    id: &'static str,
    card: Stateful<Div>,
    theme: &Theme,
    full_bleed: bool,
    cx: &mut Context<ShellView>,
    on_backdrop: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    if full_bleed {
        // Native tool-window sub-layer: a normal-flow full-window root. No
        // absolute inset, no 16 px scrim frame, no rounded card / shadow; the
        // card itself keeps the inner padding for its compact title and body.
        return div()
            .id(id)
            .occlude()
            .flex()
            .flex_col()
            .size_full()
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

fn theme_manager_card_shell(
    id: &'static str,
    theme: &Theme,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    div()
        .id(id)
        .occlude()
        .flex()
        .flex_col()
        .rounded_lg()
        .border_1()
        .border_color(theme.border)
        .bg(theme.overlay_bg)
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
}

fn theme_manager_divider(theme: &Theme) -> Div {
    div().flex_none().w_full().h(px(1.0)).bg(theme.border)
}

fn theme_manager_swatch(rgb: [u8; 3], width: f32, height: f32, theme: &Theme) -> Div {
    div()
        .flex_none()
        .w(px(width))
        .h(px(height))
        .rounded_sm()
        .border_1()
        .border_color(theme.border)
        .bg(rgb_color(rgb))
}

fn theme_manager_badge(label: &'static str, emphasized: bool, theme: &Theme) -> Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .h(px(18.0))
        .px_2()
        .rounded_full()
        .text_size(px(11.0))
        .bg(if emphasized {
            theme.accent_soft
        } else {
            theme.control_bg
        })
        .text_color(if emphasized {
            theme.accent
        } else {
            theme.text_secondary
        })
        .child(label)
}

fn theme_manager_section_title(text: &'static str, theme: &Theme) -> Div {
    div()
        .flex_none()
        .w_full()
        .text_sm()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(theme.text_primary)
        .child(text)
}

/// Color chip for an editor hex draft: paints the parsed color when valid,
/// otherwise a neutral control chip (never invents a color).
fn theme_manager_editor_chip(value: &str, theme: &Theme) -> Div {
    match theme_hex_rgb(value) {
        Some(rgb) => theme_manager_swatch(rgb, 22.0, 22.0, theme),
        None => div()
            .flex_none()
            .w(px(22.0))
            .h(px(22.0))
            .rounded_sm()
            .border_1()
            .border_color(theme.border)
            .bg(theme.control_bg),
    }
}

/// Fixed 500×150 Host-preview paint box shared by the manager's right panel
/// and the editor card's top preview strip. It paints the Host's
/// `theme_manager_preview` frame (RGBA8 → BGRA8 `img`) over
/// `theme_manager_preview_background`; a missing or malformed frame falls back
/// to that surface color plus the short "no frame" copy. `stretch` lets the
/// manager panel fill its column; the editor keeps the box at its fixed width.
fn theme_preview_box(
    view: &ThemeManagerView,
    theme: &Theme,
    id: &'static str,
    stretch: bool,
) -> Stateful<Div> {
    let surface = rgb_color(view.preview_background);
    let preview_box = div()
        .id(id)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .when(stretch, |el| el.w_full())
        .when(!stretch, |el| el.w(px(THEME_PREVIEW_BOX_WIDTH)))
        .h(px(THEME_PREVIEW_BOX_HEIGHT))
        .rounded_md()
        .border_1()
        .border_color(theme.border)
        .overflow_hidden()
        .bg(surface);
    match theme_preview_frame(view).and_then(|frame| {
        let image = theme_preview_image(frame)?;
        let (width, height) =
            theme_preview_fit(frame, THEME_PREVIEW_BOX_WIDTH, THEME_PREVIEW_BOX_HEIGHT)?;
        Some((image, width, height))
    }) {
        Some((image, width, height)) => preview_box.child(
            img(image)
                .w(px(width))
                .h(px(height))
                .object_fit(ObjectFit::Fill),
        ),
        None => preview_box.child(
            div()
                .whitespace_normal()
                .text_xs()
                .text_color(theme.text_muted)
                .child(theme_manager_tr("No preview frame from the host.")),
        ),
    }
}

/// Read-only single-line input used by the editor. Keyboard input is routed by
/// the modal key handler, so the focused field shows the accent border and a
/// caret. Clicking an editable field moves the local focus to it.
#[allow(clippy::too_many_arguments)]
fn theme_manager_input_field(
    id: SharedString,
    aria_label: SharedString,
    value: &str,
    caret: Caret,
    placeholder: &'static str,
    focused: bool,
    editable: bool,
    mono: bool,
    focus: ThemeEditorFocus,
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
        .items_center()
        .gap_1()
        .w_full()
        .min_w_0()
        .h(px(30.0))
        .px_2()
        .rounded_md()
        .bg(theme.input_bg)
        .border_1()
        .border_color(if focused && editable {
            theme.focus_ring
        } else {
            theme.input_border
        });
    if editable {
        el = el.cursor_text();
    } else {
        el = el.opacity(0.65);
    }
    // Stage F / task-4: a focused editable empty field keeps its caret row
    // while an inline IME preedit is painted, so composing text is visible.
    let painting_preedit = super::ime_preedit::is_painting();
    if value.is_empty() && !(focused && editable && painting_preedit) {
        el = el.child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .when(mono, |el| el.font_family("Consolas"))
                .text_sm()
                .text_color(theme.text_muted)
                .child(placeholder),
        );
        if focused && editable {
            el = el.child(div().flex_none().w(px(1.0)).h(px(16.0)).bg(theme.accent));
        }
    } else if focused && editable {
        let row = text_edit::line_with_caret(
            value,
            caret,
            14.0,
            theme.text_primary,
            theme.accent,
            Rgba {
                a: 0.32,
                ..theme.accent
            },
        );
        let row = if mono {
            row.font_family("Consolas")
        } else {
            row
        };
        el = el.child(row);
    } else {
        el = el.child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .when(mono, |el| el.font_family("Consolas"))
                .text_sm()
                .text_color(if editable {
                    theme.text_primary
                } else {
                    theme.text_muted
                })
                .child(SharedString::from(value.to_owned())),
        );
    }
    if editable {
        el = el
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, _window, cx| {
                    cx.stop_propagation();
                    this.theme_manager_editor_focus_field(focus, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, ev: &gpui::MouseDownEvent, _window, cx| {
                    cx.stop_propagation();
                    this.theme_manager_editor_focus_field(focus, cx);
                    this.open_text_context_menu(
                        crate::view::text_context_menu::TextMenuTarget::ThemeEditor,
                        ev.position.x.as_f32(),
                        ev.position.y.as_f32(),
                        cx,
                    );
                }),
            );
    }
    el
}

// ---------------------------------------------------------------------------
// ShellView integration: state + dispatch helpers
// ---------------------------------------------------------------------------

impl ShellView {
    /// The Host owns `theme_manager_visible`; the projection carries rows and
    /// editor drafts even while hidden, so every render / key / input gate
    /// checks this flag.
    pub(crate) fn theme_manager_visible(&self) -> bool {
        self.state().theme_manager.visible
    }

    /// Resolve a pending call / timeout from the latest projection and worker
    /// status text (also called from `set_state`, render and the key handler).
    pub(crate) fn observe_theme_manager_status(&mut self) {
        let view = self.state().theme_manager.clone();
        let status_text = self.state().status.status_text.clone();
        self.theme_manager
            .sync_at(&view, &status_text, Instant::now());
    }

    /// Dispatch one Host action from the manager while no call is in flight,
    /// clearing a stale inline error first.
    fn theme_manager_emit(
        &mut self,
        action: ShellAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.theme_manager.pending.is_some() {
            return;
        }
        self.theme_manager.inline_error = None;
        self.dispatch(action, window, cx);
        cx.notify();
    }

    /// Esc / × / backdrop / Close on the manager: Host `close_theme_manager`.
    fn theme_manager_request_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.theme_manager.pending.is_some() {
            return;
        }
        let view = self.state().theme_manager.clone();
        if theme_manager_active_layer(&view) != ThemeManagerLayer::Manager {
            return;
        }
        self.theme_manager.close_row_menu();
        self.theme_manager_emit(theme_manager_close_action(), window, cx);
    }

    /// Left click on a manager row: select it for the live preview only
    /// (`select_theme_manager_row([index])`). Never changes the default.
    fn theme_manager_select_row(
        &mut self,
        index: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.state().theme_manager.clone();
        if self.theme_manager.pending.is_some()
            || theme_manager_active_layer(&view) != ThemeManagerLayer::Manager
        {
            return;
        }
        let valid = usize::try_from(index)
            .ok()
            .is_some_and(|index| index < view.rows.len());
        if !valid {
            return;
        }
        self.theme_manager.focus = ThemeManagerFocus::List;
        self.theme_manager_emit(theme_manager_select_row_action(index), window, cx);
    }

    /// Up / Down over the manager list: move the Host-owned selection
    /// (wrapping) and let the Host repaint the preview.
    fn theme_manager_move_selection(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.state().theme_manager.clone();
        if self.theme_manager.pending.is_some()
            || theme_manager_active_layer(&view) != ThemeManagerLayer::Manager
        {
            return;
        }
        if let Some(next) = theme_manager_next_selection(&view, delta) {
            self.theme_manager_emit(theme_manager_select_row_action(next), window, cx);
        }
    }

    /// Right-click on a manager row: select that row first (Host
    /// `select_theme_manager_row`), then open the local Edit / Duplicate /
    /// Delete context menu anchored at the pointer. The menu itself never
    /// mutates Host state.
    fn theme_manager_open_row_menu(
        &mut self,
        index: i32,
        anchor_x: f32,
        anchor_y: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.state().theme_manager.clone();
        if self.theme_manager.pending.is_some()
            || theme_manager_active_layer(&view) != ThemeManagerLayer::Manager
        {
            return;
        }
        let Some(row) = usize::try_from(index)
            .ok()
            .and_then(|index| view.rows.get(index))
        else {
            return;
        };
        let row_id = row.id.clone();
        if row_id.is_empty() {
            return;
        }
        let already_selected = view.selected_row_index() == Some(index as usize);
        self.theme_manager.focus = ThemeManagerFocus::List;
        let viewport = window.viewport_size();
        self.theme_manager.open_row_menu(ThemeManagerRowMenu {
            row_id,
            anchor_x,
            anchor_y,
            viewport_width: viewport.width.as_f32(),
            viewport_height: viewport.height.as_f32(),
        });
        if !already_selected {
            self.theme_manager_select_row(index, window, cx);
        }
        cx.notify();
    }

    /// Execute one row context-menu action for the right-clicked row. The
    /// Host-selected row must be that same row (right-click selected it
    /// first); built-ins cannot be edited or deleted. Pending guards and the
    /// existing Host confirmation / editor flows are unchanged.
    fn theme_manager_row_menu_action(
        &mut self,
        action: ThemeManagerRowMenuAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = self.theme_manager.row_menu.clone() else {
            return;
        };
        self.theme_manager.close_row_menu();
        cx.notify();
        let view = self.state().theme_manager.clone();
        let pending = self.theme_manager.pending.is_some();
        if !theme_manager_row_menu_enabled(&view, pending, &menu.row_id, action) {
            return;
        }
        // Right-click selected this row through the Host; never act on a
        // different row if the projection has not followed along.
        if view.selected_row_ref().map(|row| row.id.as_str()) != Some(menu.row_id.as_str()) {
            return;
        }
        let now = Instant::now();
        let status_text = self.state().status.status_text.clone();
        match action {
            ThemeManagerRowMenuAction::Edit => {
                self.theme_manager_emit(theme_manager_open_editor_action(&menu.row_id), window, cx);
            }
            ThemeManagerRowMenuAction::Duplicate => {
                if self.theme_manager.begin_clone(&view, &status_text, now) {
                    self.dispatch(theme_manager_clone_action(&menu.row_id), window, cx);
                    cx.notify();
                }
            }
            ThemeManagerRowMenuAction::Delete => {
                // Host-projected confirmation only; nothing is deleted here.
                self.theme_manager_emit(
                    theme_manager_request_delete_action(&menu.row_id),
                    window,
                    cx,
                );
            }
        }
    }

    /// Mouse click or keyboard activation of one manager toolbar button.
    fn theme_manager_activate_button(
        &mut self,
        button: ThemeManagerToolbarButton,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.state().theme_manager.clone();
        let pending = self.theme_manager.pending.is_some();
        if theme_manager_active_layer(&view) != ThemeManagerLayer::Manager
            || !theme_manager_toolbar_enabled(&view, pending, button)
        {
            return;
        }
        let now = Instant::now();
        let status_text = self.state().status.status_text.clone();
        match button {
            ThemeManagerToolbarButton::New => {
                if let Some(row) = view.selected_row_ref() {
                    let id = row.id.clone();
                    if self.theme_manager.begin_clone(&view, &status_text, now) {
                        self.dispatch(theme_manager_clone_action(&id), window, cx);
                        cx.notify();
                    }
                }
            }
            ThemeManagerToolbarButton::ApplyDefault => {
                if self.theme_manager.begin_apply(&view, &status_text, now) {
                    self.dispatch(theme_manager_apply_default_action(), window, cx);
                    cx.notify();
                }
            }
            ThemeManagerToolbarButton::Close => {
                self.theme_manager_emit(theme_manager_close_action(), window, cx);
            }
        }
    }

    /// Keyboard activation of the focused manager toolbar button. Focus on
    /// the list is inert (row clicks belong to the mouse; Up / Down still move
    /// the Host selection).
    fn theme_manager_activate_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.state().theme_manager.clone();
        if self.theme_manager.pending.is_some()
            || theme_manager_active_layer(&view) != ThemeManagerLayer::Manager
        {
            return;
        }
        if let Some(button) = self.theme_manager.focus.toolbar_button() {
            self.theme_manager_activate_button(button, window, cx);
        }
    }

    /// Red confirm button (mouse only): mark pending and dispatch
    /// `confirm_delete_color_theme`. Enter / Space never reach this.
    fn theme_manager_commit_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.state().theme_manager.clone();
        if self.theme_manager.pending.is_some()
            || theme_manager_active_layer(&view) != ThemeManagerLayer::DeleteConfirm
        {
            return;
        }
        let now = Instant::now();
        let status_text = self.state().status.status_text.clone();
        if self.theme_manager.begin_delete(&view, &status_text, now) {
            self.dispatch(theme_manager_confirm_delete_action(), window, cx);
            cx.notify();
        }
    }

    /// Cancel the Host-projected destructive confirmation (Esc / × / Cancel /
    /// backdrop): `cancel_delete_color_theme`; the manager stays open.
    fn theme_manager_cancel_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.state().theme_manager.clone();
        if self.theme_manager.pending.is_some()
            || theme_manager_active_layer(&view) != ThemeManagerLayer::DeleteConfirm
        {
            return;
        }
        self.theme_manager_emit(theme_manager_cancel_delete_action(), window, cx);
    }

    /// Cancel / × / backdrop of the editor: `close_theme_editor` discards the
    /// Host draft; the manager stays open.
    fn theme_manager_editor_cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.state().theme_manager.clone();
        if self.theme_manager.pending.is_some()
            || theme_manager_active_layer(&view) != ThemeManagerLayer::Editor
        {
            return;
        }
        self.theme_manager_emit(theme_manager_close_editor_action(), window, cx);
    }

    /// Save in the editor: mark pending, then dispatch `save_theme_editor`
    /// (save and close; never changes the global default theme). The Host
    /// projection decides success / failure.
    fn theme_manager_editor_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.state().theme_manager.clone();
        if self.theme_manager.pending.is_some()
            || theme_manager_active_layer(&view) != ThemeManagerLayer::Editor
            || !theme_manager_editor_save_enabled(&view, false)
        {
            return;
        }
        let now = Instant::now();
        let status_text = self.state().status.status_text.clone();
        if self.theme_manager.begin_save(&view, &status_text, now) {
            self.dispatch(theme_manager_save_editor_action(), window, cx);
            cx.notify();
        }
    }

    /// Native color picker for one role / ANSI hex field: open `ChooseColorW`
    /// on the background executor, seeded from the draft-aware current value.
    /// The dialog runs its own modal loop and must not execute inside this GPUI
    /// listener, so only the picked color is applied back on the foreground in
    /// [`Self::theme_manager_color_pick_finished`]. Cancel changes nothing.
    fn theme_manager_pick_color(
        &mut self,
        field: ThemeEditorField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.state().theme_manager.clone();
        if !color_picker::AVAILABLE
            || !self.theme_manager.editor_editable(&view)
            || !matches!(field, ThemeEditorField::Role(_) | ThemeEditorField::Ansi(_))
            || self.theme_manager.color_pick_in_flight
        {
            return;
        }
        let current = self.theme_manager.editor_value(&view, &field).to_owned();
        let editor_id = view.editor_id.clone();
        let seed = theme_hex_rgb(&current);
        self.theme_manager.editor_focus = ThemeEditorFocus::from_text_field(field.clone());
        self.theme_manager.color_pick_in_flight = true;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let picked = cx
                .background_executor()
                .spawn(async move { color_picker::pick(seed) })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.theme_manager_color_pick_finished(field, editor_id, picked, window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Foreground completion of the native color picker: always clear the
    /// in-flight guard. A picked color is written to the same echo-guarded
    /// draft as typing and dispatched through the existing full-value Host
    /// action only while the same user-theme editor is still editable; cancel
    /// (`None`), a closed/retargeted editor or a pending call changes nothing.
    fn theme_manager_color_pick_finished(
        &mut self,
        field: ThemeEditorField,
        editor_id: String,
        picked: Option<[u8; 3]>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.theme_manager.color_pick_in_flight = false;
        let view = self.state().theme_manager.clone();
        let picked = picked.map(theme_rgb_to_hex);
        if let Some(hex) = picked {
            if view.visible
                && view.editor_open
                && view.editor_id == editor_id
                && self.theme_manager.editor_editable(&view)
                && self
                    .theme_manager
                    .editor_set_value(&view, field.clone(), &hex)
            {
                let action = self.theme_manager.editor_field_action(&view, &field);
                self.dispatch(action, window, cx);
            }
        }
        cx.notify();
    }

    /// Click on an editable editor field: move the local keyboard focus.
    fn theme_manager_editor_focus_field(
        &mut self,
        focus: ThemeEditorFocus,
        cx: &mut Context<Self>,
    ) {
        let view = self.state().theme_manager.clone();
        if self.theme_manager.pending.is_some()
            || theme_manager_active_layer(&view) != ThemeManagerLayer::Editor
            || view.editor_builtin
            || focus.text_field().is_none()
        {
            return;
        }
        if self.theme_manager.editor_focus != focus {
            self.theme_manager.editor_focus = focus;
            self.theme_manager.reset_editor_caret();
            cx.notify();
        }
    }

    /// Append typed / pasted text to the focused editor field and dispatch the
    /// full new value to the Host draft.
    fn theme_manager_editor_append(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.state().theme_manager.clone();
        if self.theme_manager.pending.is_some()
            || theme_manager_active_layer(&view) != ThemeManagerLayer::Editor
        {
            return;
        }
        let Some(field) = self.theme_manager.editor_focus.text_field() else {
            return;
        };
        if self.theme_manager.editor_append(&view, field.clone(), text) {
            self.theme_manager.inline_error = None;
            let action = self.theme_manager.editor_field_action(&view, &field);
            self.dispatch(action, window, cx);
            cx.notify();
        }
    }

    /// Backspace the focused editor field and dispatch the full new value.
    fn theme_manager_editor_backspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.state().theme_manager.clone();
        if self.theme_manager.pending.is_some()
            || theme_manager_active_layer(&view) != ThemeManagerLayer::Editor
        {
            return;
        }
        let Some(field) = self.theme_manager.editor_focus.text_field() else {
            return;
        };
        if self.theme_manager.editor_backspace(&view, field.clone()) {
            self.theme_manager.inline_error = None;
            let action = self.theme_manager.editor_field_action(&view, &field);
            self.dispatch(action, window, cx);
            cx.notify();
        }
    }

    /// Delete forward in the focused editor field and dispatch the full value.
    fn theme_manager_editor_delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.state().theme_manager.clone();
        if self.theme_manager.pending.is_some()
            || theme_manager_active_layer(&view) != ThemeManagerLayer::Editor
        {
            return;
        }
        let Some(field) = self.theme_manager.editor_focus.text_field() else {
            return;
        };
        if self.theme_manager.editor_delete(&view, field.clone()) {
            self.theme_manager.inline_error = None;
            let action = self.theme_manager.editor_field_action(&view, &field);
            self.dispatch(action, window, cx);
            cx.notify();
        }
    }

    /// Move the focused editor field's caret (local only; no Host call until
    /// the text actually changes).
    fn theme_manager_editor_move_caret(
        &mut self,
        motion: Motion,
        extend: bool,
        cx: &mut Context<Self>,
    ) {
        let view = self.state().theme_manager.clone();
        if self.theme_manager.pending.is_some()
            || theme_manager_active_layer(&view) != ThemeManagerLayer::Editor
        {
            return;
        }
        let Some(field) = self.theme_manager.editor_focus.text_field() else {
            return;
        };
        if self
            .theme_manager
            .editor_move_caret(&view, &field, motion, extend)
        {
            cx.notify();
        }
    }

    /// Ctrl+A: select the focused editor field's whole value (local only).
    fn theme_manager_editor_select_all(&mut self, cx: &mut Context<Self>) {
        let view = self.state().theme_manager.clone();
        if self.theme_manager.pending.is_some()
            || theme_manager_active_layer(&view) != ThemeManagerLayer::Editor
        {
            return;
        }
        let Some(field) = self.theme_manager.editor_focus.text_field() else {
            return;
        };
        if self.theme_manager.editor_select_all(&view, &field) {
            cx.notify();
        }
    }

    /// Ctrl+C: copy the focused editor field's selection to the clipboard.
    fn theme_manager_editor_copy(&mut self, cx: &mut Context<Self>) {
        let view = self.state().theme_manager.clone();
        let Some(field) = self.theme_manager.editor_focus.text_field() else {
            return;
        };
        if let Some(text) = self.theme_manager.editor_copy_selection(&view, &field) {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    /// Ctrl+X: cut the focused editor field's selection to the clipboard and
    /// dispatch the shortened full value.
    fn theme_manager_editor_cut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.state().theme_manager.clone();
        if self.theme_manager.pending.is_some()
            || theme_manager_active_layer(&view) != ThemeManagerLayer::Editor
        {
            return;
        }
        let Some(field) = self.theme_manager.editor_focus.text_field() else {
            return;
        };
        if let Some(text) = self
            .theme_manager
            .editor_cut_selection(&view, field.clone())
        {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            self.theme_manager.inline_error = None;
            let action = self.theme_manager.editor_field_action(&view, &field);
            self.dispatch(action, window, cx);
            cx.notify();
        }
    }

    /// Tab / Shift+Tab: cycle focus in the active layer.
    fn theme_manager_cycle_focus(&mut self, forward: bool, cx: &mut Context<Self>) {
        let view = self.state().theme_manager.clone();
        if self.theme_manager.pending.is_some() {
            return;
        }
        match theme_manager_active_layer(&view) {
            ThemeManagerLayer::Manager => {
                self.theme_manager.focus =
                    theme_manager_next_focus(self.theme_manager.focus, forward);
                cx.notify();
            }
            ThemeManagerLayer::Editor => {
                self.theme_manager.editor_focus =
                    theme_editor_next_focus(&view, self.theme_manager.editor_focus, forward);
                self.theme_manager.reset_editor_caret();
                cx.notify();
            }
            ThemeManagerLayer::DeleteConfirm => {}
        }
    }

    /// Execute one pure key intent (caller already consumed the key).
    fn theme_manager_apply_intent(
        &mut self,
        intent: ThemeManagerKeyIntent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match intent {
            ThemeManagerKeyIntent::Ignore => {}
            ThemeManagerKeyIntent::DismissRowMenu => {
                self.theme_manager.close_row_menu();
                cx.notify();
            }
            ThemeManagerKeyIntent::CloseManager => self.theme_manager_request_close(window, cx),
            ThemeManagerKeyIntent::CancelConfirm => self.theme_manager_cancel_confirm(window, cx),
            ThemeManagerKeyIntent::CancelEditor => self.theme_manager_editor_cancel(window, cx),
            ThemeManagerKeyIntent::SaveEditor => self.theme_manager_editor_save(window, cx),
            ThemeManagerKeyIntent::AppendText(text) => {
                self.theme_manager_editor_append(&text, window, cx)
            }
            ThemeManagerKeyIntent::Backspace => self.theme_manager_editor_backspace(window, cx),
            ThemeManagerKeyIntent::DeleteForward => self.theme_manager_editor_delete(window, cx),
            ThemeManagerKeyIntent::MoveCaret(motion, extend) => {
                self.theme_manager_editor_move_caret(motion, extend, cx)
            }
            ThemeManagerKeyIntent::SelectAll => self.theme_manager_editor_select_all(cx),
            ThemeManagerKeyIntent::CopySelection => self.theme_manager_editor_copy(cx),
            ThemeManagerKeyIntent::CutSelection => self.theme_manager_editor_cut(window, cx),
            ThemeManagerKeyIntent::Paste => {
                let view = self.state().theme_manager.clone();
                if theme_manager_active_layer(&view) == ThemeManagerLayer::Editor
                    && self.theme_manager.editor_focus.text_field().is_some()
                {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        self.theme_manager_editor_append(&text, window, cx);
                    }
                }
            }
            ThemeManagerKeyIntent::FocusNext => self.theme_manager_cycle_focus(true, cx),
            ThemeManagerKeyIntent::FocusPrev => self.theme_manager_cycle_focus(false, cx),
            ThemeManagerKeyIntent::MoveSelection(delta) => {
                self.theme_manager_move_selection(delta, window, cx)
            }
            ThemeManagerKeyIntent::ActivateFocus => self.theme_manager_activate_focus(window, cx),
        }
    }

    /// Root keyboard handler for the Terminal Styles modal stack. Always
    /// returns `true` while visible so the caller stops propagation and no key
    /// can leak to the terminal, Quick Connect, menus or shortcuts behind it.
    pub(crate) fn handle_theme_manager_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.state().theme_manager.visible {
            return false;
        }
        self.observe_theme_manager_status();
        let view = self.state().theme_manager.clone();
        if self.theme_manager.pending.is_some() {
            // Pending guard: every key (Esc included) is swallowed so no close
            // or double-submit can race the in-flight Host call.
            return true;
        }
        let keystroke = &ev.keystroke;
        let modifiers = keystroke.modifiers;
        let mods = ThemeManagerKeyMods {
            control: modifiers.control,
            alt: modifiers.alt,
            shift: modifiers.shift,
            platform: modifiers.platform,
        };
        let intent = theme_manager_key_intent(
            &view,
            &self.theme_manager,
            &keystroke.key,
            keystroke.key_char.as_deref(),
            ev.prefer_character_input,
            mods,
        );
        self.theme_manager_apply_intent(intent, window, cx);
        true
    }
}

// ---------------------------------------------------------------------------
// Overlay rendering
// ---------------------------------------------------------------------------

impl ShellView {
    /// Terminal Styles overlay. Picks the topmost layer: Host-projected
    /// destructive confirmation > Host-projected editor > manager card.
    /// Painted above Proxies / Known Hosts and below the auth dialogs.
    pub(crate) fn theme_manager_overlay(
        &mut self,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        if !self.state().theme_manager.visible {
            return None;
        }
        // Arm / drop the CLOSE_MS deadline for the row menu's fade-out ghost
        // (no-op when nothing is fading; reduce_motion drops it immediately).
        self.sync_theme_manager_menu_fade(cx);
        // Defensive sync: `set_state` already syncs, but a projection may land
        // between calls. Resolve pending / status and drafts before painting.
        self.observe_theme_manager_status();
        let view = self.state().theme_manager.clone();
        match theme_manager_active_layer(&view) {
            ThemeManagerLayer::DeleteConfirm => {
                let card = self.theme_manager_confirm_card(&view, theme, cx);
                Some(theme_manager_scrim(
                    "theme-manager-confirm-scrim",
                    card,
                    theme,
                    theme_manager_subdialog_full_bleed(self.tool_kind.is_some()),
                    cx,
                    |this, window, cx| this.theme_manager_cancel_confirm(window, cx),
                ))
            }
            ThemeManagerLayer::Editor => {
                let card = self.theme_manager_editor_card(&view, theme, cx);
                Some(theme_manager_scrim(
                    "theme-editor-scrim",
                    card,
                    theme,
                    theme_manager_subdialog_full_bleed(self.tool_kind.is_some()),
                    cx,
                    |this, window, cx| this.theme_manager_editor_cancel(window, cx),
                ))
            }
            ThemeManagerLayer::Manager => {
                let card = self.theme_manager_manager_card(&view, theme, cx);
                // Task-86: native Terminal Styles window shows the manager full-bleed;
                // nested editor / delete-confirm sub-dialogs keep their modal layer.
                let mut root = div()
                    .id("theme-manager-scrim")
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
                if let Some(closing) = self.theme_manager.row_menu_closing.clone() {
                    if !reduce_motion {
                        root = root.child(self.theme_manager_row_menu(
                            &view,
                            &closing,
                            theme,
                            Some(self.theme_manager.row_menu_close_serial),
                            cx,
                        ));
                    }
                }
                if let Some(menu) = self.theme_manager.row_menu.clone() {
                    // Clicking anywhere outside the menu dismisses it without
                    // touching the manager behind (the scrim only lives while
                    // the menu is open).
                    root = root
                        .child(theme_manager_row_menu_scrim(&menu, cx))
                        .child(self.theme_manager_row_menu(&view, &menu, theme, None, cx));
                }
                Some(root)
            }
        }
    }

    /// Floating Edit / Duplicate / Delete menu for the right-clicked theme
    /// row.
    ///
    /// `closing_serial == None` builds the live menu: occluder, row listeners
    /// and a 140 ms pure-opacity fade-in. `Some(serial)` builds the
    /// non-interactive fade-out ghost of a logically closed menu: same
    /// visuals, no occluder / listeners / accessibility nodes, fading opacity
    /// 1 → 0 over `CLOSE_MS` with a fresh animation key per close.
    fn theme_manager_row_menu(
        &self,
        view: &ThemeManagerView,
        menu: &ThemeManagerRowMenu,
        theme: &Theme,
        closing_serial: Option<u64>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let interactive = closing_serial.is_none();
        let pending = self.theme_manager.pending.is_some();
        let edit_enabled = theme_manager_row_menu_enabled(
            view,
            pending,
            &menu.row_id,
            ThemeManagerRowMenuAction::Edit,
        );
        let duplicate_enabled = theme_manager_row_menu_enabled(
            view,
            pending,
            &menu.row_id,
            ThemeManagerRowMenuAction::Duplicate,
        );
        let delete_enabled = theme_manager_row_menu_enabled(
            view,
            pending,
            &menu.row_id,
            ThemeManagerRowMenuAction::Delete,
        );
        let card = div()
            .id(if interactive {
                "theme-manager-row-menu"
            } else {
                "theme-manager-row-menu-closing"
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
            card.child(theme_manager_menu_item(
                "theme-manager-menu-edit",
                "edit",
                theme_manager_tr("Edit"),
                false,
                edit_enabled,
                theme,
                cx,
                |this, window, cx| {
                    this.theme_manager_row_menu_action(ThemeManagerRowMenuAction::Edit, window, cx)
                },
            ))
            .child(theme_manager_menu_item(
                "theme-manager-menu-duplicate",
                "copy",
                theme_manager_tr("Duplicate"),
                false,
                duplicate_enabled,
                theme,
                cx,
                |this, window, cx| {
                    this.theme_manager_row_menu_action(
                        ThemeManagerRowMenuAction::Duplicate,
                        window,
                        cx,
                    )
                },
            ))
            .child(div().h(px(1.0)).w_full().my_1().bg(theme.border))
            .child(theme_manager_menu_item(
                "theme-manager-menu-delete",
                "trash",
                theme_manager_tr("Delete"),
                true,
                delete_enabled,
                theme,
                cx,
                |this, window, cx| {
                    this.theme_manager_row_menu_action(
                        ThemeManagerRowMenuAction::Delete,
                        window,
                        cx,
                    )
                },
            ))
        } else {
            card.child(theme_manager_menu_item_visual(
                "theme-manager-menu-edit",
                "edit",
                theme_manager_tr("Edit"),
                false,
                edit_enabled,
                theme,
            ))
            .child(theme_manager_menu_item_visual(
                "theme-manager-menu-duplicate",
                "copy",
                theme_manager_tr("Duplicate"),
                false,
                duplicate_enabled,
                theme,
            ))
            .child(div().h(px(1.0)).w_full().my_1().bg(theme.border))
            .child(theme_manager_menu_item_visual(
                "theme-manager-menu-delete",
                "trash",
                theme_manager_tr("Delete"),
                true,
                delete_enabled,
                theme,
            ))
        };
        let reduce_motion = self.state().settings.reduce_motion;
        let faded: AnyElement = match closing_serial {
            // Menus only fade in (opacity, 140 ms), never slide / rise / scale.
            // The key carries the close serial, so replacing an open menu
            // replays the fade-in instead of reusing the old animation state.
            None => {
                let fade_id = format!(
                    "theme-manager-row-menu-fade-{}",
                    self.theme_manager.row_menu_close_serial
                );
                crate::view::motion::fade_popup_in(card, fade_id, reduce_motion)
            }
            Some(serial) => crate::view::motion::fade_popup_out(
                card,
                crate::view::motion::enter_id(format!("theme-manager-row-menu-fade-out-{serial}")),
                reduce_motion,
            ),
        };
        // Window-space top-left clamped into the viewport. `deferred` +
        // `anchored` keeps the card above every ancestor's clip / padding
        // (the native tool window's `pt(8)` root inset must not shift it).
        let (x, y) = context_menu_origin(
            (menu.anchor_x, menu.anchor_y),
            THEME_MANAGER_ROW_MENU_SIZE,
            (menu.viewport_width, menu.viewport_height),
        );
        deferred(anchored().position(gpui::point(px(x), px(y))).child(faded))
            .with_priority(11)
            .into_any_element()
    }

    // ---- Manager card ------------------------------------------------------

    fn theme_manager_manager_card(
        &self,
        view: &ThemeManagerView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let toolbar = self.theme_manager_toolbar(view, theme, cx);
        let list = self.theme_manager_list(view, theme, cx);
        let preview = self.theme_manager_preview_panel(view, theme);
        let footer = self.theme_manager_footer(view, theme, cx);
        theme_manager_card_shell("theme-manager-card", theme, cx)
            .role(Role::Dialog)
            .aria_label(theme_manager_tr("Terminal Styles").to_owned())
            .flex()
            .flex_col()
            .max_w_full()
            .max_h_full()
            // Task-86: full-page native window (OS titlebar only).
            .when(self.tool_kind.is_some(), |el| {
                el.size_full()
                    .bg(theme.window_bg)
                    .rounded(px(0.0))
                    .border_0()
                    .shadow_none()
            })
            .when(self.tool_kind.is_none(), |el| el.w(px(960.0)).h(px(680.0)))
            .child(toolbar)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .gap_4()
                    .px_5()
                    .pb_3()
                    .child(list)
                    .child(preview),
            )
            .child(theme_manager_divider(theme))
            .child(footer)
    }

    /// Manager toolbar: the icon-only New (`+`, accent) button with tooltip
    /// and the Host-projected built-in / custom counts. In-shell (non native
    /// tool window) it also carries the dialog title; the native tool window
    /// relies on its OS titlebar only (no repeated title / ×). Close lives at
    /// the bottom-right of the footer.
    fn theme_manager_toolbar(
        &self,
        view: &ThemeManagerView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let pending = self.theme_manager.pending.is_some();
        let new_enabled =
            theme_manager_toolbar_enabled(view, pending, ThemeManagerToolbarButton::New);
        let new_button = theme_manager_toolbar_icon_button(
            theme_manager_button_id(ThemeManagerToolbarButton::New),
            "plus",
            theme_manager_tr("New style"),
            true,
            new_enabled,
            self.theme_manager.focus == ThemeManagerFocus::New,
            theme,
            cx,
            |this, window, cx| {
                this.theme_manager_activate_button(ThemeManagerToolbarButton::New, window, cx)
            },
        );
        div()
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .gap_3()
            .w_full()
            .px_5()
            .pt_4()
            .pb_3()
            .when(self.tool_kind.is_none(), |el| {
                el.child(
                    div()
                        .flex_none()
                        .text_size(px(16.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child(theme_manager_tr("Terminal Styles")),
                )
            })
            .child(new_button)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .whitespace_normal()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(SharedString::from(theme_manager_counts_line(view))),
            )
    }

    /// Left list: one clickable row per Host theme with its name, the
    /// Built-in / Custom and Default badges, and the Host-provided swatch strip
    /// (4 role chips + up to 8 accent chips, clipped by `overflow_hidden`).
    fn theme_manager_list(
        &self,
        view: &ThemeManagerView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let list_focused = self.theme_manager.focus == ThemeManagerFocus::List;
        let list = div()
            .id("theme-manager-list")
            .flex()
            .flex_col()
            .flex_none()
            .w(px(372.0))
            .h_full()
            .min_h_0()
            .rounded_md()
            .border_1()
            .border_color(if list_focused {
                theme.focus_ring
            } else {
                theme.border
            })
            .bg(theme.surface_bg)
            .overflow_hidden()
            .p_2();
        if view.rows.is_empty() {
            return list.child(
                div()
                    .id("theme-manager-empty")
                    .flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .p_4()
                    .text_center()
                    .text_sm()
                    .text_color(theme.text_muted)
                    .child(theme_manager_tr("No themes available.")),
            );
        }
        let mut rows = div()
            .id("theme-manager-rows")
            .flex()
            .flex_col()
            .gap_1()
            .w_full()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(self.theme_manager_scroll.handle());
        for (index, row) in view.rows.iter().enumerate() {
            let index_i32 = i32::try_from(index).unwrap_or(i32::MAX);
            let selected = view.row_is_selected(index, row);
            let builtin_label = if row.builtin {
                theme_manager_tr("Built-in")
            } else {
                theme_manager_tr("Custom")
            };
            let mut strip = div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .w_full()
                .min_w_0()
                .overflow_hidden();
            let roles = theme_row_role_swatches(&row.swatches);
            let accents = theme_row_accent_swatches(&row.swatches);
            if row.swatches.is_empty() {
                strip = strip.child(
                    div()
                        .text_size(px(10.0))
                        .text_color(theme.text_muted)
                        .child(theme_manager_tr("No palette swatches")),
                );
            } else {
                for rgb in roles {
                    strip = strip.child(theme_manager_swatch(*rgb, 14.0, 11.0, theme));
                }
                if !accents.is_empty() {
                    strip = strip.child(div().flex_none().w(px(2.0)).h(px(1.0)).bg(theme.border));
                    for rgb in accents {
                        strip = strip.child(theme_manager_swatch(*rgb, 10.0, 11.0, theme));
                    }
                }
            }
            let row_el = div()
                .id(SharedString::from(format!("theme-manager-row-{index}")))
                // E4c: selectable theme row -> ListItem (UIA SelectionItem).
                .role(Role::ListItem)
                .aria_label(SharedString::from(row.name.clone()))
                .aria_selected(selected)
                .flex()
                .flex_col()
                .gap_1()
                .w_full()
                .min_w_0()
                .min_h(px(58.0))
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
                    cx.listener(move |this, _ev, window, cx| {
                        cx.stop_propagation();
                        this.theme_manager_select_row(index_i32, window, cx);
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.theme_manager_open_row_menu(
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
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .w_full()
                        .min_w_0()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .when(selected, |el| el.font_weight(FontWeight::SEMIBOLD))
                                .text_color(theme.text_primary)
                                .child(SharedString::from(row.name.clone())),
                        )
                        .when(row.current, |el| {
                            el.child(theme_manager_badge(
                                theme_manager_tr("Default"),
                                true,
                                theme,
                            ))
                        })
                        .child(theme_manager_badge(builtin_label, false, theme)),
                )
                .child(strip);
            rows = rows.child(row_el);
        }
        list.child(rows)
    }

    /// Right panel: a short "no style selected" state, or the Host-rendered
    /// live preview plus the selected theme's structured details (name,
    /// badges, role / accent swatches). Short copy only — no long hints.
    fn theme_manager_preview_panel(&self, view: &ThemeManagerView, theme: &Theme) -> Stateful<Div> {
        let panel = div()
            .id("theme-manager-preview-panel")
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
        let Some(row) = view.selected_row_ref() else {
            return panel.items_center().justify_center().child(
                div()
                    .whitespace_normal()
                    .text_sm()
                    .text_color(theme.text_muted)
                    .child(theme_manager_tr("No style selected")),
            );
        };
        let preview_box = theme_preview_box(view, theme, "theme-manager-preview-box", true);
        let is_builtin = row.builtin;
        let is_current = row.current || view.selected_is_default;
        let name = row.name.trim();
        let name = if name.is_empty() {
            theme_manager_tr("No style selected")
        } else {
            name
        };
        let mut badges = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .w_full()
            .min_w_0()
            .child(theme_manager_badge(
                if is_builtin {
                    theme_manager_tr("Built-in")
                } else {
                    theme_manager_tr("Custom")
                },
                false,
                theme,
            ));
        if is_builtin {
            badges = badges.child(theme_manager_badge(
                theme_manager_tr("Read-only"),
                false,
                theme,
            ));
        }
        if is_current {
            badges = badges.child(theme_manager_badge(
                theme_manager_tr("Default"),
                true,
                theme,
            ));
        }
        let mut panel = panel.child(preview_box).child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .w_full()
                .min_w_0()
                .flex_none()
                .child(
                    div()
                        .min_w_0()
                        .whitespace_normal()
                        .text_size(px(14.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_primary)
                        .child(SharedString::from(name.to_owned())),
                )
                .child(badges),
        );
        let roles = theme_row_role_swatches(&row.swatches);
        let accents = theme_row_accent_swatches(&row.swatches);
        if roles.is_empty() && accents.is_empty() {
            return panel.child(
                div()
                    .flex_none()
                    .w_full()
                    .whitespace_normal()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(theme_manager_tr("No palette swatches for this style.")),
            );
        }
        let mut role_line = div()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_3()
            .w_full()
            .min_w_0()
            .flex_none();
        for (position, rgb) in roles.iter().enumerate() {
            let label = ThemeEditorRole::ALL
                .get(position)
                .map(|role| role.label())
                .unwrap_or(theme_manager_tr("Color"));
            role_line = role_line.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .min_w_0()
                    .child(theme_manager_swatch(*rgb, 18.0, 18.0, theme))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.text_secondary)
                            .child(label),
                    ),
            );
        }
        let mut swatch_section = div()
            .flex()
            .flex_col()
            .gap_2()
            .w_full()
            .min_w_0()
            .flex_none();
        if !roles.is_empty() {
            swatch_section = swatch_section
                .child(theme_manager_section_title(
                    theme_manager_tr("Role colors"),
                    theme,
                ))
                .child(role_line);
        }
        if !accents.is_empty() {
            let mut accent_line = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_1()
                .w_full()
                .min_w_0();
            for rgb in accents {
                accent_line = accent_line.child(theme_manager_swatch(*rgb, 18.0, 18.0, theme));
            }
            swatch_section = swatch_section
                .child(theme_manager_section_title(
                    theme_manager_tr("Accent colors"),
                    theme,
                ))
                .child(accent_line);
        }
        panel = panel.child(swatch_section);
        panel
    }

    /// Manager footer: inline error (worker error / timeout), the current
    /// default line and the toolbar buttons.
    fn theme_manager_footer(
        &self,
        view: &ThemeManagerView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let pending = self.theme_manager.pending.is_some();
        let focus = self.theme_manager.focus;
        let inline = self
            .theme_manager
            .inline_error
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty());
        let mut footer = div()
            .id("theme-manager-footer")
            .flex_none()
            .flex()
            .flex_col()
            .gap_2()
            .w_full()
            .px_5()
            .pt_3()
            .pb_4();
        if let Some(error) = inline {
            footer = footer.child(theme_manager_error_line(error, theme));
        }
        // Only the global Apply as Default and the footer-right Close button
        // remain here. Row-level Edit / Duplicate / Delete live in the row
        // right-click context menu.
        let specs: [(
            &'static str,
            ThemeManagerButtonKind,
            ThemeManagerToolbarButton,
        ); 2] = [
            (
                theme_manager_tr("Apply as Default"),
                ThemeManagerButtonKind::Primary,
                ThemeManagerToolbarButton::ApplyDefault,
            ),
            (
                theme_manager_tr("Close"),
                ThemeManagerButtonKind::Secondary,
                ThemeManagerToolbarButton::Close,
            ),
        ];
        let mut buttons = div().flex().flex_row().items_center().gap_2().flex_none();
        for (label, kind, button) in specs {
            let enabled = theme_manager_toolbar_enabled(view, pending, button);
            let focused = focus == ThemeManagerFocus::from_button(button);
            buttons = buttons.child(theme_manager_button(
                theme_manager_button_id(button),
                label,
                kind,
                enabled,
                focused,
                theme,
                cx,
                move |this, window, cx| this.theme_manager_activate_button(button, window, cx),
            ));
        }
        footer.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_3()
                .w_full()
                .min_w_0()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .whitespace_normal()
                        .text_xs()
                        .text_color(theme.text_secondary)
                        .child(SharedString::from(theme_manager_default_line(
                            &view.default_name_text,
                        ))),
                )
                .child(buttons),
        )
    }

    // ---- Destructive confirmation -----------------------------------------

    /// Host-projected remove confirmation. The red `删除` button is the ONLY
    /// control that dispatches `confirm_delete_color_theme`; Enter / Space
    /// never confirm. Esc / × / Cancel / backdrop cancel via the Host.
    fn theme_manager_confirm_card(
        &self,
        view: &ThemeManagerView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let pending = self.theme_manager.pending.is_some();
        let full_bleed = theme_manager_subdialog_full_bleed(self.tool_kind.is_some());
        let title = theme_manager_tr("Delete Terminal Style");
        let message = theme_manager_remove_message(view);
        let close = theme_manager_close_button(
            "theme-manager-confirm-close",
            theme_manager_tr("Cancel"),
            !pending,
            theme,
            cx,
            |this, window, cx| this.theme_manager_cancel_confirm(window, cx),
        );
        let back = theme_manager_button(
            "theme-manager-confirm-back",
            theme_manager_tr("Back"),
            ThemeManagerButtonKind::Secondary,
            !pending,
            false,
            theme,
            cx,
            |this, window, cx| this.theme_manager_cancel_confirm(window, cx),
        );
        // In-shell sub-dialog keeps the compact ×; the native full-bleed
        // sub-layer shows a visible "返回" control in its title row instead.
        let header_control = if full_bleed { back } else { close };
        let cancel = theme_manager_button(
            "theme-manager-confirm-cancel",
            theme_manager_tr("Cancel"),
            ThemeManagerButtonKind::Secondary,
            !pending,
            false,
            theme,
            cx,
            |this, window, cx| this.theme_manager_cancel_confirm(window, cx),
        );
        let commit_enabled = theme_manager_commit_enabled(view, pending);
        let destructive = theme_manager_button(
            "theme-manager-confirm-delete",
            theme_manager_tr("Delete"),
            ThemeManagerButtonKind::Critical,
            commit_enabled,
            false,
            theme,
            cx,
            |this, window, cx| this.theme_manager_commit_delete(window, cx),
        );
        let mut body = div()
            .flex()
            .flex_col()
            .gap_2()
            .w_full()
            .min_w_0()
            .px_5()
            .pb_4()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_start()
                    .gap_2()
                    .w_full()
                    .min_w_0()
                    .child(div().flex_none().pt(px(1.0)).child(icons::icon(
                        "warning",
                        16.0,
                        theme.critical,
                    )))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .whitespace_normal()
                            .text_size(px(13.0))
                            .text_color(theme.text_primary)
                            .child(SharedString::from(message)),
                    ),
            );
        if let Some(error) = self
            .theme_manager
            .inline_error
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
        {
            body = body.child(theme_manager_error_line(error, theme));
        }
        // Compact sub-layer title row: visible in-shell and in the native
        // full-bleed tool window (native top-level manager still relies on the
        // OS titlebar only).
        let header = div()
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .w_full()
            .px_5()
            .when(full_bleed, |el| el.pt_3().pb_2())
            .when(!full_bleed, |el| el.pt_4().pb_2())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .whitespace_normal()
                    .text_size(px(15.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.text_primary)
                    .child(title),
            )
            .child(header_control);
        theme_manager_card_shell("theme-manager-confirm-card", theme, cx)
            .role(Role::AlertDialog)
            .aria_label(title.to_owned())
            .flex()
            .flex_col()
            .max_w_full()
            .max_h_full()
            // Task-86: full-bleed native sub-dialog (OS titlebar only).
            .when(full_bleed, |el| {
                el.size_full()
                    .bg(theme.window_bg)
                    .rounded(px(0.0))
                    .border_0()
                    .shadow_none()
            })
            .when(!full_bleed, |el| el.w(px(480.0)))
            .child(header)
            .child(body)
            .child(theme_manager_divider(theme))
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

    // ---- Theme editor overlay ----------------------------------------------

    /// Built-in or user editor overlay: name + 4 role colors + 16 ANSI colors,
    /// each with a chip preview of the current draft value. Footer is `取消` +
    /// accent `保存`; Save is disabled for built-ins (read-only until cloned).
    /// Saving persists the theme only — the global default changes through the
    /// manager toolbar `应用为默认` after saving.
    fn theme_manager_editor_card(
        &self,
        view: &ThemeManagerView,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let pending = self.theme_manager.pending.is_some();
        let full_bleed = theme_manager_subdialog_full_bleed(self.tool_kind.is_some());
        let focus = self.theme_manager.editor_focus;
        let editable = theme_manager_editor_save_enabled(view, pending);
        let close = theme_manager_close_button(
            "theme-editor-close",
            theme_manager_tr("Cancel"),
            !pending,
            theme,
            cx,
            |this, window, cx| this.theme_manager_editor_cancel(window, cx),
        );
        let back = theme_manager_button(
            "theme-editor-back",
            theme_manager_tr("Back"),
            ThemeManagerButtonKind::Secondary,
            !pending,
            false,
            theme,
            cx,
            |this, window, cx| this.theme_manager_editor_cancel(window, cx),
        );
        // In-shell sub-dialog keeps the compact ×; the native full-bleed
        // sub-layer shows a visible "返回" control in its title row instead.
        let header_control = if full_bleed { back } else { close };
        let title = theme_manager_tr("Edit Terminal Style");
        let title_size = if full_bleed { 15.0 } else { 16.0 };
        let badge_hint = if view.editor_builtin {
            theme_manager_tr("Built-in")
        } else {
            theme_manager_tr("Custom")
        };
        let style_id = view.editor_id.trim();
        let header = div()
            .flex_none()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .w_full()
            .px_5()
            .when(full_bleed, |el| el.pt_3().pb_2())
            .when(!full_bleed, |el| el.pt_4().pb_3())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .min_w_0()
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(px(title_size))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.text_primary)
                                    .child(title),
                            )
                            .child(theme_manager_badge(badge_hint, !view.editor_builtin, theme)),
                    )
                    .when(!style_id.is_empty(), |el| {
                        el.child(
                            div()
                                .min_w_0()
                                .whitespace_normal()
                                .font_family("Consolas")
                                .text_xs()
                                .text_color(theme.text_muted)
                                .child(SharedString::from(format!(
                                    "{}：{style_id}",
                                    theme_manager_tr("Style ID")
                                ))),
                        )
                    }),
            )
            .child(header_control);

        // Fixed live preview strip: the Host renders `theme_manager_preview`
        // from the editor draft, so this box follows color edits while the
        // name / role / ANSI fields scroll below it.
        let preview = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap_2()
            .w_full()
            .px_5()
            .pt_4()
            .pb_3()
            .child(theme_manager_section_title(
                theme_manager_tr("Preview"),
                theme,
            ))
            .child(theme_preview_box(
                view,
                theme,
                "theme-editor-preview-box",
                false,
            ));
        let mut body = div()
            .id("theme-editor-body")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .gap_4()
            .w_full()
            .overflow_y_scroll()
            .px_5()
            .pt_1()
            .pb_4();
        // Name.
        body = body.child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .w_full()
                .flex_none()
                .child(theme_manager_section_title(theme_manager_tr("Name"), theme))
                .child(self.theme_editor_text_field(view, &ThemeEditorField::Name, theme, cx)),
        );
        // Role colors.
        let mut roles = div()
            .flex()
            .flex_col()
            .gap_2()
            .w_full()
            .flex_none()
            .child(theme_manager_section_title(
                theme_manager_tr("Role colors"),
                theme,
            ))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .whitespace_normal()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(theme_manager_tr(theme_editor_color_hint(
                        color_picker::AVAILABLE,
                    ))),
            );
        for role in ThemeEditorRole::ALL {
            roles = roles.child(self.theme_editor_role_row(view, role, theme, cx));
        }
        body = body.child(roles);
        // 16 ANSI colors in two columns (0..7 | 8..15).
        let mut ansi = div().flex().flex_col().gap_2().w_full().flex_none().child(
            theme_manager_section_title(theme_manager_tr("ANSI colors"), theme),
        );
        for row_index in 0u8..8 {
            let line = div()
                .flex()
                .flex_row()
                .items_center()
                .gap_3()
                .w_full()
                .min_w_0()
                .child(self.theme_editor_ansi_cell(view, row_index, theme, cx))
                .child(self.theme_editor_ansi_cell(view, row_index + 8, theme, cx));
            ansi = ansi.child(line);
        }
        body = body.child(ansi);
        let note = if view.editor_builtin {
            theme_manager_tr(
                "Built-in styles are read-only. Clone this style to make a custom copy.",
            )
        } else {
            theme_manager_tr("Changes update the host draft immediately; Save persists the theme.")
        };
        body = body.child(
            div()
                .flex_none()
                .w_full()
                .min_w_0()
                .whitespace_normal()
                .text_xs()
                .text_color(if view.editor_builtin {
                    theme.caution
                } else {
                    theme.text_muted
                })
                .child(note),
        );

        let mut footer = div()
            .flex_none()
            .flex()
            .flex_col()
            .gap_2()
            .w_full()
            .px_5()
            .pt_3()
            .pb_4();
        if let Some(error) = self
            .theme_manager
            .inline_error
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
        {
            footer = footer.child(theme_manager_error_line(error, theme));
        }
        let cancel = theme_manager_button(
            "theme-editor-cancel",
            theme_manager_tr("Cancel"),
            ThemeManagerButtonKind::Secondary,
            !pending,
            false,
            theme,
            cx,
            |this, window, cx| this.theme_manager_editor_cancel(window, cx),
        );
        let save = theme_manager_button(
            "theme-editor-save",
            theme_manager_tr("Save"),
            ThemeManagerButtonKind::Primary,
            editable,
            focus == ThemeEditorFocus::Save,
            theme,
            cx,
            |this, window, cx| this.theme_manager_editor_save(window, cx),
        );
        footer = footer.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_end()
                .gap_2()
                .w_full()
                .child(cancel)
                .child(save),
        );
        theme_manager_card_shell("theme-editor-card", theme, cx)
            .role(Role::Dialog)
            .aria_label(title.to_owned())
            .flex()
            .flex_col()
            .max_w_full()
            .max_h_full()
            // Task-86: full-bleed native sub-dialog (OS titlebar only).
            .when(full_bleed, |el| {
                el.size_full()
                    .bg(theme.window_bg)
                    .rounded(px(0.0))
                    .border_0()
                    .shadow_none()
            })
            .when(!full_bleed, |el| el.w(px(760.0)).h(px(680.0)))
            .child(header)
            .child(theme_manager_divider(theme))
            .child(preview)
            .child(body)
            .child(theme_manager_divider(theme))
            .child(footer)
    }

    /// Read-only input for one editor field; picks the id / aria / focus state
    /// from the field kind and the local editor focus.
    fn theme_editor_text_field(
        &self,
        view: &ThemeManagerView,
        field: &ThemeEditorField,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let editable = self.theme_manager.editor_editable(view);
        let focus = ThemeEditorFocus::from_text_field(field.clone());
        let focused = editable && self.theme_manager.editor_focus == focus;
        let value = self.theme_manager.editor_value(view, field);
        let caret = self.theme_manager.editor_caret_for(view, field);
        let (id, aria_label, placeholder, mono): (SharedString, SharedString, &'static str, bool) =
            match field {
                ThemeEditorField::Name => (
                    SharedString::from("theme-editor-name"),
                    SharedString::from(theme_manager_tr("Theme name")),
                    theme_manager_tr("Theme name"),
                    false,
                ),
                ThemeEditorField::Role(role) => (
                    SharedString::from(format!("theme-editor-role-{}", role.host_id())),
                    SharedString::from(
                        theme_manager_tr("{role} color").replace("{role}", role.label()),
                    ),
                    theme_manager_tr("Color hex"),
                    true,
                ),
                ThemeEditorField::Ansi(index) => (
                    SharedString::from(format!("theme-editor-ansi-{index}")),
                    SharedString::from(
                        theme_manager_tr("ANSI {index} color")
                            .replace("{index}", &index.to_string()),
                    ),
                    theme_manager_tr("Color hex"),
                    true,
                ),
            };
        theme_manager_input_field(
            id,
            aria_label,
            value,
            caret,
            placeholder,
            focused,
            editable,
            mono,
            focus,
            theme,
            cx,
        )
    }

    /// Color swatch for one role / ANSI editor field. When the editor is
    /// editable (user theme, open editor, no pending call) and the native color
    /// dialog exists on this target, clicking opens it seeded with the draft
    /// color; otherwise the chip stays a plain preview (typing the hex field
    /// remains the edit path). A confirmed pick goes through the same
    /// echo-guarded draft and Host action as typing; cancel changes nothing.
    fn theme_editor_color_button(
        &self,
        view: &ThemeManagerView,
        field: &ThemeEditorField,
        value: &str,
        aria_label: SharedString,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let key = field.color_key().unwrap_or_else(|| "text".to_owned());
        let mut chip = theme_manager_editor_chip(value, theme)
            .id(SharedString::from(format!("theme-editor-color-pick-{key}")));
        let enabled = self.theme_manager.editor_editable(view)
            && field.color_key().is_some()
            && color_picker::AVAILABLE
            && !self.theme_manager.color_pick_in_flight;
        if enabled {
            let field_for_click = field.clone();
            chip = chip
                .role(Role::Button)
                .aria_label(aria_label)
                .cursor_pointer()
                .hover(|style| style.border_color(theme.accent))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _ev, window, cx| {
                        cx.stop_propagation();
                        this.theme_manager_pick_color(field_for_click.clone(), window, cx);
                    }),
                );
        }
        chip
    }

    /// One role-color row: label, hex input and clickable chip preview of the
    /// draft (opens the native color picker when editable).
    fn theme_editor_role_row(
        &self,
        view: &ThemeManagerView,
        role: ThemeEditorRole,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let field = ThemeEditorField::Role(role);
        let value = self.theme_manager.editor_value(view, &field).to_owned();
        let input = self.theme_editor_text_field(view, &field, theme, cx);
        let aria_label = SharedString::from(format!(
            "{} {}",
            theme_manager_tr("Pick color..."),
            role.host_id()
        ));
        let chip = self.theme_editor_color_button(view, &field, &value, aria_label, theme, cx);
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
                    .w(px(64.0))
                    .text_xs()
                    .text_color(theme.text_secondary)
                    .child(role.label()),
            )
            .child(div().flex_1().min_w_0().child(input))
            .child(chip)
    }

    /// One ANSI color cell: `ANSI n` label, hex input and clickable chip preview.
    fn theme_editor_ansi_cell(
        &self,
        view: &ThemeManagerView,
        index: u8,
        theme: &Theme,
        cx: &mut Context<Self>,
    ) -> Div {
        let field = ThemeEditorField::Ansi(index);
        let value = self.theme_manager.editor_value(view, &field).to_owned();
        let input = self.theme_editor_text_field(view, &field, theme, cx);
        let aria_label = SharedString::from(format!(
            "{} ANSI {index}",
            theme_manager_tr("Pick color...")
        ));
        let chip = self.theme_editor_color_button(view, &field, &value, aria_label, theme, cx);
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1p5()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .flex_none()
                    .w(px(44.0))
                    .text_size(px(10.0))
                    .text_color(theme.text_muted)
                    .child(SharedString::from(format!("ANSI {index}"))),
            )
            .child(div().flex_1().min_w_0().child(input))
            .child(chip)
    }
}

/// Transparent full-window click-catcher behind the open row menu: a left or
/// right click outside the card dismisses the menu without reaching the
/// manager behind it. Painted through `deferred` + `anchored` (window
/// coordinates, viewport-sized) so the tool window's root inset / clip mask
/// cannot shift or clip it.
fn theme_manager_row_menu_scrim(
    menu: &ThemeManagerRowMenu,
    cx: &mut Context<ShellView>,
) -> AnyElement {
    let scrim = div()
        .id("theme-manager-row-menu-scrim")
        .occlude()
        .w(px(menu.viewport_width.max(1.0)))
        .h(px(menu.viewport_height.max(1.0)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _ev, _window, cx| {
                cx.stop_propagation();
                this.theme_manager.close_row_menu();
                cx.notify();
            }),
        )
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, _ev, _window, cx| {
                cx.stop_propagation();
                this.theme_manager.close_row_menu();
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

fn theme_manager_button_id(button: ThemeManagerToolbarButton) -> &'static str {
    match button {
        ThemeManagerToolbarButton::New => "theme-manager-new",
        ThemeManagerToolbarButton::ApplyDefault => "theme-manager-apply-default",
        ThemeManagerToolbarButton::Close => "theme-manager-toolbar-close",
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

    fn mods() -> ThemeManagerKeyMods {
        ThemeManagerKeyMods {
            control: false,
            alt: false,
            shift: false,
            platform: false,
        }
    }

    fn shift_mods() -> ThemeManagerKeyMods {
        ThemeManagerKeyMods {
            shift: true,
            ..mods()
        }
    }

    fn row(
        id: &str,
        name: &str,
        builtin: bool,
        selected: bool,
        current: bool,
    ) -> ThemeManagerRowData {
        ThemeManagerRowData {
            id: id.to_owned(),
            name: name.to_owned(),
            swatches: vec![
                [0x11, 0x22, 0x33],
                [0x44, 0x55, 0x66],
                [0x77, 0x88, 0x99],
                [0xaa, 0xbb, 0xcc],
                [0x01, 0x02, 0x03],
                [0x04, 0x05, 0x06],
                [0x07, 0x08, 0x09],
                [0x0a, 0x0b, 0x0c],
            ],
            builtin,
            selected,
            current,
        }
    }

    fn sample_frame() -> ThemePreviewFrame {
        ThemePreviewFrame {
            width: 2,
            height: 2,
            cell_width: 7,
            cell_height: 14,
            rgba: vec![
                0x10, 0x20, 0x30, 0xff, 0x40, 0x50, 0x60, 0xff, 0x70, 0x80, 0x90, 0xff, 0xa0, 0xb0,
                0xc0, 0xff,
            ],
        }
    }

    fn builtin_row() -> ThemeManagerRowData {
        row("default", "Default Dark", true, false, true)
    }

    fn custom_row() -> ThemeManagerRowData {
        row("my-theme", "My Theme", false, true, false)
    }

    /// Two rows, the custom user theme selected (non-default), with a preview.
    fn populated_view() -> ThemeManagerView {
        ThemeManagerView {
            visible: true,
            rows: vec![builtin_row(), custom_row()],
            selected_index: 1,
            default_name_text: "Default Dark".to_owned(),
            selected_is_default: false,
            builtin_count: 1,
            user_count: 1,
            preview: Some(sample_frame()),
            preview_background: [0x10, 0x20, 0x30],
            ..ThemeManagerView::default()
        }
    }

    /// The selected custom theme open in the editor with all 21 fields set.
    fn editor_view() -> ThemeManagerView {
        let mut view = populated_view();
        view.rows[1].name = "My Theme".to_owned();
        view.editor_open = true;
        view.editor_builtin = false;
        view.editor_id = "my-theme".to_owned();
        view.editor_name = "My Theme".to_owned();
        view.editor_foreground = "#aabbcc".to_owned();
        view.editor_background = "#101010".to_owned();
        view.editor_cursor = "#ffffff".to_owned();
        view.editor_selection = "#334455".to_owned();
        view.editor_ansi = (0u8..16).map(|index| format!("#{index:02x}0000")).collect();
        view
    }

    fn sync_now(state: &mut ThemeManagerState, view: &ThemeManagerView) -> Instant {
        let now = Instant::now();
        state.sync_at(view, "Ready", now);
        now
    }

    // ---- view mapping -------------------------------------------------------

    #[test]
    fn from_projection_maps_every_theme_manager_and_editor_field() {
        let mut projection = ShellProjection::default();
        projection.theme_manager_visible = true;
        projection.theme_manager_rows = vec![
            ThemeManagerRowData {
                id: "default".to_owned(),
                name: "Default Dark".to_owned(),
                swatches: vec![[1, 2, 3], [4, 5, 6], [7, 8, 9], [10, 11, 12], [13, 14, 15]],
                builtin: true,
                selected: false,
                current: true,
            },
            ThemeManagerRowData {
                id: "custom-1".to_owned(),
                name: "Custom One".to_owned(),
                swatches: vec![[21, 22, 23]],
                builtin: false,
                selected: true,
                current: false,
            },
        ];
        projection.theme_manager_selected_index = 1;
        projection.theme_manager_default_name_text = "Default Dark".to_owned();
        projection.theme_manager_selected_is_default = false;
        projection.theme_manager_builtin_count = 1;
        projection.theme_manager_user_count = 1;
        projection.theme_manager_preview = Some(sample_frame());
        projection.theme_manager_preview_background = [0x12, 0x34, 0x56];
        projection.theme_manager_remove_confirm_visible = true;
        projection.theme_manager_remove_name_text = "Custom One".to_owned();
        projection.theme_manager_remove_reference_count = 2;
        projection.theme_editor_open = true;
        projection.theme_editor_builtin = false;
        projection.theme_editor_id = "custom-1".to_owned();
        projection.theme_editor_name = "Custom Draft".to_owned();
        projection.theme_editor_foreground = "#aabbcc".to_owned();
        projection.theme_editor_background = "#101010".to_owned();
        projection.theme_editor_cursor = "#ffffff".to_owned();
        projection.theme_editor_selection = "#334455".to_owned();
        projection.theme_editor_ansi = (0u8..16).map(|index| format!("#{index:02x}0000")).collect();

        let view = ThemeManagerView::from_projection(&projection);
        assert!(view.visible);
        assert_eq!(view.rows, projection.theme_manager_rows);
        assert_eq!(view.selected_index, 1);
        assert_eq!(view.default_name_text, "Default Dark");
        assert!(!view.selected_is_default);
        assert_eq!(view.builtin_count, 1);
        assert_eq!(view.user_count, 1);
        assert_eq!(view.preview, Some(sample_frame()));
        assert_eq!(view.preview_background, [0x12, 0x34, 0x56]);
        assert!(view.remove_confirm_visible);
        assert_eq!(view.remove_name_text, "Custom One");
        assert_eq!(view.remove_reference_count, 2);
        assert!(view.editor_open);
        assert!(!view.editor_builtin);
        assert_eq!(view.editor_id, "custom-1");
        assert_eq!(view.editor_name, "Custom Draft");
        assert_eq!(view.editor_foreground, "#aabbcc");
        assert_eq!(view.editor_background, "#101010");
        assert_eq!(view.editor_cursor, "#ffffff");
        assert_eq!(view.editor_selection, "#334455");
        assert_eq!(view.editor_ansi, projection.theme_editor_ansi);
        assert_eq!(
            view.selected_row_ref().map(|row| row.id.as_str()),
            Some("custom-1")
        );

        // Tolerant defaults: an absent slice is hidden / empty and never panics.
        let empty = ThemeManagerView::from_projection(&ShellProjection::default());
        assert_eq!(empty, ThemeManagerView::default());
        assert!(!empty.visible);
        assert!(!empty.editor_open);
        assert!(!empty.remove_confirm_visible);
        assert!(empty.rows.is_empty());
        assert!(empty.preview.is_none());
        assert!(empty.selected_row_ref().is_none());
        assert_eq!(empty.selected_row_index(), None);
    }

    #[test]
    fn swatches_split_into_role_and_accent_chips_and_hex_parses_like_host() {
        let swatches: Vec<[u8; 3]> = (0u8..12).map(|i| [i, i + 1, i + 2]).collect();
        assert_eq!(theme_row_role_swatches(&swatches), &swatches[..4]);
        assert_eq!(theme_row_accent_swatches(&swatches), &swatches[4..12]);

        assert_eq!(theme_row_role_swatches(&swatches[..2]), &swatches[..2]);
        assert!(theme_row_accent_swatches(&swatches[..3]).is_empty());
        let eight = swatches[..8].to_vec();
        assert_eq!(theme_row_role_swatches(&eight).len(), 4);
        assert_eq!(theme_row_accent_swatches(&eight), &swatches[4..8]);
        assert!(theme_row_role_swatches(&[]).is_empty());
        assert!(theme_row_accent_swatches(&[]).is_empty());

        assert_eq!(theme_hex_rgb("#12abff"), Some([0x12, 0xab, 0xff]));
        assert_eq!(theme_hex_rgb("12ABFF"), Some([0x12, 0xab, 0xff]));
        assert_eq!(theme_hex_rgb("  #12abff  "), Some([0x12, 0xab, 0xff]));
        for bad in [
            "", "#", "#12345", "#1234567", "#gggggg", "red", "#12abf", "#12abff0",
        ] {
            assert_eq!(theme_hex_rgb(bad), None, "must reject {bad:?}");
        }

        let color = rgb_color([0, 51, 102]);
        assert!((color.r - 0.0).abs() < 1e-6);
        assert!((color.g - 0.2).abs() < 1e-6);
        assert!((color.b - 0.4).abs() < 1e-6);
        assert_eq!(color.a, 1.0);
    }

    #[test]
    fn preview_rgba_converts_to_bgra_fits_inside_the_box_and_builds_a_render_image() {
        let frame = ThemePreviewFrame {
            width: 2,
            height: 1,
            cell_width: 0,
            cell_height: 0,
            rgba: vec![1, 2, 3, 255, 4, 5, 6, 128],
        };
        assert_eq!(
            theme_preview_bgra(&frame),
            Some(vec![3, 2, 1, 255, 6, 5, 4, 128])
        );
        let image = theme_preview_image(&frame).expect("valid frame yields an image");
        assert_eq!(
            image.as_bytes(0).expect("frame bytes"),
            &[3, 2, 1, 255, 6, 5, 4, 128]
        );
        // The aspect ratio is preserved and the result stays inside the box.
        assert_eq!(
            theme_preview_fit(&frame, 500.0, 150.0),
            Some((300.0, 150.0))
        );

        let wide = ThemePreviewFrame {
            width: 738,
            height: 126,
            cell_width: 9,
            cell_height: 18,
            rgba: Vec::new(),
        };
        let (width, height) = theme_preview_fit(&wide, 500.0, 150.0).expect("fit wide frame");
        assert!((width - 500.0).abs() < 0.01, "{width}");
        assert!((height - 500.0 * 126.0 / 738.0).abs() < 0.01, "{height}");
        assert!(width <= 500.0 && height <= 150.0);

        // Malformed frames fall back (None) instead of panicking or painting
        // invented pixels.
        let short_buffer = ThemePreviewFrame {
            rgba: vec![1, 2, 3, 255],
            ..frame.clone()
        };
        assert_eq!(theme_preview_bgra(&short_buffer), None);
        assert!(theme_preview_image(&short_buffer).is_none());
        let zero = ThemePreviewFrame {
            width: 0,
            height: 0,
            rgba: Vec::new(),
            ..frame.clone()
        };
        assert_eq!(theme_preview_bgra(&zero), None);
        assert!(theme_preview_image(&zero).is_none());
        assert!(theme_preview_fit(&zero, 500.0, 150.0).is_none());
        assert!(theme_preview_fit(&frame, 0.0, 150.0).is_none());
        assert!(theme_preview_fit(&frame, 500.0, -1.0).is_none());
    }

    #[test]
    fn editor_layer_keeps_the_host_preview_frame_and_follows_draft_echoes() {
        // Host projection with the editor open: the preview frame is the Host's
        // draft render and is copied verbatim into the view (never cleared by
        // the editor layer).
        let mut projection = ShellProjection::default();
        projection.theme_manager_visible = true;
        projection.theme_manager_rows = vec![custom_row()];
        projection.theme_manager_selected_index = 0;
        projection.theme_manager_preview = Some(sample_frame());
        projection.theme_manager_preview_background = [0x10, 0x20, 0x30];
        projection.theme_editor_open = true;
        projection.theme_editor_builtin = false;
        projection.theme_editor_id = "my-theme".to_owned();
        projection.theme_editor_name = "My Theme".to_owned();
        projection.theme_editor_foreground = "#112233".to_owned();

        let view = ThemeManagerView::from_projection(&projection);
        assert_eq!(theme_manager_active_layer(&view), ThemeManagerLayer::Editor);
        assert_eq!(theme_preview_frame(&view), Some(&sample_frame()));

        let mut state = ThemeManagerState::default();
        let now = Instant::now();
        state.sync_at(&view, "Ready", now);
        assert!(state.editor_editable(&view));

        // A draft color echo carries a fresh Host frame while the editor stays
        // open: the view mirrors it as-is and local editor sync keeps the layer.
        let mut draft_frame = sample_frame();
        draft_frame.rgba = vec![
            0xaa, 0xbb, 0xcc, 0xff, 0x10, 0x20, 0x30, 0xff, 0x40, 0x50, 0x60, 0xff, 0x70, 0x80,
            0x90, 0xff,
        ];
        projection.theme_editor_foreground = "#aabbcc".to_owned();
        projection.theme_manager_preview = Some(draft_frame.clone());
        let updated = ThemeManagerView::from_projection(&projection);
        state.sync_at(&updated, "Ready", now);
        assert_eq!(state.rendered_editor_id, "my-theme");
        assert_eq!(
            theme_manager_active_layer(&updated),
            ThemeManagerLayer::Editor
        );
        assert_eq!(theme_preview_frame(&updated), Some(&draft_frame));

        // The frame paints as a valid image fitted inside the fixed 500×150 box.
        let frame = theme_preview_frame(&updated).expect("editor keeps the host frame");
        let image = theme_preview_image(frame).expect("valid frame yields an image");
        assert_eq!(image.as_bytes(0).expect("frame bytes").len(), 16);
        let (width, height) =
            theme_preview_fit(frame, THEME_PREVIEW_BOX_WIDTH, THEME_PREVIEW_BOX_HEIGHT)
                .expect("frame fits the preview box");
        assert!(width <= THEME_PREVIEW_BOX_WIDTH && height <= THEME_PREVIEW_BOX_HEIGHT);

        // The editor preview does not depend on the manager row selection.
        let mut editor_only = updated.clone();
        editor_only.rows.clear();
        editor_only.selected_index = -1;
        assert_eq!(
            theme_manager_active_layer(&editor_only),
            ThemeManagerLayer::Editor
        );
        assert_eq!(theme_preview_frame(&editor_only), Some(&draft_frame));

        // A hidden manager never paints a stale frame.
        let mut hidden = updated.clone();
        hidden.visible = false;
        assert_eq!(theme_preview_frame(&hidden), None);
    }

    // ---- Host action payloads ----------------------------------------------

    #[test]
    fn host_actions_use_the_exact_host_methods_and_argument_types() {
        assert_eq!(
            method_and_args(&theme_manager_open_action()),
            ("open_theme_manager", Vec::new())
        );
        assert_eq!(
            method_and_args(&theme_manager_close_action()),
            ("close_theme_manager", Vec::new())
        );
        assert_eq!(
            method_and_args(&theme_manager_select_row_action(2)),
            ("select_theme_manager_row", vec![HostArg::Int(2)])
        );
        assert_eq!(
            method_and_args(&theme_manager_select_row_action(-1)),
            ("select_theme_manager_row", vec![HostArg::Int(-1)])
        );
        assert_eq!(
            method_and_args(&theme_manager_apply_default_action()),
            ("apply_theme_manager_selection", Vec::new())
        );
        assert_eq!(
            method_and_args(&theme_manager_clone_action("my-theme")),
            (
                "clone_color_theme",
                vec![HostArg::Str("my-theme".to_owned())]
            )
        );
        assert_eq!(
            method_and_args(&theme_manager_open_editor_action("my-theme")),
            (
                "open_theme_editor",
                vec![HostArg::Str("my-theme".to_owned())]
            )
        );
        assert_eq!(
            method_and_args(&theme_manager_request_delete_action("my-theme")),
            (
                "request_delete_color_theme",
                vec![HostArg::Str("my-theme".to_owned())]
            )
        );
        assert_eq!(
            method_and_args(&theme_manager_confirm_delete_action()),
            ("confirm_delete_color_theme", Vec::new())
        );
        assert_eq!(
            method_and_args(&theme_manager_cancel_delete_action()),
            ("cancel_delete_color_theme", Vec::new())
        );
        assert_eq!(
            method_and_args(&theme_manager_close_editor_action()),
            ("close_theme_editor", Vec::new())
        );
        assert_eq!(
            method_and_args(&theme_manager_update_name_action("New Name")),
            (
                "update_theme_editor_name",
                vec![HostArg::Str("New Name".to_owned())]
            )
        );
        assert_eq!(
            method_and_args(&theme_manager_update_role_action("foreground", "#112233")),
            (
                "update_theme_editor_role_color",
                vec![
                    HostArg::Str("foreground".to_owned()),
                    HostArg::Str("#112233".to_owned())
                ]
            )
        );
        assert_eq!(
            method_and_args(&theme_manager_update_ansi_action(15, "#aabbcc")),
            (
                "update_theme_editor_ansi_color",
                vec![HostArg::Int(15), HostArg::Str("#aabbcc".to_owned())]
            )
        );
        assert_eq!(
            method_and_args(&theme_manager_save_editor_action()),
            ("save_theme_editor", Vec::new())
        );

        // Field-level builder: exact role ids, ANSI integer index, name text.
        for role in ThemeEditorRole::ALL {
            let field = ThemeEditorField::Role(role);
            let (method, args) =
                method_and_args(&theme_editor_field_update_action(&field, "#010203"));
            assert_eq!(method, "update_theme_editor_role_color");
            assert_eq!(
                args,
                vec![
                    HostArg::Str(role.host_id().to_owned()),
                    HostArg::Str("#010203".to_owned())
                ]
            );
        }
        for index in [0u8, 7, 15] {
            let field = ThemeEditorField::Ansi(index);
            let (method, args) =
                method_and_args(&theme_editor_field_update_action(&field, "#010203"));
            assert_eq!(method, "update_theme_editor_ansi_color");
            assert_eq!(
                args,
                vec![
                    HostArg::Int(i64::from(index)),
                    HostArg::Str("#010203".to_owned())
                ]
            );
        }
        assert_eq!(
            method_and_args(&theme_editor_field_update_action(
                &ThemeEditorField::Name,
                "A"
            )),
            (
                "update_theme_editor_name",
                vec![HostArg::Str("A".to_owned())]
            )
        );
    }

    #[test]
    fn editor_field_mapping_reads_host_values_and_out_of_range_ansi_is_empty() {
        let mut view = editor_view();
        assert_eq!(
            theme_editor_field_value(&view, &ThemeEditorField::Name),
            "My Theme"
        );
        assert_eq!(
            theme_editor_field_value(&view, &ThemeEditorField::Role(ThemeEditorRole::Foreground)),
            "#aabbcc"
        );
        assert_eq!(
            theme_editor_field_value(&view, &ThemeEditorField::Role(ThemeEditorRole::Background)),
            "#101010"
        );
        assert_eq!(
            theme_editor_field_value(&view, &ThemeEditorField::Role(ThemeEditorRole::Cursor)),
            "#ffffff"
        );
        assert_eq!(
            theme_editor_field_value(&view, &ThemeEditorField::Role(ThemeEditorRole::Selection)),
            "#334455"
        );
        assert_eq!(
            theme_editor_field_value(&view, &ThemeEditorField::Ansi(0)),
            "#000000"
        );
        assert_eq!(
            theme_editor_field_value(&view, &ThemeEditorField::Ansi(15)),
            "#0f0000"
        );
        assert_eq!(
            theme_editor_field_value(&view, &ThemeEditorField::Ansi(16)),
            ""
        );
        assert_eq!(
            theme_editor_field_value(&view, &ThemeEditorField::Ansi(255)),
            ""
        );
        view.editor_ansi.truncate(2);
        assert_eq!(
            theme_editor_field_value(&view, &ThemeEditorField::Ansi(2)),
            ""
        );

        assert_eq!(
            ThemeEditorFocus::Name.text_field(),
            Some(ThemeEditorField::Name)
        );
        assert_eq!(
            ThemeEditorFocus::Role(ThemeEditorRole::Background).text_field(),
            Some(ThemeEditorField::Role(ThemeEditorRole::Background))
        );
        assert_eq!(
            ThemeEditorFocus::Ansi(7).text_field(),
            Some(ThemeEditorField::Ansi(7))
        );
        assert_eq!(ThemeEditorFocus::Save.text_field(), None);
        assert_eq!(ThemeEditorFocus::Close.text_field(), None);
        assert_eq!(
            ThemeEditorFocus::from_text_field(ThemeEditorField::Role(ThemeEditorRole::Cursor)),
            ThemeEditorFocus::Role(ThemeEditorRole::Cursor)
        );
        assert_eq!(
            ThemeEditorFocus::from_text_field(ThemeEditorField::Ansi(3)),
            ThemeEditorFocus::Ansi(3)
        );
        assert_eq!(ThemeEditorRole::Foreground.host_id(), "foreground");
        assert_eq!(ThemeEditorRole::Background.host_id(), "background");
        assert_eq!(ThemeEditorRole::Cursor.host_id(), "cursor");
        assert_eq!(ThemeEditorRole::Selection.host_id(), "selection");
        assert_eq!(ThemeEditorRole::Foreground.label(), "前景");
        assert_eq!(ThemeEditorRole::Selection.label(), "选区");
        assert_eq!(ThemeEditorRole::ALL.len(), 4);
    }

    // ---- toolbar / layer / delete helpers -----------------------------------

    #[test]
    fn toolbar_enablement_follows_selection_default_builtin_layer_and_pending() {
        let view = populated_view(); // custom selected, non-default
        for button in [
            ThemeManagerToolbarButton::New,
            ThemeManagerToolbarButton::ApplyDefault,
            ThemeManagerToolbarButton::Close,
        ] {
            assert!(
                theme_manager_toolbar_enabled(&view, false, button),
                "{button:?}"
            );
            assert!(
                !theme_manager_toolbar_enabled(&view, true, button),
                "pending disables {button:?}"
            );
        }

        let mut default_view = view.clone();
        default_view.selected_is_default = true;
        assert!(!theme_manager_toolbar_enabled(
            &default_view,
            false,
            ThemeManagerToolbarButton::ApplyDefault
        ));
        assert!(theme_manager_toolbar_enabled(
            &default_view,
            false,
            ThemeManagerToolbarButton::New
        ));

        // Built-in selected: New stays available (duplicates as custom); the
        // default stays disabled while it is the current default.
        let mut builtin_view = populated_view();
        builtin_view.selected_index = 0;
        assert!(builtin_view.selected_row_ref().unwrap().builtin);
        assert!(theme_manager_toolbar_enabled(
            &builtin_view,
            false,
            ThemeManagerToolbarButton::New
        ));
        assert!(!theme_manager_toolbar_enabled(
            &builtin_view,
            false,
            ThemeManagerToolbarButton::ApplyDefault
        ));
        builtin_view.selected_is_default = false;
        builtin_view.rows[0].current = false;
        assert!(theme_manager_toolbar_enabled(
            &builtin_view,
            false,
            ThemeManagerToolbarButton::ApplyDefault
        ));

        // No selection: New / Apply disabled; Close stays available.
        let mut none_view = populated_view();
        none_view.selected_index = -1;
        for row in &mut none_view.rows {
            row.selected = false;
        }
        assert!(none_view.selected_row_ref().is_none());
        for button in [
            ThemeManagerToolbarButton::New,
            ThemeManagerToolbarButton::ApplyDefault,
        ] {
            assert!(
                !theme_manager_toolbar_enabled(&none_view, false, button),
                "{button:?}"
            );
        }
        assert!(theme_manager_toolbar_enabled(
            &none_view,
            false,
            ThemeManagerToolbarButton::Close
        ));

        // Editor / confirm layers hide every manager control; hidden disables all.
        let mut layered = populated_view();
        layered.editor_open = true;
        for button in [
            ThemeManagerToolbarButton::New,
            ThemeManagerToolbarButton::ApplyDefault,
            ThemeManagerToolbarButton::Close,
        ] {
            assert!(
                !theme_manager_toolbar_enabled(&layered, false, button),
                "{button:?}"
            );
        }
        layered.editor_open = false;
        layered.remove_confirm_visible = true;
        for button in [
            ThemeManagerToolbarButton::New,
            ThemeManagerToolbarButton::ApplyDefault,
            ThemeManagerToolbarButton::Close,
        ] {
            assert!(!theme_manager_toolbar_enabled(&layered, false, button));
        }
        layered.remove_confirm_visible = false;
        layered.visible = false;
        for button in [
            ThemeManagerToolbarButton::New,
            ThemeManagerToolbarButton::ApplyDefault,
            ThemeManagerToolbarButton::Close,
        ] {
            assert!(!theme_manager_toolbar_enabled(&layered, false, button));
        }
    }

    #[test]
    fn row_menu_offers_edit_duplicate_delete_and_respects_builtin_layer_and_pending() {
        let view = populated_view(); // custom selected
        let custom = view.selected_row_ref().unwrap().id.clone();
        for action in [
            ThemeManagerRowMenuAction::Edit,
            ThemeManagerRowMenuAction::Duplicate,
            ThemeManagerRowMenuAction::Delete,
        ] {
            assert!(
                theme_manager_row_menu_enabled(&view, false, &custom, action),
                "{action:?}"
            );
            assert!(
                !theme_manager_row_menu_enabled(&view, true, &custom, action),
                "pending disables {action:?}"
            );
        }
        // Built-in: Edit / Delete disabled, Duplicate stays available.
        assert!(!theme_manager_row_menu_enabled(
            &view,
            false,
            "default",
            ThemeManagerRowMenuAction::Edit
        ));
        assert!(!theme_manager_row_menu_enabled(
            &view,
            false,
            "default",
            ThemeManagerRowMenuAction::Delete
        ));
        assert!(theme_manager_row_menu_enabled(
            &view,
            false,
            "default",
            ThemeManagerRowMenuAction::Duplicate
        ));
        // Unknown / empty ids and non-manager layers never enable an action.
        assert!(!theme_manager_row_menu_enabled(
            &view,
            false,
            "missing",
            ThemeManagerRowMenuAction::Duplicate
        ));
        assert!(!theme_manager_row_menu_enabled(
            &view,
            false,
            "",
            ThemeManagerRowMenuAction::Duplicate
        ));
        let mut layered = view.clone();
        layered.editor_open = true;
        assert!(!theme_manager_row_menu_enabled(
            &layered,
            false,
            &custom,
            ThemeManagerRowMenuAction::Duplicate
        ));
        layered.editor_open = false;
        layered.remove_confirm_visible = true;
        assert!(!theme_manager_row_menu_enabled(
            &layered,
            false,
            &custom,
            ThemeManagerRowMenuAction::Edit
        ));
        layered.remove_confirm_visible = false;
        layered.visible = false;
        assert!(!theme_manager_row_menu_enabled(
            &layered,
            false,
            &custom,
            ThemeManagerRowMenuAction::Delete
        ));
    }

    #[test]
    fn layers_confirm_over_editor_over_manager_and_focus_order_wraps() {
        let mut view = populated_view();
        assert_eq!(
            theme_manager_active_layer(&view),
            ThemeManagerLayer::Manager
        );
        view.editor_open = true;
        assert_eq!(theme_manager_active_layer(&view), ThemeManagerLayer::Editor);
        view.remove_confirm_visible = true;
        assert_eq!(
            theme_manager_active_layer(&view),
            ThemeManagerLayer::DeleteConfirm
        );
        view.remove_confirm_visible = false;
        view.editor_open = false;
        assert_eq!(
            theme_manager_active_layer(&view),
            ThemeManagerLayer::Manager
        );

        assert_eq!(
            theme_manager_next_focus(ThemeManagerFocus::List, true),
            ThemeManagerFocus::New
        );
        assert_eq!(
            theme_manager_next_focus(ThemeManagerFocus::List, false),
            ThemeManagerFocus::Close
        );
        assert_eq!(
            theme_manager_next_focus(ThemeManagerFocus::New, true),
            ThemeManagerFocus::ApplyDefault
        );
        assert_eq!(
            theme_manager_next_focus(ThemeManagerFocus::ApplyDefault, true),
            ThemeManagerFocus::Close
        );
        assert_eq!(
            theme_manager_next_focus(ThemeManagerFocus::Close, true),
            ThemeManagerFocus::List
        );
        assert_eq!(THEME_MANAGER_FOCUS_ORDER.len(), 4);
        assert_eq!(
            THEME_MANAGER_FOCUS_ORDER,
            [
                ThemeManagerFocus::List,
                ThemeManagerFocus::New,
                ThemeManagerFocus::ApplyDefault,
                ThemeManagerFocus::Close,
            ]
        );
        assert_eq!(
            ThemeManagerFocus::New.toolbar_button(),
            Some(ThemeManagerToolbarButton::New)
        );
        assert_eq!(
            ThemeManagerFocus::ApplyDefault.toolbar_button(),
            Some(ThemeManagerToolbarButton::ApplyDefault)
        );
        assert_eq!(
            ThemeManagerFocus::Close.toolbar_button(),
            Some(ThemeManagerToolbarButton::Close)
        );
        assert_eq!(ThemeManagerFocus::List.toolbar_button(), None);
        assert_eq!(
            ThemeManagerFocus::from_button(ThemeManagerToolbarButton::New),
            ThemeManagerFocus::New
        );
        assert_eq!(
            ThemeManagerFocus::from_button(ThemeManagerToolbarButton::ApplyDefault),
            ThemeManagerFocus::ApplyDefault
        );
        assert_eq!(
            ThemeManagerFocus::from_button(ThemeManagerToolbarButton::Close),
            ThemeManagerFocus::Close
        );
    }

    #[test]
    fn subdialogs_are_full_bleed_only_in_the_native_tool_window() {
        // In-shell overlays stay centred cards over the dimmed scrim.
        assert!(!theme_manager_subdialog_full_bleed(false));
        // Native tool-window editor / delete-confirm layers fill the window in
        // normal flow (no scrim frame / rounded card) and keep a compact title
        // row with a visible Back control.
        assert!(theme_manager_subdialog_full_bleed(true));
        assert_eq!(theme_manager_tr("Edit Terminal Style"), "编辑终端样式");
        assert_eq!(theme_manager_tr("Delete Terminal Style"), "删除终端样式");
        assert_eq!(theme_manager_tr("Back"), "返回");
    }

    #[test]
    fn delete_target_message_and_commit_enablement_follow_the_host_projection() {
        let mut view = populated_view();
        view.remove_confirm_visible = true;
        view.remove_name_text = "My Theme".to_owned();
        view.remove_reference_count = 3;
        assert_eq!(
            theme_manager_delete_target(&view).as_deref(),
            Some("my-theme")
        );
        assert!(theme_manager_commit_enabled(&view, false));
        assert!(
            !theme_manager_commit_enabled(&view, true),
            "pending disables the red button"
        );
        assert!(
            !theme_manager_commit_enabled(&populated_view(), false),
            "confirm must be projected"
        );

        let message = theme_manager_remove_message(&view);
        assert!(message.contains("My Theme"), "{message}");
        assert!(message.contains('3'), "{message}");
        assert!(message.contains("无法撤销"), "{message}");
        assert!(message.contains("改为默认样式"), "{message}");
        view.remove_reference_count = 0;
        let message = theme_manager_remove_message(&view);
        assert!(message.contains("My Theme"), "{message}");
        assert!(message.contains("没有"), "{message}");

        // Blank Host name falls back to the selected row's name, then to a
        // generic label; it never invents a theme.
        view.remove_name_text.clear();
        assert!(theme_manager_remove_message(&view).contains("My Theme"));
        view.selected_index = -1;
        for row in &mut view.rows {
            row.selected = false;
        }
        let message = theme_manager_remove_message(&view);
        assert!(message.contains("此样式"), "{message}");

        // Stale selection: target resolves by the projected remove name.
        let mut stale = populated_view();
        stale.remove_confirm_visible = true;
        stale.remove_name_text = "My Theme".to_owned();
        stale.selected_index = -1;
        for row in &mut stale.rows {
            row.selected = false;
        }
        assert_eq!(
            theme_manager_delete_target(&stale).as_deref(),
            Some("my-theme")
        );
        stale.remove_name_text = "Default Dark".to_owned();
        assert_eq!(
            theme_manager_delete_target(&stale),
            None,
            "built-ins are never a target"
        );

        // Built-in selected: no delete target, red button disabled.
        let mut builtin = populated_view();
        builtin.remove_confirm_visible = true;
        builtin.remove_name_text = "Default Dark".to_owned();
        builtin.selected_index = 0;
        assert_eq!(theme_manager_delete_target(&builtin), None);
        assert!(!theme_manager_commit_enabled(&builtin, false));
    }

    #[test]
    fn next_selection_wraps_and_tolerates_missing_host_selection() {
        let mut view = populated_view(); // selected_index 1, two rows
        assert_eq!(theme_manager_next_selection(&view, 1), Some(0));
        assert_eq!(theme_manager_next_selection(&view, -1), Some(0));

        view.selected_index = -1;
        view.rows[0].selected = true;
        view.rows[1].selected = false;
        assert_eq!(theme_manager_next_selection(&view, 1), Some(1));
        assert_eq!(theme_manager_next_selection(&view, -1), Some(1));

        view.rows[0].selected = false;
        assert_eq!(theme_manager_next_selection(&view, 1), Some(0));
        assert_eq!(theme_manager_next_selection(&view, -1), Some(1));

        // Out-of-range projected index: falls back to the selected flag.
        view.selected_index = 99;
        view.rows[1].selected = true;
        assert_eq!(theme_manager_next_selection(&view, 1), Some(0));
        assert_eq!(theme_manager_next_selection(&view, -1), Some(0));

        let empty = ThemeManagerView {
            visible: true,
            ..ThemeManagerView::default()
        };
        assert_eq!(theme_manager_next_selection(&empty, 1), None);
        assert_eq!(theme_manager_next_selection(&empty, -1), None);
        assert_eq!(empty.selected_row_index(), None);
        assert!(!empty.row_is_selected(0, &builtin_row()));
    }

    #[test]
    fn local_copy_helpers_are_localized_and_count_from_host_fields() {
        assert_eq!(theme_manager_tr("Terminal Styles"), "终端样式");
        assert_eq!(theme_manager_tr("Apply as Default"), "应用为默认");
        assert_eq!(theme_manager_tr("New style"), "新建样式");
        assert_eq!(theme_manager_tr("Duplicate"), "复制为自定义");
        assert_eq!(theme_manager_tr("No style selected"), "尚未选择主题");
        assert_eq!(theme_manager_tr("No themes available."), "还没有自定义主题");
        assert_eq!(theme_manager_tr("Delete..."), "删除…");
        assert_eq!(theme_manager_tr("Save"), "保存");
        assert_eq!(theme_manager_tr("unknown-key"), "unknown-key");

        let view = populated_view();
        assert_eq!(theme_manager_counts_line(&view), "内置 1 · 自定义 1");
        let mut negative = view.clone();
        negative.builtin_count = -2;
        negative.user_count = -1;
        assert_eq!(theme_manager_counts_line(&negative), "内置 0 · 自定义 0");

        assert_eq!(
            theme_manager_default_line("Default Dark"),
            "当前默认：Default Dark"
        );
        assert_eq!(theme_manager_default_line("  "), "当前默认：—");
    }

    #[test]
    fn row_selection_highlight_follows_the_row_flag_or_host_index() {
        let view = populated_view();
        assert!(view.row_is_selected(1, &view.rows[1]));
        assert!(!view.row_is_selected(0, &view.rows[0]));
        let mut stale = populated_view();
        stale.selected_index = -1;
        assert!(
            stale.row_is_selected(1, &stale.rows[1]),
            "row.selected fallback"
        );
        assert!(!stale.row_is_selected(1, &stale.rows[0]));
        stale.rows[1].selected = false;
        assert!(!stale.row_is_selected(1, &stale.rows[1]));
        assert_eq!(stale.selected_row_index(), None);
        let mut index_only = populated_view();
        index_only.rows[1].selected = false;
        assert!(index_only.row_is_selected(1, &index_only.rows[1]));
        assert_eq!(index_only.selected_row_index(), Some(1));
    }

    // ---- key router: manager / confirm --------------------------------------

    #[test]
    fn manager_key_router_handles_tab_arrows_enter_esc_and_swallows_text() {
        let view = populated_view();
        let mut state = ThemeManagerState::default();
        sync_now(&mut state, &view);
        let key = |k: &str, ch: Option<&str>| {
            theme_manager_key_intent(&view, &state, k, ch, false, mods())
        };
        assert_eq!(key("tab", None), ThemeManagerKeyIntent::FocusNext);
        assert_eq!(
            theme_manager_key_intent(&view, &state, "tab", None, false, shift_mods()),
            ThemeManagerKeyIntent::FocusPrev
        );
        assert_eq!(key("down", None), ThemeManagerKeyIntent::MoveSelection(1));
        assert_eq!(key("up", None), ThemeManagerKeyIntent::MoveSelection(-1));
        assert_eq!(
            key("arrowdown", None),
            ThemeManagerKeyIntent::MoveSelection(1)
        );
        assert_eq!(
            key("arrow_up", None),
            ThemeManagerKeyIntent::MoveSelection(-1)
        );
        assert_eq!(key("enter", None), ThemeManagerKeyIntent::ActivateFocus);
        assert_eq!(key("return", None), ThemeManagerKeyIntent::ActivateFocus);
        assert_eq!(
            key("space", Some(" ")),
            ThemeManagerKeyIntent::ActivateFocus
        );
        assert_eq!(key("escape", None), ThemeManagerKeyIntent::CloseManager);
        assert_eq!(key("esc", None), ThemeManagerKeyIntent::CloseManager);
        assert_eq!(key("a", Some("a")), ThemeManagerKeyIntent::Ignore);
        assert_eq!(key("backspace", None), ThemeManagerKeyIntent::Ignore);
        let ctrl = ThemeManagerKeyMods {
            control: true,
            ..mods()
        };
        assert_eq!(
            theme_manager_key_intent(&view, &state, "v", Some("v"), false, ctrl),
            ThemeManagerKeyIntent::Ignore
        );
        assert_eq!(
            theme_manager_key_intent(&view, &state, "escape", None, false, ctrl),
            ThemeManagerKeyIntent::Ignore
        );
    }

    #[test]
    fn row_context_menu_owns_keyboard_and_only_escape_dismisses_it() {
        let view = populated_view();
        let mut state = ThemeManagerState::default();
        sync_now(&mut state, &view);
        state.row_menu = Some(ThemeManagerRowMenu {
            row_id: "my-theme".to_owned(),
            anchor_x: 120.0,
            anchor_y: 80.0,
            viewport_width: 1000.0,
            viewport_height: 700.0,
        });
        for (key, ch) in [
            ("enter", None),
            ("return", None),
            ("space", Some(" ")),
            ("tab", None),
            ("down", None),
            ("up", None),
            ("a", Some("a")),
        ] {
            assert_eq!(
                theme_manager_key_intent(&view, &state, key, ch, false, mods()),
                ThemeManagerKeyIntent::Ignore,
                "{key} must not reach the manager behind the menu"
            );
        }
        assert_eq!(
            theme_manager_key_intent(&view, &state, "escape", None, false, mods()),
            ThemeManagerKeyIntent::DismissRowMenu
        );
        assert_eq!(
            theme_manager_key_intent(&view, &state, "esc", None, false, shift_mods()),
            ThemeManagerKeyIntent::DismissRowMenu
        );
        // Pending still swallows Esc even with the menu open.
        let t0 = Instant::now();
        assert!(state.begin_clone(&view, "Ready", t0));
        assert_eq!(
            theme_manager_key_intent(&view, &state, "escape", None, false, mods()),
            ThemeManagerKeyIntent::Ignore
        );
    }

    #[test]
    fn row_menu_is_dropped_when_layer_or_pending_changes() {
        let t0 = Instant::now();
        let view = populated_view();
        let mut state = ThemeManagerState::default();
        state.sync_at(&view, "Ready", t0);
        let menu = || {
            Some(ThemeManagerRowMenu {
                row_id: "my-theme".to_owned(),
                anchor_x: 10.0,
                anchor_y: 20.0,
                viewport_width: 1000.0,
                viewport_height: 700.0,
            })
        };
        state.row_menu = menu();
        let mut editing = view.clone();
        editing.editor_open = true;
        state.sync_at(&editing, "Ready", t0);
        assert!(state.row_menu.is_none(), "editor layer dismisses the menu");

        state.row_menu = menu();
        state.sync_at(&view, "Ready", t0);
        assert!(
            state.row_menu.is_some(),
            "manager layer keeps the local menu"
        );
        assert!(state.begin_clone(&view, "Ready", t0));
        state.sync_at(&view, "Ready", t0);
        assert!(state.row_menu.is_none(), "pending dismisses the menu");
    }

    #[test]
    fn delete_confirm_never_confirms_from_enter_space_or_tab() {
        let mut view = populated_view();
        view.remove_confirm_visible = true;
        view.remove_name_text = "My Theme".to_owned();
        view.remove_reference_count = 2;
        let state = ThemeManagerState::default();
        assert_eq!(
            theme_manager_active_layer(&view),
            ThemeManagerLayer::DeleteConfirm
        );

        for (key, ch) in [
            ("enter", None),
            ("return", None),
            ("space", Some(" ")),
            ("tab", None),
            ("d", Some("d")),
            ("y", Some("y")),
            ("backspace", None),
        ] {
            assert_eq!(
                theme_manager_key_intent(&view, &state, key, ch, false, mods()),
                ThemeManagerKeyIntent::Ignore,
                "{key} must never confirm deletion"
            );
        }
        assert_eq!(
            theme_manager_key_intent(&view, &state, "escape", None, false, mods()),
            ThemeManagerKeyIntent::CancelConfirm
        );
        assert_eq!(
            theme_manager_key_intent(&view, &state, "esc", None, false, shift_mods()),
            ThemeManagerKeyIntent::CancelConfirm
        );
        let ctrl = ThemeManagerKeyMods {
            control: true,
            ..mods()
        };
        assert_eq!(
            theme_manager_key_intent(&view, &state, "v", Some("v"), false, ctrl),
            ThemeManagerKeyIntent::Ignore
        );
        assert_eq!(
            theme_manager_key_intent(&view, &state, "escape", None, false, ctrl),
            ThemeManagerKeyIntent::Ignore
        );

        // If both projections are set, the confirmation still wins; the
        // editor is next and the manager last.
        let mut both = view.clone();
        both.editor_open = true;
        assert_eq!(
            theme_manager_active_layer(&both),
            ThemeManagerLayer::DeleteConfirm
        );
        both.remove_confirm_visible = false;
        assert_eq!(theme_manager_active_layer(&both), ThemeManagerLayer::Editor);
        both.editor_open = false;
        assert_eq!(
            theme_manager_active_layer(&both),
            ThemeManagerLayer::Manager
        );

        // The confirm commit exists only as an explicit Host action builder
        // (dispatched solely by the red button's mouse handler).
        assert_eq!(
            method_and_args(&theme_manager_confirm_delete_action()),
            ("confirm_delete_color_theme", Vec::new())
        );
    }

    #[test]
    fn pending_calls_swallow_every_key_in_every_layer() {
        let t0 = Instant::now();
        let base = populated_view();
        let mut state = ThemeManagerState::default();
        state.sync_at(&base, "Ready", t0);
        assert!(state.begin_clone(&base, "Ready", t0));
        for key in [
            "escape",
            "esc",
            "enter",
            "return",
            "space",
            "tab",
            "a",
            "backspace",
        ] {
            assert_eq!(
                theme_manager_key_intent(&base, &state, key, Some("a"), false, mods()),
                ThemeManagerKeyIntent::Ignore,
                "pending Clone must swallow {key}"
            );
        }

        let editor = editor_view();
        let mut state = ThemeManagerState::default();
        state.sync_at(&editor, "Ready", t0);
        assert!(state.begin_save(&editor, "Ready", t0));
        for key in ["escape", "enter", "tab", "a", "backspace"] {
            assert_eq!(
                theme_manager_key_intent(&editor, &state, key, Some("a"), false, mods()),
                ThemeManagerKeyIntent::Ignore,
                "pending Save must swallow {key}"
            );
        }

        let mut confirm = populated_view();
        confirm.remove_confirm_visible = true;
        confirm.remove_name_text = "My Theme".to_owned();
        let mut state = ThemeManagerState::default();
        state.sync_at(&confirm, "Ready", t0);
        assert!(state.begin_delete(&confirm, "Ready", t0));
        for key in ["escape", "enter", "space", "tab"] {
            assert_eq!(
                theme_manager_key_intent(&confirm, &state, key, Some(" "), false, mods()),
                ThemeManagerKeyIntent::Ignore,
                "pending Delete must swallow {key}"
            );
        }
    }

    // ---- key router: editor -------------------------------------------------

    #[test]
    fn editor_default_focus_tab_order_and_key_router() {
        let view = editor_view();
        let mut state = ThemeManagerState::default();
        sync_now(&mut state, &view);
        assert_eq!(state.editor_focus, ThemeEditorFocus::Name);
        assert_eq!(theme_editor_initial_focus(&view), ThemeEditorFocus::Name);

        // Tab order: Name -> 4 roles -> 16 ANSI -> Save -> Close -> Name.
        let order = theme_editor_focus_order(&view);
        assert_eq!(order.len(), 23);
        assert_eq!(order[0], ThemeEditorFocus::Name);
        assert_eq!(
            order[1],
            ThemeEditorFocus::Role(ThemeEditorRole::Foreground)
        );
        assert_eq!(order[4], ThemeEditorFocus::Role(ThemeEditorRole::Selection));
        assert_eq!(order[5], ThemeEditorFocus::Ansi(0));
        assert_eq!(order[20], ThemeEditorFocus::Ansi(15));
        assert_eq!(order[21], ThemeEditorFocus::Save);
        assert_eq!(order[22], ThemeEditorFocus::Close);
        assert_eq!(
            theme_editor_next_focus(&view, ThemeEditorFocus::Name, true),
            ThemeEditorFocus::Role(ThemeEditorRole::Foreground)
        );
        assert_eq!(
            theme_editor_next_focus(
                &view,
                ThemeEditorFocus::Role(ThemeEditorRole::Selection),
                true
            ),
            ThemeEditorFocus::Ansi(0)
        );
        assert_eq!(
            theme_editor_next_focus(&view, ThemeEditorFocus::Ansi(15), true),
            ThemeEditorFocus::Save
        );
        assert_eq!(
            theme_editor_next_focus(&view, ThemeEditorFocus::Save, true),
            ThemeEditorFocus::Close
        );
        assert_eq!(
            theme_editor_next_focus(&view, ThemeEditorFocus::Close, true),
            ThemeEditorFocus::Name
        );
        assert_eq!(
            theme_editor_next_focus(&view, ThemeEditorFocus::Name, false),
            ThemeEditorFocus::Close
        );

        let intent = |key: &str, ch: Option<&str>, m: ThemeManagerKeyMods| {
            theme_manager_key_intent(&view, &state, key, ch, false, m)
        };
        assert_eq!(
            intent("tab", None, mods()),
            ThemeManagerKeyIntent::FocusNext
        );
        assert_eq!(
            intent("tab", None, shift_mods()),
            ThemeManagerKeyIntent::FocusPrev
        );
        // Enter in a text field is the non-destructive Save; Esc cancels only the editor.
        assert_eq!(
            intent("enter", None, mods()),
            ThemeManagerKeyIntent::SaveEditor
        );
        assert_eq!(
            intent("return", None, mods()),
            ThemeManagerKeyIntent::SaveEditor
        );
        assert_eq!(
            intent("escape", None, mods()),
            ThemeManagerKeyIntent::CancelEditor
        );
        // Typing in the name field appends; Space is a real space, not a save.
        assert_eq!(
            intent("a", Some("a"), mods()),
            ThemeManagerKeyIntent::AppendText("a".to_owned())
        );
        assert_eq!(
            intent("space", Some(" "), mods()),
            ThemeManagerKeyIntent::AppendText(" ".to_owned())
        );
        assert_eq!(
            intent("backspace", None, mods()),
            ThemeManagerKeyIntent::Backspace
        );
        let ctrl = ThemeManagerKeyMods {
            control: true,
            ..mods()
        };
        assert_eq!(intent("v", Some("v"), ctrl), ThemeManagerKeyIntent::Paste);
        assert_eq!(
            intent("c", Some("c"), ctrl),
            ThemeManagerKeyIntent::CopySelection
        );
        assert_eq!(
            intent("x", Some("x"), ctrl),
            ThemeManagerKeyIntent::CutSelection
        );
        assert_eq!(
            intent("a", Some("a"), ctrl),
            ThemeManagerKeyIntent::SelectAll
        );
        // Dead key / compose start is swallowed; AltGr produces text.
        assert_eq!(
            theme_manager_key_intent(&view, &state, "dead", None, true, mods()),
            ThemeManagerKeyIntent::Ignore
        );
        let altgr = ThemeManagerKeyMods {
            control: true,
            alt: true,
            ..mods()
        };
        assert_eq!(
            theme_manager_key_intent(&view, &state, "e", Some("€"), true, altgr),
            ThemeManagerKeyIntent::AppendText("€".to_owned())
        );
        // Up / Down are inert in the editor and never move the manager selection.
        assert_eq!(intent("down", None, mods()), ThemeManagerKeyIntent::Ignore);
        assert_eq!(intent("up", None, mods()), ThemeManagerKeyIntent::Ignore);

        // Button focus: Save / Close activated by Enter or Space (the editor
        // footer has only 取消 + accent 保存).
        // Separate states keep the `intent` closure's immutable borrow valid.
        let mut save_state = state.clone();
        save_state.editor_focus = ThemeEditorFocus::Save;
        assert_eq!(
            theme_manager_key_intent(&view, &save_state, "enter", None, false, mods()),
            ThemeManagerKeyIntent::SaveEditor
        );
        assert_eq!(
            theme_manager_key_intent(&view, &save_state, "space", Some(" "), false, mods()),
            ThemeManagerKeyIntent::SaveEditor
        );
        let mut close_state = state.clone();
        close_state.editor_focus = ThemeEditorFocus::Close;
        assert_eq!(
            theme_manager_key_intent(&view, &close_state, "enter", None, false, mods()),
            ThemeManagerKeyIntent::CancelEditor
        );
        assert_eq!(
            theme_manager_key_intent(&view, &close_state, "space", Some(" "), false, mods()),
            ThemeManagerKeyIntent::CancelEditor
        );
        // No printable text or backspace leaks while a button is focused.
        assert_eq!(
            theme_manager_key_intent(&view, &close_state, "a", Some("a"), false, mods()),
            ThemeManagerKeyIntent::Ignore
        );
        assert_eq!(
            theme_manager_key_intent(&view, &close_state, "backspace", None, false, mods()),
            ThemeManagerKeyIntent::Ignore
        );
        // Esc cancels from any focus target, including Save.
        assert_eq!(
            theme_manager_key_intent(&view, &save_state, "escape", None, false, mods()),
            ThemeManagerKeyIntent::CancelEditor
        );
    }

    #[test]
    fn builtin_editor_is_read_only_and_only_close_responds() {
        let mut view = editor_view();
        view.editor_builtin = true;
        let mut state = ThemeManagerState::default();
        sync_now(&mut state, &view);
        assert_eq!(state.editor_focus, ThemeEditorFocus::Close);
        assert_eq!(theme_editor_initial_focus(&view), ThemeEditorFocus::Close);
        assert_eq!(
            theme_editor_focus_order(&view),
            vec![ThemeEditorFocus::Close]
        );
        assert_eq!(
            theme_editor_next_focus(&view, ThemeEditorFocus::Close, true),
            ThemeEditorFocus::Close
        );
        assert_eq!(
            theme_editor_next_focus(&view, ThemeEditorFocus::Close, false),
            ThemeEditorFocus::Close
        );

        let intent = |key: &str, ch: Option<&str>| {
            theme_manager_key_intent(&view, &state, key, ch, false, mods())
        };
        assert_eq!(intent("escape", None), ThemeManagerKeyIntent::CancelEditor);
        assert_eq!(intent("enter", None), ThemeManagerKeyIntent::CancelEditor);
        assert_eq!(
            intent("space", Some(" ")),
            ThemeManagerKeyIntent::CancelEditor
        );
        assert_eq!(intent("a", Some("a")), ThemeManagerKeyIntent::Ignore);
        assert_eq!(intent("backspace", None), ThemeManagerKeyIntent::Ignore);
        assert_eq!(intent("tab", None), ThemeManagerKeyIntent::FocusNext);
        let ctrl = ThemeManagerKeyMods {
            control: true,
            ..mods()
        };
        assert_eq!(
            theme_manager_key_intent(&view, &state, "v", Some("v"), false, ctrl),
            ThemeManagerKeyIntent::Ignore
        );

        assert!(!theme_manager_editor_save_enabled(&view, false));
        assert!(!state.editor_editable(&view));
        assert!(!state.editor_append(&view, ThemeEditorField::Name, "x"));
        assert!(!state.editor_backspace(&view, ThemeEditorField::Name));
        assert!(state.editor_drafts.is_empty());
        // A built-in editor cannot start a save, even when forced.
        assert!(!state.begin_save(&view, "Ready", Instant::now()));
        assert_eq!(state.pending, None);
    }

    // ---- editor drafts / echo guard ----------------------------------------

    #[test]
    fn editor_drafts_are_local_until_the_matching_host_echo_arrives() {
        let view = editor_view();
        let mut state = ThemeManagerState::default();
        sync_now(&mut state, &view);
        assert_eq!(
            state.editor_value(&view, &ThemeEditorField::Name),
            "My Theme"
        );
        assert!(state.editor_append(&view, ThemeEditorField::Name, "!"));
        assert_eq!(
            state.editor_value(&view, &ThemeEditorField::Name),
            "My Theme!"
        );
        assert_eq!(
            method_and_args(&state.editor_field_action(&view, &ThemeEditorField::Name)),
            (
                "update_theme_editor_name",
                vec![HostArg::Str("My Theme!".to_owned())]
            )
        );

        // Unchanged projection (echo outstanding): the draft stays authoritative.
        state.sync_at(&view, "Ready", Instant::now());
        assert_eq!(
            state.editor_value(&view, &ThemeEditorField::Name),
            "My Theme!"
        );

        // An older in-flight echo ("My Theme") arrives while we await "My Theme!".
        let mut older = view.clone();
        older.editor_name = "My Theme".to_owned();
        state.sync_at(&older, "Ready", Instant::now());
        assert_eq!(
            state.editor_value(&older, &ThemeEditorField::Name),
            "My Theme!"
        );
        assert_eq!(state.editor_drafts.len(), 1);

        // The echo of the full draft arrives: draft is released, Host wins.
        let mut echoed = view.clone();
        echoed.editor_name = "My Theme!".to_owned();
        state.sync_at(&echoed, "Ready", Instant::now());
        assert!(state.editor_drafts.is_empty());
        assert_eq!(
            state.editor_value(&echoed, &ThemeEditorField::Name),
            "My Theme!"
        );

        // With no outstanding draft an independent Host change is shown as-is.
        let mut reset = echoed.clone();
        reset.editor_name = "Host Reset".to_owned();
        state.sync_at(&reset, "Ready", Instant::now());
        assert_eq!(
            state.editor_value(&reset, &ThemeEditorField::Name),
            "Host Reset"
        );
    }

    #[test]
    fn editing_role_and_ansi_fields_emits_full_values_and_filters_single_line_input() {
        let view = editor_view();
        let mut state = ThemeManagerState::default();
        sync_now(&mut state, &view);

        // Role: full value from the Host draft + appended suffix.
        assert!(state.editor_append(
            &view,
            ThemeEditorField::Role(ThemeEditorRole::Background),
            "ff"
        ));
        assert_eq!(
            state.editor_value(&view, &ThemeEditorField::Role(ThemeEditorRole::Background)),
            "#101010ff"
        );
        assert_eq!(
            method_and_args(
                &state.editor_field_action(
                    &view,
                    &ThemeEditorField::Role(ThemeEditorRole::Background)
                )
            ),
            (
                "update_theme_editor_role_color",
                vec![
                    HostArg::Str("background".to_owned()),
                    HostArg::Str("#101010ff".to_owned())
                ]
            )
        );

        // ANSI: JSON integer index + full value.
        assert!(state.editor_append(&view, ThemeEditorField::Ansi(15), "0"));
        assert_eq!(
            state.editor_value(&view, &ThemeEditorField::Ansi(15)),
            "#0f00000"
        );
        assert_eq!(
            method_and_args(&state.editor_field_action(&view, &ThemeEditorField::Ansi(15))),
            (
                "update_theme_editor_ansi_color",
                vec![HostArg::Int(15), HostArg::Str("#0f00000".to_owned())]
            )
        );
        // Fields keep independent drafts.
        assert_eq!(
            state.editor_value(&view, &ThemeEditorField::Name),
            "My Theme"
        );
        assert_eq!(
            state.editor_value(&view, &ThemeEditorField::Ansi(0)),
            "#000000"
        );
        assert_eq!(state.editor_drafts.len(), 2);

        // Multi-line paste is filtered to a single line (control chars such as
        // the newline are dropped; no extra space is inserted); control-only
        // input is refused.
        assert!(!state.editor_append(&view, ThemeEditorField::Name, "\n\r\t"));
        assert!(state.editor_append(&view, ThemeEditorField::Name, " A\nB "));
        assert_eq!(
            state.editor_value(&view, &ThemeEditorField::Name),
            "My Theme AB "
        );
        assert!(state.editor_backspace(&view, ThemeEditorField::Name));
        assert_eq!(
            state.editor_value(&view, &ThemeEditorField::Name),
            "My Theme AB"
        );
        assert_eq!(state.editor_drafts.len(), 3);
    }

    #[test]
    fn editor_append_and_backspace_require_the_editable_editor_layer() {
        let t0 = Instant::now();
        let view = editor_view();
        let mut state = ThemeManagerState::default();
        state.sync_at(&view, "Ready", t0);

        // Pending call blocks editing.
        assert!(state.begin_save(&view, "Ready", t0));
        assert!(!state.editor_append(&view, ThemeEditorField::Name, "x"));
        assert!(!state.editor_backspace(&view, ThemeEditorField::Name));
        assert!(!state.editor_editable(&view));

        // Confirm layer blocks editing too.
        let mut confirm = view.clone();
        confirm.remove_confirm_visible = true;
        let mut state = ThemeManagerState::default();
        state.sync_at(&confirm, "Ready", t0);
        assert!(!state.editor_editable(&confirm));
        assert!(!state.editor_append(&confirm, ThemeEditorField::Name, "x"));

        // Closed editor blocks editing.
        let mut closed = view.clone();
        closed.editor_open = false;
        let mut state = ThemeManagerState::default();
        state.sync_at(&closed, "Ready", t0);
        assert!(!state.editor_editable(&closed));
        assert!(!state.editor_append(&closed, ThemeEditorField::Name, "x"));
        assert!(!state.editor_backspace(&closed, ThemeEditorField::Name));

        // Backspace on an already empty field is a no-op.
        let mut empty = editor_view();
        empty.editor_name.clear();
        let mut state = ThemeManagerState::default();
        state.sync_at(&empty, "Ready", t0);
        assert!(!state.editor_backspace(&empty, ThemeEditorField::Name));
        assert!(state.editor_drafts.is_empty());
    }

    // ---- pending calls ------------------------------------------------------

    #[test]
    fn begin_guards_follow_host_state_and_pending() {
        let t0 = Instant::now();
        let view = populated_view();

        let mut state = ThemeManagerState::default();
        assert!(state.begin_apply(&view, "", t0));
        assert!(!state.begin_apply(&view, "", t0), "double submit guarded");
        assert!(!state.begin_clone(&view, "", t0), "pending guard is shared");
        assert!(!state.begin_save(&view, "", t0));

        let mut default_selected = view.clone();
        default_selected.selected_is_default = true;
        default_selected.rows[1].current = true;
        let mut state = ThemeManagerState::default();
        assert!(!state.begin_apply(&default_selected, "", t0));

        let mut hidden = view.clone();
        hidden.visible = false;
        let mut state = ThemeManagerState::default();
        assert!(!state.begin_apply(&hidden, "", t0));
        assert!(!state.begin_clone(&hidden, "", t0));

        let mut editor_open = view.clone();
        editor_open.editor_open = true;
        let mut state = ThemeManagerState::default();
        assert!(!state.begin_apply(&editor_open, "", t0));
        assert!(!state.begin_clone(&editor_open, "", t0));

        let mut confirm_visible = view.clone();
        confirm_visible.remove_confirm_visible = true;
        let mut state = ThemeManagerState::default();
        assert!(!state.begin_apply(&confirm_visible, "", t0));
        assert!(!state.begin_clone(&confirm_visible, "", t0));

        // Clone requires a selected row; no selection blocks apply and clone.
        let mut none = populated_view();
        none.selected_index = -1;
        for row in &mut none.rows {
            row.selected = false;
        }
        let mut state = ThemeManagerState::default();
        assert!(!state.begin_apply(&none, "", t0));
        assert!(!state.begin_clone(&none, "", t0));

        // Save requires an open, editable editor.
        let editor = editor_view();
        let mut closed = editor.clone();
        closed.editor_open = false;
        let mut builtin = editor.clone();
        builtin.editor_builtin = true;
        let mut state = ThemeManagerState::default();
        assert!(!state.begin_save(&closed, "", t0));
        assert!(!state.begin_save(&builtin, "", t0));
        assert!(state.begin_save(&editor, "", t0));
        assert!(state.pending.is_some());
    }

    #[test]
    fn pending_apply_default_resolves_from_host_projection_worker_failure_or_timeout() {
        let view = populated_view();
        let mut state = ThemeManagerState::default();
        let t0 = sync_now(&mut state, &view);
        assert!(state.begin_apply(&view, "Ready", t0));
        assert_eq!(state.pending, Some(ThemeManagerPending::ApplyDefault));
        assert_eq!(state.pending_target, "my-theme");

        // Unchanged projection + unchanged status: pending stays, nothing optimistic.
        state.sync_at(&view, "Ready", t0 + Duration::from_millis(50));
        assert_eq!(state.pending, Some(ThemeManagerPending::ApplyDefault));
        assert_eq!(state.inline_error, None);

        // Host confirms by flipping the row's current flag / selected_is_default.
        let mut applied = view.clone();
        applied.rows[1].current = true;
        applied.rows[0].current = false;
        applied.selected_is_default = true;
        state.sync_at(&applied, "Ready", t0 + Duration::from_millis(100));
        assert_eq!(state.pending, None);
        assert_eq!(state.pending_started, None);
        assert_eq!(state.pending_target, "");
        assert_eq!(state.inline_error, None);

        // Worker error status "<method>: <detail>" fails closed with detail.
        let mut state = ThemeManagerState::default();
        sync_now(&mut state, &view);
        assert!(state.begin_apply(&view, "Ready", t0));
        state.sync_at(
            &view,
            "apply_theme_manager_selection: selected theme is no longer available",
            t0 + Duration::from_millis(10),
        );
        assert_eq!(state.pending, None);
        let error = state.inline_error.clone().expect("inline failure");
        assert!(error.contains("无法应用默认样式"), "{error}");
        assert!(
            error.contains("selected theme is no longer available"),
            "{error}"
        );

        // Timeout: pending holds just under the budget and fails at the budget.
        let mut state = ThemeManagerState::default();
        sync_now(&mut state, &view);
        assert!(state.begin_apply(&view, "Ready", t0));
        state.sync_at(
            &view,
            "Ready",
            t0 + THEME_MANAGER_TIMEOUT - Duration::from_millis(1),
        );
        assert_eq!(state.pending, Some(ThemeManagerPending::ApplyDefault));
        state.sync_at(&view, "Ready", t0 + THEME_MANAGER_TIMEOUT);
        assert_eq!(state.pending, None);
        let error = state.inline_error.clone().expect("timeout failure");
        assert!(error.contains("应用默认样式未完成"), "{error}");
    }

    #[test]
    fn pending_clone_resolves_when_editor_opens_or_plain_failure_status_changes() {
        let view = populated_view();
        let mut state = ThemeManagerState::default();
        let t0 = sync_now(&mut state, &view);
        assert!(state.begin_clone(&view, "Ready", t0));
        assert_eq!(state.pending, Some(ThemeManagerPending::Clone));
        state.sync_at(&view, "Ready", t0 + Duration::from_millis(50));
        assert_eq!(state.pending, Some(ThemeManagerPending::Clone));

        // Success: the Host opens the editor for the clone in the projection.
        let opened = editor_view();
        state.sync_at(&opened, "Ready", t0 + Duration::from_millis(100));
        assert_eq!(state.pending, None);
        assert_eq!(state.inline_error, None);
        assert!(state.rendered_editor_open);
        assert_eq!(state.editor_focus, ThemeEditorFocus::Name);
        assert_eq!(
            state.editor_value(&opened, &ThemeEditorField::Name),
            "My Theme"
        );
        assert!(state.editor_drafts.is_empty());

        // Failure: clone's Host error arrives as plain status text (fail_status).
        let mut state = ThemeManagerState::default();
        let t0 = sync_now(&mut state, &view);
        assert!(state.begin_clone(&view, "Ready", t0));
        state.sync_at(&view, "Ready", t0 + Duration::from_millis(10));
        assert_eq!(state.pending, Some(ThemeManagerPending::Clone));
        state.sync_at(
            &view,
            "unknown theme 'my-theme'",
            t0 + Duration::from_millis(20),
        );
        assert_eq!(state.pending, None);
        let error = state.inline_error.clone().expect("clone failure");
        assert!(error.contains("复制样式失败"), "{error}");
        assert!(error.contains("unknown theme 'my-theme'"), "{error}");
        assert!(!state.rendered_editor_open, "no optimistic editor open");
    }

    #[test]
    fn pending_delete_resolves_on_row_removal_worker_failure_or_timeout() {
        let t0 = Instant::now();
        let mut view = populated_view();
        view.remove_confirm_visible = true;
        view.remove_name_text = "My Theme".to_owned();
        view.remove_reference_count = 2;

        let mut state = ThemeManagerState::default();
        state.sync_at(&view, "Ready", t0);
        assert!(state.begin_delete(&view, "Ready", t0));
        assert_eq!(state.pending, Some(ThemeManagerPending::Delete));
        assert_eq!(state.pending_target, "my-theme");

        // Unchanged projection: nothing is optimistically removed or closed.
        state.sync_at(&view, "Ready", t0 + Duration::from_millis(10));
        assert_eq!(state.pending, Some(ThemeManagerPending::Delete));

        // Failure: Host clears the confirm and reports a worker error; the row stays.
        let mut failed = view.clone();
        failed.remove_confirm_visible = false;
        state.sync_at(
            &failed,
            "confirm_delete_color_theme: failed to save the config",
            t0 + Duration::from_millis(20),
        );
        assert_eq!(state.pending, None);
        let error = state.inline_error.clone().expect("delete failure");
        assert!(error.contains("删除样式失败"), "{error}");
        assert!(error.contains("failed to save the config"), "{error}");

        // Success: the target row disappears from the Host rows.
        let mut state = ThemeManagerState::default();
        state.sync_at(&view, "Ready", t0);
        assert!(state.begin_delete(&view, "Ready", t0));
        let mut removed = view.clone();
        removed.rows.remove(1);
        removed.selected_index = 0;
        removed.rows[0].selected = true;
        removed.remove_confirm_visible = false;
        state.sync_at(&removed, "Ready", t0 + Duration::from_millis(20));
        assert_eq!(state.pending, None);
        assert_eq!(state.inline_error, None);

        // Timeout: the confirm stays projected; the guard releases with a message.
        let mut state = ThemeManagerState::default();
        state.sync_at(&view, "Ready", t0);
        assert!(state.begin_delete(&view, "Ready", t0));
        state.sync_at(&view, "Ready", t0 + THEME_MANAGER_TIMEOUT);
        assert_eq!(state.pending, None);
        let error = state.inline_error.clone().expect("delete timeout");
        assert!(error.contains("删除样式未完成"), "{error}");
    }

    #[test]
    fn begin_delete_requires_host_confirmation_and_non_builtin_target() {
        let t0 = Instant::now();

        let no_confirm = populated_view();
        let mut state = ThemeManagerState::default();
        assert!(!state.begin_delete(&no_confirm, "", t0));

        let mut builtin = populated_view();
        builtin.selected_index = 0;
        builtin.rows[0].selected = true;
        builtin.rows[1].selected = false;
        builtin.remove_confirm_visible = true;
        builtin.remove_name_text = "Default Dark".to_owned();
        let mut state = ThemeManagerState::default();
        assert!(
            !state.begin_delete(&builtin, "", t0),
            "built-ins are immutable and never a delete target"
        );

        let mut confirm = populated_view();
        confirm.remove_confirm_visible = true;
        let mut state = ThemeManagerState::default();
        assert!(state.begin_delete(&confirm, "", t0));
        assert!(!state.begin_delete(&confirm, "", t0), "pending guard");
    }

    #[test]
    fn pending_save_resolves_on_editor_close_worker_failure_or_timeout() {
        let view = editor_view();
        let mut state = ThemeManagerState::default();
        let t0 = sync_now(&mut state, &view);
        assert!(state.begin_save(&view, "Ready", t0));
        assert_eq!(state.pending, Some(ThemeManagerPending::Save));

        state.sync_at(&view, "Ready", t0 + Duration::from_millis(10));
        assert_eq!(state.pending, Some(ThemeManagerPending::Save));

        // Host validation error arrives as worker status; the editor stays open.
        state.sync_at(
            &view,
            "save_theme_editor: theme has invalid color values",
            t0 + Duration::from_millis(20),
        );
        assert_eq!(state.pending, None);
        let error = state.inline_error.clone().expect("save failure");
        assert!(error.contains("保存样式失败"), "{error}");
        assert!(error.contains("theme has invalid color values"), "{error}");
        assert!(
            state.rendered_editor_open,
            "editor stays open for correction"
        );

        // Retry; the Host closes the editor on success.
        assert!(state.begin_save(&view, "Ready", t0 + Duration::from_millis(30)));
        let mut closed = view.clone();
        closed.editor_open = false;
        closed.editor_id.clear();
        state.sync_at(&closed, "Ready", t0 + Duration::from_millis(40));
        assert_eq!(state.pending, None);
        assert_eq!(state.inline_error, None);
        assert!(!state.rendered_editor_open);
        assert!(state.editor_drafts.is_empty());
        assert_eq!(state.editor_focus, ThemeEditorFocus::Name);

        // Timeout without any Host answer fails closed.
        let mut state = ThemeManagerState::default();
        sync_now(&mut state, &view);
        assert!(state.begin_save(&view, "Ready", t0));
        state.sync_at(&view, "Ready", t0 + THEME_MANAGER_TIMEOUT);
        assert_eq!(state.pending, None);
        let error = state.inline_error.clone().expect("save timeout");
        assert!(error.contains("保存样式未完成"), "{error}");
    }

    #[test]
    fn pending_methods_timeout_and_error_copy_match_host_dispatch() {
        for (pending, method, prefix) in [
            (
                ThemeManagerPending::ApplyDefault,
                "apply_theme_manager_selection",
                "无法应用默认样式",
            ),
            (
                ThemeManagerPending::Clone,
                "clone_color_theme",
                "复制样式失败",
            ),
            (
                ThemeManagerPending::Delete,
                "confirm_delete_color_theme",
                "删除样式失败",
            ),
            (
                ThemeManagerPending::Save,
                "save_theme_editor",
                "保存样式失败",
            ),
        ] {
            assert_eq!(pending.host_method(), method);
            let english = pending.timeout_message();
            let localized = theme_manager_tr(english);
            assert_ne!(
                localized, english,
                "timeout copy must be localized: {pending:?}"
            );
            assert_eq!(pending.error_message(""), localized);
            assert_eq!(pending.error_message("   "), localized);
            let with_detail = pending.error_message("  boom  ");
            assert!(with_detail.starts_with(prefix), "{with_detail}");
            assert!(with_detail.ends_with("boom"), "{with_detail}");
        }
    }

    // ---- sync lifecycle ------------------------------------------------------

    #[test]
    fn sync_resets_transients_on_fresh_open_and_clears_when_hidden() {
        let t0 = Instant::now();
        let view = editor_view();

        // A stale state that has never rendered: fresh open resets everything.
        let mut stale = ThemeManagerState {
            focus: ThemeManagerFocus::New,
            pending: Some(ThemeManagerPending::Clone),
            pending_started: Some(t0),
            pending_target: "old".to_owned(),
            pending_status_baseline: "old status".to_owned(),
            inline_error: Some("stale".to_owned()),
            rendered_editor_open: true,
            rendered_editor_id: "old".to_owned(),
            editor_focus: ThemeEditorFocus::Ansi(4),
            editor_drafts: vec![ThemeEditorDraft {
                field: ThemeEditorField::Name,
                value: "old draft".to_owned(),
                pending_echo: true,
            }],
            ..ThemeManagerState::default()
        };
        stale.sync_at(&view, "Ready", t0);
        assert!(stale.rendered_open);
        assert_eq!(stale.focus, ThemeManagerFocus::List);
        assert_eq!(stale.pending, None);
        assert_eq!(stale.pending_started, None);
        assert_eq!(stale.pending_target, "");
        assert_eq!(stale.pending_status_baseline, "");
        assert_eq!(stale.inline_error, None);
        assert!(stale.editor_drafts.is_empty());
        assert_eq!(stale.editor_focus, ThemeEditorFocus::Name);
        assert!(stale.rendered_editor_open);
        assert_eq!(stale.rendered_editor_id, "my-theme");

        // Hiding the manager clears every local buffer.
        stale.inline_error = Some("x".to_owned());
        stale.focus = ThemeManagerFocus::Close;
        let mut hidden = view.clone();
        hidden.visible = false;
        stale.sync_at(&hidden, "Ready", t0 + Duration::from_millis(10));
        assert_eq!(stale, ThemeManagerState::default());

        // Closing the editor on a later sync drops drafts and editor focus.
        let mut editing = ThemeManagerState::default();
        sync_now(&mut editing, &view);
        assert!(editing.editor_append(&view, ThemeEditorField::Name, "!"));
        assert_eq!(editing.editor_drafts.len(), 1);
        let mut closed = view.clone();
        closed.editor_open = false;
        closed.editor_id.clear();
        editing.sync_at(&closed, "Ready", t0 + Duration::from_millis(20));
        assert!(!editing.rendered_editor_open);
        assert_eq!(editing.rendered_editor_id, "");
        assert!(editing.editor_drafts.is_empty());
        assert_eq!(editing.editor_focus, ThemeEditorFocus::Name);
    }

    #[test]
    fn hidden_projection_never_keeps_local_pending_or_editor_state() {
        let t0 = Instant::now();
        let view = editor_view();
        let mut state = ThemeManagerState::default();
        sync_now(&mut state, &view);
        assert!(state.begin_save(&view, "Ready", t0));

        let mut hidden = view.clone();
        hidden.visible = false;
        state.sync_at(
            &hidden,
            "save_theme_editor: ignored while hidden",
            t0 + Duration::from_millis(10),
        );
        assert_eq!(state, ThemeManagerState::default());
        // A hidden gate must never read as visible / editable.
        assert!(!state.editor_editable(&hidden));
        assert_eq!(state.pending, None);
        assert_eq!(state.inline_error, None);
    }

    // ---- S5: native color picker draft path --------------------------------

    #[test]
    fn native_color_helpers_use_win32_colorref_byte_order() {
        // Win32 COLORREF is 0x00BBGGRR, while Host drafts store #RRGGBB.
        assert_eq!(theme_rgb_to_colorref([0x1e, 0x1e, 0x2e]), 0x002e_1e1e);
        assert_eq!(theme_colorref_to_rgb(0x002e_1e1e), [0x1e, 0x1e, 0x2e]);
        assert_eq!(theme_colorref_to_rgb(0xff12_abff), [0xff, 0xab, 0x12]);
        assert_eq!(theme_rgb_to_hex([0x12, 0xab, 0xff]), "#12abff");
        for rgb in [
            [0x00, 0x00, 0x00],
            [0xff, 0xff, 0xff],
            [0x0a, 0x0b, 0x0c],
            [0xfe, 0x01, 0x80],
        ] {
            let hex = theme_rgb_to_hex(rgb);
            assert_eq!(theme_hex_rgb(&hex), Some(rgb), "round trip {hex}");
            assert_eq!(
                theme_colorref_to_rgb(theme_rgb_to_colorref(rgb)),
                rgb,
                "COLORREF round trip"
            );
        }
        // A native picker with an invalid draft still has a usable seed path:
        // theme_hex_rgb rejects it so the dialog opens without CC_RGBINIT.
        assert_eq!(theme_hex_rgb("not-a-color"), None);
        assert_eq!(theme_hex_rgb("#12345"), None);
    }

    #[test]
    fn picked_color_replaces_the_draft_and_reuses_the_typed_host_action() {
        let view = editor_view();
        let mut state = ThemeManagerState::default();
        sync_now(&mut state, &view);

        // Role: replace the draft, then dispatch the same host method/args as
        // typing would (full value, Host role id first).
        assert!(state.editor_set_value(
            &view,
            ThemeEditorField::Role(ThemeEditorRole::Foreground),
            "#010203",
        ));
        assert_eq!(
            state.editor_value(&view, &ThemeEditorField::Role(ThemeEditorRole::Foreground)),
            "#010203"
        );
        let (method, args) = method_and_args(
            &state.editor_field_action(&view, &ThemeEditorField::Role(ThemeEditorRole::Foreground)),
        );
        assert_eq!(method, "update_theme_editor_role_color");
        assert_eq!(
            args,
            vec![
                HostArg::Str("foreground".to_owned()),
                HostArg::Str("#010203".to_owned()),
            ]
        );

        // ANSI: index is a JSON integer, value is the canonical hex string.
        assert!(state.editor_set_value(&view, ThemeEditorField::Ansi(7), "#a0b0c0"));
        let (method, args) =
            method_and_args(&state.editor_field_action(&view, &ThemeEditorField::Ansi(7)));
        assert_eq!(method, "update_theme_editor_ansi_color");
        assert_eq!(
            args,
            vec![HostArg::Int(7), HostArg::Str("#a0b0c0".to_owned())]
        );

        // Empty/whitespace picks are rejected; the previous draft stays.
        assert!(!state.editor_set_value(&view, ThemeEditorField::Ansi(7), "   "));
        assert_eq!(
            state.editor_value(&view, &ThemeEditorField::Ansi(7)),
            "#a0b0c0"
        );

        // A late Host projection (old value) cannot roll the draft back.
        let mut stale = view.clone();
        sync_now(&mut state, &stale);
        assert_eq!(
            state.editor_value(&view, &ThemeEditorField::Role(ThemeEditorRole::Foreground)),
            "#010203"
        );

        // Once the Host echoes the picked value the draft is dropped and the
        // projection is authoritative.
        stale.editor_foreground = "#010203".to_owned();
        stale.editor_ansi[7] = "#a0b0c0".to_owned();
        sync_now(&mut state, &stale);
        assert!(state.editor_drafts.iter().all(|draft| draft.field
            != ThemeEditorField::Role(ThemeEditorRole::Foreground)
            && draft.field != ThemeEditorField::Ansi(7)));
        assert_eq!(
            state.editor_value(&stale, &ThemeEditorField::Role(ThemeEditorRole::Foreground)),
            "#010203"
        );
    }

    #[test]
    fn picked_color_is_ignored_unless_the_user_editor_is_editable() {
        // Built-in (read-only) editor.
        let mut builtin = editor_view();
        builtin.editor_builtin = true;
        let mut state = ThemeManagerState::default();
        sync_now(&mut state, &builtin);
        assert!(!state.editor_set_value(
            &builtin,
            ThemeEditorField::Role(ThemeEditorRole::Background),
            "#112233",
        ));
        assert_eq!(
            state.editor_value(
                &builtin,
                &ThemeEditorField::Role(ThemeEditorRole::Background)
            ),
            "#101010"
        );

        // Delete-confirmation layer over the editor.
        let mut confirming = editor_view();
        confirming.remove_confirm_visible = true;
        let mut state = ThemeManagerState::default();
        sync_now(&mut state, &confirming);
        assert!(!state.editor_set_value(
            &confirming,
            ThemeEditorField::Role(ThemeEditorRole::Cursor),
            "#445566",
        ));

        // Hidden manager.
        let mut hidden = editor_view();
        hidden.visible = false;
        assert!(!state.editor_set_value(
            &hidden,
            ThemeEditorField::Role(ThemeEditorRole::Selection),
            "#778899",
        ));

        // In-flight Host call blocks new drafts.
        let view = editor_view();
        let mut state = ThemeManagerState::default();
        sync_now(&mut state, &view);
        assert!(state.begin_save(&view, "Ready", Instant::now()));
        assert!(!state.editor_set_value(
            &view,
            ThemeEditorField::Role(ThemeEditorRole::Foreground),
            "#abcdef",
        ));
    }

    // ---- S5: theme list auto-scroll ---------------------------------------

    fn long_view(selected_index: i32) -> ThemeManagerView {
        let rows = (0..12usize)
            .map(|index| {
                row(
                    &format!("theme-{index:02}"),
                    &format!("Theme {index:02}"),
                    index < 10,
                    i32::try_from(index) == Ok(selected_index),
                    index == 0,
                )
            })
            .collect();
        ThemeManagerView {
            visible: true,
            rows,
            selected_index,
            default_name_text: "Theme 00".to_owned(),
            selected_is_default: selected_index == 0,
            builtin_count: 10,
            user_count: 2,
            ..ThemeManagerView::default()
        }
    }

    #[test]
    fn scroll_target_is_the_host_selected_row_only_on_the_manager_layer() {
        let view = long_view(9);
        assert_eq!(theme_manager_scroll_target(&view), Some(9));
        // Open selects the default theme (Host contract): the default row is
        // the scroll target then.
        let opened = long_view(0);
        assert_eq!(theme_manager_scroll_target(&opened), Some(0));

        // Editor and delete confirmation replace the list.
        let mut editing = view.clone();
        editing.editor_open = true;
        assert_eq!(theme_manager_scroll_target(&editing), None);
        let mut confirming = view.clone();
        confirming.remove_confirm_visible = true;
        assert_eq!(theme_manager_scroll_target(&confirming), None);

        // Hidden manager / no rows / out-of-range selection with no row flag.
        let mut hidden = view.clone();
        hidden.visible = false;
        assert_eq!(theme_manager_scroll_target(&hidden), None);
        let mut empty = view.clone();
        empty.rows.clear();
        empty.selected_index = 0;
        assert_eq!(theme_manager_scroll_target(&empty), None);
        let mut stale = long_view(99);
        for row in &mut stale.rows {
            row.selected = false;
        }
        assert_eq!(theme_manager_scroll_target(&stale), None);
        stale.rows[5].selected = true;
        assert_eq!(theme_manager_scroll_target(&stale), Some(5));
        // The projected `selected` flag wins when the index is stale.
        stale.selected_index = 99;
        assert_eq!(theme_manager_scroll_target(&stale), Some(5));
    }

    #[test]
    fn scroll_state_requests_scroll_on_open_selection_change_and_reentry() {
        let mut scroll = ThemeManagerScrollState::default();
        let mut view = long_view(9);

        // Fresh open: one request for the selected row; repeat syncs with the
        // same selection never re-scroll (manual scrolling is left alone).
        assert_eq!(scroll.observe(&view), Some(9));
        assert_eq!(scroll.observe(&view), None);

        // Keyboard / click selection change: new row scrolls into view.
        view.selected_index = 3;
        for (index, row) in view.rows.iter_mut().enumerate() {
            row.selected = index == 3;
        }
        assert_eq!(scroll.observe(&view), Some(3));
        assert_eq!(scroll.observe(&view), None);

        // Clone opens the editor, then saving/closing re-enters the manager
        // layer with the cloned row selected → scroll to it.
        view.editor_open = true;
        assert_eq!(scroll.observe(&view), None);
        assert_eq!(scroll.observe(&view), None);
        let mut saved = long_view(11);
        saved.rows[11].id = "cloned-theme".to_owned();
        assert_eq!(scroll.observe(&saved), Some(11));
        assert_eq!(scroll.observe(&saved), None);

        // Apply keeps the selection; the manager layer never left, so no extra
        // scroll is queued (the selected/default row is already in view).
        let mut applied = saved.clone();
        applied.rows[11].current = true;
        applied.selected_is_default = true;
        assert_eq!(scroll.observe(&applied), None);

        // Close then reopen: the manager layer re-appears → scroll again to
        // the current Host selection (the default row after open).
        let mut hidden = applied.clone();
        hidden.visible = false;
        assert_eq!(scroll.observe(&hidden), None);
        let reopened = long_view(11);
        assert_eq!(scroll.observe(&reopened), Some(11));

        // Delete confirmation → cancel: list re-appears, scroll to selection.
        let mut confirming = reopened.clone();
        confirming.remove_confirm_visible = true;
        assert_eq!(scroll.observe(&confirming), None);
        assert_eq!(scroll.observe(&reopened), Some(11));

        // After delete, the row at the same numeric index now has a different
        // Host id → scroll (the remembered selection key includes the row id).
        let mut shifted = long_view(11);
        shifted.rows[11].id = "other-theme".to_owned();
        assert_eq!(scroll.observe(&shifted), Some(11));
        assert_eq!(scroll.observe(&shifted), None);
    }

    #[test]
    fn delete_prompt_role_labels_and_error_prefixes_switch_between_zh_and_en() {
        use crate::view::language::Language;

        let mut view = populated_view();
        view.remove_confirm_visible = true;
        view.remove_name_text = "My Theme".to_owned();
        view.remove_reference_count = 3;

        crate::view::i18n::set_active_language(Language::ZhCn);
        assert_eq!(ThemeEditorRole::Foreground.label(), "前景");
        assert_eq!(ThemeEditorRole::Background.label(), "背景");
        assert_eq!(ThemeEditorRole::Cursor.label(), "光标");
        assert_eq!(ThemeEditorRole::Selection.label(), "选区");
        assert_eq!(
            theme_manager_tr("{role} color").replace("{role}", ThemeEditorRole::Foreground.label()),
            "前景 颜色"
        );
        assert_eq!(
            theme_manager_tr("ANSI {index} color").replace("{index}", "3"),
            "ANSI 3 颜色"
        );
        assert_eq!(
            ThemeManagerPending::Save.error_message("denied"),
            "保存样式失败：denied"
        );
        assert_eq!(
            ThemeManagerPending::ApplyDefault.error_message("denied"),
            "无法应用默认样式：denied"
        );
        assert_eq!(
            ThemeManagerPending::Clone.error_message("denied"),
            "复制样式失败：denied"
        );
        assert_eq!(
            ThemeManagerPending::Delete.error_message("denied"),
            "删除样式失败：denied"
        );
        let zh = theme_manager_remove_message(&view);
        assert!(
            zh.contains("删除自定义样式“My Theme”？此操作无法撤销。"),
            "{zh}"
        );
        assert!(
            zh.contains(
                "有 3 个已保存的会话、文件夹或配置正在引用它，删除后这些引用将改为默认样式。"
            ),
            "{zh}"
        );
        view.remove_reference_count = 0;
        let zh = theme_manager_remove_message(&view);
        assert!(zh.contains("当前没有已保存的会话或文件夹引用它。"), "{zh}");
        view.remove_name_text.clear();
        view.selected_index = -1;
        for row in &mut view.rows {
            row.selected = false;
        }
        let zh = theme_manager_remove_message(&view);
        assert!(zh.contains("删除自定义样式“此样式”？"), "{zh}");

        crate::view::i18n::set_active_language(Language::EnUs);
        assert_eq!(ThemeEditorRole::Foreground.label(), "Foreground");
        assert_eq!(ThemeEditorRole::Background.label(), "Background");
        assert_eq!(ThemeEditorRole::Cursor.label(), "Cursor");
        assert_eq!(ThemeEditorRole::Selection.label(), "Selection");
        assert_eq!(
            theme_manager_tr("{role} color").replace("{role}", ThemeEditorRole::Selection.label()),
            "Selection color"
        );
        assert_eq!(
            theme_manager_tr("ANSI {index} color").replace("{index}", "3"),
            "ANSI 3 color"
        );
        assert_eq!(
            ThemeManagerPending::Save.error_message("denied"),
            "Could not save the style: denied"
        );
        assert_eq!(
            ThemeManagerPending::ApplyDefault.error_message("denied"),
            "Could not apply the default style: denied"
        );
        assert_eq!(
            ThemeManagerPending::Clone.error_message("denied"),
            "Could not clone the style: denied"
        );
        assert_eq!(
            ThemeManagerPending::Delete.error_message("denied"),
            "Could not delete the style: denied"
        );
        let en = theme_manager_remove_message(&view);
        assert!(
            en.contains("Delete custom style “This style”? This cannot be undone."),
            "{en}"
        );
        assert!(
            en.contains("No saved sessions or folders reference it."),
            "{en}"
        );
        view.remove_name_text = "My Theme".to_owned();
        view.remove_reference_count = 3;
        let en = theme_manager_remove_message(&view);
        assert!(
            en.contains("Delete custom style “My Theme”? This cannot be undone."),
            "{en}"
        );
        assert!(
            en.contains(
                "This style is referenced by 3 saved session(s), folder(s) or config scope(s); deleting it switches those references to the default style."
            ),
            "{en}"
        );
        // No Chinese copy may leak through any of the former hardcoded paths.
        for text in [en, ThemeManagerPending::Save.error_message("denied")] {
            assert!(
                !text
                    .chars()
                    .any(|ch| ('\u{4e00}'..='\u{9fff}').contains(&ch)),
                "en-US must not contain Chinese: {text}"
            );
        }
        crate::view::i18n::set_active_language(Language::ZhCn);
    }

    #[test]
    fn editor_color_hint_is_honest_without_a_native_color_picker() {
        use crate::view::i18n;
        use crate::view::language::Language;
        i18n::set_active_language(Language::EnUs);
        let with_picker = theme_editor_color_hint(true);
        assert!(
            with_picker.contains("Click a color swatch to pick a color"),
            "{with_picker}"
        );
        let without = theme_editor_color_hint(false);
        assert!(
            without.contains("native color picker is unavailable"),
            "{without}"
        );
        assert!(without.contains("Type a hex color"), "{without}");
        assert!(without.contains("preview only"), "{without}");
        assert_ne!(with_picker, without);
        // The non-Windows fallback hint must be localized too (no English leak
        // in zh-CN), and never invite a dead swatch click.
        i18n::set_active_language(Language::ZhCn);
        let zh = theme_manager_tr(without);
        assert!(
            zh.contains("系统颜色选择器") && zh.contains("十六进制"),
            "zh-CN fallback hint must be localized: {zh}"
        );
        assert!(!zh.contains("unavailable"), "English leak: {zh}");
        i18n::set_active_language(Language::ZhCn);
    }
}

/// Stage E / E10b: shared single-line [`text_edit`] caret / selection model in
/// the Terminal Styles editor fields (theme name + role/ANSI hex drafts).
#[cfg(test)]
mod text_edit_model_tests {
    use super::*;

    fn editor_view() -> ThemeManagerView {
        ThemeManagerView {
            visible: true,
            editor_open: true,
            editor_builtin: false,
            editor_id: "my-theme".to_owned(),
            editor_name: "My Theme".to_owned(),
            editor_foreground: "#aabbcc".to_owned(),
            editor_background: "#101010".to_owned(),
            editor_cursor: "#ffffff".to_owned(),
            editor_selection: "#334455".to_owned(),
            editor_ansi: (0u8..16).map(|index| format!("#{index:02x}0000")).collect(),
            ..ThemeManagerView::default()
        }
    }

    fn plain() -> ThemeManagerKeyMods {
        ThemeManagerKeyMods {
            control: false,
            alt: false,
            shift: false,
            platform: false,
        }
    }

    #[test]
    fn theme_editor_caret_edits_name_and_hex_drafts_at_the_caret() {
        let view = editor_view();
        let mut state = ThemeManagerState::default();
        state.sync(&view);
        state.editor_focus = ThemeEditorFocus::Name;
        let name = ThemeEditorField::Name;
        assert_eq!(
            state.editor_caret_for(&view, &name),
            Caret::at(8),
            "first entry seeds the caret at the end of the Host value"
        );
        // Ctrl+Left lands before "Theme"; insert "Dark " there.
        assert!(state.editor_move_caret(&view, &name, Motion::WordLeft, false));
        assert_eq!(state.editor_caret, Caret::at(3));
        assert!(state.editor_append(&view, name.clone(), "Dark "));
        assert_eq!(state.editor_value(&view, &name), "My Dark Theme");
        assert_eq!(state.editor_caret, Caret::at(8));
        // Shift+End extends from the anchor (the caret) over "Theme"; Ctrl+C
        // copies it, Ctrl+X cuts it (leaving the trailing space).
        assert!(state.editor_move_caret(&view, &name, Motion::End, true));
        assert_eq!(
            state.editor_copy_selection(&view, &name).as_deref(),
            Some("Theme")
        );
        let cut = state
            .editor_cut_selection(&view, name.clone())
            .expect("cut selection");
        assert_eq!(cut, "Theme");
        assert_eq!(state.editor_value(&view, &name), "My Dark ");
        assert_eq!(state.editor_caret, Caret::at(8));
        // Home then Delete removes the first char; Ctrl+A + Backspace clears.
        assert!(state.editor_move_caret(&view, &name, Motion::Home, false));
        assert!(state.editor_delete(&view, name.clone()));
        assert_eq!(state.editor_value(&view, &name), "y Dark ");
        assert_eq!(state.editor_caret, Caret::at(0));
        assert!(state.editor_select_all(&view, &name));
        assert_eq!(
            state.editor_copy_selection(&view, &name).as_deref(),
            Some("y Dark ")
        );
        assert!(state.editor_backspace(&view, name.clone()));
        assert_eq!(state.editor_value(&view, &name), "");
        // Control characters are still filtered at the caret.
        assert!(!state.editor_append(&view, name.clone(), "\r\n\t"));
        assert_eq!(state.editor_value(&view, &name), "");

        // Role hex field: switching focus re-seeds the caret at the end.
        state.editor_focus = ThemeEditorFocus::Role(ThemeEditorRole::Background);
        state.reset_editor_caret();
        let bg = ThemeEditorField::Role(ThemeEditorRole::Background);
        assert_eq!(state.editor_caret_for(&view, &bg), Caret::at(7));
        assert!(state.editor_move_caret(&view, &bg, Motion::Home, false));
        assert!(state.editor_move_caret(&view, &bg, Motion::Right, true));
        assert!(state.editor_move_caret(&view, &bg, Motion::Right, true));
        assert_eq!(state.editor_caret.selection("#101010"), Some("#1"));
        // Typing a multi-char replacement replaces the selection at the caret.
        assert!(state.editor_append(&view, bg.clone(), "ff"));
        assert_eq!(state.editor_value(&view, &bg), "ff01010");
        assert_eq!(state.editor_caret, Caret::at(2));
    }

    #[test]
    fn theme_editor_router_maps_caret_delete_and_clipboard_keys() {
        let view = editor_view();
        let state = ThemeManagerState::default();
        let intent = |state: &ThemeManagerState,
                      key: &str,
                      key_char: Option<&str>,
                      mods: ThemeManagerKeyMods| {
            theme_manager_key_intent(&view, state, key, key_char, false, mods)
        };
        let plain = plain();
        let shift = ThemeManagerKeyMods {
            shift: true,
            ..plain
        };
        let ctrl = ThemeManagerKeyMods {
            control: true,
            ..plain
        };
        for (key, motion) in [
            ("left", Motion::Left),
            ("right", Motion::Right),
            ("home", Motion::Home),
            ("end", Motion::End),
        ] {
            assert_eq!(
                intent(&state, key, None, plain),
                ThemeManagerKeyIntent::MoveCaret(motion, false),
                "{key}"
            );
            assert_eq!(
                intent(&state, key, None, shift),
                ThemeManagerKeyIntent::MoveCaret(motion, true),
                "Shift+{key}"
            );
        }
        assert_eq!(
            intent(&state, "delete", None, plain),
            ThemeManagerKeyIntent::DeleteForward
        );
        assert_eq!(
            intent(&state, "c", Some("c"), ctrl),
            ThemeManagerKeyIntent::CopySelection
        );
        assert_eq!(
            intent(&state, "x", Some("x"), ctrl),
            ThemeManagerKeyIntent::CutSelection
        );
        assert_eq!(
            intent(&state, "a", Some("a"), ctrl),
            ThemeManagerKeyIntent::SelectAll
        );
        assert_eq!(
            intent(&state, "left", None, ctrl),
            ThemeManagerKeyIntent::MoveCaret(Motion::WordLeft, false)
        );
        assert_eq!(
            intent(&state, "end", None, ctrl),
            ThemeManagerKeyIntent::MoveCaret(Motion::End, false)
        );
        // Built-in (read-only) editor: caret / delete / clipboard intents are
        // all inert so no draft can be created.
        let mut builtin = editor_view();
        builtin.editor_builtin = true;
        assert_eq!(
            theme_manager_key_intent(&builtin, &state, "left", None, false, plain),
            ThemeManagerKeyIntent::Ignore
        );
        assert_eq!(
            theme_manager_key_intent(&builtin, &state, "delete", None, false, plain),
            ThemeManagerKeyIntent::Ignore
        );
        assert_eq!(
            theme_manager_key_intent(&builtin, &state, "c", Some("c"), false, ctrl),
            ThemeManagerKeyIntent::Ignore
        );
    }

    #[test]
    fn closing_the_row_menu_keeps_a_non_interactive_fade_snapshot() {
        let menu = ThemeManagerRowMenu {
            row_id: "custom".to_owned(),
            anchor_x: 120.0,
            anchor_y: 64.0,
            viewport_width: 1000.0,
            viewport_height: 700.0,
        };
        let mut state = ThemeManagerState::default();
        state.open_row_menu(menu.clone());
        assert_eq!(state.row_menu, Some(menu.clone()));
        assert_eq!(state.row_menu_closing_serial(), None);

        state.close_row_menu();
        assert_eq!(state.row_menu, None);
        assert_eq!(state.row_menu_closing, Some(menu.clone()));
        let serial = state.row_menu_closing_serial().expect("close serial");
        // Closing twice does not restart the fade.
        state.close_row_menu();
        assert_eq!(state.row_menu_closing_serial(), Some(serial));

        // Replacing an open menu snapshots it with a fresh serial.
        state.open_row_menu(menu.clone());
        let other = ThemeManagerRowMenu {
            row_id: "other".to_owned(),
            anchor_x: 8.0,
            anchor_y: 9.0,
            viewport_width: 1000.0,
            viewport_height: 700.0,
        };
        state.open_row_menu(other.clone());
        assert_eq!(state.row_menu, Some(other.clone()));
        assert_eq!(state.row_menu_closing, Some(menu));
        assert!(state.row_menu_closing_serial().expect("new serial") > serial);

        // Dropping the ghost never touches the logically open menu.
        state.clear_row_menu_closing();
        assert_eq!(state.row_menu_closing, None);
        assert_eq!(state.row_menu, Some(other));
    }

    #[test]
    fn row_menu_is_window_anchored_deferred_and_clamped_into_the_viewport() {
        let source = include_str!("theme_manager_dialog.rs");
        let menu_start = source
            .find("fn theme_manager_row_menu(")
            .expect("row menu fn");
        let menu_end = source[menu_start..]
            .find("fn theme_manager_manager_card(")
            .expect("next fn after row menu")
            + menu_start;
        let menu = &source[menu_start..menu_end];
        // Window-space anchoring: deferred + anchored, no overlay-relative
        // absolute left/top (which the tool window's pt(8) root would shift).
        assert!(menu.contains("deferred(anchored().position("));
        assert!(menu.contains("context_menu_origin("));
        assert!(!menu.contains(".absolute()"));
        assert!(!menu.contains(".left(px(menu.anchor_x))"));
        assert!(source.contains("theme_manager_row_menu_scrim(&menu, cx)"));

        let anchor = (24.0, 48.0);
        let viewport = (1000.0, 700.0);
        assert_eq!(
            context_menu_origin(anchor, THEME_MANAGER_ROW_MENU_SIZE, viewport),
            anchor,
            "a pointer with room for the card keeps the exact click position"
        );
        assert_eq!(
            context_menu_origin((995.0, 695.0), THEME_MANAGER_ROW_MENU_SIZE, viewport),
            (1000.0 - 200.0 - 8.0, 700.0 - 113.0 - 8.0),
            "a click near the bottom-right edge is clamped inside the viewport"
        );
    }
}

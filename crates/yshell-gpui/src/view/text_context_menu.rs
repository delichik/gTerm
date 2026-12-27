//! Shared right-click context menu for editable single-line text fields
//! (Stage E / E12 UX: task-87).
//!
//! Every wired field uses the same local [`TextMenuState`]: right-click opens
//! the menu at the pointer with up to four rows — **Cut**, **Copy**, **Paste**,
//! **Select All** — whose enabled state comes from the owning field's
//! [`TextMenuCaps`] at open time:
//!
//! * `Cut` requires an editable, non-masked field with a non-empty selection;
//! * `Copy` requires a non-empty selection and is disabled for masked fields
//!   (passwords / API keys / passphrases), so a context menu can never put a
//!   secret on the clipboard; the raw secret is also never rendered in the
//!   menu or its aria labels;
//! * `Paste` requires an editable field and a non-empty clipboard text;
//! * `Select All` requires an editable field with some text.
//!
//! Keyboard: Up/Down move the highlight over the enabled rows (wrapping),
//! Enter activates it, Esc closes. A left/right click anywhere outside the
//! card (the transparent scrim) closes the menu. Right-clicking a field while
//! another text menu is open closes the old one first (the scrim consumes the
//! second right-click, like the shell popups).
//!
//! Activation re-uses each field's existing keyboard contract: the menu
//! synthesizes the exact same `Ctrl+X` / `Ctrl+C` / `Ctrl+V` / `Ctrl+A`
//! `KeyDownEvent` and routes it through `ShellView::on_key_down`, so the
//! field's own module applies the edit with its existing filters, echo guards,
//! masked rules and Host update calls (no duplicated edit logic here).
//!
//! The layer is painted topmost: in the main window above every overlay and in
//! a native tool window above that window's own tool overlay (see the
//! `render_tool` branch in `shell.rs`), so the menu works inside Settings,
//! Theme Manager, Quick Commands, Folder Editor, SFTP dialogs, ... without
//! leaking into / duplicating on the main window.

use gpui::{
    div, prelude::*, px, Context, Div, KeyDownEvent, MouseButton, Rgba, Role, SharedString,
    Stateful, Window,
};

use super::i18n;
use super::logging_dialog::LoggingField;
use super::motion;
use super::shell::ShellView;
use super::theme::Theme;

/// Which text field opened the menu. The target only selects the capability
/// snapshot and the field whose existing keyboard handlers will apply the
/// action; the synthetic Ctrl+<key> event is routed through the normal modal
/// priority, so the currently focused field of that owner receives it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextMenuTarget {
    SettingsMcpPort,
    SettingsMcpApiKey,
    FindQuery,
    LoggingDirectory,
    LoggingFileName,
    SessionsSearch,
    SessionsRename,
    /// The left-dock Saved Sessions tree's inline rename field.
    SavedRename,
    ThemeEditor,
    QuickCommandEditor,
    QuickCommandGroup,
    FolderEditor,
    SftpChmod,
    SftpPrompt,
    /// Any single-line Auth dialog field (the auth module reports its own
    /// focused-field capability snapshot via `AuthDialogsState::text_menu_caps`).
    AuthField,
    /// Any single-line Session Editor field (main fields, notes, icon path,
    /// theme tri-state text, Login Script / Tunnel sub-dialog text fields).
    SessionEditor,
    /// Any single-line Known Hosts manager field (sub-dialog / path fields).
    KnownHostsField,
    /// Any single-line Proxies manager editor field.
    ProxiesField,
    /// Any Private Keys manager field (single-line fields plus the multiline
    /// pasted-key area; masked fields keep Cut/Copy disabled).
    PrivateKeysField,
    /// The focused text field of the Quick Connect form (right-click Cut /
    /// Copy / Paste / Select All routed through the same quick-connect key
    /// handler).
    QuickConnectField,
    /// The serial advanced strip's local HEX-send single-line input.
    SerialHex,
}

/// One row of the text context menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextMenuAction {
    Cut,
    Copy,
    Paste,
    SelectAll,
}

impl TextMenuAction {
    /// Row order in the menu (also the keyboard navigation order).
    pub const ALL: [TextMenuAction; 4] = [
        TextMenuAction::Cut,
        TextMenuAction::Copy,
        TextMenuAction::Paste,
        TextMenuAction::SelectAll,
    ];

    /// Stable element/accessibility id suffix.
    #[must_use]
    pub fn element_id(self) -> &'static str {
        match self {
            TextMenuAction::Cut => "cut",
            TextMenuAction::Copy => "copy",
            TextMenuAction::Paste => "paste",
            TextMenuAction::SelectAll => "select-all",
        }
    }

    /// Localized visible label (zh-CN / en-US).
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            TextMenuAction::Cut => {
                if i18n::is_english() {
                    "Cut"
                } else {
                    "剪切"
                }
            }
            TextMenuAction::Copy => i18n::t("Copy"),
            TextMenuAction::Paste => i18n::t("Paste"),
            TextMenuAction::SelectAll => i18n::t("Select All"),
        }
    }

    /// Shortcut hint shown on the row and exposed as `aria_keyshortcuts`.
    #[must_use]
    pub fn shortcut(self) -> &'static str {
        match self {
            TextMenuAction::Cut => "Ctrl+X",
            TextMenuAction::Copy => "Ctrl+C",
            TextMenuAction::Paste => "Ctrl+V",
            TextMenuAction::SelectAll => "Ctrl+A",
        }
    }

    /// Logical key of the synthetic Ctrl+<key> event routed on activation.
    #[must_use]
    pub fn key(self) -> &'static str {
        match self {
            TextMenuAction::Cut => "x",
            TextMenuAction::Copy => "c",
            TextMenuAction::Paste => "v",
            TextMenuAction::SelectAll => "a",
        }
    }

    /// Whether this row is enabled for the snapshot `caps`.
    #[must_use]
    pub fn enabled(self, caps: &TextMenuCaps) -> bool {
        match self {
            TextMenuAction::Cut => caps.editable && caps.has_selection && !caps.masked,
            TextMenuAction::Copy => caps.has_selection && !caps.masked,
            TextMenuAction::Paste => caps.editable && caps.paste_available,
            TextMenuAction::SelectAll => caps.editable && caps.has_text,
        }
    }
}

/// Capability snapshot captured when the menu opens.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TextMenuCaps {
    /// The focused field has a non-empty selection.
    pub has_selection: bool,
    /// The focused field has at least one character.
    pub has_text: bool,
    /// The focused field currently accepts edits (not read-only / pending).
    pub editable: bool,
    /// The field is a masked secret (password / API key / passphrase): Cut and
    /// Copy are disabled so the menu never places plaintext on the clipboard.
    pub masked: bool,
    /// The system clipboard currently holds non-empty text (filled at open).
    pub paste_available: bool,
}

/// Local state of the open text-field context menu (one per GPUI window).
#[derive(Debug, Clone, PartialEq)]
pub struct TextMenuState {
    pub open: bool,
    pub target: TextMenuTarget,
    /// Window-space logical pointer anchor (the right-click position).
    pub anchor_x: f32,
    pub anchor_y: f32,
    /// Selected row index into [`TextMenuAction::ALL`].
    pub selected: usize,
    pub caps: TextMenuCaps,
    /// Monotonic fresh-open counter (keys the 140 ms pure-opacity popup
    /// fade-in with `motion::fade_popup_in`; a fresh open animates again,
    /// navigation does not).
    pub serial: u64,
    /// Snapshot of the menu that just closed (or was replaced by a fresh
    /// open), kept only for the `CLOSE_MS` opacity fade-out. `open` is already
    /// false/updated; the snapshot is never interactive.
    closing: Option<TextMenuClosing>,
    /// Monotonic counter for fresh fade-out animation keys.
    close_serial: u64,
}

/// Snapshot of a text menu that just closed, painted for the `CLOSE_MS`
/// fade-out. The logical menu is already closed (`TextMenuState::open` is
/// false); the snapshot is non-interactive and never receives input.
#[derive(Debug, Clone, PartialEq)]
struct TextMenuClosing {
    /// Pointer anchor the closed menu was painted at.
    anchor_x: f32,
    anchor_y: f32,
    /// Selected row and capability snapshot at close time.
    selected: usize,
    caps: TextMenuCaps,
    /// Fresh id for this close cycle's fade-out animation key.
    serial: u64,
}

impl Default for TextMenuState {
    fn default() -> Self {
        Self {
            open: false,
            target: TextMenuTarget::FindQuery,
            anchor_x: 0.0,
            anchor_y: 0.0,
            selected: 0,
            caps: TextMenuCaps::default(),
            serial: 0,
            closing: None,
            close_serial: 0,
        }
    }
}

impl TextMenuState {
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Open the menu at `(anchor_x, anchor_y)` for `target` with `caps`. The
    /// initial highlight is the first enabled row (or Cut when all are
    /// disabled, so the menu keeps a deterministic selection).
    pub fn open(
        &mut self,
        target: TextMenuTarget,
        anchor_x: f32,
        anchor_y: f32,
        caps: TextMenuCaps,
    ) {
        // Right-clicking another field while this menu is open replaces it:
        // snapshot the old menu as the fade-out ghost before overwriting.
        if self.open {
            self.begin_close_fade();
        }
        self.open = true;
        self.target = target;
        self.anchor_x = anchor_x;
        self.anchor_y = anchor_y;
        self.caps = caps;
        self.serial = self.serial.wrapping_add(1);
        self.selected = Self::enabled_indices(&caps).first().copied().unwrap_or(0);
    }

    /// Close the menu (Esc / click outside / action activated).
    pub fn close(&mut self) {
        if self.open {
            self.open = false;
            self.begin_close_fade();
        }
    }

    /// Snapshot the currently open menu for its fade-out ghost and advance
    /// the close serial (fresh GPUI animation key per close cycle).
    fn begin_close_fade(&mut self) {
        self.close_serial = self.close_serial.wrapping_add(1);
        self.closing = Some(TextMenuClosing {
            anchor_x: self.anchor_x,
            anchor_y: self.anchor_y,
            selected: self.selected,
            caps: self.caps,
            serial: self.close_serial,
        });
    }

    /// Whether a closed menu snapshot is still waiting to fade out.
    #[must_use]
    pub(crate) fn has_closing(&self) -> bool {
        self.closing.is_some()
    }

    /// Serial of the fade-out snapshot whose `CLOSE_MS` deadline should be
    /// armed, if any.
    #[must_use]
    pub(crate) fn closing_serial(&self) -> Option<u64> {
        self.closing.as_ref().map(|closing| closing.serial)
    }

    /// Drop the fade-out snapshot (deadline reached, or reduce_motion).
    pub(crate) fn clear_closing(&mut self) {
        self.closing = None;
    }

    /// Row indexes currently enabled, in visual order.
    #[must_use]
    pub fn enabled_indices(caps: &TextMenuCaps) -> Vec<usize> {
        TextMenuAction::ALL
            .iter()
            .enumerate()
            .filter_map(|(index, action)| action.enabled(caps).then_some(index))
            .collect()
    }

    /// Move the highlight by `delta` over enabled rows (wrapping). Returns
    /// `true` when the selection changed. With no enabled rows it stays put.
    pub fn move_selection(&mut self, delta: isize) -> bool {
        let enabled = Self::enabled_indices(&self.caps);
        if enabled.is_empty() {
            return false;
        }
        let position = enabled
            .iter()
            .position(|index| *index == self.selected)
            .unwrap_or(0);
        let len = isize::try_from(enabled.len()).unwrap_or(1);
        let next = (position as isize + delta).rem_euclid(len) as usize;
        let next_index = enabled[next];
        if next_index == self.selected {
            return false;
        }
        self.selected = next_index;
        true
    }

    /// The row Enter / a click would activate, if it is still enabled.
    #[must_use]
    pub fn activate_selected(&self) -> Option<TextMenuAction> {
        let action = *TextMenuAction::ALL.get(self.selected)?;
        action.enabled(&self.caps).then_some(action)
    }
}

/// Menu card width (logical pixels).
pub const TEXT_MENU_WIDTH: f32 = 208.0;
/// One row height.
pub const TEXT_MENU_ROW_HEIGHT: f32 = 28.0;
/// Card padding (4px each side).
const TEXT_MENU_PAD: f32 = 4.0;

/// Clamp the card origin so it never opens off-screen.
#[must_use]
pub fn text_menu_origin(
    anchor_x: f32,
    anchor_y: f32,
    viewport_w: f32,
    viewport_h: f32,
) -> (f32, f32) {
    let height = TEXT_MENU_PAD * 2.0 + TEXT_MENU_ROW_HEIGHT * TextMenuAction::ALL.len() as f32;
    let max_left = (viewport_w - TEXT_MENU_WIDTH - 8.0).max(8.0);
    let max_top = (viewport_h - height - 8.0).max(8.0);
    (anchor_x.clamp(8.0, max_left), anchor_y.clamp(8.0, max_top))
}

fn menu_title() -> &'static str {
    if i18n::is_english() {
        "Text editing menu"
    } else {
        "文本编辑菜单"
    }
}

impl ShellView {
    /// Snapshot the owning field's capability for one menu target. The
    /// clipboard part (`paste_available`) is filled in by
    /// [`Self::open_text_context_menu`] with `cx`.
    fn text_menu_target_caps(&self, target: TextMenuTarget) -> TextMenuCaps {
        match target {
            TextMenuTarget::SettingsMcpPort => self.settings_dialog.text_menu_caps_port(),
            TextMenuTarget::SettingsMcpApiKey => self.settings_dialog.text_menu_caps_api_key(),
            TextMenuTarget::FindQuery => self.find_dialog.text_menu_caps(),
            TextMenuTarget::LoggingDirectory => {
                let mut caps = self.logging_dialog.text_menu_caps(LoggingField::Directory);
                caps.editable = caps.editable && !self.state().logging.logging_active;
                caps
            }
            TextMenuTarget::LoggingFileName => {
                let mut caps = self.logging_dialog.text_menu_caps(LoggingField::FileName);
                caps.editable = caps.editable && !self.state().logging.logging_active;
                caps
            }
            TextMenuTarget::SessionsSearch => self.sessions_manager.text_menu_caps_search(),
            TextMenuTarget::SessionsRename => self.sessions_manager.text_menu_caps_rename(),
            TextMenuTarget::SavedRename => {
                let Some(rename) = self.saved_rename.as_ref() else {
                    return TextMenuCaps::default();
                };
                TextMenuCaps {
                    has_selection: rename.caret.has_selection(),
                    has_text: !rename.text.is_empty(),
                    editable: !rename.pending,
                    masked: false,
                    paste_available: false,
                }
            }
            TextMenuTarget::ThemeEditor => {
                let view = self.state().theme_manager.clone();
                self.theme_manager.text_menu_caps(&view)
            }
            TextMenuTarget::QuickCommandEditor => {
                self.state().quick_commands.text_menu_caps_editor()
            }
            TextMenuTarget::QuickCommandGroup => self.state().quick_commands.text_menu_caps_group(),
            TextMenuTarget::FolderEditor => {
                let view = self.state().folder_editor.clone();
                self.folder_editor.text_menu_caps(&view)
            }
            TextMenuTarget::SftpChmod => self.sftp_panel.text_menu_caps_chmod(),
            TextMenuTarget::SftpPrompt => self.sftp_panel.text_menu_caps_prompt(),
            TextMenuTarget::AuthField => self.auth_text_menu_caps(),
            TextMenuTarget::SessionEditor => {
                let view = self.state().editor.clone();
                self.session_editor.text_menu_caps(&view)
            }
            TextMenuTarget::KnownHostsField => self.known_hosts_text_menu_caps(),
            TextMenuTarget::ProxiesField => self.proxies_text_menu_caps(),
            TextMenuTarget::PrivateKeysField => self.private_keys_text_menu_caps(),
            TextMenuTarget::QuickConnectField => self.quick_connect_text_menu_caps(),
            TextMenuTarget::SerialHex => self.serial_hex_text_menu_caps(),
        }
    }

    /// Capability snapshot of the focused Quick Connect `text` field for the
    /// shared right-click text menu. Choice/button stops have no editable text
    /// (all capabilities false).
    pub(crate) fn quick_connect_text_menu_caps(&self) -> TextMenuCaps {
        let quick_connect = &self.state().quick_connect;
        let Some(field) = quick_connect.focused_text_field() else {
            return TextMenuCaps::default();
        };
        TextMenuCaps {
            has_selection: quick_connect.caret.has_selection(),
            has_text: !field.value.is_empty(),
            editable: true,
            masked: false,
            paste_available: false,
        }
    }

    /// Capability snapshot of the serial HEX-send draft for the shared
    /// right-click text menu (Cut/Copy/Paste/Select All use the same
    /// `text_edit::Caret` selection model as the keyboard path).
    pub(crate) fn serial_hex_text_menu_caps(&self) -> TextMenuCaps {
        TextMenuCaps {
            has_selection: self.serial_hex_caret.has_selection(),
            has_text: !self.serial_hex_draft.is_empty(),
            editable: true,
            masked: false,
            paste_available: false,
        }
    }

    /// Open the shared text-field context menu for `target` at the pointer
    /// position (window-space logical pixels). Closes any shell popup first so
    /// two menus can never be shown together.
    pub(crate) fn open_text_context_menu(
        &mut self,
        target: TextMenuTarget,
        anchor_x: f32,
        anchor_y: f32,
        cx: &mut Context<Self>,
    ) {
        let mut caps = self.text_menu_target_caps(target);
        caps.paste_available = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .is_some_and(|text| !text.is_empty());
        self.text_menu.open(target, anchor_x, anchor_y, caps);
        cx.notify();
    }

    /// Close the text menu (used by the scrim and by modal/menu dispatch).
    pub(crate) fn close_text_context_menu(&mut self, cx: &mut Context<Self>) {
        if self.text_menu.open {
            self.text_menu.close();
            cx.notify();
        }
    }

    /// Activate the highlighted row: close the menu and route the equivalent
    /// `Ctrl+<key>` keydown through the normal shell key router, so the owning
    /// field applies it with its existing edit model, filters, masked rules and
    /// Host update calls.
    pub(crate) fn activate_text_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(action) = self.text_menu.activate_selected() else {
            return;
        };
        self.text_menu.close();
        let ev = KeyDownEvent {
            keystroke: gpui::Keystroke {
                modifiers: gpui::Modifiers {
                    control: true,
                    ..Default::default()
                },
                key: action.key().to_owned(),
                key_char: None,
            },
            is_held: false,
            prefer_character_input: false,
        };
        self.on_key_down(&ev, window, cx);
        cx.notify();
    }

    /// Keyboard handling while the text menu is open. Always returns `true`
    /// (and the caller stops propagation): Esc closes, Up/Down move over the
    /// enabled rows, Enter activates, any other key closes the menu without
    /// reaching the field behind it.
    pub(crate) fn handle_text_menu_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.text_menu.open {
            return false;
        }
        match ev.keystroke.key.as_str() {
            "escape" | "esc" => self.text_menu.close(),
            "up" | "arrowup" | "arrow_up" => {
                self.text_menu.move_selection(-1);
            }
            "down" | "arrowdown" | "arrow_down" => {
                self.text_menu.move_selection(1);
            }
            "enter" | "return" => {
                self.activate_text_menu(window, cx);
            }
            _ => self.text_menu.close(),
        }
        cx.notify();
        true
    }

    /// Paint the text menu layer topmost: transparent click-outside scrim plus
    /// the menu card at the pointer-clamped position. When a menu just closed,
    /// its last snapshot is also painted underneath as a pure-opacity fade-out
    /// ghost (no scrim, no listeners, no a11y nodes) for `CLOSE_MS`.
    pub(crate) fn text_menu_layer(
        &mut self,
        theme: &Theme,
        viewport_w: f32,
        viewport_h: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let state = self.text_menu.clone();
        let reduce_motion = self.state().settings.reduce_motion;
        let mut layer = div().id("text-menu-layer").absolute().inset_0();

        // Ghost of the menu that just closed: non-interactive, pure opacity
        // fade-out with a fresh animation key per close (`serial`). The
        // owner's CLOSE_MS timer (`ShellView::sync_text_menu_fade`) drops the
        // snapshot at the deadline.
        if let Some(closing) = state.closing.as_ref() {
            if !reduce_motion {
                let (left, top) =
                    text_menu_origin(closing.anchor_x, closing.anchor_y, viewport_w, viewport_h);
                let ghost = Self::text_menu_card(
                    theme,
                    left,
                    top,
                    &closing.caps,
                    closing.selected,
                    false,
                    cx,
                );
                layer = layer.child(motion::fade_popup_out(
                    ghost,
                    motion::enter_id(format!("text-menu-close-{}", closing.serial)),
                    reduce_motion,
                ));
            }
        }

        if !state.open {
            return layer;
        }
        let (left, top) = text_menu_origin(state.anchor_x, state.anchor_y, viewport_w, viewport_h);
        let scrim = div()
            .id("text-menu-scrim")
            .absolute()
            .left(px(0.0))
            .right(px(0.0))
            .top(px(0.0))
            .bottom(px(0.0))
            .bg(rgba(0x00000000))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, _window, cx| {
                    cx.stop_propagation();
                    this.clear_serial_hex_focus();
                    this.close_text_context_menu(cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _ev, _window, cx| {
                    cx.stop_propagation();
                    this.clear_serial_hex_focus();
                    this.close_text_context_menu(cx);
                }),
            );
        let card = Self::text_menu_card(theme, left, top, &state.caps, state.selected, true, cx);
        let card = motion::fade_popup_in(
            card,
            motion::enter_id(format!("text-menu-open-{}", state.serial)),
            reduce_motion,
        );
        layer.child(scrim).child(card)
    }

    /// Build the text-menu card for one `(caps, selected)` snapshot.
    ///
    /// `interactive == true` is the live menu: stable element/a11y ids plus
    /// hover and click listeners. `interactive == false` is the fade-out ghost
    /// of a logically closed menu: identical visuals, but no accessibility
    /// node, no occluder and no listeners, so it can never intercept input.
    fn text_menu_card(
        theme: &Theme,
        left: f32,
        top: f32,
        caps: &TextMenuCaps,
        selected_index: usize,
        interactive: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let card_id = if interactive {
            SharedString::from("text-context-menu")
        } else {
            SharedString::from("text-context-menu-closing")
        };
        let mut card = div()
            .id(card_id)
            .when(interactive, |el| {
                el.accessibility_id("text-context-menu")
                    .role(Role::Menu)
                    .aria_label(menu_title())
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
            .w(px(TEXT_MENU_WIDTH))
            .flex()
            .flex_col()
            .p(px(TEXT_MENU_PAD))
            .rounded_md()
            .border_1()
            .border_color(theme.menu_border)
            .bg(theme.menu_bg)
            .shadow_lg()
            .text_xs();
        for (index, action) in TextMenuAction::ALL.iter().enumerate() {
            let action = *action;
            let enabled = action.enabled(caps);
            let selected = enabled && index == selected_index;
            let row_id = if interactive {
                SharedString::from(format!("text-menu-{}", action.element_id()))
            } else {
                SharedString::from(format!("text-menu-closing-{}", action.element_id()))
            };
            let mut row = div()
                .id(row_id)
                .when(interactive, |el| {
                    el.accessibility_id(SharedString::from(format!(
                        "text-menu-{}",
                        action.element_id()
                    )))
                    .role(Role::MenuItem)
                    .aria_label(action.label())
                    .aria_disabled(!enabled)
                    .aria_keyshortcuts(action.shortcut())
                })
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .h(px(TEXT_MENU_ROW_HEIGHT))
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
            if interactive {
                row = row.on_mouse_move(cx.listener(move |this, _ev, _window, cx| {
                    if this.text_menu.open
                        && this.text_menu.selected != index
                        && action.enabled(&this.text_menu.caps)
                    {
                        this.text_menu.selected = index;
                        cx.notify();
                    }
                }));
            }
            if interactive && enabled {
                row = row
                    .cursor_pointer()
                    .hover(|style| style.bg(theme.menu_hover_bg))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _ev, window, cx| {
                            cx.stop_propagation();
                            if action.enabled(&this.text_menu.caps) {
                                this.text_menu.selected = index;
                                this.activate_text_menu(window, cx);
                            }
                        }),
                    );
            }
            row = row
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(SharedString::from(action.label())),
                )
                .child(
                    div()
                        .flex_none()
                        .text_color(if enabled {
                            theme.text_muted
                        } else {
                            theme.text_disabled
                        })
                        .child(action.shortcut()),
                );
            card = card.child(row);
        }
        card
    }
}

/// Tailwind-free RGBA helper mirroring the shell popup scrim color.
fn rgba(hex: u32) -> Rgba {
    Rgba {
        r: ((hex >> 24) & 0xFF) as f32 / 255.0,
        g: ((hex >> 16) & 0xFF) as f32 / 255.0,
        b: ((hex >> 8) & 0xFF) as f32 / 255.0,
        a: (hex & 0xFF) as f32 / 255.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps(
        has_selection: bool,
        has_text: bool,
        editable: bool,
        masked: bool,
        paste: bool,
    ) -> TextMenuCaps {
        TextMenuCaps {
            has_selection,
            has_text,
            editable,
            masked,
            paste_available: paste,
        }
    }

    #[test]
    fn enabled_states_follow_selection_text_editable_and_masked_rules() {
        // Empty field, no clipboard: everything is disabled.
        let empty = caps(false, false, true, false, false);
        for action in TextMenuAction::ALL {
            assert!(!action.enabled(&empty), "{action:?} on empty field");
        }
        // Text, caret only, clipboard has text: Paste + Select All, no Cut/Copy.
        let typing = caps(false, true, true, false, true);
        assert!(!TextMenuAction::Cut.enabled(&typing));
        assert!(!TextMenuAction::Copy.enabled(&typing));
        assert!(TextMenuAction::Paste.enabled(&typing));
        assert!(TextMenuAction::SelectAll.enabled(&typing));
        // Selection: all four are available.
        let selected = caps(true, true, true, false, true);
        for action in TextMenuAction::ALL {
            assert!(action.enabled(&selected), "{action:?} with selection");
        }
        // Masked secret: Cut and Copy are disabled even with a selection — the
        // menu never copies secret plaintext to the clipboard.
        let masked = caps(true, true, true, true, true);
        assert!(!TextMenuAction::Cut.enabled(&masked));
        assert!(!TextMenuAction::Copy.enabled(&masked));
        assert!(TextMenuAction::Paste.enabled(&masked));
        assert!(TextMenuAction::SelectAll.enabled(&masked));
        // Read-only field: Cut/Paste/Select All disabled; Copy of a selection
        // still allowed (no mutation of the field).
        let read_only = caps(true, true, false, false, true);
        assert!(!TextMenuAction::Cut.enabled(&read_only));
        assert!(TextMenuAction::Copy.enabled(&read_only));
        assert!(!TextMenuAction::Paste.enabled(&read_only));
        assert!(!TextMenuAction::SelectAll.enabled(&read_only));
        // No clipboard text: Paste disabled even when editable.
        let no_paste = caps(true, true, true, false, false);
        assert!(!TextMenuAction::Paste.enabled(&no_paste));
    }

    #[test]
    fn open_selects_first_enabled_row_and_navigation_skips_disabled_rows() {
        let mut state = TextMenuState::default();
        assert!(!state.is_open());
        // Caret-only with clipboard: Cut (0) and Copy (1) disabled → starts on
        // Paste (2); Down wraps to Select All (3) then back to Paste (2).
        state.open(
            TextMenuTarget::FindQuery,
            120.0,
            80.0,
            caps(false, true, true, false, true),
        );
        assert!(state.is_open());
        assert_eq!(state.selected, 2);
        assert_eq!(state.activate_selected(), Some(TextMenuAction::Paste));
        assert!(state.move_selection(1));
        assert_eq!(state.selected, 3);
        assert_eq!(state.activate_selected(), Some(TextMenuAction::SelectAll));
        assert!(state.move_selection(1));
        assert_eq!(state.selected, 2);
        assert!(state.move_selection(-1));
        assert_eq!(state.selected, 3);
        assert!(state.move_selection(-1));
        assert_eq!(state.selected, 2);
        // With all four enabled, Up from Cut wraps to Select All.
        state.open(
            TextMenuTarget::LoggingDirectory,
            0.0,
            0.0,
            caps(true, true, true, false, true),
        );
        assert_eq!(state.selected, 0);
        assert!(state.move_selection(-1));
        assert_eq!(state.selected, 3);
        // Nothing enabled: no navigation, no activation.
        state.open(
            TextMenuTarget::QuickCommandEditor,
            0.0,
            0.0,
            caps(false, false, true, false, false),
        );
        assert_eq!(state.selected, 0);
        assert!(!state.move_selection(1));
        assert_eq!(state.activate_selected(), None);
        state.close();
        assert!(!state.is_open());
    }

    #[test]
    fn masked_secret_menu_never_offers_cut_or_copy_and_keeps_labels_secret_free() {
        let masked = caps(true, true, true, true, true);
        let enabled: Vec<&'static str> = TextMenuAction::ALL
            .iter()
            .filter(|action| action.enabled(&masked))
            .map(|action| action.element_id())
            .collect();
        assert_eq!(enabled, vec!["paste", "select-all"]);
        let mut state = TextMenuState::default();
        state.open(TextMenuTarget::SettingsMcpApiKey, 10.0, 20.0, masked);
        assert_eq!(state.selected, 2);
        assert_eq!(state.activate_selected(), Some(TextMenuAction::Paste));
        // Menu labels are fixed localized strings, never the field value.
        for action in TextMenuAction::ALL {
            let label = action.label();
            assert!(
                label == "Cut"
                    || label == "剪切"
                    || label == "Copy"
                    || label == "复制"
                    || label == "Paste"
                    || label == "粘贴"
                    || label == "Select All"
                    || label == "全选"
            );
            assert!(!label.contains("hunter") && !label.contains("secret"));
        }
        assert_eq!(TextMenuAction::Cut.key(), "x");
        assert_eq!(TextMenuAction::Copy.key(), "c");
        assert_eq!(TextMenuAction::Paste.key(), "v");
        assert_eq!(TextMenuAction::SelectAll.key(), "a");
    }

    #[test]
    fn origin_clamps_inside_the_viewport_and_keeps_pointer_anchor_when_it_fits() {
        assert_eq!(
            text_menu_origin(300.0, 200.0, 1280.0, 800.0),
            (300.0, 200.0)
        );
        // Near the right/bottom edge the card is pulled fully on-screen.
        let (left, top) = text_menu_origin(1279.0, 799.0, 1280.0, 800.0);
        assert!(left + TEXT_MENU_WIDTH <= 1280.0 - 8.0 + 0.001);
        assert!(top + TEXT_MENU_PAD * 2.0 + TEXT_MENU_ROW_HEIGHT * 4.0 <= 800.0 - 8.0 + 0.001);
        // Negative anchors clamp to the 8px margin.
        assert_eq!(text_menu_origin(-40.0, -5.0, 1280.0, 800.0), (8.0, 8.0));
        // Tiny viewport still yields non-negative positions.
        let (left, top) = text_menu_origin(10.0, 10.0, 100.0, 100.0);
        assert!(left >= 8.0 && top >= 8.0);
    }

    #[test]
    fn close_keeps_only_a_non_interactive_fade_snapshot_and_fresh_open_restarts() {
        let mut state = TextMenuState::default();
        let all = caps(true, true, true, false, true);
        state.open(TextMenuTarget::FindQuery, 120.0, 80.0, all);
        assert!(state.is_open());
        assert!(!state.has_closing());
        let open_serial = state.serial;

        // Logical close is immediate; only the visual fade snapshot remains.
        state.close();
        assert!(!state.is_open());
        assert!(state.has_closing());
        let closing_serial = state.closing_serial().expect("close snapshot serial");
        let closing = state.closing.clone().expect("close snapshot");
        assert_eq!(closing.anchor_x, 120.0);
        assert_eq!(closing.anchor_y, 80.0);
        assert_eq!(closing.selected, state.selected);
        assert_eq!(closing.caps, all);
        assert_eq!(closing.serial, closing_serial);

        // Closing an already closed menu neither re-snapshots nor restarts
        // the fade deadline.
        state.close();
        assert_eq!(state.closing_serial(), Some(closing_serial));

        // A fresh open while the ghost fades keeps that ghost (different
        // serial) and starts a new enter cycle.
        state.open(TextMenuTarget::LoggingDirectory, 10.0, 20.0, all);
        assert!(state.is_open());
        assert!(state.serial > open_serial);
        assert_eq!(state.closing_serial(), Some(closing_serial));

        // Replacing an already open menu snapshots it with a fresh serial.
        state.open(TextMenuTarget::ThemeEditor, 30.0, 40.0, all);
        assert!(state.is_open());
        let replaced_serial = state.closing_serial().expect("replaced snapshot");
        assert!(replaced_serial > closing_serial);
        assert_eq!(
            state
                .closing
                .as_ref()
                .map(|closing| (closing.anchor_x, closing.anchor_y)),
            Some((10.0, 20.0))
        );

        // Dropping the ghost never touches the logically open menu.
        state.clear_closing();
        assert!(!state.has_closing());
        assert!(state.is_open());
    }
}

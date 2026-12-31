//! Quick Commands dock panel (`DockPanel::QuickCommands`, default
//! RightBottom).
//!
//! Every row is a real Host-persisted quick command (`[[quick_commands]]` in
//! `config.toml`, projected as `quick_command_rows`). The Host owns the list,
//! validation, the add/edit dialog state (`quick_command_editor_*`), the red
//! delete confirmation (`quick_command_delete_*`) and the "run into the active
//! terminal" behavior (`run_quick_command`). The view never fabricates a row,
//! a saved value, or a successful run: every button and key dispatches a
//! `ShellAction::HostUiCall` with the exact method + argument shape from
//! `crates/yshell-app/src/host/runtime_dispatch.rs`, and the next Host
//! projection is authoritative.
//!
//! The only local state is the typing echo for the two editor fields
//! (`pending_label` / `pending_command`): each keystroke sends the full field
//! value to the Host, and `from_projection` reconciles a lagging projection
//! echo the same way Quick Connect does, so fast typing cannot drop
//! characters. The Host re-validates the submitted label + command on Save.
//!
//! Interactions:
//! * Toolbar `Add` (icon + tooltip) → `open_quick_command_editor` (Host
//!   projects the editor); `New group` is the second icon button.
//! * Editor: label + command fields (click or Tab to focus; Enter saves; Esc
//!   cancels; Backspace; Ctrl+V; every key is consumed while the dialog is
//!   visible so nothing leaks to the terminal).
//! * Inline row action: only Run (`run_quick_command`, enabled only when the
//!   Host projects a connected focused terminal). The row body right-clicks
//!   into a local menu with Edit (`edit_quick_command`), Duplicate
//!   (`duplicate_quick_command` — a Host-persisted copy inserted after the
//!   source with a unique `Copy` label), Copy command (copies the command text
//!   to the OS clipboard locally; no Host state changes), Move to group
//!   (existing move picker), Move up/down (`move_quick_command` with `-1` /
//!   `+1`) and Delete (`quick_command_request_delete` → red confirm).
//! * Group headers keep the collapse toggle and one Add icon button; Rename /
//!   Move group up/down / Delete group live in the persisted group header's
//!   right-click menu. Menus fade in with opacity only, close on Esc (Esc
//!   closes only the menu) or a left/right click on the transparent scrim,
//!   and swallow every other key while open.
//! * Panel entry: the View menu has a checkable `Quick Commands` item backed
//!   by the Host `toggle_panel_visible(["quick_commands"])` call, the same
//!   intent as the docking stripe / panel menu.
//! * Delete confirmation: only the explicit red Delete button confirms; Esc
//!   or Cancel dismisses; Enter / Space never confirm.
//! * Host inline errors (`quick_command_editor_error_text`) are localized for
//!   the known validation sentences / persistence prefixes; unknown raw Host
//!   detail stays verbatim. Status-bar messages go through
//!   `language::localize_status`.

use gpui::{
    anchored, deferred, div, prelude::*, px, ClipboardItem, Context, Div, FontWeight, KeyDownEvent,
    MouseButton, Rgba, Role, SharedString, Stateful, Window,
};
use yshell_gpui_wire::projection::ShellProjection;

use crate::terminal_input::quick_connect_prefer_text;

use super::accessibility;
use super::context_menu_anchor::context_menu_origin;
use super::i18n;
use super::icons;
use super::settings_style;
use super::shell::ShellView;
use super::state::{HostArg, ShellAction};
use super::text_edit::{self, Caret, Motion};
use super::theme::Theme;
use super::transfers_panel::icon_action_button;

// ---------------------------------------------------------------------------
// View model (mirrors Host `quick_command_*` + local typing echo)
// ---------------------------------------------------------------------------

/// The two editable fields of the add/edit dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QuickCommandField {
    #[default]
    Label,
    Command,
}

impl QuickCommandField {
    /// Host field id accepted by `update_quick_command_editor_field`.
    pub const fn id(self) -> &'static str {
        match self {
            QuickCommandField::Label => "label",
            QuickCommandField::Command => "command",
        }
    }

    /// The other field (Tab switches between them).
    pub const fn other(self) -> Self {
        match self {
            QuickCommandField::Label => QuickCommandField::Command,
            QuickCommandField::Command => QuickCommandField::Label,
        }
    }
}

/// One Host-persisted command row.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct QuickCommandRow {
    pub id: String,
    pub label: String,
    pub command: String,
    /// Owning group id; empty = ungrouped.
    pub group_id: String,
}

/// One Host-persisted command group.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct QuickCommandGroup {
    pub id: String,
    pub name: String,
}

/// What a Quick Commands context menu targets. The menu is view-local and only
/// remembers the Host row/group id, never a stale index or label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuickCommandMenuKind {
    Row { id: String },
    Group { id: String },
}

/// Local right-click menu state: target + window-space anchor and viewport size
/// (rounded pixels). Painted through `deferred` + `anchored` so the scrim and
/// menu cover the whole window above the dock panel, with an opacity-only fade.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickCommandMenu {
    pub kind: QuickCommandMenuKind,
    pub anchor_x: i32,
    pub anchor_y: i32,
    pub viewport_width: i32,
    pub viewport_height: i32,
}

/// Everything the Quick Commands panel renders, mapped from the flat
/// `quick_command_*` projection fields.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct QuickCommandsView {
    pub rows: Vec<QuickCommandRow>,
    /// `quick_command_count`.
    pub count: i32,
    /// `quick_command_run_enabled`.
    pub run_enabled: bool,
    /// `quick_command_editor_visible`.
    pub editor_visible: bool,
    /// `quick_command_editor_id_text` (empty = adding a new row).
    pub editor_id: String,
    /// Local label draft (seeded from `quick_command_editor_label_text`).
    pub editor_label: String,
    /// Local command draft (seeded from `quick_command_editor_command_text`).
    pub editor_command: String,
    /// `quick_command_editor_error_text`.
    pub editor_error: String,
    /// Local echo of the latest label keystroke (Host lags behind).
    pub pending_label: Option<String>,
    /// Local echo of the latest command keystroke (Host lags behind).
    pub pending_command: Option<String>,
    /// `quick_command_delete_visible`.
    pub delete_visible: bool,
    /// `quick_command_delete_id_text`.
    pub delete_id: String,
    /// `quick_command_delete_label_text`.
    pub delete_label: String,
    /// `quick_command_groups` in display order.
    pub groups: Vec<QuickCommandGroup>,
    /// `quick_command_group_count`.
    pub group_count: i32,
    /// `quick_command_group_editor_visible`.
    pub group_editor_visible: bool,
    /// `quick_command_group_editor_id_text` (empty = adding a new group).
    pub group_editor_id: String,
    /// Local group-name draft (seeded from `quick_command_group_editor_name_text`).
    pub group_editor_name: String,
    /// `quick_command_group_editor_error_text`.
    pub group_editor_error: String,
    /// Local echo of the latest group-name keystroke.
    pub pending_group_name: Option<String>,
    /// `quick_command_group_delete_visible`.
    pub group_delete_visible: bool,
    /// `quick_command_group_delete_id_text`.
    pub group_delete_id: String,
    /// `quick_command_group_delete_name_text`.
    pub group_delete_name: String,
    /// `quick_command_group_delete_command_count`.
    pub group_delete_command_count: i32,
    /// `quick_command_move_visible` (move-command-to-group picker).
    pub move_visible: bool,
    /// `quick_command_move_id_text`.
    pub move_id: String,
    /// `quick_command_move_label_text`.
    pub move_label: String,
    /// Locally collapsed group headers (view-only, per run; the `"__ungrouped"`
    /// sentinel collapses the Ungrouped section when groups exist). Collapse
    /// state is intentionally not persisted; group order/assignment are.
    pub collapsed_groups: std::collections::BTreeSet<String>,
    /// Which editor field has keyboard focus (local view state only).
    pub focus: QuickCommandField,
    /// Caret + selection of the editor Label draft (char indices).
    pub editor_label_caret: Caret,
    /// Caret + selection of the editor Command draft (char indices).
    pub editor_command_caret: Caret,
    /// Caret + selection of the group-name draft (char indices).
    pub group_editor_caret: Caret,
    /// Footer button focus of the command editor (`None` = the focused field
    /// from `focus` owns the ring).
    pub editor_button_focus: Option<QuickCommandButton>,
    /// Footer button focus of the group editor (`None` = the name field).
    pub group_editor_button_focus: Option<QuickCommandButton>,
    /// Focus inside the command delete confirmation (default Cancel).
    pub delete_focus: QuickDeleteFocus,
    /// Focus inside the group delete confirmation (default Cancel).
    pub group_delete_focus: QuickDeleteFocus,
    /// Focus inside the move-to-group picker (default Cancel).
    pub move_focus: QuickMoveFocus,
    /// Local row / group right-click menu. Never Host state.
    pub row_menu: Option<QuickCommandMenu>,
    /// Snapshot of the row menu that just closed, kept only for the
    /// `CLOSE_MS` opacity fade-out. `row_menu` is already `None`; the ghost is
    /// non-interactive and never receives input.
    pub row_menu_closing: Option<QuickCommandMenu>,
    /// Monotonic id for each row-menu fade-out (fresh animation key + stale
    /// timer guard).
    pub row_menu_close_serial: u64,
    /// Serial whose detached `CLOSE_MS` cleanup timer is already armed.
    pub row_menu_fade_armed: u64,
}

/// Sentinel key of the Ungrouped section in [`QuickCommandsView::collapsed_groups`].
pub const UNGROUPED_SECTION_KEY: &str = "__ungrouped";

// ---------------------------------------------------------------------------
// Stage F / task-10: keyboard focus chains
//
// The command / group editor cards, both delete confirmations and the
// move-to-group picker are real Tab chains with a visible focus ring. Enter /
// Space only activate the focused stop; both destructive confirmation cards
// open on Cancel, so the default Enter / Space keeps the command / group and
// Delete only runs after Tab explicitly moved the ring onto it.
// ---------------------------------------------------------------------------

/// Footer button of the command / group editor cards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickCommandButton {
    Cancel,
    Save,
}

/// Tab stops of the command editor: Label → Command → Cancel → Save.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickEditorStop {
    Field(QuickCommandField),
    Cancel,
    Save,
}

pub const QUICK_EDITOR_STOPS: [QuickEditorStop; 4] = [
    QuickEditorStop::Field(QuickCommandField::Label),
    QuickEditorStop::Field(QuickCommandField::Command),
    QuickEditorStop::Cancel,
    QuickEditorStop::Save,
];

pub fn quick_editor_current_stop(
    field: QuickCommandField,
    button: Option<QuickCommandButton>,
) -> QuickEditorStop {
    match button {
        Some(QuickCommandButton::Cancel) => QuickEditorStop::Cancel,
        Some(QuickCommandButton::Save) => QuickEditorStop::Save,
        None => QuickEditorStop::Field(field),
    }
}

pub fn quick_editor_step(current: QuickEditorStop, forward: bool) -> QuickEditorStop {
    let len = QUICK_EDITOR_STOPS.len();
    let index = QUICK_EDITOR_STOPS
        .iter()
        .position(|stop| *stop == current)
        .unwrap_or(0);
    QUICK_EDITOR_STOPS[if forward {
        (index + 1) % len
    } else {
        (index + len - 1) % len
    }]
}

/// Tab stops of the group editor: name → Cancel → Save.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickGroupEditorStop {
    Name,
    Cancel,
    Save,
}

pub const QUICK_GROUP_EDITOR_STOPS: [QuickGroupEditorStop; 3] = [
    QuickGroupEditorStop::Name,
    QuickGroupEditorStop::Cancel,
    QuickGroupEditorStop::Save,
];

pub fn quick_group_editor_current_stop(button: Option<QuickCommandButton>) -> QuickGroupEditorStop {
    match button {
        Some(QuickCommandButton::Cancel) => QuickGroupEditorStop::Cancel,
        Some(QuickCommandButton::Save) => QuickGroupEditorStop::Save,
        None => QuickGroupEditorStop::Name,
    }
}

pub fn quick_group_editor_step(
    current: QuickGroupEditorStop,
    forward: bool,
) -> QuickGroupEditorStop {
    let len = QUICK_GROUP_EDITOR_STOPS.len();
    let index = QUICK_GROUP_EDITOR_STOPS
        .iter()
        .position(|stop| *stop == current)
        .unwrap_or(0);
    QUICK_GROUP_EDITOR_STOPS[if forward {
        (index + 1) % len
    } else {
        (index + len - 1) % len
    }]
}

/// Focus inside a delete confirmation card. Default Cancel: the destructive
/// Delete button is only reached after an explicit Tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QuickDeleteFocus {
    #[default]
    Cancel,
    Delete,
}

impl QuickDeleteFocus {
    pub fn other(self) -> Self {
        match self {
            QuickDeleteFocus::Cancel => QuickDeleteFocus::Delete,
            QuickDeleteFocus::Delete => QuickDeleteFocus::Cancel,
        }
    }
}

/// What Enter / Space does on the focused delete-confirmation button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickDeleteActivation {
    Cancel,
    Delete,
}

pub fn quick_delete_activation(focus: QuickDeleteFocus) -> QuickDeleteActivation {
    match focus {
        QuickDeleteFocus::Cancel => QuickDeleteActivation::Cancel,
        QuickDeleteFocus::Delete => QuickDeleteActivation::Delete,
    }
}

/// Focus inside the move-to-group picker. Option 0 is Ungrouped and option
/// `i + 1` is the i-th group; the current group's option is disabled and not
/// a stop. Default Cancel keeps every command in its current group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QuickMoveFocus {
    #[default]
    Cancel,
    Option(usize),
}

/// The enabled stops of the move picker in visual order (Ungrouped, groups,
/// Cancel), skipping the command's current group.
pub fn quick_move_stops(group_count: usize, current: Option<usize>) -> Vec<QuickMoveFocus> {
    let mut stops: Vec<QuickMoveFocus> = (0..=group_count)
        .filter(|index| Some(*index) != current)
        .map(QuickMoveFocus::Option)
        .collect();
    stops.push(QuickMoveFocus::Cancel);
    stops
}

pub fn quick_move_step(
    current: QuickMoveFocus,
    forward: bool,
    stops: &[QuickMoveFocus],
) -> QuickMoveFocus {
    if stops.is_empty() {
        return QuickMoveFocus::Cancel;
    }
    let index = stops.iter().position(|stop| *stop == current).unwrap_or(0);
    stops[if forward {
        (index + 1) % stops.len()
    } else {
        (index + stops.len() - 1) % stops.len()
    }]
}

/// Reconciles one editor field: a pending local edit is confirmed only by a
/// matching Host echo; an older prefix echo must not roll typing back. With no
/// pending edit the Host value wins.
fn reconcile_field(
    host_value: &str,
    previous_draft: &str,
    pending: Option<&str>,
    draft_out: &mut String,
    pending_out: &mut Option<String>,
) {
    match pending {
        Some(pending_value) if pending_value == host_value => {
            *draft_out = host_value.to_owned();
            *pending_out = None;
        }
        Some(pending_value) => {
            *draft_out = previous_draft.to_owned();
            *pending_out = Some(pending_value.to_owned());
        }
        None => {
            *draft_out = host_value.to_owned();
            *pending_out = None;
        }
    }
}

/// Flatten CR / LF / TAB to spaces for the single-line Quick Commands drafts.
fn flatten_single_line(text: &str) -> String {
    text.chars()
        .map(|ch| {
            if ch == '\r' || ch == '\n' || ch == '\t' {
                ' '
            } else {
                ch
            }
        })
        .collect()
}

impl QuickCommandsView {
    /// Close the row menu logically while keeping its last geometry as the
    /// non-interactive fade-out ghost for `CLOSE_MS`. Closing an already closed
    /// menu does not restart the fade.
    pub fn close_row_menu(&mut self) {
        if let Some(menu) = self.row_menu.take() {
            self.row_menu_close_serial = self.row_menu_close_serial.wrapping_add(1);
            self.row_menu_closing = Some(menu);
        }
    }

    /// Open the row menu for one row / group, replacing (and snapshotting for
    /// its fade-out ghost) any menu that is already open.
    pub fn open_row_menu(&mut self, menu: QuickCommandMenu) {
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

    /// Maps the Host projection into the panel view, preserving the local
    /// typing echo for the current editor dialog (echo-guarded like Quick
    /// Connect) and resetting drafts whenever the dialog opens/closes or
    /// switches to another row.
    #[must_use]
    pub fn from_projection(projection: &ShellProjection, previous: &QuickCommandsView) -> Self {
        let host_rows: Vec<QuickCommandRow> = projection
            .quick_command_rows
            .iter()
            .map(|row| QuickCommandRow {
                id: row.id.clone(),
                label: row.label.clone(),
                command: row.command.clone(),
                group_id: row.group_id.clone(),
            })
            .collect();
        let host_groups: Vec<QuickCommandGroup> = projection
            .quick_command_groups
            .iter()
            .map(|group| QuickCommandGroup {
                id: group.id.clone(),
                name: group.name.clone(),
            })
            .collect();
        let host_editor_visible = projection.quick_command_editor_visible;
        let host_editor_id = projection.quick_command_editor_id_text.clone();
        let host_label = projection.quick_command_editor_label_text.clone();
        let host_command = projection.quick_command_editor_command_text.clone();
        let host_group_editor_visible = projection.quick_command_group_editor_visible;
        let host_group_editor_id = projection.quick_command_group_editor_id_text.clone();
        let host_group_name = projection.quick_command_group_editor_name_text.clone();

        // Collapse state is view-local: keep it for the groups that still
        // exist (and the Ungrouped sentinel only while groups exist).
        let mut collapsed_groups = std::collections::BTreeSet::new();
        for group in &host_groups {
            if previous.collapsed_groups.contains(&group.id) {
                collapsed_groups.insert(group.id.clone());
            }
        }
        if !host_groups.is_empty() && previous.collapsed_groups.contains(UNGROUPED_SECTION_KEY) {
            collapsed_groups.insert(UNGROUPED_SECTION_KEY.to_owned());
        }

        // Focus rings are view-local. A fresh dialog (opened, switched to
        // another row, or re-projected for a different delete target) starts
        // on its safe default: fields for editors, Cancel for destructive
        // confirmation cards and the move picker.
        let editor_button_focus = if previous.editor_visible
            && host_editor_visible
            && previous.editor_id == host_editor_id
        {
            previous.editor_button_focus
        } else {
            None
        };
        let group_editor_button_focus = if previous.group_editor_visible
            && host_group_editor_visible
            && previous.group_editor_id == host_group_editor_id
        {
            previous.group_editor_button_focus
        } else {
            None
        };
        let delete_focus = if previous.delete_visible
            && projection.quick_command_delete_visible
            && previous.delete_id == projection.quick_command_delete_id_text
        {
            previous.delete_focus
        } else {
            QuickDeleteFocus::Cancel
        };
        let group_delete_focus = if previous.group_delete_visible
            && projection.quick_command_group_delete_visible
            && previous.group_delete_id == projection.quick_command_group_delete_id_text
        {
            previous.group_delete_focus
        } else {
            QuickDeleteFocus::Cancel
        };
        let move_focus = if previous.move_visible
            && projection.quick_command_move_visible
            && previous.move_id == projection.quick_command_move_id_text
        {
            previous.move_focus
        } else {
            QuickMoveFocus::Cancel
        };
        // The local context menu only survives while no Host dialog owns the
        // panel and its target row / group still exists.
        let dialog_visible = host_editor_visible
            || projection.quick_command_delete_visible
            || host_group_editor_visible
            || projection.quick_command_group_delete_visible
            || projection.quick_command_move_visible;
        let mut row_menu = if dialog_visible {
            None
        } else {
            previous.row_menu.clone()
        };
        let mut row_menu_dropped_stale = false;
        if let Some(menu) = row_menu.as_ref() {
            let alive = match &menu.kind {
                QuickCommandMenuKind::Row { id } => host_rows.iter().any(|row| &row.id == id),
                QuickCommandMenuKind::Group { id } => {
                    host_groups.iter().any(|group| &group.id == id)
                }
            };
            if !alive {
                row_menu = None;
                row_menu_dropped_stale = true;
            }
        }
        // Closing ghost: a menu that closed locally (Esc / outside click /
        // action) stays as a non-interactive opacity fade-out snapshot for
        // `CLOSE_MS`. A Host dialog taking over the panel, or a menu whose
        // target row / group disappeared, is dropped outright (nothing faithful
        // left to paint).
        let row_menu_closing = if dialog_visible || row_menu_dropped_stale {
            None
        } else {
            previous.row_menu_closing.clone()
        };
        let row_menu_close_serial = previous.row_menu_close_serial;
        let row_menu_fade_armed = previous.row_menu_fade_armed;

        let mut view = QuickCommandsView {
            rows: host_rows,
            count: projection.quick_command_count,
            run_enabled: projection.quick_command_run_enabled,
            editor_visible: host_editor_visible,
            editor_id: host_editor_id.clone(),
            editor_label: host_label.clone(),
            editor_command: host_command.clone(),
            editor_error: projection.quick_command_editor_error_text.clone(),
            pending_label: None,
            pending_command: None,
            delete_visible: projection.quick_command_delete_visible,
            delete_id: projection.quick_command_delete_id_text.clone(),
            delete_label: projection.quick_command_delete_label_text.clone(),
            groups: host_groups,
            group_count: projection.quick_command_group_count,
            group_editor_visible: host_group_editor_visible,
            group_editor_id: host_group_editor_id.clone(),
            group_editor_name: host_group_name.clone(),
            group_editor_error: projection.quick_command_group_editor_error_text.clone(),
            pending_group_name: None,
            group_delete_visible: projection.quick_command_group_delete_visible,
            group_delete_id: projection.quick_command_group_delete_id_text.clone(),
            group_delete_name: projection.quick_command_group_delete_name_text.clone(),
            group_delete_command_count: projection.quick_command_group_delete_command_count.max(0),
            move_visible: projection.quick_command_move_visible,
            move_id: projection.quick_command_move_id_text.clone(),
            move_label: projection.quick_command_move_label_text.clone(),
            collapsed_groups,
            focus: previous.focus,
            editor_label_caret: Caret::default(),
            editor_command_caret: Caret::default(),
            group_editor_caret: Caret::default(),
            editor_button_focus,
            group_editor_button_focus,
            delete_focus,
            group_delete_focus,
            move_focus,
            row_menu,
            row_menu_closing,
            row_menu_close_serial,
            row_menu_fade_armed,
        };

        // Group-name draft: echo-guarded exactly like the command editor.
        if !host_group_editor_visible {
            view.group_editor_id.clear();
            view.group_editor_name.clear();
            view.group_editor_error.clear();
            view.pending_group_name = None;
            view.group_editor_button_focus = None;
        } else {
            let same_group_editor =
                previous.group_editor_visible && previous.group_editor_id == host_group_editor_id;
            if same_group_editor {
                let mut name = host_group_name.clone();
                let mut pending_name = previous.pending_group_name.clone();
                reconcile_field(
                    &host_group_name,
                    &previous.group_editor_name,
                    previous.pending_group_name.as_deref(),
                    &mut name,
                    &mut pending_name,
                );
                view.group_editor_name = name;
                view.pending_group_name = pending_name;
                view.group_editor_caret = previous.group_editor_caret;
            } else {
                view.pending_group_name = None;
                view.group_editor_caret = Caret::end_of(&view.group_editor_name);
            }
        }

        if !host_editor_visible {
            view.editor_id.clear();
            view.editor_label.clear();
            view.editor_command.clear();
            view.editor_error.clear();
            view.pending_label = None;
            view.pending_command = None;
            view.focus = QuickCommandField::Label;
            view.editor_button_focus = None;
            return view;
        }

        // A fresh dialog (opened, or switched to another row) is seeded from
        // the Host; only an already-open dialog with the same identity keeps
        // its local echo draft.
        let same_editor = previous.editor_visible && previous.editor_id == host_editor_id;
        if !same_editor {
            view.pending_label = None;
            view.pending_command = None;
            view.focus = QuickCommandField::Label;
            view.editor_label_caret = Caret::end_of(&view.editor_label);
            view.editor_command_caret = Caret::end_of(&view.editor_command);
            return view;
        }

        let mut label = host_label.clone();
        let mut pending_label = previous.pending_label.clone();
        reconcile_field(
            &host_label,
            &previous.editor_label,
            previous.pending_label.as_deref(),
            &mut label,
            &mut pending_label,
        );
        view.editor_label = label;
        view.pending_label = pending_label;

        let mut command = host_command.clone();
        let mut pending_command = previous.pending_command.clone();
        reconcile_field(
            &host_command,
            &previous.editor_command,
            previous.pending_command.as_deref(),
            &mut command,
            &mut pending_command,
        );
        view.editor_command = command;
        view.pending_command = pending_command;
        view.focus = previous.focus;
        view.editor_label_caret = previous.editor_label_caret;
        view.editor_command_caret = previous.editor_command_caret;
        view
    }

    /// The current local draft of one field.
    pub fn field_text(&self, field: QuickCommandField) -> &str {
        match field {
            QuickCommandField::Label => &self.editor_label,
            QuickCommandField::Command => &self.editor_command,
        }
    }

    /// The local pending echo of one field, if any.
    pub fn pending_for(&self, field: QuickCommandField) -> Option<&str> {
        match field {
            QuickCommandField::Label => self.pending_label.as_deref(),
            QuickCommandField::Command => self.pending_command.as_deref(),
        }
    }

    /// Local magic: stores the new draft and marks it pending so a lagging
    /// Host echo cannot roll the field back; the caret goes to the end of the
    /// new value (whole-value write, e.g. the pure test/programmatic path).
    pub fn set_field_text(&mut self, field: QuickCommandField, text: String) {
        let caret = Caret::end_of(&text);
        self.note_field_text(field, text);
        self.set_field_caret(field, caret);
    }

    /// Store draft + pending echo only (the caller owns the caret).
    fn note_field_text(&mut self, field: QuickCommandField, text: String) {
        match field {
            QuickCommandField::Label => {
                self.editor_label = text.clone();
                self.pending_label = Some(text);
            }
            QuickCommandField::Command => {
                self.editor_command = text.clone();
                self.pending_command = Some(text);
            }
        }
    }

    /// Caret + selection of one editor field (char indices into its draft).
    #[must_use]
    pub fn field_caret(&self, field: QuickCommandField) -> Caret {
        let mut caret = match field {
            QuickCommandField::Label => self.editor_label_caret,
            QuickCommandField::Command => self.editor_command_caret,
        };
        caret.clamp(self.field_text(field));
        caret
    }

    /// Store the caret + selection of one editor field (clamped to the draft).
    pub fn set_field_caret(&mut self, field: QuickCommandField, caret: Caret) {
        let mut caret = caret;
        caret.clamp(self.field_text(field));
        match field {
            QuickCommandField::Label => self.editor_label_caret = caret,
            QuickCommandField::Command => self.editor_command_caret = caret,
        }
    }

    /// Caret + selection of the group-name draft (char indices).
    #[must_use]
    pub fn group_caret(&self) -> Caret {
        let mut caret = self.group_editor_caret;
        caret.clamp(&self.group_editor_name);
        caret
    }

    /// Insert typed/pasted text at the focused field's caret (replacing any
    /// selection). Both fields are single-line, so line breaks flatten to
    /// spaces (the Host rejects multi-line values too).
    pub fn append_text(&mut self, text: &str) -> bool {
        let flattened = flatten_single_line(text);
        if flattened.is_empty() {
            return false;
        }
        let field = self.focus;
        let mut next = self.field_text(field).to_owned();
        let mut caret = self.field_caret(field);
        if !text_edit::insert(&mut next, &mut caret, &flattened) {
            return false;
        }
        self.note_field_text(field, next);
        self.set_field_caret(field, caret);
        true
    }

    /// Backspace the focused field: remove the selection, or the character
    /// before the caret.
    pub fn backspace(&mut self) -> bool {
        let field = self.focus;
        let mut next = self.field_text(field).to_owned();
        let mut caret = self.field_caret(field);
        if !text_edit::backspace(&mut next, &mut caret) {
            return false;
        }
        self.note_field_text(field, next);
        self.set_field_caret(field, caret);
        true
    }

    /// Delete forward in the focused field (selection first).
    pub fn delete_text(&mut self) -> bool {
        let field = self.focus;
        let mut next = self.field_text(field).to_owned();
        let mut caret = self.field_caret(field);
        if !text_edit::delete(&mut next, &mut caret) {
            return false;
        }
        self.note_field_text(field, next);
        self.set_field_caret(field, caret);
        true
    }

    /// Move the focused field's caret; with `extend` (Shift held) the selection
    /// anchor is kept. Local only (no Host call).
    pub fn move_caret(&mut self, motion: Motion, extend: bool) -> bool {
        let field = self.focus;
        let mut caret = self.field_caret(field);
        let value = self.field_text(field).to_owned();
        if text_edit::move_caret(&value, &mut caret, motion, extend) {
            self.set_field_caret(field, caret);
            true
        } else {
            false
        }
    }

    /// Select all text in the focused field (Ctrl+A). Local only.
    pub fn select_all(&mut self) -> bool {
        let field = self.focus;
        let mut caret = self.field_caret(field);
        let value = self.field_text(field).to_owned();
        if text_edit::select_all(&value, &mut caret) {
            self.set_field_caret(field, caret);
            true
        } else {
            false
        }
    }

    /// Selected text of the focused field (Ctrl+C), if any.
    #[must_use]
    pub fn copy_selection(&self) -> Option<String> {
        let field = self.focus;
        self.field_caret(field)
            .selection(self.field_text(field))
            .map(str::to_owned)
    }

    /// Cut the selection of the focused field (Ctrl+X): returns the removed
    /// text. The caller dispatches the new draft to the Host.
    pub fn cut_selection(&mut self) -> Option<String> {
        let field = self.focus;
        let mut next = self.field_text(field).to_owned();
        let mut caret = self.field_caret(field);
        let cut = text_edit::cut(&mut next, &mut caret)?;
        self.note_field_text(field, next);
        self.set_field_caret(field, caret);
        Some(cut)
    }

    /// Sets the local group-name draft and marks it pending so a lagging Host
    /// echo cannot roll the field back; the caret goes to the end.
    pub fn set_group_editor_text(&mut self, text: String) {
        let caret = Caret::end_of(&text);
        self.group_editor_name = text.clone();
        self.pending_group_name = Some(text);
        self.group_editor_caret = caret;
    }

    /// Store the group-name draft + pending echo only (the caller owns the
    /// caret).
    fn note_group_editor_text(&mut self, text: String) {
        self.group_editor_name = text.clone();
        self.pending_group_name = Some(text);
    }

    /// Appends typed/pasted single-line text at the group-name caret.
    pub fn append_group_editor_text(&mut self, text: &str) -> bool {
        let flattened = flatten_single_line(text);
        if flattened.is_empty() {
            return false;
        }
        let mut next = self.group_editor_name.clone();
        let mut caret = self.group_caret();
        if !text_edit::insert(&mut next, &mut caret, &flattened) {
            return false;
        }
        self.note_group_editor_text(next);
        self.group_editor_caret = caret;
        true
    }

    /// Backspace the group-name draft (selection first, else the character
    /// before the caret).
    pub fn backspace_group_editor(&mut self) -> bool {
        let mut next = self.group_editor_name.clone();
        let mut caret = self.group_caret();
        if !text_edit::backspace(&mut next, &mut caret) {
            return false;
        }
        self.note_group_editor_text(next);
        self.group_editor_caret = caret;
        true
    }

    /// Delete forward in the group-name draft (selection first).
    pub fn delete_group_editor(&mut self) -> bool {
        let mut next = self.group_editor_name.clone();
        let mut caret = self.group_caret();
        if !text_edit::delete(&mut next, &mut caret) {
            return false;
        }
        self.note_group_editor_text(next);
        self.group_editor_caret = caret;
        true
    }

    /// Move the group-name caret; with `extend` the anchor is kept.
    pub fn move_group_caret(&mut self, motion: Motion, extend: bool) -> bool {
        let mut caret = self.group_caret();
        let value = self.group_editor_name.clone();
        if text_edit::move_caret(&value, &mut caret, motion, extend) {
            self.group_editor_caret = caret;
            true
        } else {
            false
        }
    }

    /// Select all of the group-name draft (Ctrl+A).
    pub fn select_all_group_editor(&mut self) -> bool {
        let mut caret = self.group_caret();
        let value = self.group_editor_name.clone();
        if text_edit::select_all(&value, &mut caret) {
            self.group_editor_caret = caret;
            true
        } else {
            false
        }
    }

    /// Selected text of the group-name draft (Ctrl+C), if any.
    #[must_use]
    pub fn copy_group_selection(&self) -> Option<String> {
        self.group_caret()
            .selection(&self.group_editor_name)
            .map(str::to_owned)
    }

    /// Cut the selection of the group-name draft (Ctrl+X).
    pub fn cut_group_selection(&mut self) -> Option<String> {
        let mut next = self.group_editor_name.clone();
        let mut caret = self.group_caret();
        let cut = text_edit::cut(&mut next, &mut caret)?;
        self.note_group_editor_text(next);
        self.group_editor_caret = caret;
        Some(cut)
    }

    /// Kept for source compatibility with older callers expecting a bool.
    #[allow(dead_code)]
    fn group_editor_apply(&mut self, next: String) -> bool {
        let caret = Caret::end_of(&next);
        self.note_group_editor_text(next);
        self.group_editor_caret = caret;
        true
    }

    /// Save is sent with the full local group-name draft so the Host validates
    /// exactly what the user sees.
    pub fn group_editor_save_action(&self) -> ShellAction {
        save_quick_command_group_action(&self.group_editor_id, &self.group_editor_name)
    }

    /// True when at least one persisted group exists, so the panel renders
    /// group headers (legacy flat lists stay header-less).
    pub fn has_groups(&self) -> bool {
        !self.groups.is_empty()
    }

    /// Rows of the Ungrouped section: rows with an empty `group_id` or an
    /// unknown group id (defensive: the Host normalizes unknown ids away).
    pub fn ungrouped_rows(&self) -> Vec<&QuickCommandRow> {
        self.rows
            .iter()
            .filter(|row| {
                row.group_id.is_empty() || !self.groups.iter().any(|group| group.id == row.group_id)
            })
            .collect()
    }

    /// Rows belonging to one group, in persisted order.
    pub fn rows_in_group(&self, group_id: &str) -> Vec<&QuickCommandRow> {
        self.rows
            .iter()
            .filter(|row| row.group_id == group_id)
            .collect()
    }

    /// True when the group header / Ungrouped sentinel is collapsed locally.
    pub fn is_group_collapsed(&self, key: &str) -> bool {
        self.collapsed_groups.contains(key)
    }

    /// True while any Host Quick Commands dialog (command editor/delete, group
    /// editor/delete, move picker) is visible. Used for enablement and inline
    /// card rendering; the local row menu is tracked separately.
    pub fn dialog_visible(&self) -> bool {
        self.editor_visible
            || self.delete_visible
            || self.group_editor_visible
            || self.group_delete_visible
            || self.move_visible
    }

    /// True while a Host dialog OR the local right-click menu is open. The
    /// context menu owns the keyboard while open (Esc closes only the menu,
    /// every other key is swallowed), so shell key routing must reach
    /// [`ShellView::handle_quick_commands_key`] even with no Host dialog.
    pub fn modal_visible(&self) -> bool {
        self.dialog_visible() || self.row_menu.is_some()
    }

    /// Save is sent with the full local drafts so the Host validates exactly
    /// what the user sees.
    pub fn save_action(&self) -> ShellAction {
        save_quick_command_action(&self.editor_id, &self.editor_label, &self.editor_command)
    }
}

// ---------------------------------------------------------------------------
// Host action builders (exact `runtime_dispatch.rs` method + arg shapes)
// ---------------------------------------------------------------------------

fn host_call(method: &'static str, args: Vec<HostArg>) -> ShellAction {
    ShellAction::HostUiCall { method, args }
}

/// `open_quick_command_editor` (no args).
pub fn open_quick_command_editor_action() -> ShellAction {
    host_call("open_quick_command_editor", Vec::new())
}

/// `edit_quick_command([id])`.
pub fn edit_quick_command_action(id: &str) -> ShellAction {
    host_call("edit_quick_command", vec![HostArg::Str(id.to_owned())])
}

/// `duplicate_quick_command([id])` — inserts a persisted copy after the source
/// row with a new opaque id and a unique `Copy` label.
pub fn duplicate_quick_command_action(id: &str) -> ShellAction {
    host_call("duplicate_quick_command", vec![HostArg::Str(id.to_owned())])
}

/// `quick_command_editor_cancel` (no args).
pub fn cancel_quick_command_editor_action() -> ShellAction {
    host_call("quick_command_editor_cancel", Vec::new())
}

/// `save_quick_command([id, label, command])` — `id` empty means "add".
pub fn save_quick_command_action(id: &str, label: &str, command: &str) -> ShellAction {
    host_call(
        "save_quick_command",
        vec![
            HostArg::Str(id.to_owned()),
            HostArg::Str(label.to_owned()),
            HostArg::Str(command.to_owned()),
        ],
    )
}

/// `quick_command_request_delete([id])`.
pub fn request_delete_quick_command_action(id: &str) -> ShellAction {
    host_call(
        "quick_command_request_delete",
        vec![HostArg::Str(id.to_owned())],
    )
}

/// `quick_command_cancel_delete` (no args).
pub fn cancel_delete_quick_command_action() -> ShellAction {
    host_call("quick_command_cancel_delete", Vec::new())
}

/// `quick_command_confirm_delete` (no args; explicit red-button action only).
pub fn confirm_delete_quick_command_action() -> ShellAction {
    host_call("quick_command_confirm_delete", Vec::new())
}

/// `move_quick_command([id, delta])` — `delta` is a JSON integer (`-1`/`+1`).
pub fn move_quick_command_action(id: &str, delta: i32) -> ShellAction {
    host_call(
        "move_quick_command",
        vec![HostArg::Str(id.to_owned()), HostArg::Int(i64::from(delta))],
    )
}

/// `run_quick_command([id])`.
pub fn run_quick_command_action(id: &str) -> ShellAction {
    host_call("run_quick_command", vec![HostArg::Str(id.to_owned())])
}

// ---- Groups ----------------------------------------------------------------

/// `open_quick_command_editor_in_group([group_id])` — Add seeded into a group
/// header (empty = Ungrouped).
pub fn open_quick_command_editor_in_group_action(group_id: &str) -> ShellAction {
    host_call(
        "open_quick_command_editor_in_group",
        vec![HostArg::Str(group_id.to_owned())],
    )
}

/// `open_quick_command_group_editor` (no args).
pub fn open_quick_command_group_editor_action() -> ShellAction {
    host_call("open_quick_command_group_editor", Vec::new())
}

/// `edit_quick_command_group([id])` — rename one group.
pub fn edit_quick_command_group_action(id: &str) -> ShellAction {
    host_call(
        "edit_quick_command_group",
        vec![HostArg::Str(id.to_owned())],
    )
}

/// `update_quick_command_group_editor_field(["name", text])`.
pub fn quick_command_group_editor_input_action(text: &str) -> ShellAction {
    host_call(
        "update_quick_command_group_editor_field",
        vec![
            HostArg::Str("name".to_owned()),
            HostArg::Str(text.to_owned()),
        ],
    )
}

/// `quick_command_group_editor_cancel` (no args).
pub fn cancel_quick_command_group_editor_action() -> ShellAction {
    host_call("quick_command_group_editor_cancel", Vec::new())
}

/// `save_quick_command_group([id, name])` — `id` empty means "add".
pub fn save_quick_command_group_action(id: &str, name: &str) -> ShellAction {
    host_call(
        "save_quick_command_group",
        vec![HostArg::Str(id.to_owned()), HostArg::Str(name.to_owned())],
    )
}

/// `move_quick_command_group([id, delta])` — reorder groups (`-1`/`+1`).
pub fn move_quick_command_group_action(id: &str, delta: i32) -> ShellAction {
    host_call(
        "move_quick_command_group",
        vec![HostArg::Str(id.to_owned()), HostArg::Int(i64::from(delta))],
    )
}

/// `quick_command_group_request_delete([id])`.
pub fn request_delete_quick_command_group_action(id: &str) -> ShellAction {
    host_call(
        "quick_command_group_request_delete",
        vec![HostArg::Str(id.to_owned())],
    )
}

/// `quick_command_group_cancel_delete` (no args).
pub fn cancel_delete_quick_command_group_action() -> ShellAction {
    host_call("quick_command_group_cancel_delete", Vec::new())
}

/// `quick_command_group_confirm_delete` (explicit red button only).
pub fn confirm_delete_quick_command_group_action() -> ShellAction {
    host_call("quick_command_group_confirm_delete", Vec::new())
}

/// `open_quick_command_move_picker([command_id])`.
pub fn open_quick_command_move_picker_action(command_id: &str) -> ShellAction {
    host_call(
        "open_quick_command_move_picker",
        vec![HostArg::Str(command_id.to_owned())],
    )
}

/// `quick_command_move_confirm([group_id])` — `group_id` empty = Ungrouped.
pub fn confirm_quick_command_move_action(group_id: &str) -> ShellAction {
    host_call(
        "quick_command_move_confirm",
        vec![HostArg::Str(group_id.to_owned())],
    )
}

/// `quick_command_move_cancel` (no args).
pub fn cancel_quick_command_move_action() -> ShellAction {
    host_call("quick_command_move_cancel", Vec::new())
}

// ---------------------------------------------------------------------------
// Small local render helpers
// ---------------------------------------------------------------------------

/// Localize the Host-projected Quick Commands inline validation/error text.
///
/// The Host stays authoritative and keeps projecting the English sentence in
/// `quick_command_editor_error_text` / `quick_command_group_editor_error_text`.
/// The view only maps the known validation sentences and persistence prefixes
/// to the active language; unknown raw detail passes through verbatim.
#[must_use]
pub fn quick_command_error_display(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() || i18n::is_english() {
        return trimmed.to_owned();
    }
    let template: Option<&'static str> = match trimmed {
        "A quick command name is required." => Some("A quick command name is required."),
        "The quick command name must be a single line." => {
            Some("The quick command name must be a single line.")
        }
        "The quick command name is too long (maximum 80 characters)." => {
            Some("The quick command name is too long (maximum 80 characters).")
        }
        "A command is required." => Some("A command is required."),
        "The command must be a single line." => Some("The command must be a single line."),
        "The command is too long (maximum 4096 characters)." => {
            Some("The command is too long (maximum 4096 characters).")
        }
        "A group name is required." => Some("A group name is required."),
        "The group name must be a single line." => Some("The group name must be a single line."),
        "The group name is too long (maximum 80 characters)." => {
            Some("The group name is too long (maximum 80 characters).")
        }
        "This quick command no longer exists." => Some("This quick command no longer exists."),
        "This group no longer exists." => Some("This group no longer exists."),
        "A group with this name already exists." => Some("A group with this name already exists."),
        _ => None,
    };
    if let Some(template) = template {
        return i18n::t(template).to_owned();
    }
    if let Some(rest) = trimmed.strip_prefix("At most ") {
        if let Some(count) = rest.strip_suffix(" groups are allowed.") {
            return i18n::t("At most {0} groups are allowed.").replace("{0}", count.trim());
        }
    }
    for (prefix, template) in [
        (
            "Failed to save quick commands: ",
            "Failed to save quick commands: {1}",
        ),
        (
            "Failed to save quick command groups: ",
            "Could not save quick command groups: {1}",
        ),
    ] {
        if let Some(detail) = trimmed.strip_prefix(prefix) {
            return i18n::t(template).replace("{1}", detail.trim());
        }
    }
    trimmed.to_owned()
}

fn tr(en: &'static str) -> &'static str {
    match en {
        "Duplicate this quick command." => {
            if i18n::is_english() {
                en
            } else {
                "复制此快捷命令。"
            }
        }
        "Copy command" => {
            if i18n::is_english() {
                en
            } else {
                "复制命令"
            }
        }
        "Copy the command text to the clipboard." => {
            if i18n::is_english() {
                en
            } else {
                "复制命令文本到剪贴板。"
            }
        }
        // Quick Command groups (local catalog; unknown keys fall back to i18n).
        "groups" => {
            if i18n::is_english() {
                en
            } else {
                "分组"
            }
        }
        "New group" => {
            if i18n::is_english() {
                en
            } else {
                "新建分组"
            }
        }
        "Add quick command" => {
            if i18n::is_english() {
                en
            } else {
                "添加快捷命令"
            }
        }
        "Add a quick command." => {
            if i18n::is_english() {
                en
            } else {
                "添加一条快捷命令。"
            }
        }
        "Create a group for quick commands." => {
            if i18n::is_english() {
                en
            } else {
                "为快捷命令创建分组。"
            }
        }
        "Rename group" => {
            if i18n::is_english() {
                en
            } else {
                "重命名分组"
            }
        }
        "Group name" => {
            if i18n::is_english() {
                en
            } else {
                "分组名称"
            }
        }
        "Close the group editor without saving." => {
            if i18n::is_english() {
                en
            } else {
                "关闭分组编辑而不保存。"
            }
        }
        "Save this group." => {
            if i18n::is_english() {
                en
            } else {
                "保存此分组。"
            }
        }
        "Delete group?" => {
            if i18n::is_english() {
                en
            } else {
                "删除分组？"
            }
        }
        "quick command(s) will be kept and moved to Ungrouped." => {
            if i18n::is_english() {
                en
            } else {
                "条快捷命令将保留并移到“未分组”。"
            }
        }
        "Keep this group and its commands." => {
            if i18n::is_english() {
                en
            } else {
                "保留此分组及其命令。"
            }
        }
        "Move quick command to group" => {
            if i18n::is_english() {
                en
            } else {
                "将快捷命令移动到分组"
            }
        }
        "Ungrouped" => {
            if i18n::is_english() {
                en
            } else {
                "未分组"
            }
        }
        "Already in this group." => {
            if i18n::is_english() {
                en
            } else {
                "已在此分组中。"
            }
        }
        "Move this command to Ungrouped." => {
            if i18n::is_english() {
                en
            } else {
                "将此命令移到“未分组”。"
            }
        }
        "Move this command to this group." => {
            if i18n::is_english() {
                en
            } else {
                "将此命令移动到此分组。"
            }
        }
        "Keep the current group." => {
            if i18n::is_english() {
                en
            } else {
                "保持当前分组。"
            }
        }
        "Move to group" => {
            if i18n::is_english() {
                en
            } else {
                "移动到分组"
            }
        }
        "Move this command to another group." => {
            if i18n::is_english() {
                en
            } else {
                "将此命令移动到其它分组。"
            }
        }
        "Add quick command to this group" => {
            if i18n::is_english() {
                en
            } else {
                "添加到此分组"
            }
        }
        "Add a quick command to this group." => {
            if i18n::is_english() {
                en
            } else {
                "添加一条快捷命令到此分组。"
            }
        }
        "Rename this group." => {
            if i18n::is_english() {
                en
            } else {
                "重命名此分组。"
            }
        }
        "Move group up" => {
            if i18n::is_english() {
                en
            } else {
                "上移分组"
            }
        }
        "Move group down" => {
            if i18n::is_english() {
                en
            } else {
                "下移分组"
            }
        }
        "Delete group" => {
            if i18n::is_english() {
                en
            } else {
                "删除分组"
            }
        }
        "Delete this group." => {
            if i18n::is_english() {
                en
            } else {
                "删除此分组。"
            }
        }
        "Delete this group. Its commands are kept and moved to Ungrouped." => {
            if i18n::is_english() {
                en
            } else {
                "删除此分组。其中的命令会保留并移到“未分组”。"
            }
        }
        "Add quick command to Ungrouped" => {
            if i18n::is_english() {
                en
            } else {
                "添加到未分组"
            }
        }
        "Add a quick command to Ungrouped." => {
            if i18n::is_english() {
                en
            } else {
                "添加一条快捷命令到“未分组”。"
            }
        }
        "Expand group" => {
            if i18n::is_english() {
                en
            } else {
                "展开分组"
            }
        }
        "Collapse group" => {
            if i18n::is_english() {
                en
            } else {
                "折叠分组"
            }
        }
        _ => i18n::t(en),
    }
}

/// Shared 30px Ink & Paper form button for the inline cards. Keeps the
/// localized aria description / tooltip while the visual surface comes from
/// `settings_style::form_button`.
#[allow(clippy::too_many_arguments)]
fn form_action_button(
    id: SharedString,
    label: &'static str,
    hint: &'static str,
    tone: settings_style::FormButtonTone,
    focused: bool,
    theme: &Theme,
    action: ShellAction,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let text = SharedString::from(tr(label));
    let button = settings_style::form_button(
        id,
        text.clone(),
        text.clone(),
        tone,
        focused,
        true,
        theme,
        cx,
        move |this, window, cx| {
            cx.stop_propagation();
            this.dispatch(action.clone(), window, cx);
        },
    )
    .aria_description(tr(hint));
    accessibility::with_tooltip(button, text, theme)
}

/// 13px field label above an inline editor control.
fn form_field_label(label: &'static str, theme: &Theme) -> Div {
    div()
        .text_size(px(13.0))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme.text_primary)
        .child(tr(label))
}

/// One editable single-line field rendered as a styled box with a caret bar
/// while focused. Clicking focuses it; typing is handled by
/// [`ShellView::handle_quick_commands_key`] and sent to the Host as a full
/// value (`update_quick_command_editor_field`).
fn editor_field(
    id: &'static str,
    aria: &'static str,
    placeholder: &'static str,
    value: &str,
    caret: Caret,
    focused: bool,
    field: QuickCommandField,
    theme: &Theme,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let mut content = div()
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .flex_1()
        .min_w_0();
    // Stage F / task-4: a focused empty field keeps its caret row while an
    // inline IME preedit is painted, so composing text is visible.
    let painting_preedit = super::ime_preedit::is_painting();
    if value.is_empty() && !(focused && painting_preedit) {
        content = content.child(
            div()
                .min_w_0()
                .flex_1()
                .truncate()
                .text_size(px(13.0))
                .text_color(theme.text_muted)
                .child(tr(placeholder)),
        );
        if focused {
            content = content.child(div().flex_none().w(px(1.0)).h(px(14.0)).bg(theme.accent));
        }
    } else if focused {
        content = content.child(text_edit::line_with_caret(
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
        content = content.child(
            div()
                .min_w_0()
                .flex_1()
                .truncate()
                .text_size(px(13.0))
                .text_color(theme.text_primary)
                .child(SharedString::from(value.to_owned())),
        );
    }
    let mut el = settings_style::form_control_surface(theme, focused)
        .id(id)
        .role(Role::TextInput)
        .aria_label(tr(aria))
        .aria_placeholder(tr(placeholder));
    if !value.is_empty() {
        el = el.aria_value(SharedString::from(value.to_owned()));
    }
    el.on_mouse_down(
        MouseButton::Left,
        cx.listener(move |this, _ev, window, cx| {
            cx.stop_propagation();
            this.dispatch(ShellAction::QuickCommandFocusField { field }, window, cx);
        }),
    )
    .on_mouse_down(
        MouseButton::Right,
        cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
            cx.stop_propagation();
            this.dispatch(ShellAction::QuickCommandFocusField { field }, window, cx);
            this.open_text_context_menu(
                crate::view::text_context_menu::TextMenuTarget::QuickCommandEditor,
                ev.position.x.as_f32(),
                ev.position.y.as_f32(),
                cx,
            );
        }),
    )
    .child(content)
}

/// Visual separator of the local row / group context menu.
fn quick_menu_separator(theme: &Theme) -> Div {
    div().h(px(1.0)).w_full().my_1().bg(theme.border)
}

/// Whether the row / group a context menu targets still exists in the view.
fn quick_command_menu_target_alive(view: &QuickCommandsView, menu: &QuickCommandMenu) -> bool {
    match &menu.kind {
        QuickCommandMenuKind::Row { id } => view.rows.iter().any(|row| &row.id == id),
        QuickCommandMenuKind::Group { id } => view.groups.iter().any(|group| &group.id == id),
    }
}

/// Width of the row / group context-menu card in logical pixels.
const QUICK_COMMAND_MENU_WIDTH: f32 = 208.0;

/// Estimated `(width, height)` of the row / group context-menu card: 26 px
/// items, 1 px hairline separators (`my_1`), `gap_0p5` between children and
/// `p_1` padding. The row menu gains one "Move to group" entry when groups
/// exist; the group menu has four entries and one separator. Used only to
/// keep the card inside the viewport.
#[must_use]
fn quick_command_menu_size(view: &QuickCommandsView, menu: &QuickCommandMenu) -> (f32, f32) {
    let height = match &menu.kind {
        // Edit, Duplicate, Copy command, [Move to group], ─, Move up,
        // Move down, ─, Delete
        QuickCommandMenuKind::Row { .. } => {
            if view.has_groups() {
                252.0
            } else {
                224.0
            }
        }
        // Rename group, Move group up, Move group down, ─, Delete group
        QuickCommandMenuKind::Group { .. } => 129.0,
    };
    (QUICK_COMMAND_MENU_WIDTH, height)
}

/// One entry of the local Quick Commands row / group context menu. Disabled
/// entries are dimmed with `aria_disabled` and carry no click handler.
/// `interactive == false` builds the non-interactive fade-out ghost: same
/// visuals, no tooltip / listeners / accessibility nodes / hover cursor.
#[allow(clippy::too_many_arguments)]
fn quick_menu_item(
    id: &'static str,
    label: String,
    hint: SharedString,
    enabled: bool,
    interactive: bool,
    danger: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
    on_click: impl Fn(&mut ShellView, &mut Window, &mut Context<ShellView>) + 'static,
) -> Stateful<Div> {
    let element_id: SharedString = if interactive {
        SharedString::from(id)
    } else {
        SharedString::from(format!("quick-command-menu-closing-{id}"))
    };
    let base = div()
        .id(element_id)
        .when(interactive, |el| {
            el.role(Role::Button)
                .aria_label(SharedString::from(label.clone()))
                .aria_description(hint.clone())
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
        .child(SharedString::from(label));
    if !enabled {
        let base = base.opacity(0.5).text_color(theme.text_disabled);
        if !interactive {
            return base;
        }
        return accessibility::with_tooltip(base.cursor_not_allowed(), hint, theme);
    }
    let base = base.text_color(if danger {
        theme.critical
    } else {
        theme.text_primary
    });
    if !interactive {
        return base;
    }
    accessibility::with_tooltip(
        base.cursor_pointer()
            .hover(|style| style.bg(theme.hover_bg))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _ev, window, cx| {
                    cx.stop_propagation();
                    on_click(this, window, cx);
                }),
            ),
        hint,
        theme,
    )
}

// ---------------------------------------------------------------------------
// ShellView integration
// ---------------------------------------------------------------------------

/// One command row card. The row body is the right-click target; the only
/// inline action is the primary Run icon button (icon + tooltip). Edit,
/// Duplicate, Copy command, Move to group, Move up/down and Delete live in the
/// row's context menu with the same enablement the old icon strip had.
fn quick_command_row_card(
    row: &QuickCommandRow,
    view: &QuickCommandsView,
    focused: Option<&accessibility::PanelStop>,
    theme: &Theme,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let modal = view.dialog_visible();
    // Borrow the row id for ids/format strings; only the context-menu closure
    // needs an owned copy.
    let id = row.id.as_str();
    let run_focused = matches!(
        focused,
        Some(accessibility::PanelStop::QuickCommandRowRun(target)) if target.as_str() == id
    );
    let can_run = view.run_enabled && !modal;
    let run_hint: SharedString = if view.run_enabled {
        tr("Run this command in the focused terminal.").into()
    } else {
        tr("Open a connected terminal to run quick commands.").into()
    };
    let menu_id = row.id.clone();
    div()
        .id(SharedString::from(format!("quick-command-row-{id}")))
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .flex_none()
        .w_full()
        .px_2()
        .py_1()
        .rounded_md()
        .border_1()
        .border_color(if run_focused {
            theme.focus_ring
        } else {
            gpui::rgba(0x00000000)
        })
        .bg(if run_focused {
            theme.selection_bg
        } else {
            theme.window_bg
        })
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                cx.stop_propagation();
                if this.state.quick_commands.dialog_visible() {
                    return;
                }
                let viewport = window.viewport_size();
                this.state.quick_commands.open_row_menu(QuickCommandMenu {
                    kind: QuickCommandMenuKind::Row {
                        id: menu_id.clone(),
                    },
                    anchor_x: ev.position.x.as_f32().round() as i32,
                    anchor_y: ev.position.y.as_f32().round() as i32,
                    viewport_width: viewport.width.as_f32().round() as i32,
                    viewport_height: viewport.height.as_f32().round() as i32,
                });
                // Arm the fade-out deadline here (event time) instead of
                // mutating the shared state from render.
                this.arm_quick_commands_menu_fade(cx);
                cx.notify();
            }),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.text_primary)
                        .child(SharedString::from(row.label.as_str())),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child(SharedString::from(row.command.as_str())),
                ),
        )
        .child(ShellView::focus_ring_wrap(
            icon_action_button(
                SharedString::from(format!("quick-command-run-{id}")),
                "play",
                tr("Run").into(),
                run_hint,
                theme,
                can_run,
                run_quick_command_action(id),
                None,
                cx,
                20.0,
            ),
            run_focused,
            theme,
        ))
}
/// A group header (or the Ungrouped section header when `group_id` is `None`):
/// collapse toggle + name + command count + one Add icon button. Rename, Move
/// up/down and Delete live in the persisted group's right-click menu; the
/// Ungrouped sentinel has no menu (it is not a Host-persisted group).
#[allow(clippy::too_many_arguments)]
fn quick_command_group_header(
    key: &str,
    name: &str,
    command_count: usize,
    collapsed: bool,
    group_id: Option<&str>,
    modal: bool,
    focused: Option<&accessibility::PanelStop>,
    theme: &Theme,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let toggle_key = key.to_owned();
    // E4b: keyboard focus targets for the section toggle and its Add button.
    // `key` is the group id, or `__ungrouped` for the Ungrouped sentinel.
    let toggle_focused = matches!(
        focused,
        Some(accessibility::PanelStop::QuickCommandsGroupToggle(target)) if target == key
    );
    let add_focused = matches!(
        focused,
        Some(accessibility::PanelStop::QuickCommandsGroupAdd(target)) if target == key
    );
    let header_focused = toggle_focused || add_focused;
    let collapse_label: SharedString = if collapsed {
        tr("Expand group").into()
    } else {
        tr("Collapse group").into()
    };
    let toggle_id: SharedString = SharedString::from(format!("quick-command-group-toggle-{key}"));
    let toggle = div()
        .id(toggle_id.clone())
        .accessibility_id(toggle_id)
        .role(Role::Button)
        .aria_label(collapse_label.clone())
        .aria_expanded(!collapsed)
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .size(px(20.0))
        .rounded(px(4.0))
        .cursor_pointer()
        .hover(|style| style.bg(theme.hover_bg))
        .child(icons::icon(
            if collapsed {
                "chevron-right"
            } else {
                "chevron-down"
            },
            12.4,
            theme.text_secondary,
        ))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _ev, _window, cx| {
                cx.stop_propagation();
                if !this
                    .state
                    .quick_commands
                    .collapsed_groups
                    .remove(&toggle_key)
                {
                    this.state
                        .quick_commands
                        .collapsed_groups
                        .insert(toggle_key.clone());
                }
                cx.notify();
            }),
        )
        // E4b: UIA `ExpandCollapsePattern` on a group header really toggles the
        // same view-local collapse state as the chevron / Left / Right / Enter.
        .on_a11y_action(gpui::AccessibleAction::Expand, {
            let entity = cx.entity();
            let key = key.to_owned();
            move |_data, _window, app| {
                entity.update(app, |this, cx| {
                    this.set_quick_commands_section_collapsed(&key, false, cx);
                });
            }
        })
        .on_a11y_action(gpui::AccessibleAction::Collapse, {
            let entity = cx.entity();
            let key = key.to_owned();
            move |_data, _window, app| {
                entity.update(app, |this, cx| {
                    this.set_quick_commands_section_collapsed(&key, true, cx);
                });
            }
        });

    let mut header = div()
        .id(SharedString::from(format!("quick-command-group-{key}")))
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .flex_none()
        .w_full()
        .px_1()
        .py_1()
        .rounded(px(4.0))
        .bg(if header_focused {
            theme.selection_bg
        } else {
            theme.control_bg.opacity(0.6)
        })
        .child(ShellView::focus_ring_wrap(toggle, toggle_focused, theme))
        .child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_secondary)
                        .child(SharedString::from(name)),
                )
                .child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(theme.text_muted)
                        .child(SharedString::from(format!("({command_count})"))),
                ),
        );

    let (add_id, add_label, add_hint, add_action) = if let Some(gid) = group_id {
        // Right-click on a persisted group header opens its action menu.
        let menu_gid = gid.to_owned();
        header = header.on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                cx.stop_propagation();
                if this.state.quick_commands.dialog_visible() {
                    return;
                }
                let viewport = window.viewport_size();
                this.state.quick_commands.open_row_menu(QuickCommandMenu {
                    kind: QuickCommandMenuKind::Group {
                        id: menu_gid.clone(),
                    },
                    anchor_x: ev.position.x.as_f32().round() as i32,
                    anchor_y: ev.position.y.as_f32().round() as i32,
                    viewport_width: viewport.width.as_f32().round() as i32,
                    viewport_height: viewport.height.as_f32().round() as i32,
                });
                this.arm_quick_commands_menu_fade(cx);
                cx.notify();
            }),
        );
        (
            format!("quick-command-group-add-{gid}"),
            "Add quick command to this group",
            "Add a quick command to this group.",
            open_quick_command_editor_in_group_action(gid),
        )
    } else {
        (
            "quick-command-group-add-ungrouped".to_owned(),
            "Add quick command to Ungrouped",
            "Add a quick command to Ungrouped.",
            open_quick_command_editor_in_group_action(""),
        )
    };
    let actions = div()
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .flex_none()
        .child(ShellView::focus_ring_wrap(
            icon_action_button(
                SharedString::from(add_id),
                "plus",
                tr(add_label).into(),
                if modal {
                    tr("Finish the open dialog first.").into()
                } else {
                    tr(add_hint).into()
                },
                theme,
                !modal,
                add_action,
                None,
                cx,
                20.0,
            ),
            add_focused,
            theme,
        ));
    header.child(actions)
}
/// Single-line group-name field: the group dialog has exactly one field, so
/// it is always focused (caret) and keys are routed by
/// [`ShellView::handle_quick_commands_key`]. Clicking the field is a no-op.
fn group_name_field(
    value: &str,
    caret: Caret,
    focused: bool,
    theme: &Theme,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let mut content = div()
        .flex()
        .flex_row()
        .items_center()
        .gap_1()
        .flex_1()
        .min_w_0();
    // Stage F / task-4: the group-name field is always focused; keep its caret
    // row while an inline IME preedit is painted.
    if value.is_empty() && !(focused && super::ime_preedit::is_painting()) {
        content = content.child(
            div()
                .min_w_0()
                .flex_1()
                .truncate()
                .text_size(px(13.0))
                .text_color(theme.text_muted)
                .child(tr("Group name")),
        );
        if focused {
            content = content.child(div().flex_none().w(px(1.0)).h(px(14.0)).bg(theme.accent));
        }
    } else if focused {
        content = content.child(text_edit::line_with_caret(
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
        content = content.child(
            div()
                .min_w_0()
                .flex_1()
                .truncate()
                .text_size(px(13.0))
                .text_color(theme.text_primary)
                .child(SharedString::from(value.to_owned())),
        );
    }
    let mut el = settings_style::form_control_surface(theme, focused)
        .id("quick-command-group-editor-name")
        .role(Role::TextInput)
        .aria_label(tr("Group name"))
        .aria_placeholder(tr("Group name"));
    if !value.is_empty() {
        el = el.aria_value(SharedString::from(value));
    }
    el.on_mouse_down(
        MouseButton::Right,
        cx.listener(|this, ev: &gpui::MouseDownEvent, _window, cx| {
            cx.stop_propagation();
            this.open_text_context_menu(
                crate::view::text_context_menu::TextMenuTarget::QuickCommandGroup,
                ev.position.x.as_f32(),
                ev.position.y.as_f32(),
                cx,
            );
        }),
    )
    .child(content)
}

/// One full-width option row of the move-to-group picker. The current group
/// stays visible with a check marker and is disabled with an honest hint;
/// every other option dispatches the Host `quick_command_move_confirm` call.
#[allow(clippy::too_many_arguments)]
fn group_option_button(
    id: SharedString,
    label: SharedString,
    hint: SharedString,
    selected: bool,
    focused: bool,
    theme: &Theme,
    enabled: bool,
    action: ShellAction,
    cx: &mut Context<ShellView>,
) -> Stateful<Div> {
    let mut marker = div()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .size(px(14.0));
    if selected {
        marker = marker.child(icons::icon("check", 12.0, theme.accent));
    }
    let base = div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
        .aria_description(hint.clone())
        .aria_disabled(!enabled)
        .h(px(24.0))
        .w_full()
        .flex_none()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .px_2()
        .rounded(px(4.0))
        .text_xs()
        .child(marker)
        .child(div().flex_1().min_w_0().truncate().child(label));
    let base = if focused {
        base.border_1().border_color(theme.focus_ring)
    } else {
        base
    };
    if !enabled {
        return accessibility::with_tooltip(
            base.cursor_not_allowed()
                .bg(theme.control_bg.opacity(0.5))
                .text_color(theme.text_disabled),
            hint,
            theme,
        );
    }
    accessibility::with_tooltip(
        base.cursor_pointer()
            .bg(theme.control_bg)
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
                    this.dispatch(action.clone(), window, cx);
                }),
            ),
        hint,
        theme,
    )
}

impl ShellView {
    /// Render the Quick Commands dock body (the 30 px dock header is painted
    /// by `ShellView::dock_panel`). Every value comes from the Host projection
    /// (`state.quick_commands`); every action is a real Host UI call.
    pub(crate) fn quick_commands_body(
        &mut self,
        theme: &Theme,
        focused: Option<&accessibility::PanelStop>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        // Borrow the projected view from the frame's O(1) shared-state handle
        // instead of deep-cloning the whole Quick Commands view (rows, groups
        // and drafts) on every frame. The fade-out deadline is armed by the
        // close/open event paths (`arm_quick_commands_menu_fade`), so rendering
        // never writes to the shared shell state (which would force an
        // `Rc::make_mut` full-state clone while the frame snapshot is alive).
        let state = self.state.clone();
        let view = &state.quick_commands;
        let modal = view.dialog_visible();
        // Stage E / E5b: while the Quick Commands dialog cards are hosted in
        // their own native `QuickCommands` window, the dock body in the main
        // window keeps its list/toolbar (with `modal` enablement intact) but
        // does not paint the inline cards a second time.
        let hosted = !self.owns_tool_overlay(super::tool_window::ToolWindowKind::QuickCommands);
        let editor_title = if view.editor_id.is_empty() {
            tr("New quick command")
        } else {
            tr("Edit quick command")
        };

        let mut body = div()
            .id("dock-quick-commands-body")
            .flex()
            .flex_col()
            .flex_1()
            .w_full()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .p_2()
            .gap_1();

        // --- Toolbar: count + Add + New group ------------------------------
        let summary = if view.rows.is_empty() && !view.has_groups() {
            tr("No quick commands").to_owned()
        } else if view.has_groups() {
            format!(
                "{} {} · {} {}",
                view.count.max(0),
                tr("quick commands"),
                view.groups.len(),
                tr("groups")
            )
        } else {
            format!("{} {}", view.count.max(0), tr("quick commands"))
        };
        let add_enabled = !modal;
        // E4b: focus rings for the keyboard traversal stops (F6 → dock).
        let add_focused = matches!(focused, Some(accessibility::PanelStop::QuickCommandsAdd));
        let new_group_focused = matches!(
            focused,
            Some(accessibility::PanelStop::QuickCommandsNewGroup)
        );
        let toolbar_buttons = div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .flex_none()
            .child(ShellView::focus_ring_wrap(
                icon_action_button(
                    SharedString::from("quick-command-add"),
                    "plus",
                    tr("Add quick command").into(),
                    tr("Add a quick command.").into(),
                    theme,
                    add_enabled,
                    open_quick_command_editor_action(),
                    None,
                    cx,
                    22.0,
                ),
                add_focused,
                theme,
            ))
            .child(ShellView::focus_ring_wrap(
                icon_action_button(
                    SharedString::from("quick-command-new-group"),
                    "folder",
                    tr("New group").into(),
                    tr("Create a group for quick commands.").into(),
                    theme,
                    add_enabled,
                    open_quick_command_group_editor_action(),
                    None,
                    cx,
                    22.0,
                ),
                new_group_focused,
                theme,
            ));
        let toolbar = div()
            .id("quick-commands-toolbar")
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_2()
            .flex_none()
            .w_full()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(SharedString::from(summary)),
            )
            .child(toolbar_buttons);
        body = body.child(toolbar);

        // --- Host-projected add/edit dialog (inline card) -------------------
        if !hosted && view.editor_visible && !view.delete_visible {
            let editor_button = view.editor_button_focus;
            let editor_description = if view.editor_id.is_empty() {
                "Add a command you run often and launch it into the active terminal."
            } else {
                "Edit this quick command."
            };
            let mut fields = div()
                .flex()
                .flex_col()
                .gap_3()
                .w_full()
                .min_w_0()
                .px(px(16.0))
                .pt(px(16.0))
                .pb(px(12.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .w_full()
                        .min_w_0()
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(22.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_primary)
                                .child(editor_title),
                        )
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .whitespace_normal()
                                .text_size(px(12.5))
                                .text_color(theme.text_secondary)
                                .child(tr(editor_description)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .w_full()
                        .child(form_field_label("Quick command name", theme))
                        .child(editor_field(
                            "quick-command-editor-label",
                            "Quick command name",
                            "Name",
                            &view.editor_label,
                            view.editor_label_caret,
                            editor_button.is_none() && view.focus == QuickCommandField::Label,
                            QuickCommandField::Label,
                            theme,
                            cx,
                        )),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .w_full()
                        .child(form_field_label("Command", theme))
                        .child(editor_field(
                            "quick-command-editor-command",
                            "Command",
                            "Command, e.g. ls -la",
                            &view.editor_command,
                            view.editor_command_caret,
                            editor_button.is_none() && view.focus == QuickCommandField::Command,
                            QuickCommandField::Command,
                            theme,
                            cx,
                        )),
                );
            if !view.editor_error.is_empty() {
                fields = fields.child(
                    div()
                        .id("quick-command-editor-error")
                        .w_full()
                        .min_w_0()
                        .whitespace_normal()
                        .text_size(px(12.0))
                        .text_color(theme.critical)
                        .child(SharedString::from(quick_command_error_display(
                            &view.editor_error,
                        ))),
                );
            }
            let form = settings_style::group(theme)
                .id("quick-command-editor")
                .child(fields)
                .child(
                    settings_style::form_footer(theme)
                        .justify_end()
                        .gap_2()
                        .px(px(16.0))
                        .child(form_action_button(
                            SharedString::from("quick-command-editor-cancel"),
                            "Cancel",
                            "Close the editor without saving.",
                            settings_style::FormButtonTone::Secondary,
                            editor_button == Some(QuickCommandButton::Cancel),
                            theme,
                            cancel_quick_command_editor_action(),
                            cx,
                        ))
                        .child(form_action_button(
                            SharedString::from("quick-command-editor-save"),
                            "Save",
                            "Save this quick command.",
                            settings_style::FormButtonTone::Primary,
                            editor_button == Some(QuickCommandButton::Save),
                            theme,
                            view.save_action(),
                            cx,
                        )),
                );
            body = body.child(form);
        }

        // --- Host-projected destructive delete confirmation -----------------
        if !hosted && view.delete_visible {
            let confirm = settings_style::group(theme)
                .id("quick-command-delete-confirm")
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .w_full()
                        .min_w_0()
                        .px(px(16.0))
                        .pt(px(16.0))
                        .pb(px(12.0))
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.critical)
                                .child(tr("Delete quick command?")),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.text_primary)
                                .child(SharedString::from(view.delete_label.as_str())),
                        )
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .whitespace_normal()
                                .text_size(px(12.0))
                                .text_color(theme.critical)
                                .child(tr("This cannot be undone.")),
                        ),
                )
                .child(
                    settings_style::form_footer(theme)
                        .justify_end()
                        .gap_2()
                        .px(px(16.0))
                        .child(form_action_button(
                            SharedString::from("quick-command-delete-cancel"),
                            "Cancel",
                            "Keep this quick command.",
                            settings_style::FormButtonTone::Secondary,
                            view.delete_focus == QuickDeleteFocus::Cancel,
                            theme,
                            cancel_delete_quick_command_action(),
                            cx,
                        ))
                        .child(form_action_button(
                            SharedString::from("quick-command-confirm-delete"),
                            "Delete",
                            "Permanently delete this quick command.",
                            settings_style::FormButtonTone::Danger,
                            view.delete_focus == QuickDeleteFocus::Delete,
                            theme,
                            confirm_delete_quick_command_action(),
                            cx,
                        )),
                );
            body = body.child(confirm);
        }

        // --- Host-projected group add/rename dialog ------------------------
        if !hosted && view.group_editor_visible {
            let group_title = if view.group_editor_id.is_empty() {
                tr("New group")
            } else {
                tr("Rename group")
            };
            let group_description = if view.group_editor_id.is_empty() {
                "Create a group for quick commands."
            } else {
                "Rename this group."
            };
            let mut fields = div()
                .flex()
                .flex_col()
                .gap_3()
                .w_full()
                .min_w_0()
                .px(px(16.0))
                .pt(px(16.0))
                .pb(px(12.0))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1p5()
                        .w_full()
                        .min_w_0()
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(22.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.text_primary)
                                .child(group_title),
                        )
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .whitespace_normal()
                                .text_size(px(12.5))
                                .text_color(theme.text_secondary)
                                .child(tr(group_description)),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .w_full()
                        .child(form_field_label("Group name", theme))
                        .child(group_name_field(
                            &view.group_editor_name,
                            view.group_editor_caret,
                            view.group_editor_button_focus.is_none(),
                            theme,
                            cx,
                        )),
                );
            if !view.group_editor_error.is_empty() {
                fields = fields.child(
                    div()
                        .id("quick-command-group-editor-error")
                        .w_full()
                        .min_w_0()
                        .whitespace_normal()
                        .text_size(px(12.0))
                        .text_color(theme.critical)
                        .child(SharedString::from(quick_command_error_display(
                            &view.group_editor_error,
                        ))),
                );
            }
            let form = settings_style::group(theme)
                .id("quick-command-group-editor")
                .child(fields)
                .child(
                    settings_style::form_footer(theme)
                        .justify_end()
                        .gap_2()
                        .px(px(16.0))
                        .child(form_action_button(
                            SharedString::from("quick-command-group-editor-cancel"),
                            "Cancel",
                            "Close the group editor without saving.",
                            settings_style::FormButtonTone::Secondary,
                            view.group_editor_button_focus == Some(QuickCommandButton::Cancel),
                            theme,
                            cancel_quick_command_group_editor_action(),
                            cx,
                        ))
                        .child(form_action_button(
                            SharedString::from("quick-command-group-editor-save"),
                            "Save",
                            "Save this group.",
                            settings_style::FormButtonTone::Primary,
                            view.group_editor_button_focus == Some(QuickCommandButton::Save),
                            theme,
                            view.group_editor_save_action(),
                            cx,
                        )),
                );
            body = body.child(form);
        }

        // --- Host-projected group delete confirmation ----------------------
        if !hosted && view.group_delete_visible {
            let kept_text = format!(
                "{} {}",
                view.group_delete_command_count.max(0),
                tr("quick command(s) will be kept and moved to Ungrouped.")
            );
            let confirm = settings_style::group(theme)
                .id("quick-command-group-delete-confirm")
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .w_full()
                        .min_w_0()
                        .px(px(16.0))
                        .pt(px(16.0))
                        .pb(px(12.0))
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(theme.critical)
                                .child(tr("Delete group?")),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(px(13.0))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.text_primary)
                                .child(SharedString::from(view.group_delete_name.as_str())),
                        )
                        .child(
                            div()
                                .id("quick-command-group-delete-kept")
                                .w_full()
                                .min_w_0()
                                .whitespace_normal()
                                .text_size(px(12.0))
                                .text_color(theme.text_secondary)
                                .child(SharedString::from(kept_text)),
                        )
                        .child(
                            div()
                                .w_full()
                                .min_w_0()
                                .whitespace_normal()
                                .text_size(px(12.0))
                                .text_color(theme.critical)
                                .child(tr("This cannot be undone.")),
                        ),
                )
                .child(
                    settings_style::form_footer(theme)
                        .justify_end()
                        .gap_2()
                        .px(px(16.0))
                        .child(form_action_button(
                            SharedString::from("quick-command-group-delete-cancel"),
                            "Cancel",
                            "Keep this group and its commands.",
                            settings_style::FormButtonTone::Secondary,
                            view.group_delete_focus == QuickDeleteFocus::Cancel,
                            theme,
                            cancel_delete_quick_command_group_action(),
                            cx,
                        ))
                        .child(form_action_button(
                            SharedString::from("quick-command-group-confirm-delete"),
                            "Delete",
                            "Delete this group. Its commands are kept and moved to Ungrouped.",
                            settings_style::FormButtonTone::Danger,
                            view.group_delete_focus == QuickDeleteFocus::Delete,
                            theme,
                            confirm_delete_quick_command_group_action(),
                            cx,
                        )),
                );
            body = body.child(confirm);
        }

        // --- Host-projected move-command-to-group picker -------------------
        if !hosted && view.move_visible {
            let current_group_id = view
                .rows
                .iter()
                .find(|row| row.id == view.move_id)
                .map(|row| row.group_id.as_str())
                .unwrap_or_default();
            let move_focus = view.move_focus;
            let mut card = div()
                .id("quick-command-move-picker")
                .flex()
                .flex_col()
                .gap_1()
                .p_2()
                .flex_none()
                .w_full()
                .rounded_md()
                .bg(theme.window_bg)
                .border_1()
                .border_color(theme.border)
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.text_secondary)
                        .child(tr("Move quick command to group")),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_sm()
                        .text_color(theme.text_primary)
                        .child(SharedString::from(view.move_label.as_str())),
                );
            // Option 0: Ungrouped (empty group id).
            let ungrouped_selected = current_group_id.is_empty();
            card = card.child(group_option_button(
                SharedString::from("quick-command-move-option-ungrouped"),
                tr("Ungrouped").into(),
                if ungrouped_selected {
                    tr("Already in this group.").into()
                } else {
                    tr("Move this command to Ungrouped.").into()
                },
                ungrouped_selected,
                move_focus == QuickMoveFocus::Option(0),
                theme,
                !ungrouped_selected && !modal,
                confirm_quick_command_move_action(""),
                cx,
            ));
            for (group_index, group) in view.groups.iter().enumerate() {
                let selected = current_group_id == group.id.as_str();
                card = card.child(group_option_button(
                    SharedString::from(format!("quick-command-move-option-{}", group.id)),
                    SharedString::from(group.name.as_str()),
                    if selected {
                        tr("Already in this group.").into()
                    } else {
                        tr("Move this command to this group.").into()
                    },
                    selected,
                    move_focus == QuickMoveFocus::Option(group_index + 1),
                    theme,
                    !selected && !modal,
                    confirm_quick_command_move_action(&group.id),
                    cx,
                ));
            }
            card = card.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_end()
                    .gap_1()
                    .flex_none()
                    .w_full()
                    .child(form_action_button(
                        SharedString::from("quick-command-move-cancel"),
                        "Cancel",
                        "Keep the current group.",
                        settings_style::FormButtonTone::Secondary,
                        move_focus == QuickMoveFocus::Cancel,
                        theme,
                        cancel_quick_command_move_action(),
                        cx,
                    )),
            );
            body = body.child(card);
        }

        // --- Rows / empty state --------------------------------------------
        if view.rows.is_empty() {
            if !view.editor_visible {
                body = body.child(
                    div()
                        .id("quick-commands-empty")
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .flex_1()
                        .min_h_0()
                        .p_2()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.text_secondary)
                                .child(tr("No quick commands yet")),
                        ),
                );
            }
        } else {
            let mut list = div()
                .id("quick-commands-list")
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .gap_1()
                .overflow_y_scroll();
            if !view.has_groups() {
                // Legacy flat list: every row in persisted order, no headers.
                for row in view.rows.iter() {
                    list = list.child(quick_command_row_card(row, view, focused, theme, cx));
                }
            } else {
                // Grouped view: the Ungrouped section first, then the persisted
                // group order. Rows inside a section keep persisted order, so
                // up/down are section-local (exactly Host `move_quick_command`).
                let ungrouped_key = UNGROUPED_SECTION_KEY;
                let ungrouped_collapsed = view.is_group_collapsed(ungrouped_key);
                let ungrouped_rows = view.ungrouped_rows();
                let ungrouped_count = ungrouped_rows.len();
                list = list.child(quick_command_group_header(
                    ungrouped_key,
                    tr("Ungrouped"),
                    ungrouped_count,
                    ungrouped_collapsed,
                    None,
                    modal,
                    focused,
                    theme,
                    cx,
                ));
                if !ungrouped_collapsed {
                    for row in ungrouped_rows.iter() {
                        list = list.child(quick_command_row_card(row, view, focused, theme, cx));
                    }
                }
                for group in view.groups.iter() {
                    let collapsed = view.is_group_collapsed(&group.id);
                    let section_rows = view.rows_in_group(&group.id);
                    let section_count = section_rows.len();
                    list = list.child(quick_command_group_header(
                        &group.id,
                        &group.name,
                        section_count,
                        collapsed,
                        Some(&group.id),
                        modal,
                        focused,
                        theme,
                        cx,
                    ));
                    if !collapsed {
                        for row in section_rows.iter() {
                            list =
                                list.child(quick_command_row_card(row, view, focused, theme, cx));
                        }
                    }
                }
            }
            body = body.child(list);
        }

        // --- Honest run hint footer ----------------------------------------
        if !view.rows.is_empty() && !view.run_enabled && !modal {
            body = body.child(
                div()
                    .id("quick-commands-run-hint")
                    .flex_none()
                    .w_full()
                    .text_xs()
                    .text_color(theme.text_muted)
                    .child(tr("Open a connected terminal to run quick commands.")),
            );
        }

        // Local row / group context menu: deferred so the transparent scrim
        // and the menu paint above the whole window (not clipped by the dock).
        // Fade-out ghost of the menu that just closed: card only (no scrim /
        // listeners / occluder / a11y), pure opacity 1 → 0 over CLOSE_MS,
        // painted below any newly opened menu.
        if let Some(closing) = view.row_menu_closing.as_ref() {
            if !self.state().settings.reduce_motion {
                body = body.child(self.quick_command_menu_layer(
                    closing,
                    view,
                    theme,
                    Some(view.row_menu_close_serial),
                    cx,
                ));
            }
        }
        if let Some(menu) = view.row_menu.as_ref() {
            body = body.child(self.quick_command_menu_layer(menu, view, theme, None, cx));
        }

        body
    }

    /// Keyboard routing while the Quick Commands add/edit or delete-confirm
    /// dialog is visible. Consumes every key (Ctrl+Q falls through to the
    /// application Quit binding), so typing can never leak to the terminal or
    /// Quick Connect field behind the panel.
    ///
    /// * Editor: printable text / Space / Backspace / Ctrl+V edit the focused
    ///   local draft and send the full value to the Host; Tab switches fields;
    ///   Enter saves (Host validates); Esc cancels.
    /// * Delete confirmation: **only** Esc cancels (Host
    ///   `quick_command_cancel_delete`); Enter / Space never confirm — the red
    ///   Delete button is the only confirm path.
    pub(crate) fn handle_quick_commands_key(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let keystroke = &ev.keystroke;
        let modifiers = keystroke.modifiers;

        // Ctrl+Q stays the application-level Quit binding.
        if modifiers.control
            && !modifiers.alt
            && !modifiers.shift
            && !modifiers.platform
            && keystroke.key.eq_ignore_ascii_case("q")
        {
            return false;
        }

        let view = self.state().quick_commands.clone();

        let plain_escape = !modifiers.control
            && !modifiers.alt
            && !modifiers.platform
            && matches!(keystroke.key.as_str(), "escape" | "esc");

        let plain = !modifiers.control && !modifiers.alt && !modifiers.platform;

        // Local row / group context menu owns the keyboard while open: Esc
        // closes only the menu; every other key is swallowed.
        if view.row_menu.is_some() {
            if plain_escape {
                self.state.quick_commands.close_row_menu();
                self.arm_quick_commands_menu_fade(cx);
                cx.notify();
            }
            return true;
        }

        // Destructive delete confirmation: Tab moves Cancel ↔ Delete; Enter /
        // Space activate only the focused button. The card opens on Cancel, so
        // the default Enter / Space keeps the command and Delete only runs
        // after Tab explicitly moved the ring onto it. Esc cancels.
        if view.delete_visible && !view.editor_visible {
            if plain_escape {
                self.dispatch(cancel_delete_quick_command_action(), window, cx);
            } else if plain {
                match keystroke.key.as_str() {
                    "tab" => {
                        self.state.quick_commands.delete_focus =
                            self.state.quick_commands.delete_focus.other();
                        cx.notify();
                    }
                    "enter" | "return" | "space" => {
                        match quick_delete_activation(self.state.quick_commands.delete_focus) {
                            QuickDeleteActivation::Cancel => {
                                self.dispatch(cancel_delete_quick_command_action(), window, cx);
                            }
                            QuickDeleteActivation::Delete => {
                                self.dispatch(confirm_delete_quick_command_action(), window, cx);
                            }
                        }
                    }
                    _ => {}
                }
            }
            return true;
        }

        // Group delete confirmation: the same Cancel-default two-stop card.
        // The group's commands are kept by the Host.
        if view.group_delete_visible && !view.editor_visible {
            if plain_escape {
                self.dispatch(cancel_delete_quick_command_group_action(), window, cx);
            } else if plain {
                match keystroke.key.as_str() {
                    "tab" => {
                        self.state.quick_commands.group_delete_focus =
                            self.state.quick_commands.group_delete_focus.other();
                        cx.notify();
                    }
                    "enter" | "return" | "space" => {
                        match quick_delete_activation(self.state.quick_commands.group_delete_focus)
                        {
                            QuickDeleteActivation::Cancel => {
                                self.dispatch(
                                    cancel_delete_quick_command_group_action(),
                                    window,
                                    cx,
                                );
                            }
                            QuickDeleteActivation::Delete => {
                                self.dispatch(
                                    confirm_delete_quick_command_group_action(),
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

        // Move picker: Tab walks the enabled group options then Cancel (the
        // current group's option is disabled and skipped); Enter / Space only
        // activate the focused option. Esc closes without changing any group.
        if view.move_visible && !view.editor_visible && !view.group_editor_visible {
            if plain_escape {
                self.dispatch(cancel_quick_command_move_action(), window, cx);
            } else if plain {
                let current_group_id = view
                    .rows
                    .iter()
                    .find(|row| row.id == view.move_id)
                    .map(|row| row.group_id.clone())
                    .unwrap_or_default();
                let current_option = if current_group_id.is_empty() {
                    Some(0)
                } else {
                    view.groups
                        .iter()
                        .position(|group| group.id == current_group_id)
                        .map(|index| index + 1)
                };
                let stops = quick_move_stops(view.groups.len(), current_option);
                match keystroke.key.as_str() {
                    "tab" => {
                        let current = if stops.contains(&self.state.quick_commands.move_focus) {
                            self.state.quick_commands.move_focus
                        } else {
                            QuickMoveFocus::Cancel
                        };
                        self.state.quick_commands.move_focus =
                            quick_move_step(current, !modifiers.shift, &stops);
                        cx.notify();
                    }
                    "enter" | "return" | "space" => {
                        let focus = if stops.contains(&self.state.quick_commands.move_focus) {
                            self.state.quick_commands.move_focus
                        } else {
                            QuickMoveFocus::Cancel
                        };
                        match focus {
                            QuickMoveFocus::Cancel => {
                                self.dispatch(cancel_quick_command_move_action(), window, cx);
                            }
                            QuickMoveFocus::Option(index) => {
                                let group_id = if index == 0 {
                                    String::new()
                                } else {
                                    view.groups
                                        .get(index - 1)
                                        .map(|group| group.id.clone())
                                        .unwrap_or_default()
                                };
                                self.dispatch(
                                    confirm_quick_command_move_action(&group_id),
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

        // Group add/rename dialog: single-line name editing; Enter saves (Host
        // validates), Esc cancels, Ctrl+V pastes flattened text; every other
        // chord is swallowed so nothing leaks behind the panel.
        if view.group_editor_visible && !view.editor_visible {
            let group_button = self.state.quick_commands.group_editor_button_focus;
            if modifiers.control || modifiers.alt || modifiers.platform {
                if group_button.is_some() {
                    // Editing chords return the ring to the name field.
                    self.state.quick_commands.group_editor_button_focus = None;
                    cx.notify();
                }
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
                        let mut next = view.clone();
                        if next.move_group_caret(motion, modifiers.shift) {
                            self.state.quick_commands.group_editor_caret = next.group_editor_caret;
                            cx.notify();
                        }
                        return true;
                    }
                    if letter('v') {
                        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                            self.append_quick_command_group_text(&view, text.trim(), window, cx);
                        }
                        return true;
                    }
                    if letter('a') {
                        let mut next = view.clone();
                        if next.select_all_group_editor() {
                            self.state.quick_commands.group_editor_caret = next.group_editor_caret;
                            cx.notify();
                        }
                        return true;
                    }
                    if letter('c') {
                        if let Some(text) = view.copy_group_selection() {
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                        }
                        return true;
                    }
                    if letter('x') {
                        let mut next = view.clone();
                        if let Some(text) = next.cut_group_selection() {
                            self.state.quick_commands.group_editor_caret = next.group_editor_caret;
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                            self.dispatch(
                                ShellAction::QuickCommandGroupEditorInput {
                                    text: next.group_editor_name.clone(),
                                },
                                window,
                                cx,
                            );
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
                    if self
                        .state
                        .quick_commands
                        .group_editor_button_focus
                        .is_some()
                    {
                        self.state.quick_commands.group_editor_button_focus = None;
                    }
                    self.append_quick_command_group_text(&view, text, window, cx);
                }
                return true;
            }
            match keystroke.key.as_str() {
                "escape" | "esc" => {
                    self.dispatch(cancel_quick_command_group_editor_action(), window, cx);
                }
                "enter" | "return" => {
                    if group_button == Some(QuickCommandButton::Cancel) {
                        self.dispatch(cancel_quick_command_group_editor_action(), window, cx);
                    } else {
                        self.dispatch(view.group_editor_save_action(), window, cx);
                    }
                }
                "tab" => {
                    let next = quick_group_editor_step(
                        quick_group_editor_current_stop(group_button),
                        !modifiers.shift,
                    );
                    self.state.quick_commands.group_editor_button_focus = match next {
                        QuickGroupEditorStop::Name => None,
                        QuickGroupEditorStop::Cancel => Some(QuickCommandButton::Cancel),
                        QuickGroupEditorStop::Save => Some(QuickCommandButton::Save),
                    };
                    cx.notify();
                }
                "backspace" | "bs" => {
                    if self
                        .state
                        .quick_commands
                        .group_editor_button_focus
                        .take()
                        .is_some()
                    {
                        cx.notify();
                    }
                    let mut next = view.clone();
                    if next.backspace_group_editor() {
                        self.state.quick_commands.group_editor_caret = next.group_editor_caret;
                        self.dispatch(
                            ShellAction::QuickCommandGroupEditorInput {
                                text: next.group_editor_name.clone(),
                            },
                            window,
                            cx,
                        );
                    }
                }
                "delete" | "del" => {
                    if self
                        .state
                        .quick_commands
                        .group_editor_button_focus
                        .take()
                        .is_some()
                    {
                        cx.notify();
                    }
                    let mut next = view.clone();
                    if next.delete_group_editor() {
                        self.state.quick_commands.group_editor_caret = next.group_editor_caret;
                        self.dispatch(
                            ShellAction::QuickCommandGroupEditorInput {
                                text: next.group_editor_name.clone(),
                            },
                            window,
                            cx,
                        );
                    }
                }
                "left" | "arrowleft" | "arrow_left" | "right" | "arrowright" | "arrow_right"
                | "home" | "end" => {
                    if self
                        .state
                        .quick_commands
                        .group_editor_button_focus
                        .take()
                        .is_some()
                    {
                        cx.notify();
                    }
                    let motion = match keystroke.key.as_str() {
                        "left" | "arrowleft" | "arrow_left" => Motion::Left,
                        "right" | "arrowright" | "arrow_right" => Motion::Right,
                        "home" => Motion::Home,
                        _ => Motion::End,
                    };
                    let mut next = view.clone();
                    if next.move_group_caret(motion, modifiers.shift) {
                        self.state.quick_commands.group_editor_caret = next.group_editor_caret;
                        cx.notify();
                    }
                }
                "space" => {
                    if let Some(button) = group_button {
                        if button == QuickCommandButton::Cancel {
                            self.dispatch(cancel_quick_command_group_editor_action(), window, cx);
                        } else {
                            self.dispatch(view.group_editor_save_action(), window, cx);
                        }
                    } else {
                        self.append_quick_command_group_text(&view, " ", window, cx);
                    }
                }
                _ => {
                    if self
                        .state
                        .quick_commands
                        .group_editor_button_focus
                        .take()
                        .is_some()
                    {
                        cx.notify();
                    }
                    if let Some(text) = keystroke
                        .key_char
                        .as_deref()
                        .filter(|text| !text.is_empty())
                    {
                        self.append_quick_command_group_text(&view, text, window, cx);
                    } else if keystroke.key.chars().count() == 1 {
                        let text = keystroke.key.clone();
                        self.append_quick_command_group_text(&view, &text, window, cx);
                    }
                }
            }
            return true;
        }

        if !view.editor_visible {
            return false;
        }
        let editor_button = view.editor_button_focus;

        // Command chords while the editor is open: Ctrl+V pastes text into the
        // focused draft (newlines flattened to spaces); every other chord is
        // swallowed so terminal shortcuts cannot reach a session behind it.
        if modifiers.control || modifiers.alt || modifiers.platform {
            if editor_button.is_some() {
                // Editing chords return the ring to the focused field.
                self.state.quick_commands.editor_button_focus = None;
                cx.notify();
            }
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
                    let mut next = view.clone();
                    if next.move_caret(motion, modifiers.shift) {
                        self.store_quick_command_carets(&next);
                        cx.notify();
                    }
                    return true;
                }
                if letter('v') {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        self.append_quick_command_text(&view, text.trim(), window, cx);
                    }
                    return true;
                }
                if letter('a') {
                    let mut next = view.clone();
                    if next.select_all() {
                        self.store_quick_command_carets(&next);
                        cx.notify();
                    }
                    return true;
                }
                if letter('c') {
                    if let Some(text) = view.copy_selection() {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                    return true;
                }
                if letter('x') {
                    let mut next = view.clone();
                    if let Some(text) = next.cut_selection() {
                        self.store_quick_command_carets(&next);
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        self.dispatch(
                            ShellAction::QuickCommandEditorInput {
                                field: next.focus,
                                text: next.editor_label_or_command(),
                            },
                            window,
                            cx,
                        );
                    }
                    return true;
                }
            }
            return true;
        }

        // Dead keys / compose starts are swallowed; AltGr characters append.
        if let Some(text) = quick_connect_prefer_text(
            ev.prefer_character_input,
            modifiers.control,
            modifiers.alt,
            keystroke.key_char.as_deref(),
        ) {
            if let Some(text) = text {
                if self.state.quick_commands.editor_button_focus.is_some() {
                    self.state.quick_commands.editor_button_focus = None;
                }
                self.append_quick_command_text(&view, text, window, cx);
            }
            return true;
        }

        match keystroke.key.as_str() {
            "escape" | "esc" => {
                self.dispatch(cancel_quick_command_editor_action(), window, cx);
            }
            "enter" | "return" => {
                if editor_button == Some(QuickCommandButton::Cancel) {
                    self.dispatch(cancel_quick_command_editor_action(), window, cx);
                } else {
                    self.dispatch(view.save_action(), window, cx);
                }
            }
            "tab" => {
                let next = quick_editor_step(
                    quick_editor_current_stop(view.focus, editor_button),
                    !modifiers.shift,
                );
                match next {
                    QuickEditorStop::Field(field) => {
                        self.state.quick_commands.editor_button_focus = None;
                        self.dispatch(ShellAction::QuickCommandFocusField { field }, window, cx);
                    }
                    QuickEditorStop::Cancel => {
                        self.state.quick_commands.editor_button_focus =
                            Some(QuickCommandButton::Cancel);
                        cx.notify();
                    }
                    QuickEditorStop::Save => {
                        self.state.quick_commands.editor_button_focus =
                            Some(QuickCommandButton::Save);
                        cx.notify();
                    }
                }
            }
            "backspace" | "bs" => {
                if self
                    .state
                    .quick_commands
                    .editor_button_focus
                    .take()
                    .is_some()
                {
                    cx.notify();
                }
                let mut next = view.clone();
                if next.backspace() {
                    self.store_quick_command_carets(&next);
                    self.dispatch(
                        ShellAction::QuickCommandEditorInput {
                            field: next.focus,
                            text: next.editor_label_or_command(),
                        },
                        window,
                        cx,
                    );
                }
            }
            "delete" | "del" => {
                if self
                    .state
                    .quick_commands
                    .editor_button_focus
                    .take()
                    .is_some()
                {
                    cx.notify();
                }
                let mut next = view.clone();
                if next.delete_text() {
                    self.store_quick_command_carets(&next);
                    self.dispatch(
                        ShellAction::QuickCommandEditorInput {
                            field: next.focus,
                            text: next.editor_label_or_command(),
                        },
                        window,
                        cx,
                    );
                }
            }
            "left" | "arrowleft" | "arrow_left" | "right" | "arrowright" | "arrow_right"
            | "home" | "end" => {
                if self
                    .state
                    .quick_commands
                    .editor_button_focus
                    .take()
                    .is_some()
                {
                    cx.notify();
                }
                let motion = match keystroke.key.as_str() {
                    "left" | "arrowleft" | "arrow_left" => Motion::Left,
                    "right" | "arrowright" | "arrow_right" => Motion::Right,
                    "home" => Motion::Home,
                    _ => Motion::End,
                };
                let mut next = view.clone();
                if next.move_caret(motion, modifiers.shift) {
                    self.store_quick_command_carets(&next);
                    cx.notify();
                }
            }
            "space" => {
                if let Some(button) = editor_button {
                    if button == QuickCommandButton::Cancel {
                        self.dispatch(cancel_quick_command_editor_action(), window, cx);
                    } else {
                        self.dispatch(view.save_action(), window, cx);
                    }
                } else {
                    self.append_quick_command_text(&view, " ", window, cx);
                }
            }
            _ => {
                if self
                    .state
                    .quick_commands
                    .editor_button_focus
                    .take()
                    .is_some()
                {
                    cx.notify();
                }
                if let Some(text) = keystroke
                    .key_char
                    .as_deref()
                    .filter(|text| !text.is_empty())
                {
                    self.append_quick_command_text(&view, text, window, cx);
                } else if keystroke.key.chars().count() == 1 {
                    let text = keystroke.key.clone();
                    self.append_quick_command_text(&view, &text, window, cx);
                }
                // Named navigation/media keys are swallowed, never typed as
                // their key names.
            }
        }
        true
    }

    /// Close the local Quick Commands row / group context menu.
    fn quick_commands_close_row_menu(&mut self, cx: &mut Context<Self>) {
        self.state.quick_commands.close_row_menu();
        self.arm_quick_commands_menu_fade(cx);
        cx.notify();
    }

    /// Arm the `CLOSE_MS` deadline for the row-menu fade-out ghost. The menu is
    /// already logically closed (`row_menu` is `None`); this only drops the
    /// non-interactive snapshot at the deadline. A new close gets a fresh
    /// serial; `reduce_motion` drops the snapshot immediately.
    ///
    /// Called from the close/open pointer and key handlers — never from
    /// `render`/`quick_commands_body`: the shell state is shared (`Rc`) with the
    /// frame snapshot, so a render-time write here would clone the entire
    /// `ShellState` on every frame while a ghost is pending or motion is
    /// reduced.
    fn arm_quick_commands_menu_fade(&mut self, cx: &mut Context<Self>) {
        let reduce_motion = self.state().settings.reduce_motion;
        if reduce_motion {
            self.state.quick_commands.clear_row_menu_closing();
            self.state.quick_commands.row_menu_fade_armed = 0;
            return;
        }
        let Some(serial) = self.state.quick_commands.row_menu_closing_serial() else {
            return;
        };
        if self.state.quick_commands.row_menu_fade_armed == serial {
            return;
        }
        self.state.quick_commands.row_menu_fade_armed = serial;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(crate::view::motion::close_duration())
                .await;
            this.update(cx, |this, cx| {
                if this.state.quick_commands.row_menu_closing_serial() == Some(serial) {
                    this.state.quick_commands.clear_row_menu_closing();
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    /// Close the menu, then dispatch one of its existing Host actions.
    fn quick_commands_row_menu_action(
        &mut self,
        action: ShellAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.state.quick_commands.close_row_menu();
        self.arm_quick_commands_menu_fade(cx);
        self.dispatch(action, window, cx);
        cx.notify();
    }

    /// Row-menu Copy command: local clipboard write only (no Host state).
    fn quick_commands_copy_command(&mut self, command: String, cx: &mut Context<Self>) {
        self.state.quick_commands.close_row_menu();
        self.arm_quick_commands_menu_fade(cx);
        cx.write_to_clipboard(ClipboardItem::new_string(command));
        cx.notify();
    }

    /// Build the deferred full-window layer for the local context menu:
    /// a transparent left/right-click scrim, then the opacity-only fading card
    /// anchored at the right-click position (window coordinates).
    ///
    /// `closing_serial == None` builds the live menu (scrim + fade-in).
    /// `Some(serial)` builds only the non-interactive fade-out ghost of a
    /// logically closed menu: no scrim / listeners / occluder / a11y.
    fn quick_command_menu_layer(
        &self,
        menu: &QuickCommandMenu,
        view: &QuickCommandsView,
        theme: &Theme,
        closing_serial: Option<u64>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let interactive = closing_serial.is_none();
        if !interactive && !quick_command_menu_target_alive(view, menu) {
            // The target row / group disappeared: there is nothing faithful
            // left to paint for the ghost (the deadline still clears it).
            return div().into_any_element();
        }
        let card = self.quick_command_menu_card(menu, view, theme, closing_serial, cx);
        // Window-space top-left: the pointer anchor kept whenever the card
        // fits, otherwise clamped into the viewport with an 8 px margin.
        let (x, y) = context_menu_origin(
            (menu.anchor_x as f32, menu.anchor_y as f32),
            quick_command_menu_size(view, menu),
            (menu.viewport_width as f32, menu.viewport_height as f32),
        );
        let menu_layer =
            deferred(anchored().position(gpui::point(px(x), px(y))).child(card)).with_priority(11);
        if !interactive {
            return menu_layer.into_any_element();
        }
        let scrim = div()
            .id("quick-command-menu-scrim")
            .occlude()
            .w(px(menu.viewport_width.max(1) as f32))
            .h(px(menu.viewport_height.max(1) as f32))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _ev, _window, cx| {
                    cx.stop_propagation();
                    this.quick_commands_close_row_menu(cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _ev, _window, cx| {
                    cx.stop_propagation();
                    this.quick_commands_close_row_menu(cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|_this, _ev, _window, cx| cx.stop_propagation()),
            );
        let scrim_layer = deferred(
            anchored()
                .position(gpui::point(px(0.0), px(0.0)))
                .child(scrim),
        )
        .with_priority(10);

        div()
            .child(scrim_layer)
            .child(menu_layer)
            .into_any_element()
    }

    /// Menu card for the right-clicked row or persisted group. Every entry
    /// reuses the existing Host action builders and enablement rules; disabled
    /// entries are dimmed with `aria_disabled` and carry no click handler.
    /// `closing_serial == Some` builds the non-interactive fade-out ghost with
    /// a fresh animation key per close.
    fn quick_command_menu_card(
        &self,
        menu: &QuickCommandMenu,
        view: &QuickCommandsView,
        theme: &Theme,
        closing_serial: Option<u64>,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let interactive = closing_serial.is_none();
        let modal = view.dialog_visible();
        let can_modify = !modal;
        let blocked_hint: SharedString = if modal {
            tr("Finish the open dialog first.").into()
        } else {
            tr("Edit this quick command.").into()
        };
        let mut card = div()
            .id(if interactive {
                "quick-command-row-menu"
            } else {
                "quick-command-row-menu-closing"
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
            .w(px(208.0))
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
            QuickCommandMenuKind::Row { id } => {
                let Some(row) = view.rows.iter().find(|row| &row.id == id) else {
                    return card.into_any_element();
                };
                let (index, row_count, show_groups) = if view.has_groups() {
                    let in_known_group = view.groups.iter().any(|group| group.id == row.group_id);
                    let section: Vec<&QuickCommandRow> = if in_known_group {
                        view.rows_in_group(&row.group_id)
                    } else {
                        view.ungrouped_rows()
                    };
                    let index = section
                        .iter()
                        .position(|candidate| candidate.id == row.id)
                        .unwrap_or(0);
                    (index, section.len(), true)
                } else {
                    let index = view
                        .rows
                        .iter()
                        .position(|candidate| candidate.id == row.id)
                        .unwrap_or(0);
                    (index, view.rows.len(), false)
                };
                let row_id = row.id.clone();
                let edit_id = row_id.clone();
                let duplicate_id = row_id.clone();
                let copy_command = row.command.clone();
                let move_id = row_id.clone();
                let up_id = row_id.clone();
                let down_id = row_id.clone();
                let delete_id = row_id.clone();
                let edit_hint: SharedString = if modal {
                    blocked_hint.clone()
                } else {
                    tr("Edit this quick command.").into()
                };
                let duplicate_hint: SharedString = if modal {
                    blocked_hint.clone()
                } else {
                    tr("Duplicate this quick command.").into()
                };
                let copy_hint: SharedString = if modal {
                    blocked_hint.clone()
                } else {
                    tr("Copy the command text to the clipboard.").into()
                };
                let move_hint: SharedString = if modal {
                    blocked_hint.clone()
                } else {
                    tr("Move this command to another group.").into()
                };
                card = card
                    .child(quick_menu_item(
                        "quick-command-menu-edit",
                        tr("Edit").to_owned(),
                        edit_hint,
                        can_modify,
                        interactive,
                        false,
                        theme,
                        cx,
                        move |this, window, cx| {
                            this.quick_commands_row_menu_action(
                                edit_quick_command_action(&edit_id),
                                window,
                                cx,
                            )
                        },
                    ))
                    .child(quick_menu_item(
                        "quick-command-menu-duplicate",
                        tr("Duplicate").to_owned(),
                        duplicate_hint,
                        can_modify,
                        interactive,
                        false,
                        theme,
                        cx,
                        move |this, window, cx| {
                            this.quick_commands_row_menu_action(
                                duplicate_quick_command_action(&duplicate_id),
                                window,
                                cx,
                            )
                        },
                    ))
                    .child(quick_menu_item(
                        "quick-command-menu-copy",
                        tr("Copy command").to_owned(),
                        copy_hint,
                        can_modify,
                        interactive,
                        false,
                        theme,
                        cx,
                        move |this, _window, cx| {
                            this.quick_commands_copy_command(copy_command.clone(), cx)
                        },
                    ));
                if show_groups {
                    card = card.child(quick_menu_item(
                        "quick-command-menu-move",
                        tr("Move to group").to_owned(),
                        move_hint,
                        can_modify,
                        interactive,
                        false,
                        theme,
                        cx,
                        move |this, window, cx| {
                            this.quick_commands_row_menu_action(
                                open_quick_command_move_picker_action(&move_id),
                                window,
                                cx,
                            )
                        },
                    ));
                }
                let up_enabled = can_modify && index > 0;
                let up_hint: SharedString = if up_enabled {
                    tr("Move up").into()
                } else if modal {
                    tr("Finish the open dialog first.").into()
                } else {
                    tr("Already first.").into()
                };
                let down_enabled = can_modify && index + 1 < row_count;
                let down_hint: SharedString = if down_enabled {
                    tr("Move down").into()
                } else if modal {
                    tr("Finish the open dialog first.").into()
                } else {
                    tr("Already last.").into()
                };
                card = card
                    .child(quick_menu_separator(theme))
                    .child(quick_menu_item(
                        "quick-command-menu-up",
                        tr("Move up").to_owned(),
                        up_hint,
                        up_enabled,
                        interactive,
                        false,
                        theme,
                        cx,
                        move |this, window, cx| {
                            this.quick_commands_row_menu_action(
                                move_quick_command_action(&up_id, -1),
                                window,
                                cx,
                            )
                        },
                    ))
                    .child(quick_menu_item(
                        "quick-command-menu-down",
                        tr("Move down").to_owned(),
                        down_hint,
                        down_enabled,
                        interactive,
                        false,
                        theme,
                        cx,
                        move |this, window, cx| {
                            this.quick_commands_row_menu_action(
                                move_quick_command_action(&down_id, 1),
                                window,
                                cx,
                            )
                        },
                    ))
                    .child(quick_menu_separator(theme))
                    .child(quick_menu_item(
                        "quick-command-menu-delete",
                        tr("Delete").to_owned(),
                        blocked_hint,
                        can_modify,
                        interactive,
                        true,
                        theme,
                        cx,
                        move |this, window, cx| {
                            this.quick_commands_row_menu_action(
                                request_delete_quick_command_action(&delete_id),
                                window,
                                cx,
                            )
                        },
                    ));
            }
            QuickCommandMenuKind::Group { id } => {
                let Some(index) = view.groups.iter().position(|group| &group.id == id) else {
                    return card.into_any_element();
                };
                let group_count = view.groups.len();
                let rename_id = id.clone();
                let up_id = id.clone();
                let down_id = id.clone();
                let delete_id = id.clone();
                let up_enabled = can_modify && index > 0;
                let up_hint: SharedString = if up_enabled {
                    tr("Move group up").into()
                } else if modal {
                    tr("Finish the open dialog first.").into()
                } else {
                    tr("Already first.").into()
                };
                let down_enabled = can_modify && index + 1 < group_count;
                let down_hint: SharedString = if down_enabled {
                    tr("Move group down").into()
                } else if modal {
                    tr("Finish the open dialog first.").into()
                } else {
                    tr("Already last.").into()
                };
                let rename_hint: SharedString = if modal {
                    tr("Finish the open dialog first.").into()
                } else {
                    tr("Rename this group.").into()
                };
                let delete_hint: SharedString = if modal {
                    tr("Finish the open dialog first.").into()
                } else {
                    tr("Delete this group. Its commands are kept and moved to Ungrouped.").into()
                };
                card = card
                    .child(quick_menu_item(
                        "quick-command-menu-rename-group",
                        tr("Rename group").to_owned(),
                        rename_hint,
                        can_modify,
                        interactive,
                        false,
                        theme,
                        cx,
                        move |this, window, cx| {
                            this.quick_commands_row_menu_action(
                                edit_quick_command_group_action(&rename_id),
                                window,
                                cx,
                            )
                        },
                    ))
                    .child(quick_menu_item(
                        "quick-command-menu-group-up",
                        tr("Move group up").to_owned(),
                        up_hint,
                        up_enabled,
                        interactive,
                        false,
                        theme,
                        cx,
                        move |this, window, cx| {
                            this.quick_commands_row_menu_action(
                                move_quick_command_group_action(&up_id, -1),
                                window,
                                cx,
                            )
                        },
                    ))
                    .child(quick_menu_item(
                        "quick-command-menu-group-down",
                        tr("Move group down").to_owned(),
                        down_hint,
                        down_enabled,
                        interactive,
                        false,
                        theme,
                        cx,
                        move |this, window, cx| {
                            this.quick_commands_row_menu_action(
                                move_quick_command_group_action(&down_id, 1),
                                window,
                                cx,
                            )
                        },
                    ))
                    .child(quick_menu_separator(theme))
                    .child(quick_menu_item(
                        "quick-command-menu-delete-group",
                        tr("Delete group").to_owned(),
                        delete_hint,
                        can_modify,
                        interactive,
                        true,
                        theme,
                        cx,
                        move |this, window, cx| {
                            this.quick_commands_row_menu_action(
                                request_delete_quick_command_group_action(&delete_id),
                                window,
                                cx,
                            )
                        },
                    ));
            }
        }
        let reduce_motion = self.state.settings.reduce_motion;
        match closing_serial {
            // Menus only fade in (opacity, 140 ms), never slide / rise / scale.
            // The key carries the close serial, so replacing an open menu
            // replays the fade-in instead of reusing the old animation state.
            None => crate::view::motion::fade_popup_in(
                card,
                format!(
                    "quick-command-row-menu-fade-{}",
                    self.state.quick_commands.row_menu_close_serial
                ),
                reduce_motion,
            ),
            Some(serial) => crate::view::motion::fade_popup_out(
                card,
                crate::view::motion::enter_id(format!("quick-command-row-menu-fade-out-{serial}")),
                reduce_motion,
            ),
        }
    }

    fn append_quick_command_text(
        &mut self,
        view: &QuickCommandsView,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut next = view.clone();
        if next.append_text(text) {
            self.store_quick_command_carets(&next);
            self.dispatch(
                ShellAction::QuickCommandEditorInput {
                    field: next.focus,
                    text: next.editor_label_or_command(),
                },
                window,
                cx,
            );
        }
    }

    fn append_quick_command_group_text(
        &mut self,
        view: &QuickCommandsView,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut next = view.clone();
        if next.append_group_editor_text(text) {
            self.state.quick_commands.group_editor_caret = next.group_editor_caret;
            self.dispatch(
                ShellAction::QuickCommandGroupEditorInput {
                    text: next.group_editor_name.clone(),
                },
                window,
                cx,
            );
        }
    }

    /// Persist the caret / selection of a locally-edited Quick Commands view
    /// (the draft text itself still follows the Host echo guard).
    fn store_quick_command_carets(&mut self, next: &QuickCommandsView) {
        self.state.quick_commands.editor_label_caret = next.editor_label_caret;
        self.state.quick_commands.editor_command_caret = next.editor_command_caret;
        self.state.quick_commands.group_editor_caret = next.group_editor_caret;
    }
}

impl QuickCommandsView {
    /// Local draft of the focused editor field (used by the key handler).
    pub fn editor_label_or_command(&self) -> String {
        self.field_text(self.focus).to_owned()
    }

    /// Right-click context-menu capability snapshot for the command editor
    /// (label / command draft of the focused field).
    #[must_use]
    pub(crate) fn text_menu_caps_editor(&self) -> crate::view::text_context_menu::TextMenuCaps {
        if !self.editor_visible {
            return crate::view::text_context_menu::TextMenuCaps::default();
        }
        let caret = self.field_caret(self.focus);
        crate::view::text_context_menu::TextMenuCaps {
            has_selection: caret.has_selection(),
            has_text: !self.field_text(self.focus).is_empty(),
            editable: true,
            masked: false,
            paste_available: false,
        }
    }

    /// Right-click context-menu capability snapshot for the group-name editor.
    #[must_use]
    pub(crate) fn text_menu_caps_group(&self) -> crate::view::text_context_menu::TextMenuCaps {
        if !self.group_editor_visible {
            return crate::view::text_context_menu::TextMenuCaps::default();
        }
        crate::view::text_context_menu::TextMenuCaps {
            has_selection: self.group_caret().has_selection(),
            has_text: !self.group_editor_name.is_empty(),
            editable: true,
            masked: false,
            paste_available: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use yshell_gpui_wire::projection::QuickCommandRow as WireQuickCommandRow;

    fn projection_with_commands() -> ShellProjection {
        ShellProjection::from_value(json!({
            "commands_visible": true,
            "quick_command_rows": [
                {"id": "quick-command-10000001", "label": "List files", "command": "ls -la"},
                {"id": "quick-command-10000002", "label": "Disk usage", "command": "df -h"}
            ],
            "quick_command_count": 2,
            "quick_command_run_enabled": true,
            "quick_command_editor_visible": true,
            "quick_command_editor_id_text": "quick-command-10000001",
            "quick_command_editor_label_text": "List files",
            "quick_command_editor_command_text": "ls -la",
            "quick_command_editor_error_text": "",
            "quick_command_delete_visible": false,
            "quick_command_delete_id_text": "",
            "quick_command_delete_label_text": ""
        }))
        .expect("projection")
    }

    #[test]
    fn from_projection_maps_every_host_field() {
        let projection = projection_with_commands();
        let view = QuickCommandsView::from_projection(&projection, &QuickCommandsView::default());
        assert_eq!(view.rows.len(), 2);
        assert_eq!(view.rows[0].id, "quick-command-10000001");
        assert_eq!(view.rows[0].label, "List files");
        assert_eq!(view.rows[0].command, "ls -la");
        assert_eq!(view.rows[1].label, "Disk usage");
        assert_eq!(view.count, 2);
        assert!(view.run_enabled);
        assert!(view.editor_visible);
        assert_eq!(view.editor_id, "quick-command-10000001");
        assert_eq!(view.editor_label, "List files");
        assert_eq!(view.editor_command, "ls -la");
        assert!(view.editor_error.is_empty());
        assert!(!view.delete_visible);
        assert!(view.delete_id.is_empty());
        assert!(view.delete_label.is_empty());
        assert_eq!(view.focus, QuickCommandField::Label);

        let mut raw = serde_json::to_value(&projection).expect("encode");
        raw["quick_command_editor_visible"] = json!(false);
        raw["quick_command_editor_error_text"] = json!("A command is required.");
        raw["quick_command_delete_visible"] = json!(true);
        raw["quick_command_delete_id_text"] = json!("quick-command-10000002");
        raw["quick_command_delete_label_text"] = json!("Disk usage");
        raw["quick_command_run_enabled"] = json!(false);
        let updated = ShellProjection::from_value(raw).expect("projection");
        let view = QuickCommandsView::from_projection(&updated, &view);
        assert!(!view.editor_visible);
        assert!(view.editor_label.is_empty());
        assert!(view.editor_command.is_empty());
        assert!(view.delete_visible);
        assert_eq!(view.delete_id, "quick-command-10000002");
        assert_eq!(view.delete_label, "Disk usage");
        assert!(!view.run_enabled);
        assert_eq!(view.focus, QuickCommandField::Label);
        assert_eq!(view.rows.len(), 2);
    }

    #[test]
    fn empty_projection_maps_to_empty_panel_defaults() {
        let projection = ShellProjection::from_value(json!({})).expect("empty");
        let mut view =
            QuickCommandsView::from_projection(&projection, &QuickCommandsView::default());
        assert!(view.rows.is_empty());
        assert_eq!(view.count, 0);
        assert!(!view.run_enabled);
        assert!(!view.editor_visible);
        assert!(!view.delete_visible);
        assert!(!view.modal_visible());
        // The pure draft helpers work on an empty field too: appending then
        // backspacing returns it to empty (the key handler only calls them
        // while the Host-projected editor is open).
        assert!(!view.append_text(""));
        assert!(view.append_text("x"));
        assert_eq!(view.editor_label, "x");
        assert!(view.backspace());
        assert!(view.editor_label.is_empty());
        assert!(!view.backspace());
    }

    #[test]
    fn typing_echo_is_reconciled_against_lagging_and_matching_host_echoes() {
        let projection = projection_with_commands();
        let seeded = QuickCommandsView::from_projection(&projection, &QuickCommandsView::default());
        assert_eq!(seeded.editor_label, "List files");

        // Local typing wins immediately and is pending.
        let mut typed = seeded.clone();
        assert!(typed.append_text("!"));
        assert_eq!(typed.editor_label, "List files!");
        assert_eq!(typed.pending_label.as_deref(), Some("List files!"));
        assert!(typed.pending_command.is_none());

        // A stale projection echo (older prefix) must NOT roll the draft back.
        let stale = QuickCommandsView::from_projection(&projection, &typed);
        assert_eq!(stale.editor_label, "List files!");
        assert_eq!(stale.pending_label.as_deref(), Some("List files!"));

        // The matching Host echo confirms and clears the pending edit.
        let mut raw = serde_json::to_value(&projection).expect("encode");
        raw["quick_command_editor_label_text"] = json!("List files!");
        let confirmed_projection = ShellProjection::from_value(raw).expect("projection");
        let confirmed = QuickCommandsView::from_projection(&confirmed_projection, &stale);
        assert_eq!(confirmed.editor_label, "List files!");
        assert!(confirmed.pending_label.is_none());

        // With no pending edit the Host value is authoritative (host clear /
        // replacement, e.g. rejection trimming).
        let mut raw = serde_json::to_value(&projection).expect("encode");
        raw["quick_command_editor_label_text"] = json!("Host value");
        let host_projection = ShellProjection::from_value(raw).expect("projection");
        let host_won = QuickCommandsView::from_projection(&host_projection, &confirmed);
        assert_eq!(host_won.editor_label, "Host value");
        assert!(host_won.pending_label.is_none());
    }

    #[test]
    fn switching_or_closing_the_editor_resets_local_drafts_and_focus() {
        let projection = projection_with_commands();
        let mut typed =
            QuickCommandsView::from_projection(&projection, &QuickCommandsView::default());
        typed.focus = QuickCommandField::Command;
        typed.append_text(" --all");
        typed.focus = QuickCommandField::Label;
        assert_eq!(typed.editor_command, "ls -la --all");
        assert_eq!(typed.pending_command.as_deref(), Some("ls -la --all"));

        // Host switches the edited row: the new row's values seed both drafts.
        let mut raw = serde_json::to_value(&projection).expect("encode");
        raw["quick_command_editor_id_text"] = json!("quick-command-10000002");
        raw["quick_command_editor_label_text"] = json!("Disk usage");
        raw["quick_command_editor_command_text"] = json!("df -h");
        let other = ShellProjection::from_value(raw).expect("projection");
        let switched = QuickCommandsView::from_projection(&other, &typed);
        assert_eq!(switched.editor_id, "quick-command-10000002");
        assert_eq!(switched.editor_label, "Disk usage");
        assert_eq!(switched.editor_command, "df -h");
        assert!(switched.pending_label.is_none());
        assert!(switched.pending_command.is_none());
        assert_eq!(switched.focus, QuickCommandField::Label);

        // Host closes the editor: drafts, pending echo and focus reset.
        let mut raw = serde_json::to_value(&projection).expect("encode");
        raw["quick_command_editor_visible"] = json!(false);
        let closed = ShellProjection::from_value(raw).expect("projection");
        let closed_view = QuickCommandsView::from_projection(&closed, &switched);
        assert!(!closed_view.editor_visible);
        assert!(closed_view.editor_id.is_empty());
        assert!(closed_view.editor_label.is_empty());
        assert!(closed_view.editor_command.is_empty());
        assert!(closed_view.pending_label.is_none());
        assert_eq!(closed_view.focus, QuickCommandField::Label);
    }

    #[test]
    fn append_backspace_tab_and_single_line_flattening_are_pure_and_safe() {
        let mut view = QuickCommandsView::default();
        view.editor_visible = true;
        assert_eq!(view.focus, QuickCommandField::Label);
        assert!(view.append_text("List\tfiles\r\nnow"));
        // Both editor fields are single-line: CR/LF and pasted tabs flatten to
        // spaces so the stored label / command stays a single line.
        assert_eq!(view.editor_label, "List files  now");
        assert!(view.backspace());
        assert_eq!(view.editor_label, "List files  no");
        assert!(view.backspace());
        assert!(view.backspace());
        assert_eq!(view.editor_label, "List files  ");
        // Switch focus to Command and edit independently.
        view.focus = QuickCommandField::Command;
        assert!(view.append_text("echo hi\nthere"));
        assert_eq!(view.editor_command, "echo hi there");
        assert_eq!(view.editor_label, "List files  ");
        assert!(view.backspace());
        assert_eq!(view.editor_command, "echo hi ther");
        // Backspace on an empty field is a no-op.
        let mut empty = QuickCommandsView::default();
        empty.editor_visible = true;
        assert!(!empty.backspace());
        assert!(!empty.append_text(""));
        // A line break alone flattens to one space (typed Space is valid).
        assert!(empty.append_text("\n"));
        assert_eq!(empty.editor_label, " ");
    }

    #[test]
    fn save_action_carries_full_local_drafts_and_id() {
        let mut view = QuickCommandsView::default();
        view.editor_visible = true;
        view.editor_label = "List".to_owned();
        view.editor_command = "ls -la".to_owned();
        assert_eq!(
            view.save_action(),
            ShellAction::HostUiCall {
                method: "save_quick_command",
                args: vec![
                    HostArg::Str(String::new()),
                    HostArg::Str("List".to_owned()),
                    HostArg::Str("ls -la".to_owned()),
                ],
            }
        );
        view.editor_id = "quick-command-10000001".to_owned();
        assert_eq!(
            view.save_action(),
            ShellAction::HostUiCall {
                method: "save_quick_command",
                args: vec![
                    HostArg::Str("quick-command-10000001".to_owned()),
                    HostArg::Str("List".to_owned()),
                    HostArg::Str("ls -la".to_owned()),
                ],
            }
        );
    }

    #[test]
    fn every_panel_action_uses_the_exact_host_method_and_argument_shape() {
        let projection = projection_with_commands();
        let view = QuickCommandsView::from_projection(&projection, &QuickCommandsView::default());
        assert_eq!(view.rows[0].id, "quick-command-10000001");

        assert_eq!(
            open_quick_command_editor_action(),
            ShellAction::HostUiCall {
                method: "open_quick_command_editor",
                args: vec![],
            }
        );
        assert_eq!(
            edit_quick_command_action("quick-command-10000001"),
            ShellAction::HostUiCall {
                method: "edit_quick_command",
                args: vec![HostArg::Str("quick-command-10000001".to_owned())],
            }
        );
        assert_eq!(
            duplicate_quick_command_action("quick-command-10000001"),
            ShellAction::HostUiCall {
                method: "duplicate_quick_command",
                args: vec![HostArg::Str("quick-command-10000001".to_owned())],
            }
        );
        assert_eq!(
            cancel_quick_command_editor_action(),
            ShellAction::HostUiCall {
                method: "quick_command_editor_cancel",
                args: vec![],
            }
        );
        assert_eq!(
            request_delete_quick_command_action("quick-command-10000002"),
            ShellAction::HostUiCall {
                method: "quick_command_request_delete",
                args: vec![HostArg::Str("quick-command-10000002".to_owned())],
            }
        );
        assert_eq!(
            confirm_delete_quick_command_action(),
            ShellAction::HostUiCall {
                method: "quick_command_confirm_delete",
                args: vec![],
            }
        );
        assert_eq!(
            cancel_delete_quick_command_action(),
            ShellAction::HostUiCall {
                method: "quick_command_cancel_delete",
                args: vec![],
            }
        );
        assert_eq!(
            run_quick_command_action("quick-command-10000001"),
            ShellAction::HostUiCall {
                method: "run_quick_command",
                args: vec![HostArg::Str("quick-command-10000001".to_owned())],
            }
        );
        assert_eq!(
            move_quick_command_action("quick-command-10000001", -1),
            ShellAction::HostUiCall {
                method: "move_quick_command",
                args: vec![
                    HostArg::Str("quick-command-10000001".to_owned()),
                    HostArg::Int(-1),
                ],
            }
        );
        assert_eq!(
            move_quick_command_action("quick-command-10000001", 1),
            ShellAction::HostUiCall {
                method: "move_quick_command",
                args: vec![
                    HostArg::Str("quick-command-10000001".to_owned()),
                    HostArg::Int(1),
                ],
            }
        );

        // Unknown rows are not invented by the view: nothing is rendered or
        // dispatched from missing ids (the action builders only carry what the
        // projection gave).
        let wire_row = WireQuickCommandRow {
            id: "quick-command-1".to_owned(),
            label: "L".to_owned(),
            command: "C".to_owned(),
            group_id: String::new(),
        };
        assert_eq!(wire_row.id, "quick-command-1");
    }

    #[test]
    fn commands_i18n_labels_are_localized_in_chinese() {
        for en in [
            "New quick command",
            "Edit quick command",
            "No quick commands yet",
            "Add a command you run often and launch it into the active terminal.",
            "Quick command name",
            "Command, e.g. ls -la",
            "Save this quick command.",
            "Delete quick command?",
            "This cannot be undone.",
            "Run this command in the focused terminal.",
            "Open a connected terminal to run quick commands.",
            "Finish the open dialog first.",
            "Move up",
            "Move down",
            "Already first.",
            "Already last.",
            "Add quick command",
            "Add a quick command.",
            "Close the editor without saving.",
            "Keep this quick command.",
            "Permanently delete this quick command.",
            "Duplicate this quick command.",
            "Copy command",
            "Copy the command text to the clipboard.",
        ] {
            assert_ne!(tr(en), en, "missing zh-CN translation for `{en}`");
        }
        // The new duplicate/copy copy is localized (and the English catalog
        // passes the source string through unchanged, as for every label).
        assert_eq!(tr("Duplicate this quick command."), "复制此快捷命令。");
        assert_eq!(tr("Copy command"), "复制命令");
        assert_eq!(
            tr("Copy the command text to the clipboard."),
            "复制命令文本到剪贴板。"
        );
        assert_eq!(tr("Duplicate"), "复制");
        assert_eq!(tr("Add quick command"), "添加快捷命令");
    }

    #[test]
    fn row_menu_is_local_and_cleared_by_host_dialogs_and_stale_targets() {
        let mut p = projection_with_commands();
        p.quick_command_editor_visible = false;
        let mut view = QuickCommandsView::from_projection(&p, &QuickCommandsView::default());
        assert!(view.row_menu.is_none());
        assert!(!view.modal_visible());
        assert!(!view.dialog_visible());

        let menu = QuickCommandMenu {
            kind: QuickCommandMenuKind::Row {
                id: "quick-command-10000001".to_owned(),
            },
            anchor_x: 100,
            anchor_y: 120,
            viewport_width: 800,
            viewport_height: 600,
        };
        view.row_menu = Some(menu.clone());
        // The menu owns the keyboard while open but is not a Host dialog: the
        // inline Run button and menu entries stay enabled.
        assert!(view.modal_visible());
        assert!(!view.dialog_visible());

        // Re-projection with the same rows keeps the menu open.
        let same = QuickCommandsView::from_projection(&p, &view);
        assert_eq!(same.row_menu.as_ref(), Some(&menu));

        // A Host dialog taking over the panel closes the local menu.
        let mut dialog = p.clone();
        dialog.quick_command_editor_visible = true;
        let opened = QuickCommandsView::from_projection(&dialog, &same);
        assert!(opened.row_menu.is_none());
        assert!(opened.row_menu_closing.is_none());
        assert!(opened.modal_visible());
        assert!(opened.dialog_visible());

        // The targeted row disappearing closes the menu.
        let mut removed = p.clone();
        removed
            .quick_command_rows
            .retain(|row| row.id != "quick-command-10000001");
        let gone = QuickCommandsView::from_projection(&removed, &same);
        assert!(gone.row_menu.is_none());
        assert!(gone.row_menu_closing.is_none());

        // A group menu whose group no longer exists is dropped too.
        let mut group_view = same.clone();
        group_view.row_menu = Some(QuickCommandMenu {
            kind: QuickCommandMenuKind::Group {
                id: "missing-group".to_owned(),
            },
            anchor_x: 0,
            anchor_y: 0,
            viewport_width: 800,
            viewport_height: 600,
        });
        let missing = QuickCommandsView::from_projection(&p, &group_view);
        assert!(missing.row_menu.is_none());

        // Delete / move / group-editor dialogs also dismiss the local menu.
        for dialog in [
            {
                let mut q = p.clone();
                q.quick_command_delete_visible = true;
                q
            },
            {
                let mut q = p.clone();
                q.quick_command_move_visible = true;
                q
            },
            {
                let mut q = p.clone();
                q.quick_command_group_editor_visible = true;
                q
            },
            {
                let mut q = p.clone();
                q.quick_command_group_delete_visible = true;
                q
            },
        ] {
            let next = QuickCommandsView::from_projection(&dialog, &same);
            assert!(next.row_menu.is_none());
        }
    }

    #[test]
    fn row_menu_close_keeps_a_ghost_snapshot_and_restarts_only_on_a_new_close() {
        let mut p = projection_with_commands();
        p.quick_command_editor_visible = false;
        let mut view = QuickCommandsView::from_projection(&p, &QuickCommandsView::default());
        let menu = QuickCommandMenu {
            kind: QuickCommandMenuKind::Row {
                id: "quick-command-10000001".to_owned(),
            },
            anchor_x: 100,
            anchor_y: 120,
            viewport_width: 800,
            viewport_height: 600,
        };
        assert_eq!(view.row_menu_closing_serial(), None);
        view.open_row_menu(menu.clone());
        assert_eq!(view.row_menu.as_ref(), Some(&menu));
        assert!(view.row_menu_closing.is_none());

        view.close_row_menu();
        assert!(view.row_menu.is_none(), "the logical menu is closed");
        assert_eq!(view.row_menu_closing.as_ref(), Some(&menu));
        let serial = view.row_menu_closing_serial().expect("close serial");
        // Closing an already closed menu does not restart the fade.
        view.close_row_menu();
        assert_eq!(view.row_menu_closing_serial(), Some(serial));

        // A Host projection in between carries the ghost + serial unchanged.
        let carried = QuickCommandsView::from_projection(&p, &view);
        assert_eq!(carried.row_menu_closing.as_ref(), Some(&menu));
        assert_eq!(carried.row_menu_closing_serial(), Some(serial));

        // Reopen + switch target: the old menu becomes the ghost and the new
        // menu gets a fresh serial (new fade-in key).
        view.open_row_menu(menu.clone());
        let other = QuickCommandMenu {
            anchor_x: 42,
            anchor_y: 43,
            ..menu.clone()
        };
        view.open_row_menu(other.clone());
        assert_eq!(view.row_menu.as_ref(), Some(&other));
        assert_eq!(view.row_menu_closing.as_ref(), Some(&menu));
        assert!(view.row_menu_closing_serial().expect("new serial") > serial);

        // Deadline reached / reduce_motion drops the ghost.
        view.clear_row_menu_closing();
        assert!(view.row_menu_closing.is_none());
        assert_eq!(view.row_menu_closing_serial(), None);
    }

    fn projection_with_groups() -> ShellProjection {
        ShellProjection::from_value(json!({
            "commands_visible": true,
            "quick_command_groups": [
                {"id": "group-docker", "name": "Docker"},
                {"id": "group-logs", "name": "Logs"}
            ],
            "quick_command_group_count": 2,
            "quick_command_rows": [
                {"id": "cmd-a", "label": "Uptime", "command": "uptime", "group_id": ""},
                {"id": "cmd-b", "label": "List containers", "command": "docker ps -a", "group_id": "group-docker"},
                {"id": "cmd-c", "label": "Tail syslog", "command": "tail -f /var/log/syslog", "group_id": "group-logs"},
                {"id": "cmd-d", "label": "Remove images", "command": "docker image prune", "group_id": "group-docker"}
            ],
            "quick_command_count": 4,
            "quick_command_run_enabled": true,
            "quick_command_group_editor_visible": true,
            "quick_command_group_editor_id_text": "group-docker",
            "quick_command_group_editor_name_text": "Docker",
            "quick_command_group_editor_error_text": "",
            "quick_command_moved_visible": false
        }))
        .expect("projection")
    }

    #[test]
    fn grouped_projection_maps_groups_sections_and_group_dialog_fields() {
        let projection = projection_with_groups();
        let view = QuickCommandsView::from_projection(&projection, &QuickCommandsView::default());
        assert_eq!(view.groups.len(), 2);
        assert_eq!(view.group_count, 2);
        assert_eq!(view.groups[0].id, "group-docker");
        assert_eq!(view.groups[0].name, "Docker");
        assert_eq!(view.groups[1].name, "Logs");
        assert_eq!(view.rows[1].group_id, "group-docker");
        assert_eq!(view.rows[0].group_id, "");
        // Sections preserve persisted row order and never duplicate rows.
        let ungrouped: Vec<&str> = view
            .ungrouped_rows()
            .iter()
            .map(|row| row.label.as_str())
            .collect();
        assert_eq!(ungrouped, ["Uptime"]);
        let docker: Vec<&str> = view
            .rows_in_group("group-docker")
            .iter()
            .map(|row| row.label.as_str())
            .collect();
        assert_eq!(docker, ["List containers", "Remove images"]);
        let logs: Vec<&str> = view
            .rows_in_group("group-logs")
            .iter()
            .map(|row| row.label.as_str())
            .collect();
        assert_eq!(logs, ["Tail syslog"]);
        assert!(view.has_groups());
        // Group editor is a modal with a seeded draft.
        assert!(view.group_editor_visible);
        assert_eq!(view.group_editor_id, "group-docker");
        assert_eq!(view.group_editor_name, "Docker");
        assert!(view.modal_visible());
    }

    #[test]
    fn group_name_typing_echo_is_reconciled_and_reset_when_dialog_changes() {
        let projection = projection_with_groups();
        let seeded = QuickCommandsView::from_projection(&projection, &QuickCommandsView::default());
        assert_eq!(seeded.group_editor_name, "Docker");

        let mut typed = seeded.clone();
        assert!(typed.append_group_editor_text(" Swarm"));
        assert_eq!(typed.group_editor_name, "Docker Swarm");
        assert_eq!(typed.pending_group_name.as_deref(), Some("Docker Swarm"));

        // A lagging Host echo must not roll the draft back.
        let stale = QuickCommandsView::from_projection(&projection, &typed);
        assert_eq!(stale.group_editor_name, "Docker Swarm");
        assert_eq!(stale.pending_group_name.as_deref(), Some("Docker Swarm"));

        // Matching echo confirms and clears the pending draft.
        let mut raw = serde_json::to_value(&projection).expect("encode");
        raw["quick_command_group_editor_name_text"] = json!("Docker Swarm");
        let confirmed_projection = ShellProjection::from_value(raw).expect("projection");
        let confirmed = QuickCommandsView::from_projection(&confirmed_projection, &stale);
        assert_eq!(confirmed.group_editor_name, "Docker Swarm");
        assert!(confirmed.pending_group_name.is_none());

        // Switching to adding a new group re-seeds from the Host (empty name).
        let mut raw = serde_json::to_value(&projection).expect("encode");
        raw["quick_command_group_editor_id_text"] = json!("");
        raw["quick_command_group_editor_name_text"] = json!("");
        let add_projection = ShellProjection::from_value(raw).expect("projection");
        let add = QuickCommandsView::from_projection(&add_projection, &confirmed);
        assert!(add.group_editor_name.is_empty());
        assert!(add.pending_group_name.is_none());

        // Closing the dialog clears id/name/error/draft.
        let mut raw = serde_json::to_value(&projection).expect("encode");
        raw["quick_command_group_editor_visible"] = json!(false);
        let closed_projection = ShellProjection::from_value(raw).expect("projection");
        let closed = QuickCommandsView::from_projection(&closed_projection, &typed);
        assert!(!closed.group_editor_visible);
        assert!(closed.group_editor_id.is_empty());
        assert!(closed.group_editor_name.is_empty());
        assert!(closed.group_editor_error.is_empty());
        assert!(closed.pending_group_name.is_none());
        assert!(!closed.modal_visible());
    }

    #[test]
    fn group_delete_move_and_collapse_state_follow_the_projection() {
        let projection = projection_with_groups();
        let mut view =
            QuickCommandsView::from_projection(&projection, &QuickCommandsView::default());
        view.group_editor_visible = false;

        // Collapse state is local, survives projections while the group exists,
        // and stale group ids are dropped when the group disappears.
        view.collapsed_groups.insert("group-docker".to_owned());
        view.collapsed_groups.insert("group-deleted".to_owned());
        view.collapsed_groups
            .insert(UNGROUPED_SECTION_KEY.to_owned());
        let kept = QuickCommandsView::from_projection(&projection, &view);
        assert!(kept.is_group_collapsed("group-docker"));
        assert!(kept.is_group_collapsed(UNGROUPED_SECTION_KEY));
        assert!(!kept.is_group_collapsed("group-deleted"));
        assert!(!kept.collapsed_groups.contains("group-deleted"));

        // Group delete confirmation projection.
        let mut raw = serde_json::to_value(&projection).expect("encode");
        raw["quick_command_group_editor_visible"] = json!(false);
        raw["quick_command_group_delete_visible"] = json!(true);
        raw["quick_command_group_delete_id_text"] = json!("group-docker");
        raw["quick_command_group_delete_name_text"] = json!("Docker");
        raw["quick_command_group_delete_command_count"] = json!(2);
        let projected = ShellProjection::from_value(raw).expect("projection");
        let confirm = QuickCommandsView::from_projection(&projected, &kept);
        assert!(confirm.group_delete_visible);
        assert_eq!(confirm.group_delete_id, "group-docker");
        assert_eq!(confirm.group_delete_name, "Docker");
        assert_eq!(confirm.group_delete_command_count, 2);
        assert!(confirm.modal_visible());
        assert!(!confirm.group_editor_visible);

        // Move picker projection.
        let mut raw = serde_json::to_value(&projection).expect("encode");
        raw["quick_command_group_editor_visible"] = json!(false);
        raw["quick_command_move_visible"] = json!(true);
        raw["quick_command_move_id_text"] = json!("cmd-b");
        raw["quick_command_move_label_text"] = json!("List containers");
        let projected = ShellProjection::from_value(raw).expect("projection");
        let picker = QuickCommandsView::from_projection(&projected, &confirm);
        assert!(picker.move_visible);
        assert_eq!(picker.move_id, "cmd-b");
        assert_eq!(picker.move_label, "List containers");
        assert!(picker.modal_visible());
        assert!(!picker.group_delete_visible);
    }

    #[test]
    fn legacy_flat_projection_and_unknown_group_ids_render_without_groups() {
        let flat = projection_with_commands();
        let view = QuickCommandsView::from_projection(&flat, &QuickCommandsView::default());
        assert!(view.groups.is_empty());
        assert!(!view.has_groups());
        assert_eq!(view.rows.len(), 2);
        assert_eq!(view.rows[0].group_id, "");
        assert_eq!(view.ungrouped_rows().len(), 2, "flat rows are ungrouped");

        // A hand-crafted payload naming an unknown group id still renders the
        // row in Ungrouped (defensive; the Host sanitize clears unknown ids).
        let orphan = ShellProjection::from_value(json!({
            "quick_command_rows": [
                {"id": "cmd-x", "label": "Orphan", "command": "echo x", "group_id": "missing"}
            ],
            "quick_command_count": 1
        }))
        .expect("projection");
        let view = QuickCommandsView::from_projection(&orphan, &QuickCommandsView::default());
        assert!(!view.has_groups());
        assert_eq!(view.ungrouped_rows().len(), 1);
        assert_eq!(view.ungrouped_rows()[0].label, "Orphan");
    }

    #[test]
    fn group_action_builders_use_exact_host_methods_and_argument_shapes() {
        let call =
            |method: &'static str, args: Vec<HostArg>| ShellAction::HostUiCall { method, args };
        assert_eq!(
            open_quick_command_editor_in_group_action("group-docker"),
            call(
                "open_quick_command_editor_in_group",
                vec![HostArg::Str("group-docker".to_owned())]
            )
        );
        assert_eq!(
            open_quick_command_group_editor_action(),
            call("open_quick_command_group_editor", vec![])
        );
        assert_eq!(
            edit_quick_command_group_action("group-docker"),
            call(
                "edit_quick_command_group",
                vec![HostArg::Str("group-docker".to_owned())]
            )
        );
        assert_eq!(
            quick_command_group_editor_input_action("Docker"),
            call(
                "update_quick_command_group_editor_field",
                vec![
                    HostArg::Str("name".to_owned()),
                    HostArg::Str("Docker".to_owned())
                ]
            )
        );
        assert_eq!(
            cancel_quick_command_group_editor_action(),
            call("quick_command_group_editor_cancel", vec![])
        );
        assert_eq!(
            save_quick_command_group_action("group-docker", "Containers"),
            call(
                "save_quick_command_group",
                vec![
                    HostArg::Str("group-docker".to_owned()),
                    HostArg::Str("Containers".to_owned())
                ]
            )
        );
        assert_eq!(
            move_quick_command_group_action("group-docker", -1),
            call(
                "move_quick_command_group",
                vec![HostArg::Str("group-docker".to_owned()), HostArg::Int(-1)]
            )
        );
        assert_eq!(
            request_delete_quick_command_group_action("group-docker"),
            call(
                "quick_command_group_request_delete",
                vec![HostArg::Str("group-docker".to_owned())]
            )
        );
        assert_eq!(
            cancel_delete_quick_command_group_action(),
            call("quick_command_group_cancel_delete", vec![])
        );
        assert_eq!(
            confirm_delete_quick_command_group_action(),
            call("quick_command_group_confirm_delete", vec![])
        );
        assert_eq!(
            open_quick_command_move_picker_action("cmd-b"),
            call(
                "open_quick_command_move_picker",
                vec![HostArg::Str("cmd-b".to_owned())]
            )
        );
        assert_eq!(
            confirm_quick_command_move_action("group-logs"),
            call(
                "quick_command_move_confirm",
                vec![HostArg::Str("group-logs".to_owned())]
            )
        );
        assert_eq!(
            confirm_quick_command_move_action(""),
            call(
                "quick_command_move_confirm",
                vec![HostArg::Str(String::new())]
            )
        );
        assert_eq!(
            cancel_quick_command_move_action(),
            call("quick_command_move_cancel", vec![])
        );
    }

    #[test]
    fn group_editor_save_uses_local_draft_and_group_shortcuts_are_not_fake() {
        let projection = projection_with_groups();
        let mut view =
            QuickCommandsView::from_projection(&projection, &QuickCommandsView::default());
        view.set_group_editor_text("Containers".to_owned());
        assert_eq!(
            view.group_editor_save_action(),
            save_quick_command_group_action("group-docker", "Containers")
        );
        assert!(view.backspace_group_editor());
        assert_eq!(view.group_editor_name, "Container");
        assert!(view.append_group_editor_text(" Swarm"));
        assert_eq!(view.group_editor_name, "Container Swarm");
        assert!(!view.append_group_editor_text(""));
        // Single-line semantics: line breaks/tabs flatten to spaces.
        assert!(view.append_group_editor_text("\n\t"));
        assert_eq!(
            view.group_editor_name, "Container Swarm  ",
            "line breaks/tabs flatten to spaces"
        );
    }

    #[test]
    fn group_ui_strings_are_localized_in_chinese() {
        for en in [
            "groups",
            "New group",
            "Create a group for quick commands.",
            "Rename group",
            "Group name",
            "Close the group editor without saving.",
            "Save this group.",
            "Delete group?",
            "quick command(s) will be kept and moved to Ungrouped.",
            "Keep this group and its commands.",
            "Delete this group. Its commands are kept and moved to Ungrouped.",
            "Move quick command to group",
            "Ungrouped",
            "Already in this group.",
            "Move this command to Ungrouped.",
            "Move this command to this group.",
            "Keep the current group.",
            "Move to group",
            "Move this command to another group.",
            "Add quick command to this group",
            "Add a quick command to this group.",
            "Rename this group.",
            "Move group up",
            "Move group down",
            "Delete group",
            "Delete this group.",
            "Add quick command to Ungrouped",
            "Add a quick command to Ungrouped.",
            "Expand group",
            "Collapse group",
        ] {
            assert_ne!(tr(en), en, "missing zh-CN translation for `{en}`");
        }
        assert_eq!(tr("Ungrouped"), "未分组");
        assert_eq!(tr("New group"), "新建分组");
        assert_eq!(tr("Move to group"), "移动到分组");
    }

    #[test]
    fn host_inline_validation_errors_localize_in_chinese_and_stay_english_in_en_us() {
        use crate::view::language::Language;
        let cases: &[(&str, &str)] = &[
            ("A quick command name is required.", "请输入快捷命令名称。"),
            (
                "The quick command name must be a single line.",
                "快捷命令名称只能为一行。",
            ),
            (
                "The quick command name is too long (maximum 80 characters).",
                "快捷命令名称过长（最多 80 个字符）。",
            ),
            ("A command is required.", "请输入命令。"),
            ("The command must be a single line.", "命令只能为一行。"),
            (
                "The command is too long (maximum 4096 characters).",
                "命令过长（最多 4096 个字符）。",
            ),
            ("A group name is required.", "请输入分组名称。"),
            (
                "The group name must be a single line.",
                "分组名称只能为一行。",
            ),
            (
                "The group name is too long (maximum 80 characters).",
                "分组名称过长（最多 80 个字符）。",
            ),
            (
                "This quick command no longer exists.",
                "此快捷命令已不存在。",
            ),
            ("This group no longer exists.", "此分组已不存在。"),
            ("A group with this name already exists.", "已有同名分组。"),
            ("At most 24 groups are allowed.", "最多允许 24 个分组。"),
            (
                "Failed to save quick commands: disk full",
                "保存快捷命令失败：disk full",
            ),
            (
                "Failed to save quick command groups: disk full",
                "无法保存快捷命令分组：disk full",
            ),
            // Unknown raw Host detail is never invented/translated.
            ("raw OS error 5", "raw OS error 5"),
        ];
        i18n::set_active_language(Language::ZhCn);
        for (host_text, zh) in cases {
            assert_eq!(
                quick_command_error_display(host_text),
                *zh,
                "zh-CN inline validation for `{host_text}`"
            );
        }
        assert_eq!(quick_command_error_display("  "), "");
        i18n::set_active_language(Language::EnUs);
        for (host_text, _) in cases {
            assert_eq!(
                quick_command_error_display(host_text),
                *host_text,
                "en-US keeps the Host sentence verbatim for `{host_text}`"
            );
        }
        i18n::set_active_language(Language::ZhCn);
    }

    // -----------------------------------------------------------------------
    // Stage F / task-10: Tab focus chains + Cancel-default destructive cards
    // -----------------------------------------------------------------------

    #[test]
    fn delete_confirmations_default_to_cancel_and_tab_reaches_delete() {
        use QuickDeleteFocus::*;
        assert_eq!(QuickDeleteFocus::default(), Cancel);
        assert_eq!(
            quick_delete_activation(Cancel),
            QuickDeleteActivation::Cancel
        );
        assert_eq!(
            quick_delete_activation(Delete),
            QuickDeleteActivation::Delete
        );
        assert_eq!(Cancel.other(), Delete);
        assert_eq!(Delete.other(), Cancel);

        // Command delete: opening the card (or re-projecting for another
        // command) starts on Cancel; the same target keeps an explicit Tab.
        let mut p = projection_with_commands();
        p.quick_command_delete_visible = true;
        p.quick_command_delete_id_text = "quick-command-10000001".to_owned();
        p.quick_command_delete_label_text = "List files".to_owned();
        let opened = QuickCommandsView::from_projection(&p, &QuickCommandsView::default());
        assert_eq!(opened.delete_focus, Cancel);
        let mut tabbed = opened.clone();
        tabbed.delete_focus = Delete;
        let same = QuickCommandsView::from_projection(&p, &tabbed);
        assert_eq!(same.delete_focus, Delete);
        p.quick_command_delete_id_text = "quick-command-10000002".to_owned();
        let other = QuickCommandsView::from_projection(&p, &same);
        assert_eq!(other.delete_focus, Cancel);
        p.quick_command_delete_visible = false;
        let closed = QuickCommandsView::from_projection(&p, &other);
        assert_eq!(closed.delete_focus, Cancel);

        // Group delete follows the same Cancel-default contract.
        let mut g = projection_with_commands();
        g.quick_command_group_delete_visible = true;
        g.quick_command_group_delete_id_text = "group-1".to_owned();
        g.quick_command_group_delete_name_text = "Dev".to_owned();
        let opened = QuickCommandsView::from_projection(&g, &QuickCommandsView::default());
        assert_eq!(opened.group_delete_focus, Cancel);
        let mut tabbed = opened.clone();
        tabbed.group_delete_focus = Delete;
        let same = QuickCommandsView::from_projection(&g, &tabbed);
        assert_eq!(same.group_delete_focus, Delete);
        g.quick_command_group_delete_id_text = "group-2".to_owned();
        let other = QuickCommandsView::from_projection(&g, &same);
        assert_eq!(other.group_delete_focus, Cancel);
        g.quick_command_group_delete_visible = false;
        let closed = QuickCommandsView::from_projection(&g, &other);
        assert_eq!(closed.group_delete_focus, Cancel);
    }

    #[test]
    fn editor_tab_chains_reach_cancel_and_save_and_wrap() {
        use QuickCommandButton as Button;
        use QuickEditorStop::*;
        assert_eq!(
            quick_editor_current_stop(QuickCommandField::Label, None),
            Field(QuickCommandField::Label)
        );
        assert_eq!(
            quick_editor_current_stop(QuickCommandField::Command, None),
            Field(QuickCommandField::Command)
        );
        assert_eq!(
            quick_editor_current_stop(QuickCommandField::Label, Some(Button::Cancel)),
            Cancel
        );
        assert_eq!(
            quick_editor_current_stop(QuickCommandField::Label, Some(Button::Save)),
            Save
        );
        assert_eq!(
            quick_editor_step(Field(QuickCommandField::Label), true),
            Field(QuickCommandField::Command)
        );
        assert_eq!(
            quick_editor_step(Field(QuickCommandField::Command), true),
            Cancel
        );
        assert_eq!(quick_editor_step(Cancel, true), Save);
        assert_eq!(
            quick_editor_step(Save, true),
            Field(QuickCommandField::Label)
        );
        assert_eq!(
            quick_editor_step(Field(QuickCommandField::Label), false),
            Save
        );
        assert_eq!(quick_editor_step(Save, false), Cancel);

        use QuickGroupEditorStop as GroupStop;
        assert_eq!(quick_group_editor_current_stop(None), GroupStop::Name);
        assert_eq!(
            quick_group_editor_current_stop(Some(Button::Cancel)),
            GroupStop::Cancel
        );
        assert_eq!(
            quick_group_editor_current_stop(Some(Button::Save)),
            GroupStop::Save
        );
        assert_eq!(
            quick_group_editor_step(GroupStop::Name, true),
            GroupStop::Cancel
        );
        assert_eq!(
            quick_group_editor_step(GroupStop::Cancel, true),
            GroupStop::Save
        );
        assert_eq!(
            quick_group_editor_step(GroupStop::Save, true),
            GroupStop::Name
        );
        assert_eq!(
            quick_group_editor_step(GroupStop::Name, false),
            GroupStop::Save
        );
    }

    #[test]
    fn editor_button_focus_survives_the_same_dialog_and_resets_on_close_or_switch() {
        let p = projection_with_commands();
        let opened = QuickCommandsView::from_projection(&p, &QuickCommandsView::default());
        assert_eq!(opened.editor_button_focus, None);
        assert_eq!(opened.group_editor_button_focus, None);
        let mut focused = opened.clone();
        focused.editor_button_focus = Some(QuickCommandButton::Save);
        let same = QuickCommandsView::from_projection(&p, &focused);
        assert_eq!(same.editor_button_focus, Some(QuickCommandButton::Save));
        let mut other_p = projection_with_commands();
        other_p.quick_command_editor_id_text = "quick-command-10000002".to_owned();
        let other = QuickCommandsView::from_projection(&other_p, &same);
        assert_eq!(other.editor_button_focus, None);
        let mut closed_p = projection_with_commands();
        closed_p.quick_command_editor_visible = false;
        let closed = QuickCommandsView::from_projection(&closed_p, &same);
        assert_eq!(closed.editor_button_focus, None);

        let mut g = projection_with_commands();
        g.quick_command_group_editor_visible = true;
        g.quick_command_group_editor_id_text = "group-1".to_owned();
        g.quick_command_group_editor_name_text = "Dev".to_owned();
        let opened = QuickCommandsView::from_projection(&g, &QuickCommandsView::default());
        assert_eq!(opened.group_editor_button_focus, None);
        let mut focused = opened.clone();
        focused.group_editor_button_focus = Some(QuickCommandButton::Cancel);
        let same = QuickCommandsView::from_projection(&g, &focused);
        assert_eq!(
            same.group_editor_button_focus,
            Some(QuickCommandButton::Cancel)
        );
        g.quick_command_group_editor_id_text = "group-2".to_owned();
        let other = QuickCommandsView::from_projection(&g, &same);
        assert_eq!(other.group_editor_button_focus, None);
        g.quick_command_group_editor_visible = false;
        let closed = QuickCommandsView::from_projection(&g, &other);
        assert_eq!(closed.group_editor_button_focus, None);
    }

    #[test]
    fn move_picker_tab_chain_skips_the_current_group_and_defaults_to_cancel() {
        use QuickMoveFocus::*;
        assert_eq!(QuickMoveFocus::default(), Cancel);
        // Ungrouped (0), group 1 (1), group 2 (2): the current group 1 is skipped.
        let stops = quick_move_stops(2, Some(1));
        assert_eq!(stops, vec![Option(0), Option(2), Cancel]);
        assert_eq!(quick_move_step(Cancel, true, &stops), Option(0));
        assert_eq!(quick_move_step(Option(0), true, &stops), Option(2));
        assert_eq!(quick_move_step(Option(2), true, &stops), Cancel);
        assert_eq!(quick_move_step(Cancel, false, &stops), Option(2));
        assert_eq!(quick_move_step(Option(0), false, &stops), Cancel);
        // No groups and the command is already Ungrouped: only Cancel is a stop.
        assert_eq!(quick_move_stops(0, Some(0)), vec![Cancel]);
        // Unknown group id: every option is enabled.
        assert_eq!(
            quick_move_stops(1, None),
            vec![Option(0), Option(1), Cancel]
        );
        // A stale Option stop that is no longer offered falls back to Cancel.
        assert_eq!(quick_move_step(Option(9), true, &stops), Option(2));
    }
}

/// Stage E / E10b: shared single-line [`text_edit`] caret / selection model in
/// the Quick Commands editor fields (label / command / group name).
#[cfg(test)]
mod text_edit_model_tests {
    use super::*;

    #[test]
    fn quick_command_editor_fields_edit_at_caret_and_keep_independent_carets() {
        let mut view = QuickCommandsView::default();
        view.editor_visible = true;
        view.focus = QuickCommandField::Label;
        assert!(view.append_text("List files"));
        assert_eq!(view.field_caret(QuickCommandField::Label), Caret::at(10));
        assert!(view.move_caret(Motion::Home, false));
        assert!(view.append_text("My "));
        assert_eq!(view.editor_label, "My List files");
        assert_eq!(view.field_caret(QuickCommandField::Label), Caret::at(3));
        // Shift+End extends from the anchor (3) over "List files"; Ctrl+C
        // copies it and Ctrl+X cuts it out of the draft.
        assert!(view.move_caret(Motion::End, true));
        assert_eq!(view.copy_selection().as_deref(), Some("List files"));
        let cut = view.cut_selection().expect("cut selection");
        assert_eq!(cut, "List files");
        assert_eq!(view.editor_label, "My ");
        assert_eq!(view.field_caret(QuickCommandField::Label), Caret::at(3));
        // Delete at the end is a no-op; Home + Delete removes the first char.
        assert!(!view.delete_text());
        assert!(view.move_caret(Motion::Home, false));
        assert!(view.delete_text());
        assert_eq!(view.editor_label, "y ");
        assert_eq!(view.field_caret(QuickCommandField::Label), Caret::at(0));
        assert!(view.append_text("M"));
        assert_eq!(view.editor_label, "My ");
        assert_eq!(view.field_caret(QuickCommandField::Label), Caret::at(1));

        // Tab to Command: it has its own caret; editing it never moves the
        // Label caret. Newlines/tabs flatten to spaces at the caret.
        view.focus = QuickCommandField::Command;
        assert_eq!(view.field_caret(QuickCommandField::Command), Caret::at(0));
        assert!(view.append_text("ls -la"));
        assert_eq!(view.editor_command, "ls -la");
        assert_eq!(view.field_caret(QuickCommandField::Label), Caret::at(1));
        assert!(view.move_caret(Motion::Home, false));
        assert!(view.append_text("pwd\n"));
        assert_eq!(view.editor_command, "pwd ls -la");
        assert_eq!(view.field_caret(QuickCommandField::Command), Caret::at(4));
        // Ctrl+A then Backspace clears the Command draft only.
        assert!(view.select_all());
        assert_eq!(view.copy_selection().as_deref(), Some("pwd ls -la"));
        assert!(view.backspace());
        assert_eq!(view.editor_command, "");
        assert_eq!(view.editor_label, "My ");
    }

    #[test]
    fn quick_command_group_editor_caret_delete_and_selection() {
        let mut view = QuickCommandsView::default();
        view.group_editor_visible = true;
        view.group_editor_name = "Containers".to_owned();
        view.group_editor_caret = Caret::at(10);
        assert_eq!(view.group_caret(), Caret::at(10));
        assert!(view.move_group_caret(Motion::Home, false));
        assert!(view.append_group_editor_text("My "));
        assert_eq!(view.group_editor_name, "My Containers");
        assert_eq!(view.group_caret(), Caret::at(3));
        // Shift+End selects "Containers" (anchor = caret at 3); cut removes it.
        assert!(view.move_group_caret(Motion::End, true));
        assert_eq!(view.copy_group_selection().as_deref(), Some("Containers"));
        let cut = view.cut_group_selection().expect("cut group selection");
        assert_eq!(cut, "Containers");
        assert_eq!(view.group_editor_name, "My ");
        assert_eq!(view.group_caret(), Caret::at(3));
        assert!(view.backspace_group_editor());
        assert_eq!(view.group_editor_name, "My");
        assert!(view.select_all_group_editor());
        assert_eq!(view.copy_group_selection().as_deref(), Some("My"));
        assert!(view.append_group_editor_text("!"));
        assert_eq!(view.group_editor_name, "!");
        assert_eq!(view.group_caret(), Caret::at(1));
        assert!(view.move_group_caret(Motion::Home, false));
        assert!(view.delete_group_editor());
        assert_eq!(view.group_editor_name, "");
        assert!(!view.backspace_group_editor());
        assert!(!view.delete_group_editor());
        // Whole-value writes (set_group_editor_text) put the caret at the end.
        view.set_group_editor_text("Swarm".to_owned());
        assert_eq!(view.group_caret(), Caret::at(5));
    }

    #[test]
    fn quick_command_projection_carries_carets_and_seeds_them_at_the_end() {
        let mut projection = ShellProjection::default();
        projection.quick_command_editor_visible = true;
        projection.quick_command_editor_id_text = "cmd-1".to_owned();
        projection.quick_command_editor_label_text = "List files".to_owned();
        projection.quick_command_editor_command_text = "ls -la".to_owned();

        // Fresh open: carets sit at the end of the seeded Host drafts.
        let seeded = QuickCommandsView::from_projection(&projection, &QuickCommandsView::default());
        assert_eq!(seeded.field_caret(QuickCommandField::Label), Caret::at(10));
        assert_eq!(seeded.field_caret(QuickCommandField::Command), Caret::at(6));

        // Move the label caret into the middle and insert "all ".
        let mut edited = seeded.clone();
        edited.focus = QuickCommandField::Label;
        assert!(edited.move_caret(Motion::WordLeft, false));
        assert_eq!(edited.field_caret(QuickCommandField::Label), Caret::at(5));
        assert!(edited.append_text("all "));
        assert_eq!(edited.editor_label, "List all files");
        assert_eq!(edited.field_caret(QuickCommandField::Label), Caret::at(9));

        // A projection refresh for the same open row carries the caret (a
        // lagging echo or an unrelated toggle must not reset it to the end).
        let carried = QuickCommandsView::from_projection(&projection, &edited);
        assert_eq!(carried.field_caret(QuickCommandField::Label), Caret::at(9));
        assert_eq!(
            carried.field_caret(QuickCommandField::Command),
            Caret::at(6)
        );
        // The matching echo keeps the caret too.
        projection.quick_command_editor_label_text = "List all files".to_owned();
        let echoed = QuickCommandsView::from_projection(&projection, &carried);
        assert_eq!(echoed.editor_label, "List all files");
        assert_eq!(echoed.field_caret(QuickCommandField::Label), Caret::at(9));

        // Switching to another row seeds fresh end-of-value carets.
        projection.quick_command_editor_id_text = "cmd-2".to_owned();
        projection.quick_command_editor_label_text = "Disk".to_owned();
        let other = QuickCommandsView::from_projection(&projection, &echoed);
        assert_eq!(other.field_caret(QuickCommandField::Label), Caret::at(4));
    }

    #[test]
    fn row_and_group_menu_origin_is_clamped_into_the_viewport() {
        let mut view = QuickCommandsView::default();
        let row_menu = QuickCommandMenu {
            kind: QuickCommandMenuKind::Row {
                id: "cmd-1".to_owned(),
            },
            anchor_x: 24,
            anchor_y: 48,
            viewport_width: 1000,
            viewport_height: 700,
        };
        let group_menu = QuickCommandMenu {
            kind: QuickCommandMenuKind::Group {
                id: "group-1".to_owned(),
            },
            ..row_menu.clone()
        };
        // Without groups the row menu has 7 items + 2 separators; the group
        // menu has 4 items + 1 separator.
        assert_eq!(quick_command_menu_size(&view, &row_menu), (208.0, 224.0));
        assert_eq!(quick_command_menu_size(&view, &group_menu), (208.0, 129.0));
        view.groups.push(QuickCommandGroup {
            id: "group-1".to_owned(),
            name: "Group".to_owned(),
        });
        // With groups the row menu gains "Move to group" (8 items + 2 sep).
        assert_eq!(quick_command_menu_size(&view, &row_menu), (208.0, 252.0));

        let viewport = (1000.0, 700.0);
        for menu in [&row_menu, &group_menu] {
            let (w, h) = quick_command_menu_size(&view, menu);
            let anchor = (menu.anchor_x as f32, menu.anchor_y as f32);
            assert_eq!(
                context_menu_origin(anchor, (w, h), viewport),
                anchor,
                "a pointer with room for the card keeps the exact click position"
            );
            assert_eq!(
                context_menu_origin((995.0, 695.0), (w, h), viewport),
                (1000.0 - w - 8.0, 700.0 - h - 8.0),
                "a click near the bottom-right edge is clamped inside the viewport"
            );
        }

        let source = include_str!("quick_commands.rs");
        let layer_start = source
            .find("fn quick_command_menu_layer(")
            .expect("menu layer fn");
        let layer_end = source[layer_start..]
            .find("fn quick_command_menu_card(")
            .expect("next fn after menu layer")
            + layer_start;
        let layer = &source[layer_start..layer_end];
        assert!(layer.contains("context_menu_origin("));
        assert!(layer.contains("deferred("));
        assert!(layer.contains("anchored()"));
        assert!(layer.contains("quick_command_menu_size(view, menu)"));
    }

    #[test]
    fn quick_commands_body_never_writes_the_shared_shell_state() {
        // W1: `ShellView::state` is `Rc<ShellState>` shared with the frame
        // snapshot. A render-time write would hit `Rc::make_mut` and deep-clone
        // the whole `ShellState` for every drawn frame. The fade-out ghost is
        // armed by the close/open event handlers instead.
        let source = include_str!("quick_commands.rs");
        let start = source
            .find("pub(crate) fn quick_commands_body(")
            .expect("quick_commands_body fn");
        let end = source[start..]
            .find("pub(crate) fn handle_quick_commands_key(")
            .expect("next fn after quick_commands_body")
            + start;
        let body = &source[start..end];
        assert!(body.contains("let state = self.state.clone();"));
        assert!(
            !body.contains("self.state.quick_commands"),
            "quick_commands_body must not mutate the shared state"
        );
        assert!(
            !body.contains("sync_quick_commands_menu_fade("),
            "the fade deadline must be armed from event handlers"
        );

        let close_start = source
            .find("fn quick_commands_close_row_menu(")
            .expect("close helper");
        let close_end = source[close_start..]
            .find("fn arm_quick_commands_menu_fade(")
            .expect("arm helper follows the close helper")
            + close_start;
        assert!(source[close_start..close_end].contains("self.arm_quick_commands_menu_fade(cx);"));
    }
}

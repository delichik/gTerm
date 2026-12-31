//! Host-backed Quick Commands: persisted CRUD (commands and groups),
//! editor/delete/move dialog state, and running a stored command into the
//! active terminal.
//!
//! The persisted rows live inline in `config.toml` as `[[quick_commands]]`
//! (`yshell_config::QuickCommandProfile`) and groups as
//! `[[quick_command_groups]]` (`yshell_config::QuickCommandGroupProfile`);
//! each row carries an optional `group_id` (empty = ungrouped, which is how
//! legacy flat configs load). The Host is the only writer:
//! every add/edit/delete/reorder saves the whole config document first and
//! only then updates the projection, so a persistence failure never leaves a
//! fake success behind. Running a row writes its `command` text through the
//! existing active-terminal input path ([`AppRuntime::send_active_terminal_input`]).
//!
//! The editor and delete-confirm dialogs are **Host-projected state**:
//! `quick_command_editor_*` / `quick_command_delete_*`. The Shell only holds a
//! local echo draft for typing latency; the Host re-validates the full
//! submitted label + command on Save and owns the inline error.
//!
//! Group management mirrors the command dialogs: `quick_command_group_editor_*`
//! (add/rename), `quick_command_group_delete_*` (delete confirmation; commands
//! in the group are kept and become ungrouped) and `quick_command_move_*`
//! (move a command to another group). Group order = persisted order; command
//! order inside a group = persisted global row order restricted to the group,
//! so `move_quick_command` swaps with the nearest neighbour in the same
//! section (ungrouped rows or one group) and legacy flat lists keep their
//! exact global reorder semantics.

use serde::{Deserialize, Serialize};

use super::*;

/// Maximum quick-command label length (Unicode scalar values).
pub(crate) const QUICK_COMMAND_LABEL_MAX_CHARS: usize =
    yshell_config::QUICK_COMMAND_LABEL_MAX_CHARS;
/// Maximum quick-command text length (Unicode scalar values).
pub(crate) const QUICK_COMMAND_COMMAND_MAX_CHARS: usize =
    yshell_config::QUICK_COMMAND_COMMAND_MAX_CHARS;
/// Maximum quick-command group name length (Unicode scalar values).
pub(crate) const QUICK_COMMAND_GROUP_NAME_MAX_CHARS: usize =
    yshell_config::QUICK_COMMAND_GROUP_NAME_MAX_CHARS;
/// Maximum number of quick-command groups.
pub(crate) const QUICK_COMMAND_GROUPS_MAX: usize = yshell_config::QUICK_COMMAND_GROUPS_MAX;

/// One Quick Command group projected to the Shell (`quick_command_groups`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickCommandGroupData {
    pub id: String,
    pub name: String,
}

/// One Quick Command row projected to the Shell. Field names match the
/// persisted `[[quick_commands]]` entries and the wire struct.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuickCommandRowData {
    pub id: String,
    pub label: String,
    pub command: String,
    /// Owning group id; empty = ungrouped.
    #[serde(default)]
    pub group_id: String,
}

/// Host-owned state of the add/edit dialog (`quick_command_editor_*`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct QuickCommandEditorState {
    /// `None` when adding a new row; `Some(id)` when editing an existing row.
    pub id: Option<String>,
    pub label: String,
    pub command: String,
    /// Group seeded for a new row (from a group header's Add) or the row's
    /// current group when editing; empty = ungrouped.
    pub group_id: String,
    pub error_text: String,
}

/// Host-owned state of the delete confirmation (`quick_command_delete_*`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct QuickCommandDeleteState {
    pub id: String,
    pub label: String,
}

/// Host-owned state of the add/rename group dialog
/// (`quick_command_group_editor_*`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct QuickCommandGroupEditorState {
    /// `None` when adding a new group; `Some(id)` when renaming.
    pub id: Option<String>,
    pub name: String,
    pub error_text: String,
}

/// Host-owned state of the group delete confirmation
/// (`quick_command_group_delete_*`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct QuickCommandGroupDeleteState {
    pub id: String,
    pub name: String,
    /// Number of commands that will be kept and moved to Ungrouped.
    pub command_count: usize,
}

/// Host-owned state of the move-command-to-group picker
/// (`quick_command_move_*`). The picker renders the Host's group list plus
/// Ungrouped; committing sends the target group id (empty = Ungrouped).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct QuickCommandMoveState {
    pub command_id: String,
    pub label: String,
}

/// Transient Quick Commands dialog state stored on [`AppRuntime`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct QuickCommandsState {
    pub editor: Option<QuickCommandEditorState>,
    pub delete: Option<QuickCommandDeleteState>,
    pub group_editor: Option<QuickCommandGroupEditorState>,
    pub group_delete: Option<QuickCommandGroupDeleteState>,
    pub move_picker: Option<QuickCommandMoveState>,
}

/// Validates and normalizes the submitted label + command.
fn validate_quick_command(label: &str, command: &str) -> Result<(String, String), &'static str> {
    let label = label.trim();
    let command = command.trim();
    if label.is_empty() {
        return Err("A quick command name is required.");
    }
    if label.chars().any(|ch| ch == '\n' || ch == '\r') {
        return Err("The quick command name must be a single line.");
    }
    if label.chars().count() > QUICK_COMMAND_LABEL_MAX_CHARS {
        return Err("The quick command name is too long (maximum 80 characters).");
    }
    if command.is_empty() {
        return Err("A command is required.");
    }
    if command.chars().any(|ch| ch == '\n' || ch == '\r') {
        return Err("The command must be a single line.");
    }
    if command.chars().count() > QUICK_COMMAND_COMMAND_MAX_CHARS {
        return Err("The command is too long (maximum 4096 characters).");
    }
    Ok((label.to_owned(), command.to_owned()))
}

/// Validates and normalizes a submitted group name (single line, non-empty,
/// within the label limit).
fn validate_quick_command_group_name(name: &str) -> Result<String, &'static str> {
    let name = name.trim();
    if name.is_empty() {
        return Err("A group name is required.");
    }
    if name.chars().any(|ch| ch == '\n' || ch == '\r') {
        return Err("The group name must be a single line.");
    }
    if name.chars().count() > QUICK_COMMAND_GROUP_NAME_MAX_CHARS {
        return Err("The group name is too long (maximum 80 characters).");
    }
    Ok(name.to_owned())
}

/// True when another stored group already uses `name` (case-insensitive).
/// `exclude_id` is the group being renamed, so keeping its own name is fine.
fn quick_command_group_name_taken(
    groups: &[yshell_config::QuickCommandGroupProfile],
    name: &str,
    exclude_id: Option<&str>,
) -> bool {
    groups.iter().any(|group| {
        !exclude_id.is_some_and(|id| id == group.id) && group.name.eq_ignore_ascii_case(name)
    })
}

/// Splits a label that already carries a generated copy suffix so duplicating
/// a copy increments the number instead of stacking `Copy Copy`:
/// `List files` → (`List files`, 1); `List files Copy` → (`List files`, 2);
/// `List files Copy 2` → (`List files`, 3).
fn split_quick_command_copy_suffix(label: &str) -> (String, u32) {
    if let Some(stem) = label.strip_suffix(" Copy") {
        if !stem.trim().is_empty() {
            return (stem.to_owned(), 2);
        }
    }
    if let Some(index) = label.rfind(" Copy ") {
        let tail = &label[index + " Copy ".len()..];
        let stem = &label[..index];
        if !stem.trim().is_empty() && !tail.is_empty() && tail.chars().all(|ch| ch.is_ascii_digit())
        {
            if let Ok(number) = tail.parse::<u32>() {
                return (stem.to_owned(), number.saturating_add(1).max(2));
            }
        }
    }
    (label.to_owned(), 1)
}

/// Sibling-unique label for a duplicated quick command: `<label> Copy`, then
/// `<label> Copy 2`, ... compared case-insensitively against the stored rows
/// and capped at the Host label limit (the source stem is truncated first so
/// the suffix always survives and the result still passes
/// [`validate_quick_command`]). Duplicating an existing copy increments its
/// number (`List files Copy` → `List files Copy 2`).
fn duplicate_quick_command_label(
    rows: &[yshell_config::QuickCommandProfile],
    source_label: &str,
) -> String {
    let (stem_source, first_attempt) = split_quick_command_copy_suffix(source_label);
    let mut attempt: u32 = first_attempt;
    loop {
        let suffix = if attempt == 1 {
            " Copy".to_owned()
        } else {
            format!(" Copy {attempt}")
        };
        let max_stem = QUICK_COMMAND_LABEL_MAX_CHARS.saturating_sub(suffix.chars().count());
        let stem: String = stem_source.chars().take(max_stem).collect();
        let candidate = format!("{}{}", stem.trim_end(), suffix);
        if !rows
            .iter()
            .any(|entry| entry.label.eq_ignore_ascii_case(&candidate))
        {
            return candidate;
        }
        if attempt == u32::MAX {
            // Unreachable in practice; stop instead of looping forever.
            return candidate;
        }
        attempt += 1;
    }
}

impl AppRuntime {
    /// Projected Quick Command rows in persisted order.
    pub(crate) fn quick_command_rows(&self) -> Vec<QuickCommandRowData> {
        self.config_document
            .quick_commands
            .iter()
            .map(|row| QuickCommandRowData {
                id: row.id.clone(),
                label: row.label.clone(),
                command: row.command.clone(),
                group_id: row.group_id.clone(),
            })
            .collect()
    }

    /// Projected Quick Command groups in display order.
    pub(crate) fn quick_command_groups(&self) -> Vec<QuickCommandGroupData> {
        self.config_document
            .quick_command_groups
            .iter()
            .map(|group| QuickCommandGroupData {
                id: group.id.clone(),
                name: group.name.clone(),
            })
            .collect()
    }

    /// Whether a Quick Command can run into the focused terminal right now
    /// (a focused terminal session exists and is `connected`).
    pub(crate) fn quick_command_run_enabled(&self) -> bool {
        self.quick_command_session()
            .is_some_and(|session| session.state == yshell_core::SessionState::Connected)
    }

    /// The focused terminal session unless its tab is showing a fallback local
    /// shell after a dropped remote connection. A fallback shell must never
    /// receive Quick Command input: it stands for a disconnected remote tab.
    fn quick_command_session(&self) -> Option<&crate::session_runtime::SessionRuntime> {
        let session = self.focus_terminal_runtime()?;
        let session_key = session.session_id().as_str();
        let fallback = self
            .tabs
            .iter()
            .find(|tab| tab.session_id() == Some(session_key))
            .is_some_and(|tab| tab.local_shell_fallback);
        (!fallback).then_some(session)
    }

    /// Replaces the projected editor with an inline error and keeps it open.
    fn fail_quick_command_editor(
        &mut self,
        id: Option<String>,
        label: &str,
        command: &str,
        error_text: String,
    ) -> AppProjection {
        // Keep the group seeded when the dialog opened (Add from a group
        // header), or the edited row's group, across validation failures.
        let group_id = self
            .quick_commands
            .editor
            .as_ref()
            .map(|editor| editor.group_id.clone())
            .unwrap_or_default();
        self.quick_commands.editor = Some(QuickCommandEditorState {
            id,
            label: label.to_owned(),
            command: command.to_owned(),
            group_id,
            error_text,
        });
        self.projection()
    }

    /// Closes every Quick Commands dialog (editor, delete confirm, group
    /// editor/delete, move picker) except the one the caller is about to open.
    fn close_quick_command_dialogs(&mut self) {
        self.quick_commands.editor = None;
        self.quick_commands.delete = None;
        self.quick_commands.group_editor = None;
        self.quick_commands.group_delete = None;
        self.quick_commands.move_picker = None;
    }

    /// Opens the add dialog with an empty label + command.
    pub fn open_quick_command_editor(&mut self) -> AppProjection {
        self.close_quick_command_dialogs();
        self.quick_commands.editor = Some(QuickCommandEditorState {
            id: None,
            label: String::new(),
            command: String::new(),
            group_id: String::new(),
            error_text: String::new(),
        });
        self.projection()
    }

    /// Opens the add dialog seeded for a specific group (a group header's Add
    /// button). An empty `group_id` seeds Ungrouped; an unknown non-empty id
    /// reports an honest status and never opens a phantom editor.
    pub fn open_quick_command_editor_in_group(&mut self, group_id: &str) -> AppProjection {
        let group_id = group_id.trim();
        if !group_id.is_empty()
            && !self
                .config_document
                .quick_command_groups
                .iter()
                .any(|group| group.id == group_id)
        {
            self.set_status_kind(
                "quick-command-group-missing",
                "Quick command group not found.".to_owned(),
                group_id.to_owned(),
                String::new(),
            );
            return self.projection();
        }
        self.close_quick_command_dialogs();
        self.quick_commands.editor = Some(QuickCommandEditorState {
            id: None,
            label: String::new(),
            command: String::new(),
            group_id: group_id.to_owned(),
            error_text: String::new(),
        });
        self.projection()
    }

    /// Opens the edit dialog seeded from one stored row. Unknown ids surface an
    /// honest status and never open a phantom editor.
    pub fn edit_quick_command(&mut self, id: &str) -> AppProjection {
        let row = self
            .config_document
            .quick_commands
            .iter()
            .find(|entry| entry.id == id)
            .cloned();
        match row {
            Some(row) => {
                self.close_quick_command_dialogs();
                self.quick_commands.editor = Some(QuickCommandEditorState {
                    id: Some(row.id),
                    label: row.label,
                    command: row.command,
                    group_id: row.group_id,
                    error_text: String::new(),
                });
            }
            None => {
                self.set_status_kind(
                    "quick-command-missing",
                    "Quick command not found.".to_owned(),
                    id.to_owned(),
                    String::new(),
                );
            }
        }
        self.projection()
    }

    /// Duplicates one stored row: inserts a copy directly after the source
    /// with a new opaque id, a sibling-unique label (`<label> Copy`,
    /// `<label> Copy 2`, ...) and the same single-line command in the same
    /// group, then persists
    /// the whole config document. A persistence failure restores the old rows
    /// (no phantom copy, no success status); unknown ids report an honest
    /// status and change nothing. Copies are ordinary rows: editable,
    /// reorderable, runnable and deletable through the normal Host paths.
    pub fn duplicate_quick_command(&mut self, id: &str) -> AppProjection {
        let Some(index) = self
            .config_document
            .quick_commands
            .iter()
            .position(|entry| entry.id == id)
        else {
            self.set_status_kind(
                "quick-command-missing",
                "Quick command not found.".to_owned(),
                id.to_owned(),
                String::new(),
            );
            return self.projection();
        };
        let source = self.config_document.quick_commands[index].clone();
        let new_id = yshell_config::generate_opaque_id("quick-command");
        let label =
            duplicate_quick_command_label(&self.config_document.quick_commands, &source.label);
        let duplicate = yshell_config::QuickCommandProfile {
            id: new_id.clone(),
            label: label.clone(),
            command: source.command.clone(),
            group_id: source.group_id.clone(),
        };
        let previous_rows = self.config_document.quick_commands.clone();
        self.config_document
            .quick_commands
            .insert(index + 1, duplicate);
        if let Err(error) = self.config_store.save(&self.config_document) {
            self.config_document.quick_commands = previous_rows;
            let detail = error.to_string();
            self.set_status_kind(
                "quick-command-persist-failed",
                format!(
                    "Failed to duplicate quick command `{}`: {detail}",
                    source.label
                ),
                source.label.clone(),
                detail,
            );
            return self.projection();
        }
        self.close_quick_command_dialogs();
        self.set_status_kind(
            "quick-command-duplicated",
            format!("Duplicated quick command `{}` as `{label}`.", source.label),
            label,
            new_id,
        );
        self.projection()
    }

    /// Updates one editor field (`label` / `command`). Any previous inline
    /// validation error is cleared as soon as the user changes the input.
    pub fn update_quick_command_editor_field(&mut self, field: &str, value: &str) -> AppProjection {
        if let Some(editor) = self.quick_commands.editor.as_mut() {
            match field {
                "label" => {
                    editor.label = value.to_owned();
                    editor.error_text.clear();
                }
                "command" => {
                    editor.command = value.to_owned();
                    editor.error_text.clear();
                }
                _ => {}
            }
        }
        self.projection()
    }

    /// Closes the add/edit dialog without changing any stored row.
    pub fn quick_command_editor_cancel(&mut self) -> AppProjection {
        self.quick_commands.editor = None;
        self.projection()
    }

    /// Validates and persists the submitted row.
    ///
    /// `id` empty means "add a new row"; a non-empty id must name an existing
    /// row (stale ids fail honestly). Validation and persistence errors keep
    /// the editor open with `quick_command_editor_error_text`; no row, status
    /// success or config change is produced in that case.
    pub fn save_quick_command(&mut self, id: &str, label: &str, command: &str) -> AppProjection {
        let id = id.trim();
        let existing_index = if id.is_empty() {
            None
        } else {
            self.config_document
                .quick_commands
                .iter()
                .position(|entry| entry.id == id)
        };
        if !id.is_empty() && existing_index.is_none() {
            return self.fail_quick_command_editor(
                Some(id.to_owned()),
                label,
                command,
                "This quick command no longer exists.".to_owned(),
            );
        }
        let (clean_label, clean_command) = match validate_quick_command(label, command) {
            Ok(values) => values,
            Err(message) => {
                let editor_id = if id.is_empty() {
                    None
                } else {
                    Some(id.to_owned())
                };
                return self.fail_quick_command_editor(
                    editor_id,
                    label,
                    command,
                    message.to_owned(),
                );
            }
        };
        let previous_rows = self.config_document.quick_commands.clone();
        // Keep the group chosen when the dialog opened (Add from a group
        // header) or the edited row's group; a group that disappeared in the
        // meantime falls back to Ungrouped. With no open dialog (direct Host
        // call), an edit keeps the row's stored group and an add is ungrouped.
        let desired_group = match self.quick_commands.editor.as_ref() {
            Some(editor) => editor.group_id.clone(),
            None => existing_index
                .map(|index| self.config_document.quick_commands[index].group_id.clone())
                .unwrap_or_default(),
        };
        let group_id = if desired_group.is_empty()
            || self
                .config_document
                .quick_command_groups
                .iter()
                .any(|group| group.id == desired_group)
        {
            desired_group
        } else {
            String::new()
        };
        let (status_kind, status_text) = if let Some(index) = existing_index {
            let row = &mut self.config_document.quick_commands[index];
            row.label = clean_label.clone();
            row.command = clean_command.clone();
            row.group_id = group_id;
            (
                "quick-command-updated",
                format!("Updated quick command `{clean_label}`."),
            )
        } else {
            self.config_document
                .quick_commands
                .push(yshell_config::QuickCommandProfile {
                    id: yshell_config::generate_opaque_id("quick-command"),
                    label: clean_label.clone(),
                    command: clean_command.clone(),
                    group_id,
                });
            (
                "quick-command-saved",
                format!("Saved quick command `{clean_label}`."),
            )
        };
        if let Err(error) = self.config_store.save(&self.config_document) {
            self.config_document.quick_commands = previous_rows;
            let detail = error.to_string();
            let error_text = format!("Failed to save quick commands: {detail}");
            self.set_status_kind(
                "quick-command-persist-failed",
                error_text.clone(),
                clean_label.clone(),
                detail,
            );
            let editor_id = if id.is_empty() {
                None
            } else {
                Some(id.to_owned())
            };
            return self.fail_quick_command_editor(editor_id, label, command, error_text);
        }
        self.close_quick_command_dialogs();
        self.set_status_kind(status_kind, status_text, clean_label, String::new());
        self.projection()
    }

    /// Opens the destructive delete confirmation for one stored row.
    pub fn quick_command_request_delete(&mut self, id: &str) -> AppProjection {
        let row = self
            .config_document
            .quick_commands
            .iter()
            .find(|entry| entry.id == id)
            .cloned();
        match row {
            Some(row) => {
                self.close_quick_command_dialogs();
                self.quick_commands.delete = Some(QuickCommandDeleteState {
                    id: row.id,
                    label: row.label,
                });
            }
            None => {
                self.set_status_kind(
                    "quick-command-missing",
                    "Quick command not found.".to_owned(),
                    id.to_owned(),
                    String::new(),
                );
            }
        }
        self.projection()
    }

    /// Closes the delete confirmation without deleting anything.
    pub fn quick_command_cancel_delete(&mut self) -> AppProjection {
        self.quick_commands.delete = None;
        self.projection()
    }

    /// Deletes the pending row and persists the config. A persistence failure
    /// restores the row, keeps the confirmation open, and reports the error.
    pub fn quick_command_confirm_delete(&mut self) -> AppProjection {
        let Some(pending) = self.quick_commands.delete.clone() else {
            return self.projection();
        };
        let previous_rows = self.config_document.quick_commands.clone();
        let before = self.config_document.quick_commands.len();
        self.config_document
            .quick_commands
            .retain(|entry| entry.id != pending.id);
        if self.config_document.quick_commands.len() == before {
            self.quick_commands.delete = None;
            self.set_status_kind(
                "quick-command-missing",
                "Quick command not found.".to_owned(),
                pending.id,
                String::new(),
            );
            return self.projection();
        }
        if let Err(error) = self.config_store.save(&self.config_document) {
            self.config_document.quick_commands = previous_rows;
            let detail = error.to_string();
            self.set_status_kind(
                "quick-command-persist-failed",
                format!(
                    "Failed to delete quick command `{}`: {detail}",
                    pending.label
                ),
                pending.label.clone(),
                detail,
            );
            return self.projection();
        }
        self.close_quick_command_dialogs();
        self.set_status_kind(
            "quick-command-deleted",
            format!("Deleted quick command `{}`.", pending.label),
            pending.label,
            String::new(),
        );
        self.projection()
    }

    /// Moves one row by `delta` positions (`-1` up / `+1` down) within its own
    /// section (its group, or the Ungrouped section), clamped to the section
    /// bounds, and persists the new order. With no groups every row is in one
    /// section, so the legacy flat reorder semantics are unchanged.
    /// Persistence failure restores the old order.
    pub fn move_quick_command(&mut self, id: &str, delta: i32) -> AppProjection {
        let Some(index) = self
            .config_document
            .quick_commands
            .iter()
            .position(|entry| entry.id == id)
        else {
            self.set_status_kind(
                "quick-command-missing",
                "Quick command not found.".to_owned(),
                id.to_owned(),
                String::new(),
            );
            return self.projection();
        };
        if delta == 0 {
            return self.projection();
        }
        // Rows of the same section (same `group_id`, empty = Ungrouped) in
        // persisted order. Groups render section-by-section, so a move never
        // jumps over a row belonging to another group.
        let group_id = self.config_document.quick_commands[index].group_id.clone();
        let section: Vec<usize> = self
            .config_document
            .quick_commands
            .iter()
            .enumerate()
            .filter(|(_, entry)| entry.group_id == group_id)
            .map(|(row_index, _)| row_index)
            .collect();
        let Some(position) = section.iter().position(|&row_index| row_index == index) else {
            return self.projection();
        };
        if section.len() <= 1 {
            return self.projection();
        }
        let target_position = if delta < 0 {
            position.saturating_sub(delta.unsigned_abs() as usize)
        } else {
            position
                .saturating_add(delta as usize)
                .min(section.len() - 1)
        };
        if target_position == position {
            return self.projection();
        }
        let target = section[target_position];
        let previous_rows = self.config_document.quick_commands.clone();
        self.config_document.quick_commands.swap(index, target);
        let label = self.config_document.quick_commands[target].label.clone();
        if let Err(error) = self.config_store.save(&self.config_document) {
            self.config_document.quick_commands = previous_rows;
            let detail = error.to_string();
            self.set_status_kind(
                "quick-command-persist-failed",
                format!("Failed to reorder quick commands: {detail}"),
                label,
                detail,
            );
            return self.projection();
        }
        self.set_status_kind(
            "quick-command-reordered",
            format!("Moved quick command `{label}`."),
            label,
            String::new(),
        );
        self.projection()
    }

    /// Replaces the projected group editor with the given inline error and
    /// keeps it open (same contract as [`Self::fail_quick_command_editor`]).
    fn fail_quick_command_group_editor(
        &mut self,
        id: Option<String>,
        name: &str,
        error_text: String,
    ) -> AppProjection {
        self.quick_commands.group_editor = Some(QuickCommandGroupEditorState {
            id,
            name: name.to_owned(),
            error_text,
        });
        self.projection()
    }

    /// Opens the add-group dialog with an empty name.
    pub fn open_quick_command_group_editor(&mut self) -> AppProjection {
        self.close_quick_command_dialogs();
        self.quick_commands.group_editor = Some(QuickCommandGroupEditorState {
            id: None,
            name: String::new(),
            error_text: String::new(),
        });
        self.projection()
    }

    /// Opens the rename dialog seeded from one stored group. Unknown ids
    /// surface an honest status and never open a phantom editor.
    pub fn edit_quick_command_group(&mut self, id: &str) -> AppProjection {
        let group = self
            .config_document
            .quick_command_groups
            .iter()
            .find(|group| group.id == id)
            .cloned();
        match group {
            Some(group) => {
                self.close_quick_command_dialogs();
                self.quick_commands.group_editor = Some(QuickCommandGroupEditorState {
                    id: Some(group.id),
                    name: group.name,
                    error_text: String::new(),
                });
            }
            None => {
                self.set_status_kind(
                    "quick-command-group-missing",
                    "Quick command group not found.".to_owned(),
                    id.to_owned(),
                    String::new(),
                );
            }
        }
        self.projection()
    }

    /// Updates the group editor's `name` field; clears any previous inline
    /// validation error as soon as the user changes the input.
    pub fn update_quick_command_group_editor_field(
        &mut self,
        field: &str,
        value: &str,
    ) -> AppProjection {
        if let Some(editor) = self.quick_commands.group_editor.as_mut() {
            if field == "name" {
                editor.name = value.to_owned();
                editor.error_text.clear();
            }
        }
        self.projection()
    }

    /// Closes the add/rename group dialog without changing any stored group.
    pub fn quick_command_group_editor_cancel(&mut self) -> AppProjection {
        self.quick_commands.group_editor = None;
        self.projection()
    }

    /// Validates and persists one group add/rename.
    ///
    /// `id` empty means "add a new group"; a non-empty id must name an
    /// existing group (stale ids fail honestly). Blank/multi-line/over-long
    /// names, duplicate names (case-insensitive) and adding beyond
    /// [`QUICK_COMMAND_GROUPS_MAX`] keep the editor open with the Host's
    /// inline error and change nothing. A persistence failure restores the
    /// previous group list and keeps the editor open with the error text.
    pub fn save_quick_command_group(&mut self, id: &str, name: &str) -> AppProjection {
        let id = id.trim();
        let existing_index = if id.is_empty() {
            None
        } else {
            self.config_document
                .quick_command_groups
                .iter()
                .position(|group| group.id == id)
        };
        if !id.is_empty() && existing_index.is_none() {
            return self.fail_quick_command_group_editor(
                Some(id.to_owned()),
                name,
                "This group no longer exists.".to_owned(),
            );
        }
        let editor_id = if id.is_empty() {
            None
        } else {
            Some(id.to_owned())
        };
        let clean_name = match validate_quick_command_group_name(name) {
            Ok(name) => name,
            Err(message) => {
                return self.fail_quick_command_group_editor(editor_id, name, message.to_owned());
            }
        };
        if quick_command_group_name_taken(
            &self.config_document.quick_command_groups,
            &clean_name,
            if id.is_empty() { None } else { Some(id) },
        ) {
            return self.fail_quick_command_group_editor(
                editor_id,
                name,
                "A group with this name already exists.".to_owned(),
            );
        }
        if existing_index.is_none()
            && self.config_document.quick_command_groups.len() >= QUICK_COMMAND_GROUPS_MAX
        {
            return self.fail_quick_command_group_editor(
                None,
                name,
                format!("At most {QUICK_COMMAND_GROUPS_MAX} groups are allowed."),
            );
        }
        let previous_groups = self.config_document.quick_command_groups.clone();
        let (status_kind, status_text, param_1, param_2) = if let Some(index) = existing_index {
            let old_name = self.config_document.quick_command_groups[index]
                .name
                .clone();
            self.config_document.quick_command_groups[index].name = clean_name.clone();
            (
                "quick-command-group-updated",
                format!("Renamed group `{old_name}` to `{clean_name}`."),
                clean_name.clone(),
                old_name,
            )
        } else {
            self.config_document.quick_command_groups.push(
                yshell_config::QuickCommandGroupProfile {
                    id: yshell_config::generate_opaque_id("quick-command-group"),
                    name: clean_name.clone(),
                },
            );
            (
                "quick-command-group-saved",
                format!("Saved group `{clean_name}`."),
                clean_name.clone(),
                String::new(),
            )
        };
        if let Err(error) = self.config_store.save(&self.config_document) {
            self.config_document.quick_command_groups = previous_groups;
            let detail = error.to_string();
            let error_text = format!("Failed to save quick command groups: {detail}");
            self.set_status_kind(
                "quick-command-group-persist-failed",
                format!("Could not save quick command groups: {detail}"),
                clean_name.clone(),
                detail.clone(),
            );
            return self.fail_quick_command_group_editor(editor_id, name, error_text);
        }
        self.close_quick_command_dialogs();
        self.set_status_kind(status_kind, status_text, param_1, param_2);
        self.projection()
    }

    /// Moves one group by `delta` positions (`-1` up / `+1` down) in the
    /// persisted group order, clamped to bounds, and persists. Failure restores
    /// the previous order.
    pub fn move_quick_command_group(&mut self, id: &str, delta: i32) -> AppProjection {
        let Some(index) = self
            .config_document
            .quick_command_groups
            .iter()
            .position(|group| group.id == id)
        else {
            self.set_status_kind(
                "quick-command-group-missing",
                "Quick command group not found.".to_owned(),
                id.to_owned(),
                String::new(),
            );
            return self.projection();
        };
        if delta == 0 {
            return self.projection();
        }
        let len = self.config_document.quick_command_groups.len();
        if len <= 1 {
            return self.projection();
        }
        let target = if delta < 0 {
            index.saturating_sub(delta.unsigned_abs() as usize)
        } else {
            index.saturating_add(delta as usize).min(len - 1)
        };
        if target == index {
            return self.projection();
        }
        let previous_groups = self.config_document.quick_command_groups.clone();
        self.config_document
            .quick_command_groups
            .swap(index, target);
        let name = self.config_document.quick_command_groups[target]
            .name
            .clone();
        if let Err(error) = self.config_store.save(&self.config_document) {
            self.config_document.quick_command_groups = previous_groups;
            let detail = error.to_string();
            self.set_status_kind(
                "quick-command-group-persist-failed",
                format!("Could not save quick command groups: {detail}"),
                name,
                detail.clone(),
            );
            return self.projection();
        }
        self.set_status_kind(
            "quick-command-group-reordered",
            format!("Moved group `{name}`."),
            name,
            String::new(),
        );
        self.projection()
    }

    /// Opens the destructive delete confirmation for one stored group. The
    /// pending state records how many commands will be kept and moved to
    /// Ungrouped (no command is deleted with its group).
    pub fn quick_command_group_request_delete(&mut self, id: &str) -> AppProjection {
        let group = self
            .config_document
            .quick_command_groups
            .iter()
            .find(|group| group.id == id)
            .cloned();
        match group {
            Some(group) => {
                let command_count = self
                    .config_document
                    .quick_commands
                    .iter()
                    .filter(|row| row.group_id == group.id)
                    .count();
                self.close_quick_command_dialogs();
                self.quick_commands.group_delete = Some(QuickCommandGroupDeleteState {
                    id: group.id,
                    name: group.name,
                    command_count,
                });
            }
            None => {
                self.set_status_kind(
                    "quick-command-group-missing",
                    "Quick command group not found.".to_owned(),
                    id.to_owned(),
                    String::new(),
                );
            }
        }
        self.projection()
    }

    /// Closes the group delete confirmation without deleting anything.
    pub fn quick_command_group_cancel_delete(&mut self) -> AppProjection {
        self.quick_commands.group_delete = None;
        self.projection()
    }

    /// Deletes the pending group and persists the config. Commands assigned to
    /// the group are **kept** and become ungrouped (the confirmation states
    /// this explicitly). A persistence failure restores both the group list
    /// and every command's group association, keeps the confirmation open and
    /// reports the error.
    pub fn quick_command_group_confirm_delete(&mut self) -> AppProjection {
        let Some(pending) = self.quick_commands.group_delete.clone() else {
            return self.projection();
        };
        let Some(index) = self
            .config_document
            .quick_command_groups
            .iter()
            .position(|group| group.id == pending.id)
        else {
            self.quick_commands.group_delete = None;
            self.set_status_kind(
                "quick-command-group-missing",
                "Quick command group not found.".to_owned(),
                pending.id,
                String::new(),
            );
            return self.projection();
        };
        let previous_groups = self.config_document.quick_command_groups.clone();
        let previous_rows = self.config_document.quick_commands.clone();
        self.config_document.quick_command_groups.remove(index);
        let mut moved = 0usize;
        for row in &mut self.config_document.quick_commands {
            if row.group_id == pending.id {
                row.group_id.clear();
                moved += 1;
            }
        }
        if let Err(error) = self.config_store.save(&self.config_document) {
            self.config_document.quick_command_groups = previous_groups;
            self.config_document.quick_commands = previous_rows;
            let detail = error.to_string();
            self.set_status_kind(
                "quick-command-group-persist-failed",
                format!("Could not save quick command groups: {detail}"),
                pending.name.clone(),
                detail.clone(),
            );
            return self.projection();
        }
        self.close_quick_command_dialogs();
        self.set_status_kind(
            "quick-command-group-deleted",
            format!(
                "Deleted group `{}`. {moved} quick command(s) moved to Ungrouped.",
                pending.name
            ),
            pending.name,
            moved.to_string(),
        );
        self.projection()
    }

    /// Opens the Host-projected picker for moving one command to another
    /// group (Ungrouped + the projected group list). Unknown command ids
    /// report an honest status and never open a phantom picker.
    pub fn open_quick_command_move_picker(&mut self, command_id: &str) -> AppProjection {
        let row = self
            .config_document
            .quick_commands
            .iter()
            .find(|entry| entry.id == command_id)
            .cloned();
        match row {
            Some(row) => {
                self.close_quick_command_dialogs();
                self.quick_commands.move_picker = Some(QuickCommandMoveState {
                    command_id: row.id,
                    label: row.label,
                });
            }
            None => {
                self.set_status_kind(
                    "quick-command-missing",
                    "Quick command not found.".to_owned(),
                    command_id.to_owned(),
                    String::new(),
                );
            }
        }
        self.projection()
    }

    /// Closes the move picker without changing any command's group.
    pub fn quick_command_move_cancel(&mut self) -> AppProjection {
        self.quick_commands.move_picker = None;
        self.projection()
    }

    /// Commits the move picker's pending command to `group_id` (empty =
    /// Ungrouped). On success the picker closes; an unknown target group or a
    /// vanished command reports an honest status and leaves everything else
    /// unchanged.
    pub fn quick_command_confirm_move(&mut self, group_id: &str) -> AppProjection {
        let Some(pending) = self.quick_commands.move_picker.clone() else {
            return self.projection();
        };
        self.quick_command_move_to_group(&pending.command_id, group_id)
    }

    /// Moves one stored command into `group_id` (empty = Ungrouped) and
    /// persists the whole config document. The command is placed after the
    /// last command already in the target section, so it becomes the last row
    /// of that group's block while the relative order of every other row is
    /// preserved. A persistence failure restores the previous order and group
    /// associations (no phantom move, no success status). Moving a command to
    /// the group it already belongs to closes the picker, writes nothing and
    /// reports `quick-command-already-in-group`.
    pub fn quick_command_move_to_group(
        &mut self,
        command_id: &str,
        group_id: &str,
    ) -> AppProjection {
        let group_id = group_id.trim();
        let Some(index) = self
            .config_document
            .quick_commands
            .iter()
            .position(|entry| entry.id == command_id)
        else {
            self.set_status_kind(
                "quick-command-missing",
                "Quick command not found.".to_owned(),
                command_id.to_owned(),
                String::new(),
            );
            return self.projection();
        };
        let target_group_name = if group_id.is_empty() {
            None
        } else {
            match self
                .config_document
                .quick_command_groups
                .iter()
                .find(|group| group.id == group_id)
            {
                Some(group) => Some(group.name.clone()),
                None => {
                    self.set_status_kind(
                        "quick-command-group-missing",
                        "Quick command group not found.".to_owned(),
                        group_id.to_owned(),
                        String::new(),
                    );
                    return self.projection();
                }
            }
        };
        let label = self.config_document.quick_commands[index].label.clone();
        let current_group_id = self.config_document.quick_commands[index].group_id.clone();
        let group_label = target_group_name
            .clone()
            .unwrap_or_else(|| "Ungrouped".to_owned());
        if current_group_id == group_id {
            self.close_quick_command_dialogs();
            self.set_status_kind(
                "quick-command-already-in-group",
                format!("Quick command `{label}` is already in `{group_label}`."),
                label,
                group_label,
            );
            return self.projection();
        }
        let previous_rows = self.config_document.quick_commands.clone();
        let mut row = self.config_document.quick_commands.remove(index);
        row.group_id = group_id.to_owned();
        // Ungrouped renders first, so with no ungrouped rows yet the moved row
        // becomes the first ungrouped row; otherwise it follows the last one.
        // A real group's block ends after its last row, else at the end.
        let insert_at = if group_id.is_empty() {
            self.config_document
                .quick_commands
                .iter()
                .rposition(|entry| entry.group_id.is_empty())
                .map(|position| position + 1)
                .unwrap_or(0)
        } else {
            self.config_document
                .quick_commands
                .iter()
                .rposition(|entry| entry.group_id == group_id)
                .map(|position| position + 1)
                .unwrap_or(self.config_document.quick_commands.len())
        };
        self.config_document.quick_commands.insert(insert_at, row);
        if let Err(error) = self.config_store.save(&self.config_document) {
            self.config_document.quick_commands = previous_rows;
            let detail = error.to_string();
            self.set_status_kind(
                "quick-command-persist-failed",
                format!("Failed to move quick command `{label}`: {detail}"),
                label,
                detail,
            );
            return self.projection();
        }
        self.close_quick_command_dialogs();
        let (status_kind, status_text, param_2) = if group_id.is_empty() {
            (
                "quick-command-moved-to-ungrouped",
                format!("Moved quick command `{label}` to Ungrouped."),
                String::new(),
            )
        } else {
            (
                "quick-command-moved-to-group",
                format!("Moved quick command `{label}` to group `{group_label}`."),
                group_label,
            )
        };
        self.set_status_kind(status_kind, status_text, label, param_2);
        self.projection()
    }

    /// Runs one stored Quick Command in the active terminal.
    ///
    /// The command text is sent verbatim (a single trailing `\n` is appended so
    /// the shell executes it) through the existing active-terminal input path,
    /// so input sync / logging / MCP watermarks keep their normal semantics.
    /// No active or disconnected terminal is reported through the status bar
    /// and never claims a successful send.
    pub fn run_quick_command(&mut self, id: &str) -> AppProjection {
        let Some(row) = self
            .config_document
            .quick_commands
            .iter()
            .find(|entry| entry.id == id)
            .cloned()
        else {
            self.set_status_kind(
                "quick-command-missing",
                "Quick command not found.".to_owned(),
                id.to_owned(),
                String::new(),
            );
            return self.projection();
        };
        let Some(session) = self.focus_terminal_runtime() else {
            self.set_status_kind(
                "quick-command-no-active-terminal",
                "Open a connected terminal before running a quick command.".to_owned(),
                row.label,
                String::new(),
            );
            return self.projection();
        };
        let is_local_shell_fallback = self.quick_command_session().is_none();
        if is_local_shell_fallback || session.state != yshell_core::SessionState::Connected {
            self.set_status_kind(
                "quick-command-terminal-not-connected",
                format!(
                    "Connect the terminal before running quick command `{}`.",
                    row.label
                ),
                row.label,
                String::new(),
            );
            return self.projection();
        }
        let mut payload = row.command.clone();
        if !payload.ends_with('\n') {
            payload.push('\n');
        }
        match self.send_active_terminal_input(&payload) {
            Ok(_) => {
                self.set_status_kind(
                    "quick-command-sent",
                    format!("Ran quick command `{}`.", row.label),
                    row.label,
                    String::new(),
                );
                self.projection()
            }
            Err(error) => {
                let detail = error.to_string();
                self.set_status_kind(
                    "quick-command-run-failed",
                    format!("Failed to run quick command `{}`: {detail}", row.label),
                    row.label,
                    detail,
                );
                self.projection()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation_trims_and_rejects_empty_or_multiline_values() {
        assert_eq!(
            validate_quick_command("  List files ", "  ls -la  "),
            Ok(("List files".to_owned(), "ls -la".to_owned()))
        );
        assert!(validate_quick_command("   ", "ls").is_err());
        assert!(validate_quick_command("List", "   ").is_err());
        assert!(validate_quick_command("Line\nBreak", "ls").is_err());
        assert!(validate_quick_command("List", "ls\npwd").is_err());
        assert!(validate_quick_command(&"x".repeat(81), "ls").is_err());
        assert!(validate_quick_command("List", &"x".repeat(4097)).is_err());
    }
}

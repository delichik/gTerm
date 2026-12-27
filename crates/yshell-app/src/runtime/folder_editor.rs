//! N5 Folder Editor: folder-level terminal/logging defaults with per-field
//! three-state editing (inherit / explicit / reset), backed by
//! `FolderProfile::terminal` and `FolderProfile::logging`.
//!
//! Group semantics for the *concrete* C0 fields (`scrollback_*`, logging
//! `enabled`/`format`): they are `explicit` when the folder stores a terminal /
//! logging override at all. Saving always seeds the stored profile from the
//! parent-resolved values first, so adding a theme override at a folder never
//! changes the effective scrollback/logging of its subtree.

use yshell_config::{
    FolderExplicitSections, FolderProfile, LoggingProfile, SessionProfile, TerminalProfile,
    ThemeCatalog,
};

use super::panels::{
    SETTINGS_SCROLLBACK_LINES_MAX, SETTINGS_SCROLLBACK_LINES_MIN,
    SETTINGS_SCROLLBACK_MAX_CELLS_MAX, SETTINGS_SCROLLBACK_MAX_CELLS_MIN,
};
use super::theme::{
    appearance_font_preset_labels, color_scheme_id_at, parse_scrollback, resolve_palette,
    scheme_display_name, theme_field_rows, ThemeDraft, ThemeFieldAction, ThemeFieldDraft,
    ThemeFieldError, ThemeSources, TriStateFieldData, KEY_BACKUP_FONT, KEY_COLOR_SCHEME,
    KEY_FONT_FAMILY, KEY_FONT_SIZE, KEY_LOGGING_DIRECTORY, KEY_LOGGING_ENABLED, KEY_LOGGING_FORMAT,
    KEY_SCROLLBACK_LINES, KEY_SCROLLBACK_MAX_CELLS, LOG_FORMAT_RAW,
};
use super::*;

/// The two transcript formats the Folder Editor can store. A stored value
/// other than `raw` (including the legacy config default `text`) is treated
/// as `sanitized` at runtime, so reads from the parent chain normalize it to
/// the same vocabulary the editor's choice row validates.
fn normalized_logging_format(format: &str) -> &'static str {
    if format.eq_ignore_ascii_case(LOG_FORMAT_RAW) {
        LOG_FORMAT_RAW
    } else {
        "sanitized"
    }
}

fn normalized_logging_profile(mut profile: LoggingProfile) -> LoggingProfile {
    profile.format = normalized_logging_format(&profile.format).to_owned();
    profile
}

/// Editable state of the Folder Editor dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FolderEditorState {
    pub(crate) visible: bool,
    /// New-folder mode (`open_new_folder_editor`): `folder_id` is empty and
    /// `folder_name` is the name draft; Save creates the folder under
    /// `parent_id` (None = session tree root). Edit mode keeps both `false` /
    /// `None`.
    pub(crate) is_new: bool,
    pub(crate) parent_id: Option<String>,
    pub(crate) folder_id: String,
    pub(crate) folder_name: String,
    pub(crate) folder_path: String,
    /// Parent-resolved terminal profile (seeds inherited fields on save).
    pub(crate) parent_terminal: TerminalProfile,
    /// Parent-resolved logging profile.
    pub(crate) parent_logging: LoggingProfile,
    /// Inherit sources for the "From …" hints.
    pub(crate) sources: ThemeSources,
    pub(crate) theme: ThemeDraft,
    pub(crate) scrollback_lines: ThemeFieldDraft,
    pub(crate) scrollback_max_cells: ThemeFieldDraft,
    pub(crate) logging_enabled: ThemeFieldDraft,
    pub(crate) logging_format: ThemeFieldDraft,
    pub(crate) logging_directory: ThemeFieldDraft,
    /// Page-level Inherit switches: one per section (Appearance / Terminal /
    /// Logging). `true` = the whole section follows the parent chain; `false`
    /// = every field of that section is a local override.
    pub(crate) inherit_appearance: bool,
    pub(crate) inherit_terminal: bool,
    pub(crate) inherit_logging: bool,
    /// I18N-1：内联状态的模板 id 与参数；`status_text` 保留为英文回退。
    pub(crate) status_text: String,
    pub(crate) status_kind: String,
    pub(crate) status_param_1: String,
    pub(crate) status_param_2: String,
}

impl Default for FolderEditorState {
    fn default() -> Self {
        let parent_terminal = TerminalProfile::default();
        let parent_logging = normalized_logging_profile(LoggingProfile::default());
        Self {
            visible: false,
            is_new: false,
            parent_id: None,
            folder_id: String::new(),
            folder_name: String::new(),
            folder_path: String::new(),
            theme: ThemeDraft::from_resolved(&parent_terminal, None, &ThemeCatalog::default()),
            scrollback_lines: ThemeFieldDraft {
                text: parent_terminal.scrollback_lines.to_string(),
                explicit: false,
            },
            scrollback_max_cells: ThemeFieldDraft {
                text: parent_terminal.scrollback_max_cells.to_string(),
                explicit: false,
            },
            logging_enabled: ThemeFieldDraft {
                text: if parent_logging.enabled { "on" } else { "off" }.to_owned(),
                explicit: false,
            },
            logging_format: ThemeFieldDraft {
                text: parent_logging.format.clone(),
                explicit: false,
            },
            logging_directory: ThemeFieldDraft {
                text: parent_logging.directory.clone().unwrap_or_default(),
                explicit: false,
            },
            inherit_appearance: true,
            inherit_terminal: true,
            inherit_logging: true,
            sources: ThemeSources::resolve(&[], &parent_terminal, &parent_logging),
            parent_terminal,
            parent_logging,
            status_text: String::new(),
            status_kind: String::new(),
            status_param_1: String::new(),
            status_param_2: String::new(),
        }
    }
}

impl AppRuntime {
    /// I18N-1：写 Folder Editor 内联状态（kind + 参数 + 英文回退）。
    pub(crate) fn set_folder_editor_status(
        &mut self,
        kind: &str,
        text: String,
        param_1: String,
        param_2: String,
    ) {
        self.folder_editor.status_text = text;
        self.folder_editor.status_kind = kind.to_owned();
        self.folder_editor.status_param_1 = param_1;
        self.folder_editor.status_param_2 = param_2;
    }

    /// 清空内联状态（修改草稿后旧提示不再适用）。
    pub(crate) fn clear_folder_editor_status(&mut self) {
        self.folder_editor.status_text.clear();
        self.folder_editor.status_kind.clear();
        self.folder_editor.status_param_1.clear();
        self.folder_editor.status_param_2.clear();
    }

    /// I18N-1：把字段校验错误映射为稳定的状态模板（英文原文保留为回退）。
    fn set_folder_editor_field_error(&mut self, error: ThemeFieldError) {
        let text = format!("{}: {}", error.field, error.message);
        match error.reason {
            "unknown-scheme" => {
                let scheme = self.folder_editor.theme.color_scheme.text.trim().to_owned();
                self.set_folder_editor_status(
                    "folder-defaults-unknown-scheme",
                    text,
                    scheme,
                    error.message,
                );
            }
            "not-number" => self.set_folder_editor_status(
                "folder-defaults-not-number",
                text,
                error.field.to_owned(),
                error.message,
            ),
            "out-of-range" => self.set_folder_editor_status(
                "folder-defaults-out-of-range",
                text,
                error.field.to_owned(),
                error.param,
            ),
            _ => self.set_folder_editor_status(
                "folder-defaults-invalid-field",
                text,
                error.field.to_owned(),
                error.message,
            ),
        }
    }

    /// Opens the Folder Editor for `folder_id` with the current defaults.
    pub fn open_folder_editor(&mut self, folder_id: &str) -> AppResult<AppProjection> {
        let Some(folder) = self.config_document.find_folder(folder_id) else {
            return Err(AppError::new(format!(
                "saved-session folder `{folder_id}` was not found"
            )));
        };
        let folder_name = folder.name.clone();
        let folder_path = self.folder_path_label(folder_id);
        let own_terminal = folder.terminal.clone();
        let own_logging = folder
            .logging
            .as_ref()
            .map(|own| normalized_logging_profile(own.clone()));
        let stored_sections = folder.explicit_sections;
        let parent_terminal = self.folder_editor_parent_terminal(folder_id);
        let parent_logging = self.folder_editor_parent_logging(folder_id);
        // Inherit hints come from the levels above the edited folder.
        let parent_chain: Vec<&FolderProfile> = self
            .config_document
            .folder_chain_to(folder_id)
            .into_iter()
            .skip(1)
            .collect();
        let sources = ThemeSources::resolve(
            &parent_chain,
            &self.config_document.terminal,
            &self.config_document.logging,
        );
        let mut theme_draft =
            ThemeDraft::from_resolved(&parent_terminal, own_terminal.as_ref(), &self.theme_catalog);
        if stored_sections.appearance {
            // A persisted page-level Custom marker keeps every field of that
            // page explicit even when its value equals the parent's.
            theme_draft.color_scheme.explicit = true;
            theme_draft.font_family.explicit = true;
            theme_draft.font_size.explicit = true;
            theme_draft.backup_font.explicit = true;
        }
        let appearance_explicit = stored_sections.appearance || theme_draft.has_explicit_field();
        // Per-section Inherit: a persisted page-level Custom marker wins; legacy
        // profiles without the marker infer a page from its stored values. The
        // concrete Terminal / Logging fields are grouped: when any value on the
        // page differs from the parent-resolved value, the whole page is
        // explicit (fields equal to the parent stay explicit, like switching
        // the page off Inherit). Appearance keeps per-field value inference.
        let terminal_explicit = stored_sections.terminal
            || own_terminal.as_ref().is_some_and(|own| {
                own.scrollback_lines != parent_terminal.scrollback_lines
                    || own.scrollback_max_cells != parent_terminal.scrollback_max_cells
            });
        let logging_explicit = stored_sections.logging
            || own_logging.as_ref().is_some_and(|own| {
                own.enabled != parent_logging.enabled
                    || own.format != parent_logging.format
                    || own.directory != parent_logging.directory
            });
        let lines_explicit = terminal_explicit;
        let cells_explicit = terminal_explicit;
        let enabled_explicit = logging_explicit;
        let format_explicit = logging_explicit;
        let directory_explicit = logging_explicit;
        let current_terminal = own_terminal.as_ref().unwrap_or(&parent_terminal);
        let current_logging = own_logging.as_ref().unwrap_or(&parent_logging);

        self.folder_editor = FolderEditorState {
            visible: true,
            is_new: false,
            parent_id: None,
            folder_id: folder_id.to_owned(),
            folder_name: folder_name.clone(),
            folder_path,
            theme: theme_draft,
            scrollback_lines: ThemeFieldDraft {
                text: current_terminal.scrollback_lines.to_string(),
                explicit: lines_explicit,
            },
            scrollback_max_cells: ThemeFieldDraft {
                text: current_terminal.scrollback_max_cells.to_string(),
                explicit: cells_explicit,
            },
            logging_enabled: ThemeFieldDraft {
                text: if current_logging.enabled { "on" } else { "off" }.to_owned(),
                explicit: enabled_explicit,
            },
            logging_format: ThemeFieldDraft {
                text: current_logging.format.clone(),
                explicit: format_explicit,
            },
            logging_directory: ThemeFieldDraft {
                text: current_logging.directory.clone().unwrap_or_default(),
                explicit: directory_explicit,
            },
            inherit_appearance: !appearance_explicit,
            inherit_terminal: !terminal_explicit,
            inherit_logging: !logging_explicit,
            sources,
            parent_terminal,
            parent_logging,
            status_text: String::new(),
            status_kind: String::new(),
            status_param_1: String::new(),
            status_param_2: String::new(),
        };
        self.set_folder_editor_status(
            "folder-defaults-editing",
            format!(
                "Editing defaults for `{folder_name}`. Changes apply to terminals opened afterwards."
            ),
            folder_name.clone(),
            String::new(),
        );
        self.set_status_kind(
            "folder-defaults-opened",
            format!("Opened folder defaults for `{folder_name}`."),
            folder_name,
            String::new(),
        );
        Ok(self.projection())
    }

    /// Opens the Folder Editor in **new folder** mode under `parent_id`
    /// (`None` = session tree root). The name draft starts empty; every
    /// default inherits from the parent chain / global settings, so nothing is
    /// created until [`Self::save_new_folder_editor`] succeeds.
    pub fn open_new_folder_editor(&mut self, parent_id: Option<&str>) -> AppResult<AppProjection> {
        let parent_id = parent_id.map(str::trim).filter(|id| !id.is_empty());
        if let Some(parent) = parent_id {
            if self.config_document.find_folder(parent).is_none() {
                return Err(AppError::new(format!(
                    "saved-session folder `{parent}` was not found"
                )));
            }
        }
        let parent_terminal = self.terminal_profile_for_draft(parent_id);
        let parent_logging = self.resolved_logging_for_draft(parent_id);
        // Inherit hints come from the new folder's parent chain (the parent
        // itself and everything above it).
        let parent_chain: Vec<&FolderProfile> = match parent_id {
            Some(parent) => self.config_document.folder_chain_to(parent),
            None => Vec::new(),
        };
        let sources = ThemeSources::resolve(
            &parent_chain,
            &self.config_document.terminal,
            &self.config_document.logging,
        );
        let parent_path = match parent_id {
            Some(parent) => self.folder_path_label(parent),
            None => String::new(),
        };
        self.folder_editor = FolderEditorState {
            visible: true,
            is_new: true,
            parent_id: parent_id.map(str::to_owned),
            folder_id: String::new(),
            folder_name: String::new(),
            folder_path: parent_path,
            theme: ThemeDraft::from_resolved(&parent_terminal, None, &self.theme_catalog),
            scrollback_lines: ThemeFieldDraft {
                text: parent_terminal.scrollback_lines.to_string(),
                explicit: false,
            },
            scrollback_max_cells: ThemeFieldDraft {
                text: parent_terminal.scrollback_max_cells.to_string(),
                explicit: false,
            },
            logging_enabled: ThemeFieldDraft {
                text: if parent_logging.enabled { "on" } else { "off" }.to_owned(),
                explicit: false,
            },
            logging_format: ThemeFieldDraft {
                text: parent_logging.format.clone(),
                explicit: false,
            },
            logging_directory: ThemeFieldDraft {
                text: parent_logging.directory.clone().unwrap_or_default(),
                explicit: false,
            },
            inherit_appearance: true,
            inherit_terminal: true,
            inherit_logging: true,
            sources,
            parent_terminal,
            parent_logging,
            status_text: String::new(),
            status_kind: String::new(),
            status_param_1: String::new(),
            status_param_2: String::new(),
        };
        Ok(self.projection())
    }

    /// Updates the new-folder name draft. Ignored in edit mode (renaming an
    /// existing folder is a separate Host operation).
    pub fn update_new_folder_editor_name(&mut self, name: &str) -> AppProjection {
        if self.folder_editor.is_new {
            self.folder_editor.folder_name = name.to_owned();
            self.clear_folder_editor_status();
        }
        self.projection()
    }

    /// Maps a folder-name validation error onto a stable inline status kind
    /// (`status_param_1` = reason code, `status_text` = English fallback).
    fn set_new_folder_name_error(&mut self, raw_name: &str, error: &yshell_config::NameError) {
        use yshell_config::NameError;
        let (reason, text) = match error {
            NameError::Empty => ("", "Folder name must not be empty.".to_owned()),
            NameError::Reserved(_) => (
                "reserved",
                format!("`{raw_name}` cannot be used as a folder name."),
            ),
            NameError::ForbiddenChar { ch, .. } => {
                ("forbidden", format!("A folder name cannot contain `{ch}`."))
            }
            NameError::ControlChar(_) => (
                "control",
                "A folder name cannot contain control characters.".to_owned(),
            ),
            NameError::Collision { .. } => (
                "collision",
                "A folder with this name already exists here.".to_owned(),
            ),
        };
        let kind = if matches!(error, NameError::Empty) {
            "folder-defaults-new-name-required"
        } else {
            "folder-defaults-new-name-invalid"
        };
        self.set_folder_editor_status(kind, text, reason.to_owned(), String::new());
    }

    pub fn close_folder_editor(&mut self) -> AppProjection {
        self.folder_editor.visible = false;
        self.folder_editor.is_new = false;
        self.projection()
    }

    /// Whole-section Inherit switch (`appearance` / `terminal` / `logging`) for
    /// the Folder Editor. Host-owned; the UI only dispatches this call.
    pub fn set_folder_editor_inherit(&mut self, section: &str, inherit: bool) -> AppProjection {
        let parent_terminal = self.folder_editor.parent_terminal.clone();
        let parent_logging = self.folder_editor.parent_logging.clone();
        match section {
            "appearance" => {
                if inherit == self.folder_editor.inherit_appearance {
                    return self.projection();
                }
                self.folder_editor.inherit_appearance = inherit;
                if inherit {
                    self.folder_editor.theme =
                        ThemeDraft::from_resolved(&parent_terminal, None, &self.theme_catalog);
                } else {
                    self.folder_editor.theme.color_scheme.explicit = true;
                    self.folder_editor.theme.font_family.explicit = true;
                    self.folder_editor.theme.font_size.explicit = true;
                    self.folder_editor.theme.backup_font.explicit = true;
                }
            }
            "terminal" => {
                if inherit == self.folder_editor.inherit_terminal {
                    return self.projection();
                }
                self.folder_editor.inherit_terminal = inherit;
                if inherit {
                    self.folder_editor.scrollback_lines.text =
                        parent_terminal.scrollback_lines.to_string();
                    self.folder_editor.scrollback_lines.explicit = false;
                    self.folder_editor.scrollback_max_cells.text =
                        parent_terminal.scrollback_max_cells.to_string();
                    self.folder_editor.scrollback_max_cells.explicit = false;
                } else {
                    self.folder_editor.scrollback_lines.explicit = true;
                    self.folder_editor.scrollback_max_cells.explicit = true;
                }
            }
            "logging" => {
                if inherit == self.folder_editor.inherit_logging {
                    return self.projection();
                }
                self.folder_editor.inherit_logging = inherit;
                if inherit {
                    self.folder_editor.logging_enabled.text =
                        if parent_logging.enabled { "on" } else { "off" }.to_owned();
                    self.folder_editor.logging_format.text = parent_logging.format.clone();
                    self.folder_editor.logging_directory.text =
                        parent_logging.directory.clone().unwrap_or_default();
                    self.folder_editor.logging_enabled.explicit = false;
                    self.folder_editor.logging_format.explicit = false;
                    self.folder_editor.logging_directory.explicit = false;
                } else {
                    self.folder_editor.logging_enabled.explicit = true;
                    self.folder_editor.logging_format.explicit = true;
                    self.folder_editor.logging_directory.explicit = true;
                }
            }
            _ => {}
        }
        self.folder_editor_sync_inherit_flags();
        self.clear_folder_editor_status();
        self.projection()
    }

    /// Keep the three page-level Inherit switches consistent with the
    /// per-field explicit flags after legacy per-field actions.
    fn folder_editor_sync_inherit_flags(&mut self) {
        let appearance_explicit = self.folder_editor.theme.has_explicit_field();
        let terminal_explicit = self.folder_editor.scrollback_lines.explicit
            || self.folder_editor.scrollback_max_cells.explicit;
        let logging_explicit = self.folder_editor.logging_enabled.explicit
            || self.folder_editor.logging_format.explicit
            || self.folder_editor.logging_directory.explicit;
        self.folder_editor.inherit_appearance = !appearance_explicit;
        self.folder_editor.inherit_terminal = !terminal_explicit;
        self.folder_editor.inherit_logging = !logging_explicit;
    }

    /// Page-level Custom markers derived from the current section switches.
    /// Saving persists them so a page explicitly switched off Inherit stays
    /// Custom even when its values equal the parent's.
    fn folder_editor_explicit_sections(&self) -> FolderExplicitSections {
        FolderExplicitSections {
            appearance: !self.folder_editor.inherit_appearance,
            terminal: !self.folder_editor.inherit_terminal,
            logging: !self.folder_editor.inherit_logging,
        }
    }

    /// Switching one field to Custom materialises every sibling of that section
    /// as an explicit override (page-level Inherit is all-or-nothing).
    fn folder_editor_make_section_custom(&mut self, section: &'static str) {
        match section {
            "appearance" => {
                self.folder_editor.inherit_appearance = false;
                self.folder_editor.theme.color_scheme.explicit = true;
                self.folder_editor.theme.font_family.explicit = true;
                self.folder_editor.theme.font_size.explicit = true;
                self.folder_editor.theme.backup_font.explicit = true;
            }
            "terminal" => {
                self.folder_editor.inherit_terminal = false;
                self.folder_editor.scrollback_lines.explicit = true;
                self.folder_editor.scrollback_max_cells.explicit = true;
            }
            "logging" => {
                self.folder_editor.inherit_logging = false;
                self.folder_editor.logging_enabled.explicit = true;
                self.folder_editor.logging_format.explicit = true;
                self.folder_editor.logging_directory.explicit = true;
            }
            _ => {}
        }
    }

    /// The section a field key belongs to (Appearance / Terminal / Logging).
    pub(crate) fn folder_editor_section_of(key: &str) -> &'static str {
        match key {
            KEY_COLOR_SCHEME | KEY_FONT_FAMILY | KEY_FONT_SIZE | KEY_BACKUP_FONT => "appearance",
            KEY_SCROLLBACK_LINES | KEY_SCROLLBACK_MAX_CELLS => "terminal",
            KEY_LOGGING_ENABLED | KEY_LOGGING_FORMAT | KEY_LOGGING_DIRECTORY => "logging",
            _ => "",
        }
    }

    /// Applies a three-state control action to one field.
    pub fn folder_editor_field_action(
        &mut self,
        key: &str,
        action: ThemeFieldAction,
    ) -> AppProjection {
        let parent_terminal = self.folder_editor.parent_terminal.clone();
        let parent_logging = self.folder_editor.parent_logging.clone();
        let explicit = match action {
            ThemeFieldAction::SetExplicit => true,
            ThemeFieldAction::SetInherit | ThemeFieldAction::Reset => false,
        };
        if explicit {
            let section = Self::folder_editor_section_of(key);
            self.folder_editor_make_section_custom(section);
        }
        if let Some(field) = self.folder_editor.theme.field_mut(key) {
            field.explicit = explicit;
        }
        match key {
            KEY_SCROLLBACK_LINES => {
                let field = &mut self.folder_editor.scrollback_lines;
                field.explicit = explicit;
                if !explicit {
                    field.text = parent_terminal.scrollback_lines.to_string();
                }
            }
            KEY_SCROLLBACK_MAX_CELLS => {
                let field = &mut self.folder_editor.scrollback_max_cells;
                field.explicit = explicit;
                if !explicit {
                    field.text = parent_terminal.scrollback_max_cells.to_string();
                }
            }
            KEY_LOGGING_ENABLED => {
                let field = &mut self.folder_editor.logging_enabled;
                field.explicit = explicit;
                if !explicit {
                    field.text = if parent_logging.enabled { "on" } else { "off" }.to_owned();
                }
            }
            KEY_LOGGING_FORMAT => {
                let field = &mut self.folder_editor.logging_format;
                field.explicit = explicit;
                if !explicit {
                    field.text = parent_logging.format.clone();
                }
            }
            KEY_LOGGING_DIRECTORY => {
                let field = &mut self.folder_editor.logging_directory;
                field.explicit = explicit;
                if !explicit {
                    field.text = parent_logging.directory.clone().unwrap_or_default();
                }
            }
            _ => {}
        }
        self.folder_editor_sync_inherit_flags();
        self.clear_folder_editor_status();
        self.projection()
    }

    /// Updates the draft text of one field (typing in the editor). Editing a
    /// field implies an explicit override at this level.
    pub fn update_folder_editor_field(&mut self, key: &str, value: &str) -> AppProjection {
        let section = Self::folder_editor_section_of(key);
        if !section.is_empty() {
            self.folder_editor_make_section_custom(section);
        }
        if let Some(field) = self.folder_editor.theme.field_mut(key) {
            field.text = value.to_owned();
            field.explicit = true;
        } else {
            let field = match key {
                KEY_SCROLLBACK_LINES => Some(&mut self.folder_editor.scrollback_lines),
                KEY_SCROLLBACK_MAX_CELLS => Some(&mut self.folder_editor.scrollback_max_cells),
                KEY_LOGGING_ENABLED => Some(&mut self.folder_editor.logging_enabled),
                KEY_LOGGING_FORMAT => Some(&mut self.folder_editor.logging_format),
                KEY_LOGGING_DIRECTORY => Some(&mut self.folder_editor.logging_directory),
                _ => None,
            };
            if let Some(field) = field {
                field.text = value.to_owned();
                field.explicit = true;
            }
        }
        self.clear_folder_editor_status();
        self.projection()
    }

    /// Folder Editor OS window: inherit / explicit / reset, keyed by field id.
    pub fn apply_folder_editor_field_action(&mut self, key: &str, action: &str) -> AppProjection {
        let action = match action {
            "inherit" => ThemeFieldAction::SetInherit,
            "explicit" => ThemeFieldAction::SetExplicit,
            _ => ThemeFieldAction::Reset,
        };
        self.folder_editor_field_action(key, action)
    }

    /// Folder Editor OS window: boolean fields (session logging).
    pub fn folder_editor_field_toggled(&mut self, key: &str) -> AppProjection {
        if key == KEY_LOGGING_ENABLED {
            self.toggle_folder_editor_logging()
        } else {
            self.projection()
        }
    }

    /// Folder Editor OS window: choice fields (scheme, font, log format).
    pub fn folder_editor_field_selected(&mut self, key: &str, index: i32) -> AppProjection {
        match key {
            KEY_COLOR_SCHEME => self.select_folder_editor_scheme_index(index),
            KEY_FONT_FAMILY => self.select_folder_editor_font_index(index),
            KEY_LOGGING_FORMAT => self.select_folder_editor_log_format_index(index),
            _ => self.projection(),
        }
    }

    /// Toggles the "session logging" field of the Folder Editor draft.
    pub fn toggle_folder_editor_logging(&mut self) -> AppProjection {
        self.folder_editor_make_section_custom("logging");
        let field = &mut self.folder_editor.logging_enabled;
        field.text = if field.text == "on" { "off" } else { "on" }.to_owned();
        field.explicit = true;
        self.clear_folder_editor_status();
        self.projection()
    }

    /// Picks a color scheme from the option list (built-in + user themes).
    pub fn select_folder_editor_scheme_index(&mut self, index: i32) -> AppProjection {
        if let Some(id) = color_scheme_id_at(&self.theme_catalog, index) {
            self.folder_editor_make_section_custom("appearance");
            let field = &mut self.folder_editor.theme.color_scheme;
            field.text = id;
            field.explicit = true;
        }
        self.clear_folder_editor_status();
        self.projection()
    }

    /// Picks a font family preset for the folder appearance draft.
    pub fn select_folder_editor_font_index(&mut self, index: i32) -> AppProjection {
        let labels = appearance_font_preset_labels();
        if let Ok(index) = usize::try_from(index) {
            if let Some(label) = labels.get(index) {
                self.folder_editor_make_section_custom("appearance");
                let field = &mut self.folder_editor.theme.font_family;
                field.text = label.clone();
                field.explicit = true;
            }
        }
        self.clear_folder_editor_status();
        self.projection()
    }

    /// Picks the logging format from the option list (`raw` first).
    pub fn select_folder_editor_log_format_index(&mut self, index: i32) -> AppProjection {
        self.folder_editor_make_section_custom("logging");
        let field = &mut self.folder_editor.logging_format;
        field.text = if index == 0 {
            LOG_FORMAT_RAW
        } else {
            "sanitized"
        }
        .to_owned();
        field.explicit = true;
        self.clear_folder_editor_status();
        self.projection()
    }

    /// Drops every override of the folder (terminal + logging).
    pub fn reset_all_folder_editor(&mut self) -> AppProjection {
        let parent_terminal = self.folder_editor.parent_terminal.clone();
        let parent_logging = self.folder_editor.parent_logging.clone();
        self.folder_editor.theme =
            ThemeDraft::from_resolved(&parent_terminal, None, &self.theme_catalog);
        self.folder_editor.scrollback_lines = ThemeFieldDraft {
            text: parent_terminal.scrollback_lines.to_string(),
            explicit: false,
        };
        self.folder_editor.scrollback_max_cells = ThemeFieldDraft {
            text: parent_terminal.scrollback_max_cells.to_string(),
            explicit: false,
        };
        self.folder_editor.logging_enabled = ThemeFieldDraft {
            text: if parent_logging.enabled { "on" } else { "off" }.to_owned(),
            explicit: false,
        };
        self.folder_editor.logging_format = ThemeFieldDraft {
            text: parent_logging.format.clone(),
            explicit: false,
        };
        self.folder_editor.logging_directory = ThemeFieldDraft {
            text: parent_logging.directory.clone().unwrap_or_default(),
            explicit: false,
        };
        self.folder_editor.inherit_appearance = true;
        self.folder_editor.inherit_terminal = true;
        self.folder_editor.inherit_logging = true;
        self.set_folder_editor_status(
            "folder-defaults-reset",
            "Cleared every override for this folder; Save persists the reset.".to_owned(),
            String::new(),
            String::new(),
        );
        self.projection()
    }

    /// Validates the draft's tri-state rows against the parent-resolved
    /// profiles and returns the terminal / logging overrides to store (`None`
    /// = inherit everything). On a field error the inline status is set and
    /// `Err(())` is returned so the caller keeps the editor open.
    fn folder_editor_draft_overrides(
        &mut self,
    ) -> Result<(Option<TerminalProfile>, Option<LoggingProfile>), ()> {
        let parent_terminal = self.folder_editor.parent_terminal.clone();
        let parent_logging = self.folder_editor.parent_logging.clone();

        let mut terminal = parent_terminal.clone();
        if let Err(error) = self.folder_editor.theme.write_into(
            &mut terminal,
            &parent_terminal,
            &self.theme_catalog,
        ) {
            self.set_folder_editor_field_error(error);
            return Err(());
        }
        terminal.scrollback_lines = match parse_scrollback(
            &self.folder_editor.scrollback_lines,
            parent_terminal.scrollback_lines,
            SETTINGS_SCROLLBACK_LINES_MIN,
            SETTINGS_SCROLLBACK_LINES_MAX,
            KEY_SCROLLBACK_LINES,
        ) {
            Ok(value) => value,
            Err(error) => {
                self.set_folder_editor_field_error(error);
                return Err(());
            }
        };
        terminal.scrollback_max_cells = match parse_scrollback(
            &self.folder_editor.scrollback_max_cells,
            parent_terminal.scrollback_max_cells,
            SETTINGS_SCROLLBACK_MAX_CELLS_MIN,
            SETTINGS_SCROLLBACK_MAX_CELLS_MAX,
            KEY_SCROLLBACK_MAX_CELLS,
        ) {
            Ok(value) => value,
            Err(error) => {
                self.set_folder_editor_field_error(error);
                return Err(());
            }
        };
        let terminal_override = self.folder_editor.theme.has_explicit_field()
            || self.folder_editor.scrollback_lines.explicit
            || self.folder_editor.scrollback_max_cells.explicit;

        let mut logging = parent_logging.clone();
        if self.folder_editor.logging_enabled.explicit {
            let enabled_text = self.folder_editor.logging_enabled.text.clone();
            logging.enabled = match enabled_text.as_str() {
                "on" => true,
                "off" => false,
                other => {
                    let other = other.to_owned();
                    let text = format!("{KEY_LOGGING_ENABLED}: `{other}` is not `on` or `off`");
                    self.set_folder_editor_status(
                        "folder-defaults-logging-toggle-invalid",
                        text,
                        other,
                        String::new(),
                    );
                    return Err(());
                }
            };
        } else {
            logging.enabled = parent_logging.enabled;
        }
        if self.folder_editor.logging_format.explicit {
            let format = self.folder_editor.logging_format.text.trim().to_owned();
            if format != LOG_FORMAT_RAW && format != "sanitized" {
                let text = format!("{KEY_LOGGING_FORMAT}: format must be `raw` or `sanitized`");
                self.set_folder_editor_status(
                    "folder-defaults-logging-format-invalid",
                    text,
                    String::new(),
                    String::new(),
                );
                return Err(());
            }
            logging.format = format;
        } else {
            logging.format = parent_logging.format.clone();
        }
        logging.directory = if self.folder_editor.logging_directory.explicit {
            let text = self.folder_editor.logging_directory.text.trim();
            (!text.is_empty()).then(|| text.to_owned())
        } else {
            parent_logging.directory.clone()
        };
        let logging_override = self.folder_editor.logging_enabled.explicit
            || self.folder_editor.logging_format.explicit
            || self.folder_editor.logging_directory.explicit;

        Ok((
            terminal_override.then_some(terminal),
            logging_override.then_some(logging),
        ))
    }

    /// Validates and persists the folder defaults.
    pub fn save_folder_editor(&mut self) -> AppResult<AppProjection> {
        if self.folder_editor.is_new {
            return self.save_new_folder_editor();
        }
        let folder_id = self.folder_editor.folder_id.clone();
        if self.config_document.find_folder(&folder_id).is_none() {
            return Err(AppError::new(format!(
                "saved-session folder `{folder_id}` was not found"
            )));
        }
        let Ok((terminal, logging)) = self.folder_editor_draft_overrides() else {
            return Ok(self.projection());
        };
        let explicit_sections = self.folder_editor_explicit_sections();
        let folder = self
            .config_document
            .find_folder_mut(&folder_id)
            .expect("folder was checked above");
        folder.terminal = terminal;
        folder.logging = logging;
        folder.explicit_sections = explicit_sections;
        self.config_store
            .session_tree()
            .save_folder_meta(&self.config_document.folders, &folder_id)
            .map_err(AppError::from_error)?;

        let folder_name = self.folder_editor.folder_name.clone();
        self.set_folder_editor_status(
            "folder-defaults-saved-detail",
            format!(
                "Saved folder defaults for `{folder_name}`. New terminals use them; open ones keep their theme."
            ),
            folder_name.clone(),
            String::new(),
        );
        self.set_status_kind(
            "folder-defaults-saved",
            format!("Saved folder defaults for `{folder_name}`."),
            folder_name,
            String::new(),
        );
        // Save = save and close (same as session editor).
        self.folder_editor.visible = false;
        Ok(self.projection())
    }

    /// Creates the folder drafted by [`Self::open_new_folder_editor`].
    ///
    /// Validates the name and the tri-state overrides first (a name or field
    /// error keeps the editor open with an inline status and creates
    /// nothing), then writes the folder directory and its `.folder.toml` with
    /// the chosen Appearance / Terminal / Logging overrides, expands the
    /// parent, closes the editor and reports the new folder in the status
    /// bar. Inherited rows stay absent from the stored profile.
    pub fn save_new_folder_editor(&mut self) -> AppResult<AppProjection> {
        if !self.folder_editor.is_new {
            return self.save_folder_editor();
        }
        let parent_id = self.folder_editor.parent_id.clone();
        if let Some(parent) = parent_id.as_deref() {
            if self.config_document.find_folder(parent).is_none() {
                return Err(AppError::new(format!(
                    "saved-session folder `{parent}` was not found"
                )));
            }
        }
        let raw_name = self.folder_editor.folder_name.clone();
        let folder_name = match yshell_config::validate_entry_name(&raw_name) {
            Ok(name) => name,
            Err(error) => {
                self.set_new_folder_name_error(&raw_name, &error);
                return Ok(self.projection());
            }
        };
        let Ok((terminal, logging)) = self.folder_editor_draft_overrides() else {
            return Ok(self.projection());
        };
        let explicit_sections = self.folder_editor_explicit_sections();
        let new_folder_id = self.next_folder_id(&folder_name);
        let mut folder = FolderProfile::new(new_folder_id, folder_name.clone());
        folder.terminal = terminal;
        folder.logging = logging;
        folder.explicit_sections = explicit_sections;
        let parent_label = parent_id
            .as_deref()
            .and_then(|parent| self.config_document.find_folder(parent))
            .map(|parent| parent.name.clone())
            .unwrap_or_default();
        if let Err(error) = self.config_store.session_tree().create_folder(
            &mut self.config_document.folders,
            parent_id.as_deref(),
            folder,
        ) {
            return match error {
                yshell_config::SessionTreeError::Name(name_error) => {
                    self.set_new_folder_name_error(&raw_name, &name_error);
                    Ok(self.projection())
                }
                other => Err(AppError::from_error(other)),
            };
        }
        // The parent must be expanded so the new folder is visible in the tree.
        if let Some(parent) = parent_id.as_deref() {
            self.collapsed_saved_folders.remove(parent);
        }
        // Save = create and close (same as the Session Editor).
        self.folder_editor.visible = false;
        self.folder_editor.is_new = false;
        self.set_folder_editor_status(
            "folder-defaults-created",
            format!("Created folder `{folder_name}`."),
            folder_name.clone(),
            String::new(),
        );
        match parent_id.as_deref() {
            Some(_) => self.set_status_kind(
                "session-folder-created",
                format!("Created folder `{folder_name}` under `{parent_label}`."),
                folder_name,
                parent_label,
            ),
            None => self.set_status_kind(
                "session-folder-created-root",
                format!(
                    "Created folder `{folder_name}` in the session tree root and persisted it under sessions/."
                ),
                folder_name,
                String::new(),
            ),
        }
        Ok(self.projection())
    }

    /// Path label (`Root / Child`) of a saved-session folder.
    pub(crate) fn folder_path_label(&self, folder_id: &str) -> String {
        fn walk(
            folders: &[FolderProfile],
            id: &str,
            ancestors: &mut Vec<String>,
        ) -> Option<String> {
            for folder in folders {
                ancestors.push(folder.name.clone());
                if folder.id == id {
                    return Some(ancestors.join(" / "));
                }
                if let Some(found) = walk(&folder.folders, id, ancestors) {
                    return Some(found);
                }
                ancestors.pop();
            }
            None
        }
        walk(&self.config_document.folders, folder_id, &mut Vec::new()).unwrap_or_default()
    }

    /// Terminal profile resolved *without* the edited folder (parent chain).
    pub(crate) fn folder_editor_parent_terminal(&self, folder_id: &str) -> TerminalProfile {
        let chain = self.config_document.folder_chain_to(folder_id);
        let parent_id = chain.get(1).map(|folder| folder.id.clone());
        self.terminal_profile_for_draft(parent_id.as_deref())
    }

    /// Logging profile resolved without the edited folder.
    pub(crate) fn folder_editor_parent_logging(&self, folder_id: &str) -> LoggingProfile {
        let chain = self.config_document.folder_chain_to(folder_id);
        let parent_id = chain.get(1).map(|folder| folder.id.clone());
        self.resolved_logging_for_draft(parent_id.as_deref())
    }

    /// Resolves a terminal profile for a folder id via the config resolver.
    pub(crate) fn terminal_profile_for_draft(&self, folder_id: Option<&str>) -> TerminalProfile {
        let draft = SessionProfile::new("folder-editor-draft", "", "");
        self.config_document
            .resolve_session_draft(&draft, folder_id.unwrap_or_default())
            .terminal
    }

    /// Resolves a logging profile for a folder id via the config resolver.
    pub(crate) fn resolved_logging_for_draft(&self, folder_id: Option<&str>) -> LoggingProfile {
        let draft = SessionProfile::new("folder-editor-draft", "", "");
        let logging = self
            .config_document
            .resolve_session_draft(&draft, folder_id.unwrap_or_default())
            .logging;
        normalized_logging_profile(logging)
    }

    /// Appearance rows of the Folder Editor (theme reference + fonts).
    pub(crate) fn folder_editor_appearance_fields(&self) -> Vec<TriStateFieldData> {
        let state = &self.folder_editor;
        let resolved = self.folder_editor_resolved_terminal();
        let palette = resolve_palette(&resolved, &self.theme_catalog);
        let scheme_label = resolved
            .color_scheme
            .as_deref()
            .map(|id| scheme_display_name(id, &self.theme_catalog))
            .unwrap_or_else(|| "gTerm Default".to_owned());
        theme_field_rows(
            &state.theme,
            &state.sources,
            "local-folder",
            palette,
            scheme_label,
            &self.theme_catalog,
        )
    }

    /// Terminal profile the folder editor is currently showing (draft applied
    /// over the parent resolution).
    pub(crate) fn folder_editor_resolved_terminal(&self) -> TerminalProfile {
        let mut terminal = self.folder_editor.parent_terminal.clone();
        let _ = self.folder_editor.theme.write_into(
            &mut terminal,
            &self.folder_editor.parent_terminal,
            &self.theme_catalog,
        );
        terminal
    }

    /// The scrollback rows of the Folder Editor (Terminal block).
    pub(crate) fn folder_editor_terminal_fields(&self) -> Vec<TriStateFieldData> {
        let state = &self.folder_editor;
        vec![
            TriStateFieldData::new(
                KEY_SCROLLBACK_LINES,
                "Scrollback lines",
                "Per session",
                "number",
                &state.scrollback_lines,
                &state.sources.scrollback_lines,
                "local-folder",
            ),
            TriStateFieldData::new(
                KEY_SCROLLBACK_MAX_CELLS,
                "Scrollback memory cap",
                "Cells kept per session",
                "number",
                &state.scrollback_max_cells,
                &state.sources.scrollback_max_cells,
                "local-folder",
            ),
        ]
    }

    /// The Logging rows of the Folder Editor.
    pub(crate) fn folder_editor_logging_fields(&self) -> Vec<TriStateFieldData> {
        let state = &self.folder_editor;
        vec![
            TriStateFieldData::new(
                KEY_LOGGING_ENABLED,
                "Session logging",
                "Write sessions to disk",
                "toggle",
                &state.logging_enabled,
                &state.sources.logging_enabled,
                "local-folder",
            ),
            TriStateFieldData::new(
                KEY_LOGGING_FORMAT,
                "Format",
                "Raw keeps escape sequences",
                "choice",
                &state.logging_format,
                &state.sources.logging_format,
                "local-folder",
            )
            .with_choice(
                vec![LOG_FORMAT_RAW.to_owned(), "sanitized".to_owned()],
                i32::from(state.logging_format.text != LOG_FORMAT_RAW),
            ),
            TriStateFieldData::new(
                KEY_LOGGING_DIRECTORY,
                "Directory",
                "Log output directory",
                "text",
                &state.logging_directory,
                &state.sources.logging_directory,
                "local-folder",
            ),
        ]
    }
}

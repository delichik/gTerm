//! Panel visibility/layout state and the settings terminal (scrollback) form.
//!
//! N3 Phase 1 adds the docked-panel layout model ([`PanelLayoutModel`]), the
//! breakpoint helpers used to replace the `window.width`-driven Slint bindings
//! with Rust-computed values, and the `AppRuntime` read/write path for C0's
//! `UiProfile.layout`. Unit tests live at the bottom of this file.

use crate::{
    error::AppError, error::AppResult, session_runtime::SessionRuntime,
    session_runtime::SessionSource,
};
use std::collections::{BTreeMap, BTreeSet};
use yshell_config::{
    DockSlot, LayoutProfile, MiddleClickAction, MultiLinePastePolicy, PanelId, PanelSide,
    RightClickAction, TerminalProfile, WideLineMode,
};
use yshell_terminal::{DEFAULT_SCROLLBACK_LINES, DEFAULT_SCROLLBACK_MAX_CELLS};

use super::*;

impl AppRuntime {
    /// Configured UI language preference (`system` / `zh-CN` / `en-US`).
    pub fn ui_language(&self) -> &str {
        self.config_document.ui.language.as_str()
    }

    /// Persist UI language preference. Caller applies `select_bundled_translation`.
    pub fn set_ui_language(&mut self, language: &str) -> AppResult<AppProjection> {
        let normalized = match language.trim().to_ascii_lowercase().as_str() {
            "zh-cn" | "zh" | "zh-hans" => "zh-CN",
            "en-us" | "en" => "en-US",
            _ => "system",
        };
        if self.config_document.ui.language != normalized {
            self.config_document.ui.language = normalized.to_owned();
            self.config_store
                .save(&self.config_document)
                .map_err(AppError::from_error)?;
        }
        Ok(self.projection())
    }

    /// Whether process debug logs are written under `{config_dir}/logs`.
    #[must_use]
    pub fn debug_logging_enabled(&self) -> bool {
        self.config_document.ui.debug_logging
    }

    /// Absolute path of the debug log directory (may not exist yet).
    #[must_use]
    pub fn debug_log_dir(&self) -> PathBuf {
        yshell_logging::debug_log_dir(&self.config_dir)
    }

    /// 关闭仍有活动连接的标签/窗口前是否弹确认。
    #[must_use]
    pub fn confirm_close_session_enabled(&self) -> bool {
        self.config_document.ui.confirm_close_session
    }

    /// 持久化"关闭会话前确认"偏好（弹窗的「不再询问」写的就是它）。
    pub fn set_confirm_close_session(&mut self, enabled: bool) -> AppResult<AppProjection> {
        if self.config_document.ui.confirm_close_session != enabled {
            self.config_document.ui.confirm_close_session = enabled;
            self.config_store
                .save(&self.config_document)
                .map_err(AppError::from_error)?;
        }
        if enabled {
            self.set_status_kind(
                "settings-close-confirm-enabled",
                "Session close confirmation is enabled.".to_owned(),
                String::new(),
                String::new(),
            );
        } else {
            self.set_status_kind(
                "settings-close-confirm-disabled",
                "Session close confirmation is disabled.".to_owned(),
                String::new(),
                String::new(),
            );
        }
        Ok(self.projection())
    }

    /// 退出应用前是否弹确认（最后一个窗口关闭 / Quit 菜单）。
    #[must_use]
    pub fn confirm_quit_app_enabled(&self) -> bool {
        self.config_document.ui.confirm_quit_app
    }

    /// 持久化"退出前确认"偏好。
    pub fn set_confirm_quit_app(&mut self, enabled: bool) -> AppResult<AppProjection> {
        if self.config_document.ui.confirm_quit_app != enabled {
            self.config_document.ui.confirm_quit_app = enabled;
            self.config_store
                .save(&self.config_document)
                .map_err(AppError::from_error)?;
        }
        if enabled {
            self.set_status_kind(
                "settings-quit-confirm-enabled",
                "Quit confirmation is enabled.".to_owned(),
                String::new(),
                String::new(),
            );
        } else {
            self.set_status_kind(
                "settings-quit-confirm-disabled",
                "Quit confirmation is disabled.".to_owned(),
                String::new(),
                String::new(),
            );
        }
        Ok(self.projection())
    }

    /// `[ui] resident_in_tray`：关闭最后一个窗口后继续驻留托盘（Windows）。
    /// 与 [`Self::mcp_enabled`] 独立：常驻不会顺带启用 MCP。
    #[must_use]
    pub fn resident_in_tray(&self) -> bool {
        self.config_document.ui.resident_in_tray
    }

    /// 持久化“关闭窗口后继续驻留托盘”偏好（Settings → MCP，立即持久化）。
    ///
    /// 只写 `[ui] resident_in_tray`；不碰 `mcp_enabled`，不会启动 MCP。Host
    /// supervisor 每个 tick 实时读配置，所以切换后下一个 tick 即生效。
    pub fn set_resident_in_tray(&mut self, enabled: bool) -> AppResult<AppProjection> {
        if self.config_document.ui.resident_in_tray != enabled {
            self.config_document.ui.resident_in_tray = enabled;
            self.config_store
                .save(&self.config_document)
                .map_err(AppError::from_error)?;
        }
        self.ui_dirty = true;
        Ok(self.projection())
    }

    /// Persist the debug-logging preference and apply it to the live subscriber.
    ///
    /// The Host also publishes the cross-process control file so the GUI Shell
    /// and every running SessionWorker / MCP daemon follow the toggle without a
    /// restart (they do not load the configuration themselves).
    pub fn set_debug_logging(&mut self, enabled: bool) -> AppResult<AppProjection> {
        if self.config_document.ui.debug_logging != enabled {
            self.config_document.ui.debug_logging = enabled;
            self.config_store
                .save(&self.config_document)
                .map_err(AppError::from_error)?;
        }
        if enabled {
            let dir = self.debug_log_dir();
            std::fs::create_dir_all(&dir).map_err(AppError::from_error)?;
            yshell_logging::set_debug_log_control(&self.config_dir, true)
                .map_err(AppError::from_error)?;
            yshell_logging::set_debug_logging_enabled(true);
            tracing::info!(
                path = %yshell_logging::debug_log_path(&self.config_dir).display(),
                "debug logging enabled"
            );
            let dir_text = dir.display().to_string();
            self.set_status_kind(
                "settings-debug-logging-enabled",
                format!("Debug logging enabled. Writing to {dir_text}."),
                dir_text,
                String::new(),
            );
        } else {
            // Log while the writer is still enabled so the disable event is persisted.
            tracing::info!("debug logging disabled");
            yshell_logging::set_debug_logging_enabled(false);
            if let Err(error) = yshell_logging::set_debug_log_control(&self.config_dir, false) {
                tracing::warn!(%error, "could not clear the debug logging control file");
            }
            self.set_status_kind(
                "settings-debug-logging-disabled",
                "Debug logging disabled.".to_owned(),
                String::new(),
                String::new(),
            );
        }
        Ok(self.projection())
    }

    /// Ensures the debug log directory exists and returns its absolute path.
    pub fn ensure_debug_log_dir(&self) -> AppResult<PathBuf> {
        let dir = self.debug_log_dir();
        std::fs::create_dir_all(&dir).map_err(AppError::from_error)?;
        Ok(dir)
    }

    /// Settings → General → Motion：持久化"减少动画"（`[ui] reduce_motion`）。
    ///
    /// 配置是唯一持久化来源；dialog 侧在调用本方法的同时把新值写进所有窗口的
    /// `Theme.reduce-motion`，启动时由 `apply_appearance` 从配置读回。
    pub fn set_reduce_motion(&mut self, enabled: bool) -> AppResult<AppProjection> {
        if self.config_document.ui.reduce_motion != enabled {
            self.config_document.ui.reduce_motion = enabled;
            self.config_store
                .save(&self.config_document)
                .map_err(AppError::from_error)?;
        }
        Ok(self.projection())
    }

    /// Normalize a keyboard shortcut binding id from a UI call. Ids are
    /// stable point-separated command keys plus an optional `@scope` suffix.
    fn normalize_keymap_binding_id(id: &str) -> AppResult<String> {
        let id = id.trim();
        if id.is_empty()
            || id.len() > 96
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'@' | b'-'))
        {
            return Err(AppError::new(format!(
                "invalid keyboard shortcut binding id `{id}`"
            )));
        }
        Ok(id.to_owned())
    }

    /// Normalize a chord override (`""` = clear, otherwise a canonical
    /// `ctrl-shift-f`-style string). The Host owns the exact spelling; the
    /// Shell validates chord names and ignores unparseable values.
    fn normalize_keymap_chord(chord: &str) -> AppResult<String> {
        let chord = chord.trim().to_ascii_lowercase().replace('+', "-");
        if chord.is_empty() {
            return Ok(String::new());
        }
        if chord.len() > 64
            || !chord
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err(AppError::new(format!(
                "invalid keyboard shortcut chord `{chord}`"
            )));
        }
        Ok(chord)
    }

    /// Persist one keyboard shortcut override (`[ui.keymap]`): an empty chord
    /// is an explicit clear (not "inherit"); a non-empty chord replaces the
    /// default. `docs/design/shortcuts.md` §5.
    pub fn set_keymap_binding(
        &mut self,
        binding_id: &str,
        chord: &str,
    ) -> AppResult<AppProjection> {
        let binding_id = Self::normalize_keymap_binding_id(binding_id)?;
        let chord = Self::normalize_keymap_chord(chord)?;
        if self
            .config_document
            .ui
            .keymap
            .get(&binding_id)
            .map(String::as_str)
            != Some(chord.as_str())
        {
            self.config_document.ui.keymap.insert(binding_id, chord);
            self.config_store
                .save(&self.config_document)
                .map_err(AppError::from_error)?;
        }
        Ok(self.projection())
    }

    /// Remove one override so the binding inherits its built-in default again.
    pub fn reset_keymap_binding(&mut self, binding_id: &str) -> AppResult<AppProjection> {
        let binding_id = Self::normalize_keymap_binding_id(binding_id)?;
        if self.config_document.ui.keymap.remove(&binding_id).is_some() {
            self.config_store
                .save(&self.config_document)
                .map_err(AppError::from_error)?;
        }
        Ok(self.projection())
    }

    /// Drop every keyboard shortcut override (restore all built-in defaults).
    pub fn reset_keymap_bindings(&mut self) -> AppResult<AppProjection> {
        if !self.config_document.ui.keymap.is_empty() {
            self.config_document.ui.keymap = BTreeMap::new();
            self.config_store
                .save(&self.config_document)
                .map_err(AppError::from_error)?;
        }
        Ok(self.projection())
    }

    pub fn update_settings_scrollback_lines(&mut self, value: &str) -> AppProjection {
        self.settings_scrollback_lines_text = value.to_owned();
        self.projection()
    }

    pub fn update_settings_scrollback_max_cells(&mut self, value: &str) -> AppProjection {
        self.settings_scrollback_max_cells_text = value.to_owned();
        self.projection()
    }

    /// Edits the "max parallel SFTP transfers" field (settings page).
    pub fn update_settings_sftp_max_parallel_transfers(&mut self, value: &str) -> AppProjection {
        self.settings_sftp_max_parallel_transfers_text = value.to_owned();
        self.projection()
    }

    /// Settings → Terminal：中键行为（0 = Paste，1 = Do nothing）。
    pub fn update_settings_terminal_middle_click(&mut self, index: i32) -> AppProjection {
        self.settings_terminal_middle_click = middle_click_from_index(index);
        self.settings_terminal_status = SettingsTerminalStatus::Hint;
        self.projection()
    }

    /// Settings → Terminal：右键行为（0 = Context menu，1 = Paste，2 = Do nothing）。
    pub fn update_settings_terminal_right_click(&mut self, index: i32) -> AppProjection {
        self.settings_terminal_right_click = right_click_from_index(index);
        self.settings_terminal_status = SettingsTerminalStatus::Hint;
        self.projection()
    }

    /// Settings → Terminal：多行粘贴策略（0 = Ask，1 = Paste，2 = Block）。
    pub fn update_settings_terminal_multi_line_paste(&mut self, index: i32) -> AppProjection {
        self.settings_terminal_multi_line_paste = multi_line_paste_from_index(index);
        self.settings_terminal_status = SettingsTerminalStatus::Hint;
        self.projection()
    }

    /// Settings → Terminal：选区结束自动复制。
    pub fn update_settings_terminal_auto_copy(&mut self, enabled: bool) -> AppProjection {
        self.settings_terminal_auto_copy = enabled;
        self.settings_terminal_status = SettingsTerminalStatus::Hint;
        self.projection()
    }

    /// Settings → Terminal：超宽行显示模式（0 = 截断，1 = 自动换行）。
    pub fn update_settings_terminal_wide_line_mode(&mut self, index: i32) -> AppProjection {
        self.settings_terminal_wide_line_mode = wide_line_mode_from_index(index);
        self.settings_terminal_status = SettingsTerminalStatus::Hint;
        self.projection()
    }

    /// Saves the "max parallel SFTP transfers" setting and applies it to the
    /// running transfer worker.
    pub fn save_settings_sftp(&mut self) -> AppResult<AppProjection> {
        let requested = self
            .settings_sftp_max_parallel_transfers_text
            .trim()
            .parse::<usize>()
            .unwrap_or(0);
        if !(yshell_config::SFTP_MAX_PARALLEL_TRANSFERS_MIN
            ..=yshell_config::SFTP_MAX_PARALLEL_TRANSFERS_MAX)
            .contains(&requested)
        {
            self.set_status_kind(
                "settings-sftp-invalid-parallel-transfers",
                format!(
                    "The number of parallel SFTP transfers must be between {} and {}.",
                    yshell_config::SFTP_MAX_PARALLEL_TRANSFERS_MIN,
                    yshell_config::SFTP_MAX_PARALLEL_TRANSFERS_MAX
                ),
                self.settings_sftp_max_parallel_transfers_text.clone(),
                String::new(),
            );
            return Ok(self.projection());
        }
        self.config_document.ui.sftp_max_parallel_transfers = requested;
        self.config_store
            .save(&self.config_document)
            .map_err(AppError::from_error)?;
        self.set_sftp_parallel_transfer_limit(requested);
        self.settings_sftp_max_parallel_transfers_text = requested.to_string();
        self.set_status_kind(
            "settings-sftp-saved",
            format!("SFTP transfers now run {requested} at a time."),
            requested.to_string(),
            String::new(),
        );
        // Save = save and close Settings.
        self.settings_appearance_visible = false;
        self.theme_editor = None;
        Ok(self.projection())
    }

    /// Applies the parallel-transfer limit to the running transfer worker.
    pub fn set_sftp_parallel_transfer_limit(&mut self, limit: usize) {
        let limit = yshell_config::clamp_sftp_max_parallel_transfers(limit);
        self.settings_sftp_max_parallel_transfers_text = limit.to_string();
        if let Some(handle) = self.sftp_jobs.as_ref() {
            handle.set_parallel_limit(limit);
        }
    }

    pub fn reset_settings_terminal_defaults(&mut self) -> AppProjection {
        self.settings_scrollback_lines_text = DEFAULT_SCROLLBACK_LINES.to_string();
        self.settings_scrollback_max_cells_text = DEFAULT_SCROLLBACK_MAX_CELLS.to_string();
        // D37：Reset defaults 一并重置终端交互项。
        self.settings_terminal_middle_click = MiddleClickAction::default();
        self.settings_terminal_right_click = RightClickAction::default();
        self.settings_terminal_multi_line_paste = MultiLinePastePolicy::default();
        self.settings_terminal_auto_copy = false;
        self.settings_terminal_wide_line_mode = WideLineMode::default();
        self.settings_terminal_status = SettingsTerminalStatus::DefaultsLoaded;
        self.projection()
    }

    pub fn save_settings_terminal(&mut self) -> AppResult<AppProjection> {
        let scrollback_lines = match parse_settings_usize(
            SettingsTerminalField::ScrollbackLines,
            &self.settings_scrollback_lines_text,
            SETTINGS_SCROLLBACK_LINES_MIN,
            SETTINGS_SCROLLBACK_LINES_MAX,
        ) {
            Ok(value) => value,
            Err(status) => {
                self.settings_terminal_status = status;
                return Ok(self.projection());
            }
        };
        let scrollback_max_cells = match parse_settings_usize(
            SettingsTerminalField::ScrollbackMaxCells,
            &self.settings_scrollback_max_cells_text,
            SETTINGS_SCROLLBACK_MAX_CELLS_MIN,
            SETTINGS_SCROLLBACK_MAX_CELLS_MAX,
        ) {
            Ok(value) => value,
            Err(status) => {
                self.settings_terminal_status = status;
                return Ok(self.projection());
            }
        };

        let terminal = TerminalProfile {
            scrollback_lines,
            scrollback_max_cells,
            color_scheme: self.config_document.terminal.color_scheme.clone(),
            ..self.config_document.terminal.clone()
        };
        self.config_document.terminal = terminal.clone();
        // D37：终端交互项保存在 `[ui]`，且对新旧终端立即生效。
        self.config_document.ui.terminal_middle_click = self.settings_terminal_middle_click;
        self.config_document.ui.terminal_right_click = self.settings_terminal_right_click;
        self.config_document.ui.terminal_multi_line_paste = self.settings_terminal_multi_line_paste;
        self.config_document.ui.terminal_auto_copy = self.settings_terminal_auto_copy;
        let wide_line_mode_changed = self.config_document.ui.terminal_wide_line_mode
            != self.settings_terminal_wide_line_mode;
        self.config_document.ui.terminal_wide_line_mode = self.settings_terminal_wide_line_mode;
        self.config_store
            .save(&self.config_document)
            .map_err(AppError::from_error)?;
        let wrap_wide_lines = self.settings_terminal_wide_line_mode == WideLineMode::Wrap;
        for runtime in self.sessions.values_mut() {
            runtime.configure_terminal_limits(&terminal);
            runtime.set_wide_line_mode(wrap_wide_lines);
        }
        if wide_line_mode_changed {
            self.refresh_terminal_search_for_active_session();
        }
        self.settings_scrollback_lines_text = scrollback_lines.to_string();
        self.settings_scrollback_max_cells_text = scrollback_max_cells.to_string();
        self.settings_terminal_status = SettingsTerminalStatus::Saved {
            lines: scrollback_lines,
            max_cells: scrollback_max_cells,
        };
        let status_text = self.settings_terminal_status.legacy_text();
        self.set_status_kind(
            "settings-terminal-saved",
            status_text,
            scrollback_lines.to_string(),
            scrollback_max_cells.to_string(),
        );
        // Save = save and close Settings.
        self.settings_appearance_visible = false;
        self.theme_editor = None;
        Ok(self.projection())
    }

    pub fn toggle_sftp(&mut self) -> AppProjection {
        self.toggle_panel_or_status(PanelId::Sftp)
    }

    pub fn toggle_tunnels(&mut self) -> AppProjection {
        self.toggle_panel_or_status(PanelId::Tunnels)
    }

    pub fn toggle_commands(&mut self) -> AppProjection {
        self.toggle_panel_or_status(PanelId::QuickCommands)
    }

    /// 旧版布尔开关的兼容入口（失败时把错误写进状态栏文本）。
    fn toggle_panel_or_status(&mut self, panel: PanelId) -> AppProjection {
        match self.toggle_panel_visible(panel) {
            Ok(projection) => projection,
            Err(error) => {
                let detail = error.to_string();
                self.set_status_kind(
                    "panel-layout-error",
                    format!("Panel layout error: {detail}"),
                    detail,
                    String::new(),
                );
                self.projection()
            }
        }
    }

    pub(crate) fn tunnels_summary_parts(&self) -> (&'static str, String) {
        match self
            .active_session_id
            .as_ref()
            .and_then(|id| self.sessions.get(id))
        {
            Some(session) => {
                if session.ssh_config.tunnels.is_empty() {
                    ("none", String::new())
                } else {
                    let rows = session
                        .ssh_config
                        .tunnels
                        .iter()
                        .take(4)
                        .map(tunnel_config_summary)
                        .collect::<Vec<_>>()
                        .join("\n");
                    ("rows", rows)
                }
            }
            None => ("no-active", String::new()),
        }
    }

    pub(crate) fn resolved_terminal_profile_for_runtime(
        &self,
        runtime: &SessionRuntime,
    ) -> TerminalProfile {
        match &runtime.source {
            SessionSource::SavedSession { profile_id } => self
                .config_document
                .resolve_session(profile_id)
                .map(|resolved| resolved.terminal)
                .unwrap_or_else(|| self.config_document.terminal.clone()),
            SessionSource::QuickConnect
            | SessionSource::Manual
            | SessionSource::Draft
            | SessionSource::Local
            | SessionSource::Provider { .. } => self.config_document.terminal.clone(),
        }
    }

    pub(crate) fn configure_runtime_terminal_limits(&self, runtime: &mut SessionRuntime) {
        let terminal = self.resolved_terminal_profile_for_runtime(runtime);
        runtime.configure_terminal_limits(&terminal);
        runtime.set_wide_line_mode(
            self.config_document.ui.terminal_wide_line_mode == WideLineMode::Wrap,
        );
    }
}

/// Settings-dialog field ids for terminal validation messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingsTerminalField {
    ScrollbackLines,
    ScrollbackMaxCells,
}

impl SettingsTerminalField {
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::ScrollbackLines => "scrollback-lines",
            Self::ScrollbackMaxCells => "scrollback-max-cells",
        }
    }

    pub(crate) const fn legacy_label(self) -> &'static str {
        match self {
            Self::ScrollbackLines => "Scrollback lines",
            Self::ScrollbackMaxCells => "Scrollback memory cap",
        }
    }
}

/// Settings → Terminal 中键下拉索引 → 行为（与 settings 页下拉顺序一致）。
fn middle_click_from_index(index: i32) -> MiddleClickAction {
    match index {
        1 => MiddleClickAction::DoNothing,
        _ => MiddleClickAction::Paste,
    }
}

/// Settings → Terminal 右键下拉索引 → 行为。
fn right_click_from_index(index: i32) -> RightClickAction {
    match index {
        1 => RightClickAction::Paste,
        2 => RightClickAction::DoNothing,
        _ => RightClickAction::ContextMenu,
    }
}

/// Settings → Terminal 多行粘贴下拉索引 → 策略。
fn multi_line_paste_from_index(index: i32) -> MultiLinePastePolicy {
    match index {
        1 => MultiLinePastePolicy::Paste,
        2 => MultiLinePastePolicy::Block,
        _ => MultiLinePastePolicy::Ask,
    }
}

/// Settings → Terminal 超宽行模式下拉索引 → 策略。
fn wide_line_mode_from_index(index: i32) -> WideLineMode {
    match index {
        1 => WideLineMode::Wrap,
        _ => WideLineMode::Truncate,
    }
}

/// Value-only status shown under the terminal settings form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SettingsTerminalStatus {
    Hint,
    DefaultsLoaded,
    Empty {
        field: SettingsTerminalField,
    },
    NotNumber {
        field: SettingsTerminalField,
    },
    OutOfRange {
        field: SettingsTerminalField,
        minimum: usize,
        maximum: usize,
    },
    Saved {
        lines: usize,
        max_cells: usize,
    },
}

impl SettingsTerminalStatus {
    pub(crate) const fn kind_id(&self) -> &'static str {
        match self {
            Self::Hint => "hint",
            Self::DefaultsLoaded => "defaults-loaded",
            Self::Empty { .. } => "empty",
            Self::NotNumber { .. } => "not-number",
            Self::OutOfRange { .. } => "out-of-range",
            Self::Saved { .. } => "saved",
        }
    }

    pub(crate) fn field_id(&self) -> &'static str {
        match self {
            Self::Empty { field } | Self::NotNumber { field } | Self::OutOfRange { field, .. } => {
                field.id()
            }
            Self::Hint | Self::DefaultsLoaded | Self::Saved { .. } => "",
        }
    }

    pub(crate) fn value_text(&self) -> String {
        match self {
            Self::OutOfRange { minimum, .. } => minimum.to_string(),
            Self::Saved { lines, .. } => lines.to_string(),
            Self::Hint | Self::DefaultsLoaded | Self::Empty { .. } | Self::NotNumber { .. } => {
                String::new()
            }
        }
    }

    pub(crate) fn limit_text(&self) -> String {
        match self {
            Self::OutOfRange { maximum, .. } => maximum.to_string(),
            Self::Saved { max_cells, .. } => max_cells.to_string(),
            Self::Hint | Self::DefaultsLoaded | Self::Empty { .. } | Self::NotNumber { .. } => {
                String::new()
            }
        }
    }

    /// English sentence kept only for the not-yet-migrated status bar channel.
    pub(crate) fn legacy_text(&self) -> String {
        match self {
            Self::Hint => {
                "Save terminal settings to apply the scrollback limits to existing sessions."
                    .to_owned()
            }
            Self::DefaultsLoaded => "Defaults loaded. Click Save to apply.".to_owned(),
            Self::Empty { field } => format!("{} must not be empty.", field.legacy_label()),
            Self::NotNumber { field } => {
                format!("{} must be a whole number.", field.legacy_label())
            }
            Self::OutOfRange {
                field,
                minimum,
                maximum,
            } => format!(
                "{} must be between {minimum} and {maximum}.",
                field.legacy_label()
            ),
            Self::Saved { lines, max_cells } => {
                format!("Saved terminal settings: scrollback={lines} lines, cap={max_cells} cells.")
            }
        }
    }
}

pub(crate) const SETTINGS_SCROLLBACK_LINES_MIN: usize = 100;

pub(crate) const SETTINGS_SCROLLBACK_LINES_MAX: usize = 1_000_000;

pub(crate) const SETTINGS_SCROLLBACK_MAX_CELLS_MIN: usize = 100_000;

pub(crate) const SETTINGS_SCROLLBACK_MAX_CELLS_MAX: usize = 100_000_000;

/// Validates a terminal settings text field against an inclusive range.
pub(crate) fn parse_settings_usize(
    field: SettingsTerminalField,
    value: &str,
    minimum: usize,
    maximum: usize,
) -> Result<usize, SettingsTerminalStatus> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(SettingsTerminalStatus::Empty { field });
    }
    let parsed = trimmed
        .parse::<usize>()
        .map_err(|_| SettingsTerminalStatus::NotNumber { field })?;
    if parsed < minimum || parsed > maximum {
        return Err(SettingsTerminalStatus::OutOfRange {
            field,
            minimum,
            maximum,
        });
    }
    Ok(parsed)
}

// --- N3 Phase 1：面板布局模型与断点纯函数 -----------------------------------
//
// 设计：docs/product/yshell-next-n3-panels.md §1/§2。本段做三件事：
// 1. 把 C0 的 `UiProfile.layout` 读成可操作的 [`PanelLayoutModel`]，变更加
//    清洗后写回配置（全局一套，所有窗口共享）；
// 2. 把窗口宽度断点判定收敛为纯函数（`nav_rail_active`/`dock_toggle_visible`/
//    `dock_auto_collapsed` 等）：Phase 2 由 Rust 投影下发，消除 `main_window`
//    里 `window.width` ↔ 布局属性往返绑定造成的 binding-loop 告警；
// 3. `AppRuntime` 的读写入口（Phase 2 由 bootstrap 回调消费）。

/// 全宽布局断点：≥1280px 两栏按记忆宽度显示。
pub(crate) const BREAKPOINT_FULL_LAYOUT: f32 = 1280.0;
/// 窄窗自动折叠断点（§4.2：<1120px）。
pub(crate) const BREAKPOINT_DOCK_COLLAPSE: f32 = 1120.0;
/// 左栏图标条断点（§4.2：<960px）。
pub(crate) const BREAKPOINT_NAV_RAIL: f32 = 960.0;
/// 图标条宽度（`Theme.nav-rail-width` 的 Rust 侧镜像，legacy）。
#[allow(dead_code)]
pub(crate) const NAV_RAIL_WIDTH: f32 = 48.0;
/// D40 左右最外侧 Tool Stripe 图标按钮栏宽度（固定 36px）。
pub(crate) const STRIPE_WIDTH: f32 = 36.0;
/// 左栏宽度范围（左 200–420）。
pub(crate) const LEFT_WIDTH_MIN: u32 = 200;
pub(crate) const LEFT_WIDTH_MAX: u32 = 420;
/// 右栏宽度范围（右 240–480）。
pub(crate) const RIGHT_WIDTH_MIN: u32 = 240;
pub(crate) const RIGHT_WIDTH_MAX: u32 = 480;
/// 底栏高度范围（下 140–520）。
pub(crate) const BOTTOM_HEIGHT_MIN: u32 = 140;
pub(crate) const BOTTOM_HEIGHT_MAX: u32 = 520;
/// 默认区域尺寸（左 260 / 右 280 / 下 260）。
pub(crate) const DEFAULT_LEFT_WIDTH: u32 = 260;
pub(crate) const DEFAULT_RIGHT_WIDTH: u32 = 280;
pub(crate) const DEFAULT_BOTTOM_HEIGHT: u32 = 260;
/// 中间工作区保留的最小宽高，避免底栏或侧栏把终端压没。
pub(crate) const WORKSPACE_MIN_HEIGHT: f32 = 120.0;
/// 分栏比例范围（0.20..0.80）。
pub(crate) const SPLIT_RATIO_MIN: f32 = 0.20;
pub(crate) const SPLIT_RATIO_MAX: f32 = 0.80;
#[allow(dead_code)]
pub(crate) const SPLIT_RATIO_GAP_MIN: f32 = 0.05;

/// D40 可停靠面板的规范顺序（`PanelId::Local` 融合在 SFTP 内部，不再独立停靠）。
pub(crate) const DOCKABLE_PANELS: [PanelId; 6] = [
    PanelId::Sessions,
    PanelId::Sftp,
    PanelId::Transfers,
    PanelId::Tunnels,
    PanelId::QuickCommands,
    PanelId::Plugins,
];

/// 面板的当前显示区域：左 / 右 / 下 / 隐藏。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PanelPlacement {
    Left,
    Right,
    Bottom,
    #[allow(dead_code)]
    Hidden,
}

impl PanelPlacement {
    /// 稳定的投影 id（供 Slint 侧枚举/字符串使用）。
    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Bottom => "bottom",
            Self::Hidden => "hidden",
        }
    }
}

impl From<PanelSide> for PanelPlacement {
    fn from(side: PanelSide) -> Self {
        match side {
            PanelSide::Left => Self::Left,
            PanelSide::Right => Self::Right,
            PanelSide::Bottom => Self::Bottom,
        }
    }
}

/// D40 默认槽位归属。
pub(crate) const fn default_slot(panel: PanelId) -> DockSlot {
    match panel {
        PanelId::Sessions => DockSlot::LeftTop,
        PanelId::Sftp | PanelId::Local => DockSlot::BottomLeft,
        PanelId::Transfers => DockSlot::BottomRight,
        PanelId::Tunnels => DockSlot::RightTop,
        PanelId::QuickCommands => DockSlot::RightBottom,
        PanelId::Plugins => DockSlot::LeftBottom,
    }
}

/// 面板在图标条上的图标标识与标签。
pub(crate) const fn panel_stripe_meta(panel: PanelId) -> (&'static str, &'static str) {
    match panel {
        PanelId::Sessions => ("sessions", "Sessions"),
        PanelId::Sftp | PanelId::Local => ("sftp", "SFTP"),
        PanelId::Transfers => ("transfers", "Transfers"),
        PanelId::Tunnels => ("tunnels", "Tunnels"),
        PanelId::QuickCommands => ("commands", "Quick Commands"),
        PanelId::Plugins => ("plugins", "Plugins"),
    }
}

// ---------------------------------------------------------------- 断点纯函数

#[cfg(test)]
pub(crate) fn nav_rail_active(window_width: f32, nav_user_expanded: bool) -> bool {
    window_width < BREAKPOINT_NAV_RAIL && !nav_user_expanded
}

pub(crate) fn nav_rail_available(window_width: f32) -> bool {
    window_width < BREAKPOINT_NAV_RAIL
}

pub(crate) fn dock_toggle_visible(window_width: f32) -> bool {
    window_width < BREAKPOINT_DOCK_COLLAPSE
}

pub(crate) fn layout_squeeze_ratio(window_width: f32) -> f32 {
    ((window_width - BREAKPOINT_DOCK_COLLAPSE)
        / (BREAKPOINT_FULL_LAYOUT - BREAKPOINT_DOCK_COLLAPSE))
        .clamp(0.0, 1.0)
}

pub(crate) fn layout_drag_scale(window_width: f32) -> f32 {
    if window_width >= BREAKPOINT_FULL_LAYOUT || window_width < BREAKPOINT_DOCK_COLLAPSE {
        1.0
    } else {
        layout_squeeze_ratio(window_width).max(0.001)
    }
}

fn squeezed_side_width(window_width: f32, panel_width: f32, width_min: f32) -> f32 {
    if window_width >= BREAKPOINT_FULL_LAYOUT || window_width < BREAKPOINT_DOCK_COLLAPSE {
        panel_width
    } else {
        width_min + (panel_width - width_min) * layout_squeeze_ratio(window_width)
    }
}

pub(crate) fn auto_collapsed_side(
    window_width: f32,
    persisted: Option<PanelSide>,
) -> Option<PanelSide> {
    if window_width < BREAKPOINT_DOCK_COLLAPSE {
        match persisted {
            Some(PanelSide::Left) => Some(PanelSide::Left),
            _ => Some(PanelSide::Right),
        }
    } else {
        None
    }
}

/// 区域外框尺寸边界（左宽 / 右宽 / 底高）。
pub(crate) const fn side_width_bounds(side: PanelSide) -> (u32, u32) {
    match side {
        PanelSide::Left => (LEFT_WIDTH_MIN, LEFT_WIDTH_MAX),
        PanelSide::Right => (RIGHT_WIDTH_MIN, RIGHT_WIDTH_MAX),
        PanelSide::Bottom => (BOTTOM_HEIGHT_MIN, BOTTOM_HEIGHT_MAX),
    }
}

/// 把拖拽/配置里的区域尺寸夹取到对应范围（非有限值回退默认值）。
pub(crate) fn clamp_side_width(side: PanelSide, size: f32) -> u32 {
    let (minimum, maximum) = side_width_bounds(side);
    let default = match side {
        PanelSide::Left => DEFAULT_LEFT_WIDTH,
        PanelSide::Right => DEFAULT_RIGHT_WIDTH,
        PanelSide::Bottom => DEFAULT_BOTTOM_HEIGHT,
    };
    let rounded = if size.is_finite() {
        size.round()
    } else {
        default as f32
    };
    rounded.clamp(minimum as f32, maximum as f32) as u32
}

pub(crate) fn clamp_split_ratio(ratio: f32, default: f32) -> f32 {
    if ratio.is_finite() {
        ratio.clamp(SPLIT_RATIO_MIN, SPLIT_RATIO_MAX)
    } else {
        default
    }
}

/// 面板布局模型（D40：6 槽位图标条 + Left/Right/Bottom 三向停靠）。
///
/// * 每个可停靠面板属于 6 个 [`DockSlot`] 之一；
/// * 每个槽位最多激活 1 个面板（同槽位点击切换，再点已激活收起）；
/// * 配对槽位（LT/LB、RT/RB、BL/BR）单开占满整边，同开按区域比例分栏；
/// * 宽高与分栏比例按区域独立记忆，切换/隐藏/移动面板均不丢失比例。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PanelLayoutModel {
    layout: LayoutProfile,
}

impl PanelLayoutModel {
    /// 从配置读取并清洗（不修改入参）。
    pub(crate) fn from_layout(layout: &LayoutProfile) -> Self {
        Self {
            layout: sanitize_layout(layout),
        }
    }

    /// 清洗后的布局（只读）。
    pub(crate) fn layout(&self) -> &LayoutProfile {
        &self.layout
    }

    /// 面板当前归属的槽位。
    pub(crate) fn slot_of(&self, panel: PanelId) -> DockSlot {
        self.layout
            .panel_slots
            .get(&panel)
            .copied()
            .unwrap_or_else(|| default_slot(panel))
    }

    /// 指定槽位当前激活的面板（无则 `None`）。
    pub(crate) fn active_in_slot(&self, slot: DockSlot) -> Option<PanelId> {
        self.layout.active_slots.get(&slot).copied()
    }

    /// 面板当前是否处于打开显示状态。
    pub(crate) fn is_active(&self, panel: PanelId) -> bool {
        let slot = self.slot_of(panel);
        self.active_in_slot(slot) == Some(panel)
    }

    /// 面板当前显示落位（未激活时返回 `Hidden`）。
    #[allow(dead_code)]
    pub(crate) fn placement(&self, panel: PanelId) -> PanelPlacement {
        if self.is_active(panel) {
            PanelPlacement::from(self.slot_of(panel).side())
        } else {
            PanelPlacement::Hidden
        }
    }

    /// 兼容查询：6 槽位模型中折叠统一为收起（隐藏），始终返回 `false`。
    #[allow(dead_code)]
    pub(crate) fn collapsed(&self, _panel: PanelId) -> bool {
        false
    }

    /// 设置区域外框尺寸（Left 宽 / Right 宽 / Bottom 高）。
    pub(crate) fn set_width(&mut self, side: PanelSide, size: f32) {
        let clamped = clamp_side_width(side, size);
        match side {
            PanelSide::Left => self.layout.left_width = clamped,
            PanelSide::Right => self.layout.right_width = clamped,
            PanelSide::Bottom => self.layout.bottom_height = clamped,
        }
    }

    /// 读取区域内部分割比例（LT/RT/BL 占比）。
    #[allow(dead_code)]
    pub(crate) fn split_ratio(&self, side: PanelSide) -> f32 {
        match side {
            PanelSide::Left => self.layout.left_split_ratio,
            PanelSide::Right => self.layout.right_split_ratio,
            PanelSide::Bottom => self.layout.bottom_split_ratio,
        }
    }

    /// 设置区域内部分割比例（0.20..0.80）。
    pub(crate) fn set_split_ratio(&mut self, side: PanelSide, ratio: f32) -> bool {
        let default = match side {
            PanelSide::Bottom => 0.62,
            PanelSide::Left | PanelSide::Right => 0.5,
        };
        let clamped = clamp_split_ratio(ratio, default);
        let field = match side {
            PanelSide::Left => &mut self.layout.left_split_ratio,
            PanelSide::Right => &mut self.layout.right_split_ratio,
            PanelSide::Bottom => &mut self.layout.bottom_split_ratio,
        };
        if (*field - clamped).abs() < 0.0005 {
            return false;
        }
        *field = clamped;
        true
    }

    /// 切换槽位中的面板：若已激活则收起，否则激活（同槽位其它面板自动切换出去）。
    pub(crate) fn toggle_panel(&mut self, panel: PanelId) -> bool {
        if !DOCKABLE_PANELS.contains(&panel) {
            return false;
        }
        let slot = self.slot_of(panel);
        if self.active_in_slot(slot) == Some(panel) {
            self.layout.active_slots.remove(&slot);
        } else {
            self.layout.active_slots.insert(slot, panel);
        }
        true
    }

    /// 确保面板处于激活显示状态（在其归属槽位中打开）。
    pub(crate) fn show_panel(&mut self, panel: PanelId) -> bool {
        if !DOCKABLE_PANELS.contains(&panel) {
            return false;
        }
        let slot = self.slot_of(panel);
        if self.active_in_slot(slot) == Some(panel) {
            return false;
        }
        self.layout.active_slots.insert(slot, panel);
        true
    }

    /// 隐藏面板（若正在其槽位激活则移除激活态；保留槽位归属与区域比例）。
    pub(crate) fn hide(&mut self, panel: PanelId) -> bool {
        let slot = self.slot_of(panel);
        if self.active_in_slot(slot) == Some(panel) {
            self.layout.active_slots.remove(&slot);
            true
        } else {
            false
        }
    }

    /// 移动面板到目标槽位（若原槽位正激活此面板，则在新槽位保持激活；绝不重置任何宽高与比例）。
    pub(crate) fn move_to_slot(&mut self, panel: PanelId, target: DockSlot) -> bool {
        if !DOCKABLE_PANELS.contains(&panel) {
            return false;
        }
        let prev = self.slot_of(panel);
        if prev == target {
            return false;
        }
        let was_active = self.active_in_slot(prev) == Some(panel);
        if was_active {
            self.layout.active_slots.remove(&prev);
        }
        self.layout.panel_slots.insert(panel, target);
        if was_active {
            self.layout.active_slots.insert(target, panel);
        }
        true
    }

    /// 兼容旧 `move_to(panel, side, index)`：按侧与索引映射到对应槽位并激活。
    pub(crate) fn move_to(
        &mut self,
        panel: PanelId,
        side: PanelSide,
        index: Option<usize>,
    ) -> bool {
        let target = match (side, index) {
            (PanelSide::Left, Some(i)) if i > 0 => DockSlot::LeftBottom,
            (PanelSide::Left, _) => DockSlot::LeftTop,
            (PanelSide::Right, Some(i)) if i > 0 => DockSlot::RightBottom,
            (PanelSide::Right, _) => DockSlot::RightTop,
            (PanelSide::Bottom, Some(i)) if i > 0 => DockSlot::BottomRight,
            (PanelSide::Bottom, _) => DockSlot::BottomLeft,
        };
        let moved = self.move_to_slot(panel, target);
        let shown = self.show_panel(panel);
        moved || shown
    }

    /// 兼容折叠操作：折叠即收起该面板。
    pub(crate) fn set_collapsed(&mut self, panel: PanelId, collapsed: bool) -> bool {
        if collapsed {
            self.hide(panel)
        } else {
            self.show_panel(panel)
        }
    }

    pub(crate) fn toggle_collapsed(&mut self, panel: PanelId) -> bool {
        self.toggle_panel(panel);
        !self.is_active(panel)
    }

    /// 记忆窄窗自动折叠的一侧。
    pub(crate) fn set_auto_collapsed_side(&mut self, side: Option<PanelSide>) -> bool {
        if self.layout.narrow_collapsed_side == side {
            return false;
        }
        self.layout.narrow_collapsed_side = side;
        true
    }
}

/// 读取清洗：补全 5 个可停靠面板的默认槽位、校验激活态、夹取宽高与分栏比例。
fn sanitize_layout(layout: &LayoutProfile) -> LayoutProfile {
    let mut panel_slots = layout.panel_slots.clone();
    panel_slots.remove(&PanelId::Local);
    for panel in DOCKABLE_PANELS {
        panel_slots
            .entry(panel)
            .or_insert_with(|| default_slot(panel));
    }

    let mut active_slots = std::collections::BTreeMap::new();
    for (&slot, &panel) in &layout.active_slots {
        if DOCKABLE_PANELS.contains(&panel) && panel_slots.get(&panel) == Some(&slot) {
            active_slots.insert(slot, panel);
        }
    }

    // Legacy left/right stacks kept sanitized for serialization stability.
    let mut seen = BTreeSet::new();
    let mut left = Vec::new();
    let mut right = Vec::new();
    for slot in &layout.left {
        if DOCKABLE_PANELS.contains(&slot.panel) && seen.insert(slot.panel) {
            left.push(*slot);
        }
    }
    for slot in &layout.right {
        if DOCKABLE_PANELS.contains(&slot.panel) && seen.insert(slot.panel) {
            right.push(*slot);
        }
    }

    LayoutProfile {
        left,
        right,
        left_ratios: layout.left_ratios.clone(),
        right_ratios: layout.right_ratios.clone(),
        left_width: clamp_side_width(PanelSide::Left, layout.left_width as f32),
        right_width: clamp_side_width(PanelSide::Right, layout.right_width as f32),
        bottom_height: clamp_side_width(PanelSide::Bottom, layout.bottom_height as f32),
        left_split_ratio: clamp_split_ratio(layout.left_split_ratio, 0.5),
        right_split_ratio: clamp_split_ratio(layout.right_split_ratio, 0.5),
        bottom_split_ratio: clamp_split_ratio(layout.bottom_split_ratio, 0.62),
        panel_slots,
        active_slots,
        narrow_collapsed_side: layout.narrow_collapsed_side,
    }
}

// --------------------------------------------------- AppRuntime 读写入口

impl AppRuntime {
    /// 读取全局面板布局（`[ui.layout]`）。
    pub fn panel_layout(&self) -> PanelLayoutModel {
        PanelLayoutModel::from_layout(&self.config_document.ui.layout)
    }

    /// 布局有变化时落盘并返回新投影（无变化不写盘）。
    fn persist_panel_layout(&mut self, model: PanelLayoutModel) -> AppResult<AppProjection> {
        let was_sftp_visible = self.panel_visible(PanelId::Sftp);
        let layout = model.layout().clone();
        if layout != self.config_document.ui.layout {
            self.config_document.ui.layout = layout;
            self.config_store
                .save(&self.config_document)
                .map_err(AppError::from_error)?;
        }
        let is_sftp_visible = self.panel_visible(PanelId::Sftp);
        if was_sftp_visible != is_sftp_visible {
            self.on_sftp_dock_visibility_changed(is_sftp_visible);
        }
        Ok(self.projection())
    }

    /// 移动面板到 6 个槽位之一（拖拽或 `Move to` 菜单）。
    pub fn move_panel_to_slot(
        &mut self,
        panel: PanelId,
        slot: DockSlot,
    ) -> AppResult<AppProjection> {
        let mut model = self.panel_layout();
        model.move_to_slot(panel, slot);
        self.persist_panel_layout(model)
    }

    /// 兼容旧回调：移动到指定侧。
    pub fn move_panel(
        &mut self,
        panel: PanelId,
        side: PanelSide,
        index: Option<usize>,
    ) -> AppResult<AppProjection> {
        let mut model = self.panel_layout();
        model.move_to(panel, side, index);
        self.persist_panel_layout(model)
    }

    /// 面板关闭按钮 / Hide：收起该面板。
    pub fn hide_panel(&mut self, panel: PanelId) -> AppResult<AppProjection> {
        let mut model = self.panel_layout();
        model.hide(panel);
        self.persist_panel_layout(model)
    }

    /// 面板 Collapse/Expand（6 槽位模型中映射为收起/展开）。
    pub fn toggle_panel_collapsed(&mut self, panel: PanelId) -> AppResult<AppProjection> {
        let mut model = self.panel_layout();
        model.toggle_collapsed(panel);
        self.persist_panel_layout(model)
    }

    pub fn set_panel_collapsed(
        &mut self,
        panel: PanelId,
        collapsed: bool,
    ) -> AppResult<AppProjection> {
        let mut model = self.panel_layout();
        model.set_collapsed(panel, collapsed);
        self.persist_panel_layout(model)
    }
}

// --- D40 内容区 px 布局（Rust 计算 → 投影下发）--------------------------------

#[allow(dead_code)]
pub(crate) const PANEL_COLLAPSED_HEIGHT: f32 = 44.0;
/// 同区域配对面板之间的分栏把手厚度（4px）。
pub(crate) const PANEL_HANDLE_HEIGHT: f32 = 4.0;
#[allow(dead_code)]
pub(crate) const PANEL_CARD_INSET: f32 = 0.0;
/// 展开面板最小尺寸（高/宽）。
pub(crate) const PANEL_MIN_HEIGHT: f32 = 120.0;
pub(crate) const PANEL_MIN_WIDTH: f32 = 160.0;
/// 内容区尺寸兜底（Slint 首次布局回调前；1440×900 减去菜单栏/状态栏）。
pub(crate) const DEFAULT_PANEL_AREA: (f32, f32) = (1440.0, 794.0);

const fn other_side(side: PanelSide) -> PanelSide {
    match side {
        PanelSide::Left => PanelSide::Right,
        PanelSide::Right | PanelSide::Bottom => PanelSide::Left,
    }
}

/// 单个面板框的 px 几何（相对内容区左上角）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PanelFrameView {
    pub panel: PanelId,
    pub slot: DockSlot,
    pub placement: PanelPlacement,
    pub collapsed: bool,
    pub visible: bool,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// 图标条按钮视图（投影给左右 Tool Stripe）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StripeButtonView {
    pub panel: PanelId,
    pub slot: DockSlot,
    pub active: bool,
}

/// 一个分栏手柄的 px 几何（相对内容区左上角）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PanelSplitHandleView {
    pub side: PanelSide,
    pub boundary: usize,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// 拖拽面板时的目标槽位高亮框。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PanelDragIndicatorView {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// 拖拽中的面板（内存态）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PanelDragState {
    pub panel: PanelId,
    pub target: Option<DockSlot>,
}

/// 内容区布局视图（投影给 Slint 的纯数据）。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PanelLayoutView {
    pub frames: Vec<PanelFrameView>,
    pub stripe_buttons: Vec<StripeButtonView>,
    pub stripe_width: f32,
    /// 模型记忆的尺寸（拖拽预览时用于把手换算）。
    pub left_width: f32,
    pub right_width: f32,
    pub bottom_height: f32,
    /// 最终有效尺寸（隐藏时为 0）。
    pub left_effective_width: f32,
    pub right_effective_width: f32,
    pub bottom_effective_height: f32,
    /// 同侧配对槽位同开时的内部分割比例（LT / RT / BL 占比，0.20..0.80）。
    pub left_split_ratio: f32,
    pub right_split_ratio: f32,
    pub bottom_split_ratio: f32,
    pub sftp_docked_bottom: bool,
    pub rail_active: bool,
    pub rail_available: bool,
    pub dock_toggle_visible: bool,
    pub right_collapsed: bool,
    pub drag_scale: f32,
    pub split_handles: Vec<PanelSplitHandleView>,
    pub drag_indicator: Option<PanelDragIndicatorView>,
}

impl PanelLayoutView {
    pub(crate) fn frame(&self, panel: PanelId) -> Option<&PanelFrameView> {
        self.frames.iter().find(|frame| frame.panel == panel)
    }
}

/// 计算 D40 6 槽位内容区布局（纯函数）。
pub(crate) fn compute_panel_layout(
    raw_layout: &LayoutProfile,
    area_width: f32,
    area_height: f32,
    user_expanded_side: Option<PanelSide>,
) -> PanelLayoutView {
    let layout = sanitize_layout(raw_layout);
    let area_width = if area_width.is_finite() {
        area_width.max(0.0)
    } else {
        DEFAULT_PANEL_AREA.0
    };
    let area_height = if area_height.is_finite() {
        area_height.max(0.0)
    } else {
        DEFAULT_PANEL_AREA.1
    };

    let left_top = layout.active_slots.get(&DockSlot::LeftTop).copied();
    let left_bottom = layout.active_slots.get(&DockSlot::LeftBottom).copied();
    let right_top = layout.active_slots.get(&DockSlot::RightTop).copied();
    let right_bottom = layout.active_slots.get(&DockSlot::RightBottom).copied();
    let bottom_left = layout.active_slots.get(&DockSlot::BottomLeft).copied();
    let bottom_right = layout.active_slots.get(&DockSlot::BottomRight).copied();

    let left_open = left_top.is_some() || left_bottom.is_some();
    let right_open = right_top.is_some() || right_bottom.is_some();
    let bottom_open = bottom_left.is_some() || bottom_right.is_some();

    let collapsed_side = auto_collapsed_side(area_width, layout.narrow_collapsed_side)
        .filter(|side| user_expanded_side != Some(*side));
    let left_collapsed = left_open && collapsed_side == Some(PanelSide::Left);
    let right_collapsed = right_open && collapsed_side == Some(PanelSide::Right);

    let left_effective_width = if left_open && !left_collapsed {
        squeezed_side_width(area_width, layout.left_width as f32, LEFT_WIDTH_MIN as f32)
    } else {
        0.0
    };
    let right_effective_width = if right_open && !right_collapsed {
        squeezed_side_width(
            area_width,
            layout.right_width as f32,
            RIGHT_WIDTH_MIN as f32,
        )
    } else {
        0.0
    };

    let left_handle = if left_effective_width >= 160.0 {
        PANEL_HANDLE_HEIGHT
    } else {
        0.0
    };
    let right_handle = if right_effective_width >= 160.0 {
        PANEL_HANDLE_HEIGHT
    } else {
        0.0
    };
    let center_x = STRIPE_WIDTH + left_effective_width + left_handle;
    let center_width = (area_width
        - 2.0 * STRIPE_WIDTH
        - left_effective_width
        - left_handle
        - right_effective_width
        - right_handle)
        .max(0.0);

    let max_bottom_h = (area_height - WORKSPACE_MIN_HEIGHT).max(0.0);
    let bottom_effective_height = if bottom_open {
        (layout.bottom_height as f32).min(max_bottom_h)
    } else {
        0.0
    };
    let bottom_y = (area_height - bottom_effective_height).max(0.0);

    let mut frames = Vec::with_capacity(DOCKABLE_PANELS.len());
    let mut split_handles = Vec::new();

    // Helper: append Left or Right paired vertical frames (full height).
    let mut append_vertical_region = |side: PanelSide,
                                      top_panel: Option<PanelId>,
                                      btm_panel: Option<PanelId>,
                                      x: f32,
                                      width: f32,
                                      ratio: f32| {
        if width <= 0.0 {
            return;
        }
        let (top_slot, btm_slot) = match side {
            PanelSide::Left => (DockSlot::LeftTop, DockSlot::LeftBottom),
            PanelSide::Right => (DockSlot::RightTop, DockSlot::RightBottom),
            PanelSide::Bottom => return,
        };
        match (top_panel, btm_panel) {
            (Some(tp), Some(bp)) => {
                let avail = (area_height - PANEL_HANDLE_HEIGHT).max(0.0);
                let top_h = (avail * ratio).clamp(
                    PANEL_MIN_HEIGHT.min(avail * 0.5),
                    (avail - PANEL_MIN_HEIGHT.min(avail * 0.5)).max(0.0),
                );
                let btm_h = (avail - top_h).max(0.0);
                frames.push(PanelFrameView {
                    panel: tp,
                    slot: top_slot,
                    placement: PanelPlacement::from(side),
                    collapsed: false,
                    visible: true,
                    x,
                    y: 0.0,
                    width,
                    height: top_h,
                });
                split_handles.push(PanelSplitHandleView {
                    side,
                    boundary: 0,
                    x,
                    y: top_h,
                    width,
                    height: PANEL_HANDLE_HEIGHT,
                });
                frames.push(PanelFrameView {
                    panel: bp,
                    slot: btm_slot,
                    placement: PanelPlacement::from(side),
                    collapsed: false,
                    visible: true,
                    x,
                    y: top_h + PANEL_HANDLE_HEIGHT,
                    width,
                    height: btm_h,
                });
            }
            (Some(tp), None) => {
                frames.push(PanelFrameView {
                    panel: tp,
                    slot: top_slot,
                    placement: PanelPlacement::from(side),
                    collapsed: false,
                    visible: true,
                    x,
                    y: 0.0,
                    width,
                    height: area_height,
                });
            }
            (None, Some(bp)) => {
                frames.push(PanelFrameView {
                    panel: bp,
                    slot: btm_slot,
                    placement: PanelPlacement::from(side),
                    collapsed: false,
                    visible: true,
                    x,
                    y: 0.0,
                    width,
                    height: area_height,
                });
            }
            (None, None) => {}
        }
    };

    append_vertical_region(
        PanelSide::Left,
        left_top,
        left_bottom,
        STRIPE_WIDTH,
        left_effective_width,
        layout.left_split_ratio,
    );
    append_vertical_region(
        PanelSide::Right,
        right_top,
        right_bottom,
        (area_width - STRIPE_WIDTH - right_effective_width).max(0.0),
        right_effective_width,
        layout.right_split_ratio,
    );

    // Bottom region (between Left & Right docks, aligned under Workspace).
    if bottom_effective_height > 0.0 && center_width > 0.0 {
        match (bottom_left, bottom_right) {
            (Some(lp), Some(rp)) => {
                let avail = (center_width - PANEL_HANDLE_HEIGHT).max(0.0);
                let left_w = (avail * layout.bottom_split_ratio).clamp(
                    PANEL_MIN_WIDTH.min(avail * 0.5),
                    (avail - PANEL_MIN_WIDTH.min(avail * 0.5)).max(0.0),
                );
                let right_w = (avail - left_w).max(0.0);
                frames.push(PanelFrameView {
                    panel: lp,
                    slot: DockSlot::BottomLeft,
                    placement: PanelPlacement::Bottom,
                    collapsed: false,
                    visible: true,
                    x: center_x,
                    y: bottom_y,
                    width: left_w,
                    height: bottom_effective_height,
                });
                split_handles.push(PanelSplitHandleView {
                    side: PanelSide::Bottom,
                    boundary: 0,
                    x: center_x + left_w,
                    y: bottom_y,
                    width: PANEL_HANDLE_HEIGHT,
                    height: bottom_effective_height,
                });
                frames.push(PanelFrameView {
                    panel: rp,
                    slot: DockSlot::BottomRight,
                    placement: PanelPlacement::Bottom,
                    collapsed: false,
                    visible: true,
                    x: center_x + left_w + PANEL_HANDLE_HEIGHT,
                    y: bottom_y,
                    width: right_w,
                    height: bottom_effective_height,
                });
            }
            (Some(lp), None) => {
                frames.push(PanelFrameView {
                    panel: lp,
                    slot: DockSlot::BottomLeft,
                    placement: PanelPlacement::Bottom,
                    collapsed: false,
                    visible: true,
                    x: center_x,
                    y: bottom_y,
                    width: center_width,
                    height: bottom_effective_height,
                });
            }
            (None, Some(rp)) => {
                frames.push(PanelFrameView {
                    panel: rp,
                    slot: DockSlot::BottomRight,
                    placement: PanelPlacement::Bottom,
                    collapsed: false,
                    visible: true,
                    x: center_x,
                    y: bottom_y,
                    width: center_width,
                    height: bottom_effective_height,
                });
            }
            (None, None) => {}
        }
    }

    let stripe_buttons: Vec<StripeButtonView> = DOCKABLE_PANELS
        .iter()
        .map(|&panel| {
            let slot = layout
                .panel_slots
                .get(&panel)
                .copied()
                .unwrap_or_else(|| default_slot(panel));
            let active = layout.active_slots.get(&slot) == Some(&panel);
            StripeButtonView {
                panel,
                slot,
                active,
            }
        })
        .collect();

    let sftp_slot = layout
        .panel_slots
        .get(&PanelId::Sftp)
        .copied()
        .unwrap_or(DockSlot::BottomLeft);

    PanelLayoutView {
        frames,
        stripe_buttons,
        stripe_width: STRIPE_WIDTH,
        left_width: layout.left_width as f32,
        right_width: layout.right_width as f32,
        bottom_height: layout.bottom_height as f32,
        left_effective_width,
        right_effective_width,
        bottom_effective_height,
        left_split_ratio: layout.left_split_ratio,
        right_split_ratio: layout.right_split_ratio,
        bottom_split_ratio: layout.bottom_split_ratio,
        sftp_docked_bottom: sftp_slot.side() == PanelSide::Bottom,
        rail_active: false,
        rail_available: nav_rail_available(area_width),
        dock_toggle_visible: dock_toggle_visible(area_width),
        right_collapsed,
        drag_scale: layout_drag_scale(area_width),
        split_handles,
        drag_indicator: None,
    }
}

impl AppRuntime {
    /// Slint 内容区尺寸回调（内存态，不落盘）。
    pub fn set_panel_area_size(&mut self, width: f32, height: f32) -> AppProjection {
        self.panel_area_width = if width.is_finite() {
            width.max(0.0)
        } else {
            DEFAULT_PANEL_AREA.0
        };
        self.panel_area_height = if height.is_finite() {
            height.max(0.0)
        } else {
            DEFAULT_PANEL_AREA.1
        };
        self.projection()
    }

    /// 当前内容区布局视图（投影用）。
    pub(crate) fn panel_layout_view(&self) -> PanelLayoutView {
        let mut view = compute_panel_layout(
            &self.config_document.ui.layout,
            self.panel_area_width,
            self.panel_area_height,
            self.panel_user_expanded_side,
        );
        view.drag_indicator = self.drag_indicator_view(&view);
        view
    }

    /// 面板是否可见（在其槽位中处于激活态）。
    pub(crate) fn panel_visible(&self, panel: PanelId) -> bool {
        self.panel_layout().is_active(panel)
    }

    /// 图标条 / View 菜单 / 终端右键：切换面板显隐（在归属槽位内互斥切换或收起）。
    pub fn toggle_panel_visible(&mut self, panel: PanelId) -> AppResult<AppProjection> {
        let mut model = self.panel_layout();
        let will_show = !model.is_active(panel);
        model.toggle_panel(panel);
        if will_show && panel == PanelId::Transfers {
            self.transfer_drawer_expanded = true;
        }
        self.persist_panel_layout(model)
    }

    /// 打开指定面板（如果已打开则为 no-op）。
    pub fn show_panel(&mut self, panel: PanelId) -> AppResult<AppProjection> {
        let mut model = self.panel_layout();
        model.show_panel(panel);
        if panel == PanelId::Transfers {
            self.transfer_drawer_expanded = true;
        }
        self.persist_panel_layout(model)
    }

    /// 区域外框尺寸拖拽预览：Left 宽 / Right 宽 / Bottom 高（只改内存，不落盘）。
    pub fn preview_panel_side_width(&mut self, side: PanelSide, size: f32) -> AppProjection {
        let mut model = self.panel_layout();
        model.set_width(side, size);
        self.config_document.ui.layout = model.layout().clone();
        self.projection()
    }

    /// 拖拽结束：把当前内存布局落盘。
    pub fn commit_panel_layout(&mut self) -> AppResult<AppProjection> {
        self.config_store
            .save(&self.config_document)
            .map_err(AppError::from_error)?;
        Ok(self.projection())
    }

    /// 配对分栏拖拽（px）：
    /// * Left/Right：`pointer_pos` 为相对内容区顶边的 y；
    /// * Bottom：`pointer_pos` 为相对内容区左边的 x。
    pub fn preview_panel_split_pixels(
        &mut self,
        side: PanelSide,
        _boundary: usize,
        pointer_pos: f32,
    ) -> AppProjection {
        let view = self.panel_layout_view();
        let ratio = match side {
            PanelSide::Left | PanelSide::Right => {
                let total = (self.panel_area_height - PANEL_HANDLE_HEIGHT).max(1.0);
                (pointer_pos / total).clamp(SPLIT_RATIO_MIN, SPLIT_RATIO_MAX)
            }
            PanelSide::Bottom => {
                let left_handle = if view.left_effective_width >= 160.0 {
                    PANEL_HANDLE_HEIGHT
                } else {
                    0.0
                };
                let right_handle = if view.right_effective_width >= 160.0 {
                    PANEL_HANDLE_HEIGHT
                } else {
                    0.0
                };
                let center_x = STRIPE_WIDTH + view.left_effective_width + left_handle;
                let center_w = (self.panel_area_width
                    - 2.0 * STRIPE_WIDTH
                    - view.left_effective_width
                    - left_handle
                    - view.right_effective_width
                    - right_handle
                    - PANEL_HANDLE_HEIGHT)
                    .max(1.0);
                ((pointer_pos - center_x) / center_w).clamp(SPLIT_RATIO_MIN, SPLIT_RATIO_MAX)
            }
        };
        let mut model = self.panel_layout();
        model.set_split_ratio(side, ratio);
        self.config_document.ui.layout = model.layout().clone();
        self.projection()
    }

    /// 图标条或面板头部开始拖拽换槽。
    pub fn panel_drag_start(&mut self, panel: PanelId, x: f32, y: f32) -> AppProjection {
        let target = self.panel_drop_target(x, y);
        self.panel_drag = Some(PanelDragState { panel, target });
        self.projection()
    }

    /// 拖拽中：计算目标槽位。
    pub fn panel_drag_move(&mut self, panel: PanelId, x: f32, y: f32) -> AppProjection {
        let target = self.panel_drop_target(x, y);
        self.panel_drag = Some(PanelDragState { panel, target });
        self.projection()
    }

    /// 拖拽落下：移动到目标槽位并落盘。
    pub fn panel_drag_drop(&mut self, panel: PanelId, x: f32, y: f32) -> AppResult<AppProjection> {
        let target = self.panel_drop_target(x, y);
        self.panel_drag = None;
        match target {
            Some(slot) => self.move_panel_to_slot(panel, slot),
            None => Ok(self.projection()),
        }
    }

    /// 拖拽取消。
    pub fn panel_drag_cancel(&mut self) -> AppProjection {
        self.panel_drag = None;
        self.projection()
    }

    /// 窄窗显式展开一侧。
    pub fn expand_panel_side(&mut self, side: PanelSide) -> AppResult<AppProjection> {
        self.panel_user_expanded_side = Some(side);
        let mut model = self.panel_layout();
        model.set_auto_collapsed_side(Some(other_side(side)));
        self.persist_panel_layout(model)
    }

    /// 拖拽落点：命中最左/最右图标条的 6 个槽位区，或直接拖到工作区底边左右半区。
    fn panel_drop_target(&self, x: f32, y: f32) -> Option<DockSlot> {
        let w = self.panel_area_width.max(1.0);
        let h = self.panel_area_height.max(1.0);
        let edge_band = STRIPE_WIDTH + 64.0;
        if x < edge_band {
            if y < h * 0.38 {
                Some(DockSlot::LeftTop)
            } else if y < h * 0.72 {
                Some(DockSlot::LeftBottom)
            } else {
                Some(DockSlot::BottomLeft)
            }
        } else if x > (w - edge_band).max(edge_band) {
            if y < h * 0.38 {
                Some(DockSlot::RightTop)
            } else if y < h * 0.72 {
                Some(DockSlot::RightBottom)
            } else {
                Some(DockSlot::BottomRight)
            }
        } else if y > (h - 140.0).max(h * 0.65) {
            if x < w * 0.5 {
                Some(DockSlot::BottomLeft)
            } else {
                Some(DockSlot::BottomRight)
            }
        } else {
            None
        }
    }

    fn drag_indicator_view(&self, _view: &PanelLayoutView) -> Option<PanelDragIndicatorView> {
        let slot = self.panel_drag.as_ref()?.target?;
        let w = self.panel_area_width.max(STRIPE_WIDTH * 2.0);
        let h = self.panel_area_height.max(120.0);
        let (x, y, width, height) = match slot {
            DockSlot::LeftTop => (2.0, 4.0, STRIPE_WIDTH - 4.0, h * 0.34),
            DockSlot::LeftBottom => (2.0, h * 0.38, STRIPE_WIDTH - 4.0, h * 0.30),
            DockSlot::BottomLeft => (2.0, h * 0.72, STRIPE_WIDTH - 4.0, h * 0.26),
            DockSlot::RightTop => (w - STRIPE_WIDTH + 2.0, 4.0, STRIPE_WIDTH - 4.0, h * 0.34),
            DockSlot::RightBottom => (
                w - STRIPE_WIDTH + 2.0,
                h * 0.38,
                STRIPE_WIDTH - 4.0,
                h * 0.30,
            ),
            DockSlot::BottomRight => (
                w - STRIPE_WIDTH + 2.0,
                h * 0.72,
                STRIPE_WIDTH - 4.0,
                h * 0.26,
            ),
        };
        Some(PanelDragIndicatorView {
            x,
            y,
            width,
            height,
        })
    }

    /// 窄窗栏展开/收起。
    pub fn toggle_panel_side_expanded(&mut self, side: PanelSide) -> AppResult<AppProjection> {
        let view = self.panel_layout_view();
        let collapsed = match side {
            PanelSide::Left => view.left_effective_width < LEFT_WIDTH_MIN as f32,
            PanelSide::Right => view.right_collapsed,
            PanelSide::Bottom => view.bottom_effective_height <= 0.0,
        };
        let expanding = collapsed && self.panel_user_expanded_side != Some(side);
        self.panel_user_expanded_side = if expanding { Some(side) } else { None };
        let mut model = self.panel_layout();
        if expanding {
            model.set_auto_collapsed_side(Some(other_side(side)));
        } else {
            model.set_auto_collapsed_side(Some(side));
        }
        self.persist_panel_layout(model)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::AppRuntime;
    use yshell_config::{DockSlot, LayoutProfile, PanelId, PanelSide};

    #[test]
    fn default_six_slot_assignments_and_initial_visibility() {
        let model = PanelLayoutModel::from_layout(&LayoutProfile::default());
        assert_eq!(model.slot_of(PanelId::Sessions), DockSlot::LeftTop);
        assert_eq!(model.slot_of(PanelId::Sftp), DockSlot::BottomLeft);
        assert_eq!(model.slot_of(PanelId::Transfers), DockSlot::BottomRight);
        assert_eq!(model.slot_of(PanelId::Tunnels), DockSlot::RightTop);
        assert_eq!(model.slot_of(PanelId::QuickCommands), DockSlot::RightBottom);
        assert_eq!(model.slot_of(PanelId::Plugins), DockSlot::LeftBottom);

        assert!(model.is_active(PanelId::Sessions));
        assert!(!model.is_active(PanelId::Sftp));
        assert!(!model.is_active(PanelId::Transfers));
        assert!(!model.is_active(PanelId::Tunnels));
        assert!(!model.is_active(PanelId::QuickCommands));
        assert!(!model.is_active(PanelId::Plugins));
    }

    #[test]
    fn same_slot_switches_exclusively_and_reclicking_hides() {
        let mut model = PanelLayoutModel::from_layout(&LayoutProfile::default());
        assert!(model.move_to_slot(PanelId::Tunnels, DockSlot::LeftTop));
        assert!(model.is_active(PanelId::Sessions));
        assert!(!model.is_active(PanelId::Tunnels));

        assert!(model.toggle_panel(PanelId::Tunnels));
        assert!(!model.is_active(PanelId::Sessions));
        assert!(model.is_active(PanelId::Tunnels));
        assert_eq!(
            model.active_in_slot(DockSlot::LeftTop),
            Some(PanelId::Tunnels)
        );

        assert!(model.toggle_panel(PanelId::Tunnels));
        assert!(!model.is_active(PanelId::Tunnels));
        assert_eq!(model.active_in_slot(DockSlot::LeftTop), None);
    }

    #[test]
    fn single_active_fills_region_and_paired_active_splits() {
        let mut model = PanelLayoutModel::from_layout(&LayoutProfile::default());
        model.show_panel(PanelId::Sftp);
        let single_view = compute_panel_layout(model.layout(), 1440.0, 800.0, None);
        let center_x = STRIPE_WIDTH + single_view.left_effective_width + PANEL_HANDLE_HEIGHT;
        let center_w =
            1440.0 - 2.0 * STRIPE_WIDTH - single_view.left_effective_width - PANEL_HANDLE_HEIGHT;
        let sftp_single = single_view.frame(PanelId::Sftp).expect("sftp frame");
        assert_eq!(sftp_single.x, center_x);
        assert_eq!(sftp_single.width, center_w);
        assert!(single_view.split_handles.is_empty());
        assert!(single_view.sftp_docked_bottom);

        model.show_panel(PanelId::Transfers);
        let split_view = compute_panel_layout(model.layout(), 1440.0, 800.0, None);
        let sftp_split = split_view.frame(PanelId::Sftp).expect("sftp split frame");
        let xfer_split = split_view
            .frame(PanelId::Transfers)
            .expect("transfers split frame");
        assert!(sftp_split.width < center_w);
        assert!(xfer_split.width > 0.0);
        assert!((sftp_split.width + PANEL_HANDLE_HEIGHT + xfer_split.width - center_w).abs() < 1.0);
        assert_eq!(split_view.split_handles.len(), 1);
        assert_eq!(split_view.split_handles[0].side, PanelSide::Bottom);
    }

    #[test]
    fn region_sizes_and_split_ratios_persist_across_panel_changes() {
        let mut model = PanelLayoutModel::from_layout(&LayoutProfile::default());
        model.set_width(PanelSide::Left, 320.0);
        model.set_width(PanelSide::Bottom, 310.0);
        model.set_split_ratio(PanelSide::Left, 0.35);
        model.set_split_ratio(PanelSide::Bottom, 0.70);

        model.show_panel(PanelId::Sftp);
        model.show_panel(PanelId::Transfers);
        model.hide(PanelId::Sftp);
        model.move_to_slot(PanelId::Tunnels, DockSlot::LeftBottom);
        model.show_panel(PanelId::Tunnels);
        model.hide(PanelId::Sessions);
        model.show_panel(PanelId::Sessions);

        assert_eq!(model.layout().left_width, 320);
        assert_eq!(model.layout().bottom_height, 310);
        assert!((model.split_ratio(PanelSide::Left) - 0.35).abs() < 0.001);
        assert!((model.split_ratio(PanelSide::Bottom) - 0.70).abs() < 0.001);
    }

    #[test]
    fn moving_sftp_to_right_clears_sftp_docked_bottom_flag() {
        let mut model = PanelLayoutModel::from_layout(&LayoutProfile::default());
        model.show_panel(PanelId::Sftp);
        assert!(compute_panel_layout(model.layout(), 1440.0, 800.0, None).sftp_docked_bottom);

        model.move_to_slot(PanelId::Sftp, DockSlot::RightTop);
        let view = compute_panel_layout(model.layout(), 1440.0, 800.0, None);
        assert!(!view.sftp_docked_bottom);
        assert_eq!(
            view.frame(PanelId::Sftp).map(|f| f.placement),
            Some(PanelPlacement::Right)
        );
    }

    #[test]
    fn runtime_drag_drop_moves_panel_to_slot_and_persists() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut runtime =
            AppRuntime::new_with_keychain(dir.path().to_path_buf(), None).expect("runtime");
        runtime.set_panel_area_size(1440.0, 800.0);

        runtime.panel_drag_start(PanelId::Sftp, 18.0, 760.0);
        runtime.panel_drag_move(PanelId::Sftp, 1425.0, 450.0);
        runtime
            .panel_drag_drop(PanelId::Sftp, 1425.0, 450.0)
            .expect("drop");

        let reloaded =
            AppRuntime::new_with_keychain(dir.path().to_path_buf(), None).expect("reload");
        assert_eq!(
            reloaded.panel_layout().slot_of(PanelId::Sftp),
            DockSlot::RightBottom
        );
    }

    #[test]
    fn breakpoint_boundaries_match_formulas() {
        assert!(nav_rail_active(959.0, false));
        assert!(!nav_rail_active(960.0, false));
        assert!(dock_toggle_visible(1119.0));
        assert!(!dock_toggle_visible(1120.0));
        assert_eq!(layout_squeeze_ratio(1119.0), 0.0);
        assert_eq!(layout_squeeze_ratio(1280.0), 1.0);
    }

    #[test]
    fn panel_area_size_ignores_non_finite_values() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut runtime =
            AppRuntime::new_with_keychain(dir.path().to_path_buf(), None).expect("runtime");
        runtime.set_panel_area_size(f32::NAN, f32::INFINITY);
        assert_eq!(
            (runtime.panel_area_width, runtime.panel_area_height),
            DEFAULT_PANEL_AREA
        );
    }
}
